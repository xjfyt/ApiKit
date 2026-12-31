//! A schedule is an explicit grant to run one reviewed, immutable local suite.
//! Never serialize it or replay missed intervals after the machine wakes up.
use crate::{
    suites,
    workbench::{Event, Modal, Work},
};
use apikit_core::{Project, Report, Suite, Vars, id, network, runner};
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub struct Schedule {
    pub suite_id: String,
    pub minutes: u64,
    plan: Plan,
    due: Instant,
    refresh: Instant,
}

pub struct Plan {
    pub minutes: Option<u64>,
    suite: Suite,
    snapshot: Arc<Project>,
    network: network::Config,
}

impl Schedule {
    pub fn remaining(&self) -> u64 {
        self.due
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .ceil() as u64
    }
    pub fn wake_at(&self) -> Instant {
        self.due.min(self.refresh)
    }
    fn new(plan: Plan, minutes: u64, now: Instant) -> Self {
        Self {
            suite_id: plan.suite.id.clone(),
            minutes,
            plan,
            due: now + Duration::from_secs(minutes * 60),
            refresh: now,
        }
    }
}

// Never include cookies, old responses, editor drafts, or history. The
// snapshots also make a running batch independent of in-flight UI edits.
pub fn snapshot(p: &Project) -> Project {
    Project {
        id: p.id.clone(),
        requests: p.requests.clone(),
        scenarios: p.scenarios.clone(),
        active_env: p.active_env.clone(),
        environments: p.environments.clone(),
        datasets: p.datasets.clone(),
        ..Default::default()
    }
}

impl Plan {
    fn matches(&self, w: &Work) -> bool {
        let p = w.p();
        let saved = &self.snapshot;
        p.id == saved.id
            && p.active_env == saved.active_env
            && p.environments == saved.environments
            && p.requests == saved.requests
            && p.scenarios == saved.scenarios
            && p.datasets == saved.datasets
            && p.suites.iter().any(|s| s == &self.suite)
            && w.network.saved() == &self.network
    }
    fn preflight(&self) -> Result<(String, String), String> {
        let mut count = 0usize;
        let mut logical = 0usize;
        let mut wait = 0u64;
        let mut hosts = BTreeSet::new();
        let mut methods = BTreeSet::new();
        let p = &self.snapshot;
        let s = &self.suite;
        if s.scene_ids.is_empty() {
            return Err("请先把场景添加到套件".into());
        }
        let requests: std::collections::HashMap<_, _> =
            p.requests.iter().map(|r| (&r.id, r)).collect();
        for key in &s.scene_ids {
            let scene = p
                .scenarios
                .iter()
                .find(|x| &x.id == key)
                .ok_or("场景不存在")?;
            let n = runner::planned_steps(p, scene).map_err(|e| format!("{} · {e}", scene.name))?;
            if n == 0 {
                return Err(format!("请为「{}」启用至少一个步骤", scene.name));
            }
            logical += runner::scenario_data(p, scene)?.len().max(1) * scene.steps.len();
            count += n;
            if count > 10_000 || logical > 10_000 {
                return Err("每次套件运行最多 10,000 个步骤和请求".into());
            }
            wait = wait.saturating_add(runner::planned_wait_ms(p, scene)?);
            hosts.extend(runner::destinations(p, scene)?);
            for (i, req) in scene.steps.iter().enumerate() {
                if !scene.options.get(i).is_some_and(|v| v.disabled) {
                    methods.insert(
                        requests
                            .get(req)
                            .ok_or("套件中有已删除的接口")?
                            .method
                            .as_str(),
                    );
                }
            }
        }
        let label = format!(
            "{}   ·   {} 个场景   ·   每轮最多 {count} 次请求",
            s.name,
            s.scene_ids.len()
        );
        let policy = if s.stop_on_fail {
            "场景未通过时停止"
        } else {
            "场景未通过时继续"
        };
        let message = if let Some(minutes) = self.minutes {
            if hosts.contains(runner::UNRESOLVED_ORIGIN) {
                return Err("定时执行需先确定所有目标，请检查环境和数据行".into());
            }
            format!(
                "每 {minutes} 分钟执行一轮，首次在 {minutes} 分钟后运行。仅在本项目打开时生效，正在运行或休眠时错过的轮次不补跑。"
            )
        } else {
            "本次运行一次。".to_owned()
        };
        let targets = hosts.into_iter().collect::<Vec<_>>().join("，");
        let methods = methods.into_iter().collect::<Vec<_>>().join(" · ");
        Ok((
            label,
            format!("{targets}\n{methods}\n\n{message}\n{policy}，每轮预设等待最多 {wait} ms。"),
        ))
    }
}

async fn execute(
    p: &Project,
    suite: &Suite,
    cancel: CancellationToken,
    scheduled: bool,
) -> Vec<Report> {
    let run_id = id();
    let mut results = Vec::with_capacity(suite.scene_ids.len());
    for key in &suite.scene_ids {
        if cancel.is_cancelled() {
            break;
        }
        let Some(scene) = p.scenarios.iter().find(|s| &s.id == key) else {
            break;
        };
        let mut report = if scheduled {
            runner::run_scheduled(p, scene, cancel.clone()).await
        } else {
            runner::run(p, scene, &Vars::new(), cancel.clone()).await
        };
        report.suite_id = suite.id.clone();
        report.run_id = run_id.clone();
        let stop = !report.passed && suite.stop_on_fail;
        results.push(report);
        if stop {
            break;
        }
    }
    results
}

impl Work {
    pub fn review_suite(&mut self, index: usize, minutes: Option<u64>) -> Result<(), String> {
        if self.running.is_some() {
            return Err("请先停止当前运行".into());
        }
        if let Some(n) = minutes {
            if !(1..=1440).contains(&n) {
                return Err("请填写 1 至 1440 分钟的间隔".into());
            }
            if self.schedule.is_some() {
                return Err("请先关闭现有定时任务".into());
            }
        }
        if self.scene_dirty {
            self.save_project()?
        }
        suites::validate_save(self.p())?;
        let suite = self
            .p()
            .suites
            .get(index)
            .ok_or("请先选择测试套件")?
            .clone();
        let plan = Plan {
            suite,
            minutes,
            snapshot: Arc::new(snapshot(self.p())),
            network: self.network.saved().clone(),
        };
        let (label, mut details) = plan.preflight()?;
        let linked: HashSet<&String> = self
            .p()
            .scenarios
            .iter()
            .filter(|s| plan.suite.scene_ids.contains(&s.id))
            .flat_map(|s| s.steps.iter())
            .collect();
        if self
            .tabs
            .iter()
            .any(|tab| tab.dirty && linked.contains(&tab.request.id))
        {
            details.insert_str(0, "存在未保存的接口修改，本次只执行已保存版本。\n");
        }
        self.show(Modal::Run, label, details);
        self.pending_suite = Some(plan);
        Ok(())
    }

    pub fn confirm_suite(&mut self) -> Result<(), String> {
        let plan = self.pending_suite.as_ref().ok_or("请先核对执行目标")?;
        if !plan.matches(self) || self.running.is_some() {
            return Err("执行内容已变化，请重新确认".into());
        }
        if let Some(minutes) = plan.minutes {
            if self.schedule.is_some() {
                return Err("请先关闭现有定时任务".into());
            }
            self.schedule = Some(Schedule::new(
                self.pending_suite.take().unwrap(),
                minutes,
                Instant::now(),
            ));
            self.notice(format!("已安排本机定时任务，{minutes} 分钟后首次运行"));
        } else {
            self.launch_suite(plan.snapshot.clone(), plan.suite.clone(), false)?;
        }
        Ok(())
    }

    fn launch_suite(
        &mut self,
        project: Arc<Project>,
        suite: Suite,
        scheduled: bool,
    ) -> Result<(), String> {
        if self.running.is_some() {
            return Err("已有任务在运行".into());
        }
        let proxy = self.proxy.clone().ok_or("当前未连接桌面窗口")?;
        let token = CancellationToken::new();
        self.running = Some(token.clone());
        self.rt.spawn(async move {
            let reports = execute(&project, &suite, token.clone(), scheduled).await;
            let _ = proxy.send_event(Event::SuiteDone(
                project.id.clone(),
                reports,
                token.is_cancelled(),
            ));
        });
        Ok(())
    }

    pub fn finish_suite(
        &mut self,
        pid: String,
        reports: Vec<Report>,
        cancelled: bool,
    ) -> Result<(), String> {
        if pid != self.p().id {
            return Ok(());
        }
        self.running = None;
        let count = reports.len();
        let passed = reports.iter().filter(|r| r.passed).count();
        let history = &mut self.projects[self.project].reports;
        history.splice(..0, reports);
        history.truncate(100);
        if self.auto.page == 2 {
            self.auto.report = (self.auto.report + count).min(history.len().saturating_sub(1));
        }
        let end = if cancelled { "已停止" } else { "已结束" };
        self.notice(format!(
            "套件{end} · 已运行 {count} 个场景，{passed} 个通过"
        ));
        if let Err(e) = self.save_project() {
            self.schedule = None;
            return Err(e);
        }
        Ok(())
    }

    pub fn check_schedule(&mut self) {
        if self
            .schedule
            .as_ref()
            .is_some_and(|s| !s.plan.matches(self))
        {
            self.schedule = None;
            self.notice("执行配置有变化，已关闭本机定时任务");
        }
    }

    pub fn scheduler_tick(&mut self, now: Instant) -> bool {
        let Some(timer) = self.schedule.as_mut() else {
            return false;
        };
        if now < timer.wake_at() {
            return false;
        }
        timer.refresh = now + Duration::from_secs(1);
        if now < timer.due {
            return self.nav == 1 && self.suites.open;
        }
        let missed = now.duration_since(timer.due) > Duration::from_secs(5);
        timer.due = now + Duration::from_secs(timer.minutes * 60);
        self.check_schedule();
        let Some(timer) = &self.schedule else {
            return true;
        };
        if missed || self.running.is_some() || self.modal.is_some() || self.scene_dirty {
            self.notice("本轮定时任务已跳过");
        } else if let Err(e) =
            self.launch_suite(timer.plan.snapshot.clone(), timer.plan.suite.clone(), true)
        {
            self.schedule = None;
            self.notice(e);
        } else {
            self.notice("正在执行本机定时任务");
        }
        true
    }
}

#[cfg(test)]
mod tests;
