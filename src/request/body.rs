use super::*;
use crate::editor::Editor;

const KINDS: [(&str, &str, f32); 7] = [
    ("none", "none", 53.),
    ("multipart", "form-data", 87.),
    ("form", "x-www-form-urlencoded", 167.),
    ("json", "JSON", 56.),
    ("xml", "XML", 54.),
    ("text", "Text", 53.),
    ("binary", "Binary", 66.),
];

pub(super) fn select(req: &mut Request, kind: &str) -> Result<(), String> {
    if kind == req.body_kind {
        return Ok(());
    }
    if kind == "form" && req.form.iter().any(|row| row.file && row.enabled) {
        return Err("此表单含文件，请先取消勾选文件，或使用 form-data".into());
    }
    // Never reinterpret text as a local path or a local path as body text.
    if kind == "binary" || req.body_kind == "binary" {
        if !req.body.is_empty()
            && req.body_kind != "binary"
            && !confirm("切换到二进制文件将清空当前文本正文。要继续吗？")
        {
            return Ok(());
        }
        req.body.clear();
    }
    req.body_kind = kind.into();
    Ok(())
}

fn confirm(message: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title("ApiKit")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show()
        == rfd::MessageDialogResult::Ok
}

pub(super) fn file(req: &mut Request, index: Option<usize>) -> Result<(), String> {
    let target = match index {
        Some(i) if req.body_kind == "multipart" => {
            let row = req.form.get_mut(i).filter(|v| v.file).ok_or_else(stale)?;
            &mut row.value
        }
        None if req.body_kind == "binary" => &mut req.body,
        _ => return Err(stale()),
    };
    if let Some(path) = rfd::FileDialog::new().set_title("选择附件").pick_file() {
        *target = path
            .into_os_string()
            .into_string()
            .map_err(|_| "文件路径不是有效的 Unicode 文本")?;
    }
    Ok(())
}

pub(super) fn set_file(req: &mut Request, index: usize, to_file: bool) -> Result<(), String> {
    if req.body_kind != "multipart" {
        return Err(stale());
    }
    if index == req.form.len() && to_file {
        req.form.push(Row::new("", ""));
    }
    if index == req.form.len() && !to_file {
        return Ok(());
    }
    let row = req.form.get_mut(index).ok_or_else(stale)?;
    if row.file != to_file {
        if to_file
            && !row.value.is_empty()
            && !confirm("切换到文件会清空该字段的文本值。要继续吗？")
        {
            return Ok(());
        }
        row.file = to_file;
        row.value.clear();
    }
    Ok(())
}

/// Only change insignificant whitespace. In particular keep duplicate keys,
/// number precision, escape sequences, and unquoted template tokens intact.
pub(super) fn format(req: &mut Request) -> Result<(), String> {
    if req.body_kind != "json" {
        return Err(stale());
    }
    if req.body.len() > 2 * 1024 * 1024 {
        return Err("正文大于 2 MiB，请分段编辑".into());
    }
    let mut out = String::with_capacity(req.body.len());
    let mut validation = String::with_capacity(req.body.len());
    let mut chars = req.body.chars().peekable();
    let mut quoted = false;
    let mut escaped = false;
    let mut previous = ' ';
    let mut level = 0usize;
    while let Some(ch) = chars.next() {
        if out.len() > 8 * 1024 * 1024 || level > 128 {
            return Err("格式化结果过大或层级过深".into());
        }
        if quoted {
            out.push(ch);
            validation.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        if ch == '{' && chars.peek() == Some(&'{') {
            chars.next();
            let mut name = String::new();
            loop {
                match chars.next() {
                    Some('}') if chars.next() == Some('}') => break,
                    Some(c) if !matches!(c, '}' | '\r' | '\n' | '{') => name.push(c),
                    _ => return Err("请检查变量引用的花括号".into()),
                }
            }
            if name.trim().is_empty() {
                return Err("变量名不能为空".into());
            }
            validation.push('0');
            out.push_str("{{");
            out.push_str(&name);
            out.push_str("}}");
            previous = '0';
            continue;
        }
        validation.push(ch);
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            continue;
        }
        if matches!(ch, '}' | ']') {
            level = level.saturating_sub(1);
        }
        let empty = matches!((previous, ch), ('{', '}') | ('[', ']'));
        if !empty && (matches!(previous, '{' | '[' | ',') || matches!(ch, '}' | ']')) {
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', level * 2));
        }
        out.push(ch);
        if ch == ':' {
            out.push(' ');
        }
        if matches!(ch, '{' | '[') {
            level += 1;
        }
        quoted = ch == '"';
        previous = ch;
    }
    serde_json::from_str::<serde::de::IgnoredAny>(&validation)
        .map_err(|e| format!("JSON 格式错误，第 {} 行第 {} 列", e.line(), e.column()))?;
    req.body = out;
    Ok(())
}

fn toolbar(w: f32, active: &str, mut paint: impl FnMut(Rect, &'static str, &'static str)) -> f32 {
    let mut x = 0.;
    let mut y = 9.;
    // Leave room for the JSON actions without sending Binary to a row
    // of its own when a compact window still fits all seven formats.
    let actions = if active == "json" { 163. } else { 0. };
    let budget = w - actions;
    let compact = budget < 554.;
    for (kind, label, width) in KINDS {
        let (label, width) = if kind == "form" && budget < 505. {
            ("urlencoded", 91.)
        } else if compact {
            (label, width - 7.)
        } else {
            (label, width)
        };
        let reserve = if y == 9. { actions } else { 0. };
        if x + width > w - reserve && x > 0. {
            x = 0.;
            y += 34.;
        }
        paint(r(x, y, width, 28.), kind, label);
        x += width + 3.;
    }
    y + 37.
}

pub(super) fn height(req: &Request, w: f32, h: f32) -> f32 {
    let controls = toolbar(w, &req.body_kind, |_, _, _| {});
    match req.body_kind.as_str() {
        "form" | "multipart" => controls + table::height(req.form.len()) - 4.,
        _ => h.max(controls + 90.),
    }
}

// Keep the gutter and token positions identical on both sides of a click.
// The passive first-page preview only reads a bounded prefix. Focus always
// creates an editor from the complete body, regardless of the preview limit.
fn json_editor(ui: &mut Ui<'_, '_>, area: Rect, value: &str) {
    let field = F::Req(Field::Body);
    ui.hit(area, A::Focus(field.clone()));
    ui.io.fields.push(field.clone());
    if ui.io.pending.as_ref().is_some_and(|(key, _)| key == &field) {
        ui.io.json_preview = None;
        let mut editor = Editor::json(value.to_owned(), false, false);
        if let Some((_, Some((x, y)))) = ui.io.pending.take() {
            editor.click(x, y, false);
        }
        ui.io.focus = Some(Focus {
            field: field.clone(),
            editor,
            multi: true,
            secret: false,
            caret: (area.x, area.y),
        });
    }
    let focused = ui.io.focus.as_ref().is_some_and(|v| v.field == field);
    ui.fill(
        area,
        if focused {
            WHITE.alpha(0.66)
        } else {
            PAPER.alpha(0.7)
        },
        8.,
    );
    let border = if focused {
        ACCENT.alpha(0.57)
    } else if ui.hover(area) {
        ACCENT.alpha(0.35)
    } else {
        LINE
    };
    ui.border(area, border, 8.);
    let inner = area.inset(8., 7.);
    ui.f.within(ui.clip, |f| {
        if let Some(focus) = ui.io.focus.as_mut().filter(|v| v.field == field) {
            focus.editor.completion_site(ui.io.completion.site());
            focus.caret = focus.editor.draw(f, inner, 13., true, false, ui.io.active);
        } else {
            let n = value.floor_char_boundary(value.len().min(16 * 1024));
            let preview =
                Editor::json_preview(&mut ui.io.json_preview, &value[..n], n < value.len());
            preview.draw(f, inner, 13., true, false, false);
        }
    });
    if value.is_empty() && (!focused || ui.io.focus.as_ref().unwrap().editor.preedit.is_empty()) {
        ui.mono(
            r(inner.x + 46., inner.y, inner.w - 46., 20.),
            r#"{ "name": "{{name}}" }"#,
            13.,
            SOFT,
            false,
        );
    }
}

pub(super) fn draw(ui: &mut Ui<'_, '_>, area: Rect, req: &Request) {
    let active = req.body_kind.as_str();
    if active != "json" {
        ui.io.json_preview = None;
    }
    let controls = toolbar(area.w, active, |mut rect, kind, label| {
        rect.x += area.x;
        rect.y += area.y;
        if label == "urlencoded" && ui.hover(rect) {
            ui.io.hint = "x-www-form-urlencoded".into();
        }
        pill(
            ui,
            rect,
            label,
            kind == active || (active.is_empty() && kind == "none"),
            Action::BodyKind(kind),
        );
    });
    let inner = r(area.x, area.y + controls, area.w, area.h - controls - 10.);
    match active {
        "none" | "" => {
            ui.fill(inner, PAPER.alpha(0.55), 10.);
            ui.border(inner, LINE, 10.);
            let cy = inner.y + inner.h / 2.;
            ui.icon(
                r(inner.x + inner.w / 2. - 11., cy - 25., 22., 22.),
                "box",
                SOFT,
            );
            ui.center(
                r(inner.x, cy + 5., inner.w, 22.),
                "该请求没有 Body",
                13.,
                MUTED,
                false,
            );
        }
        "form" | "multipart" => table::draw(
            ui,
            r(inner.x, inner.y - 4., inner.w, inner.h + 4.),
            Table::Form,
            req,
            &[],
        ),
        "binary" => {
            let y = inner.y + 5.;
            ui.button(
                r(inner.x, y, 115., 34.),
                "选择文件",
                "upload",
                false,
                A::Req(Action::File(None)),
            );
            ui.text(
                r(inner.x + 128., y, inner.w - 128., 34.),
                if req.body.is_empty() {
                    "尚未选择附件"
                } else {
                    &req.body
                },
                13.,
                MUTED,
                false,
            );
            ui.text(
                r(inner.x, y + 43., inner.w, 24.),
                "发送时从磁盘读取，项目导出后需重新选择附件。",
                12.5,
                SOFT,
                false,
            );
        }
        _ => {
            if active == "json" {
                let complete = r(area.right() - 159., area.y + 9., 70., 28.);
                if ui.hover(complete) {
                    ui.fill(complete, PALE, 7.);
                    ui.io.hint = "显示补全建议  ·  Ctrl Space".into();
                }
                ui.icon(
                    r(complete.x + 7., complete.y + 6., 16., 16.),
                    "list",
                    ACCENT,
                );
                ui.text(
                    r(complete.x + 29., complete.y, 40., complete.h),
                    "补全",
                    13.,
                    ACCENT,
                    false,
                );
                ui.hit(complete, A::Completion(crate::completion::Action::Open));
                let btn = r(area.right() - 84., area.y + 9., 84., 28.);
                if ui.hover(btn) {
                    ui.fill(btn, PALE, 7.);
                }
                ui.icon(r(btn.x + 7., btn.y + 6., 16., 16.), "braces", ACCENT);
                ui.text(
                    r(btn.x + 29., btn.y, 55., btn.h),
                    "格式化",
                    13.,
                    ACCENT,
                    false,
                );
                ui.hit(btn, A::Req(Action::Format));
                json_editor(ui, inner, &req.body);
                return;
            }
            edit_box(
                ui,
                inner,
                Field::Body,
                &req.body,
                match active {
                    "xml" => "<item>{{name}}</item>",
                    _ => "输入请求正文",
                },
                true,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_toolbar_preserves_the_editor_height_at_compact_sizes() {
        for w in [605., 666., 668., 674., 716., 717., 1030.] {
            let mut count = 0;
            let height = toolbar(w, "json", |rect, _, _| {
                count += 1;
                assert!(rect.right() <= w - 163.);
            });
            assert_eq!((height, count), (46., KINDS.len()));
        }
    }

    #[test]
    fn json_keyboard_edits_flow_to_the_draft_and_tab_stays_inside_body() {
        use crate::{App, Key, ModifiersState, NamedKey, Renderer, Work};
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut app = App::new(Work::new(runtime.handle().clone(), None, true).unwrap());
        app.work.t().request.body_kind = "json".into();
        app.work.t().request.body.clear();
        app.act(A::Page(1));
        let mut surface = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
        surface.draw(|f| crate::view::paint(f, &mut app.io, &mut app.work));
        let field = F::Req(Field::Body);
        let area = app.io.hits.rect_of(&A::Focus(field.clone())).unwrap();
        assert!(app.io.json_preview.is_some());
        app.io.cursor = (area.x + 72., area.y + 15.);
        app.act(A::Focus(field.clone()));
        surface.draw(|f| crate::view::paint(f, &mut app.io, &mut app.work));
        assert!(app.io.json_preview.is_none());
        app.key(Key::Character("{".into()), Some("{"), false);
        app.key(Key::Named(NamedKey::Enter), None, false);
        app.key(Key::Named(NamedKey::Tab), None, false);
        assert_eq!(app.work.tab().request.body, "{\n    \n}");
        assert!(app.io.pending.is_none());
        app.modifiers = ModifiersState::SHIFT;
        app.key(Key::Named(NamedKey::Tab), None, false);
        assert_eq!(app.work.tab().request.body, "{\n  \n}");
        app.modifiers = ModifiersState::CONTROL | ModifiersState::SUPER;
        app.key(Key::Character("z".into()), None, false);
        assert_eq!(app.work.tab().request.body, "{\n    \n}");
        app.act(A::Page(0));
        surface.draw(|f| crate::view::paint(f, &mut app.io, &mut app.work));
        assert!(app.io.json_preview.is_none());
    }

    #[test]
    fn formatting_is_lexically_lossless() {
        let mut req = Request::new();
        req.body_kind = "json".into();
        req.body =
            r#"{"p":999999999999999999999,"p":-1.1000e-25,"n":{{qty}},"k":"a, b\"c","b":[{},[]]}"#
                .into();
        format(&mut req).unwrap();
        assert_eq!(
            req.body,
            "{\n  \"p\": 999999999999999999999,\n  \"p\": -1.1000e-25,\n  \"n\": {{qty}},\n  \"k\": \"a, b\\\"c\",\n  \"b\": [\n    {},\n    []\n  ]\n}"
        );
        let before = req.body.clone();
        format(&mut req).unwrap();
        assert_eq!(req.body, before);
        req.body = "{\"x\":}".into();
        assert!(format(&mut req).is_err());
        assert_eq!(req.body, "{\"x\":}");
    }

    #[test]
    fn changing_attachment_type_clears_path() {
        let mut req = Request::new();
        req.body_kind = "binary".into();
        req.body = "secret.file".into();
        select(&mut req, "text").unwrap();
        assert!(req.body.is_empty());
        select(&mut req, "multipart").unwrap();
        set_file(&mut req, 0, true).unwrap();
        req.form[0].value = "secret.file".into();
        assert!(select(&mut req, "form").is_err());
        set_file(&mut req, 0, false).unwrap();
        assert!(req.form[0].value.is_empty());
        assert!(!req.form[0].file);
    }
}

#[cfg(test)]
#[test]
fn toolbar_hit_areas_never_overlap() {
    for width in [420., 515., 600., 860., 1220.] {
        for (active, _, _) in KINDS {
            let mut widgets = vec![];
            let height = toolbar(width, active, |rect, _, _| widgets.push(rect));
            for (i, rect) in widgets.iter().enumerate() {
                assert!(rect.right() <= width);
                assert!(rect.bottom() <= height);
                for other in &widgets[..i] {
                    let overlap = rect.intersect(*other);
                    assert!(overlap.w <= 0. || overlap.h <= 0.);
                }
            }
        }
    }
}
