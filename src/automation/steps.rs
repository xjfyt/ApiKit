//! Scenario steps reference requests by stable ID. Moving or renaming a request
//! never changes the order or meaning of an existing scenario.
use super::*;
use apikit_core::Request;

mod branches;
mod card;
mod groups;
mod rules;

pub(super) const ROW: f32 = 82.;

pub(super) fn selector(p: &Project, single: bool) -> A {
    let modules: HashMap<_, _> = p.modules.iter().map(|m| (&m.id, &m.name)).collect();
    let choices = p
        .requests
        .iter()
        .enumerate()
        .map(|(i, req)| {
            let name = if req.name.is_empty() {
                "未命名接口"
            } else {
                &req.name
            };
            let group = modules.get(&req.module_id).map_or("", |v| v.as_str());
            let path = [
                group,
                if req.quick {
                    "快捷请求"
                } else {
                    &req.folder
                },
                name,
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
            let label = format!("{}   {path}", req.method);
            (
                label,
                view(if single {
                    Action::Single(i)
                } else {
                    Action::Append(i)
                }),
            )
        })
        .collect();
    A::Select(choices)
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    scene: &Scenario,
    project: &Project,
    running: bool,
) {
    let x = area.x;
    let y = area.y;
    let right = area.right();
    let n = scene.steps.len();

    ui.text(r(x, y + 16., 65., 34.), "场景名称", 13., MUTED, false);
    let input = r(
        x + 69.,
        y + 16.,
        ((area.w - 370.) * 0.59).clamp(104., 355.),
        34.,
    );
    ui.fill(input, BACK, 9.);
    ui.border(input, LINE, 9.);
    ui.input(
        input,
        F::Auto(Field::Name),
        &scene.name,
        "未命名场景",
        false,
        false,
    );
    if !running {
        ui.tool(
            r(input.right() + 7., y + 18., 30., 30.),
            "more",
            A::Select(vec![
                ("复制场景".into(), view(Action::Duplicate)),
                ("删除场景…".into(), view(Action::AskDelete)),
            ]),
            "场景操作",
        );
    }
    let folder = r(
        input.right() + 44.,
        input.y,
        (right - 224. - input.right() - 44.).min(264.),
        input.h,
    );
    ui.fill(folder, BACK, 9.);
    ui.border(folder, LINE, 9.);
    ui.icon(r(folder.x + 9., folder.y + 9., 16., 16.), "folder", SOFT);
    ui.input(
        r(folder.x + 24., folder.y, folder.w - 24., folder.h),
        F::Auto(Field::Folder),
        &scene.folder,
        "目录名称（可选）",
        false,
        false,
    );
    if ui.hover(folder) {
        ui.io.hint = "使用相同的目录名称，将场景分组显示在侧栏中".into();
    }
    if !running && auto.delete_target.as_ref() == Some(&Source::Scene(scene.id.clone())) {
        let confirm = r(x, y + 70., area.w, 56.);
        ui.fill(confirm, RED.alpha(0.06), 12.);
        let used = project
            .suites
            .iter()
            .any(|suite| suite.scene_ids.contains(&scene.id));
        let message = if used {
            "此场景被套件引用，请先从测试套件中移除。"
        } else {
            "删除场景和内嵌数据？原接口、静态数据和报告将保留。"
        };
        ui.text(
            r(x + 15., y + 70., area.w - 212., 56.),
            message,
            13.,
            INK,
            true,
        );
        ui.button(
            r(right - 183., y + 82., 73., 32.),
            "取消",
            "",
            false,
            view(Action::CancelDelete),
        );
        if used {
            ui.button(
                r(right - 100., y + 82., 88., 32.),
                "查看套件",
                "",
                true,
                A::OpenSuites,
            );
        } else {
            ui.button(
                r(right - 100., y + 82., 88., 32.),
                "删除",
                "trash",
                true,
                view(Action::ConfirmDelete),
            );
        }
        return;
    }
    let policy = r(right - 205., y + 17., 205., 32.);
    let selected = scene.stop_on_fail;
    let toggle = r(policy.right() - 38., policy.y + 5., 37., 22.);
    ui.text(
        r(policy.x, policy.y, 162., policy.h),
        "一行失败后停止整个场景",
        13.,
        if selected { INK } else { MUTED },
        false,
    );
    ui.fill(
        toggle,
        if selected {
            ACCENT
        } else {
            Color::hex(0xd1d6e4)
        },
        11.,
    );
    let knob = ui.slide(
        "fail-policy",
        r(if selected { 17. } else { 2. }, 2., 18., 18.),
    );
    ui.fill(
        r(toggle.x + knob.x, toggle.y + knob.y, knob.w, knob.h),
        Color::hex(0xfefeff),
        9.,
    );

    ui.hit(policy, view(Action::StopOnFail));
    if ui.hover(policy) {
        ui.io.hint = "关闭时，当前行失败后继续执行下一行数据".into();
    }
    ui.text(r(x, y + 72., 94., 32.), "测试步骤", 16., INK, true);
    if area.w > 488. {
        let details = r(x + 80., y + 72., area.w - 204., 32.);
        let plan = auto.flow.planned(project, scene);
        let invalid = plan.is_err();
        let (label, color) = match plan {
            Ok(0) if n > 0 => ("全部步骤已停用".to_owned(), MUTED),
            Ok(max) => {
                let rows = runner::scenario_data(project, scene).map_or(1, |d| d.len().max(1));
                let source = project
                    .datasets
                    .iter()
                    .find(|t| t.id == scene.dataset_id)
                    .map(|t| format!("    ·    {}", t.name))
                    .unwrap_or_default();
                (
                    format!("{n} 步  ×  {rows} 行    ·    请求预算上限 {max} 次{source}"),
                    MUTED,
                )
            }
            Err(error) => (error, RED),
        };
        ui.text(
            details,
            &label,
            12.5,
            if ui.hover(details) { ACCENT } else { color },
            false,
        );
        ui.hit(details, view(Action::Page(1)));
        if ui.hover(details) {
            ui.io.hint = if invalid {
                label
            } else {
                "预检计入全部数据行、循环、重复次数和两个分支。点击配置测试数据。".into()
            };
        }
    }
    if !project.requests.is_empty() && n > 0 {
        ui.button(
            r(right - 109., y + 72., 109., 32.),
            "添加步骤",
            "plus",
            false,
            view(Action::Choose(false)),
        );
    }
    let area = r(x, y + 113., area.w, area.h - 120.);
    if n == 0 {
        if project.requests.is_empty() {
            empty(
                ui,
                area,
                "link",
                "还没有已保存的接口",
                "先在接口管理中保存请求，再将它添加到场景。",
                Some(("快捷请求", A::New)),
            );
        } else {
            empty(
                ui,
                area,
                "layers",
                "编排第一个测试步骤",
                "选择要引用的接口，后置断言和提取规则会一同执行。",
                Some(("添加步骤", view(Action::Choose(false)))),
            );
        }
        return;
    }
    let editor = &mut auto.flow;
    let open = editor.opened.filter(|&i| i < n);
    let target = open.map_or(0., |i| rules::height(scene.options.get(i)));
    let slide = ui.slide("step-panel", r(0., 0., 0., target)).h;
    if slide == 0. {
        editor.folding = None;
    }
    let expanded = open.or(editor.folding).filter(|i| *i < n).unwrap_or(n);
    let extra = if expanded < n { slide } else { 0. };
    if editor.reveal
        && let Some(i) = open
    {
        let top = i as f32 * ROW;
        let focus = editor.reveal_clause.and_then(|(g, k)| {
            let opt = scene.options.get(i)?;
            let header = groups::bottom(opt, g, k)?;
            Some(top + ROW + extra.min(header))
        });
        let lower = if let Some(bottom) = focus {
            (bottom + 8. - area.h).max(0.)
        } else {
            (top + ROW + extra - area.h).max(0.).min(top)
        };
        auto.offset = auto.offset.clamp(lower, top.max(lower));
        editor.reveal = extra < target;
        if !editor.reveal {
            editor.reveal_clause = None;
        }
    }
    let h = n as f32 * ROW + extra + 44.;
    auto.offset = auto.offset.clamp(0., (h - area.h).max(0.));
    let prev = ui.clip;
    ui.clip = prev.intersect(area);
    auto.drag.layout(
        ui,
        drag::Layout {
            area: ui.clip,
            count: n,
            expanded,
            extra,
            max_offset: (h - area.h).max(0.),
        },
        &mut auto.offset,
    );
    let start = ((auto.offset - extra).max(0.) / ROW).floor() as usize;
    let end = (((auto.offset + area.h) / ROW).ceil() as usize).min(n);
    for i in start..end {
        let top = area.y + i as f32 * ROW - auto.offset + if i > expanded { extra } else { 0. };
        let height = ROW + if i == expanded { extra } else { 0. };
        if top + height < area.y || top >= area.bottom() {
            continue;
        }
        let req = project
            .requests
            .iter()
            .enumerate()
            .find(|(_, r)| r.id == scene.steps[i]);
        card::draw(
            ui,
            r(x, top, area.w - 9., height),
            i,
            scene,
            editor,
            req,
            !running && n > 1,
        );
    }
    let hint_y = area.y + n as f32 * ROW + extra - auto.offset + 8.;
    ui.text(
        r(x + 46., hint_y, area.w - 55., 27.),
        if !running && n > 1 {
            "拖动序号调整步骤顺序，点击接口名称编辑原接口。"
        } else {
            "点击接口名称编辑原接口。执行规则仅对当前步骤生效。"
        },
        12.2,
        SOFT,
        false,
    );
    auto.drag.paint(ui, auto.offset, scene);
    ui.clip = prev;
    ui.scrollbar(r(area.x, area.y, area.w + 6., area.h), h, auto.offset);
}
