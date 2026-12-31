use super::*;
use apikit_core::Request;

fn fixture() -> (Automation, Project) {
    let items = vec![Request::new(), Request::new()];
    let scene = Scenario {
        id: "1".into(),
        name: "购物车".into(),
        steps: vec![items[0].id.clone()],
        ..Default::default()
    };
    let project = Project {
        scenarios: vec![scene],
        requests: items,
        ..Default::default()
    };
    (Automation::default(), project)
}

#[test]
fn step_links_follow_ids_and_invalid_indices_are_rejected() {
    let (mut auto, mut project) = fixture();
    apply(Action::Append(1), &mut auto, &mut project).unwrap();
    apply(Action::Up(1), &mut auto, &mut project).unwrap();
    assert_eq!(project.scenarios[0].steps[0], project.requests[1].id);
    apply(Action::Down(0), &mut auto, &mut project).unwrap();
    apply(Action::Remove(0), &mut auto, &mut project).unwrap();
    assert_eq!(project.scenarios[0].steps[0], project.requests[1].id);
    assert!(apply(Action::Up(0), &mut auto, &mut project).is_err());
    assert!(apply(Action::Append(usize::MAX), &mut auto, &mut project).is_err());
    assert!(validate(&auto, &project).is_ok());
    project.requests.pop();
    assert!(validate(&auto, &project).is_err());
}

#[test]
fn invalid_data_does_not_replace_or_run_prior_rows() {
    let (mut auto, mut project) = fixture();
    change(
        &Field::Data,
        "sku,qty\nA17,4".into(),
        &mut auto,
        &mut project,
    );
    assert_eq!(project.scenarios[0].data[0]["sku"], "A17");
    change(&Field::Data, "[".into(), &mut auto, &mut project);
    assert!(validate(&auto, &project).is_err());
    assert!(validate_save(&auto, &project).is_err());
    assert_eq!(project.scenarios[0].data[0]["qty"], "4");
    apply(Action::RevertData, &mut auto, &mut project).unwrap();
    assert!(validate(&auto, &project).is_ok());
    change(&Field::Data, String::new(), &mut auto, &mut project);
    assert!(project.scenarios[0].data.is_empty());
}
#[test]
fn duplicate_and_delete_are_independent_and_require_confirmation() {
    let (mut auto, mut p) = fixture();
    apply(Action::Duplicate, &mut auto, &mut p).unwrap();
    assert_eq!(p.scenarios.len(), 2);
    assert_ne!(p.scenarios[0].id, p.scenarios[1].id);
    assert_eq!(p.scenarios[0].steps, p.scenarios[1].steps);
    assert!(apply(Action::ConfirmDelete, &mut auto, &mut p).is_err());
    apply(Action::AskDelete, &mut auto, &mut p).unwrap();
    apply(Action::CancelDelete, &mut auto, &mut p).unwrap();
    assert!(apply(Action::ConfirmDelete, &mut auto, &mut p).is_err());
    apply(Action::AskDelete, &mut auto, &mut p).unwrap();
    apply(Action::ConfirmDelete, &mut auto, &mut p).unwrap();
    assert_eq!(p.scenarios.len(), 1);
    assert_eq!(p.requests.len(), 2);
}
#[test]
fn scene_without_runs_never_displays_an_unrelated_report() {
    let (mut auto, mut p) = fixture();
    p.reports.push(apikit_core::Report {
        name: "其他场景".into(),
        ..Default::default()
    });
    apply(Action::Page(2), &mut auto, &mut p).unwrap();
    assert!(p.reports.get(auto.report).is_none());
}

#[test]
fn report_shortcut_cannot_run_an_unrelated_or_ambiguous_scene() {
    let (mut auto, mut p) = fixture();
    auto.page = 2;
    let mut report = apikit_core::Report {
        name: "旧名称".into(),
        ..Default::default()
    };
    p.reports.push(report.clone());
    assert!(validate(&auto, &p).is_err());
    report.name = p.scenarios[0].name.clone();
    p.reports[0] = report;
    assert!(validate(&auto, &p).is_ok());
    p.scenarios.push(p.scenarios[0].clone());
    assert!(validate(&auto, &p).is_err());
}

#[test]
fn sharing_keeps_inline_rows_and_blocks_deletion_until_every_scene_detaches() {
    let (mut a, mut p) = fixture();
    change(&Field::Data, "sku\noriginal".into(), &mut a, &mut p);
    apply(Action::Promote, &mut a, &mut p).unwrap();
    let id = p.datasets[0].id.clone();
    assert_eq!(p.scenarios[0].dataset_id, id);
    assert_eq!(a.page, 3);
    assert!(validate(&a, &p).is_err());
    change(&Field::DatasetName, "用例数据".into(), &mut a, &mut p);
    change(
        &Field::DatasetRows,
        "sku\nshared\nother".into(),
        &mut a,
        &mut p,
    );
    apply(Action::Single(1), &mut a, &mut p).unwrap();
    assert_eq!(p.scenarios[1].steps, [p.requests[1].id.clone()]);
    assert_eq!(p.scenarios[1].folder, "单接口用例");
    apply(Action::Dataset(0), &mut a, &mut p).unwrap();
    apply(Action::UseInScene(1), &mut a, &mut p).unwrap();
    assert_eq!(a.scene, 1);
    assert!(validate(&a, &p).is_ok());
    for scene in &p.scenarios {
        assert_eq!(
            runner::scenario_data(&p, scene).unwrap()[0]["sku"],
            "shared"
        );
    }
    apply(Action::Bind(None), &mut a, &mut p).unwrap();
    apply(Action::Dataset(0), &mut a, &mut p).unwrap();
    apply(Action::AskDelete, &mut a, &mut p).unwrap();
    assert!(apply(Action::ConfirmDelete, &mut a, &mut p).is_err());
    assert_eq!(p.datasets.len(), 1);
    a.open_scene(0);
    apply(Action::Bind(None), &mut a, &mut p).unwrap();
    assert_eq!(
        runner::scenario_data(&p, &p.scenarios[0]).unwrap()[0]["sku"],
        "original"
    );
    apply(Action::Dataset(0), &mut a, &mut p).unwrap();
    apply(Action::AskDelete, &mut a, &mut p).unwrap();
    apply(Action::ConfirmDelete, &mut a, &mut p).unwrap();
    assert!(p.datasets.is_empty());
}

#[test]
fn invalid_shared_drafts_block_binding_and_replay_without_destroying_good_rows() {
    let (mut a, mut p) = fixture();
    apply(Action::NewDataset, &mut a, &mut p).unwrap();
    assert!(apply(Action::UseInScene(0), &mut a, &mut p).is_err());
    change(
        &Field::DatasetRows,
        r#"[{"price":42}]"#.into(),
        &mut a,
        &mut p,
    );
    apply(Action::UseInScene(0), &mut a, &mut p).unwrap();
    apply(Action::Dataset(0), &mut a, &mut p).unwrap();
    change(&Field::DatasetRows, "[".into(), &mut a, &mut p);
    assert!(apply(Action::ToggleTable, &mut a, &mut p).is_err());
    assert!(apply(Action::FormatJson, &mut a, &mut p).is_err());
    a.open_scene(0);
    assert!(validate_save(&a, &p).is_err());
    assert!(validate(&a, &p).is_err());
    assert_eq!(p.datasets[0].rows[0]["price"], "42");
    apply(Action::Dataset(0), &mut a, &mut p).unwrap();
    apply(Action::RevertData, &mut a, &mut p).unwrap();
    apply(Action::Duplicate, &mut a, &mut p).unwrap();
    assert_ne!(p.datasets[0].id, p.datasets[1].id);
    assert_eq!(p.datasets[0].rows, p.datasets[1].rows);
    a.open_scene(0);
    assert!(validate(&a, &p).is_ok());
}

#[test]
fn stable_report_id_survives_rename_and_rejects_reused_names() {
    let (mut a, mut p) = fixture();
    p.reports.push(apikit_core::Report {
        scene_id: p.scenarios[0].id.clone(),
        name: p.scenarios[0].name.clone(),
        ..Default::default()
    });
    let mut other = p.scenarios[0].clone();
    other.id = "2".into();
    p.scenarios.push(other);
    change(&Field::Name, "新名称".into(), &mut a, &mut p);
    apply(Action::Page(2), &mut a, &mut p).unwrap();
    assert_eq!(a.report, 0);
    assert!(validate(&a, &p).is_ok());
    a.open_scene(1);
    a.open_report(0);
    apply(Action::Page(1), &mut a, &mut p).unwrap();
    assert_eq!(a.scene, 0);
    a.open_report(0);
    p.scenarios.remove(0);
    assert!(validate(&a, &p).is_err());
}

#[test]
fn landing_editor_and_reference_table_work_at_minimum_width() {
    use crate::{
        tests::{fixture as desktop, snap},
        theme,
    };
    use folio_render::Renderer;
    let (_rt, mut app) = desktop();
    let mut renderer = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::Nav(1));
    app.act(A::Theme(theme::Mode::Light));
    app.act(view(Action::Library));
    snap(&mut renderer, &mut app, "automation-home");
    assert!(app.io.hits.rect_of(&A::NewScene).is_some());
    assert!(app.io.hits.rect_of(&view(Action::NewDataset)).is_some());
    app.act(view(Action::NewDataset));
    app.work
        .change(&F::Auto(Field::DatasetName), "购物车 · 静态数据".into());
    app.work.change(
        &F::Auto(Field::DatasetRows),
        "sku,qty,expectedTotal\nA17,2,3980\nB44,1,1100".into(),
    );
    snap(&mut renderer, &mut app, "automation-data");
    assert!(
        app.io
            .hits
            .rect_of(&A::Focus(F::Auto(Field::DatasetRows)))
            .is_some()
    );
    app.act(view(Action::ToggleTable));
    app.act(A::Theme(theme::Mode::Dark));
    snap(&mut renderer, &mut app, "automation-table-dark");
    assert!(app.io.hits.rect_of(&view(Action::ToggleTable)).is_some());
    assert!(app.io.hits.rect_of(&view(Action::NewRow)).is_some());
    let cell = F::Auto(Field::Cell(0, 1));
    assert!(app.io.hits.rect_of(&A::Focus(cell.clone())).is_some());
    app.work.change(&cell, "3".into());
    assert_eq!(
        app.work.p().datasets[app.work.auto.dataset].rows[0]["qty"],
        "3"
    );
    app.work.change(&cell, "2".into());
    app.act(view(Action::UseInScene(0)));
    assert_eq!(app.work.auto.page, 1);
    snap(&mut renderer, &mut app, "automation-link-dark");
    assert!(app.io.hits.rect_of(&A::Run).is_some());
    assert!(app.io.hits.rect_of(&A::Focus(cell)).is_none());
    app.act(view(Action::Page(0)));
    snap(&mut renderer, &mut app, "automation-case-dark");
    assert!(
        app.io
            .hits
            .rect_of(&A::Focus(F::Auto(Field::Folder)))
            .is_some()
    );
    app.act(view(Action::Choose(false)));
    assert!(app.work.popup.is_some());
}

#[test]
fn cells_keep_source_and_row_counts_in_sync_and_ignore_stale_focus() {
    let (mut auto, mut project) = fixture();
    apply(Action::Page(1), &mut auto, &mut project).unwrap();
    change(&Field::Data, "a,b\n1,2".into(), &mut auto, &mut project);
    apply(Action::ToggleTable, &mut auto, &mut project).unwrap();
    auto.columns = Some(vec!["a".into(), "b".into()]);
    change(
        &Field::Cell(0, 0),
        "ok\"test".into(),
        &mut auto,
        &mut project,
    );
    apply(Action::NewRow, &mut auto, &mut project).unwrap();
    change(&Field::Cell(1, 1), "2".into(), &mut auto, &mut project);
    let rows = &project.scenarios[0].data;
    assert_eq!(rows[0]["a"], "ok\"test");
    assert_eq!(rows[1]["b"], "2");
    assert_eq!(
        auto.table_size,
        Some(serde_json::to_vec(rows).unwrap().len())
    );
    assert_eq!(runner::dataset(&grid::as_text(rows)).unwrap(), *rows);
    apply(Action::Promote, &mut auto, &mut project).unwrap();
    change(&Field::Cell(0, 0), "stale".into(), &mut auto, &mut project);
    assert_eq!(project.datasets[0].rows[0]["a"], "ok\"test");
    assert!(apply(Action::NewRow, &mut auto, &mut project).is_err());
}

#[test]
fn rules_follow_each_occurrence_through_moves_duplication_and_removal() {
    let (mut a, mut p) = fixture();
    let mut apply_step = |action| apply(action, &mut a, &mut p).unwrap();
    apply_step(Action::Append(0));
    apply_step(Action::EditStep(0));
    apply_step(Action::StepCondition(0, "contains"));
    assert!(validate_save(&a, &p).is_err());
    for (field, text) in [
        (StepField::Variable, "sku"),
        (StepField::Expected, "A"),
        (StepField::Repeat, "3"),
        (StepField::Delay, "125"),
    ] {
        change(&Field::Step(0, field), text.into(), &mut a, &mut p);
    }
    apply(Action::Down(0), &mut a, &mut p).unwrap();
    assert_eq!(a.flow.opened, Some(1));
    assert_eq!(p.scenarios[0].options[0], Default::default());
    assert_eq!(p.scenarios[0].options[1].variable, "sku");
    assert_eq!(p.scenarios[0].options[1].expected, "A");
    assert_eq!(runner::planned_steps(&p, &p.scenarios[0]).unwrap(), 4);
    assert_eq!(runner::planned_delay_ms(&p, &p.scenarios[0]).unwrap(), 375);
    apply(Action::ToggleStep(0), &mut a, &mut p).unwrap();
    assert_eq!(runner::planned_steps(&p, &p.scenarios[0]).unwrap(), 3);
    apply(Action::Duplicate, &mut a, &mut p).unwrap();
    assert_eq!(p.scenarios[0].options, p.scenarios[1].options);
    apply(Action::Remove(0), &mut a, &mut p).unwrap();
    assert_eq!(p.scenarios[1].options[0], p.scenarios[0].options[1]);
    apply(Action::ToggleStep(0), &mut a, &mut p).unwrap();
    assert!(validate(&a, &p).is_err());
    assert!(validate_save(&a, &p).is_ok());
    assert!(!p.scenarios[0].options[1].disabled);
}

#[test]
fn malformed_step_drafts_do_not_send_or_disappear_when_reordering() {
    let (mut a, mut p) = fixture();
    apply(Action::Append(1), &mut a, &mut p).unwrap();
    apply(Action::EditStep(1), &mut a, &mut p).unwrap();
    let repeat = Field::Step(1, StepField::Repeat);
    change(&repeat, "2".into(), &mut a, &mut p);
    let wait = Field::Step(1, StepField::Delay);
    for invalid in ["", "0", "-1", "101", "abc", "5.2"] {
        change(&repeat, invalid.into(), &mut a, &mut p);
        assert_eq!(p.scenarios[0].options[1].repeat, 2);
        assert!(validate(&a, &p).is_err());
        assert!(validate_save(&a, &p).is_err());
    }
    change(&wait, "60001".into(), &mut a, &mut p);
    change(&repeat, "100".into(), &mut a, &mut p);
    assert!(validate_save(&a, &p).is_err());
    apply(Action::Up(1), &mut a, &mut p).unwrap();
    change(&wait, "1".into(), &mut a, &mut p); // old focus
    assert!(a.flow.invalid(&p.scenarios[0], 0).is_some());
    assert!(a.flow.invalid(&p.scenarios[0], 1).is_none());
    apply(Action::Page(1), &mut a, &mut p).unwrap();
    assert!(validate(&a, &p).is_err());
    a.open_scene(0);
    apply(Action::EditStep(0), &mut a, &mut p).unwrap();
    change(
        &Field::Step(0, StepField::Delay),
        "60000".into(),
        &mut a,
        &mut p,
    );
    assert!(validate(&a, &p).is_ok());
    apply(Action::StepCondition(0, "missing"), &mut a, &mut p).unwrap();
    change(
        &Field::Step(0, StepField::Variable),
        "{{sku}}".into(),
        &mut a,
        &mut p,
    );
    assert!(validate_save(&a, &p).is_err());
    apply(Action::ResetStep(0), &mut a, &mut p).unwrap();
    assert_eq!(p.scenarios[0].options[0], Default::default());
    assert!(validate(&a, &p).is_ok());
}

#[test]
fn suite_references_prevent_deleting_a_saved_scene() {
    let (mut a, mut p) = fixture();
    p.suites.push(apikit_core::Suite {
        scene_ids: vec![p.scenarios[0].id.clone()],
        ..Default::default()
    });
    apply(Action::AskDelete, &mut a, &mut p).unwrap();
    assert!(apply(Action::ConfirmDelete, &mut a, &mut p).is_err());
    assert_eq!(p.scenarios.len(), 1);
}

#[test]
fn inline_rule_controls_fit_and_remain_reachable_after_scrolling() {
    use crate::tests::{fixture as desktop, snap};
    use folio_render::Renderer;
    let (_rt, mut app) = desktop();
    app.work.motion = false;
    app.act(A::Nav(1));
    app.act(A::Scene(0));
    app.act(view(Action::EditStep(1)));
    app.act(view(Action::StepCondition(1, "eq")));
    for (field, text) in [
        (StepField::Variable, "sku"),
        (StepField::Expected, "A17"),
        (StepField::Repeat, "2"),
        (StepField::Delay, "250"),
    ] {
        app.work
            .change(&F::Auto(Field::Step(1, field)), text.into());
    }
    let mut renderer = Renderer::offscreen(1350., 850., 1., WHITE, None, None).unwrap();
    app.act(A::Theme(crate::theme::Mode::Light));
    snap(&mut renderer, &mut app, "automation-flow");
    assert!(app.io.hits.rect_of(&A::OpenSuites).is_some());
    let mut narrow = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::Theme(crate::theme::Mode::Dark));
    snap(&mut narrow, &mut app, "automation-flow-dark");
    let input = |k| A::Focus(F::Auto(Field::Step(1, k)));
    let pos = |a: A| app.io.hits.rect_of(&a).unwrap();
    let repeat = pos(input(StepField::Repeat));
    let wait = pos(input(StepField::Delay));
    let key = pos(input(StepField::Variable));
    let value = pos(input(StepField::Expected));
    assert!(key.right() < value.x && key.h >= 30. && value.bottom() < repeat.y);
    assert!(repeat.right() < wait.x && wait.right() < pos(view(Action::ResetStep(1))).x);
    assert!(pos(view(Action::EditStep(1))).right() < pos(view(Action::Up(1))).x);
    let picker = view(Action::ChooseVariable(1));
    let anchor = pos(picker.clone());
    assert!(key.right() < anchor.x && anchor.right() < value.x);
    app.dispatch(picker, anchor);
    snap(&mut narrow, &mut app, "automation-condition-keys");
    assert!(
        app.io
            .hits
            .rect_of(&view(Action::PickVariable(1, "itemId".into())))
            .is_some()
    );
    app.act(A::Dismiss);
    for _ in 0..8 {
        app.act(view(Action::Append(0)));
    }
    app.act(view(Action::EditStep(10)));
    snap(&mut narrow, &mut app, "automation-flow-scroll");
    assert!(app.io.hits.rect_of(&view(Action::ResetStep(10))).is_some());
    assert!(app.io.hits.rect_of(&input(StepField::Repeat)).is_none());
}

#[test]
fn variable_picker_only_lists_names_available_before_the_current_step() {
    use apikit_core::{Environment, Row, Rule};
    let (mut a, mut p) = fixture();
    apply(Action::Append(1), &mut a, &mut p).unwrap();
    apply(Action::EditStep(1), &mut a, &mut p).unwrap();
    apply(Action::StepCondition(1, "exists"), &mut a, &mut p).unwrap();
    p.requests[0].rules.push(Rule {
        op: "capture".into(),
        expected: "itemId".into(),
        ..Default::default()
    });
    p.requests[1].rules.push(Rule {
        op: "capture".into(),
        capture: "notYet".into(),
        ..Default::default()
    });
    p.scenarios[0]
        .data
        .push(Vars::from([("sku".into(), "PRIVATE ROW".into())]));
    p.environments.push(Environment {
        id: p.active_env.clone(),
        vars: vec![
            Row::new("sku", "PRIVATE FALLBACK"),
            Row::new("base", "PRIVATE ORIGIN"),
            Row {
                key: "inactive".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let A::Select(items) = variable_menu(&p, &a, 1).unwrap() else {
        panic!("missing picker");
    };
    assert_eq!(items.len(), 3);
    let text = format!("{items:?}");
    assert!(!text.contains("PRIVATE") && !text.contains("notYet") && !text.contains("inactive"));
    let A::Auto(choice) = items[0].1.clone() else {
        panic!("missing action");
    };
    apply(choice, &mut a, &mut p).unwrap();
    assert_eq!(p.scenarios[0].options[1].variable, "itemId");
    apply(Action::ToggleStep(0), &mut a, &mut p).unwrap();
    assert!(!format!("{:?}", variable_menu(&p, &a, 1).unwrap()).contains("itemId"));
    apply(Action::Group(1, GroupAction::Start), &mut a, &mut p).unwrap();
    let text = format!("{:?}", clause_menu(&p, &a, 1, 0, 0).unwrap());
    assert!(text.contains("sku") && text.contains("base"));
    assert!(!text.contains("PRIVATE") && !text.contains("itemId") && !text.contains("notYet"));
}

#[test]
fn grouped_rules_keep_original_comparison_and_follow_the_step_occurrence() {
    use GroupAction::*;
    let (mut a, mut p) = fixture();
    let edit = |action| Action::Group(0, action);
    for action in [
        Action::Append(1),
        Action::Append(0),
        Action::EditStep(0),
        Action::StepCondition(0, "contains"),
    ] {
        apply(action, &mut a, &mut p).unwrap();
    }
    for (field, text) in [
        (StepField::Variable, "sku"),
        (StepField::Expected, "A17"),
        (StepField::Delay, "125"),
    ] {
        change(&Field::Step(0, field), text.into(), &mut a, &mut p);
    }
    let original = p.scenarios[0].options[0].clone();
    apply(edit(Start), &mut a, &mut p).unwrap();
    let rule = &p.scenarios[0].options[0];
    assert!(rule.variable.is_empty() && rule.expected.is_empty());
    assert_eq!(rule.groups[0][0].expected, "A17");
    apply(edit(AddClause(0)), &mut a, &mut p).unwrap();
    assert!(validate_save(&a, &p).is_err());
    assert!(apply(edit(Flatten), &mut a, &mut p).is_err());
    assert!(apply(Action::StepCondition(0, ""), &mut a, &mut p).is_err());
    for action in [
        Operator(0, 1, "exists"),
        Pick(0, 1, "itemId".into()),
        AddGroup,
        Pick(1, 0, "qty".into()),
    ] {
        apply(edit(action), &mut a, &mut p).unwrap();
    }
    change(
        &Field::Step(0, StepField::ClauseExpected(0, 1)),
        "ignored".into(),
        &mut a,
        &mut p,
    );
    change(
        &Field::Step(0, StepField::ClauseExpected(1, 0)),
        "3".into(),
        &mut a,
        &mut p,
    );
    assert!(validate_save(&a, &p).is_ok());
    change(
        &Field::Step(0, StepField::Repeat),
        "12x".into(),
        &mut a,
        &mut p,
    );
    apply(Action::MoveStep(0, 2), &mut a, &mut p).unwrap();
    assert_eq!(a.flow.opened, Some(2));
    let moved = &p.scenarios[0].options[2];
    assert!(moved.groups[0][1].expected.is_empty());
    assert_eq!(moved.groups[1][0].expected, "3");
    assert_eq!(
        a.flow
            .invalid(&p.scenarios[0], 2)
            .unwrap()
            .repeat
            .as_deref(),
        Some("12x")
    );
    assert!(validate_save(&a, &p).is_err());
    apply(Action::MoveStep(2, 0), &mut a, &mut p).unwrap();
    change(
        &Field::Step(0, StepField::Repeat),
        "1".into(),
        &mut a,
        &mut p,
    );
    for action in [Remove(0, 1), Remove(1, 0), Flatten] {
        apply(edit(action), &mut a, &mut p).unwrap();
    }
    assert_eq!(p.scenarios[0].options[0].variable, original.variable);
    assert_eq!(p.scenarios[0].options[0].expected, original.expected);
    assert_eq!(p.scenarios[0].options[0].op, original.op);
    assert_eq!(p.scenarios[0].options[0].delay_ms, 125);
    assert!(p.scenarios[0].options[0].groups.is_empty());
    assert!(validate_save(&a, &p).is_ok());
}

#[test]
fn group_editor_guards_bounds_and_stale_edits() {
    use GroupAction::*;
    let (mut a, mut p) = fixture();
    apply(Action::EditStep(0), &mut a, &mut p).unwrap();
    let mut edit = |action| apply(Action::Group(0, action), &mut a, &mut p);
    assert!(edit(AddGroup).is_err());
    edit(Start).unwrap();
    edit(Remove(0, 0)).unwrap();
    assert!(edit(Remove(0, 0)).is_err());
    edit(Start).unwrap();
    for _ in 1..8 {
        edit(AddGroup).unwrap();
        edit(AddClause(0)).unwrap();
    }
    for bad in [
        AddGroup,
        AddClause(0),
        AddClause(8),
        Remove(0, 8),
        Operator(0, 0, ""),
        Operator(0, 0, "groups"),
        Flatten,
        Start,
    ] {
        assert!(edit(bad).is_err());
    }
    assert_eq!(p.scenarios[0].options[0].groups.len(), 8);
    assert_eq!(p.scenarios[0].options[0].groups[0].len(), 8);
    assert!(clause_menu(&p, &a, 0, 0, 8).is_err());
    apply(Action::ResetStep(0), &mut a, &mut p).unwrap();
    assert_eq!(p.scenarios[0].options[0], Default::default());
}

#[test]
fn grouped_rule_inputs_and_variable_picker_remain_reachable_at_minimum_size() {
    use crate::tests::{fixture as desktop, snap};
    use GroupAction::*;
    use folio_render::Renderer;
    let (_rt, mut app) = desktop();
    app.work.motion = false;
    app.act(A::Nav(1));
    app.act(A::Scene(0));
    app.act(view(Action::EditStep(1)));
    let edit = |action| view(Action::Group(1, action));
    for action in [
        Start,
        AddClause(0),
        Operator(0, 1, "exists"),
        Pick(0, 1, "itemId".into()),
        AddGroup,
        Pick(1, 0, "qty".into()),
    ] {
        app.act(edit(action));
    }
    let field = |kind| F::Auto(Field::Step(1, kind));
    for (kind, text) in [
        (StepField::ClauseVariable(0, 0), "sku"),
        (StepField::ClauseExpected(0, 0), "A17"),
        (StepField::ClauseExpected(1, 0), "3"),
    ] {
        app.work.change(&field(kind), text.into());
    }
    let mut renderer = Renderer::offscreen(1350., 850., 1., WHITE, None, None).unwrap();
    app.act(A::Theme(crate::theme::Mode::Light));
    snap(&mut renderer, &mut app, "automation-groups");
    let picker = view(Action::ChooseClause(1, 1, 0));
    let anchor = app.io.hits.rect_of(&picker).unwrap();
    let pos = |kind| app.io.hits.rect_of(&A::Focus(field(kind))).unwrap();
    let key = pos(StepField::ClauseVariable(1, 0));
    let value = pos(StepField::ClauseExpected(1, 0));
    assert!(key.right() < anchor.x && anchor.right() < value.x);
    assert!(pos(StepField::ClauseVariable(0, 1)).bottom() < key.y);
    assert_eq!(pos(StepField::ClauseVariable(0, 1)).w, key.w);
    app.dispatch(picker, anchor);
    snap(&mut renderer, &mut app, "automation-group-keys");
    assert!(
        app.io
            .hits
            .rect_of(&edit(Pick(1, 0, "itemId".into())))
            .is_some()
    );
    app.act(A::Dismiss);
    let mut narrow = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::Theme(crate::theme::Mode::Dark));
    app.act(edit(AddClause(1)));
    snap(&mut narrow, &mut app, "automation-groups-dark");
    let last = A::Focus(field(StepField::ClauseVariable(1, 1)));
    assert!(app.io.hits.rect_of(&last).unwrap().h >= 30.);
    for _ in 2..8 {
        app.act(edit(AddGroup));
    }
    snap(&mut narrow, &mut app, "automation-groups-reveal");
    let end = A::Focus(field(StepField::ClauseVariable(7, 0)));
    assert!(app.io.hits.rect_of(&end).unwrap().h >= 30.);
    app.work.auto.offset = f32::MAX;
    snap(&mut narrow, &mut app, "automation-groups-bottom");
    assert!(
        app.io
            .hits
            .rect_of(&A::Focus(field(StepField::Delay)))
            .is_some()
    );
    assert!(app.io.hits.rect_of(&last).is_none());
}
