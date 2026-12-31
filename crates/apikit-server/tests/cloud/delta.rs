use super::*;

#[tokio::test]
async fn pull_by_version_is_scoped_and_falls_back_to_complete_snapshots() {
    serve(&database(), async |api| {
        let owner = api.desktop("bootstrap", credentials("admin")).await;
        let created = success(owner.post("users", credentials("reader"))).await;
        let reader = api.desktop("login", credentials("reader")).await;
        let mut sample = project("before");
        sample["description"] = json!("unchanged".repeat(1024));
        let first = success(owner.post("projects", json!({"project":sample}))).await;
        let path = format!("projects/{}", first["id"].as_str().unwrap());
        let member = format!("{path}/members/{}", created["user"]["id"].as_str().unwrap());
        let delta = format!("{path}/delta?base=1");
        assert_eq!(
            denied(reader.request(Method::GET, &delta)).await,
            StatusCode::NOT_FOUND
        );
        success(owner.put(&member, json!({"role":"viewer"}))).await;
        let unchanged = reader.get(&delta).await;
        assert_eq!(unchanged["role"], "viewer");
        assert_eq!(unchanged["base"], 1);
        assert_eq!(unchanged["version"], 1);
        assert_eq!(unchanged["delta"]["source"], unchanged["delta"]["result"]);
        assert!(unchanged.get("project").is_none());
        let original = serde_json::from_value(first["project"].clone()).unwrap();
        assert_eq!(
            apikit_core::cloud::delta::apply(&original, unchanged["delta"].clone()).unwrap(),
            original,
        );
        assert_eq!(
            reader.get(&path).await,
            reader.get(&format!("{path}/versions/1")).await
        );
        sample["name"] = json!("after");
        let second = success(owner.put(&path, json!({"version":1,"project":sample}))).await;
        let changes = reader.get(&delta).await;
        assert_eq!(changes["id"], first["id"]);
        assert_eq!(changes["role"], "viewer");
        assert_eq!(changes["name"], "after");
        assert_eq!(changes["base"], 1);
        assert_eq!(changes["version"], 2);
        assert!(changes.get("project").is_none());
        assert!(!changes.to_string().contains("unchanged"));
        let base = serde_json::from_value(first["project"].clone()).unwrap();
        let updated = apikit_core::cloud::delta::apply(&base, changes["delta"].clone()).unwrap();
        assert_eq!(serde_json::to_value(updated).unwrap(), second["project"]);
        assert_eq!(owner.get(&format!("{path}/delta?base=999")).await, second);
        assert_eq!(
            denied(reader.request(Method::GET, &format!("{path}/delta?base=invalid"))).await,
            StatusCode::BAD_REQUEST
        );

        // A delta containing the entire changed request would be larger than
        // this minimal snapshot, so the endpoint can switch to a full reply.
        let minimal = json!({"name":"small"});
        let third = success(owner.put(&path, json!({"version":2,"project":minimal}))).await;
        assert_eq!(owner.get(&format!("{path}/delta?base=2")).await, third);
        success(owner.request(Method::DELETE, &member)).await;
        assert_eq!(
            denied(reader.request(Method::GET, &delta)).await,
            StatusCode::NOT_FOUND
        );
    })
    .await;
}
