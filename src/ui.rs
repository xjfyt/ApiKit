//! Drawing primitives shared by all workbench panels. All geometry is in logical pixels.
use crate::{automation, editor::Editor, environment, icons, request, response};
use crate::{snippets, theme};
use apikit_core::Rule;
use folio_cpui::HitMap;
pub use folio_render::{Color, Rect};
use folio_render::{ColorStop, Faux, FontKind, Frame, GradientShape, StrokeStyle};
pub(crate) fn duration_label(us: u64) -> String {
    match us {
        0 => "<1 µs".into(),
        1..=999 => format!("{us} µs"),
        1000..=9999 if !us.is_multiple_of(1000) => format!("{:.2} ms", us as f64 / 1000.),
        _ => format!("{} ms", us / 1000),
    }
}

pub const fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}
pub const INK: Color = Color::hex(0x20263b);
pub const MUTED: Color = Color::hex(0x59647b);
pub const SOFT: Color = Color::hex(0x8993aa);
pub const ACCENT: Color = Color::hex(0x6944da);
pub const BLUE: Color = Color::hex(0x2573cb);
pub const GREEN: Color = Color::hex(0x0c9468);
pub const RED: Color = Color::hex(0xd44257);
pub const WHITE: Color = Color::hex(0xffffff);
pub const PALE: Color = Color::hex(0xeeeaff);
pub const LINE: Color = Color::hex(0xdfe3ef);
pub fn method_color(method: &str) -> Color {
    match method {
        "GET" => GREEN,
        "DELETE" => RED,
        "POST" => Color::hex(0xd78013),
        "PUT" => BLUE,
        "PATCH" => ACCENT,
        _ => MUTED,
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum F {
    Url,
    Filter,
    Dialog,
    Extra,
    Find,
    Req(request::Field),
    Auto(automation::Field),
    Suites(crate::suites::Field),
    Protocol(crate::protocol::Field),
    Realtime(crate::realtime::Field),
    Env(environment::Field),
    Network(crate::network::Field),
    Resource(crate::resources::Field),
    Schema(crate::schema::Field),
    Cloud(crate::cloud::Field),
}
#[derive(Debug, Clone, PartialEq)]
pub enum A {
    Idle,
    Drag,
    ResizeSide,
    ResizeEvents,
    ResizeResponse,
    Window(u8),
    Focus(F),
    Req(request::Action),
    BindPath(String),
    Auto(automation::Action),
    Mock(crate::mock::Action),
    OpenRealtime(bool),
    Realtime(crate::realtime::Action),
    OpenProtocol(bool),
    Protocol(crate::protocol::Action),
    OpenSuites,
    Suites(crate::suites::Action),
    RunSuite(usize),
    ScheduleSuite(usize, u64),
    Env(environment::Action),
    Network(crate::network::Action),
    Resource(crate::resources::Action),
    Schema(crate::schema::Action),
    Completion(crate::completion::Action),
    Cloud(crate::cloud::Action),
    Resp(response::Action),
    Library(crate::library::Action),
    Palette(crate::palette::Action),
    ReleaseResponses,
    Reorder(usize, usize),
    Select(Vec<(String, A)>),
    Copy(String),
    AddRule(Rule),
    Expand,
    Panel,
    Nav(usize),
    SettingsPage(usize),
    Open(usize),
    Tab(usize),
    Close(usize),
    New,
    Save,
    SaveAs,
    Send,
    Run,
    Method(String),
    Page(usize),
    ChooseProject(usize),
    NewProject,
    Reload,
    RenameProject,
    Folder(String),
    NewFolder,
    DeleteRequest,
    Duplicate,
    Curl,
    Import,
    Export,
    History(usize),
    ClearHistory,
    NewScene,
    Scene(usize),
    Report(usize),
    PickEnv(String),
    Environments,
    Confirm,
    Dismiss,
    ClearJar,
    CopyCurl,
    Model(String),
    ToggleGlass,
    ResetLayout,
    ClearFilter,
    TogglePin(usize),
    ClearReports,
    CodeDraft,
    CloseDraft,
    CodeSent,
    Snippet(snippets::Action),
    Theme(theme::Mode),
    ToggleMotion,
}
pub struct Focus {
    pub field: F,
    pub editor: Editor,
    pub multi: bool,
    pub secret: bool,
    pub caret: (f32, f32),
}
#[derive(Default)]
pub struct Interact {
    pub design: crate::request::DesignState,
    pub completion: crate::completion::State,
    pub json_preview: Option<Box<Editor>>,
    pub hits: HitMap<A>,
    pub focus: Option<Focus>,
    pub pending: Option<(F, Option<(f32, f32)>)>,
    pub fields: Vec<F>,
    pub cursor: (f32, f32),
    pub hint: String,
    pub pressed: Option<A>,
    pub active: bool,
    pub timer: f32,
    pub motion: crate::motion::Motion,
    pub hit_clip: Option<Rect>,
}
pub struct Ui<'a, 'b> {
    pub f: &'a mut Frame<'b>,
    pub mouse: (f32, f32),
    pub clip: Rect,
    pub io: &'a mut Interact,
}
impl Ui<'_, '_> {
    pub fn layer(&mut self, clip: Rect, opacity: f32, draw: impl FnOnce(&mut Ui<'_, '_>)) {
        let old = self.io.hit_clip;
        self.io.hit_clip = Some(old.map_or(clip, |b| b.intersect(clip)));
        self.f.within(clip, |f| {
            f.with_opacity(opacity, |f| {
                let mut ui = Ui {
                    f,
                    io: self.io,
                    clip,
                    mouse: self.mouse,
                };
                draw(&mut ui);
            })
        });
        self.io.hit_clip = old;
    }
    pub fn slide(&mut self, key: &'static str, target: Rect) -> Rect {
        self.io.motion.slide(key, target)
    }
    pub fn fill(&mut self, area: Rect, c: Color, radius: f32) {
        self.f
            .rect_clipped(area, theme::surface(c), radius, self.clip)
    }
    pub fn border(&mut self, area: Rect, c: Color, radius: f32) {
        self.f.stroke_rounded(
            area.inset(0.5, 0.5),
            radius,
            StrokeStyle::new(1.),
            theme::rim(c),
            self.clip,
        )
    }
    pub fn line(&mut self, x: f32, y: f32, w: f32) {
        self.fill(r(x, y, w, 1.), LINE.alpha(0.75), 0.)
    }
    pub fn hover(&self, b: Rect) -> bool {
        self.clip.contains(self.mouse.0, self.mouse.1) && b.contains(self.mouse.0, self.mouse.1)
    }
    pub fn hit(&mut self, b: Rect, a: A) {
        let clip = self
            .io
            .hit_clip
            .map_or(self.clip, |c| self.clip.intersect(c));
        let hit = b.intersect(clip);
        if hit.w <= 0. || hit.h <= 0. {
            return;
        }
        // Give list rows, disclosure arrows and table controls a press response too.
        if b.h <= 66.
            && !matches!(
                a,
                A::Focus(_)
                    | A::Idle
                    | A::Drag
                    | A::ResizeSide
                    | A::ResizeResponse
                    | A::ResizeEvents
            )
        {
            let down = self
                .io
                .motion
                .depression(hit, self.io.pressed.as_ref() == Some(&a) && self.hover(b));
            if down > 0. {
                self.fill(hit.inset(1., 1.), ACCENT.alpha(0.082 * down), 8.);
            }
        }
        self.io.hits.push(hit, a)
    }
    pub fn width(&mut self, s: &str, size: f32) -> f32 {
        self.f.measure(FontKind::Ui, size, s)
    }
    fn label(&mut self, b: Rect, s: &str, size: f32, c: Color, bold: bool, style: u8) {
        let clip = self.clip.intersect(b);
        if clip.w <= 0. || clip.h <= 0. || s.is_empty() {
            return;
        }
        let mut t = s.split(['\r', '\n']).next().unwrap_or("");
        if t.len() > 4096 {
            t = &t[..t.floor_char_boundary(4096)]
        }
        let k = if style == 2 {
            FontKind::Mono
        } else {
            FontKind::Ui
        };
        let fx = Faux {
            weight: bold.then_some(600),
            ..Default::default()
        };
        let x = if style == 1 {
            b.x + ((b.w - self.f.measure_faux(k, fx, size, t)) * 0.5).max(0.)
        } else {
            b.x
        };
        let base = b.y + b.h * 0.5 + size * 0.348;
        self.f
            .text_faux(k, fx, size, x, base, t, theme::paint(c), clip);
    }
    pub fn text(&mut self, b: Rect, s: &str, size: f32, c: Color, bold: bool) {
        self.label(b, s, size, c, bold, 0)
    }
    pub fn center(&mut self, b: Rect, s: &str, size: f32, c: Color, bold: bool) {
        self.label(b, s, size, c, bold, 1)
    }
    pub fn mono(&mut self, b: Rect, s: &str, size: f32, c: Color, bold: bool) {
        self.label(b, s, size, c, bold, 2)
    }
    pub fn gradient(&mut self, b: Rect, rad: f32, top: Color, bottom: Color, angle: f32) {
        self.f.fill_gradient(
            b,
            rad,
            GradientShape::Linear(angle),
            &[
                ColorStop::new(theme::glass_top(top), 0.),
                ColorStop::new(theme::surface(bottom), 1.),
            ],
            self.clip,
        );
    }
    pub fn glass(&mut self, b: Rect, rad: f32) {
        let shadow = Color::hex(0x3c4185);
        let big = b.h > 65.;
        self.f.within(self.clip, |f| {
            f.shadow(
                b,
                rad,
                if big { 16. } else { 5. },
                if big { 4. } else { 1.8 },
                shadow.alpha(if big { 0.08 } else { 0.075 }),
                // A translucent panel also shows its shadow through the
                // material. Skipping an opaque inner cross leaves square
                // seams at the four corners, especially in the lower tint.
                None,
            )
        });
        self.gradient(
            b,
            rad,
            WHITE.alpha(if big { 0.84 } else { 0.96 }),
            Color::hex(0xf5f7ff).alpha(if big { 0.48 } else { 0.66 }),
            165.,
        );
        self.border(b, WHITE.alpha(0.93), rad);
        self.border(
            b.inset(-0.6, -0.6),
            Color::hex(0x7485bd).alpha(0.13),
            rad + 0.6,
        );
    }
    pub fn icon(&mut self, b: Rect, name: &str, c: Color) {
        self.f
            .within(self.clip, |f| icons::draw(f, name, b, theme::paint(c)))
    }
    pub fn tool(&mut self, b: Rect, name: &str, a: A, tip: &str) {
        let h = self.hover(b);
        let heat = self.io.motion.heat(b, h);
        if h {
            self.fill(b, ACCENT.alpha(0.105 * heat), 9.);
            self.io.hint = tip.into()
        }
        let down = self
            .io
            .motion
            .depression(b, h && self.io.pressed.as_ref() == Some(&a));
        let s = 17. + heat * 0.6 - down * 2.5;
        self.icon(
            b.inset((b.w - s) / 2., (b.h - s) / 2.),
            name,
            if h { ACCENT } else { MUTED },
        );
        self.hit(b, a);
    }
    pub fn button(&mut self, b: Rect, label: &str, icon: &str, primary: bool, a: A) {
        let h = self.hover(b);
        let rad = (b.h * 0.48).min(14.);
        let heat = self.io.motion.heat(b, h);
        let down = self
            .io
            .motion
            .depression(b, self.io.pressed.as_ref() == Some(&a));
        let area = b.inset(1.6 * down, 1.3 * down);
        if primary {
            self.f.within(self.clip, |f| {
                f.shadow(
                    area,
                    rad,
                    6.,
                    2.5,
                    ACCENT.alpha(0.26),
                    Some(f.covered(area, rad)),
                )
            });
            self.gradient(
                area,
                rad,
                Color::hex(0x9776ff).mix(Color::hex(0x8560f6), heat),
                Color::hex(0x6237dc),
                160.,
            );
            self.border(area.inset(0.6, 0.6), WHITE.alpha(0.33), rad - 0.6)
        } else {
            self.glass(area, rad);
            if h {
                self.fill(area, ACCENT.alpha(0.07 * heat), rad)
            }
        }
        let c = if primary {
            WHITE
        } else if h {
            ACCENT
        } else {
            INK
        };
        if icon.is_empty() {
            self.center(area, label, 13.4, c, true)
        } else {
            let w = self.width(label, 13.4);
            let x =
                area.x + ((area.w - w - if label.is_empty() { 16. } else { 23. }) * 0.5).max(2.);
            self.icon(r(x, area.y + (area.h - 16.) * 0.5, 16., 16.), icon, c);
            if !label.is_empty() {
                self.text(
                    r(x + 22., area.y, area.right() - x - 23., area.h),
                    label,
                    13.4,
                    c,
                    true,
                )
            }
        }
        self.hit(b, a)
    }
    pub fn input(
        &mut self,
        b: Rect,
        field: F,
        value: &str,
        placeholder: &str,
        multi: bool,
        masked: bool,
    ) {
        if b.w < 1. || b.h < 1. {
            return;
        }
        self.hit(b, A::Focus(field.clone()));
        self.io.fields.push(field.clone());
        let mut click = None;
        if self.io.pending.as_ref().is_some_and(|(k, _)| *k == field) {
            click = self.io.pending.take().and_then(|(_, p)| p);
            self.io.focus = Some(Focus {
                field: field.clone(),
                editor: Editor::new(value.to_owned()),
                multi,
                secret: masked,
                caret: (b.x, b.y),
            });
        }
        let focused = self.io.focus.as_ref().is_some_and(|v| v.field == field);
        let inner = b.inset(7., if multi { 6. } else { 0. });
        let sz = if field == F::Url {
            14.5
        } else if multi {
            13.
        } else {
            13.3
        };
        if focused {
            self.fill(b, WHITE.alpha(0.66), 7.);
            self.border(b, ACCENT.alpha(0.57), 7.);
            let ed = self.io.focus.as_mut().unwrap();
            self.f.within(self.clip, |f| {
                if let Some((x, y)) = click {
                    ed.editor.click(x, y, false);
                }
                ed.caret = ed.editor.draw(f, inner, sz, multi, masked, self.io.active);
            });
        }
        if value.is_empty()
            && !(focused
                && self
                    .io
                    .focus
                    .as_ref()
                    .is_some_and(|v| !v.editor.preedit.is_empty()))
        {
            let mut bx = inner;
            if multi {
                bx.h = 20.
            }
            self.text(bx, placeholder, sz, SOFT, false);
        } else if !focused {
            if masked {
                self.text(inner, "••••••••", sz, MUTED, false)
            } else if multi {
                let n = (inner.h / 20.).ceil().max(0.) as usize;
                for (i, line) in value.lines().take(n).enumerate() {
                    self.mono(
                        r(inner.x, inner.y + i as f32 * 20., inner.w, 20.).intersect(inner),
                        line,
                        sz,
                        INK,
                        false,
                    );
                }
            } else {
                self.text(inner, value, sz, INK, false)
            }
        }
    }
    pub fn scrollbar(&mut self, area: Rect, total: f32, offset: f32) {
        if total <= area.h || area.h < 20. {
            return;
        }
        let h = (area.h * area.h / total).max(18.);
        let y = area.y + (area.h - h) * (offset / (total - area.h)).clamp(0., 1.);
        self.fill(r(area.right() - 5., y, 3.5, h), MUTED.alpha(0.28), 2.);
    }
}
