//! Changes to how a note is written that do not change what it says.

use crate::index::Index;
use crate::ops::Renamed;
use crate::parse::{frontmatter, is_tag_char};
use crate::props::fields;
use crate::spans::spans;
use crate::store::{SaveError, load, save};
use std::io;
use std::ops::Range;
use std::path::Path;

/// Removes spaces at the ends of lines and needless empty lines, and puts an empty line around
/// headings. Code between fences, formulas and properties stay as they are.
pub fn tidy(text: &str) -> String {
    let body = frontmatter(text).map_or(0, |(_, end)| end);
    let mut out = String::with_capacity(text.len() + 16);
    let lines: Vec<&str> = text[body..].lines().collect();
    // What ends the block of code or the formula that the line is in.
    let mut inside: Option<String> = None;
    let mut heading = false;
    for (i, line) in lines.iter().enumerate() {
        // Also within quotes and lists.
        let content = line.trim_start_matches([' ', '\t', '>', '-', '*', '+']);
        if let Some(end) = &inside {
            let closes = if end == "$$" { content.contains("$$") } else { content.starts_with(end.as_str()) && content.trim().chars().all(|c| end.starts_with(c)) };
            if closes {
                inside = None;
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let empty = line.trim().is_empty();
        if empty {
            // One is written before the next line that says something.
            continue;
        }
        let gap = i > 0 && lines[i - 1].trim().is_empty();
        let hashes = line.bytes().take_while(|b| *b == b'#').count();
        let is_heading = (1..=6).contains(&hashes) && line[hashes..].starts_with([' ', '\t']);
        if !out.is_empty() && (gap || heading || is_heading) {
            out.push('\n');
        }
        heading = is_heading;
        let trimmed = line.trim_end_matches([' ', '\t']);
        out.push_str(trimmed);
        // Two spaces at the end of a line break it.
        let goes_on = lines.get(i + 1).is_some_and(|l| !l.trim().is_empty());
        if line[trimmed.len()..].starts_with("  ") && goes_on && !is_heading {
            out.push_str("  ");
        }
        out.push('\n');
        let marks = |c: char| content.chars().take_while(|x| *x == c).count();
        let fence = [('`', marks('`')), ('~', marks('~'))].into_iter().find(|(_, n)| *n >= 3);
        if let Some((c, n)) = fence && (c == '~' || !content[n..].contains('`')) {
            inside = Some(String::from(c).repeat(n));
        } else if content.matches("$$").count() % 2 == 1 {
            inside = Some("$$".into());
        }
    }
    // The properties keep the empty line after them, if there was one.
    let gap = body > 0 && lines.first().is_some_and(|l| l.trim().is_empty()) && !out.is_empty();
    format!("{}{}{out}", &text[..body], if gap { "\n" } else { "" })
}

/// The tag with `from` replaced, also where it is the beginning of a longer one: `a/b` with `a`.
fn renamed(tag: &str, from: &str, to: &str) -> Option<String> {
    let mut rest = tag.split('/');
    for part in from.split('/') {
        if rest.next()?.to_lowercase() != part.to_lowercase() {
            return None;
        }
    }
    Some(rest.fold(to.to_owned(), |all, part| format!("{all}/{part}")))
}

/// The text with a tag replaced, or nothing if it is not there.
fn retag(text: &str, from: &str, to: &str) -> Option<String> {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for field in fields(text).iter().filter(|f| ["tag", "tags"].contains(&f.name.to_lowercase().as_str())) {
        let mut at = field.range.start + text[field.range.clone()].find(':').map_or(0, |i| i + 1);
        let end = field.range.end;
        while at < end {
            let is_part = |c: char| !c.is_whitespace() && !",[]\"'#".contains(c);
            let Some(start) = text[at..end].find(is_part).map(|i| at + i) else { break };
            at = text[start..end].find(|c| !is_part(c)).map_or(end, |i| start + i);
            edits.extend(renamed(&text[start..at], from, to).map(|new| (start..at, new)));
        }
    }
    for span in spans(text).iter().filter(|s| s.style.tag) {
        if let Some(tag) = text[span.range.clone()].strip_prefix('#') {
            edits.extend(renamed(tag, from, to).map(|new| (span.range.start + 1..span.range.end, new)));
        }
    }
    let mut out = text.to_owned();
    for (range, new) in edits.iter().rev() {
        out.replace_range(range.clone(), new);
    }
    (out != text).then_some(out)
}

/// Gives a tag, and those below it, another name in every note.
pub fn rename_tag(root: &Path, index: &Index, from: &str, to: &str) -> io::Result<Renamed> {
    let to = to.trim().trim_start_matches('#');
    if to.split('/').any(str::is_empty) || !to.chars().all(is_tag_char) || to.chars().all(|c| c.is_ascii_digit()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a tag has letters, numbers, “-”, “_” and “/”, and no spaces"));
    }
    let mut report = Renamed::default();
    for entry in &index.entries {
        if !entry.note.as_ref().is_some_and(|n| n.tags.iter().any(|t| renamed(t, from, to).is_some())) {
            continue;
        }
        let file = root.join(&entry.path);
        let result = load(&file).map_err(SaveError::from).and_then(|(text, stamp)| match retag(&text, from, to) {
            Some(new) => save(&file, &new, Some(stamp)).map(|_| true),
            None => Ok(false),
        });
        match result {
            Ok(true) => report.updated.push(entry.path.clone()),
            Ok(false) => {}
            Err(e) => report.failed.push((entry.path.clone(), e.to_string())),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_become_tidy() {
        let check = |from: &str, to: &str| {
            assert_eq!(tidy(from), to);
            assert_eq!(tidy(to), to, "again");
        };
        check("", "");
        check("\n\n", "");
        check("a  \nb \n\n\n\nc  \n\n", "a  \nb\n\nc\n");
        check("# A\ntext\n## B  \n### C\n\n\n- x\n- y", "# A\n\ntext\n\n## B\n\n### C\n\n- x\n- y\n");
        check("#tag\nnext", "#tag\nnext\n");
        check("---\nx: 1  \n\n\n---\n\n\n# A", "---\nx: 1  \n\n\n---\n\n# A\n");
        check("---\nx: 1\n---\n# A", "---\nx: 1\n---\n# A\n");
        let code = "```sh\n# no heading  \n\n\n\nx\n```\n";
        check(code, code);
        check(&format!("a\n{code}b  "), &format!("a\n{code}b\n"));
        let quoted = "> ~~~~\n> ~~~\n> # x \n> ~~~~\n";
        check(quoted, quoted);
        let formula = "$$\na \n\n\nb\n$$\n";
        check(formula, formula);
        check("$$x$$\n\n\ny", "$$x$$\n\ny\n");
    }

    #[test]
    fn tags_are_renamed() {
        let is = |from: &str, to: &str| assert_eq!(retag(from, "a", "n/m").as_deref().unwrap_or(from), to);
        is("#a #A/b #ab x#a `#a` [[x#a]]", "#n/m #n/m/b #ab x#a `#a` [[x#a]]");
        is("---\ntags: [a, \"a/b\", b]\ntitle: a\n---\n#a", "---\ntags: [n/m, \"n/m/b\", b]\ntitle: a\n---\n#n/m");
        is("---\ntags:\n  - a\n  - a-b\nx: a\n---\n", "---\ntags:\n  - n/m\n  - a-b\nx: a\n---\n");
        is("```\n#a\n```\n", "```\n#a\n```\n");
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("x.md"), "#one/two #one").unwrap();
        let index = Index::scan(d.path(), None).unwrap();
        for bad in ["", "#", "a b", "a//b", "12", "a,b"] {
            assert!(rename_tag(d.path(), &index, "one", bad).is_err(), "{bad}");
        }
        assert_eq!(rename_tag(d.path(), &index, "one", "#new").unwrap().updated, ["x.md"]);
        assert_eq!(std::fs::read_to_string(d.path().join("x.md")).unwrap(), "#new/two #new");
    }
}
