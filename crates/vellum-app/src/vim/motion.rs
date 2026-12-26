//! Where Vim's motions and text objects lead to. Places are bytes in the text.

use crate::workspace::list_marker;
use std::ops::Range;

pub fn next(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

pub fn previous(text: &str, at: usize) -> usize {
    text[..at].chars().next_back().map_or(at, |c| at - c.len_utf8())
}

pub fn start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// The end of a line, before what ends it.
pub fn end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i)
}

pub fn first_text(text: &str, at: usize) -> usize {
    let line = start(text, at)..end(text, at);
    let inside = &text[line.clone()];
    line.start + inside.len() - inside.trim_start().len()
}

/// The last place that a cursor lying on a letter can have in this line.
pub fn last(text: &str, at: usize) -> usize {
    let (from, to) = (start(text, at), end(text, at));
    if from == to { from } else { previous(text, to) }
}

pub fn column(text: &str, at: usize) -> usize {
    text[start(text, at)..at].chars().count()
}

pub fn at_column(text: &str, line: usize, column: usize) -> usize {
    let line = start(text, line)..end(text, line);
    text[line.clone()].char_indices().nth(column).map_or(line.end, |(i, _)| line.start + i)
}

/// The beginning of a line, counted from 0, or of the last one.
pub fn line(text: &str, n: usize) -> usize {
    match n {
        0 => 0,
        n => text.match_indices('\n').nth(n - 1).map_or_else(|| start(text, text.len()), |(i, _)| i + 1),
    }
}

pub fn number(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count()
}

fn char_at(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

/// Letters of the same kind make a word.
fn kind(c: char, big: bool) -> u8 {
    match c {
        c if c.is_whitespace() => 0,
        c if big || c.is_alphanumeric() || c == '_' => 2,
        _ => 1,
    }
}

fn kind_at(text: &str, at: usize, big: bool) -> u8 {
    char_at(text, at).map_or(0, |c| kind(c, big))
}

fn is_empty_line(text: &str, at: usize) -> bool {
    char_at(text, at) == Some('\n') && start(text, at) == at
}

pub fn word(text: &str, mut at: usize, big: bool) -> usize {
    let own = kind_at(text, at, big);
    if own != 0 {
        while at < text.len() && kind_at(text, at, big) == own {
            at = next(text, at);
        }
    } else if is_empty_line(text, at) {
        at = next(text, at);
    }
    while at < text.len() && kind_at(text, at, big) == 0 && !is_empty_line(text, at) {
        at = next(text, at);
    }
    at
}

pub fn word_end(text: &str, mut at: usize, big: bool) -> usize {
    at = next(text, at);
    while at < text.len() && kind_at(text, at, big) == 0 {
        at = next(text, at);
    }
    let own = kind_at(text, at, big);
    while next(text, at) < text.len() && kind_at(text, next(text, at), big) == own && own != 0 {
        at = next(text, at);
    }
    if at >= text.len() { previous(text, text.len()) } else { at }
}

pub fn back(text: &str, mut at: usize, big: bool) -> usize {
    at = previous(text, at);
    while at > 0 && kind_at(text, at, big) == 0 && !is_empty_line(text, at) {
        at = previous(text, at);
    }
    let own = kind_at(text, at, big);
    while at > 0 && own != 0 && kind_at(text, previous(text, at), big) == own {
        at = previous(text, at);
    }
    at
}

pub fn back_end(text: &str, mut at: usize, big: bool) -> usize {
    let own = kind_at(text, at, big);
    while at > 0 && own != 0 && kind_at(text, at, big) == own {
        at = previous(text, at);
    }
    while at > 0 && kind_at(text, at, big) == 0 && !is_empty_line(text, at) {
        at = previous(text, at);
    }
    at
}

/// The empty line after or before a paragraph.
pub fn paragraph(text: &str, mut at: usize, down: bool) -> usize {
    let blank = |at: usize| start(text, at) == end(text, at);
    let mut seen = !blank(at);
    loop {
        at = if down {
            match end(text, at) {
                e if e == text.len() => return e,
                e => e + 1,
            }
        } else {
            match start(text, at) {
                0 => return 0,
                s => start(text, s - 1),
            }
        };
        if !blank(at) {
            seen = true;
        } else if seen {
            return at;
        }
    }
}

/// Where the sentences of a text begin.
fn sentences(text: &str) -> Vec<usize> {
    let mut all = vec![0];
    let mut ended = false;
    let mut before = '\n';
    for (i, c) in text.char_indices() {
        if c == '\n' && before == '\n' {
            // An empty line is one of its own.
            all.push(i);
            ended = true;
        } else if !c.is_whitespace() && (ended && before.is_whitespace()) {
            all.push(i);
            ended = false;
        } else if matches!(c, '.' | '!' | '?') {
            ended = true;
        } else if !c.is_whitespace() && !matches!(c, ')' | ']' | '"' | '\'' | '*' | '_') {
            ended = false;
        }
        before = c;
    }
    all.dedup();
    all
}

pub fn sentence(text: &str, at: usize, down: bool) -> usize {
    let all = sentences(text);
    if down { all.into_iter().find(|s| *s > at).unwrap_or(text.len()) } else { all.into_iter().rev().find(|s| *s < at).unwrap_or(0) }
}

pub fn find(text: &str, at: usize, c: char, till: bool, back: bool, count: usize) -> Option<usize> {
    let line = start(text, at)..end(text, at);
    if back {
        let found = text[line.start..at].char_indices().rev().filter(|x| x.1 == c).nth(count - 1)?.0 + line.start;
        return Some(if till { next(text, found) } else { found });
    }
    let from = next(text, at).min(line.end);
    let found = text[from..line.end].char_indices().filter(|x| x.1 == c).nth(count - 1)?.0 + from;
    Some(if till { previous(text, found) } else { found })
}

const PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];

/// The other one of a pair of brackets, starting with the next bracket in the line.
pub fn matching(text: &str, at: usize) -> Option<usize> {
    let (from, c) = text[at..end(text, at)].char_indices().find(|(_, c)| "()[]{}".contains(*c)).map(|(i, c)| (at + i, c))?;
    let (open, close) = *PAIRS.iter().find(|p| p.0 == c || p.1 == c)?;
    if c == open { closing(text, next(text, from), open, close) } else { opening(text, from, open, close) }
}

fn closing(text: &str, from: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    text[from..].char_indices().find(|(_, c)| {
        depth += i32::from(*c == open) - i32::from(*c == close);
        depth < 0
    }).map(|(i, _)| from + i)
}

fn opening(text: &str, before: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    text[..before].char_indices().rev().find(|(_, c)| {
        depth += i32::from(*c == close) - i32::from(*c == open);
        depth < 0
    }).map(|(i, _)| i)
}

/// What `iw`, `a(` and so on stand for, and whether these are whole lines.
pub fn object(text: &str, at: usize, name: char, around: bool, count: usize) -> Option<(Range<usize>, bool)> {
    let chars = |r: Range<usize>| Some((r, false));
    match name {
        'w' | 'W' => {
            let big = name == 'W';
            let own = kind_at(text, at, big);
            let line = start(text, at)..end(text, at);
            let (mut from, mut to) = (at, at);
            while from > line.start && kind_at(text, previous(text, from), big) == own {
                from = previous(text, from);
            }
            let run = |mut to: usize| {
                let own = kind_at(text, to, big);
                while to < line.end && kind_at(text, to, big) == own {
                    to = next(text, to);
                }
                to
            };
            for _ in 0..count {
                to = run(to);
                if around {
                    to = run(to);
                }
            }
            // Without a space after it, the one before goes.
            if around && own != 0 && kind_at(text, previous(text, to), big) != 0 {
                while from > line.start && kind_at(text, previous(text, from), big) == 0 {
                    from = previous(text, from);
                }
            }
            chars(from..to)
        }
        's' => {
            let all = sentences(text);
            let i = all.iter().rposition(|s| *s <= at)?;
            let to = all.get(i + count).copied().unwrap_or(text.len());
            let whole = &text[all[i]..to];
            chars(all[i]..if around { to } else { all[i] + whole.trim_end().len() })
        }
        'p' => {
            let blank = |at: usize| text[start(text, at)..end(text, at)].trim().is_empty();
            let mut from = start(text, at);
            let own = blank(at);
            while from > 0 && blank(from - 1) == own {
                from = start(text, from - 1);
            }
            let mut to = at;
            let run = |mut to: usize| {
                let own = blank(to);
                loop {
                    let e = end(text, to);
                    if e == text.len() || blank(e + 1) != own {
                        return e;
                    }
                    to = e + 1;
                }
            };
            for n in 0..if around { count * 2 } else { count } {
                if n > 0 && to < text.len() {
                    to += 1;
                }
                to = run(to);
            }
            Some((from..to, true))
        }
        '"' | '\'' | '`' | '*' | '_' | '$' | '=' | '~' | '|' => {
            let line = start(text, at)..end(text, at);
            // Markdown doubles some of them.
            let double = matches!(name, '=' | '~') || name == '*' && text[line.clone()].contains("**") && {
                let near = &text[line.clone()];
                near[..at - line.start].matches("**").count() % 2 == 1 || near[at - line.start..].starts_with("**")
            };
            let mark = if double { format!("{name}{name}") } else { name.to_string() };
            let places: Vec<usize> = text[line.clone()].match_indices(&mark).map(|(i, _)| line.start + i).filter(|i| *i == 0 || text.as_bytes()[i - 1] != b'\\').collect();
            let pairs = || places.chunks_exact(2).map(|p| (p[0], p[1]));
            let (from, to) = pairs().find(|(a, b)| *a <= at && at < b + mark.len()).or_else(|| pairs().find(|(a, _)| *a > at))?;
            if around {
                let mut to = to + mark.len();
                while to < line.end && kind_at(text, to, false) == 0 {
                    to = next(text, to);
                }
                chars(from..to)
            } else {
                chars(from + mark.len()..to)
            }
        }
        't' => {
            // The tags around the cursor, from the inside.
            let mut open: Vec<(String, Range<usize>)> = Vec::new();
            let mut found = Vec::new();
            let mut i = 0;
            while let Some(a) = text[i..].find('<').map(|n| i + n) {
                let Some(b) = text[a..].find('>').map(|n| a + n + 1) else { break };
                let inside = &text[a + 1..b - 1];
                let name = |s: &str| s.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default().to_owned();
                if let Some(rest) = inside.strip_prefix('/') {
                    if let Some(n) = open.iter().rposition(|o| o.0 == name(rest)) {
                        let (_, tag) = open.drain(n..).next().unwrap();
                        if tag.start <= at && at < b {
                            found.push(if around { tag.start..b } else { tag.end..a });
                        }
                    }
                } else if inside.starts_with(char::is_alphabetic) && !inside.ends_with('/') {
                    open.push((name(inside), a..b));
                }
                i = b;
            }
            chars(found.into_iter().nth(count - 1)?)
        }
        _ => {
            let (open, close) = match name {
                'b' => ('(', ')'),
                'B' => ('{', '}'),
                c => *PAIRS.iter().find(|p| p.0 == c || p.1 == c)?,
            };
            let mut from = if char_at(text, at) == Some(open) { Some(at) } else { opening(text, at, open, close) };
            for _ in 1..count {
                from = from.and_then(|f| opening(text, f, open, close));
            }
            // Else the next one in the line.
            let from = from.or_else(|| text[at..end(text, at)].find(open).map(|i| at + i))?;
            let to = closing(text, next(text, from), open, close)?;
            chars(if around { from..next(text, to) } else { next(text, from)..to })
        }
    }
}

/// How the next line of a list or quote begins.
pub fn lead(line: &str, by: u64) -> String {
    let space = &line[..line.len() - line.trim_start().len()];
    let quote = line.trim_start().len() - line.trim_start().trim_start_matches(['>', ' ']).len();
    if line.trim_start().starts_with('>') {
        return line[..space.len() + quote].to_owned();
    }
    let marker = list_marker(line);
    if marker.is_empty() {
        return space.to_owned();
    }
    let after = &line[marker.end..];
    let task = if after.starts_with('[') && after.get(2..4) == Some("] ") { "[ ] " } else { "" };
    format!("{}{}{task}", &line[..marker.start], after_number(&line[marker], by))
}

/// A list's number and the one that comes `by` later.
fn after_number(marker: &str, by: u64) -> String {
    let digits = marker.bytes().take_while(u8::is_ascii_digit).count();
    marker[..digits].parse::<u64>().map_or(marker.to_owned(), |n| format!("{}{}", n + by, &marker[digits..]))
}
