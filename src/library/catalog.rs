//! The project switcher and the module picker are independent. A manually
//! selected module can stay open while a previous tab is still being edited.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Create {
    Module,
    Folder,
    Model,
    Markdown,
    Curl,
    Import,
}

impl Create {
    pub(super) fn action(self) -> A {
        match self {
            Self::Module => A::Resource(Resource::NewModule),
            Self::Folder => A::NewFolder,
            Self::Model => A::Resource(Resource::NewModel),
            Self::Markdown => A::Resource(Resource::NewDoc),
            Self::Curl => A::Curl,
            Self::Import => A::Import,
        }
    }
}

/// Leave all resource groups reachable in a long imported collection. Only
/// initialize on entry so expanding one branch never closes another.
pub(super) fn compact(w: &mut Work) {
    let rows = w.projects[w.project]
        .requests
        .iter()
        .filter(|q| q.module_id == w.library.module_id && !q.quick);
    if rows.clone().take(13).count() <= 12 {
        return;
    }
    let active = &w.tabs[w.active].request;
    for q in rows {
        if let Some(root) = prefixes(&q.folder).next().filter(|s| !s.is_empty())
            && (active.module_id != w.library.module_id
                || !prefixes(&active.folder).any(|p| p == root))
        {
            w.folded.insert(root.to_owned());
        }
    }
}

pub fn select_module(w: &mut Work, module: &str) {
    ensure(w);
    let module = if module.is_empty() || w.p().modules.iter().any(|m| m.id == module) {
        module
    } else {
        ""
    };
    if w.library.module_id != module {
        let previous = std::mem::replace(&mut w.library.module_id, module.to_owned());
        w.library.batch(false);
        w.library.cancel_drag();
        let (auto, api) = std::mem::take(&mut w.folded)
            .into_iter()
            .partition(|key| key.starts_with("\0test-"));
        w.library.saved_folds.insert(previous, api);
        w.folded = auto;
        if let Some(rows) = w.library.saved_folds.remove(module) {
            w.folded.extend(rows);
        } else {
            compact(w);
        }
    }
    w.library.manual_tab =
        (w.tab().request.module_id != module).then(|| w.tab().request.id.clone());
    w.library.scope = Scope::All;
    w.library.reveal = None;
    w.filter.clear();
    w.tree_y = 0.;
}

pub(super) fn reveal_section(w: &mut Work, section: Section) {
    ensure(w);
    w.hidden = false;
    w.library.scope = Scope::All;
    w.filter.clear();
    w.folded.remove(section.key());
    w.library.reveal = Some(section.key().to_owned());
}

pub fn reveal_model(w: &mut Work, module: &str) {
    select_module(w, module);
    reveal_section(w, Section::Models);
}
pub fn reveal_doc(w: &mut Work, module: &str) {
    select_module(w, module);
    reveal_section(w, Section::Documents);
}

pub fn activate(w: &mut Work) {
    ensure(w);
    if w.library.module_id != w.tab().request.module_id {
        let module = w.tab().request.module_id.clone();
        select_module(w, &module);
    }
    w.library.manual_tab = None;
    w.library.reveal = None;
    let visible = match &w.library.scope {
        Scope::Method(method) => w.tab().request.method.eq_ignore_ascii_case(method),
        Scope::Section(Section::Interfaces) => !w.tab().request.quick,
        Scope::Section(Section::Quick) => w.tab().request.quick,
        Scope::Section(_) => false,
        Scope::All => true,
    };
    if !visible {
        w.library.scope = Scope::All;
    }
}

pub(super) fn follow_tab(w: &mut Work) {
    ensure(w);
    if w.landing
        || w.protocol.open
        || w.realtime.open
        || !w.reveal_tab
        || w.library.reveal.is_some()
        || w.library.manual_tab.as_ref() == Some(&w.tab().request.id)
    {
        return;
    }
    activate(w);
    if w.filter.trim().is_empty() && w.library.scope == Scope::All {
        let req = &w.tabs[w.active].request;
        let section = if req.quick {
            Section::Quick
        } else {
            Section::Interfaces
        };
        w.folded.remove(section.key());
        if !req.quick && !w.folded.is_empty() {
            for key in prefixes(&req.folder) {
                w.folded.remove(key);
            }
        }
    }
}

pub(super) fn modules(w: &Work, moving: Option<&str>) -> Vec<(String, A)> {
    let current = &w.library.module_id;
    let mut items = Vec::new();
    let options = std::iter::once(("", "默认模块")).chain(
        w.p()
            .modules
            .iter()
            .map(|m| (m.id.as_str(), m.name.as_str())),
    );
    for (id, name) in options {
        if let Some(req) = moving {
            if current != id {
                items.push((
                    format!("移入   {name}"),
                    act(Action::ChangeModule(req.to_owned(), id.to_owned())),
                ));
            }
        } else {
            let mark = if current == id { "✓  " } else { "" };
            items.push((
                format!("{mark}{name}"),
                act(Action::SelectModule(id.to_owned())),
            ));
        }
    }
    if moving.is_none() {
        if !current.is_empty() {
            items.push((
                "编辑当前模块…".into(),
                A::Resource(Resource::EditModule(current.clone())),
            ));
        }
        items.push(("新建模块…".into(), Create::Module.action()));
    }
    items
}

pub(super) fn filters(w: &Work) -> Vec<(String, A)> {
    let methods: std::collections::BTreeSet<_> = w
        .p()
        .requests
        .iter()
        .filter(|r| r.module_id == w.library.module_id && !r.method.is_empty())
        .map(|r| r.method.as_str())
        .collect();
    std::iter::once(Scope::All)
        .chain(Section::ALL.map(Scope::Section))
        .chain(methods.into_iter().map(|s| Scope::Method(s.to_owned())))
        .map(|scope| {
            let mark = if w.library.scope == scope {
                "✓  "
            } else {
                ""
            };
            (
                format!("{mark}{}", scope.name()),
                act(Action::Filter(scope)),
            )
        })
        .collect()
}

pub(super) fn targets(w: &Work, src: &Source, copy: bool) -> Vec<(String, A)> {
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

pub(super) fn menu(w: &Work, src: Source) -> Vec<(String, A)> {
    let mut items = Vec::new();
    match &src {
        Source::One(id) => {
            let Some(i) = w.p().requests.iter().position(|r| r.id == *id) else {
                return items;
            };
            let quick = w.p().requests[i].quick;
            items.push((
                if quick {
                    "打开快捷请求"
                } else {
                    "打开接口"
                }
                .to_owned(),
                A::Open(i),
            ));
            if !quick {
                items.push((
                    "查看接口文档".into(),
                    act(Action::Read(Page::Endpoint(id.clone()))),
                ));
                items.push(("新建单接口用例".into(), act(Action::SingleCase(id.clone()))));
            }
            if quick {
                items.push((
                    "转为接口".into(),
                    act(Action::Transfer(src.clone(), String::new(), false)),
                ));
                if w.library.tree.folders.keys().any(|path| !path.is_empty()) {
                    items.push((
                        "转为接口并移入目录…".into(),
                        act(Action::Targets(src.clone(), false)),
                    ));
                }
                items.push((
                    "复制为接口…".into(),
                    act(Action::Targets(src.clone(), true)),
                ));
            }
            if !w.p().modules.is_empty() {
                items.push((
                    "移动到其他模块…".into(),
                    act(Action::MoveOptions(id.clone())),
                ));
            }
            items.push(("加入多选".to_owned(), act(Action::Pick(i, false))));
            if quick {
                return items;
            }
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
                let scope = if !w.library.tree.filtered() {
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
