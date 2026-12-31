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
    let opening = u.io.motion.show(Part::Sidebar);
    let reveal = if w.hidden { 1. - opening } else { opening };
    let side = if w.nav == 3 {
        (ww * 0.20).clamp(220., 254.).round()
    } else if w.nav < 2 {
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
        0 => workspace(&mut u, w, body),
        1 => automation::draw(
            &mut u,
            body,
            &mut w.auto,
            &w.projects[w.project],
            w.running.is_some(),
        ),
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
    let (data, pw, ph) = logo();
    u.f.pixels_scaled(r(x, 7., 28., 28.), *pw, *ph, data, u.clip);
    u.text(r(x + 34., 0., 61., TITLE_HEIGHT), "ApiKit", 16.5, INK, true);
    u.fill(r(x + 98., 13., 1., 16.), MUTED.alpha(0.24), 0.);
    let pw = (u.width(&w.p().name, 14.) + 57.).min(224.);
    let p = r(x + 109., 6., pw, 30.);
    if u.hover(p) {
        u.fill(p, WHITE.alpha(0.55), 13.)
    }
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
    let b = r(b.x - 110., 6., 101., 30.);
    if b.x > p.right() + 8. {
        u.button(b, "快捷请求", "bolt", false, A::New)
    }
}
fn rail(u: &mut Ui, w: &Work, area: Rect) {
    let b = area.inset(9., 0.);
    u.glass(b, 25.);
    let slot_at = |i| {
        r(
            b.x + 5.,
            if i == 3 {
                b.bottom() - 70.
            } else {
                b.y + 7. + i as f32 * 70.
            },
            b.w - 10.,
            60.,
        )
    };
    let active = u.slide("rail", slot_at(w.nav));
    u.gradient(
        active,
        20.,
        Color::hex(0xece6ff),
        Color::hex(0xded8ff),
        162.,
    );
    u.border(active.inset(0.5, 0.5), WHITE.alpha(0.8), 20.);
    for (i, (icon, name)) in [
        ("api", "接口"),
        ("automation", "测试"),
        ("history", "历史"),
        ("settings", "设置"),
    ]
    .iter()
    .enumerate()
    {
        let slot = slot_at(i);
        let on = w.nav == i;
        let color = if on { ACCENT } else { MUTED };
        if !on && u.hover(slot) {
            u.fill(slot, ACCENT.alpha(0.075), 18.)
        }
        u.icon(
            r(slot.x + slot.w * 0.5 - 11., slot.y + 9., 22., 22.),
            icon,
            color,
        );
        u.center(r(slot.x, slot.y + 32., slot.w, 22.), name, 11.6, color, on);
        u.hit(slot, A::Nav(i));
    }
}
// Preserve the order of named folders, imported implicit folders, and
// original request indices without scanning the entire project per folder.
fn request_groups<'a>(
    project: &'a apikit_core::Project,
    query: &str,
) -> indexmap::IndexMap<&'a str, Vec<usize>> {
    let mut groups = indexmap::IndexMap::<&str, Vec<usize>>::with_capacity(project.folders.len());
    for name in &project.folders {
        groups.entry(name).or_default();
    }
    for (i, req) in project.requests.iter().enumerate() {
        let group = groups.entry(&req.folder).or_default();
        if query.is_empty()
            || [&req.name, &req.url, &req.method]
                .iter()
                .any(|s| s.to_lowercase().contains(query))
        {
            group.push(i);
        }
    }
    if groups.is_empty() {
        groups.insert("", Vec::new());
    }
    groups
}

fn sidebar(u: &mut Ui, w: &mut Work, b: Rect) {
    u.glass(b, 20.);
    let auto = w.nav == 1;
    u.text(
        r(b.x + 16., b.y + 8., b.w - 86., 37.),
        if auto {
            "自动化测试"
        } else {
            "接口管理"
        },
        16.2,
        INK,
        true,
    );
    let act = if auto {
        A::NewScene
    } else {
        A::Select(vec![
            ("新建 HTTP 接口".into(), A::New),
            ("新建目录".into(), A::NewFolder),
            ("导入 cURL".into(), A::Curl),
            ("导入项目…".into(), A::Import),
        ])
    };
    u.button(
        r(b.right() - 42., b.y + 12., 28., 28.),
        "",
        "plus",
        true,
        act,
    );
    u.tool(
        r(b.right() - 76., b.y + 12., 28., 28.),
        "panel",
        A::Panel,
        "收起侧栏",
    );
    let search = r(b.x + 12., b.y + 53., b.w - 24., 32.);
    u.fill(search, Color::hex(0xb0b5d1).alpha(0.15), 11.);
    u.border(search, MUTED.alpha(0.07), 11.);
    u.icon(r(search.x + 9., search.y + 8., 16., 16.), "search", SOFT);
    u.input(
        r(search.x + 23., search.y, search.w - 46., search.h),
        F::Filter,
        &w.filter,
        if search.w < 190. {
            if auto { "搜索场景" } else { "搜索接口" }
        } else if auto {
            "搜索场景与报告"
        } else {
            "搜索名称、路径或方法"
        },
        false,
        false,
    );
    if !w.filter.is_empty() {
        u.tool(
            r(search.right() - 25., search.y + 4., 24., 24.),
            "close",
            A::ClearFilter,
            "清空",
        )
    }
    let area = r(b.x + 6., b.y + 96., b.w - 12., b.h - 148.);
    w.tree_area = area;
    u.clip = area;
    let q = w.filter.to_lowercase();
    let mut y = area.y - w.tree_y;
    if auto {
        for (title, icon, len) in [
            ("场景用例", "automation", w.p().scenarios.len()),
            ("运行报告", "history", w.p().reports.len()),
        ] {
            let (open, dy) = folder(u, area, y, title, icon, len, w);
            y += dy;
            if !open {
                continue;
            }
            for i in 0..len {
                let is_report = icon == "history";
                let (text, on, a) = if is_report {
                    let rep = &w.p().reports[i];
                    (
                        format!("{}  ·  {}", rep.name, time(rep.created)),
                        w.auto.page == 2 && i == w.auto.report,
                        A::Report(i),
                    )
                } else {
                    (
                        w.p().scenarios[i].name.clone(),
                        w.auto.page != 2 && i == w.auto.scene,
                        A::Scene(i),
                    )
                };
                if !text.to_lowercase().contains(&q) {
                    continue;
                }
                let row = r(area.x + 2., y, area.w - 4., 33.);
                if row.bottom() >= area.y && row.y < area.bottom() {
                    if on || u.hover(row) {
                        u.fill(row, if on { PALE } else { WHITE }, 10.)
                    }
                    u.icon(
                        r(row.x + 14., y + 9., 15., 15.),
                        if is_report { "file" } else { "play" },
                        if !is_report {
                            ACCENT
                        } else if w.p().reports[i].passed {
                            GREEN
                        } else {
                            RED
                        },
                    );
                    u.text(
                        r(row.x + 36., y, row.w - 40., 33.),
                        &text,
                        13.,
                        if on { ACCENT } else { INK },
                        on,
                    );
                    u.hit(row, a);
                }
                y += 34.;
            }
            if len == 0 {
                u.text(
                    r(area.x + 21., y, area.w - 25., 30.),
                    "暂无记录",
                    12.,
                    SOFT,
                    false,
                );
                y += 30.
            }
            y += 10.;
        }
    } else {
        let p = &w.projects[w.project];
        let groups = request_groups(p, &q);
        // Resolve the selection before painting. A tab change reveals its
        // request once, without pulling a user's manual scroll back on hover.
        let mut height = 0.;
        let mut target = None;
        for (&name, indices) in &groups {
            if !q.is_empty() && indices.is_empty() {
                continue;
            }
            height += 34.;
            let label = if name.is_empty() {
                "默认目录"
            } else {
                name
            };
            if q.is_empty() && w.folded.contains(label) {
                continue;
            }
            if w.reveal_tab
                && let Some(i) = indices
                    .iter()
                    .position(|i| p.requests[*i].id == w.tab().request.id)
            {
                target = Some(height + i as f32 * 34.);
            }
            height += indices.len() as f32 * 34. + 8.;
        }
        if !p.models.is_empty() {
            height += 34.;
            if !q.is_empty() || !w.folded.contains("数据模型") {
                height += 32.
                    * p.models
                        .keys()
                        .filter(|name| q.is_empty() || name.to_lowercase().contains(&q))
                        .count() as f32;
            }
        }
        if let Some(top) = target
            && (top < w.tree_y || top + 33. > w.tree_y + area.h)
        {
            w.tree_y = top - area.h * 0.42;
        }
        w.tree_y = w.tree_y.clamp(0., (height - area.h).max(0.));
        y = area.y - w.tree_y;
        for (group, items) in groups {
            if !q.is_empty() && items.is_empty() {
                continue;
            }
            let (open, dy) = folder(
                u,
                area,
                y,
                if group.is_empty() {
                    "默认目录"
                } else {
                    group
                },
                "folder",
                items.len(),
                w,
            );
            y += dy;
            if !open {
                continue;
            }
            for i in items {
                let req = &p.requests[i];
                let row = r(area.x + 2., y, area.w - 4., 33.);
                if row.bottom() >= area.y && y < area.bottom() {
                    let on = req.id == w.tab().request.id;
                    if on {
                        u.gradient(
                            row,
                            11.,
                            Color::hex(0xded7ff).alpha(0.92),
                            Color::hex(0xeceaff).alpha(0.84),
                            115.,
                        );
                        u.border(row, WHITE.alpha(0.78), 11.);
                    } else if u.hover(row) {
                        u.fill(row, WHITE.alpha(0.95), 10.)
                    }
                    u.text(
                        r(row.x + 19., y, 51., 33.),
                        &req.method,
                        11.3,
                        method_color(&req.method),
                        true,
                    );
                    u.text(
                        r(row.x + 71., y, row.w - 78., 33.),
                        &req.name,
                        13.3,
                        if on { ACCENT } else { INK },
                        on,
                    );
                    u.hit(row, A::Open(i))
                }
                y += 34.
            }
            y += 8.;
        }
        if !p.models.is_empty() {
            let (open, dy) = folder(u, area, y, "数据模型", "layers", p.models.len(), w);
            y += dy;
            if open {
                for name in p
                    .models
                    .keys()
                    .filter(|name| name.to_lowercase().contains(&q))
                {
                    let row = r(area.x + 8., y, area.w - 9., 32.);
                    if row.bottom() >= area.y && y < area.bottom() {
                        if u.hover(row) {
                            u.fill(row, WHITE, 10.)
                        }
                        u.text(row.inset(11., 0.), name, 13., INK, false);
                        u.hit(row, A::Model(name.clone()));
                    }
                    y += 32.;
                }
            }
        }
    }
    let total = (y + w.tree_y - area.y).max(0.);
    w.tree_y = w.tree_y.clamp(0., (total - area.h).max(0.));
    u.scrollbar(area, total, w.tree_y);
    u.clip = u.f.bounds();
    let foot = r(b.x + 12., b.bottom() - 44., b.w - 24., 34.);
    u.line(foot.x, b.bottom() - 51., foot.w);
    u.button(
        foot,
        if auto { "新建场景" } else { "新建接口" },
        "plus",
        false,
        if auto { A::NewScene } else { A::New },
    );
}
fn time(n: u64) -> String {
    chrono::DateTime::from_timestamp(n as i64, 0)
        .map(|v| {
            v.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}
fn folder(
    u: &mut Ui,
    area: Rect,
    y: f32,
    name: &str,
    icon: &str,
    len: usize,
    w: &Work,
) -> (bool, f32) {
    let b = r(area.x + 3., y, area.w - 6., 32.);
    let open = !w.folded.contains(name) || !w.filter.is_empty();
    if b.bottom() >= area.y && b.y < area.bottom() {
        if u.hover(b) {
            u.fill(b, WHITE.alpha(0.9), 9.)
        }
        u.icon(
            r(b.x + 5., b.y + 9., 13., 13.),
            if open { "down" } else { "right" },
            MUTED,
        );
        u.icon(
            r(b.x + 23., b.y + 7., 17., 17.),
            if icon == "folder" && open {
                "open_folder"
            } else {
                icon
            },
            MUTED,
        );
        u.text(r(b.x + 48., y, b.w - 83., 32.), name, 13.4, INK, true);
        u.center(
            r(b.right() - 32., y, 30., 32.),
            &len.to_string(),
            11.7,
            SOFT,
            false,
        );
        u.hit(b, A::Folder(name.to_owned()));
        if w.nav == 1 && icon == "history" && len > 0 && u.hover(b) {
            let trash = r(b.right() - 31., y + 2., 28., 28.);
            u.fill(trash, WHITE, 9.);
            u.tool(trash, "trash", A::ClearReports, "清空运行报告");
        }
    }
    (open, 34.)
}

fn workspace(u: &mut Ui, w: &mut Work, b: Rect) {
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
    let widths = w
        .tabs
        .iter()
        .map(|t| (u.width(t.name(), 13.3) + 98.).clamp(137., 224.))
        .collect::<Vec<_>>();
    let total = widths.iter().sum::<f32>();
    if w.reveal_tab {
        let sx = widths[..w.active].iter().sum::<f32>();
        let end = sx + widths[w.active];
        if sx < w.tab_x {
            w.tab_x = sx
        } else if end > w.tab_x + clip.w {
            w.tab_x = end - clip.w
        }
        w.reveal_tab = false;
    }
    w.tab_x = w.tab_x.clamp(0., (total - clip.w).max(0.));
    let mut xpos = left - w.tab_x;
    u.clip = clip;
    let selected = u.slide(
        "request-label",
        r(
            widths[..w.active].iter().sum::<f32>() + 1.,
            7.,
            widths[w.active] - 6.,
            34.,
        ),
    );
    let focus = r(xpos + selected.x, y + selected.y, selected.w, selected.h);
    u.glass(focus, 12.);
    u.border(focus, ACCENT.alpha(0.17), 12.);
    for (i, (tab, width)) in w.tabs.iter().zip(&widths).enumerate() {
        let on = i == w.active;
        let slot = r(xpos + 1., y + 7., width - 6., 34.);
        xpos += width;
        if slot.right() < clip.x || slot.x >= clip.right() {
            continue;
        }
        if !on && u.hover(slot) {
            u.fill(slot, WHITE.alpha(0.93), 10.)
        }
        u.hit(slot, A::Tab(i));
        let m = &tab.request.method;
        let mw = u.width(m, 11.3) + 3.;
        u.text(
            r(slot.x + 10., slot.y, mw, 34.),
            m,
            11.3,
            method_color(m),
            true,
        );
        u.text(
            r(slot.x + 16. + mw, slot.y, slot.w - mw - 45., 34.),
            tab.name(),
            13.3,
            if on { INK } else { MUTED },
            on,
        );
        let close = r(slot.right() - 25., slot.y + 6., 22., 22.);
        if tab.pinned {
            u.icon(close.inset(4., 4.), "pin", ACCENT)
        } else if (tab.dirty || tab.running.is_some()) && !u.hover(close) {
            u.fill(close.inset(7.5, 7.5), ACCENT, 5.)
        } else if on || u.hover(slot) {
            u.tool(close, "close", A::Close(i), "关闭标签")
        }
    }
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
    ];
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
    let mut split = base;
    if !w.expanded {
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
        let py = base + 64.;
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
                    0 => t.query.len(),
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
        let height = if t.page >= 8 {
            max.min(340.)
        } else {
            ((b.bottom() - top) * w.split).clamp(64., max)
        };
        split = (top + height).round();
        w.req_area = r(x, top, b.w, split - top - 1.);
        let mut a = w.req_area;
        let shift = 6. * (1. - u.io.motion.show(Part::Request));
        a.y += shift;
        a.h -= shift;
        let t = w.t();
        u.layer(a, 1. - shift * 0.095, |ui| {
            request::draw(ui, a, &t.request, &t.query, t.page, &mut t.scroll)
        });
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
        split += 5.;
    }
    w.resp_area = r(x, split, b.w, b.bottom() - split);
    let a = w.resp_area;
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
    if w.hidden && w.nav < 2 {
        u.tool(r(x - 5., b.y + 2., 29., 29.), "panel", A::Panel, "展开侧栏");
        x += 31.
    }
    let dirty = if w.nav == 1 {
        w.scene_dirty
    } else {
        w.tab().dirty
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
        } else {
            "本地工作区"
        },
        12.,
        MUTED,
        false,
    );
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
    let bounds = u.f.bounds();
    let width = p
        .items
        .iter()
        .map(|(s, _)| u.width(s, 13.4))
        .fold(135., f32::max)
        .min(360.)
        + 38.;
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
    u.fill(b, Color::hex(0xfafbff), 15.);
    u.border(b, LINE, 15.);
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
        if u.hover(row) {
            u.fill(row, PALE, 8.)
        }
        let c = match a {
            A::DeleteRequest | A::ClearHistory => RED,
            _ if u.hover(row) => ACCENT,
            _ => INK,
        };
        u.text(row.inset(11., 0.), s, 13.4, c, false);
        u.hit(row, a.clone())
    }
    u.scrollbar(u.clip, total, p.offset);
    u.clip = bounds;
}

#[cfg(test)]
mod tests {
    use super::request_groups;
    use apikit_core::{Project, Request};
    #[test]
    fn search_keeps_the_original_index_and_implicit_folders_in_first_seen_order() {
        let p = Project {
            folders: vec!["库存".into(), "订单".into(), "空".into()],
            requests: (0..5000)
                .map(|i| Request {
                    folder: ["订单", "新增 B", "库存", "新增 A"][i % 4].into(),
                    name: format!("SKU-{i:04}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let groups = request_groups(&p, "");
        assert_eq!(
            groups.keys().copied().collect::<Vec<_>>(),
            ["库存", "订单", "空", "新增 B", "新增 A"]
        );
        assert_eq!(groups["订单"].len(), 1250);
        assert_eq!(request_groups(&p, "sku-4999")["新增 A"], [4999]);
    }
}
