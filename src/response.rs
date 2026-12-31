//! Response tabs share a bounded, lazily materialized document. Scrolling and
//! hover never reparse the full response and only lay out visible lines.
mod document;
mod paint;

use crate::ui::*;
use apikit_core::{Request, Response};
use document::Document;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Pretty,
    Raw,
    Headers,
    Cookies,
    Actual,
    Checks,
}

#[derive(Default)]
pub struct Viewer {
    pub offset: f32,
    pub horizontal: f32,
    pub search: bool,
    pub details: bool,
    pub find: String,
    pub page: Page,
    document: Option<Document>,
    revealed: bool,
    selected: Option<usize>,
    current: usize,
    jump: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Tab(Page),
    Details,
    Search,
    Move(bool),
    Reveal,
    Hover(usize),
    Copy,
    Save,
}

impl Viewer {
    fn invalidate(&mut self) {
        self.document = None;
        self.current = 0;
        self.selected = None;
        self.offset = 0.;
        self.horizontal = 0.;
    }

    fn change_match(&mut self, forward: bool) {
        let n = self.document.as_ref().map_or(0, |d| d.matches.len());
        if n != 0 {
            self.current = if forward {
                (self.current + 1) % n
            } else {
                (self.current + n - 1) % n
            };
            self.jump = true;
        }
    }
}

fn save(resp: Option<&Response>, req: &Request) -> Result<(), String> {
    let data = match resp {
        Some(res) if !res.bytes.is_empty() => res.bytes.as_slice(),
        Some(res) => res.body.as_bytes(),
        None => req.example.as_bytes(),
    };
    if data.is_empty() {
        return Err("没有可保存的响应正文".into());
    }
    let ext = if resp.is_some_and(|r| r.truncated) {
        "part"
    } else if resp.is_some_and(|r| {
        r.headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("content-type") && h.value.contains("json"))
    }) || (resp.is_none() && req.example.trim_start().starts_with(['{', '[']))
    {
        "json"
    } else if std::str::from_utf8(data).is_ok() {
        "txt"
    } else {
        "bin"
    };
    let Some(path) = rfd::FileDialog::new()
        .set_title("另存响应正文")
        .set_file_name(format!("response.{ext}"))
        .save_file()
    else {
        return Ok(());
    };
    std::fs::write(path, data).map_err(|err| format!("保存响应失败，{err}"))
}

/// All side effects are initiated by explicit button clicks.
pub fn apply(
    action: Action,
    viewer: &mut Viewer,
    resp: Option<&Response>,
    req: &mut Request,
) -> Result<(), String> {
    match action {
        Action::Tab(page) => {
            if viewer.page != page {
                viewer.page = page;
                viewer.revealed = false;
                viewer.invalidate();
            }
        }
        Action::Details => {
            if viewer.search {
                viewer.search = false;
                viewer.find.clear();
                viewer.details = false;
            } else {
                viewer.details = !viewer.details;
            }
        }
        Action::Reveal => {
            viewer.revealed = !viewer.revealed;
            viewer.invalidate();
        }
        Action::Search => {
            viewer.search = !viewer.search;
            if !viewer.search {
                viewer.find.clear();
                viewer.current = 0;
            }
        }
        Action::Move(next) => viewer.change_match(next),
        Action::Hover(n) => {
            viewer.selected = if viewer.selected == Some(n) {
                None
            } else {
                Some(n)
            }
        }
        Action::Copy => {
            let text = &viewer.document.as_ref().ok_or("暂无可复制的内容")?.text;
            if text.is_empty() {
                return Err("当前视图为空".into());
            }
            arboard::Clipboard::new()
                .and_then(|mut cb| cb.set_text(text.as_str()))
                .map_err(|_| "暂时无法写入剪贴板")?;
        }
        Action::Save => save(resp, req)?,
    }
    Ok(())
}

fn bytes(size: usize) -> String {
    if size >= 1_048_576 {
        format!("{:.2} MiB", size as f64 / 1_048_576.)
    } else if size >= 1024 {
        format!("{:.1} KiB", size as f64 / 1024.)
    } else {
        format!("{size} B")
    }
}

fn status(n: u16) -> String {
    match hyper::StatusCode::from_u16(n)
        .ok()
        .and_then(|s| s.canonical_reason())
    {
        Some(reason) => format!("{n} {reason}"),
        None => n.to_string(),
    }
}

fn heading(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    resp: Option<&Response>,
    example: bool,
    running: bool,
    unified: bool,
    actual: bool,
) {
    let y = area.y + 4.;
    let mut end = area.right() - 13.;
    if !unified {
        ui.text(r(area.x + 18., y, 84., 38.), "返回响应", 15., INK, true);
    }
    let mut tool = |icon: &str, a: A, tip: &str| {
        end -= 31.;
        ui.tool(r(end, y + 4., 30., 30.), icon, a, tip);
    };
    tool("expand", A::Expand, "展开 / 恢复响应区");
    if !running && (resp.is_some() || example) {
        tool("download", A::Resp(Action::Save), "另存原始响应正文");
        tool(
            "copy",
            A::Resp(Action::Copy),
            if actual {
                "复制实际请求摘要"
            } else {
                "复制当前视图"
            },
        );
        tool(
            "search",
            A::Resp(Action::Search),
            if actual {
                "在请求摘要中查找"
            } else {
                "在响应中查找"
            },
        );
        if resp.is_some() && !actual && unified && area.w < 870. {
            tool("code", A::CodeSent, "查看请求代码");
        } else if resp.is_some() && !actual {
            end -= 104.;
            ui.button(
                r(end, y + 4., 96., 30.),
                "请求代码",
                "code",
                false,
                A::CodeSent,
            );
        }
    }
    let (label, color) = if running {
        ("请求中".into(), ACCENT)
    } else if let Some(res) = resp {
        if res.status != 0 {
            let color = match res.status {
                200..=299 => GREEN,
                300..=399 => BLUE,
                _ => RED,
            };
            (status(res.status), color)
        } else if res.error.contains("取消") {
            ("已取消".into(), MUTED)
        } else {
            ("发送失败".into(), RED)
        }
    } else if example {
        ("响应示例".into(), ACCENT)
    } else {
        return;
    };
    let mut x = if unified {
        (end - 219.).max(area.x + if area.w < 850. { 383. } else { 451. })
    } else {
        area.x + 99.
    };
    let bw = (ui.width(&label, 12.5) + 22.).min((end - x - 12.).max(46.));
    let badge = r(x, y + 7.5, bw, 23.);
    ui.fill(badge, color.alpha(0.10), 11.5);
    ui.center(badge, &label, 12.5, color, true);
    x += bw + 16.;
    if let Some(res) = resp.filter(|_| !running) {
        for (icon, text) in [
            ("clock", format!("{} ms", res.elapsed_ms)),
            ("box", bytes(res.size)),
        ] {
            let w = ui.width(&text, 12.6) + 26.;
            if x + w > end - 4. {
                break;
            }
            ui.icon(r(x, y + 11.5, 15., 15.), icon, SOFT);
            ui.text(r(x + 20., y, w - 17., 38.), &text, 12.6, MUTED, false);
            if icon == "clock" && ui.hover(r(x, y, w, 38.)) && res.status != 0 {
                ui.io.hint = format!("收到响应头 {} ms   总计 {} ms", res.head_ms, res.elapsed_ms);
            }
            x += w + 8.;
        }
        if res.truncated && x + 54. < end {
            ui.text(r(x, y, 54., 38.), "已截断", 12., RED, true);
        }
    }
}

fn tabs(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    viewer: &Viewer,
    resp: Option<&Response>,
    req: &Request,
    unified: bool,
) {
    let mut x = area.x + 18.;
    let y = area.y + if unified { 8. } else { 42. };
    let counts = resp.map_or_else(
        || {
            if req.rules.is_empty() {
                "断言".into()
            } else {
                format!("断言  {}", req.rules.len())
            }
        },
        |v| {
            if v.checks.is_empty() {
                "断言".into()
            } else {
                let passed = v.checks.iter().filter(|c| c.passed).count();
                format!("断言  {passed}/{}", v.checks.len())
            }
        },
    );
    let small = area.w < 850.;
    for (page, label) in [
        (Page::Pretty, "格式化"),
        (Page::Raw, "原文"),
        (Page::Headers, "Headers"),
        (Page::Cookies, "Cookies"),
        (Page::Actual, "实际请求"),
        (Page::Checks, counts.as_str()),
    ] {
        let active = viewer.page == page;
        let size = if small { 12.4 } else { 13.4 };
        let width = ui.width(label, size) + 5.;
        let b = r(x - 2., y, width, 30.);
        let hover = ui.hover(b);
        let failed =
            page == Page::Checks && resp.is_some_and(|v| v.checks.iter().any(|c| !c.passed));
        let text = if active || hover {
            ACCENT
        } else if failed {
            RED
        } else {
            MUTED
        };
        ui.center(b, label, size, text, active);
        ui.hit(b.inset(-5., -2.), A::Resp(Action::Tab(page)));
        if active {
            let line = ui.slide("response-tab", r(b.x, y + 31., width, 2.5));
            ui.fill(line, ACCENT, 1.25);
        }
        x += width + if small { 8. } else { 17. };
    }
    if matches!(viewer.page, Page::Headers | Page::Cookies) && resp.is_some() {
        ui.tool(
            r(
                if unified { x - 6. } else { area.right() - 45. },
                y,
                28.,
                28.,
            ),
            if viewer.revealed { "eye_off" } else { "eye" },
            A::Resp(Action::Reveal),
            if viewer.revealed {
                "隐藏私密字段"
            } else {
                "显示私密字段"
            },
        );
    }
    ui.line(area.x, y + 34., area.w);
}

fn searchbar(ui: &mut Ui<'_, '_>, area: Rect, viewer: &Viewer) {
    let bar = area.inset(16., 4.);
    ui.fill(bar, Color::hex(0xf5f6fb), 10.);
    ui.icon(r(bar.x + 10., bar.y + 7., 16., 16.), "search", MUTED);
    ui.input(
        r(bar.x + 28., bar.y, bar.w - 207., bar.h),
        F::Find,
        &viewer.find,
        "查找当前视图",
        false,
        false,
    );
    let count = viewer.document.as_ref().map_or(0, |d| d.matches.len());
    if !viewer.find.is_empty() {
        let label = if count == 0 {
            "无结果".into()
        } else if count == document::MAX_MATCHES {
            format!("{}/{}+", viewer.current + 1, count)
        } else {
            format!("{} / {count}", viewer.current + 1)
        };
        ui.center(
            r(bar.right() - 175., bar.y, 84., bar.h),
            &label,
            12.,
            MUTED,
            false,
        );
    }
    for (n, (icon, act, tip)) in [
        ("up", Action::Move(false), "上一个"),
        ("down", Action::Move(true), "下一个"),
        ("close", Action::Search, "关闭查找"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.tool(
            r(bar.right() - 91. + n as f32 * 30., bar.y + 1., 28., 28.),
            icon,
            A::Resp(act),
            tip,
        );
    }
}

fn placeholder(ui: &mut Ui<'_, '_>, area: Rect, label: &str, icon: &str) {
    if area.h < 10. {
        return;
    }
    let center = area.y + area.h * 0.46;
    let show_icon = area.h > 90.;
    if show_icon {
        let x = area.x + area.w / 2.;
        ui.fill(r(x - 22., center - 32., 44., 44.), PALE.alpha(0.68), 16.);
        ui.icon(r(x - 11., center - 21., 22., 22.), icon, ACCENT);
    }
    ui.center(
        r(
            area.x + 8.,
            if show_icon {
                center + 21.
            } else {
                center - 12.
            },
            area.w - 16.,
            24.,
        ),
        label,
        13.,
        MUTED,
        false,
    );
}

/// The caller supplies a fresh viewer when replacing the response.
pub fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    viewer: &mut Viewer,
    resp: Option<&Response>,
    req: &Request,
    running: bool,
    sent: Option<&mut crate::snippets::State>,
) {
    let clip = ui.clip;
    ui.clip = clip.intersect(area);
    let example = resp.is_none() && !req.example.is_empty();
    let unified = area.w >= 698. && !running && (resp.is_some() || example);
    heading(
        ui,
        area,
        resp,
        example,
        running,
        unified,
        viewer.page == Page::Actual,
    );
    if running || resp.is_none() && !example {
        let body = r(area.x, area.y + 42., area.w, area.h - 42.);
        if running {
            placeholder(ui, body, "正在等待响应…", "clock");
        } else {
            placeholder(ui, body, "点击「发送」查看返回结果", "send");
        }
        ui.clip = clip;
        return;
    }
    tabs(ui, area, viewer, resp, req, unified);
    let mut y = area.y
        + if unified { 43. } else { 77. }
        + 6. * (1. - ui.io.motion.show(crate::motion::Part::Response));
    if viewer.document.is_none() {
        viewer.document = Some(Document::new(viewer.page, resp, req, viewer.revealed));
    }
    if let Some(doc) = viewer.document.as_mut()
        && doc.search(if viewer.search { &viewer.find } else { "" })
    {
        viewer.current = 0;
        viewer.jump = true;
    }
    if viewer.search {
        searchbar(ui, r(area.x, y, area.w, 38.), viewer);
        y += 38.;
    }
    if viewer.page == Page::Actual
        && let Some(state) = sent
    {
        let bounds = r(
            area.x + 15.,
            y + 2.,
            area.w - 30.,
            (area.bottom() - y - 10.).max(0.),
        );
        actual(ui, bounds, viewer, state);
        ui.clip = clip;
        return;
    }
    let doc = viewer.document.as_ref().expect("initialized document");
    let error = resp.filter(|v| !v.error.is_empty());
    let notice = error.map_or(doc.notice, |v| v.error.as_str());
    if !notice.is_empty() {
        let tone = if error.is_some() { RED } else { MUTED };
        let b = r(area.x + 16., y + 6., area.w - 32., 26.);
        ui.fill(b, tone.alpha(0.065), 8.);
        ui.icon(
            r(b.x + 8., b.y + 6., 14., 14.),
            if error.is_some() { "alert" } else { "info" },
            tone,
        );
        ui.text(r(b.x + 30., b.y, b.w - 36., b.h), notice, 12.5, tone, false);
        y += 35.;
    }
    let body = r(
        area.x + 6.,
        y + 7.,
        area.w - 12.,
        (area.bottom() - y - 13.).max(0.),
    );
    if doc.lines.is_empty() {
        let msg = match viewer.page {
            Page::Headers => "没有响应头",
            Page::Cookies => "没有收到 Set-Cookie",
            Page::Actual => "尚无实际请求记录",
            Page::Checks => "在「后置操作」中添加断言后重新发送",
            _ => "响应正文为空",
        };
        if error.is_none() {
            placeholder(ui, body, msg, "file");
        }
    } else {
        paint::rows(ui, body, viewer);
    }
    ui.clip = clip;
}

#[cfg(test)]
mod tests;

// The summary and the code are both projections of the previous send. Keep
// them together without forcing the user to leave the editor or open a sheet.
fn actual(
    ui: &mut Ui<'_, '_>,
    bounds: Rect,
    viewer: &mut Viewer,
    state: &mut crate::snippets::State,
) {
    let opened = viewer.details || viewer.search;
    let old = ui.clip;
    ui.clip = old.intersect(bounds);
    let y = bounds.y;
    let title = r(bounds.x + 3., y, 78., 36.);
    ui.text(title, "请求代码", 14., INK, true);
    let disclosure = r(bounds.right() - 92., y + 3., 91., 29.);
    let hot = ui.hover(disclosure);
    if hot {
        ui.fill(disclosure, PALE, 8.);
    }
    let tint = if hot || opened { ACCENT } else { MUTED };
    ui.text(
        r(disclosure.x + 8., disclosure.y, 58., disclosure.h),
        "请求详情",
        12.5,
        tint,
        false,
    );
    ui.icon(
        r(disclosure.right() - 22., disclosure.y + 7., 15., 15.),
        if opened { "up" } else { "down" },
        tint,
    );
    ui.hit(disclosure, A::Resp(Action::Details));
    let doc = viewer.document.as_ref().expect("request summary");
    let message = doc.text.lines().next().unwrap_or("未收到请求记录");
    let text = message
        .split_at(message.floor_char_boundary(512.min(message.len())))
        .0;
    let box_rect = r(
        title.right(),
        y + 1.,
        disclosure.x - title.right() - 8.,
        34.,
    );
    let val = folio_cpui::truncate_middle(text, box_rect.w - 24., |s| ui.width(s, 12.));
    ui.icon(r(box_rect.x, box_rect.y + 10., 14., 14.), "lock", SOFT);
    ui.text(
        r(box_rect.x + 20., box_rect.y, box_rect.w - 20., box_rect.h),
        &val,
        12.,
        MUTED,
        false,
    );
    if ui.hover(box_rect) {
        ui.io.hint = "根据发送时的请求生成，识别出的私密值已隐藏".into();
    }
    let mut start = bounds.y + 37.;
    if opened {
        let room = (bounds.bottom() - start - 125.).max(0.);
        let h = (doc.lines.len() as f32 * 22. + 6.)
            .clamp(48., 168.)
            .min(room);
        let b = r(bounds.x, start, bounds.w, h);
        if h > 0. {
            if doc.lines.is_empty() {
                placeholder(ui, b, "请求尚未发出，没有传输记录", "file");
            } else {
                paint::rows(ui, b, viewer);
            }
            start = b.bottom() + 6.;
        }
    }
    crate::snippets::draw_inline(
        ui,
        r(bounds.x, start, bounds.w, bounds.bottom() - start),
        state,
    );
    ui.clip = old;
}
