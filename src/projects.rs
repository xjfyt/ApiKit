//! The local index stays usable even without a configured server or session.
use crate::{ui::*, workbench::Work};

fn index(w: &Work) -> Vec<usize> {
    let query = w.filter.trim().to_lowercase();
    let mut ids = Vec::new();
    for (i, p) in w.projects.iter().enumerate() {
        if query.is_empty()
            || p.name.to_lowercase().contains(&query)
            || p.description.to_lowercase().contains(&query)
        {
            ids.push(i);
        }
    }
    ids.sort_by_key(|&i| i != w.project);
    ids
}

pub fn draw(u: &mut Ui, area: Rect, w: &mut Work) {
    let width = (area.w - 76.).min(1200.);
    let x = (area.x + (area.w - width) * 0.5).round();
    let top = area.y + 34.;
    let end = x + width;
    u.text(r(x, top, width - 430., 32.), "我的项目", 24., INK, true);
    u.text(
        r(x, top + 38., width - 430., 23.),
        "在本机编辑和调试，按需同步到团队项目",
        13.5,
        MUTED,
        false,
    );
    for (index, (name, icon, action)) in [
        ("新建项目", "plus", A::NewProject),
        ("导入项目", "download", A::Import),
        ("云端同步", "refresh", A::SettingsPage(6)),
    ]
    .into_iter()
    .enumerate()
    {
        u.button(
            r(end - 112. - index as f32 * 122., top + 10., 112., 34.),
            name,
            icon,
            index == 0,
            action,
        )
    }
    let ids = index(w);
    let search = r(end - 269., top + 86., 269., 34.);
    u.fill(search, MUTED.alpha(0.05), 11.);
    u.border(search, LINE, 11.);
    u.icon(r(search.x + 10., search.y + 9., 16., 16.), "search", MUTED);
    u.input(
        r(search.x + 25., search.y, search.w - 54., search.h),
        F::Filter,
        &w.filter,
        "搜索名称或简介",
        false,
        false,
    );
    if !w.filter.is_empty() {
        u.tool(
            r(end - 28., search.y + 4., 25., 25.),
            "close",
            A::ClearFilter,
            "清除搜索",
        );
    }
    u.text(r(x, search.y, 100., search.h), "本地项目", 16., INK, true);
    let total = r(x + 76., search.y + 6., 34., 22.);
    u.fill(total, PALE, 10.);
    u.center(total, &ids.len().to_string(), 12.5, ACCENT, true);
    let body = r(x - 2., top + 139., width + 4., area.bottom() - top - 148.);
    let prior = u.clip;
    u.clip = u.clip.intersect(body);
    let columns = ((width + 16.) / 339.).floor().clamp(2., 3.) as usize;
    let pitch = (width + 16.) / columns as f32;
    let height = ids.len().div_ceil(columns) as f32 * 176.;
    w.settings_y = w.settings_y.clamp(0., (height - body.h).max(0.));
    for (pos, &id) in ids.iter().enumerate() {
        let b = r(
            x + (pos % columns) as f32 * pitch,
            body.y + 3. + (pos / columns) as f32 * 176. - w.settings_y,
            pitch - 16.,
            160.,
        );
        if b.bottom() < body.y || b.y > body.bottom() {
            continue;
        }
        card(u, b, w, id);
    }
    if ids.is_empty() {
        u.center(
            r(x, body.y + 60., width, 26.),
            "没有匹配的项目",
            15.,
            MUTED,
            true,
        );
        u.button(
            r(x + width / 2. - 55., body.y + 104., 110., 32.),
            "清除搜索",
            "close",
            false,
            A::ClearFilter,
        );
    }
    u.clip = prior;
    u.scrollbar(r(area.x, body.y, area.w, body.h), height, w.settings_y)
}

fn card(u: &mut Ui, b: Rect, w: &Work, id: usize) {
    let p = &w.projects[id];
    let current = id == w.project;
    let hot = u.io.motion.heat(b, u.hover(b));
    let c = if current { ACCENT } else { BLUE };
    u.gradient(
        b,
        17.,
        c.alpha(if current { 0.085 } else { 0.04 } + hot * 0.05),
        c.alpha(0.014 + hot * 0.04),
        120.,
    );
    u.border(
        b,
        if current || hot > 0. {
            c.alpha(0.35 + hot * 0.28)
        } else {
            LINE
        },
        17.,
    );
    let x = b.x + 20.;
    let badge = r(x, b.y + 20., 41., 41.);
    u.fill(badge, c.alpha(0.12), 12.);
    u.icon(badge.inset(9., 9.), "box", c);
    u.text(
        r(x + 53., b.y + 17., b.w - 116., 24.),
        &p.name,
        16.,
        INK,
        true,
    );
    let source = w
        .cloud
        .version(&p.id)
        .map_or_else(|| "仅本机".to_owned(), |v| format!("已关联  ·  v{v}"));
    let label = if current {
        format!("当前项目   ·   {source}")
    } else {
        source
    };
    u.text(
        r(x + 53., b.y + 41., b.w - 115., 22.),
        &label,
        12.5,
        c,
        current,
    );
    u.icon(r(b.right() - 36., b.y + 29., 17., 17.), "right", MUTED);
    let summary = format!(
        "{} 个模块   ·   {} 个数据模型   ·   {} 个环境",
        p.modules.len() + 1,
        p.models.len(),
        p.environments.len()
    );
    u.text(
        r(x, b.y + 72., b.w - 40., 22.),
        p.description
            .lines()
            .next()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(&summary),
        13.,
        MUTED,
        false,
    );
    u.line(x, b.y + 109., b.w - 40.);
    let col = (b.w - 40.) / 3.;
    let count = p.requests.iter().filter(|q| !q.quick).count();
    for (i, (icon, label, n)) in [
        ("api", "接口", count),
        ("book", "文档", p.documents.len()),
        ("automation", "场景", p.scenarios.len()),
    ]
    .into_iter()
    .enumerate()
    {
        let left = x + i as f32 * col;
        u.icon(r(left, b.y + 126., 16., 16.), icon, MUTED);
        u.text(
            r(left + 21., b.y + 121., col - 21., 26.),
            &format!("{label}  {n}"),
            12.5,
            MUTED,
            false,
        );
    }
    u.hit(b, A::ChooseProject(id));
}

pub fn landing(u: &mut Ui, b: Rect) {
    use crate::library::{Action, Create};
    let width = (b.w - 60.).min(699.);
    let pitch = (width + 13.) / 4.;
    let center = b.x + b.w / 2.;
    let y = b.y + (b.h - 159.) * 0.47;
    u.tool(
        r(b.x + 13., b.y + 10., 30., 29.),
        "plus",
        A::Library(Action::Create),
        "新建",
    );
    u.line(b.x + 1., b.y + 46., b.w - 2.);
    for (i, (title, icon, color, act)) in [
        (
            "新建 HTTP 接口",
            "api",
            BLUE,
            Action::NewRequest(String::new()),
        ),
        ("新建数据模型", "box", ACCENT, Action::Add(Create::Model)),
        (
            "新建 Markdown",
            "file",
            Color::hex(0x3989bc),
            Action::Add(Create::Markdown),
        ),
        ("快捷请求", "bolt", GREEN, Action::Quick),
    ]
    .into_iter()
    .enumerate()
    {
        let slot = r(center - width / 2. + pitch * i as f32, y, pitch - 13., 159.);
        let heat = u.io.motion.heat(slot, u.hover(slot));
        u.gradient(
            slot,
            17.,
            color.alpha(0.04 + heat * 0.07),
            color.alpha(0.015),
            135.,
        );
        u.border(slot, if heat > 0. { color.alpha(0.4) } else { LINE }, 17.);
        u.icon(
            r(
                slot.x + slot.w / 2. - 19.,
                slot.y + 36. - heat * 2.,
                38.,
                38.,
            ),
            icon,
            color,
        );
        u.line(slot.x + 14., slot.y + 106., slot.w - 28.);
        u.center(
            r(slot.x, slot.y + 106., slot.w, 52.),
            title,
            13.6,
            INK,
            true,
        );
        u.hit(slot, A::Library(act));
    }
    u.button(
        r(center - 122., y + 187., 115., 32.),
        "导入项目",
        "download",
        false,
        A::Import,
    );
    u.button(
        r(center + 7., y + 187., 115., 32.),
        "导入 cURL",
        "terminal",
        false,
        A::Curl,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        library, resources,
        tests::{fixture, snap},
        theme::Mode,
        workbench::Modal,
    };
    use apikit_core::Project;
    use folio_render::Renderer;

    #[test]
    fn home_filter_keeps_project_identity_and_setting_scopes_are_distinct() {
        let (_rt, mut app) = fixture();
        app.work.projects.push(Project {
            id: "work".into(),
            name: "库存服务".into(),
            description: "Warehouse".into(),
            ..Default::default()
        });
        app.work.projects.push(Project {
            id: "news".into(),
            name: "内容中心".into(),
            ..Default::default()
        });
        let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
        app.act(A::Nav(5));
        snap(&mut g, &mut app, "project-home");
        assert!(app.io.hits.rect_of(&A::ChooseProject(0)).is_some());
        app.work.change(&F::Filter, "WARE".into());
        assert_eq!(index(&app.work), vec![1]);
        g.resize_offscreen(980., 660., 1.);
        snap(&mut g, &mut app, "project-filter");
        assert!(app.io.hits.rect_of(&A::ChooseProject(0)).is_none());
        assert!(app.io.hits.rect_of(&A::ChooseProject(1)).is_some());
        app.act(A::SettingsPage(6));
        assert_eq!((app.work.nav, app.work.settings_page), (3, 6));
        assert!(app.work.filter.is_empty());
        snap(&mut g, &mut app, "project-sync");
        assert!(
            app.io
                .hits
                .rect_of(&A::Focus(F::Cloud(crate::cloud::Field::Code)))
                .is_some()
        );
        app.act(A::SettingsPage(3));
        app.act(A::Nav(3));
        assert_eq!(app.work.settings_page, 0);
        app.act(A::RenameProject);
        assert_eq!(app.work.extra, app.work.p().description);
        app.work.change(&F::Extra, "未保存".into());
        app.act(A::Dismiss);
        assert_ne!(app.work.p().description, "未保存");
        app.act(A::ChooseProject(0));
        assert_eq!(app.work.nav, 0);
    }

    #[test]
    fn last_closed_tab_shows_create_options_and_does_not_leave_an_extra_blank() {
        let (_rt, mut app) = fixture();
        let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
        app.act(A::Close(0));
        assert!(app.work.landing);
        snap(&mut g, &mut app, "create-choices");
        assert!(app.io.hits.rect_of(&A::Send).is_none());
        let doc = A::Library(library::Action::Add(library::Create::Markdown));
        assert!(app.io.hits.rect_of(&doc).is_some());
        app.act(doc);
        assert_eq!(app.work.modal, Some(Modal::Resource));
        app.act(A::Dismiss);
        assert!(app.work.landing);
        app.act(A::Library(library::Action::NewRequest(String::new())));
        assert_eq!(app.work.tabs.len(), 1);
        assert!(!app.work.tab().request.quick);
        assert!(!app.work.landing);
        app.act(A::New);
        assert!(app.work.tab().request.quick);
        assert_eq!(app.work.tabs.len(), 2);
        app.act(A::Theme(Mode::Dark));
        app.act(A::Nav(4));
        app.act(A::Resource(resources::Action::Show(resources::Page::Doc(
            "demo-guide".into(),
        ))));
        snap(&mut g, &mut app, "shop-guide");
    }

    #[test]
    fn sample_dataset_runs_both_rows_with_their_own_captures() {
        let (rt, mut app) = fixture();
        let base = crate::demo::start(rt.handle()).unwrap();
        let p = &mut app.work.projects[0];
        p.environments[0].vars[0].value = base;
        p.scenarios[0].dataset_id = p.datasets[0].id.clone();
        let report = rt.block_on(apikit_core::runner::run(
            p,
            &p.scenarios[0],
            &Default::default(),
            Default::default(),
        ));
        assert_eq!(report.steps.len(), 6);
        assert!(report.passed, "{report:?}");
        app.act(A::Nav(1));
        app.act(A::Run);
        assert_eq!(app.work.modal, Some(Modal::Run));
        assert!(app.work.entry.contains("2 行数据"));
    }
}
