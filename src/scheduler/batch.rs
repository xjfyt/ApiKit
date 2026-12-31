//! Bounded execution is confined to a single confirmed desktop run. Poll the
//! scenario futures together instead of spawning detached background tasks.
use apikit_core::{Project, Report, Suite, Vars, id, now, runner};
use futures_util::{FutureExt, StreamExt, stream::FuturesUnordered};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Scheduled,
    Manual(usize),
}

impl Mode {
    pub(super) fn limit(self) -> usize {
        match self {
            Self::Scheduled => 1,
            Self::Manual(n) => n.clamp(1, crate::suites::MAX_PARALLELISM),
        }
    }
}

pub(super) async fn execute(
    project: &Project,
    suite: &Suite,
    cancel: CancellationToken,
    mode: Mode,
) -> Vec<Report> {
    // Validate the whole list before any network I/O. The snapshot usually
    // already passed preflight when opening the confirmation dialog.
    let Some(scenes) = suite
        .scene_ids
        .iter()
        .map(|key| project.scenarios.iter().find(|s| &s.id == key))
        .collect::<Option<Vec<_>>>()
    else {
        return Vec::new();
    };
    let vars = Vars::new();
    dispatch(suite, &cancel, mode, |i| {
        let scene = scenes[i];
        let vars = &vars;
        let token = cancel.clone();
        async move {
            match mode {
                Mode::Scheduled => runner::run_scheduled(project, scene, token).await,
                Mode::Manual(_) => runner::run(project, scene, vars, token).await,
            }
        }
    })
    .await
}

async fn dispatch<F: Future<Output = Report>>(
    suite: &Suite,
    cancel: &CancellationToken,
    mode: Mode,
    run: impl Fn(usize) -> F,
) -> Vec<Report> {
    let batch = id();
    let start = Instant::now();
    let created = now();
    let count = suite.scene_ids.len();
    let limit = mode.limit().min(count);
    let mut next = 0;
    let mut stopped = false;
    let mut active = FuturesUnordered::new();
    let mut results = Vec::with_capacity(count);
    loop {
        while !stopped && next < count && active.len() < limit && !cancel.is_cancelled() {
            let index = next;
            let future = run(index);
            active.push(async move { (index, future.await) });
            next += 1;
        }
        let Some(mut result) = active.next().await else {
            break;
        };
        // Observe all ready results before filling another slot. A failing
        // peer may be ready at the same time as a successful scene.
        loop {
            stopped |= suite.stop_on_fail && !result.1.passed;
            results.push(result);
            let Some(Some(ready)) = active.next().now_or_never() else {
                break;
            };
            result = ready;
        }
    }

    let elapsed = start.elapsed().as_micros() as u64;
    results.sort_unstable_by_key(|(index, _)| *index);
    results
        .into_iter()
        .map(|(_, mut report)| {
            report.suite_id = suite.id.clone();
            report.run_id = batch.clone();
            // Local persistence uses a stable newest-first sort. Use the batch
            // start for all members so a run that crosses a second stays ordered.
            report.created = created;
            report.suite_duration_us = Some(elapsed);
            report.suite_parallelism = Some(limit);
            report
        })
        .collect()
}

#[cfg(test)]
mod tests;
