//! Manual, versioned cloud copies. The desktop never connects on startup.
mod browser;
mod client;
mod diff;
#[cfg(test)]
mod integration;
mod panel;
mod sync;
#[cfg(test)]
mod tests;

use crate::workbench::{Event, Work};
use apikit_core::{Project, cloud, id};
use client::{Client, Error, origin};
pub use panel::draw;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Address,
    Code,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Browser,
    Pair,
    Refresh,
    Disconnect,
    Review,
    Cancel,
    Upload,
    Pull(String),
    Changes(usize),
    Copy,
    Replace,
}

#[derive(Clone, Serialize, Deserialize)]
struct Binding {
    server: String,
    remote: String,
    version: u64,
    digest: [u8; 32],
}

// Only the validated origin and synchronization metadata can be persisted.
// The pairing code, session and project directory are deliberately ephemeral.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    server: String,
    links: HashMap<String, Binding>,
}

#[derive(Deserialize)]
struct User {
    username: String,
}

#[derive(Deserialize)]
struct Session {
    user: User,
    token: String,
}

#[derive(Clone, Deserialize)]
struct Item {
    id: String,
    name: String,
    version: u64,
    role: String,
}

impl Item {
    fn can_write(&self) -> bool {
        matches!(self.role.as_str(), "owner" | "maintainer" | "editor")
    }
}

#[derive(Deserialize)]
struct Document {
    #[serde(flatten)]
    item: Item,
    project: Project,
}

struct Review {
    local: String,
    revision: u64,
    project: Box<Project>,
}

pub struct State {
    saved: Saved,
    address: String,
    code: String,
    session: Option<Session>,
    items: Vec<Item>,
    pending: Option<(String, &'static str)>,
    review: Option<Review>,
    preview: Option<Box<sync::Preview>>,
}

impl Default for State {
    fn default() -> Self {
        Self::new(Saved::default())
    }
}

impl State {
    pub fn new(mut saved: Saved) -> Self {
        saved.server = origin(&saved.server).unwrap_or_default();
        let address = if saved.server.is_empty() {
            "http://127.0.0.1:8787".into()
        } else {
            saved.server.clone()
        };
        Self {
            saved,
            address,
            code: String::new(),
            session: None,
            items: vec![],
            pending: None,
            review: None,
            preview: None,
        }
    }

    pub fn saved(&self) -> &Saved {
        &self.saved
    }

    pub fn version(&self, local: &str) -> Option<u64> {
        self.saved.links.get(local).map(|link| link.version)
    }

    pub fn connected(&self) -> bool {
        self.session.is_some()
    }

    fn clear_login(&mut self) {
        self.code.clear();
        self.session = None;
        self.items.clear();
        self.review = None;
        self.preview = None;
    }

    fn target(&self, local: &str) -> Result<Option<&Binding>, &'static str> {
        let Some(link) = self.saved.links.get(local) else {
            return Ok(None);
        };
        if link.server != self.address {
            return Err("已关联其他服务器，请切换服务器");
        }
        let Some(item) = self.items.iter().find(|p| p.id == link.remote) else {
            return Err("没有关联项目的访问权限，请刷新列表");
        };
        if !item.can_write() {
            return Err("当前角色无法上传，可拉取本地副本");
        }
        if link.version != item.version {
            return Err("云端版本已变化，请拉取更新后核对");
        }
        Ok(Some(link))
    }

    fn record(&mut self, local: String, item: Item, digest: [u8; 32]) {
        self.saved.links.insert(
            local,
            Binding {
                server: self.address.clone(),
                remote: item.id.clone(),
                version: item.version,
                digest,
            },
        );
        self.items.retain(|p| p.id != item.id);
        self.items.insert(0, item);
    }
}

pub fn change(w: &mut Work, f: &Field, s: String) {
    let state = &mut w.cloud;
    if state.session.is_some() || state.pending.is_some() {
        return;
    }
    match f {
        Field::Address => {
            if state.address != s {
                state.code.clear();
                state.address = s;
            }
        }
        Field::Code => state.code = s,
    }
}

enum Job {
    Pair(String),
    List,
    Push(String, Option<Binding>, Box<Project>),
    Pull(String, String, Option<(u64, Box<Project>)>),
    Logout,
}

enum Update {
    Paired(Session, Result<Vec<Item>, Error>),
    Listed(Vec<Item>),
    Uploaded(String, Item, [u8; 32]),
    Pulled(String, Box<Document>, bool),
    Disconnected,
}

pub struct Reply {
    ticket: String,
    outcome: Result<Update, Error>,
}

impl Job {
    async fn run(self, server: &str, token: &str) -> Result<Update, Error> {
        let client = Client::new(server).map_err(Error::Other)?;
        match self {
            Self::Pair(code) => {
                let session = client.pair(code.trim()).await?;
                let items = client.list(&session.token).await;
                Ok(Update::Paired(session, items))
            }
            Self::List => Ok(Update::Listed(client.list(token).await?)),
            Self::Push(local, binding, project) => {
                let link = binding.as_ref().map(|b| (b.remote.as_str(), b.version));
                let hash = sync::digest(&project).map_err(Error::Other)?;
                let item = client.push(token, link, &project).await?;
                Ok(Update::Uploaded(local, item, hash))
            }
            Self::Pull(local, remote, baseline) => {
                let (mut doc, incremental) = match baseline {
                    Some((version, project)) => {
                        client.pull_since(token, &remote, version, &project).await?
                    }
                    None => (client.pull(token, &remote).await?, false),
                };
                doc.project = cloud::snapshot(&doc.project).map_err(Error::Other)?;
                Ok(Update::Pulled(local, Box::new(doc), incremental))
            }
            Self::Logout => {
                client.logout(token).await?;
                Ok(Update::Disconnected)
            }
        }
    }
}

pub fn apply(w: &mut Work, a: Action) -> Result<(), String> {
    let server = origin(&w.cloud.address)?;
    if a == Action::Browser {
        return browser::open(&server);
    }
    if w.cloud.pending.is_some() {
        return Err("正在同步，请稍候".into());
    }
    let local = w.p().id.clone();
    let revision = w.p().revision;
    let token = match (&w.cloud.session, &a) {
        (None, Action::Pair) => String::new(),
        (None, _) => return Err("请先配对".into()),
        (Some(_), Action::Pair) => return Err("已配对，请先断开连接".into()),
        (Some(session), _) => session.token.clone(),
    };
    let (message, job) = match a {
        Action::Review | Action::Upload => {
            let binding = w.cloud.target(&local)?.cloned();
            if w.scene_dirty || w.resources.dirty() || w.tabs.iter().any(|t| t.dirty) {
                return Err("请先保存或关闭未保存的请求和项目资源".into());
            }
            if a == Action::Review {
                w.cloud.preview = None;
                w.cloud.review = Some(Review {
                    local,
                    revision,
                    project: Box::new(cloud::snapshot(w.p())?),
                });
                return Ok(());
            }
            let review = w
                .cloud
                .review
                .take()
                .filter(|review| review.local == local && review.revision == revision)
                .ok_or("当前项目已变化，请重新确认")?;
            ("正在上传", Job::Push(local, binding, review.project))
        }
        Action::Copy | Action::Replace => {
            let preview = w.cloud.preview.take().ok_or("请先拉取云端项目")?;
            if a == Action::Copy {
                return sync::copy(w, preview.document);
            }
            return preview.apply(w);
        }
        Action::Cancel => {
            w.cloud.preview = None;
            w.cloud.review = None;
            return Ok(());
        }
        Action::Changes(page) => {
            let preview = w
                .cloud
                .preview
                .as_mut()
                .filter(|p| p.local == local)
                .ok_or("请重新拉取云端项目")?;
            preview.page = page;
            return Ok(());
        }
        Action::Pair => {
            if w.cloud.code.trim().is_empty() {
                return Err("请填写网页端生成的一次性配对码".into());
            }
            w.cloud.address = server.clone();
            ("正在配对", Job::Pair(std::mem::take(&mut w.cloud.code)))
        }
        Action::Refresh => ("正在刷新", Job::List),
        Action::Disconnect => {
            w.cloud.clear_login();
            ("正在断开", Job::Logout)
        }
        Action::Pull(remote) => {
            if !w.cloud.items.iter().any(|p| p.id == remote) {
                return Err("未找到云端项目，请刷新列表".into());
            }
            let baseline = sync::baseline(w, &remote);
            ("正在拉取", Job::Pull(local, remote, baseline))
        }
        Action::Browser => unreachable!(),
    };
    let proxy = w.proxy.clone().ok_or("预览模式下无法连接云端")?;
    let ticket = id();
    w.cloud.pending = Some((ticket.clone(), message));
    w.cloud.review = None;
    w.cloud.preview = None;
    w.rt.spawn(async move {
        let outcome = job.run(&server, &token).await;
        let _ = proxy.send_event(Event::Cloud(Box::new(Reply { ticket, outcome })));
    });
    Ok(())
}

pub fn receive(w: &mut Work, reply: Reply) -> Result<(), String> {
    if w.cloud
        .pending
        .as_ref()
        .is_none_or(|(ticket, _)| *ticket != reply.ticket)
    {
        return Ok(());
    }
    w.cloud.pending = None;
    let message = match reply.outcome {
        Ok(Update::Paired(session, items)) => {
            w.cloud.session = Some(session);
            w.cloud.saved.server = w.cloud.address.clone();
            w.cloud.items = items.map_err(|e| {
                if matches!(e, Error::Expired) {
                    w.cloud.clear_login();
                }
                String::from(e)
            })?;
            "已配对，项目仅在手动同步时传输".to_owned()
        }
        Ok(Update::Listed(items)) => {
            w.cloud.items = items;
            w.notice("云端项目已刷新");
            return Ok(());
        }
        Ok(Update::Uploaded(local, item, hash)) => {
            let message = format!("已上传「{}」 · v{}", item.name, item.version);
            w.cloud.record(local, item, hash);
            message
        }
        Ok(Update::Pulled(local, doc, incremental)) => {
            // A role change can happen without creating a new project version.
            // Keep upload controls aligned with the most recent server response.
            if let Some(current) = w.cloud.items.iter_mut().find(|p| p.id == doc.item.id)
                && current.version <= doc.item.version
            {
                *current = doc.item.clone();
            }
            if let Some(link) = w.cloud.saved.links.get(&local)
                && link.server == w.cloud.address
                && link.remote == doc.item.id
            {
                if w.p().id != local {
                    return Err("当前项目已切换，请回到原项目重新拉取".into());
                }
                let mut view = sync::Preview::new(w, *doc, link);
                view.incremental = incremental;
                w.cloud.preview = Some(Box::new(view));
                w.settings_y = 0.;
                return Ok(());
            }
            return sync::copy(w, *doc);
        }
        Ok(Update::Disconnected) => {
            w.notice("已断开连接，本地项目和版本关联已保留");
            return Ok(());
        }
        Err(error) => {
            match error {
                Error::Expired => w.cloud.clear_login(),
                Error::Conflict => {
                    w.cloud.items.clear();
                    let _ = apply(w, Action::Refresh);
                }
                Error::Other(_) | Error::Invalid | Error::Unsupported => {}
            }
            return Err(error.into());
        }
    };
    w.persist()
        .map_err(|_| format!("{message}，但本地同步记录保存失败"))?;
    w.notice(message);
    Ok(())
}
