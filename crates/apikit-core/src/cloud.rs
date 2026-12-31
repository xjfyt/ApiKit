//! Shared opt-in synchronization boundary. A cloud revision, a local SQLite
//! revision and the stable resource identifiers are independent of each other.
pub mod delta;
mod privacy;
pub mod public_host;
mod text_filter;

/// Use the same free-text rules for local previews and shared snapshots,
/// including common credential patterns and private filesystem paths.
pub fn private_text(text: &str) -> bool {
    text_filter::private(text)
}

use crate::{Project, id, import};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

// A new local copy must not share tab/widget IDs with the source project.
// Keep the namespace reversible so repeated push/pull cycles retain wire IDs.
fn map_ids(
    p: &mut Project,
    mut map: impl FnMut(&mut String) -> Result<(), String>,
) -> Result<(), String> {
    for key in p
        .requests
        .iter_mut()
        .map(|v| &mut v.id)
        .chain(p.modules.iter_mut().map(|v| &mut v.id))
        .chain(p.documents.iter_mut().map(|v| &mut v.id))
        .chain(p.datasets.iter_mut().map(|v| &mut v.id))
        .chain(p.scenarios.iter_mut().map(|v| &mut v.id))
        .chain(p.suites.iter_mut().map(|v| &mut v.id))
    {
        map(key)?;
    }
    for owner in p
        .requests
        .iter_mut()
        .map(|v| &mut v.module_id)
        .chain(p.documents.iter_mut().map(|v| &mut v.module_id))
        .chain(p.model_modules.values_mut())
        .chain(p.scenarios.iter_mut().map(|v| &mut v.dataset_id))
        .filter(|id| !id.is_empty())
    {
        map(owner)?;
    }
    for reference in p
        .scenarios
        .iter_mut()
        .flat_map(|s| &mut s.steps)
        .chain(p.suites.iter_mut().flat_map(|s| &mut s.scene_ids))
    {
        map(reference)?;
    }
    Ok(())
}

/// Build an idempotent, portable snapshot. No machine settings, environment
/// bindings, history or reports are included. Free text still requires review.
pub fn snapshot(project: &Project) -> Result<Project, String> {
    let mut out = privacy::clean(project)?;
    let prefix = format!("{}~", project.id);
    map_ids(&mut out, |key| {
        if !project.id.is_empty() && key.starts_with(&prefix) {
            key.drain(..prefix.len());
        }
        if key.is_empty()
            || key.len() > 128
            || !key
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.'))
            || text_filter::private(key)
        {
            return Err("云端资源标识格式无效".into());
        }
        Ok(())
    })?;
    import::validate(&out)?;
    Ok(out)
}

fn localize(remote: &Project, local: &Project) -> Result<Project, String> {
    let mut out = snapshot(remote)?;
    let native: HashSet<_> = local
        .requests
        .iter()
        .map(|v| &v.id)
        .chain(local.modules.iter().map(|v| &v.id))
        .chain(local.documents.iter().map(|v| &v.id))
        .chain(local.datasets.iter().map(|v| &v.id))
        .chain(local.scenarios.iter().map(|v| &v.id))
        .chain(local.suites.iter().map(|v| &v.id))
        .collect();
    map_ids(&mut out, |key| {
        if !native.contains(key) {
            *key = format!("{}~{key}", local.id);
        }
        Ok(())
    })?;
    out.id.clone_from(&local.id);
    out.revision = local.revision;
    Ok(out)
}

/// Import without accepting remote database identifiers or local-only state.
/// The caller explicitly saves the returned project as a new record.
pub fn local_copy(remote: &Project) -> Result<Project, String> {
    localize(
        remote,
        &Project {
            id: id(),
            ..Default::default()
        },
    )
}

const CONFLICT: &str = "云端修改涉及本机专有内容或私密值，请另存副本核对";

// Preserve the complete original object only if the cloud definition is
// unchanged. In particular, never splice credentials onto a modified URL.
fn preserve<T: Clone + PartialEq>(
    incoming: &mut Vec<T>,
    originals: &[T],
    published: &[T],
    key: impl Fn(&T) -> &str,
) -> Result<(), String> {
    let baseline: HashMap<_, _> = published.iter().map(|v| (key(v), v)).collect();
    let changes: HashMap<_, _> = incoming
        .iter()
        .enumerate()
        .map(|(i, v)| (key(v), i))
        .collect();
    let mut restore = Vec::new();
    let mut local_only = Vec::new();
    for (index, item) in originals.iter().enumerate() {
        let old = baseline.get(key(item)).copied();
        if old == Some(item) {
            continue;
        }
        match (old, changes.get(key(item)).copied()) {
            (None, None) => local_only.push((index, item)),
            (Some(safe), Some(i)) if &incoming[i] == safe => restore.push((i, item)),
            _ => return Err(CONFLICT.into()),
        }
    }
    for (i, item) in restore {
        incoming[i].clone_from(item);
    }
    if !local_only.is_empty() {
        let mut shared = std::mem::take(incoming).into_iter();
        incoming.reserve(shared.len() + local_only.len());
        for (index, item) in local_only {
            incoming.extend(shared.by_ref().take(index.saturating_sub(incoming.len())));
            incoming.push(item.clone());
        }
        incoming.extend(shared);
    }
    Ok(())
}

fn changed<'a, T: PartialEq>(
    old: &[T],
    new: &'a [T],
    key: impl Fn(&T) -> &str,
) -> HashSet<&'a str> {
    let baseline: HashMap<_, _> = old.iter().map(|v| (key(v), v)).collect();
    new.iter()
        .filter(|v| baseline.get(key(v)) != Some(v))
        .map(&key)
        .collect()
}

// A previous step's captures or a dataset may determine the destination of
// another request. Do not combine private inputs and a changed execution path.
fn protect_scenarios(local: &Project, base: &Project, out: &Project) -> Result<(), String> {
    let affected = |a: &Project, b: &Project| {
        let requests = changed(&a.requests, &b.requests, |v| &v.id);
        let datasets = changed(&a.datasets, &b.datasets, |v| &v.id);
        let scenes = changed(&a.scenarios, &b.scenarios, |v| &v.id);
        let scenes = out
            .scenarios
            .iter()
            .filter(|s| {
                scenes.contains(s.id.as_str())
                    || datasets.contains(s.dataset_id.as_str())
                    || s.steps.iter().any(|key| requests.contains(key.as_str()))
            })
            .map(|s| &s.id)
            .collect::<HashSet<_>>();
        // A suite can indirectly start a scenario with local credentials.
        // Track affected suites separately as IDs are scoped by resource kind.
        let suites = changed(&a.suites, &b.suites, |v| &v.id);
        let suites = out
            .suites
            .iter()
            .filter(|s| {
                suites.contains(s.id.as_str()) || s.scene_ids.iter().any(|key| scenes.contains(key))
            })
            .map(|s| &s.id)
            .collect::<HashSet<_>>();
        (scenes, suites)
    };
    let (private_scenes, private_suites) = affected(base, local);
    let (new_scenes, new_suites) = affected(local, out);
    if !private_scenes.is_disjoint(&new_scenes) || !private_suites.is_disjoint(&new_suites) {
        return Err(CONFLICT.into());
    }
    Ok(())
}

/// Reconcile an explicitly confirmed update of an existing binding. The caller
/// must first verify the server/project binding, version and last snapshot hash.
/// The returned copy keeps the current local revision for store::save's CAS.
pub fn apply_update(local: &Project, remote: &Project) -> Result<Project, String> {
    if local.id.is_empty() {
        return Err("请先选择本机项目".into());
    }
    let base = privacy::clean(local)?;
    let mut out = localize(remote, local)?;
    let execution_changed = out.requests != base.requests
        || out.datasets != base.datasets
        || out.scenarios != base.scenarios
        || out.suites != base.suites;
    preserve(&mut out.requests, &local.requests, &base.requests, |v| {
        &v.id
    })?;
    preserve(&mut out.scenarios, &local.scenarios, &base.scenarios, |v| {
        &v.id
    })?;
    preserve(&mut out.suites, &local.suites, &base.suites, |v| &v.id)?;
    preserve(&mut out.datasets, &local.datasets, &base.datasets, |v| {
        &v.id
    })?;
    preserve(&mut out.documents, &local.documents, &base.documents, |v| {
        &v.id
    })?;
    preserve(&mut out.modules, &local.modules, &base.modules, |v| &v.id)?;
    if execution_changed {
        protect_scenarios(local, &base, &out)?;
    }
    if local.description != base.description {
        if out.description != base.description {
            return Err(CONFLICT.into());
        }
        out.description.clone_from(&local.description);
    }
    for (name, value) in &local.models {
        if base.models.get(name) != Some(value) {
            if out.models.get(name) != base.models.get(name) {
                return Err(CONFLICT.into());
            }
            out.models.insert(name.clone(), value.clone());
        }
    }
    out.environments.clone_from(&local.environments);
    // New definitions should not implicitly run with the user's local values.
    if !execution_changed
        || !local.environments.iter().any(|env| {
            env.id == local.active_env && env.vars.iter().any(|r| r.enabled && !r.key.is_empty())
        })
    {
        out.active_env.clone_from(&local.active_env);
    }
    out.history.clone_from(&local.history);
    out.reports.clone_from(&local.reports);
    import::validate(&out).map_err(|_| CONFLICT.to_owned())?;
    Ok(out)
}
