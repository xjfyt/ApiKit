//! Path bindings are a view of pre-request assignments. The URL remains the
//! source of placeholder names and no variable is ever written to an environment.
use super::*;
use apikit_core::{Environment, store};
use std::collections::{HashMap, HashSet};

pub(crate) fn names(raw: &str) -> Vec<&str> {
    let url = raw.trim();
    if url.len() > 65536 {
        return vec![];
    }
    let base = url.split(['?', '#']).next().unwrap_or_default();
    let path = if base.starts_with('/') && !base.starts_with("//") {
        base
    } else if let Some(rest) = base.strip_prefix("{{") {
        let Some((_, rest)) = rest.split_once("}}") else {
            return vec![];
        };
        if !rest.starts_with('/') {
            return vec![];
        }
        rest
    } else if let Some((scheme, tail)) = base.split_once("://")
        && (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
    {
        tail.split_once('/').map(|(_, s)| s).unwrap_or_default()
    } else {
        return vec![];
    };

    let mut names = vec![];
    let mut seen = HashSet::new();
    let mut tail = path;
    while let Some((_, after)) = tail.split_once("{{")
        && let Some((key, rest)) = after.split_once("}}")
    {
        tail = rest;
        let key = key.trim();
        if !key.is_empty()
            && key != "__APIKIT_PRIVATE__"
            && key.len() <= 256
            && !key.contains(['{', '}'])
            && !key.chars().any(char::is_control)
            && seen.insert(key)
        {
            names.push(key);
        }
    }
    names
}

// An enabled assignment always wins over a disabled one. The runner evaluates
// them from top to bottom, so the last enabled occurrence is the effective one.
fn positions(rows: &[Row]) -> HashMap<&str, usize> {
    let mut result = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        let pos = result.entry(row.key.trim()).or_insert(i);
        if row.enabled || !rows[*pos].enabled {
            *pos = i;
        }
    }
    result
}

pub(crate) fn position(req: &Request, key: &str) -> Option<usize> {
    positions(&req.pre).get(key).copied()
}

pub(crate) fn bind(req: &mut Request, key: &str) -> Result<(usize, bool), String> {
    if !names(&req.url).contains(&key) {
        return Err(stale());
    }
    if let Some(i) = position(req, key) {
        return Ok((i, false));
    }
    let i = req.pre.len();
    req.pre.push(Row {
        key: key.into(),
        secret: store::sensitive(key),
        enabled: false,
        ..Default::default()
    });
    Ok((i, true))
}

pub(crate) fn scroll_to_assignment(i: usize) -> f32 {
    (TITLE + HEAD + i as f32 * ROW - 12.).max(0.)
}

const HEIGHT: f32 = 39.;

pub(super) fn height(keys: &[&str]) -> f32 {
    if keys.is_empty() {
        0.
    } else {
        TITLE + HEIGHT * keys.len() as f32 + 4.
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    rect: Rect,
    keys: &[&str],
    req: &Request,
    env: Option<&Environment>,
) {
    if keys.is_empty() || rect.y + rect.h < ui.clip.y {
        return;
    }
    title(ui, rect, "Path 路径参数");
    let hint = if rect.w >= 590. {
        "前置赋值优先于场景和环境，仅在发送时替换"
    } else {
        "仅在发送时替换"
    };
    ui.text(
        r(rect.x + 118., rect.y, rect.w - 120., TITLE),
        hint,
        12.,
        MUTED,
        false,
    );
    let area = r(rect.x, rect.y + TITLE, rect.w, keys.len() as f32 * HEIGHT);
    ui.border(area, LINE, 9.);
    let bindings = positions(&req.pre);
    let provided = env
        .into_iter()
        .flat_map(|e| &e.vars)
        .filter(|v| v.enabled)
        .map(|v| v.key.as_str())
        .collect::<HashSet<_>>();
    let key_width = (area.w * 0.29).clamp(95., 290.);
    let first = ((ui.clip.y - area.y).max(0.) / HEIGHT).floor() as usize;
    for (index, key) in keys.iter().copied().enumerate().skip(first) {
        let y = area.y + index as f32 * HEIGHT;
        if y >= ui.clip.bottom() {
            break;
        }
        if index > 0 {
            ui.line(area.x + 1., y, area.w - 2.);
        }
        let name = r(area.x + 12., y, key_width - 16., HEIGHT);
        ui.mono(name, &format!("{{{{{key}}}}}"), 12.5, ACCENT, false);
        if ui.hover(name) {
            ui.io.hint = key.to_owned();
        }
        let button = r(area.right() - 102., y + 5., 94., 29.);
        let x = area.x + key_width;
        let source = if provided.contains(key) {
            "当前环境"
        } else {
            "待传入"
        };
        let binding = bindings.get(key).copied();
        if let Some(i) = binding {
            let row = &req.pre[i];
            let enabled = row.enabled;
            let toggle = r(x, y + 1., 33., HEIGHT - 2.);
            check(ui, toggle, enabled, Action::Toggle(Table::Pre, i));
            if ui.hover(toggle) {
                ui.io.hint = "启用或停用同名的前置赋值".into();
            }
            let label = if enabled { "前置赋值" } else { source };
            ui.text(
                r(x + 37., y, 64., HEIGHT),
                label,
                12.5,
                if enabled { GREEN } else { MUTED },
                false,
            );
            let edit = r(x + 106., y + 5., (button.x - x - 112.).max(0.), 29.);
            if edit.w > 54. {
                edit_box(
                    ui,
                    edit,
                    Field::Cell(Table::Pre, i, Column::Value),
                    &row.value,
                    if enabled {
                        "前置变量值"
                    } else {
                        "填写后勾选启用"
                    },
                    false,
                    row.secret || store::sensitive(key),
                );
            }
        } else {
            let available = button.x - x - 8.;
            ui.text(
                r(x + 6., y, available - 6., HEIGHT),
                if provided.contains(key) {
                    "当前环境"
                } else if available > 184. {
                    "由环境或场景传入"
                } else {
                    "待传入"
                },
                12.5,
                MUTED,
                false,
            );
        }
        if ui.hover(button) {
            ui.fill(button, PALE, 7.);
            ui.io.hint = if binding.is_some() {
                "转到对应的前置变量"
            } else {
                "新增停用的前置赋值，勾选后生效"
            }
            .into();
        }
        ui.center(
            button,
            if binding.is_some() {
                "查看赋值  ›"
            } else {
                "＋ 添加赋值"
            },
            12.5,
            ACCENT,
            true,
        );
        ui.hit(button, A::BindPath(key.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{fixture, snap};
    use folio_render::Renderer;

    #[test]
    fn path_ignores_authority_query_fragment_and_duplicate_names() {
        assert_eq!(
            names(
                " HTTPS://{{host}}:8080/shops/{{ id }}/{{id}}/items/{{商品}}?q={{term}}#{{tab}} "
            ),
            ["id", "商品"]
        );
        assert_eq!(names("{{baseUrl}}/v1/{{a}}-{{b}}"), ["a", "b"]);
        assert_eq!(names("/{{a}}#{{b}}"), ["a"]);
        for url in [
            "https://{{host}}",
            "//{{host}}",
            "{{baseUrl}}?a={{a}}",
            "/{{}}/{{__APIKIT_PRIVATE__}}",
            "/{{incomplete",
            "file:///x/{{id}}",
        ] {
            assert!(names(url).is_empty(), "{url}");
        }
    }

    #[test]
    fn binding_is_explicit_and_tracks_the_last_effective_assignment() {
        let mut req = Request::new();
        req.url = "/items/{{id}}/{{token}}".into();
        assert_eq!(bind(&mut req, "id"), Ok((0, true)));
        assert!(!req.pre[0].enabled);
        req.pre.push(Row::new(" id ", "2"));
        req.pre.push(Row::new("id", "3"));
        req.pre.push(req.pre[0].clone());
        assert_eq!(bind(&mut req, "id"), Ok((2, false)));
        req.pre[2].enabled = false;
        assert_eq!(bind(&mut req, "id"), Ok((1, false)));
        req.pre[1].enabled = false;
        assert_eq!(bind(&mut req, "id"), Ok((3, false)));
        assert_eq!(bind(&mut req, "token"), Ok((4, true)));
        assert!(req.pre[4].secret);
        req.url = "/".into();
        assert!(bind(&mut req, "id").is_err());
        assert_eq!(req.pre.len(), 5);
    }

    #[test]
    fn params_and_pre_share_one_draft_without_rewriting_the_template() {
        let (_rt, mut app) = fixture();
        let url = "{{baseUrl}}/shops/{{shopId}}/items/{{itemId}}/orders/{{orderId}}?lang=zh";
        app.work.change(&F::Url, url.into());
        app.work.t().request.pre = vec![Row::new("shopId", "central")];
        app.work.projects[0].environments[0]
            .vars
            .push(Row::new("itemId", "2"));
        app.act(A::Page(0));
        let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
        snap(&mut g, &mut app, "path-params");
        let button = A::BindPath("orderId".into());
        let hit = app.io.hits.rect_of(&button).unwrap();
        app.pointer_down(hit.x + 8., hit.y + 12.);
        app.pointer_up(hit.x + 8., hit.y + 12.);
        assert_eq!(app.work.tab().page, 5);
        snap(&mut g, &mut app, "path-assignment");
        let field = F::Req(Field::Cell(Table::Pre, 1, Column::Value));
        assert_eq!(app.io.focus.as_ref().map(|f| &f.field), Some(&field));
        app.work.change(&field, "123".into());
        app.act(A::Page(0));
        assert!(!app.work.tab().request.pre[1].enabled);
        app.act(A::Req(Action::Toggle(Table::Pre, 1)));
        let t = app.work.tab();
        assert!(t.request.pre[1].enabled);
        assert_eq!(t.request.pre[1].value, "123");
        assert_eq!(t.request.url, url);
        assert_eq!(t.query.len(), 1);
        app.work.theme = crate::theme::Mode::Dark;
        let mut compact = Renderer::offscreen(980., 672., 1., WHITE, None, None).unwrap();
        snap(&mut compact, &mut app, "path-params-dark");
        app.act(button);
        assert_eq!(app.work.tab().request.pre.len(), 2);
    }
}
