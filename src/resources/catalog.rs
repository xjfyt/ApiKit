use super::*;

#[derive(Clone)]
struct Entry {
    page: Page,
    label: String,
    method: String,
    index: Option<usize>,
}

#[derive(Default)]
pub(super) struct Catalog {
    key: Option<(u64, String, String)>,
    entries: [Vec<Entry>; 3],
    visible: [Vec<usize>; 3],
    filter: String,
    active: Option<Entry>,
    pub(super) reveal: bool,
    pub(super) source: String,
}

impl Catalog {
    fn sync(&mut self, p: &Project, module: &str, page: &mut Page) {
        if self.key.as_ref().is_none_or(|(rev, project, id)| {
            *rev != p.revision || *project != p.id || *id != module
        }) {
            *self = Self {
                key: Some((p.revision, p.id.clone(), module.to_owned())),
                ..Default::default()
            };
            for doc in p.documents.iter().filter(|d| d.module_id == module) {
                self.entries[0].push(Entry {
                    page: Page::Doc(doc.id.clone()),
                    label: doc.name.clone(),
                    method: String::new(),
                    index: None,
                });
            }
            for (i, req) in p
                .requests
                .iter()
                .enumerate()
                .filter(|(_, q)| !q.quick && q.module_id == module)
            {
                self.entries[1].push(Entry {
                    page: Page::Endpoint(req.id.clone()),
                    label: if req.name.is_empty() {
                        "未命名接口".into()
                    } else {
                        req.name.clone()
                    },
                    method: req.method.clone(),
                    index: Some(i),
                });
            }
            for name in p
                .models
                .keys()
                .filter(|k| p.model_modules.get(*k).map_or("", String::as_str) == module)
            {
                self.entries[2].push(Entry {
                    page: Page::Model(name.clone()),
                    label: name.clone(),
                    method: String::new(),
                    index: None,
                });
            }
            self.search("");
        }
        if self.active.as_ref().is_none_or(|e| e.page != *page) {
            let mut entries = self.entries.iter().flatten();
            self.active = entries
                .find(|e| e.page == *page)
                .or_else(|| self.entries.iter().flatten().next())
                .cloned();
            let Some(entry) = self.active.as_ref() else {
                *page = Page::Overview;
                return;
            };
            page.clone_from(&entry.page);
            self.reveal = true;
            self.source = match &entry.page {
                Page::Doc(id) => p
                    .documents
                    .iter()
                    .find(|d| d.id == *id)
                    .map(|doc| doc.body.clone()),
                Page::Endpoint(id) => p
                    .requests
                    .iter()
                    .find(|q| q.id == *id)
                    .map(|q| reader::request(q, p)),
                Page::Model(name) => p.models.get(name).map(|m| reader::schema(m, p)),
                Page::Overview => None,
            }
            .unwrap_or_default();
        }
    }

    fn reveal_active(&mut self, offset: &mut f32, height: f32) {
        if !std::mem::take(&mut self.reveal) {
            return;
        }
        let Some(active) = &self.active else {
            return;
        };
        let mut top = 0.;
        for (g, items) in self.visible.iter().enumerate() {
            if items.is_empty() {
                continue;
            }
            top += ROW;
            if let Some(i) = items
                .iter()
                .position(|&i| self.entries[g][i].page == active.page)
            {
                let y = top + i as f32 * ROW;
                *offset = offset.min(y).max(y + ROW - height);
                break;
            }
            top += items.len() as f32 * ROW;
        }
    }

    fn search(&mut self, filter: &str) {
        let text = filter.trim().to_lowercase();
        for (group, items) in self.entries.iter().enumerate() {
            self.visible[group] = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    (text.is_empty()
                        || item.label.to_lowercase().contains(&text)
                        || item.method.to_lowercase().contains(&text))
                    .then_some(i)
                })
                .collect();
        }
        self.filter = filter.to_owned();
    }
}

const ROW: f32 = 32.;
const HEADINGS: [&str; 3] = ["Markdown 文档", "接口", "数据模型"];

fn entry_row(u: &mut Ui, b: Rect, e: &Entry, selected: bool) {
    let hover = u.hover(b);
    if selected {
        u.fill(b, ACCENT.alpha(0.115), 10.);
    } else if hover {
        u.fill(b, WHITE.alpha(0.63), 10.);
    }
    let x = if e.method.is_empty() {
        u.icon(
            r(b.x + 8., b.y + 8., 16., 16.),
            if matches!(e.page, Page::Model(_)) {
                "box"
            } else {
                "file"
            },
            if selected { ACCENT } else { MUTED },
        );
        b.x + 31.
    } else {
        let width = (u.width(&e.method, 10.5) + 10.).clamp(40., 68.);
        let method = r(b.x + 6., b.y + 6., width, 20.);
        let tint = method_color(&e.method);
        u.fill(method, tint.alpha(0.096), 6.);
        u.center(method, &e.method, 10.5, tint, true);
        method.right() + 6.
    };
    let area = r(x, b.y, b.right() - x - 6., b.h);
    let title = folio_cpui::truncate_middle(&e.label, area.w, |s| u.width(s, 13.));
    if hover && title.as_ref() != e.label {
        u.io.hint.clone_from(&e.label);
    }
    u.text(
        area,
        &title,
        13.,
        if selected { ACCENT } else { INK },
        selected,
    );
    u.hit(b, act(Action::Show(e.page.clone())));
}

pub(crate) fn sidebar(u: &mut Ui, b: Rect, w: &mut Work) {
    u.glass(b, 20.);
    let old = u.clip;
    u.clip = old.intersect(b.inset(1., 1.));
    let inner = b.inset(12., 13.);
    let plus = r(inner.right() - 30., inner.y, 30., 30.);
    u.text(
        r(inner.x + 4., inner.y, inner.w - 43., 30.),
        "项目文档",
        17.,
        INK,
        true,
    );
    u.button(
        plus,
        "",
        "plus",
        true,
        A::Select(vec![
            ("新建 Markdown 文档".into(), act(Action::NewDoc)),
            ("新建数据模型".into(), act(Action::NewModel)),
            ("新建模块".into(), act(Action::NewModule)),
        ]),
    );
    let search = r(inner.x, inner.y + 42., inner.w, 32.);
    u.fill(search, WHITE.alpha(0.73), 11.);
    u.border(search, LINE.alpha(0.72), 11.);
    u.icon(r(search.x + 8., search.y + 8., 16., 16.), "search", MUTED);
    let clear = !w.filter.is_empty();
    u.input(
        r(
            search.x + 21.,
            search.y + 1.,
            search.w - if clear { 49. } else { 24. },
            30.,
        ),
        F::Filter,
        &w.filter,
        "搜索文档和接口",
        false,
        false,
    );
    if clear {
        u.tool(
            r(search.right() - 28., search.y + 2., 27., 27.),
            "close",
            A::ClearFilter,
            "清空搜索",
        );
    }
    let picker = r(inner.x, search.bottom() + 8., inner.w, 31.);
    let p = &w.projects[w.project];
    let id = &w.library.module_id;
    if u.hover(picker) {
        u.fill(picker, WHITE.alpha(0.62), 9.);
    }
    u.icon(r(picker.x + 4., picker.y + 7., 17., 17.), "layers", ACCENT);
    u.text(
        r(picker.x + 28., picker.y, picker.w - 53., 31.),
        module_name(p, id),
        13.3,
        INK,
        true,
    );
    u.icon(
        r(picker.right() - 20., picker.y + 8., 15., 15.),
        "down",
        MUTED,
    );
    let mut choices = modules(p, id, Action::Switch);
    if !id.is_empty() {
        choices.push(("编辑当前模块…".into(), act(Action::EditModule(id.clone()))));
    }
    choices.push(("新建模块…".into(), act(Action::NewModule)));
    u.hit(picker, A::Select(choices));
    u.line(inner.x, picker.bottom() + 5., inner.w);
    let list = r(
        b.x + 8.,
        picker.bottom() + 10.,
        b.w - 16.,
        inner.bottom() - picker.bottom() - 10.,
    );
    w.tree_area = list;
    let catalog = &mut w.resources.catalog;
    catalog.sync(p, id, &mut w.resources.page);
    if catalog.filter != w.filter {
        catalog.search(&w.filter);
    }
    let total = catalog
        .visible
        .iter()
        .filter(|g| !g.is_empty())
        .map(|g| g.len() + 1)
        .sum::<usize>() as f32
        * ROW;
    catalog.reveal_active(&mut w.tree_y, list.h);
    w.tree_y = w.tree_y.clamp(0., (total - list.h).max(0.));
    u.clip = u.clip.intersect(list);
    if total == 0. {
        u.center(
            r(list.x, list.y + 15., list.w, 27.),
            if clear {
                "没有匹配的文档"
            } else {
                "当前模块暂无文档"
            },
            13.,
            MUTED,
            false,
        );
    }
    let mut y = list.y - w.tree_y;
    for (g, items) in catalog.visible.iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        u.text(
            r(list.x + 8., y, list.w - 48., ROW),
            HEADINGS[g],
            12.,
            MUTED,
            true,
        );
        u.center(
            r(list.right() - 37., y, 37., ROW),
            &items.len().to_string(),
            11.5,
            MUTED,
            false,
        );
        y += ROW;
        let first = ((list.y - y) / ROW).floor().max(0.) as usize;
        for (i, &index) in items.iter().enumerate().skip(first) {
            let top = y + i as f32 * ROW;
            if top >= list.bottom() {
                break;
            }
            let e = &catalog.entries[g][index];
            entry_row(
                u,
                r(list.x, top, list.w - 4., ROW - 1.),
                e,
                w.resources.page == e.page,
            );
        }
        y += items.len() as f32 * ROW;
    }
    u.scrollbar(list, total, w.tree_y);
    u.clip = old;
}

fn empty(u: &mut Ui, b: Rect) {
    let x = b.x + b.w / 2.;
    let y = b.y + b.h / 2. - 99.;
    let badge = r(x - 32., y, 64., 64.);
    u.gradient(badge, 19., PALE, BLUE.alpha(0.13), 150.);
    u.icon(badge.inset(15., 15.), "file", ACCENT);
    u.center(
        r(b.x, y + 79., b.w, 30.),
        "为这个模块编写文档",
        18.,
        INK,
        true,
    );
    u.center(
        r(b.x, y + 115., b.w, 22.),
        "保存的接口和数据模型也会在这里生成文档。",
        13.,
        MUTED,
        false,
    );
    u.button(
        r(x - 130., y + 159., 126., 36.),
        "新建文档",
        "plus",
        true,
        act(Action::NewDoc),
    );
    u.button(
        r(x + 8., y + 159., 122., 36.),
        "接口管理",
        "api",
        false,
        A::Nav(0),
    );
}

pub(crate) fn workspace(u: &mut Ui, b: Rect, w: &mut Work) {
    let selected = &w.library.module_id;
    let p = &w.projects[w.project];
    let catalog = &mut w.resources.catalog;
    catalog.sync(p, selected, &mut w.resources.page);
    let Some(entry) = catalog.active.as_ref() else {
        empty(u, b);
        return;
    };
    let (name, icon, button, action) = match &entry.page {
        Page::Doc(id) => (
            HEADINGS[0],
            "file",
            "编辑文档",
            act(Action::EditDoc(id.clone())),
        ),
        Page::Endpoint(_) => (
            HEADINGS[1],
            "api",
            "调试接口",
            A::Open(entry.index.unwrap_or_default()),
        ),
        Page::Model(key) => (
            HEADINGS[2],
            "box",
            "编辑模型",
            act(Action::EditModel(key.clone())),
        ),
        Page::Overview => return,
    };
    let body = b.inset(((b.w - 940.) / 2.).max(33.), 24.);
    let path = format!("{}   /   {name}", module_name(p, selected));
    u.icon(r(body.x, body.y + 2., 16., 16.), icon, ACCENT);
    u.text(
        r(body.x + 23., body.y, body.w - 286., 20.),
        &path,
        12.5,
        MUTED,
        false,
    );
    let title = r(body.x, body.y + 27., body.w - 255., 34.);
    let label = folio_cpui::truncate_middle(&entry.label, title.w, |s| u.width(s, 22.));
    u.text(title, &label, 22., INK, true);
    if u.hover(title) && label.as_ref() != entry.label {
        u.io.hint.clone_from(&entry.label);
    }
    let edit = r(body.right() - 114., body.y + 13., 114., 34.);
    u.button(
        edit,
        button,
        if entry.index.is_some() { "api" } else { "edit" },
        true,
        action,
    );
    if !catalog.source.trim().is_empty() {
        u.button(
            r(edit.x - 132., edit.y, 120., 34.),
            "复制 Markdown",
            "",
            false,
            act(Action::Copy),
        );
    }
    u.line(body.x, body.y + 80., body.w);
    let paper = r(body.x, body.y + 96., body.w, body.h - 96.);
    if catalog.source.trim().is_empty() {
        u.center(paper, "文档正文为空，点击右上方编辑文档", 13., MUTED, false);
    } else {
        // Keep the original Markdown for copying even when its first heading
        // repeats the title displayed by this native reader.
        let mut text = catalog.source.as_str();
        if matches!(entry.page, Page::Doc(_))
            && let Some((first, rest)) = text.split_once('\n')
            && first.trim().strip_prefix("# ") == Some(entry.label.as_str())
            && !rest.trim().is_empty()
        {
            text = rest;
        }
        w.resources
            .layout
            .draw(u, paper, text, &mut w.settings_y, false);
    }
}
