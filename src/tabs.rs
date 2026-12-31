//! Tab drags are visual only until release. Preserve the active document by
//! identity, including its editor state, request ticket and last response.
use crate::{
    ui::*,
    workbench::{Tab, Work},
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Drag {
    slots: Vec<Rect>,
    visible_width: f32,
    gesture: Option<Gesture>,
}

struct Gesture {
    uid: String,
    from: usize,
    start: (f32, f32),
    grab: f32,
    cursor: (f32, f32),
    moving: bool,
    last: Instant,
}

impl Drag {
    pub fn cancel(&mut self) -> bool {
        self.gesture.take().is_some_and(|g| g.moving)
    }
    pub fn begin(&mut self, i: usize, uid: &str, x: f32, y: f32) {
        let Some(slot) = self.slots.get(i) else {
            return;
        };
        self.gesture = Some(Gesture {
            uid: uid.to_owned(),
            from: i,
            start: (x, y),
            grab: x - slot.x,
            cursor: (x, y),
            moving: false,
            last: Instant::now(),
        });
    }
    pub fn moved(&mut self, x: f32, y: f32) -> bool {
        let Some(g) = self.gesture.as_mut() else {
            return false;
        };
        g.cursor = (x, y);
        g.moving |= (x - g.start.0).abs() >= 5.;
        g.moving
    }
    fn destination(&self, g: &Gesture, clip: Rect) -> Option<usize> {
        let (x, y) = g.cursor;
        if !clip.inset(-14., -18.).contains(x, y) {
            return None;
        }
        let center = x - g.grab + self.slots.get(g.from)?.w * 0.5;
        Some(
            self.slots
                .iter()
                .enumerate()
                .filter(|(i, b)| *i != g.from && center > b.x + b.w * 0.5)
                .count(),
        )
    }
    pub fn release(&mut self, tabs: &[Tab], clip: Rect) -> Option<A> {
        let g = self.gesture.take()?;
        if !g.moving {
            return None;
        }
        if tabs.get(g.from).is_some_and(|t| t.uid == g.uid)
            && let Some(to) = self.destination(&g, clip)
            && to != g.from
        {
            return Some(A::Reorder(g.from, to));
        }
        Some(A::Idle)
    }
}

pub fn reorder(w: &mut Work, from: usize, to: usize) {
    if from == to || from >= w.tabs.len() || to >= w.tabs.len() {
        return;
    }
    let tab = w.tabs.remove(from);
    w.tabs.insert(to, tab);
    w.active = match w.active {
        i if i == from => to,
        i if from < i && i <= to => i - 1,
        i if to <= i && i < from => i + 1,
        i => i,
    };
    w.reveal_tab = w.active == to;
}

pub fn menu(w: &Work, i: usize) -> Option<A> {
    let tab = w.tabs.get(i)?;
    let mut items = vec![(
        if tab.pinned {
            "取消固定"
        } else {
            "固定标签"
        }
        .into(),
        A::TogglePin(i),
    )];
    if i != 0 {
        items.push(("移到最左侧".into(), A::Reorder(i, 0)));
    }
    if i + 1 < w.tabs.len() {
        items.push(("移到最右侧".into(), A::Reorder(i, w.tabs.len() - 1)));
    }
    if i == w.active {
        items.push(("复制请求".into(), A::Duplicate));
        items.push(("编辑名称和目录".into(), A::SaveAs));
        if !tab.media_link && !tab.request.url.trim().is_empty() {
            if tab.running.is_none() {
                items.push(("预览请求代码".into(), A::CodeDraft));
            }
            items.push(("复制为 cURL".into(), A::CopyCurl));
        }
    }
    // The context menu can be opened on a background tab. These actions
    // intentionally resolve the saved definition by ID, never the active tab.
    if let Some(req) = w
        .p()
        .requests
        .iter()
        .find(|r| !r.quick && r.id == tab.request.id)
    {
        use crate::{library::Action, resources::Page};
        items.push((
            "查看接口文档".into(),
            A::Library(Action::Read(Page::Endpoint(req.id.clone()))),
        ));
        items.push((
            "新建单接口用例".into(),
            A::Library(Action::SingleCase(req.id.clone())),
        ));
    }
    if !tab.pinned {
        items.push(("关闭此标签".into(), A::Close(i)));
    }
    Some(A::Select(items))
}

fn label(u: &mut Ui, slot: Rect, tab: &Tab, on: bool) {
    let method = &tab.request.method;
    let mw = (u.width(method, 11.3) + 3.).min(62.);
    u.text(
        r(slot.x + 10., slot.y, mw, slot.h),
        method,
        11.3,
        method_color(method),
        true,
    );
    let area = r(slot.x + 16. + mw, slot.y, slot.w - mw - 45., slot.h);
    let name = folio_cpui::truncate_end(tab.name(), area.w, |s| u.width(s, 13.3));
    u.text(area, &name, 13.3, if on { INK } else { MUTED }, on);
    if u.hover(slot) {
        u.io.hint = format!("{}   ·   拖动排序，右键查看更多", tab.name());
    }
}

pub fn strip(u: &mut Ui, w: &mut Work, clip: Rect) -> (f32, f32) {
    let drag = &mut w.tab_drag;
    let mut x = 0.;
    drag.slots.clear();
    for tab in &w.tabs {
        let width = (u.width(tab.name(), 13.3) + 98.).clamp(137., 224.);
        drag.slots.push(r(x + 1., clip.y + 7., width - 6., 34.));
        x += width;
    }
    let total = x;
    let active = drag.slots[w.active];
    let shrinking = clip.w < drag.visible_width;
    drag.visible_width = clip.w;
    if w.reveal_tab || shrinking && drag.gesture.is_none() {
        w.tab_x = w.tab_x.min(active.x - 1.).max(active.right() + 5. - clip.w);
        w.reveal_tab = false;
    }
    if let Some(g) = drag.gesture.as_mut().filter(|g| g.moving) {
        let now = Instant::now();
        let dt = now.duration_since(g.last).as_secs_f32().min(0.032);
        g.last = now;
        let (x, y) = g.cursor;
        if clip.inset(-14., -18.).contains(x, y) {
            let speed = (x - clip.right() + 36.).max(0.) - (clip.x + 36. - x).max(0.);
            let next = (w.tab_x + dt * speed * 14.).clamp(0., (total - clip.w).max(0.));
            if next != w.tab_x {
                w.tab_x = next;
                let tick = now + Duration::from_millis(16);
                u.io.motion.next = Some(u.io.motion.next.map_or(tick, |t| t.min(tick)));
            }
        }
    }
    w.tab_x = w.tab_x.clamp(0., (total - clip.w).max(0.));
    let origin = clip.x - w.tab_x;
    for slot in &mut drag.slots {
        slot.x += origin;
    }
    let gesture = drag
        .gesture
        .as_ref()
        .filter(|g| g.moving && w.tabs.get(g.from).is_some_and(|t| t.uid == g.uid));
    u.clip = clip;
    let selection = u.slide("request-label", active);
    if gesture.is_none_or(|g| g.from != w.active) {
        let focus = r(origin + selection.x, selection.y, selection.w, selection.h);
        u.glass(focus, 12.);
        u.border(focus, ACCENT.alpha(0.17), 12.);
    }
    for (i, (tab, &slot)) in w.tabs.iter().zip(&drag.slots).enumerate() {
        if slot.right() < clip.x || slot.x >= clip.right() {
            continue;
        }
        u.hit(slot, A::Tab(i));
        if gesture.is_some_and(|g| g.from == i) {
            u.fill(slot, ACCENT.alpha(0.055), 11.);
            u.border(slot, ACCENT.alpha(0.21), 11.);
            continue;
        }
        let on = i == w.active;
        if !on && u.hover(slot) && gesture.is_none() {
            let heat = u.io.motion.heat(slot, true);
            u.fill(slot, WHITE.alpha(0.93 * heat), 10.)
        }
        label(u, slot, tab, on);
        let close = r(slot.right() - 25., slot.y + 6., 22., 22.);
        if tab.pinned {
            u.tool(close, "pin", A::TogglePin(i), "取消固定")
        } else if (tab.dirty || tab.running.is_some()) && !u.hover(close) {
            u.fill(
                close.inset(7.5, 7.5),
                if tab.running.is_some() { GREEN } else { ACCENT },
                5.,
            )
        } else if on || u.hover(slot) {
            u.tool(close, "close", A::Close(i), "关闭标签")
        }
    }
    if let Some(g) = gesture {
        let mut float = drag.slots[g.from];
        float.x = (g.cursor.0 - g.grab).clamp(clip.x, (clip.right() - float.w).max(clip.x));
        let target = drag.destination(g, clip);
        float.y -= 3.;
        u.f.within(clip, |f| {
            f.shadow(float, 12., 6., 2., Color::hex(0x141838).alpha(0.16), None)
        });
        u.fill(float, WHITE.alpha(0.98), 12.);
        let accent = if target.is_some() { ACCENT } else { MUTED };
        u.border(float, accent.alpha(0.5), 12.);
        label(u, float, &w.tabs[g.from], true);
        u.icon(
            r(float.right() - 23., float.y + 10., 14., 14.),
            if target.is_some() { "drag" } else { "close" },
            accent,
        );
        if let Some(to) = target
            && to != g.from
        {
            let target = drag.slots[to];
            let x = if to < g.from {
                target.x - 3.
            } else {
                target.right() + 3.
            };
            let mark = u.slide(
                "tab-drop",
                r(
                    x.clamp(clip.x + 2., clip.right() - 2.) - 1.5,
                    clip.y + 5.,
                    3.,
                    38.,
                ),
            );
            u.fill(mark, ACCENT, 1.5);
            for y in [mark.y, mark.bottom()] {
                u.fill(r(mark.x - 1.5, y - 3., 6., 6.), ACCENT, 3.);
            }
        }
        u.io.hint.clear();
    }
    (origin + total, total)
}
