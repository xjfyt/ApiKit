//! Display-only tool traces and decision summaries derived from HTTP responses.
//! No tools, links or model calls are resolved. Raw responses remain unchanged.

use crate::Response;
use serde_json::Value;

mod agent;
mod decision;
mod preview;
#[cfg(test)]
mod tests;

use preview::{clean, display};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Insight {
    pub steps: Vec<Step>,
    pub decision: Option<Decision>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub input: String,
    pub output: String,
    /// Elapsed request time at the first observed event, never a duration.
    pub elapsed_ms: Option<u64>,
    /// First matching SSE sequence. Timestamps can be shared by several frames.
    pub event_seq: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decision {
    pub label: String,
    pub reason: String,
    pub action: String,
    pub confidence: Option<f64>,
    pub candidates: Vec<Candidate>,
    pub protocol: String,
    pub model: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub answers: Vec<Answer>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub confidence: Option<f64>,
    pub candidates: Vec<Candidate>,
    /// Noul's probability of true is independent of a model's confidence.
    pub probability: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candidate {
    pub label: String,
    pub score: Option<f64>,
}

fn parse_json(text: &str) -> Option<Value> {
    if text.len() > 1024 * 1024 {
        return None;
    }
    let json = text.trim_start_matches('\u{feff}').trim_start();
    if !json.starts_with(['{', '[']) {
        return None;
    }
    crate::llm::parse(json.as_bytes(), false)
}

fn refused(kind: &str, doc: &Value) -> bool {
    let rejection = |v: &Value| {
        v["content"]
            .as_array()
            .is_some_and(|parts| parts.iter().any(|p| p["type"] == "refusal"))
    };
    kind.starts_with("response.refusal.")
        || doc["part"]["type"] == "refusal"
        || rejection(&doc["item"])
        || doc["response"]["output"]
            .as_array()
            .is_some_and(|items| items.iter().any(rejection))
        || doc["choices"].as_array().is_some_and(|choices| {
            choices
                .iter()
                .any(|c| !c["delta"]["refusal"].is_null() || !c["message"]["refusal"].is_null())
        })
}

// Some gateways serialize the OpenAI Agents SDK's RawResponsesStreamEvent.
// Interpret only the explicitly tagged wrapper, never arbitrary "data" keys.
fn unpack(doc: &Value) -> &Value {
    if doc["type"] == "raw_response_event" && doc["data"]["type"].is_string() {
        &doc["data"]
    } else {
        doc
    }
}

/// Called on the I/O worker, once per coalesced preview or final response.
/// Skip high-volume text and media deltas. The model decoder already preserves
/// ordered, deduplicated text across events, even if the SSE log rolled over.
pub fn inspect(res: &Response) -> Option<Insight> {
    let mut trace = agent::Trace::default();
    let mut decision = None;
    let mut truncated = res.stream.dropped > 0;
    let mut rejected = false;
    if res.stream.is_empty() {
        if let Some(doc) = parse_json(&res.body) {
            let doc = unpack(&doc);
            decision = decision::parse(doc, &mut truncated);
            trace.push(doc["type"].as_str().unwrap_or_default(), doc, None);
        }
    } else {
        for frame in &res.stream.events {
            if frame.truncated || frame.data.len() > 1024 * 1024 {
                truncated = true;
                continue;
            }
            let name = frame.name.as_str();
            if matches!(
                name,
                "heartbeat"
                    | "done"
                    | "ping"
                    | "response.output_text.delta"
                    | "response.reasoning_summary_text.delta"
                    | "response.reasoning_text.delta"
                    | "response.image_generation_call.partial_image"
            ) || (name == "content_block_delta" && !frame.data.contains("partial_json"))
                || (name == "message"
                    && frame.data.contains("\"choices\"")
                    && !frame.data.contains("tool_calls")
                    && !frame.data.contains("function_call")
                    && !frame.data.contains("refusal")
                    && !frame.data.contains("\"message\""))
            {
                continue;
            }
            let Some(doc) = parse_json(&frame.data) else {
                continue;
            };
            let doc = unpack(&doc);
            let kind = doc["type"].as_str().unwrap_or(name);
            rejected |= refused(kind, doc);
            trace.push(kind, doc, Some((frame.seq, frame.elapsed_ms)));
            if kind == "response.completed" {
                decision = decision::parse(&doc["response"], &mut truncated);
            } else if !kind.starts_with("response.")
                && !kind.starts_with("thread.")
                && !kind.starts_with("content_block_")
                && doc["choices"][0]["delta"].is_null()
                && let Some(found) = decision::parse(doc, &mut truncated)
            {
                decision = Some(found);
            }
        }
    }
    // The text pane intentionally includes refusals. Never reinterpret a
    // refusal or a torn transport as an affirmative structured answer.
    if rejected || !res.error.is_empty() || res.llm.as_ref().is_some_and(|o| !o.error.is_empty()) {
        decision = None;
    } else if decision.is_none()
        && let Some(llm) = &res.llm
        && llm.streaming
        && llm.complete
        && !matches!(
            llm.finish_reason.as_str(),
            "length" | "content_filter" | "max_tokens" | "refusal" | "incomplete"
        )
        && let Some(mut found) = decision::parse_text(&llm.text, &mut truncated)
    {
        if found.protocol == "JSON" && !llm.protocol.is_empty() {
            found.protocol = clean(&llm.protocol, 64, &mut truncated);
        }
        decision = Some(found);
    }
    let steps = trace.finish(&mut truncated);
    (!steps.is_empty() || decision.is_some()).then_some(Insight {
        steps,
        decision,
        truncated,
    })
}
