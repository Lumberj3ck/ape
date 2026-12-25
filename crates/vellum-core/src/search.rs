use crate::index::Index;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use regex::RegexBuilder;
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

/// Case-insensitive full-text search. Every word must occur in the note or its path.
pub fn search(root: &Path, index: &Index, query: &str) -> Vec<SearchResult> {
    let words: Vec<_> = query
        .split_whitespace()
        .filter_map(|w| RegexBuilder::new(&regex::escape(w)).case_insensitive(true).build().ok())
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    index
        .entries
        .par_iter()
        .enumerate()
        .filter(|(_, e)| e.note.is_some())
        .filter_map(|(entry, e)| {
            let bytes = fs::read(root.join(&e.path)).ok()?;
            let text = String::from_utf8_lossy(&bytes);
            if !words.iter().all(|w| w.is_match(&text) || w.is_match(&e.path)) {
                return None;
            }
            let mut offsets: Vec<usize> = words
                .iter()
                .flat_map(|w| w.find_iter(&text).take(MAX_HITS_PER_NOTE).map(|m| m.start()))
                .collect();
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
            Some(SearchResult { entry, hits })
        })
        .collect()
}

fn snippet(text: &str, offset: usize, line_end: usize) -> String {
    let line_start = text[..offset].rfind('\n').map_or(0, |n| n + 1);
    let from = text[line_start..offset].char_indices().rev().nth(39).map_or(line_start, |(i, _)| line_start + i);
    let to = text[offset..line_end].char_indices().nth(120).map_or(line_end, |(i, _)| offset + i);
    let (pre, post) = (if from > line_start { "…" } else { "" }, if to < line_end { "…" } else { "" });
    format!("{pre}{}{post}", text[from..to].trim())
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
