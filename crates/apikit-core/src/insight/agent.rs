//! Merge tool calls by provider IDs, with sparse stream indices as a fallback.
//! "done" snapshots replace deltas. A tool result is evidence of output, not
//! proof of success, so never infer a status from its mere presence.

use super::{Step, Value, clean, preview};

const MAX_STEPS: usize = 64;

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn field<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter()
        .find_map(|k| v.get(k).filter(|v| !v.is_null()))
        .unwrap_or(&Value::Null)
}

#[derive(PartialEq)]
enum Index {
    Response(u64),
    Chat(u64, u64),
    Block(u64),
    Run(String, u64),
}

struct Slot {
    index: Index,
    item_id: String,
    step: Step,
    truncated: bool,
}

fn put(dest: &mut String, data: &str, append: bool, limit: usize, truncated: &mut bool) {
    if data.is_empty() {
        return;
    }
    if !append {
        dest.clear();
    }
    dest.push_str(preview::prefix(data, limit - dest.len(), truncated));
}

impl Slot {
    fn name(&mut self, name: &Value, delta: bool) {
        put(
            &mut self.step.name,
            string(name),
            delta,
            256,
            &mut self.truncated,
        );
    }

    fn status(&mut self, status: &str) {
        put(
            &mut self.step.status,
            status,
            false,
            64,
            &mut self.truncated,
        );
    }

    fn input(&mut self, value: &Value, delta: bool) {
        put(
            &mut self.step.input,
            &preview::raw(value),
            delta,
            preview::BODY,
            &mut self.truncated,
        );
    }

    fn output(&mut self, value: &Value, delta: bool) {
        put(
            &mut self.step.output,
            &preview::raw(value),
            delta,
            preview::BODY,
            &mut self.truncated,
        );
    }

    fn finish(mut self, truncated: &mut bool) -> Step {
        *truncated |= self.truncated;
        let s = &mut self.step;
        s.name = clean(&s.name, 256, truncated);
        s.id = clean(&s.id, 256, truncated);
        s.status = clean(&s.status, 64, truncated);
        s.input = preview::text(&s.input, preview::BODY, truncated);
        s.output = preview::text(&s.output, preview::BODY, truncated);
        self.step
    }
}

#[derive(Default)]
pub(super) struct Trace {
    slots: Vec<Slot>,
    origin: Option<(usize, u64)>,
    truncated: bool,
}

impl Trace {
    pub(super) fn finish(self, truncated: &mut bool) -> Vec<Step> {
        *truncated |= self.truncated;
        self.slots
            .into_iter()
            .map(|slot| slot.finish(truncated))
            .collect()
    }

    fn slot(
        &mut self,
        index: Index,
        kind: &str,
        item_id: &str,
        call_id: &str,
    ) -> Option<&mut Slot> {
        // An output can have a different item ID/index but the same call ID.
        let id = if call_id.is_empty() { item_id } else { call_id };
        let known = self
            .slots
            .iter()
            .position(|slot| {
                (!id.is_empty() && slot.step.id == id)
                    || (!item_id.is_empty() && slot.item_id == item_id)
            })
            .or_else(|| {
                self.slots.iter().position(|slot| {
                    slot.index == index
                        && (item_id.is_empty() || slot.item_id.is_empty())
                        && (call_id.is_empty() || slot.step.id.is_empty())
                })
            });
        let slot = if let Some(i) = known {
            &mut self.slots[i]
        } else {
            if self.slots.len() >= MAX_STEPS {
                self.truncated = true;
                return None;
            }
            self.slots.push(Slot {
                index,
                item_id: String::new(),
                step: Step {
                    elapsed_ms: self.origin.map(|(_, ms)| ms),
                    event_seq: self.origin.map(|(seq, _)| seq),
                    kind: kind.into(),
                    ..Default::default()
                },
                truncated: false,
            });
            self.slots.last_mut()?
        };
        if slot.step.id.is_empty() || !call_id.is_empty() {
            put(&mut slot.step.id, id, false, 256, &mut slot.truncated);
        }
        if !is_result(kind) {
            put(&mut slot.item_id, item_id, false, 256, &mut slot.truncated);
            slot.step.kind = kind.into();
        }
        Some(slot)
    }

    pub(super) fn push(&mut self, kind: &str, v: &Value, origin: Option<(usize, u64)>) {
        self.origin = origin;
        if !v.is_object() {
            return;
        }
        let index = v["output_index"].as_u64().unwrap_or_default();
        match kind {
            "run_item_stream_event" => {
                self.response_item(self.slots.len() as u64, &v["item"]["raw_item"]);
            }
            "response.output_item.added" | "response.output_item.done" => {
                self.response_item(index, &v["item"]);
            }
            "response.completed"
            | "response.incomplete"
            | "response.failed"
            | "response.cancelled" => {
                self.responses(&v["response"]);
            }
            k if k.starts_with("response.") => self.response_delta(k, index, v),
            "content_block_start" => {
                self.block(v["index"].as_u64().unwrap_or(0), &v["content_block"]);
            }
            "content_block_delta" if v["delta"]["type"] == "input_json_delta" => {
                let index = Index::Block(v["index"].as_u64().unwrap_or(0));
                if let Some(slot) = self.slots.iter_mut().find(|s| s.index == index) {
                    if slot.step.input == "{}" {
                        slot.step.input.clear();
                    }
                    slot.input(&v["delta"]["partial_json"], true);
                }
            }
            _ => {
                self.responses(v);
                self.chat(v);
                if v["type"] == "message" && v["role"] == "assistant" {
                    for (i, block) in items(&v["content"]).enumerate() {
                        self.block(i as u64, block);
                    }
                }
                if v["object"] == "list" {
                    for item in items(&v["data"]) {
                        match string(&item["object"]) {
                            "thread.run.step" => self.run(item, false),
                            "thread.run" => self.required_action(item),
                            _ => {}
                        }
                    }
                } else if v["object"] == "thread.run" || kind == "thread.run.requires_action" {
                    self.required_action(v);
                } else if v["object"] == "thread.run.step"
                    || v["object"] == "thread.run.step.delta"
                    || kind.starts_with("thread.run.step.")
                {
                    self.run(
                        v,
                        kind == "thread.run.step.delta" || v["object"] == "thread.run.step.delta",
                    );
                }
            }
        }
    }

    fn required_action(&mut self, v: &Value) {
        let pending = &v["required_action"];
        if pending["type"] == "submit_tool_outputs" {
            self.run_calls(v, &pending["submit_tool_outputs"]["tool_calls"], false);
        }
    }

    fn responses(&mut self, v: &Value) {
        for (index, item) in items(&v["output"]).enumerate() {
            self.response_item(index as u64, item);
        }
    }

    fn response_item(&mut self, index: u64, item: &Value) {
        let kind = string(&item["type"]);
        if !matches!(
            kind,
            "function_call"
                | "function_call_output"
                | "custom_tool_call"
                | "custom_tool_call_output"
                | "web_search_call"
                | "file_search_call"
                | "code_interpreter_call"
                | "mcp_call"
                | "mcp_list_tools"
                | "mcp_approval_request"
                | "mcp_approval_response"
                | "computer_call"
                | "computer_call_output"
                | "shell_call"
                | "shell_call_output"
                | "local_shell_call"
                | "local_shell_call_output"
                | "apply_patch_call"
                | "apply_patch_call_output"
                | "tool_search_call"
                | "tool_search_output"
        ) {
            return;
        }
        let id = string(&item["id"]);
        let call = string(field(item, &["call_id", "approval_request_id"]));
        let Some(slot) = self.slot(Index::Response(index), kind, id, call) else {
            return;
        };
        slot.status(string(&item["status"]));
        if !is_result(kind) {
            slot.name(field(item, &["name", "server_label"]), false);
            slot.input(
                field(
                    item,
                    &[
                        "arguments",
                        "input",
                        "action",
                        "actions",
                        "queries",
                        "code",
                        "operation",
                    ],
                ),
                false,
            );
        }
        slot.output(
            field(
                item,
                &["error", "output", "outputs", "results", "tools", "approve"],
            ),
            false,
        );
    }

    fn response_delta(&mut self, kind: &str, index: u64, v: &Value) {
        let Some((event, state)) = kind.rsplit_once('.') else {
            return;
        };
        let (kind, key) = match event {
            "response.function_call_arguments" => ("function_call", "arguments"),
            "response.custom_tool_call_input" => ("custom_tool_call", "input"),
            "response.mcp_call_arguments" => ("mcp_call", "arguments"),
            "response.code_interpreter_call_code" => ("code_interpreter_call", "code"),
            "response.mcp_call" => ("mcp_call", ""),
            "response.mcp_list_tools" => ("mcp_list_tools", ""),
            "response.file_search_call" => ("file_search_call", ""),
            "response.web_search_call" => ("web_search_call", ""),
            "response.code_interpreter_call" => ("code_interpreter_call", ""),
            _ => return,
        };
        let Some(slot) = self.slot(Index::Response(index), kind, string(&v["item_id"]), "") else {
            return;
        };
        if key.is_empty() {
            slot.status(state);
        } else if state == "delta" {
            slot.input(&v["delta"], true);
        } else if state == "done" {
            slot.input(&v[key], false);
            slot.name(&v["name"], false);
        }
    }

    fn block(&mut self, index: u64, block: &Value) {
        let kind = string(&block["type"]);
        let id = string(&block["id"]);
        let call = string(&block["tool_use_id"]);
        if matches!(kind, "tool_use" | "server_tool_use" | "mcp_tool_use") {
            if let Some(slot) = self.slot(Index::Block(index), kind, id, "") {
                slot.name(&block["name"], false);
                slot.input(&block["input"], false);
            }
        } else if !call.is_empty()
            && kind.ends_with("tool_result")
            && kind.len() <= 64
            && let Some(slot) = self.slot(Index::Block(index), kind, id, call)
        {
            slot.output(&block["content"], false);
            if block["is_error"] == true {
                slot.status("error");
            }
        }
    }

    fn chat(&mut self, v: &Value) {
        for (i, choice) in items(&v["choices"]).enumerate() {
            let i = choice["index"].as_u64().unwrap_or(i as u64);
            let delta = choice["delta"].is_object();
            let msg = &choice[if delta { "delta" } else { "message" }];
            let legacy = &msg["function_call"];
            if legacy.is_object()
                && let Some(slot) = self.slot(Index::Chat(i, 0), "function_call", "", "")
            {
                slot.name(&legacy["name"], delta);
                slot.input(&legacy["arguments"], delta);
            }
            for (j, call) in items(&msg["tool_calls"]).enumerate() {
                let index = Index::Chat(i, call["index"].as_u64().unwrap_or(j as u64));
                let (kind, tool) = if call["custom"].is_object() {
                    ("custom_tool_call", &call["custom"])
                } else if call["function"].is_object() {
                    ("function_call", &call["function"])
                } else {
                    continue;
                };
                if let Some(slot) = self.slot(index, kind, string(&call["id"]), "") {
                    slot.name(&tool["name"], delta);
                    slot.input(field(tool, &["arguments", "input"]), delta);
                    slot.output(&tool["output"], delta);
                }
            }
        }
    }

    fn run(&mut self, v: &Value, delta: bool) {
        let id = string(&v["id"]);
        let details = if delta {
            &v["delta"]["step_details"]
        } else {
            &v["step_details"]
        };
        let status = string(&v["status"]);
        let key = |i| Index::Run(id[..id.floor_char_boundary(256)].into(), i);
        if details["type"] == "message_creation"
            && let Some(slot) = self.slot(key(0), "message_creation", id, "")
        {
            slot.status(status);
            slot.output(&details["message_creation"]["message_id"], false);
        }
        self.run_calls(v, &details["tool_calls"], delta);
    }

    fn run_calls(&mut self, v: &Value, calls: &Value, delta: bool) {
        let id = string(&v["id"]);
        for (i, call) in items(calls).enumerate() {
            let index = Index::Run(
                id[..id.floor_char_boundary(256)].into(),
                call["index"].as_u64().unwrap_or(i as u64),
            );
            let kind = match string(&call["type"]) {
                "code_interpreter" => "code_interpreter_call",
                "file_search" => "file_search_call",
                "function" => "function_call",
                _ if delta => match self
                    .slots
                    .iter()
                    .find(|s| s.index == index)
                    .map(|s| s.step.kind.as_str())
                {
                    Some("code_interpreter_call") => "code_interpreter_call",
                    Some("file_search_call") => "file_search_call",
                    Some("function_call") => "function_call",
                    _ => continue,
                },
                _ => continue,
            };
            let Some(slot) = self.slot(index, kind, string(&call["id"]), "") else {
                continue;
            };
            slot.status(string(&v["status"]));
            let tool = &call[kind.trim_end_matches("_call")];
            slot.name(&tool["name"], delta);
            slot.input(field(tool, &["arguments", "input"]), delta);
            slot.output(field(tool, &["output", "outputs", "results"]), delta);
        }
    }
}

fn is_result(kind: &str) -> bool {
    kind.ends_with("_output") || kind.ends_with("tool_result") || kind == "mcp_approval_response"
}
