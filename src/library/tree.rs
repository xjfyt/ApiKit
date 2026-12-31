//! Build a bounded-depth folder index over unmodified request paths.
//! The model and hit targets keep project indices, even when search hides siblings.
use apikit_core::Project;
use indexmap::IndexMap;
use std::{collections::HashSet, ops::Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Interfaces,
    Documents,
    Models,
    Quick,
}
impl Section {
    pub const ALL: [Self; 4] = [Self::Interfaces, Self::Models, Self::Documents, Self::Quick];

    pub fn key(self) -> &'static str {
        match self {
            Self::Interfaces => "\0apikit-api",
            Self::Models => "\0apikit-models",
            Self::Documents => "\0apikit-docs",
            Self::Quick => "\0apikit-quick",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Interfaces => "接口",
            Self::Models => "数据模型",
            Self::Documents => "文档",
            Self::Quick => "快捷请求",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Section(Section),
    Method(String),
}
impl Scope {
    pub fn name(&self) -> &str {
        match self {
            Self::All => "全部资源",
            Self::Section(section) => section.name(),
            Self::Method(method) => method.as_str(),
        }
    }
    fn includes(&self, section: Section) -> bool {
        match self {
            Self::All => true,
            Self::Section(current) => *current == section,
            Self::Method(_) => matches!(section, Section::Interfaces | Section::Quick),
        }
    }
}
pub(super) const ROW: f32 = 34.;
const SECTION_GAP: f32 = 4.;

#[derive(Default)]
pub(super) struct Folder {
    children: Vec<usize>,
    requests: Vec<usize>,
    depth: usize,
    name_start: usize,
    matched: bool,
    pub range: Range<usize>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Folder(usize),
    Request(usize),
    Section(Section),
    Model(usize),
    Document(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub kind: Kind,
    pub y: f32,
    pub depth: usize,
}

#[derive(Default)]
pub(super) struct Tree {
    pub folders: IndexMap<String, Folder>,
    roots: Vec<usize>,
    pub models: Vec<String>,
    pub docs: Vec<usize>,
    quick: Vec<usize>,
    api_count: usize,
    module: String,
    scope: Scope,
    pub rows: Vec<Row>,
    pub order: Vec<usize>,
    pub height: f32,
    // Requests in this order belong to consecutive ranges for each subtree.
    pub results: Vec<usize>,
    pub query: String,
    pub filtered_closed: HashSet<String>,
    closed: HashSet<String>,
    version: Option<(u64, usize, usize, usize, usize)>,
}

fn stamp(p: &Project, module: &str) -> (u64, usize, usize, usize, usize) {
    (
        p.revision,
        super::folders(p, module).len(),
        p.requests.len(),
        p.models.len(),
        p.documents.len(),
    )
}

/// A pathological imported path should not generate millions of path prefixes.
/// Keep deeper content together as a single, still editable leaf.
pub(crate) fn prefixes(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/')
        .filter(|(i, _)| *i > 0 && !path[..*i].ends_with('/'))
        .take(31)
        .map(|(i, _)| &path[..i])
        .chain(std::iter::once(path))
}

impl Tree {
    fn add(&mut self, path: &str) -> usize {
        if let Some(index) = self.folders.get_index_of(path) {
            return index;
        }
        let mut parent: Option<usize> = None;
        for (depth, prefix) in prefixes(path).enumerate() {
            let i = if let Some(index) = self.folders.get_index_of(prefix) {
                index
            } else {
                let index = self.folders.len();
                if let Some(p) = parent {
                    self.folders[p].children.push(index);
                } else {
                    self.roots.push(index);
                }
                let matched = self.query.is_empty() || prefix.to_lowercase().contains(&self.query);
                self.folders.insert(
                    prefix.to_owned(),
                    Folder {
                        depth,
                        name_start: parent.map_or(0, |p| self.path(p).len() + 1),
                        matched: matched && !matches!(self.scope, Scope::Method(_)),
                        ..Default::default()
                    },
                );
                index
            };
            parent = Some(i);
        }
        parent.expect("path includes its own leaf")
    }

    pub fn path(&self, i: usize) -> &str {
        self.folders.get_index(i).expect("folder row").0
    }

    pub fn name(&self, i: usize) -> &str {
        match self.path(i) {
            "" => "根目录",
            path => path
                .get(self.folders[i].name_start..)
                .filter(|s| !s.is_empty())
                .unwrap_or(path),
        }
    }

    pub fn open(&self, key: &str) -> bool {
        !self.closed.contains(key)
    }

    pub fn filtered(&self) -> bool {
        !self.query.is_empty() || self.scope != Scope::All
    }

    pub fn update(
        &mut self,
        p: &Project,
        filter: &str,
        folded: &HashSet<String>,
        module: &str,
        scope: &Scope,
    ) -> bool {
        let version = Some(stamp(p, module));
        let same_view = self.query == filter && self.scope == *scope && self.module == module;
        let changed = self.version != version || !same_view;
        if changed {
            let filtered_closed = if same_view {
                std::mem::take(&mut self.filtered_closed)
            } else {
                Default::default()
            };
            *self = Self {
                version,
                module: module.to_owned(),
                scope: scope.clone(),
                query: filter.to_owned(),
                filtered_closed,
                ..Default::default()
            };
            self.index(p, module, scope, filter);
        }
        let closed = if self.filtered() {
            &self.filtered_closed
        } else {
            folded
        };
        if changed || closed != &self.closed {
            self.closed.clone_from(closed);
            self.layout();
        }
        changed
    }

    fn index(&mut self, p: &Project, module: &str, scope: &Scope, filter: &str) {
        for path in super::folders(p, module) {
            self.add(path);
        }
        let found = |s: &str| filter.is_empty() || s.to_lowercase().contains(filter);
        for (i, req) in p
            .requests
            .iter()
            .enumerate()
            .filter(|(_, r)| r.module_id == module)
        {
            // Keep implicit folders available as move targets even while a
            // method or the quick request section filters their contents out.
            let folder = (!req.quick).then(|| self.add(&req.folder));
            if matches!(scope,Scope::Method(method) if !req.method.eq_ignore_ascii_case(method)) {
                continue;
            }
            let matches = || {
                [&req.name, &req.url, &req.method]
                    .into_iter()
                    .any(|s| found(s))
            };
            if let Some(folder) = folder {
                let entry = &mut self.folders[folder];
                // Method scopes hide empty directories. Search must still match
                // their path when one of their requests uses the chosen method.
                if scope.includes(Section::Interfaces)
                    && (entry.matched
                        || matches()
                        || matches!(scope, Scope::Method(_)) && found(&req.folder))
                {
                    entry.requests.push(i);
                }
            } else if scope.includes(Section::Quick) && matches() {
                self.quick.push(i);
            }
        }
        if self.folders.is_empty() && filter.is_empty() {
            self.add("");
        }
        if scope.includes(Section::Models) {
            self.models = p
                .models
                .keys()
                .filter(|s| {
                    p.model_modules
                        .get(*s)
                        .map(String::as_str)
                        .unwrap_or_default()
                        == module
                        && found(s)
                })
                .cloned()
                .collect();
        }
        if scope.includes(Section::Documents) {
            self.docs = p
                .documents
                .iter()
                .enumerate()
                .filter(|(_, d)| d.module_id == module && found(&d.name))
                .map(|(i, _)| i)
                .collect();
        }
        // Index matching descendants once, so ctrl-click and group selection
        // never rescan all project requests per folder.
        for root in &self.roots {
            ranges(&mut self.folders, *root, &mut self.results);
        }
        self.api_count = self.results.len();
        self.results.extend_from_slice(&self.quick);
    }

    pub fn count(&self, section: Section) -> usize {
        match section {
            Section::Interfaces => self.api_count,
            Section::Documents => self.docs.len(),
            Section::Models => self.models.len(),
            Section::Quick => self.quick.len(),
        }
    }

    fn row(&mut self, kind: Kind, depth: usize) {
        self.rows.push(Row {
            kind,
            y: self.height,
            depth,
        });
        self.height += ROW;
    }

    fn layout(&mut self) {
        self.height = 0.;
        self.order.clear();
        self.rows.clear();
        for section in Section::ALL {
            let count = self.count(section);
            let show_empty = self.query.is_empty() && !matches!(self.scope, Scope::Method(_));
            let folder_hit = section == Section::Interfaces
                && self
                    .roots
                    .iter()
                    .any(|&i| self.folders[i].matched && !self.path(i).is_empty());
            if !self.scope.includes(section) || (count == 0 && !show_empty && !folder_hit) {
                continue;
            }
            self.row(Kind::Section(section), 0);
            if self.open(section.key()) {
                match section {
                    Section::Interfaces => self.branches(),
                    Section::Models => {
                        for i in 0..count {
                            self.row(Kind::Model(i), 1);
                        }
                    }
                    Section::Documents => {
                        for i in 0..count {
                            self.row(Kind::Document(self.docs[i]), 1);
                        }
                    }
                    Section::Quick => {
                        for i in 0..count {
                            let index = self.quick[i];
                            self.row(Kind::Request(index), 1);
                            self.order.push(index);
                        }
                    }
                }
            }
            self.height += SECTION_GAP;
        }
    }

    fn branches(&mut self) {
        let mut stack: Vec<_> = self.roots.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            let f = &self.folders[i];
            if !f.matched && f.range.is_empty() {
                continue;
            }
            let root = self.path(i).is_empty();
            let depth = f.depth + 1;
            if !root {
                self.row(Kind::Folder(i), depth);
                if !self.open(self.path(i)) {
                    continue;
                }
            }
            for j in 0..self.folders[i].requests.len() {
                let index = self.folders[i].requests[j];
                self.row(Kind::Request(index), depth + usize::from(!root));
                self.order.push(index);
            }
            stack.extend(self.folders[i].children.iter().rev());
        }
    }

    pub fn at(&self, y: f32) -> Option<Kind> {
        let i = self.rows.partition_point(|r| r.y + ROW <= y);
        self.rows.get(i).filter(|r| r.y <= y).map(|r| r.kind)
    }
}

// Traversal depth is bounded at insertion by prefixes().
fn ranges(f: &mut IndexMap<String, Folder>, i: usize, out: &mut Vec<usize>) {
    let start = out.len();
    out.extend_from_slice(&f[i].requests);
    for j in 0..f[i].children.len() {
        ranges(f, f[i].children[j], out);
    }
    f[i].range = start..out.len();
    if f[i].children.iter().any(|idx| f[*idx].matched) {
        f[i].matched = true;
    }
}
