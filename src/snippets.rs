//! Client code sheet. Only the active client is generated, and the copy action
//! always uses its original output, independently of preview clipping or wrapping.
mod preview;

use crate::ui::*;
use apikit_core::{
    Request, Vars,
    codegen::{self, CLIENTS},
};
use preview::Preview;
use winit::keyboard::NamedKey;

const ROW: f32 = 42.;
const PAD: f32 = 22.;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Select(usize),
    Wrap,
    Copy,
    Page(i8),
}

#[derive(Default)]
pub struct State {
    request: Request,
    vars: Vars,
    sent: bool,
    selected: usize,
    code: String,
    warnings: Vec<String>,
    error: String,
    wrap: bool,
    preview: Preview,
    list: Rect,
    list_offset: f32,
    reveal: bool,
    viewport: Rect,
    scroll_x: f32,
    scroll_y: f32,
}

impl State {
    #[cfg(test)]
    pub(crate) fn preview_text(&self) -> &str {
        &self.code
    }
    pub fn open(&mut self, request: &Request, vars: Vars, from_sent: bool) {
        self.request = codegen::public_request(request);
        self.request.name.clone_from(&request.name);
        self.vars = vars;
        self.sent = from_sent;
        self.reveal = true;
        self.generate();
    }

    // Do not keep a second request snapshot alive after closing the sheet.
    pub fn clear(&mut self) {
        *self = Self {
            selected: self.selected,
            wrap: self.wrap,
            ..Self::default()
        };
    }

    fn generate(&mut self) {
        self.scroll_x = 0.;
        self.scroll_y = 0.;
        self.preview = Preview::default();
        self.code = String::new();
        self.warnings.clear();
        self.error.clear();
        match codegen::generate(&self.request, &self.vars, self.selected) {
            Ok(snippet) => {
                self.code = snippet.code;
                self.warnings = snippet.warnings;
            }
            Err(msg) => self.error = msg,
        }
    }

    pub fn apply(&mut self, action: Action) -> Result<Option<String>, String> {
        match action {
            Action::Select(i) if i < CLIENTS.len() && i != self.selected => {
                self.selected = i;
                self.reveal = true;
                self.generate();
            }
            Action::Select(_) => {}
            Action::Page(by) => self.scroll_y += self.viewport.h * by as f32 * 0.85,
            Action::Wrap => {
                self.wrap = !self.wrap;
                self.scroll_x = 0.;
            }
            Action::Copy => {
                if self.code.is_empty() {
                    return Err("当前没有可复制的代码".into());
                }
                arboard::Clipboard::new()
                    .and_then(|mut cb| cb.set_text(self.code.as_str()))
                    .map_err(|_| "无法写入剪贴板".to_owned())?;
                return Ok(Some(format!(
                    "已复制 {} 代码",
                    CLIENTS[self.selected].language
                )));
            }
        }
        Ok(None)
    }

    pub fn key(&self, key: Option<NamedKey>) -> Option<Action> {
        Some(match key? {
            NamedKey::ArrowUp => Action::Select(self.selected.saturating_sub(1)),
            NamedKey::ArrowDown => Action::Select((self.selected + 1).min(CLIENTS.len() - 1)),
            NamedKey::PageUp => Action::Page(-1),
            NamedKey::PageDown => Action::Page(1),
            _ => return None,
        })
    }

    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        if self.list.contains(x, y) {
            self.list_offset += dy;
        } else if self.viewport.contains(x, y) {
            self.scroll_x += dx;
            self.scroll_y += dy;
        }
    }
}

fn badge(lang: &str) -> (&'static str, Color) {
    match lang {
        "cURL" => (">_", MUTED),
        "Python" => ("Py", BLUE),
        "JavaScript" => ("JS", method_color("POST")),
        "Node.js" => ("N", GREEN),
        "Go" => ("Go", BLUE),
        "Java" => ("J", RED),
        "C#" => ("C#", ACCENT),
        "Swift" => ("S", RED),
        "PHP" => ("php", BLUE),
        "Rust" => ("Rs", method_color("POST")),
        "Kotlin" => ("K", ACCENT),
        "Ruby" => ("Rb", RED),
        _ => ("{}", MUTED),
    }
}

fn header(u: &mut Ui<'_, '_>, a: Rect, state: &State) {
    let x = a.x + PAD;
    let y = a.y + 18.;
    u.fill(r(x, y, 34., 34.), ACCENT.alpha(0.1), 11.);
    u.icon(r(x + 6., y + 6., 22., 22.), "code", ACCENT);
    u.text(r(x + 45., y, 100., 34.), "生成代码", 17., INK, true);
    u.fill(r(x + 132., y + 8., 1., 18.), MUTED.alpha(0.22), 0.);
    let method = &state.request.method;
    let color = method_color(method);
    let method_box = r(
        x + 148.,
        y + 5.,
        (u.width(method, 12.) + 19.).clamp(49., 94.),
        24.,
    );
    u.fill(method_box, color.alpha(0.1), 8.);
    u.center(method_box, method, 12., color, true);
    let close = r(a.right() - PAD - 30., y + 2., 30., 30.);
    let right = close.x - 120.;
    let req_x = method_box.right() + 9.;
    let name = if state.request.name.trim().is_empty() {
        if state.sent {
            "请求示例"
        } else {
            "快捷请求"
        }
    } else {
        &state.request.name
    };
    u.text(
        r(req_x, y, (right - req_x - 8.).max(0.), 34.),
        name,
        13.2,
        MUTED,
        true,
    );
    let (icon, note) = if state.sent {
        ("history", "上次发送内容")
    } else {
        ("edit", "当前编辑内容")
    };
    u.icon(r(right, y + 9., 16., 16.), icon, MUTED);
    u.text(r(right + 22., y, 92., 34.), note, 12.5, MUTED, false);
    u.tool(close, "close", A::Dismiss, "关闭");
}

fn clients(u: &mut Ui<'_, '_>, a: Rect, state: &mut State) {
    let prev = u.clip;
    u.fill(a, WHITE.alpha(0.56), 14.);
    u.border(a, LINE, 14.);
    u.text(
        r(a.x + 15., a.y + 2., a.w - 60., 38.),
        "语言与客户端",
        13.,
        MUTED,
        true,
    );
    u.center(
        r(a.right() - 40., a.y + 2., 31., 38.),
        &CLIENTS.len().to_string(),
        12.,
        SOFT,
        false,
    );
    let list = r(a.x + 3., a.y + 41., a.w - 6., a.h - 48.);
    state.reveal |= state.list.h != list.h;
    state.list = list;
    let total = CLIENTS.len() as f32 * ROW;
    if state.reveal {
        let top = state.selected as f32 * ROW;
        state.list_offset = state.list_offset.min(top).max(top + ROW - list.h);
        state.reveal = false;
    }
    state.list_offset = state.list_offset.clamp(0., (total - list.h).max(0.));
    u.clip = prev.intersect(list);
    // Animate in list coordinates so wheel movement does not trail the viewport.
    let mut highlight = u.slide(
        "snippet",
        r(4., state.selected as f32 * ROW + 1., list.w - 9., ROW - 2.),
    );
    highlight.x += list.x;
    highlight.y += list.y - state.list_offset;
    u.fill(highlight, ACCENT.alpha(0.12), 10.);
    for (i, c) in CLIENTS.iter().enumerate() {
        let y = list.y + ROW * i as f32 - state.list_offset;
        let b = r(list.x + 4., y + 1., list.w - 9., ROW - 2.);
        if b.bottom() <= list.y || y >= list.bottom() {
            continue;
        }
        let selected = state.selected == i;
        if !selected && u.hover(b) {
            let heat = u.io.motion.heat(b, true);
            u.fill(b, ACCENT.alpha(0.05 * heat), 10.);
        }
        let (label, tint) = badge(c.language);
        let tag = r(b.x + 9., b.y + 7., 26., 26.);
        u.fill(tag, tint.alpha(0.11), 8.);
        u.center(
            tag,
            label,
            if label.len() > 2 { 10.5 } else { 12. },
            tint,
            true,
        );
        let x = tag.right() + 10.;
        u.text(
            r(x, b.y + 2., b.w - 69., 19.),
            c.language,
            13.,
            if selected { ACCENT } else { INK },
            true,
        );
        u.text(
            r(x, b.y + 20., b.w - 69., 16.),
            c.library,
            11.6,
            MUTED,
            false,
        );
        if selected {
            u.icon(r(b.right() - 25., b.y + 12., 16., 16.), "check", ACCENT);
        }
        u.hit(b, A::Snippet(Action::Select(i)));
    }
    u.scrollbar(list, total, state.list_offset);
    u.clip = prev;
}

fn toolbar(u: &mut Ui<'_, '_>, area: Rect, state: &State) {
    let c = &CLIENTS[state.selected];
    let x = area.x + 16.;
    let y = area.y + 4.;
    let name = format!("request.{}", c.extension);
    let file = r(x + 22., y, (u.width(&name, 13.) + 8.).min(152.), 36.);
    u.icon(r(x, y + 10., 16., 16.), "file", MUTED);
    u.text(file, &name, 13., INK, true);
    u.text(
        r(
            file.right() + 4.,
            y,
            area.right() - file.right() - 134.,
            36.,
        ),
        c.library,
        12.5,
        MUTED,
        false,
    );
    if !state.code.is_empty() {
        let wrap = r(area.right() - 112., y + 4., 98., 28.);
        if u.hover(wrap) {
            u.fill(wrap, ACCENT.alpha(0.07), 8.);
        }
        let check = r(wrap.x + 8., wrap.y + 7., 14., 14.);
        if state.wrap {
            u.fill(check, ACCENT, 4.);
            u.icon(check.inset(1., 1.), "check", WHITE);
        } else {
            u.border(check, MUTED.alpha(0.62), 4.);
        }
        u.text(
            r(wrap.x + 29., wrap.y, 68., wrap.h),
            "自动换行",
            12.5,
            MUTED,
            false,
        );
        u.hit(wrap, A::Snippet(Action::Wrap));
    }
    u.line(area.x + 1., area.y + 43., area.w - 2.);
}

fn footer(u: &mut Ui<'_, '_>, a: Rect, state: &State, banner: &str) {
    let button = r(a.right() - PAD - 117., a.bottom() - 54., 117., 35.);
    let note = r(
        a.x + PAD + 22.,
        button.y,
        button.x - a.x - PAD - 138.,
        button.h,
    );
    let (icon, msg, color) = if !banner.is_empty() {
        ("alert", banner, RED)
    } else if state.preview.clipped {
        ("info", "仅显示部分代码，复制时会包含完整内容。", MUTED)
    } else {
        (
            "lock",
            "仅在本机生成。运行前请核对目标地址和请求内容。",
            MUTED,
        )
    };
    u.icon(r(note.x - 22., button.y + 9., 16., 16.), icon, color);
    u.text(note, msg, 12.5, color, false);
    if state.code.is_empty() {
        u.button(button, "关闭", "", false, A::Dismiss);
    } else {
        let shortcut = if cfg!(target_os = "macos") {
            "⌘ C"
        } else {
            "Ctrl + C"
        };
        let width = u.width(shortcut, 12.) + 16.;
        let cap = r(button.x - width - 12., button.y + 6., width, 23.);
        u.fill(cap, WHITE.alpha(0.55), 6.);
        u.border(cap, LINE, 6.);
        u.center(cap, shortcut, 12., MUTED, false);
        u.button(button, "复制代码", "copy", true, A::Snippet(Action::Copy));
    }
}

pub fn draw(u: &mut Ui<'_, '_>, area: Rect, state: &mut State, banner: &str) {
    header(u, area, state);
    let list = r(
        area.x + PAD,
        area.y + 70.,
        if area.w < 960. { 193. } else { 212. },
        area.h - 140.,
    );
    clients(u, list, state);
    let right = r(
        list.right() + 14.,
        list.y,
        area.right() - list.right() - PAD - 14.,
        list.h,
    );
    u.fill(right, WHITE.alpha(0.93), 14.);
    u.border(right, LINE, 14.);
    toolbar(u, right, state);
    let mut code = r(right.x + 4., right.y + 52., right.w - 8., right.h - 62.);
    if !state.error.is_empty() {
        let y = code.y + code.h * 0.5;
        u.icon(
            r(code.x + (code.w - 30.) * 0.5, y - 53., 30., 30.),
            "alert",
            SOFT,
        );
        u.center(
            r(code.x, y - 15., code.w, 28.),
            "无法生成代码",
            15.,
            INK,
            true,
        );
        for (i, line) in folio_cpui::wrap_text(&state.error, code.w - 56., |s| u.width(s, 13.))
            .iter()
            .take(4)
            .enumerate()
        {
            u.center(
                r(code.x + 28., y + 19. + i as f32 * 21., code.w - 56., 21.),
                line,
                13.,
                MUTED,
                false,
            );
        }
    } else {
        if !state.warnings.is_empty() {
            let lines: Vec<_> = state
                .warnings
                .iter()
                .flat_map(|w| folio_cpui::wrap_text(w, code.w - 72., |s| u.width(s, 12.3)))
                .collect();
            let bar = r(
                code.x + 8.,
                code.y + 2.,
                code.w - 16.,
                lines.len() as f32 * 20. + 14.,
            );
            let tint = method_color("POST");
            u.fill(bar, tint.alpha(0.08), 10.);
            u.icon(r(bar.x + 10., bar.y + 9., 16., 16.), "info", tint);
            for (i, line) in lines.iter().enumerate() {
                u.text(
                    r(bar.x + 34., bar.y + 7. + i as f32 * 20., bar.w - 44., 20.),
                    line,
                    12.3,
                    MUTED,
                    false,
                );
            }
            code.y += bar.h + 14.;
            code.h -= bar.h + 14.;
        }
        state.viewport = code;
        let visible = u.io.motion.show(crate::motion::Part::Code);
        u.f.with_opacity(visible, |f| {
            let mut content = Ui {
                f,
                mouse: u.mouse,
                clip: u.clip,
                io: u.io,
            };
            state.preview.paint(
                &mut content,
                code,
                &state.code,
                state.wrap,
                &mut state.scroll_x,
                &mut state.scroll_y,
            );
        });
    }
    footer(u, area, state, banner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_render::Renderer;

    #[test]
    fn changing_client_keeps_the_saved_source_until_closed() {
        let mut request = Request::new();
        request.url = "https://example.test/items?tag=red&tag=green".into();
        let mut state = State::default();
        state.open(&request, Vars::new(), true);
        let first = state.code.clone();
        request.url.clear();
        state
            .apply(state.key(Some(NamedKey::ArrowDown)).unwrap())
            .unwrap();
        assert_ne!(first, state.code);
        assert!(state.code.contains("tag=red&tag=green"));
        assert!(state.sent);
        state.apply(Action::Wrap).unwrap();
        state.clear();
        assert!(state.code.is_empty() && state.request.url.is_empty());
        assert!(state.wrap && state.selected == 1);
        state.open(&request, Vars::new(), false);
        assert!(!state.sent && !state.error.is_empty());
        assert!(state.code.is_empty());
        assert!(state.apply(Action::Copy).is_err());
    }

    #[test]
    fn high_dpi_sheet_clips_targets_and_keeps_both_scroll_areas_independent() {
        let mut request = Request::new();
        request.url = "https://example.test/items".into();
        let mut state = State::default();
        state.open(&request, Vars::new(), true);
        let mut renderer = Renderer::offscreen(980., 660., 1.5, WHITE, None, None).unwrap();
        let mut io = Interact::default();
        let mut render = |state: &mut State, io: &mut Interact| {
            renderer.invalidate();
            assert!(renderer.draw(|f| {
                let clip = f.bounds();
                let mut ui = Ui {
                    f,
                    clip,
                    mouse: (-1., -1.),
                    io,
                };
                ui.io.hits.clear();
                draw(&mut ui, clip.inset(24., 24.), state, "");
            }));
        };
        render(&mut state, &mut io);
        assert!(io.hits.rect_of(&A::Snippet(Action::Copy)).is_some());
        assert!(io.hits.rect_of(&A::Snippet(Action::Select(0))).is_some());
        let last = CLIENTS.len() - 1;
        state.apply(Action::Select(last)).unwrap();
        render(&mut state, &mut io);
        let b = io.hits.rect_of(&A::Snippet(Action::Select(last))).unwrap();
        assert!(b.h > 30. && b.bottom() <= state.list.bottom());
        let offset = state.list_offset;
        state.wheel(state.viewport.x + 1., state.viewport.y + 1., 15., 23.);
        assert_eq!(state.list_offset, offset);
        assert_eq!((state.scroll_x, state.scroll_y), (15., 23.));
        state.wheel(state.list.x + 1., state.list.y + 1., 0., -10.);
        assert_eq!(state.list_offset, offset - 10.);
    }
}
