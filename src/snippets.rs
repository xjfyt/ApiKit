//! Inline client examples. Only the active client is generated, and the copy action
//! always uses its original output, independently of preview clipping or wrapping.
mod inline;
mod preview;
pub use inline::draw as draw_inline;

use crate::ui::*;
use apikit_core::{
    Request, Vars,
    codegen::{self, CLIENTS},
};
pub(crate) use preview::Preview;
pub(crate) use preview::colors;
use winit::keyboard::NamedKey;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Select(usize),
    Wrap,
    Copy,
    Page(i8),
    ScrollTabs(i8),
}

#[derive(Default)]
pub struct State {
    request: Request,
    vars: Vars,
    pub stale: bool,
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
    #[cfg(test)]
    pub fn snapshot(request: &Request, vars: Vars) -> Self {
        Self::from_public(codegen::public_request(request), vars)
    }

    pub fn from_public(request: Request, vars: Vars) -> Self {
        Self {
            request,
            vars,
            reveal: true,
            ..Self::default()
        }
    }

    pub fn inherit_preferences(&mut self, previous: &Self) {
        self.selected = previous.selected;
        self.wrap = previous.wrap;
    }

    // Generate only once the response tab is actually displayed.
    pub fn ensure_generated(&mut self) {
        if self.error.is_empty() && self.code.is_empty() {
            self.generate();
        }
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
            Action::ScrollTabs(by) => self.list_offset += self.list.w * 0.70 * by as f32,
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
                    match CLIENTS[self.selected].language {
                        "Shell" => CLIENTS[self.selected].library,
                        name => name,
                    }
                )));
            }
        }
        Ok(None)
    }
}

pub fn draft(ui: &mut Ui<'_, '_>, area: Rect, state: &mut State, sent: bool) {
    let old = ui.clip;
    ui.clip = old.intersect(area);
    let y = area.y + 4. + 6. * (1. - ui.io.motion.show(crate::motion::Part::Response));
    let b = r(area.x + 15., y, area.w - 30., 36.);
    ui.icon(r(b.x + 3., b.y + 9., 18., 18.), "code", ACCENT);
    ui.text(r(b.x + 28., b.y, 75., b.h), "草稿代码", 14., INK, true);
    ui.text(
        r(b.x + 103., b.y, b.w - 310., b.h),
        "随编辑更新 · 仅在本机生成",
        12.5,
        MUTED,
        false,
    );
    if sent {
        let button = r(b.right() - 169., y + 3., 100., 30.);
        if ui.hover(button) {
            ui.fill(button, PALE, 8.);
        }
        ui.icon(r(button.x + 9., button.y + 7., 16., 16.), "history", ACCENT);
        ui.text(
            r(button.x + 31., button.y, 65., button.h),
            "上次发送",
            12.6,
            ACCENT,
            true,
        );
        ui.hit(button, A::CodeSent);
    }
    ui.tool(
        r(b.right() - 63., y + 3., 30., 30.),
        "expand",
        A::Expand,
        "展开 / 恢复代码区",
    );
    ui.tool(
        r(b.right() - 30., y + 3., 30., 30.),
        "close",
        A::CloseDraft,
        "返回响应",
    );
    draw_inline(
        ui,
        r(b.x, b.bottom() + 3., b.w, area.bottom() - b.bottom() - 11.),
        state,
    );
    ui.clip = old;
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_render::Renderer;

    #[test]
    fn changing_clients_and_soft_wrap_keep_the_saved_source() {
        let mut request = Request::new();
        request.url = "https://example.test/items?tag=red&tag=green".into();
        let mut state = State::snapshot(&request, Vars::new());
        assert!(state.code.is_empty());
        state.ensure_generated();
        let first = state.code.clone();
        request.url.clear();
        state
            .apply(state.inline_key(Some(NamedKey::ArrowRight)).unwrap())
            .unwrap();
        assert_ne!(first, state.code);
        assert!(state.code.contains("tag=red&tag=green"));
        let plain = state.code.clone();
        state.apply(Action::Wrap).unwrap();
        assert_eq!(state.code, plain);
        let mut empty = State::snapshot(&request, Vars::new());
        empty.inherit_preferences(&state);
        empty.ensure_generated();
        assert!(empty.wrap && empty.selected == 1 && !empty.error.is_empty());
        assert!(empty.code.is_empty() && empty.apply(Action::Copy).is_err());
    }

    #[test]
    fn high_dpi_inline_tabs_and_code_scroll_independently() {
        let mut req = Request::new();
        req.url = "https://example.test/items".into();
        let mut state = State::snapshot(&req, Vars::new());
        let mut renderer = Renderer::offscreen(680., 259., 1.5, WHITE, None, None).unwrap();
        let mut io = Interact::default();
        let mut render = |s: &mut State, io: &mut Interact| {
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
                draft(&mut ui, clip, s, true);
            }));
        };
        render(&mut state, &mut io);
        assert!(io.hits.rect_of(&A::Snippet(Action::Copy)).is_some());
        assert!(
            io.hits
                .rect_of(&A::Snippet(Action::ScrollTabs(1)))
                .is_some()
        );
        for i in 0..CLIENTS.len() {
            state.apply(Action::Select(i)).unwrap();
            render(&mut state, &mut io);
            let action = A::Snippet(Action::Select(i));
            let b = io.hits.rect_of(&action).unwrap();
            assert!(b.h >= 20. && b.right() <= state.list.right());
            assert_eq!(io.hits.at(b.x + b.w * 0.5, b.y + b.h * 0.5), Some(&action));
        }
        state.apply(Action::Select(11)).unwrap();
        render(&mut state, &mut io);
        let offset = state.list_offset;
        assert!(offset > 0.);
        assert!(state.inline_wheel(state.viewport.x + 2., state.viewport.y + 2., 15., 23.));
        assert_eq!(state.list_offset, offset);
        assert_eq!((state.scroll_x, state.scroll_y), (15., 23.));
        state.inline_wheel(state.list.x + 2., state.list.y + 2., 0., -10.);
        assert_eq!(state.list_offset, offset - 10.);
    }
}
