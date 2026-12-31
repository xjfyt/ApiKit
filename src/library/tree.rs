//! Build a bounded-depth folder index over unmodified request paths.
//! The model and hit targets keep project indices, even when search hides siblings.
use apikit_core::Project;
use indexmap::IndexMap;
use std::{collections::HashSet, ops::Range};

pub(super) const MODELS: &str = "\0apikit-models";
pub(super) const ROW: f32 = 34.;
const GAP: f32 = 8.;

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
    Models,
    Model(usize),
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
    pub rows: Vec<Row>,
    pub order: Vec<usize>,
    pub height: f32,
    // Requests in this order belong to consecutive ranges for each subtree.
    pub results: Vec<usize>,
    pub query: String,
    pub filtered_closed: HashSet<String>,
    closed: HashSet<String>,
    version: Option<(u64, usize, usize, usize)>,
}

fn stamp(p: &Project) -> (u64, usize, usize, usize) {
    (
        p.revision,
        p.folders.len(),
        p.requests.len(),
        p.models.len(),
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
                        matched,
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

    pub fn update(&mut self, p: &Project, filter: &str, folded: &HashSet<String>) -> bool {
        let changed = self.version != Some(stamp(p)) || self.query != filter;
        if changed {
            let filtered_closed = if filter == self.query {
                std::mem::take(&mut self.filtered_closed)
            } else {
                Default::default()
            };
            *self = Self {
                version: Some(stamp(p)),
                query: filter.to_owned(),
                filtered_closed,
                ..Default::default()
            };
            for path in &p.folders {
                self.add(path);
            }
            for (i, req) in p.requests.iter().enumerate() {
                let folder = self.add(&req.folder);
                let entry = &mut self.folders[folder];
                if entry.matched
                    || [&req.name, &req.url, &req.method]
                        .iter()
                        .any(|s| s.to_lowercase().contains(filter))
                {
                    entry.requests.push(i);
                }
            }
            if self.folders.is_empty() && filter.is_empty() {
                self.add("");
            }
            self.models = p
                .models
                .keys()
                .filter(|s| filter.is_empty() || s.to_lowercase().contains(filter))
                .cloned()
                .collect();
            // Index matching descendants once, so ctrl-click and group selection
            // never rescan all project requests per folder.
            for root in &self.roots {
                ranges(&mut self.folders, *root, &mut self.results);
            }
        }
        let closed = if filter.is_empty() {
            folded
        } else {
            &self.filtered_closed
        };
        if changed || closed != &self.closed {
            self.closed.clone_from(closed);
            self.layout();
        }
        changed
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
        let mut stack: Vec<_> = self.roots.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            let f = &self.folders[i];
            if !f.matched && f.range.is_empty() {
                continue;
            }
            let depth = f.depth;
            self.row(Kind::Folder(i), depth);
            if !self.open(self.path(i)) {
                continue;
            }
            for j in 0..self.folders[i].requests.len() {
                let index = self.folders[i].requests[j];
                self.row(Kind::Request(index), depth);
                self.order.push(index);
            }
            if !self.folders[i].requests.is_empty() || self.folders[i].children.is_empty() {
                self.height += GAP;
            }
            stack.extend(self.folders[i].children.iter().rev());
        }
        if !self.models.is_empty() {
            self.row(Kind::Models, 0);
            if self.open(MODELS) {
                for n in 0..self.models.len() {
                    self.row(Kind::Model(n), 0);
                }
            }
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
