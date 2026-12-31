use super::*;
use crate::{response, theme};

fn action(a: Action) -> A {
    A::Resp(response::Action::Media(a))
}
fn open(url: &str) -> A {
    A::Resp(response::Action::OpenUrl(url.to_owned()))
}
pub(super) fn origin(url: &str) -> String {
    url::Url::parse(url).map_or_else(|_| String::new(), |u| u.origin().ascii_serialization())
}

fn label(ui: &mut Ui<'_, '_>, b: Rect, text: &str, sz: f32, c: Color, bold: bool) {
    let s = folio_cpui::truncate_end(text, b.w.max(0.), |s| ui.width(s, sz));
    ui.text(b, &s, sz, c, bold);
    if text != s && ui.hover(b) {
        ui.io.hint = text.into();
    }
}

fn draw_picture(ui: &mut Ui<'_, '_>, b: Rect, img: &Picture, checker: bool) {
    let (w, h) = img.preview.dimensions();
    let scale = (b.w / w as f32).min(b.h / h as f32);
    if scale <= 0. {
        return;
    }
    let dst = b.inset(
        (b.w - scale * w as f32) * 0.5,
        (b.h - scale * h as f32) * 0.5,
    );
    let clip = ui.clip.intersect(b);
    if checker {
        ui.f.checker(
            dst,
            9.,
            (theme::surface(WHITE), theme::surface(Color::hex(0xf0f1f8))),
            clip,
        );
    }
    ui.f.pixels_scaled(dst, w, h, &img.preview, clip);
}

fn navigation(ui: &mut Ui<'_, '_>, bar: Rect, media: &Media, index: usize) {
    let total = media.items.len();
    if total == 1 {
        return;
    }
    let y = bar.y + (bar.h - 28.) * 0.5;
    ui.tool(
        r(bar.x, y, 28., 28.),
        "left",
        action(Action::Select((index + total - 1) % total)),
        "上一张",
    );
    let count = format!(
        "{} / {total}{}",
        index + 1,
        if media.limited { "+" } else { "" }
    );
    let field = r(bar.x + 29., y, 53., 28.);
    ui.center(field, &count, 12., INK, true);
    if media.limited && ui.hover(field) {
        ui.io.hint = format!("仅预览前 {total} 张图片");
    }
    ui.tool(
        r(bar.x + 83., y, 28., 28.),
        "right",
        action(Action::Select((index + 1) % total)),
        "下一张",
    );
    let width = total as f32 * 37.;
    if width > bar.w - 122. {
        return;
    }
    for (i, item) in media.items.iter().enumerate() {
        let cell = r(bar.x + 120. + i as f32 * 37., y - 1., 31., 30.);
        if i == index {
            let ring = ui.slide("media-selected", cell);
            ui.fill(ring, PALE, 7.);
            ui.border(ring, ACCENT, 7.);
        } else if ui.hover(cell) {
            ui.fill(cell, LINE.alpha(0.6), 7.);
        }
        match item {
            Item::Image(img) => draw_picture(ui, cell.inset(4., 4.), img, false),
            Item::Link(_, _) => ui.icon(cell.inset(7., 7.), "link", BLUE),
            _ => ui.icon(cell.inset(7., 7.), "alert", RED),
        }
        ui.hit(cell, action(Action::Select(i)));
    }
}

fn badge(ui: &mut Ui<'_, '_>, b: Rect, icon: &str, c: Color) {
    ui.fill(b, c.alpha(0.11), b.h * 0.34);
    ui.icon(b.inset(b.w * 0.23, b.h * 0.23), icon, c);
}

fn video(ui: &mut Ui<'_, '_>, b: Rect, v: &Video) {
    let tint = match v.state.as_str() {
        "completed" => GREEN,
        "failed" => RED,
        "in_progress" => ACCENT,
        _ => MUTED,
    };
    let x = b.x + 18.;
    let y = b.y + 15.;
    let right = b.right() - 18.;
    let w = right - x;
    badge(ui, r(x, y, 38., 38.), "play", tint);
    let mut edge = right;
    if let Some(next) = &v.next {
        let done = v.state == "completed";
        let btn = r(right - 134., y + 4., 134., 30.);
        ui.button(
            btn,
            if done {
                "新建下载请求"
            } else {
                "新建查询请求"
            },
            if done { "download" } else { "refresh" },
            true,
            open(next),
        );
        if ui.hover(btn) {
            ui.io.hint = "在新标签打开 GET 草稿，检查地址并补充授权后手动发送".into();
        }
        ui.tool(
            r(btn.x - 34., y + 4., 30., 30.),
            "link",
            A::Copy(next.clone()),
            "复制请求链接",
        );
        edge = btn.x - 40.;
    }
    let title = format!("视频任务   ·   {}", v.label());
    label(
        ui,
        r(x + 50., y, edge - x - 50., 21.),
        &title,
        15.,
        tint,
        true,
    );
    label(
        ui,
        r(x + 50., y + 21., edge - x - 50., 19.),
        &v.state,
        12.,
        MUTED,
        false,
    );
    let mut top = y + 50.;
    if let Some(progress) = v.progress {
        let track = r(x, top + 8., w - 53., 7.);
        ui.fill(track, LINE, 4.);
        if progress > 0 {
            let bar = ui.slide(
                "video-progress",
                r(track.x, track.y, track.w * progress as f32 / 100., track.h),
            );
            ui.fill(bar, tint, 4.);
        }
        ui.center(
            r(right - 45., top, 45., 22.),
            &format!("{progress}%"),
            13.5,
            tint,
            true,
        );
        top += 30.;
    }
    if !v.specs.is_empty() {
        label(ui, r(x, top, w, 24.), &v.specs, 13.5, INK, true);
        top += 28.;
    }
    if !v.error.is_empty() || !v.prompt.is_empty() {
        let (s, ink) = if !v.error.is_empty() {
            (&v.error, RED)
        } else {
            (&v.prompt, MUTED)
        };
        label(ui, r(x, top, w, 22.), s, 13., ink, false);
        top += 29.;
    }
    ui.line(x, top + 3., w);
    ui.text(r(x, top + 9., 56., 28.), "任务 ID", 12., MUTED, false);
    let id = r(x + 59., top + 9., w - 95., 28.);
    let value = folio_cpui::truncate_middle(&v.id, id.w, |s| ui.width(s, 12.));
    ui.text(id, &value, 12., INK, false);
    ui.tool(
        r(right - 28., top + 9., 28., 28.),
        "copy",
        A::Copy(v.id.clone()),
        "复制任务 ID",
    );
}

fn centered(ui: &mut Ui<'_, '_>, b: Rect, image: &str, title: &str, detail: &str, c: Color) {
    let x = b.x + b.w * 0.5;
    badge(ui, r(x - 20., b.y, 40., 40.), image, c);
    for (text, y, size, color, bold) in [
        (title, 46., 15., INK, true),
        (detail, 70., 12.5, MUTED, false),
    ] {
        let line = folio_cpui::truncate_end(text, b.w - 22., |s| ui.width(s, size));
        let row = r(b.x + 10., b.y + y, b.w - 20., 22.);
        ui.center(row, &line, size, color, bold);
        if line != text && ui.hover(row) {
            ui.io.hint = text.into();
        }
    }
}

fn movie(ui: &mut Ui<'_, '_>, b: Rect, size: usize) {
    let top = b.inset(0., (b.h - 141.) * 0.5);
    let title = format!("MP4   ·   {}", response::bytes(size));
    centered(
        ui,
        top,
        "play",
        &title,
        "保存到本地后，使用系统默认播放器打开",
        ACCENT,
    );
    let x = b.x + b.w * 0.5;
    let y = top.y + 106.;
    ui.button(
        r(x - 127., y, 110., 31.),
        "保存视频",
        "download",
        false,
        action(Action::Save),
    );
    ui.button(
        r(x - 7., y, 134., 31.),
        "保存并播放",
        "play",
        true,
        action(Action::Play),
    );
}

fn link(ui: &mut Ui<'_, '_>, b: Rect, url: &str, prompt: &str) {
    let top = b.inset(0., (b.h - 141.) * 0.5);
    centered(
        ui,
        top,
        "link",
        &origin(url),
        if prompt.is_empty() {
            "远程图片尚未加载，点击新建请求后手动发送"
        } else {
            prompt
        },
        BLUE,
    );
    let x = b.x + b.w * 0.5;
    let y = top.y + 106.;
    ui.button(
        r(x - 121., y, 110., 31.),
        "复制链接",
        "copy",
        false,
        A::Copy(url.into()),
    );
    let btn = r(x, y, 121., 31.);
    ui.button(btn, "新建请求", "plus", true, open(url));
    if ui.hover(btn) {
        ui.io.hint = "仅打开 GET 草稿，不会自动加载图片".into();
    }
}

impl Panel {
    pub(in crate::response) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        _res: &Response,
        media: &Media,
        offset: &mut f32,
    ) {
        if area.h < 1. || area.w < 120. || media.items.is_empty() {
            return;
        }
        let saved = ui.clip;
        ui.clip = ui.clip.intersect(area);
        if self.index >= media.items.len() {
            self.index = 0;
        }
        if std::mem::take(&mut self.reset) {
            *offset = 0.;
        }
        let item = &media.items[self.index];
        let full = area.inset(12., 6.);
        let bar = if matches!(item, Item::Image(_)) || media.items.len() > 1 {
            42.
        } else {
            0.
        };
        let stage = r(full.x, full.y + bar, full.w, (full.h - bar).max(0.));
        let mut height = stage.h;
        match item {
            Item::Video(v) => {
                height = 117.;
                if v.progress.is_some() {
                    height += 30.;
                }
                if !v.specs.is_empty() {
                    height += 28.;
                }
                if !v.error.is_empty() || !v.prompt.is_empty() {
                    height += 29.;
                }
            }
            Item::Image(pic) => {
                if self.expanded {
                    height = height.max(
                        ((stage.w - 16.) * pic.height as f32 / pic.width as f32 + 16.).min(8192.),
                    );
                } else {
                    height = height.max(127.);
                }
            }
            _ => height = height.max(172.),
        }
        if bar > 0. {
            let mut width = full.w;
            if matches!(item, Item::Image(_)) {
                let edge = full.right();
                let btn = r(edge - 106., full.y + 3., 106., 29.);
                ui.button(btn, "保存原图", "download", false, action(Action::Save));
                let zoom = r(btn.x - 37., btn.y, 30., 29.);
                ui.tool(
                    zoom,
                    if self.expanded { "minimize" } else { "expand" },
                    action(Action::Expand),
                    if self.expanded {
                        "适应窗口"
                    } else {
                        "放大至面板宽度"
                    },
                );
                width = zoom.x - full.x - 9.;
            }
            navigation(ui, r(full.x, full.y, width, 35.), media, self.index);
            if media.items.len() == 1
                && let Item::Image(img) = item
            {
                let caption = if img.partial {
                    "阶段预览"
                } else {
                    "图片预览"
                };
                label(
                    ui,
                    r(full.x + 3., full.y, width - 6., 35.),
                    &format!("{caption}     {}", img.specs()),
                    13.,
                    INK,
                    true,
                );
            }
        }
        *offset = offset.clamp(0., (height - stage.h).max(0.));
        let bounds = r(stage.x, stage.y - *offset, stage.w, height);
        ui.clip = ui.clip.intersect(stage);
        ui.gradient(
            bounds,
            13.,
            Color::hex(0xf3f6ff),
            Color::hex(0xf6f7fc),
            130.,
        );
        ui.border(bounds, LINE.alpha(0.65), 13.);
        match item {
            Item::Image(pic) => {
                let details = !self.expanded
                    && bounds.w >= 520.
                    && (!pic.prompt.is_empty() || media.items.len() > 1);
                let mut canvas = bounds.inset(8., 8.);
                if details {
                    let panel = (bounds.w * 0.32).clamp(222., 333.);
                    canvas.w -= panel;
                    let x = canvas.right() + 8.;
                    ui.fill(r(x, bounds.y + 12., 1., height - 24.), LINE, 0.);
                    let column =
                        |dy: f32| r(x + 19., bounds.y + height / 2. - 42. + dy, panel - 36., 22.);
                    let kind = if pic.partial {
                        "阶段预览"
                    } else if pic.encoded.is_some() {
                        "生成图片"
                    } else {
                        "图片预览"
                    };
                    ui.text(column(0.), kind, 15., INK, true);
                    label(ui, column(25.), &pic.specs(), 12.5, MUTED, false);
                    if !pic.prompt.is_empty() {
                        let caption = column(56.);
                        label(
                            ui,
                            r(caption.x, caption.y, caption.w - 33., 22.),
                            &pic.prompt,
                            12.5,
                            INK,
                            false,
                        );
                        ui.tool(
                            r(caption.right() - 29., caption.y - 3., 28., 28.),
                            "copy",
                            A::Copy(pic.prompt.clone()),
                            "复制返回的提示词",
                        );
                    }
                }
                draw_picture(ui, canvas, pic, true);
                ui.hit(canvas, action(Action::Expand));
                if ui.hover(canvas) {
                    ui.io.hint = if self.expanded {
                        "点击适应窗口".into()
                    } else {
                        format!("{}   ·   点击放大", pic.specs())
                    };
                }
            }
            Item::Link(url, prompt) => link(ui, bounds, url, prompt),
            Item::Movie(Ok(size)) => movie(ui, bounds, *size),
            Item::Video(task) => video(ui, bounds, task),
            Item::Movie(Err(reason)) | Item::Problem(reason) => centered(
                ui,
                bounds.inset(0., (height - 92.) * 0.5),
                "alert",
                "无法预览",
                reason,
                RED,
            ),
        }
        ui.clip = saved.intersect(area);
        ui.scrollbar(r(area.x, stage.y, area.w, stage.h), height, *offset);
        ui.clip = saved;
    }
}
