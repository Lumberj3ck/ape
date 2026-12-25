use crate::parse::{OPTIONS, frontmatter, tag_ranges};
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
}

/// Styles for the whole source. Spans are in order and cover every byte exactly once.
pub fn spans(src: &str) -> Vec<Span> {
    let mut out = Out { spans: Vec::new(), pos: 0 };
    let base = frontmatter(src).map_or(0, |(_, end)| end);
    let body = &src[base..];
    let markup = |style: Style| Style { markup: true, ..style };
    let mut style = Style::default();
    let mut links = 0;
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
            _ => {}
        }
    }
    out.push(src.len(), markup(Style::default()));
    highlights(src, out.spans)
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
            "$$\na\n$$\n", "H\n===\n", "* * *\n", "==é== a==b==\n====\n==", "[![a](b)](c) d",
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
