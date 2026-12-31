use super::*;
use crate::tests::{fixture, snap};
use folio_render::Renderer;

fn handle(app: &crate::App, index: usize) -> (f32, f32) {
    let b = app.io.hits.rect_of(&view(Action::DragStep(index))).unwrap();
    (b.x + b.w * 0.5, b.y + b.h * 0.5)
}

#[test]
fn pointer_reorders_across_open_rules_with_draft_and_cancels_outside() {
    let (_rt, mut app) = fixture();
    app.work.motion = false;
    app.act(A::Nav(1));
    app.act(A::Scene(0));
    app.act(A::Theme(crate::theme::Mode::Light));
    app.act(view(Action::EditStep(1)));
    app.act(view(Action::StepCondition(1, "exists")));
    app.work.change(
        &F::Auto(Field::Step(1, StepField::Variable)),
        "itemId".into(),
    );
    let mut g = Renderer::offscreen(1350., 900., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "automation-drag-ready");
    let original = app.work.p().scenarios[0].steps.clone();
    let (x, y) = handle(&app, 1);
    let (_, last) = handle(&app, 2);
    assert!(last > y + ROW);
    app.moved(x, y);
    app.pointer_down(x, y);
    app.moved(x, last);
    snap(&mut g, &mut app, "automation-drag");
    assert_eq!(app.work.p().scenarios[0].steps, original);
    app.pointer_up(x, last);
    let mut expected = original;
    expected.swap(1, 2);
    let scene = &app.work.p().scenarios[0];
    assert_eq!(scene.steps, expected);
    assert_eq!(scene.options[2].variable, "itemId");
    assert_eq!(app.work.auto.flow.opened, Some(2));
    snap(&mut g, &mut app, "automation-drag-reordered");

    app.work
        .change(&F::Auto(Field::Step(2, StepField::Repeat)), "".into());
    let (x, y) = handle(&app, 2);
    let (_, first) = handle(&app, 0);
    app.moved(x, y);
    app.pointer_down(x, y);
    app.moved(x, first);
    app.pointer_up(x - 80., first);
    assert_eq!(app.work.p().scenarios[0].steps, expected);
    assert!(!app.work.auto.cancel_drag());
    app.moved(x, y);
    app.pointer_down(x, y);
    app.moved(x, first);
    app.pointer_up(x, first);
    let scene = &app.work.p().scenarios[0];
    expected.rotate_right(1);
    assert_eq!(scene.steps, expected);
    assert_eq!(app.work.auto.flow.opened, Some(0));
    assert_eq!(
        app.work
            .auto
            .flow
            .invalid(scene, 0)
            .unwrap()
            .repeat
            .as_deref(),
        Some("")
    );
    assert!(app.work.auto.flow.invalid(scene, 2).is_none());
}

#[test]
fn drag_tracks_wheel_and_stationary_edge_then_cancel_discards_move() {
    let (_rt, mut app) = fixture();
    app.work.motion = false;
    app.act(A::Nav(1));
    app.act(A::Scene(0));
    for _ in 0..10 {
        app.act(view(Action::Append(0)));
    }
    app.work.auto.offset = 0.;
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "automation-drag-list");
    let original = app.work.p().scenarios[0].steps.clone();
    let (x, y) = handle(&app, 1);
    app.moved(x, y);
    app.pointer_down(x, y);
    app.moved(x + 1., y - 2.);
    app.pointer_up(x + 1., y - 2.);
    assert_eq!(app.work.p().scenarios[0].steps, original);

    app.pointer_down(x, y);
    let edge = app.work.auto.drag.layout.area.bottom() - 2.;
    app.moved(x, edge);
    app.wheel(0., ROW);
    assert_eq!(app.work.auto.offset, ROW);
    app.work.auto.drag.held.as_mut().unwrap().last -= Duration::from_millis(30);
    snap(&mut g, &mut app, "automation-drag-edge");
    assert!(app.work.auto.offset > ROW);
    assert!(app.io.motion.next.is_some());
    assert!(app.work.auto.cancel_drag());
    app.pointer_up(x, edge);
    assert_eq!(app.work.p().scenarios[0].steps, original);
}
