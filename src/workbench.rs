use crate::{
    automation::{self, Automation},
    demo, environment, request,
    response::{self, Received, Viewer},
    snippets, theme,
    ui::*,
};
use apikit_core::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use winit::event_loop::EventLoopProxy;

pub enum Event {
    MockHit,
    Cloud(Box<crate::cloud::Reply>),
    Progress(String, String, Arc<Mutex<Option<Received>>>),
    Response(
        String,
        String,
        String,
        Box<(Request, Vars, apikit_core::History)>,
        Box<Received>,
    ),
    Report(String, Report),
    SuiteDone(String, Vec<Report>, bool),
}
pub struct Tab {
    pub uid: String,
    pub request: Request,
    pub query: Vec<Row>,
    pub page: usize,
    pub show_docs: bool,
    pub response: Option<Response>,
    pub sent: Option<Box<snippets::State>>,
    pub draft: Option<Box<snippets::State>>,
    pub view: Viewer,
    pub scroll: f32,
    pub dirty: bool,
    pub running: Option<(String, CancellationToken)>,
    pub pinned: bool,
    // Returned links can contain signed paths or opaque tokens.
    pub media_link: bool,
}
impl Tab {
    fn reveal_response(&mut self) {
        self.show_docs = false;
        if self.page == 9 {
            self.page = 0;
            self.scroll = 0.;
        }
    }
    pub fn new(request: Request) -> Self {
        let query = http::request_query(&request);
        Self {
            uid: id(),
            request,
            query,
            page: 0,
            show_docs: true,
            response: None,
            sent: None,
            draft: None,
            view: Viewer::default(),
            scroll: 0.,
            dirty: false,
            running: None,
            pinned: false,
            media_link: false,
        }
    }
    #[cfg(test)]
    pub(crate) fn sent_snapshot(req: &Request, vars: Vars) -> Box<snippets::State> {
        Box::new(snippets::State::snapshot(req, vars))
    }
    #[cfg(test)]
    pub(crate) fn finish(&mut self, req: &Request, vars: Vars, response: Received) {
        self.finish_public(codegen::public_request(req), vars, response);
    }

    fn finish_public(&mut self, req: Request, vars: Vars, response: Received) {
        let mut snapshot = Box::new(snippets::State::from_public(req, vars));
        if let Some(old) = self.draft.as_ref().or(self.sent.as_ref()) {
            snapshot.inherit_preferences(old);
        }
        self.draft = None;
        self.sent = Some(snapshot);
        self.running = None;
        self.response = Some(self.view.accept(response, true));
    }
    pub fn active_code(&mut self) -> Option<&mut snippets::State> {
        if self.running.is_some() {
            return None;
        }
        if self.draft.is_some() {
            return self.draft.as_deref_mut();
        }
        if self.view.page == response::Page::Actual {
            self.sent.as_deref_mut()
        } else {
            None
        }
    }
    pub(crate) fn invalidate_preview(&mut self) {
        if let Some(s) = &mut self.draft {
            s.stale = true;
        }
    }
    pub fn name(&self) -> &str {
        if self.request.name.is_empty() {
            if self.request.quick {
                "快捷请求"
            } else {
                "新建 HTTP 接口"
            }
        } else {
            &self.request.name
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    cloud: crate::cloud::Saved,
    project: String,
    side: f32,
    split: f32,
    glass: bool,
    theme: theme::Mode,
    motion: Option<bool>,
    network: apikit_core::network::Config,
    hidden: bool,
    tabs: HashMap<String, (usize, Vec<SavedTab>)>,
}
#[derive(Serialize, Deserialize)]
struct SavedTab {
    id: String,
    #[serde(serialize_with = "private_copy")]
    draft: Option<Request>,
    pinned: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Modal {
    Create,
    Resource,
    Schema,
    Palette,
    ReleaseResponses,
    Save,
    NewFolder,
    Project,
    Rename,
    Curl,
    Env,
    Scene,
    Close(usize),
    Delete,
    Import,
    Clear,
    ClearReports,
    Model,
    Bulk(request::Table),
    Reload,
    Run,
}
pub struct Popup {
    pub items: Vec<(String, A)>,
    pub anchor: Rect,
    pub offset: f32,
}
pub struct Work {
    pub cloud: crate::cloud::State,
    pub resources: crate::resources::State,
    pub schema: crate::schema::State,
    pub library: crate::library::State,
    pub palette: crate::palette::State,
    pub tab_drag: crate::tabs::Drag,
    pub projects: Vec<Project>,
    pub project: usize,
    pub tabs: Vec<Tab>,
    pub active: usize,
    // Keep a backing tab for keyboard focus while the creation choices are visible.
    pub landing: bool,
    pub nav: usize,
    pub auto: Automation,
    pub suites: crate::suites::Suites,
    pub schedule: Option<crate::scheduler::Schedule>,
    pub pending_suite: Option<crate::scheduler::Plan>,
    pub realtime: crate::realtime::Realtime,
    pub mock: crate::mock::State,
    pub protocol: crate::protocol::Composer,
    pub folded: HashSet<String>,
    pub filter: String,
    pub tree_y: f32,
    pub tab_x: f32,
    pub sidebar: f32,
    pub hidden: bool,
    pub split: f32,
    pub expanded: bool,
    pub glass: bool,
    pub theme: theme::Mode,
    pub system_dark: bool,
    pub motion: bool,
    pub dialog_y: f32,
    pub popup: Option<Popup>,
    pub modal: Option<Modal>,
    pub entry: String,
    pub extra: String,
    pub import: Option<Project>,
    pub env: environment::State,
    pub network: crate::network::State,
    pub temp: Project,
    pub toast: Option<(String, Instant)>,
    pub banner: String,
    pub jars: HashMap<(String, String), Arc<http::Jar>>,
    pub running: Option<CancellationToken>,
    pub rt: tokio::runtime::Handle,
    pub proxy: Option<EventLoopProxy<Event>>,
    pub base: String,
    session: Session,
    pub scene_dirty: bool,
    pub tree_area: Rect,
    pub req_area: Rect,
    pub resp_area: Rect,
    pub tab_area: Rect,
    pub content: Rect,
    pub reveal_tab: bool,
    pub settings_y: f32,
    pub settings_page: usize,
}
impl Work {
    pub fn new(
        rt: tokio::runtime::Handle,
        proxy: Option<EventLoopProxy<Event>>,
        preview: bool,
    ) -> Result<Self, String> {
        let base = if preview {
            "http://127.0.0.1:8080".to_owned()
        } else {
            demo::start(&rt)?
        };
        let mut projects = if preview {
            vec![demo::project(&base)]
        } else {
            store::load()?
        };
        if projects.is_empty() {
            let mut p = demo::project(&base);
            store::save(&mut p)?;
            projects.push(p);
        }
        let session = if preview {
            Session::default()
        } else {
            serde_json::from_str(&store::load_session()?).unwrap_or_default()
        };
        let project = projects
            .iter()
            .position(|p| p.id == session.project)
            .unwrap_or(0);
        let mut w = Self {
            projects,
            project,
            tabs: vec![],
            cloud: crate::cloud::State::new(session.cloud.clone()),
            resources: Default::default(),
            schema: Default::default(),
            library: Default::default(),
            palette: Default::default(),
            tab_drag: Default::default(),
            active: 0,
            landing: false,
            nav: 0,
            auto: Automation::default(),
            suites: Default::default(),
            schedule: None,
            pending_suite: None,
            realtime: crate::realtime::Realtime::new(rt.clone()),
            mock: Default::default(),
            protocol: Default::default(),
            folded: HashSet::new(),
            filter: String::new(),
            tree_y: 0.,
            tab_x: 0.,
            sidebar: if session.side > 0. {
                session.side.clamp(205., 400.)
            } else {
                254.
            },
            hidden: session.hidden,
            split: if session.split > 0. {
                session.split.clamp(0.23, 0.82)
            } else {
                0.455
            },
            expanded: false,
            glass: session.side == 0. || session.glass,
            theme: session.theme,
            system_dark: false,
            motion: !preview
                && session
                    .motion
                    .unwrap_or_else(|| !crate::native::reduce_motion()),
            dialog_y: 0.,
            popup: None,
            modal: None,
            entry: String::new(),
            extra: String::new(),
            import: None,
            env: Default::default(),
            temp: Default::default(),
            toast: None,
            banner: String::new(),
            jars: HashMap::new(),
            running: None,
            rt,
            proxy,
            base,
            network: crate::network::State::new(session.network.clone(), preview),
            session,
            scene_dirty: false,
            tree_area: Rect::default(),
            req_area: Rect::default(),
            resp_area: Rect::default(),
            tab_area: Rect::default(),
            content: Rect::default(),
            reveal_tab: true,
            settings_y: 0.,
            settings_page: 0,
        };
        w.rebind();
        if !preview
            && let Some(p) = w.projects.iter_mut().find(|p| p.id == demo::DEMO_ID)
            && p.environments.iter().any(|e| {
                e.id == demo::DEMO_ENV_ID
                    && e.vars
                        .iter()
                        .any(|r| r.key == "baseUrl" && r.value == w.base)
            })
        {
            demo::add_model_examples(p);
            // Keep the loopback port discoverable to a separate MCP process.
            store::save(p)?;
        }
        w.restore();
        Ok(w)
    }
    fn rebind(&mut self) {
        for p in &mut self.projects {
            if p.id == demo::DEMO_ID
                && let Some(env) = p
                    .environments
                    .iter_mut()
                    .find(|e| e.id == demo::DEMO_ENV_ID)
                && let Some(v) = env.vars.iter_mut().find(|v| v.key == "baseUrl")
            {
                v.value = self.base.clone();
            }
        }
    }
    pub(crate) fn restore(&mut self) {
        self.mock = Default::default();
        self.suites = Default::default();
        self.schedule = None;
        self.pending_suite = None;
        self.protocol = Default::default();
        self.realtime.close();
        self.resources = Default::default();
        self.library = Default::default();
        self.tab_drag = Default::default();
        self.tabs.clear();
        self.active = 0;
        let pid = self.p().id.clone();
        if let Some((idx, items)) = self.session.tabs.remove(&pid) {
            for s in items {
                let dirty = s.draft.is_some();
                if let Some(req) = s
                    .draft
                    .or_else(|| self.p().requests.iter().find(|q| q.id == s.id).cloned())
                {
                    let mut t = Tab::new(req);
                    t.pinned = s.pinned;
                    t.dirty = dirty;
                    self.tabs.push(t)
                }
            }
            self.active = idx.min(self.tabs.len().saturating_sub(1))
        }
        self.landing = self.tabs.is_empty() && self.p().requests.is_empty();
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(
                self.p()
                    .requests
                    .first()
                    .cloned()
                    .unwrap_or_else(|| crate::library::new_request(self)),
            ))
        }
        self.reveal_tab = true;
    }
    pub fn persist(&mut self) -> Result<(), String> {
        let pid = self.p().id.clone();
        self.session.project = pid.clone();
        self.session.split = self.split;
        self.session.side = self.sidebar;
        self.session.hidden = self.hidden;
        self.session.glass = self.glass;
        self.session.theme = self.theme;
        self.session.motion = Some(self.motion);
        self.session.cloud = self.cloud.saved().clone();
        self.session.network = self.network.saved().clone();
        let items = self
            .tabs
            .iter()
            .map(|t| SavedTab {
                id: t.request.id.clone(),
                draft: (t.dirty && !t.media_link).then(|| t.request.clone()),
                pinned: t.pinned,
            })
            .collect();
        self.session.tabs.insert(pid, (self.active, items));
        store::save_session(&serde_json::to_string(&self.session).map_err(|e| e.to_string())?)
    }
    pub fn p(&self) -> &Project {
        &self.projects[self.project]
    }
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn t(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    pub fn active_response(&mut self) -> (&mut Tab, Vec<response::Peer<'_>>) {
        let (before, rest) = self.tabs.split_at_mut(self.active);
        let (current, after) = rest.split_first_mut().expect("workbench has an active tab");
        let peers = if current.running.is_none()
            && current.response.as_ref().is_some_and(|r| r.llm.is_some())
        {
            before
                .iter()
                .chain(after.iter())
                .filter_map(|t| {
                    let res = t.response.as_ref()?;
                    (t.running.is_none() && res.llm.is_some()).then(|| response::Peer {
                        uid: &t.uid,
                        name: t.name(),
                        res,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        (current, peers)
    }
    pub fn notice(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()))
    }
    pub fn tell(&mut self, msg: String) {
        if self.modal.is_some() {
            self.banner = msg
        } else {
            self.notice(msg)
        }
    }
    pub fn show(&mut self, m: Modal, entry: impl Into<String>, extra: impl Into<String>) {
        self.dialog_y = 0.;
        self.pending_suite = None;
        self.modal = Some(m);
        self.entry = entry.into();
        self.extra = extra.into();
        self.banner.clear();
        self.popup = None;
    }
    pub fn save_project(&mut self) -> Result<(), String> {
        if self.scene_dirty {
            automation::validate_save(&self.auto, self.p())?;
            crate::suites::validate_save(self.p())?;
        }
        self.check_schedule();
        store::save(&mut self.projects[self.project])?;
        self.scene_dirty = false;
        Ok(())
    }
    pub fn special_pane(&self) -> bool {
        self.nav == 0 && (self.protocol.open || self.realtime.open)
    }
    pub fn close_pane(&self) -> A {
        if self.realtime.open {
            A::Realtime(crate::realtime::Action::Close)
        } else {
            A::Protocol(crate::protocol::Action::Close)
        }
    }
    fn leave_protocol(&mut self) {
        self.protocol.open = false;
        if self.realtime.open {
            self.realtime.close();
        }
    }
    fn select_tab(&mut self, i: usize) {
        self.leave_protocol();
        self.landing = false;
        if let Some(old) = self.tabs.get_mut(self.active) {
            old.view.pause_replay();
        }
        self.active = i;
        crate::library::activate(self);
        response::budget::trim(&mut self.tabs, self.active);
        self.nav = 0;
        self.expanded = false;
        self.reveal_tab = true
    }
    pub(crate) fn push(&mut self, req: Request, dirty: bool) {
        if let Some(i) = self.tabs.iter().position(|t| t.request.id == req.id) {
            self.select_tab(i);
            return;
        }
        if self.landing {
            self.tabs.clear();
        }
        let mut t = Tab::new(req);
        t.dirty = dirty;
        self.tabs.push(t);
        self.select_tab(self.tabs.len() - 1);
    }
    fn invalidate_peers(&mut self) {
        for tab in &mut self.tabs {
            tab.view.peers_changed();
        }
    }
    fn close(&mut self, i: usize) {
        let t = self.tabs.remove(i);
        if t.response.as_ref().is_some_and(|r| r.llm.is_some()) {
            self.invalidate_peers();
        }
        if let Some((_, token)) = t.running {
            token.cancel()
        }
        let last = self.tabs.is_empty();
        if last {
            self.tabs.push(Tab::new(crate::library::new_request(self)))
        }
        self.select_tab(if self.active > i {
            self.active - 1
        } else {
            self.active.min(self.tabs.len() - 1)
        });
        self.landing = last;
    }
    pub(crate) fn switch(&mut self, i: usize) -> Result<(), String> {
        if self.running.is_some() || self.tabs.iter().any(|t| t.running.is_some()) {
            return Err("请先停止运行中的请求或测试".into());
        }
        if self.scene_dirty {
            self.save_project()?
        }
        self.persist()?;
        self.project = i;
        self.filter.clear();
        self.folded.clear();
        self.tree_y = 0.;
        self.tab_x = 0.;
        self.nav = 0;
        self.auto = Default::default();
        self.expanded = false;
        self.restore();
        Ok(())
    }
    pub fn jar_key(&self) -> (String, String) {
        (self.p().id.clone(), self.p().active_env.clone())
    }
    // Coalesce consecutive input updates. Rebuild the draft only when
    // it becomes visible or is about to be copied, never on hover.
    pub fn refresh_preview(&mut self) {
        let Some(previous) = self.tab().draft.as_ref().filter(|s| s.stale) else {
            return;
        };
        let mut state = snippets::State::from_public(
            codegen::public_request_with_models(&self.tab().request, &self.p().models),
            codegen::public_vars(self.p()),
        );
        state.inherit_preferences(previous);
        state.ensure_generated();
        self.t().draft = Some(Box::new(state));
    }
    pub fn change(&mut self, field: &F, s: String) {
        if matches!(field, F::Req(_) | F::Url) {
            self.t().invalidate_preview();
        }
        match field {
            F::Url => {
                let t = self.t();
                t.query = http::edit_url(&mut t.request, s);
                t.dirty = true;
            }
            F::Filter => {
                self.filter = s;
                self.tree_y = 0.;
                self.settings_y = 0.
            }
            F::Find => self.t().view.find = s,
            F::Dialog => {
                self.entry = s;
                self.banner.clear()
            }
            F::Extra => self.extra = s,
            F::Req(k) => {
                let t = self.t();
                request::change(k, s, &mut t.request, &mut t.query);
                t.dirty = true;
                if t.page == 8 {
                    t.view = Default::default()
                }
            }
            F::Env(k) => environment::change(k, s, &mut self.env, &mut self.temp),
            F::Schema(k) => crate::schema::change(self, k, s),
            F::Resource(k) => crate::resources::change(self, k, s),
            F::Cloud(k) => crate::cloud::change(self, k, s),
            F::Network(k) => self.network.change(*k, s),
            F::Protocol(k) => self.protocol.edit(k, s),
            F::Realtime(k) => self.realtime.edit(k, s),
            F::Suites(k) => crate::suites::change(self, k, s),
            F::Auto(k) => {
                automation::change(k, s, &mut self.auto, &mut self.projects[self.project]);
                self.scene_dirty = true;
                self.check_schedule();
            }
        }
    }
    pub fn send(&mut self) -> Result<(), String> {
        if let Some((_, cancel)) = &self.tab().running {
            cancel.cancel();
            // Keep the ticket alive so the transport can return partial body,
            // timings and a final cancelled status to the same tab.
            return Ok(());
        }
        let req = self.tab().request.clone();
        if req.url.trim().is_empty() {
            return Err("请先输入请求地址".into());
        }
        let vars = self.p().values();
        let public_vars = codegen::public_vars(self.p());
        let models = if req.validate_response || !req.request_schema.is_empty() {
            self.p().models.clone()
        } else {
            Default::default()
        };
        // A loopback Mock endpoint must not inherit cookies from a different
        // development server on the same host.
        let jar = if self.mock.serves(&req.url) {
            Arc::default()
        } else {
            self.jars.entry(self.jar_key()).or_default().clone()
        };
        let pid = self.p().id.clone();
        let uid = self.tab().uid.clone();
        let ticket = id();
        let cancel = CancellationToken::new();
        let Some(proxy) = self.proxy.clone() else {
            return Err("当前未连接桌面窗口".into());
        };
        if self
            .tab()
            .response
            .as_ref()
            .is_some_and(|r| r.llm.is_some())
        {
            self.invalidate_peers();
        }
        let tab = self.t();
        tab.reveal_response();
        tab.view
            .begin(tab.response.take().as_ref(), tab.draft.is_some());
        tab.running = Some((ticket.clone(), cancel.clone()));
        self.rt.spawn(async move {
            // Neither slow image decoders nor a stalled window should block
            // the socket reader. Keep only one pending preview at each stage.
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            let fetch =
                http::execute_live_with_models(&req, &vars, cancel, jar, &models, move |partial| {
                    let _ = tx.try_send(partial);
                });
            let display = async {
                let slot = Arc::new(Mutex::new(None));
                let mut cache = response::PreviewCache::default();
                while let Some(partial) = rx.recv().await {
                    let Ok((frame, next)) = tokio::task::spawn_blocking(move || {
                        (Received::prepare(partial, Some(&mut cache)), cache)
                    })
                    .await
                    else {
                        break;
                    };
                    cache = next;
                    let Ok(mut pending) = slot.lock() else { break };
                    let wake = pending.replace(frame).is_none();
                    drop(pending);
                    if wake {
                        let _ = proxy.send_event(Event::Progress(
                            uid.clone(),
                            ticket.clone(),
                            slot.clone(),
                        ));
                    }
                }
            };
            let (response, ()) = tokio::join!(fetch, display);
            let frame = tokio::task::spawn_blocking(move || Received::prepare(response, None))
                .await
                .unwrap_or_else(|_| {
                    let mut frame = Received::default();
                    frame.res.error = "解析响应失败".into();
                    frame
                });
            // Use the same snapshot for privacy filtering and validation, even
            // when the user edits a model while the request is in flight.
            let history = store::history_with_models(&req, &frame.res, &models);
            let public_req = codegen::public_request_with_models(&req, &models);
            let _ = proxy.send_event(Event::Response(
                pid,
                uid,
                ticket,
                Box::new((public_req, public_vars, history)),
                Box::new(frame),
            ));
        });
        Ok(())
    }
    pub fn event(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::MockHit => {}
            Event::Cloud(reply) => crate::cloud::receive(self, *reply)?,
            Event::Progress(uid, ticket, slot) => {
                if let Some(t) = self.tabs.iter_mut().find(|t| {
                    t.uid == uid
                        && t.running
                            .as_ref()
                            .is_some_and(|v| v.0 == ticket && !v.1.is_cancelled())
                }) && let Some(partial) = slot.lock().ok().and_then(|mut frame| frame.take())
                {
                    t.response = Some(t.view.accept(partial, false));
                }
            }
            Event::Response(pid, uid, ticket, req, resp) => {
                if pid != self.p().id {
                    return Ok(());
                }
                let Some(t) = self
                    .tabs
                    .iter_mut()
                    .find(|t| t.uid == uid && t.running.as_ref().is_some_and(|v| v.0 == ticket))
                else {
                    return Ok(());
                };
                let (req, public_vars, history) = *req;
                let h = (!t.media_link).then_some(history);
                t.finish_public(req, public_vars, *resp);
                if t.response.as_ref().is_some_and(|r| r.llm.is_some()) {
                    self.invalidate_peers();
                }
                response::budget::trim(&mut self.tabs, self.active);
                if self.modal == Some(Modal::ReleaseResponses) {
                    self.dismiss();
                    self.notice("后台请求已更新，请重新确认");
                }
                let Some(h) = h else { return Ok(()) };
                let history = &mut self.projects[self.project].history;
                history.insert(0, h);
                history.truncate(1000);
                self.save_project()?;
            }
            Event::SuiteDone(pid, reports, cancelled) => {
                self.finish_suite(pid, reports, cancelled)?;
            }
            Event::Report(pid, report) => {
                if pid != self.p().id {
                    return Ok(());
                }
                self.running = None;
                let follow = !self.suites.open
                    && self.auto.page <= 1
                    && !self.scene_dirty
                    && self
                        .p()
                        .scenarios
                        .get(self.auto.scene)
                        .is_some_and(|s| s.id == report.scene_id);
                let reports = &mut self.projects[self.project].reports;
                reports.insert(0, report);
                reports.truncate(100);
                if follow {
                    self.auto.open_report(0);
                } else if self.auto.page == 2 {
                    self.auto.report = (self.auto.report + 1).min(reports.len() - 1);
                }
                self.notice("已生成本地测试报告");
                self.save_project()?;
            }
        }
        Ok(())
    }
    fn start_run(&mut self) -> Result<(), String> {
        let Some(proxy) = self.proxy.clone() else {
            return Err("当前未连接桌面窗口".into());
        };
        let project = crate::scheduler::snapshot(self.p());
        let scene = project
            .scenarios
            .get(self.auto.scene)
            .ok_or("请先创建场景")?
            .clone();
        if scene.steps.is_empty() {
            return Err("请先添加测试步骤".into());
        }
        let cancel = CancellationToken::new();
        self.running = Some(cancel.clone());
        self.rt.spawn(async move {
            let report = runner::run(&project, &scene, &Vars::new(), cancel).await;
            let _ = proxy.send_event(Event::Report(project.id, report));
        });
        Ok(())
    }
    fn save_request(&mut self) -> Result<(), String> {
        let private = crate::library::save_request(self)?;
        self.t().dirty = false;
        self.t().media_link = false;
        self.reveal_tab = true;
        self.notice(if private {
            "已保存 · 私密值未写入项目"
        } else {
            "已保存到本地"
        });
        Ok(())
    }
    pub(crate) fn new_project(&mut self, mut project: Project) -> Result<(), String> {
        if self.running.is_some() || self.tabs.iter().any(|t| t.running.is_some()) {
            return Err("请先停止运行中的请求或测试".into());
        }
        if self.scene_dirty {
            self.save_project()?;
        }
        store::save(&mut project)?;
        self.projects.push(project);
        self.switch(self.projects.len() - 1)
    }

    fn confirm(&mut self) -> Result<(), String> {
        let Some(m) = self.modal else { return Ok(()) };
        let name = self.entry.trim().to_owned();
        if matches!(
            m,
            Modal::Save
                | Modal::NewFolder
                | Modal::Project
                | Modal::Rename
                | Modal::Scene
                | Modal::Import
        ) && name.is_empty()
        {
            return Err("请填写名称".into());
        }
        match m {
            Modal::Create => return Ok(()),
            Modal::Schema => return crate::schema::confirm(self),
            Modal::Resource => return crate::resources::confirm(self),
            Modal::Palette => return crate::palette::apply(self, crate::palette::Action::Accept),
            Modal::ReleaseResponses => {
                let n = response::budget::clear(&mut self.tabs, self.active);
                self.notice(format!("已释放 {n} 个后台响应"));
            }
            Modal::Save => {
                let folder = self.extra.trim().to_owned();
                if !folder.is_empty() && folder != self.tab().request.folder {
                    crate::library::validate_path(&folder)?;
                }
                let t = self.t();
                t.request.name = name;
                if !folder.is_empty() {
                    t.request.quick = false;
                }
                t.request.folder = folder;
                t.dirty = true;
                self.save_request()?
            }
            Modal::NewFolder => crate::library::create_folder(self, name)?,
            Modal::Project => {
                let e = Environment {
                    id: id(),
                    name: "本地环境".into(),
                    vars: vec![Row::new("baseUrl", "")],
                };
                self.new_project(Project {
                    id: id(),
                    name,
                    active_env: e.id.clone(),
                    environments: vec![e],
                    ..Default::default()
                })?
            }
            Modal::Rename => {
                let p = &mut self.projects[self.project];
                let previous = (
                    std::mem::replace(&mut p.name, name),
                    std::mem::replace(&mut p.description, self.extra.trim().to_owned()),
                );
                if let Err(err) = self.save_project() {
                    let p = &mut self.projects[self.project];
                    (p.name, p.description) = previous;
                    return Err(err);
                }
            }
            Modal::Scene => {
                automation::validate_save(&self.auto, self.p())?;
                let p = &mut self.projects[self.project];
                p.scenarios.push(Scenario {
                    id: id(),
                    name,
                    ..Default::default()
                });
                self.auto.open_scene(p.scenarios.len() - 1);
                automation::reveal(self);
                self.nav = 1;
                self.save_project()?
            }
            Modal::Curl => {
                let (mut q, warnings) = curl::parse_with_warnings(&self.entry)?;
                q.id = id();
                q.quick = true;
                q.module_id = self.library.module_id.clone();
                self.push(q, true);
                if self.tab().request.body_kind != "none" {
                    self.t().page = 1
                }
                self.notice(
                    warnings
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| "已导入到新标签 · 尚未发送".into()),
                );
            }
            Modal::Env => {
                environment::validate(&self.temp)?;
                let p = &mut self.projects[self.project];
                p.environments = self.temp.environments.clone();
                p.active_env = self.temp.active_env.clone();
                self.save_project()?;
                let message = self.env.commit(&self.temp);
                self.notice(message);
            }
            Modal::Close(i) => self.close(i),
            Modal::Delete => {
                let key = self.tab().request.id.clone();
                if self.p().scenarios.iter().any(|s| s.steps.contains(&key)) {
                    return Err("有测试场景引用此接口，请先移除对应步骤".into());
                }
                self.projects[self.project].requests.retain(|q| q.id != key);
                self.save_project()?;
                self.close(self.active);
            }
            Modal::Import => {
                let mut p = self.import.clone().ok_or("数据为空")?;
                p.name = name;
                self.new_project(p)?;
                self.notice("项目已导入");
            }
            Modal::Clear => {
                self.projects[self.project].history.clear();
                self.save_project()?
            }
            Modal::ClearReports => {
                self.projects[self.project].reports.clear();
                self.auto.page = 0;
                self.auto.report = 0;
                self.save_project()?
            }
            Modal::Model => {}
            Modal::Bulk(kind) => {
                let text = self.entry.clone();
                let t = self.t();
                request::apply_bulk(kind, &text, &mut t.request, &mut t.query)?;
                t.dirty = true
            }
            Modal::Reload => {
                if self.running.is_some() || self.tabs.iter().any(|t| t.running.is_some()) {
                    return Err("请先停止正在运行的任务".into());
                }
                let projects = store::load()?;
                if projects.is_empty() {
                    return Err("项目库为空，当前修改已保留".into());
                }
                let i = projects
                    .iter()
                    .position(|p| p.id == self.p().id)
                    .unwrap_or(0);
                self.project = i;
                self.projects = projects;
                self.rebind();
                self.auto = Default::default();
                self.scene_dirty = false;
                self.nav = 0;
                self.restore();
                self.jars.clear();
                self.notice("已从本机重新载入项目")
            }
            Modal::Run if self.pending_suite.is_some() => self.confirm_suite()?,
            Modal::Run => self.start_run()?,
        }
        self.dismiss();
        Ok(())
    }
    pub fn dismiss(&mut self) {
        self.pending_suite = None;
        if self.modal == Some(Modal::Palette) {
            self.palette = Default::default();
        }
        self.popup = None;
        self.modal = None;
        self.entry.clear();
        self.extra.clear();
        self.import = None;
        self.temp = Default::default();
        self.env = Default::default();
        self.banner.clear();
    }
    fn save_as(&mut self) {
        let q = &self.tab().request;
        self.show(
            Modal::Save,
            if q.name.is_empty() {
                "".to_string()
            } else {
                q.name.clone()
            },
            q.folder.clone(),
        )
    }
    fn select_page(&mut self, i: usize) {
        let t = self.t();
        t.page = i;
        if i == 8 {
            t.show_docs = t.running.is_none();
        }
        t.scroll = 0.;
        self.expanded = false;
    }
    pub fn command(&mut self, action: A, anchor: Rect) -> Result<(), String> {
        self.popup = None;
        if matches!(action, A::Req(_) | A::Method(_))
            || matches!(action, A::Confirm) && self.modal != Some(Modal::Palette)
        {
            self.t().invalidate_preview();
        }
        if matches!(action, A::PickEnv(_))
            || (matches!(action, A::Confirm) && self.modal == Some(Modal::Env))
        {
            self.protocol.clear_session();
            for tab in &mut self.tabs {
                tab.invalidate_preview();
            }
        }
        if matches!(
            action,
            A::Scene(_) | A::Report(_) | A::NewScene | A::Auto(_)
        ) {
            self.suites.open = false;
        }
        match action {
            A::Mock(a) => crate::mock::apply(self, a, anchor)?,
            A::OpenProtocol(mcp) => {
                self.dismiss();
                self.command(A::Nav(0), anchor)?;
                self.protocol.start(mcp);
            }
            A::OpenRealtime(socket_io) => {
                self.dismiss();
                if self.realtime.open {
                    self.realtime
                        .apply(crate::realtime::Action::Protocol(socket_io))?;
                } else {
                    self.command(A::Nav(0), anchor)?;
                    self.realtime.start(socket_io);
                }
            }
            A::Protocol(a) => crate::protocol::apply(self, a)?,
            A::Realtime(a) => self.realtime.apply(a)?,
            A::Send if self.special_pane() && self.realtime.open => {
                self.realtime.apply(self.realtime.submit())?
            }
            A::Save if self.special_pane() && self.realtime.open => {
                self.notice("实时调试仅在本次会话中保留")
            }
            A::Send | A::Save if self.special_pane() => {
                crate::protocol::apply(self, crate::protocol::Action::Build)?
            }
            A::OpenSuites => {
                if self.nav != 1 {
                    self.command(A::Nav(1), anchor)?;
                }
                crate::suites::open(self);
                if let Some(timer) = &self.schedule
                    && let Some(index) = self.p().suites.iter().position(|s| s.id == timer.suite_id)
                {
                    self.suites.selected = index;
                }
            }
            A::Suites(a) => crate::suites::apply(self, a)?,
            A::RunSuite(i) => self.review_suite(i, None)?,
            A::ScheduleSuite(_, 0) => {
                self.schedule = None;
                self.notice("已关闭本机定时任务");
            }
            A::ScheduleSuite(i, minutes) => self.review_suite(i, Some(minutes))?,
            A::Cloud(a) => crate::cloud::apply(self, a)?,
            A::Resource(crate::resources::Action::SchemaMenu) => {
                crate::resources::schema_menu(self, anchor)?
            }
            A::Resource(crate::resources::Action::RequestSchemaMenu) => {
                crate::resources::request_schema_menu(self, anchor)?
            }
            A::Schema(a) => crate::schema::apply(self, a, anchor)?,
            A::Resource(a) => crate::resources::apply(self, a)?,
            A::Library(a) => crate::library::apply(self, a, anchor)?,
            A::Palette(a) => crate::palette::apply(self, a)?,
            A::ReleaseResponses => {
                if let Some(summary) = response::budget::summary(&self.tabs, self.active) {
                    self.show(Modal::ReleaseResponses, summary, "");
                } else {
                    self.notice("没有可释放的后台响应");
                }
            }
            A::Reorder(from, to) => crate::tabs::reorder(self, from, to),
            A::Idle
            | A::Completion(_)
            | A::Focus(_)
            | A::Window(_)
            | A::Drag
            | A::ResizeSide
            | A::ResizeEvents
            | A::ResizeResponse => {}
            A::Select(items) => {
                self.popup = Some(Popup {
                    items,
                    anchor,
                    offset: 0.,
                })
            }
            A::Panel => {
                self.hidden = !self.hidden;
                self.reveal_tab = true;
            }
            A::Nav(n) => {
                self.t().view.pause_replay();
                if self.nav == 1 && self.scene_dirty {
                    self.save_project()?
                }
                self.leave_protocol();
                self.nav = n;
                if n == crate::mock::PAGE {
                    crate::mock::enter(self);
                }
                if n == 3 {
                    self.settings_page = 0;
                }
                self.reveal_tab = true;
                self.settings_y = 0.;
                self.filter.clear();
                self.tree_y = 0.;
                self.expanded = false;
            }
            A::SettingsPage(i) => {
                if self.nav != 3 {
                    self.command(A::Nav(3), anchor)?;
                }
                self.settings_page = i;
                self.settings_y = 0.;
            }
            A::Tab(i) => self.select_tab(i),
            A::Open(i) => {
                if self.scene_dirty {
                    self.save_project()?
                }
                let req = self.p().requests.get(i).ok_or("接口不存在")?.clone();
                self.push(req, false)
            }
            A::New => {
                if self.scene_dirty {
                    self.save_project()?
                }
                self.push(crate::library::new_request(self), false);
            }
            A::TogglePin(i) => self.tabs[i].pinned = !self.tabs[i].pinned,
            A::Close(i) => {
                if self.tabs[i].dirty {
                    self.show(Modal::Close(i), self.tabs[i].name().to_owned(), "")
                } else {
                    self.close(i)
                }
            }
            A::SaveAs => self.save_as(),
            A::Save if self.nav != 1 && (self.landing || self.nav != 0) => {}
            A::Save => {
                if self.nav == 1 {
                    self.save_project()?;
                    self.notice("自动化测试已保存")
                } else if self.tab().request.name.is_empty()
                    || !self
                        .p()
                        .requests
                        .iter()
                        .any(|v| v.id == self.tab().request.id)
                {
                    self.save_as()
                } else {
                    self.save_request()?
                }
            }
            A::Send if self.landing => return self.command(A::New, anchor),
            A::Send => self.send()?,
            A::Method(s) => {
                let t = self.t();
                t.request.method = s;
                t.dirty = true
            }
            A::Page(i) => self.select_page(i),
            A::AddRule(rule) => {
                let t = self.t();
                t.request.rules.push(rule);
                t.dirty = true;
                self.select_page(6);
                self.notice("已添加后置操作，可编辑并保存")
            }
            A::Expand => self.expanded = !self.expanded,
            A::BindPath(name) => {
                let (index, added) = request::path::bind(&mut self.t().request, &name)?;
                if added {
                    self.t().dirty = true;
                    self.t().invalidate_preview();
                    self.notice("已添加前置赋值，填写后勾选启用");
                }
                self.select_page(5);
                self.t().scroll = request::path::scroll_to_assignment(index);
            }
            A::Req(request::Action::Bulk(kind)) => {
                let t = self.tab();
                let text = request::bulk(kind, &t.request, &t.query);
                self.show(Modal::Bulk(kind), text, "")
            }
            A::Req(a) => {
                let t = self.t();
                request::apply(a, &mut t.request, &mut t.query)?;
                t.dirty = true;
            }
            A::Resp(response::Action::OpenUrl(link)) => {
                let url = response::media::remote(&link).ok_or("不支持此媒体地址")?;
                let mut draft = crate::library::new_request(self);
                draft.name = "媒体请求".into();
                draft.url = url.into();
                self.push(draft, false);
                self.t().media_link = true;
                self.notice("已新建临时 GET，请检查地址后手动发送");
            }
            A::Resp(a) => {
                let copied = matches!(
                    a,
                    response::Action::Copy
                        | response::Action::Events(response::EventAction::Copy)
                        | response::Action::Read(
                            response::ReadAction::CopyValue(_)
                                | response::ReadAction::CopySelection
                                | response::ReadAction::CopyLine(_)
                        )
                );
                if a == response::Action::Copy && self.tab().view.page == response::Page::Duel {
                    let (t, peers) = self.active_response();
                    let text = t
                        .view
                        .duel_text(t.response.as_ref().ok_or("暂无模型输出")?, &peers);
                    return self.command(A::Copy(text), anchor);
                }
                let t = self.t();
                response::apply(a, &mut t.view, t.response.as_ref(), &mut t.request)?;
                if copied {
                    self.notice("已复制")
                }
            }
            A::Auto(automation::Action::ChooseClause(i, g, k)) => {
                let menu = automation::clause_menu(self.p(), &self.auto, i, g, k)?;
                return self.command(menu, anchor);
            }
            A::Auto(automation::Action::ChooseVariable(i)) => {
                let menu = automation::variable_menu(self.p(), &self.auto, i)?;
                return self.command(menu, anchor);
            }
            A::Auto(automation::Action::Choose(single)) => {
                let menu = automation::request_menu(self.p(), single);
                return self.command(menu, anchor);
            }
            A::Auto(a) => {
                let reveal = matches!(
                    a,
                    automation::Action::NewDataset
                        | automation::Action::Single(_)
                        | automation::Action::UseInScene(_)
                        | automation::Action::Promote
                        | automation::Action::Duplicate
                );
                let modified = automation::modifies(&a);
                automation::apply(a, &mut self.auto, &mut self.projects[self.project])?;
                self.scene_dirty |= modified;
                if modified {
                    self.check_schedule();
                }
                if reveal {
                    automation::reveal(self)
                }
            }
            A::Env(a) => {
                self.banner.clear();
                environment::apply(a, &mut self.env, &mut self.temp)?;
            }
            A::Network(a) => {
                crate::network::apply(self, a)?;
                self.check_schedule();
            }
            A::Run => {
                if let Some(token) = &self.running {
                    token.cancel();
                    self.notice("已请求停止");
                    return Ok(());
                }
                if self.nav == 1 && self.suites.open {
                    if !self.suites.can_run() {
                        return Ok(());
                    }
                    return self.review_suite(self.suites.selected, None);
                }
                automation::validate(&self.auto, self.p())?;
                if self.scene_dirty {
                    self.save_project()?
                }
                let p = self.p();
                let scene = p.scenarios.get(self.auto.scene).ok_or("请先新建场景")?;
                if scene.steps.is_empty() {
                    return Err("请先添加步骤".into());
                }
                let hosts = automation::destinations(p, scene)?;
                let calls = runner::planned_steps(p, scene)?;
                let wait = runner::planned_wait_ms(p, scene)?;
                let label = format!(
                    "{}   ·   {} 个步骤 × {} 行数据   ·   最多 {calls} 次请求",
                    scene.name,
                    scene.steps.len(),
                    runner::scenario_data(p, scene)?.len().max(1)
                );
                self.show(
                    Modal::Run,
                    label,
                    format!(
                        "{}\n\n预设等待共 {} ms，条件不满足时跳过对应步骤。",
                        hosts.into_iter().collect::<Vec<_>>().join("，"),
                        wait
                    ),
                )
            }
            A::Scene(i) => {
                if self.scene_dirty && automation::validate_save(&self.auto, self.p()).is_ok() {
                    self.save_project()?
                }
                self.auto.open_scene(i);
            }
            A::Report(i) => {
                self.auto.open_report(i);
            }
            A::NewScene => self.show(Modal::Scene, "", ""),
            A::ClearReports => self.show(Modal::ClearReports, "", ""),
            A::Folder(s) => {
                if !self.folded.remove(&s) {
                    self.folded.insert(s);
                }
            }
            A::NewFolder => self.show(Modal::NewFolder, "", ""),
            A::NewProject => self.show(Modal::Project, "", ""),
            A::RenameProject => self.show(
                Modal::Rename,
                self.p().name.clone(),
                self.p().description.clone(),
            ),
            A::Reload => self.show(Modal::Reload, "", ""),
            A::ChooseProject(i) => {
                if i != self.project {
                    self.switch(i)?
                } else if self.nav != 0 {
                    self.command(A::Nav(0), anchor)?
                }
            }
            A::PickEnv(id) => {
                self.projects[self.project].active_env = id;
                self.save_project()?
            }
            A::Environments => {
                self.env = Default::default();
                self.temp = Project {
                    id: self.p().id.clone(),
                    active_env: self.p().active_env.clone(),
                    environments: self.p().environments.clone(),
                    ..Default::default()
                };
                self.show(Modal::Env, "", "")
            }
            A::Curl => self.show(Modal::Curl, "", ""),
            A::DeleteRequest => self.show(Modal::Delete, self.tab().name().to_owned(), ""),
            A::Duplicate => {
                let mut q = self.tab().request.clone();
                q.id = id();
                q.name = format!("{} 副本", self.tab().name());
                self.push(q, true)
            }
            A::ClearJar => {
                self.jars.remove(&self.jar_key());
                self.notice("当前环境的 Cookie 已清空")
            }
            A::ClearHistory => self.show(Modal::Clear, "", ""),
            A::ClearFilter => {
                self.filter.clear();
                self.reveal_tab = true;
                self.tree_y = 0.;
                self.settings_y = 0.
            }
            A::History(i) => {
                let mut q = self
                    .p()
                    .history
                    .get(i)
                    .ok_or("未找到历史记录")?
                    .request
                    .clone();
                q.id = id();
                self.push(q, true);
            }
            A::Model(k) => {
                let schema = self.p().models.get(&k).ok_or("未找到模型")?;
                let s = serde_json::to_string_pretty(schema).map_err(|e| e.to_string())?;
                self.show(Modal::Model, k, s);
            }
            A::Import => {
                if let Some(f) = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .pick_file()
                {
                    if f.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024 {
                        return Err("导入文件超过 16 MiB".into());
                    }
                    let data = std::fs::read_to_string(f).map_err(|e| e.to_string())?;
                    let (p, warnings) = import::parse(&data)?;
                    self.show(Modal::Import, p.name.clone(), warnings.join("\n"));
                    self.import = Some(p);
                }
            }
            A::Export => {
                let data = import::export(self.p())?;
                if let Some(f) = rfd::FileDialog::new()
                    .set_file_name("project.apikit.json")
                    .save_file()
                {
                    std::fs::write(f, data).map_err(|e| e.to_string())?;
                    self.notice("已导出本地项目，未包含历史和私密值")
                }
            }
            A::Copy(s) => {
                arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(s))
                    .map_err(|_| "无法写入剪贴板")?;
                self.notice("已复制")
            }
            A::CodeSent => {
                let t = self.t();
                if t.running.is_some() {
                    return Err("请等待当前请求完成".into());
                }
                let code = t.sent.as_mut().ok_or("请先发送请求")?;
                code.ensure_generated();
                t.reveal_response();
                t.draft = None;
                t.view.details = false;
                t.view.search = false;
                t.view.find.clear();
                response::apply(
                    response::Action::Tab(response::Page::Actual),
                    &mut t.view,
                    t.response.as_ref(),
                    &mut t.request,
                )?;
            }
            A::CodeDraft => {
                let t = self.t();
                if t.running.is_some() {
                    return Err("请等待当前请求完成".into());
                }
                let mut next = snippets::State::default();
                if let Some(previous) = t.draft.as_ref().or(t.sent.as_ref()) {
                    next.inherit_preferences(previous);
                }
                next.stale = true;
                t.reveal_response();
                t.draft = Some(Box::new(next));
                self.refresh_preview();
            }
            A::CloseDraft => self.t().draft = None,
            A::Snippet(a) => {
                if self.modal.is_some() || self.nav != 0 {
                    return Ok(());
                }
                self.refresh_preview();
                let Some(state) = self.t().active_code() else {
                    return Ok(());
                };
                state.ensure_generated();
                if let Some(msg) = state.apply(a)? {
                    self.notice(msg);
                }
            }
            A::Theme(mode) => self.theme = mode,
            A::ToggleMotion => self.motion = !self.motion,
            A::CopyCurl => {
                let data = curl::export_with_models(&self.tab().request, &self.p().models);
                if data.starts_with('#') {
                    return Err(data);
                }
                self.command(A::Copy(data), anchor)?;
                self.notice("已复制 cURL · 私密字段已隐藏")
            }
            A::Confirm => self.confirm()?,
            A::Dismiss if self.modal == Some(Modal::Schema) => crate::schema::dismiss(self),
            A::Dismiss if self.modal == Some(Modal::Resource) => crate::resources::dismiss(self)?,
            A::Dismiss => self.dismiss(),
            A::ToggleGlass => self.glass = !self.glass,
            A::ResetLayout => {
                self.sidebar = 254.;
                self.hidden = false;
                self.split = 0.455;
                self.expanded = false;
                self.glass = true;
            }
        }
        Ok(())
    }
}

fn private_copy<S: serde::Serializer>(value: &Option<Request>, s: S) -> Result<S::Ok, S::Error> {
    value.as_ref().map(store::redact).serialize(s)
}
