//! Existing projects keep their unqualified folder names. The empty module id
//! refers to that original namespace, including any implicit ancestors.
use super::*;
use apikit_core::{Project, Request, store};

pub fn folders<'a>(project: &'a Project, module: &str) -> &'a [String] {
    if module.is_empty() {
        return &project.folders;
    }
    project
        .modules
        .iter()
        .find(|m| m.id == module)
        .map(|m| m.folders.as_slice())
        .unwrap_or_default()
}

pub(super) fn folders_mut<'a>(
    project: &'a mut Project,
    module: &str,
) -> Result<&'a mut Vec<String>, String> {
    if module.is_empty() {
        return Ok(&mut project.folders);
    }
    project
        .modules
        .iter_mut()
        .find(|m| m.id == module)
        .map(|m| &mut m.folders)
        .ok_or_else(|| "原模块不存在，请重新选择".into())
}

pub fn new_request(w: &Work) -> Request {
    Request {
        quick: true,
        module_id: w.library.module_id.clone(),
        ..Request::new()
    }
}

pub fn validate_path(path: &str) -> Result<(), String> {
    if path.split('/').any(|part| part.trim().is_empty()) {
        return Err("请填写目录名，层级之间用 / 分隔".into());
    }
    if path.split('/').count() > prefixes(path).count() {
        return Err("目录最多支持 32 层".into());
    }
    Ok(())
}

pub(super) fn check_folder(p: &Project, module: &str, path: &str) -> Result<(), String> {
    validate_path(path)?;
    if folders(p, module)
        .iter()
        .chain(
            p.requests
                .iter()
                .filter(|q| q.module_id == module && !q.quick)
                .map(|q| &q.folder),
        )
        .any(|existing| existing.starts_with(path) && prefixes(existing).any(|p| p == path))
    {
        return Err("目录已存在".into());
    }
    Ok(())
}

pub fn create_folder(w: &mut Work, path: String) -> Result<(), String> {
    check_folder(w.p(), &w.library.module_id, &path)?;
    let revision = w.p().revision;
    folders_mut(&mut w.projects[w.project], &w.library.module_id)?.push(path.clone());
    if let Err(e) = w.save_project() {
        let p = &mut w.projects[w.project];
        folders_mut(p, &w.library.module_id)?.pop();
        p.revision = revision;
        return Err(e);
    }
    reveal_folder(w, &path);
    Ok(())
}

pub fn save_request(w: &mut Work) -> Result<bool, String> {
    let req = w.tab().request.clone();
    commit(&mut w.projects[w.project], req, store::save_with_feedback)
}

// A stale revision must leave the sidebar and the saved version unchanged,
// including implicit folders and the distinction between drafts and endpoints.
fn commit(
    p: &mut Project,
    req: Request,
    save: impl FnOnce(&mut Project) -> Result<bool, String>,
) -> Result<bool, String> {
    let module = req.module_id.clone();
    let revision = p.revision;
    let dirs = folders_mut(p, &module)?;
    let added = !req.quick && !req.folder.is_empty() && !dirs.contains(&req.folder);
    if added {
        dirs.push(req.folder.clone());
    }
    let old = if let Some(i) = p.requests.iter().position(|q| q.id == req.id) {
        Some((i, std::mem::replace(&mut p.requests[i], req)))
    } else {
        p.requests.push(req);
        None
    };
    let result = save(p);
    if result.is_err() {
        p.revision = revision;
        if let Some((i, old)) = old {
            p.requests[i] = old;
        } else {
            p.requests.pop();
        }
        if added {
            folders_mut(p, &module)?.pop();
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::Module;

    #[test]
    fn save_updates_exactly_one_module_and_rolls_back_conflicts() {
        let mut p = Project {
            modules: vec![Module {
                id: "warehouse".into(),
                ..Default::default()
            }],
            folders: vec!["物料".into()],
            ..Default::default()
        };
        let mut q = Request {
            module_id: "warehouse".into(),
            quick: true,
            ..Request::new()
        };
        commit(&mut p, q.clone(), |_| Ok(false)).unwrap();
        assert!(check_folder(&p, "warehouse", "物料").is_ok());
        assert!(check_folder(&p, "", "物料").is_err());
        let before = p.clone();
        q.quick = false;
        q.folder = "采购/物料".into();
        assert!(commit(&mut p, q.clone(), |_| Err("版本冲突".into())).is_err());
        assert_eq!(p, before);
        commit(&mut p, q.clone(), |_| Ok(false)).unwrap();
        assert_eq!(p.requests.len(), 1);
        assert!(!p.requests[0].quick);
        assert_eq!(folders(&p, "warehouse"), ["采购/物料"]);
        assert!(check_folder(&p, "warehouse", "采购").is_err());
        assert_eq!(p.folders, ["物料"]);
        q.module_id = "gone".into();
        assert!(commit(&mut p, q, |_| panic!()).is_err());
        assert_eq!(p.requests[0].module_id, "warehouse");
    }
}
