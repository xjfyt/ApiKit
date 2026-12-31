//! Flatten blocks into reading order. Links and images contribute only their
//! labels. HTML is inert text, and code never enters a browser or interpreter.
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::{mem, ops::Range, sync::Arc};

pub(super) const MAX_BYTES: usize = 256 * 1024;
const MAX_EVENTS: usize = 32_768;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub link: bool,
    pub code: bool,
}

#[derive(Default, PartialEq)]
pub(super) struct Rich {
    pub text: String,
    pub spans: Vec<(Range<usize>, Style)>,
}
impl Rich {
    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let at = self.text.len();
        if text.contains('\t') {
            self.text.push_str(&text.replace('\t', "    "));
        } else {
            self.text.push_str(text);
        }
        if let Some((span, prev)) = self.spans.last_mut()
            && *prev == style
        {
            span.end = self.text.len();
        } else {
            self.spans.push((at..self.text.len(), style));
        }
    }
}

#[derive(Default, PartialEq)]
pub(super) enum Kind {
    #[default]
    Paragraph,
    Title(u8),
    Rule,
    Code {
        language: String,
        source: String,
    },
    Row {
        header: bool,
        align: Arc<[Alignment]>,
    },
}

#[derive(Default, PartialEq)]
pub(super) struct Block {
    pub cells: Vec<Rich>,
    pub kind: Kind,
    pub indent: usize,
    pub marker: String,
    pub quote: bool,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    lists: Vec<Option<u64>>,
    quotes: usize,
    marker: String,
    flow: Rich,
}

impl Builder {
    fn flush(&mut self, kind: Kind) {
        if self.flow.text.is_empty() && matches!(kind, Kind::Paragraph) {
            return;
        }
        let cells = vec![mem::take(&mut self.flow)];
        self.block(kind, cells);
    }

    fn block(&mut self, kind: Kind, cells: Vec<Rich>) {
        self.blocks.push(Block {
            kind,
            cells,
            indent: self.lists.len(),
            marker: mem::take(&mut self.marker),
            quote: self.quotes != 0,
        });
    }
}

pub(super) fn blocks(text: &str) -> Vec<Block> {
    let flags = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut b = Builder::default();
    let mut style = Style::default();
    let mut styles = Vec::new();
    let mut code = None;
    let mut align: Arc<[Alignment]> = Arc::default();
    let mut row = Vec::new();
    let mut clipped = text.len() > MAX_BYTES;
    let prefix = &text[..text.floor_char_boundary(text.len().min(MAX_BYTES))];
    for (i, event) in Parser::new_ext(prefix, flags).enumerate() {
        if i == MAX_EVENTS {
            clipped = true;
            break;
        }
        match event {
            Event::Start(Tag::List(start)) => {
                b.flush(Kind::Paragraph);
                b.lists.push(start);
            }
            Event::Start(Tag::Item) => {
                b.marker = if let Some(Some(n)) = b.lists.last_mut() {
                    let label = format!("{n}.");
                    *n = n.saturating_add(1);
                    label
                } else {
                    "•".to_owned()
                };
            }
            Event::TaskListMarker(done) => b.marker = if done { "☑" } else { "☐" }.into(),
            Event::End(TagEnd::Item) => {
                b.flush(Kind::Paragraph);
                b.marker.clear();
            }
            Event::End(TagEnd::List(_)) => {
                b.lists.pop();
            }
            Event::Start(Tag::BlockQuote(_)) => {
                b.flush(Kind::Paragraph);
                b.quotes += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => b.quotes -= 1,
            Event::Start(Tag::CodeBlock(fence)) => {
                b.flush(Kind::Paragraph);
                let label = match &fence {
                    CodeBlockKind::Fenced(lang) => lang.split_whitespace().next().unwrap_or(""),
                    CodeBlockKind::Indented => "",
                };
                code = Some((label.chars().take(28).collect::<String>(), String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((language, source)) = code.take() {
                    b.flow.push(
                        source.strip_suffix('\n').unwrap_or(&source),
                        Style::default(),
                    );
                    b.flush(Kind::Code { language, source });
                }
            }
            Event::Start(Tag::Table(cols)) => {
                b.flush(Kind::Paragraph);
                align = cols.into();
            }
            Event::End(TagEnd::TableCell) => row.push(mem::take(&mut b.flow)),
            Event::End(end @ (TagEnd::TableHead | TagEnd::TableRow)) => {
                b.block(
                    Kind::Row {
                        header: end == TagEnd::TableHead,
                        align: align.clone(),
                    },
                    mem::take(&mut row),
                );
            }
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::HtmlBlock) => {
                b.flush(Kind::Paragraph)
            }
            Event::End(TagEnd::Paragraph | TagEnd::HtmlBlock) => b.flush(Kind::Paragraph),
            Event::End(TagEnd::Heading(h)) => b.flush(Kind::Title(h as u8)),
            Event::Rule => {
                b.flush(Kind::Paragraph);
                b.flush(Kind::Rule);
            }
            Event::Start(
                tag @ (Tag::Strong
                | Tag::Emphasis
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. }),
            ) => {
                styles.push(style);
                match tag {
                    Tag::Strong => style.bold = true,
                    Tag::Emphasis => style.italic = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::Image { .. } => b.flow.push("▧ ", style),
                    _ => style.link = true,
                }
            }
            Event::End(
                TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => style = styles.pop().unwrap_or_default(),
            Event::Text(s) if code.is_some() => {
                if let Some((_, source)) = code.as_mut() {
                    source.push_str(&s);
                }
            }
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => b.flow.push(&s, style),
            Event::Code(s) => b.flow.push(
                &s,
                Style {
                    code: true,
                    ..style
                },
            ),
            Event::HardBreak | Event::SoftBreak => b.flow.push("\n", style),
            _ => {}
        }
    }
    if clipped {
        b.flow = Rich::default();
        b.marker.clear();
        b.lists.clear();
        b.quotes = 0;
        b.flow.push(
            "内容较长，Markdown 仅预览部分内容。请切换到原文查看。",
            Style {
                italic: true,
                ..Style::default()
            },
        );
        b.flush(Kind::Paragraph);
    }
    b.blocks
}
