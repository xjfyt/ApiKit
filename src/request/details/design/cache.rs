//! Cache the redacted layout of the current draft. Saving an edit to any
//! linked model advances the project revision and invalidates the layout.
use super::super::preview::Preview;
use apikit_core::{Project, Request, Row, contract::reference_name};
use serde_json::Value;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

const MAX_SCHEMA: usize = 256 * 1024;

#[derive(Default)]
pub(crate) struct DesignState {
    pub(super) uid: String,
    pub(super) offset: f32,
    layout: Option<(u64, Rc<Preview>)>,
    captions: [Option<(u64, Caption)>; 2],
}

#[derive(Clone, Default)]
pub(super) struct Caption {
    pub text: String,
    pub link: Option<String>,
    pub warning: bool,
}

impl Caption {
    fn new(text: &str) -> Self {
        let mut label = Self::default();
        if text.len() > MAX_SCHEMA {
            label.warning = true;
            label.text = "结构超过 256 KiB".into();
        } else if text.trim().is_empty() {
            label.text = "未定义结构".into();
        } else if let Ok(root) = serde_json::from_str::<Value>(text)
            && (root.is_object() || root.is_boolean())
        {
            if let Some(reference) = root.get("$ref") {
                label.link = reference
                    .as_str()
                    .filter(|v| v.len() <= 2048)
                    .and_then(reference_name);
                if label.link.is_none() {
                    label.text = "无法识别模型引用".into();
                    label.warning = true;
                }
            } else if let Some(fields) = root.get("properties").and_then(Value::as_object) {
                label.text = format!("自定义 · {} 个字段", fields.len());
            } else {
                label.text = "自定义结构".into();
            }
        } else {
            label.warning = true;
            label.text = "请输入完整的 JSON 结构".into();
        }
        label
    }
}

fn bounded(key: &mut DefaultHasher, text: &str, cap: usize) {
    text.len().hash(key);
    text.as_bytes()[..text.len().min(cap)].hash(key);
}

fn layout_key(req: &Request, query: &[Row], p: &Project, width: f32) -> u64 {
    let mut key = DefaultHasher::new();
    (
        &p.id,
        p.revision,
        &req.id,
        width.to_bits(),
        req.validate_response,
        &req.body_kind,
    )
        .hash(&mut key);
    for (text, limit) in [
        (&req.method, 12),
        (&req.name, 512),
        (&req.url, 65536),
        (&req.description, 4096),
        (&req.example, 16384),
        (&req.request_schema, MAX_SCHEMA),
        (&req.schema, MAX_SCHEMA),
    ] {
        bounded(&mut key, text, limit);
    }
    // Documentation never reads values, credentials, or the transport body.
    for rows in [query, &req.headers, &req.form] {
        rows.len().hash(&mut key);
        for r in rows {
            (r.enabled, &r.key, r.secret, r.file).hash(&mut key);
            bounded(&mut key, &r.description, 4096);
        }
    }
    key.finish()
}

impl DesignState {
    pub(super) fn caption(&mut self, text: &str, request: bool, project: &Project) -> Caption {
        let mut key = DefaultHasher::new();
        bounded(&mut key, text, MAX_SCHEMA);
        let fingerprint = key.finish();
        let cached = &mut self.captions[usize::from(request)];
        let mut label = match cached {
            Some((key, label)) if *key == fingerprint => label.clone(),
            _ => cached.insert((fingerprint, Caption::new(text))).1.clone(),
        };
        if let Some(name) = label.link.as_ref()
            && !project.models.contains_key(name)
        {
            label.text = format!("模型已失效 · {name}");
            label.warning = true;
            label.link = None;
        }
        label
    }

    pub(in crate::request) fn preview(
        &mut self,
        req: &Request,
        query: &[Row],
        p: &Project,
        width: f32,
    ) -> Rc<Preview> {
        let fingerprint = layout_key(req, query, p, width);
        if let Some((key, preview)) = &self.layout
            && *key == fingerprint
        {
            return Rc::clone(preview);
        }
        let preview = Rc::new(Preview::new(req, query, p, width));
        self.layout = Some((fingerprint, Rc::clone(&preview)));
        preview
    }
}
