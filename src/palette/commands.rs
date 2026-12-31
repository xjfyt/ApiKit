//! Only navigation, sheet opening and blank drafts are allowed here. No
//! sends, runs, exports, deletes, clipboard writes or reloads.
use super::{Entry, Resource, Scope, Target};
use crate::{
    library,
    ui::{A, Rect},
    workbench::Work,
};

pub(super) fn entries() -> impl Iterator<Item = Entry> {
    COMMANDS.iter().enumerate().map(|(index, c)| Entry {
        title: c.title.into(),
        detail: c.hint.into(),
        tags: format!("命令 {}", c.tags),
        target: Target::Command(index),
        scope: Scope::Commands,
        method: None,
        icon: c.icon,
        label: "命令",
    })
}

pub(super) fn open(w: &mut Work, index: usize) -> Result<(), String> {
    let action = &COMMANDS[index].action;
    let section = match action {
        A::Library(_) | A::Resource(_) | A::Curl | A::NewFolder | A::Panel => Some(0),
        A::OpenRealtime(_) | A::OpenProtocol(_) => Some(0),
        A::NewScene | A::OpenSuites => Some(1),
        _ => None,
    };
    if let Some(nav) = section
        && w.nav != nav
    {
        w.command(A::Nav(nav), Rect::default())?;
    }
    w.command(action.clone(), Rect::default())
}

pub(super) struct Command {
    title: &'static str,
    pub action: A,
    icon: &'static str,
    hint: &'static str,
    tags: &'static str,
}

const fn cmd(
    title: &'static str,
    action: A,
    icon: &'static str,
    hint: &'static str,
    tags: &'static str,
) -> Command {
    Command {
        title,
        action,
        icon,
        hint,
        tags,
    }
}

pub(super) const COMMANDS: &[Command] = &[
    cmd(
        "新建快捷请求",
        A::Library(library::Action::Quick),
        "bolt",
        "打开空白请求标签",
        "new quick request",
    ),
    cmd(
        "新建 HTTP 接口",
        A::Library(library::Action::NewRequest(String::new())),
        "api",
        "在当前模块设计和调试接口",
        "new http api",
    ),
    cmd(
        "WebSocket",
        A::OpenRealtime(false),
        "websocket",
        "调试双向消息或使用本机回显",
        "新建 长连接 ws wss realtime",
    ),
    cmd(
        "Socket.IO",
        A::OpenRealtime(true),
        "socketio",
        "在默认命名空间调试事件",
        "新建 socketio engine io eio4 实时",
    ),
    cmd(
        "GraphQL",
        A::OpenProtocol(false),
        "graphql",
        "编写查询和变量，生成 HTTP 草稿",
        "新建 graphql query variables",
    ),
    cmd(
        "MCP (HTTP)",
        A::OpenProtocol(true),
        "mcp",
        "准备初始化、工具和资源请求",
        "新建 mcp JSON-RPC model context protocol",
    ),
    cmd(
        "导入 cURL",
        A::Curl,
        "terminal",
        "从 cURL 文本创建请求草稿",
        "import curl",
    ),
    cmd(
        "管理环境",
        A::Environments,
        "globe",
        "查看当前项目的环境与变量",
        "environment variables",
    ),
    cmd(
        "请求历史",
        A::Nav(2),
        "history",
        "查找之前发送的请求",
        "history",
    ),
    cmd(
        "新建目录",
        A::NewFolder,
        "folder",
        "在当前模块整理接口",
        "new folder",
    ),
    cmd(
        "自动化测试",
        A::Nav(1),
        "automation",
        "查看场景用例和运行报告",
        "tests automation",
    ),
    cmd(
        "测试套件",
        A::OpenSuites,
        "layers",
        "组合场景或设置本机定时运行",
        "suite automation schedule 定时任务",
    ),
    cmd(
        "切换侧栏",
        A::Panel,
        "panel",
        "展开或收起接口目录",
        "toggle sidebar",
    ),
    cmd(
        "新建项目",
        A::NewProject,
        "box",
        "创建独立的本地项目",
        "new project",
    ),
    cmd(
        "主窗口",
        A::Nav(5),
        "home",
        "查看本机所有项目",
        "切换项目 home switch projects",
    ),
    cmd(
        "本地 Mock",
        A::Nav(crate::mock::PAGE),
        "server",
        "按接口示例预览本机模拟服务",
        "mock server 模拟 响应 示例",
    ),
    cmd(
        "项目文档",
        A::Nav(4),
        "book",
        "浏览文档、接口与数据模型",
        "documents documentation",
    ),
    cmd(
        "新建模块",
        A::Resource(Resource::NewModule),
        "layers",
        "分组管理接口、文档和模型",
        "new module",
    ),
    cmd(
        "新建 Markdown 文档",
        A::Resource(Resource::NewDoc),
        "file",
        "在当前模块编写项目说明",
        "新建文档 new markdown document",
    ),
    cmd(
        "新建数据模型",
        A::Resource(Resource::NewModel),
        "box",
        "在当前模块定义 JSON Schema",
        "new model schema",
    ),
    cmd(
        "新建场景用例",
        A::NewScene,
        "automation",
        "创建自动化测试场景",
        "new scenario test",
    ),
    cmd(
        "项目设置",
        A::Nav(3),
        "settings",
        "管理当前项目与云端同步",
        "project settings",
    ),
    cmd(
        "全局设置",
        A::SettingsPage(3),
        "sliders",
        "调整外观、快捷键与网络",
        "应用设置 preferences settings",
    ),
];
