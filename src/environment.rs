//! Environment manager. The host passes a draft so dismissing the sheet is lossless.

use crate::ui::*;
use apikit_core::{Environment, Project, Row, id, store};
use std::collections::HashSet;

#[cfg(any(windows, target_os = "macos"))]
mod keychain;

const PAGE: usize = 7;
const ROW_H: f32 = 39.0;

#[derive(Default)]
pub struct State {
    pub offset: f32,
    first: usize,
    seen: Option<usize>,
    removing: bool,
    #[cfg(any(windows, target_os = "macos"))]
    vault: keychain::Draft,
}

impl State {
    /// The caller has already saved the filtered project. A system credential
    /// error must not be presented as a failed (and retryable) project save.
    pub fn commit(&mut self, _project: &Project) -> String {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(result) = self.vault.commit(_project) {
            return match result {
                Ok(summary) => summary,
                Err(error) => format!("已更新环境，{error}"),
            };
        }
        "已更新环境".into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Select(usize),
    New,
    Remove,
    Page(bool),
    AddVar,
    RemoveVar(usize),
    Enable(usize),
    Private(usize),
    #[cfg(any(windows, target_os = "macos"))]
    Keychain(keychain::Action),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name(usize),
    Key(usize, usize),
    Value(usize, usize),
}

fn active(p: &Project) -> Option<usize> {
    p.environments.iter().position(|e| e.id == p.active_env)
}

fn masked(row: &Row) -> bool {
    row.secret || row.value == store::PRIVATE || store::sensitive(row.key.trim())
}

pub fn validate(p: &Project) -> Result<(), String> {
    for env in &p.environments {
        if env.name.trim().is_empty() {
            return Err("请填写环境名称".into());
        }
        let mut keys = HashSet::new();
        for row in &env.vars {
            if row.key.is_empty() && row.value.is_empty() {
                continue;
            }
            let issue = if row.key.trim().is_empty() {
                "请填写变量名"
            } else if row.key.trim() != row.key || row.key.contains(['{', '}']) {
                "变量名不能包含花括号或首尾空白"
            } else if row.enabled && !keys.insert(row.key.as_str()) {
                "同名变量不能同时启用"
            } else {
                continue;
            };
            return Err(format!("{} · {issue}", env.name));
        }
    }
    Ok(())
}

pub fn apply(action: Action, state: &mut State, p: &mut Project) -> Result<(), String> {
    let current = active(p);
    let confirm = std::mem::take(&mut state.removing);
    #[cfg(any(windows, target_os = "macos"))]
    if !matches!(action, Action::Keychain(_)) {
        state.vault = Default::default();
    }
    match action {
        #[cfg(any(windows, target_os = "macos"))]
        Action::Keychain(a) => return state.vault.apply(a, p),
        Action::Page(next) => {
            if next && state.first + PAGE < p.environments.len() {
                state.first += PAGE;
            } else if !next {
                state.first = state.first.saturating_sub(PAGE);
            }
            return Ok(());
        }
        Action::New => {
            let mut name = "新环境".to_owned();
            for i in 2.. {
                if !p.environments.iter().any(|e| e.name == name) {
                    break;
                }
                name = format!("新环境 {i}");
            }
            let env = Environment {
                id: id(),
                name,
                vars: vec![Row::new("baseUrl", "")],
            };
            p.active_env = env.id.clone();
            p.environments.push(env);
        }
        Action::Select(i) => {
            p.active_env = p.environments.get(i).ok_or("环境已变更")?.id.clone();
        }
        Action::Remove => {
            let i = current.ok_or("请先选择环境")?;
            if !confirm {
                state.removing = true;
                return Ok(());
            }
            p.environments.remove(i);
            p.active_env = p
                .environments
                .get(i)
                .or_else(|| p.environments.last())
                .map(|e| e.id.clone())
                .unwrap_or_default();
        }
        _ => {
            let rows = &mut p.environments[current.ok_or("请先选择环境")?].vars;
            match action {
                Action::AddVar => {
                    rows.push(Row::new("", ""));
                    state.offset = rows.len() as f32 * ROW_H;
                }
                Action::RemoveVar(i) => {
                    if i >= rows.len() {
                        return Err("变量已变更".into());
                    }
                    rows.remove(i);
                }
                Action::Enable(i) => {
                    let row = rows.get_mut(i).ok_or("变量已变更")?;
                    row.enabled = !row.enabled;
                }
                Action::Private(i) => {
                    let row = rows.get_mut(i).ok_or("变量已变更")?;
                    if store::sensitive(row.key.trim()) {
                        return Err("敏感变量会自动隐藏".into());
                    }
                    if masked(row) && !row.value.is_empty() {
                        return Err("请先清空变量值，再取消私密标记".into());
                    }
                    row.secret = !row.secret;
                }
                _ => unreachable!(),
            }
            return Ok(());
        }
    }
    state.seen = active(p);
    state.first = state.seen.unwrap_or(0) / PAGE * PAGE;
    state.offset = 0.0;
    Ok(())
}

pub fn change(field: &Field, value: String, state: &mut State, p: &mut Project) {
    state.removing = false;
    #[cfg(any(windows, target_os = "macos"))]
    {
        state.vault = Default::default();
    }
    let Some(i) = active(p) else { return };
    let env = &mut p.environments[i];
    match *field {
        Field::Name(e) if e == i => env.name = value,
        Field::Key(e, j) if e == i => {
            if let Some(row) = env.vars.get_mut(j) {
                row.key = value;
                row.secret |= store::sensitive(row.key.trim());
            }
        }
        Field::Value(e, j) if e == i => {
            if let Some(row) = env.vars.get_mut(j) {
                row.secret |= masked(row);
                row.value = value;
            }
        }
        _ => {}
    }
}

pub fn draw(ui: &mut Ui<'_, '_>, area: Rect, state: &mut State, p: &Project) {
    let (x, y, w, h) = (area.x, area.y, area.w, area.h);
    let bottom = y + h - 68.;
    let current = active(p);
    if current != state.seen {
        state.first = current.unwrap_or(0) / PAGE * PAGE;
        state.seen = current;
        state.offset = 0.;
        state.removing = false;
    }

    ui.fill(r(x + 20., y + 14., 30., 30.), PALE, 10.);
    ui.icon(r(x + 25., y + 19., 20., 20.), "globe", ACCENT);
    ui.text(r(x + 60., y + 11., 150., 36.), "环境管理", 17., INK, true);
    ui.tool(
        r(x + w - 46., y + 15., 28., 28.),
        "close",
        A::Dismiss,
        "取消",
    );
    ui.line(x + 20., y + 58., w - 40.);
    sidebar(
        ui,
        r(x + 16., y + 72., 187., bottom - y - 86.),
        state,
        p,
        current,
    );

    let pane = r(x + 222., y + 72., w - 242., bottom - y - 86.);
    if let Some(i) = current {
        variables(ui, pane, state, i, &p.environments[i]);
    } else {
        let mid = pane.x + pane.w / 2.;
        ui.icon(r(mid - 18., y + 177., 36., 36.), "globe", ACCENT);
        let msg = if p.environments.is_empty() {
            "新建环境以管理不同服务地址和变量"
        } else {
            "在左侧选择一个环境"
        };
        ui.center(r(pane.x, y + 221., pane.w, 34.), msg, 14., MUTED, false);
        ui.button(
            r(mid - 59., y + 268., 118., 34.),
            "新建环境",
            "plus",
            false,
            A::Env(Action::New),
        );
    }

    ui.line(x + 20., bottom, w - 40.);
    let hint = r(x + 44., bottom + 15., w - 272., 36.);
    let confirm = r(x + w - 113., bottom + 16., 93., 36.);
    if let Err(msg) = validate(p) {
        ui.icon(r(x + 20., bottom + 24., 18., 18.), "alert", RED);
        ui.text(hint, &msg, 12.5, RED, false);
        ui.fill(confirm, ACCENT.alpha(0.38), 18.);
        ui.center(confirm, "完成", 14., WHITE, true);
    } else {
        let (notice, color) = if state.removing && cfg!(any(windows, target_os = "macos")) {
            ("删除环境会保留钥匙串记录。如需移除，请先忘记并完成。", RED)
        } else {
            #[cfg(any(windows, target_os = "macos"))]
            let tip = state.vault.hint();
            #[cfg(not(any(windows, target_os = "macos")))]
            let tip = None;
            tip.unwrap_or((
                "在请求中使用 {{变量名}}，私密值默认仅在当前会话中可用。",
                MUTED,
            ))
        };
        ui.icon(r(x + 20., bottom + 24., 17., 17.), "lock", color);
        ui.text(hint, notice, 12.5, color, false);
        ui.button(confirm, "完成", "", true, A::Confirm);
    }
    ui.button(
        r(x + w - 206., bottom + 16., 82., 36.),
        "取消",
        "",
        false,
        A::Dismiss,
    );
}

fn sidebar(ui: &mut Ui<'_, '_>, area: Rect, state: &State, p: &Project, current: Option<usize>) {
    let (x, y, w) = (area.x, area.y, area.w);
    ui.fill(area, Color::hex(0xeff1fd).alpha(0.80), 15.);
    ui.border(area, WHITE.alpha(0.8), 15.);
    let count = p.environments.len();
    ui.text(
        r(x + 14., y + 5., w - 80., 32.),
        &format!("环境  ·  {count}"),
        12.5,
        MUTED,
        true,
    );
    if state.first > 0 {
        ui.tool(
            r(x + w - 65., y + 7., 27., 27.),
            "up",
            A::Env(Action::Page(false)),
            "上一页",
        );
    }
    if state.first + PAGE < count {
        ui.tool(
            r(x + w - 35., y + 7., 27., 27.),
            "down",
            A::Env(Action::Page(true)),
            "下一页",
        );
    }
    for (pos, env) in p
        .environments
        .iter()
        .skip(state.first)
        .take(PAGE)
        .enumerate()
    {
        let i = state.first + pos;
        let row = r(x + 7., y + 42. + pos as f32 * 36., w - 14., 33.);
        let selected = current == Some(i);
        let text = if selected { ACCENT } else { INK };
        if selected {
            ui.glass(row, 10.);
        } else if ui.hover(row) {
            ui.fill(row, WHITE.alpha(0.68), 10.);
        }
        ui.hit(row, A::Env(Action::Select(i)));
        ui.icon(
            r(row.x + 9., row.y + 8., 17., 17.),
            "layers",
            if selected { ACCENT } else { MUTED },
        );
        let name = if env.name.is_empty() {
            "未命名环境"
        } else {
            &env.name
        };
        ui.text(
            r(row.x + 33., row.y, row.w - 62., row.h),
            name,
            13.5,
            text,
            selected,
        );
        if selected {
            ui.icon(r(row.right() - 24., row.y + 8., 16., 16.), "check", ACCENT);
        }
    }
    ui.button(
        r(x + 10., area.bottom() - 45., w - 20., 34.),
        "新建环境",
        "plus",
        false,
        A::Env(Action::New),
    );
}

fn variables(ui: &mut Ui<'_, '_>, area: Rect, state: &mut State, env_i: usize, env: &Environment) {
    let (x, y, w) = (area.x, area.y, area.w);
    ui.text(r(x, y, 74., 34.), "环境名称", 13., MUTED, false);
    let name = r(x + 72., y, w - 189., 34.);
    ui.fill(name, WHITE.alpha(0.9), 9.);
    ui.border(name, LINE, 9.);
    ui.input(
        name,
        F::Env(Field::Name(env_i)),
        &env.name,
        "输入环境名称",
        false,
        false,
    );
    let delete = r(area.right() - 107., y, 107., 34.);
    if state.removing || ui.hover(delete) {
        ui.fill(delete, RED.alpha(0.08), 11.);
    }
    ui.hit(delete, A::Env(Action::Remove));
    if state.removing {
        ui.center(delete, "再次点击删除", 13., RED, true);
    } else {
        ui.icon(r(delete.x + 14., y + 9., 16., 16.), "trash", MUTED);
        ui.text(
            r(delete.x + 38., y, 69., 34.),
            "删除环境",
            13.,
            MUTED,
            false,
        );
    }
    ui.text(
        r(x, y + 40., 200., 34.),
        &format!("环境变量   {}", env.vars.len()),
        14.,
        INK,
        true,
    );
    ui.button(
        r(area.right() - 108., y + 40., 108., 30.),
        "添加变量",
        "plus",
        false,
        A::Env(Action::AddVar),
    );

    #[cfg(any(windows, target_os = "macos"))]
    state.vault.draw(ui, r(x, area.bottom() - 34., w, 34.));
    let reserved = if cfg!(any(windows, target_os = "macos")) {
        44.
    } else {
        0.
    };
    let table = r(x, y + 78., w, area.h - 78. - reserved);
    let body = r(x + 1., table.y + 32., w - 2., table.h - 33.);
    let key_x = x + 46.;
    let value_x = x + 207.;
    let private_x = area.right() - 79.;
    ui.fill(table, WHITE.alpha(0.70), 11.);
    ui.fill(r(x, table.y, w, 32.), Color::hex(0xf3f5fb), 10.);
    ui.fill(r(x, table.y + 16., w, 16.), Color::hex(0xf3f5fb), 0.);
    for (x0, label) in [
        (x + 10., "启用"),
        (key_x + 7., "变量名"),
        (value_x + 7., "变量值"),
        (private_x + 1., "私密"),
    ] {
        ui.text(r(x0, table.y, 49., 32.), label, 12., MUTED, false);
    }
    ui.line(x + 1., body.y, w - 2.);
    ui.border(table, LINE, 11.);
    if env.vars.is_empty() {
        ui.center(body, "暂无变量，点击「添加变量」开始编辑", 13., SOFT, false);
    }
    let content = env.vars.len() as f32 * ROW_H;
    state.offset = state.offset.clamp(0., (content - body.h).max(0.));
    let clip = ui.clip;
    ui.clip = body.intersect(clip);
    let start = (state.offset / ROW_H).floor() as usize;
    let limit = (body.h / ROW_H).ceil() as usize + 1;
    for (j, row) in env.vars.iter().enumerate().skip(start).take(limit) {
        let top = body.y + j as f32 * ROW_H - state.offset;
        let bounds = r(x + 2., top, w - 4., ROW_H);
        if ui.hover(bounds) {
            ui.fill(bounds, ACCENT.alpha(0.04), 6.);
        }
        let tick = r(x + 15., top + 12., 15., 15.);
        if row.enabled {
            ui.fill(tick, ACCENT, 4.);
            ui.icon(tick.inset(1., 1.), "check", WHITE);
        } else {
            ui.border(tick, SOFT, 4.);
        }
        ui.hit(tick.inset(-8., -8.), A::Env(Action::Enable(j)));
        ui.input(
            r(key_x, top + 3., value_x - key_x - 5., 33.),
            F::Env(Field::Key(env_i, j)),
            &row.key,
            "变量名",
            false,
            false,
        );
        let private = masked(row);
        let (value, hint) = if row.value == store::PRIVATE {
            ("", "请重新输入私密值")
        } else {
            (row.value.as_str(), "变量值")
        };
        ui.input(
            r(value_x, top + 3., private_x - value_x - 5., 33.),
            F::Env(Field::Value(env_i, j)),
            value,
            hint,
            false,
            private,
        );
        let toggle = r(private_x, top + 5., 28., 29.);
        if private {
            ui.fill(toggle, PALE, 8.);
        }
        let (glyph, tip) = if private {
            ("eye_off", "私密值不会明文保存在项目中")
        } else {
            ("eye", "标记为私密值")
        };
        ui.tool(toggle, glyph, A::Env(Action::Private(j)), tip);
        ui.tool(
            r(area.right() - 40., top + 5., 28., 29.),
            "trash",
            A::Env(Action::RemoveVar(j)),
            "移除变量",
        );
        if j + 1 < env.vars.len() {
            ui.line(x + 8., top + ROW_H, w - 16.);
        }
    }
    ui.clip = clip;
    if content > body.h {
        ui.scrollbar(body, content, state.offset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_and_deleting_preserve_the_other_environment() {
        let mut p = Project::default();
        let mut state = State::default();
        apply(Action::New, &mut state, &mut p).unwrap();
        let first = p.active_env.clone();
        let value = Field::Value(0, 0);
        change(&value, "https://example.test".into(), &mut state, &mut p);
        apply(Action::New, &mut state, &mut p).unwrap();
        assert_ne!(p.active_env, first);
        // A late editor notification must not overwrite the other environment.
        change(&value, "obsolete".into(), &mut state, &mut p);
        assert_eq!(p.environments[1].vars[0].value, "");
        apply(Action::Remove, &mut state, &mut p).unwrap();
        assert_eq!(p.environments.len(), 2);
        apply(Action::Select(0), &mut state, &mut p).unwrap();
        assert_eq!(p.active_env, first);
        assert_eq!(p.environments[0].vars[0].value, "https://example.test");
        apply(Action::Remove, &mut state, &mut p).unwrap();
        assert_eq!(p.environments.len(), 2);
        apply(Action::Remove, &mut state, &mut p).unwrap();
        assert_eq!(p.environments.len(), 1);
        assert_eq!(p.active_env, p.environments[0].id);
    }

    #[test]
    fn duplicate_enabled_keys_are_blocked() {
        let mut p = Project::default();
        let mut state = State::default();
        apply(Action::New, &mut state, &mut p).unwrap();
        apply(Action::AddVar, &mut state, &mut p).unwrap();
        change(&Field::Key(0, 1), "baseUrl".into(), &mut state, &mut p);
        assert!(validate(&p).is_err());
        apply(Action::Enable(1), &mut state, &mut p).unwrap();
        assert!(validate(&p).is_ok());
        apply(Action::RemoveVar(1), &mut state, &mut p).unwrap();
        assert!(apply(Action::RemoveVar(1), &mut state, &mut p).is_err());
    }

    #[test]
    fn private_placeholders_stay_private_when_refilled() {
        let mut p = Project::default();
        let mut state = State::default();
        apply(Action::New, &mut state, &mut p).unwrap();
        p.environments[0].vars[0] = Row::new("ref", store::PRIVATE);
        assert!(masked(&p.environments[0].vars[0]));
        change(&Field::Value(0, 0), "example".into(), &mut state, &mut p);
        assert!(masked(&p.environments[0].vars[0]));
        change(&Field::Key(0, 0), "password".into(), &mut state, &mut p);
        assert!(apply(Action::Private(0), &mut state, &mut p).is_err());
        assert!(masked(&p.environments[0].vars[0]));
    }
}
