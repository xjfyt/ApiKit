//! ApiKit's 24-unit glyphs. Stroke and fill are separate so dots stay solid
//! and open contours keep round tips even at fractional display scales.

use folio_render::{Color, FillRule, Frame, LineCap, LineJoin, Path, Rect, StrokeStyle};
use std::cell::RefCell;
use std::f32::consts::TAU;

thread_local! {
    // Keep the small command buffers warm when scrolling long request lists.
    static PATHS: RefCell<(Path, Path)> = const { RefCell::new((Path::new(), Path::new())) };
}

/// Paint a glyph centered in a logical rectangle; non-square bounds letterbox it.
pub fn draw(f: &mut Frame<'_>, name: &str, rect: Rect, color: Color) {
    let side = rect.w.min(rect.h);
    if side <= 0.0 || color.a <= 0.0 || !f.intersects_damage(rect) {
        return;
    }
    PATHS.with_borrow_mut(|(stroke, fill)| {
        stroke.clear();
        fill.clear();
        let s = side / 24.0;
        let mut pen = Pen {
            x: rect.x + 0.5 * (rect.w - side),
            y: rect.y + 0.5 * (rect.h - side),
            s,
            stroke,
            fill,
        };
        pen.glyph(name);
        if !stroke.is_empty() {
            let width = (1.8 * s).max(1.0 / f.scale());
            let style = StrokeStyle::new(width)
                .cap(LineCap::Round)
                .join(LineJoin::Round);
            f.stroke_path(stroke, style, color, rect);
        }
        if !fill.is_empty() {
            f.fill_path(fill, FillRule::NonZero, color, rect);
        }
    });
}

struct Pen<'a> {
    x: f32,
    y: f32,
    s: f32,
    stroke: &'a mut Path,
    fill: &'a mut Path,
}

impl Pen<'_> {
    fn m(&mut self, x: i32, y: i32) {
        self.stroke
            .move_to(self.x + x as f32 * self.s, self.y + y as f32 * self.s);
    }
    fn l(&mut self, x: i32, y: i32) {
        self.stroke
            .line_to(self.x + x as f32 * self.s, self.y + y as f32 * self.s);
    }
    fn line(&mut self, points: &[(i32, i32)]) {
        if let Some((&(x, y), rest)) = points.split_first() {
            self.m(x, y);
            for &(x, y) in rest {
                self.l(x, y);
            }
        }
    }
    fn q(&mut self, a: i32, b: i32, x: i32, y: i32) {
        self.stroke.quad_to(
            self.x + a as f32 * self.s,
            self.y + b as f32 * self.s,
            self.x + x as f32 * self.s,
            self.y + y as f32 * self.s,
        );
    }
    fn c(&mut self, a: i32, b: i32, u: i32, v: i32, x: i32, y: i32) {
        self.stroke.cubic_to(
            self.x + a as f32 * self.s,
            self.y + b as f32 * self.s,
            self.x + u as f32 * self.s,
            self.y + v as f32 * self.s,
            self.x + x as f32 * self.s,
            self.y + y as f32 * self.s,
        );
    }
    fn close(&mut self) {
        self.stroke.close();
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32) {
        self.stroke.rounded_rect(
            Rect::new(
                self.x + x as f32 * self.s,
                self.y + y as f32 * self.s,
                w as f32 * self.s,
                h as f32 * self.s,
            ),
            radius * self.s,
        );
    }
    fn ring(&mut self, x: i32, y: i32, r: f32) {
        let center = (self.x + x as f32 * self.s, self.y + y as f32 * self.s);
        self.stroke
            .move_to(center.0 + r * self.s, center.1)
            .arc(center, r * self.s, 0., TAU)
            .close();
    }
    fn dot(&mut self, x: i32, y: i32, r: f32) {
        let center = (self.x + x as f32 * self.s, self.y + y as f32 * self.s);
        self.fill
            .move_to(center.0 + r * self.s, center.1)
            .arc(center, r * self.s, 0., TAU)
            .close();
    }
    fn glyph(&mut self, name: &str) {
        match name {
            "home" => {
                self.line(&[
                    (3, 10),
                    (12, 3),
                    (21, 10),
                    (21, 21),
                    (15, 21),
                    (15, 14),
                    (9, 14),
                    (9, 21),
                    (3, 21),
                    (3, 10),
                ]);
            }
            "book" => {
                self.line(&[
                    (12, 6),
                    (9, 4),
                    (3, 4),
                    (3, 18),
                    (9, 18),
                    (12, 20),
                    (15, 18),
                    (21, 18),
                    (21, 4),
                    (15, 4),
                    (12, 6),
                    (12, 20),
                ]);
                self.line(&[(6, 9), (9, 10)]);
                self.line(&[(15, 10), (18, 9)]);
            }
            "api" => {
                self.line(&[(3, 7), (21, 7), (16, 2)]);
                self.line(&[(21, 17), (3, 17), (8, 22)]);
            }
            "websocket" => {
                // Two cable ends with a small break between the pins and socket.
                self.line(&[(2, 2), (5, 5)]);
                self.line(&[(7, 13), (4, 10)]);
                self.q(2, 8, 4, 6);
                self.l(6, 4);
                self.q(8, 2, 10, 4);
                self.l(13, 7);
                self.close();
                self.line(&[(9, 11), (11, 13)]);
                self.line(&[(11, 9), (13, 11)]);
                self.line(&[(11, 17), (14, 20)]);
                self.q(16, 22, 18, 20);
                self.l(20, 18);
                self.q(22, 16, 20, 14);
                self.l(17, 11);
                self.close();
                self.line(&[(19, 19), (22, 22)]);
            }
            "socketio" => {
                self.ring(12, 12, 9.8);
                // A solid flash keeps its two sharp tips at toolbar sizes.
                self.fill
                    .move_to(self.x + 16.5 * self.s, self.y + 6. * self.s);
                for (x, y) in [(13.7, 13.), (7.5, 18.), (10.3, 11.)] {
                    self.fill.line_to(self.x + x * self.s, self.y + y * self.s);
                }
                self.fill.close();
            }
            "graphql" => {
                let nodes = [(12, 3), (20, 7), (20, 17), (12, 21), (4, 17), (4, 7)];
                self.line(&nodes);
                self.close();
                self.line(&[nodes[0], nodes[2], nodes[4]]);
                self.close();
                for (x, y) in nodes {
                    self.dot(x, y, 2.);
                }
            }
            "mcp" => {
                self.line(&[(3, 11), (10, 4)]);
                self.c(14, 0, 19, 5, 15, 9);
                self.l(9, 15);
                self.line(&[(6, 13), (12, 7)]);
                self.c(16, 3, 22, 9, 18, 13);
                self.l(12, 19);
                self.q(11, 20, 12, 21);
                self.l(13, 22);
            }
            "automation" => {
                self.line(&[(8, 2), (16, 2)]);
                self.line(&[(9, 2), (9, 9), (3, 18)]);
                self.q(1, 22, 6, 22);
                self.l(18, 22);
                self.q(23, 22, 21, 18);
                self.line(&[(21, 18), (15, 9), (15, 2)]);
                self.m(6, 14);
                self.c(10, 10, 14, 16, 18, 14);
                self.dot(10, 18, 1.15);
            }
            "history" => {
                self.m(3, 10);
                self.c(4, 5, 9, 2, 14, 3);
                self.c(19, 4, 22, 9, 21, 14);
                self.c(20, 19, 15, 22, 10, 21);
                self.q(6, 20, 4, 17);
                self.line(&[(3, 4), (3, 10), (9, 10)]);
                self.line(&[(12, 7), (12, 12), (15, 14)]);
            }
            "settings" => {
                // Eight rounded teeth with a narrow root at each notch.
                for i in 0..8 {
                    let point = |r: f32, offset: f32| {
                        let a = (i as f32 + offset) * TAU / 8.;
                        (
                            self.x + (12. + a.cos() * r) * self.s,
                            self.y + (12. + a.sin() * r) * self.s,
                        )
                    };
                    let (x, y) = point(8., -0.38);
                    if i == 0 {
                        self.stroke.move_to(x, y);
                    } else {
                        self.stroke.line_to(x, y);
                    }
                    for (r, off) in [(10., -0.22), (10., 0.22), (8., 0.38)] {
                        let (x, y) = point(r, off);
                        self.stroke.line_to(x, y);
                    }
                }
                self.close();
                self.ring(12, 12, 3.2);
            }
            "folder" | "open_folder" => {
                self.m(2, 18);
                self.l(2, 6);
                self.q(2, 4, 4, 4);
                self.l(9, 4);
                self.l(12, 7);
                self.l(19, 7);
                self.q(21, 7, 21, 9);
                if name == "folder" {
                    self.l(21, 18);
                    self.q(21, 20, 19, 20);
                } else {
                    self.m(2, 18);
                    self.l(5, 12);
                    self.q(5, 11, 7, 11);
                    self.l(21, 11);
                    self.q(23, 11, 22, 13);
                    self.l(20, 19);
                    self.q(20, 20, 18, 20);
                }
                self.l(4, 20);
                self.q(2, 20, 2, 18);
            }
            "search" => {
                self.ring(10, 10, 7.2);
                self.line(&[(15, 15), (21, 21)]);
            }
            "down" => self.line(&[(6, 9), (12, 15), (18, 9)]),
            "right" => self.line(&[(9, 6), (15, 12), (9, 18)]),
            "left" => self.line(&[(15, 6), (9, 12), (15, 18)]),
            "up" => self.line(&[(6, 15), (12, 9), (18, 15)]),
            "plus" => {
                self.line(&[(4, 12), (20, 12)]);
                self.line(&[(12, 4), (12, 20)]);
            }
            "minus" => self.line(&[(4, 12), (20, 12)]),
            "close" => {
                self.line(&[(6, 6), (18, 18)]);
                self.line(&[(6, 18), (18, 6)]);
            }
            "more" => {
                for x in [5, 12, 19] {
                    self.dot(x, 12, 1.65);
                }
            }
            "check" => self.line(&[(4, 12), (10, 18), (20, 6)]),
            "trash" => {
                self.line(&[(3, 6), (21, 6)]);
                self.line(&[(9, 6), (9, 3), (15, 3), (15, 6)]);
                self.line(&[(5, 6), (6, 19)]);
                self.q(6, 21, 8, 21);
                self.l(16, 21);
                self.q(18, 21, 18, 19);
                self.l(19, 6);
                for x in [10, 14] {
                    self.line(&[(x, 10), (x, 17)]);
                }
            }
            "link" => {
                self.m(8, 11);
                self.l(5, 14);
                self.c(0, 19, 6, 25, 11, 20);
                self.l(14, 17);
                self.m(16, 13);
                self.l(19, 10);
                self.c(24, 5, 18, -1, 13, 4);
                self.l(10, 7);
                self.line(&[(8, 16), (16, 8)]);
            }
            "code" => {
                self.line(&[(7, 6), (2, 12), (7, 18)]);
                self.line(&[(17, 6), (22, 12), (17, 18)]);
                self.line(&[(14, 3), (10, 21)]);
            }
            "play" => {
                self.m(6, 5);
                self.q(6, 2, 9, 4);
                self.l(20, 11);
                self.q(22, 12, 20, 13);
                self.l(9, 20);
                self.q(6, 22, 6, 19);
                self.close();
            }
            "send" => {
                self.line(&[(2, 10), (22, 2), (14, 22), (10, 14)]);
                self.close();
                self.line(&[(10, 14), (22, 2)]);
            }
            "stop" => self.rect(5, 5, 14, 14, 2.8),
            "copy" => {
                self.rect(8, 8, 13, 13, 2.8);
                self.m(4, 16);
                self.q(2, 16, 2, 13);
                self.l(2, 5);
                self.q(2, 2, 5, 2);
                self.l(13, 2);
                self.q(16, 2, 16, 4);
            }
            "download" | "upload" => {
                self.line(&[(12, 3), (12, 15)]);
                if name == "download" {
                    self.line(&[(7, 10), (12, 15), (17, 10)]);
                } else {
                    self.line(&[(7, 8), (12, 3), (17, 8)]);
                }
                self.m(3, 15);
                self.l(3, 18);
                self.q(3, 21, 6, 21);
                self.l(18, 21);
                self.q(21, 21, 21, 18);
                self.l(21, 15);
            }
            "filter" => {
                self.line(&[
                    (3, 4),
                    (21, 4),
                    (21, 6),
                    (14, 13),
                    (14, 19),
                    (10, 21),
                    (10, 13),
                    (3, 6),
                ]);
                self.close();
            }
            "globe" => {
                self.ring(12, 12, 9.6);
                self.line(&[(3, 12), (21, 12)]);
                self.m(12, 2);
                self.c(6, 7, 6, 17, 12, 22);
                self.c(18, 17, 18, 7, 12, 2);
            }
            "sliders" => {
                for (x, y) in [(8, 5), (16, 12), (10, 19)] {
                    self.ring(x, y, 2.25);
                    self.line(&[(3, y), (x - 2, y)]);
                    self.line(&[(x + 2, y), (21, y)]);
                }
            }
            "terminal" => {
                self.rect(2, 4, 20, 16, 3.);
                self.line(&[(6, 9), (9, 12), (6, 15)]);
                self.line(&[(12, 15), (17, 15)]);
            }
            "save" => {
                self.m(3, 5);
                self.q(3, 3, 5, 3);
                self.l(16, 3);
                self.l(21, 8);
                self.l(21, 19);
                self.q(21, 21, 19, 21);
                self.l(5, 21);
                self.q(3, 21, 3, 19);
                self.close();
                self.line(&[(7, 3), (7, 9), (15, 9), (15, 3)]);
                self.line(&[(7, 21), (7, 14), (17, 14), (17, 21)]);
            }
            "bolt" => {
                self.line(&[(14, 2), (4, 14), (11, 14), (10, 22), (20, 10), (13, 10)]);
                self.close();
            }
            "layers" => {
                self.line(&[(2, 7), (12, 2), (22, 7), (12, 12)]);
                self.close();
                for y in [12, 17] {
                    self.line(&[(2, y), (12, y + 5), (22, y)]);
                }
            }
            "box" => {
                self.line(&[(3, 7), (12, 2), (21, 7), (21, 17), (12, 22), (3, 17)]);
                self.close();
                self.line(&[(3, 7), (12, 12), (21, 7)]);
                self.line(&[(12, 12), (12, 22)]);
            }
            "file" => {
                self.m(5, 4);
                self.q(5, 2, 7, 2);
                self.l(14, 2);
                self.l(20, 8);
                self.l(20, 20);
                self.q(20, 22, 18, 22);
                self.l(7, 22);
                self.q(5, 22, 5, 20);
                self.close();
                self.line(&[(14, 2), (14, 8), (20, 8)]);
                self.line(&[(9, 12), (16, 12)]);
                self.line(&[(9, 16), (14, 16)]);
            }
            "eye" => {
                self.m(2, 12);
                self.c(7, 3, 17, 3, 22, 12);
                self.c(17, 21, 7, 21, 2, 12);
                self.close();
                self.ring(12, 12, 3.);
            }
            "eye_off" => {
                self.line(&[(3, 3), (21, 21)]);
                self.m(7, 7);
                self.q(4, 8, 2, 12);
                self.q(8, 22, 17, 17);
                self.m(11, 5);
                self.q(18, 5, 22, 12);
                self.q(21, 14, 20, 15);
                self.m(9, 10);
                self.q(8, 16, 14, 15);
            }
            "braces" => {
                for sign in [-1, 1] {
                    self.m(12 + sign * 3, 3);
                    self.q(12 + sign * 6, 3, 12 + sign * 6, 6);
                    self.l(12 + sign * 6, 9);
                    self.q(12 + sign * 6, 12, 12 + sign * 9, 12);
                    self.q(12 + sign * 6, 12, 12 + sign * 6, 15);
                    self.l(12 + sign * 6, 18);
                    self.q(12 + sign * 6, 21, 12 + sign * 3, 21);
                }
            }
            "edit" => {
                self.m(3, 21);
                self.l(4, 15);
                self.l(16, 3);
                self.q(17, 2, 18, 3);
                self.l(21, 6);
                self.q(22, 7, 21, 8);
                self.l(9, 20);
                self.close();
                self.line(&[(13, 6), (18, 11)]);
            }
            "panel" => {
                self.rect(2, 4, 20, 16, 3.);
                self.line(&[(9, 4), (9, 20)]);
            }
            "clock" => {
                self.ring(12, 12, 9.5);
                self.line(&[(12, 6), (12, 12), (16, 15)]);
            }
            "info" => {
                self.ring(12, 12, 9.5);
                self.dot(12, 8, 1.15);
                self.line(&[(12, 12), (12, 17)]);
            }
            "refresh" => {
                self.m(3, 10);
                self.c(5, 1, 17, 0, 21, 9);
                self.line(&[(21, 3), (21, 9), (15, 9)]);
                self.m(21, 14);
                self.c(19, 23, 7, 24, 3, 15);
                self.line(&[(3, 21), (3, 15), (9, 15)]);
            }
            "pin" => {
                self.line(&[
                    (14, 2),
                    (22, 10),
                    (19, 10),
                    (14, 15),
                    (14, 19),
                    (5, 10),
                    (9, 10),
                    (14, 5),
                ]);
                self.close();
                self.line(&[(9, 15), (3, 21)]);
            }
            "cookie" => {
                self.m(13, 2);
                self.c(6, 1, 1, 7, 2, 14);
                self.c(4, 25, 21, 24, 22, 12);
                self.q(16, 12, 17, 7);
                self.q(12, 7, 13, 2);
                self.close();
                for (x, y) in [(8, 9), (13, 13), (8, 16)] {
                    self.dot(x, y, 1.25);
                }
            }
            "lock" => {
                self.rect(4, 10, 16, 12, 3.);
                self.m(7, 10);
                self.l(7, 7);
                self.c(7, 0, 17, 0, 17, 7);
                self.l(17, 10);
                self.line(&[(12, 15), (12, 17)]);
            }
            "maximize" => self.rect(4, 4, 16, 16, 1.5),
            "minimize" => {
                self.line(&[(3, 10), (10, 10), (10, 3)]);
                self.line(&[(10, 10), (3, 3)]);
                self.line(&[(21, 14), (14, 14), (14, 21)]);
                self.line(&[(14, 14), (21, 21)]);
            }
            "expand" => {
                self.line(&[(14, 3), (21, 3), (21, 10)]);
                self.line(&[(21, 3), (14, 10)]);
                self.line(&[(10, 21), (3, 21), (3, 14)]);
                self.line(&[(3, 21), (10, 14)]);
            }
            "list" => {
                for y in [5, 12, 19] {
                    self.dot(4, y, 1.25);
                    self.line(&[(9, y), (21, y)]);
                }
            }
            "check_circle" => {
                self.ring(12, 12, 9.6);
                self.line(&[(8, 12), (11, 15), (16, 9)]);
            }
            "alert" => {
                self.m(10, 4);
                self.q(12, 1, 14, 4);
                self.l(22, 18);
                self.q(23, 21, 20, 21);
                self.l(4, 21);
                self.q(1, 21, 2, 18);
                self.close();
                self.line(&[(12, 9), (12, 13)]);
                self.dot(12, 17, 1.05);
            }
            "server" => {
                for y in [3, 13] {
                    self.rect(3, y, 18, 8, 2.);
                    self.dot(7, y + 4, 1.);
                    self.line(&[(14, y + 4), (17, y + 4)]);
                }
            }
            "database" => {
                self.m(4, 6);
                self.c(4, 1, 20, 1, 20, 6);
                self.c(20, 11, 4, 11, 4, 6);
                self.l(4, 18);
                self.c(4, 23, 20, 23, 20, 18);
                self.l(20, 6);
                self.m(4, 12);
                self.c(4, 17, 20, 17, 20, 12);
            }
            "drag" => {
                for x in [9, 15] {
                    for y in [5, 12, 19] {
                        self.dot(x, y, 1.45);
                    }
                }
            }
            "sun" => {
                self.ring(12, 12, 5.);
                for i in 0..8 {
                    let angle = i as f32 * TAU / 8.;
                    let dx = self.s * angle.cos();
                    let dy = self.s * angle.sin();
                    let x = self.x + 12. * self.s;
                    let y = self.y + 12. * self.s;
                    self.stroke
                        .move_to(x + 8. * dx, y + 8. * dy)
                        .line_to(x + 10.5 * dx, y + 10.5 * dy);
                }
            }
            "droplet" => {
                self.m(12, 2);
                self.c(10, 6, 4, 10, 4, 14);
                self.c(4, 24, 20, 24, 20, 14);
                self.c(20, 10, 14, 6, 12, 2);
                self.close();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_render::Renderer;

    #[test]
    fn toolbar_and_rail_glyphs_fit_their_cells() {
        let names = [
            "api",
            "websocket",
            "socketio",
            "graphql",
            "mcp",
            "automation",
            "history",
            "settings",
            "folder",
            "open_folder",
            "search",
            "down",
            "right",
            "left",
            "up",
            "plus",
            "close",
            "more",
            "check",
            "trash",
            "link",
            "code",
            "play",
            "send",
            "stop",
            "copy",
            "download",
            "upload",
            "filter",
            "globe",
            "sliders",
            "terminal",
            "save",
            "bolt",
            "layers",
            "box",
            "file",
            "eye",
            "eye_off",
            "braces",
            "edit",
            "panel",
            "clock",
            "info",
            "refresh",
            "pin",
            "cookie",
            "lock",
            "maximize",
            "minimize",
            "minus",
            "expand",
            "list",
            "check_circle",
            "alert",
            "server",
            "database",
            "drag",
            "sun",
            "droplet",
        ];
        for (scale, size) in [(1., 16.), (1.25, 16.), (2., 24.)] {
            const CELL: usize = 32;
            const COLS: usize = 8;
            let mut renderer = Renderer::offscreen(
                (CELL * COLS) as f32,
                (CELL * names.len().div_ceil(COLS)) as f32,
                scale,
                Color::hex(0xffffff),
                None,
                None,
            )
            .unwrap();
            renderer.draw(|f| {
                for (i, &name) in names.iter().enumerate() {
                    let x = (i % COLS * CELL) as f32;
                    let y = (i / COLS * CELL) as f32;
                    let cell = Rect::new(x, y, CELL as f32, CELL as f32);
                    draw(
                        f,
                        name,
                        cell.inset(1., (CELL as f32 - size) / 2.),
                        Color::hex(0x6944da),
                    );
                }
            });
            let image = renderer.image().unwrap();
            let cell = (CELL as f32 * scale) as usize;
            let padding = (cell - (size * scale) as usize) / 2;
            for (i, &name) in names.iter().enumerate() {
                let mut visible = 0;
                for v in 0..cell {
                    let start = (i / COLS * cell + v) * image.width as usize + i % COLS * cell;
                    for (u, pixel) in image.pixels[start..start + cell].iter().enumerate() {
                        if *pixel & 0xffffff == 0xffffff {
                            continue;
                        }
                        let inside = padding..cell - padding;
                        assert!(
                            inside.contains(&u) && inside.contains(&v),
                            "{name} overflow, scale={scale}"
                        );
                        visible += 1;
                    }
                }
                assert!(visible >= 8, "{name} missing, scale={scale}");
            }
        }
    }
}
