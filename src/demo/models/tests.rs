use super::*;
use crate::demo::{project, start};
use apikit_core::{http, llm::Decoder};
use std::sync::Arc;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

#[test]
fn upgrades_only_the_original_loopback_workspace_and_preserves_user_changes() {
    let mut shop = project("https://example.test");
    assert_eq!(shop.folders.len(), 3);
    assert!(!add_model_examples(&mut shop));
    shop.environments[0].vars[0].value = "http://127.0.0.1:12345".into();
    shop.requests[0].description = "保留用户的备注".into();
    for field in 0..6 {
        let mut other = shop.clone();
        match field {
            0 => other.id = "other".into(),
            1 => other.active_env = "other".into(),
            2 => other.environments[0].id = "other".into(),
            3 => other.environments[0].vars[0].enabled = false,
            4 => other.environments[0].vars[0].value = "http://127.0.0.1:0".into(),
            _ => other.environments[0]
                .vars
                .push(Row::new("baseUrl", "https://example.test")),
        }
        let before = other.clone();
        assert!(!add_model_examples(&mut other));
        assert_eq!(other, before);
    }
    let before = shop.clone();
    assert!(add_model_examples(&mut shop));
    assert!(shop.requests.starts_with(&before.requests));
    assert_eq!(
        shop.requests.len(),
        before.requests.len() + 6 + visual::samples().count()
    );
    assert_eq!(&shop.folders[3..], &[FOLDER, visual::FOLDER]);
    assert!(!add_model_examples(&mut shop));
}

#[test]
fn upgrades_model_only_shops_without_overwriting_moved_or_deleted_samples() {
    let mut shop = project("http://127.0.0.1:12345");
    shop.folders.retain(|f| f != visual::FOLDER);
    shop.requests.retain(|r| r.folder != visual::FOLDER);
    // Previous version, with one renamed model request and the rest removed.
    shop.folders.pop();
    shop.requests
        .retain(|r| r.folder != FOLDER || r.name == "Responses · 流式");
    let moved = shop.requests.last_mut().unwrap();
    moved.folder = "自定义".into();
    moved.description = "个人备注".into();
    for conflict in [true, false] {
        let mut other = shop.clone();
        if conflict {
            other.folders.push(visual::FOLDER.into());
        } else {
            other.requests[0].folder = visual::FOLDER.into();
        }
        let before = other.clone();
        assert!(!add_model_examples(&mut other));
        assert_eq!(other, before);
    }
    let before = shop.clone();
    assert!(add_model_examples(&mut shop));
    assert!(shop.requests.starts_with(&before.requests));
    assert_eq!(
        shop.requests.len(),
        before.requests.len() + visual::samples().count()
    );
    // Likewise, preserve user changes to the newly introduced group.
    shop.folders.pop();
    shop.requests.truncate(before.requests.len() + 1);
    shop.requests.last_mut().unwrap().folder = "自定义".into();
    assert!(!add_model_examples(&mut shop));
}

#[test]
fn streamed_examples_match_json_including_usage_and_markdown() {
    for protocol in PROTOCOLS {
        let mut decoder = Decoder::default();
        let mut ms = 120;
        for (delay, bytes) in protocol.events().frames {
            ms += delay;
            for byte in bytes.as_ref() {
                decoder.push(std::slice::from_ref(byte), ms);
            }
        }
        decoder.finish(ms);
        let stream = decoder.snapshot().unwrap();
        let mut json = Decoder::default();
        json.push(protocol.payload().to_string().as_bytes(), ms);
        json.finish(ms);
        let full = json.snapshot().unwrap();
        assert_eq!(full.protocol, stream.protocol);
        assert_eq!(full.first_token_ms, None);
        assert_eq!(stream.first_token_ms, Some(360));
        assert!(stream.streaming && !full.streaming);
        for out in [full, stream] {
            assert!(out.error.is_empty() && out.complete, "{out:?}");
            assert_eq!(out.text, PIECES.concat());
            assert_eq!(out.model, MODEL);
            assert_eq!(out.input_tokens, Some(INPUT));
            assert_eq!(out.output_tokens, Some(OUTPUT));
            assert_eq!(out.total_tokens, Some(INPUT + OUTPUT));
        }
    }
}

#[tokio::test]
async fn stream_is_visible_before_completion_and_can_be_stopped() {
    let shop = project(&start(&Handle::current()).unwrap());
    let cancel = CancellationToken::new();
    let out = http::execute_live(
        &Protocol::Responses.sample(true),
        &shop.values(),
        cancel.clone(),
        Arc::new(http::Jar::default()),
        |frame| {
            if frame.llm.is_some_and(|output| !output.text.is_empty()) {
                cancel.cancel();
            }
        },
    )
    .await;
    assert!(out.error.contains("取消"), "{out:?}");
    assert!(out.truncated && out.body.contains("response.output_text.delta"));
    let partial = out.llm.unwrap();
    assert!(!partial.complete && !partial.text.is_empty());
    assert!(partial.text.len() < PIECES.concat().len());
    assert!(partial.first_token_ms.is_some());
}

#[tokio::test]
async fn invalid_switch_is_rejected_and_user_input_is_never_echoed() {
    let bad = Protocol::Messages.serve(&json!({"stream":"false"})).await;
    assert_eq!(bad.status(), 400);
    let response = Protocol::Chat
        .serve(&json!({"messages":[{"role":"user","content":"example-input"}]}))
        .await;
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        Protocol::Chat.payload()
    );
}
