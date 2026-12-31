//! ApiKit native workbench. The GUI and stdio server are separate invocation modes.
mod automation;
mod client_icons;
mod cloud;
mod completion;
mod demo;
mod dialogs;
mod editor;
mod environment;
mod icons;
mod library;
mod mock;
mod motion;
mod native;
mod network;
mod palette;
mod projects;
mod protocol;
mod realtime;
mod resources;
mod scheduler;
mod schema;
mod snippets;
mod suites;
mod theme;
use motion::Part;
mod request;
mod response;
mod sidepages;
mod tabs;
mod ui;
mod view;
mod workbench;

use folio_render::{FontSet, Renderer};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use ui::*;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorIcon, Icon, Window, WindowId},
};
use workbench::{Event, Modal, Work};

fn main() -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    match std::env::args().nth(1).as_deref() {
        Some("--mcp") => return rt.block_on(apikit_core::mcp::serve()),
        Some("--version") => {
            println!("ApiKit {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!(
                "ApiKit\n  apikit          Native workbench\n  apikit --mcp    MCP server on stdio\n  apikit --version"
            );
            return Ok(());
        }
        _ => {}
    }
    let events = EventLoop::<Event>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let work = Work::new(rt.handle().clone(), Some(events.create_proxy()), false)?;
    let mut app = App::new(work);
    events.run_app(&mut app).map_err(|e| e.to_string())?;
    rt.shutdown_timeout(Duration::from_millis(300));
    if let Some(msg) = app.failure {
        return Err(msg);
    }
    Ok(())
}
struct App {
    window: Option<Arc<Window>>,
    graphics: Option<Renderer>,
    work: Work,
    io: Interact,
    modifiers: ModifiersState,
    hovered: Instant,
    next_request_tick: Option<Instant>,
    drag: Option<A>,
    failure: Option<String>,
    due: Option<Instant>,
    click: Option<(Instant, F)>,
}
impl App {
    fn new(work: Work) -> Self {
        Self {
            work,
            window: None,
            graphics: None,
            io: Interact {
                cursor: (-1., -1.),
                active: true,
                ..Default::default()
            },
            modifiers: Default::default(),
            hovered: Instant::now(),
            next_request_tick: None,
            drag: None,
            failure: None,
            due: None,
            click: None,
        }
    }
    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw()
        }
    }
    fn schedule(&mut self) {
        self.due = Some(Instant::now() + Duration::from_millis(680))
    }
    fn sync(&mut self) {
        if let Some(v) = &self.io.focus {
            self.work.change(&v.field, v.editor.text().to_owned());
            if matches!(v.field, F::Url | F::Req(_) | F::Auto(_) | F::Suites(_)) {
                self.schedule()
            }
        }
    }
    fn dispatch(&mut self, a: A, anchor: Rect) {
        if let A::Completion(action) = a {
            completion::apply(self, action);
            return;
        }
        self.io.completion.clear();
        if a == A::Dismiss && self.work.popup.is_some() {
            self.work.popup = None;
            return;
        }
        if let A::Focus(field) = a {
            if self.io.focus.as_ref().is_some_and(|f| f.field == field) {
                let v = self.io.focus.as_mut().unwrap();
                if self
                    .click
                    .as_ref()
                    .is_some_and(|(t, k)| k == &field && t.elapsed() < Duration::from_millis(370))
                    && !v.editor.gutter_hit(self.io.cursor.0)
                {
                    v.editor.select_all();
                    self.click = None;
                } else {
                    v.editor.click(
                        self.io.cursor.0,
                        self.io.cursor.1,
                        self.modifiers.shift_key(),
                    );
                    self.click = Some((Instant::now(), field))
                }
            } else {
                self.click = Some((Instant::now(), field.clone()));
                self.io.pending = Some((field, Some(self.io.cursor)))
            }
            return;
        }
        self.io.pending = None;
        self.io.focus = None;
        let initial = self.work.modal;
        let previous = (
            self.work.nav,
            self.work.active,
            self.work.theme,
            self.work.toast.as_ref().map(|t| t.1),
        );
        match a {
            A::Mock(
                mock::Action::Select(_)
                | mock::Action::Activity(_)
                | mock::Action::Start
                | mock::Action::Stop,
            ) => self.io.motion.start(Part::Page),
            A::Page(_)
            | A::Tab(_)
            | A::Open(_)
            | A::Resp(response::Action::OpenUrl(_))
            | A::Req(request::Action::BodyKind(_) | request::Action::AuthKind(_)) => {
                self.io.motion.start(Part::Request)
            }
            A::Resp(
                response::Action::Tab(_)
                | response::Action::Details
                | response::Action::Section(_)
                | response::Action::Insight(_)
                | response::Action::Locate(_)
                | response::Action::Duel(response::DuelAction::Select(_))
                | response::Action::Media(_)
                | response::Action::Events(
                    response::EventAction::Open(_) | response::EventAction::Close,
                ),
            )
            | A::CodeDraft
            | A::CloseDraft
            | A::CodeSent
            | A::Expand => self.io.motion.start(Part::Response),
            A::Suites(
                suites::Action::Pick
                | suites::Action::Done
                | suites::Action::Schedule
                | suites::Action::Select(_)
                | suites::Action::New,
            )
            | A::OpenProtocol(_)
            | A::OpenRealtime(_)
            | A::OpenSuites
            | A::Realtime(realtime::Action::Close)
            | A::Protocol(protocol::Action::Close | protocol::Action::Build)
            | A::SettingsPage(_)
            | A::Auto(
                automation::Action::Page(_)
                | automation::Action::ToggleGraph
                | automation::Action::GraphStep(_)
                | automation::Action::NewDataset
                | automation::Action::Dataset(_)
                | automation::Action::Library,
            )
            | A::Report(_)
            | A::Scene(_) => self.io.motion.start(Part::Page),
            A::Snippet(snippets::Action::Select(_)) => self.io.motion.start(Part::Code),
            _ => {}
        }
        let focus = match &a {
            A::BindPath(key)
                if request::path::names(&self.work.tab().request.url).contains(&key.as_str()) =>
            {
                let req = &self.work.tab().request;
                let i = request::path::position(req, key).unwrap_or(req.pre.len());
                Some(F::Req(request::Field::Cell(
                    request::Table::Pre,
                    i,
                    request::Column::Value,
                )))
            }
            A::New | A::Library(library::Action::NewRequest(_) | library::Action::Quick) => {
                Some(F::Url)
            }
            A::Resp(response::Action::Search) if !self.work.tab().view.search => Some(F::Find),
            _ => None,
        };
        if let Err(e) = self.work.command(a, anchor) {
            self.work.tell(e)
        }
        if self.work.nav != previous.0 {
            self.io.motion.start(Part::Page);
        } else if self.work.active != previous.1 {
            self.io.motion.start(Part::Request);
            self.io.motion.start(Part::Response);
        }
        if previous.2 != self.work.theme
            && let Some(window) = &self.window
        {
            window.set_theme(self.work.theme.native());
            if self.work.theme == theme::Mode::System {
                self.work.system_dark = window.theme() == Some(winit::window::Theme::Dark);
            }
        }
        if self.work.popup.is_some() {
            self.io.motion.start(Part::Popup);
        }
        if self.work.toast.as_ref().map(|t| t.1) != previous.3 {
            self.io.motion.start(Part::Toast);
        }
        if initial != self.work.modal && self.work.modal.is_some() {
            self.io.motion.start(Part::Sheet);
        }
        if initial != self.work.modal && self.work.modal == Some(Modal::Resource) {
            self.io.pending = Some((F::Resource(resources::Field::Name), None))
        } else if self.work.modal == Some(Modal::Palette)
            || initial != self.work.modal
                && matches!(
                    self.work.modal,
                    Some(
                        Modal::Save
                            | Modal::Curl
                            | Modal::NewFolder
                            | Modal::Project
                            | Modal::Rename
                            | Modal::Scene
                            | Modal::Bulk(_)
                    )
                )
        {
            self.io.pending = Some((F::Dialog, None))
        } else if initial == Some(Modal::Palette)
            && self.work.modal.is_none()
            && previous.1 != self.work.active
            && self.work.nav == 0
            && self.work.tab().request.url.is_empty()
        {
            self.io.pending = Some((F::Url, None))
        } else if let Some(field) = focus {
            self.io.pending = Some((field, None))
        }
        if self.work.modal.is_none() {
            self.schedule()
        }
    }
    fn act(&mut self, a: A) {
        self.dispatch(a, Rect::default());
    }
    fn paste(&mut self) {
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            self.work.tell("无法访问剪贴板".into());
            return;
        };
        let Ok(mut text) = clipboard.get_text() else {
            return;
        };
        if self.work.modal.is_none()
            && !self.work.special_pane()
            && self.io.focus.as_ref().is_none_or(|f| f.field == F::Url)
            && text
                .trim_start()
                .strip_prefix("curl")
                .is_some_and(|s| s.starts_with(char::is_whitespace))
        {
            self.act(A::Curl);
            self.work.entry = text;
            return;
        }
        if let Some(f) = &mut self.io.focus {
            if !f.multi {
                text = text.replace(['\n', '\r'], " ")
            }
            f.editor.insert(&text);
            self.sync()
        }
    }
    fn key(&mut self, key: Key, text: Option<&str>, repeat: bool) {
        let cmd = if cfg!(target_os = "macos") {
            self.modifiers.super_key()
        } else {
            self.modifiers.control_key()
        };
        let shift = self.modifiers.shift_key();
        let modal = self.work.modal.is_some();
        if self
            .io
            .focus
            .as_ref()
            .is_some_and(|f| !f.editor.preedit.is_empty())
        {
            return;
        }
        if completion::key(self, &key, repeat) {
            return;
        }
        if key == Key::Named(NamedKey::Escape) {
            if modal || self.work.popup.is_some() {
                self.act(A::Dismiss)
            } else if self.work.tab_drag.cancel()
                || self.work.auto.cancel_drag()
                || library::escape(&mut self.work)
            {
                self.drag = None;
                self.io.pressed = None;
            } else if self.work.special_pane() {
                if self.work.realtime.active() {
                    self.act(A::Realtime(realtime::Action::Disconnect))
                } else if self.io.focus.is_some() {
                    self.io.focus = None;
                } else {
                    self.act(self.work.close_pane());
                }
            } else if self.work.nav == 0 && self.work.tab().view.search {
                self.act(A::Resp(response::Action::Search));
            } else if self.work.nav == 1 && self.work.running.is_some() {
                self.act(A::Run)
            } else if self.work.nav == 1 && self.work.suites.open && !self.work.suites.can_run() {
                self.act(A::Suites(suites::Action::Done))
            } else if self.work.nav == 0 && self.work.tab().running.is_some() {
                self.act(A::Send)
            } else if self.work.nav == 0
                && self.work.tab().draft.is_some()
                && self.io.focus.is_none()
            {
                self.act(A::CloseDraft)
            } else if self.work.expanded {
                self.act(A::Expand)
            } else {
                self.io.focus = None
            }
            return;
        }
        if self.work.popup.is_some() {
            return;
        }
        if !modal
            && self.work.nav == 0
            && key == Key::Named(NamedKey::Tab)
            && self.modifiers.control_key()
        {
            let n = self.work.tabs.len();
            self.act(A::Tab(
                (self.work.active + if shift { n - 1 } else { 1 }) % n,
            ));
            return;
        }
        if key == Key::Named(NamedKey::Tab)
            && (cmd || self.io.focus.as_ref().is_none_or(|f| !f.editor.is_json()))
        {
            let fields = &self.io.fields;
            if !fields.is_empty() {
                let selected = self
                    .io
                    .focus
                    .as_ref()
                    .and_then(|f| fields.iter().position(|k| *k == f.field));
                let i = selected.map_or(0, |i| {
                    if shift {
                        (i + fields.len() - 1) % fields.len()
                    } else {
                        (i + 1) % fields.len()
                    }
                });
                self.io.pending = Some((fields[i].clone(), None));
            }
            return;
        }
        let named = match &key {
            Key::Named(n) => Some(*n),
            _ => None,
        };
        if self.work.modal == Some(Modal::Palette)
            && let Some(k) = named
            && palette::navigate(&mut self.work, k)
        {
            return;
        }
        if cmd
            && !repeat
            && !modal
            && self.io.focus.is_none()
            && self.work.nav == 0
            && self.work.popup.is_none()
            && !self.work.special_pane()
            && self.work.tab().draft.is_none()
            && let Key::Character(c) = &key
        {
            if c.eq_ignore_ascii_case("c")
                && let Some(text) = self.work.tab().view.read_selected()
            {
                self.act(A::Copy(text.to_owned()));
                return;
            }
            if c.eq_ignore_ascii_case("a") && self.work.t().view.read_select_all() {
                return;
            }
        }
        if !modal
            && self.io.focus.is_none()
            && self.work.nav == 0
            && self.work.popup.is_none()
            && !self.work.special_pane()
            && let Some(state) = self.work.t().active_code()
        {
            if cmd && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("c")) && !repeat {
                self.act(A::Snippet(snippets::Action::Copy));
                return;
            }
            if !cmd && let Some(a) = state.inline_key(named) {
                self.act(A::Snippet(a));
                return;
            }
        }
        if named == Some(NamedKey::Enter) && !repeat {
            if modal
                && (cmd
                    || self.work.modal == Some(Modal::Palette)
                    || self.io.focus.as_ref().is_some_and(|v| !v.multi))
            {
                self.act(A::Confirm);
                return;
            }
            if !modal
                && self
                    .io
                    .focus
                    .as_ref()
                    .is_some_and(|f| f.field == F::Cloud(cloud::Field::Code))
            {
                self.act(A::Cloud(cloud::Action::Pair));
                return;
            }
            if !modal
                && self.work.nav == 0
                && self.work.realtime.open
                && self
                    .io
                    .focus
                    .as_ref()
                    .is_some_and(|f| f.field == F::Realtime(realtime::Field::Search))
            {
                return;
            }
            if !modal
                && self.work.nav == 0
                && self.work.realtime.open
                && self
                    .io
                    .focus
                    .as_ref()
                    .is_some_and(|f| f.field == F::Realtime(realtime::Field::Url))
            {
                self.act(A::Realtime(realtime::Action::Connect));
                return;
            }
            if !modal && cmd {
                match self.work.nav {
                    0 => self.act(A::Send),
                    1 => self.act(A::Run),
                    _ => {}
                }
                return;
            }
            if self.io.focus.as_ref().is_some_and(|f| f.field == F::Find) {
                self.work
                    .command(A::Resp(response::Action::Move(!shift)), Rect::default())
                    .ok();
                return;
            }
        }
        if cmd && let Key::Character(c) = &key {
            match c.to_ascii_lowercase().as_str() {
                "a" => {
                    if let Some(f) = &mut self.io.focus {
                        f.editor.select_all()
                    }
                }
                "v" => self.paste(),
                "z" | "y" => {
                    if let Some(f) = &mut self.io.focus {
                        if shift || c.as_str() == "y" {
                            f.editor.redo()
                        } else {
                            f.editor.undo()
                        };
                        self.sync()
                    }
                }
                "c" | "x" => {
                    if let Some(f) = &mut self.io.focus
                        && !f.secret
                        && !f.editor.selected().is_empty()
                    {
                        let ok = arboard::Clipboard::new()
                            .and_then(|mut cb| cb.set_text(f.editor.selected()))
                            .is_ok();
                        if c.as_str() == "x" && ok {
                            f.editor.insert("");
                            self.sync()
                        }
                    }
                }
                "s" if !repeat && self.work.modal == Some(Modal::Resource) => self.act(A::Confirm),
                _ if modal || repeat => {}
                "i" => self.act(A::Curl),
                "k" => self.act(A::Palette(palette::Action::Open)),
                "f" | "l" if self.work.special_pane() => {
                    if self.work.protocol.open && c.eq_ignore_ascii_case("l") {
                        self.io.pending = Some((F::Protocol(protocol::Field::Endpoint), None));
                    } else if self.work.realtime.open {
                        self.io.pending = Some((
                            F::Realtime(if c.eq_ignore_ascii_case("f") {
                                realtime::Field::Search
                            } else {
                                realtime::Field::Url
                            }),
                            None,
                        ));
                    }
                }
                "w" if self.work.special_pane() => self.act(self.work.close_pane()),
                "g" if self.work.special_pane() => {}
                "g" if shift && self.work.nav == 0 && !self.work.landing => {
                    self.act(if self.work.tab().sent.is_some() {
                        A::CodeSent
                    } else {
                        A::CodeDraft
                    })
                }
                "o" => self.act(A::Import),
                "s" => self.act(A::Save),
                "t" | "n" => self.act(A::New),
                "b" => self.act(A::Panel),
                "w" if self.work.nav == 0 => self.act(A::Close(self.work.active)),
                "l" if self.work.nav == 0 => {
                    self.work.landing = false;
                    self.work.expanded = false;
                    self.io.pending = Some((F::Url, None))
                }
                "f" if self.work.nav == mock::PAGE => self.io.pending = Some((F::Filter, None)),
                "f" if self.work.nav == 0 && !self.work.landing => {
                    self.work.t().draft = None;
                    if !self.work.tab().view.search {
                        self.act(A::Resp(response::Action::Search));
                    }
                    self.io.pending = Some((F::Find, None))
                }
                "," => self.act(A::SettingsPage(3)),
                _ => {}
            }
            return;
        }
        if let Some(f) = &mut self.io.focus {
            if let Some(n) = named
                && n != NamedKey::Space
            {
                f.editor.key(&n, shift, cmd, f.multi);
                if matches!(n, NamedKey::Backspace | NamedKey::Delete | NamedKey::Tab)
                    || n == NamedKey::Enter && f.multi
                {
                    self.sync()
                }
            } else if !cmd && let Some(t) = text.filter(|s| !s.chars().any(char::is_control)) {
                f.editor.type_text(t);
                self.sync();
                completion::typed(&mut self.io, &self.work);
            }
        }
    }
    fn cancel_drag(&mut self) {
        if matches!(self.drag.take(), Some(A::Resp(response::Action::Hover(_)))) {
            self.work
                .t()
                .view
                .read_release(self.io.cursor.0, self.io.cursor.1);
        }
        self.work.tab_drag.cancel();
        self.work.library.cancel_drag();
        self.work.auto.cancel_drag();
        self.io.pressed = None;
    }
    fn context_menu(&mut self) {
        if self.work.modal.is_some() || self.work.nav != 0 {
            return;
        }
        self.cancel_drag();
        if self.work.popup.take().is_some() {
            return;
        }
        let (x, y) = self.io.cursor;
        let w = &self.work;
        let action = if w.tab_area.contains(x, y) {
            match self.io.hits.at(x, y) {
                Some(A::Tab(i) | A::Close(i) | A::TogglePin(i)) => tabs::menu(w, *i),
                _ => None,
            }
        } else if w.tree_area.contains(x, y) {
            library::context(w, x, y)
        } else if w.resp_area.contains(x, y)
            && w.tab().draft.is_none()
            && matches!(
                self.io.hits.at(x, y),
                Some(A::Resp(
                    response::Action::Hover(_)
                        | response::Action::Read(response::ReadAction::Fold(_))
                ))
            )
        {
            w.tab().view.read_menu(x, y)
        } else {
            None
        };
        if let Some(a) = action {
            self.dispatch(a, r(x, y, 1., 1.));
        }
    }
    fn mouse(&mut self, state: ElementState, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let (x, y) = self.io.cursor;
        if state == ElementState::Pressed {
            if let Some(dir) = native::resize_edge(&window, x, y) {
                let _ = window.drag_resize_window(dir);
                return;
            }
            self.pointer_down(x, y);
        } else if let Some(button) = self.pointer_up(x, y) {
            match button {
                0 => window.set_minimized(true),
                1 => window.set_maximized(!window.is_maximized()),
                _ => self.close(event_loop),
            }
        }
    }
    fn pointer_down(&mut self, x: f32, y: f32) {
        let h = self.io.hits.at(x, y).cloned().unwrap_or(A::Idle);
        if let Some(hit) = self.io.hits.hit_rect_at(x, y) {
            self.io.motion.press(hit);
        }
        self.io.pressed = Some(h.clone());
        self.drag = Some(h.clone());
        library::press(&mut self.work, &h, x, y, self.modifiers);
        automation::press(&mut self.work, &h, x, y);
        match h {
            A::Tab(i) => {
                if let Some(tab) = self.work.tabs.get(i) {
                    self.work.tab_drag.begin(i, &tab.uid, x, y);
                }
            }
            A::Resp(response::Action::Hover(_)) => {
                if self
                    .work
                    .t()
                    .view
                    .read_press(x, y, self.modifiers.shift_key())
                {
                    self.io.focus = None;
                    self.io.pending = None;
                }
            }
            A::Resp(response::Action::Replay(response::ReplayAction::Seek)) => {
                self.io.focus = None;
                self.io.pending = None;
                self.work.t().view.seek_replay(x);
            }
            A::Drag => {
                self.drag = None;
                self.io.pressed = None;
                if let Some(window) = &self.window {
                    let _ = window.drag_window();
                }
            }
            A::Focus(_) => self.dispatch(h, Rect::default()),
            _ => {}
        }
    }
    fn pointer_up(&mut self, x: f32, y: f32) -> Option<u8> {
        let a = self.drag.take()?;
        self.io.pressed = None;
        if let Some(action) = self
            .work
            .tab_drag
            .release(&self.work.tabs, self.work.tab_area)
        {
            self.dispatch(action, Rect::default());
            return None;
        }
        if let Some(action) = automation::release(&mut self.work, x, y) {
            self.dispatch(action, Rect::default());
            return None;
        }
        if let Some(action) = library::release(&mut self.work, x, y) {
            self.dispatch(action, self.io.hits.hit_rect_at(x, y).unwrap_or_default());
            return None;
        }
        if matches!(a, A::Resp(response::Action::Hover(_))) && self.work.t().view.read_release(x, y)
        {
            return None;
        }
        if matches!(
            a,
            A::Resp(response::Action::Replay(response::ReplayAction::Seek))
        ) {
            self.work.t().view.seek_replay(x);
            return None;
        }
        if matches!(
            a,
            A::Focus(_) | A::ResizeResponse | A::ResizeSide | A::ResizeEvents
        ) {
            return None;
        }
        if self.io.hits.at(x, y).cloned().unwrap_or(A::Idle) == a {
            if let A::Window(button) = a {
                return Some(button);
            }
            self.dispatch(a, self.io.hits.hit_rect_at(x, y).unwrap_or_default());
        }
        None
    }
    fn moved(&mut self, x: f32, y: f32) -> bool {
        let old = self.io.cursor;
        self.io.cursor = (x, y);
        let target = self.io.hits.at(x, y);
        if let Some(window) = &self.window {
            let icon = if matches!(self.drag, Some(A::Auto(automation::Action::DragStep(_)))) {
                CursorIcon::Grabbing
            } else if let Some(edge) = native::resize_edge(window, x, y) {
                edge.into()
            } else {
                match target {
                    Some(A::ResizeSide | A::ResizeEvents) => CursorIcon::ColResize,
                    Some(A::ResizeResponse) => CursorIcon::RowResize,
                    Some(A::Auto(automation::Action::DragStep(_))) => CursorIcon::Grab,
                    Some(A::Focus(_) | A::Resp(response::Action::Hover(_))) => CursorIcon::Text,
                    None | Some(A::Idle | A::Drag) => CursorIcon::Default,
                    _ => CursorIcon::Pointer,
                }
            };
            window.set_cursor(icon);
        }
        if self.work.tab_drag.moved(x, y)
            || library::moved(&mut self.work, x, y)
            || automation::moved(&mut self.work, x, y)
        {
            return true;
        }
        match self.drag.as_ref() {
            Some(A::Resp(response::Action::Hover(_))) => {
                self.work.t().view.read_drag(x, y);
            }
            Some(A::Resp(response::Action::Replay(response::ReplayAction::Seek))) => {
                self.work.t().view.seek_replay(x);
            }
            Some(A::Focus(_)) => {
                if let Some(f) = &mut self.io.focus {
                    f.editor.click(x, y, true)
                }
            }
            Some(A::ResizeSide) => self.work.sidebar = (x - 73.).clamp(205., 400.),
            Some(A::ResizeEvents) => {
                let area = self.work.resp_area;
                self.work.t().view.resize_events(area, x);
            }
            Some(A::ResizeResponse) => {
                let w = &mut self.work;
                let start = w.req_area.y;
                w.split =
                    ((y - start) / (w.content.bottom() - 34. - start).max(1.)).clamp(0.2, 0.81);
            }
            _ => {
                let changed = self.io.hits.hover_changed(Some(old), Some((x, y)));
                if changed {
                    self.io.motion.point(self.io.hits.hit_rect_at(x, y));
                    self.hovered = Instant::now()
                }
                return changed
                    || matches!(
                        target,
                        Some(A::Resp(response::Action::Replay(
                            response::ReplayAction::Seek
                        )))
                    );
            }
        }
        true
    }
    fn wheel(&mut self, dx: f32, dy: f32) {
        if completion::wheel(&mut self.io, dy) {
            return;
        }
        let (x, y) = self.io.cursor;
        let w = &mut self.work;
        if let Some(p) = &mut w.popup {
            p.offset += dy;
            return;
        }
        if let Some(ed) = &mut self.io.focus
            && ed.multi
            && self.io.hits.at(x, y) == Some(&A::Focus(ed.field.clone()))
        {
            ed.editor.wheel(dy);
            ed.editor.wheel_x(dx);
            return;
        }
        match w.modal {
            Some(Modal::Env) => w.env.offset += dy,
            Some(Modal::Schema) => schema::scroll(w, dx, dy),
            Some(_) => w.dialog_y += dy,
            None if w.nav == mock::PAGE => w.mock.scroll(x, y, dx, dy),
            None if w.tree_area.contains(x, y) => w.tree_y += dy,
            None if w.tab_area.contains(x, y) => {
                w.tab_x += if dx.abs() > dy.abs() { dx } else { dy }
            }
            None if w.req_area.contains(x, y) => w.t().scroll += dy,
            None if w.resp_area.contains(x, y) => {
                if request::scroll_live(w, &mut self.io.design, dy) {
                    return;
                }
                let t = w.t();
                if let Some(code) = t.active_code()
                    && code.inline_wheel(x, y, dx, dy)
                {
                    return;
                }
                if t.draft.is_none() && t.view.events_wheel(x, y, dx, dy) {
                    return;
                }
                t.view.scroll(dx, dy)
            }
            None if w.nav == 0 && w.realtime.open && w.content.contains(x, y) => {
                w.realtime.scroll(w.content, x, y, dy)
            }
            None if w.nav == 1 && w.suites.open => w.suites.offset += dy,
            None if w.nav == 1 => w.auto.offset += dy,
            None => w.settings_y += dy,
        }
    }
    fn close(&mut self, el: &ActiveEventLoop) {
        if self.work.modal == Some(Modal::Schema)
            && (self.work.schema.dirty() || self.work.resources.dirty())
        {
            self.work.tell("请先应用或放弃字段修改".into());
            return;
        }
        if self.work.modal == Some(Modal::Resource) && self.work.resources.dirty() {
            self.work.tell("请先保存或放弃编辑中的资源".into());
            return;
        }
        if self.work.scene_dirty
            && let Err(e) = self.work.save_project()
        {
            self.work.tell(e);
            return;
        }
        if let Err(e) = self.work.persist() {
            self.work.tell(e);
            return;
        }
        el.exit()
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let init = || -> Result<(Arc<Window>, Renderer), String> {
            let (data, width, height) = view::logo();
            let icon = Icon::from_rgba(data.clone(), *width, *height).ok();
            let window = Arc::new(
                el.create_window(native::attributes().with_window_icon(icon))
                    .map_err(|e| e.to_string())?,
            );
            native::setup(&window);
            native::icon(include_bytes!("../assets/icon-384.png"));
            let mut renderer = Renderer::new(
                window.clone(),
                WHITE.alpha(if cfg!(target_os = "macos") { 0. } else { 1. }),
                FontSet::default(),
                400,
            )?;
            if renderer.supports_window_alpha() {
                renderer.set_window_opaque(false)
            }
            Ok((window, renderer))
        };
        match init() {
            Ok((w, g)) => {
                self.work.system_dark = w.theme() == Some(winit::window::Theme::Dark);
                w.set_theme(self.work.theme.native());
                self.window = Some(w);
                self.graphics = Some(g);
                self.redraw()
            }
            Err(e) => {
                self.failure = Some(e);
                el.exit()
            }
        }
    }
    fn user_event(&mut self, _: &ActiveEventLoop, event: Event) {
        if matches!(&event, Event::MockHit) && self.work.nav != mock::PAGE {
            return;
        }
        let part = match &event {
            Event::Response(_, uid, _, _, _)
                if *uid == self.work.tab().uid
                    && self.work.nav == 0
                    && self.work.tab().response.is_none() =>
            {
                Some(Part::Response)
            }
            Event::Report(..) | Event::SuiteDone(..) if self.work.nav == 1 => Some(Part::Page),
            _ => None,
        };
        if let Some(part) = part {
            self.io.motion.start(part);
        }
        if let Err(msg) = self.work.event(event) {
            self.work.tell(msg)
        }
        self.redraw()
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(w) = self.window.clone() else { return };
        let s = w.scale_factor();
        match event {
            WindowEvent::CloseRequested => self.close(el),
            WindowEvent::ThemeChanged(mode) => {
                if self.work.theme == theme::Mode::System {
                    self.work.system_dark = mode == winit::window::Theme::Dark;
                }
            }
            WindowEvent::Occluded(v) => {
                if let Some(g) = &mut self.graphics {
                    g.set_occluded(v)
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(g) = &mut self.graphics {
                    g.resize();
                    g.invalidate()
                }
            }
            WindowEvent::Focused(active) => {
                self.io.active = active;
                if !active {
                    self.cancel_drag();
                    self.modifiers = ModifiersState::empty()
                }
                if let Some(g) = &mut self.graphics {
                    g.set_foreground(active)
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical(s);
                if !self.moved(p.x, p.y) {
                    return;
                }
            }
            WindowEvent::CursorLeft { .. } => self.io.cursor = (-1., -1.),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => self.mouse(state, el),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => self.context_menu(),
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (-x * 34., -y * 34.),
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(s);
                        (-p.x, -p.y)
                    }
                };
                self.wheel(dx, dy)
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                return;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state.is_pressed() => {
                self.key(event.logical_key, event.text.as_deref(), event.repeat)
            }
            WindowEvent::Ime(Ime::Preedit(s, _)) => {
                self.io.completion.clear();
                if let Some(f) = &mut self.io.focus {
                    f.editor.preedit = s
                }
            }
            WindowEvent::Ime(Ime::Commit(s)) => {
                if let Some(f) = &mut self.io.focus {
                    f.editor.preedit.clear();
                    f.editor.insert(&s);
                    self.sync();
                    completion::typed(&mut self.io, &self.work);
                }
            }
            WindowEvent::RedrawRequested => {
                let g = self.graphics.as_mut().unwrap();
                self.io.timer = self.hovered.elapsed().as_secs_f32();
                let bg = if self.work.theme.dark(self.work.system_dark) {
                    Color::hex(0x191e2b)
                } else {
                    WHITE
                };
                g.set_background(bg.alpha(if cfg!(target_os = "macos") { 0. } else { 1. }));
                let shown = g.draw(|f| view::paint(f, &mut self.io, &mut self.work));
                if !shown {
                    w.request_redraw();
                    return;
                }
                let focused = self.io.focus.as_ref();
                w.set_ime_allowed(focused.is_some());
                if let Some(f) = focused {
                    w.set_ime_cursor_area(
                        LogicalPosition::new(f.caret.0, f.caret.1),
                        LogicalSize::new(2., 19.),
                    )
                }
                return;
            }
            _ => return,
        }
        self.redraw()
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let mut next = Vec::new();
        if self.work.realtime.open {
            if self.work.realtime.poll() {
                self.redraw();
            }
            if self.work.realtime.active() {
                next.push(now + Duration::from_millis(40));
            }
        }
        if self.work.schedule.is_some() {
            if self.work.scheduler_tick(now) {
                self.redraw();
            }
            if let Some(schedule) = &self.work.schedule {
                next.push(schedule.wake_at());
            }
        }
        if self.work.nav == 0
            && self.work.tab().running.is_some()
            && self.work.tab().response.is_none()
        {
            let at = self.next_request_tick.get_or_insert(now);
            if *at <= now {
                *at = now + Duration::from_millis(100);
                self.redraw();
            }
            next.extend(self.next_request_tick);
        } else {
            self.next_request_tick = None;
        }
        if let Some(at) = self.io.motion.next {
            if now >= at {
                self.io.motion.next = None;
                self.redraw();
            } else {
                next.push(at);
            }
        }
        if let Some(due) = self.due {
            if now >= due {
                self.due = None;
                if let Err(e) = self.work.persist() {
                    self.work.tell(e);
                    self.redraw()
                }
            } else {
                next.push(due)
            }
        }
        if let Some((_, at)) = &self.work.toast {
            let fade = *at + Duration::from_millis(2450);
            if self.work.motion && now < fade {
                next.push(fade)
            } else if self.work.motion && self.io.motion.next.is_none() {
                self.redraw()
            }
            let at = *at + Duration::from_millis(2650);
            if now >= at {
                self.work.toast = None;
                self.redraw()
            } else {
                next.push(at)
            }
        }
        if !self.io.hint.is_empty() && self.io.timer < 0.45 {
            let at = self.hovered + Duration::from_millis(455);
            if now >= at {
                self.redraw()
            } else {
                next.push(at)
            }
        }
        if let Some(at) = next.into_iter().min() {
            el.set_control_flow(ControlFlow::WaitUntil(at))
        } else {
            el.set_control_flow(ControlFlow::Wait)
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if self.work.scene_dirty {
            let _ = self.work.save_project();
        }
        let _ = self.work.persist();
    }
}
#[cfg(test)]
mod tests;
