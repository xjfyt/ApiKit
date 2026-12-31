//! A manually started, loopback-only snapshot. No endpoint is published just
//! by opening the page. Dropping the state on project switch stops the server.
mod sample;
mod server;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    ui::*,
    workbench::{Event, Work},
};
use apikit_core::{Project, Request};
use indexmap::IndexMap;
use server::{Route, Service};
pub(crate) use view::draw;

pub const PAGE: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    FromTab,
    Select(usize),
    Inspect(String),
    CopyBody,
    Include(usize),
    SelectedOnly,
    ChooseCode,
    ChooseDelay,
    Code(u16),
    Delay(u64),
    Start,
    Stop,
    CopyUrl,
    Draft,
    Design,
    Activity(bool),
    Clear,
}

struct Source {
    id: String,
    name: String,
    method: String,
    path: String,
    hint: &'static str,
}
struct Preview {
    route: Route,
    generated: bool,
    lines: Vec<usize>,
    columns: usize,
}
impl Preview {
    fn new(req: &Request, p: &Project) -> Result<Self, String> {
        let data = sample::prepare(req, p)?;
        let mut lines = vec![0];
        lines.extend(data.body.match_indices('\n').map(|(i, _)| i + 1));
        let columns = data
            .body
            .lines()
            .map(|line| {
                line[..line.floor_char_boundary(line.len().min(4096))]
                    .chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or_default();
        Ok(Self {
            columns,
            route: Route {
                id: req.id.clone(),
                method: req.method.to_ascii_uppercase(),
                path: data.path,
                status: data.status,
                body: data.body,
                delay_ms: 0,
            },
            generated: data.generated,
            lines,
        })
    }
}

#[derive(Default)]
pub struct State {
    sources: Vec<Source>,
    current: usize,
    selected: IndexMap<String, Preview>,
    draft: Option<Result<Preview, String>>,
    service: Option<Service>,
    address: Option<String>,
    selected_only: bool,
    activity: bool,
    results: Vec<usize>,
    filter: Option<String>,
    list_y: f32,
    body_y: f32,
    log_y: f32,
    body_x: f32,
    list_area: Rect,
    reveal: bool,
}

impl State {
    pub fn active(&self) -> bool {
        self.service.is_some()
    }
    pub fn serves(&self, url: &str) -> bool {
        self.service.as_ref().is_some_and(|s| {
            url.trim()
                .strip_prefix(s.origin())
                .is_some_and(|p| p.is_empty() || p.starts_with(['/', '?', '#']))
        })
    }
    pub fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        if self.list_area.contains(x, y) {
            self.list_y += dy;
        } else if self.activity {
            self.log_y += dy;
        } else {
            self.body_y += dy;
            self.body_x = (self.body_x + dx).max(0.);
        }
    }
    fn source(&self) -> Option<&Source> {
        self.sources.get(self.current)
    }
    fn current(&self) -> Option<&Preview> {
        let row = self.source()?;
        self.selected
            .get(&row.id)
            .or_else(|| self.draft.as_ref()?.as_ref().ok())
    }
    fn current_mut(&mut self) -> Result<&mut Preview, String> {
        let id = &self.sources.get(self.current).ok_or("请先选择接口")?.id;
        self.selected
            .get_mut(id)
            .or_else(|| self.draft.as_mut()?.as_mut().ok())
            .ok_or("请先完善接口示例".into())
    }
    fn select(&mut self, i: usize, p: &Project) -> Result<(), String> {
        let source = self.sources.get(i).ok_or("接口已变化")?;
        self.current = i;
        self.address = self.service.as_ref().and_then(|svc| {
            self.selected
                .get(&source.id)
                .map(|item| svc.route_url(&item.route))
        });
        self.activity = false;
        self.body_y = 0.;
        self.body_x = 0.;
        self.draft = if self.selected.contains_key(&source.id) {
            None
        } else {
            let req = p
                .requests
                .iter()
                .find(|r| r.id == source.id)
                .ok_or("接口已移除")?;
            Some(Preview::new(req, p))
        };
        Ok(())
    }
    fn rebuild(&mut self, p: &Project) {
        self.filter = None;
        self.list_y = 0.;
        self.reveal = true;
        if self.active() {
            return;
        }
        let last = self.source().map(|s| s.id.clone());
        self.sources = p
            .requests
            .iter()
            .filter(|req| !req.quick)
            .map(|req| {
                let example = !req.example.trim().is_empty();
                Source {
                    id: req.id.clone(),
                    name: req.name.clone(),
                    method: req.method.to_ascii_uppercase(),
                    path: sample::path(&req.url).unwrap_or_default(),
                    hint: if example {
                        "示例"
                    } else if !req.schema.trim().is_empty() {
                        "结构"
                    } else {
                        ""
                    },
                }
            })
            .collect();
        // Never carry a removed or edited route into a later run.
        let mut pruned = false;
        self.selected.retain(|id, preview| {
            let keep = p
                .requests
                .iter()
                .find(|r| &r.id == id && !r.quick)
                .and_then(|r| Preview::new(r, p).ok())
                .is_some_and(|new| {
                    new.route.path == preview.route.path
                        && new.route.body == preview.route.body
                        && new.route.method == preview.route.method
                });
            pruned |= !keep;
            keep
        });
        if self.selected.is_empty() || pruned {
            self.selected_only = false;
        }
        self.current = self
            .sources
            .iter()
            .position(|s| Some(&s.id) == last.as_ref())
            .or_else(|| self.sources.iter().position(|s| s.hint == "示例"))
            .unwrap_or(0);
        self.draft = None;
        let _ = self.select(self.current, p);
    }
    fn search(&mut self, filter: &str) {
        if self.filter.as_deref() == Some(filter) {
            return;
        }
        self.filter = Some(filter.to_owned());
        self.results.clear();
        let word = filter.trim().to_lowercase();
        self.results.extend(
            self.sources
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    (!self.selected_only || self.selected.contains_key(&s.id))
                        && (word.is_empty()
                            || s.name.to_lowercase().contains(&word)
                            || s.method.to_lowercase().contains(&word)
                            || s.path.to_lowercase().contains(&word))
                })
                .map(|(i, _)| i),
        );
        self.list_y = 0.;
    }
    fn toggle(&mut self, i: usize, p: &Project) -> Result<(), String> {
        if i != self.current {
            self.select(i, p)?;
        }
        let id = self.source().ok_or("请先选择接口")?.id.clone();
        if let Some(old) = self.selected.shift_remove(&id) {
            self.draft = Some(Ok(old));
            if self.selected_only {
                self.filter = None;
            }
            if self.selected.is_empty() {
                self.selected_only = false;
            } else if self.selected_only
                && let Some(next) = self
                    .sources
                    .iter()
                    .position(|s| self.selected.contains_key(&s.id))
            {
                self.select(next, p)?;
                self.reveal = true;
            }
        } else {
            let preview = self
                .draft
                .as_ref()
                .ok_or("请先填写示例")?
                .as_ref()
                .map_err(Clone::clone)?;
            let size = self
                .selected
                .values()
                .map(|v| v.route.body.len())
                .sum::<usize>()
                + preview.route.body.len();
            if self.selected.len() >= 128 || size > 4 * 1024 * 1024 {
                return Err("最多启用 128 条路由，示例合计不超过 4 MiB".into());
            }
            server::validate(std::slice::from_ref(&preview.route))?;
            if let Some(Ok(item)) = self.draft.take() {
                self.selected.insert(id, item);
            }
        }
        self.activity = false;
        if self.selected_only {
            self.filter = None;
        }
        Ok(())
    }
    fn url(&self) -> Result<String, String> {
        self.address.clone().ok_or("此接口未启用".into())
    }
}

pub fn enter(w: &mut Work) {
    w.mock.rebuild(&w.projects[w.project]);
}

pub fn apply(w: &mut Work, action: Action, anchor: Rect) -> Result<(), String> {
    if action == Action::FromTab {
        let tab = w.tab();
        if tab.dirty || tab.request.quick {
            return Err("请先保存为正式接口，再预览 Mock".into());
        }
        let id = tab.request.id.clone();
        if w.mock.active() && !w.mock.selected.contains_key(&id) {
            return Err("当前服务未包含该接口，请先停止服务".into());
        }
        w.command(A::Nav(PAGE), Rect::default())?;
        return apply(w, Action::Inspect(id), anchor);
    }
    if w.nav != PAGE {
        return Ok(());
    }
    let state = &mut w.mock;
    let p = &w.projects[w.project];
    if matches!(action, Action::Code(_) | Action::Delay(_))
        && !state.active()
        && state.draft.is_some()
    {
        state.toggle(state.current, p)?;
    }
    match action {
        Action::FromTab => unreachable!(),
        Action::ChooseCode | Action::ChooseDelay => {
            if state.active() {
                return Err("请先停止服务再更改路由".into());
            }
            let menu = match action {
                Action::ChooseCode => A::Select(
                    [
                        200, 201, 202, 204, 301, 304, 400, 401, 403, 404, 409, 422, 429, 500, 502,
                        503, 504,
                    ]
                    .into_iter()
                    .map(|n| {
                        let name = reqwest::StatusCode::from_u16(n)
                            .ok()
                            .and_then(|v| v.canonical_reason())
                            .unwrap_or_default();
                        (format!("{n}  {name}"), A::Mock(Action::Code(n)))
                    })
                    .collect(),
                ),
                Action::ChooseDelay => A::Select(
                    [0, 100, 250, 500, 1000, 2000, 3000, 5000, 10000]
                        .into_iter()
                        .map(|n| (format!("{n} ms"), A::Mock(Action::Delay(n))))
                        .collect(),
                ),

                _ => unreachable!(),
            };
            w.command(menu, anchor)?;
        }

        Action::Inspect(id) => {
            let i = state
                .sources
                .iter()
                .position(|s| s.id == id)
                .ok_or("找不到该接口")?;
            w.filter.clear();
            state.selected_only = state.active();
            state.filter = None;
            state.select(i, p)?;
            state.reveal = true;
        }
        Action::CopyBody => {
            let body = state.current().ok_or("暂无响应示例")?.route.body.clone();
            w.command(A::Copy(body), Rect::default())?;
        }
        Action::Select(i) => state.select(i, p)?,
        Action::SelectedOnly => {
            state.selected_only = !state.selected_only;
            state.filter = None;
            if state.selected_only
                && !state
                    .source()
                    .is_some_and(|s| state.selected.contains_key(&s.id))
                && let Some(i) = state
                    .sources
                    .iter()
                    .position(|s| state.selected.contains_key(&s.id))
            {
                state.select(i, p)?;
            }
        }
        Action::Stop => {
            state.service.take();
            state.address = None;
            state.selected_only = false;
            state.activity = false;
            w.filter.clear();
            enter(w);
            w.notice("本地 Mock 已停止");
        }
        Action::Clear => {
            if let Some(s) = &state.service {
                s.clear();
                state.log_y = 0.;
            }
        }
        Action::Activity(show) => {
            state.activity = show && state.active();
            state.log_y = 0.;
        }
        Action::CopyUrl => {
            let url = state.url()?;
            w.command(A::Copy(url), Rect::default())?;
        }
        Action::Draft => {
            let url = state.url()?;
            let item = state.source().ok_or("请选择接口")?;
            let req = Request {
                name: format!("Mock · {}", item.name),
                method: item.method.clone(),
                url,
                quick: true,
                follow: false,
                ..Request::new()
            };
            w.filter.clear();
            w.push(req, true);
            w.notice("已创建本机调试草稿，未带入原接口参数和鉴权");
        }
        Action::Design => {
            let id = &state.source().ok_or("请选择接口")?.id;
            let i = p
                .requests
                .iter()
                .position(|r| &r.id == id)
                .ok_or("接口已移除")?;
            w.filter.clear();
            w.command(A::Open(i), Rect::default())?;
            w.command(A::Page(8), Rect::default())?;
        }
        _ if state.active() => return Err("请先停止服务再更改路由".into()),
        Action::Include(i) => state.toggle(i, p)?,
        Action::Code(code) => state.current_mut()?.route.status = code,
        Action::Delay(ms) => state.current_mut()?.route.delay_ms = ms,
        Action::Start => {
            if state.selected.is_empty() {
                state.toggle(state.current, p)?;
            }
            let routes = state.selected.values().map(|v| v.route.clone()).collect();
            let proxy = w.proxy.clone();
            state.service = Some(server::start(&w.rt, routes, move || {
                if let Some(proxy) = &proxy {
                    let _ = proxy.send_event(Event::MockHit);
                }
            })?);
            state.reveal = true;
            state.selected_only = true;
            state.filter = None;
            state.activity = false;
            w.filter.clear();
            let first = state
                .sources
                .iter()
                .position(|s| state.selected.contains_key(&s.id))
                .ok_or("请先选择接口")?;
            let next = if state
                .source()
                .is_some_and(|s| state.selected.contains_key(&s.id))
            {
                state.current
            } else {
                first
            };
            state.select(next, p)?;
            w.notice("已启动本地 Mock，仅本机可访问");
        }
    }
    Ok(())
}
