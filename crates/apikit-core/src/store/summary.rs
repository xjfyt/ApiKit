//! Read the list view from legacy and current project documents without
//! allocating request bodies, histories, models, datasets or report steps.
use super::{SqlRow, decode};
use serde::{Deserialize, Serialize, de::IgnoredAny};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub requests: usize,
    pub scenarios: usize,
    pub suites: usize,
    pub active_environment: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EnvironmentLabel {
    id: String,
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct IndexEntry {
    id: String,
    name: String,
    revision: u64,
    active_env: String,
    environments: Vec<EnvironmentLabel>,
    // IgnoredAny is zero-sized. These vectors count elements without storing
    // their contents or growing an allocation for each collection.
    requests: Vec<IgnoredAny>,
    scenarios: Vec<IgnoredAny>,
    suites: Vec<IgnoredAny>,
}

pub(super) fn read(row: &SqlRow<'_>) -> Result<ProjectSummary, String> {
    let entry = decode(row, |p: &IndexEntry| (&p.id, p.revision))?;
    Ok(ProjectSummary {
        id: entry.id,
        name: entry.name,
        revision: entry.revision,
        requests: entry.requests.len(),
        scenarios: entry.scenarios.len(),
        suites: entry.suites.len(),
        active_environment: entry
            .environments
            .into_iter()
            .find(|e| e.id == entry.active_env)
            .map(|e| e.name),
    })
}
