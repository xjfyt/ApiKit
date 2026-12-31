use super::*;

fn events(page: &Value) -> &[Value] {
    let rows = page["events"].as_array().unwrap();
    assert!(page["next"].is_null());
    assert!(
        rows.windows(2)
            .all(|pair| { pair[0]["id"].as_i64().unwrap() > pair[1]["id"].as_i64().unwrap() })
    );
    for row in rows {
        assert!(row["created"].as_u64().unwrap() > 0);
        assert!(!row["actor"].as_str().unwrap().is_empty());
    }
    rows
}

#[tokio::test]
async fn site_audit_tracks_account_changes_and_pairing_without_credentials() {
    serve(&database(), async |api| {
        let admin = api.browser("bootstrap", credentials("admin")).await;
        let created = success(admin.post("users", credentials("member"))).await;
        let uid = created["user"]["id"].as_str().unwrap();
        let path = format!("users/{uid}");
        let member = api.browser("login", credentials("member")).await;
        denied(api.request(Method::GET, "admin/audit")).await;
        denied(member.request(Method::GET, "admin/audit")).await;
        let pair = success(member.post("pair", json!({}))).await;
        let code = pair["code"].as_str().unwrap();
        let desktop = api.desktop("pair/exchange", json!({"code":code})).await;
        success(desktop.post("logout", json!({}))).await;
        let new_password = "another-local-test-password";
        for patch in [
            json!({"password":new_password}),
            json!({"disabled":true}),
            json!({"disabled":false}),
            json!({"admin":true}),
            json!({"admin":false}),
        ] {
            success(admin.put(&path, patch)).await;
        }

        let page = admin.get("admin/audit").await;
        let rows = events(&page);
        for action in [
            "account.bootstrap",
            "session.web",
            "account.create",
            "pair.create",
            "pair.exchange",
            "session.desktop",
            "session.logout",
            "account.password",
            "account.disable",
            "account.enable",
            "account.promote",
            "account.demote",
        ] {
            assert!(rows.iter().any(|row| row["action"] == action), "{action}");
        }
        assert!(rows.iter().any(|row| row["action"] == "account.disable"
            && row["actor"] == "admin"
            && row["target"] == "member"));
        let text = page.to_string();
        for secret in [
            PASSWORD,
            new_password,
            code,
            "$argon2",
            desktop.token.as_deref().unwrap(),
            member.csrf.as_deref().unwrap(),
            member.cookie.as_deref().unwrap().split_once('=').unwrap().1,
        ] {
            assert!(!text.contains(secret));
        }
    })
    .await;
}

#[tokio::test]
async fn project_managers_cannot_grant_their_own_role_or_view_owner_audit() {
    serve(&database(), async |api| {
        let admin = api.desktop("bootstrap", credentials("admin")).await;
        for name in ["owner", "manager"] {
            success(admin.post("users", credentials(name))).await;
        }
        let owner = api.desktop("login", credentials("owner")).await;
        let manager = api.desktop("login", credentials("manager")).await;
        let mut sample = project("sample");
        // Outside online limits, so even a valid stored job never performs
        // network I/O. Its validation error proves we used the stored content.
        sample["requests"][0]["wait_ms"] = json!(5001);
        sample["scenarios"] = json!([{"id":"case", "name":"Sample", "steps":["list"]}]);
        let first = success(owner.post("projects", json!({"project":sample}))).await;
        let path = format!("projects/{}", first["id"].as_str().unwrap());
        let audit = format!("{path}/audit");
        let member_path =
            |me: Value| format!("{path}/members/{}", me["user"]["id"].as_str().unwrap());
        let owner_path = member_path(owner.get("me").await);
        let manager_path = member_path(manager.get("me").await);
        let runner_path = member_path(admin.get("me").await);
        let manager_role = json!({"role":"maintainer"});
        denied(manager.request(Method::GET, "users")).await;
        success(owner.put(&manager_path, manager_role.clone())).await;
        manager.get("users").await;
        denied(manager.request(Method::GET, &audit)).await;
        denied(manager.put(&runner_path, manager_role.clone())).await;
        for protected in [&owner_path, &manager_path] {
            denied(manager.put(protected, json!({"role":"viewer"}))).await;
            denied(manager.request(Method::DELETE, protected)).await;
        }
        success(manager.put(&runner_path, json!({"role":"runner"}))).await;
        assert_eq!(admin.get(&path).await["role"], "runner");
        denied(admin.request(Method::GET, &audit)).await;
        let update = json!({"version":1,"project":project("updated")});
        denied(admin.put(&path, update.clone())).await;
        denied(admin.put(&manager_path, json!({"role":"editor"}))).await;
        denied(admin.post(
            &format!("{path}/import-curl"),
            json!({"text":"curl https://example.invalid/"}),
        ))
        .await;
        success(admin.post(
            &format!("{path}/codegen"),
            json!({"request":first["project"]["requests"][0],"index":0}),
        ))
        .await;
        // The member may invoke execution, but these synthetic jobs can never reach the network.
        let execute = format!("{path}/execute");
        assert_eq!(
            denied(admin.post(
                &execute,
                json!({
                    "request":{"method":"GET","url":"http://127.0.0.1/private-body"},"version":1
                })
            ))
            .await,
            StatusCode::FORBIDDEN
        );
        for invalid in [
            json!({"request_id":"list"}),
            json!({"scenario_id":"case"}),
            json!({"request_id":"list","request":{},"version":1}),
            json!({"scenario_id":"case","vars":{},"version":1}),
            json!({"request_id":"missing","version":1}),
            json!({"scenario_id":"private-scene","version":1}),
        ] {
            assert_eq!(
                denied(admin.post(&execute, invalid)).await,
                StatusCode::BAD_REQUEST
            );
        }
        for job in [
            json!({"request_id":"list","version":1}),
            json!({"scenario_id":"case","version":1}),
        ] {
            assert_eq!(
                denied(admin.post(&execute, job)).await,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
        success(manager.put(&path, update.clone())).await;
        assert_eq!(
            denied(admin.post(&execute, json!({"request_id":"list","version":1}))).await,
            StatusCode::CONFLICT
        );
        denied(manager.put(&path, update)).await;
        success(manager.put(&runner_path, json!({"role":"editor"}))).await;
        success(manager.request(Method::DELETE, &runner_path)).await;
        success(owner.put(&runner_path, manager_role)).await;
        denied(manager.put(&runner_path, json!({"role":"viewer"}))).await;
        denied(manager.request(Method::DELETE, &runner_path)).await;
        denied(admin.request(Method::GET, &audit)).await;
        let other = success(owner.post("projects", json!({"project":project("other")}))).await;
        let other_audit = format!("projects/{}/audit", other["id"].as_str().unwrap());
        denied(manager.request(Method::GET, &other_audit)).await;
        assert_eq!(events(&owner.get(&other_audit).await).len(), 1);
        let page = owner.get(&audit).await;
        let rows = events(&page);
        for action in [
            "project.create",
            "project.update",
            "member.role",
            "member.remove",
            "execute.request",
            "execute.scenario",
        ] {
            assert_eq!(
                rows.iter().filter(|row| row["action"] == action).count(),
                1,
                "{action}"
            );
        }
        assert!(rows.iter().any(|row| row["action"] == "member.add"
            && row["role"] == "runner"
            && row["actor"] == "manager"
            && row["target"] == "admin"));
        assert!(rows.iter().any(|row| row["action"] == "project.update"
            && row["actor"] == "manager"
            && row["version"] == 2));
        let text = page.to_string();
        assert!(!text.contains("private-body") && !text.contains("private-scene"));
        assert!(!text.contains("example.invalid") && !text.contains("account."));
        let site = admin.get("admin/audit").await;
        assert!(events(&site).iter().all(|row| {
            let action = row["action"].as_str().unwrap();
            action.starts_with("account.") || action.starts_with("session.")
        }));
    })
    .await;
}
