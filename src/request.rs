//! Request-panel editing is isolated from transport. Fields point into the active
//! draft and actions never send or save. All rows use their unfiltered indexes.

mod body;
mod details;
pub(crate) mod path;
mod rules;
mod table;

use crate::ui::*;
use apikit_core::{Request, Row, Rule, http};
pub(crate) use details::design::{DesignState, live_doc, scroll_live};
pub use table::{Table, apply_bulk, bulk};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Key,
    Value,
    Description,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Cell(Table, usize, Column),
    Body,
    Username,
    Credential,
    Wait,
    Timeout,
    Path(usize),
    Expected(usize),
    Capture(usize),
    Name,
    Folder,
    Description,
    Example,
    RequestSchema,
    Schema,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Bulk(Table),
    Toggle(Table, usize),
    ToggleAll(Table),
    Secret(Table, usize),
    Remove(Table, usize),
    Move(Table, usize, bool),
    SetFile(usize, bool),
    File(Option<usize>),
    BodyKind(&'static str),
    Format,
    AuthKind(&'static str),
    Follow,
    ValidateResponse,
    AddRule(bool),
    Source(usize, &'static str),
    Compare(usize, &'static str),
    RemoveRule(usize),
    MoveRule(usize, bool),
}

const PAD: f32 = 17.;
const ROW: f32 = 34.;
const HEAD: f32 = 30.;
const TITLE: f32 = 42.;
const PAPER: Color = Color::hex(0xf6f7fb);

fn check(ui: &mut Ui<'_, '_>, box_r: Rect, enabled: bool, action: Action) {
    let rect = r(
        box_r.x + (box_r.w - 15.) * 0.5,
        box_r.y + (box_r.h - 15.) * 0.5,
        15.,
        15.,
    );
    let hot = ui.hover(box_r);
    if hot {
        ui.fill(rect.inset(-3., -3.), PALE, 7.);
    }
    if enabled {
        ui.fill(rect, ACCENT, 4.);
        ui.icon(rect.inset(1., 1.), "check", WHITE);
    } else {
        ui.fill(rect, WHITE, 4.);
        ui.border(rect, if hot { ACCENT } else { SOFT.alpha(0.65) }, 4.);
    }
    ui.hit(box_r, A::Req(action));
}

fn pill(ui: &mut Ui<'_, '_>, rect: Rect, label: &str, selected: bool, action: Action) {
    if selected {
        let track = if matches!(action, Action::BodyKind(_)) {
            "body"
        } else {
            "auth"
        };
        let bg = ui.slide(track, rect);
        ui.glass(bg, bg.h / 2.);
        ui.fill(bg, ACCENT.alpha(0.075), bg.h / 2.);
        ui.border(bg, ACCENT.alpha(0.24), bg.h / 2.);
    } else if ui.hover(rect) {
        ui.fill(rect, PAPER, rect.h / 2.);
    }
    ui.center(
        rect,
        label,
        12.5,
        if selected { ACCENT } else { MUTED },
        selected,
    );
    ui.hit(rect, A::Req(action));
}

fn edit_box(
    ui: &mut Ui<'_, '_>,
    rect: Rect,
    field: Field,
    text: &str,
    hint: &str,
    multi: bool,
    mask: bool,
) {
    ui.fill(rect, PAPER.alpha(0.7), 8.);
    ui.border(
        rect,
        if ui.hover(rect) {
            ACCENT.alpha(0.35)
        } else {
            LINE
        },
        8.,
    );
    ui.input(rect.inset(1., 1.), F::Req(field), text, hint, multi, mask);
}

fn title(ui: &mut Ui<'_, '_>, rect: Rect, label: &str) {
    ui.text(r(rect.x, rect.y, rect.w, TITLE), label, 14., INK, true);
}

fn stale() -> String {
    "内容已变更，请重新选择".to_owned()
}

fn switch<T>(list: &mut [T], index: usize, up: bool) -> Result<(), String> {
    let to = if up {
        index.saturating_sub(1)
    } else {
        index.saturating_add(1)
    };
    if index >= list.len() || to >= list.len() {
        return Err(stale());
    }
    list.swap(index, to);
    Ok(())
}

/// Offset is in logical pixels. The body editor scrolls independently.
pub fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    req: &Request,
    query: &[Row],
    page: usize,
    offset: &mut f32,
    params: (&[&str], &apikit_core::Project, bool),
) {
    if area.h < 4. || area.w < 72. {
        return;
    }
    let old_clip = ui.clip;
    ui.clip = area.intersect(old_clip);
    let table = match page {
        0 => Some(Table::Query),
        2 => Some(Table::Headers),
        3 => Some(Table::Cookies),
        5 => Some(Table::Pre),
        _ => None,
    };
    let (paths_in_url, project, show_docs) = params;
    let paths = if page == 0 {
        path::height(paths_in_url)
    } else {
        0.
    };
    let width = area.w - PAD * 2.;
    let doc = (page == 9).then(|| ui.io.design.preview(req, query, project, width));
    let h = if let Some(doc) = &doc {
        doc.height()
    } else if let Some(kind) = table {
        paths + table::height(kind.rows(req, query).len())
    } else {
        match page {
            1 => body::height(req, area.w - PAD * 2., area.h),
            4 => details::auth_height(req),
            6 => rules::height(req.rules.len()),
            7 => 162.,
            8 => details::design::height(width),
            _ => 0.,
        }
    };
    *offset = offset.clamp(0., (h - area.h).max(0.));
    let rect = r(area.x + PAD, area.y - *offset, area.w - PAD * 2., h);
    if let Some(doc) = doc {
        doc.draw(ui, rect, false);
    } else if let Some(kind) = table {
        let mut rows = rect;
        if paths > 0. {
            path::draw(
                ui,
                r(rect.x, rect.y, rect.w, paths),
                paths_in_url,
                req,
                project
                    .environments
                    .iter()
                    .find(|e| e.id == project.active_env),
            );
            rows.y += paths;
            rows.h -= paths;
        }
        table::draw(ui, rows, kind, req, query);
    } else {
        match page {
            1 => body::draw(ui, rect, req),
            4 => details::auth(ui, rect, req),
            6 => rules::draw(ui, rect, &req.rules),
            7 => details::settings(ui, rect, req),
            8 => details::design::draw(ui, rect, req, project, show_docs),
            _ => {}
        }
    }
    if h > area.h {
        ui.scrollbar(area, h, *offset);
    }
    ui.clip = old_clip;
}

pub fn change(field: &Field, value: String, req: &mut Request, query: &mut Vec<Row>) {
    match *field {
        Field::Cell(table, index, column) => {
            let rows = table.rows_mut(req, query);
            if index == rows.len() && !value.is_empty() {
                rows.push(Row::new("", ""));
            }
            if let Some(row) = rows.get_mut(index) {
                match column {
                    Column::Key => row.key = value,
                    Column::Value if !row.file => row.value = value,
                    Column::Value => return,
                    Column::Description => row.description = value,
                }
                table.sync(req, query);
            }
        }
        Field::Body if req.body_kind != "binary" => req.body = value,
        Field::Body => {}
        Field::Username => req.auth_key = value,
        Field::Credential => req.auth_value = value,
        Field::Timeout => set_ms(&mut req.timeout_ms, &value),
        Field::Wait => set_ms(&mut req.wait_ms, &value),
        Field::Name => req.name = value,
        Field::Folder => req.folder = value,
        Field::Description => req.description = value,
        Field::Example => req.example = value,
        Field::RequestSchema => req.request_schema = value,
        Field::Schema => req.schema = value,
        Field::Path(i) | Field::Expected(i) | Field::Capture(i) => {
            if let Some(rule) = req.rules.get_mut(i) {
                match field {
                    Field::Path(_) => rule.path = value,
                    Field::Expected(_) => rule.expected = value,
                    Field::Capture(_) if rule.op == "capture" => {
                        rule.expected.clear();
                        rule.capture = value;
                    }
                    _ => rule.capture = value,
                }
            }
        }
    }
}

fn ms_hint(ui: &Ui<'_, '_>, field: Field, value: u64, hint: &'static str) -> (&'static str, Color) {
    if let Some(focus) = &ui.io.focus
        && focus.field == F::Req(field)
        && !focus.editor.text().trim().is_empty()
        && focus.editor.text().trim().parse::<u64>().is_err()
    {
        return ("请输入非负整数", RED);
    }
    if value > 86_400_000 {
        return ("ms    上限 24 小时", RED);
    }
    (hint, MUTED)
}

fn set_ms(target: &mut u64, input: &str) {
    if input.trim().is_empty() {
        *target = 0;
    } else if let Ok(n) = input.trim().parse::<u64>() {
        *target = n;
    }
}

pub fn apply(action: Action, req: &mut Request, query: &mut Vec<Row>) -> Result<(), String> {
    use Action::*;
    match action {
        Bulk(_) => return Err("请在批量编辑窗口确认修改".into()),
        Toggle(k, _) | ToggleAll(k) | Secret(k, _) | Move(k, _, _) | Remove(k, _) => {
            let rows = k.rows_mut(req, query);
            match action {
                ToggleAll(_) => {
                    let enabled = !rows.iter().all(|r| r.enabled);
                    for row in rows {
                        row.enabled = enabled;
                    }
                }
                Toggle(_, i) => {
                    let row = rows.get_mut(i).ok_or_else(stale)?;
                    row.enabled = !row.enabled;
                }
                Secret(_, i) => {
                    let row = rows.get_mut(i).ok_or_else(stale)?;
                    row.secret = !row.secret;
                }
                Move(_, i, up) => switch(rows, i, up)?,
                Remove(_, i) if i < rows.len() => {
                    rows.remove(i);
                }
                _ => return Err(stale()),
            }
            k.sync(req, query);
        }
        BodyKind(kind) => body::select(req, kind)?,
        File(i) => body::file(req, i)?,
        SetFile(i, file) => body::set_file(req, i, file)?,
        Format => body::format(req)?,
        AuthKind(kind) => details::set_auth(req, kind),
        Follow => req.follow = !req.follow,
        ValidateResponse => req.validate_response = !req.validate_response,
        AddRule(capture) => req.rules.push(if capture {
            Rule {
                source: "json".into(),
                path: "$.".into(),
                op: "capture".into(),
                ..Rule::default()
            }
        } else {
            Rule {
                source: "status".into(),
                op: "eq".into(),
                expected: "200".into(),
                ..Rule::default()
            }
        }),
        Source(i, source) => rules::source(req.rules.get_mut(i).ok_or_else(stale)?, source),
        Compare(i, op) => rules::compare(req.rules.get_mut(i).ok_or_else(stale)?, op),
        RemoveRule(i) if i < req.rules.len() => {
            req.rules.remove(i);
        }
        RemoveRule(_) => return Err(stale()),
        MoveRule(i, up) => switch(&mut req.rules, i, up)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests;
