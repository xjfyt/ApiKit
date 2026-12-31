use super::{
    Scope,
    matching::{private_value, safe_path},
};
use crate::{ui::A, workbench::Work};
use apikit_core::Request;
use indexmap::IndexSet;
use std::collections::HashSet;

#[derive(Clone)]
pub(super) enum Target {
    Tab(usize),
    Request(usize),
    Folder(String),
    Scene(usize),
    Setting(usize),
    Command(usize),
}

pub(super) struct Entry {
    pub title: String,
    pub detail: String,
    pub tags: String,
    pub target: Target,
    pub method: Option<String>,
    pub icon: &'static str,
    pub label: &'static str,
}

impl Entry {
    pub fn includes(&self, scope: Scope) -> bool {
        match scope {
            Scope::All => true,
            Scope::Tabs => matches!(self.target, Target::Tab(_)),
            Scope::Requests => self.method.is_some(),
            Scope::Folders => matches!(self.target, Target::Folder(_)),
            Scope::Scenarios => matches!(self.target, Target::Scene(_)),
            Scope::Settings => matches!(self.target, Target::Setting(_)),
            Scope::Commands => matches!(self.target, Target::Command(_)),
        }
    }
}

// Names imported from API descriptions can themselves be URLs.
pub(super) fn label(name: &str) -> String {
    let text = name.lines().next().unwrap_or("").trim();
    let text = &text[..text.floor_char_boundary(text.len().min(512))];
    if text.contains("://")
        || text.starts_with('/')
        || text.contains(['?', '#', '@', '='])
        || text.starts_with("{{")
    {
        safe_path(text)
    } else if text.split_whitespace().any(private_value)
        || text
            .split_once(':')
            .is_some_and(|(key, _)| apikit_core::store::sensitive(key))
    {
        "…".into()
    } else {
        text.to_owned()
    }
}

fn request(req: &Request, target: Target, badge: &'static str, local_only: bool) -> Entry {
    let method = match req.method.as_str() {
        "GET" | "POST" | "PATCH" | "PUT" | "DELETE" | "HEAD" | "OPTIONS" | "CONNECT" | "TRACE" => {
            &req.method
        }
        _ => "HTTP",
    };
    let title = label(&req.name);
    let detail = if local_only {
        "临时媒体请求".into()
    } else {
        let folder = label(&req.folder);
        let path = safe_path(&req.url);
        match (folder.is_empty(), path.is_empty()) {
            (true, true) => "尚未填写路径".into(),
            (true, false) => path,
            (false, true) => folder,
            (false, false) => format!("{folder}   ·   {path}"),
        }
    };
    Entry {
        title: if title.is_empty() {
            "快捷请求".into()
        } else {
            title
        },
        detail,
        tags: format!("{method} {badge} 接口 请求 api"),
        target,
        icon: "api",
        method: Some(method.to_owned()),
        label: badge,
    }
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

// Navigation and opening blank dialogs are the only permitted shortcuts.
// Exclude sends, runs, exports, deletes, clipboard writes and reloads.
pub(super) const COMMANDS: &[Command] = &[
    cmd(
        "新建快捷请求",
        A::New,
        "plus",
        "打开空白请求标签",
        "new request",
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
        "在当前项目整理接口",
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
];

const SETTINGS: &[(&str, &str)] = &[
    ("项目名称与信息", "general project"),
    ("环境变量与 Cookie", "environment session"),
    ("导入、导出与本地数据", "import export data"),
    ("主题、深浅色、玻璃与动效", "theme dark light motion"),
    ("工作台与请求操作", "keyboard shortcuts"),
    ("网络连接和自定义证书", "network proxy tls"),
];

pub(super) fn build(w: &Work) -> Vec<Entry> {
    let p = w.p();
    let mut rows = Vec::with_capacity(
        p.requests.len() + w.tabs.len() + p.folders.len() + p.scenarios.len() + 20,
    );
    let mut open = HashSet::new();
    for (i, t) in w.tabs.iter().enumerate() {
        open.insert(&t.request.id);
        let badge = if i == w.active && w.nav == 0 {
            "当前标签"
        } else if t.dirty {
            "未保存"
        } else {
            "已打开"
        };
        rows.push(request(&t.request, Target::Tab(i), badge, t.media_link));
    }
    for (i, c) in COMMANDS.iter().enumerate() {
        rows.push(Entry {
            title: c.title.into(),
            detail: c.hint.into(),
            tags: format!("命令 {}", c.tags),
            target: Target::Command(i),
            method: None,
            icon: c.icon,
            label: "命令",
        });
    }
    for (i, req) in p.requests.iter().enumerate() {
        if !open.contains(&req.id) {
            rows.push(request(req, Target::Request(i), "接口", false));
        }
    }
    let mut folders = IndexSet::new();
    for path in p
        .folders
        .iter()
        .chain(p.requests.iter().map(|req| &req.folder))
    {
        folders.extend(crate::library::prefixes(path));
    }
    for path in folders {
        let display = label(path);
        let (parent, name) = display.rsplit_once('/').unwrap_or(("", &display));
        let title = if path.is_empty() {
            "根目录".into()
        } else if name.is_empty() {
            "未命名目录".into()
        } else {
            name.into()
        };
        let detail = if parent.is_empty() {
            "项目根目录".into()
        } else {
            parent.into()
        };
        rows.push(Entry {
            title,
            detail,
            tags: "目录 folder".into(),
            target: Target::Folder(path.into()),
            method: None,
            icon: "folder",
            label: "目录",
        });
    }
    for (i, s) in p.scenarios.iter().enumerate() {
        rows.push(Entry {
            title: label(&s.name),
            detail: format!("自动化测试   ·   {} 个步骤", s.steps.len()),
            tags: "场景 测试 scenario test".into(),
            target: Target::Scene(i),
            method: None,
            icon: "automation",
            label: "场景",
        });
    }
    for (i, &(name, icon)) in crate::sidepages::PAGES.iter().enumerate() {
        let (desc, tags) = SETTINGS.get(i).copied().unwrap_or_default();
        rows.push(Entry {
            title: name.into(),
            detail: desc.into(),
            tags: format!("设置 settings {tags}"),
            target: Target::Setting(i),
            method: None,
            icon,
            label: "设置",
        });
    }
    rows
}
