//! Desktop pull preview. Compare two portable snapshots by their wire IDs.
//! Keep short display names only; neither payloads nor request URLs belong here.
use apikit_core::Project;
use std::collections::HashMap;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Added,
    Edited,
    Removed,
}

#[derive(Debug)]
pub(super) struct Change {
    pub kind: Kind,
    pub resource: &'static str,
    pub name: String,
}

#[derive(Default)]
pub(super) struct Counts {
    pub added: usize,
    pub edited: usize,
    pub removed: usize,
}

pub(super) fn counts(list: &[Change]) -> Counts {
    let mut tally = Counts::default();
    for item in list {
        match item.kind {
            Kind::Added => tally.added += 1,
            Kind::Edited => tally.edited += 1,
            Kind::Removed => tally.removed += 1,
        }
    }
    tally
}

fn display_name(value: &str) -> &str {
    let name = value.trim();
    if name.is_empty() {
        "未命名"
    } else if name.len() > 512
        || name.contains("://")
        || name.contains(['?', '=', '\\'])
        || name.starts_with('/')
        || name.chars().any(char::is_control)
    {
        "名称已隐藏"
    } else {
        name
    }
}

fn entry(kind: Kind, resource: &'static str, name: &str) -> Change {
    Change {
        kind,
        resource,
        name: display_name(name).into(),
    }
}

// Preserve project order within each group. Adding/removing an item can shift
// every following index. Only count a reorder among surviving IDs.
fn items<T: PartialEq>(
    out: &mut Vec<Change>,
    group: &'static str,
    before: &[T],
    after: &[T],
    key: fn(&T) -> &str,
    describe: fn(&T) -> (&'static str, &str),
) {
    if before == after {
        return;
    }
    let mut old: HashMap<_, _> = before
        .iter()
        .enumerate()
        .map(|(i, item)| (key(item), (i, item)))
        .collect();
    let mut last = 0;
    let mut moved = false;
    for item in after {
        let (resource, name) = describe(item);
        match old.remove(key(item)) {
            Some((i, original)) => {
                moved |= i < last;
                last = i;
                if item != original {
                    let previous = describe(original).1;
                    let mut change = entry(Kind::Edited, resource, name);
                    if previous != name {
                        change.name = format!("{} → {}", display_name(previous), change.name);
                    }
                    out.push(change);
                }
            }
            None => out.push(entry(Kind::Added, resource, name)),
        }
    }
    for item in before {
        if old.contains_key(key(item)) {
            let (resource, name) = describe(item);
            out.push(entry(Kind::Removed, resource, name));
        }
    }
    if moved {
        out.push(entry(Kind::Edited, group, "显示顺序"));
    }
}

pub(super) fn changes(before: &Project, after: &Project) -> Vec<Change> {
    use Kind::*;
    let mut out = Vec::new();
    if before.name != after.name {
        out.push(entry(Edited, "项目设置", "项目名称"));
    }
    if before.description != after.description {
        out.push(entry(Edited, "项目设置", "项目简介"));
    }
    items(
        &mut out,
        "模块",
        &before.modules,
        &after.modules,
        |v| &v.id,
        |v| ("模块", &v.name),
    );
    items(
        &mut out,
        "接口目录",
        &before.folders,
        &after.folders,
        |v| v,
        |v| ("接口目录", v),
    );
    let requests_start = out.len();
    items(
        &mut out,
        "接口",
        &before.requests,
        &after.requests,
        |v| &v.id,
        |v| (if v.quick { "快捷请求" } else { "接口" }, &v.name),
    );
    // A promoted quick request retains its ID, so compare before grouping.
    out[requests_start..].sort_by_key(|c| c.resource == "快捷请求");
    items(
        &mut out,
        "文档",
        &before.documents,
        &after.documents,
        |v| &v.id,
        |v| ("文档", &v.name),
    );
    // Models are keyed by schema name. A move to another module is visible
    // even when the schema itself has not changed.
    for (name, next) in &after.models {
        let kind = match before.models.get(name) {
            None => Added,
            Some(old)
                if before.model_modules.get(name) != after.model_modules.get(name)
                    || serde_json::to_vec(old).ok() != serde_json::to_vec(next).ok() =>
            {
                Edited
            }
            Some(_) => continue,
        };
        out.push(entry(kind, "数据模型", name));
    }
    for name in before.models.keys() {
        if !after.models.contains_key(name) {
            out.push(entry(Removed, "数据模型", name));
        }
    }
    items(
        &mut out,
        "场景用例",
        &before.scenarios,
        &after.scenarios,
        |v| &v.id,
        |v| ("场景用例", &v.name),
    );
    items(
        &mut out,
        "测试套件",
        &before.suites,
        &after.suites,
        |v| &v.id,
        |v| ("测试套件", &v.name),
    );
    items(
        &mut out,
        "静态数据",
        &before.datasets,
        &after.datasets,
        |v| &v.id,
        |v| ("静态数据", &v.name),
    );
    out
}
