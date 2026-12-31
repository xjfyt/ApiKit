//! The left pane selects a saved interface. The right pane always previews the
//! snapshot the listener will serve, even if a project edit arrives meanwhile.
use super::*;
fn act(action: Action) -> A {
    A::Mock(action)
}
fn tint(status: u16) -> Color {
    match status {
        200..=299 => GREEN,
        300..=399 => BLUE,
        400..=499 => Color::hex(0xc87510),
        _ => RED,
    }
}

pub fn draw(u: &mut Ui, b: Rect, w: &mut Work) {
    let s = &mut w.mock;
    let on = s.active();
    let x = b.x + 20.;
    let y = b.y + 14.;
    u.icon(r(x, y + 6., 23., 23.), "server", ACCENT);
    u.text(r(x + 32., y, 120., 34.), "本地 Mock", 18., INK, true);
    let state = r(x + 134., y + 5., 78., 24.);
    let c = if on { GREEN } else { MUTED };
    u.fill(state, c.alpha(0.09), 12.);
    u.fill(r(state.x + 10., state.y + 9., 6., 6.), c, 3.);
    u.center(
        r(state.x + 16., state.y, 58., 24.),
        if on { "运行中" } else { "未启动" },
        12.,
        c,
        true,
    );

    let btn = r(b.right() - 145., y, 125., 34.);
    if let Some(service) = &s.service {
        u.button(btn, "停止服务", "", false, act(Action::Stop));
        let host = r(btn.x - 258., y, 249., 34.);
        u.fill(host, BLUE.alpha(0.06), 10.);
        u.mono(
            r(host.x + 11., y, 207., 34.),
            service.origin(),
            13.,
            BLUE,
            true,
        );
        u.tool(
            r(host.right() - 33., y + 2., 30., 30.),
            "copy",
            A::Copy(service.origin().into()),
            "复制服务地址",
        );
    } else {
        let label = if s.selected.is_empty() {
            "启动此接口".to_owned()
        } else {
            format!("启动 · {} 条", s.selected.len())
        };
        if s.selected.is_empty() && s.current().is_none() {
            u.fill(btn, MUTED.alpha(0.07), 13.);
            u.center(btn, "启动服务", 13., SOFT, true);
        } else {
            u.button(btn, &label, "play", true, act(Action::Start));
        }
    }
    u.text(
        r(x, y + 37., b.w - 40., 22.),
        if on {
            "仅本机可访问  ·  当前服务使用启动时的响应快照，停止后可以修改。"
        } else {
            "使用已保存的接口模拟 JSON 响应。仅监听 127.0.0.1，切换项目或退出时自动停止。"
        },
        12.6,
        MUTED,
        false,
    );
    u.line(b.x + 1., y + 72., b.w - 2.);
    let top = y + 73.;
    let width = (b.w * 0.27).clamp(258., 340.).round();
    let left = r(b.x, top, width, b.bottom() - top);
    u.fill(r(left.right() - 1., top, 1., left.h), LINE.alpha(0.85), 0.);
    sidebar(u, left, s, &w.filter);
    let right = r(
        left.right() + 19.,
        top + 14.,
        b.right() - left.right() - 39.,
        left.h - 30.,
    );
    if on {
        let rail = r(right.x, right.y, right.w, 32.);
        let count = s.service.as_ref().map_or(0, Service::total);
        for (i, label) in ["响应预览".to_string(), format!("访问记录  {count}")]
            .into_iter()
            .enumerate()
        {
            let a = r(
                rail.x + i as f32 * 97.,
                rail.y,
                if i == 0 { 91. } else { 138. },
                31.,
            );
            let active = (i == 1) == s.activity;
            if active || u.hover(a) {
                u.fill(a, if active { PALE } else { MUTED.alpha(0.05) }, 10.);
            }
            u.center(a, &label, 13., if active { ACCENT } else { MUTED }, active);
            u.hit(a, act(Action::Activity(i == 1)));
        }
        let rest = r(right.x, rail.bottom() + 13., right.w, right.h - 45.);
        if s.activity {
            u.button(
                r(rail.right() - 94., rail.y, 94., 31.),
                "清空",
                "trash",
                false,
                act(Action::Clear),
            );
            log(u, rest, s);
        } else {
            detail(u, rest, s);
        }
    } else {
        detail(u, right, s);
    }
}

fn sidebar(u: &mut Ui, b: Rect, s: &mut State, filter: &str) {
    s.search(filter);
    let x = b.x + 14.;
    let w = b.w - 28.;
    u.text(
        r(x, b.y + 10., w - 96., 32.),
        &format!(
            "{}  {}",
            if s.active() {
                "服务路由"
            } else {
                "项目接口"
            },
            s.results.len()
        ),
        14.,
        INK,
        true,
    );
    let picked = r(b.right() - 106., b.y + 13., 92., 26.);
    u.fill(
        picked,
        if s.selected_only {
            PALE
        } else {
            MUTED.alpha(0.055)
        },
        9.,
    );
    u.center(
        picked,
        &format!("已选  {}", s.selected.len()),
        12.,
        if s.selected_only { ACCENT } else { MUTED },
        true,
    );
    if !s.active() && (!s.selected.is_empty() || s.selected_only) {
        u.hit(picked, act(Action::SelectedOnly));
        if u.hover(picked) {
            u.io.hint = if s.selected_only {
                "显示全部接口"
            } else {
                "只看已选接口"
            }
            .into();
        }
    }
    let search = r(x, b.y + 47., w, 32.);
    u.fill(search, Color::hex(0xf5f6fb), 10.);
    u.border(search, LINE, 10.);
    u.icon(r(search.x + 9., search.y + 8., 16., 16.), "search", MUTED);
    u.input(
        r(x + 25., search.y, w - 47., 32.),
        F::Filter,
        filter,
        "搜索名称、方法或路径",
        false,
        false,
    );
    if !filter.is_empty() {
        u.tool(
            r(search.right() - 26., search.y + 3., 25., 25.),
            "close",
            A::ClearFilter,
            "清除搜索",
        );
    }
    let area = r(b.x + 6., b.y + 91., b.w - 11., b.h - 98.);
    s.list_area = area;
    if s.results.is_empty() {
        u.center(
            r(area.x, area.y + 22., area.w, 26.),
            if filter.is_empty() {
                "暂无正式接口"
            } else {
                "没有匹配的接口"
            },
            13.,
            MUTED,
            false,
        );
        return;
    }
    const ROW: f32 = 58.;
    let total = s.results.len() as f32 * ROW;
    if std::mem::take(&mut s.reveal)
        && let Some(n) = s.results.iter().position(|&i| i == s.current)
    {
        s.list_y = ((n + 1) as f32 * ROW - area.h).max(0.);
    }
    s.list_y = s.list_y.clamp(0., (total - area.h).max(0.));
    u.layer(area, 1., |u| {
        let start = (s.list_y / ROW) as usize;
        for (n, i) in s
            .results
            .iter()
            .enumerate()
            .skip(start)
            .take((area.h / ROW).ceil() as usize + 1)
        {
            let a = r(
                area.x + 1.,
                area.y + n as f32 * ROW - s.list_y,
                area.w - 6.,
                ROW - 3.,
            );
            let row = &s.sources[*i];
            let selected = s.selected.contains_key(&row.id);
            let active = s.current == *i;
            if active || u.hover(a) {
                u.fill(
                    a,
                    if active {
                        ACCENT.alpha(0.085)
                    } else {
                        MUTED.alpha(0.04)
                    },
                    11.,
                );
            }
            u.hit(a, act(Action::Select(*i)));
            if s.active() {
                u.fill(r(a.x + 12., a.y + 24., 7., 7.), GREEN, 4.);
            } else {
                let check = r(a.x + 8., a.y + 18., 17., 17.);
                if selected {
                    u.fill(check, ACCENT, 5.);
                    u.icon(check.inset(2., 2.), "check", WHITE);
                } else {
                    u.border(
                        check,
                        if u.hover(a) { ACCENT } else { SOFT.alpha(0.63) },
                        5.,
                    );
                }
                let hit = r(a.x, a.y + 8., 33., 37.);
                u.hit(hit, act(Action::Include(*i)));
                if u.hover(hit) {
                    u.io.hint = if selected {
                        "取消选择"
                    } else {
                        "加入本地服务"
                    }
                    .into();
                }
            }
            let x = a.x + 33.;
            let c = method_color(&row.method);
            u.text(r(x, a.y + 5., 50., 23.), &row.method, 11., c, true);
            u.text(
                r(x + 51., a.y + 5., a.w - 91., 23.),
                &row.name,
                13.5,
                if active { ACCENT } else { INK },
                true,
            );
            u.mono(
                r(x, a.y + 28., a.w - 76., 20.),
                &row.path[..row.path.floor_char_boundary(row.path.len().min(150))],
                11.8,
                MUTED,
                false,
            );
            u.text(
                r(a.right() - 35., a.y + 27., 34., 20.),
                row.hint,
                11.,
                if selected { GREEN } else { SOFT },
                false,
            );
        }
        u.scrollbar(area, total, s.list_y);
    });
}

fn detail(u: &mut Ui, b: Rect, s: &mut State) {
    let Some(source) = s.source() else {
        u.center(
            r(b.x, b.y + b.h * 0.4, b.w, 32.),
            "从一个接口开始",
            17.,
            INK,
            true,
        );
        u.center(
            r(b.x, b.y + b.h * 0.4 + 36., b.w, 30.),
            "在接口设计中保存 JSON 响应示例或模型，即可在这里预览。",
            13.,
            MUTED,
            false,
        );
        u.button(
            r(b.x + b.w * 0.5 - 63., b.y + b.h * 0.4 + 88., 126., 34.),
            "接口管理",
            "",
            true,
            A::Nav(0),
        );
        return;
    };
    let on = s.active();
    let x = b.x;
    let y = b.y;
    let method = r(x, y + 4., 65., 25.);
    let c = method_color(&source.method);
    u.fill(method, c.alpha(0.1), 8.);
    u.center(method, &source.method, 12.4, c, true);
    u.text(r(x + 76., y, b.w - 300., 33.), &source.name, 16., INK, true);
    let primary = r(b.right() - 104., y, 104., 32.);
    let secondary = r(primary.x - 111., y, 102., 32.);
    if on {
        u.button(secondary, "复制地址", "copy", false, act(Action::CopyUrl));
        u.button(primary, "打开调试", "", true, act(Action::Draft));
        if u.hover(primary) {
            u.io.hint = "新建快捷请求，仅带入方法和本机示例地址".into();
        }
    } else {
        let chosen = s.selected.contains_key(&source.id);
        u.button(secondary, "接口设计", "edit", false, act(Action::Design));
        if s.current().is_some() {
            u.button(
                primary,
                if chosen { "已选中" } else { "加入服务" },
                if chosen { "check" } else { "plus" },
                false,
                act(Action::Include(s.current)),
            );
            if chosen && u.hover(primary) {
                u.io.hint = "从待启动的服务中移除".into();
            }
        }
    }
    let url = r(x, y + 45., b.w, 36.);
    u.fill(url, MUTED.alpha(0.052), 10.);
    let path = s.address.as_deref().unwrap_or(if source.path.is_empty() {
        "请检查接口路径"
    } else {
        &source.path
    });
    u.mono(url.inset(12., 0.), path, 13., INK, false);
    if u.hover(url) {
        u.io.hint = if on {
            format!("路径模板  {}", source.path)
        } else {
            path.to_owned()
        };
    }
    let Some(preview) = s.current() else {
        let issue = s
            .draft
            .as_ref()
            .and_then(|d| d.as_ref().err())
            .map(String::as_str)
            .unwrap_or("请先检查接口定义");
        u.center(r(x, y + 136., b.w, 30.), "暂时无法预览", 15., INK, true);
        u.center(r(x, y + 169., b.w, 30.), issue, 13., MUTED, false);
        u.button(
            r(x + b.w * 0.5 - 61., y + 220., 122., 33.),
            "编辑设计",
            "edit",
            true,
            act(Action::Design),
        );
        return;
    };
    let row = y + 97.;
    let code = preview.route.status;
    let delay = preview.route.delay_ms;
    let status = r(x + 55., row, 88., 30.);
    let latency = r(x + 222., row, 113., 30.);
    u.text(r(x, row, 53., 30.), "状态码", 13., MUTED, false);
    u.text(r(x + 166., row, 52., 30.), "延迟", 13., MUTED, false);
    for (area, label, color) in [
        (status, code.to_string(), tint(code)),
        (latency, format!("{delay} ms"), INK),
    ] {
        u.fill(area, color.alpha(0.055), 9.);
        let width = if on { area.w } else { area.w - 19. };
        u.center(r(area.x, row, width, 30.), &label, 13., color, true);
        if !on {
            u.icon(r(area.right() - 24., row + 7., 16., 16.), "down", MUTED);
        }
    }
    if !on {
        u.hit(status, act(Action::ChooseCode));
        u.hit(latency, act(Action::ChooseDelay));
        if !s.selected.contains_key(&source.id) && (u.hover(status) || u.hover(latency)) {
            u.io.hint = "修改后自动勾选此接口".into();
        }
    }
    let empty = source.method == "HEAD" || matches!(code, 204 | 205 | 304);
    let head = r(x, row + 47., b.w, 39.);
    let body = r(x, head.bottom(), b.w, (b.bottom() - head.bottom()).max(0.));
    let box_area = r(x, head.y, b.w, body.h + head.h);
    u.fill(box_area, WHITE.alpha(0.39), 13.);
    u.border(box_area, LINE, 13.);
    u.text(r(x + 16., head.y, 67., 39.), "响应正文", 13., INK, true);
    u.text(
        r(x + 91., head.y, b.w - 141., 39.),
        if empty {
            "无正文"
        } else if preview.generated {
            "JSON  ·  根据响应结构生成"
        } else {
            "JSON  ·  已保存的示例"
        },
        12.4,
        MUTED,
        false,
    );
    u.line(x + 1., body.y, b.w - 2.);
    if empty {
        u.center(body, "此方法或状态码只返回响应头", 13., MUTED, false);
    } else {
        u.tool(
            r(head.right() - 38., head.y + 5., 29., 29.),
            "copy",
            act(Action::CopyBody),
            "复制 JSON 正文",
        );
        paint_body(u, body.inset(5., 8.), s);
    }
}

fn paint_body(u: &mut Ui, b: Rect, s: &mut State) {
    const ROW: f32 = 23.;
    let Some(p) = s.current() else { return };
    let total = p.lines.len() as f32 * ROW;
    let width = p.columns as f32 * 8.5;
    let gutter = if total > ROW * 9999. { 64. } else { 51. };
    s.body_y = s.body_y.clamp(0., (total - b.h).max(0.));
    s.body_x = s.body_x.min((width - b.w + gutter + 20.).max(0.));
    let Some(p) = s.current() else { return };
    let body = &p.route.body;
    let code = r(b.x + gutter, b.y, b.w - gutter - 8., b.h);
    u.layer(b, 1., |u| {
        u.fill(r(code.x - 12., b.y, 1., b.h), LINE, 0.);
        for i in (s.body_y / ROW) as usize..p.lines.len() {
            let y = b.y + i as f32 * ROW - s.body_y;
            if y >= b.bottom() {
                break;
            }
            u.center(
                r(b.x, y, gutter - 13., ROW),
                &(i + 1).to_string(),
                11.5,
                SOFT,
                false,
            );
            let end = p.lines.get(i + 1).copied().unwrap_or(body.len());
            let line = body[p.lines[i]..end].trim_end();
            let shown = &line[..line.floor_char_boundary(line.len().min(4096))];
            let old = u.clip;
            u.clip = u.clip.intersect(code);
            let mut x = code.x - s.body_x;
            let mut value = shown;
            if shown.trim_start().starts_with('"')
                && let Some(k) = shown.find("\": ")
            {
                let (key, rest) = shown.split_at(k + 3);
                let dx = u.f.measure(folio_render::FontKind::Mono, 13., key);
                u.mono(r(x, y, dx + 1., ROW), key, 13., BLUE, false);
                x += dx;
                value = rest;
            }
            let c = match value.trim_start().as_bytes().first() {
                Some(b'"') => GREEN,
                Some(b'0'..=b'9' | b'-' | b'f' | b't' | b'n') => ACCENT,
                _ => INK,
            };
            u.mono(
                r(x, y, (code.right() - x).max(0.), ROW),
                value,
                13.,
                c,
                false,
            );
            if line.len() > shown.len() {
                let end = x + u.f.measure(folio_render::FontKind::Mono, 13., value);
                u.text(r(end, y, 120., ROW), "… 复制查看完整行", 11.5, MUTED, false);
            }
            u.clip = old;
        }
        u.scrollbar(b, total, s.body_y);
    });
}

fn log(u: &mut Ui, b: Rect, s: &mut State) {
    let Some(service) = &s.service else { return };
    let hits = service.recent();
    let x = b.x;
    let y = b.y;
    u.text(
        r(x + 3., y, b.w - 6., 31.),
        "仅保留最近 50 条记录。点击已匹配的路径可返回预览。",
        12.5,
        MUTED,
        false,
    );
    let head = r(x, y + 39., b.w, 34.);
    u.fill(head, MUTED.alpha(0.05), 10.);
    for (left, title) in [
        (13., "时间"),
        (108., "方法"),
        (181., "匹配路径"),
        (b.w - 161., "状态码"),
        (b.w - 89., "耗时"),
    ] {
        u.text(r(x + left, head.y, 70., head.h), title, 12.3, MUTED, true);
    }
    let area = r(x, head.bottom() + 3., b.w, b.bottom() - head.bottom() - 3.);
    if hits.is_empty() {
        u.center(
            area,
            "还没有记录，在响应预览里打开调试并发送请求",
            13.,
            MUTED,
            false,
        );
        return;
    }
    const ROW: f32 = 42.;
    let total = ROW * hits.len() as f32;
    s.log_y = s.log_y.clamp(0., (total - area.h).max(0.));
    u.layer(area, 1., |u| {
        for (i, hit) in hits.iter().enumerate().skip((s.log_y / ROW) as usize) {
            let y = area.y + i as f32 * ROW - s.log_y;
            if y >= area.bottom() {
                break;
            }
            let row = r(x, y, b.w - 6., ROW);
            if !hit.id.is_empty() {
                if u.hover(row) {
                    u.fill(row, PALE, 9.);
                }
                u.hit(row, act(Action::Inspect(hit.id.clone())));
            }
            let time = chrono::DateTime::from_timestamp(hit.created as i64, 0)
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            u.mono(r(x + 13., y, 90., ROW), &time, 12.6, MUTED, false);
            u.text(
                r(x + 108., y, 70., ROW),
                &hit.method,
                12.,
                method_color(&hit.method),
                true,
            );
            if hit.path.is_empty() {
                u.text(r(x + 181., y, b.w - 359., ROW), "未匹配", 12.5, SOFT, false);
            } else {
                u.mono(r(x + 181., y, b.w - 359., ROW), &hit.path, 12.8, INK, false);
            }
            let badge = r(b.right() - 161., y + 9., 44., 24.);
            let c = tint(hit.status);
            u.fill(badge, c.alpha(0.08), 8.);
            u.center(badge, &hit.status.to_string(), 12.4, c, true);
            u.mono(
                r(b.right() - 89., y, 83., ROW),
                &format!("{} ms", hit.elapsed_ms),
                12.,
                MUTED,
                false,
            );
            u.line(x + 8., y + ROW - 1., b.w - 17.);
        }
        u.scrollbar(area, total, s.log_y);
    });
}
