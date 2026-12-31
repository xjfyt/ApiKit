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
