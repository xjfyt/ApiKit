//! Query rows and the URL are two views of the same request target.
//! Reuse raw components where possible: an edit to `a` must not rewrite
//! unrelated + vs %20, uppercase vs lowercase escapes, or bare flags.
use crate::{QueryState, Request, Row};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::collections::{HashMap, VecDeque};

const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(super) fn encode(value: &str) -> String {
    utf8_percent_encode(value, COMPONENT).to_string()
}

fn query_component(s: &str) -> String {
    // Keep templates live during typing, including a partially entered brace.
    const QUERY: &AsciiSet = &COMPONENT.remove(b'{').remove(b'}');
    utf8_percent_encode(s, QUERY).to_string()
}
fn decode(s: &str) -> String {
    percent_decode_str(&s.replace('+', " "))
        .decode_utf8_lossy()
        .into_owned()
}

fn parts(url: &str) -> (&str, Option<&str>, &str) {
    let (addr, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    match addr.split_once('?') {
        Some((base, query)) => (base, Some(query), fragment),
        None => (addr, None, fragment),
    }
}

fn raw_rows(query: Option<&str>) -> impl Iterator<Item = (&str, Row)> {
    query
        .filter(|q| !q.is_empty())
        .into_iter()
        .flat_map(|q| q.split('&'))
        .map(|raw| {
            let (name, value) = raw.split_once('=').unwrap_or((raw, ""));
            (raw, Row::new(decode(name), decode(value)))
        })
}

/// Return all query pairs in order, including duplicates and empty values.
pub fn query_rows(url: &str) -> Vec<Row> {
    raw_rows(parts(url).1).map(|(_, row)| row).collect()
}

/// Merge edited rows back into a URL without decoding or altering its path.
pub fn set_query(url: &str, rows: &[Row]) -> String {
    let (base, query, fragment) = parts(url);
    let old: Vec<_> = raw_rows(query).collect();
    let mut exact: HashMap<(&str, &str), VecDeque<&str>> = HashMap::with_capacity(old.len());
    for (raw, row) in &old {
        exact
            .entry((&row.key, &row.value))
            .or_default()
            .push_back(raw);
    }
    let mut pairs = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let same = exact
            .get_mut(&(row.key.as_str(), row.value.as_str()))
            .and_then(VecDeque::pop_front);
        if !row.enabled {
            continue;
        }
        if let Some(pair) = same {
            pairs.push(pair.to_owned());
            continue;
        }
        if row.key.is_empty() && row.value.is_empty() {
            continue;
        }
        let (old_key, old_val) = old
            .get(i)
            .map(|(pair, _)| pair.split_once('=').unwrap_or((pair, "")))
            .unwrap_or(("", ""));
        let key = if old.get(i).is_some_and(|(_, r)| r.key == row.key) {
            old_key.to_owned()
        } else {
            query_component(&row.key)
        };
        let value = if old.get(i).is_some_and(|(_, r)| r.value == row.value) {
            old_val.to_owned()
        } else {
            query_component(&row.value)
        };
        pairs.push(format!("{key}={value}"));
    }
    if pairs.is_empty() {
        if query == Some("") {
            url.to_owned()
        } else {
            format!("{base}{fragment}")
        }
    } else {
        format!("{base}?{}{fragment}", pairs.join("&"))
    }
}

fn metadata(rows: &[Row]) -> QueryState {
    let mut state = QueryState::default();
    let mut counts = HashMap::<&str, usize>::new();
    for (index, row) in rows.iter().enumerate() {
        if !row.enabled {
            state.disabled.push((index, row.clone()));
        } else {
            let occurrence = counts.entry(&row.key).or_default();
            if !row.description.is_empty() {
                state
                    .notes
                    .entry(row.key.clone())
                    .or_default()
                    .insert(*occurrence, row.description.clone());
            }
            *occurrence += 1;
        }
    }
    state
}

/// Restore the editor without changing the target sent over HTTP. An imported
/// position can never allocate gaps or turn a disabled row into an active one.
pub fn request_query(req: &Request) -> Vec<Row> {
    let state = &req.query_state;
    let mut active = query_rows(&req.url);
    if !state.notes.is_empty() {
        let mut counts = HashMap::<&str, usize>::new();
        for row in &mut active {
            let occurrence = counts.entry(&row.key).or_default();
            if let Some(note) = state.notes.get(&row.key).and_then(|n| n.get(occurrence)) {
                row.description.clone_from(note);
            }
            *occurrence += 1;
        }
    }
    if state.disabled.is_empty() {
        return active;
    }
    let mut rows = Vec::with_capacity(active.len() + state.disabled.len());
    let mut active = active.into_iter();
    for (index, entry) in &state.disabled {
        let n = index.saturating_sub(rows.len()).min(active.len());
        rows.extend(active.by_ref().take(n));
        let mut row = entry.clone();
        row.enabled = false;
        row.file = false;
        rows.push(row);
    }
    rows.extend(active);
    rows
}

/// Keep notes and disabled rows when editing the raw address. Preserve exact
/// spelling, including incomplete escapes and duplicate names.
pub fn edit_url(req: &mut Request, url: String) -> Vec<Row> {
    req.url = url;
    let rows = request_query(req);
    if !req.query_state.notes.is_empty() || !req.query_state.disabled.is_empty() {
        req.query_state = metadata(&rows);
    }
    rows
}

/// Commit an edit made in the table, leaving the transport URL self-contained.
pub fn set_request_query(req: &mut Request, rows: &[Row]) {
    req.url = set_query(&req.url, rows);
    req.query_state = metadata(rows);
}
