//! Two independent checks protect a pull. The last uploaded public snapshot
//! detects local edits, and the current revision guards the preview/accept gap.
use super::{Binding, Document, Item, Work, cloud, diff};
use apikit_core::{Project, store};
use sha2::{Digest, Sha256};

pub(super) struct Preview {
    pub local: String,
    pub revision: u64,
    pub document: Document,
    pub summary: String,
    pub diffs: Vec<diff::Change>,
    pub counts: diff::Counts,
    pub page: usize,
    pub incremental: bool,
    pub reset_env: bool,
    pub blocked: Option<String>,
}

pub(super) fn digest(snapshot: &Project) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, snapshot).map_err(|_| "无法计算项目摘要")?;
    Ok(hash.finalize().into())
}

fn dirty(w: &Work) -> bool {
    w.scene_dirty || w.resources.dirty() || w.tabs.iter().any(|t| t.dirty || t.media_link)
}

// A version by itself cannot identify the base if the user changed resources
// offline. Rebuild only the public projection, and never send it with a pull.
pub(super) fn baseline(w: &Work, remote: &str) -> Option<(u64, Box<Project>)> {
    let link = w.cloud.saved.links.get(&w.p().id)?;
    if link.server != w.cloud.address || link.remote != remote || link.version == 0 || dirty(w) {
        return None;
    }
    let public = cloud::snapshot(w.p()).ok()?;
    (digest(&public).ok()? == link.digest).then(|| (link.version, Box::new(public)))
}

fn check(
    w: &Work,
    link: &Binding,
    item: &Item,
    public: Option<&Project>,
) -> Result<(), &'static str> {
    if link.server != w.cloud.address || link.remote != item.id || link.version > item.version {
        return Err("项目关联或版本已变更");
    }
    // Re-reading the same cloud revision must not reset tabs and cookies.
    if link.version == item.version {
        return Err("云端没有新版本，已保留当前项目");
    }
    if w.running.is_some() || w.realtime.active() || w.tabs.iter().any(|t| t.running.is_some()) {
        return Err("有请求或测试仍在运行");
    }
    if dirty(w) {
        return Err("有未保存的请求或项目资源");
    }
    let public = public.ok_or("请先核对本地项目")?;
    if digest(public).ok() != Some(link.digest) {
        return Err("本地项目有尚未同步的修改");
    }
    Ok(())
}

impl Preview {
    pub fn new(w: &Work, document: Document, link: &Binding) -> Self {
        let public = cloud::snapshot(w.p()).ok();
        let diffs = public
            .as_ref()
            .map(|base| diff::changes(base, &document.project))
            .unwrap_or_default();
        let summary = if public.is_none() {
            "本机内容无法直接比较".into()
        } else if diffs.is_empty() {
            "项目内容一致".into()
        } else {
            format!("本机与云端有 {} 处差异", diffs.len())
        };
        let proposed = check(w, link, &document.item, public.as_ref())
            .map_err(str::to_owned)
            .and_then(|()| cloud::apply_update(w.p(), &document.project));
        Self {
            local: w.p().id.clone(),
            revision: w.p().revision,
            summary,
            counts: diff::counts(&diffs),
            diffs,
            page: 0,
            incremental: false,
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
        check(
            w,
            link,
            &self.document.item,
            cloud::snapshot(w.p()).ok().as_ref(),
        )?;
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
