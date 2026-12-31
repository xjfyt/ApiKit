//! Request library. Each folder path remains a plain project string, so a nested
//! collection round-trips without migration, including implicit parent nodes.
mod catalog;
mod operations;
mod paint;
mod sidebar;
mod storage;
#[cfg(test)]
mod tests;
mod tree;

use crate::{
    resources::{Action as Resource, Page},
    ui::*,
    workbench::{Modal, Work},
};
use std::collections::HashSet;
use tree::{Kind, Tree};
use winit::keyboard::ModifiersState;

pub use catalog::{Create, activate, reveal_doc, reveal_model, select_module};
use catalog::{menu, targets};
use paint::draw;
pub use sidebar::{create_menu, sidebar};
use storage::folders_mut;
pub use storage::{create_folder, folders, new_request, save_request, validate_path};
pub(crate) use tree::{Scope, Section, prefixes};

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
    Read(Page),
    SingleCase(String),
    Targets(Source, bool),
    Transfer(Source, String, bool),
    NewChild(String),
    NewRequest(String),
    Create,
    Add(Create),
    Quick,
    Modules,
    SelectModule(String),
    MoveOptions(String),
    ChangeModule(String, String),
    Filters,
    Filter(Scope),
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
    pub module_id: String,
    scope: Scope,
    manual_tab: Option<String>,
    saved_folds: std::collections::HashMap<String, HashSet<String>>,
    menu_anchor: Rect,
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
        catalog::compact(w);
    }
}

fn available(w: &Work) -> bool {
    w.nav == 0 && !w.hidden && w.modal.is_none() && w.popup.is_none()
}

pub fn reveal_folder(w: &mut Work, path: &str) {
    catalog::reveal_section(w, Section::Interfaces);
    for p in prefixes(path) {
        w.folded.remove(p);
    }
    w.library.reveal = Some(path.to_owned());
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
    match item {
        Kind::Model(i) => {
            let key = w.library.tree.models.get(i)?.clone();
            Some(A::Select(vec![
                (
                    "编辑数据模型".into(),
                    A::Resource(Resource::EditModel(key.clone())),
                ),
                (
                    "查看模型文档".into(),
                    act(Action::Read(Page::Model(key.clone()))),
                ),
                ("预览与复制 JSON".into(), A::Model(key)),
            ]))
        }
        Kind::Document(i) => {
            let id = w.p().documents.get(i)?.id.clone();
            Some(A::Select(vec![
                (
                    "编辑 Markdown 文档".into(),
                    A::Resource(Resource::EditDoc(id.clone())),
                ),
                ("阅读文档".into(), act(Action::Read(Page::Doc(id)))),
            ]))
        }
        _ => Some(act(Action::Menu(source(w, item)?))),
    }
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
        Kind::Request(i) => w
            .p()
            .requests
            .get(i)
            .filter(|r| !r.quick)
            .map(|r| r.folder.clone()),
        Kind::Section(Section::Interfaces) => Some(String::new()),
        _ => None,
    }
}

// Fast checks shared by the drag indicator and pointer release. The store
// still validates all conflicts against current project and draft names.
fn drop_issue(w: &Work, drag: &Drag, to: &str) -> Option<&'static str> {
    match drag.item {
        Kind::Folder(i) => {
            let source = w.library.tree.path(i);
            if prefixes(to).any(|part| part == source) {
                return Some("不能放入自身或下级目录");
            }
            if !drag.copy && source.rsplit_once('/').map_or("", |(parent, _)| parent) == to {
                return Some("已在该目录");
            }
        }
        Kind::Request(i) if !drag.copy => {
            let req = w.p().requests.get(i)?;
            let batch = w.library.checked.len() > 1 && w.library.checked.contains(&req.id);
            if !batch && !req.quick && req.folder == to {
                return Some("已在该目录");
            }
        }
        _ => {}
    }
    None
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
    if drop_issue(w, &d, &target).is_some() {
        return Some(A::Idle);
    }
    Some(act(Action::Transfer(src, target, d.copy)))
}

fn picked(w: &mut Work, i: usize, range: bool) -> Result<(), String> {
    let p = &w.projects[w.project];
    let state = &mut w.library;
    let id = &p
        .requests
        .get(i)
        .filter(|r| r.module_id == state.module_id)
        .ok_or("接口不存在或所属模块已改变")?
        .id;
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
    if w.modal == Some(Modal::Create) {
        w.dismiss();
    }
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
        Action::Read(page) => {
            let p = w.p();
            let module = match &page {
                Page::Doc(id) => p
                    .documents
                    .iter()
                    .find(|d| &d.id == id)
                    .ok_or("文档已移除")?
                    .module_id
                    .clone(),
                Page::Model(name) if p.models.contains_key(name) => {
                    p.model_modules.get(name).cloned().unwrap_or_default()
                }
                Page::Endpoint(id) => p
                    .requests
                    .iter()
                    .find(|r| !r.quick && &r.id == id)
                    .ok_or("接口已移除")?
                    .module_id
                    .clone(),
                _ => return Err("资源已移除".into()),
            };
            w.command(A::Nav(4), anchor)?;
            select_module(w, &module);
            w.hidden = false;
            w.command(A::Resource(Resource::Show(page)), anchor)?;
        }
        Action::SingleCase(id) => {
            let index = w
                .p()
                .requests
                .iter()
                .position(|q| q.id == id && !q.quick)
                .ok_or("接口已移除")?;
            w.command(A::Nav(1), anchor)?;
            w.command(A::Auto(crate::automation::Action::Single(index)), anchor)?;
        }
        Action::Targets(src, copy) => w.command(A::Select(targets(w, &src, copy)), anchor)?,
        Action::NewRequest(path) => {
            w.command(A::New, anchor)?;
            w.t().request.quick = false;
            w.t().request.folder = path;
        }
        Action::NewChild(path) => w.show(Modal::NewFolder, format!("{path}/"), ""),
        Action::Quick => w.command(A::New, anchor)?,
        Action::Create => {
            w.library.menu_anchor = anchor;
            w.show(Modal::Create, "", "");
        }
        Action::Add(item) => w.command(item.action(), anchor)?,
        Action::Modules => w.command(A::Select(catalog::modules(w, None)), anchor)?,
        Action::SelectModule(module) => select_module(w, &module),
        Action::MoveOptions(id) => w.command(A::Select(catalog::modules(w, Some(&id))), anchor)?,
        Action::ChangeModule(id, module) => {
            operations::change_module(w, &id, &module)?;
            select_module(w, &module);
            w.notice("已移动到目标模块");
        }
        Action::Filters => w.command(A::Select(catalog::filters(w)), anchor)?,
        Action::Filter(scope) => {
            w.library.scope = scope;
            w.tree_y = 0.;
        }
    }
    Ok(())
}
