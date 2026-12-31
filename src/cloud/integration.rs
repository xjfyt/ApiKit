//! A real browser-shaped session and the production desktop transport share a
//! disposable loopback server. No application credentials, settings or disk DB.
use super::*;
use apikit_core::{Environment, Request, Row};
use serde_json::{Value, json};

#[tokio::test]
async fn paired_desktop_and_web_round_trip_without_local_values() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = apikit_server::router(std::path::Path::new(":memory:"), &origin).unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let web = reqwest::Client::builder().no_proxy().build().unwrap();
    let admin = web
        .post(format!("{origin}/api/bootstrap"))
        .header("origin", &origin)
        .json(&json!({"username":"qa","password":id()}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let cookie = admin.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let admin: Value = admin.json().await.unwrap();
    let edit = |req: reqwest::RequestBuilder| {
        req.header("cookie", &cookie)
            .header("origin", &origin)
            .header("x-csrf-token", admin["csrf"].as_str().unwrap())
    };
    let pair: Value = edit(web.post(format!("{origin}/api/pair")))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let Update::Paired(session, Ok(list)) = Job::Pair(pair["code"].as_str().unwrap().to_owned())
        .run(&origin, "")
        .await
        .unwrap()
    else {
        panic!("pair failed")
    };
    assert!(list.is_empty());
    let token = &session.token;
    let mut p = crate::demo::project("http://127.0.0.1:7070");
    p.environments.push(Environment {
        id: id(),
        name: "本地".into(),
        vars: vec![Row::new("limit", "7")],
    });
    let local_only = Request {
        url: "http://127.0.0.1:7070/test".into(),
        ..Request::new()
    };
    p.requests.push(local_only.clone());
    let snapshot = cloud::snapshot(&p).unwrap();
    assert_eq!(snapshot.requests.len() + 1, p.requests.len());
    let Update::Uploaded(_, item, hash) = Job::Push(p.id.clone(), None, Box::new(snapshot.clone()))
        .run(&origin, token)
        .await
        .unwrap()
    else {
        panic!("upload failed")
    };
    assert_eq!(item.version, 1);
    assert_eq!(item.role, "owner");
    let url = format!("{origin}/api/projects/{}", item.id);
    let mut cached: Value = web
        .get(&url)
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cached["project"]["environments"], json!([]));
    assert!(!cached.to_string().contains("127.0.0.1"));
    cached["project"]["documents"][0]["body"] = json!("## 团队指南");
    let result: Value = edit(web.put(url))
        .json(&json!({"project":cached["project"],"version":1}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(result["version"], 2);
    let link = Binding {
        server: origin.clone(),
        remote: item.id.clone(),
        version: 1,
        digest: hash,
    };
    assert!(matches!(
        Job::Push(p.id.clone(), Some(link), Box::new(snapshot.clone()))
            .run(&origin, token)
            .await,
        Err(Error::Conflict)
    ));
    let Update::Pulled(_, doc, true) =
        Job::Pull(p.id.clone(), item.id.clone(), Some((1, Box::new(snapshot))))
            .run(&origin, token)
            .await
            .unwrap()
    else {
        panic!("pull failed")
    };
    let Update::Pulled(_, full, false) = Job::Pull(p.id.clone(), item.id, None)
        .run(&origin, token)
        .await
        .unwrap()
    else {
        panic!("full copy failed");
    };
    assert_eq!(doc.item.version, 2);
    assert_eq!(doc.project, full.project);
    let merged = cloud::apply_update(&p, &doc.project).unwrap();
    assert_eq!(merged.documents[0].body, "## 团队指南");
    assert_eq!(merged.environments, p.environments);
    assert_eq!(merged.active_env, p.active_env);
    assert!(merged.requests.contains(&local_only));
    assert_eq!(cloud::snapshot(&merged).unwrap(), doc.project);
    Job::Logout.run(&origin, token).await.unwrap();
    task.abort();
}
