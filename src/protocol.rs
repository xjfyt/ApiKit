//! HTTP composers stay in memory. Building always opens a fresh draft for
//! review in the standard debugger, including for side-effecting operations.
mod editor;
mod payload;
#[cfg(test)]
mod tests;

use crate::{ui::*, workbench::Work};
pub use editor::draw;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Endpoint,
    Document,
    Operation,
    Variables,
    Session,
    Name,
    Arguments,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Close,
    Build,
    Format,
    Method(Method),
    Version(&'static str),
}

#[derive(Default)]
pub struct Composer {
    pub open: bool,
    mcp: bool,
    graphql: GraphQl,
    rpc: Rpc,
}

struct GraphQl {
    endpoint: String,
    document: String,
    operation: String,
    variables: String,
}

impl Default for GraphQl {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            document: "query RootType {\n  __typename\n}".into(),
            operation: String::new(),
            variables: "{}".into(),
        }
    }
}

const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    #[default]
    Initialize,
    Ready,
    Tools,
    Call,
    Resources,
    Read,
    Prompts,
    Get,
}

impl Method {
    const ALL: [Self; 8] = [
        Self::Initialize,
        Self::Ready,
        Self::Tools,
        Self::Call,
        Self::Resources,
        Self::Read,
        Self::Prompts,
        Self::Get,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::Ready => "notifications/initialized",
            Self::Tools => "tools/list",
            Self::Call => "tools/call",
            Self::Resources => "resources/list",
            Self::Read => "resources/read",
            Self::Prompts => "prompts/list",
            Self::Get => "prompts/get",
        }
    }
}

#[derive(Default)]
struct Parameters {
    name: String,
    arguments: String,
    cursor: String,
}

struct Rpc {
    endpoint: String,
    version: &'static str,
    session: String,
    method: Method,
    // Cursors and arguments belong to exactly one method.
    params: [Parameters; Method::ALL.len()],
}

impl Default for Rpc {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            version: VERSIONS[0],
            session: String::new(),
            method: Method::Initialize,
            params: Default::default(),
        }
    }
}

impl Composer {
    pub fn clear_session(&mut self) {
        self.rpc.session.clear();
        for p in &mut self.rpc.params {
            p.cursor.clear();
        }
    }

    pub fn start(&mut self, mcp: bool) {
        self.open = true;
        self.mcp = mcp;
    }

    pub fn edit(&mut self, field: &Field, value: String) {
        if !self.open {
            return;
        }
        if *field == Field::Endpoint && self.mcp && self.rpc.endpoint != value {
            self.clear_session();
        }
        let g = &mut self.graphql;
        let rpc = &mut self.rpc;
        let params = &mut rpc.params[rpc.method as usize];
        match *field {
            Field::Endpoint if self.mcp => rpc.endpoint = value,
            Field::Endpoint => g.endpoint = value,
            Field::Document => g.document = value,
            Field::Operation => g.operation = value,
            Field::Variables => g.variables = value,
            Field::Session => rpc.session = value,
            Field::Name => params.name = value,
            Field::Arguments => params.arguments = value,
            Field::Cursor => params.cursor = value,
        }
    }
}

pub fn apply(w: &mut Work, action: Action) -> Result<(), String> {
    let c = &mut w.protocol;
    if !c.open || w.nav != 0 {
        return Ok(());
    }
    match action {
        Action::Close => c.open = false,
        Action::Method(method) => c.rpc.method = method,
        Action::Version(version) => c.rpc.version = version,
        Action::Format => {
            let target = if c.mcp {
                &mut c.rpc.params[c.rpc.method as usize].arguments
            } else {
                &mut c.graphql.variables
            };
            *target = payload::format_object(target)?;
        }
        Action::Build => {
            let request = payload::build(w)?;
            if w.protocol.mcp && w.protocol.rpc.method == Method::Initialize {
                w.protocol.clear_session();
            }
            w.protocol.open = false;
            w.push(request, true);
            w.t().page = 1;
            w.notice("已生成 HTTP 草稿，请核对内容后发送");
        }
    }
    Ok(())
}
