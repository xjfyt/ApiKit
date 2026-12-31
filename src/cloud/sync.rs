//! Two independent checks protect a pull. The last uploaded public snapshot
//! detects local edits, and the current revision guards the preview/accept gap.
use super::{Binding, Document, Item, Work, cloud};
use apikit_core::{Project, store};
use sha2::{Digest, Sha256};

pub(super) struct Preview {
    pub local: String,
    pub revision: u64,
    pub document: Document,
    pub summary: String,
    pub reset_env: bool,
    pub blocked: Option<String>,
}

pub(super) fn digest(snapshot: &Project) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, snapshot).map_err(|_| "无法计算项目摘要")?;
    Ok(hash.finalize().into())
}

fn check(w: &Work, link: &Binding, item: &Item) -> Result<(), &'static str> {
    let p = w.p();
    if link.server != w.cloud.address || link.remote != item.id || link.version > item.version {
        return Err("项目关联或版本已变更");
    }
    // Re-reading the same cloud revision must not reset tabs and cookies.
    if link.version == item.version {
        return Err("云端没有新版本，已保留当前项目");
    }
    if w.running.is_some() || w.tabs.iter().any(|t| t.running.is_some()) {
        return Err("有请求或测试仍在运行");
    }
    if w.scene_dirty || w.tabs.iter().any(|t| t.dirty || t.media_link) {
        return Err("有未保存的请求或测试场景");
    }
    let public = cloud::snapshot(p).map_err(|_| "请先核对本地项目")?;
    if digest(&public).ok() != Some(link.digest) {
        return Err("本地项目有尚未同步的修改");
    }
    Ok(())
}

fn diff(p: &Project, q: &Project) -> String {
    let mut parts = Vec::new();
    for (title, different, old, new) in [
        (
            "接口",
            p.requests != q.requests,
            p.requests.len(),
            q.requests.len(),
        ),
        (
            "场景",
            p.scenarios != q.scenarios,
            p.scenarios.len(),
            q.scenarios.len(),
        ),
        (
            "文档",
            p.documents != q.documents,
            p.documents.len(),
            q.documents.len(),
        ),
        ("模型", p.models != q.models, p.models.len(), q.models.len()),
        (
            "环境",
            p.environments != q.environments,
            p.environments.len(),
            q.environments.len(),
        ),
        (
            "数据集",
            p.datasets != q.datasets,
            p.datasets.len(),
            q.datasets.len(),
        ),
    ] {
        if different {
            parts.push(if old == new {
                format!("{title}有改动")
            } else {
                format!("{title} {old} → {new}")
            });
        }
    }
    if p.name != q.name
        || p.active_env != q.active_env
        || p.description != q.description
        || p.modules != q.modules
        || p.folders != q.folders
        || p.model_modules != q.model_modules
    {
        parts.push("项目设置有改动".into());
    }
    if parts.is_empty() {
        "项目内容一致".into()
    } else {
        parts.join("    ·    ")
    }
}

impl Preview {
    pub fn new(w: &Work, document: Document, link: &Binding) -> Self {
        let proposed = check(w, link, &document.item)
            .map_err(str::to_owned)
            .and_then(|()| cloud::apply_update(w.p(), &document.project));
        Self {
            local: w.p().id.clone(),
            revision: w.p().revision,
            summary: match &proposed {
                Ok(merged) => diff(w.p(), merged),
                Err(_) => cloud::snapshot(w.p())
                    .map(|public| diff(&public, &document.project))
                    .unwrap_or_else(|_| "本机内容无法直接比较".into()),
            },
            reset_env: !w.p().active_env.is_empty()
                && proposed.as_ref().is_ok_and(|p| p.active_env.is_empty()),
            blocked: proposed.err(),
            document,
        }
    }

    pub fn apply(self, w: &mut Work) -> Result<(), String> {
        let link = w
            .cloud
            .saved
            .links
            .get(&self.local)
            .ok_or("项目已解除关联")?;
        if self.local != w.p().id || self.revision != w.p().revision {
            return Err("预览后项目已变化，请重新拉取".into());
        }
        if let Some(reason) = self.blocked {
            return Err(reason);
        }
        check(w, link, &self.document.item)?;
        let Document { item, project } = self.document;
        let mut merged = cloud::apply_update(w.p(), &project)?;
        let hash = digest(&cloud::snapshot(&merged)?)?;
        store::save(&mut merged)?;
        w.projects[w.project] = merged;
        w.jars.retain(|(id, _), _| id != &self.local);
        w.cloud.record(self.local, item, hash);
        w.auto = Default::default();
        let persisted = w.persist();
        w.restore();
        persisted.map_err(|_| "本地项目已更新，但同步记录保存失败")?;
        w.notice(if self.reset_env {
            "已更新，检查请求后请重新选择本机环境"
        } else {
            "已更新到云端版本，保留了本机历史和测试报告"
        });
        Ok(())
    }
}

pub(super) fn copy(w: &mut Work, doc: Document) -> Result<(), String> {
    let Document { item, project } = doc;
    let mut local = cloud::local_copy(&project)?;
    let hash = digest(&cloud::snapshot(&local)?)?;
    store::save(&mut local)?;
    let message = format!("已新增本地副本「{}」 · v{}", local.name, item.version);
    w.cloud.record(local.id.clone(), item, hash);
    w.projects.push(local);
    w.persist()
        .map_err(|_| "副本已保存，但本地同步记录保存失败")?;
    w.notice(message);
    Ok(())
}
