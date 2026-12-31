use super::*;
use crate::Dataset;

fn linked() -> (Project, Scenario) {
    let mut req = request("/cart", vec![rule("json", "$.sku", "eq", "{{sku}}")]);
    req.pre
        .push(Row::new("baseUrl", "https://{{region}}.example.test"));
    let inline = dataset("sku,region\ninline,test").unwrap();
    let (mut project, mut scene) = scenario(vec![req], inline);
    scene.id = "case".into();
    scene.dataset_id = "cities".into();
    project.datasets.push(Dataset {
        id: "cities".into(),
        name: "地区".into(),
        rows: dataset("sku,region\na,us\nb,cn").unwrap(),
    });
    (project, scene)
}

#[derive(Default)]
struct Synthetic(std::sync::Mutex<Vec<String>>);

impl Transport for Synthetic {
    async fn execute(
        &self,
        _: &Request,
        vars: &Vars,
        _: CancellationToken,
        _: Arc<http::Jar>,
    ) -> Response {
        self.0.lock().unwrap().push(vars["baseUrl"].clone());
        Response {
            status: 200,
            body: serde_json::json!({"sku":vars["sku"]}).to_string(),
            ..Default::default()
        }
    }
}

#[tokio::test]
async fn linked_data_drives_preview_and_transport_while_inline_data_stays_intact() {
    let (mut p, mut s) = linked();
    p.datasets[0].name = "地区变更".into();
    assert_eq!(scenario_data(&p, &s).unwrap().len(), 2);
    let hosts = destinations(&p, &s).unwrap();
    assert_eq!(hosts.len(), 2);
    assert!(hosts.contains("https://us.example.test") && hosts.contains("https://cn.example.test"));
    let transport = Synthetic::default();
    let report = run_with(&p, &s, &Vars::new(), CancellationToken::new(), &transport).await;
    assert_eq!(states(&report), ["pass", "pass"]);
    assert_eq!(report.scene_id, "case");
    assert_eq!(
        transport.0.into_inner().unwrap(),
        ["https://us.example.test", "https://cn.example.test"]
    );
    s.dataset_id.clear();
    assert_eq!(scenario_data(&p, &s).unwrap()[0]["sku"], "inline");
}

#[tokio::test]
async fn invalid_dataset_links_never_execute_inline_fallback() {
    let (mut p, s) = linked();
    let transport = Synthetic::default();
    for state in 0..3 {
        match state {
            0 => p.datasets.push(p.datasets[0].clone()),
            1 => {
                p.datasets.pop();
                p.datasets[0].rows.clear();
            }
            _ => p.datasets.clear(),
        }
        assert!(scenario_data(&p, &s).is_err());
        assert!(destinations(&p, &s).is_err());
        let report = run_with(&p, &s, &Vars::new(), CancellationToken::new(), &transport).await;
        assert!(!report.passed);
        assert_eq!(states(&report), ["error"]);
        assert!(report.steps[0].error.contains("静态数据"));
    }
    assert!(transport.0.into_inner().unwrap().is_empty());
}

#[test]
fn confirmation_omits_paths_queries_and_marks_unresolved_hosts() {
    let (mut p, mut s) = linked();
    p.requests[0].url = "https://example.test/something?api_key=marker".into();
    p.requests[0].rules.push(capture("$.host", "host"));
    p.requests.push(request("https://{{host}}/another", vec![]));
    s.steps.push(p.requests[1].id.clone());
    p.environments.push(Environment {
        vars: vec![Row::new("host", "stale.example.test")],
        ..Default::default()
    });
    let hosts = destinations(&p, &s).unwrap();
    assert_eq!(
        hosts,
        BTreeSet::from(["https://example.test".into(), "动态或未解析地址".into()])
    );
}

#[tokio::test]
async fn scheduled_origins_allow_dynamic_paths_but_never_unreviewed_authorities() {
    let vars = Vars::from([("baseUrl".into(), "https://service.example.test".into())]);
    for path in [
        "/items/{{id}}",
        "{{baseUrl}}/items/{{id}}",
        "https://service.example.test?q={{q}}",
    ] {
        assert_eq!(
            origin(&request(path, vec![]), &vars),
            "https://service.example.test"
        );
    }
    for path in [
        "https://{{host}}/i",
        "{{missing}}/x",
        "https://service.example.test:{{port}}/x",
    ] {
        assert_eq!(origin(&request(path, vec![]), &vars), UNRESOLVED_ORIGIN);
    }
    let allowed = BTreeSet::from(["https://service.example.test".into()]);
    let transport = Desktop(Some(&allowed));
    let req = request("https://{{host}}/items", vec![]);
    let context = Vars::from([("host".into(), "changed.example.test".into())]);
    let response = transport
        .execute(&req, &context, CancellationToken::new(), Arc::default())
        .await;
    assert_eq!(response.error, "定时请求目标与确认内容不一致");
}
