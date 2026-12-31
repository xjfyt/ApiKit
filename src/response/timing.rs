//! Per-request measurements, in milliseconds since the initial send. Connection
//! and DNS timings are cumulative across hops. Keep them above the waterfall
//! because we do not know their absolute starting points.
use crate::ui::*;
use apikit_core::Response;
use std::fmt::Write;

const ROW: f32 = 26.;
const ORANGE: Color = Color::hex(0xd78013);
const START: &str = "从首次发送开始计时，含重定向，不含前置等待";
const CONNECT: &str = "累计连接耗时，含 DNS、TCP、代理及 TLS 握手（如有），各项无需相加";
const DNS: &str = "系统解析器累计耗时，已计入连接时间。使用 IP 地址或复用连接时可能没有记录";
const READ: &str = "从收到最终响应头到读完正文或停止接收，含等待服务端生成内容的时间";
const TOKEN: &str = "从发送到首段可见正文，不计空白、角色、思考摘要和工具调用事件";

pub(super) fn ms(value: Option<u64>) -> String {
    match value {
        Some(0) => "<1 ms".into(),
        Some(n) => format!("{n} ms"),
        None => "—".into(),
    }
}

fn connection(res: &Response) -> String {
    if res.timing.reused == Some(true) {
        "已复用".into()
    } else {
        ms(res.timing.connect_ms)
    }
}

pub(super) fn total(res: &Response) -> String {
    if let Some(us) = res.elapsed_us.filter(|&us| us < 1000) {
        return duration_label(us);
    }
    // A validation error can return a default Response before any send.
    let measured = res.status != 0
        || res.elapsed_ms > 0
        || !res.actual.is_empty()
        || res.timing.connect_ms.is_some();
    ms(measured.then_some(res.elapsed_ms))
}

struct Entry {
    name: &'static str,
    color: Color,
    hint: &'static str,
    // None marks a milestone. Otherwise this is a span of measured duration.
    start: Option<u64>,
    time: Option<u64>,
}

fn entries(res: &Response) -> Vec<Entry> {
    let t = &res.timing;
    let mut rows = Vec::with_capacity(5);
    if t.redirects > 0 {
        rows.push(Entry {
            name: "重定向",
            color: ORANGE,
            hint: "从发出初始请求到最后一次跳转开始，含此前的连接和等待时间",
            start: Some(0),
            time: Some(t.redirect_ms),
        });
    }
    let head = (res.status != 0).then_some(res.head_ms);
    rows.push(Entry {
        name: "收到响应头",
        color: BLUE,
        hint: "从发送到收到最终响应头，含上传、连接与等待时间",
        start: None,
        time: head,
    });
    rows.push(Entry {
        name: "首个正文块",
        color: GREEN,
        hint: "从发送到首个非空的解码正文块，可能只有事件元数据",
        start: None,
        time: t.first_byte_ms,
    });
    if let Some(model) = res.llm.as_ref().filter(|m| m.streaming) {
        rows.push(Entry {
            name: "首 Token · TTFT",
            color: ACCENT,
            hint: TOKEN,
            start: None,
            time: model.first_token_ms,
        });
    }
    rows.push(Entry {
        name: "读取正文",
        color: GREEN,
        hint: READ,
        start: head,
        time: t.read_ms,
    });
    rows
}

fn usage(res: &Response) -> Option<String> {
    let m = res.llm.as_ref()?;
    let values = [
        ("输入", m.input_tokens),
        ("输出", m.output_tokens),
        ("合计", m.total_tokens),
    ]
    .into_iter()
    .filter_map(|(key, count)| count.map(|n| format!("{key} {n}")))
    .collect::<Vec<_>>();
    (!values.is_empty()).then(|| format!("Token    {}", values.join("   ·   ")))
}

fn state(res: &Response, running: bool) -> &'static str {
    if running {
        "接收中"
    } else if !res.error.is_empty() {
        if res.status == 0 {
            "未收到最终响应头"
        } else {
            "接收已中止"
        }
    } else if res
        .llm
        .as_ref()
        .is_some_and(|m| !m.error.is_empty() || m.streaming && !m.complete)
    {
        "模型响应未完成"
    } else if res.truncated {
        "响应预览已截断"
    } else if res.llm.as_ref().is_some_and(|m| !m.streaming) {
        "非流式响应无法测量首 Token"
    } else {
        ""
    }
}

/// Only fixed labels and measured statistics leave the view. No URLs,
/// response body, model names or service-supplied error text are copied.
pub(super) fn text(res: &Response) -> String {
    let t = &res.timing;
    let mut result = format!(
        "总耗时  {}\n连接时间（含 DNS）  {}\nDNS 解析  {}\n",
        total(res),
        connection(res),
        ms(t.dns_ms)
    );
    if t.connections > 0 {
        let _ = writeln!(result, "新建连接  {} 次", t.connections);
    }
    if t.redirects > 0 {
        let _ = writeln!(result, "重定向次数  {}", t.redirects);
    }
    for entry in entries(res) {
        let _ = writeln!(result, "{}  {}", entry.name, ms(entry.time));
    }
    if let Some(s) = usage(res) {
        let _ = writeln!(result, "{s}");
    }
    let status = state(res, false);
    if !status.is_empty() {
        let _ = writeln!(result, "{status}");
    }
    result.push_str(START);
    result
}

fn metrics(ui: &mut Ui<'_, '_>, area: Rect, res: &Response, running: bool) {
    let t = &res.timing;
    let cells = [
        (
            "clock",
            ACCENT,
            if running { "已用时间" } else { "总耗时" },
            total(res),
            START,
        ),
        ("link", BLUE, "连接时间", connection(res), CONNECT),
        ("globe", MUTED, "DNS 解析", ms(t.dns_ms), DNS),
        ("download", GREEN, "读取时间", ms(t.read_ms), READ),
    ];
    ui.gradient(area, 11., Color::hex(0xf3f6ff), Color::hex(0xf6f7fc), 110.);
    ui.border(area, LINE.alpha(0.65), 11.);
    let width = area.w / cells.len() as f32;
    for (i, (icon, color, label, value, tip)) in cells.into_iter().enumerate() {
        let tile = r(area.x + i as f32 * width, area.y, width, area.h);
        if i > 0 {
            ui.fill(r(tile.x.round(), tile.y + 10., 1., tile.h - 20.), LINE, 0.);
        }
        let mut x = tile.x + 11.;
        if width >= 155. {
            let b = r(x, tile.y + (tile.h - 29.) * 0.5, 29., 29.);
            ui.fill(b, color.alpha(0.09), 9.);
            ui.icon(b.inset(6., 6.), icon, color);
            x = b.right() + 10.;
        }
        let w = tile.right() - x - 4.;
        ui.text(r(x, tile.y + 5., w, 18.), label, 11.8, MUTED, false);
        ui.text(
            r(x, tile.y + 23., w, 24.),
            &value,
            if width < 155. { 13.5 } else { 15. },
            if i == 0 { ACCENT } else { INK },
            true,
        );
        if ui.hover(tile) {
            ui.io.hint = tip.into();
        }
    }
}

fn axis(ui: &mut Ui<'_, '_>, chart: Rect, elapsed: u64) {
    let steps = if elapsed == 0 {
        0
    } else if chart.w < 310. || elapsed < 4 {
        1
    } else {
        4
    };
    for i in 0..=steps {
        let n = elapsed.saturating_mul(i) / steps.max(1);
        let x = (chart.x + chart.w * n as f32 / elapsed.max(1) as f32).round();
        let caption = format!("{n} ms");
        ui.center(
            r(x - 46., chart.y - 24., 92., 24.),
            &caption,
            11.,
            MUTED,
            false,
        );
        ui.fill(r(x, chart.y, 1., chart.h), LINE.alpha(0.7), 0.);
    }
}

fn bar(ui: &mut Ui<'_, '_>, b: Rect, entry: &Entry, elapsed: u64) {
    let y = b.y + b.h / 2.;
    ui.fill(r(b.x, y, b.w, 1.), LINE.alpha(0.65), 0.);
    let Some(n) = entry.time else { return };
    let pos = |t: u64| b.x + b.w * (t as f32 / elapsed.max(1) as f32).min(1.);
    let c = entry.color;
    match entry.start {
        Some(start) => {
            let x1 = pos(start);
            let x2 = pos(start.saturating_add(n));
            ui.fill(r(x1, y - 4., (x2 - x1).max(2.), 8.), c.alpha(0.82), 4.);
        }
        None => {
            let x = pos(n);
            ui.fill(r(b.x, y - 1., x - b.x, 3.), c.alpha(0.4), 1.5);
            ui.fill(r(x - 6., y - 6., 12., 12.), c.alpha(0.16), 6.);
            ui.fill(r(x - 3.5, y - 3.5, 7., 7.), c, 3.5);
        }
    }
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    res: &Response,
    offset: &mut f32,
    running: bool,
) {
    if area.w < 1. || area.h < 1. {
        return;
    }
    let prior = ui.clip;
    ui.clip = prior.intersect(area);
    let rows = entries(res);
    let tokens = usage(res);
    let msg = state(res, running);
    let compact = area.w < 680.;
    let two_lines = compact && tokens.is_some() && !msg.is_empty();
    let height = 8. + 53. + 32. + rows.len() as f32 * ROW + 37. + if two_lines { 24. } else { 0. };
    *offset = offset.clamp(0., (height - area.h).max(0.));
    let pad = if compact { 10. } else { 16. };
    let x = area.x + pad;
    let w = (area.w - pad * 2.).max(1.);
    let top = area.y + 8. - *offset;
    metrics(ui, r(x, top, w, 53.), res, running);
    let left = if compact { 136. } else { 170. };
    let plot = r(
        x + left,
        top + 85.,
        (w - left - 131.).max(1.),
        rows.len() as f32 * ROW,
    );
    let heading_y = plot.y - 24.;
    ui.text(
        r(x + 8., heading_y, 105., 24.),
        "请求时间轴",
        12.4,
        INK,
        true,
    );
    axis(ui, plot, res.elapsed_ms);
    for (i, e) in rows.iter().enumerate() {
        let y = plot.y + ROW * i as f32;
        let line = r(x, y, w, ROW);
        if ui.hover(line) {
            ui.fill(line, e.color.alpha(0.055), 6.);
            ui.io.hint = e.hint.into();
        }
        ui.text(r(x + 8., y, left - 15., ROW), e.name, 12.5, INK, false);
        bar(ui, r(plot.x, y, plot.w, ROW), e, res.elapsed_ms);
        let label = ms(e.time);
        let tw = ui.width(&label, 12.5).min(101.);
        ui.text(
            r(line.right() - tw - 9., y, tw + 2., ROW),
            &label,
            12.5,
            if e.time.is_some() { INK } else { MUTED },
            false,
        );
    }
    let mut y = plot.bottom() + 6.;
    ui.line(x, y, w);
    let mut summary = vec![];
    if res.timing.connections > 0 {
        summary.push(format!("新建连接 {} 次", res.timing.connections));
    }
    if res.timing.redirects > 0 {
        summary.push(format!("重定向 {} 次", res.timing.redirects));
    }
    let failure = !running
        && (!res.error.is_empty() || res.llm.as_ref().is_some_and(|m| !m.error.is_empty()));
    if !msg.is_empty() {
        summary.push(msg.into());
    }
    let mut side = w;
    if let Some(s) = tokens {
        let width = ui.width(&s, 12.).min(w - 8.).max(0.);
        let start = if two_lines {
            x + 8.
        } else {
            x + w - width - 8.
        };
        ui.text(r(start, y, width + 2., 29.), &s, 12., MUTED, false);
        if two_lines {
            y += 24.;
        } else {
            side -= width + 20.;
        }
    }
    if summary.is_empty() || (!compact && msg.is_empty()) {
        let note = if res.timing.dns_ms.is_some() {
            "连接时间已含 DNS 解析"
        } else {
            "— 表示未执行或暂无测量数据"
        };
        summary.push(note.into());
    }
    let note = summary.join("   ·   ");
    let footer = r(x + 8., y, (side - 12.).max(0.), 29.);
    let label = folio_cpui::truncate_end(&note, footer.w, |s| ui.width(s, 12.));
    ui.text(
        footer,
        &label,
        12.,
        if failure { RED } else { MUTED },
        false,
    );
    if ui.hover(footer) {
        ui.io.hint = note;
    }
    ui.scrollbar(area, height, *offset);
    ui.clip = prior;
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::{http::Timing, llm::Output};

    fn response() -> Response {
        Response {
            status: 200,
            head_ms: 242,
            elapsed_ms: 3100,
            timing: Timing {
                dns_ms: Some(5),
                connect_ms: Some(73),
                connections: 2,
                reused: Some(false),
                first_byte_ms: Some(333),
                read_ms: Some(2858),
                redirects: 1,
                redirect_ms: 140,
            },
            llm: Some(Output {
                model: "private".into(),
                streaming: true,
                complete: true,
                first_token_ms: Some(821),
                input_tokens: Some(42),
                output_tokens: Some(260),
                total_tokens: Some(302),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn durations_and_milestones_have_distinct_origins() {
        let res = response();
        let rows = entries(&res);
        let windows: Vec<_> = rows.iter().map(|x| (x.start, x.time)).collect();
        assert_eq!(
            windows,
            [
                (Some(0), Some(140)),
                (None, Some(242)),
                (None, Some(333)),
                (None, Some(821)),
                (Some(242), Some(2858)),
            ]
        );
        let copied = text(&res);
        for value in [
            "总耗时  3100 ms",
            "连接时间（含 DNS）  73 ms",
            "DNS 解析  5 ms",
            "TTFT  821 ms",
            "合计 302",
        ] {
            assert!(copied.contains(value), "{copied}");
        }
        assert!(!copied.contains("private"));
    }

    #[test]
    fn distinguish_missing_submillisecond_and_pooled_timings() {
        let mut res = Response {
            error: "private".into(),
            ..Default::default()
        };
        assert_eq!(total(&res), "—");
        assert!(entries(&res).iter().all(|e| e.time.is_none()));
        assert!(!text(&res).contains("private"));
        res.status = 204;
        res.timing.reused = Some(true);
        assert_eq!(total(&res), "<1 ms");
        assert_eq!(connection(&res), "已复用");
        assert_eq!(entries(&res)[0].time, Some(0));
        assert_eq!(entries(&res)[1].time, None);
        assert!(text(&res).contains("接收已中止"));
    }

    #[test]
    fn missing_usage_and_nonstreaming_times_are_not_inferred() {
        let mut res = response();
        res.llm = Some(Output {
            output_tokens: Some(61),
            ..Default::default()
        });
        assert_eq!(usage(&res).unwrap(), "Token    输出 61");
        assert!(!text(&res).contains("TTFT"));
        assert_eq!(state(&res, false), "非流式响应无法测量首 Token");
    }

    #[test]
    fn clipping_and_scroll_bounds_survive_resize_in_both_themes() {
        let mut render =
            folio_render::Renderer::offscreen(975., 270., 1., WHITE, None, None).unwrap();
        let mut io = Interact::default();
        let res = response();
        for dark in [0., 1.] {
            let _theme = crate::theme::enter(dark);
            render.invalidate();
            assert!(render.draw(|f| {
                let clip = f.bounds();
                let mut ui = Ui {
                    f,
                    io: &mut io,
                    clip,
                    mouse: (-1., -1.),
                };
                let mut offset = f32::MAX;
                draw(&mut ui, r(0., 0., 480., 110.), &res, &mut offset, true);
                assert!((100.0..200.).contains(&offset));
                draw(&mut ui, clip, &res, &mut offset, false);
                assert_eq!(offset, 0.);
                assert_eq!(ui.clip, clip);
            }));
        }
    }
}
