//! Only the desktop environment editor can touch the system keychain.
//! One native item per environment keeps updates atomic and variable names
//! out of the credential's searchable title. Opening a project never reads it.
use super::{Action as EnvAction, active, masked, validate};
use crate::ui::*;
use apikit_core::{Environment, Project, Row, store};
use keyring::{Entry, Error};
use std::collections::BTreeMap;

type Values = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Fill,
    Save,
    Forget,
}

#[derive(Default)]
pub(super) struct Draft {
    // No copies of secret values are kept here. A subsequent edit or change of
    // environment clears the pending operation before it can be committed.
    pending: Option<(Action, String)>,
    filled: bool,
}

fn account(project: &Project) -> Result<String, String> {
    let pid = &project.id;
    let eid = &project.active_env;
    if pid.is_empty()
        || eid.is_empty()
        || pid.len() + eid.len() > 200
        || project.environments.iter().filter(|e| e.id == *eid).count() != 1
    {
        return Err("无法识别当前项目或环境".into());
    }
    // Native stores may compare account names case-insensitively. Encode
    // both IDs with a separator outside the encoding alphabet.
    fn encode(id: &str) -> String {
        use std::fmt::Write;
        let mut encoded = String::with_capacity(id.len() * 2);
        for b in id.bytes() {
            write!(encoded, "{b:02x}").expect("formatting into a String");
        }
        encoded
    }
    Ok(format!("{}.{}", encode(pid), encode(eid)))
}

#[cfg(not(test))]
fn open(account: &str) -> Result<Entry, String> {
    Entry::new("dev.apikit.environment.v1", account).map_err(message)
}

// Even accidental native calls from UI tests only use a throwaway mock.
#[cfg(test)]
fn open(_: &str) -> Result<Entry, String> {
    Ok(Entry::new_with_credential(Box::<
        keyring::mock::MockCredential,
    >::default()))
}

fn message(err: Error) -> String {
    match err {
        Error::NoEntry => "钥匙串中没有此环境的记录",
        Error::TooLong(..) => "私密变量超出系统钥匙串容量，未保存",
        _ => "钥匙串操作失败，请检查系统授权",
    }
    .into()
}

fn load(entry: &Entry) -> Result<Values, String> {
    match entry.get_secret() {
        Err(Error::NoEntry) => Ok(Values::new()),
        Err(e) => Err(message(e)),
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|_| "钥匙串记录格式有误，未更改已保存的内容".into()),
    }
}

fn eligible(row: &Row) -> bool {
    row.enabled && !row.file && !row.key.trim().is_empty() && masked(row)
}

fn literal(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.contains("{{")
        && !value.contains("REPLACE_WITH_PRIVATE_VALUE")
}

fn writable(row: &Row) -> bool {
    eligible(row) && literal(&row.value)
}

fn vacant(row: &Row) -> bool {
    eligible(row) && (row.value.is_empty() || row.value == store::PRIVATE)
}

fn fill(entry: &Entry, env: &mut Environment) -> Result<(), String> {
    let mut values = load(entry)?;
    if values.is_empty() {
        return Err(message(Error::NoEntry));
    }
    let mut filled = false;
    for row in env.vars.iter_mut().filter(|row| vacant(row)) {
        if let Some(value) = values.remove(&row.key).filter(|v| literal(v)) {
            row.secret = true;
            row.value = value;
            filled = true;
        }
    }
    if filled {
        Ok(())
    } else {
        Err("钥匙串中没有匹配的私密变量".into())
    }
}

fn write(entry: &Entry, env: &Environment, action: Action) -> Result<String, String> {
    match action {
        Action::Save => {
            // Preserve stored values for disabled, unfilled and redacted rows.
            let mut values = load(entry)?;
            let mut count = 0;
            for row in env.vars.iter().filter(|r| writable(r)) {
                values.insert(row.key.clone(), row.value.clone());
                count += 1;
            }
            if count == 0 {
                return Err("没有可保存的私密值".into());
            }
            let encoded = serde_json::to_vec(&values).map_err(|_| "无法保存私密值")?;
            entry.set_secret(&encoded).map_err(message)?;
            Ok(format!("已更新环境 · {count} 个私密值已存入钥匙串"))
        }
        Action::Forget => {
            match entry.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => {}
                Err(e) => return Err(message(e)),
            }
            Ok("已忘记此环境的钥匙串记录，当前会话不变".into())
        }
        Action::Fill => Err("填入操作仅适用于编辑中的环境".into()),
    }
}

impl Draft {
    pub(super) fn apply(&mut self, action: Action, p: &mut Project) -> Result<(), String> {
        self.filled = false;
        let previous = self.pending.take();
        let target = account(p)?;
        let index = active(p).ok_or("请先选择环境")?;
        if previous
            .as_ref()
            .is_some_and(|(a, id)| *a == action && *id == target)
        {
            return Ok(());
        }
        validate(p)?;
        let env = &mut p.environments[index];
        match action {
            Action::Fill => {
                if !env.vars.iter().any(vacant) {
                    return Err("请先启用待填入的私密变量，并将值留空".into());
                }
                fill(&open(&target)?, env)?;
                self.filled = true;
            }
            Action::Save if !env.vars.iter().any(writable) => {
                return Err("请先填写并启用要保存的私密变量".into());
            }
            _ => self.pending = Some((action, target)),
        }
        Ok(())
    }

    pub(super) fn commit(&mut self, p: &Project) -> Option<Result<String, String>> {
        let (action, expected) = self.pending.take()?;
        Some((|| {
            if account(p)? != expected {
                return Err("环境已更改，未操作钥匙串".into());
            }
            let env = &p.environments[active(p).ok_or("请先选择环境")?];
            write(&open(&expected)?, env, action)
        })())
    }

    pub(super) fn hint(&self) -> Option<(&'static str, Color)> {
        match self.pending.as_ref().map(|item| item.0) {
            Some(Action::Save) => Some((
                "点「完成」更新此环境已启用的私密值，空值和占位符会跳过。",
                ACCENT,
            )),
            Some(Action::Forget) => Some((
                "点「完成」删除此环境全部钥匙串记录。当前会话的值仍保留。",
                RED,
            )),
            _ if self.filled => Some((
                "已填入匹配的空白私密变量。点「完成」应用，取消可放弃。",
                GREEN,
            )),
            _ => None,
        }
    }

    pub(super) fn draw(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        ui.icon(r(area.x + 1., area.y + 9., 16., 16.), "lock", MUTED);
        ui.text(
            r(area.x + 24., area.y, 136., 34.),
            "系统钥匙串",
            13.,
            INK,
            true,
        );
        let mut x = area.right();
        for (action, width, label, tip) in [
            (
                Action::Forget,
                93.,
                "忘记记录",
                "完成时移除此环境保存的所有私密值",
            ),
            (
                Action::Save,
                108.,
                "保存私密值",
                "完成时更新此环境同名私密值，未填写的会保留",
            ),
            (
                Action::Fill,
                90.,
                "填入空值",
                "从系统钥匙串填入此环境已启用且留空的私密变量",
            ),
        ] {
            x -= width;
            let cell = r(x, area.y + 2., width, 30.);
            let on = self.pending.as_ref().is_some_and(|item| item.0 == action);
            let title = match action {
                Action::Save if on => "撤销保存",
                Action::Forget if on => "撤销忘记",
                _ => label,
            };
            if on {
                let color = if action == Action::Forget {
                    RED
                } else {
                    ACCENT
                };
                ui.fill(cell, color.alpha(0.10), 12.);
                ui.center(cell, title, 13., color, true);
                ui.hit(cell, A::Env(EnvAction::Keychain(action)));
            } else {
                ui.button(cell, title, "", false, A::Env(EnvAction::Keychain(action)));
                if ui.hover(cell) {
                    ui.io.hint = tip.into();
                }
            }
            x -= 8.;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{Field, State, apply, change};

    fn sample() -> Project {
        let env = Environment {
            id: "e.1".into(),
            name: "Example".into(),
            vars: vec![
                Row::new("baseUrl", "https://example.test"),
                Row::new("apiKey", "example-alpha"),
                Row {
                    secret: true,
                    ..Row::new("alias", "example-beta")
                },
            ],
        };
        Project {
            id: "local".into(),
            active_env: env.id.clone(),
            environments: vec![env],
            ..Default::default()
        }
    }

    #[test]
    fn save_fill_and_forget_use_an_isolated_mock() {
        let entry = open("").unwrap();
        let mut project = sample();
        let env = &mut project.environments[0];
        env.vars.extend([
            Row::new("access_token", store::PRIVATE),
            Row::new("secret", "{{other}}"),
            Row::new("password", ""),
            Row {
                enabled: false,
                ..Row::new("cookie", "disabled")
            },
        ]);
        write(&entry, env, Action::Save).unwrap();
        assert_eq!(load(&entry).unwrap().len(), 2);

        env.vars[1].value = store::PRIVATE.into();
        env.vars[2].value = "changed".into();
        write(&entry, env, Action::Save).unwrap();
        assert_eq!(load(&entry).unwrap()["alias"], "changed");
        env.vars[2].value = "typed".into();
        fill(&entry, env).unwrap();
        assert_eq!(env.vars[1].value, "example-alpha");
        assert!(env.vars[1].secret);
        assert_eq!(env.vars[2].value, "typed");
        assert!(
            !serde_json::to_string(&store::sanitized(&project))
                .unwrap()
                .contains("example-alpha")
        );

        let env = &mut project.environments[0];
        env.vars[2].value.clear();
        env.vars[2].secret = false;
        env.vars[1].value.clear();
        env.vars[1].enabled = false;
        assert!(fill(&entry, env).is_err());
        assert!(env.vars[2].value.is_empty());
        assert!(env.vars[1].value.is_empty());
        write(&entry, env, Action::Forget).unwrap();
        assert!(load(&entry).unwrap().is_empty());
        write(&entry, env, Action::Forget).unwrap();
    }

    #[test]
    fn scopes_cannot_overlap_or_follow_an_environment_switch() {
        let mut p = sample();
        let original = account(&p).unwrap();
        let mut draft = Draft::default();
        draft.apply(Action::Save, &mut p).unwrap();
        p.id = "Local".into();
        assert_ne!(account(&p).unwrap(), original);
        assert!(draft.commit(&p).unwrap().is_err());
        assert!(draft.commit(&p).is_none());
        p.id = "local.e".into();
        p.environments[0].id = "1".into();
        p.active_env = "1".into();
        assert_ne!(account(&p).unwrap(), original);
        p.environments.push(p.environments[0].clone());
        assert!(account(&p).is_err());
        p.id.clear();
        assert!(account(&p).is_err());
    }

    #[test]
    fn only_confirming_an_unchanged_draft_performs_an_operation() {
        let mut p = sample();
        let mut state = State::default();
        assert!(state.vault.commit(&p).is_none());
        let save = EnvAction::Keychain(Action::Save);
        let forget = EnvAction::Keychain(Action::Forget);
        apply(forget, &mut state, &mut p).unwrap();
        apply(forget, &mut state, &mut p).unwrap();
        assert!(state.vault.commit(&p).is_none());
        apply(save, &mut state, &mut p).unwrap();
        change(&Field::Value(0, 1), "modified".into(), &mut state, &mut p);
        assert!(state.vault.commit(&p).is_none());
        apply(save, &mut state, &mut p).unwrap();
        assert!(state.vault.commit(&p).unwrap().is_ok());
        assert!(state.vault.commit(&p).is_none());
        apply(forget, &mut state, &mut p).unwrap();
        apply(EnvAction::New, &mut state, &mut p).unwrap();
        assert!(state.vault.commit(&p).is_none());
        assert!(apply(save, &mut state, &mut p).is_err());
        assert!(apply(EnvAction::Keychain(Action::Fill), &mut state, &mut p).is_err());
        apply(EnvAction::Select(0), &mut state, &mut p).unwrap();
        assert!(apply(EnvAction::Private(2), &mut state, &mut p).is_err());
        assert!(p.environments[0].vars[2].secret);
    }

    #[test]
    fn corrupt_or_inaccessible_entries_do_not_overwrite_values_or_echo_errors() {
        let entry = open("").unwrap();
        let mut p = sample();
        let env = &mut p.environments[0];
        entry.set_secret(b"broken").unwrap();
        assert!(write(&entry, env, Action::Save).is_err());
        assert_eq!(entry.get_secret().unwrap(), b"broken");
        env.vars[1].value.clear();
        assert!(fill(&entry, env).is_err());
        assert!(env.vars[1].value.is_empty());
        let mock = entry
            .get_credential()
            .downcast_ref::<keyring::mock::MockCredential>()
            .unwrap();
        mock.set_error(Error::BadEncoding(b"private-marker".to_vec()));
        assert!(!fill(&entry, env).unwrap_err().contains("private-marker"));
    }
}
