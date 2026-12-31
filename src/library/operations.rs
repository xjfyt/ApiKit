//! One revision-checked save per drop, even for a large selection. Request IDs
//! are stable on moves; copies never replace steps in automation scenarios.
use super::{folders, folders_mut, tree::prefixes};
use crate::workbench::Work;
use apikit_core::{Project, Request, id};
use std::collections::{HashMap, HashSet};

fn under(path: &str, folder: &str) -> bool {
    // Legacy paths may contain extra separators or a long tail displayed as
    // a single leaf. Never include a sibling just because its text matches.
    path == folder
        || path.strip_prefix(folder).is_some_and(|tail| {
            tail.starts_with('/') && prefixes(path).any(|prefix| prefix == folder)
        })
}

fn paths(w: &Work) -> impl Iterator<Item = &str> {
    let module = &w.library.module_id;
    folders(w.p(), module).iter().map(String::as_str).chain(
        w.p()
            .requests
            .iter()
            .filter(|r| !r.quick && r.module_id == *module)
            .map(|r| r.folder.as_str()),
    )
}

fn draft_paths(w: &Work) -> impl Iterator<Item = &str> {
    w.tabs
        .iter()
        .map(|t| &t.request)
        .filter(|r| !r.quick && r.module_id == w.library.module_id)
        .map(|r| r.folder.as_str())
}

fn copy_name(name: &str, index: usize) -> String {
    match index {
        1 => format!("{name} 副本"),
        _ => format!("{name} 副本 {index}"),
    }
}

// Include implied ancestors, even when only "a/b/c" is present in storage.
fn destination(w: &Work, folder: Option<&str>, target: &str, copy: bool) -> Result<String, String> {
    if !target.is_empty() && !paths(w).any(|path| under(path, target)) {
        return Err("目标目录已变化，请重新选择".into());
    }
    if !target.is_empty() && target.split('/').any(str::is_empty) {
        return Err("目标路径包含空目录名".into());
    }
    let Some(source) = folder else {
        return Ok(target.to_owned());
    };
    let leaf = source.rsplit('/').next().unwrap_or_default();
    if source.is_empty() || !paths(w).any(|path| under(path, source)) {
        return Err("无法找到要操作的目录".into());
    }
    if source.split('/').any(str::is_empty) {
        return Err("源路径包含空目录名".into());
    }
    if source.split('/').count() != prefixes(source).count() {
        return Err("源路径过深，请单独移动接口".into());
    }
    if under(target, source) {
        return Err("不能放入自身或下级目录".into());
    }
    let base = if target.is_empty() {
        String::new()
    } else {
        format!("{target}/")
    };
    let path = format!("{base}{leaf}");
    if !target.is_empty() && !under(&path, target) {
        return Err("目标路径过深，不能再添加子目录".into());
    }
    if !copy && source == path {
        return Err("已在目标目录中".into());
    }
    let names: HashSet<_> = paths(w)
        .chain(draft_paths(w))
        .filter_map(|path| path.strip_prefix(&base)?.split('/').next())
        .collect();
    if !names.contains(leaf) {
        return Ok(path);
    }
    if !copy {
        return Err("目标位置已有同名目录，未合并或覆盖".into());
    }
    let mut index = 1;
    loop {
        let next = copy_name(leaf, index);
        if !names.contains(next.as_str()) {
            return Ok(format!("{base}{next}"));
        }
        index += 1;
    }
}

fn duplicate(p: &Project, module: &str, changes: &[(usize, String, bool)]) -> Vec<Request> {
    // Preserve display order. Count separately by destination and original
    // name to avoid repeatedly scanning thousands of similarly named items.
    let used: HashSet<_> = p
        .requests
        .iter()
        .filter(|r| !r.quick && r.module_id == module)
        .map(|r| (r.folder.as_str(), r.name.as_str()))
        .collect();
    let mut added = HashSet::new();
    let mut numbers = HashMap::new();
    changes
        .iter()
        .map(|(index, to, _)| {
            let original = &p.requests[*index];
            let mut item = original.clone();
            item.id = id();
            item.quick = false;
            item.folder.clone_from(to);
            let n = numbers
                .entry((to.as_str(), original.name.as_str()))
                .or_insert(0);
            loop {
                *n += 1;
                let name = copy_name(&original.name, *n);
                if !used.contains(&(to.as_str(), name.as_str()))
                    && added.insert((to.as_str(), name.clone()))
                {
                    item.name = name;
                    break;
                }
            }
            item
        })
        .collect()
}

pub(super) fn transfer(
    w: &mut Work,
    ids: &[String],
    folder: Option<&str>,
    target: &str,
    copy: bool,
) -> Result<(usize, String), String> {
    commit_to(
        w,
        ids,
        folder,
        Target::Folder { target, copy },
        Work::save_project,
    )
}

pub(super) fn change_module(w: &mut Work, id: &str, module: &str) -> Result<(), String> {
    commit_to(
        w,
        &[id.to_owned()],
        None,
        Target::Module(module),
        Work::save_project,
    )?;
    Ok(())
}

enum Target<'a> {
    Folder { target: &'a str, copy: bool },
    Module(&'a str),
}

fn commit_to(
    w: &mut Work,
    ids: &[String],
    folder: Option<&str>,
    target: Target<'_>,
    save: impl FnOnce(&mut Work) -> Result<(), String>,
) -> Result<(usize, String), String> {
    if w.running.is_some() {
        return Err("请等待自动化测试结束".into());
    }
    let p = w.p();
    let module = w.library.module_id.clone();
    // Filing a quick request into a folder promotes it. Switching modules
    // preserves the request kind and puts it at the destination root.
    let (dest, copy, next) = match target {
        Target::Folder { target, copy } => (destination(w, folder, target, copy)?, copy, None),
        Target::Module(id) => {
            if id == module {
                return Err("已在目标模块中".into());
            }
            if !id.is_empty() && !p.modules.iter().any(|m| m.id == id) {
                return Err("目标模块已变化，请重新选择".into());
            }
            (String::new(), false, Some(id))
        }
    };
    let selection: HashSet<_> = ids.iter().map(String::as_str).collect();
    let remap = |path: &str| {
        folder
            .filter(|prefix| under(path, prefix))
            .map(|prefix| format!("{dest}{}", &path[prefix.len()..]))
    };
    // A taller tree must not collapse an existing child into a sibling.
    if let Some(source) = folder {
        let extra = prefixes(&dest)
            .count()
            .saturating_sub(prefixes(source).count());
        if extra > 0
            && paths(w).chain(draft_paths(w)).any(|old| {
                remap(old).is_some_and(|new| prefixes(&new).count() < prefixes(old).count() + extra)
            })
        {
            return Err("子目录层级过深，请选择更上层的目录".into());
        }
    }
    let mut changes = Vec::new();
    let mut affected = HashMap::new();
    for (i, r) in p.requests.iter().enumerate() {
        if r.module_id != module || (folder.is_some() && r.quick) {
            continue;
        }
        let to = if folder.is_some() {
            let Some(path) = remap(&r.folder) else {
                continue;
            };
            path
        } else if selection.contains(r.id.as_str()) {
            dest.clone()
        } else {
            continue;
        };
        let changed = copy || next.is_some() || r.quick || r.folder != to;
        if r.id.is_empty() || affected.insert(r.id.as_str(), changed).is_some() {
            return Err("接口标识缺失或重复，请检查项目".into());
        }
        if changed {
            changes.push((i, to, r.quick));
        }
    }
    if folder.is_none() {
        if selection.is_empty() || affected.len() != selection.len() {
            return Err("选中的接口已变化，请重新选择".into());
        }
        if changes.is_empty() {
            return Err("已在目标目录中".into());
        }
    }
    // Only location metadata changes on existing tabs. Do not publish draft edits as
    // saved content, even when a modified request is being copied.
    let mut tabs = Vec::new();
    for (index, t) in w.tabs.iter().enumerate() {
        if t.request.module_id != module || (folder.is_some() && t.request.quick) {
            continue;
        }
        let to = if folder.is_some() {
            remap(&t.request.folder)
        } else {
            (affected.get(t.request.id.as_str()) == Some(&true)).then(|| dest.clone())
        };
        if t.running.is_some() && (to.is_some() || affected.contains_key(t.request.id.as_str())) {
            return Err("请等待选中的请求结束".into());
        }
        if let Some(path) = to
            && !copy
        {
            tabs.push((index, path));
        }
    }
    let current = folders(p, &module);
    let mut folders = current.to_vec();
    if !copy {
        // Imported collections can omit all parent records. Materialize the
        // source directory so moving its last child does not also delete it.
        let mut known: HashSet<_> = current.iter().map(String::as_str).collect();
        if let Some(source) = folder {
            if let Some((parent, _)) = source.rsplit_once('/')
                && !known.contains(parent)
            {
                folders.push(parent.to_owned());
            }
        } else {
            for (index, _, quick) in &changes {
                let path = p.requests[*index].folder.as_str();
                if !quick && !path.is_empty() && known.insert(path) {
                    folders.push(path.to_owned());
                }
            }
        }
    }
    if let Some(source) = folder {
        if !copy {
            folders.retain(|path| !under(path, source));
        }
        folders.push(dest.clone());
        folders.extend(
            current
                .iter()
                .filter(|path| path.as_str() != source)
                .filter_map(|path| remap(path)),
        );
    } else if !dest.is_empty() && !folders.contains(&dest) {
        folders.push(dest.clone());
    }
    // Keep a small undo log instead of cloning the entire history, responses
    // and request bodies just to restore paths on a version conflict.
    let count = changes.len();
    let p = &mut w.projects[w.project];
    let original_len = p.requests.len();
    let revision = p.revision;
    let previous = std::mem::replace(folders_mut(p, &module)?, folders);
    let update_location = |r: &mut Request| {
        if let Some(id) = next {
            id.clone_into(&mut r.module_id);
        } else {
            r.quick = false;
        }
    };
    if copy {
        p.requests.extend(duplicate(p, &module, &changes));
    } else {
        for (index, to, _) in &mut changes {
            std::mem::swap(&mut p.requests[*index].folder, to);
            update_location(&mut p.requests[*index]);
        }
    }
    if let Err(error) = save(w) {
        let p = &mut w.projects[w.project];
        p.revision = revision;
        *folders_mut(p, &module)? = previous;
        if copy {
            p.requests.truncate(original_len);
        } else {
            for (i, old, quick) in changes {
                p.requests[i].folder = old;
                p.requests[i].quick = quick;
                p.requests[i].module_id.clone_from(&module);
            }
        }
        return Err(error);
    }
    for (i, to) in tabs {
        w.tabs[i].request.folder = to;
        update_location(&mut w.tabs[i].request);
    }
    Ok((count, dest))
}

#[cfg(test)]
mod tests;
