use crate::{
    automation, dialogs, request, response, sidepages,
    ui::*,
    workbench::{Popup, Work},
};
use crate::{motion::Part, theme};
use folio_cpui::{TextBasis, box_, hstack, render};
use folio_render::{ColorStop, FontKind, Frame, GradientShape};
use std::sync::OnceLock;
const TITLE_HEIGHT: f32 = 42.;

pub fn logo() -> &'static (Vec<u8>, u32, u32) {
    static LOGO: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    LOGO.get_or_init(|| {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!(
            "../assets/toolbar.png"
        )));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().expect("bundled logo");
        let mut buf = vec![0; reader.output_buffer_size().expect("icon size")];
        let info = reader.next_frame(&mut buf).expect("png");
        (buf, info.width, info.height)
    })
}

pub fn paint(frame: &mut Frame<'_>, io: &mut Interact, w: &mut Work) {
    io.motion.begin(w.motion);
    let dark = if w.theme.dark(w.system_dark) { 1. } else { 0. };
    let tint = io.motion.slide("appearance", r(dark, 0., 0., 0.)).x;
    let _theme = theme::enter(tint);
    let bounds = frame.bounds();
    let (ww, hh) = (bounds.w, bounds.h);
    io.hits.clear();
    io.fields.clear();
    io.hint.clear();
    let mouse = io.cursor;
    let mut u = Ui {
        f: frame,
        mouse: if w.popup.is_some() || w.modal.is_some() {
            (-100., -100.)
        } else {
            mouse
        },
        clip: bounds,
        io,
    };
    let layer = if cfg!(target_os = "macos") && w.glass {
        0.68 + tint * 0.20
    } else {
        1.
    };
    if w.glass {
        u.f.fill_gradient(
            bounds,
            0.,
            GradientShape::Linear(134.),
            &[
                ColorStop::new(theme::paint(Color::hex(0xd5c8ff)).alpha(layer), 0.),
                ColorStop::new(theme::paint(Color::hex(0xd2e2ff)).alpha(layer), 0.36),
                ColorStop::new(theme::paint(Color::hex(0xcdf4ff)).alpha(layer), 0.72),
                ColorStop::new(theme::paint(Color::hex(0xf5dafe)).alpha(layer), 1.),
            ],
            bounds,
        );
    } else {
        u.fill(bounds, Color::hex(0xeff1f7), 0.)
    }
    top(&mut u, w, ww);
    let width = w.sidebar.min(ww - 799.);
    let reveal = u
        .slide(
            "sidebar-reveal",
            r(if w.hidden { 0. } else { 1. }, 0., 0., 0.),
        )
        .x;
    let side = if w.nav == 3 {
        (ww * 0.20).clamp(220., 254.).round()
    } else if matches!(w.nav, 0 | 1 | 4) {
        (width * reveal).round()
    } else {
        0.
    };
    let need_tree = side > 0.;
    let m = u.f.metrics(FontKind::Ui, 13.);
    let parts = render(
        u.f,
        TextBasis {
            ui_size: 13.,
            x_height: m.x_height,
            cap_height: m.cap_height,
        },
        r(0., TITLE_HEIGHT, ww - 11., hh - TITLE_HEIGHT - 11.),
        hstack()
            .w_full()
            .h_full()
            .items_stretch()
            .child(box_().w(78.).flex_shrink(0.).hit("nav"))
            .child(box_().w(side).flex_shrink(0.).hit("tree"))
            .child(box_().flex_1().hit("content")),
    );
    let nav = parts
        .rect_of(&"nav")
        .unwrap_or(r(0., TITLE_HEIGHT, 78., hh - TITLE_HEIGHT - 11.));
    let mut content = parts.rect_of(&"content").unwrap_or(r(
        78. + side,
        TITLE_HEIGHT,
        ww - 89. - side,
        hh - TITLE_HEIGHT - 11.,
    ));
    let entering = (1. - u.io.motion.show(Part::Page)) * 7.;
    content.y += entering;
    content.h -= entering;
    w.content = content;
    rail(&mut u, w, nav);
    if w.nav == 3 {
        w.tree_area = Rect::default();
        let card = r(nav.right(), nav.y, side - 10., nav.h);
        u.glass(card, 20.);
        let clip = card.inset(1., 1.);
        u.layer(clip, 1., |ui| sidepages::settings_sidebar(ui, clip, w));
    } else if let Some(tr) = parts.rect_of(&"tree").filter(|_| need_tree) {
        let card = r(tr.right() - width, tr.y, width - 10., tr.h);
        if reveal < 1. {
            u.layer(tr, reveal, |draw| sidebar(draw, w, card));
            w.tree_area = w.tree_area.intersect(tr);
        } else {
            sidebar(&mut u, w, card);
        }
        let grip = r(tr.right() - 9., tr.y + 5., 8., tr.h - 10.);
        if u.hover(grip) {
            u.fill(grip.inset(3., 14.), ACCENT.alpha(0.5), 1.)
        }
        u.hit(grip, A::ResizeSide)
    } else {
        w.tree_area = Rect::default()
    }
    // The work area is nearly opaque. Paint one layer instead of compositing
    // a full gradient underneath two more full-size translucent rectangles.
    u.f.shadow(
        content,
        20.,
        16.,
        4.,
        Color::hex(0x3c4185).alpha(0.08),
        Some(u.f.covered(content, 20.)),
    );
    u.fill(content, WHITE.alpha(if w.glass { 0.965 } else { 1. }), 20.);
    u.border(content, WHITE.alpha(0.80), 20.);
    let inner = content.inset(1., 1.);
    let body = r(inner.x, inner.y, inner.w, inner.h - 33.);
    u.clip = body;
    w.tab_area = Rect::default();
    w.req_area = Rect::default();
    w.resp_area = Rect::default();
    match w.nav {
        0 if w.realtime.open => crate::realtime::draw(&mut u, body, w),
        0 if w.protocol.open => crate::protocol::draw(&mut u, body, w),
        0 => workspace(&mut u, w, body),
        1 if w.suites.open => crate::suites::draw(&mut u, body, w),
        1 => automation::draw(
            &mut u,
            body,
            &mut w.auto,
            &w.projects[w.project],
            w.running.is_some(),
        ),
        4 => crate::resources::workspace(&mut u, body, w),
        5 => crate::projects::draw(&mut u, body, w),
        crate::mock::PAGE => crate::mock::draw(&mut u, body, w),
        _ => sidepages::draw(&mut u, body, w),
    }
    u.clip = bounds;
    footer(&mut u, w, r(inner.x, body.bottom(), inner.w, 33.));
    if w.modal.is_some() {
        if w.popup.is_none() {
            u.mouse = mouse
        }
        let progress = u.io.motion.show(Part::Sheet);
        u.layer(bounds, 0.35 + 0.65 * progress, |sheet| {
            dialogs::draw(sheet, w)
        });
        u.clip = bounds;
    }
    u.mouse = mouse;
    crate::completion::draw(&mut u, w);
    if let Some(menu) = w.popup.as_mut() {
        let progress = u.io.motion.show(Part::Popup);
        u.layer(bounds, 0.40 + 0.60 * progress, |popover| {
            popup(popover, menu)
        });
    }
    if let Some((s, t)) = &w.toast
        && t.elapsed().as_secs_f32() < 2.65
    {
        let width = (u.width(s, 13.) + 44.).min(ww - 80.);
        let opacity = u.io.motion.toast_opacity(t.elapsed().as_secs_f32());
        let b = r(
            (ww - width) * 0.5,
            hh - 93. + (1. - opacity) * 10.,
            width,
            38.,
        );
        u.fill(b, INK.alpha(0.93 * opacity), 16.);
        u.center(b.inset(12., 0.), s, 13., WHITE.alpha(opacity), false)
    } else if !u.io.hint.is_empty()
        && u.io.timer >= 0.45
        && w.popup.is_none()
        && u.io.pressed.is_none()
    {
        let s = u.io.hint.clone();
        let width = (u.width(&s, 12.) + 20.).min(ww - 50.);
        let b = r(
            (mouse.0 - 8.).min(ww - width - 9.).max(4.),
            if mouse.1 < hh - 59. {
                mouse.1 + 19.
            } else {
                mouse.1 - 36.
            },
            width,
            27.,
        );
        u.fill(b, INK.alpha(0.92), 8.);
        u.center(b, &s, 12., WHITE, false);
    }
    if !io.fields.contains(&F::Req(request::Field::Body)) {
        io.json_preview = None;
    }
}
fn top(u: &mut Ui, w: &Work, width: f32) {
    u.hit(r(0., 0., width, TITLE_HEIGHT), A::Drag);
    let x = if cfg!(target_os = "macos") { 86. } else { 14. };
    let home = r(x, 6., 88., 30.);
    if w.nav == 5 || u.hover(home) {
        u.fill(home, WHITE.alpha(0.65), 12.);
    }
    let color = if w.nav == 5 { ACCENT } else { MUTED };
    u.icon(r(x + 7., 12.5, 17., 17.), "home", color);
    u.text(
        r(x + 30., 0., 56., TITLE_HEIGHT),
        "主窗口",
        13.6,
        color,
        w.nav == 5,
    );
    u.hit(home, A::Nav(5));
    u.fill(r(x + 94., 13., 1., 16.), MUTED.alpha(0.24), 0.);
    let pw = (u.width(&w.p().name, 14.) + 62.).clamp(112., 224.);
    let p = r(x + 103., 6., pw, 30.);
    u.fill(
        p,
        WHITE.alpha(if u.hover(p) {
            0.88
        } else if w.nav == 5 {
            0.28
        } else {
            0.67
        }),
        12.,
    );
    u.border(p, WHITE.alpha(0.65), 12.);
    u.icon(r(p.x + 7., 13., 16., 16.), "box", ACCENT);
    u.text(
        r(p.x + 30., p.y, p.w - 54., p.h),
        &w.p().name,
        14.,
        INK,
        true,
    );
    u.icon(r(p.right() - 20., 14.5, 13., 13.), "down", MUTED);
    let mut projects: Vec<_> = w
        .projects
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), A::ChooseProject(i)))
        .collect();
    projects.extend([
        ("＋  新建项目".into(), A::NewProject),
        ("导入项目…".into(), A::Import),
        ("从本机重新载入".into(), A::Reload),
    ]);
    u.hit(p, A::Select(projects));
    let right = if cfg!(windows) {
        width - 145.
    } else {
        width - 17.
    };
    if cfg!(windows) {
        for (i, icon) in ["minus", "maximize", "close"].iter().enumerate() {
            u.tool(
                r(right + 9. + i as f32 * 43., 4., 41., 34.),
                icon,
                A::Window(i as u8),
                ["最小化", "最大化", "关闭"][i],
            )
        }
    }
    let env = r(right - 182., 6., 182., 30.);
    u.glass(env, 14.);
    if u.hover(env) {
        u.fill(env, ACCENT.alpha(0.04), 14.)
    }
    u.icon(r(env.x + 12., 13., 16., 16.), "globe", ACCENT);
    let label = w
        .p()
        .environments
        .iter()
        .find(|e| e.id == w.p().active_env)
        .map(|e| e.name.as_str())
        .unwrap_or("选择环境");
    u.text(r(env.x + 35., env.y, 89., env.h), label, 13.3, INK, true);
    u.icon(r(env.right() - 60., 14.5, 13., 13.), "down", MUTED);
    u.fill(r(env.right() - 39., 13., 1., 16.), LINE, 0.);
    let mut items: Vec<_> = w
        .p()
        .environments
        .iter()
        .map(|e| (e.name.clone(), A::PickEnv(e.id.clone())))
        .collect();
    items.push(("管理环境…".into(), A::Environments));
    u.hit(env, A::Select(items));
    u.tool(
        r(env.right() - 34., 7., 28., 28.),
        "sliders",
        A::Environments,
        "管理环境",
    );
    let b = r(env.x - 125., 6., 115., 30.);
    u.button(b, "导入 cURL", "terminal", false, A::Curl);
    let mut end = b.x - 10.;
    if end - p.right() > 158. {
        end -= 101.;
        u.button(r(end, 6., 101., 30.), "快捷请求", "bolt", false, A::New);
        end -= 10.;
    }
    let gap = end - p.right() - 12.;
    let action = A::Palette(crate::palette::Action::Open);
    let key = if cfg!(target_os = "macos") {
        "⌘ K"
    } else {
        "Ctrl K"
    };
    if gap >= 184. {
        let win = width;
        let width = (gap - 14.).clamp(160., 274.);
        let x = ((win - width) * 0.5).clamp(p.right() + 12., end - width);
        let search = r(x, 6., width, 30.);
        let hot = u.hover(search);
        u.fill(search, WHITE.alpha(if hot { 0.82 } else { 0.47 }), 14.);
        u.border(
            search,
            if hot {
                ACCENT.alpha(0.3)
            } else {
                WHITE.alpha(0.58)
            },
            14.,
        );
        u.icon(
            r(x + 11., 13.5, 15., 15.),
            "search",
            if hot { ACCENT } else { MUTED },
        );
        u.text(
            r(x + 33., 6., width - 88., 30.),
            "搜索与命令",
            12.8,
            MUTED,
            false,
        );
        let shortcut = r(search.right() - 51., 11., 43., 20.);
        u.fill(shortcut, WHITE.alpha(0.72), 7.);
        u.center(shortcut, key, 11.3, MUTED, true);
        u.hit(search, action);
    } else {
        u.tool(
            r(end - 30., 6., 30., 30.),
            "search",
            action,
            &format!("搜索与命令  {key}"),
        );
    }
}
fn rail(u: &mut Ui, w: &Work, area: Rect) {
    let b = area.inset(7., 0.);
    u.glass(b, 24.);
    let global = w.nav == 3 && crate::sidepages::app_settings(w.settings_page);
    let slots = [
        ("api", "接口管理", A::Nav(0), w.nav == 0),
        ("automation", "自动化测试", A::Nav(1), w.nav == 1),
        ("book", "项目文档", A::Nav(4), w.nav == 4),
        ("history", "请求历史", A::Nav(2), w.nav == 2),
        (
            "server",
            "本地 Mock",
            A::Nav(crate::mock::PAGE),
            w.nav == crate::mock::PAGE,
        ),
        ("sliders", "项目设置", A::Nav(3), w.nav == 3 && !global),
        ("settings", "全局设置", A::SettingsPage(3), global),
    ];
    let last = slots.len() - 1;
    let slot_at = |i: usize| {
        r(
            b.x + 3.,
            if i == last {
                b.bottom() - 69.
            } else {
                b.y + 7. + i as f32 * 70.
            },
            b.w - 6.,
            61.,
        )
    };
    if let Some(i) = slots.iter().position(|s| s.3) {
        let active = u.slide("rail", slot_at(i));
        u.gradient(
            active,
            17.,
            Color::hex(0xece6ff),
            Color::hex(0xded8ff),
            162.,
        );
        u.border(active.inset(0.5, 0.5), WHITE.alpha(0.8), 17.);
    }
    u.line(b.x + 12., b.bottom() - 77., b.w - 24.);
    for (i, (icon, name, action, on)) in slots.into_iter().enumerate() {
        let slot = slot_at(i);
        let color = if on { ACCENT } else { MUTED };
        let heat = u.io.motion.heat(slot, u.hover(slot));
        if !on && heat > 0. {
            u.fill(slot, ACCENT.alpha(0.07 * heat), 16.)
        }
        u.icon(
            r(slot.x + slot.w * 0.5 - 11., slot.y + 9., 22., 22.),
            icon,
            color,
        );
        u.center(
            r(slot.x, slot.y + 34., slot.w, 20.),
            name,
            if i == 1 { 10.6 } else { 11.4 },
            color,
            on,
        );
        if action == A::Nav(crate::mock::PAGE) && w.mock.active() {
            u.fill(r(slot.right() - 14., slot.y + 8., 7., 7.), GREEN, 4.);
        }
        u.hit(slot, action);
    }
}
fn sidebar(u: &mut Ui, w: &mut Work, b: Rect) {
    match w.nav {
        1 => automation::sidebar(u, b, w),
        4 => crate::resources::sidebar(u, b, w),
        _ => crate::library::sidebar(u, b, w),
    }
}
fn workspace(u: &mut Ui, w: &mut Work, b: Rect) {
    if w.landing {
        return crate::projects::landing(u, b);
    }
    let x = b.x;
    let y = b.y;
    let right = b.right();
    let tab_end = right - 204.;
    let left = x + 12.;
    let clip = r(left, y, tab_end - left - 68., 49.);
    w.tab_area = clip;
    u.fill(r(x, y, b.w, 49.), Color::hex(0xe9ebff).alpha(0.26), 19.);
    u.fill(
        r(x, y + 22., b.w, 27.),
        Color::hex(0xe9ebff).alpha(0.08),
        0.,
    );
    u.line(x, y + 48., b.w);
    let (xpos, total) = crate::tabs::strip(u, w, clip);
    u.clip = b;
    let tools = xpos.min(clip.right());
    u.tool(r(tools, y + 10., 30., 29.), "plus", A::New, "新建快捷请求");
    let mut menu = vec![
        ("生成请求代码".into(), A::CodeDraft),
        ("复制为 cURL".into(), A::CopyCurl),
        ("复制请求".into(), A::Duplicate),
        ("编辑名称和目录".into(), A::SaveAs),
        (
            if w.tab().pinned {
                "取消固定".into()
            } else {
                "固定标签".into()
            },
            A::TogglePin(w.active),
        ),
        ("删除接口…".into(), A::DeleteRequest),
        ("释放后台响应…".into(), A::ReleaseResponses),
    ];
    if !w.tab().request.quick {
        menu.insert(
            1,
            (
                "在本地 Mock 中预览".into(),
                A::Mock(crate::mock::Action::FromTab),
            ),
        );
    }
    if total > clip.w {
        for (i, t) in w.tabs.iter().enumerate() {
            menu.push((format!("转到  {}", t.name()), A::Tab(i)))
        }
    }
    u.tool(
        r(tools + 31., y + 10., 30., 29.),
        "more",
        A::Select(menu),
        "标签与接口操作",
    );
    let modes = r(right - 196., y + 9., 181., 30.);
    u.fill(modes, Color::hex(0xe8ebf4), 13.);
    let t = w.tab();
    let selected = t.page.saturating_sub(7).min(2);
    let position = u.slide(
        "mode",
        r(
            2. + selected as f32 * 52.,
            2.,
            if selected == 2 { 73. } else { 51. },
            26.,
        ),
    );
    u.glass(
        r(
            modes.x + position.x,
            modes.y + position.y,
            position.w,
            position.h,
        ),
        11.,
    );
    for (i, (name, page)) in [("调试", 0), ("设计", 8), ("文档预览", 9)]
        .iter()
        .enumerate()
    {
        let a = r(
            modes.x + 2. + i as f32 * 52.,
            modes.y + 2.,
            if i == 2 { 73. } else { 51. },
            26.,
        );
        let on = if i == 0 { t.page < 8 } else { t.page == *page };
        if !on && u.hover(a) {
            u.fill(a, WHITE.alpha(0.48), 10.)
        }
        u.center(a, name, 12.3, if on { ACCENT } else { MUTED }, on);
        u.hit(a, A::Page(*page))
    }
    let base = y + 49.;
    let reveal = u
        .slide(
            "request-visible",
            r(if w.expanded { 0. } else { 1. }, 0., 0., 0.),
        )
        .x;
    let mut split = base;
    let document = t.page == 9;
    if reveal > 0. {
        let py = base + 64.;
        let top = if t.page < 8 { py + 38. } else { py };
        // The language switcher and at least three lines of code must fit
        // even if the normal response pane has been dragged nearly shut.
        let min_response = if t.draft.is_some() {
            230.
        } else if matches!(
            t.view.page,
            response::Page::Model
                | response::Page::Timing
                | response::Page::Compare
                | response::Page::Replay
                | response::Page::Duel
                | response::Page::Events
                | response::Page::Agent
                | response::Page::Decision
                | response::Page::Media
        ) {
            278.
        } else if t.view.page == response::Page::Actual && t.sent.is_some() {
            if t.view.search || t.view.details {
                342.
            } else {
                264.
            }
        } else {
            92.
        };
        let max = (b.bottom() - top - min_response).max(64.);
        let height = if document {
            (b.bottom() - top).max(1.)
        } else if t.page == 8 {
            max.min(340.)
        } else {
            ((b.bottom() - top) * w.split).clamp(64., max)
        };

        let full = (top + height).round();
        split = base + ((full + 5. - base) * reveal).round();
        let visible = r(x, base, b.w, split - base);
        u.layer(visible, reveal, |u| {
            let split = full;
            let t = &w.tabs[w.active];
            let a = r(x + 17., base + 15., b.w - 232., 40.);
            u.fill(a, Color::hex(0xf6f8fc), 12.);
            u.border(a, if u.hover(a) { ACCENT.alpha(0.4) } else { LINE }, 12.);
            let color = method_color(&t.request.method);
            let method = r(a.x + 4., a.y + 4., 88., 32.);
            u.fill(method, color.alpha(0.095), 9.);
            u.center(
                r(method.x + 2., method.y, 65., 32.),
                &t.request.method,
                13.6,
                color,
                true,
            );
            u.icon(
                r(method.right() - 22., method.y + 9., 14., 14.),
                "down",
                color,
            );
            u.hit(
                method,
                A::Select(
                    ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]
                        .into_iter()
                        .map(|s| (s.into(), A::Method(s.into())))
                        .collect(),
                ),
            );
            u.input(
                r(a.x + 96., a.y + 2., a.w - 100., 36.),
                F::Url,
                &t.request.url,
                "输入请求地址或粘贴 cURL 命令",
                false,
                false,
            );
            let running = t.running.is_some();
            u.button(
                r(a.right() + 10., a.y, 99., 40.),
                if running { "停止" } else { "发送" },
                if running { "stop" } else { "send" },
                true,
                A::Send,
            );
            u.button(
                r(a.right() + 118., a.y, 80., 40.),
                "保存",
                "save",
                false,
                A::Save,
            );
            let mut xx = x + 14.;
            let paths = request::path::names(&t.request.url);
            if t.page < 8 {
                let compact = b.w < 870.;
                for (i, label) in [
                    "Params",
                    "Body",
                    "Headers",
                    "Cookies",
                    "Auth",
                    "前置操作",
                    "后置操作",
                    "设置",
                ]
                .iter()
                .enumerate()
                {
                    let n = match i {
                        0 => t.query.len() + paths.len(),
                        2 => t.request.headers.len(),
                        3 => t.request.cookies.len(),
                        5 => t.request.pre.len(),
                        6 => t.request.rules.len(),
                        _ => 0,
                    };
                    let size = if compact { 12.4 } else { 13.3 };
                    let tw = u.width(label, size) + 2.;
                    let pw = if n > 0 { 20. } else { 0. };
                    let pad = if compact { 7. } else { 12. };
                    let a = r(xx, py, tw + pw + pad * 2., 36.);
                    let on = t.page == i;
                    if u.hover(a) {
                        u.fill(a.inset(2., 4.), ACCENT.alpha(0.06), 9.)
                    }
                    let c = if on { ACCENT } else { MUTED };
                    u.text(r(xx + pad, py, tw + 3., 36.), label, size, c, on);
                    if n > 0 {
                        let badge = r(xx + pad + tw + 4., py + 10., 17., 16.);
                        u.fill(badge, if on { PALE } else { Color::hex(0xeef1f7) }, 6.);
                        u.center(badge, &n.to_string(), 10., c, true);
                    }
                    if on {
                        let underline =
                            u.slide("request-tab", r(xx + pad, py + 34., a.w - 2. * pad, 2.5));
                        u.fill(underline, ACCENT, 2.)
                    }
                    u.hit(a, A::Page(i));
                    xx += a.w;
                }
                if xx < right - 43. {
                    u.tool(
                        r(right - 46., py + 3., 30., 30.),
                        "code",
                        A::CodeDraft,
                        "从当前草稿生成代码",
                    )
                }
                u.line(x, py + 37., b.w);
            }
            let request_area = r(x, top, b.w, split - top - 1.);
            w.req_area = request_area.intersect(visible);
            let mut a = request_area;
            let shift = 6. * (1. - u.io.motion.show(Part::Request));
            a.y += shift;
            a.h -= shift;
            let p = w.p();
            let mut scroll = t.scroll;
            u.layer(a, 1. - shift * 0.095, |ui| {
                request::draw(
                    ui,
                    a,
                    &t.request,
                    &t.query,
                    t.page,
                    &mut scroll,
                    (&paths, p, t.show_docs),
                )
            });
            w.t().scroll = scroll;
            if document {
                return;
            }
            let grip = r(x, split - 3., b.w, 9.);
            u.fill(r(x, split, b.w, 5.), Color::hex(0xf1f3f8), 0.);
            u.line(x, split, b.w);
            u.fill(
                r(x + b.w * 0.5 - 17., split + 1., 34., 3.),
                if u.hover(grip) {
                    ACCENT
                } else {
                    Color::hex(0xc8cde1)
                },
                2.,
            );
            u.hit(grip, A::ResizeResponse);
        });
    }
    if document {
        w.resp_area = r(x, b.bottom(), b.w, 0.);
        return;
    }
    w.resp_area = r(x, split, b.w, b.bottom() - split);
    let a = w.resp_area;
    if request::live_doc(u, a, w) {
        return;
    }
    w.refresh_preview();
    let (t, peers) = w.active_response();
    if t.running.is_none()
        && let Some(draft) = t.draft.as_deref_mut()
    {
        crate::snippets::draft(u, a, draft, t.sent.is_some());
        return;
    }
    response::draw(
        u,
        a,
        &mut t.view,
        t.response.as_ref(),
        &t.request,
        t.running.is_some(),
        t.sent.as_deref_mut(),
        &peers,
    );
}
fn footer(u: &mut Ui, w: &Work, b: Rect) {
    u.line(b.x + 6., b.y, b.w - 12.);
    let mut x = b.x + 15.;
    if w.hidden && matches!(w.nav, 0 | 1 | 4) {
        u.tool(r(x - 5., b.y + 2., 29., 29.), "panel", A::Panel, "展开侧栏");
        x += 31.
    }
    let dirty = if w.nav == 1 {
        w.scene_dirty
    } else {
        w.nav == 0 && !w.special_pane() && w.tab().dirty
    };
    u.fill(
        r(x, b.y + 13., 7., 7.),
        if dirty { Color::hex(0xe09931) } else { GREEN },
        4.,
    );
    u.text(
        r(x + 14., b.y, 170., b.h),
        if dirty {
            "未保存的修改"
        } else if w.special_pane() {
            "临时会话"
        } else {
            "本地工作区"
        },
        12.,
        MUTED,
        false,
    );
    if let Some(timer) = &w.schedule {
        let badge = r(x + 108., b.y + 4., 134., 25.);
        if u.hover(badge) {
            u.io.hint = "查看或关闭定时任务".into();
        }
        u.fill(badge, PALE, 9.);
        u.icon(r(badge.x + 7., badge.y + 5., 15., 15.), "clock", ACCENT);
        u.text(
            r(badge.x + 26., badge.y, badge.w - 29., badge.h),
            &format!("定时 · 每 {} 分钟", timer.minutes),
            12.,
            ACCENT,
            true,
        );
        u.hit(badge, A::OpenSuites);
    }
    let right = b.right() - 13.;
    let count = w.jars.get(&w.jar_key()).map_or(0, |a| a.len());
    let mut idx = right;
    for (icon, label, act, width) in [
        ("history", "请求历史".to_string(), A::Nav(2), 92.),
        (
            "cookie",
            format!("Cookie  {count}"),
            A::Select(vec![("清空当前环境 Cookie".into(), A::ClearJar)]),
            105.,
        ),
        (
            "globe",
            w.network.label().into(),
            A::Network(crate::network::Action::Open),
            88.,
        ),
    ] {
        if w.special_pane() && icon != "history" {
            continue;
        }
        idx -= width;
        let area = r(idx, b.y + 3., width, 27.);
        if u.hover(area) {
            u.fill(area, PALE, 9.)
        }
        u.hit(area, act);
        u.icon(r(idx + 8., b.y + 9., 15., 15.), icon, SOFT);
        u.text(
            r(idx + 29., b.y, width - 30., b.h),
            &label,
            12.,
            MUTED,
            false,
        );
    }
}
fn popup(u: &mut Ui, p: &mut Popup) {
    fn glyph(action: &A) -> Option<&'static str> {
        use crate::{library::Action as L, resources::Action as R};
        Some(match action {
            A::Open(_) | A::Library(L::Quick) => "api",
            A::Close(_) => "close",
            A::TogglePin(_) => "pin",
            A::Reorder(i, j) if i > j => "left",
            A::Reorder(_, _) => "right",
            A::CopyCurl => "terminal",
            A::CodeDraft | A::CodeSent => "code",
            A::Mock(crate::mock::Action::FromTab) => "server",
            A::Duplicate | A::Copy(_) | A::Library(L::Targets(_, true)) => "copy",
            A::SaveAs | A::Resource(R::EditDoc(_) | R::EditModel(_) | R::EditModule(_)) => "edit",
            A::Library(L::Read(_)) => "book",
            A::Library(L::SingleCase(_)) => "automation",
            A::Library(L::Pick(_, _) | L::Group(_)) => "check_circle",
            A::Library(L::Transfer(..) | L::Targets(_, false)) => "open_folder",
            A::Library(L::MoveOptions(_) | L::ChangeModule(_, _) | L::SelectModule(_)) => "layers",
            A::Library(L::NewRequest(_)) => "plus",
            A::Library(L::NewChild(_)) => "folder",
            A::Model(_) => "braces",
            A::DeleteRequest | A::ClearHistory | A::ReleaseResponses => "trash",
            _ => return None,
        })
    }
    let bounds = u.f.bounds();
    // Plain value lists (methods, fields, environments) stay compact.
    let icons = p.items.iter().all(|(_, a)| glyph(a).is_some());
    let gutter = if icons { 25. } else { 0. };
    let width = p
        .items
        .iter()
        .map(|(s, _)| u.width(s, 13.4))
        .fold(135., f32::max)
        .min(360.)
        + 38.
        + gutter;
    let h = (p.items.len() as f32 * 33. + 12.).min(bounds.h - 50.);
    let x = p.anchor.x.clamp(10., (bounds.w - width - 10.).max(10.));
    let y = if p.anchor.bottom() + h + 17. < bounds.h {
        p.anchor.bottom() + 5.
    } else {
        (p.anchor.y - h - 5.).max(9.)
    };
    let b = r(x, y - (1. - u.io.motion.show(Part::Popup)) * 6., width, h);
    u.hit(bounds, A::Dismiss);
    u.f.shadow(b, 15., 22., 6., INK.alpha(0.16), Some(u.f.covered(b, 15.)));
    u.gradient(b, 15., Color::hex(0xfafbff), Color::hex(0xf3f6ff), 155.);
    u.border(b, WHITE.alpha(0.94), 15.);
    u.border(b.inset(-0.5, -0.5), MUTED.alpha(0.14), 15.5);
    u.hit(b, A::Idle);
    u.clip = b.inset(6., 6.);
    let total = p.items.len() as f32 * 33.;
    p.offset = p.offset.clamp(0., (total - u.clip.h).max(0.));
    for (i, (s, a)) in p.items.iter().enumerate() {
        let row = r(
            b.x + 6.,
            b.y + 6. + i as f32 * 33. - p.offset,
            width - 12.,
            33.,
        );
        if row.bottom() < u.clip.y || row.y > u.clip.bottom() {
            continue;
        }
        let hot = u.hover(row);
        let heat = u.io.motion.heat(row, hot);
        if hot {
            u.fill(row, PALE.alpha(0.35 + 0.65 * heat), 8.)
        }
        let c = match a {
            A::DeleteRequest | A::ClearHistory | A::ReleaseResponses => RED,
            _ if u.hover(row) => ACCENT,
            _ => INK,
        };
        if icons && let Some(icon) = glyph(a) {
            let side = 15.5 + 0.75 * heat;
            let icon_box = r(
                row.x + 18. - side * 0.5,
                row.y + (row.h - side) * 0.5,
                side,
                side,
            );
            u.icon(icon_box, icon, if c == INK { MUTED } else { c });
        }
        let label = r(row.x + 11. + gutter, row.y, row.w - 22. - gutter, row.h);
        let title = folio_cpui::truncate_middle(s, label.w, |text| u.width(text, 13.4));
        if title.as_ref() != s && hot {
            u.io.hint = s.clone();
        }
        u.text(label, &title, 13.4, c, false);
        u.hit(row, a.clone())
    }
    u.scrollbar(u.clip, total, p.offset);
    u.clip = bounds;
}
