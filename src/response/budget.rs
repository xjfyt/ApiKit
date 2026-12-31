//! Desktop-only response retention. Source data always stays in memory until
//! the user clears a response, resends its request, or closes its tab.
use super::{Page, Viewer, bytes, document::is_binary};
use crate::workbench::Tab;
use apikit_core::Response;
use std::time::Instant;

const MIB: usize = 1 << 20;
const HOT_LAYOUTS: usize = 4;
const LAYOUT_BUDGET: usize = 16 * MIB;
const LARGE_PAYLOADS: usize = 96 * MIB;

/// Called on the background worker after transport, assertions, decoding and
/// media preparation. The desktop Save operation already falls back to body
/// when bytes is empty. Never apply this to the core transport or MCP output.
pub(super) fn compact(res: &mut Response) {
    let same_text = !res.truncated
        && !res.bytes.is_empty()
        && res.body.as_bytes() == res.bytes
        && !is_binary(res)
        && !res.headers.iter().any(|h| {
            // The media drawer saves direct payloads from bytes, including
            // SVG and MIME values with leading whitespace.
            h.key.eq_ignore_ascii_case("Content-Type")
                && h.value.trim_start().get(..6).is_some_and(|s| {
                    s.eq_ignore_ascii_case("image/") || s.eq_ignore_ascii_case("video/")
                })
        });
    if same_text {
        res.bytes = Vec::new();
    } else if res.bytes.capacity() - res.bytes.len() >= 64 * 1024 {
        res.bytes.shrink_to_fit();
    }
    if res.body.capacity() - res.body.len() >= 64 * 1024 {
        res.body.shrink_to_fit();
    }
}

// The model layout depends on typography and the current window size. Use a
// soft weight for Markdown, exact capacities for line indexes and JSON paths.
// Keep this O(1) per tab. Never rescan a large response or its event log here.
fn weight(tab: &Tab) -> usize {
    let view = &tab.view;
    let document = view.document.as_ref().map_or(0, |doc| {
        doc.text.capacity()
            + doc.lines.capacity() * size_of::<super::document::Line>()
            + doc.hits.capacity() * size_of::<super::document::Hit>()
            + doc.matches.capacity() * size_of::<usize>()
            + doc.json_bytes()
    });
    let model = tab
        .response
        .as_ref()
        .and_then(|r| r.llm.as_ref())
        .map_or(0, |m| {
            m.text.len().max(m.reasoning.len()).min(256 * 1024) * 6
        });
    document + model + view.comparison.text().len()
}

/// Run at activation and completion, never on mouse movement or each SSE
/// notification. Favor the most recently visited tabs when space is scarce.
pub(crate) fn trim(tabs: &mut [Tab], active: usize) {
    let Some(current) = tabs.get_mut(active) else {
        return;
    };
    current.view.touched = Some(Instant::now());
    let payloads = tabs
        .iter()
        .filter_map(|t| t.response.as_ref())
        .map(|r| r.body.capacity() + r.bytes.capacity())
        .sum::<usize>();
    trim_layouts(tabs, active, payloads);
}

fn trim_layouts(tabs: &mut [Tab], active: usize, payloads: usize) {
    let (count, mut room) = if payloads >= LARGE_PAYLOADS {
        (1, LAYOUT_BUDGET / 4)
    } else {
        (HOT_LAYOUTS, LAYOUT_BUDGET)
    };
    let mut recent: Vec<_> = tabs
        .iter_mut()
        .enumerate()
        .filter(|(i, t)| *i != active && t.running.is_none() && t.view.touched.is_some())
        .map(|(_, t)| t)
        .collect();
    recent.sort_unstable_by_key(|tab| std::cmp::Reverse(tab.view.touched));
    for (rank, tab) in recent.into_iter().enumerate() {
        let cost = weight(tab);
        if rank < count && cost <= room {
            room -= cost;
            continue;
        }
        let v = &mut tab.view;
        v.touched = None;
        v.markdown = Default::default();
        v.replay.release_layout();
        v.duel.release_layout();
        // A search retains its current hit, and a folded document or text
        // selection has position-dependent state that is not a throwaway cache.
        if !v.search {
            v.comparison = Default::default();
            if !v.reader.has_state() && !v.document.as_ref().is_some_and(|d| d.has_folds()) {
                v.document = None;
                v.reader = Default::default();
            }
        }
    }
}

fn eligible(tab: &Tab) -> bool {
    !tab.pinned
        && !tab.dirty
        && tab.running.is_none()
        && tab.draft.is_none()
        && tab.response.is_some()
}

/// Use payload sizes in the dialog. They are stable, unlike allocator RSS or
/// layout estimates, and the dialog never includes potentially private data.
pub(crate) fn summary(tabs: &[Tab], active: usize) -> Option<String> {
    tabs.get(active)?;
    let (mut count, mut total) = (0, 0usize);
    for (i, tab) in tabs.iter().enumerate() {
        if i != active
            && eligible(tab)
            && let Some(r) = &tab.response
        {
            count += 1;
            total = total.saturating_add(r.size);
        }
    }
    (count > 0).then(|| {
        format!(
            "将清除 {count} 个后台响应（正文 {}）及发送快照，无法撤销。保留标签、接口和请求历史。",
            bytes(total)
        )
    })
}

/// Only called after explicit confirmation. Do not change tab order, request
/// data, a user's draft, or the persisted project. No network or disk access.
pub(crate) fn clear(tabs: &mut [Tab], active: usize) -> usize {
    if active >= tabs.len() {
        return 0;
    }
    let mut count = 0;
    let mut removed_peer = false;
    for (i, tab) in tabs.iter_mut().enumerate() {
        if i == active || !eligible(tab) {
            continue;
        }
        removed_peer |= tab.response.as_ref().is_some_and(|r| r.llm.is_some());
        tab.response = None;
        tab.sent = None;
        tab.view = Viewer {
            split_ratio: tab.view.split_ratio,
            split_off: tab.view.split_off,
            ..Viewer::default()
        };
        count += 1;
    }
    if removed_peer {
        // Model comparison can cache the peer in both its Markdown layout
        // and a searchable text document. Rebuild against the remaining peers.
        for t in tabs {
            t.view.duel.release_layout();
            if t.view.page == Page::Duel {
                t.view.document = None;
                t.view.reader = Default::default();
                t.view.current = 0;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests;
