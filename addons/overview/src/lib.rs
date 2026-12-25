//! An example add-on: two commands, and a code block that lists notes.
//!
//! ````markdown
//! ```overview
//! #project
//! ```
//! ````

use vellum_addon::{Value, addon, json, notes};

addon!(run);

fn run(input: &Value) -> Result<Value, String> {
    if input["block"].is_string() {
        return Ok(json!({ "markdown": overview(input["text"].as_str().unwrap_or_default(), &notes()?) }));
    }
    let note = &input["note"];
    let text = note["text"].as_str().ok_or("Open a note first")?;
    match input["command"].as_str() {
        Some("sort") => {
            let at = |i: usize| note["selection"][i].as_u64().unwrap_or(0) as usize;
            let start = text[..at(0)].rfind('\n').map_or(0, |i| i + 1);
            let end = text[at(1)..].find('\n').map_or(text.len(), |i| at(1) + i);
            Ok(json!({ "insert": sorted(&text[start..end]), "range": [start, end] }))
        }
        Some("contents") => Ok(json!({ "insert": contents(text) })),
        _ => Err("There is no such command".into()),
    }
}

fn sorted(lines: &str) -> String {
    let mut lines: Vec<&str> = lines.lines().collect();
    lines.sort_by_cached_key(|l| l.to_lowercase());
    lines.join("\n")
}

fn contents(text: &str) -> String {
    let mut code = false;
    let mut out = String::new();
    for line in text.lines() {
        code ^= line.starts_with("```");
        let level = line.bytes().take_while(|&b| b == b'#').count();
        if code || !(1..=6).contains(&level) || line.as_bytes().get(level) != Some(&b' ') {
            continue;
        }
        let title = line[level..].trim();
        out += &format!("{}- [[#{title}]]\n", "  ".repeat(level - 1));
    }
    out
}

/// A table of the notes with one of the tags in `filter`, those with the most open tasks first.
fn overview(filter: &str, notes: &[Value]) -> String {
    let wanted: Vec<String> = filter.split_whitespace().map(|t| t.trim_start_matches('#').to_lowercase()).collect();
    let count = |n: &Value, key: &str| n[key].as_u64().unwrap_or(0);
    let mut rows: Vec<&Value> = notes
        .iter()
        .filter(|n| {
            let mut tags = n["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|t| t.trim_start_matches('#').to_lowercase());
            wanted.is_empty() || tags.any(|t| wanted.iter().any(|w| t == *w || t.strip_prefix(w.as_str()).is_some_and(|rest| rest.starts_with('/'))))
        })
        .collect();
    rows.sort_by_key(|n| (std::cmp::Reverse(count(n, "tasksOpen")), n["path"].as_str().unwrap_or_default().to_owned()));
    let mut out = String::from("| Note | Open | Done |\n|--|--:|--:|\n");
    for n in rows {
        let path = n["path"].as_str().unwrap_or_default();
        out += &format!("| [[{}]] | {} | {} |\n", path.strip_suffix(".md").unwrap_or(path), count(n, "tasksOpen"), count(n, "tasksDone"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let note = json!({ "text": "# T\nb\nA\nc", "selection": [4, 6] });
        assert_eq!(run(&json!({ "command": "sort", "note": note })).unwrap(), json!({ "insert": "A\nb", "range": [4, 7] }));
        assert_eq!(contents("# A\n```\n# no\n```\n## B c\n#tag"), "- [[#A]]\n  - [[#B c]]\n");
        let notes = [json!({ "path": "x.md", "tags": ["p/q"], "tasksOpen": 1 }), json!({ "path": "y.md", "tags": ["pq"], "tasksOpen": 2 })];
        assert_eq!(overview("#P", &notes), "| Note | Open | Done |\n|--|--:|--:|\n| [[x]] | 1 | 0 |\n");
        assert!(overview("", &notes).find("[[y]]") < overview("", &notes).find("[[x]]"));
        assert!(run(&json!({ "command": "sort" })).is_err());
    }
}
