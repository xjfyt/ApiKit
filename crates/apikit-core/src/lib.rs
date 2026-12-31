use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub type Vars = BTreeMap<String, String>;
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
macro_rules! record {
 ($n:ident { $($(#[$attr:meta])* $key:ident : $ty:ty),* $(,)? }) => {
 #[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq)]
 #[serde(default)]
 pub struct $n {$($(#[$attr])* pub $key:$ty),*}
 }}
record!(Row {
    enabled: bool,
    key: String,
    value: String,
    description: String,
    secret: bool,
    file: bool
});
impl Row {
    pub fn new(k: impl Into<String>, v: impl Into<String>) -> Self {
        Self {
            enabled: true,
            key: k.into(),
            value: v.into(),
            ..Default::default()
        }
    }
}
// The URL is the sole source of enabled parameter values. Disabled rows keep
// their visual positions. Notes refer to occurrences of a decoded parameter key.
record!(QueryState {
    disabled: Vec<(usize, Row)>,
    notes: BTreeMap<String, BTreeMap<usize, String>>,
});
record!(Request{
 id:String,name:String,folder:String,method:String,url:String,query_state:QueryState,headers:Vec<Row>,cookies:Vec<Row>,body_kind:String,body:String,form:Vec<Row>,auth_kind:String,auth_key:String,auth_value:String,timeout_ms:u64,follow:bool,description:String,rules:Vec<Rule>,pre:Vec<Row>,wait_ms:u64, example:String, schema:String, module_id:String, quick:bool,
 #[serde(skip_serializing_if = "String::is_empty")] request_schema:String,
 #[serde(skip_serializing_if = "std::ops::Not::not")] validate_response:bool
});
impl Request {
    pub fn new() -> Self {
        Self {
            id: id(),
            method: "GET".into(),
            body_kind: "none".into(),
            auth_kind: "none".into(),
            timeout_ms: 30000,
            ..Default::default()
        }
    }
}
record!(Rule {
    source: String,
    path: String,
    op: String,
    expected: String,
    capture: String
});
record!(Check {
    label: String,
    passed: bool,
    actual: String,
    expected: String
});
record!(Response{
    status: u16,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")] elapsed_us: Option<u64>,
    head_ms: u64,
    timing: http::Timing,
    llm: Option<llm::Output>,
    #[serde(skip)]
    stream: stream::Log,
    #[serde(skip)]
    insight: Option<insight::Insight>,
    size: usize,
    headers: Vec<Row>,
    body: String,
    bytes: Vec<u8>,
    truncated: bool,
    actual: String,
    final_url: String,
    checks: Vec<Check>,
    error: String
});
record!(StepCondition {
    variable: String,
    op: String,
    expected: String
});
record!(StepOptions {
    disabled: bool,
    variable: String,
    op: String,
    expected: String,
    #[serde(skip_serializing_if = "Vec::is_empty")] groups: Vec<Vec<StepCondition>>,
    repeat: usize,
    delay_ms: u64,
    #[serde(skip_serializing_if = "is_zero")] loop_steps: usize,
    #[serde(skip_serializing_if = "is_zero")] loop_count: usize
});
record!(Suite{id:String,name:String,scene_ids:Vec<String>,stop_on_fail:bool});
record!(Scenario{id:String,#[serde(skip_serializing_if = "Vec::is_empty")] options:Vec<StepOptions>,name:String,steps:Vec<String>,data:Vec<Vars>,stop_on_fail:bool,dataset_id:String,folder:String});
fn is_zero(value: &usize) -> bool {
    *value == 0
}
record!(StepResult {
    iteration: usize,
    #[serde(skip_serializing_if = "is_zero")] cycle: usize,
    row: usize,
    step: usize,
    name: String,
    request_id: String,
    state: String,
    status: u16,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")] elapsed_us: Option<u64>,
    checks: Vec<Check>,
    error: String
});
record!(Report {
    id: String,
    suite_id: String,
    run_id: String,
    scene_id: String,
    name: String,
    created: u64,
    #[serde(skip_serializing_if = "Option::is_none")] duration_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] suite_duration_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] suite_parallelism: Option<usize>,
    steps: Vec<StepResult>,
    passed: bool
});
record!(Environment{id:String,name:String,vars:Vec<Row>});
impl Environment {
    pub fn values(&self) -> Vars {
        self.vars
            .iter()
            .filter(|r| r.enabled && !r.key.is_empty())
            .map(|r| (r.key.clone(), r.value.clone()))
            .collect()
    }
}
record!(History {
    created: u64,
    request: Request,
    status: u16,
    elapsed_ms: u64,
    size: usize,
    error: String
});
pub mod cloud;
record!(Module {id:String,name:String,description:String,folders:Vec<String>});
record!(ProjectDoc {
    id: String,
    name: String,
    module_id: String,
    body: String
});
record!(Dataset {id:String,name:String,rows:Vec<Vars>});
record!(Project{id:String,name:String,requests:Vec<Request>,scenarios:Vec<Scenario>,environments:Vec<Environment>,active_env:String,folders:Vec<String>,history:Vec<History>,reports:Vec<Report>,revision:u64,models:BTreeMap<String,serde_json::Value>,description:String,modules:Vec<Module>,documents:Vec<ProjectDoc>,model_modules:BTreeMap<String,String>,datasets:Vec<Dataset>,#[serde(skip_serializing_if = "Vec::is_empty")] suites:Vec<Suite>});
impl Project {
    pub fn values(&self) -> Vars {
        self.environments
            .iter()
            .find(|e| e.id == self.active_env)
            .map(Environment::values)
            .unwrap_or_default()
    }
}
pub mod codegen;
pub mod contract;
pub mod curl;
pub mod http;
pub mod import;
pub mod insight;
pub mod llm;
pub mod mcp;
pub mod network;
pub mod runner;
pub mod store;
pub mod stream;
