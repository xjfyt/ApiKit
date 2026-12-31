//! One revision-checked save per drop, even for a large selection. Request IDs
//! are stable on moves; copies never replace steps in automation scenarios.
use super::tree::prefixes;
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

fn paths(p: &Project) -> impl Iterator<Item = &str> {
    p.folders
        .iter()
        .map(String::as_str)
        .chain(p.requests.iter().map(|r| r.folder.as_str()))
}

fn copy_name(name: &str, index: usize) -> String {
    match index {
        1 => format!("{name} 副本"),
        _ => format!("{name} 副本 {index}"),
    }
}

// Include implied ancestors, even when only "a/b/c" is present in storage.
fn destination(w: &Work, folder: Option<&str>, target: &str, copy: bool) -> Result<String, String> {
    let p = w.p();
    if !target.is_empty() && !paths(p).any(|path| under(path, target)) {
        return Err("目标目录已变化，请重新选择".into());
    }
    if !target.is_empty() && target.split('/').any(str::is_empty) {
        return Err("目标路径包含空目录名".into());
    }
    let Some(source) = folder else {
        return Ok(target.to_owned());
    };
    let leaf = source.rsplit('/').next().unwrap_or_default();
    if source.is_empty() || !paths(p).any(|path| under(path, source)) {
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
    let names: HashSet<_> = paths(p)
        .chain(w.tabs.iter().map(|tab| tab.request.folder.as_str()))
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

fn duplicate(p: &Project, changes: &[(usize, String)]) -> Vec<Request> {
    // Preserve display order. Count separately by destination and original
    // name to avoid repeatedly scanning thousands of similarly named items.
    let used: HashSet<_> = p
        .requests
        .iter()
        .map(|r| (r.folder.as_str(), r.name.as_str()))
        .collect();
    let mut added = HashSet::new();
    let mut numbers = HashMap::new();
    changes
        .iter()
        .map(|(index, to)| {
            let original = &p.requests[*index];
            let mut item = original.clone();
            item.id = id();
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
    commit(w, ids, folder, target, copy, Work::save_project)
}

fn commit(
    w: &mut Work,
    ids: &[String],
    folder: Option<&str>,
    target: &str,
    copy: bool,
    save: impl FnOnce(&mut Work) -> Result<(), String>,
) -> Result<(usize, String), String> {
    if w.running.is_some() {
        return Err("请等待自动化测试结束".into());
    }
    let p = w.p();
    let dest = destination(w, folder, target, copy)?;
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
            && paths(p)
                .chain(w.tabs.iter().map(|t| t.request.folder.as_str()))
                .any(|old| {
                    remap(old)
                        .is_some_and(|new| prefixes(&new).count() < prefixes(old).count() + extra)
                })
        {
            return Err("子目录层级过深，请选择更上层的目录".into());
        }
    }
    let mut changes = Vec::new();
    let mut affected = HashMap::new();
    for (i, r) in p.requests.iter().enumerate() {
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
        let changed = copy || r.folder != to;
        if r.id.is_empty() || affected.insert(r.id.as_str(), changed).is_some() {
            return Err("接口标识缺失或重复，请检查项目".into());
        }
        if changed {
            changes.push((i, to));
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
    // Only paths change on existing tabs. Do not publish draft edits as
    // saved content, even when a modified request is being copied.
    let mut tabs = Vec::new();
    for (index, t) in w.tabs.iter().enumerate() {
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
    let mut folders = p.folders.clone();
    if !copy {
        // Imported collections can omit all parent records. Materialize the
        // source directory so moving its last child does not also delete it.
        let mut known: HashSet<_> = p.folders.iter().map(String::as_str).collect();
        if let Some(source) = folder {
            if let Some((parent, _)) = source.rsplit_once('/')
                && !known.contains(parent)
            {
                folders.push(parent.to_owned());
            }
        } else {
            for (index, _) in &changes {
                let path = p.requests[*index].folder.as_str();
                if !path.is_empty() && known.insert(path) {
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
            p.folders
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
    let previous = std::mem::replace(&mut p.folders, folders);
    if copy {
        p.requests.extend(duplicate(p, &changes));
    } else {
        for (index, to) in &mut changes {
            std::mem::swap(&mut p.requests[*index].folder, to);
        }
    }
    if let Err(error) = save(w) {
        let p = &mut w.projects[w.project];
        p.revision = revision;
        p.folders = previous;
        if copy {
            p.requests.truncate(original_len);
        } else {
            for (i, old) in changes {
                p.requests[i].folder = old;
            }
        }
        return Err(error);
    }
    for (i, to) in tabs {
        w.tabs[i].request.folder = to;
    }
    Ok((count, dest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::Tab;
    use apikit_core::Scenario;
    use tokio_util::sync::CancellationToken;

    fn example() -> Work {
        let mut w = Work::new(tokio::runtime::Handle::current(), None, true).unwrap();
        let mut p = Project {
            revision: 7,
            folders: ["订单/北/空", "订单/北区", "仓库/分部", "中央"]
                .map(String::from)
                .to_vec(),
            scenarios: vec![Scenario {
                steps: vec!["1".into(), "2".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        for (key, name, path) in [
            ("1", "列表", "订单/北"),
            ("2", "列表", "订单/北/明细"),
            ("3", "列表", "订单/北区"),
            ("4", "列表 副本", "仓库"),
            ("5", "列表 副本 3", "仓库"),
        ] {
            let mut r = Request::new();
            r.id = key.into();
            r.name = name.into();
            r.folder = path.into();
            r.body = "已保存".into();
            p.requests.push(r);
        }
        let mut draft = Tab::new(p.requests[0].clone());
        draft.pinned = true;
        draft.dirty = true;
        draft.request.body = "未保存".into();
        let mut new = Tab::new(Request::new());
        new.request.folder = "订单/北/明细".into();
        new.dirty = true;
        w.tabs = vec![draft, new];
        w.projects = vec![p];
        w
    }

    #[tokio::test]
    async fn moving_an_implicit_branch_updates_only_paths_in_open_and_saved_data() {
        let mut w = example();
        let result = commit(&mut w, &[], Some("订单/北"), "仓库", false, |w| {
            let p = &mut w.projects[w.project];
            p.revision += 1;
            assert_eq!(p.requests[0].body, "已保存");
            Ok(())
        })
        .unwrap();
        assert_eq!(result, (2, "仓库/北".into()));
        assert_eq!(w.p().revision, 8);
        assert_eq!(w.p().requests[0].folder, "仓库/北");
        assert_eq!(w.p().requests[1].folder, "仓库/北/明细");
        assert_eq!(w.p().requests[2].folder, "订单/北区");
        assert_eq!(w.p().scenarios[0].steps, ["1", "2"]);
        assert!(w.p().folders.contains(&"仓库/北/空".to_string()));
        assert!(w.tabs[0].dirty && w.tabs[0].pinned);
        assert_eq!(w.tabs[0].request.body, "未保存");
        assert_eq!(w.tabs[0].request.folder, "仓库/北");
        assert_eq!(w.tabs[1].request.folder, "仓库/北/明细");
        assert_eq!(
            commit(&mut w, &[], Some("仓库/北/空"), "", false, |_| Ok(())).unwrap(),
            (0, "空".into())
        );
    }

    #[tokio::test]
    async fn copy_names_are_unique_even_for_duplicate_requests_and_existing_numbered_copies() {
        let mut w = example();
        let ids = ["1".into(), "2".into(), "1".into(), "3".into()];
        let result = commit(&mut w, &ids, None, "仓库", true, |_| Ok(())).unwrap();
        assert_eq!(result, (3, "仓库".into()));
        let p = w.p();
        assert_eq!(p.requests[5].name, "列表 副本 2");
        assert_eq!(p.requests[6].name, "列表 副本 4");
        assert_eq!(p.requests[7].name, "列表 副本 5");
        assert_eq!(
            p.requests
                .iter()
                .map(|r| &r.id)
                .collect::<HashSet<_>>()
                .len(),
            8
        );
        assert_eq!(p.requests[5].body, "已保存");
        assert_eq!(p.scenarios[0].steps, ["1", "2"]);
        assert_eq!(w.tabs[0].request.folder, "订单/北");
        assert_eq!(w.tabs[0].request.body, "未保存");
        let branch = commit(&mut w, &[], Some("订单/北"), "订单", true, |_| Ok(())).unwrap();
        assert_eq!(branch, (2, "订单/北 副本".into()));
        assert_eq!(w.p().requests[9].folder, "订单/北 副本/明细");
        let again = commit(&mut w, &[], Some("订单/北"), "订单", true, |_| Ok(())).unwrap();
        assert_eq!(again, (2, "订单/北 副本 2".into()));
    }

    #[tokio::test]
    async fn version_conflicts_roll_back_every_edit_including_empty_directories() {
        let mut w = example();
        let before = w.p().clone();
        for copy in [true, false] {
            for (ids, source) in [
                (vec!["1".into(), "2".into()], None),
                (vec![], Some("订单")),
                (vec![], Some("订单/北/空")),
            ] {
                let error = commit(&mut w, &ids, source, "仓库", copy, |w| {
                    w.projects[w.project].revision += 1;
                    Err("冲突".into())
                });
                assert_eq!(error.unwrap_err(), "冲突");
                assert_eq!(w.p(), &before);
                assert_eq!(w.tabs[0].request.folder, "订单/北");
                assert_eq!(w.tabs[1].request.folder, "订单/北/明细");
            }
        }
    }

    #[tokio::test]
    async fn moving_a_mixed_selection_does_not_overwrite_an_unrelated_draft_path() {
        let mut w = example();
        w.tabs[0].request.folder = "仓库/北/新页".into();
        assert!(commit(&mut w, &[], Some("订单/北"), "仓库", false, |_| Ok(())).is_err());
        let result = commit(
            &mut w,
            &["1".into(), "3".into()],
            None,
            "订单/北",
            false,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(result, (1, "订单/北".into()));
        assert_eq!(w.p().requests[2].folder, "订单/北");
        assert_eq!(w.tabs[0].request.folder, "仓库/北/新页");
    }

    #[tokio::test]
    async fn moving_the_last_child_keeps_implicit_source_folders() {
        let mut w = example();
        commit(&mut w, &["2".into()], None, "中央", false, |_| Ok(())).unwrap();
        assert!(w.p().folders.iter().any(|p| p == "订单/北/明细"));
        commit(&mut w, &[], Some("订单/北"), "", false, |_| Ok(())).unwrap();
        assert!(w.p().folders.iter().any(|p| p == "订单"));
        assert!(w.p().folders.iter().any(|p| p == "北/明细"));
    }

    #[tokio::test]
    async fn legacy_paths_accept_requests_without_merging_or_flattening_subtrees() {
        let mut w = example();
        let deep = ["层"; 32].join("/");
        let leaf = format!("{deep}/旧接口");
        w.projects[0]
            .folders
            .extend([deep.clone(), leaf.clone(), "订单//旧版".into()]);
        let reject = |_: &mut Work| -> Result<(), String> { panic!("不可保存无效操作") };
        assert!(commit(&mut w, &[], Some("订单"), &leaf, false, reject).is_err());
        assert!(
            commit(
                &mut w,
                &[],
                Some("订单"),
                &["层"; 31].join("/"),
                true,
                reject
            )
            .is_err()
        );
        assert!(commit(&mut w, &[], Some("订单//旧版"), "", false, reject).is_err());
        commit(&mut w, &["1".into()], None, &leaf, false, |_| Ok(())).unwrap();
        assert_eq!(w.p().requests[0].folder, leaf);
        commit(&mut w, &[], Some(&deep), "仓库", false, |_| Ok(())).unwrap();
        assert_eq!(w.p().requests[0].folder, leaf);
        assert!(w.p().folders.contains(&leaf));
    }

    #[tokio::test]
    async fn stale_selections_cycles_collisions_and_active_runs_are_rejected_before_save() {
        let mut w = example();
        w.projects[0].folders.push("仓库/北/空".into());
        let before = w.p().clone();
        let reject = |_: &mut Work| -> Result<(), String> { panic!("不可保存无效操作") };
        for (source, target) in [
            ("订单", "订单"),
            ("订单", "订单/北/明细"),
            ("订单/北", "仓库"),
            ("订单/北", "订单"),
            ("订单/北", "不存在"),
            ("", "订单"),
            ("不存在", "仓库"),
        ] {
            assert!(commit(&mut w, &[], Some(source), target, false, reject).is_err());
        }
        let ids = ["1".into(), "不存在".into()];
        assert!(commit(&mut w, &ids, None, "仓库", false, reject).is_err());
        w.running = Some(CancellationToken::new());
        assert!(commit(&mut w, &ids[..1], None, "仓库", false, reject).is_err());
        w.running = None;
        w.tabs[0].running = Some(("发送中".into(), CancellationToken::new()));
        assert!(commit(&mut w, &ids[..1], None, "仓库", false, reject).is_err());
        assert_eq!(w.p(), &before);
        w.tabs[0].running = None;
        assert_eq!(
            commit(&mut w, &ids[..1], None, "", false, |_| Ok(())).unwrap(),
            (1, String::new())
        );
        assert!(w.tabs[0].request.folder.is_empty());
        assert!(w.p().requests[0].folder.is_empty());
    }
}
