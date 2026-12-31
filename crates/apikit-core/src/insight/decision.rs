//! Decision previews are opt-in by response shape. A model's prose, suggested
//! tool arguments and candidate rankings alone never constitute a decision.

use super::{Candidate, Decision, clean, display, parse_json};
use serde_json::Value;

mod systemone;

const MAX_CANDIDATES: usize = 16;

fn field<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .filter_map(|key| v.get(key))
        .find(|x| !x.is_null() && x.as_str().is_none_or(|s| !s.trim().is_empty()))
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}

fn scalar(v: &Value) -> bool {
    v.is_string() || v.is_boolean() || v.is_number()
}

fn candidates(v: &Value, truncated: &mut bool) -> Vec<Candidate> {
    let mut out = Vec::new();
    if let Some(items) = v.as_array() {
        *truncated |= items.len() > MAX_CANDIDATES;
        for item in items.iter().take(MAX_CANDIDATES) {
            let label = field(item, &["label", "name", "action", "value", "id"]).unwrap_or(item);
            if scalar(label) {
                let label = display(label, 256, truncated);
                if !label.trim().is_empty() {
                    out.push(Candidate {
                        label,
                        score: field(item, &["score", "confidence", "probability"])
                            .and_then(number),
                    });
                }
            }
        }
    } else if let Some(scores) = v.as_object() {
        *truncated |= scores.len() > MAX_CANDIDATES;
        for (label, score) in scores.iter().take(MAX_CANDIDATES) {
            if let Some(score) = number(score) {
                out.push(Candidate {
                    label: clean(label, 256, truncated),
                    score: Some(score),
                });
            }
        }
    }
    out
}

fn systemone_marker(v: &Value) -> bool {
    ["protocol", "object", "type", "model", "provider"]
        .into_iter()
        .filter_map(|k| v[k].as_str())
        .any(|s| {
            s.eq_ignore_ascii_case("systemone") || s.eq_ignore_ascii_case("systemone.decision")
        })
}

fn ready(v: &Value) -> bool {
    v.is_object()
        && (v["error"].is_null() || v["error"] == false)
        && v["refusal"].is_null()
        && v["incomplete_details"].is_null()
        && v["truncated"] != true
        && v["complete"] != false
        && !matches!(v["type"].as_str(), Some("refusal" | "error"))
        && !matches!(
            v["status"].as_str(),
            Some(
                "incomplete"
                    | "in_progress"
                    | "queued"
                    | "failed"
                    | "cancelled"
                    | "refused"
                    | "error"
            )
        )
}

fn extract(
    v: &Value,
    protocol: &str,
    marked: bool,
    depth: u8,
    truncated: &mut bool,
) -> Option<Decision> {
    if depth > 3 || !ready(v) {
        return None;
    }
    if let Some(decision) = systemone::parse(v, truncated) {
        return Some(decision);
    }
    let protocol = if systemone_marker(v) {
        "systemone"
    } else {
        protocol
    };
    let decision = field(
        v,
        &[
            "decision",
            "verdict",
            "final_decision",
            "decision_result",
            "selected_action",
        ],
    );
    let inner = decision.filter(|d| d.is_object());
    if inner.is_some_and(|d| !ready(d)) {
        return None;
    }
    let get = |keys: &[&str]| {
        inner
            .and_then(|d| field(d, keys))
            .or_else(|| field(v, keys))
    };
    let action = get(&["action", "actions", "next_action"]);
    let reason = get(&[
        "reason",
        "decision_reason",
        "rationale",
        "explanation",
        "reasons",
    ]);
    let confidence = get(&["confidence", "probability", "score"]).and_then(number);
    let options = get(&[
        "candidates",
        "alternatives",
        "scores",
        "probabilities",
        "choices",
        "options",
    ]);
    let marked = marked
        || decision.is_some()
        || protocol == "systemone"
        || v["type"] == "decision"
        || v["object"] == "decision"
        || v["decision_reason"].is_string();
    // Without an explicit discriminator, require a selected label/action,
    // confidence and supporting detail. Never select the largest score.
    if marked || (confidence.is_some() && (reason.is_some() || options.is_some())) {
        let label = [
            decision,
            get(&["label", "selected", "choice", "outcome"]),
            get(&["result", "value"]).filter(|_| marked),
            action,
            action.and_then(|a| field(a, &["name", "type"])),
        ]
        .into_iter()
        .flatten()
        .find(|x| scalar(x));
        if let Some(label) = label {
            return Some(Decision {
                protocol: protocol.into(),
                label: display(label, 256, truncated),
                reason: reason
                    .map(|x| display(x, 4096, truncated))
                    .unwrap_or_default(),
                action: action
                    .map(|x| display(x, 4096, truncated))
                    .unwrap_or_default(),
                confidence,
                candidates: options
                    .map(|x| candidates(x, truncated))
                    .unwrap_or_default(),
                ..Default::default()
            });
        }
    }
    ["systemone", "data", "result", "output"]
        .into_iter()
        .find_map(|key| {
            let child = v.get(key)?;
            let protocol = if key == "systemone" {
                "systemone"
            } else {
                protocol
            };
            extract(child, protocol, marked, depth + 1, truncated)
        })
}

fn structured(v: &Value, protocol: &str, truncated: &mut bool) -> Option<Decision> {
    match v.as_str() {
        Some(text) => text_result(text, protocol, truncated),
        None => extract(v, protocol, false, 0, truncated),
    }
}

fn text_result(text: &str, protocol: &str, truncated: &mut bool) -> Option<Decision> {
    let text = text.trim();
    let json = if let Some(fenced) = text.strip_prefix("```") {
        let (language, body) = fenced.split_once('\n')?;
        if !language.trim().is_empty() && !language.trim().eq_ignore_ascii_case("json") {
            return None;
        }
        body.strip_suffix("```")?.trim()
    } else {
        text
    };
    if !json.starts_with('{') || !json.ends_with('}') {
        return None;
    }
    extract(&parse_json(json)?, protocol, false, 0, truncated)
}

pub(super) fn parse_text(text: &str, truncated: &mut bool) -> Option<Decision> {
    text_result(text, "JSON", truncated)
}

pub(super) fn parse(doc: &Value, truncated: &mut bool) -> Option<Decision> {
    let v = if doc["type"] == "response.completed" {
        &doc["response"]
    } else {
        doc
    };
    if !ready(v) {
        return None;
    }
    if let Some(choices) = v["choices"].as_array()
        && (v["object"] == "chat.completion"
            || choices.first().is_some_and(|c| c["message"].is_object()))
    {
        // Several choices do not imply a winner. Avoid combining alternatives.
        let [choice] = choices.as_slice() else {
            return None;
        };
        let message = &choice["message"];
        if !ready(message)
            || !matches!(message["role"].as_str(), None | Some("assistant"))
            || !matches!(choice["finish_reason"].as_str(), None | Some("stop"))
        {
            return None;
        }
        let protocol = if systemone_marker(v) {
            "systemone"
        } else {
            "Chat Completions"
        };
        return structured(field(message, &["parsed", "content"])?, protocol, truncated);
    }
    if v["object"] == "response"
        || v["output_text"].is_string()
        || v["output_parsed"].is_object()
        || v["output"]
            .as_array()
            .is_some_and(|a| a.iter().any(|i| i["type"] == "message"))
    {
        let protocol = if systemone_marker(v) {
            "systemone"
        } else {
            "Responses"
        };
        let mut direct = field(v, &["output_parsed", "output_text"]);
        for item in v["output"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "message" && item["phase"] != "commentary")
        {
            if !ready(item) || !matches!(item["role"].as_str(), None | Some("assistant")) {
                return None;
            }
            for part in item["content"].as_array().into_iter().flatten() {
                if part["type"] == "refusal" {
                    return None;
                }
                if part["type"] == "output_text" {
                    direct = direct.or_else(|| field(part, &["parsed", "text"]));
                }
            }
        }
        return structured(direct?, protocol, truncated);
    }
    extract(v, "JSON", false, 0, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preserves_reported_candidates_and_actions_without_choosing_a_winner() {
        let v = json!({
            "decision": "review", "reason": "check address", "confidence": 0.0,
            "actions": [{"name":"review", "api_key":"private-value"}],
            "candidates": [{"label":"allow","score":91},{"label":"review","score":"-1"}, "block"]
        });
        let result = parse(&v, &mut false).unwrap();
        assert_eq!(result.label, "review");
        assert_eq!(result.confidence, Some(0.0));
        assert_eq!(result.reason, "check address");
        assert!(result.action.contains("review"));
        assert!(!result.action.contains("private-value"));
        assert_eq!(result.candidates[0].score, Some(91.0));
        assert_eq!(result.candidates[1].score, Some(-1.0));
        assert_eq!(result.candidates[2].score, None);
    }

    #[test]
    fn nested_systemone_marker_and_decision_fields() {
        let v = json!({"protocol":"SystemOne", "data":{"result":{
            "decision":{"label":"pass","score":"NaN"},
            "action":"route", "scores":{"pass":0.8,"review":0.2}
        }}});
        let result = parse(&v, &mut false).unwrap();
        assert_eq!(result.protocol, "systemone");
        assert_eq!(result.label, "pass");
        assert_eq!(result.action, "route");
        assert_eq!(result.confidence, None);
        assert_eq!(result.candidates.len(), 2);
        assert!(result.reason.is_empty());
        let v = json!({"systemone":{"result":false}});
        assert_eq!(parse(&v, &mut false).unwrap().label, "false");
        let v = json!({"type":"decision","result":{"label":"x","choices":["x","y"]}});
        assert_eq!(parse(&v, &mut false).unwrap().candidates.len(), 2);
    }

    #[test]
    fn supports_structured_output_envelopes_and_complete_json_fences() {
        let v = json!({"decision":"保留"});
        let text = format!("```json\n{v}\n```");
        let chat = json!({"choices":[{"message":{"content":text},"finish_reason":"stop"}]});
        let response = json!({"object":"response", "output":[
            {"type":"function_call","arguments":"{}"},
            {"type":"message","content":[{"type":"output_text","text":v.to_string()}]}
        ]});
        for doc in [
            chat,
            response,
            json!({"output_parsed":v}),
            json!({"choices":[{"message":{"parsed":v}}]}),
        ] {
            assert_eq!(parse(&doc, &mut false).unwrap().label, "保留");
        }
        assert!(parse_text(&format!("example: {text}"), &mut false).is_none());
        assert!(parse_text(&format!("{text} trailing"), &mut false).is_none());
        assert!(parse_text(r#"{"decision":"review""#, &mut false).is_none());
    }

    #[test]
    fn ignores_unrelated_incomplete_or_refused_outputs() {
        let decision = json!({"decision":"allow"});
        for doc in [
            json!({"action":"save", "result":"ok", "reason":"success"}),
            json!({"candidates":[{"label":"first", "score":1}]}),
            json!({"model":"systemone", "usage":{"total_tokens":17}}),
            json!({"choices":[{"message":{"parsed":decision,"refusal":"no"}}]}),
            json!({"choices":[{"message":{"parsed":decision},"finish_reason":"length"}]}),
            json!({"status":"incomplete","output_parsed":decision}),
            json!({"type":"decision","truncated":true,"label":"early"}),
            json!({"output":[{"type":"message","content":[{"type":"refusal"}]}],"output_parsed":decision}),
            json!({"output":[{"type":"function_call","arguments":decision.to_string()}]}),
        ] {
            assert_eq!(parse(&doc, &mut false), None, "{doc}");
        }
    }

    #[test]
    fn bounded_preview_is_utf8_safe() {
        let mut truncated = false;
        let doc = json!({"decision":"看".repeat(400),"reason":"文".repeat(2000), "candidates":vec!["x";17]});
        let result = parse(&doc, &mut truncated).unwrap();
        assert!(truncated);
        assert_eq!(result.candidates.len(), 16);
        assert!(result.label.len() <= 256 && result.reason.len() <= 4096);
    }
}
