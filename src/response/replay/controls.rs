use super::{
    Action, action,
    clock::{Clock, SPEEDS},
};
use crate::ui::*;
use apikit_core::Response;

fn elapsed(ms: u64) -> String {
    if ms < 60_000 {
        format!("{}.{:03} s", ms / 1000, ms % 1000)
    } else if ms < 3_600_000 {
        format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
    } else {
        format!(
            "{}:{:02}:{:02}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60
        )
    }
}

fn step(ui: &mut Ui<'_, '_>, b: Rect, forward: bool, enabled: bool) {
    let icon = if forward { "right" } else { "left" };
    if enabled {
        ui.tool(
            b,
            icon,
            action(Action::Step(forward)),
            if forward {
                "下一条事件"
            } else {
                "上一条事件"
            },
        );
    } else {
        ui.icon(b.inset(6., 6.), icon, SOFT.alpha(0.46));
    }
}

pub(super) fn toolbar(ui: &mut Ui<'_, '_>, b: Rect, c: &Clock, res: &Response) {
    let y = b.y + 6.;
    let button = r(b.x, y, 75., 28.);
    let label = if c.playing() {
        "暂停"
    } else if c.finished() {
        "重播"
    } else if c.count == 0 && c.position == 0 {
        "播放"
    } else {
        "继续"
    };
    if c.playing() {
        ui.button(button, "", "", true, action(Action::Toggle));
        ui.fill(r(button.x + 17., y + 8., 3., 12.), WHITE, 1.);
        ui.fill(r(button.x + 23., y + 8., 3., 12.), WHITE, 1.);
        ui.text(r(button.x + 32., y, 36., 28.), label, 13.2, WHITE, true);
    } else {
        ui.button(button, label, "play", true, action(Action::Toggle));
    }
    if ui.hover(button) {
        ui.io.hint = "在本机回放已收到的事件，不会重新发送请求".into();
    }
    let x = button.right() + 5.;
    ui.tool(
        r(x, y, 28., 28.),
        "refresh",
        action(Action::Start),
        "回到起点",
    );
    step(ui, r(x + 29., y, 28., 28.), false, c.count > 0);
    step(
        ui,
        r(x + 58., y, 28., 28.),
        true,
        c.count < res.stream.events.len(),
    );
    let rate = r(x + 92., y + 1., 58., 26.);
    let over = ui.hover(rate);
    ui.fill(rate, if over { PALE } else { Color::hex(0xf3f5fb) }, 8.);
    ui.center(
        r(rate.x + 2., rate.y, 38., rate.h),
        &format!("{}×", c.speed()),
        12.3,
        if over { ACCENT } else { INK },
        true,
    );
    ui.icon(r(rate.right() - 17., rate.y + 6.5, 13., 13.), "down", MUTED);
    if over {
        ui.io.hint = "回放速度".into();
    }
    ui.hit(
        rate,
        A::Select(
            SPEEDS
                .iter()
                .enumerate()
                .map(|(i, s)| (format!("{s} 倍速"), action(Action::Speed(i))))
                .collect(),
        ),
    );

    let time = format!("{}  /  {}", elapsed(c.position), elapsed(c.duration));
    let event = format!("{} / {} 条", c.count, res.stream.events.len());
    let w = (ui.width(&time, 12.4) + 12.).ceil();
    let ew = ui.width(&event, 12.4) + 8.;
    let left = rate.right() + 12.;
    let remain = (b.right() - left).max(0.);
    let val = folio_cpui::truncate_middle(&time, remain, |s| ui.width(s, 12.4));
    ui.text(r(left, b.y, w.min(remain), b.h), &val, 12.4, INK, true);
    if remain > w + ew + 15. {
        ui.fill(r(left + w, b.y + 13., 1., 14.), LINE, 0.);
        ui.text(r(left + w + 11., b.y, ew, b.h), &event, 12.4, MUTED, false);
    }
    if ui.hover(r(left, b.y, remain, 40.)) {
        ui.io.hint = format!(
            "当前位置 {} ms    ·    总耗时 {} ms    ·    {event}",
            c.position, c.duration
        );
    }
    let right = left + w + ew + 35.;
    if b.right() - right > 155. {
        let tip = "本地回放    ·    拖动曲线定位";
        let label = ui.width(tip, 11.8) + 5.;
        if label < b.right() - right {
            ui.text(
                r(b.right() - label, b.y, label, b.h),
                tip,
                11.8,
                MUTED,
                false,
            );
        }
    }
}

// End-to-end average only. The final snapshot provides neither token arrival
// timestamps nor enough information to infer a generation interval.
fn token_rate(res: &Response) -> Option<f64> {
    let m = res.llm.as_ref()?;
    if !m.complete || !m.error.is_empty() || !res.error.is_empty() || res.elapsed_ms == 0 {
        return None;
    }
    Some(m.output_tokens? as f64 * 1000. / res.elapsed_ms as f64)
}

pub(super) fn metrics(ui: &mut Ui<'_, '_>, b: Rect, res: &Response, label: &str, partial: bool) {
    let warn = if res.stream.dropped > 0 {
        Some(format!("仅保留最近 {} 条事件", res.stream.events.len()))
    } else if partial {
        Some("部分帧超出还原上限".into())
    } else if !res.error.is_empty()
        || res
            .llm
            .as_ref()
            .is_some_and(|m| !m.complete || !m.error.is_empty())
    {
        Some("流未完成".into())
    } else if res.truncated {
        Some("响应预览已截断".into())
    } else {
        None
    };
    let mut right = b.right();
    if let Some(text) = warn {
        let w = ui.width(&text, 11.8) + 24.;
        right -= w;
        ui.icon(r(right, b.y + 6., 15., 15.), "alert", method_color("POST"));
        ui.text(
            r(right + 20., b.y, w - 16., b.h),
            &text,
            11.8,
            method_color("POST"),
            false,
        );
        right -= 12.;
    }
    let mut x = b.x;
    for (s, tone, tip) in [
        (
            Some(label.to_owned()),
            ACCENT,
            "按时间统计实际到达的事件或服务端上报的输出用量增量",
        ),
        (
            res.llm
                .as_ref()
                .and_then(|m| m.first_token_ms)
                .map(|v| format!("首 Token  {}", super::super::timing::ms(Some(v)))),
            GREEN,
            "从发出请求到收到首段非空正文的时间",
        ),
        (
            token_rate(res).map(|n| format!("平均输出  {n:.1} Token/s")),
            BLUE,
            "服务端上报的输出 Token 数除以总耗时，含首 Token 前的等待时间",
        ),
        (
            res.llm
                .as_ref()
                .and_then(|m| m.output_tokens)
                .map(|v| format!("输出  {v} Token")),
            MUTED,
            "服务端返回的输出用量",
        ),
    ] {
        let Some(s) = s else {
            continue;
        };
        let w = ui.width(&s, 11.8).ceil() + 8.;
        if x + w + 11. > right {
            continue;
        }
        let r0 = r(x, b.y, w + 11., b.h);
        ui.fill(r(x + 2., b.y + 10., 6., 6.), tone, 3.);
        ui.text(r(x + 13., b.y, w, b.h), &s, 11.8, MUTED, false);
        if ui.hover(r0) {
            ui.io.hint = tip.into();
        }
        x = r0.right() + 15.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::llm::Output;

    #[test]
    fn average_uses_only_reported_output_and_whole_valid_response_time() {
        let mut r = Response {
            elapsed_ms: 2000,
            llm: Some(Output {
                complete: true,
                first_token_ms: Some(1000),
                total_tokens: Some(12),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(token_rate(&r), None);
        r.llm.as_mut().unwrap().output_tokens = Some(9);
        assert_eq!(token_rate(&r), Some(4.5));
        r.elapsed_ms = 0;
        assert_eq!(token_rate(&r), None);
        r.elapsed_ms = 1;
        r.error = "cancelled".into();
        assert_eq!(token_rate(&r), None);
    }
}
