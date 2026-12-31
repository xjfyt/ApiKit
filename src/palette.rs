//! Search the current project and switch by local project name. Only the open
//! sheet owns the index. Entries never contain payloads or executable jobs.
mod catalog;
mod commands;
mod matching;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    automation, library,
    resources::{Action as Resource, Page},
    ui::*,
    workbench::{Modal, Work},
};
use catalog::{Entry, Target};
use matching::Query;
pub(crate) use view::draw;
use winit::keyboard::NamedKey;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Open,
    Clear,
    Filter(Scope),
    Pick(usize),
    Accept,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Projects,
    Tabs,
    Requests,
    Quick,
    Modules,
    Folders,
    Documents,
    Models,
    Tests,
    Settings,
    Commands,
}

#[derive(Default)]
pub struct State {
    catalog: Vec<Entry>,
    indexed_endpoints: bool,
    results: Vec<(i32, usize)>,
    scope: Scope,
    query: Option<String>,
    selected: usize,
    reveal: bool,
    visible: usize,
    mouse: Option<(f32, f32)>,
}

impl State {
    fn update(&mut self, value: &str) {
        if self.query.as_deref() == Some(value) {
            return;
        }
        self.selected = 0;
        self.reveal = true;
        self.results.clear();
        // Avoid keeping another full copy of a pasted payload. Matching
        // only the first part could activate a command unintentionally.
        if value.len() > 2048 {
            self.query = None;
            return;
        }
        self.query = Some(value.to_owned());
        let query = Query::new(value);
        for (i, row) in self.catalog.iter().enumerate() {
            if row.includes(self.scope)
                && let Some(score) = query.score(&row.title, &row.detail, &row.tags)
            {
                self.results.push((score, i));
            }
        }
        // Match ties use the original order, giving an already-open tab
        // priority over a saved request and keeping keyboard navigation stable.
        if !query.is_empty() {
            self.results
                .sort_unstable_by(|(a, i), (b, j)| b.cmp(a).then(i.cmp(j)));
        }
    }
}

pub fn navigate(w: &mut Work, key: NamedKey) -> bool {
    if w.modal != Some(Modal::Palette) {
        return false;
    }
    let state = &mut w.palette;
    state.update(&w.entry);
    let last = state.results.len().saturating_sub(1);
    let step = state.visible.max(1);
    state.selected = match key {
        NamedKey::ArrowDown if state.selected >= last => 0,
        NamedKey::ArrowDown => state.selected + 1,
        NamedKey::ArrowUp if state.selected == 0 => last,
        NamedKey::ArrowUp => state.selected - 1,
        NamedKey::PageDown => (state.selected + step).min(last),
        NamedKey::PageUp => state.selected.saturating_sub(step),
        _ => return false,
    };
    state.reveal = true;
    true
}

pub fn apply(w: &mut Work, action: Action) -> Result<(), String> {
    if action == Action::Open {
        if w.modal.is_none() {
            w.palette = State {
                catalog: catalog::build(w),
                ..State::default()
            };
            w.show(Modal::Palette, "", "");
        }
        return Ok(());
    }
    if w.modal != Some(Modal::Palette) {
        return Ok(());
    }
    // Keep normal search to one entry per request. Only the documents
    // filter needs a second destination based on the saved definition.
    if action == Action::Filter(Scope::Documents) && !w.palette.indexed_endpoints {
        catalog::append_endpoints(&mut w.palette.catalog, &w.projects[w.project]);
        w.palette.indexed_endpoints = true;
    }
    let state = &mut w.palette;
    match action {
        Action::Open => unreachable!(),
        Action::Clear => {
            w.entry.clear();
            w.banner.clear();
            state.query = None;
        }
        Action::Filter(scope) => {
            state.scope = scope;
            state.query = None;
        }
        Action::Accept | Action::Pick(_) => {
            // The keyboard can commit before the first frame after an edit.
            // A pointer hit, on the other hand, must still address that frame.
            if matches!(action, Action::Pick(_)) && state.query.as_deref() != Some(&w.entry) {
                return Ok(());
            }
            state.update(&w.entry);
            let selected = match action {
                Action::Pick(index) => index,
                _ => state.selected,
            };
            let Some(&(_, i)) = state.results.get(selected) else {
                return Ok(());
            };
            let target = state.catalog[i].target.clone();
            w.dismiss();
            open(w, target)?;
        }
    }
    Ok(())
}

fn open(w: &mut Work, target: Target) -> Result<(), String> {
    let command = |w: &mut Work, action| w.command(action, Rect::default());
    match target {
        Target::Project(id) => {
            let index = w
                .projects
                .iter()
                .position(|p| p.id == id)
                .ok_or("项目已移除")?;
            command(w, A::ChooseProject(index))
        }
        Target::Tab(i) | Target::Request(i) => {
            let action = if matches!(target, Target::Tab(_)) {
                w.tabs.get(i).ok_or("标签已关闭")?;
                A::Tab(i)
            } else {
                A::Open(i)
            };
            command(w, A::Nav(0))?;
            command(w, action)?;
            // Explicit search supersedes a manually selected module, even
            // when the user reselects the same open tab.
            let module = w.tab().request.module_id.clone();
            library::select_module(w, &module);
            Ok(())
        }
        Target::Module(id) => {
            command(w, A::Nav(0))?;
            library::select_module(w, &id);
            w.hidden = false;
            Ok(())
        }
        Target::Folder(module, path) => {
            command(w, A::Nav(0))?;
            library::select_module(w, &module);
            library::reveal_folder(w, &path);
            Ok(())
        }
        Target::Resource(page) => {
            let p = w.p();
            let module = match &page {
                Page::Doc(id) => p
                    .documents
                    .iter()
                    .find(|doc| &doc.id == id)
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
            command(w, A::Nav(4))?;
            library::select_module(w, &module);
            w.hidden = false;
            command(w, A::Resource(Resource::Show(page)))
        }
        Target::Test(test) => {
            // A run can finish while the palette stays open, moving old
            // reports down the list. Resolve the original id at activation.
            let action = test.resolve(w.p())?;
            command(w, A::Nav(1))?;
            command(w, action)?;
            automation::reveal(w);
            Ok(())
        }
        Target::Setting(i) => command(w, A::SettingsPage(i)),
        Target::Command(index) => commands::open(w, index),
    }
}
