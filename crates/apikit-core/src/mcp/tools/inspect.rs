//! Read-only inspection. Project metadata is untrusted: construct summaries
//! from an allow-list instead of copying requests, schemas, or runner errors.
use super::{
    Access, MAX_SCENARIO_STEPS, Project, RUN_TIMEOUT_MS, Request, Result, Scenario, Value,
    guarded_url, json, runner, store, text,
};
use crate::{StepOptions, contract};
use std::collections::{BTreeMap, HashMap};

const MAX_FIELDS: usize = 128;
pub(super) const MAX_INPUT: usize = 256 * 1024;
type Models = BTreeMap<String, Value>;

pub(super) fn read(p: &Project, name: &str, args: &Value, access: &Access) -> Result<Value> {
    if name == "plan_scenario" {
        let scene = p
            .scenarios
            .iter()
            .find(|s| s.id == text(args, "scenario_id"))
            .ok_or("Unknown scenario ID.")?;
        return plan(p, scene, access);
    }
    let req = p
        .requests
        .iter()
        .find(|r| r.id == text(args, "request_id"))
        .ok_or("Unknown request ID.")?;
    if name == "get_request_contract" {
        return Ok(json!({
            "revision":p.revision,
            "validate_response":req.validate_response,
            "request":outline(&req.request_schema, &p.models),
            "response":outline(&req.schema, &p.models),
        }));
    }
    let schema = match text(args, "side") {
        "request" => &req.request_schema,
        "response" => &req.schema,
        _ => return Err("Choose request or response."),
    };
    if schema.trim().is_empty() {
        return Err("No saved schema on this side. Define it in ApiKit first.");
    }
    let example = text(args, "example");
    if example.len() > MAX_INPUT {
        return Err("Example exceeds 256 KiB.");
    }
    let verdict = contract::validate(schema, example, &p.models);
    // Never pass a diagnostic through, even for invalid definitions. Only
    // return a path which is already visible in the public outline.
    let field = verdict.as_ref().err().and_then(|err| {
        let path = err.split_once(" · ")?.0;
        let mut key = String::new();
        let mut rest = path;
        while let Some((prefix, tail)) = rest.split_once('[') {
            let (index, suffix) = tail.split_once(']')?;
            if index != "*" && index.parse::<usize>().is_err() {
                return None;
            }
            key.push_str(prefix);
            key.push_str("[*]");
            rest = suffix;
        }
        key.push_str(rest);
        let summary = outline(schema, &p.models);
        summary["fields"]
            .as_array()?
            .iter()
            .find(|f| f["path"] == key)
            .map(|f| f["path"].clone())
    });
    Ok(json!({"revision":p.revision, "valid":verdict.is_ok(), "field":field}))
}

fn public_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        && !key.eq_ignore_ascii_case("key")
        && !store::sensitive(key)
}

// Never expose literal titles, model names, defaults, enums, URLs or examples.
// The depth and visit limits apply to references even if all fields are hidden.
struct Outline<'a> {
    models: &'a Models,
    fields: Vec<Value>,
    partial: bool,
    visits: usize,
}

impl Outline<'_> {
    fn visit(&mut self, node: &Value, path: &str, required: bool, depth: usize) {
        if self.fields.len() >= MAX_FIELDS || depth > 16 || path.len() > 192 || self.visits >= 512 {
            self.partial = true;
            return;
        }
        self.visits += 1;
        if !node.is_object()
            || node["writeOnly"] == true
            || node["format"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("password"))
            || ["allOf", "oneOf", "anyOf", "not", "if", "then", "else"]
                .iter()
                .any(|k| node.get(k).is_some())
        {
            self.partial = true;
            return;
        }
        if let Some(reference) = node.get("$ref") {
            if node.as_object().unwrap().keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "$ref"
                        | "description"
                        | "title"
                        | "example"
                        | "examples"
                        | "default"
                        | "$comment"
                )
            }) {
                self.partial = true;
                return;
            }
            let model = reference
                .as_str()
                .and_then(contract::reference_name)
                .and_then(|key| self.models.get(&key));
            if let Some(target) = model {
                self.visit(target, path, required, depth + 1);
            } else {
                self.partial = true;
            }
            return;
        }
        let known = |kind: &Value| {
            matches!(
                kind.as_str(),
                Some("object" | "array" | "string" | "integer" | "number" | "boolean" | "null")
            )
        };
        let kind = &node["type"];
        if !kind.is_null()
            && !known(kind)
            && !kind
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.len() <= 7 && a.iter().all(known))
        {
            self.partial = true;
            return;
        }
        self.fields.push(json!({
            "path":path, "type":kind, "required":required, "nullable":node["nullable"] == true,
        }));
        // Dictionary keys are not declared field names. Never infer them
        // from examples or include them in failure paths.
        if node["additionalProperties"].is_object()
            || node.get("properties").is_some_and(|v| !v.is_object())
            || node.get("required").is_some_and(|v| !v.is_array())
        {
            self.partial = true;
        }
        if let Some(props) = node["properties"].as_object() {
            let names = node["required"].as_array();
            if names.is_some_and(|keys| keys.len() > 4096) {
                self.partial = true;
                return;
            }
            for (key, def) in props {
                if self.visits >= 512 || self.fields.len() >= MAX_FIELDS {
                    self.partial = true;
                    break;
                }
                if !public_key(key) {
                    self.partial = true;
                    self.visits += 1;
                    continue;
                }
                let required = names.is_some_and(|keys| keys.iter().any(|v| v == key));
                self.visit(def, &format!("{path}.{key}"), required, depth + 1);
            }
        }
        if let Some(item) = node.get("items") {
            self.visit(item, &format!("{path}[*]"), false, depth + 1);
        }
    }
}

fn outline(raw: &str, models: &Models) -> Value {
    let mut info = Outline {
        models,
        fields: vec![],
        partial: false,
        visits: 0,
    };
    let defined = !raw.trim().is_empty();
    if defined {
        if raw.len() <= MAX_INPUT
            && let Ok(root) = serde_json::from_str::<Value>(raw)
        {
            info.visit(&root, "$", false, 0);
        } else {
            info.partial = true;
        }
    }
    json!({"defined":defined,"partial":info.partial,"fields":info.fields})
}

/// A read-only plan reports out-of-policy totals for review. Execution uses
/// the same counts and fails before sending any request over either limit.
pub(super) struct Budget {
    rows: usize,
    positions: usize,
    calls: usize,
    wait: u64,
}

impl Budget {
    pub(super) fn new(
        p: &Project,
        scene: &Scenario,
        requests: &HashMap<&str, &Request>,
    ) -> Result<Self> {
        let rows = runner::scenario_data(p, scene)
            .map_err(|_| "Scenario dataset is missing, ambiguous or empty.")?
            .len()
            .max(1);
        let invalid = |_| "Invalid scenario settings or excessive number of steps.";
        let positions = runner::planned_positions_for_rows(scene, rows).map_err(invalid)?;
        let calls = runner::planned_steps(p, scene).map_err(invalid)?;
        let wait = runner::planned_wait_ms_with(p, scene, requests)
            .map_err(|_| "Invalid scenario wait settings or request reference.")?;
        Ok(Self {
            rows,
            positions,
            calls,
            wait,
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        if !(1..=MAX_SCENARIO_STEPS).contains(&self.positions)
            || !(1..=MAX_SCENARIO_STEPS).contains(&self.calls)
        {
            return Err(
                "MCP requires 1 to 100 possible requests and at most 100 positions across all rows and loops.",
            );
        }
        if self.wait >= RUN_TIMEOUT_MS {
            return Err(
                "Scenario waits including all rows, loops and repeats must total less than 120 seconds.",
            );
        }
        Ok(())
    }
}

fn plan(p: &Project, scene: &Scenario, access: &Access) -> Result<Value> {
    let requests = runner::requests_by_id(p);
    let budget = Budget::new(p, scene, &requests)?;
    let within_limits = budget.check().is_ok();
    let vars = (within_limits && !access.origins.is_empty()).then(|| p.values());
    let mut allowed = vars.as_ref().map(|_| true);
    let defaults = StepOptions::default();
    let (mut start, mut end, mut rounds) = (0, 0, 1);
    let mut steps = vec![];
    for (index, key) in scene.steps.iter().take(MAX_SCENARIO_STEPS).enumerate() {
        let step = index + 1;
        let rule = scene.options.get(index).unwrap_or(&defaults);
        if step > end {
            start = step;
            end = index + rule.loop_steps;
            rounds = rule.loop_count.max(1);
        }
        let branch = match rule.op.as_str() {
            "" => "always",
            "else" => "else",
            _ => "if",
        };
        let repeat = rule.repeat.max(1);
        let calls = if rule.disabled { 0 } else { repeat * rounds };
        let req = requests.get(key.as_str());
        let wait = if calls > 0 {
            let req = req.ok_or("Unknown request ID.")?;
            if let Some(vars) = &vars
                && guarded_url(req, vars, access).is_err()
            {
                allowed = Some(false);
            }
            // The runner already checked the aggregate for overflow.
            (req.wait_ms + rule.delay_ms) * calls as u64
        } else {
            0
        };
        let method = req.map(|r| r.method.as_str()).filter(|v| {
            matches!(
                *v,
                "GET" | "HEAD" | "OPTIONS" | "PUT" | "POST" | "PATCH" | "DELETE"
            )
        });
        steps.push(json!({
            "step":step,"method":method,"disabled":rule.disabled,"branch":branch,
            "repeat":repeat,"rounds":rounds,"loop":(rounds>1).then_some([start,end]),
            "max_calls_per_row":calls,"wait_ms_per_row":wait,
        }));
    }
    Ok(json!({
        "revision":p.revision,"rows":budget.rows,"step_count":scene.steps.len(),
        "truncated":steps.len()!=scene.steps.len(),"steps":steps,"stop_on_fail":scene.stop_on_fail,
        "planned_positions":budget.positions,"planned_steps":budget.calls,"planned_wait_ms":budget.wait,
        "per_row":{"positions":budget.positions/budget.rows,"max_calls":budget.calls/budget.rows,
            "wait_ms":budget.wait/budget.rows as u64},
        "within_limits":within_limits, "run_enabled":!access.origins.is_empty(), "requests_allowed":allowed,
    }))
}
