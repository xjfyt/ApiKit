//! Request library. Each folder path remains a plain project string, so a nested
//! collection round-trips without migration, including implicit parent nodes.
mod operations;
mod paint;
#[cfg(test)]
mod tests;
mod tree;

use crate::{
    ui::*,
    workbench::{Modal, Work},
};
use std::collections::HashSet;
use tree::{Kind, Tree};
use winit::keyboard::ModifiersState;

pub(crate) use paint::{draw, toggle_button};
pub(crate) use tree::prefixes;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    One(String),
    Folder(String),
    Checked,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Batch,
    Pick(usize, bool),
    Group(Option<usize>),
    Fold(String),
    Menu(Source),
    Targets(Source, bool),
    Transfer(Source, String, bool),
    NewChild(String),
    NewRequest(String),
}

fn act(action: Action) -> A {
    A::Library(action)
}

struct Drag {
    start: (f32, f32),
    item: Kind,
    hover: Option<(usize, std::time::Instant)>,
    active: bool,
    range: bool,
    toggle: bool,
    copy: bool,
}

#[derive(Default)]
pub struct State {
    project: String,
    tree: Tree,
    batch: bool,
    checked: HashSet<String>,
    // Prefix sums in tree.results order keep every visible folder's selected
    // count O(1), even while scrolling large, deeply nested collections.
    counts: Vec<usize>,
    anchor: Option<String>,
    reveal: Option<String>,
    drag: Option<Drag>,
    view: Rect,
    top: f32,
}

impl State {
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }
    fn batch(&mut self, enabled: bool) {
        self.batch = enabled;
        self.checked.clear();
        self.counts.clear();
        self.anchor = None;
    }
    fn recount(&mut self, project: &apikit_core::Project) {
        self.counts.clear();
        if !self.checked.is_empty() {
            let mut n = 0;
            self.counts.push(n);
            for &i in &self.tree.results {
                n += usize::from(
                    project
                        .requests
                        .get(i)
                        .is_some_and(|q| self.checked.contains(&q.id)),
                );
                self.counts.push(n);
            }
        }
    }
    fn selected(&self, range: &std::ops::Range<usize>) -> usize {
        if self.counts.is_empty() {
            0
        } else {
            self.counts[range.end] - self.counts[range.start]
        }
    }
    fn at(&self, x: f32, y: f32) -> Option<Kind> {
        if !self.view.contains(x, y) {
            return None;
        }
        self.tree.at(y - self.view.y + self.top)
    }
    fn root_target(&self) -> Rect {
        r(
            self.view.x + 3.,
            self.view.bottom() - 37.,
            self.view.w - 6.,
            33.,
        )
    }
    fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.active)
    }
}

fn ensure(w: &mut Work) {
    if w.library.project != w.p().id {
        w.library = State {
            project: w.p().id.clone(),
            ..Default::default()
        };
    }
}

fn available(w: &Work) -> bool {
    w.nav == 0 && !w.hidden && w.modal.is_none() && w.popup.is_none()
}

pub fn reveal_folder(w: &mut Work, path: &str) {
    ensure(w);
    w.hidden = false;
    w.filter.clear();
    for p in prefixes(path) {
        w.folded.remove(p);
    }
    w.library.reveal = Some(path.to_owned());
}

pub fn validate_path(path: &str) -> Result<(), String> {
    if path.split('/').any(|part| part.trim().is_empty()) {
        return Err("请填写目录名，层级之间用 / 分隔".into());
    }
    if path.split('/').count() > prefixes(path).count() {
        return Err("目录最多支持 32 层".into());
    }
    Ok(())
}

fn check_folder(p: &apikit_core::Project, path: &str) -> Result<(), String> {
    validate_path(path)?;
    if p.folders
        .iter()
        .chain(p.requests.iter().map(|q| &q.folder))
        .any(|existing| existing.starts_with(path) && prefixes(existing).any(|p| p == path))
    {
        return Err("目录已存在".into());
    }
    Ok(())
}

pub fn create_folder(w: &mut Work, path: String) -> Result<(), String> {
    check_folder(w.p(), &path)?;
    let revision = w.p().revision;
    w.projects[w.project].folders.push(path.clone());
    if let Err(e) = w.save_project() {
        let p = &mut w.projects[w.project];
        p.folders.pop();
        p.revision = revision;
        return Err(e);
    }
    reveal_folder(w, &path);
    Ok(())
}

pub fn escape(w: &mut Work) -> bool {
    if w.library.drag.take().is_some() {
        return true;
    }
    if available(w) && w.library.batch {
        w.library.batch(false);
        return true;
    }
    false
}

fn source(w: &Work, item: Kind) -> Option<Source> {
    match item {
        Kind::Folder(i) => Some(Source::Folder(w.library.tree.path(i).to_owned())),
        Kind::Request(i) => {
            let id = &w.p().requests.get(i)?.id;
            Some(if w.library.checked.contains(id) {
                Source::Checked
            } else {
                Source::One(id.clone())
            })
        }
        _ => None,
    }
}

pub fn context(w: &Work, x: f32, y: f32) -> Option<A> {
    if !available(w) || !w.tree_area.contains(x, y) {
        return None;
    }
    let item = w.library.at(x, y)?;
    Some(act(Action::Menu(source(w, item)?)))
}

pub fn press(w: &mut Work, h: &A, x: f32, y: f32, keys: ModifiersState) {
    w.library.cancel_drag();
    if !available(w) || !w.tree_area.contains(x, y) {
        return;
    }
    if !matches!(
        h,
        A::Open(_) | A::Folder(_) | A::Library(Action::Pick(_, _) | Action::Fold(_))
    ) {
        return;
    }
    let Some(item @ (Kind::Request(_) | Kind::Folder(_))) = w.library.at(x, y) else {
        return;
    };
    if matches!(item,Kind::Folder(i) if w.library.tree.path(i).is_empty()) {
        return;
    }
    w.library.drag = Some(Drag {
        start: (x, y),
        item,
        hover: None,
        active: false,
        range: keys.shift_key(),
        toggle: keys.super_key() || keys.control_key(),
        copy: keys.alt_key(),
    });
}

pub fn moved(w: &mut Work, x: f32, y: f32) -> bool {
    let Some(d) = &mut w.library.drag else {
        return false;
    };
    if !d.active && (x - d.start.0).hypot(y - d.start.1) < 5. {
        return false;
    }
    d.active = true;
    true
}

fn destination(w: &Work, x: f32, y: f32) -> Option<String> {
    if !w.tree_area.contains(x, y) {
        return None;
    }
    if w.library.root_target().contains(x, y) {
        return Some(String::new());
    }
    match w.library.at(x, y)? {
        Kind::Folder(i) => Some(w.library.tree.path(i).to_owned()),
        Kind::Request(i) => Some(w.p().requests.get(i)?.folder.clone()),
        _ => None,
    }
}

pub fn release(w: &mut Work, x: f32, y: f32) -> Option<A> {
    let d = w.library.drag.take()?;
    if !available(w) {
        return Some(A::Idle);
    }
    if !d.active {
        if (d.range || d.toggle)
            && let Kind::Request(i) = d.item
            && w.library.at(x, y) == Some(d.item)
        {
            return Some(act(Action::Pick(i, d.range)));
        }
        return None;
    }
    // Releasing outside the request list always cancels the drag. Never
    // activate the control which happens to be under the pointer on release.
    let (Some(target), Some(src)) = (destination(w, x, y), source(w, d.item)) else {
        return Some(A::Idle);
    };
    Some(act(Action::Transfer(src, target, d.copy)))
}

fn picked(w: &mut Work, i: usize, range: bool) -> Result<(), String> {
    let p = &w.projects[w.project];
    let id = &p.requests.get(i).ok_or("接口不存在")?.id;
    let state = &mut w.library;
    state.batch = true;
    let order = &state.tree.order;
    if range
        && let Some(anchor) = state.anchor.as_ref()
        && let Some(a) = order
            .iter()
            .position(|j| p.requests.get(*j).is_some_and(|r| &r.id == anchor))
        && let Some(b) = order.iter().position(|j| *j == i)
    {
        for &index in &order[a.min(b)..=a.max(b)] {
            if let Some(r) = p.requests.get(index) {
                state.checked.insert(r.id.clone());
            }
        }
    } else {
        if !state.checked.remove(id) {
            state.checked.insert(id.clone());
        }
        state.anchor = Some(id.clone());
    }
    state.recount(p);
    Ok(())
}

fn group(w: &mut Work, folder: Option<usize>) -> Result<(), String> {
    let p = &w.projects[w.project];
    let state = &mut w.library;
    let rows = if let Some(i) = folder {
        let f = state.tree.folders.get_index(i).ok_or("目录不存在")?.1;
        &state.tree.results[f.range.clone()]
    } else {
        &state.tree.results
    };
    state.batch = true;
    let mut ids = rows
        .iter()
        .filter_map(|&i| p.requests.get(i).map(|r| &r.id));
    let all = ids.clone().all(|id| state.checked.contains(id));
    for id in ids.by_ref() {
        if all {
            state.checked.remove(id);
        } else {
            state.checked.insert(id.clone());
        }
    }
    state.anchor = None;
    state.recount(p);
    Ok(())
}

fn targets(w: &Work, src: &Source, copy: bool) -> Vec<(String, A)> {
    let label = if copy { "复制到" } else { "移动到" };
    let mut items = Vec::new();
    let mut add = |path: &str| {
        if let Source::Folder(name) = src
            && path
                .strip_prefix(name)
                .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
        {
            return;
        }
        let name = if path.is_empty() { "根目录" } else { path };
        items.push((
            format!("{label}   {name}"),
            act(Action::Transfer(src.clone(), path.to_owned(), copy)),
        ));
    };
    add("");
    for path in w.library.tree.folders.keys().filter(|s| !s.is_empty()) {
        add(path);
    }
    items
}

fn menu(w: &Work, src: Source) -> Vec<(String, A)> {
    let mut items = Vec::new();
    match &src {
        Source::One(id) => {
            let Some(i) = w.p().requests.iter().position(|r| r.id == *id) else {
                return items;
            };
            items.push(("打开接口".to_owned(), A::Open(i)));
            items.push(("加入多选".to_owned(), act(Action::Pick(i, false))));
        }
        Source::Folder(path) => {
            items.push(("在此新建接口".into(), act(Action::NewRequest(path.clone()))));
            if !path.is_empty() {
                items.push(("新建子目录…".into(), act(Action::NewChild(path.clone()))));
            }
            if let Some(i) = w.library.tree.folders.get_index_of(path)
                && !w.library.tree.folders[i].range.is_empty()
            {
                let range = &w.library.tree.folders[i].range;
                let verb = if w.library.selected(range) == range.len() {
                    "取消选择"
                } else {
                    "选择"
                };
                let scope = if w.library.tree.query.is_empty() {
                    "目录内接口"
                } else {
                    "目录内匹配的接口"
                };
                items.push((format!("{verb}{scope}"), act(Action::Group(Some(i)))));
            }
            if path.is_empty() {
                return items;
            }
        }
        Source::Checked => {}
    }
    let name = match &src {
        Source::Folder(_) => "整个目录".into(),
        Source::One(_) => "接口".into(),
        Source::Checked => format!("{} 个接口", w.library.checked.len()),
    };
    items.push((
        format!("移动{name}到…"),
        act(Action::Targets(src.clone(), false)),
    ));
    items.push((format!("复制{name}到…"), act(Action::Targets(src, true))));
    items
}

fn transfer(w: &mut Work, src: Source, to: String, copy: bool) -> Result<(), String> {
    let (ids, folder) = match &src {
        Source::Checked => (w.library.checked.iter().cloned().collect::<Vec<_>>(), None),
        Source::One(id) => (vec![id.clone()], None),
        Source::Folder(path) => (Vec::new(), Some(path.as_str())),
    };
    let (count, dest) = operations::transfer(w, &ids, folder, &to, copy)?;
    let verb = if copy { "复制" } else { "移动" };
    let name = if folder.is_some() {
        "目录".to_owned()
    } else {
        format!("{count} 个接口")
    };
    let label = if to.is_empty() { "根目录" } else { &to };
    if let Some(original) = folder
        && !copy
    {
        w.folded.retain(|key| {
            !key.strip_prefix(original)
                .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
        });
    }
    w.library.batch(false);
    reveal_folder(w, &dest);
    w.notice(format!("已{verb}{name}到「{label}」"));
    Ok(())
}

pub fn apply(w: &mut Work, action: Action, anchor: Rect) -> Result<(), String> {
    ensure(w);
    match action {
        Action::Batch => w.library.batch(!w.library.batch),
        Action::Pick(i, range) => picked(w, i, range)?,
        Action::Group(i) => group(w, i)?,
        Action::Fold(path) => {
            let closed = &mut w.library.tree.filtered_closed;
            if !closed.remove(&path) {
                closed.insert(path);
            }
        }
        Action::Transfer(src, to, copy) => transfer(w, src, to, copy)?,
        Action::Menu(src) => w.command(A::Select(menu(w, src)), anchor)?,
        Action::Targets(src, copy) => w.command(A::Select(targets(w, &src, copy)), anchor)?,
        Action::NewRequest(path) => {
            w.command(A::New, anchor)?;
            w.t().request.folder = path;
        }
        Action::NewChild(path) => w.show(Modal::NewFolder, format!("{path}/"), ""),
    }
    Ok(())
}
