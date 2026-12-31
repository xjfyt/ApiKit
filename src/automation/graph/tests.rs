use super::super::{Action, view};
use crate::{
    App,
    tests::{fixture, snap},
    theme::Mode,
    ui::{A, Rect, WHITE},
};
use apikit_core::StepOptions;
use folio_render::Renderer;

fn branch_scene(app: &mut App) {
    app.work.motion = false;
    let project = &mut app.work.projects[0];
    let scene = &mut project.scenarios[0];
    scene.name = "下单前核价".into();
    scene.steps = ["查询商品列表", "查询商品单价", "商品详情", "创建订单"]
        .map(|name| {
            project
                .requests
                .iter()
                .find(|r| r.name == name)
                .unwrap()
                .id
                .clone()
        })
        .into();
    scene.options = vec![
        StepOptions::default(),
        StepOptions {
            variable: "itemId".into(),
            op: "exists".into(),
            loop_steps: 2,
            loop_count: 3,
            ..Default::default()
        },
        StepOptions {
            op: "else".into(),
            ..Default::default()
        },
        StepOptions::default(),
    ];
    app.act(A::Nav(1));
    app.act(A::Scene(0));
    app.act(view(Action::ToggleGraph));
    assert!(app.work.auto.graph);
}

fn node(app: &App, i: usize) -> Option<Rect> {
    app.io.hits.rect_of(&view(Action::GraphStep(i)))
}

fn click_node(app: &mut App, i: usize) {
    let b = node(app, i).unwrap();
    let (x, y) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    app.moved(x, y);
    app.pointer_down(x, y);
    app.pointer_up(x, y);
    assert!(!app.work.auto.graph);
    assert_eq!(app.work.auto.flow.opened, Some(i));
    assert!(!app.work.scene_dirty);
}

#[test]
fn branching_loop_has_two_clickable_lanes_and_opens_the_selected_rule() {
    let (_rt, mut app) = fixture();
    branch_scene(&mut app);
    app.act(A::Theme(Mode::Light));
    let mut g = Renderer::offscreen(1350., 882., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "automation-graph");
    let [first, yes, no, last] = [0, 1, 2, 3].map(|i| node(&app, i).unwrap());
    assert!(first.bottom() < yes.y && yes.bottom() < last.y);
    assert!(yes.right() < no.x && (yes.y - no.y).abs() < 1.);
    // Clicking the IF/ELSE markers, the condition or the loop title
    // should lead to the corresponding saved occurrence as well.
    let center = (yes.right() + no.x) / 2.;
    let hits = |x: f32, y: f32, i| app.io.hits.at(x, y) == Some(&view(Action::GraphStep(i)));
    assert!(hits(center, first.bottom() + 38., 1));
    assert!(hits(center, yes.y - 68., 1));
    assert!(hits((center + yes.x + yes.w / 2.) / 2., yes.y - 29., 1));
    assert!(hits((center + no.x + no.w / 2.) / 2., no.y - 29., 2));
    click_node(&mut app, 2);

    app.moved(0., 0.);
    app.act(view(Action::ToggleGraph));
    app.act(A::Theme(Mode::Dark));
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "automation-graph-dark");
    assert!(app.io.hits.rect_of(&view(Action::ToggleGraph)).is_some());
    let last = node(&app, 3).unwrap();
    assert!(last.h >= 52. && last.bottom() < 600.);
    click_node(&mut app, 0);
}

#[test]
fn long_graph_scrolls_to_last_occurrence_and_reveals_its_editor() {
    let (_rt, mut app) = fixture();
    branch_scene(&mut app);
    let scene = &mut app.work.projects[0].scenarios[0];
    let last = 29;
    scene.steps.resize(last + 1, scene.steps[0].clone());
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "automation-graph-top");
    assert!(node(&app, last).is_none());
    let first = node(&app, 0).unwrap();
    app.moved(first.x + 8., first.y + 8.);
    app.wheel(0., 100_000.);
    snap(&mut g, &mut app, "automation-graph-bottom");
    assert!(node(&app, 0).is_none());
    click_node(&mut app, last);
    snap(&mut g, &mut app, "automation-graph-editor");
    assert!(app.io.hits.rect_of(&view(Action::EditStep(last))).is_some());
    assert!(
        app.io
            .hits
            .rect_of(&view(Action::ResetStep(last)))
            .is_some()
    );
}

#[test]
fn invalid_loop_span_does_not_break_graph_navigation() {
    let (_rt, mut app) = fixture();
    branch_scene(&mut app);
    app.work.projects[0].scenarios[0].options[1].loop_steps = usize::MAX;
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "automation-graph-invalid");
    app.act(view(Action::ToggleGraph));
    assert!(!app.work.auto.graph);
    assert_eq!(app.work.p().scenarios[0].options[1].loop_steps, usize::MAX);
}

#[test]
fn cycles_keep_saved_indices_and_branches_do_not_cross_boundaries() {
    use super::Layout;
    use apikit_core::{Scenario, StepCondition};

    let mut scene = Scenario {
        steps: vec!["same".into(); 6],
        options: vec![StepOptions::default(); 5],
        ..Default::default()
    };
    scene.options[0].loop_steps = 1;
    scene.options[0].loop_count = 100;
    scene.options[1].loop_steps = 3;
    scene.options[1].loop_count = 2;
    scene.options[2].op = "groups".into();
    scene.options[2].groups = vec![vec![StepCondition {
        op: "exists".into(),
        variable: "sku".into(),
        ..Default::default()
    }]];
    scene.options[3].op = "else".into();
    scene.options[4].op = "missing".into();
    scene.options[4].variable = "qty".into();
    let layout = Layout::new(&scene, super::Spacing::for_height(600.));
    assert_eq!(layout.cycles.len(), 2);
    assert!(!layout.cycles[0].wide && layout.cycles[1].wide);
    assert!(layout.cycles[0].bottom < layout.cycles[1].y);
    assert_eq!(
        layout.rows.iter().map(|v| v.i).collect::<Vec<_>>(),
        [0, 1, 2, 4, 5]
    );
    assert!(layout.rows[2].branch && layout.rows[2].fallback);
    assert!(layout.rows[3].branch && !layout.rows[3].fallback);
    assert!(layout.cycles[1].bottom < layout.rows[3].y);

    scene.options[1].loop_steps = 2;
    let incomplete = Layout::new(&scene, super::Spacing::for_height(600.));
    assert_eq!(incomplete.rows.len(), scene.steps.len());
    assert!(!incomplete.rows[2].fallback);
    assert_eq!(incomplete.rows[3].i, 3);
    assert!(incomplete.cycles[1].bottom < incomplete.rows[3].y);
}

#[test]
fn branch_label_omits_literal_values() {
    let mut rule = StepOptions {
        op: "eq".into(),
        variable: "sku".into(),
        expected: "do-not-display".into(),
        ..Default::default()
    };
    assert_eq!(super::nodes::condition(&rule), "sku 等于设定值");
    rule.op = "groups".into();
    rule.groups = vec![vec![apikit_core::StepCondition {
        op: "contains".into(),
        variable: "sku".into(),
        expected: std::mem::take(&mut rule.expected),
    }]];
    assert_eq!(super::nodes::condition(&rule), "sku 包含设定值");
}
