//! A bounded display index. Source offsets are byte offsets in the generated
//! string; soft wrapping never inserts a newline into the clipboard payload.
use crate::ui::*;
use folio_render::{Faux, FontKind};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const SIZE: f32 = 13.;
const HEIGHT: f32 = 21.;
const GUTTER: f32 = 48.;
const MAX_PREVIEW: usize = 128 * 1024;
const MAX_LINE: usize = 8192;
const MAX_LINES: usize = 3000;

struct Line {
    number: Option<usize>,
    span: Range<usize>,
    tokens: Range<usize>,
}

#[derive(Default)]
pub(super) struct Preview {
    pub clipped: bool,
    lines: Vec<Line>,
    tokens: Vec<(Range<usize>, Color)>,
    max_width: f32,
    layout: Option<(f32, f32)>,
}

impl Preview {
    fn index(&mut self, ui: &mut Ui<'_, '_>, code: &str, width: f32) {
        let key = Some((width, ui.f.scale()));
        if self.layout == key {
            return;
        }
        self.layout = key;
        self.lines.clear();
        self.tokens.clear();
        self.max_width = 0.;
        self.clipped = code.len() > MAX_PREVIEW;
        let prefix = &code[..code.floor_char_boundary(code.len().min(MAX_PREVIEW))];
        let mut start = 0;
        for (i, raw) in prefix.split_inclusive('\n').enumerate() {
            if i >= MAX_LINES {
                self.clipped = true;
                break;
            }
            let line = raw.trim_end_matches(['\r', '\n']);
            self.clipped |= line.len() > MAX_LINE;
            let text = &line[..line.floor_char_boundary(line.len().min(MAX_LINE))];
            let from = self.tokens.len();
            colors(text, |span, color| {
                self.tokens
                    .push((start + span.start..start + span.end, color))
            });
            let full = ui.f.measure(FontKind::Mono, SIZE, text);
            self.max_width = self.max_width.max(full);
            let mut left = 0;
            let mut first = from;
            let mut number = Some(i + 1);
            if width > 0. && full > width {
                let advance =
                    ui.f.advances_in(FontKind::Mono, Faux::default(), SIZE, text, 0..text.len());
                let (mut pos, mut used) = (0, 0.);
                for (at, cluster) in text.grapheme_indices(true) {
                    let end = pos + cluster.chars().count();
                    let w = advance[pos..end].iter().sum::<f32>();
                    pos = end;
                    if used + w > width && at > left {
                        let range = &self.tokens[first..];
                        let until = first + range.partition_point(|(s, _)| s.start < start + at);
                        self.lines.push(Line {
                            number: number.take(),
                            span: start + left..start + at,
                            tokens: first..until,
                        });
                        first += range.partition_point(|(s, _)| s.end <= start + at);
                        left = at;
                        used = 0.;
                    }
                    used += w;
                }
            }
            self.lines.push(Line {
                number,
                span: start + left..start + text.len(),
                tokens: first..self.tokens.len(),
            });
            start += raw.len();
        }
    }

    pub fn paint(
        &mut self,
        u: &mut Ui<'_, '_>,
        area: Rect,
        code: &str,
        wrap: bool,
        x: &mut f32,
        y: &mut f32,
    ) {
        let width = (area.w - GUTTER - 18.).max(1.);
        self.index(u, code, if wrap { width } else { 0. });
        let height = HEIGHT * self.lines.len() as f32;
        let max_x = if wrap {
            0.
        } else {
            (self.max_width - width + 4.).max(0.)
        };
        *x = x.clamp(0., max_x);
        *y = y.clamp(0., (height - area.h).max(0.));
        let old = u.clip;
        u.clip = old.intersect(area);
        u.fill(
            r(area.x + GUTTER - 8., area.y, 1., area.h),
            LINE.alpha(0.8),
            0.,
        );
        let begin = (*y / HEIGHT).floor() as usize;
        let end = ((*y + area.h) / HEIGHT).ceil() as usize;
        for i in begin..end.min(self.lines.len()) {
            let row = &self.lines[i];
            let top = area.y + i as f32 * HEIGHT - *y;
            if let Some(number) = row.number {
                let s = number.to_string();
                let pad = u.f.measure(FontKind::Mono, 11.8, &s);
                u.mono(
                    r(area.x + GUTTER - 18. - pad, top, pad + 2., HEIGHT),
                    &s,
                    11.8,
                    SOFT,
                    false,
                );
            }
            let clip = u.clip.intersect(r(area.x + GUTTER, top, width, HEIGHT));
            let mut pen = clip.x - *x;
            for (span, color) in &self.tokens[row.tokens.clone()] {
                if pen >= clip.right() {
                    break;
                }
                let text = &code[span.start.max(row.span.start)..span.end.min(row.span.end)];
                pen = u.f.text(
                    FontKind::Mono,
                    SIZE,
                    pen,
                    top + HEIGHT * 0.5 + SIZE * 0.348,
                    text,
                    crate::theme::paint(*color),
                    clip,
                );
            }
        }
        if max_x > 0. {
            let w = (width * width / (width + max_x)).max(32.).min(width);
            u.fill(
                r(
                    area.x + GUTTER + (width - w) * *x / max_x,
                    area.bottom() - 4.,
                    w,
                    3.5,
                ),
                MUTED.alpha(0.28),
                2.,
            );
        }
        u.scrollbar(area, height, *y);
        u.clip = old;
    }
}

// Lightweight lexical highlighting for the generated clients. Keep punctuation,
// whitespace, escapes and unknown tokens untouched even for mixed-language input.
pub(crate) fn colors(line: &str, mut emit: impl FnMut(Range<usize>, Color)) {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let c = b[i];
        i += 1;
        let color = match c {
            b'#' if b.get(i) != Some(&b'[') => {
                i = b.len();
                SOFT
            }
            b'/' if b.get(i) == Some(&b'/') => {
                i = b.len();
                SOFT
            }
            b'\'' | b'"' | b'`' => {
                while i < b.len() {
                    let next = b[i];
                    i += 1;
                    if next == c {
                        break;
                    }
                    if next == b'\\' && i < b.len() {
                        i += 1;
                    }
                }
                GREEN
            }
            b'-' if b
                .get(i)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'-') =>
            {
                while i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'-') {
                    i += 1;
                }
                BLUE
            }
            b'0'..=b'9' => {
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                method_color("POST")
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                match &line[start..i] {
                    "curl" | "import" | "from" | "export" | "require" | "const" | "let" | "var"
                    | "new" | "for" | "async" | "await" | "class" | "public" | "static"
                    | "void" | "throws" | "using" | "def" | "package" | "func" | "fun" | "fn"
                    | "val" | "try" | "catch" | "throw" | "return" | "if" | "else" | "true"
                    | "false" | "True" | "False" | "null" | "nil" | "None" | "use" | "in"
                    | "do" | "end" => ACCENT,
                    _ if c.is_ascii_uppercase() || b.get(i) == Some(&b'(') => BLUE,
                    _ => INK,
                }
            }
            b' ' | b'\t' => {
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                INK
            }
            _ => {
                i = line.ceil_char_boundary(i);
                MUTED
            }
        };
        emit(start..i, color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lexer_preserves_escaped_quotes_unicode_and_url_slashes() {
        let source = r#"const title = "https://example.test/苹果\"Q"; // 备注"#;
        let mut parts = vec![];
        colors(source, |span, c| parts.push((&source[span], c)));
        assert_eq!(parts.iter().map(|(s, _)| *s).collect::<String>(), source);
        assert!(
            parts
                .iter()
                .any(|(s, _)| *s == r#""https://example.test/苹果\"Q""#)
        );
        assert_eq!(parts.last().unwrap().0, "// 备注");
    }

    #[test]
    fn wrapping_preserves_graphemes_tokens_and_clipboard_bytes() {
        let code = format!("request(\"{}\")", "商品 🧑‍💻 e\u{301}".repeat(75));
        let original = code.clone();
        let mut preview = Preview::default();
        let mut renderer =
            folio_render::Renderer::offscreen(360., 180., 1., WHITE, None, None).unwrap();
        let mut io = Interact::default();
        assert!(renderer.draw(|f| {
            let clip = f.bounds();
            let mut ui = Ui {
                f,
                clip,
                mouse: (-1., -1.),
                io: &mut io,
            };
            preview.index(&mut ui, &code, 122.);
            assert!(preview.lines.len() > 2);
            let mut rebuilt = String::new();
            for row in &preview.lines {
                let spans = &preview.tokens[row.tokens.clone()];
                for (t, _) in spans {
                    rebuilt.push_str(&code[t.start.max(row.span.start)..t.end.min(row.span.end)]);
                }
            }
            assert_eq!(rebuilt, code);
            assert!(!preview.clipped);
            preview.index(&mut ui, &code, 0.);
            assert_eq!(preview.lines.len(), 1);
        }));
        assert_eq!(code, original);
    }
}
