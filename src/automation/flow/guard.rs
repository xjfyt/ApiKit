//! A flow binds step occurrences, even when several share a request ID.
//! Compare the source and insertion gap against each original interval.
use apikit_core::Scenario;

pub(super) fn can_move(scene: &Scenario, from: usize, to: usize) -> Result<(), String> {
    check(scene, from, Some(to))
}

pub(super) fn can_remove(scene: &Scenario, index: usize) -> Result<(), String> {
    check(scene, index, None)
}

fn check(scene: &Scenario, from: usize, to: Option<usize>) -> Result<(), String> {
    let n = scene.steps.len();
    if from >= n || to.is_some_and(|i| i >= n) {
        return Err("步骤已发生变化，请重新选择".into());
    }
    if to == Some(from) {
        return Ok(());
    }

    let breaks = |start: usize, len: usize| {
        let end = start.saturating_add(len);
        if (start..end).contains(&from) {
            // Inside a loop only the body can be reordered. A one-step
            // loop moves with its sole request. Deletion requires unlinking.
            return to.is_none_or(|i| len > 1 && (from == start || i <= start || i >= end));
        }
        // The target index is measured AFTER removing the dragged step.
        // Translate it back to a gap in the original scene. Dropping on
        // either boundary is safe, crossing the whole block is safe too.
        to.is_some_and(|i| {
            let gap = i + usize::from(from < i);
            start < gap && gap < end
        })
    };

    for (i, opt) in scene.options.iter().take(n).enumerate() {
        if opt.op == "else" && i > 0 && breaks(i - 1, 2) {
            return Err(format!("请先解除第 {} 步的 ELSE 分支，再调整步骤", i + 1));
        }
        if opt.loop_steps > 0 && breaks(i, opt.loop_steps) {
            return Err(format!("请先关闭第 {} 步的循环，再调整范围内的步骤", i + 1));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::StepOptions;

    #[test]
    fn preserve_the_same_loop_head_members_and_branch_pair_for_every_drop() {
        // Identical IDs and a sparse options tail are both valid.
        let mut scene = Scenario {
            steps: vec!["same".into(); 9],
            options: vec![StepOptions::default(); 5],
            ..Default::default()
        };
        scene.options[2].loop_steps = 5;
        scene.options[2].loop_count = 3;
        scene.options[3].op = "exists".into();
        scene.options[3].variable = "sku".into();
        scene.options[4].op = "else".into();
        scene.options[4].disabled = true;
        for from in 0..9 {
            assert_eq!(can_remove(&scene, from).is_err(), (2..7).contains(&from));
            for to in 0..9 {
                let mut order: Vec<_> = (0..9).collect();
                let step = order.remove(from);
                order.insert(to, step);
                let same_pair = order.windows(2).any(|pair| pair == [3, 4]);
                let same_loop = order
                    .windows(5)
                    .any(|block| block[0] == 2 && block.iter().all(|i| (2..7).contains(i)));
                assert_eq!(
                    can_move(&scene, from, to).is_ok(),
                    same_loop && same_pair,
                    "from {from} to {to}"
                );
            }
        }
    }

    #[test]
    fn single_step_loop_can_cross_a_pair_but_never_split_it() {
        let mut scene = Scenario {
            steps: vec!["same".into(); 4],
            options: vec![StepOptions::default(); 3],
            ..Default::default()
        };
        scene.options[0].loop_steps = 1;
        scene.options[0].loop_count = 2;
        scene.options[1].op = "eq".into();
        scene.options[1].variable = "sku".into();
        scene.options[2].op = "else".into();
        assert!(can_move(&scene, 0, 2).is_ok());
        assert!(can_move(&scene, 0, 1).unwrap_err().contains("ELSE"));
        assert!(can_remove(&scene, 0).unwrap_err().contains("循环"));
        assert!(can_remove(&scene, 1).is_err());
        assert!(can_remove(&scene, 2).is_err());
        assert!(can_remove(&scene, 3).is_ok());
        assert!(can_remove(&scene, 4).is_err());
        assert!(can_move(&scene, 0, usize::MAX).is_err());
    }
}
