//! Project resources share the API library's module selection. Edits live in a
//! draft until the project revision has been accepted by the local store.
mod catalog;
mod edit;
mod reader;
mod sheet;
#[cfg(test)]
mod tests;

pub(crate) use catalog::{sidebar, workspace};
pub(crate) use sheet::draw;

use crate::{
    library,
    response::markdown::Markdown,
    ui::*,
    workbench::{Modal, Work},
};
use apikit_core::Project;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Body,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Page {
    #[default]
    Overview,
    Doc(String),
    Endpoint(String),
    Model(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    NewModule,
    NewDoc,
    NewModel,
    SchemaMenu,
    RequestSchemaMenu,
    Attach(String),
    AttachRequest(String),
    ShowDocs(bool),
    CheckBody,
    CheckExample,
    EditModule(String),
    EditDoc(String),
    EditModel(String),
    Show(Page),
    Switch(String),
    Move(String),
    Preview(bool),
    AskRemove,
    Remove,
    Discard,
    Copy,
}

fn act(action: Action) -> A {
    A::Resource(action)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Doc,
    Model,
    Module,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Doc => "Markdown 文档",
            Self::Model => "数据模型",
            Self::Module => "模块",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Doc => "file",
            Self::Model => "box",
            Self::Module => "layers",
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Values {
    name: String,
    module: String,
    body: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prompt {
    Discard,
    Remove,
}

struct Draft {
    kind: Kind,
    key: Option<String>,
    initial: Values,
    input: Values,
    prompt: Option<Prompt>,
    preview: Option<String>,
    layout: Markdown,
}

#[derive(Default)]
pub struct State {
    draft: Option<Draft>,
    page: Page,
    catalog: catalog::Catalog,
    layout: Markdown,
}

impl State {
    pub(crate) fn model_input(&self) -> Option<(&str, &str)> {
        self.draft
            .as_ref()
            .filter(|d| d.kind == Kind::Model && d.prompt.is_none() && d.preview.is_none())
            .map(|d| (d.input.name.as_str(), d.input.body.as_str()))
    }

    pub fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.initial != d.input)
    }
}

fn module_name<'a>(p: &'a Project, id: &str) -> &'a str {
    p.modules
        .iter()
        .find(|m| m.id == id)
        .map_or("默认模块", |m| &m.name)
}

fn modules(p: &Project, current: &str, change: fn(String) -> Action) -> Vec<(String, A)> {
    std::iter::once(("", "默认模块"))
        .chain(p.modules.iter().map(|m| (m.id.as_str(), m.name.as_str())))
        .map(|(id, name)| {
            let label = if id == current {
                format!("✓  {name}")
            } else {
                name.to_owned()
            };
            (label, act(change(id.to_owned())))
        })
        .collect()
}

fn open(w: &mut Work, kind: Kind, key: Option<String>) -> Result<(), String> {
    if w.resources.dirty() {
        return Err("请先保存或放弃编辑中的修改".into());
    }
    let mut input = Values {
        module: w.library.module_id.clone(),
        ..Default::default()
    };
    let p = w.p();
    match (kind, key.as_deref()) {
        (Kind::Doc, Some(id)) => {
            let doc = p
                .documents
                .iter()
                .find(|d| d.id == id)
                .ok_or("文档已移除")?;
            input.name.clone_from(&doc.name);
            input.body.clone_from(&doc.body);
            input.module.clone_from(&doc.module_id);
        }
        (Kind::Module, Some(id)) => {
            let item = p
                .modules
                .iter()
                .find(|m| m.id == id && !id.is_empty())
                .ok_or("请选择自定义模块")?;
            input.name.clone_from(&item.name);
            input.body.clone_from(&item.description);
        }
        (Kind::Model, Some(name)) => {
            let model = p.models.get(name).ok_or("数据模型已移除")?;
            input.name = name.to_owned();
            input.module = p.model_modules.get(name).cloned().unwrap_or_default();
            input.body = serde_json::to_string_pretty(model).map_err(|e| e.to_string())?;
        }
        (Kind::Model, None) => {
            input.body = "{\n  \"type\": \"object\",\n  \"properties\": {}\n}".into();
        }
        _ => {}
    }
    w.resources.draft = Some(Draft {
        kind,
        key,
        initial: input.clone(),
        input,
        prompt: None,
        preview: None,
        layout: Markdown::default(),
    });
    w.show(Modal::Resource, "", "");
    Ok(())
}

fn close(w: &mut Work) {
    w.resources.draft = None;
    w.dismiss();
}

pub fn dismiss(w: &mut Work) -> Result<(), String> {
    let dirty = w.resources.dirty();
    let draft = w.resources.draft.as_mut().ok_or("编辑窗口已关闭")?;
    if draft.prompt.take().is_none() {
        if dirty {
            draft.prompt = Some(Prompt::Discard);
        } else {
            close(w);
        }
    }
    w.banner.clear();
    Ok(())
}

pub fn confirm(w: &mut Work) -> Result<(), String> {
    if let Some(d) = &w.resources.draft
        && d.prompt.is_none()
    {
        edit::commit(w, false, Work::save_project)?;
    }
    Ok(())
}

pub fn change(w: &mut Work, field: &Field, s: String) {
    if let Some(d) = &mut w.resources.draft
        && d.prompt.is_none()
    {
        match field {
            Field::Name => d.input.name = s,
            Field::Body => d.input.body = s,
        }
        w.banner.clear();
    }
}

pub fn schema_menu(w: &mut Work, anchor: Rect) -> Result<(), String> {
    model_menu(w, anchor, Action::Attach)
}

pub fn request_schema_menu(w: &mut Work, anchor: Rect) -> Result<(), String> {
    model_menu(w, anchor, Action::AttachRequest)
}

fn model_menu(w: &mut Work, anchor: Rect, attach: fn(String) -> Action) -> Result<(), String> {
    let mut items = vec![("新建数据模型…".to_owned(), act(Action::NewModel))];
    let p = w.p();
    for name in p.models.keys() {
        let module = module_name(p, p.model_modules.get(name).map_or("", String::as_str));
        items.push((format!("{name}   ·   {module}"), act(attach(name.clone()))));
    }
    w.command(A::Select(items), anchor)
}

fn reference(name: &str) -> String {
    let key = name.replace('~', "~0").replace('/', "~1");
    format!("#/components/schemas/{key}")
}

fn attach(w: &mut Work, name: String, field: crate::request::Field) -> Result<(), String> {
    if w.nav != 0 || w.tab().page != 8 || !w.p().models.contains_key(&name) {
        return Err("目标接口或模型已变化，请重新选择".into());
    }
    let schema = serde_json::json!({"$ref":reference(&name)});
    w.change(&F::Req(field), schema.to_string());
    Ok(())
}

fn check_sample(w: &mut Work, body: bool) -> Result<(), String> {
    let req = &w.tab().request;
    let (label, schema, sample) = if body {
        if req.body_kind != "json" || req.body.trim().is_empty() {
            return Err("请在调试页的 Body 中填写 JSON 请求正文".into());
        }
        ("请求正文", &req.request_schema, &req.body)
    } else {
        if req.example.trim().is_empty() {
            return Err("请先填写 JSON 响应示例".into());
        }
        ("响应示例", &req.schema, &req.example)
    };
    apikit_core::contract::validate(schema, sample, &w.p().models)
        .map_err(|reason| format!("{label} · {reason}"))?;
    w.notice(format!("{label}符合结构"));
    Ok(())
}

pub fn apply(w: &mut Work, a: Action) -> Result<(), String> {
    match a {
        Action::Attach(name) => attach(w, name, crate::request::Field::Schema)?,
        Action::AttachRequest(name) => attach(w, name, crate::request::Field::RequestSchema)?,
        Action::CheckBody => check_sample(w, true)?,
        Action::CheckExample => check_sample(w, false)?,
        Action::ShowDocs(show) => {
            if show && w.tab().running.is_some() {
                return Err("请等待当前请求完成".into());
            }
            w.t().show_docs = show;
            if !show {
                w.t().draft = None;
            }
        }
        Action::NewDoc => open(w, Kind::Doc, None)?,
        Action::NewModel => open(w, Kind::Model, None)?,
        Action::NewModule => open(w, Kind::Module, None)?,
        Action::EditDoc(id) => open(w, Kind::Doc, Some(id))?,
        Action::EditModel(name) => open(w, Kind::Model, Some(name))?,
        Action::EditModule(id) => open(w, Kind::Module, Some(id))?,
        Action::Switch(id) => {
            library::select_module(w, &id);
            w.resources.page = Page::Overview;
            w.settings_y = 0.;
        }
        Action::Show(page) => {
            w.resources.page = page;
            w.resources.catalog.reveal = true;
            w.settings_y = 0.;
        }
        Action::Copy => {
            let source = w.resources.catalog.source.clone();
            return w.command(A::Copy(source), Rect::default());
        }
        _ => {
            let d = w.resources.draft.as_mut().ok_or("编辑窗口已关闭")?;
            w.banner.clear();
            match a {
                Action::Discard if d.prompt == Some(Prompt::Discard) => close(w),
                Action::Remove if d.prompt == Some(Prompt::Remove) => {
                    d.prompt = None;
                    edit::commit(w, true, Work::save_project)?;
                }
                Action::AskRemove if d.key.is_some() => d.prompt = Some(Prompt::Remove),
                Action::Move(id) => d.input.module = id,
                Action::Preview(show) => {
                    d.preview = if !show {
                        None
                    } else if d.kind == Kind::Model {
                        Some(reader::schema(
                            &edit::schema(&d.input.body)?,
                            &w.projects[w.project],
                        ))
                    } else {
                        Some(d.input.body.clone())
                    };
                    w.dialog_y = 0.;
                }
                _ => return Err("请重新打开资源".into()),
            }
        }
    }
    Ok(())
}
