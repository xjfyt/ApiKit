use super::*;
use serde_json::json;

fn decode(bytes: &[u8], width: usize) -> Option<Output> {
    let mut d = Decoder::default();
    for chunk in bytes.chunks(width) {
        d.push(chunk, 72);
    }
    d.finish(72);
    d.snapshot()
}

fn json(v: Value) -> Output {
    let bytes = format!("\u{feff}\r\n{v}");
    let out = decode(bytes.as_bytes(), 1).unwrap();
    assert!(!out.streaming);
    assert_eq!(out.first_token_ms, None);
    out
}

fn event(d: &mut Decoder, ms: u64, value: Value) {
    d.push(format!("data: {value}\n\n").as_bytes(), ms)
}

#[test]
fn chat_usage_after_finish_and_no_role_or_thought_timing() {
    let mut d = Decoder::default();
    event(
        &mut d,
        8,
        json!({"object":"chat.completion.chunk","model":"modelA","choices":[
            {"delta":{"role":"assistant","content":""},"finish_reason":null}
        ]}),
    );
    assert!(d.recognized());
    event(
        &mut d,
        17,
        json!({"choices":[{"delta":{"reasoning_content":"摘要"}}]}),
    );
    event(&mut d, 22, json!({"choices":[{"delta":{"content":"\n"}}]}));
    assert_eq!(d.snapshot().unwrap().first_token_ms, None);
    event(&mut d, 31, json!({"choices":[{"delta":{"content":"你"}}]}));
    let live = d.snapshot().unwrap();
    assert!(live.streaming && !live.complete);
    assert_eq!(live.text, "\n你");
    assert_eq!(live.first_token_ms, Some(31));
    event(
        &mut d,
        44,
        json!({"choices":[{"delta":{"content":"好"},"finish_reason":"stop"}]}),
    );
    event(
        &mut d,
        50,
        json!({"choices":[], "usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5}}),
    );
    d.push(b"data: [DONE]", 51);
    d.finish(52);
    let out = d.snapshot().unwrap();
    assert!(out.complete && out.error.is_empty());
    assert_eq!(
        (out.model.as_str(), out.finish_reason.as_str()),
        ("modelA", "stop")
    );
    assert_eq!(
        (out.text.as_str(), out.reasoning.as_str()),
        ("\n你好", "摘要")
    );
    assert_eq!(out.first_token_ms, Some(31));
    assert_eq!(
        (out.input_tokens, out.output_tokens, out.total_tokens),
        (Some(3), Some(2), Some(5))
    );
}

#[test]
fn chat_non_stream_multiple_choices_and_interleaved_function_arguments() {
    let out = json(json!({"object":"chat.completion","choices":[
        {"index":1,"message":{"content":null,"refusal":"抱歉"}},
        {"index":0,"message":{"content":[{"text":"答"},{"text":"案"}]}}
    ]}));
    assert_eq!(out.text, "答案\n\n---\n\n抱歉");
    let mut d = Decoder::default();
    event(
        &mut d,
        32,
        json!({"choices":[{"delta":{"tool_calls":[
            {"index":1,"function":{"name":"second","arguments":"{"}},
            {"index":0,"function":{"name":"first","arguments":"["}}
        ]}}]}),
    );
    event(
        &mut d,
        42,
        json!({"choices":[{"delta":{"tool_calls":[
        {"index":0,"function":{"arguments":"2]"}},
        {"index":1,"function":{"arguments":"}"}}
    ]},"finish_reason":"tool_calls"}]}),
    );
    d.finish(50);
    let out = d.snapshot().unwrap();
    assert!(out.complete && out.text.is_empty());
    assert_eq!(out.first_token_ms, None);
    assert_eq!(out.tools, "first\n[2]\n\nsecond\n{}");
}

#[test]
fn responses_event_name_multiline_utf8_and_coalescing() {
    let bytes = concat!(
        "\u{feff}: hello\r\nid: 1\r\n\r\n",
        "event: response.output_text.delta\r\ndata: {\r\ndata: \"delta\":\"🌏\"}\r\n\r\n",
        "data:{\"type\":\"response.output_text.delta\",\"delta\":\"世界\"}\r\r",
        "data:{\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n",
    )
    .as_bytes();
    for width in 1..=bytes.len() {
        let out = decode(bytes, width).unwrap();
        assert_eq!(out.text, "🌏世界");
        assert_eq!(out.first_token_ms, Some(72));
        assert!(out.complete && out.streaming);
    }
}

#[test]
fn responses_authoritative_final_replaces_deltas_and_excludes_encrypted_content() {
    let summary = json!({"type":"reasoning","encrypted_content":"private","summary":[{"type":"summary_text","text":"简述"}]});
    let tool = json!({"type":"function_call","name":"weather","arguments":"{\"city\":\"成都\"}"});
    let part = json!({"type":"output_text","text":"**晴**"});
    let message = json!({"type":"message","content":[part]});
    let final_doc = json!({"object":"response","model":"modelB","status":"completed",
        "output":[summary,tool,message],"usage":{"input_tokens":8,"output_tokens":12,"total_tokens":20}});
    let expected = json(final_doc.clone());
    assert_eq!(expected.text, "**晴**");
    assert_eq!(expected.reasoning, "简述");
    assert_eq!(expected.tools, "weather\n{\"city\":\"成都\"}");
    assert_eq!(expected.total_tokens, Some(20));
    let mut d = Decoder::default();
    event(
        &mut d,
        10,
        json!({"type":"response.created","response":{"status":"in_progress","model":"modelB"}}),
    );
    event(
        &mut d,
        15,
        json!({"type":"response.reasoning_summary_text.delta","output_index":0,"delta":"简述"}),
    );
    event(
        &mut d,
        20,
        json!({"type":"response.output_item.added","output_index":1,"item":{"type":"function_call","name":"weather"}}),
    );
    event(
        &mut d,
        25,
        json!({"type":"response.function_call_arguments.delta","output_index":1,"delta":"{\"city\""}),
    );
    event(
        &mut d,
        26,
        json!({"type":"response.function_call_arguments.done","output_index":1,"arguments":tool["arguments"]}),
    );
    assert_eq!(d.snapshot().unwrap().first_token_ms, None);
    event(
        &mut d,
        40,
        json!({"type":"response.output_text.delta","output_index":2,"delta":"**晴"}),
    );
    event(
        &mut d,
        45,
        json!({"type":"response.output_text.done","output_index":2,"text":"**晴**"}),
    );
    event(
        &mut d,
        50,
        json!({"type":"response.content_part.done","output_index":2,"part":part}),
    );
    event(
        &mut d,
        60,
        json!({"type":"response.output_item.done","output_index":2,"item":message}),
    );
    event(
        &mut d,
        70,
        json!({"type":"response.completed","response":final_doc}),
    );
    d.finish(100);
    assert_eq!(
        d.snapshot(),
        Some(Output {
            streaming: true,
            first_token_ms: Some(40),
            ..expected
        })
    );
}

#[test]
fn anthropic_cumulative_usage_text_tools_and_public_thinking() {
    let mut d = Decoder::default();
    let events = [
        json!({"type":"message_start","message":{"model":"modelC","usage":{"input_tokens":15,"output_tokens":1}}}),
        json!({"type":"ping"}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"摘要"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"private"}}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","name":"lookup","input":{}}}),
        json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"key\":"}}),
        json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"3}"}}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":25}}),
        json!({"type":"message_stop"}),
    ];
    for (i, v) in events.into_iter().enumerate() {
        event(&mut d, i as u64, v);
    }
    d.finish(50);
    let full = json(json!({
        "type":"message", "role":"assistant", "model":"modelC", "stop_reason":"tool_use",
        "content":[{"type":"redacted_thinking","data":"private"},{"type":"thinking","thinking":"摘要","signature":"private"},
            {"type":"text","text":"Hello"},{"type":"tool_use","name":"lookup","input":{"key":3}}],
        "usage":{"input_tokens":15,"output_tokens":25}
    }));
    assert_eq!(full.tools, "lookup\n{\"key\":3}");
    assert_eq!(full.reasoning, "摘要");
    assert_eq!(full.total_tokens, Some(40));
    assert_eq!(
        d.snapshot(),
        Some(Output {
            streaming: true,
            first_token_ms: Some(6),
            ..full
        })
    );
}

#[test]
fn gemini_parts_and_usage() {
    let doc = json!({"modelVersion":"modelD","candidates":[{"content":{"role":"model","parts":[
        {"text":"摘要","thought":true},{"text":"文字"},{"text":"表格"},{"functionCall":{"name":"list","args":{}}}
    ]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":6,"totalTokenCount":18}});
    let full = json(doc.clone());
    assert_eq!(full.protocol, "Gemini");
    assert_eq!(full.total_tokens, Some(18));
    assert_eq!(full.reasoning, "摘要");
    assert_eq!(full.text, "文字表格");
    assert_eq!(full.tools, "list\n{}");
    let mut d = Decoder::default();
    event(&mut d, 0, doc);
    d.finish(0);
    assert_eq!(
        d.snapshot(),
        Some(Output {
            streaming: true,
            first_token_ms: Some(0),
            ..full
        })
    );
}

#[test]
fn incomplete_and_error_events_preserve_prior_content() {
    for (ending, msg) in [
        (
            json!({"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"}}}),
            "未完成",
        ),
        (
            json!({"type":"response.failed","response":{"status":"failed","error":{"message":"overloaded"}}}),
            "overloaded",
        ),
        (json!({"type":"error","error":{"message":"繁忙"}}), "繁忙"),
        (json!({"type":"ping"}), "结束事件"),
    ] {
        let mut d = Decoder::default();
        event(
            &mut d,
            15,
            json!({"type":"response.output_text.delta","delta":"partial"}),
        );
        event(&mut d, 20, ending);
        d.finish(30);
        let out = d.snapshot().unwrap();
        assert_eq!(out.text, "partial");
        assert!(!out.complete && out.error.contains(msg));
    }
}

#[test]
fn unfinished_frame_does_not_leak_into_cancelled_response() {
    let mut d = Decoder::default();
    event(
        &mut d,
        25,
        json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"first"}}),
    );
    d.push(b"data:{\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"second\"}}",40);
    let partial = d.snapshot().unwrap();
    assert_eq!(partial.text, "first");
    assert!(!partial.complete);
    d.finish(50);
    let eof = d.snapshot().unwrap();
    assert_eq!(eof.text, "firstsecond");
    assert!(!eof.complete);
}

#[test]
fn broken_events_and_preview_limits_never_produce_false_success() {
    let mut d = Decoder::default();
    event(&mut d, 15, json!({"choices":[{"delta":{"content":"one"}}]}));
    d.push(b"data: {bad}\n\n", 20);
    event(&mut d, 25, json!({"choices":[{"delta":{"content":"two"}}]}));
    d.push(b"data: [DONE]\n\n", 30);
    d.finish(30);
    let out = d.snapshot().unwrap();
    assert_eq!(out.text, "onetwo");
    assert!(!out.complete && !out.error.is_empty());
    let mut d = Decoder::default();
    event(&mut d, 15, json!({"choices":[{"delta":{"content":"one"}}]}));
    d.push(&vec![b'a'; 1024 * 1024 + 1], 20);
    d.finish(25);
    let out = d.snapshot().unwrap();
    assert_eq!(out.text, "one");
    assert!(out.error.contains("1 MiB"));
}

#[test]
fn ordinary_json_generic_sse_and_binary_do_not_opt_in() {
    for s in [
        r#"{"type":"message","content":"hello"}"#,
        r#"{"message":{"role":"assistant","content":"hello"}}"#,
        r#"{"choices":[{"id":1,"message":"no"}]}"#,
        r#"{"model":"widget","candidates":[{"name":"sale"}]}"#,
        r#"{"choices":[{"message":{"role":"user","content":"draft"}}]}"#,
        r#"{"error":{"message":"bad request"}}"#,
        "data: {\"text\":\"hello\"}\n\ndata: [DONE]\n\n",
        "event: error\ndata:{\"type\":\"error\",\"message\":\"lost\"}\n\n",
        "data: {\"type\":\"ping\"}\n\n",
        "event: status\ndata:{\"progress\":1}\n\n",
        "image/png\0xx",
        "<html>Hello</html>",
    ] {
        assert_eq!(decode(s.as_bytes(), 2), None, "{s}");
    }
}

#[test]
fn anthropic_cache_counts_are_included_once_and_overflow_is_not_wrapped() {
    let mut d = Decoder::default();
    event(
        &mut d,
        10,
        json!({"type":"message_start","message":{"model":"test","usage":{
            "input_tokens":50,"cache_creation_input_tokens":100,"cache_read_input_tokens":2000,"output_tokens":1
        }}}),
    );
    event(
        &mut d,
        20,
        json!({"type":"message_delta","usage":{"input_tokens":50,"output_tokens":10}}),
    );
    event(&mut d, 30, json!({"type":"message_stop"}));
    d.finish(30);
    let out = d.snapshot().unwrap();
    assert_eq!(out.input_tokens, Some(2150));
    assert_eq!(out.total_tokens, Some(2160));
    let odd = json(
        json!({"type":"message","role":"assistant","content":[],"usage":{
            "input_tokens":u64::MAX,"cache_read_input_tokens":1,"output_tokens":1
        }}),
    );
    assert_eq!((odd.input_tokens, odd.total_tokens), (None, None));
}

#[test]
fn final_flattened_text_replaces_sparse_response_items() {
    let mut d = Decoder::default();
    event(
        &mut d,
        10,
        json!({"type":"response.output_text.delta","output_index":u64::MAX,"delta":"hello"}),
    );
    event(
        &mut d,
        20,
        json!({"type":"response.completed","response":{"status":"completed","output_text":"hello!"}}),
    );
    d.finish(40);
    let out = d.snapshot().unwrap();
    assert_eq!(out.text, "hello!");
    assert_eq!(out.first_token_ms, Some(10));
}

#[test]
fn large_json_prefilter_allows_model_payloads_and_truncates_at_character_boundaries() {
    let ordinary = json!({"data":[{"choices":[{}]}],"log":r#"},\""{"#.repeat(17000)}).to_string();
    assert!(parse(ordinary.as_bytes(), true).is_none());
    let payload =
        json!({"log":"☕".repeat(32000),"choices":[{"message":{"content":"界".repeat(700_000)}}]})
            .to_string();
    let out = decode(payload.as_bytes(), 65536).unwrap();
    assert!(out.text.ends_with('界'));
    assert_eq!(out.text.len(), 2 * 1024 * 1024 / 3 * 3);
    assert!(!out.complete && out.error.contains("2 MiB"));
}

#[test]
fn protocol_parity_with_live_decoding_at_every_step() {
    for events in [
        vec![
            json!({"object":"chat.completion.chunk","choices":[{"delta":{"role":"assistant"}}]}),
            json!({"choices":[{"delta":{"content":"你好"}}]}),
            json!({"choices":[],"usage":{"completion_tokens":1}}),
        ],
        vec![
            json!({"type":"message_start","message":{"model":"example","usage":{"output_tokens":0}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"你好"}}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}),
            json!({"type":"message_stop"}),
        ],
        vec![
            json!({"candidates":[{"content":{"role":"model","parts":[{"text":"你好"}]}}]}),
            json!({"candidates":[{"finishReason":"STOP"}],"usageMetadata":{"candidatesTokenCount":1}}),
        ],
    ] {
        let mut decoder = Decoder::default();
        let mut replay = Playback::default();
        for (i, event) in events.iter().enumerate() {
            decoder.push(format!("data: {event}\n\n").as_bytes(), 10 + i as u64);
            assert!(replay.push(&decoder.stream().events[i]));
            assert_eq!(replay.snapshot(), decoder.snapshot());
        }
        assert_eq!(replay.snapshot().unwrap().text, "你好");
    }
}
