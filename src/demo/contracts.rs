//! Two local rows exercise opposite paths without creating persistent orders.
use super::*;
use apikit_core::StepOptions;

pub(super) fn bind(request: &mut Request) {
    request.request_schema = json!({"$ref":"#/components/schemas/下单参数"}).to_string();
    request.schema = json!({"$ref":"#/components/schemas/订单预览"}).to_string();
    request.validate_response = true;
    let payload = serde_json::from_str(&request.body).unwrap();
    request.example = format!("{:#}", route("POST", "/orders", "", &payload).1);
    request.rules.push(rule("status", "", "eq", "201"));
}

pub(super) fn models(project: &mut Project) {
    project.models.insert("下单参数".into(), json!({
        "type":"object","required":["itemId","qty"],
        "properties":{
            "itemId":{"type":"integer","enum":[42,43],"description":"商品编号，42 或 43"},
            "qty":{"type":"integer","minimum":1,"maximum":100,"description":"购买数量，1 至 100 件"}
        }
    }));
    project.models.insert("订单预览".into(), json!({
        "type":"object","required":["orderId","itemId","qty","unitPrice","totalCents","currency","preview"],
        "properties":{
            "orderId":{"type":"integer","description":"示例订单号"},
            "itemId":{"type":"integer","description":"商品编号"},
            "qty":{"type":"integer","minimum":1,"maximum":100,"description":"购买数量"},
            "unitPrice":{"type":"integer","minimum":0,"description":"单价，单位为分"},
            "totalCents":{"type":"integer","minimum":0,"description":"应付金额，单位为分"},
            "currency":{"type":"string","const":"CNY","description":"计价币种"},
            "preview":{"type":"boolean","const":true,"description":"仅试算，不会扣减库存"}
        }
    }));
}

pub(super) fn scene(
    list: &Request,
    create: &Request,
    order: &Request,
    price: &Request,
) -> Scenario {
    Scenario {
        id: id(),
        name: "分支与循环".into(),
        steps: [list, create, order, price].map(|r| r.id.clone()).into(),
        options: vec![
            StepOptions::default(),
            StepOptions {
                op: "eq".into(),
                variable: "mode".into(),
                expected: "create".into(),
                loop_steps: 2,
                loop_count: 2,
                ..Default::default()
            },
            StepOptions {
                op: "else".into(),
                ..Default::default()
            },
            StepOptions::default(),
        ],
        data: ["create", "query"]
            .map(|mode| Vars::from([("mode".into(), mode.into()), ("sku".into(), "A17".into())]))
            .into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        tests::{fixture, snap},
        ui::{A, WHITE},
    };
    use apikit_core::{Vars, runner};
    use folio_render::Renderer;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn both_sample_branches_run_twice_and_keep_separate_report_rows() {
        let (rt, mut app) = fixture();
        let p = &mut app.work.projects[0];
        p.environments[0].vars[0].value = super::start(rt.handle()).unwrap();
        let report = rt.block_on(runner::run(
            p,
            &p.scenarios[2],
            &Vars::new(),
            CancellationToken::new(),
        ));
        assert!(report.passed, "{:?}", report.steps);
        assert_eq!(report.steps.len(), 12);
        for (i, row) in report.steps.chunks_exact(6).enumerate() {
            assert_eq!(
                row.iter().map(|s| s.cycle).collect::<Vec<_>>(),
                [0, 1, 1, 2, 2, 0]
            );
            assert!(row[0].state == "pass" && row[5].state == "pass");
            for pair in row[1..5].chunks_exact(2) {
                assert_eq!(pair[i].state, "pass");
                assert_eq!(pair[1 - i].state, "skip");
                if i == 0 {
                    assert!(
                        pair[0]
                            .checks
                            .iter()
                            .any(|c| c.label == "响应结构" && c.passed)
                    );
                }
            }
        }
        p.reports.insert(0, report);
        app.work.motion = false;
        app.act(A::Nav(1));
        app.act(A::Scene(2));
        app.act(A::Auto(crate::automation::Action::ToggleGraph));
        let mut g = Renderer::offscreen(1350., 882., 1., WHITE, None, None).unwrap();
        snap(&mut g, &mut app, "branch-flow");
        app.act(A::Report(0));
        snap(&mut g, &mut app, "branch-overview");
        app.act(A::Auto(crate::automation::Action::Inspect(1)));
        snap(&mut g, &mut app, "branch-report");

        app.act(A::Nav(0));
        app.act(A::Open(3));
        app.act(A::Page(8));
        snap(&mut g, &mut app, "order-design");
        assert!(app.work.tab().request.validate_response);
        app.act(A::Page(9));
        snap(&mut g, &mut app, "order-doc");
    }
}
