use super::parse::{Block, Kind, Rich, Style};
use folio_render::{Faux, FontKind, Frame, line_breaks};
use pulldown_cmark::Alignment;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) const CODE_BAR: f32 = 30.;
pub(super) const CHIP_PAD: f32 = 4.;

pub(super) struct Line {
    pub span: Range<usize>,
    pub width: f32,
}

pub(super) struct Cell {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub lines: Vec<Line>,
    pub align: Alignment,
}

pub(super) struct Tile {
    pub block: Block,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub cells: Vec<Cell>,
}
impl Kind {
    pub fn size(&self) -> f32 {
        match self {
            Self::Title(1) => 21.,
            Self::Title(2) => 18.,
            Self::Title(3) => 16.,
            Self::Title(_) => 14.8,
            Self::Code { .. } => 13.,
            Self::Row { .. } => 13.2,
            _ => 14.,
        }
    }

    pub fn line_height(&self) -> f32 {
        self.size()
            + if matches!(self, Self::Code { .. }) {
                7.
            } else {
                9.
            }
    }

    pub fn font(&self, style: Style) -> (FontKind, Faux, f32) {
        let bold = style.bold || matches!(self, Self::Title(_) | Self::Row { header: true, .. });
        let mono = style.code || matches!(self, Self::Code { .. });
        let size = self.size() - if style.code { 0.7 } else { 0. };
        (
            if mono { FontKind::Mono } else { FontKind::Ui },
            Faux {
                weight: bold.then_some(600),
                italic: style.italic,
                ..Default::default()
            },
            size,
        )
    }
}

// Measure once per styled span, then wrap along Unicode break opportunities.
// A long identifier or URL falls back to whole grapheme clusters only.
fn wrap(f: &mut Frame<'_>, flow: &Rich, kind: &Kind, width: f32) -> Vec<Line> {
    let text = &flow.text;
    let mut widths = flow.spans.iter().flat_map(|(span, style)| {
        let (font, fx, size) = kind.font(*style);
        let mut advances = f.advances_in(font, fx, size, text, span.clone());
        if style.code && !advances.is_empty() {
            advances[0] += CHIP_PAD;
            let last = advances.len() - 1;
            advances[last] += CHIP_PAD;
        }
        advances
    });
    let mut breaks = line_breaks(text);
    let mut lines = vec![];
    let mut start = 0;
    let mut used = 0.;
    let mut legal = None;
    for (at, unit) in text.grapheme_indices(true) {
        let mut w = 0.;
        for (i, _) in unit.chars().enumerate() {
            if breaks.next() == Some(true) && i == 0 && at != start {
                legal = Some((at, used));
            }
            w += widths.next().unwrap_or_default();
        }
        if matches!(unit, "\n" | "\r" | "\r\n") {
            lines.push(Line {
                span: start..at,
                width: used,
            });
            start = at + unit.len();
            used = 0.;
            legal = None;
            continue;
        }
        if used + w > width && at != start {
            if let Some((end, first)) = legal.take() {
                lines.push(Line {
                    span: start..end,
                    width: first,
                });
                start = end;
                used = (used - first).max(0.);
            }
            if used + w > width && start != at {
                lines.push(Line {
                    span: start..at,
                    width: used,
                });
                start = at;
                used = 0.;
            }
        }
        used += w;
    }
    lines.push(Line {
        span: start..text.len(),
        width: used,
    });
    lines
}

impl Tile {
    pub fn new(f: &mut Frame<'_>, block: Block, y: f32, width: f32) -> Self {
        let kind = &block.kind;
        let indent =
            (block.indent as f32 * 23. + if block.quote { 14. } else { 0. }).min(width * 0.4);
        let x = 12. + indent;
        let width = (width - indent - 26.).max(1.);
        let mut cells = Vec::with_capacity(block.cells.len());
        let height = if matches!(kind, Kind::Rule) {
            9.
        } else {
            let (left, top, bottom, columns) = match kind {
                Kind::Code { .. } => (12., CODE_BAR + 7., 8., 1),
                Kind::Row { .. } => (9., 5., 5., (width / 72.).max(1.) as usize),
                _ => (0., 0., 0., 1),
            };
            let n = columns.min(block.cells.len()).max(1);
            let cell_w = width / n as f32;
            let mut row_y = top;
            let mut bottom_y = row_y;
            for (i, flow) in block.cells.iter().enumerate() {
                if i != 0 && i % n == 0 {
                    row_y = bottom_y + 5.;
                }
                let align = match kind {
                    Kind::Row { align, .. } => align.get(i).copied().unwrap_or(Alignment::None),
                    _ => Alignment::None,
                };
                let available = (cell_w - 2. * left).max(1.);
                let lines = wrap(f, flow, kind, available);
                bottom_y = bottom_y.max(row_y + lines.len() as f32 * kind.line_height());
                cells.push(Cell {
                    x: left + (i % n) as f32 * cell_w,
                    y: row_y,
                    width: available,
                    lines,
                    align,
                });
            }
            bottom_y + bottom
        };
        Self {
            block,
            x,
            y,
            width,
            height,
            cells,
        }
    }

    pub fn next_y(&self) -> f32 {
        let gap = match self.block.kind {
            Kind::Row { .. } => 0.,
            _ if self.block.indent > 0 => 3.,
            _ => 7.,
        };
        self.y + self.height + gap
    }
}
