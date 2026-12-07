// Markdown from the model, parsed once into a small block tree and drawn with
// GPUI text runs (mdrender.rs). Parsing happens when a reply changes, never
// per frame: the list re-renders visible rows on every frame a spinner turns.

pub use super::mdrender::{MdCx, render, render_sized, selectable_text};
use super::links;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Prose: Newsreader 17px with a 1.7 line height, as in the mockup.
pub const PROSE_SIZE: f32 = 17.;
pub const PROSE_LINE: f32 = 17. * 1.7;

pub(super) const THIN: &str = "\u{2009}";

#[derive(Debug, Clone, PartialEq)]
pub enum MdBlock {
    Para(Inline),
    Heading(u8, Inline),
    /// `links`: the bare URLs in the code, clickable like a link.
    Code { lang: Option<String>, text: String, links: Vec<(Range<usize>, String)> },
    Quote(Vec<MdBlock>),
    List { start: Option<u64>, items: Vec<Vec<MdBlock>> },
    Table { head: Vec<Inline>, rows: Vec<Vec<Inline>> },
    Rule,
    /// A picture: a path on the session's machine, or a URL.
    Image { src: String, alt: String },
}

/// A run of styled text: the string plus spans covering it end to end.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<Span>,
    pub links: Vec<(Range<usize>, String)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Span {
    pub len: usize,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: bool,
    /// A thin space either side of inline code, on the code's background:
    /// the mockup's horizontal padding, which a text run cannot have.
    pub pad: bool,
}

impl Inline {
    fn push(&mut self, s: &str, mut style: Span) {
        if s.is_empty() {
            return;
        }
        style.len = s.len();
        self.text.push_str(s);
        if let Some(last) = self.spans.last_mut() {
            let same = Span { len: last.len, ..style };
            if *last == same {
                last.len += s.len();
                return;
            }
        }
        self.spans.push(style);
    }

    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

enum Container {
    Root(Vec<MdBlock>),
    Quote(Vec<MdBlock>),
    List { start: Option<u64>, items: Vec<Vec<MdBlock>> },
    Item(Vec<MdBlock>),
}

impl Container {
    fn blocks(&mut self) -> &mut Vec<MdBlock> {
        match self {
            Container::Root(b) | Container::Quote(b) | Container::Item(b) => b,
            // A block directly in a list (should not happen) opens an item.
            Container::List { items, .. } => {
                if items.is_empty() {
                    items.push(Vec::new());
                }
                items.last_mut().unwrap()
            }
        }
    }
}

enum InlineKind {
    Para,
    Heading(u8),
}

struct Builder {
    stack: Vec<Container>,
    inline: Option<(InlineKind, Inline)>,
    bold: u32,
    italic: u32,
    strike: u32,
    link_start: Vec<(usize, String)>,
    code: Option<(Option<String>, String)>,
    table: Option<TableBuild>,
    /// An image being read: its source and the alt text so far.
    image: Option<(String, String)>,
}

#[derive(Default)]
struct TableBuild {
    head: Vec<Inline>,
    rows: Vec<Vec<Inline>>,
    row: Vec<Inline>,
}

impl Builder {
    fn current_style(&self) -> Span {
        Span {
            len: 0,
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code: false,
            pad: false,
            link: !self.link_start.is_empty(),
        }
    }

    fn flush_inline(&mut self) {
        if let Some((kind, mut inline)) = self.inline.take() {
            if inline.is_blank() {
                return;
            }
            links::add_bare(&inline.text, &mut inline.links);
            let block = match kind {
                InlineKind::Para => MdBlock::Para(inline),
                InlineKind::Heading(l) => MdBlock::Heading(l, inline),
            };
            self.stack.last_mut().unwrap().blocks().push(block);
        }
    }

    /// The inline text is going into: the open table cell, else the paragraph.
    fn inline_mut(&mut self) -> &mut Inline {
        if let Some(t) = self.table.as_mut() {
            if t.row.is_empty() {
                t.row.push(Inline::default());
            }
            return t.row.last_mut().unwrap();
        }
        if self.inline.is_none() {
            self.inline = Some((InlineKind::Para, Inline::default()));
        }
        &mut self.inline.as_mut().unwrap().1
    }

    fn text(&mut self, s: &str, code: bool) {
        if let Some((_, alt)) = self.image.as_mut() {
            alt.push_str(s);
            return;
        }
        if let Some((_, buf)) = self.code.as_mut() {
            buf.push_str(s);
            return;
        }
        let mut style = self.current_style();
        style.code = code;
        self.inline_mut().push(s, style);
    }
}

fn code_block(lang: Option<String>, text: &str) -> MdBlock {
    let text = text.replace('\t', "    ");
    MdBlock::Code { links: links::find_urls(&text), lang, text }
}

pub fn parse(src: &str) -> Vec<MdBlock> {
    crate::perf::count(crate::perf::Counter::MarkdownParse);
    let mut b = Builder {
        stack: vec![Container::Root(Vec::new())],
        inline: None,
        bold: 0,
        italic: 0,
        strike: 0,
        link_start: Vec::new(),
        code: None,
        table: None,
        image: None,
    };
    let opts = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    b.flush_inline();
                    b.inline = Some((InlineKind::Para, Inline::default()));
                }
                Tag::Heading { level, .. } => {
                    b.flush_inline();
                    let l = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        _ => 4,
                    };
                    b.inline = Some((InlineKind::Heading(l), Inline::default()));
                }
                Tag::BlockQuote(_) => {
                    b.flush_inline();
                    b.stack.push(Container::Quote(Vec::new()));
                }
                Tag::CodeBlock(kind) => {
                    b.flush_inline();
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) if !l.is_empty() => Some(l.to_string()),
                        _ => None,
                    };
                    b.code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    b.flush_inline();
                    b.stack.push(Container::List { start, items: Vec::new() });
                }
                Tag::Item => {
                    b.flush_inline();
                    b.stack.push(Container::Item(Vec::new()));
                }
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Strikethrough => b.strike += 1,
                Tag::Link { dest_url, .. } => {
                    let at = b.inline_mut().text.len();
                    b.link_start.push((at, dest_url.to_string()));
                }
                Tag::Image { dest_url, .. } => {
                    b.flush_inline();
                    b.image = Some((dest_url.to_string(), String::new()));
                }
                Tag::Table(_) => {
                    b.flush_inline();
                    b.table = Some(TableBuild::default());
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some(t) = b.table.as_mut() {
                        t.row.clear();
                    }
                }
                Tag::TableCell => {
                    if let Some(t) = b.table.as_mut() {
                        t.row.push(Inline::default());
                    }
                }
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph | TagEnd::Heading(_) => b.flush_inline(),
                TagEnd::BlockQuote(_) => {
                    b.flush_inline();
                    if let Some(Container::Quote(blocks)) = b.stack.pop() {
                        b.stack.last_mut().unwrap().blocks().push(MdBlock::Quote(blocks));
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, mut text)) = b.code.take() {
                        if text.ends_with('\n') {
                            text.pop();
                        }
                        b.stack.last_mut().unwrap().blocks().push(code_block(lang, &text));
                    }
                }
                TagEnd::Item => {
                    b.flush_inline();
                    if let Some(Container::Item(blocks)) = b.stack.pop()
                        && let Some(Container::List { items, .. }) = b.stack.last_mut()
                    {
                        items.push(blocks);
                    }
                }
                TagEnd::List(_) => {
                    b.flush_inline();
                    if let Some(Container::List { start, items }) = b.stack.pop() {
                        b.stack.last_mut().unwrap().blocks().push(MdBlock::List { start, items });
                    }
                }
                TagEnd::Emphasis => b.italic = b.italic.saturating_sub(1),
                TagEnd::Strong => b.bold = b.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.strike = b.strike.saturating_sub(1),
                TagEnd::Link => {
                    if let Some((start, url)) = b.link_start.pop() {
                        let inline = b.inline_mut();
                        let end = inline.text.len();
                        if end > start {
                            inline.links.push((start..end, url));
                        }
                    }
                }
                TagEnd::Image => {
                    if let Some((src, alt)) = b.image.take() {
                        b.stack.last_mut().unwrap().blocks().push(MdBlock::Image { src, alt });
                    }
                }
                TagEnd::TableCell => {
                    if let Some(cell) = b.table.as_mut().and_then(|t| t.row.last_mut()) {
                        links::add_bare(&cell.text, &mut cell.links);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = b.table.as_mut() {
                        t.head = std::mem::take(&mut t.row);
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = b.table.as_mut() {
                        let row = std::mem::take(&mut t.row);
                        t.rows.push(row);
                    }
                }
                TagEnd::Table => {
                    if let Some(TableBuild { head, rows, .. }) = b.table.take() {
                        b.stack.last_mut().unwrap().blocks().push(MdBlock::Table { head, rows });
                    }
                }
                _ => {}
            },
            Event::Text(t) => b.text(&t, false),
            Event::Code(t) => {
                if b.code.is_none() {
                    let mut pad = b.current_style();
                    pad.pad = true;
                    b.inline_mut().push(THIN, pad);
                    b.text(&t, true);
                    b.inline_mut().push(THIN, pad);
                } else {
                    b.text(&t, true);
                }
            }
            Event::InlineHtml(t) | Event::Html(t) => b.text(&t, false),
            Event::SoftBreak => b.text(" ", false),
            Event::HardBreak => b.text("\n", false),
            Event::TaskListMarker(done) => b.text(if done { "\u{2611} " } else { "\u{2610} " }, false),
            Event::Rule => {
                b.flush_inline();
                b.stack.last_mut().unwrap().blocks().push(MdBlock::Rule);
            }
            _ => {}
        }
    }
    b.flush_inline();
    // Close anything a half-streamed reply left open.
    while b.stack.len() > 1 {
        let top = b.stack.pop().unwrap();
        let parent = b.stack.last_mut().unwrap();
        match top {
            Container::Quote(blocks) => parent.blocks().push(MdBlock::Quote(blocks)),
            Container::Item(blocks) => {
                if let Container::List { items, .. } = parent {
                    items.push(blocks)
                } else {
                    parent.blocks().extend(blocks)
                }
            }
            Container::List { start, items } => parent.blocks().push(MdBlock::List { start, items }),
            Container::Root(blocks) => parent.blocks().extend(blocks),
        }
    }
    if let Some((lang, text)) = b.code.take() {
        b.stack[0].blocks().push(code_block(lang, &text));
    }
    match b.stack.pop() {
        Some(Container::Root(blocks)) => blocks,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_code_and_bold() {
        let blocks = parse("Each `AppEvent` is big.\n\nTakes **78 ns**, done.");
        assert_eq!(blocks.len(), 2);
        let MdBlock::Para(p) = &blocks[0] else { panic!() };
        assert_eq!(p.text, format!("Each {THIN}AppEvent{THIN} is big."));
        assert!(p.spans.iter().any(|s| s.code && s.len == "AppEvent".len()));
        let MdBlock::Para(p) = &blocks[1] else { panic!() };
        assert!(p.spans.iter().any(|s| s.bold && s.len == "78 ns".len()));
        assert_eq!(p.spans.iter().map(|s| s.len).sum::<usize>(), p.text.len());
    }

    #[test]
    fn lists_quotes_code_and_links() {
        let src = "- one\n- two [link](https://x.y)\n\n> quoted\n\n```go\nfunc a() {}\n```\n\n1. first\n2. second";
        let blocks = parse(src);
        assert!(matches!(&blocks[0], MdBlock::List { start: None, items } if items.len() == 2));
        if let MdBlock::List { items, .. } = &blocks[0]
            && let MdBlock::Para(p) = &items[1][0]
        {
            assert_eq!(p.links, vec![(4..8, "https://x.y".to_string())]);
        }
        assert!(matches!(&blocks[1], MdBlock::Quote(q) if q.len() == 1));
        assert!(matches!(&blocks[2], MdBlock::Code { lang: Some(l), text, .. } if l == "go" && text == "func a() {}"));
        assert!(matches!(&blocks[3], MdBlock::List { start: Some(1), items } if items.len() == 2));
    }

    #[test]
    fn tables_keep_cells_and_links() {
        let blocks = parse("| a | b |\n|---|---|\n| `x` | [y](https://y) |\n\nafter");
        let MdBlock::Table { head, rows } = &blocks[0] else { panic!("{blocks:?}") };
        assert_eq!(head.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][1].links, vec![(0..1, "https://y".to_string())]);
        assert!(matches!(&blocks[1], MdBlock::Para(p) if p.text == "after"));
    }

    #[test]
    fn unterminated_stream_still_parses() {
        let blocks = parse("text\n\n```rust\nfn main() {");
        assert_eq!(blocks.len(), 2);
        assert!(matches!(&blocks[1], MdBlock::Code { text, .. } if text.starts_with("fn main")));
    }
}
