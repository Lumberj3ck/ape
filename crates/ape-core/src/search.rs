use crate::index::{Entry, Index};
use crate::parse::Note;
use crate::props::Value;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use regex::{Regex, RegexBuilder};
use std::ops::Range;
use std::{fs, path::Path};

pub struct SearchResult {
    pub entry: usize,
    pub hits: Vec<Hit>,
}

pub struct Hit {
    /// Byte offset of the match in the file.
    pub offset: usize,
    /// The matching line, trimmed and shortened around the match.
    pub text: String,
}

const MAX_HITS_PER_NOTE: usize = 5;

/// Searches in notes and canvases, in the language described at `Query`.
pub fn search(root: &Path, index: &Index, query: &str) -> Vec<SearchResult> {
    let Some(query) = Query::parse(query) else { return Vec::new() };
    index
        .entries
        .par_iter()
        .enumerate()
        .filter_map(|(entry, e)| {
            let readable = e.note.is_some() || e.path.ends_with(".canvas");
            if !readable && !query.finds_names() {
                return None;
            }
            let bytes = if readable { fs::read(root.join(&e.path)).ok()? } else { Vec::new() };
            let text = String::from_utf8_lossy(&bytes);
            let mut offsets = Vec::new();
            if !query.matches(e, &text, &Place::Everything, &mut offsets) {
                return None;
            }
            offsets.sort_unstable();
            let mut hits: Vec<Hit> = Vec::new();
            let mut line_end = 0;
            for offset in offsets {
                if hits.len() == MAX_HITS_PER_NOTE {
                    break;
                }
                if !hits.is_empty() && offset < line_end {
                    continue;
                }
                line_end = text[offset..].find('\n').map_or(text.len(), |n| offset + n);
                hits.push(Hit { offset, text: snippet(&text, offset, line_end) });
            }
            // Found by its name or properties alone.
            if hits.is_empty() {
                hits.push(Hit { offset: 0, text: String::new() });
            }
            Some(SearchResult { entry, hits })
        })
        .collect()
}

/// `word "a phrase" /regex/ -not (a OR b) file: path: content: tag: line: block: section: task:
/// task-todo: task-done: match-case: ignore-case: [property] [property:value]`
enum Query {
    All(Vec<Query>),
    Any(Vec<Query>),
    Not(Box<Query>),
    Text(Regex),
    In(Scope, Box<Query>),
    Tag(String),
    Property(Box<Query>, Option<Box<Query>>),
    /// A property without a value.
    Null,
    Compare(bool, f64),
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    File,
    Path,
    Content,
    Line,
    Block,
    Section,
    Task,
    Todo,
    Done,
}

/// What words are looked for in.
enum Place<'a> {
    Everything,
    Part(Range<usize>),
    Name(&'a str),
    Value(&'a Value),
}

/// How deep parentheses can go.
const DEPTH: usize = 50;

impl Query {
    fn parse(text: &str) -> Option<Query> {
        let mut parser = Parser { rest: text, exact: false, depth: 0 };
        let mut all = Vec::new();
        loop {
            all.extend(parser.any());
            // What is left begins with a bracket that nothing opened.
            match parser.rest.chars().next() {
                Some(c) => parser.rest = &parser.rest[c.len_utf8()..],
                None => break,
            }
        }
        (!all.is_empty()).then_some(Query::All(all))
    }

    /// Whether files that hold no text can match.
    fn finds_names(&self) -> bool {
        match self {
            Query::All(all) => all.iter().any(Query::finds_names) && all.iter().all(|q| q.finds_names() || matches!(q, Query::Not(_))),
            Query::Any(all) => all.iter().any(Query::finds_names),
            Query::In(scope, _) => matches!(scope, Scope::File | Scope::Path),
            _ => false,
        }
    }

    fn matches(&self, e: &Entry, text: &str, place: &Place, hits: &mut Vec<usize>) -> bool {
        let note = e.note.as_ref();
        match self {
            Query::All(all) => all.iter().all(|q| q.matches(e, text, place, hits)),
            // Every part is tried, so that all of them are shown.
            Query::Any(all) => all.iter().fold(false, |ok, q| q.matches(e, text, place, hits) || ok),
            Query::Not(q) => !q.matches(e, text, place, &mut Vec::new()),
            Query::Text(r) => {
                let mut find = |range: Range<usize>| {
                    let before = hits.len();
                    hits.extend(r.find_iter(&text[range.clone()]).take(MAX_HITS_PER_NOTE).map(|m| range.start + m.start()));
                    hits.len() > before
                };
                match place {
                    Place::Everything => find(0..text.len()) || r.is_match(&e.path),
                    Place::Part(range) => find(range.clone()),
                    Place::Name(name) => r.is_match(name),
                    Place::Value(Value::List(all)) => all.iter().any(|v| r.is_match(&v.text())),
                    Place::Value(v) => r.is_match(&v.text()),
                }
            }
            Query::Tag(tag) => note.is_some_and(|n| n.tags.iter().any(|t| tag_within(t, tag))),
            Query::Property(name, value) => note.is_some_and(|n| {
                n.properties.iter().any(|(k, v)| {
                    name.matches(e, text, &Place::Name(k), &mut Vec::new()) && value.as_ref().is_none_or(|q| q.matches(e, text, &Place::Value(v), &mut Vec::new()))
                })
            }),
            Query::Null => matches!(place, Place::Value(Value::Null)),
            Query::Compare(less, than) => match place {
                Place::Value(Value::Number(n)) => if *less { n < than } else { n > than },
                _ => false,
            },
            Query::In(Scope::File, q) => q.matches(e, text, &Place::Name(e.path.rsplit('/').next().unwrap_or(&e.path)), hits),
            Query::In(Scope::Path, q) => q.matches(e, text, &Place::Name(&e.path), hits),
            Query::In(Scope::Content, q) => q.matches(e, text, &Place::Part(0..text.len()), hits),
            Query::In(scope, q) => {
                let whole = match place {
                    Place::Part(range) => range.clone(),
                    _ => 0..text.len(),
                };
                let mut found = false;
                for part in parts(*scope, note, text, whole) {
                    let mut here = Vec::new();
                    if q.matches(e, text, &Place::Part(part), &mut here) {
                        found = true;
                        hits.append(&mut here);
                    }
                }
                found
            }
        }
    }
}

/// Whether a tag is the one asked for, or inside of it.
pub(crate) fn tag_within(tag: &str, wanted: &str) -> bool {
    let (tag, wanted) = (tag.to_lowercase(), wanted.to_lowercase());
    tag.strip_prefix(&wanted).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn parts(scope: Scope, note: Option<&Note>, text: &str, whole: Range<usize>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    if scope == Scope::Section {
        let headings = note.iter().flat_map(|n| &n.headings).map(|h| h.offset as usize).filter(|o| whole.contains(o));
        let mut start = whole.start;
        for next in headings.chain([whole.end]) {
            out.push(start..next);
            start = next;
        }
        return out;
    }
    let mut at = whole.start;
    let mut joined = false;
    for line in text[whole].split_inclusive('\n') {
        let range = at..at + line.len();
        at = range.end;
        if scope == Scope::Block {
            let empty = line.trim().is_empty();
            match out.last_mut() {
                Some(last) if joined && !empty => last.end = range.end,
                _ if !empty => out.push(range),
                _ => {}
            }
            joined = !empty;
            continue;
        }
        let task = || {
            let item = line.trim_start().trim_start_matches(|c: char| c.is_ascii_digit() || ">-*+.) ".contains(c));
            let mut inner = item.strip_prefix('[')?.chars();
            let state = inner.next()?;
            inner.as_str().starts_with("] ").then_some(state != ' ')
        };
        if match scope {
            Scope::Task => task().is_some(),
            Scope::Todo => task() == Some(false),
            Scope::Done => task() == Some(true),
            _ => true,
        } {
            out.push(range);
        }
    }
    out
}

struct Parser<'a> {
    rest: &'a str,
    exact: bool,
    depth: usize,
}

impl Parser<'_> {
    fn any(&mut self) -> Option<Query> {
        let mut out = Vec::new();
        let mut all = Vec::new();
        self.depth += 1;
        loop {
            self.rest = self.rest.trim_start();
            if self.rest.is_empty() || self.rest.starts_with([')', ']']) || self.depth > DEPTH {
                break;
            }
            if let Some(rest) = self.rest.strip_prefix("OR").filter(|r| r.is_empty() || r.starts_with(|c: char| c.is_whitespace() || c == '(')) {
                self.rest = rest;
                if !all.is_empty() {
                    out.push(Query::All(std::mem::take(&mut all)));
                }
                continue;
            }
            all.extend(self.one());
        }
        self.depth -= 1;
        if !all.is_empty() {
            out.push(Query::All(all));
        }
        if out.len() > 1 { Some(Query::Any(out)) } else { out.pop() }
    }

    fn take(&mut self, c: char) -> bool {
        self.rest.strip_prefix(c).map(|r| self.rest = r).is_some()
    }

    fn one(&mut self) -> Option<Query> {
        if self.depth > DEPTH {
            self.rest = "";
            return None;
        }
        self.depth += 1;
        let one = self.term();
        self.depth -= 1;
        one
    }

    fn term(&mut self) -> Option<Query> {
        if self.rest.starts_with('-') && !self.rest[1..].starts_with(|c: char| c.is_whitespace() || c == '-') && self.rest.len() > 1 {
            self.take('-');
            return self.one().map(|q| Query::Not(Box::new(q)));
        }
        if self.take('(') {
            let inner = self.any();
            self.take(')');
            return inner;
        }
        if self.take('[') {
            let name = self.word("\":]")?;
            self.rest = self.rest.trim_start();
            let value = if self.take(':') { self.value() } else { None };
            self.take(']');
            return Some(Query::Property(Box::new(whole(name)), value.map(Box::new)));
        }
        const FIELDS: [(&str, Scope); 9] = [
            ("file:", Scope::File), ("path:", Scope::Path), ("content:", Scope::Content), ("line:", Scope::Line), ("block:", Scope::Block),
            ("section:", Scope::Section), ("task-todo:", Scope::Todo), ("task-done:", Scope::Done), ("task:", Scope::Task),
        ];
        for (name, scope) in FIELDS {
            if let Some(rest) = self.rest.strip_prefix(name) {
                self.rest = rest.trim_start();
                // `task:""` means any task.
                let inner = if self.rest.starts_with("\"\"") { self.rest = &self.rest[2..]; None } else { self.one() };
                return Some(Query::In(scope, Box::new(inner.unwrap_or(Query::All(Vec::new())))));
            }
        }
        for (name, exact) in [("match-case:", true), ("ignore-case:", false)] {
            if let Some(rest) = self.rest.strip_prefix(name) {
                let old = std::mem::replace(&mut self.exact, exact);
                self.rest = rest.trim_start();
                let inner = self.one();
                self.exact = old;
                return inner;
            }
        }
        if let Some(rest) = self.rest.strip_prefix("tag:") {
            self.rest = rest.trim_start();
            let tag = self.word(" )")?;
            let tag = tag.trim_start_matches('#').trim_end_matches('/').to_owned();
            return (!tag.is_empty()).then_some(Query::Tag(tag));
        }
        if self.rest.starts_with('/') && let Some(end) = closing(&self.rest[1..], '/').filter(|end| *end > 0) {
            let source = &self.rest[1..1 + end];
            if let Ok(regex) = RegexBuilder::new(source).case_insensitive(!self.exact).multi_line(true).build() {
                self.rest = &self.rest[end + 2..];
                return Some(Query::Text(regex));
            }
        }
        let word = self.word(" )")?;
        (!word.is_empty()).then(|| self.text(&word)).flatten()
    }

    /// The value of a property, with everything up to the closing bracket.
    fn value(&mut self) -> Option<Query> {
        self.rest = self.rest.trim_start();
        let end = closing(self.rest, ']').unwrap_or(self.rest.len());
        let (inner, rest) = self.rest.split_at(end);
        self.rest = rest;
        let inner = inner.trim();
        if inner == "null" {
            return Some(Query::Null);
        }
        for (sign, less) in [('<', true), ('>', false)] {
            if let Some(n) = inner.strip_prefix(sign).and_then(|n| n.trim().parse().ok()) {
                return Some(Query::Compare(less, n));
            }
        }
        Parser { rest: inner, exact: self.exact, depth: self.depth }.any()
    }

    fn text(&self, words: &str) -> Option<Query> {
        RegexBuilder::new(&regex::escape(words)).case_insensitive(!self.exact).build().ok().map(Query::Text)
    }

    /// A word up to one of these characters or a space, or a phrase in quotes.
    fn word(&mut self, until: &str) -> Option<String> {
        if self.rest.starts_with('"') && let Some(end) = closing(&self.rest[1..], '"') {
            let word = self.rest[1..1 + end].replace("\\\"", "\"");
            self.rest = &self.rest[end + 2..];
            return Some(word);
        }
        let end = self.rest.find(|c: char| until.contains(c) || until.contains(' ') && c.is_whitespace()).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(word.trim().to_owned())
    }
}

/// Where a character is that no backslash stands before.
fn closing(text: &str, end: char) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find(|&(_, c)| {
        let found = c == end && !escaped;
        escaped = c == '\\' && !escaped;
        found
    }).map(|(i, _)| i)
}

/// The name of a property, which has to match completely.
fn whole(name: String) -> Query {
    let pattern = format!("^{}$", regex::escape(&name));
    Query::Text(RegexBuilder::new(&pattern).case_insensitive(true).build().expect("an escaped pattern is valid"))
}

fn snippet(text: &str, offset: usize, line_end: usize) -> String {
    let line_start = text[..offset].rfind('\n').map_or(0, |n| n + 1);
    let from = text[line_start..offset].char_indices().rev().nth(39).map_or(line_start, |(i, _)| line_start + i);
    let to = text[offset..line_end].char_indices().nth(120).map_or(line_end, |(i, _)| offset + i);
    let (pre, post) = (if from > line_start { "…" } else { "" }, if to < line_end { "…" } else { "" });
    format!("{pre}{}{post}", text[from..to].trim())
}

/// Where a text occurs, no matter the case.
pub fn find_all(text: &str, words: &str) -> Vec<Range<usize>> {
    if words.is_empty() {
        return Vec::new();
    }
    let regex = RegexBuilder::new(&regex::escape(words)).case_insensitive(true).build();
    regex.map_or(Vec::new(), |r| r.find_iter(text).map(|m| m.range()).collect())
}

/// Ranks notes and attachments by fuzzy match on path and aliases, best first.
pub fn fuzzy(index: &Index, query: &str, limit: usize) -> Vec<usize> {
    let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buf = Vec::new();
    let mut scored: Vec<(u32, usize)> = Vec::new();
    for (i, e) in index.entries.iter().enumerate() {
        let path = if e.note.is_some() { &e.path[..e.path.len() - 3] } else { &e.path };
        let aliases = e.note.iter().flat_map(|n| n.aliases.iter().map(String::as_str));
        let best = std::iter::once(path)
            .chain(aliases)
            .filter_map(|s| pattern.score(Utf32Str::new(s, &mut buf), &mut matcher))
            .max();
        if let Some(score) = best {
            scored.push((score, i));
        }
    }
    scored.sort_unstable_by_key(|&(score, i)| (std::cmp::Reverse(score), index.entries[i].path.len(), i));
    scored.truncate(limit);
    scored.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Index) {
        let d = tempfile::tempdir().unwrap();
        for (p, t) in [
            ("Rust notes.md", "Intro\nThe borrow CHECKER here\nchecker again"),
            ("Trip.md", "---\naliases: [Holiday]\n---\nüber checker\n"),
            ("Other.md", "nothing"),
        ] {
            fs::write(d.path().join(p), t).unwrap();
        }
        let i = Index::scan(d.path(), None).unwrap();
        (d, i)
    }

    #[test]
    fn full_text() {
        let (d, i) = setup();
        let r = search(d.path(), &i, "checker borrow");
        assert_eq!(r.len(), 1);
        assert_eq!(i.entries[r[0].entry].name(), "Rust notes");
        assert_eq!(r[0].hits.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["The borrow CHECKER here", "checker again"]);
        assert_eq!(search(d.path(), &i, "ÜBER").len(), 1);
        assert_eq!(search(d.path(), &i, "rust checker").len(), 1);
        assert!(search(d.path(), &i, "a.b*(").is_empty());
        assert!(search(d.path(), &i, "  ").is_empty());
    }

    #[test]
    fn operators() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("Work")).unwrap();
        for (p, t) in [
            ("Work/a.md", "---\nstatus: Draft\nrating: 4\nempty:\n---\n# One\nmix the flour #work/now\n\n# Two\nadd water\n- [ ] call Ann\n"),
            ("b.md", "---\nstatus: [Done, Old]\nrating: 2\n---\nmix\nflour Water\n- [x] call Bob\n\ncat 2022-07-01"),
            ("photo.jpg", ""),
            ("c.canvas", "{\"text\": \"water\"}"),
        ] {
            fs::write(d.path().join(p), t).unwrap();
        }
        let i = Index::scan(d.path(), None).unwrap();
        let find = |q: &str| search(d.path(), &i, q).iter().map(|r| i.entries[r.entry].name().chars().next().unwrap()).collect::<String>();
        for (query, want) in [
            ("mix flour", "ab"), ("\"mix the\"", "a"), ("mix -the", "b"), ("the OR cat", "ab"), ("mix (the OR cat) -bob", "a"), ("-(mix flour)", "c"),
            ("line:(mix flour)", "a"), ("block:(mix flour)", "ab"), ("section:(flour water)", "b"), ("water", "abc"), ("match-case:Water", "b"),
            ("task:call", "ab"), ("task-todo:call", "a"), ("task-done:call", "b"), ("task-todo:\"\"", "a"), ("tag:#work", "a"), ("tag:wor", ""), ("tag:now", ""),
            ("file:photo", "p"), ("file:.jpg", "p"), ("path:work", "a"), ("path:/^b/", "b"), ("content:work", "a"), ("/\\d{4}-\\d{2}/", "b"),
            ("[status]", "ab"), ("[status:draft]", "a"), ("[status:Draft OR Old]", "ab"), ("[rating:>3]", "a"), ("[rating:<3]", "b"), ("[empty:null]", "a"), ("[stat]", ""),
            ("-line:mix water", "c"), ("line:mix OR file:photo", "abp"),
        ] {
            assert_eq!(find(query), want, "{query}");
        }
        for odd in ["(", ")", "[", "]", "\"", "/", "-", "--", "file:", "[a:", "(((", "-(", "OR", "a OR", "OR OR b", "[:]", "task:", "tag:", "/[/", ") a", "\\", "é-ü", "match-case:"] {
            find(odd);
        }
        find(&"(".repeat(100_000));
        find(&"-".repeat(100_000));
        find(&"task:".repeat(100_000));
        assert_eq!(search(d.path(), &i, "file:photo")[0].hits.len(), 1);
    }

    #[test]
    fn long_lines_are_shortened_on_char_boundaries() {
        let text = format!("{}needle{}", "é".repeat(500), "ü".repeat(500));
        let at = text.find("needle").unwrap();
        let s = snippet(&text, at, text.len());
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("needle") && s.chars().count() < 170);
    }

    #[test]
    fn fuzzy_uses_names_and_aliases() {
        let (_d, i) = setup();
        let names = |q| fuzzy(&i, q, 10).into_iter().map(|n| i.entries[n].name()).collect::<Vec<_>>();
        assert_eq!(names("rsnt"), ["Rust notes"]);
        assert_eq!(names("holi"), ["Trip"]);
        assert_eq!(names("").len(), 3);
        assert!(names("zzzz").is_empty());
    }
}
