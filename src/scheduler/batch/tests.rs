use super::*;
use tokio::sync::{mpsc, oneshot};

fn suite(size: usize) -> Suite {
    Suite {
        id: id(),
        scene_ids: (0..size).map(|i| i.to_string()).collect(),
        stop_on_fail: true,
        ..Default::default()
    }
}

fn report(i: usize, passed: bool) -> Report {
    Report {
        scene_id: i.to_string(),
        passed,
        ..Default::default()
    }
}

#[tokio::test]
async fn a_free_slot_starts_the_next_scene_and_not_the_whole_queue() {
    let suite = suite(4);
    let token = CancellationToken::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let batch = dispatch(&suite, &token, Mode::Manual(2), |i| {
        let (ready, wait) = oneshot::channel();
        tx.send((i, ready)).unwrap();
        async move { report(i, wait.await.unwrap()) }
    });
    tokio::pin!(batch);
    assert!(batch.as_mut().now_or_never().is_none());
    let (i, first) = rx.try_recv().unwrap();
    let (j, second) = rx.try_recv().unwrap();
    assert_eq!((i, j), (0, 1));
    assert!(rx.try_recv().is_err());

    second.send(true).unwrap();
    assert!(batch.as_mut().now_or_never().is_none());
    let (k, third) = rx.try_recv().unwrap();
    assert_eq!(k, 2);
    assert!(rx.try_recv().is_err());

    third.send(false).unwrap();
    assert!(batch.as_mut().now_or_never().is_none());
    assert!(rx.try_recv().is_err());
    first.send(true).unwrap();
    let results = batch.now_or_never().unwrap();
    assert_eq!(results.len(), 3);
    for (i, r) in results.iter().enumerate() {
        assert_eq!(r.scene_id, suite.scene_ids[i]);
        assert_eq!(r.passed, i != 2);
        assert_eq!(r.suite_id, suite.id);
        assert_eq!(r.run_id, results[0].run_id);
        assert_eq!(r.created, results[0].created);
        assert_eq!(r.suite_parallelism, Some(2));
        assert_eq!(r.suite_duration_us, results[0].suite_duration_us);
    }
}

#[tokio::test]
async fn simultaneous_results_respect_stop_policy_before_dispatching_more() {
    let mut suite = suite(6);
    let token = CancellationToken::new();
    let run = |i| async move { report(i, i != 1) };
    let stopped = dispatch(&suite, &token, Mode::Manual(2), run).await;
    assert_eq!(stopped.len(), 2);
    suite.stop_on_fail = false;
    let all = dispatch(&suite, &token, Mode::Manual(9), run).await;
    assert_eq!(all.len(), 6);
    assert!(all.iter().all(|r| r.suite_parallelism == Some(4)));
    assert_eq!(Mode::Scheduled.limit(), 1);
    assert_eq!(Mode::Manual(0).limit(), 1);
}

#[tokio::test]
async fn cancellation_drains_only_active_scenes_even_with_continue_enabled() {
    let mut suite = suite(6);
    suite.stop_on_fail = false;
    let token = &CancellationToken::new();
    let cancelled = dispatch(&suite, token, Mode::Manual(3), |i| async move {
        if i == 2 {
            token.cancel();
        }
        token.cancelled().await;
        report(i, false)
    })
    .await;
    assert_eq!(cancelled.len(), 3);
    assert!(cancelled.iter().all(|r| !r.passed));
    let empty = dispatch(&suite, token, Mode::Manual(3), |i| async move {
        report(i, true)
    })
    .await;
    assert!(empty.is_empty());
}
