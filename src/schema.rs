//! A visual edit is isolated from the owning request or model until applied.
mod infer;
#[cfg(test)]
mod tests;
mod tree;
mod view;

use crate::{
    editor::Editor,
    request::Field as RequestField,
    ui::*,
    workbench::{Modal, Work},
};
use tree::Tree;
pub use view::draw;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name(usize),
    Description(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    OpenRequest,
    Add(usize),
    Toggle(usize),
    Required(usize),
    Remove(usize),
    Types(usize),
    SetType(usize, &'static str),
    Infer,
    Preview(bool),
    Fold,
    Copy,
    Apply,
    Accept,
}

fn act(action: Action) -> A {
    A::Schema(action)
}

#[derive(Default)]
pub struct State {
    draft: Option<Box<Draft>>,
}
impl State {
    pub fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.changed)
    }
}

enum Prompt {
    Discard,
    Remove(usize),
    Replace(Tree),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Request,
    Response,
}

impl Side {
    fn binding(self, req: &apikit_core::Request) -> (RequestField, &str) {
        match self {
            Self::Request => (RequestField::RequestSchema, &req.request_schema),
            Self::Response => (RequestField::Schema, &req.schema),
        }
    }

    fn example(self, req: &apikit_core::Request) -> Result<&str, String> {
        match self {
            Self::Request if req.body_kind != "json" || req.body.trim().is_empty() => {
                Err("请先在调试页将 Body 设为 JSON 并填写请求正文".into())
            }
            Self::Request => Ok(&req.body),
            Self::Response if req.example.trim().is_empty() => {
                Err("请先在设计页填写 JSON 响应示例".into())
            }
            Self::Response => Ok(&req.example),
        }
    }
}

struct Draft {
    project: String,
    request: Option<(String, Side)>,
    title: String,
    source: String,
    tree: Tree,
    changed: bool,
    offset: f32,
    reveal: Option<usize>,
    preview: Option<Editor>,
    fold: bool,
    prompt: Option<Prompt>,
}

fn open(w: &mut Work, side: Side) -> Result<(), String> {
    let (request, title, raw) = match w.modal {
        None if w.nav == 0 && w.tab().page == 8 => {
            let tab = w.tab();
            (
                Some((tab.uid.clone(), side)),
                tab.name(),
                side.binding(&tab.request).1,
            )
        }
        Some(Modal::Resource) if side == Side::Response => {
            let (name, source) = w.resources.model_input().ok_or("请先打开数据模型编辑器")?;
            (
                None,
                if name.trim().is_empty() {
                    "新建数据模型"
                } else {
                    name
                },
                source,
            )
        }
        _ => return Err("请从接口设计页或数据模型打开字段设计".into()),
    };
    let tree = Tree::parse(raw)?;
    w.schema.draft = Some(Box::new(Draft {
        project: w.p().id.clone(),
        request,
        title: title.to_owned(),
        source: raw.to_owned(),
        tree,
        changed: false,
        offset: 0.,
        reveal: None,
        preview: None,
        fold: false,
        prompt: None,
    }));
    w.show(Modal::Schema, "", "");
    Ok(())
}

fn leave(w: &mut Work) {
    if w.schema.draft.take().is_some_and(|d| d.request.is_none())
        && w.resources.model_input().is_some()
    {
        w.show(Modal::Resource, "", "");
    } else {
        w.dismiss();
    }
}

pub fn dismiss(w: &mut Work) {
    w.banner.clear();
    if let Some(d) = &mut w.schema.draft {
        if d.prompt.take().is_some() {
            return;
        }
        if d.changed {
            d.prompt = Some(Prompt::Discard);
            return;
        }
    }
    leave(w);
}

fn commit(w: &mut Work) -> Result<(), String> {
    let d = w.schema.draft.as_ref().ok_or("字段设计已关闭")?;
    let (target, raw) = if let Some((uid, side)) = &d.request {
        if *uid != w.tab().uid {
            return Err("当前接口已切换，请重新打开字段设计".into());
        }
        let (field, raw) = side.binding(&w.tab().request);
        (F::Req(field), raw)
    } else {
        let (_, raw) = w.resources.model_input().ok_or("数据模型已关闭")?;
        (F::Resource(crate::resources::Field::Body), raw)
    };
    if d.project != w.p().id || d.source != raw {
        return Err("原始结构已变更，请重新打开字段设计".into());
    }
    if d.changed || raw.trim().is_empty() {
        let text = d.tree.serialize()?;
        if text != raw {
            w.change(&target, text);
        }
    }
    leave(w);
    Ok(())
}

impl Draft {
    fn replace(&mut self, tree: Tree) {
        self.tree = tree;
        self.changed = true;
        self.offset = 0.;
        self.reveal = None;
    }
}

pub fn apply(w: &mut Work, action: Action, anchor: Rect) -> Result<(), String> {
    match action {
        Action::Open => return open(w, Side::Response),
        Action::OpenRequest => return open(w, Side::Request),
        _ => {}
    }
    if w.modal != Some(Modal::Schema) {
        return Err("字段设计已关闭".into());
    }
    let d = w.schema.draft.as_mut().ok_or("字段设计已关闭")?;
    w.banner.clear();
    if d.prompt.is_some() {
        if action == Action::Accept {
            match d.prompt.take().unwrap() {
                Prompt::Discard => leave(w),
                Prompt::Remove(id) => d.changed |= d.tree.root.remove(id),
                Prompt::Replace(tree) => d.replace(tree),
            }
        }
        return Ok(());
    }
    if let Some(preview) = &d.preview {
        match action {
            Action::Fold => d.fold = true,
            Action::Copy => {
                let text = preview.text().to_owned();
                return w.command(A::Copy(text), anchor);
            }
            Action::Apply | Action::Preview(false) => {}
            _ => return Ok(()),
        }
    }
    match action {
        Action::Open | Action::OpenRequest | Action::Accept | Action::Fold | Action::Copy => {}
        Action::Apply => return commit(w),
        Action::Preview(show) => {
            d.fold = false;
            d.preview = if show {
                Some(Editor::json(d.tree.serialize()?, true, false))
            } else {
                None
            };
        }
        Action::Infer => {
            let (uid, side) = d.request.as_ref().ok_or("请从接口设计页生成字段")?;
            let tab = &w.tabs[w.active];
            if *uid != tab.uid || d.project != w.projects[w.project].id {
                return Err("当前接口已切换，请重新打开字段设计".into());
            }
            let example = side.example(&tab.request)?;
            let tree = Tree::build(infer::from_example(example)?)?;
            if d.changed || !d.source.trim().is_empty() {
                d.prompt = Some(Prompt::Replace(tree));
            } else {
                d.replace(tree);
            }
        }
        Action::Add(id) => {
            d.reveal = Some(d.tree.add(id)?);
            d.changed = true;
        }
        Action::Required(id) => {
            let field = d.tree.node(id)?;
            if field.name.is_some() {
                field.required = !field.required;
                d.changed = true;
            }
        }
        Action::Toggle(id) => {
            let field = d.tree.node(id)?;
            field.open = !field.open;
        }
        Action::Remove(id) => {
            let protected = d.tree.protected;
            if !d.tree.node(id)?.can_remove(protected) {
                return Err("该节点可能被引用，请在源码中调整".into());
            }
            d.prompt = Some(Prompt::Remove(id));
        }
        Action::Types(id) => {
            let field = d.tree.node(id)?;
            if !field.can_retype() {
                return Err("此类型包含子字段或约束，请在源码中调整".into());
            }
            let current = field.kind();
            let items = tree::TYPES
                .into_iter()
                .map(|name| {
                    let label = if name == current {
                        format!("✓  {name}")
                    } else {
                        name.to_owned()
                    };
                    (label, act(Action::SetType(id, name)))
                })
                .collect();
            return w.command(A::Select(items), anchor);
        }
        Action::SetType(id, name) => {
            let field = d.tree.node(id)?;
            let previous = field.kind();
            field.set_type(name)?;
            d.changed |= previous != name;
        }
    }
    Ok(())
}

pub fn confirm(w: &mut Work) -> Result<(), String> {
    apply(w, Action::Preview(true), Rect::default())
}

pub fn change(w: &mut Work, field: &Field, value: String) {
    let Some(d) = &mut w.schema.draft else { return };
    if w.modal != Some(Modal::Schema) || d.preview.is_some() || d.prompt.is_some() {
        return;
    }
    let (Field::Name(id) | Field::Description(id)) = *field;
    let protected = d.tree.protected;
    let Ok(node) = d.tree.node(id) else { return };
    match field {
        Field::Name(_)
            if node.can_rename(protected) && node.name.as_deref() != Some(value.as_str()) =>
        {
            node.name = Some(value)
        }
        Field::Description(_) if !node.locked() && node.description() != value => {
            node.describe(value)
        }
        _ => return,
    }
    d.changed = true;
    w.banner.clear();
}

pub fn scroll(w: &mut Work, dx: f32, dy: f32) {
    let Some(d) = &mut w.schema.draft else { return };
    if d.prompt.is_some() {
        return;
    }
    if let Some(editor) = &mut d.preview {
        editor.wheel_x(dx);
        editor.wheel(dy);
    } else {
        d.offset = (d.offset + dy).max(0.);
    }
}
