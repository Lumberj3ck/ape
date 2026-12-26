use crate::document::Look;
use crate::html;
use crate::parse::{OPTIONS, frontmatter, tag_ranges, task_state};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

/// How a piece of source text should look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    /// 0 for normal text.
    pub heading: u8,
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    pub tag: bool,
    pub highlight: bool,
    /// A formula within a line, with its `$`.
    pub math: bool,
    /// Markdown punctuation and frontmatter rather than content.
    pub markup: bool,
    /// Not shown while reading: `%%comments%%` and `^ids`.
    pub quiet: bool,
    /// Markup in the middle of a line that says nothing to a reader, such as HTML tags.
    pub hide: bool,
    pub underline: bool,
    pub raised: bool,
    pub lowered: bool,
    /// A key of a keyboard.
    pub key: bool,
    pub color: Option<[u8; 3]>,
}

impl Style {
    /// Adds what an HTML tag changes. Whether it was one that does.
    fn change(&mut self, name: &str, tag: &str) -> bool {
        let mut look = Look::default();
        let known = html::change(&mut look, name, tag);
        self.strong |= look.strong;
        self.emphasis |= look.emphasis;
        self.strike |= look.strike;
        self.highlight |= look.highlight;
        self.code |= look.code;
        self.underline |= look.underline;
        self.key |= look.key;
        if look.raised || look.lowered {
            (self.raised, self.lowered) = (look.raised, look.lowered);
        }
        self.color = look.color.or(self.color);
        known
    }
}

/// Styles for the whole source. Spans are in order and cover every byte exactly once.
pub fn spans(src: &str) -> Vec<Span> {
    let mut out = Out { spans: Vec::new(), pos: 0 };
    let base = frontmatter(src).map_or(0, |(_, end)| end);
    let body = &src[base..];
    let markup = |style: Style| Style { markup: true, ..style };
    let mut style = Style::default();
    let mut links = 0;
    // HTML tags that are open, with how it was before.
    let mut tags: Vec<(String, Style)> = Vec::new();
    out.push(base, markup(style));
    for (event, range) in Parser::new_ext(body, OPTIONS).into_offset_iter() {
        let (start, end) = (base + range.start, base + range.end);
        match event {
            Event::Start(tag) => {
                out.push(start, markup(style));
                match tag {
                    Tag::Heading { level, .. } => style.heading = level as u8,
                    Tag::Strong => style.strong = true,
                    Tag::Emphasis => style.emphasis = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::CodeBlock(_) => style.code = true,
                    Tag::Item => {
                        if let Some((.., text)) = task_state(body, range) {
                            out.push(base + text, markup(style));
                        }
                    }
                    Tag::Link { .. } | Tag::Image { .. } => {
                        links += 1;
                        style.link = true;
                    }
                    _ => {}
                }
            }
            Event::End(tag) => {
                // Block ranges include the newline, which should not take their style.
                let text_end = base + body[..range.end].trim_end().len();
                out.push(text_end.min(end), markup(style));
                if matches!(tag, TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableCell) && !tags.is_empty() {
                    tags.clear();
                    style = Style::default();
                }
                match tag {
                    TagEnd::Heading(_) => style.heading = 0,
                    TagEnd::Strong => style.strong = false,
                    TagEnd::Emphasis => style.emphasis = false,
                    TagEnd::Strikethrough => style.strike = false,
                    TagEnd::CodeBlock => style.code = false,
                    TagEnd::Link | TagEnd::Image => {
                        links -= 1;
                        style.link = links > 0;
                    }
                    _ => {}
                }
            }
            Event::Text(_) => {
                out.push(start, markup(style));
                if !style.code && !style.link {
                    for tag in tag_ranges(body, range) {
                        out.push(base + tag.start, style);
                        out.push(base + tag.end, Style { tag: true, ..style });
                    }
                }
                out.push(end, style);
            }
            Event::Code(_) => {
                let code = Style { code: true, ..style };
                let ticks = src[start..end].bytes().take_while(|b| *b == b'`').count();
                out.push(start, markup(style));
                out.push(start + ticks, markup(code));
                out.push(end - ticks, code);
                out.push(end, markup(code));
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {
                out.push(start, markup(style));
                out.push(end, Style { code: true, math: matches!(event, Event::InlineMath(_)), ..style });
            }
            Event::InlineHtml(tag) => {
                out.push(start, markup(style));
                let (name, closes) = html::name(&tag);
                let before = style;
                let known = if closes {
                    tags.iter().rposition(|t| t.0 == name).map(|i| style = tags.remove(i).1).is_some()
                } else if style.change(&name, &tag) {
                    tags.push((name, before));
                    true
                } else {
                    false
                };
                out.push(end, Style { markup: true, hide: known, quiet: !known, ..Style::default() });
            }
            Event::FootnoteReference(_) => {
                let hidden = Style { markup: true, hide: true, ..Style::default() };
                out.push(start, markup(style));
                out.push(start + 2, hidden);
                out.push(end - 1, Style { link: true, raised: true, ..Style::default() });
                out.push(end, hidden);
            }
            _ => {}
        }
    }
    out.push(src.len(), markup(Style::default()));
    quiet(src, highlights(src, out.spans))
}

/// Finds where `==` opens and closes. It is not part of Markdown and arrives as ordinary text.
fn highlight(text: &str) -> Option<(usize, usize)> {
    text.match_indices("==").find_map(|(open, _)| {
        let inner = &text[open + 2..];
        let len = inner.find("==")?;
        // `a == b` is ordinary text.
        let marks = len > 0 && !inner.starts_with(char::is_whitespace) && !inner[..len].contains('\n');
        marks.then_some((open, open + 2 + len))
    })
}

fn highlights(src: &str, spans: Vec<Span>) -> Vec<Span> {
    let mut out = Vec::with_capacity(spans.len());
    for Span { range, style } in spans {
        let mut at = range.start;
        let plain = !(style.markup || style.code || style.link || style.tag);
        while let Some((open, close)) = highlight(&src[at..range.end]).filter(|_| plain) {
            let (open, close) = (at + open, at + close);
            let mut add = |range: Range<usize>, style| {
                if !range.is_empty() {
                    out.push(Span { range, style });
                }
            };
            add(at..open, style);
            add(open..open + 2, Style { markup: true, ..style });
            add(open + 2..close, Style { highlight: true, ..style });
            add(close..close + 2, Style { markup: true, ..style });
            at = close + 2;
        }
        if at < range.end {
            out.push(Span { range: at..range.end, style });
        }
    }
    out
}

/// Finds comments and block ids.
fn quiet(src: &str, spans: Vec<Span>) -> Vec<Span> {
    if !src.contains(['%', '^']) {
        return spans;
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut open = None;
    let base = frontmatter(src).map_or(0, |(_, end)| end);
    for Span { range, style } in spans.iter().filter(|s| !s.style.code && s.range.end > base) {
        let start = range.start.max(base);
        let text = &src[start..range.end];
        for (i, _) in text.match_indices("%%") {
            match open.take() {
                Some(from) => ranges.push(from..start + i + 2),
                None => open = Some(start + i),
            }
        }
        // An id is the last word of its line.
        for (i, _) in text.match_indices('^').filter(|_| open.is_none() && !style.link) {
            let at = start + i;
            let word = &src[at + 1..];
            let len = word.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'-').count();
            let line = word[len..].split('\n').next().unwrap_or("");
            if len > 0 && line.trim().is_empty() && src[..at].chars().next_back().is_none_or(char::is_whitespace) {
                ranges.push(at..at + 1 + len);
            }
        }
    }
    ranges.extend(open.map(|from| from..src.len()));
    let mut out = Vec::with_capacity(spans.len());
    let mut ranges = ranges.into_iter().peekable();
    for Span { range, style } in spans {
        let mut at = range.start;
        while at < range.end {
            while ranges.next_if(|r| r.end <= at).is_some() {}
            let (end, inside) = match ranges.peek() {
                Some(r) if r.start <= at => (r.end.min(range.end), true),
                Some(r) => (r.start.min(range.end), false),
                None => (range.end, false),
            };
            let style = if inside && !style.code { Style { markup: true, quiet: true, ..Style::default() } } else { style };
            out.push(Span { range: at..end, style });
            at = end;
        }
    }
    out
}

struct Out {
    spans: Vec<Span>,
    pos: usize,
}

impl Out {
    /// Styles everything from the end of the last span up to `end`.
    fn push(&mut self, end: usize, style: Style) {
        if end <= self.pos {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.range.end = end,
            _ => self.spans.push(Span { range: self.pos..end, style }),
        }
        self.pos = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(src: &str, f: impl Fn(&Style) -> bool) -> Vec<&str> {
        spans(src).into_iter().filter(|s| f(&s.style) && !s.style.markup).map(|s| &src[s.range]).collect()
    }

    #[test]
    fn styles_content_and_marks_punctuation() {
        let src = "---\na: b\n---\n# Big *it*\n\nplain **bo#no** [[Note|shown]] #tag `code` ~~x~~\n";
        assert_eq!(styled(src, |s| s.heading == 1), ["Big ", "it"]);
        assert_eq!(styled(src, |s| s.strong), ["bo#no"]);
        assert_eq!(styled(src, |s| s.link), ["shown"]);
        assert_eq!(styled(src, |s| s.tag), ["#tag"]);
        assert_eq!(styled(src, |s| s.code), ["code"]);
        assert_eq!(styled(src, |s| s.strike), ["x"]);
        assert_eq!(styled("a == b ==c d== e== `==f==`", |s| s.highlight), ["c d"]);
        let first = &spans(src)[0];
        assert!(first.style.markup && src[first.range.clone()].starts_with("---\na: b\n---\n"));
    }

    #[test]
    fn html_footnotes_and_states() {
        let src = "a <u>b</u> <span style='color:#f00'>c **d**</span> <br> x<sub>2</sub> <kbd>K</kbd> [^n]\n\n<b>open\n\n- [/] y\n- [-] z\n\n[^n]: q\n";
        assert_eq!(styled(src, |s| s.underline), ["b"]);
        assert_eq!(styled(src, |s| s.color == Some([255, 0, 0])), ["c ", "d"]);
        assert_eq!(styled(src, |s| s.lowered), ["2"]);
        assert_eq!(styled(src, |s| s.key), ["K"]);
        assert_eq!(styled(src, |s| s.raised), ["n"]);
        assert_eq!(styled(src, |s| s.strong), ["d", "open"]);
        let all = spans(src);
        let quiet: Vec<_> = all.iter().filter(|s| s.style.quiet).map(|s| &src[s.range.clone()]).collect();
        assert_eq!(quiet, ["<br>"]);
        assert!(all.iter().any(|s| s.style.markup && src[s.range.clone()].ends_with("- [/] ")));
    }

    #[test]
    fn comments_and_ids_are_quiet() {
        let src = "a %%no **b** `%%`\n\nc%% d ^id-1\n\n2^10 x ^y z\n\n%%open";
        let quiet: String = spans(src).into_iter().filter(|s| s.style.quiet).map(|s| format!("{}|", &src[s.range])).collect();
        assert_eq!(quiet, "%%no |**|b|**| |\n\n|c%%|^id-1|%%open|");
    }

    #[test]
    fn heading_size_does_not_leak() {
        let src = "a\n\n# H\n\nb\n";
        for s in spans(src).iter().filter(|s| s.style.heading > 0) {
            assert!(!src[s.range.clone()].contains('\n'));
        }
    }

    #[test]
    fn spans_cover_everything_on_char_boundaries() {
        for src in [
            "", "x", "\n", "é #тег **ж**\r\n", "> - [ ] a\n>   ```rs\n>   let é;\n>   ```\n", "| a |\n|--|\n| [[b\\|c]] |\n",
            "---\n", "---\nk: v\n---", "[^1]\n\n[^1]: note\n", "<b>é</b>\n\n<div>\nü\n</div>\n", "a &amp; b \\# c\n", "![[i.png]] [x][y]\n\n[y]: z\n",
            "%%é\n%% ^a\n%%", "$$\na\n$$\n", "H\n===\n", "* * *\n", "==é== a==b==\n====\n==", "[![a](b)](c) d",
        ] {
            let mut pos = 0;
            for s in spans(src) {
                assert_eq!(s.range.start, pos, "{src:?}");
                assert!(src.get(s.range.clone()).is_some_and(|t| !t.is_empty()), "{src:?}");
                pos = s.range.end;
            }
            assert_eq!(pos, src.len(), "{src:?}");
        }
    }
}
