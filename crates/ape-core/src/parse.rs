use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use crate::props::{Value, fields};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Everything the index needs to know about one note.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
    /// Without the leading `#`, in first-seen order, no duplicates.
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    /// Block ids, without the leading `^`.
    pub blocks: Vec<String>,
    pub tasks_open: u32,
    pub tasks_done: u32,
    pub properties: Vec<(String, Value)>,
    /// Written in the text as `name:: value`.
    pub fields: Vec<(String, Value)>,
    pub tasks: Vec<crate::tasks::Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// Byte offset in the file.
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// Path or note name. Empty for links within the same note.
    pub target: String,
    /// The part after `#`: a heading, or `^block-id`.
    pub subpath: Option<String>,
    pub embed: bool,
    pub wiki: bool,
    /// Byte range in the file.
    pub offset: u32,
    pub end: u32,
}

pub(crate) const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_MATH)
    .union(Options::ENABLE_WIKILINKS);

/// What a parser finds. A line with no more than `-` or `=` is the start of a list or a highlight that
/// is being written, and does not make a heading of the line above it. Nor is `#` one before there is
/// a space, as it may become a tag.
pub(crate) fn events(body: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let begun = |range: &Range<usize>| {
        let text = &body[range.clone()];
        let level = text.bytes().take_while(|b| *b == b'#').count();
        if level > 0 && text.trim_end().len() == level {
            return !body[range.start + level..].starts_with([' ', '\t']);
        }
        let line = text.trim_end().rsplit('\n').next().unwrap_or("");
        !text.trim_start().starts_with('#') && matches!(line.trim_start_matches(['>', ' ', '\t']), "-" | "=" | "==")
    };
    let mut open = false;
    Parser::new_ext(body, OPTIONS).into_offset_iter().map(move |(event, range)| match event {
        Event::Start(Tag::Heading { .. }) if begun(&range) => {
            open = true;
            (Event::Start(Tag::Paragraph), range)
        }
        Event::End(TagEnd::Heading(_)) if std::mem::take(&mut open) => (Event::End(TagEnd::Paragraph), range),
        other => (other, range),
    })
}

pub fn parse(src: &str) -> Note {
    let mut note = Note::default();
    let body_start = match frontmatter(src) {
        Some((yaml, end)) => {
            read_frontmatter(yaml, &mut note);
            property_links(src, end, &mut note);
            note.properties = fields(src).into_iter().map(|f| (f.name, f.value)).collect();
            end
        }
        None => 0,
    };
    let body = &src[body_start..];

    let mut heading: Option<Heading> = None;
    let mut in_code = false;
    let mut link_depth = 0u32;
    // Text arrives in pieces; adjacent ones are rejoined so `#a_b` stays whole,
    // while an escape such as `\#` leaves a gap and splits them.
    let mut run: Option<Range<usize>> = None;

    for (event, range) in events(body) {
        if let Event::Text(text) = &event {
            if let Some(h) = &mut heading {
                h.text.push_str(text);
            }
            if in_code || link_depth > 0 {
                continue;
            }
            match &mut run {
                Some(r) if r.end == range.start => r.end = range.end,
                _ => {
                    flush(body, run.take(), &mut note);
                    run = Some(range);
                }
            }
            continue;
        }
        flush(body, run.take(), &mut note);
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some(Heading {
                    level: level as u8,
                    text: String::new(),
                    offset: (body_start + range.start) as u32,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(mut h) = heading.take() {
                    h.text = h.text.trim().to_owned();
                    note.headings.push(h);
                }
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_) | CodeBlockKind::Indented)) => {
                in_code = true;
            }
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Start(Tag::Link { link_type, dest_url, .. }) => {
                link_depth += 1;
                push_link(&mut note, link_type, &dest_url, false, body_start, range);
            }
            Event::Start(Tag::Image { link_type, dest_url, .. }) => {
                link_depth += 1;
                push_link(&mut note, link_type, &dest_url, true, body_start, range);
            }
            Event::End(TagEnd::Link | TagEnd::Image) => link_depth -= 1,
            Event::Code(code) => {
                if let Some(h) = &mut heading {
                    h.text.push_str(&code);
                }
            }
            Event::Start(Tag::Item) => {
                if let Some((state, at, after)) = task_state(body, range) {
                    let done = state == '-';
                    if done { note.tasks_done += 1 } else { note.tasks_open += 1 }
                    let line = body[after..].lines().next().unwrap_or("");
                    note.tasks.push(crate::tasks::Item { done, text: line.trim().to_owned(), offset: (body_start + at) as u32 });
                }
            }
            Event::TaskListMarker(done) => {
                if done { note.tasks_done += 1 } else { note.tasks_open += 1 }
                let line = body[range.end..].lines().next().unwrap_or("");
                note.tasks.push(crate::tasks::Item { done, text: line.trim().to_owned(), offset: (body_start + range.start) as u32 });
            }
            _ => {}
        }
    }
    flush(body, run, &mut note);
    note
}

/// Finds a box in a list item that Markdown does not know, such as `[/]` or `[-]`: what is in it,
/// where it is, and where the text after it starts.
pub(crate) fn task_state(body: &str, item: Range<usize>) -> Option<(char, usize, usize)> {
    let text = body.get(item.clone())?;
    let marker = text.trim_start_matches(|c: char| c.is_ascii_digit() || "-*+.)".contains(c));
    let rest = marker.trim_start_matches([' ', '\t']);
    let state = rest.strip_prefix('[')?.chars().next()?;
    let after = &rest[1 + state.len_utf8()..];
    if matches!(state, ' ' | 'x' | 'X' | '[' | ']' | '^' | '\n') || !after.starts_with("] ") {
        return None;
    }
    let at = item.start + text.len() - rest.len();
    Some((state, at, at + state.len_utf8() + 3))
}

fn push_link(note: &mut Note, kind: LinkType, dest: &str, embed: bool, base: usize, range: Range<usize>) {
    let wiki = matches!(kind, LinkType::WikiLink { .. });
    let decoded;
    let dest = if wiki {
        // Inside tables the alias separator is written `\|`.
        dest.trim_end_matches('\\')
    } else {
        if matches!(kind, LinkType::Autolink | LinkType::Email) || has_scheme(dest) {
            return;
        }
        decoded = percent_encoding::percent_decode_str(dest).decode_utf8_lossy();
        &decoded
    };
    let (target, subpath) = match dest.split_once('#') {
        Some((t, s)) => (t, Some(s.trim().to_owned())),
        None => (dest, None),
    };
    note.links.push(Link {
        target: target.trim().to_owned(),
        subpath,
        embed,
        wiki,
        offset: (base + range.start) as u32,
        end: (base + range.end) as u32,
    });
}

fn has_scheme(dest: &str) -> bool {
    dest.starts_with("//")
        || dest.split_once(':').is_some_and(|(s, _)| {
            s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        })
}

fn flush(body: &str, run: Option<Range<usize>>, note: &mut Note) {
    let Some(run) = run else { return };
    let text = &body[run.clone()];
    for tag in tag_ranges(body, run.clone()) {
        push_tag(note, &body[tag.start + 1..tag.end]);
    }
    if text.contains("::") {
        inline_fields(body, run, note);
    }
    if let Some((head, id)) = text.trim_end().rsplit_once('^') {
        let starts_word = head.is_empty() || head.ends_with(char::is_whitespace);
        let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if starts_word && valid {
            note.blocks.push(id.to_owned());
        }
    }
}

/// Finds `name:: value` at the start of a line, and `[name:: value]` anywhere.
fn inline_fields(body: &str, run: Range<usize>, note: &mut Note) {
    let mut from = run.start;
    while let Some(at) = body[from..run.end].find("::").map(|i| from + i) {
        from = at + 2;
        let start = body[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = body[at..].find('\n').map_or(body.len(), |i| at + i);
        let bracket = body[start..at].rfind(['[', '(', ']', ')']).map(|i| start + i).filter(|i| matches!(body.as_bytes()[*i], b'[' | b'('));
        let (name, value) = match bracket {
            Some(open) => {
                let (own, close) = if body.as_bytes()[open] == b'[' { ('[', ']') } else { ('(', ')') };
                let mut depth = 1;
                let len = body[from..end].find(|c| {
                    depth += i32::from(c == own) - i32::from(c == close);
                    depth == 0
                });
                let Some(len) = len else { continue };
                (&body[open + 1..at], &body[from..from + len])
            }
            None => (&body[start..at], &body[from..end]),
        };
        let name = name.trim_start_matches(|c: char| c.is_whitespace() || "-*+>_~".contains(c)).trim_end_matches(['*', '_', '~', ' ']);
        let fits = !name.is_empty() && name.len() <= 60 && name.chars().all(|c| c.is_alphanumeric() || " _-/".contains(c) || !c.is_ascii());
        if fits {
            let value = value.trim().trim_start_matches(['*', '_']).trim();
            note.fields.push((name.to_owned(), Value::typed(value, &Value::Null)));
        }
    }
}

/// Finds `#tag` candidates within `run`, including the `#`.
pub(crate) fn tag_ranges(body: &str, run: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let mut before = body[..run.start].chars().next_back();
    body[run.clone()].char_indices().filter_map(move |(i, c)| {
        let starts_word = before.is_none_or(char::is_whitespace);
        before = Some(c);
        if c != '#' || !starts_word {
            return None;
        }
        let start = run.start + i;
        let rest = &body[start + 1..run.end];
        let len = rest.find(|c| !is_tag_char(c)).unwrap_or(rest.len());
        rest[..len].chars().any(|c| !c.is_ascii_digit()).then(|| start..start + 1 + len)
    })
}

pub(crate) fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric()
        || "_-/".contains(c)
        // Emoji are allowed; typographic and CJK punctuation is not.
        || (!c.is_ascii()
            && !c.is_whitespace()
            && !matches!(c, '\u{80}'..='\u{bf}' | '\u{2000}'..='\u{206f}' | '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ff0f}'))
}

fn push_tag(note: &mut Note, tag: &str) {
    let tag = tag.trim_end_matches('/');
    if tag.chars().any(|c| !c.is_ascii_digit()) && !note.tags.iter().any(|t| t == tag) {
        note.tags.push(tag.to_owned());
    }
}

/// Returns the YAML text and the offset where the body starts.
pub(crate) fn frontmatter(src: &str) -> Option<(&str, usize)> {
    let first = src.split_inclusive('\n').next()?;
    if first.trim_end() != "---" || !first.ends_with('\n') {
        return None;
    }
    let mut pos = first.len();
    for line in src[pos..].split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&src[first.len()..pos], pos + line.len()));
        }
        pos += line.len();
    }
    None
}

/// Finds `[[links]]` in the front matter.
fn property_links(src: &str, end: usize, note: &mut Note) {
    let mut at = 0;
    while let Some(start) = src[at..end].find("[[").map(|i| at + i) {
        let inner = &src[start + 2..end];
        let line = &inner[..inner.find('\n').unwrap_or(inner.len())];
        let Some(len) = line.find("]]") else {
            at = start + 2;
            continue;
        };
        let dest = line[..len].split('|').next().unwrap_or_default();
        at = start + 2 + len + 2;
        if !dest.trim().is_empty() && !dest.contains('[') {
            push_link(note, LinkType::WikiLink { has_pothole: false }, dest, false, 0, start..at);
        }
    }
}

/// Reads only `tags` and `aliases`, in the list and comma-separated forms.
fn read_frontmatter(yaml: &str, note: &mut Note) {
    let mut key = "";
    for line in yaml.lines() {
        let trimmed = line.trim();
        if let Some(item) = trimmed.strip_prefix("- ") {
            add_property(note, key, item);
        } else if !line.starts_with([' ', '\t'])
            && let Some((k, value)) = line.split_once(':')
        {
            key = k.trim();
            let value = value.trim();
            let value = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')).unwrap_or(value);
            for item in value.split(',') {
                add_property(note, key, item);
            }
        }
    }
}

fn add_property(note: &mut Note, key: &str, value: &str) {
    let value = value.trim().trim_matches(['"', '\'']).trim();
    if value.is_empty() {
        return;
    }
    match key.to_ascii_lowercase().as_str() {
        "tags" | "tag" => {
            for tag in value.split_whitespace() {
                push_tag(note, tag.trim_start_matches('#'));
            }
        }
        "aliases" | "alias" => note.aliases.push(value.to_owned()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_is_begun_makes_no_heading() {
        for text in ["Agenda:\n-", "Agenda:\n- \n", "> said\n> -", "text\n=", "text\n==", "#", "a\n\n##\n\nb"] {
            assert!(parse(text).headings.is_empty(), "{text:?}");
            assert!(crate::spans(text).iter().all(|s| s.style.heading == 0), "{text:?}");
        }
        for text in ["Title\n---", "Title\n===", "# -", "Title\n--", "# ", "## \n"] {
            assert_eq!(parse(text).headings.len(), 1, "{text:?}");
        }
    }

    fn targets(src: &str) -> Vec<String> {
        parse(src).links.into_iter().map(|l| l.target).collect()
    }

    #[test]
    fn wikilinks() {
        let n = parse("See [[Note A]], [[dir/B#Part|shown]], [[C#^id1]] and ![[pic.png|200]]. [[#Here]]");
        let l: Vec<_> = n.links.iter().map(|l| (l.target.as_str(), l.subpath.as_deref(), l.embed)).collect();
        assert_eq!(l, [
            ("Note A", None, false),
            ("dir/B", Some("Part"), false),
            ("C", Some("^id1"), false),
            ("pic.png", None, true),
            ("", Some("Here"), false),
        ]);
        assert_eq!((n.links[0].offset, n.links[0].end), (4, 14));
    }

    #[test]
    fn wikilink_alias_in_table() {
        assert_eq!(targets("| a | b |\n|---|---|\n| [[Note\\|x]] | [[Two]] |\n"), ["Note", "Two"]);
    }

    #[test]
    fn markdown_links_keep_only_internal() {
        assert_eq!(
            targets("[a](My%20Note.md) [b](https://x.y/z) [c](mailto:a@b.c) <https://q.r> ![i](img/a.png)"),
            ["My Note.md", "img/a.png"]
        );
    }

    #[test]
    fn code_is_ignored() {
        let n = parse("`[[no]] #no`\n\n```\n[[no]] #no\n```\n\n    [[no]] #no\n\n[[yes]] #yes\n");
        assert_eq!(n.links.len(), 1);
        assert_eq!(n.tags, ["yes"]);
    }

    #[test]
    fn tags() {
        let n = parse("#one two#no #a/b_c-d #123 #y2024 \\#esc (#paren) #тег #one #🎉, x\n#line\n");
        assert_eq!(n.tags, ["one", "a/b_c-d", "y2024", "тег", "🎉", "line"]);
    }

    #[test]
    fn frontmatter_forms() {
        let src = "---\ntags: [x, \"y\"]\naliases:\n  - First One\n  - 'Second'\ntitle: a\n---\n# T\n";
        let n = parse(src);
        assert_eq!(n.tags, ["x", "y"]);
        assert_eq!(n.aliases, ["First One", "Second"]);
        assert_eq!((n.headings[0].text.as_str(), n.headings[0].offset), ("T", src.find("# T").unwrap() as u32));
    }

    #[test]
    fn unclosed_or_late_frontmatter_is_body() {
        assert!(parse("---\ntags: x\n").tags.is_empty());
        assert!(parse("hi\n\n---\ntags: x\n---\n").tags.is_empty());
    }

    #[test]
    fn headings_blocks_tasks() {
        let n = parse("## A *b* `c`\n\npara text ^blk-1\n\n2^10\n\n- [ ] t\n- [x] d\n- [X] e\n- [/] f\n- [-] g\n");
        assert_eq!((n.headings[0].level, n.headings[0].text.as_str()), (2, "A b c"));
        assert_eq!(n.blocks, ["blk-1"]);
        assert_eq!((n.tasks_open, n.tasks_done), (2, 3));
        assert_eq!(n.tasks[3].text, "f");
    }

    #[test]
    fn awkward_input_does_not_panic() {
        for s in ["", "---", "---\n", "[[", "[[]]", "![[", "#", "^", "\r\n---\r\n", "---\r\ntags: a\r\n---\r\n#b", "é#x", "[[|]]", "[[#]]"] {
            parse(s);
        }
        assert_eq!(parse("---\r\ntags: a\r\n---\r\n#b").tags, ["a", "b"]);
    }
}
