//! Native, read-only Markdown. Paint only visible blocks and lines. Reparse
//! on edits so an incoming closing fence or reference can change earlier spans,
//! but keep shaped layouts for every unchanged prefix block.
mod layout;
mod parse;

use self::{
    layout::{CHIP_PAD, CODE_BAR, Cell, Line, Tile},
    parse::{Kind, MAX_BYTES, Rich, blocks},
};
use crate::{theme, ui::*};
use folio_render::{FontKind, Frame};
use pulldown_cmark::Alignment;

#[derive(Default)]
pub(crate) struct Markdown {
    source: String,
    clipped: bool,
    viewport: (f32, f32),
    tiles: Vec<Tile>,
}

impl Markdown {
    fn update(&mut self, f: &mut Frame<'_>, width: f32, text: &str) {
        let viewport = (width, f.scale());
        let clipped = text.len() > MAX_BYTES;
        let prefix = &text[..text.floor_char_boundary(text.len().min(MAX_BYTES))];
        if self.viewport != viewport {
            self.tiles.clear();
            self.viewport = viewport;
        } else if self.source == prefix && clipped == self.clipped {
            return;
        }
        prefix.clone_into(&mut self.source);
        self.clipped = clipped;
        let content = blocks(text);
        let keep = self
            .tiles
            .iter()
            .zip(&content)
            .take_while(|(tile, block)| tile.block == **block)
            .count();
        self.tiles.truncate(keep);
        for block in content.into_iter().skip(keep) {
            let mut y = self.tiles.last().map_or(6., Tile::next_y);
            if let Some(prev) = self.tiles.last()
                && ((matches!(prev.block.kind, Kind::Row { .. })
                    && !matches!(block.kind, Kind::Row { .. }))
                    || matches!(block.kind, Kind::Title(_)))
            {
                y += 7.;
            }
            self.tiles.push(Tile::new(f, block, y, width));
        }
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        text: &str,
        offset: &mut f32,
        follow: bool,
    ) {
        if area.w <= 0. || area.h <= 0. {
            return;
        }
        self.update(ui.f, area.w, text);
        let height = self.tiles.last().map_or(0., |t| t.next_y() + 6.);
        let limit = (height - area.h).max(0.);
        *offset = if follow {
            limit
        } else {
            offset.clamp(0., limit)
        };
        let old = ui.clip;
        ui.clip = old.intersect(area);
        let start = self.tiles.partition_point(|t| t.y + t.height < *offset);
        for tile in &self.tiles[start..] {
            let y = area.y + tile.y - *offset;
            if y >= area.bottom() {
                break;
            }
            let b = r(area.x + tile.x, y, tile.width, tile.height);
            paint_tile(ui, b, tile);
        }
        ui.scrollbar(area, height, *offset);
        ui.clip = old;
    }
}

fn paint_tile(ui: &mut Ui<'_, '_>, b: Rect, tile: &Tile) {
    let block = &tile.block;
    if block.quote {
        ui.fill(r(b.x - 13., b.y, 3., b.h), ACCENT.alpha(0.60), 1.5);
    }
    if !block.marker.is_empty() {
        let x = b.x - if block.quote { 15. } else { 0. };
        let size = if block.marker == "•" { 18. } else { 13. };
        ui.center(
            r(x - 23., b.y, 21., block.kind.line_height()),
            &block.marker,
            size,
            ACCENT,
            true,
        );
    }
    match &block.kind {
        Kind::Rule => ui.line(b.x, b.y + 4., b.w),
        Kind::Code { language, source } => {
            ui.fill(b, Color::hex(0xf6f7fb), 9.);
            ui.border(b, LINE.alpha(0.88), 9.);
            if b.y + CODE_BAR > ui.clip.y {
                let label = if language.is_empty() {
                    "代码"
                } else {
                    language
                };
                ui.icon(r(b.x + 11., b.y + 8., 14., 14.), "code", ACCENT);
                ui.text(
                    r(b.x + 31., b.y, (b.w - 68.).max(0.), CODE_BAR),
                    label,
                    12.,
                    MUTED,
                    true,
                );
                ui.line(b.x + 1., b.y + CODE_BAR, b.w - 2.);
                if !source.is_empty() && b.w > 56. {
                    ui.tool(
                        r(b.right() - 32., b.y + 2., 26., 26.),
                        "copy",
                        A::Copy(source.clone()),
                        "复制代码块",
                    );
                }
            }
        }
        Kind::Row { header, .. } => {
            if *header {
                ui.fill(b, Color::hex(0xf5f6fb), 0.);
                ui.line(b.x, b.y, b.w);
            }
            ui.line(b.x, b.bottom() - 1., b.w);
            for cell in &tile.cells {
                if cell.x > 9. && cell.y == 5. {
                    ui.fill(
                        r(b.x + cell.x - 9., b.y + 4., 1., b.h - 8.),
                        LINE.alpha(0.70),
                        0.,
                    );
                }
            }
        }
        _ => {}
    }
    for (cell, flow) in tile.cells.iter().zip(&block.cells) {
        paint_cell(ui, b, tile, cell, flow);
    }
}

fn paint_cell(ui: &mut Ui<'_, '_>, b: Rect, tile: &Tile, cell: &Cell, flow: &Rich) {
    let kind = &tile.block.kind;
    let h = kind.line_height();
    let top = b.y + cell.y;
    let start = ((ui.clip.y - top) / h).floor().max(0.) as usize;
    let stop = ((ui.clip.bottom() - top) / h).ceil().max(0.) as usize;
    for i in start..stop.min(cell.lines.len()) {
        let line = &cell.lines[i];
        let slack = (cell.width - line.width).max(0.);
        let align = match cell.align {
            Alignment::Center => slack * 0.5,
            Alignment::Right => slack,
            _ => 0.,
        };
        let row = r(
            b.x + cell.x + align,
            top + h * i as f32,
            cell.width - align,
            h,
        );
        let old = ui.clip;
        ui.clip = old.intersect(row);
        if matches!(kind, Kind::Code { .. }) {
            paint_code(ui, row, &flow.text[line.span.clone()]);
        } else {
            paint_line(ui, row, tile, flow, line);
        }
        ui.clip = old;
    }
}

fn paint_code(ui: &mut Ui<'_, '_>, row: Rect, text: &str) {
    let mut x = row.x;
    let baseline = row.y + row.h * 0.5 + 13. * 0.348;
    crate::snippets::colors(text, |span, color| {
        x = ui.f.text_in(
            FontKind::Mono,
            Default::default(),
            13.,
            (x, baseline),
            text,
            span,
            theme::paint(color),
            ui.clip,
        );
    });
}

fn paint_line(ui: &mut Ui<'_, '_>, row: Rect, tile: &Tile, flow: &Rich, line: &Line) {
    let first = flow
        .spans
        .partition_point(|(s, _)| s.end <= line.span.start);
    let mut x = row.x;
    for (span, style) in &flow.spans[first..] {
        if span.start >= line.span.end {
            break;
        }
        let part = span.start.max(line.span.start)..span.end.min(line.span.end);
        let (font, fx, size) = tile.block.kind.font(*style);
        let baseline = row.y + row.h * 0.5 + size * 0.348;
        let color = if style.code {
            ACCENT
        } else if style.link {
            BLUE
        } else if tile.block.quote || style.strike {
            MUTED
        } else {
            INK
        };
        let mut after = 0.;
        if style.code {
            let before = if part.start == span.start {
                CHIP_PAD
            } else {
                0.
            };
            after = if part.end == span.end { CHIP_PAD } else { 0. };
            let w = ui.f.measure_in(font, fx, size, &flow.text, part.clone()) + before + after;
            ui.fill(r(x, row.y + 2., w, row.h - 4.), PALE, 4.);
            x += before;
        }
        let end = ui.f.text_in(
            font,
            fx,
            size,
            (x, baseline),
            &flow.text,
            part,
            theme::paint(color),
            ui.clip,
        );
        if style.strike {
            ui.fill(r(x, row.y + row.h * 0.50, end - x, 1.), MUTED, 0.);
        }
        x = end + after;
    }
}

#[cfg(test)]
mod tests;
