//! Collect property names only. RawValue borrows each member of the saved
//! body without decoding literal values, examples or private material.
use super::context;
use apikit_core::{Project, Request, store};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

pub(super) fn collect(
    project: &Project,
    req: &Request,
    path: &[String],
    mut offer: impl FnMut(&str) -> bool,
) {
    let mut budget = 256 * 1024;
    let mut scans = 1024 * 1024;
    for saved in project.requests.iter().take(200) {
        if saved.id == req.id
            || saved.body_kind != "json"
            || saved.module_id != req.module_id
            || saved.body.is_empty()
            || saved.body.len() > budget
        {
            continue;
        }
        budget -= saved.body.len();
        let Some(body) = context::mask_variables(&saved.body) else {
            continue;
        };
        if !visit(&body, path, &mut scans, &mut offer) {
            break;
        }
    }
}

fn visit(
    text: &str,
    path: &[String],
    budget: &mut usize,
    offer: &mut impl FnMut(&str) -> bool,
) -> bool {
    // Repeated descent into nested RawValues also counts against a budget,
    // even if all levels belong to a single saved request.
    if text.len() > *budget {
        return false;
    }
    *budget -= text.len();
    if let Some((first, rest)) = path.split_first()
        && first.is_empty()
    {
        let Ok(array) = serde_json::from_str::<Vec<&RawValue>>(text) else {
            return true;
        };
        return array
            .into_iter()
            .take(24)
            .all(|v| visit(v.get(), rest, budget, offer));
    }
    let Ok(obj) = serde_json::from_str::<BTreeMap<String, &RawValue>>(text) else {
        return true;
    };
    if let Some((key, rest)) = path.split_first() {
        return obj
            .get(key)
            .is_none_or(|v| visit(v.get(), rest, budget, offer));
    }
    obj.into_iter()
        .all(|(k, v)| v.get().contains(store::PRIVATE) || offer(&k))
}
