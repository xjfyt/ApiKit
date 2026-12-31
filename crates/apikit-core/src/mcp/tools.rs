use crate::{Project, Report, Request, Row, Rule, Scenario, Vars, curl, http, id, runner, store};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

mod inspect;

type Result<T> = std::result::Result<T, &'static str>;
const RUN_TIMEOUT_MS: u64 = 120_000;
const MAX_SCENARIO_STEPS: usize = 100;

#[derive(Default, Clone)]
pub(super) struct Access {
    pub(super) project: Option<String>,
    pub(super) write: bool,
    pub(super) origins: Vec<String>,
}

impl Access {
    pub(super) fn from_env() -> std::result::Result<Self, String> {
        let project =
            std::env::var_os("APIKIT_MCP_PROJECT").map(|v| v.to_string_lossy().into_owned());
        let origins = std::env::var("APIKIT_MCP_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(origin_setting)
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            project,
            write: std::env::var("APIKIT_MCP_WRITE").as_deref() == Ok("1"),
            origins,
        })
    }
}

pub(super) fn origin_setting(v: &str) -> Result<String> {
    let msg = "APIKIT_MCP_ORIGINS 只接受完整的 HTTP(S) 来源，多个来源用逗号分隔";
    let parsed = url::Url::parse(v).map_err(|_| msg)?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.path() != "/"
        || v.contains(['*', '@', '\\'])
        || v.chars().any(char::is_control)
        || v.trim_end_matches('/')
            .split_once("://")
            .is_none_or(|(_, host)| host.contains('/'))
    {
        return Err(msg);
    }
    Ok(parsed.origin().ascii_serialization())
}

// One definition for discovery and runtime validation, including the permission gates.
pub(super) fn schema(a: &Access) -> Vec<Value> {
    let mut all = Vec::new();
    let mut register = |name: &str,
                        description: &str,
                        required: &[&str],
                        optional: &[&str],
                        mode: &str| {
        let mut fields = json!({});
        for &arg in required.iter().chain(optional) {
            fields[arg] = match arg {
                "revision" => json!({"type":"integer","minimum":1}),
                "steps" => {
                    json!({"type":"array","items":{"type":"string"},"minItems":1,"maxItems":100})
                }
                "headers" => json!({"type":"object","additionalProperties":{"type":"string"}}),
                "method" => {
                    json!({"type":"string","enum":["GET","HEAD","POST","PUT","PATCH","DELETE","OPTIONS"]})
                }
                "body_kind" => json!({"type":"string","enum":["none","json","text","xml"]}),
                "side" => json!({"type":"string","enum":["request","response"]}),
                "example" => json!({"type":"string","maxLength":inspect::MAX_INPUT,
                    "description":"A redacted JSON document as a string, up to 256 KiB. Never include credentials."}),
                "expected_status" => json!({"type":"integer","minimum":100,"maximum":599}),
                _ => json!({"type":"string"}),
            };
        }
        all.push(json!({"name":name,"description":description,
            "inputSchema":{"type":"object","additionalProperties":false,"properties":fields,"required":required},
            "annotations":{"readOnlyHint":mode=="read","destructiveHint":matches!(mode,"run"|"update"),"openWorldHint":mode=="run","idempotentHint":mode=="read"}
        }));
    };
    let p = &["project_id"];
    let revision = &["project_id", "revision"];
    register(
        "list_projects",
        "List saved projects, active environment names and current revisions.",
        &[],
        &[],
        "read",
    );
    register(
        "list_requests",
        "Inspect saved request IDs, module IDs, quick flags, methods, fixed origins, attachments and schema validation flags. Values and schemas are omitted.",
        p,
        &[],
        "read",
    );
    register(
        "list_scenarios",
        "List scenarios and suites, ordered request IDs, branch and loop flags, rows, planned positions, maximum requests and waits. Condition names and values are omitted.",
        p,
        &[],
        "read",
    );
    register(
        "get_request_contract",
        "Read a bounded outline of saved request and response JSON fields, types and required flags. Private fields, annotations and values are omitted. Optional revision must match.",
        &["project_id", "request_id"],
        &["revision"],
        "read",
    );
    register(
        "validate_example",
        "Check caller-supplied JSON against one saved contract offline. Returns valid and an optional public field path. Does not send, store or expand variables. Optional revision must match.",
        &["project_id", "request_id", "side", "example"],
        &["revision"],
        "read",
    );
    register(
        "plan_scenario",
        "Preview a saved scenario without sending. Inspect branch and loop structure, per-row and total upper bounds, and MCP limits. No condition values or URLs. Optional revision must match.",
        &["project_id", "scenario_id"],
        &["revision"],
        "read",
    );
    register(
        "list_reports",
        "List locally saved report IDs and outcomes.",
        p,
        &[],
        "read",
    );
    register(
        "get_report",
        "Inspect a saved run. Returns status codes, times and failing check indexes without response values.",
        &["project_id", "report_id"],
        &[],
        "read",
    );
    register(
        "preview_curl",
        "Parse one static cURL command without saving, sending, or reading local files. Omit private values.",
        &["curl"],
        &[],
        "read",
    );
    if a.write {
        if a.project.is_none() {
            register(
                "create_project",
                "Create an empty local project.",
                &["name"],
                &[],
                "write",
            );
        }
        register(
            "import_curl",
            "Create an unsent request from a static command without credentials or file references.",
            &["project_id", "revision", "name", "curl"],
            &["folder"],
            "write",
        );
        register(
            "save_request",
            "Create a request with name and url, or patch by request_id. Omitted fields are unchanged. headers replaces all headers. expected_status sets a status assertion. No network call.",
            revision,
            &[
                "request_id",
                "name",
                "folder",
                "method",
                "url",
                "headers",
                "body_kind",
                "body",
                "expected_status",
            ],
            "update",
        );
        register(
            "create_scenario",
            "Save existing request IDs as an ordered scenario. Does not run the steps.",
            &["project_id", "revision", "name", "steps"],
            &[],
            "write",
        );
    }
    if !a.origins.is_empty() {
        register(
            "run_request",
            "Send a saved request once in the saved environment. No redirects, files or unsaved edits. Returns status and check metadata. response_valid is null when no response schema check ran.",
            &["project_id", "revision", "request_id"],
            &[],
            "run",
        );
        register(
            "run_scenario",
            "Run a saved scenario with rows, branches, loops and repeats. Check plan_scenario and its revision first. Returns a transient report. Can change remote data.",
            &["project_id", "revision", "scenario_id"],
            &[],
            "run",
        );
    }
    all
}

pub(super) fn valid(schema: &Value, arg: &Value) -> bool {
    let Some(obj) = arg.as_object() else {
        return false;
    };
    schema["required"].as_array().is_some_and(|keys| {
        keys.iter()
            .all(|k| obj.contains_key(k.as_str().unwrap_or_default()))
    }) && obj.iter().all(|(k, v)| {
        let spec = &schema["properties"][k];
        match spec["type"].as_str() {
            Some("string") => v.as_str().is_some_and(|v| {
                (matches!(k.as_str(), "body" | "folder") || !v.trim().is_empty())
                    && spec["maxLength"]
                        .as_u64()
                        .is_none_or(|max| v.len() as u64 <= max)
                    && spec["enum"]
                        .as_array()
                        .is_none_or(|items| items.iter().any(|item| item == v))
            }),
            Some("integer") => v.as_u64().is_some_and(|i| {
                i >= spec["minimum"].as_u64().unwrap_or_default()
                    && i <= spec["maximum"].as_u64().unwrap_or(u64::MAX)
            }),
            Some("array") => v
                .as_array()
                .is_some_and(|a| (1..=100).contains(&a.len()) && a.iter().all(Value::is_string)),
            Some("object") => v
                .as_object()
                .is_some_and(|o| o.values().all(Value::is_string)),
            _ => false,
        }
    })
}

fn text<'a>(arg: &'a Value, key: &str) -> &'a str {
    arg[key].as_str().unwrap_or_default()
}

fn project_info(p: &Project) -> Value {
    let env = p.environments.iter().find(|env| env.id == p.active_env);
    json!({"id":p.id,"name":p.name,"revision":p.revision,"requests":p.requests.len(),"scenarios":p.scenarios.len(),"suites":p.suites.len(),"active_environment":env.map(|e|&e.name)})
}

fn scenario_info(
    project: &Project,
    scene: &Scenario,
    requests: &std::collections::HashMap<&str, &Request>,
) -> Value {
    let rows = runner::scenario_data(project, scene)
        .ok()
        .map(|data| data.len().max(1));
    // Report effective settings in step order, never raw control objects. A
    // condition may refer to a private field or contain a literal credential.
    let defaults = crate::StepOptions::default();
    let execution = (0..scene.steps.len())
        .map(|index| {
            let step = scene.options.get(index).unwrap_or(&defaults);
            json!({
                "disabled":step.disabled, "conditional":!step.op.is_empty(),
                "is_else":step.op=="else", "loop_steps":step.loop_steps, "loop_count":step.loop_count,
                "repeat":step.repeat.max(1), "delay_ms":step.delay_ms
            })
        })
        .collect::<Vec<_>>();
    // A missing dataset is not the implicit one-row default.
    let positions = rows.and_then(|n| runner::planned_positions_for_rows(scene, n).ok());
    json!({
        "id":scene.id, "name":scene.name, "steps":scene.steps, "rows":rows.unwrap_or(0),
        "execution":execution, "stop_on_fail":scene.stop_on_fail,
        "planned_positions":positions,
        "planned_steps":runner::planned_steps(project,scene).ok(),
        "planned_wait_ms":runner::planned_wait_ms_with(project,scene,requests).ok()
    })
}

pub(super) fn preflight(project: &Project, scene: &Scenario) -> Result<()> {
    inspect::Budget::new(project, scene, &runner::requests_by_id(project))?.check()
}
fn has_files(r: &Request) -> bool {
    r.body_kind.eq_ignore_ascii_case("binary") || r.form.iter().any(|f| f.file)
}

fn request_info(r: &Request, vars: &Vars) -> Value {
    let origin = fixed_url(&r.url, vars).ok().map(|(o, _)| o);
    json!({"id":r.id,"name":r.name,"folder":r.folder,"method":r.method,"origin":origin,
           "body_kind":r.body_kind,"headers":r.headers.len(),"files":has_files(r),"rules":r.rules.len()})
}
fn failed(checks: &[crate::Check]) -> Vec<usize> {
    checks
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (!c.passed).then_some(i + 1))
        .collect()
}
pub(super) fn report(r: &Report) -> Value {
    let steps = r
        .steps
        .iter()
        .take(500)
        .map(|step| {
            json!({
                "row":step.row.saturating_add(1),"step":step.step.saturating_add(1),"request_id":step.request_id,
                "iteration":step.iteration.saturating_add(1),"cycle":step.cycle,
                "state":step.state,"status":step.status,"elapsed_ms":step.elapsed_ms,"elapsed_us":step.elapsed_us,
                "failed_checks":failed(&step.checks)
            })
        })
        .collect::<Vec<_>>();
    json!({"id":r.id,"scene_id":r.scene_id,"suite_id":r.suite_id,"run_id":r.run_id,
      "suite_duration_us":r.suite_duration_us,"suite_parallelism":r.suite_parallelism,
      "created":r.created,"passed":r.passed,"duration_us":r.duration_us,"steps":steps,
      "total":r.steps.len(),"truncated":steps.len()!=r.steps.len()})
}

// Freeze the authority before executing any step. A scenario variable can only
// supply a path/query value, never replace a host between validation and send.
fn fixed_url(template: &str, vars: &Vars) -> Result<(String, String)> {
    let bad = "Use an absolute HTTP(S) URL, /path or {{baseUrl}}/path with a fixed origin.";
    let t = template.trim();
    let absolute = if t.starts_with('/') || t.starts_with("{{baseUrl}}") {
        let path = t.strip_prefix("{{baseUrl}}").unwrap_or(t);
        if !(path.starts_with('/') || path.is_empty()) || path.starts_with("//") {
            return Err(bad);
        }
        let base = http::resolve("{{baseUrl}}", vars).map_err(|_| bad)?;
        if base.contains(['?', '#', '\\']) {
            return Err(bad);
        }
        format!("{}{path}", base.trim_end_matches('/'))
    } else {
        t.to_owned()
    };
    let (scheme, tail) = absolute.split_once("://").ok_or(bad)?;
    let authority = tail.split(['/', '?', '#']).next().ok_or(bad)?;
    if !matches!(scheme, "http" | "https")
        || authority.is_empty()
        || authority.contains(['{', '}', '@', '\\'])
        || absolute.chars().any(char::is_control)
    {
        return Err(bad);
    }
    let origin = origin_setting(&format!("{scheme}://{authority}")).map_err(|_| bad)?;
    // Normalize the prefix so URL expansion never reparses a noncanonical authority.
    let url = format!("{origin}{}", &tail[authority.len()..]);
    Ok((origin, url))
}

fn guarded_url(req: &Request, vars: &Vars, access: &Access) -> Result<String> {
    if has_files(req) {
        return Err("MCP cannot send local files. Use the desktop client.");
    }
    if req
        .headers
        .iter()
        .any(|h| h.enabled && (h.key.contains("{{") || h.key.trim().eq_ignore_ascii_case("host")))
    {
        return Err("MCP cannot override Host or use dynamic header names.");
    }
    let (origin, url) = fixed_url(&req.url, vars)?;
    if !access.origins.contains(&origin) {
        return Err("Request origin not allowed by APIKIT_MCP_ORIGINS.");
    }
    Ok(url)
}

pub(super) fn guarded(req: &Request, vars: &Vars, access: &Access) -> Result<Request> {
    let url = guarded_url(req, vars, access)?;
    let mut req = req.clone();
    req.url = url;
    req.follow = false;
    req.timeout_ms = req.timeout_ms.min(60_000);
    Ok(req)
}

async fn send(
    project: Project,
    access: &Access,
    args: &Value,
    name: &str,
    cancel: CancellationToken,
) -> Result<Value> {
    let vars = project.values();
    let find = |key: &str| {
        project
            .requests
            .iter()
            .find(|r| r.id == key)
            .ok_or("Unknown request ID.")
    };
    if name == "run_request" {
        let r = guarded(find(text(args, "request_id"))?, &vars, access)?;
        let result = http::execute_with_models(&r, &vars, cancel, &project.models).await;
        if !result.error.is_empty() {
            return Err(
                "Request failed. Check variables, connection and authentication in ApiKit. The server may have received it.",
            );
        }
        // HTTP appends the schema check after the regular assertions. Only its
        // outcome may leave the process, never the model or diagnostic text.
        let response_valid = if r.validate_response && result.status != 0 {
            result.checks.last().map(|check| check.passed)
        } else {
            None
        };
        return Ok(
            json!({"status":result.status,"elapsed_ms":result.elapsed_ms,"size":result.size,
          "response_valid":response_valid,
          "truncated":result.truncated,"checks":result.checks.len(),"failed_checks":failed(&result.checks)}),
        );
    }
    let scene = project
        .scenarios
        .iter()
        .find(|s| s.id == text(args, "scenario_id"))
        .ok_or("Unknown scenario ID.")?;
    preflight(&project, scene)?;
    let mut run = Project::default();
    for (index, key) in scene.steps.iter().enumerate() {
        if scene.options.get(index).is_some_and(|step| step.disabled) {
            continue;
        }
        if run.requests.iter().all(|r| &r.id != key) {
            run.requests.push(guarded(find(key)?, &vars, access)?);
        }
    }
    run.active_env = project.active_env;
    run.environments = project.environments;
    run.models = project.models;
    if !scene.dataset_id.is_empty() {
        run.datasets.extend(
            project
                .datasets
                .into_iter()
                .filter(|d| d.id == scene.dataset_id),
        );
    }
    let r = runner::run(&run, scene, &Vars::new(), cancel).await;
    Ok(report(&r))
}

fn parse_curl(args: &Value) -> Result<(Request, Vec<String>)> {
    curl::parse_with_warnings(text(args, "curl"))
        .map_err(|_| "Unsupported cURL. Use one static HTTP(S) command without shell expansion.")
}
fn save_request(p: &mut Project, name: &str, args: &Value) -> Result<Value> {
    let existing = if let Some(k) = args.get("request_id") {
        Some(
            p.requests
                .iter()
                .position(|r| r.id == k.as_str().unwrap_or_default())
                .ok_or("Unknown request ID.")?,
        )
    } else {
        None
    };
    let mut req = if name == "import_curl" {
        let (req, warnings) = parse_curl(args)?;
        if !warnings.is_empty() {
            return Err("cURL has warnings. Review it with preview_curl or the desktop client.");
        }
        req
    } else if let Some(idx) = existing {
        let previous = &p.requests[idx];
        if has_files(previous) {
            return Err("Use the desktop client for requests with attachments.");
        }
        previous.clone()
    } else {
        Request::new()
    };
    for (key, field) in [
        ("name", &mut req.name),
        ("folder", &mut req.folder),
        ("method", &mut req.method),
        ("url", &mut req.url),
        ("body", &mut req.body),
        ("body_kind", &mut req.body_kind),
    ] {
        if let Some(v) = args[key].as_str() {
            *field = v.to_string();
        }
    }
    if req.name.trim().is_empty() || req.url.trim().is_empty() {
        return Err("A new request needs both name and url.");
    }
    if args.get("body").is_some() && !matches!(req.body_kind.as_str(), "text" | "json" | "xml") {
        return Err("Set body_kind to text, json or xml when supplying a body.");
    }
    if let Some(map) = args["headers"].as_object() {
        req.headers = map
            .iter()
            .map(|(k, v)| Row::new(k, v.as_str().unwrap_or_default()))
            .collect();
    }
    if let Some(status) = args["expected_status"].as_u64() {
        req.rules
            .retain(|r| r.source != "status" || r.op == "capture");
        req.rules.push(Rule {
            source: "status".into(),
            op: "eq".into(),
            expected: status.to_string(),
            ..Default::default()
        });
    }
    if has_files(&req) || store::redact_with_models(&req, &p.models) != req {
        return Err("Remove credentials and files before saving through MCP.");
    }
    let folders = if req.module_id.is_empty() {
        &mut p.folders
    } else {
        &mut p
            .modules
            .iter_mut()
            .find(|m| m.id == req.module_id)
            .ok_or("Unknown request module.")?
            .folders
    };
    if !req.quick && !req.folder.is_empty() && !folders.contains(&req.folder) {
        folders.push(req.folder.clone());
    }
    let info = request_info(&req, &p.values());
    if let Some(i) = existing {
        p.requests[i] = req
    } else {
        p.requests.push(req)
    }
    Ok(info)
}

pub(super) fn modify(p: &mut Project, name: &str, args: &Value) -> Result<Value> {
    match name {
        "save_request" | "import_curl" => save_request(p, name, args),
        "create_scenario" => {
            let keys: Vec<String> = serde_json::from_value(args["steps"].clone())
                .map_err(|_| "Expected request IDs.")?;
            if keys.iter().any(|k| p.requests.iter().all(|r| &r.id != k)) {
                return Err("Scenario contains an unknown request ID.");
            }
            let s = Scenario {
                id: id(),
                name: text(args, "name").to_owned(),
                steps: keys,
                ..Default::default()
            };
            let info = json!({"id":s.id,"name":s.name,"steps":s.steps});
            p.scenarios.push(s);
            Ok(info)
        }
        _ => Err("Unknown action."),
    }
}

pub(super) fn selected<'a>(access: &Access, args: &'a Value) -> Result<&'a str> {
    let key = text(args, "project_id");
    if key.is_empty() || access.project.as_ref().is_some_and(|id| id != key) {
        return Err("Project unavailable.");
    }
    Ok(key)
}
pub(super) fn check_revision(project: &Project, args: &Value) -> Result<()> {
    if Some(project.revision) != args["revision"].as_u64() {
        return Err("Stale revision. Inspect the latest project before continuing.");
    }
    Ok(())
}

pub(super) async fn call(
    access: &Access,
    name: &str,
    arguments: Value,
    cancel: CancellationToken,
) -> Result<Value> {
    let args = &arguments;
    if cancel.is_cancelled() {
        return Err("Cancelled.");
    }
    if name == "preview_curl" {
        let (req, warnings) = parse_curl(args)?;
        let mut info = request_info(&req, &Vars::new());
        if let Some(obj) = info.as_object_mut() {
            obj.remove("id");
        }
        return Ok(
            json!({"preview":info,"warnings":warnings,"has_private_inputs":store::redact(&req)!=req}),
        );
    }
    if name == "create_project" && access.write && access.project.is_none() {
        let mut p = Project {
            id: id(),
            name: text(args, "name").into(),
            ..Default::default()
        };
        store::save(&mut p).map_err(|_| "Could not create project.")?;
        return Ok(project_info(&p));
    }
    if name == "list_projects" {
        let scope = access.project.clone();
        let projects =
            tokio::task::spawn_blocking(move || store::project_summaries(scope.as_deref()))
                .await
                .map_err(|_| "Storage unavailable.")?
                .map_err(|_| "Could not load the saved ApiKit database.")?;
        return Ok(json!({"projects":projects}));
    }
    let key = selected(access, args)?.to_owned();
    let pending = cancel.clone();
    let load = move || {
        let project = store::load_project(&key)
            .map_err(|_| "Could not load the saved ApiKit database.")?
            .ok_or("Project unavailable.")?;
        if pending.is_cancelled() {
            return Err("Cancelled.");
        }
        Ok(project)
    };
    if matches!(
        name,
        "get_request_contract" | "validate_example" | "plan_scenario"
    ) {
        // Keep the schema walk and validation on the same blocking worker as
        // the database read, leaving stdio responsive to pings and cancellation.
        let (name, access) = (name.to_owned(), access.clone());
        return tokio::task::spawn_blocking(move || {
            let project = load()?;
            if arguments.get("revision").is_some() {
                check_revision(&project, &arguments)?;
            }
            inspect::read(&project, &name, &arguments, &access)
        })
        .await
        .map_err(|_| "Inspection unavailable.")?;
    }
    let mut project = tokio::task::spawn_blocking(load)
        .await
        .map_err(|_| "Storage unavailable.")??;
    let rev = project.revision;
    match name {
        "list_requests" => {
            let vars = project.values();
            let list = project
                .requests
                .iter()
                .map(|r| {
                    let mut info = request_info(r, &vars);
                    info["module_id"] = json!(r.module_id);
                    info["quick"] = json!(r.quick);
                    info["has_request_schema"] = json!(!r.request_schema.trim().is_empty());
                    info["has_response_schema"] = json!(!r.schema.trim().is_empty());
                    info["validate_response"] = json!(r.validate_response);
                    info
                })
                .collect::<Vec<_>>();
            Ok(json!({"revision":rev,"requests":list}))
        }
        "list_scenarios" => {
            let requests = runner::requests_by_id(&project);
            let list = project
                .scenarios
                .iter()
                .map(|s| scenario_info(&project, s, &requests))
                .collect::<Vec<_>>();
            let suites = project.suites.iter().map(|s| json!({
                "id":s.id,"name":s.name,"scene_ids":s.scene_ids,"stop_on_fail":s.stop_on_fail
            })).collect::<Vec<_>>();
            Ok(json!({"revision":rev,"scenarios":list,"suites":suites}))
        }
        "list_reports" => {
            let list=project.reports.iter().map(|r|json!({
                "id":r.id,"name":r.name,"created":r.created,"passed":r.passed,"steps":r.steps.len(),
                "scene_id":r.scene_id,"suite_id":r.suite_id,"run_id":r.run_id
            })).collect::<Vec<_>>();
            Ok(json!({"revision":rev,"reports":list}))
        }
        "get_report" => project
            .reports
            .iter()
            .find(|r| r.id == text(args, "report_id"))
            .map(report)
            .ok_or("Unknown report ID."),
        "run_request" | "run_scenario" if !access.origins.is_empty() => {
            check_revision(&project, args)?;
            let result = tokio::time::timeout(
                std::time::Duration::from_millis(RUN_TIMEOUT_MS),
                send(project, access, args, name, cancel),
            )
            .await;
            result.map_err(
                |_| "Run timed out. Requests may have been sent. Do not retry automatically.",
            )?
        }
        _ if access.write => {
            check_revision(&project, args)?;
            let saved = modify(&mut project, name, args)?;
            store::save(&mut project)
                .map_err(|_| "Project changed or could not be saved. Re-read its revision.")?;
            Ok(json!({"revision":project.revision,"saved":saved}))
        }
        _ => Err("This action is disabled."),
    }
}
