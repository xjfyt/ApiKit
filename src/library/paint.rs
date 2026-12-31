use super::{tree::ROW, *};
mod sections;
use std::time::{Duration, Instant};

pub(crate) fn toggle_button(u: &mut Ui<'_, '_>, w: &Work, b: Rect) {
    let on = w.library.batch;
    if on {
        u.fill(b, PALE, 9.);
    }
    u.tool(
        b,
        if on { "check_circle" } else { "list" },
        act(Action::Batch),
        if on {
            "结束多选  ·  Esc"
        } else {
            "批量选择接口"
        },
    );
}

fn check(u: &mut Ui<'_, '_>, b: Rect, any: bool, all: bool) {
    let c = b.inset((b.w - 15.) * 0.5, (b.h - 15.) * 0.5);
    if all {
        u.fill(c, ACCENT, 5.);
        u.icon(c.inset(1., 1.), "check", WHITE);
    } else {
        u.fill(c, WHITE.alpha(0.72), 5.);
        u.border(c, if any { ACCENT } else { SOFT.alpha(0.7) }, 5.);
        if any {
            u.fill(c.inset(3., 6.25), ACCENT, 1.);
        }
    }
}

fn controls(u: &mut Ui<'_, '_>, w: &Work, bar: Rect) {
    let state = &w.library;
    let picked = state.checked.len();
    let area = bar.inset(3., 2.);
    u.fill(area, PALE, 10.);
    let stop = r(area.right() - 26., area.y, 25., area.h);
    let copy = r(stop.x - 27., stop.y, 25., stop.h);
    let move_to = r(copy.x - 27., copy.y, 25., copy.h);
    let left = r(area.x + 3., area.y, move_to.x - area.x - 5., area.h);
    let shown = state.counts.last().copied().unwrap_or(0);
    let all = shown != 0 && shown == state.tree.results.len();
    if u.hover(left) {
        u.io.hint = if all {
            "取消选择筛选内的全部接口"
        } else {
            "全选筛选内的接口"
        }
        .into();
    }
    check(u, r(left.x, left.y, 22., left.h), shown > 0, all);
    let hidden = picked.saturating_sub(shown);
    let label = if picked == 0 {
        "全选".into()
    } else if hidden > 0 {
        if left.w > 136. {
            format!("已选 {picked} · 隐藏 {hidden}")
        } else {
            format!("{picked} · 隐 {hidden}")
        }
    } else if left.w < 88. {
        picked.to_string()
    } else {
        format!("已选 {picked}")
    };
    u.text(
        r(left.x + 24., left.y, left.w - 24., left.h),
        &label,
        if hidden > 0 && left.w < 90. { 10. } else { 12. },
        ACCENT,
        true,
    );
    u.hit(left, act(Action::Group(None)));
    for (b, name, copy, tip) in [
        (move_to, "folder", false, "移动所选接口到…"),
        (copy, "copy", true, "复制所选接口的已保存版本到…"),
    ] {
        if picked > 0 {
            u.tool(b, name, act(Action::Targets(Source::Checked, copy)), tip);
        } else {
            u.icon(
                b.inset((b.w - 16.) / 2., (b.h - 16.) / 2.),
                name,
                SOFT.alpha(0.55),
            );
        }
    }
    u.tool(stop, "close", act(Action::Batch), "退出多选");
}

fn fold(f: &Tree, path: &str) -> A {
    if !f.filtered() {
        A::Folder(path.to_owned())
    } else {
        act(Action::Fold(path.to_owned()))
    }
}

fn folder(u: &mut Ui<'_, '_>, w: &Work, b: Rect, i: usize, indent: f32, drop: bool) {
    let state = &w.library;
    let tree = &state.tree;
    let (key, title, count) = (tree.path(i), tree.name(i), tree.folders[i].range.len());
    let open = tree.open(key);
    let hot = u.hover(b) && !state.dragging();
    if drop || hot {
        let heat = u.io.motion.heat(b, hot);
        u.fill(b, if drop { PALE } else { WHITE.alpha(0.85 * heat) }, 9.);
    }
    if drop {
        u.border(b, ACCENT.alpha(0.45), 9.);
    }
    let mut x = b.x + indent;
    u.hit(b, fold(tree, key));
    if state.batch {
        let sel = r(b.x + 1., b.y, 23., b.h);
        if count > 0 {
            let n = state.selected(&tree.folders[i].range);
            check(u, sel, n > 0, n == count);
            u.hit(sel, act(Action::Group(Some(i))));
        }
        x += 21.;
    }
    let color = if drop { ACCENT } else { MUTED };
    u.icon(
        r(x + 4., b.y + 9., 13., 13.),
        if open { "down" } else { "right" },
        color,
    );
    if b.w >= 185. || !state.batch {
        u.icon(
            r(x + 22., b.y + 7., 17., 17.),
            if open { "open_folder" } else { "folder" },
            color,
        );
        x += 22.;
    }
    let cx = x + 24.;
    let cw = (b.right() - cx - 37.).max(1.);
    let title = &title[..title.floor_char_boundary(title.len().min(1024))];
    let text = folio_cpui::truncate_end(title, cw, |s| u.width(s, 13.4));
    u.text(
        r(cx, b.y, cw, b.h),
        &text,
        13.4,
        if drop { ACCENT } else { INK },
        true,
    );
    if hot {
        let menu = r(b.right() - 30., b.y + 3., 26., 26.);
        if !key.is_empty() {
            u.io.hint = key.to_owned();
        }
        u.tool(
            menu,
            "more",
            act(Action::Menu(Source::Folder(key.to_owned()))),
            "目录操作",
        );
    } else {
        u.center(
            r(b.right() - 36., b.y, 34., b.h),
            &count.to_string(),
            11.7,
            SOFT,
            false,
        );
    }
}

fn request(u: &mut Ui<'_, '_>, w: &Work, b: Rect, i: usize, indent: f32, drop: bool) {
    let state = &w.library;
    let req = &w.p().requests[i];
    let hot = u.hover(b) && !state.dragging();
    let checked = state.batch && state.checked.contains(&req.id);
    let on = if state.batch {
        checked
    } else {
        !w.special_pane() && req.id == w.tab().request.id
    };
    if on {
        u.gradient(
            b,
            11.,
            Color::hex(0xded7ff).alpha(0.92),
            Color::hex(0xeceaff).alpha(0.84),
            115.,
        );
        u.border(b, WHITE.alpha(0.78), 11.);
    } else if hot || drop {
        let heat = u.io.motion.heat(b, hot);
        u.fill(b, if drop { PALE } else { WHITE.alpha(0.9 * heat) }, 10.);
    }
    if drop {
        u.border(b, ACCENT.alpha(0.5), 10.);
    }
    let mut x = b.x + indent;
    if state.batch {
        check(u, r(b.x + 1., b.y, 23., b.h), checked, checked);
        u.hit(b, act(Action::Pick(i, false)));
        x += 26.;
    } else {
        u.hit(b, A::Open(i));
        x += if b.w < 186. { 5. } else { 12. };
    }
    let method_w = if b.w < 186. { 43. } else { 49. };
    u.text(
        r(x, b.y, method_w - 2., b.h),
        &req.method,
        if b.w < 186. { 10.4 } else { 11.3 },
        method_color(&req.method),
        true,
    );
    x += method_w;
    let width = (b.right() - x - if hot { 32. } else { 7. }).max(1.);
    let title = if req.name.is_empty() {
        "未命名接口"
    } else {
        &req.name
    };
    let title = &title[..title.floor_char_boundary(title.len().min(1024))];
    let fit = folio_cpui::truncate_end(title, width, |s| u.width(s, 13.3));
    u.text(
        r(x, b.y, width, b.h),
        &fit,
        13.3,
        if on { ACCENT } else { INK },
        on,
    );
    if hot {
        if fit != title {
            u.io.hint = title.into();
        }
        let src = if checked {
            Source::Checked
        } else {
            Source::One(req.id.clone())
        };
        u.tool(
            r(b.right() - 30., b.y + 3., 26., 26.),
            "more",
            act(Action::Menu(src)),
            "接口操作",
        );
    }
}

fn drag_hint(u: &mut Ui<'_, '_>, w: &Work) {
    let state = &w.library;
    let Some(d) = &state.drag else {
        return;
    };
    let (x, y) = u.mouse;
    let b = state.root_target();
    let root = b.contains(x, y);
    let verb = if d.copy { "复制" } else { "移动" };
    let title = match d.item {
        Kind::Request(i)
            if state.checked.len() > 1 && state.checked.contains(&w.p().requests[i].id) =>
        {
            format!("{verb} {} 项到", state.checked.len())
        }
        Kind::Request(i) if w.p().requests[i].quick && !d.copy => "转为接口并移到".into(),
        Kind::Folder(_) if state.tree.filtered() => format!("{verb}整个目录到"),
        _ => format!("{verb}到"),
    };
    if let Some(reason) = drop_issue(w, d, "") {
        u.fill(b, WHITE, 10.);
        u.border(b, LINE, 10.);
        u.center(
            b,
            if root { reason } else { "已在根目录" },
            12.5,
            MUTED,
            false,
        );
    } else {
        u.fill(b, if root { PALE } else { WHITE }, 10.);
        u.border(b, if root { ACCENT } else { LINE }, 10.);
        u.center(b, &format!("{title}根目录"), 12.5, ACCENT, true);
    }
    if root {
        return;
    }
    let Some(target) = destination(w, x, y) else {
        return;
    };
    let to = if target.is_empty() {
        "根目录"
    } else {
        &target
    };
    let issue = drop_issue(w, d, &target);
    let (label, icon, color) = if let Some(issue) = issue {
        (issue.to_owned(), "close", RED)
    } else {
        (
            format!("{title}   {to}"),
            if d.copy { "copy" } else { "folder" },
            ACCENT,
        )
    };
    let width = (u.width(&label, 12.) + 42.).min(state.view.w - 10.);
    let min = state.view.x + 5.;
    let left = (x - width / 2.).clamp(min, (state.view.right() - width - 5.).max(min));
    let top = if y < state.view.y + 44. {
        y + 18.
    } else {
        y - 44.
    };
    let badge = r(left, top, width, 27.);
    let text = folio_cpui::truncate_middle(&label, (width - 34.).max(0.), |s| u.width(s, 12.));
    u.f.within(u.clip, |f| {
        f.shadow(badge, 9., 5., 2., color.alpha(0.20), None)
    });
    u.fill(badge, color, 9.);
    u.icon(r(left + 8., top + 6., 15., 15.), icon, WHITE);
    u.text(
        r(left + 27., top, (width - 32.).max(0.), badge.h),
        &text,
        12.,
        WHITE,
        true,
    );
    // A short progress line tells the user that hovering will open the folder.
    if issue.is_none()
        && w.motion
        && let Some((_, deadline)) = d.hover
    {
        let now = Instant::now();
        let progress =
            (1. - deadline.saturating_duration_since(now).as_secs_f32() / 0.52).clamp(0., 1.);
        u.fill(
            r(left + 8., top + 24., (width - 16.) * progress, 1.5),
            WHITE.alpha(0.85),
            1.,
        );
        let at = now + Duration::from_millis(16);
        u.io.motion.next = Some(u.io.motion.next.map_or(at, |d| d.min(at)));
    }
}

// Open a folded target after a short dwell so nested destinations are
// accessible without cancelling the drag. Never auto-open a dragged subtree.
pub(super) fn expand_target(w: &mut Work, x: f32, y: f32, now: Instant) -> Option<Instant> {
    let s = &mut w.library;
    let hit = s.at(x, y);
    let over_root = s.root_target().contains(x, y);
    let d = s.drag.as_mut()?;
    let previous = d.hover.take();
    let Kind::Folder(i) = hit? else { return None };
    let path = s.tree.path(i);
    if !d.active
        || over_root
        || s.tree.open(path)
        || matches!(d.item, Kind::Folder(src) if prefixes(path).any(|p| p==s.tree.path(src)))
    {
        return None;
    }
    let deadline = previous
        .filter(|(target, _)| *target == i)
        .map_or(now + Duration::from_millis(520), |(_, time)| time);
    if now < deadline {
        d.hover = Some((i, deadline));
        return Some(deadline);
    }
    if !s.tree.filtered() {
        w.folded.remove(path);
    } else {
        let path = path.to_owned();
        s.tree.filtered_closed.remove(&path);
    }
    None
}

fn scroll_drag(u: &mut Ui<'_, '_>, w: &mut Work) {
    let view = w.library.view;
    let (x, y) = u.mouse;
    if !view.contains(x, y) || w.library.root_target().contains(x, y) {
        return;
    }
    let edge = if y < view.y + 24. {
        -1.
    } else if y > view.bottom() - 64. {
        1.
    } else {
        return;
    };
    let max = (w.library.tree.height + 40. - view.h).max(0.);
    let next = (w.tree_y + edge * 8.).clamp(0., max);
    if next != w.tree_y {
        w.tree_y = next;
        let at = Instant::now() + Duration::from_millis(16);
        u.io.motion.next = Some(u.io.motion.next.map_or(at, |d| d.min(at)));
    }
}

pub(crate) fn draw(u: &mut Ui<'_, '_>, w: &mut Work, area: Rect) {
    if area.w < 40. || area.h < 40. {
        return;
    }
    ensure(w);
    if w.library.dragging()
        && let Some(at) = expand_target(w, u.mouse.0, u.mouse.1, Instant::now())
    {
        u.io.motion.next = Some(u.io.motion.next.map_or(at, |d| d.min(at)));
    }
    catalog::follow_tab(w);
    let p = &w.projects[w.project];
    let active = &w.tabs[w.active].request.id;
    let show_request = !w.special_pane();
    let state = &mut w.library;
    let query = w.filter.trim().to_lowercase();
    if state
        .tree
        .update(p, &query, &w.folded, &state.module_id, &state.scope)
    {
        state.cancel_drag();
        if !state.checked.is_empty() {
            let valid: HashSet<_> = p
                .requests
                .iter()
                .filter(|r| r.module_id == state.module_id)
                .map(|r| r.id.as_str())
                .collect();
            state.checked.retain(|id| valid.contains(id.as_str()));
            state.recount(p);
        }
        state.anchor = None;
    }
    let mut view = area;
    if state.batch {
        view.y += 38.;
        view.h -= 38.;
    }
    state.view = view;
    let tree = &state.tree;
    let reveal = state.reveal.take();
    if (reveal.is_some() || (w.reveal_tab && !w.landing && show_request))
        && let Some(row) = tree.rows.iter().find(|r| match (r.kind, &reveal) {
            (Kind::Request(i), None) => p.requests[i].id == *active,
            (Kind::Folder(i), Some(path)) => tree.path(i) == path,
            (Kind::Section(section), Some(path)) => {
                section.key() == path || path.is_empty() && section == Section::Interfaces
            }
            _ => false,
        })
        && (row.y < w.tree_y || row.y + ROW > w.tree_y + view.h)
    {
        w.tree_y = row.y - view.h * 0.42;
    }
    let height = tree.height + if state.dragging() { 40. } else { 0. };
    if state.dragging() {
        scroll_drag(u, w);
    }
    w.tree_y = w.tree_y.clamp(0., (height - view.h).max(0.));
    w.library.top = w.tree_y;
    let state = &w.library;
    let tree = &state.tree;
    let old = u.clip;
    u.clip = old.intersect(area);
    if state.batch {
        controls(u, w, r(area.x, area.y, area.w, 36.));
    }
    u.clip = u.clip.intersect(view);
    let start = tree.rows.partition_point(|r| r.y + ROW <= w.tree_y);
    for row in &tree.rows[start..] {
        let y = view.y + row.y - w.tree_y;
        if y >= view.bottom() {
            break;
        }
        let step = if view.w < 190. { 9. } else { 14. };
        let indent = (row.depth as f32 * step).min((view.w - 134.).max(0.));
        let b = r(view.x + 2., y, view.w - 5., ROW - 1.);
        let drop = state.dragging()
            && u.hover(b)
            && !state.root_target().contains(u.mouse.0, u.mouse.1)
            && state.drag.as_ref().is_some_and(|d| {
                destination(w, u.mouse.0, u.mouse.1)
                    .is_some_and(|to| drop_issue(w, d, &to).is_none())
            });
        if row.depth > 1 && indent > 0. && view.w > 195. {
            let guide = view.x + indent + if state.batch { 24. } else { 3. };
            u.fill(r(guide, y, 1., ROW), LINE.alpha(0.75), 0.);
        }
        match row.kind {
            Kind::Folder(i) => folder(u, w, b, i, indent, drop),
            Kind::Request(i) => request(u, w, b, i, indent, drop),
            Kind::Section(section) => {
                sections::header(u, w, b, section, drop && section == Section::Interfaces)
            }
            Kind::Model(i) => sections::model(u, b, &tree.models[i]),
            Kind::Document(i) => sections::document(u, b, &w.p().documents[i]),
        }
    }
    if tree.rows.is_empty() {
        u.center(
            r(view.x, view.y + 33., view.w, 25.),
            "没有匹配的资源",
            12.,
            MUTED,
            false,
        );
    }
    u.scrollbar(view, height, w.tree_y);
    if state.dragging() {
        drag_hint(u, w);
    }
    u.clip = old;
}
