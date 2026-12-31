use super::*;

#[tokio::test]
async fn adding_members_is_create_only_across_concurrent_invites_and_retries() {
    serve(&database(), async |api| {
        let owner = api.browser("bootstrap", credentials("owner")).await;
        let member = success(owner.post("users", credentials("member"))).await;
        let first = success(owner.post("projects", json!({"project":project("商店")}))).await;
        let project = format!("projects/{}", first["id"].as_str().unwrap());
        let members = format!("{project}/members");
        let target = format!("{members}/{}", member["user"]["id"].as_str().unwrap());
        let add = |role: &str| owner.put(&target, json!({"create_role": role}));
        denied(add("owner")).await;
        let ambiguous = owner.put(&target, json!({"create_role":"viewer","role":"editor"}));
        assert!(ambiguous.send().await.unwrap().status().is_client_error());
        let (a, b) = tokio::join!(add("viewer").send(), add("runner").send());
        let statuses = (a.unwrap().status(), b.unwrap().status());
        let initial = match statuses {
            (StatusCode::OK, StatusCode::CONFLICT) => "viewer",
            (StatusCode::CONFLICT, StatusCode::OK) => "runner",
            _ => panic!("unexpected invite results {statuses:?}"),
        };
        assert_eq!(denied(add("editor")).await, StatusCode::CONFLICT);
        let rows = owner.get(&members).await;
        assert_eq!(rows["members"].as_array().unwrap().len(), 2);
        assert_eq!(rows["members"][1]["role"], initial);
        let audit = owner.get(&format!("{project}/audit")).await;
        let changes: Vec<_> = audit["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["action"].as_str().unwrap().starts_with("member."))
            .collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["action"], "member.add");
        assert_eq!(changes[0]["role"], initial);
        success(owner.put(&target, json!({"role":"editor"}))).await;
        assert_eq!(owner.get(&members).await["members"][1]["role"], "editor");
    })
    .await;
}

#[tokio::test]
async fn create_only_membership_respects_site_status_and_project_roles() {
    serve(&database(), async |api| {
        let owner = api.browser("bootstrap", credentials("owner")).await;
        let manager = success(owner.post("users", credentials("manager"))).await;
        let member = success(owner.post("users", credentials("member"))).await;
        let first = success(owner.post("projects", json!({"project":project("商店")}))).await;
        let members = format!("projects/{}/members", first["id"].as_str().unwrap());
        let manager_path = format!("{members}/{}", manager["user"]["id"].as_str().unwrap());
        let manager = api.desktop("login", credentials("manager")).await;
        let user_id = member["user"]["id"].as_str().unwrap();
        let target = format!("{members}/{user_id}");
        let add = |role: &str| manager.put(&target, json!({"create_role":role}));
        denied(add("viewer")).await;
        success(owner.put(&manager_path, json!({"create_role":"maintainer"}))).await;
        assert_eq!(denied(add("maintainer")).await, StatusCode::FORBIDDEN);
        denied(manager.put(&manager_path, json!({"create_role":"editor"}))).await;
        let path = format!("users/{user_id}");
        success(owner.put(&path, json!({"disabled":true}))).await;
        assert_eq!(denied(add("editor")).await, StatusCode::NOT_FOUND);
        success(owner.put(&path, json!({"disabled":false}))).await;
        success(add("editor")).await;
        assert_eq!(denied(add("viewer")).await, StatusCode::CONFLICT);
    })
    .await;
}
