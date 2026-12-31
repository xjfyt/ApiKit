use super::*;

fn route(id: &str, method: &str, path: &str) -> Route {
    Route {
        id: id.into(),
        method: method.into(),
        path: path.into(),
        body: format!(r#"{{"route":"{id}"}}"#),
        status: 200,
        delay_ms: 0,
    }
}

fn launch(routes: Vec<Route>) -> Service {
    let mock = start(&Handle::current(), routes, || {}).unwrap();
    assert!(mock.origin().starts_with("http://127.0.0.1:"));
    mock
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap()
}

#[test]
fn ambiguous_routes_fail_before_binding() {
    let item = route("a", "GET", "/orders/{id}");
    for template in ["/orders/:reference", "/orders/{{key}}", "/{category}/fixed"] {
        assert!(validate(&[item.clone(), route("b", "GET", template)]).is_err());
    }
    for (method, path) in [
        ("GET", "/orders/pending"),
        ("POST", "/orders/:reference"),
        ("GET", "/items/{id}"),
    ] {
        validate(&[item.clone(), route("b", method, path)]).unwrap();
    }
    for path in ["relative", "/items?id=x", "/items#x"] {
        assert!(validate(&[route("a", "GET", path)]).is_err());
    }
}

#[test]
fn url_encoding_is_consistent_for_validation_matching_and_conflicts() {
    for path in [
        "/%2e",
        "/%2E%2e",
        "/foo%2Fbar",
        "/%5C",
        "/%00",
        "/%EF",
        "/%Z0",
        "/%",
    ] {
        assert!(validate_path(path).is_err(), "{path}");
    }
    let literal = route("literal", "GET", "/商品/明细");
    let encoded = route("encoded", "GET", "/%E5%95%86%E5%93%81/%E6%98%8E%E7%BB%86");
    assert!(validate(&[literal.clone(), encoded.clone()]).is_err());
    let table = Table::new(vec![route("param", "GET", "/商品/:id"), literal]).unwrap();
    assert_eq!(table.find("GET", &encoded.path).ok().unwrap().id, "literal");
    assert_eq!(table.find("GET", "/商品/42").ok().unwrap().id, "param");
    assert!(table.find("GET", "/商品/%2f").is_err());
}

#[test]
fn route_response_and_delay_budgets_are_inclusive() {
    let routes: Vec<_> = (0..129)
        .map(|i| route(&i.to_string(), "GET", &format!("/{i}")))
        .collect();
    validate(&routes[..128]).unwrap();
    assert!(validate(&routes).is_err());
    let mut sample = routes[0].clone();
    for status in [199, 600] {
        sample.status = status;
        assert!(validate(std::slice::from_ref(&sample)).is_err());
    }
    sample.status = 503;
    sample.delay_ms = 10_001;
    assert!(validate(std::slice::from_ref(&sample)).is_err());
    sample.delay_ms = 10_000;
    sample.body = "invalid".into();
    assert!(validate(std::slice::from_ref(&sample)).is_err());
    let body = format!("\"{}\"", "a".repeat(256 * 1024 - 2));
    let mut large = routes[..16].to_vec();
    for spec in &mut large {
        spec.body.clone_from(&body);
        spec.delay_ms = 10_000;
    }
    validate(&large).unwrap();
    large.push(routes[16].clone());
    assert!(validate(&large).is_err());
    sample.body = format!("\"{}\"", "a".repeat(256 * 1024 - 1));
    assert!(validate(&[sample]).is_err());
}

#[tokio::test]
async fn draft_urls_reach_the_selected_route_even_when_a_literal_shadows_it() {
    let template = route("item", "GET", "/items/{{id}}/:part/{key}/");
    let mock = launch(vec![
        template.clone(),
        route("first", "GET", "/items/1/:part/{key}/"),
        route("second", "GET", "/items/%32/:part/{key}/"),
        route("other", "POST", "/items/3/:part/{key}/"),
    ]);
    let url = mock.route_url(&template);
    assert_eq!(url, format!("{}/items/3/3/3/", mock.origin()));
    let resp = client().get(url).send().await.unwrap();
    assert_eq!(
        resp.json::<serde_json::Value>().await.unwrap()["route"],
        "item"
    );
}

#[tokio::test]
async fn matches_by_method_then_specificity_and_retains_only_the_template() {
    let mock = launch(vec![
        route("item", "GET", "/orders/{id}"),
        route("latest", "GET", "/orders/latest"),
        route("replace", "PUT", "/orders/:name"),
        route("remove", "DELETE", "/orders/{{key}}"),
    ]);
    let client = client();
    for (method, path, expected) in [
        ("GET", "/orders/latest?debug=1", "latest"),
        ("GET", "/orders/246", "item"),
        ("PUT", "/orders/latest", "replace"),
        ("DELETE", "/orders/secret?private=yes", "remove"),
    ] {
        let resp = client
            .request(method.parse().unwrap(), format!("{}{path}", mock.origin()))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(
            resp.json::<serde_json::Value>().await.unwrap()["route"],
            expected
        );
    }
    let hits = mock.recent();
    assert_eq!(hits[0].id, "remove");
    assert_eq!(hits[0].method, "DELETE");
    assert_eq!(hits[0].path, "/orders/{{key}}");
    assert_eq!(hits[1].path, "/orders/:name");
    assert_eq!(hits[2].path, "/orders/{id}");
    assert_eq!(hits[3].path, "/orders/latest");
    let url = format!("{}/orders/secret", mock.origin());
    let wrong_method = client.post(&url).send().await.unwrap();
    assert_eq!(wrong_method.status(), 405);
    assert_eq!(wrong_method.headers()["allow"], "DELETE, GET, PUT");
    assert_eq!(
        client.get(format!("{url}/")).send().await.unwrap().status(),
        404
    );
    let hits = mock.recent();
    assert_eq!(hits[0].status, 404);
    assert!(hits[0].id.is_empty() && hits[0].path.is_empty());
}

#[tokio::test]
async fn rejects_foreign_browser_requests_and_bounds_the_incoming_body() {
    let mock = launch(vec![route("a", "POST", "/items")]);
    let client = client();
    let url = format!("{}/items", mock.origin());
    for (name, value, status) in [
        ("Host", "example.invalid", 400),
        ("Origin", "https://example.invalid", 403),
        ("Sec-Fetch-Site", "cross-site", 403),
    ] {
        let resp = client.post(&url).header(name, value).send().await.unwrap();
        assert_eq!(resp.status(), status);
        assert!(!resp.headers().contains_key("access-control-allow-origin"));
    }
    let chunks = futures_util::stream::iter([Ok::<_, std::io::Error>(vec![0; 1024 * 1024 + 1])]);
    let resp = client
        .post(url)
        .body(reqwest::Body::wrap_stream(chunks))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 413);
}

#[tokio::test]
async fn rejects_oversized_content_length_without_waiting_for_upload() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mock = launch(vec![route("a", "POST", "/items")]);
    let addr = mock.origin().strip_prefix("http://").unwrap();
    let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    let headers = format!(
        "POST /items HTTP/1.1\r\nHost: {addr}\r\nExpect: 100-continue\r\nContent-Length: 1048577\r\n\r\n"
    );
    socket.write_all(headers.as_bytes()).await.unwrap();
    let mut reply = Vec::new();
    timeout(Duration::from_secs(2), socket.read_to_end(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(reply.starts_with(b"HTTP/1.1 413 "));
}

#[tokio::test]
async fn empty_responses_have_no_wire_body_and_history_is_bounded() {
    let mut routes = vec![route("head", "HEAD", "/head")];
    for status in [204, 205, 304] {
        let mut spec = route(&status.to_string(), "GET", &format!("/{status}"));
        spec.status = status;
        routes.push(spec);
    }
    let mock = launch(routes);
    let client = client();
    for i in 0..53 {
        let (req, status) = if i == 0 {
            (client.head(format!("{}/head", mock.origin())), 200)
        } else {
            let status = [204, 205, 304][i % 3];
            (client.get(format!("{}/{status}", mock.origin())), status)
        };
        let resp = req.send().await.unwrap();
        assert_eq!(resp.status(), status);
        assert!(resp.bytes().await.unwrap().is_empty());
    }
    assert_eq!(mock.total(), 53);
    let hits = mock.recent();
    assert_eq!(hits.len(), 50);
    assert_eq!(hits[0].status, 205);
    assert_eq!(hits[49].status, 204);
    mock.clear();
    assert_eq!(mock.total(), 53);
    assert!(mock.recent().is_empty());
}

#[tokio::test]
async fn delayed_result_notifies_the_window_and_replays_the_selected_status() {
    let mut route = route("paused", "PATCH", "/save");
    route.status = 422;
    route.delay_ms = 30;
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let mock = start(&Handle::current(), vec![route], move || {
        let _ = tx.try_send(());
    })
    .unwrap();
    let url = format!("{}/save", mock.origin());
    let resp = client().patch(url).send().await.unwrap();
    assert_eq!(resp.status(), 422);
    assert_eq!(resp.headers()["x-apikit-mock"], "1");
    timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    let hit = &mock.recent()[0];
    assert!(hit.elapsed_ms >= 25 && hit.created > 0);
}

#[tokio::test]
async fn stopping_cancels_delayed_replies_and_releases_the_port() {
    let mut slow = route("slow", "GET", "/slow");
    slow.delay_ms = 10_000;
    let mock = launch(vec![slow, route("ok", "GET", "/ok")]);
    let client = client();
    let ok = format!("{}/ok", mock.origin());
    let pending = client.get(format!("{}/slow", mock.origin())).send();
    tokio::pin!(pending);
    assert!(
        timeout(Duration::from_millis(100), &mut pending)
            .await
            .is_err()
    );
    assert_eq!(client.get(&ok).send().await.unwrap().status(), 200);
    drop(mock);
    let completion = timeout(Duration::from_secs(2), pending).await.unwrap();
    assert!(completion.is_err());
    assert!(client.get(ok).send().await.is_err());
}
