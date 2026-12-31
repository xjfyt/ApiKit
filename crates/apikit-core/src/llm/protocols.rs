//! Dialect routing for JSON documents and framed data. Match wire shapes,
//! never the endpoint name, URL, model string, or incidental Markdown.

use super::assembly::{
    Assembly,
    Part::*,
    Protocol::{self, *},
};
use serde_json::Value;

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn identify(v: &Value, kind: &str, stream: bool) -> Option<Protocol> {
    if stream {
        match kind {
            "response.created"
            | "response.in_progress"
            | "response.completed"
            | "response.failed"
            | "response.incomplete"
            | "response.queued"
            | "response.cancelled"
                if v["response"].is_object() =>
            {
                return Some(Responses);
            }
            "response.output_text.delta"
            | "response.refusal.delta"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_text.delta"
            | "response.function_call_arguments.delta"
            | "response.custom_tool_call_input.delta"
                if v["delta"].is_string() =>
            {
                return Some(Responses);
            }
            "response.output_text.done" if v["text"].is_string() => return Some(Responses),
            "response.output_item.added" | "response.output_item.done" if v["item"].is_object() => {
                return Some(Responses);
            }
            "response.content_part.added" | "response.content_part.done"
                if v["part"].is_object() =>
            {
                return Some(Responses);
            }
            "message_start"
                if v["message"]["role"] == "assistant"
                    || v["message"]["type"] == "message"
                    || v["message"]["model"].is_string() =>
            {
                return Some(Anthropic);
            }
            "content_block_start" if v["content_block"]["type"].is_string() => {
                return Some(Anthropic);
            }
            "content_block_delta"
                if matches!(
                    string(&v["delta"]["type"]),
                    "text_delta" | "thinking_delta" | "input_json_delta" | "signature_delta"
                ) =>
            {
                return Some(Anthropic);
            }
            _ => {}
        }
    }
    match string(&v["object"]) {
        "chat.completion" | "chat.completion.chunk" if v["choices"].is_array() => {
            return Some(Chat);
        }
        "response"
            if v["output"].is_array()
                || v["output_text"].is_string()
                || (v["status"].is_string()
                    && (v["model"].is_string() || string(&v["id"]).starts_with("resp_"))) =>
        {
            return Some(Responses);
        }
        _ => {}
    }
    if v["type"] == "message" && v["role"] == "assistant" && v["content"].is_array() {
        return Some(Anthropic);
    }
    if items(&v["choices"]).any(|choice| {
        let msg = &choice[if stream { "delta" } else { "message" }];
        (msg["role"].is_null() || msg["role"] == "assistant")
            && (msg["content"].is_string()
                || msg["content"].is_array()
                || msg["role"] == "assistant"
                || msg["tool_calls"].is_array()
                || msg["reasoning_content"].is_string()
                || msg["refusal"].is_string())
    }) {
        return Some(Chat);
    }
    if items(&v["output"]).any(|item| {
        item["type"] == "message" && items(&item["content"]).any(|p| p["type"] == "output_text")
    }) {
        return Some(Responses);
    }
    if items(&v["candidates"]).any(|c| {
        c["content"]["parts"].is_array()
            && (c["content"]["role"] == "model"
                || v["usageMetadata"].is_object()
                || v["modelVersion"].is_string())
    }) {
        return Some(Gemini);
    }
    None
}

impl Assembly {
    pub(super) fn json(&mut self, v: &Value) {
        if let Some(proto) = identify(v, "", false) {
            self.protocol = Some(proto);
            self.meta.complete = true;
            self.consume(proto, "", v);
        }
    }

    pub(super) fn event(
        &mut self,
        name: &str,
        data: &[u8],
        value: Option<&Value>,
        elapsed_ms: u64,
    ) {
        if self.meta.complete || !self.meta.error.is_empty() {
            return;
        }
        if data.trim_ascii() == b"[DONE]" {
            self.meta.complete = self.protocol.is_some();
            return;
        }
        let Some(v) = value else {
            if self.protocol.is_some() && name != "ping" && data.trim_ascii().starts_with(b"{") {
                self.invalid = true;
            }
            return;
        };
        let kind = v["type"].as_str().unwrap_or(name);
        if self.protocol.is_none() {
            self.protocol = identify(v, kind, true);
        }
        let Some(protocol) = self.protocol else {
            return;
        };
        self.now = elapsed_ms;
        self.meta.streaming = true;
        self.consume(protocol, kind, v);
    }

    fn consume(&mut self, protocol: Protocol, kind: &str, v: &Value) {
        if matches!(kind, "error" | "response.error")
            || (!v["error"].is_null() && (protocol != Responses || !kind.is_empty()))
        {
            self.service_error(v);
            return;
        }
        match protocol {
            Chat => self.chat(v),
            Responses => self.responses(kind, v),
            Anthropic => self.anthropic(kind, v),
            Gemini => self.gemini(v),
        }
    }

    fn service_error(&mut self, v: &Value) {
        let message = v["error"]["message"]
            .as_str()
            .or_else(|| v["message"].as_str())
            .or_else(|| v["error"].as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("模型服务返回错误");
        self.fail(message);
    }

    fn metadata(&mut self, v: &Value) {
        if let Some(model) = v["model"].as_str().or_else(|| v["modelVersion"].as_str()) {
            self.meta.model = model.chars().take(160).collect();
        }
        let usage = if v["usage"].is_object() {
            &v["usage"]
        } else {
            &v["usageMetadata"]
        };
        let count = |keys: &[&str]| keys.iter().find_map(|&key| usage[key].as_u64());
        if self.protocol == Some(Anthropic) {
            for (i, name) in ["cache_creation_input_tokens", "cache_read_input_tokens"]
                .iter()
                .enumerate()
            {
                if let Some(n) = usage[*name].as_u64() {
                    self.cache[i] = n;
                }
            }
        }
        // Usage events contain snapshots, not increments. Absent fields
        // (especially input count on Anthropic message_delta) retain prior values.
        self.meta.input_tokens = count(&["input_tokens", "prompt_tokens", "promptTokenCount"])
            .or(self.meta.input_tokens);
        self.meta.output_tokens =
            count(&["output_tokens", "completion_tokens", "candidatesTokenCount"])
                .or(self.meta.output_tokens);
        self.meta.total_tokens =
            count(&["total_tokens", "totalTokenCount"]).or(self.meta.total_tokens);
    }

    fn stop(&mut self, value: &Value) {
        if let Some(reason) = value.as_str().filter(|r| !r.is_empty()) {
            self.meta.finish_reason = reason.chars().take(128).collect();
        }
    }

    fn chat(&mut self, v: &Value) {
        self.metadata(v);
        for (n, choice) in items(&v["choices"]).enumerate() {
            let i = choice["index"].as_u64().unwrap_or(n as u64);
            let delta = self.meta.streaming && choice["delta"].is_object();
            let msg = &choice[if delta { "delta" } else { "message" }];
            self.put((i, 0), Text, string(&msg["content"]), delta);
            self.put((i, 0), Text, string(&msg["refusal"]), delta);
            for (j, p) in items(&msg["content"]).enumerate() {
                self.put((i, j as u64), Text, string(&p["text"]), delta);
            }
            let reasoning = msg["reasoning_content"]
                .as_str()
                .unwrap_or_else(|| string(&msg["reasoning"]));
            self.put((i, 0), Reasoning, reasoning, delta);
            for (n, call) in items(&msg["tool_calls"]).enumerate() {
                let key = (i, call["index"].as_u64().unwrap_or(n as u64));
                self.put(key, Name, string(&call["function"]["name"]), delta);
                self.put(key, Args, string(&call["function"]["arguments"]), delta);
            }
            self.put((i, 0), Name, string(&msg["function_call"]["name"]), delta);
            self.put(
                (i, 0),
                Args,
                string(&msg["function_call"]["arguments"]),
                delta,
            );
            self.stop(&choice["finish_reason"]);
        }
    }

    fn responses(&mut self, kind: &str, v: &Value) {
        let i = v["output_index"].as_u64().unwrap_or(0);
        let j = v["content_index"]
            .as_u64()
            .or_else(|| v["summary_index"].as_u64())
            .unwrap_or(0);
        let key = (i, j);
        match kind {
            ""
            | "response.created"
            | "response.in_progress"
            | "response.queued"
            | "response.completed"
            | "response.failed"
            | "response.incomplete"
            | "response.cancelled" => {
                let doc = if v["response"].is_object() {
                    &v["response"]
                } else {
                    v
                };
                self.metadata(doc);
                let has_text = items(&doc["output"]).any(|item| {
                    item["type"] == "message"
                        && items(&item["content"]).any(|part| {
                            (part["type"] == "output_text" && !string(&part["text"]).is_empty())
                                || (part["type"] == "refusal"
                                    && !string(&part["refusal"]).is_empty())
                        })
                });
                if kind == "response.completed"
                    && (has_text || !string(&doc["output_text"]).is_empty())
                {
                    self.clear_text();
                }
                for (n, item) in items(&doc["output"]).enumerate() {
                    self.response_item(n as u64, item);
                }
                if !has_text {
                    self.put((0, 0), Text, string(&doc["output_text"]), false);
                }
                let status = doc["status"]
                    .as_str()
                    .unwrap_or_else(|| kind.strip_prefix("response.").unwrap_or_default());
                if matches!(status, "failed" | "cancelled") || !doc["error"].is_null() {
                    self.stop(&doc["status"]);
                    self.service_error(doc);
                } else if status == "incomplete" {
                    self.stop(&doc["incomplete_details"]["reason"]);
                    self.fail("模型返回未完成的响应");
                } else if status == "completed" {
                    self.meta.complete = self.meta.error.is_empty();
                    self.meta.finish_reason = "completed".into();
                } else if !status.is_empty() {
                    self.meta.complete = false;
                    self.stop(&doc["status"]);
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                self.put(key, Text, string(&v["delta"]), true)
            }
            "response.output_text.done" => self.put(key, Text, string(&v["text"]), false),
            "response.refusal.done" => self.put(key, Text, string(&v["refusal"]), false),
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                self.put(key, Reasoning, string(&v["delta"]), true)
            }
            "response.reasoning_summary_text.done" | "response.reasoning_text.done" => {
                self.put(key, Reasoning, string(&v["text"]), false)
            }
            "response.content_part.done" | "response.reasoning_summary_part.done" => {
                self.response_part(key, &v["part"])
            }
            "response.output_item.added" | "response.output_item.done" => {
                self.response_item(i, &v["item"])
            }
            "response.function_call_arguments.delta" | "response.custom_tool_call_input.delta" => {
                self.put(key, Args, string(&v["delta"]), true)
            }
            "response.function_call_arguments.done" | "response.custom_tool_call_input.done" => {
                self.put(key, Name, string(&v["name"]), false);
                self.put(
                    key,
                    Args,
                    v["arguments"]
                        .as_str()
                        .unwrap_or_else(|| string(&v["input"])),
                    false,
                );
            }
            _ => {}
        }
    }

    fn response_item(&mut self, i: u64, v: &Value) {
        match string(&v["type"]) {
            "message" | "reasoning" => {
                for (j, p) in items(&v["content"]).chain(items(&v["summary"])).enumerate() {
                    self.response_part((i, j as u64), p);
                }
            }
            "function_call" | "custom_tool_call" => {
                self.put((i, 0), Name, string(&v["name"]), false);
                self.put(
                    (i, 0),
                    Args,
                    v["arguments"]
                        .as_str()
                        .unwrap_or_else(|| string(&v["input"])),
                    false,
                );
            }
            _ => {}
        }
    }

    fn response_part(&mut self, key: (u64, u64), v: &Value) {
        match string(&v["type"]) {
            "output_text" => self.put(key, Text, string(&v["text"]), false),
            "refusal" => self.put(key, Text, string(&v["refusal"]), false),
            "summary_text" | "reasoning_text" => {
                self.put(key, Reasoning, string(&v["text"]), false)
            }
            _ => {}
        }
    }

    fn anthropic(&mut self, kind: &str, v: &Value) {
        let i = v["index"].as_u64().unwrap_or(0);
        match kind {
            "" | "message_start" => {
                let msg = if kind.is_empty() { v } else { &v["message"] };
                self.metadata(msg);
                for (n, block) in items(&msg["content"]).enumerate() {
                    self.anthropic_block(n as u64, block);
                }
                self.stop(&msg["stop_reason"]);
            }
            "content_block_start" => self.anthropic_block(i, &v["content_block"]),
            "content_block_delta" => {
                let d = &v["delta"];
                match string(&d["type"]) {
                    "text_delta" => self.put((i, 0), Text, string(&d["text"]), true),
                    "thinking_delta" => self.put((i, 0), Reasoning, string(&d["thinking"]), true),
                    "input_json_delta" => self.put((i, 0), Args, string(&d["partial_json"]), true),
                    _ => {}
                }
            }
            "message_delta" => {
                self.metadata(v);
                self.stop(&v["delta"]["stop_reason"]);
            }
            "message_stop" => self.meta.complete = true,
            _ => {}
        }
    }

    fn anthropic_block(&mut self, i: u64, block: &Value) {
        match string(&block["type"]) {
            "text" => self.put((i, 0), Text, string(&block["text"]), self.meta.streaming),
            "thinking" => self.put((i, 0), Reasoning, string(&block["thinking"]), false),
            "tool_use" | "server_tool_use" => {
                self.put((i, 0), Name, string(&block["name"]), false);
                if block["input"]
                    .as_object()
                    .is_some_and(|obj| !obj.is_empty())
                {
                    self.put((i, 0), Args, &block["input"].to_string(), false);
                }
            }
            _ => {}
        }
    }

    fn gemini(&mut self, v: &Value) {
        self.metadata(v);
        for (n, c) in items(&v["candidates"]).enumerate() {
            let i = c["index"].as_u64().unwrap_or(n as u64);
            for (j, p) in items(&c["content"]["parts"]).enumerate() {
                let kind = if p["thought"] == true {
                    Reasoning
                } else {
                    Text
                };
                self.put((i, 0), kind, string(&p["text"]), true);
                if let Some(call) = p.get("functionCall") {
                    self.put((i, j as u64), Name, string(&call["name"]), false);
                    self.put((i, j as u64), Args, &call["args"].to_string(), false);
                }
            }
            self.stop(&c["finishReason"]);
        }
    }
}
