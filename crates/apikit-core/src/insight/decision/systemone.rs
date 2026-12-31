//! System One's native HTTP answers. See https://docs.system-one.dev/zh-CN/docs/api
//! Confidence belongs to a choice or score; Noul reports only P(true).

use super::{Candidate, Decision, MAX_CANDIDATES, Value, clean, display};
use crate::insight::Answer;

const MAX_ANSWERS: usize = 32;

pub(super) fn parse(v: &Value, truncated: &mut bool) -> Option<Decision> {
    let questions = v["answers"].as_object()?;
    let mut limited = questions.len() > MAX_ANSWERS;
    let mut answers = Vec::new();
    for (id, value) in questions.iter().take(MAX_ANSWERS) {
        if let Some(answer) = answer(id, value, &mut limited) {
            answers.push(answer);
        } else {
            limited = true;
        }
    }
    if answers.is_empty() {
        return None;
    }
    *truncated |= limited;
    Some(Decision {
        protocol: "System One".into(),
        model: clean(v["model"].as_str().unwrap_or_default(), 256, truncated),
        input_tokens: v["usage"]["input_tokens"].as_u64(),
        output_tokens: v["usage"]["output_tokens"].as_u64(),
        answers,
        ..Default::default()
    })
}

fn probability(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| (0.0..=1.0).contains(n))
}

fn answer(id: &str, v: &Value, truncated: &mut bool) -> Option<Answer> {
    if id.trim().is_empty() || !super::ready(v) {
        return None;
    }
    let kind = v["type"].as_str()?;
    let mut out = Answer::default();
    match kind {
        "choice" | "score" => {
            let probabilities = v["probabilities"].as_object()?;
            out.confidence = Some(v["confidence"].as_f64()?);
            *truncated |= probabilities.len() > MAX_CANDIDATES;
            if kind == "choice" {
                let selected = v["choice"].as_str().filter(|s| !s.trim().is_empty())?;
                let selected_score = probability(probabilities.get(selected)?)?;
                out.label = clean(selected, 256, truncated);
                let mut included = false;
                for (name, p) in probabilities.iter().take(MAX_CANDIDATES) {
                    included |= name == selected;
                    out.candidates.push(Candidate {
                        label: clean(name, 256, truncated),
                        score: Some(probability(p)?),
                    });
                }
                // Keep the reported selection visible even on a long tail.
                if !included {
                    out.candidates.pop();
                    out.candidates.push(Candidate {
                        label: out.label.clone(),
                        score: Some(selected_score),
                    });
                }
            } else {
                let legend = v["legend"].as_object()?;
                if probabilities.len() < 2 {
                    return None;
                }
                out.label = v["score"].as_number()?.to_string();
                // Enumerate the ordinal scale in order, independent of JSON
                // field ordering, and never substitute its most likely bucket.
                for i in 0..probabilities.len().min(MAX_CANDIDATES) {
                    let index = i.to_string();
                    let description = display(legend.get(&index)?, 240, truncated);
                    out.candidates.push(Candidate {
                        label: if description.is_empty() {
                            index.clone()
                        } else {
                            format!("{index} · {description}")
                        },
                        score: Some(probability(probabilities.get(&index)?)?),
                    });
                }
            }
        }
        "noul" => {
            out.probability = Some(probability(&v["noul"])?);
            out.label = v["noul"].to_string();
        }
        _ => return None,
    }
    out.id = clean(id, 256, truncated);
    out.kind = kind.into();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use serde_json::json;

    #[test]
    fn native_answers_keep_statistics_separate_and_scores_fractional() {
        let v = json!({
            "model":"local",
            "answers":{
                "route":{"type":"choice","choice":"采购","confidence":0.72,
                         "probabilities":{"采购":0.86,"调拨":0.14}},
                "urgency":{"type":"score","score":1.600123,"confidence":0.5,
                           "probabilities":{"2":0.700123,"0":0.1,"1":0.199877},
                           "legend":{"0":"低","1":"中","2":"高"}},
                "shortage":{"type":"noul","noul":0.93}
            },
            "usage":{"input_tokens":124,"output_tokens":0}
        });
        let mut limited = false;
        let result = parse(&v, &mut limited).unwrap();
        assert!(!limited);
        assert_eq!(result.protocol, "System One");
        assert_eq!(result.model, "local");
        assert_eq!(result.input_tokens, Some(124));
        assert_eq!(result.output_tokens, Some(0));
        assert_eq!(result.answers.len(), 3);
        let route = &result.answers[0];
        assert_eq!(route.id, "route");
        assert_eq!(route.kind, "choice");
        assert_eq!(route.label, "采购");
        assert_eq!(route.confidence, Some(0.72));
        assert_eq!(route.candidates[0].score, Some(0.86));
        let score = &result.answers[1];
        assert_eq!(score.label, "1.600123");
        assert_eq!(score.candidates[0].label, "0 · 低");
        assert_eq!(score.candidates[2].score, Some(0.700123));
        let noul = &result.answers[2];
        assert_eq!(noul.probability, Some(0.93));
        assert_eq!(noul.label, "0.93");
        assert!(noul.confidence.is_none());
    }

    #[test]
    fn missing_model_and_unknown_usage_do_not_turn_into_defaults_or_estimates() {
        let doc = json!({"answers":{"x":{"type":"noul","noul":0}},"usage":{"input_tokens":null}});
        let result = parse(&doc, &mut false).unwrap();
        assert!(result.model.is_empty());
        assert_eq!(result.input_tokens, None);
        assert_eq!(result.output_tokens, None);
        assert_eq!(result.answers[0].probability, Some(0.0));
    }

    #[test]
    fn rejects_untyped_or_malformed_answers() {
        for value in [
            json!({"choice":"yes"}),
            json!({"type":"noul","noul":1.5}),
            json!({"type":"noul","noul":false}),
            json!({"type":"score","score":1.5}),
            json!({"type":"choice","choice":"x","probabilities":{"y":1},"confidence":1}),
        ] {
            assert!(parse(&json!({"answers":{"a":value}}), &mut false).is_none());
        }
    }

    #[test]
    fn bounds_questions_and_distributions_but_keeps_the_selected_choice() {
        let mut doc = json!({"answers":{"first":{"type":"choice","choice":"v19",
            "confidence":0.1, "probabilities":{}}}});
        for i in 0..20 {
            doc["answers"]["first"]["probabilities"][format!("v{i}")] = json!(0.05);
        }
        for i in 0..32 {
            doc["answers"][format!("q{i}")] = json!({"type":"noul","noul":1});
        }
        let mut limited = false;
        let result = parse(&doc, &mut limited).unwrap();
        assert!(limited);
        assert_eq!(result.answers.len(), 32);
        let candidates = &result.answers[0].candidates;
        assert_eq!(candidates.len(), 16);
        assert_eq!(candidates[15].label, "v19");
    }
}
