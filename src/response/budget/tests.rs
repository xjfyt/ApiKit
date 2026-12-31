use super::*;
use crate::response::{Document, Received};
use apikit_core::{Request, Row, Vars};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn response(text: &str) -> Response {
    Response {
        body: text.to_owned(),
        bytes: text.as_bytes().to_vec(),
        size: text.len(),
        status: 200,
        ..Default::default()
    }
}

#[test]
fn desktop_shares_only_byte_identical_text_after_decoding() {
    let raw = format!("{{\"title\":\"{}\"}}\r\n", "库存".repeat(200_000));
    let mut frame = Received::prepare(response(&raw), None);
    assert_eq!(frame.res.bytes.capacity(), 0);
    assert_eq!(frame.res.body.as_bytes(), raw.as_bytes());
    assert_eq!(frame.res.size, raw.len());
    let preview = Document::new(Page::Raw, Some(&frame.res), &Request::new(), false);
    assert!(preview.text.len() <= MIB);
    assert!(frame.res.body.starts_with(&preview.text));
    compact(&mut frame.res);
    assert_eq!(frame.res.body, raw);

    let mut recoded = response("中");
    recoded.bytes = vec![0xd6, 0xd0];
    let mut binary = response("12345");
    binary
        .headers
        .push(Row::new("Content-Type", "application/octet-stream"));
    let mut image = response("<svg/>");
    image
        .headers
        .push(Row::new("Content-Type", "image/svg+xml"));
    let mut movie = response("ftyp");
    movie.headers.push(Row::new("content-type", " VIDEO/mp4"));
    let mut partial = response("unfinished");
    partial.truncated = true;
    for mut res in [recoded, binary, image, movie, partial, response("ab\0cd")] {
        let before = res.clone();
        res.bytes.reserve(MIB);
        res.body.reserve(MIB);
        compact(&mut res);
        assert_eq!(res, before);
        assert!(res.bytes.capacity() < MIB && res.body.capacity() < MIB);
    }
}

#[test]
fn heavy_payloads_shrink_the_hot_set_but_keep_json_folds() {
    let mut tabs = [populated(), populated(), populated(), populated()];
    let res = response(r#"{"objects":[{"id":1},{"id":2}]}"#);
    let mut doc = Document::new(Page::Pretty, Some(&res), &tabs[1].request, false);
    doc.fold_all();
    assert!(doc.has_folds());
    tabs[1].response = Some(res);
    tabs[1].view.document = Some(doc);
    let start = Instant::now();
    for (i, t) in tabs.iter_mut().enumerate() {
        t.view.touched = Some(start + Duration::from_millis(i as u64));
    }
    trim_layouts(&mut tabs, 0, LARGE_PAYLOADS - 1);
    assert!(tabs.iter().all(|t| t.view.document.is_some()));
    trim_layouts(&mut tabs, 0, LARGE_PAYLOADS);
    assert!(tabs[1].view.document.as_ref().unwrap().has_folds());
    assert!(tabs[2].view.document.is_none());
    assert!(tabs[3].view.document.is_some());
    // Even the most recent layout must fit within the reduced soft budget.
    tabs[3]
        .view
        .document
        .as_mut()
        .unwrap()
        .text
        .reserve(LAYOUT_BUDGET / 4);
    trim_layouts(&mut tabs, 0, LARGE_PAYLOADS);
    assert!(tabs[3].view.document.is_none());
    assert!(tabs.iter().all(|t| t.response.is_some()));
}

fn populated() -> Tab {
    let req = Request::new();
    let mut tab = Tab::new(req.clone());
    tab.finish(&req, Vars::new(), Received::prepare(response("data"), None));
    tab.view.document = Some(Document::plain("data"));
    tab.view.offset = 48.;
    tab.view.split_ratio = Some(0.7);
    tab
}

#[test]
fn recency_follows_tabs_not_slot_order_and_never_evicts_a_response() {
    let mut tabs: Vec<_> = (0..HOT_LAYOUTS + 4).map(|_| populated()).collect();
    let start = Instant::now();
    for (i, t) in tabs.iter_mut().enumerate() {
        t.view.touched = Some(start + Duration::from_millis(i as u64));
    }
    tabs[0].view.search = true;
    tabs[0].view.find = "data".into();
    tabs.swap(1, HOT_LAYOUTS + 3);
    trim(&mut tabs, 2);
    assert!(tabs[0].view.document.is_some() && tabs[0].view.find == "data");
    assert!(tabs[1].view.document.is_some());
    assert!(tabs[2].view.document.is_some());
    assert!(tabs[3].view.document.is_none());
    assert!(tabs.last().unwrap().view.document.is_none());
    for t in &tabs {
        assert_eq!(t.view.offset, 48.);
        assert_eq!(t.view.split_ratio, Some(0.7));
        assert!(t.sent.is_some());
        assert_eq!(t.response.as_ref().unwrap().body, "data");
    }
    let old = &tabs[3];
    let d = Document::new(old.view.page, old.response.as_ref(), &old.request, false);
    assert_eq!(d.text, "data");
}

#[test]
fn manual_release_excludes_protected_tabs_and_does_not_touch_requests() {
    let mut tabs: Vec<_> = (0..6).map(|_| populated()).collect();
    tabs[1].pinned = true;
    tabs[2].dirty = true;
    tabs[3].draft = Some(Box::default());
    tabs[4].running = Some(("running".into(), CancellationToken::new()));
    let before: Vec<_> = tabs.iter().map(|t| t.request.clone()).collect();
    let message = summary(&tabs, 0).unwrap();
    assert!(message.contains("1 个") && message.contains("4 B"));
    assert!(summary(&tabs, 10).is_none());
    assert_eq!(clear(&mut tabs, 10), 0);
    assert_eq!(clear(&mut tabs, 0), 1);
    assert!(summary(&tabs, 0).is_none());
    assert_eq!(clear(&mut tabs, 0), 0);
    assert_eq!(tabs.len(), before.len());
    for (i, t) in tabs.iter().enumerate() {
        assert_eq!(t.request, before[i]);
        assert_eq!(t.view.split_ratio, Some(0.7));
        assert_eq!(t.sent.is_some(), i != 5);
        assert_eq!(t.response.is_some(), i != 5);
        assert_eq!(t.view.document.is_some(), i != 5);
    }
    assert!(tabs[3].draft.is_some());
    assert!(!tabs[4].running.as_ref().unwrap().1.is_cancelled());
}

#[test]
fn manual_release_drops_a_removed_peers_searchable_copy() {
    let mut tabs = [populated(), populated()];
    tabs[0].view.page = Page::Duel;
    tabs[0].view.search = true;
    tabs[0].view.find = "query".to_string();
    tabs[1].response.as_mut().unwrap().llm = Some(Default::default());
    assert_eq!(clear(&mut tabs, 0), 1);
    assert!(tabs[0].view.document.is_none());
    assert_eq!(tabs[0].view.find, "query");
    assert!(tabs[0].response.is_some());
}

#[test]
fn repeated_receives_keep_background_layouts_bounded() {
    let mut tabs: Vec<_> = (0..24).map(|_| populated()).collect();
    // Set a larger iteration count for a local soak without slowing down CI.
    let rounds = std::env::var("APIKIT_STRESS_ROUNDS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(96);
    let text = "库存：12 件\n".repeat(256);
    for i in 0..rounds {
        let slot = i % tabs.len();
        let tab = &mut tabs[slot];
        let req = tab.request.clone();
        tab.view.begin(tab.response.take().as_ref(), false);
        tab.finish(&req, Vars::new(), Received::prepare(response(&text), None));
        tab.view.document = Some(Document::new(Page::Raw, tab.response.as_ref(), &req, false));
        trim(&mut tabs, slot);
        if i >= tabs.len() {
            assert!(tabs.iter().filter(|t| t.view.document.is_some()).count() <= HOT_LAYOUTS + 1);
            assert!(tabs.iter().all(|t| {
                t.response
                    .as_ref()
                    .is_some_and(|r| r.body == text && r.bytes.capacity() == 0)
            }));
        }
    }
}
