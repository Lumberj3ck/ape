//! A note as blocks and pieces of text, for the reading view.

use crate::parse::{Note, OPTIONS, frontmatter, parse, tag_ranges};
use crate::spans::{Span, spans};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};
use std::ops::Range;

pub use pulldown_cmark::Alignment as Align;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Front matter, as names and values.
    Properties(Vec<(String, String)>),
    Heading { level: u8, text: Vec<Inline>, offset: usize },
    Paragraph(Vec<Inline>),
    List { start: Option<u64>, items: Vec<Item> },
    Quote(Vec<Block>),
    Callout { kind: String, title: Vec<Inline>, folded: Option<bool>, body: Vec<Block> },
    Code { language: String, text: String },
    Table { align: Vec<Alignment>, rows: Vec<Vec<Vec<Inline>>> },
    Math(String),
    Html(String),
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Whether the task is done, and the byte offset of its `[ ]`.
    pub task: Option<(bool, usize)>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text { text: String, look: Look, link: Option<Target> },
    /// An image or an embedded note.
    Embed { target: Target, label: String },
    Break,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub code: bool,
    pub highlight: bool,
    pub math: bool,
    pub tag: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A path or note name in the vault, possibly with `#part`.
    Vault(String),
    Web(String),
}

pub fn document(src: &str) -> Vec<Block> {
    sections(src).into_iter().flat_map(|(_, blocks)| blocks).collect()
}

/// Everything an editor needs to know about a text, worked out at the same time.
pub fn analyse(src: &str) -> (Note, Vec<Span>, Vec<Section>) {
    let (note, (spans, sections)) = rayon::join(|| parse(src), || rayon::join(|| spans(src), || sections(src)));
    (note, spans, sections)
}

pub type Section = (Range<usize>, Vec<Block>);

/// The blocks of a note with the part of the text they come from, without line ends after it.
/// A few parts make more than one block, such as a paragraph with a formula of its own.
pub fn sections(src: &str) -> Vec<Section> {
    let mut b = Builder { stack: vec![Frame::default()], ..Default::default() };
    let mut out = Vec::new();
    let mut add = |range: Range<usize>, blocks: Vec<Block>| {
        if !blocks.is_empty() {
            let end = range.start + src[range.clone()].trim_end_matches(['\n', '\r']).len();
            out.push((range.start..end, blocks));
        }
    };
    let base = match frontmatter(src) {
        Some((yaml, end)) => {
            let all = properties(yaml);
            if !all.is_empty() {
                add(0..end, vec![Block::Properties(all)]);
            }
            end
        }
        None => 0,
    };
    let mut depth = 0;
    let body = &src[base..];
    for (event, range) in Parser::new_ext(body, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        let whole = base + range.start..base + range.end;
        b.event(body, base, event, range);
        if depth == 0 {
            add(whole, std::mem::take(&mut b.stack[0].blocks));
        }
    }
    b.flush();
    add(src.len()..src.len(), std::mem::take(&mut b.stack[0].blocks));
    out
}

/// Where the text begins, after any front matter.
pub fn body_start(src: &str) -> usize {
    frontmatter(src).map_or(0, |(_, end)| end)
}

/// Top-level values only; nested ones are shown as they are written.
pub fn properties(yaml: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in yaml.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
        let nested = line.starts_with([' ', '\t', '-']);
        if let (false, Some((name, value))) = (nested, line.split_once(':')) {
            let value = value.trim().trim_matches(['"', '\'']);
            let value = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')).filter(|v| !v.starts_with('[')).unwrap_or(value);
            out.push((name.trim().trim_matches('"').to_owned(), value.to_owned()));
        } else if let Some((_, value)) = out.last_mut() {
            if !value.is_empty() {
                value.push_str(", ");
            }
            value.push_str(line.trim().trim_start_matches("- ").trim_matches(['"', '\'']));
        }
    }
    out
}

#[derive(Default)]
struct Frame {
    blocks: Vec<Block>,
    items: Vec<Item>,
    task: Option<(bool, usize)>,
    rows: Vec<Vec<Vec<Inline>>>,
    start: Option<u64>,
    align: Vec<Alignment>,
    /// Whether it began inside a comment.
    hidden: bool,
}

#[derive(Default)]
struct Builder {
    stack: Vec<Frame>,
    text: Vec<Inline>,
    look: Look,
    links: Vec<Target>,
    /// Text inside an image, which becomes its label.
    embed: Option<(Target, String)>,
    code: Option<(String, String)>,
    html: Option<String>,
    comment: bool,
    /// Where the paragraph or heading being read ends.
    limit: usize,
}

impl Builder {
    fn top(&mut self) -> &mut Frame {
        self.stack.last_mut().unwrap()
    }

    fn push(&mut self, block: Block) {
        let hidden = self.comment
            && match &block {
                Block::List { items, .. } => items.iter().all(|i| i.blocks.is_empty()),
                Block::Quote(blocks) => blocks.is_empty(),
                Block::Paragraph(_) | Block::Callout { .. } => false,
                _ => true,
            };
        if !hidden {
            self.top().blocks.push(block);
        }
    }

    /// Ends the current run of text as a paragraph. Tight list items have no paragraph events.
    fn flush(&mut self) {
        let text = std::mem::take(&mut self.text);
        if text.iter().any(|t| !matches!(t, Inline::Break)) {
            self.push(Block::Paragraph(text));
        }
    }

    fn add(&mut self, text: &str, look: Look) {
        if text.is_empty() {
            return;
        }
        let link = self.links.last().cloned();
        match self.text.last_mut() {
            Some(Inline::Text { text: t, look: l, link: k }) if *l == look && *k == link => t.push_str(text),
            _ => self.text.push(Inline::Text { text: text.to_owned(), look, link }),
        }
    }

    /// Handles what the parser leaves in plain text: `%%comments%%`, `==highlights==`. `end` is
    /// where the text ends in `body`.
    fn plain(&mut self, body: &str, text: &str, end: usize) {
        let after = body.get(end..self.limit.max(end)).unwrap_or_default();
        let mut rest = text;
        while let Some(at) = rest.find(['%', '=']) {
            let mark = if rest[at..].starts_with("%%") {
                "%%"
            } else if rest[at..].starts_with("==") {
                "=="
            } else {
                ""
            };
            let next = rest.get(at + 2..).unwrap_or_default();
            let marks = match mark {
                "%%" => true,
                "" => false,
                _ if self.comment => false,
                _ if self.look.highlight => true,
                // Only a pair marks something: `a == b` is ordinary text.
                _ => {
                    let first = next.chars().next().or_else(|| after.chars().next());
                    first.is_some_and(|c| !c.is_whitespace() && c != '=') && (next.contains("==") || after.contains("=="))
                }
            };
            let shown = if marks { at } else { at + mark.len().max(1) };
            if !self.comment {
                self.add(&rest[..shown], self.look);
            }
            rest = &rest[shown..];
            if marks {
                rest = &rest[2..];
                match mark {
                    "%%" => self.comment = !self.comment,
                    _ => self.look.highlight = !self.look.highlight,
                }
            }
        }
        if !self.comment {
            self.add(rest, self.look);
        }
    }

    fn event(&mut self, body: &str, base: usize, event: Event, range: Range<usize>) {
        match event {
            Event::Start(tag) => {
                if matches!(tag, Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::TableCell) {
                    self.limit = range.end;
                }
                self.start(tag);
            }
            Event::End(tag) => self.end(tag, base + range.start),
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else if let Some((_, label)) = &mut self.embed {
                    label.push_str(&text);
                } else if self.links.is_empty() && *text == body[range.clone()] {
                    let mut at = range.start;
                    for tag in tag_ranges(body, range.clone()).collect::<Vec<_>>() {
                        self.plain(body, &body[at..tag.start], tag.start);
                        if !self.comment {
                            self.add(&body[tag.clone()], Look { tag: true, ..self.look });
                        }
                        at = tag.end;
                    }
                    self.plain(body, &body[at..range.end], range.end);
                } else {
                    self.plain(body, &text, range.end);
                }
            }
            Event::Code(t) if !self.comment => self.add(&t, Look { code: true, ..self.look }),
            Event::InlineMath(t) if !self.comment => self.add(&t, Look { math: true, ..self.look }),
            Event::DisplayMath(t) if !self.comment => {
                self.flush();
                self.push(Block::Math(t.trim().to_owned()));
            }
            Event::SoftBreak | Event::HardBreak if !self.comment => self.text.push(Inline::Break),
            Event::Rule => self.push(Block::Rule),
            Event::TaskListMarker(done) => self.top().task = Some((done, base + range.start)),
            Event::Html(t) => match &mut self.html {
                Some(html) => html.push_str(&t),
                None => self.push(Block::Html(t.into_string())),
            },
            Event::InlineHtml(t) if t.starts_with("<br") => self.text.push(Inline::Break),
            Event::FootnoteReference(name) => self.add(&format!("[{name}]"), Look::default()),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } | Tag::TableHead | Tag::TableRow | Tag::TableCell => {}
            Tag::Strong => self.look.strong = true,
            Tag::Emphasis => self.look.emphasis = true,
            Tag::Strikethrough => self.look.strike = true,
            Tag::Link { link_type, dest_url, .. } => {
                let target = target(link_type, &dest_url);
                self.links.push(target);
            }
            Tag::Image { link_type, dest_url, .. } => self.embed = Some((target(link_type, &dest_url), String::new())),
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or_default().to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::HtmlBlock => self.html = Some(String::new()),
            tag => {
                self.flush();
                let mut frame = Frame { hidden: self.comment, ..Frame::default() };
                match tag {
                    Tag::List(start) => frame.start = start,
                    Tag::Table(align) => frame.align = align,
                    _ => {}
                }
                self.stack.push(frame);
            }
        }
    }

    fn end(&mut self, tag: TagEnd, start: usize) {
        match tag {
            TagEnd::Paragraph => {
                self.look.highlight = false;
                self.flush();
            }
            TagEnd::Heading(level) => {
                self.look.highlight = false;
                let text = std::mem::take(&mut self.text);
                self.push(Block::Heading { level: level as u8, text, offset: start });
            }
            TagEnd::Strong => self.look.strong = false,
            TagEnd::Emphasis => self.look.emphasis = false,
            TagEnd::Strikethrough => self.look.strike = false,
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                if let Some((target, label)) = self.embed.take()
                    && !self.comment
                {
                    self.text.push(Inline::Embed { target, label });
                }
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    text.truncate(text.trim_end_matches('\n').len());
                    self.push(Block::Code { language, text });
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(html) = self.html.take() {
                    self.push(Block::Html(html));
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.text);
                let frame = self.top();
                if frame.rows.is_empty() {
                    frame.rows.push(Vec::new());
                }
                frame.rows.last_mut().unwrap().push(cell);
            }
            TagEnd::TableHead | TagEnd::TableRow => self.top().rows.push(Vec::new()),
            TagEnd::Item => {
                self.flush();
                let frame = self.stack.pop().unwrap();
                self.top().items.push(Item { task: frame.task, blocks: frame.blocks });
            }
            TagEnd::List(_) => {
                self.flush();
                let frame = self.stack.pop().unwrap();
                if !frame.hidden || frame.items.iter().any(|i| !i.blocks.is_empty()) {
                    self.push(Block::List { start: frame.start, items: frame.items });
                }
            }
            TagEnd::Table => {
                let mut frame = self.stack.pop().unwrap();
                frame.rows.retain(|r| !r.is_empty());
                self.push(Block::Table { align: frame.align, rows: frame.rows });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                let blocks = self.stack.pop().unwrap().blocks;
                self.push(callout(blocks));
            }
            _ => {
                self.flush();
                let blocks = self.stack.pop().unwrap().blocks;
                self.top().blocks.extend(blocks);
            }
        }
    }
}

fn target(kind: LinkType, dest: &str) -> Target {
    if matches!(kind, LinkType::WikiLink { .. }) {
        return Target::Vault(dest.trim_end_matches('\\').to_owned());
    }
    let scheme = dest.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
    if matches!(kind, LinkType::Email) {
        Target::Web(format!("mailto:{dest}"))
    } else if scheme || dest.starts_with("//") {
        Target::Web(dest.to_owned())
    } else {
        Target::Vault(percent_encoding::percent_decode_str(dest).decode_utf8_lossy().into_owned())
    }
}

/// Turns a quote that starts with `[!kind]` into a callout.
fn callout(mut blocks: Vec<Block>) -> Block {
    let Some(Block::Paragraph(text)) = blocks.first_mut() else { return Block::Quote(blocks) };
    // The brackets can arrive in pieces.
    let mut first = String::new();
    let mut pieces = 0;
    for t in text.iter() {
        let Inline::Text { text, link: None, look } = t else { break };
        if *look != Look::default() {
            break;
        }
        first.push_str(text);
        pieces += 1;
    }
    let Some((kind, rest)) = first.strip_prefix("[!").and_then(|r| r.split_once(']')) else { return Block::Quote(blocks) };
    let kind = kind.split('|').next().unwrap_or_default().trim().to_lowercase();
    let (folded, rest) = match rest.as_bytes().first() {
        Some(b'-') => (Some(true), &rest[1..]),
        Some(b'+') => (Some(false), &rest[1..]),
        _ => (None, rest),
    };
    let mut title = vec![];
    if !rest.trim().is_empty() {
        title.push(Inline::Text { text: rest.trim_start().to_owned(), look: Look::default(), link: None });
    }
    let after: Vec<Inline> = text.drain(..).skip(pieces).collect();
    let line = after.iter().position(|t| matches!(t, Inline::Break));
    let mut after = after.into_iter();
    title.extend(after.by_ref().take(line.unwrap_or(usize::MAX)));
    let body: Vec<Inline> = after.skip(1).collect();
    if title.is_empty() {
        let mut name = kind.clone();
        if let Some(c) = name.get_mut(..1) {
            c.make_ascii_uppercase();
        }
        title.push(Inline::Text { text: name, look: Look::default(), link: None });
    }
    if body.is_empty() {
        blocks.remove(0);
    } else {
        blocks[0] = Block::Paragraph(body);
    }
    Block::Callout { kind, title, folded, body: blocks }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short description of blocks, to keep the expectations readable.
    fn show(blocks: &[Block]) -> String {
        let inline = |t: &[Inline]| {
            t.iter()
                .map(|t| match t {
                    Inline::Text { text, look, link } => {
                        let mut s = text.clone();
                        for (on, mark) in [(look.strong, '*'), (look.emphasis, '_'), (look.code, '`'), (look.highlight, '='), (look.tag, '#'), (look.math, '$')] {
                            if on {
                                s = format!("{mark}{s}{mark}");
                            }
                        }
                        match link {
                            Some(Target::Vault(t)) => format!("<{t}:{s}>"),
                            Some(Target::Web(t)) => format!("<!{t}:{s}>"),
                            None => s,
                        }
                    }
                    Inline::Embed { target: Target::Vault(t) | Target::Web(t), label } => format!("!{t}({label})"),
                    Inline::Break => "/".into(),
                })
                .collect::<String>()
        };
        blocks
            .iter()
            .map(|b| match b {
                Block::Properties(p) => format!("{p:?}"),
                Block::Heading { level, text, offset } => format!("h{level}@{offset} {}", inline(text)),
                Block::Paragraph(t) => format!("p {}", inline(t)),
                Block::List { start, items } => {
                    let start = start.map(|n| n.to_string()).unwrap_or_default();
                    format!("list{start}[{}]", items.iter().map(|i| format!("{:?} {}", i.task, show(&i.blocks))).collect::<Vec<_>>().join("; "))
                }
                Block::Quote(b) => format!("quote[{}]", show(b)),
                Block::Callout { kind, title, folded, body } => format!("callout {kind} {folded:?} {}[{}]", inline(title), show(body)),
                Block::Code { language, text } => format!("code {language} {text:?}"),
                Block::Table { align, rows } => format!("table{} {}", align.iter().map(|a| match a { Alignment::None => 'n', Alignment::Left => 'l', Alignment::Center => 'c', Alignment::Right => 'r' }).collect::<String>(), rows.iter().map(|r| r.iter().map(|c| inline(c)).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join("/")),
                Block::Math(t) => format!("math {t}"),
                Block::Html(t) => format!("html {t:?}"),
                Block::Rule => "rule".into(),
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    #[test]
    fn everyday_notes() {
        let cases = [
            ("---\ntags: [a, b]\nup: \"[[X]]\"\nl:\n  - 1\n  - 2\n---\n# H *i*\n", "[(\"tags\", \"a, b\"), (\"up\", \"[[X]]\"), (\"l\", \"1, 2\")] · h1@48 H _i_"),
            ("a **b** `c` ==d== #t/x %%no%% [[N#h|s]] [w](http://e.f) [m](a%20b.md) $x$\nnext", "p a *b* `c` =d= ##t/x#  <N#h:s> <!http://e.f:w> <a b.md:m> $x$/next"),
            ("- [ ] one\n- [x] two\n  - deep\n", "list[Some((false, 2)) p one; Some((true, 12)) p two · list[None p deep]]"),
            ("> plain\n", "quote[p plain]"),
            ("> [!tip]- My **title**\n> body\n>\n> more\n", "callout tip Some(true) My *title*[p body · p more]"),
            ("> [!note]\n> body\n", "callout note None Note[p body]"),
            ("```rust x\nfn a() {}\n```\n\n---\n", "code rust \"fn a() {}\" · rule"),
            ("| a | b |\n|:-:|--:|\n| [[x\\|y]] | 2 |\n", "tablecr a|b/<x:y>|2"),
            ("![[p.png|100]] and ![alt](i.jpg)", "p !p.png(100) and !i.jpg(alt)"),
            ("$$\nx^2\n$$\n", "math x^2"),
            ("3. a\n4. b\n", "list3[None p a; None p b]"),
            ("a == b, ==c **d**== and 5% of x=1", "p a == b, =c ==*d*= and 5% of x=1"),
            ("%%\n# no\n\n- no\n%%\n\nyes", "p yes"),
            ("%%\nhidden **b** [[x]]\n%%\nshown", "p /shown"),
        ];
        let wrong: Vec<_> = cases.iter().map(|(src, want)| (src, show(&document(src)), *want)).filter(|(_, got, want)| got != want).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn sections_know_their_source() {
        let src = "---\na: 1\n---\n# H\n\ntext $$x$$ more\n\n| a |\n|--|\n| b |\n\n> [!tip] T\n> é\n\n- one\n- two\n\n![[p.png]]\n\n---\n<b>\nx";
        let all = sections(src);
        let parts: Vec<&str> = all.iter().map(|(r, _)| &src[r.clone()]).collect();
        assert_eq!(parts, ["---\na: 1\n---", "# H", "text $$x$$ more", "| a |\n|--|\n| b |", "> [!tip] T\n> é", "- one\n- two", "![[p.png]]", "---", "<b>\nx"]);
        assert_eq!(all[2].1.len(), 3);
        assert_eq!(all.into_iter().flat_map(|s| s.1).collect::<Vec<_>>(), document(src));
    }
}
