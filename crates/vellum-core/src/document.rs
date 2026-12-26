//! A note as blocks and pieces of text, for the reading view.

use crate::html;
use crate::props::fields;
use crate::parse::{Note, OPTIONS, frontmatter, parse, tag_ranges, task_state};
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
    Rule,
    /// At the end, in the order in which the text refers to them.
    Footnotes(Vec<Footnote>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Footnote {
    pub name: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// What is in the box of the task, and the byte offset of its `[ ]`. Most are a space or `x`,
    /// but people have others for tasks that are begun, moved or given up.
    pub task: Option<(char, usize)>,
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
    pub underline: bool,
    pub raised: bool,
    pub lowered: bool,
    /// A key on the keyboard.
    pub key: bool,
    pub color: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A path or note name in the vault, possibly with `#part`.
    Vault(String),
    Web(String),
    /// A footnote, by its name.
    Note(String),
}

pub fn document(src: &str) -> Vec<Block> {
    document_with(src, false)
}

/// With `strict`, lines only end where the text says so, as in most Markdown. Notes usually keep
/// every line.
pub fn document_with(src: &str, strict: bool) -> Vec<Block> {
    let (sections, order) = read(src, strict);
    let mut notes = Vec::new();
    let mut all: Vec<Block> = Vec::new();
    for block in sections.into_iter().flat_map(|(_, blocks)| blocks) {
        match block {
            Block::Footnotes(some) => notes.extend(some),
            block => all.push(block),
        }
    }
    // Those that nothing refers to are not shown.
    notes.retain(|n| order.contains(&n.name));
    notes.sort_by_key(|n| order.iter().position(|o| *o == n.name));
    notes.dedup_by(|b, a| a.name == b.name);
    if !notes.is_empty() {
        all.push(Block::Footnotes(notes));
    }
    all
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
    read(src, false).0
}

/// Also returns the names of footnotes in the order in which the text refers to them.
fn read(src: &str, strict: bool) -> (Vec<Section>, Vec<String>) {
    let mut b = Builder { stack: vec![Frame::default()], strict, ..Default::default() };
    let mut out = Vec::new();
    let mut add = |range: Range<usize>, blocks: Vec<Block>| {
        if !blocks.is_empty() {
            let end = range.start + src[range.clone()].trim_end_matches(['\n', '\r']).len();
            out.push((range.start..end, blocks));
        }
    };
    let base = match frontmatter(src) {
        Some((_, end)) => {
            let all: Vec<_> = fields(src).into_iter().map(|f| (f.name, f.value.text())).collect();
            if !all.is_empty() {
                add(0..end, vec![Block::Properties(all)]);
            }
            end
        }
        None => 0,
    };
    let mut depth = 0;
    // Where a `<details>` began that goes on in the next sections.
    let mut open = None;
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
            if b.stack.len() > 1 {
                open.get_or_insert(whole.start);
                continue;
            }
            let whole = open.take().unwrap_or(whole.start)..whole.end;
            let notes = std::mem::take(&mut b.written);
            if !notes.is_empty() {
                b.stack[0].blocks.push(Block::Footnotes(notes));
            }
            add(whole, std::mem::take(&mut b.stack[0].blocks));
        }
    }
    b.flush();
    while b.end_details() {}
    add(open.unwrap_or(src.len())..src.len(), std::mem::take(&mut b.stack[0].blocks));
    (out, b.order)
}

/// Where the text begins, after any front matter.
pub fn body_start(src: &str) -> usize {
    frontmatter(src).map_or(0, |(_, end)| end)
}

#[derive(Default)]
struct Frame {
    blocks: Vec<Block>,
    items: Vec<Item>,
    task: Option<(char, usize)>,
    /// Of a footnote.
    name: String,
    rows: Vec<Vec<Vec<Inline>>>,
    start: Option<u64>,
    align: Vec<Alignment>,
    /// Whether it began inside a comment.
    hidden: bool,
    /// Of a `<details>` with Markdown in it: its title, and whether it is open.
    details: Option<(Vec<Inline>, bool)>,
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
    /// Text before this place in the body was read already.
    skip: usize,
    strict: bool,
    /// HTML tags that change the text after them, with how it was before.
    tags: Vec<(String, Look)>,
    /// Footnotes the text refers to, by their names.
    order: Vec<String>,
    /// Footnotes written within the text.
    written: Vec<Footnote>,
    /// The text before the one of these that is being read, and how many brackets are open in it.
    inner: Option<(Vec<Inline>, usize)>,
}

/// Takes away `^id` at the end, which is there for links and not for reading.
fn without_id(text: &mut Vec<Inline>) {
    if let Some(Inline::Text { text: last, look, link: None }) = text.last_mut()
        && !look.code
        && !look.math
        && let Some((head, id)) = last.trim_end().rsplit_once('^')
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && (head.is_empty() || head.ends_with(char::is_whitespace))
    {
        last.truncate(head.trim_end().len());
        if last.is_empty() {
            text.pop();
            while matches!(text.last(), Some(Inline::Break)) {
                text.pop();
            }
        }
    }
}

impl Builder {
    fn top(&mut self) -> &mut Frame {
        self.stack.last_mut().unwrap()
    }

    /// Ends the innermost frame, and any `<details>` that nothing closed in it.
    fn pop(&mut self) -> Frame {
        while self.end_details() {}
        self.stack.pop().unwrap()
    }

    fn end_details(&mut self) -> bool {
        if self.top().details.is_none() {
            return false;
        }
        self.flush();
        let frame = self.stack.pop().unwrap();
        let (title, open) = frame.details.unwrap();
        self.push(Block::Callout { kind: "details".into(), title, folded: Some(!open), body: frame.blocks });
        true
    }

    /// `more` is the text after it.
    fn html(&mut self, mut html: &str, more: &str) {
        while let Some((at, opens)) = html::details(html) {
            html::blocks(&html[..at]).into_iter().for_each(|b| self.push(b));
            let end = html[at..].find('>').map_or(html.len(), |i| at + i + 1);
            let tag = &html[at..end];
            html = &html[end..];
            if !opens {
                self.end_details();
            } else if more.contains("</details") {
                let (title, rest) = html::summary(html);
                html = rest;
                let open = html::attribute(tag, "open").is_some() || tag.trim_end_matches('>').ends_with(" open");
                self.stack.push(Frame { details: Some((title, open)), ..Frame::default() });
            }
        }
        html::blocks(html).into_iter().for_each(|b| self.push(b));
    }

    fn push(&mut self, block: Block) {
        let hidden = self.comment
            && match &block {
                Block::List { items, .. } => items.iter().all(|i| i.blocks.is_empty()),
                Block::Quote(blocks) => blocks.is_empty(),
                Block::Paragraph(_) | Block::Callout { .. } | Block::Footnotes(_) => false,
                _ => true,
            };
        if !hidden {
            self.top().blocks.push(block);
        }
    }

    /// Ends the current run of text as a paragraph. Tight list items have no paragraph events.
    fn flush(&mut self) {
        let mut text = std::mem::take(&mut self.text);
        without_id(&mut text);
        if text.iter().any(|t| !matches!(t, Inline::Break)) {
            self.push(Block::Paragraph(text));
        }
    }

    /// Ends what HTML and `==` left open, and footnotes without an end.
    fn close(&mut self) {
        if let Some((mut before, _)) = self.inner.take() {
            let inner = std::mem::take(&mut self.text);
            before.push(Inline::Text { text: "^[".into(), look: Look::default(), link: None });
            before.extend(inner);
            self.text = before;
        }
        self.look = Look::default();
        self.links.clear();
        self.tags.clear();
    }

    /// Refers to a footnote with its number.
    fn refer(&mut self, name: &str) {
        let n = self.order.iter().position(|o| o == name).unwrap_or_else(|| {
            self.order.push(name.to_owned());
            self.order.len() - 1
        });
        self.text.push(Inline::Text { text: (n + 1).to_string(), look: Look { raised: true, ..Look::default() }, link: Some(Target::Note(name.to_owned())) });
    }

    fn tag(&mut self, tag: &str) {
        let (name, closes) = html::name(tag);
        if closes {
            if name == "a" && self.tags.iter().any(|t| t.0 == name) {
                self.links.pop();
            }
            if let Some(i) = self.tags.iter().rposition(|t| t.0 == name) {
                self.look = self.tags.remove(i).1;
            }
            return;
        }
        match name.as_str() {
            "br" => self.text.push(Inline::Break),
            "img" | "video" | "audio" | "iframe" => self.text.extend(html::embed(tag)),
            "a" => {
                if let Some(to) = html::attribute(tag, "href") {
                    self.links.push(html::target(&to));
                    self.tags.push((name, self.look));
                }
            }
            _ => {
                let before = self.look;
                if html::change(&mut self.look, &name, tag) {
                    self.tags.push((name, before));
                }
            }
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
        while let Some(at) = rest.find(['%', '=', '[', ']']) {
            if let sign @ (b'[' | b']') = rest.as_bytes()[at] {
                if self.comment {
                    rest = &rest[at + 1..];
                    continue;
                }
                self.add(&rest[..at], self.look);
                let next = &rest[at + 1..];
                let begins = sign == b'[' && self.inner.is_none() && matches!(self.text.last(), Some(Inline::Text { text, look, link: None }) if text.ends_with('^') && !look.code) && (next.contains(']') || after.contains(']'));
                match (&mut self.inner, sign) {
                    _ if begins => {
                        if let Some(Inline::Text { text, .. }) = self.text.last_mut() {
                            text.pop();
                        }
                        self.text.retain(|t| !matches!(t, Inline::Text { text, .. } if text.is_empty()));
                        self.inner = Some((std::mem::take(&mut self.text), 0));
                    }
                    (Some((_, 0)), b']') => {
                        let (before, _) = self.inner.take().unwrap();
                        let inner = std::mem::replace(&mut self.text, before);
                        // No other one can have a name like it.
                        let name = format!("^{}", self.order.len());
                        self.refer(&name);
                        self.written.push(Footnote { name, blocks: vec![Block::Paragraph(inner)] });
                    }
                    (open, _) => {
                        if let Some((_, open)) = open {
                            *open = if sign == b'[' { *open + 1 } else { *open - 1 };
                        }
                        self.add(if sign == b'[' { "[" } else { "]" }, self.look);
                    }
                }
                rest = next;
                continue;
            }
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
                if matches!(tag, Tag::Item)
                    && let Some((state, at, after)) = task_state(body, range.clone())
                {
                    self.start(tag);
                    self.top().task = Some((state, base + at));
                    self.skip = after;
                    return;
                }
                self.start(tag);
            }
            Event::End(TagEnd::HtmlBlock) => {
                if let Some(html) = self.html.take() {
                    self.html(&html, &body[range.end..]);
                }
            }
            Event::End(tag) => self.end(tag, base + range.start),
            Event::Text(_) if range.end <= self.skip => {}
            Event::Text(text) => {
                let (text, range) = if range.start < self.skip && body.get(self.skip..range.end).is_some() && *text == body[range.clone()] {
                    (body[self.skip..range.end].to_owned().into(), self.skip..range.end)
                } else {
                    (text, range)
                };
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
            Event::SoftBreak if self.strict && !self.comment => self.add(" ", self.look),
            Event::SoftBreak | Event::HardBreak if !self.comment => self.text.push(Inline::Break),
            Event::Rule => self.push(Block::Rule),
            Event::TaskListMarker(done) => self.top().task = Some((if done { 'x' } else { ' ' }, base + range.start)),
            Event::Html(t) => match &mut self.html {
                Some(html) => html.push_str(&t),
                None => html::blocks(&t).into_iter().for_each(|b| self.push(b)),
            },
            Event::InlineHtml(t) if !self.comment => self.tag(&t),
            Event::FootnoteReference(name) if !self.comment => self.refer(&name),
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
                    Tag::FootnoteDefinition(name) => frame.name = name.into_string(),
                    _ => {}
                }
                self.stack.push(frame);
            }
        }
    }

    fn end(&mut self, tag: TagEnd, start: usize) {
        match tag {
            TagEnd::Paragraph => {
                self.close();
                self.flush();
            }
            TagEnd::Heading(level) => {
                self.close();
                let mut text = std::mem::take(&mut self.text);
                without_id(&mut text);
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
            TagEnd::TableCell => {
                self.close();
                let cell = std::mem::take(&mut self.text);
                let frame = self.top();
                if frame.rows.is_empty() {
                    frame.rows.push(Vec::new());
                }
                frame.rows.last_mut().unwrap().push(cell);
            }
            TagEnd::TableHead | TagEnd::TableRow => self.top().rows.push(Vec::new()),
            TagEnd::Item => {
                self.close();
                self.flush();
                let frame = self.pop();
                self.top().items.push(Item { task: frame.task, blocks: frame.blocks });
            }
            TagEnd::List(_) => {
                self.flush();
                let frame = self.pop();
                if !frame.hidden || frame.items.iter().any(|i| !i.blocks.is_empty()) {
                    self.push(Block::List { start: frame.start, items: frame.items });
                }
            }
            TagEnd::Table => {
                let mut frame = self.pop();
                frame.rows.retain(|r| !r.is_empty());
                self.push(Block::Table { align: frame.align, rows: frame.rows });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                let blocks = self.pop().blocks;
                self.push(callout(blocks));
            }
            TagEnd::FootnoteDefinition => {
                self.close();
                self.flush();
                let frame = self.pop();
                self.push(Block::Footnotes(vec![Footnote { name: frame.name, blocks: frame.blocks }]));
            }
            _ => {
                self.flush();
                let blocks = self.pop().blocks;
                self.top().blocks.extend(blocks);
            }
        }
    }
}

fn target(kind: LinkType, dest: &str) -> Target {
    if matches!(kind, LinkType::WikiLink { .. }) {
        return Target::Vault(dest.trim_end_matches('\\').to_owned());
    }
    if matches!(kind, LinkType::Email) { Target::Web(format!("mailto:{dest}")) } else { html::target(dest) }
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
                        for (on, mark) in [(look.strong, '*'), (look.emphasis, '_'), (look.code, '`'), (look.highlight, '='), (look.tag, '#'), (look.math, '$'), (look.underline, 'u'), (look.raised, '^'), (look.key, 'k'), (look.color.is_some(), 'c')] {
                            if on {
                                s = format!("{mark}{s}{mark}");
                            }
                        }
                        match link {
                            Some(Target::Vault(t)) => format!("<{t}:{s}>"),
                            Some(Target::Web(t)) => format!("<!{t}:{s}>"),
                            Some(Target::Note(t)) => format!("<^{t}:{s}>"),
                            None => s,
                        }
                    }
                    Inline::Embed { target: Target::Vault(t) | Target::Web(t) | Target::Note(t), label } => format!("!{t}({label})"),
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
                Block::Footnotes(all) => format!("notes {}", all.iter().map(|n| format!("{}: {}", n.name, show(&n.blocks))).collect::<Vec<_>>().join("; ")),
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
            ("- [ ] one\n- [x] two\n  - deep\n", "list[Some((' ', 2)) p one; Some(('x', 12)) p two · list[None p deep]]"),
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
            ("- [/] a [b](c)\n- [-] **d**\n- [x](y)\n- [[z]] q\n1. [>] e\n", "list[Some(('/', 2)) p a <c:b>; Some(('-', 17)) p *d*; None p <y:x>; None p <z:z> q] · list1[Some(('>', 49)) p e]"),
            ("a[^b] c[^1]\n\n[^1]: one\n\n[^b]: *two*\n\n[^no]: x\n", "p a<^b:^1^> c<^1:^2^> · notes b: p _two_; 1: p one"),
            ("a^[in [b] **c**] d ^[open", "p a<^^0:^1^> d ^[open · notes ^0: p in [b] *c*"),
            ("x <b>y <i>z</i></b> <u>u</u> <span style=\"color:red\">r</span> <kbd>K</kbd> <a href=\"n.md\">l</a> <b>open\n\nnext", "p x *y *_*z*_ uuu crc kKk <n.md:l> *open* · p next"),
            ("text ^id-1\n\n- item ^two\n\n^three\n\n2^10\n", "p text · list[None p item] · p 2^10"),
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

    #[test]
    fn details_hold_markdown() {
        let src = "a\n\n<details open>\n<summary>More <b>x</b></summary>\n\n- one\n\n<details><summary>In</summary>\n\n**two**\n\n</details>\n\n</details>\n\nb\n";
        let all = sections(src);
        assert_eq!(all.iter().map(|s| &src[s.0.clone()]).collect::<Vec<_>>(), ["a", src[3..src.len() - 4].trim_end(), "b"]);
        let [Block::Callout { kind, title, folded: Some(false), body }] = &all[1].1[..] else { panic!("{:?}", all[1].1) };
        assert_eq!((kind.as_str(), title.len()), ("details", 2));
        assert!(matches!(&body[..], [Block::List { .. }, Block::Callout { folded: Some(true), body, .. }] if body.len() == 1), "{body:?}");
        // One that never ends does not take the rest of the note with it.
        assert_eq!(sections("<details>\n<summary>x</summary>\n\na\n\nb").len(), 3);
        // One that begins in a list ends with it.
        assert_eq!(document("- <details>\n\n  a\n\nb\n\n</details>\n\nc").len(), 3);
    }
}
