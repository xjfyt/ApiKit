use super::*;
use crate::stream::Event;
use serde_json::json;

fn document(value: Value) -> Response {
    Response {
        body: value.to_string(),
        ..Default::default()
    }
}

fn stream(events: Vec<Value>) -> Response {
    let mut res = Response::default();
    for (i, doc) in events.into_iter().enumerate() {
        res.stream.events.push(
            Event {
                elapsed_ms: 33 + 9 * i as u64,
                seq: i + 1,
                name: doc["type"].as_str().unwrap_or("message").into(),
                data: doc.to_string(),
                ..Default::default()
            }
            .into(),
        );
    }
    res.stream.total = res.stream.events.len();
    res
}

#[test]
fn trace_matches_results_to_calls_and_keeps_original_bytes() {
    let res = document(json!({
        "object":"response","output":[
            {"type":"function_call","id":"fc_a","call_id":"a","name":"weather","arguments":r#"{"city":"Wuhan","Authorization":"Bearer hide-this"}"#},
            {"type":"function_call","id":"fc_b","call_id":"b","name":"lookup","arguments":"{}"},
            {"type":"function_call_output","call_id":"b","output":"29"},
            {"type":"function_call_output","call_id":"a","output":{"summary":"sunny","nested":[{"token":"hide-that"}]}},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"{\"decision\":\"go\"}"}]}
        ]
    }));
    let data = inspect(&res).unwrap();
    assert_eq!(data.decision.unwrap().label, "go");
    assert_eq!(data.steps.len(), 2);
    let step = &data.steps[0];
    assert_eq!(step.name, "weather");
    assert_eq!(step.id, "a");
    assert!(step.input.contains("Wuhan"));
    assert!(step.output.contains("sunny"));
    assert!(!format!("{:?}", data.steps).contains("hide-"));
    assert!(res.body.contains("hide-this"));
    assert_eq!(data.steps[1].output, "29");
    assert_eq!(step.elapsed_ms, None);
    assert!(step.status.is_empty());
}

#[test]
fn responses_tool_kinds_remain_distinct() {
    let data = inspect(&document(json!({"object":"response","output":[
        {"type":"web_search_call","status":"completed","action":{"type":"search","query":"sample"}},
        {"type":"file_search_call","queries":["example"],"results":[{"score":0.4}]},
        {"type":"code_interpreter_call","code":"example()","outputs":[{"logs":"ok"}]},
        {"type":"mcp_call","id":"mcp","name":"read","arguments":"{}","error":"offline","status":"failed"},
        {"type":"computer_call","call_id":"ui","actions":[{"type":"click","x":1,"y":1}]},
        {"type":"reasoning","summary":[]}
    ]}))).unwrap();
    assert_eq!(data.steps.len(), 5);
    assert!(data.steps[0].input.contains("sample"));
    assert!(data.steps[1].output.contains("0.4"));
    assert!(data.steps[2].output.contains("ok"));
    assert_eq!(data.steps[3].output, "offline");
    assert_eq!(data.steps[3].status, "failed");
    assert!(data.steps[4].input.contains("click"));
}

#[test]
fn response_stream_matches_item_and_call_ids_despite_final_renumbering() {
    let tool = json!({"type":"function_call","id":"fc","call_id":"call","name":"price","arguments":"{\"product\":42}","status":"completed"});
    let res = stream(vec![
        json!({"type":"response.output_item.added","output_index":3,"item":{"type":"function_call","id":"fc","name":"price","call_id":"call","status":"in_progress","arguments":""}}),
        json!({"type":"response.function_call_arguments.delta","output_index":3,"item_id":"fc","delta":"{\"product\":"}),
        json!({"type":"response.function_call_arguments.delta","output_index":3,"item_id":"fc","delta":"41}"}),
        json!({"type":"response.function_call_arguments.done","output_index":3,"item_id":"fc","arguments":"{\"product\":42}"}),
        json!({"type":"response.output_item.done","output_index":3,"item":tool}),
        json!({"type":"response.output_item.done","output_index":4,"item":{"type":"function_call_output","call_id":"call","output":123}}),
        json!({"type":"response.completed","response":{"output":[tool]}}),
    ]);
    let mut partial = res.clone();
    partial.stream.events.truncate(3);
    let live = inspect(&partial).unwrap();
    assert_eq!(live.steps[0].status, "in_progress");
    assert!(live.steps[0].input.contains("41"));
    let data = inspect(&res).unwrap();
    assert_eq!(data.steps.len(), 1);
    let s = &data.steps[0];
    assert_eq!(s.id, "call");
    assert_eq!(s.elapsed_ms, Some(33));
    assert_eq!(s.status, "completed");
    assert_eq!(s.output, "123");
    assert_eq!(parse_json(&s.input).unwrap()["product"], 42);
}

#[test]
fn chat_stream_sparse_calls_do_not_share_fragments() {
    let res = stream(vec![
        json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":u64::MAX,"id":"t","function":{"name":"get_","arguments":"{\"a\":"}}]}}]}),
        json!({"choices":[{"index":1,"delta":{"tool_calls":[{"index":u64::MAX,"function":{"name":"other","arguments":"{}"}}]}}]}),
        json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":u64::MAX,"function":{"name":"value","arguments":"2}"}}]}}]}),
    ]);
    let data = inspect(&res).unwrap();
    assert_eq!(data.steps.len(), 2);
    assert_eq!(data.steps[0].name, "get_value");
    assert_eq!(parse_json(&data.steps[0].input).unwrap()["a"], 2);
    assert_eq!(data.steps[1].name, "other");
    assert_eq!(data.steps[1].elapsed_ms, Some(42));
}

#[test]
fn anthropic_stream_joins_json_deltas_and_result() {
    let res = stream(vec![
        json!({"type":"content_block_start","index":1,"content_block":{"type":"server_tool_use","id":"tool","name":"web_search","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"test\"}"}}),
        json!({"type":"content_block_start","index":2,"content_block":{"type":"web_search_tool_result","tool_use_id":"tool","content":[{"title":"result"}]}}),
    ]);
    let data = inspect(&res).unwrap();
    assert_eq!(data.steps.len(), 1);
    assert_eq!(parse_json(&data.steps[0].input).unwrap()["query"], "test");
    assert!(data.steps[0].output.contains("result"));
}

#[test]
fn supports_run_steps_and_index_only_assistant_deltas() {
    let initial = json!({"object":"thread.run.step","id":"s","status":"in_progress","step_details":{"type":"tool_calls","tool_calls":[{"id":"t","type":"function","function":{"name":"example","arguments":"{"}}]}});
    let data = inspect(&document(json!({"object":"list","data":[initial, {
        "object":"thread.run.step","id":"m","status":"completed","step_details":{"type":"message_creation","message_creation":{"message_id":"a"}}
    }]}))).unwrap();
    assert_eq!(data.steps.len(), 2);
    assert_eq!(data.steps[1].output, "a");
    let live = inspect(&stream(vec![initial,json!({"object":"thread.run.step.delta","id":"s","delta":{"step_details":{"tool_calls":[{"index":0,"function":{"arguments":"}"}}]}}})])).unwrap();
    assert_eq!(live.steps.len(), 1);
    assert_eq!(live.steps[0].input, "{}");
}

#[test]
fn omit_unrecognized_or_incomplete_results() {
    for doc in [
        json!({"choices":[{"message":{"role":"assistant","content":"Hi"}}]}),
        json!({"object":"response","output":[{"type":"image_generation_call","result":"..."}]}),
        json!({"action":"write","result":"complete","status":200}),
        json!({"tools":[{"type":"function","name":"not a call"}]}),
        json!({"content":[{"type":"tool_use"}]}),
    ] {
        assert!(inspect(&document(doc)).is_none());
    }
    let mut res = stream(vec![
        json!({"type":"response.output_text.delta","delta":"{\"decision\":\"keep\"}"}),
    ]);
    res.llm = Some(crate::llm::Output {
        protocol: "Responses".into(),
        streaming: true,
        text: r#"{"decision":"keep"}"#.into(),
        ..Default::default()
    });
    assert!(inspect(&res).is_none());
    res.llm.as_mut().unwrap().complete = true;
    assert_eq!(
        inspect(&res).unwrap().decision.unwrap().protocol,
        "Responses"
    );
}

#[test]
fn limits_and_filters_partial_values() {
    let unsafe_arg = r#"{"password":"hide-xyz"#;
    let partial = stream(vec![
        json!({"type":"response.mcp_call_arguments.delta","output_index":0,"delta":unsafe_arg}),
    ]);
    assert!(
        !inspect(&partial).unwrap().steps[0]
            .input
            .contains("hide-xyz")
    );
    let calls: Vec<_> = (0..70).map(|i| json!({"type":"function_call","name":"test","arguments":if i == 0 {"中文".repeat(2000)} else { i.to_string() }})).collect();
    let data = inspect(&document(json!({"object":"response","output":calls}))).unwrap();
    assert!(data.truncated);
    assert_eq!(data.steps.len(), 64);
    assert!(data.steps[0].input.len() <= 8192);
}

fn decode(events: &[Value]) -> Response {
    let mut decoder = crate::llm::Decoder::default();
    for (i, event) in events.iter().enumerate() {
        let frame = format!("data: {event}\n\n");
        for chunk in frame.as_bytes().chunks(7) {
            decoder.push(chunk, i as u64 + 17);
        }
    }
    decoder.finish(700);
    Response {
        llm: decoder.snapshot(),
        stream: decoder.stream(),
        ..Default::default()
    }
}

#[test]
fn integrated_sse_rejects_refusals_and_torn_transport_but_keeps_tools() {
    let text = r#"{"decision":"review"}"#;
    let refusal = decode(&[
        json!({"type":"response.refusal.delta","delta":text}),
        json!({"type":"response.completed","response":{"status":"completed"}}),
    ]);
    assert_eq!(refusal.llm.as_ref().unwrap().text, text);
    assert!(inspect(&refusal).is_none());

    let chat = decode(&[
        json!({"object":"chat.completion.chunk","choices":[{"index":0,"delta":{"refusal":text}}]}),
        json!({"object":"chat.completion.chunk","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
    ]);
    assert_eq!(chat.llm.as_ref().unwrap().text, text);
    assert!(inspect(&chat).is_none());

    let torn = decode(&[
        json!({"type":"response.output_item.added","item":{"type":"function_call","id":"f","name":"查库存","arguments":""},"output_index":0}),
        json!({"type":"response.output_text.delta","delta":text}),
    ]);
    let observed = inspect(&torn).unwrap();
    assert!(observed.decision.is_none());
    assert_eq!(observed.steps[0].name, "查库存");
    assert_eq!(observed.steps[0].elapsed_ms, Some(17));
}

#[test]
fn chat_decision_comes_from_complete_reassembled_content_only() {
    let first = json!({"object":"chat.completion.chunk","choices":[{"index":0,"delta":{"content":"{\"decision\":"}}]});
    let second = json!({"object":"chat.completion.chunk","choices":[{"index":0,"delta":{"content":"\"审核\"}"}}]});
    let finish = json!({"object":"chat.completion.chunk","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
    let mut response = decode(&[first, second, finish]);
    let answer = inspect(&response).unwrap().decision.unwrap();
    assert_eq!(answer.label, "审核");
    assert_eq!(answer.protocol, "Chat Completions");
    response.error = "cancelled".into();
    assert!(inspect(&response).is_none());
}

#[test]
fn filters_private_tool_results_and_tracks_retention() {
    let mut res = stream(vec![json!({"type":"response.output_item.done","item":{
        "type":"mcp_call","id":"mcp","name":"probe","arguments":{"header":{"key":"Authorization","value":"private-1"}},
        "output":[{"url":"https://local.invalid/?access_token=private-2"},{"text":"sk-private-3"},{"text":"so_live_private-4"},{"text":"public"}]
    }})]);
    res.stream.dropped = 12;
    let view = inspect(&res).unwrap();
    assert!(view.truncated);
    assert!(!format!("{view:?}").contains("private-"));
    assert!(view.steps[0].output.contains("public"));
}

#[test]
fn supports_explicit_agents_sdk_event_envelopes_and_required_action_runs() {
    let data = inspect(&stream(vec![
        json!({"type":"raw_response_event","data":{"type":"response.output_item.added","output_index":0,
            "item":{"type":"function_call","id":"f","call_id":"t","name":"weather","arguments":"{}"}}}),
        json!({"type":"run_item_stream_event","item":{"type":"tool_call_output_item",
            "raw_item":{"type":"function_call_output","call_id":"t","output":"sunny"}}})
    ])).unwrap();
    assert_eq!(data.steps.len(), 1);
    assert_eq!(data.steps[0].name, "weather");
    assert_eq!(data.steps[0].output, "sunny");
    let run = document(
        json!({"object":"thread.run","id":"run","status":"requires_action",
        "required_action":{"type":"submit_tool_outputs","submit_tool_outputs":{"tool_calls":[
            {"type":"function","id":"c","function":{"name":"lookup","arguments":"{}"}}
        ]}}}),
    );
    let action = &inspect(&run).unwrap().steps[0];
    assert_eq!(action.status, "requires_action");
    assert_eq!(action.name, "lookup");
    assert!(action.output.is_empty());
}
