use super::*;
use crate::{
    tests::{fixture, snap},
    theme::Mode,
    ui::{A, F, WHITE},
};
use apikit_core::{Environment, Request, Row};
use folio_render::Renderer;

fn session() -> Session {
    Session {
        user: User {
            username: "项目成员".into(),
        },
        token: "test-value-never-persist".into(),
    }
}

fn item(version: u64) -> Item {
    Item {
        id: "remote-1".into(),
        role: "editor".into(),
        name: "在线商店".into(),
        version,
    }
}

#[test]
fn credentials_and_discovery_are_memory_only_but_version_survives() {
    let (_, mut app) = fixture();
    let w = &mut app.work;
    change(w, &Field::Code, "discarded".into());
    change(w, &Field::Address, "https://cloud.example.com".into());
    assert!(w.cloud.code.is_empty());
    w.cloud.saved.server = w.cloud.address.clone();
    w.cloud.code = "one-use-code".into();
    w.cloud.session = Some(session());
    let local = w.p().id.clone();
    w.cloud.record(local.clone(), item(3), [11; 32]);
    change(w, &Field::Address, "https://another.example.com".into());
    assert_eq!(w.cloud.address, "https://cloud.example.com");
    let json = serde_json::to_string(w.cloud.saved()).unwrap();
    for value in [
        "one-use-code",
        "test-value-never-persist",
        "项目成员",
        "在线商店",
    ] {
        assert!(!json.contains(value));
    }
    let mut restored = State::new(serde_json::from_str(&json).unwrap());
    assert!(!restored.connected());
    assert_eq!(restored.version(&local), Some(3));
    assert!(restored.target(&local).is_err());
    restored.items.push(item(3));
    assert!(restored.target(&local).is_ok());
    restored.items[0].role = "viewer".into();
    assert!(restored.target(&local).is_err());
    restored.items[0].role = "runner".into();
    assert!(restored.target(&local).is_err());
    restored.items[0].role = "maintainer".into();
    assert!(restored.target(&local).is_ok());
    restored.items[0] = item(4);
    assert!(restored.target(&local).is_err());
    restored.items[0] = item(3);
    restored.address = "https://another.example.com".into();
    assert!(restored.target(&local).is_err());
}

#[test]
fn stale_reply_does_not_expire_another_session_or_allow_changed_upload() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.cloud.session = Some(session());
    apply(w, Action::Review).unwrap();
    w.projects[0].revision += 1;
    assert!(apply(w, Action::Upload).unwrap_err().contains("重新确认"));
    w.cloud.pending = Some(("new".into(), "正在刷新"));
    receive(
        w,
        Reply {
            ticket: "old".into(),
            outcome: Err(Error::Expired),
        },
    )
    .unwrap();
    assert!(w.cloud.connected() && w.cloud.pending.is_some());
    assert!(
        receive(
            w,
            Reply {
                ticket: "new".into(),
                outcome: Err(Error::Expired)
            }
        )
        .is_err()
    );
    assert!(!w.cloud.connected() && w.cloud.pending.is_none());
}

#[test]
fn bound_pull_checks_both_local_edit_and_preview_revision() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let local = id();
    let env = Environment {
        id: id(),
        name: "本机".into(),
        vars: vec![Row {
            key: "token".into(),
            value: "local-private".into(),
            secret: true,
            enabled: true,
            ..Default::default()
        }],
    };
    w.projects[0] = Project {
        id: local.clone(),
        name: "测试".into(),
        requests: vec![Request {
            name: "商品列表".into(),
            url: "https://api.example.com/items".into(),
            ..Request::new()
        }],
        active_env: env.id.clone(),
        environments: vec![env],
        ..Default::default()
    };
    let snapshot = cloud::snapshot(w.p()).unwrap();
    w.cloud
        .record(local.clone(), item(1), sync::digest(&snapshot).unwrap());
    let (version, base) = sync::baseline(w, "remote-1").unwrap();
    assert_eq!(version, 1);
    assert_eq!(*base, snapshot);
    assert!(base.environments.is_empty());
    assert!(sync::baseline(w, "another").is_none());
    w.tabs[0].dirty = true;
    assert!(sync::baseline(w, "remote-1").is_none());
    w.tabs[0].dirty = false;
    w.scene_dirty = true;
    assert!(sync::baseline(w, "remote-1").is_none());
    w.scene_dirty = false;
    let same = Document {
        item: item(1),
        project: snapshot.clone(),
    };
    let view = sync::Preview::new(w, same, &w.cloud.saved.links[&local]);
    assert_eq!(view.summary, "项目内容一致");
    assert!(view.apply(w).unwrap_err().contains("没有新版本"));
    w.cloud.pending = Some(("pull".into(), "正在拉取"));
    let mut readonly = item(1);
    readonly.role = "runner".into();
    receive(
        w,
        Reply {
            ticket: "pull".into(),
            outcome: Ok(Update::Pulled(
                local.clone(),
                Box::new(Document {
                    item: readonly,
                    project: snapshot.clone(),
                }),
                true,
            )),
        },
    )
    .unwrap();
    assert!(w.cloud.preview.as_ref().unwrap().incremental);
    assert!(w.cloud.target(&local).is_err());
    let doc = || Document {
        item: item(2),
        project: Project {
            name: "新版".into(),
            ..snapshot.clone()
        },
    };
    let view = sync::Preview::new(w, doc(), &w.cloud.saved.links[&local]);
    assert_eq!(view.blocked, None);
    w.projects[0].revision += 1;
    assert!(view.apply(w).is_err());
    w.projects[0].requests[0].name = "本地修改".into();
    assert!(sync::baseline(w, "remote-1").is_none());
    let view = sync::Preview::new(w, doc(), &w.cloud.saved.links[&local]);
    assert!(view.blocked.is_some());
    assert!(view.apply(w).is_err());
    assert_eq!(w.p().environments[0].vars[0].value, "local-private");
    assert_eq!(w.p().requests[0].name, "本地修改");
    assert_eq!(w.cloud.version(&local), Some(1));
}

#[test]
fn compact_cloud_panel_has_masked_pairing_and_scrollable_projects() {
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::Nav(3));
    app.act(A::SettingsPage(6));
    let field = F::Cloud(Field::Code);
    app.io.pending = Some((field.clone(), None));
    snap(&mut g, &mut app, "cloud-connect");
    assert!(
        app.io
            .focus
            .as_ref()
            .is_some_and(|f| f.secret && f.field == field)
    );
    for action in [Action::Browser, Action::Pair] {
        assert!(app.io.hits.rect_of(&A::Cloud(action)).is_some());
    }
    app.act(A::Theme(Mode::Dark));
    app.work.cloud.session = Some(session());
    app.work.cloud.items = (1..=28)
        .map(|n| Item {
            id: format!("remote-{n}"),
            name: format!("线上商城 · {n}"),
            ..item(n)
        })
        .collect();
    snap(&mut g, &mut app, "cloud-projects");
    assert!(app.io.hits.rect_of(&A::Cloud(Action::Review)).is_some());
    apply(&mut app.work, Action::Review).unwrap();
    snap(&mut g, &mut app, "cloud-upload");
    assert!(app.io.hits.rect_of(&A::Cloud(Action::Upload)).is_some());
    app.work.settings_y = f32::MAX;
    snap(&mut g, &mut app, "cloud-directory");
    let hit = A::Cloud(Action::Pull("remote-28".into()));
    let b = app.io.hits.rect_of(&hit).unwrap();
    assert_eq!(app.io.hits.at(b.x + b.w / 2., b.y + b.h / 2.), Some(&hit));
}

// Keep the SQLite check out of the other test threads' process environment.
#[test]
fn copy_and_update_are_versioned_and_keep_private_local_state() {
    const MARKER: &str = "APIKIT_TEST_SYNC_CHILD";
    let Some(nonce) = std::env::var_os(MARKER) else {
        let nonce = id();
        let dir = std::env::temp_dir().join(format!("apikit-sync-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cloud::tests::copy_and_update_are_versioned_and_keep_private_local_state",
                "--nocapture",
            ])
            .env("APIKIT_HOME", &dir)
            .env(MARKER, nonce)
            .output();
        std::fs::remove_dir_all(&dir).unwrap();
        let output = result.unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let dir = std::env::temp_dir().join(format!("apikit-sync-{}", nonce.to_string_lossy()));
    assert_eq!(std::env::var_os("APIKIT_HOME").unwrap(), dir.as_os_str());
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.cloud.session = Some(session());
    let mut project = Project {
        name: item(1).name,
        requests: vec![Request {
            name: "列表".into(),
            url: "https://shop.example.com/items".into(),
            ..Request::new()
        }],
        ..Default::default()
    };
    sync::copy(
        w,
        Document {
            item: item(1),
            project: project.clone(),
        },
    )
    .unwrap();
    assert_eq!(w.project, 0);
    w.project = 1;
    w.restore();
    let local = w.p().id.clone();
    let env = Environment {
        id: id(),
        name: "本机".into(),
        vars: vec![Row {
            secret: true,
            ..Row::new("token", "private-fixture")
        }],
    };
    w.projects[1].active_env = env.id.clone();
    w.projects[1].environments.push(env);
    w.save_project().unwrap();
    project.requests[0].name = "新列表".into();
    let document = Document {
        item: item(2),
        project: project.clone(),
    };
    sync::Preview::new(w, document, &w.cloud.saved.links[&local])
        .apply(w)
        .unwrap();
    assert_eq!(w.tab().request.name, "新列表");
    assert_eq!(w.p().environments[0].vars[0].value, "private-fixture");
    assert!(w.p().active_env.is_empty());
    let restored = apikit_core::store::load_session().unwrap();
    assert!(!restored.contains("test-value-never-persist"));
    let session: serde_json::Value = serde_json::from_str(&restored).unwrap();
    let state = State::new(serde_json::from_value(session["cloud"].clone()).unwrap());
    assert_eq!(state.version(&local), Some(2));
    let mut other = apikit_core::store::load().unwrap().remove(0);
    assert_eq!(other.requests[0].name, "新列表");
    assert_ne!(other.environments[0].vars[0].value, "private-fixture");
    let view = sync::Preview::new(
        w,
        Document {
            item: item(3),
            project,
        },
        &w.cloud.saved.links[&local],
    );
    other.name = "其他窗口修改".into();
    apikit_core::store::save(&mut other).unwrap();
    assert!(view.apply(w).unwrap_err().contains("版本冲突"));
    assert_eq!(w.cloud.version(&local), Some(2));
    assert_eq!(apikit_core::store::load().unwrap()[0].name, "其他窗口修改");
}
