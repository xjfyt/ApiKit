use super::*;
use crate::{
    cloud::{Action, Document, Item, Session, User, sync},
    tests::{fixture, snap},
    theme::Mode,
    ui::{A, WHITE},
};
use apikit_core::{Dataset, Module, ProjectDoc, Request, Scenario, Suite, cloud, id};
use folio_render::Renderer;
use serde_json::json;

fn request(name: &str) -> Request {
    Request {
        name: name.into(),
        url: "https://shop.example.com/v1/items".into(),
        body: "example-data".into(),
        ..Request::new()
    }
}

#[test]
fn stable_ids_distinguish_reorders_renames_and_replacement() {
    let mut a = Project {
        requests: vec![request("旧称"), request("库存"), request("报价")],
        ..Project::default()
    };
    let mut b = a.clone();
    assert!(changes(&a, &b).is_empty());
    b.requests[0].name = "新称".into();
    b.requests[1] = request("库存");
    b.requests.insert(0, request("https://hidden.example.com"));
    let list = changes(&a, &b);
    let tally = counts(&list);
    assert_eq!((tally.added, tally.edited, tally.removed), (2, 1, 1));
    assert_eq!(list[1].name, "旧称 → 新称");
    let labels = format!("{list:?}");
    assert!(!labels.contains("example.com") && !labels.contains("example-data"));
    a.requests.reverse();
    assert!(changes(&a, &b).iter().any(|c| c.name == "显示顺序"));
}

#[test]
fn promoting_a_quick_request_is_one_edit_in_the_destination_group() {
    let mut before = Project {
        requests: vec![request("库存"), request("报价")],
        ..Project::default()
    };
    for req in &mut before.requests {
        req.quick = true;
    }
    let mut after = before.clone();
    after.requests[0].example = "example-data".into();
    after.requests[1].quick = false;
    let list = changes(&before, &after);
    assert_eq!(list.len(), 2);
    assert_eq!(counts(&list).edited, 2);
    assert_eq!(list[0].resource, "接口");
    assert_eq!(list[1].resource, "快捷请求");
}

#[test]
fn group_comparison_only_retains_resource_labels() {
    let mut a = Project::default();
    a.models.insert("商品".into(), json!({"type":"object"}));
    let mut b = a.clone();
    b.modules.push(Module {
        id: id(),
        name: "订单".into(),
        ..Default::default()
    });
    b.model_modules
        .insert("商品".into(), b.modules[0].id.clone());
    b.folders.push("结算".into());
    let mut quick = request("快速核对");
    quick.quick = true;
    b.requests.push(quick);
    b.documents.push(ProjectDoc {
        name: "说明".into(),
        body: "example-data".into(),
        ..ProjectDoc::default()
    });
    b.scenarios.push(Scenario::default());
    b.datasets.push(Dataset::default());
    b.suites.push(Suite::default());
    b.description = "example-data".into();
    let list = changes(&a, &b);
    assert_eq!(counts(&list).edited, 2);
    assert_eq!(
        list.iter().map(|item| item.resource).collect::<Vec<_>>(),
        [
            "项目设置",
            "模块",
            "接口目录",
            "快捷请求",
            "文档",
            "数据模型",
            "场景用例",
            "测试套件",
            "静态数据"
        ]
    );
    assert!(!format!("{list:?}").contains("example-data"));
}

#[test]
fn pull_preview_pages_keep_the_confirmation_controls_in_view() {
    let (_rt, mut app) = fixture();
    app.act(A::Nav(3));
    app.act(A::SettingsPage(6));
    let w = &mut app.work;
    w.projects[0] = Project {
        id: id(),
        name: "示例商店".into(),
        requests: vec![
            request("商品详情"),
            request("查询库存"),
            request("旧版报价"),
        ],
        ..Project::default()
    };
    w.restore();
    let local = w.p().id.clone();
    let mut remote = cloud::snapshot(w.p()).unwrap();
    let mut item = Item {
        id: id(),
        role: "maintainer".into(),
        name: remote.name.clone(),
        version: 11,
    };
    w.cloud.session = Some(Session {
        user: User {
            username: "项目成员".into(),
        },
        token: String::new(),
    });
    w.cloud
        .record(local.clone(), item.clone(), sync::digest(&remote).unwrap());
    item.version = 12;
    w.cloud.items[0] = item.clone();
    remote.requests[0].name = "读取商品详情".into();
    remote.requests.pop();
    remote.requests.push(request("提交订单"));
    remote.documents.push(ProjectDoc {
        id: id(),
        name: "商店接入指南".into(),
        ..ProjectDoc::default()
    });
    remote
        .models
        .insert("商品".into(), json!({"type":"object"}));
    remote.scenarios.push(Scenario {
        id: id(),
        name: "库存校验".into(),
        steps: vec![remote.requests[1].id.clone()],
        ..Scenario::default()
    });
    let doc = Document {
        item,
        project: remote,
    };
    let mut view = sync::Preview::new(w, doc, &w.cloud.saved.links[&local]);
    assert_eq!(view.blocked, None);
    view.incremental = true;
    w.cloud.preview = Some(Box::new(view));
    let mut g = Renderer::offscreen(1350., 850., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "cloud-diff");
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "cloud-diff-compact");
    let replace = A::Cloud(Action::Replace);
    let next = A::Cloud(Action::Changes(1));
    let control = app.io.hits.rect_of(&replace).unwrap();
    let b = app.io.hits.rect_of(&next).unwrap();
    assert_eq!(app.io.hits.at(b.x + 8., b.y + 8.), Some(&next));
    app.act(next.clone());
    app.act(A::Theme(Mode::Dark));
    snap(&mut g, &mut app, "cloud-diff-dark");
    assert!(app.io.hits.rect_of(&next).is_none());
    assert!(app.io.hits.rect_of(&A::Cloud(Action::Changes(0))).is_some());
    assert_eq!(app.io.hits.rect_of(&replace).unwrap().y, control.y);
    app.act(A::Cloud(Action::Cancel));
    assert!(app.work.cloud.preview.is_none());
    assert_eq!(app.work.p().requests[0].name, "商品详情");
}
