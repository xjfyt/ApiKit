//! Resource-level deltas between public snapshots. Never address data by array
//! position: modules, steps and suites refer to stable wire identifiers.
use super::snapshot;
use crate::Project;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const BAD: &str = "云端增量校验失败，请重新拉取完整版本";

fn fingerprint(p: &Project) -> Option<String> {
    let bytes = serde_json::to_vec(p).ok()?;
    if bytes.len() > MAX_BYTES || &snapshot(p).ok()? != p {
        return None;
    }
    Some(format!("{:x}", Sha256::digest(bytes)))
}

// The optional order doubles as a manifest. Omitting an old ID from it deletes
// that resource. Updates without insertions, deletions or moves omit it entirely.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rows<T> {
    set: Vec<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<Vec<String>>,
}

fn rows<T: PartialEq + Serialize>(
    delta: &mut Value,
    field: &str,
    before: &[T],
    after: &[T],
    key: impl Fn(&T) -> &str,
) {
    if before == after {
        return;
    }
    let old: HashMap<_, _> = before.iter().map(|r| (key(r), r)).collect();
    let order = before
        .iter()
        .map(&key)
        .ne(after.iter().map(&key))
        .then(|| after.iter().map(|r| key(r).to_owned()).collect());
    let set = after
        .iter()
        .filter(|r| old.get(key(r)) != Some(r))
        .collect();
    delta[field] = json!(Rows { set, order });
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entries<T> {
    set: BTreeMap<String, T>,
    remove: Vec<String>,
}

fn entries<T: Serialize>(
    delta: &mut Value,
    field: &str,
    before: &BTreeMap<String, T>,
    after: &BTreeMap<String, T>,
) {
    // A nested JSON Schema can change property order without changing Value
    // equality. Retain such edits because order is visible in the model reader.
    let set: BTreeMap<_, _> = after
        .iter()
        .filter(|(k, v)| {
            before
                .get(*k)
                .is_none_or(|b| serde_json::to_vec(b).ok() != serde_json::to_vec(v).ok())
        })
        .map(|(k, v)| (k.clone(), v))
        .collect();
    let remove: Vec<_> = before
        .keys()
        .filter(|k| !after.contains_key(*k))
        .cloned()
        .collect();
    if !set.is_empty() || !remove.is_empty() {
        delta[field] = json!(Entries { set, remove });
    }
}

/// Produce a versioned change document. Null tells the caller to send a full
/// public snapshot instead, never a patch of a local project or its settings.
pub fn between(base: &Project, current: &Project) -> Value {
    let Some(source) = fingerprint(base) else {
        return Value::Null;
    };
    // One verified immutable snapshot can serve both sides of a no-op pull.
    // Value equality is insufficient: model property order affects the bytes.
    if std::ptr::eq(base, current) {
        return json!({"schema":1, "source":source, "result":source});
    }
    let Some(result) = fingerprint(current) else {
        return Value::Null;
    };
    let mut delta = json!({"schema":1, "source":source, "result":result});
    if base.name != current.name {
        delta["name"] = json!(current.name);
    }
    if base.description != current.description {
        delta["description"] = json!(current.description);
    }
    if base.folders != current.folders {
        delta["folders"] = json!(current.folders);
    }
    macro_rules! collections {
        ($($field:ident),+) => {$(
            rows(&mut delta,stringify!($field),&base.$field,&current.$field,|r| &r.id);
        )+};
    }
    collections!(requests, modules, documents, datasets, scenarios, suites);
    entries(&mut delta, "models", &base.models, &current.models);
    entries(
        &mut delta,
        "model_modules",
        &base.model_modules,
        &current.model_modules,
    );
    delta
}

fn parse<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|_| BAD.to_owned())
}

fn apply_rows<T: DeserializeOwned>(
    delta: &mut Map<String, Value>,
    field: &str,
    rows: &mut Vec<T>,
    key: impl Fn(&T) -> &str,
) -> Result<(), String> {
    let Some(patch) = delta.remove(field) else {
        return Ok(());
    };
    let Rows::<T> { set, order } = parse(patch)?;
    let order = order.unwrap_or_else(|| rows.iter().map(|r| key(r).to_owned()).collect());
    let mut values: HashMap<_, _> = rows.drain(..).map(|r| (key(&r).to_owned(), r)).collect();
    let mut touched = HashSet::new();
    for item in set {
        let id = key(&item).to_owned();
        if !touched.insert(id.clone()) {
            return Err(BAD.into());
        }
        values.insert(id, item);
    }
    for id in order {
        // Removal rejects unknown IDs and repeated IDs without copying values.
        rows.push(values.remove(&id).ok_or(BAD)?);
        touched.remove(&id);
    }
    if !touched.is_empty() {
        return Err(BAD.into());
    }
    Ok(())
}

fn apply_entries<T: DeserializeOwned>(
    delta: &mut Map<String, Value>,
    field: &str,
    entries: &mut BTreeMap<String, T>,
) -> Result<(), String> {
    let Some(patch) = delta.remove(field) else {
        return Ok(());
    };
    let Entries::<T> { set, remove } = parse(patch)?;
    for key in remove {
        if set.contains_key(&key) || entries.remove(&key).is_none() {
            return Err(BAD.into());
        }
    }
    entries.extend(set);
    Ok(())
}

/// Reconstruct only a public snapshot, independently checking its resource
/// graph, byte limit and both digests. Local reconciliation is a separate step.
pub fn apply(base: &Project, delta: Value) -> Result<Project, String> {
    let Value::Object(mut fields) = delta else {
        return Err(BAD.into());
    };
    if fields.remove("schema").and_then(|v| v.as_u64()) != Some(1)
        || fields.remove("source") != Some(Value::String(fingerprint(base).ok_or(BAD)?))
    {
        return Err(BAD.into());
    }
    let target = fields.remove("result").ok_or(BAD)?;
    let mut out = base.clone();
    if let Some(name) = fields.remove("name") {
        out.name = parse(name)?;
    }
    if let Some(text) = fields.remove("description") {
        out.description = parse(text)?;
    }
    if let Some(folders) = fields.remove("folders") {
        out.folders = parse(folders)?;
    }
    macro_rules! collections {
        ($($field:ident),+) => {$(
            apply_rows(&mut fields,stringify!($field),&mut out.$field,|r| &r.id)?;
        )+};
    }
    collections!(requests, modules, documents, datasets, scenarios, suites);
    apply_entries(&mut fields, "models", &mut out.models)?;
    apply_entries(&mut fields, "model_modules", &mut out.model_modules)?;
    if !fields.is_empty() || target != Value::String(fingerprint(&out).ok_or(BAD)?) {
        return Err(BAD.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Dataset, Environment, Module, ProjectDoc, Request, Scenario, StepOptions, Suite, cloud,
    };

    fn shared() -> Project {
        let scene = Scenario {
            id: "scene".into(),
            steps: vec!["first".into()],
            name: "报价".into(),
            ..Default::default()
        };
        let mut base = Project {
            name: "商店".into(),
            requests: ["first", "gone", "last"]
                .map(|k| Request {
                    id: k.into(),
                    name: k.into(),
                    url: "https://api.example.com/items".into(),
                    ..Request::new()
                })
                .to_vec(),
            scenarios: vec![scene],
            models: BTreeMap::from([
                ("keep".into(), json!({"properties":{"a":1,"b":2}})),
                ("gone".into(), json!({})),
            ]),
            ..Default::default()
        };
        base.requests[0].description = "plain text ".repeat(1024);
        snapshot(&base).unwrap()
    }

    #[test]
    fn patches_reorder_and_preserve_ids_through_local_copies() {
        let base = shared();
        let mut next = base.clone();
        next.name = "商品".into();
        next.description = "商店指南".into();
        next.folders.push("新目录".into());
        next.requests.remove(1);
        next.requests.reverse();
        next.requests.push(Request {
            id: "added".into(),
            ..Request::new()
        });
        next.modules.push(Module {
            id: "m".into(),
            name: "仓库".into(),
            ..Default::default()
        });
        next.documents.push(ProjectDoc {
            id: "readme".into(),
            module_id: "m".into(),
            name: "说明".into(),
            ..Default::default()
        });
        next.datasets.push(Dataset {
            id: "d".into(),
            name: "报价样本".into(),
            ..Default::default()
        });
        next.scenarios[0].dataset_id = "d".into();
        next.scenarios[0].options.push(StepOptions {
            repeat: 2,
            ..Default::default()
        });
        next.suites.push(Suite {
            id: "s".into(),
            name: "验证".into(),
            scene_ids: vec!["scene".into()],
            ..Default::default()
        });
        next.models.remove("gone");
        next.models
            .insert("keep".into(), json!({"properties":{"b":2,"a":1}}));
        next.models.insert("new".into(), Value::Null);
        next.model_modules.insert("keep".into(), "m".into());
        let next = snapshot(&next).unwrap();
        let delta = between(&base, &next);
        assert_eq!(delta["requests"]["set"].as_array().unwrap().len(), 1);
        assert_eq!(
            delta["requests"]["order"],
            json!(["last", "first", "added"])
        );
        assert_eq!(delta["models"]["remove"], json!(["gone"]));
        assert!(!delta.to_string().contains("plain text"));
        let copy = cloud::local_copy(&base).unwrap();
        let downloaded = apply(&snapshot(&copy).unwrap(), delta).unwrap();
        assert_eq!(downloaded, next);
        let merged = cloud::apply_update(&copy, &downloaded).unwrap();
        assert_eq!(snapshot(&merged).unwrap(), next);
        assert_eq!(apply(&next, between(&next, &base)).unwrap(), base);
    }

    #[test]
    fn in_place_patch_does_not_resend_an_order_manifest() {
        let base = shared();
        let mut next = base.clone();
        next.requests[1].name = "编辑".into();
        let patch = between(&base, &next);
        assert!(patch["requests"].get("order").is_none());
        assert_eq!(apply(&base, patch).unwrap(), next);
        assert_eq!(apply(&base, between(&base, &base)).unwrap(), base);
    }

    #[test]
    fn reusing_a_verified_snapshot_preserves_order_and_requires_public_data() {
        let base = shared();
        let identical = between(&base, &base);
        assert_eq!(identical, between(&base, &base.clone()));
        assert_eq!(apply(&base, identical).unwrap(), base);

        let mut reordered = base.clone();
        reordered
            .models
            .insert("keep".into(), json!({"properties":{"b":2,"a":1}}));
        let delta = between(&base, &reordered);
        assert!(delta["models"]["set"]["keep"].is_object());
        assert_ne!(delta["source"], delta["result"]);
        let mut private = base;
        private.environments.push(Environment::default());
        assert!(between(&private, &private).is_null());
    }

    #[test]
    fn stale_private_or_incomplete_documents_never_become_deltas() {
        let base = shared();
        let mut updated = base.clone();
        updated.requests[1].name = "新项目".into();
        let original = between(&base, &updated);
        let mut private = base.clone();
        private.environments.push(Environment {
            id: "env".into(),
            ..Default::default()
        });
        assert!(between(&private, &base).is_null());
        assert!(between(&base, &private).is_null());
        assert!(apply(&private, original.clone()).is_err());
        assert!(apply(&updated, original.clone()).is_err());
        for (key, value) in [
            ("schema", json!(2)),
            ("source", json!("unknown")),
            ("result", json!("unknown")),
            ("requests", json!({"set":[]})),
            ("requests", json!({"set":[],"order":["first","first"]})),
            ("requests", json!({"set":[],"order":["unknown"]})),
            ("requests", json!({"set":[{"id":"junk"}]})),
            ("requests", json!({"set":[{"id":"gone"},{"id":"gone"}]})),
            ("models", json!({"set":{},"remove":["absent"]})),
            ("environments", json!([])),
        ] {
            let mut patch = original.clone();
            patch[key] = value;
            assert!(apply(&base, patch).is_err());
        }
    }
}
