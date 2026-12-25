//! Properties: the values in a note's front matter.

use crate::parse::frontmatter;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub value: Value,
    /// The whole lines it takes up in the note.
    pub range: Range<usize>,
}

/// The properties of a note. One that is not valid YAML is kept as the text it is written as.
pub fn fields(src: &str) -> Vec<Field> {
    let Some((yaml, end)) = frontmatter(src) else { return Vec::new() };
    let start = yaml.as_ptr() as usize - src.as_ptr() as usize;
    debug_assert!(start + yaml.len() <= end);
    let mut out: Vec<Field> = Vec::new();
    let mut at = start;
    // Where the value of the last field begins, and whether it goes on in more lines.
    let mut value = 0;
    for line in yaml.split_inclusive('\n') {
        let from = at;
        at += line.len();
        let text = line.trim();
        let nested = line.starts_with([' ', '\t', '#']) || text.is_empty() || text == "-" || text.starts_with("- ");
        if !nested && let Some((name, rest)) = split(line) {
            if let Some(last) = out.last_mut() {
                last.value = read(&src[value..last.range.end]);
            }
            value = from + (line.len() - rest.len());
            out.push(Field { name: scalar_text(name.trim()).into_owned(), value: Value::Null, range: from..at });
        } else if let Some(last) = out.last_mut() {
            // Empty lines and comments belong to a field only if more of it follows.
            if !(text.is_empty() || line.starts_with('#')) {
                last.range.end = at;
            }
        }
    }
    if let Some(last) = out.last_mut() {
        last.value = read(&src[value..last.range.end]);
    }
    out
}

/// Splits `name: value`, where the name can be quoted.
fn split(line: &str) -> Option<(&str, &str)> {
    let skip = match line.as_bytes()[0] {
        q @ (b'"' | b'\'') => line[1..].find(q as char)? + 2,
        _ => 0,
    };
    let mut from = skip;
    loop {
        let colon = from + line[from..].find(':')?;
        let rest = &line[colon + 1..];
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some((&line[..colon], rest));
        }
        from = colon + 1;
    }
}

fn read(yaml: &str) -> Value {
    let text = yaml.trim();
    simple(text).unwrap_or_else(|| parse_yaml(yaml).map_or_else(|_| Value::Text(text.to_owned()), Value::from))
}

/// Reads any YAML.
pub(crate) fn parse_yaml(yaml: &str) -> Result<serde_json::Value, String> {
    serde_saphyr::from_str(yaml).map_err(|e| e.to_string().lines().next().unwrap_or_default().to_owned())
}

impl From<serde_json::Value> for Value {
    fn from(v: serde_json::Value) -> Value {
        use serde_json::Value as Json;
        match v {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(b),
            Json::Number(n) => Value::Number(n.as_f64().unwrap_or(f64::NAN)),
            Json::String(s) => Value::Text(s),
            Json::Array(a) => Value::List(a.into_iter().map(Value::from).collect()),
            Json::Object(o) => Value::Map(o.into_iter().map(|(k, v)| (k, v.into())).collect()),
        }
    }
}

/// Reads what almost every note has, which is much faster than reading any YAML.
fn simple(text: &str) -> Option<Value> {
    if text.starts_with("- ") || text == "-" {
        // A deeper level or a second line would need more care.
        return text.lines().map(|l| {
            let item = l.trim().strip_prefix('-')?;
            if item.trim_start().starts_with("- ") || split(item.trim_start().get(..).filter(|s| !s.is_empty()).unwrap_or(" ")).is_some() {
                return None;
            }
            scalar(item.trim())
        }).collect::<Option<_>>().map(Value::List);
    }
    if text.contains('\n') {
        return None;
    }
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        if inner.contains(['[', '{', '"', '\'', '#', ':']) {
            return None;
        }
        return inner.split(',').map(str::trim).filter(|i| !i.is_empty()).map(scalar).collect::<Option<_>>().map(Value::List);
    }
    scalar(text)
}

fn scalar(text: &str) -> Option<Value> {
    let Some(first) = text.chars().next() else { return Some(Value::Null) };
    if let '"' | '\'' = first {
        let inner = text[1..].strip_suffix(first)?;
        return (!inner.contains(['\\', first])).then(|| Value::Text(inner.to_owned()));
    }
    if "[]{}&*!|>%@`#,?".contains(first) || text.contains(" #") || text.contains(": ") || text.ends_with(':') {
        return None;
    }
    Some(match text {
        "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        _ => number(text).map_or_else(|| Value::Text(text.to_owned()), Value::Number),
    })
}

fn number(text: &str) -> Option<f64> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    (digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') && !digits.contains(['x', 'o', '_', 'n', 'i'])).then(|| text.parse().ok())?
}

fn scalar_text(text: &str) -> Cow<'_, str> {
    match scalar(text) {
        Some(Value::Text(t)) if t != text => Cow::Owned(t),
        _ => Cow::Borrowed(text),
    }
}

impl Value {
    /// As a person would write it.
    pub fn text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            Value::Text(t) => t.clone(),
            Value::List(all) => all.iter().map(Value::text).collect::<Vec<_>>().join(", "),
            Value::Map(all) => all.iter().map(|(k, v)| format!("{k}: {}", v.text())).collect::<Vec<_>>().join(", "),
        }
    }

    /// Whether `with_field` can write it.
    pub fn is_simple(&self) -> bool {
        match self {
            Value::Map(_) => false,
            Value::List(all) => all.iter().all(|v| !matches!(v, Value::Map(_) | Value::List(_))),
            _ => true,
        }
    }

    /// What someone typed for a property that had another value before.
    pub fn typed(text: &str, before: &Value) -> Value {
        match before {
            Value::List(_) => Value::List(text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| Value::typed(t, &Value::Null)).collect()),
            _ if text.trim().is_empty() => Value::Null,
            // What was text stays text, even if it looks like a number now.
            Value::Text(_) => Value::Text(text.to_owned()),
            _ => match scalar(text.trim()) {
                Some(Value::Text(_)) | None => Value::Text(text.to_owned()),
                Some(v) => v,
            },
        }
    }

    fn yaml(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Text(t) if scalar(t) == Some(Value::Text(t.clone())) && t.trim() == t && !t.contains(char::is_control) && !t.starts_with("- ") && t != "-" => t.clone(),
            // JSON strings are YAML too.
            Value::Text(t) => serde_json::Value::from(t.as_str()).to_string(),
            v => v.text(),
        }
    }
}

/// The edit that sets a property, adds it if it is new, or takes it away.
pub fn field_edit(src: &str, name: &str, value: Option<&Value>) -> (Range<usize>, String) {
    let known = fields(src).into_iter().find(|f| f.name == name);
    let Some(value) = value else {
        return (known.map_or(0..0, |f| f.range), String::new());
    };
    let mut line = format!("{}:", Value::Text(name.to_owned()).yaml());
    match value {
        Value::List(all) if all.is_empty() => line.push_str(" []\n"),
        Value::List(all) => {
            line.push('\n');
            for item in all {
                line.push_str(&format!("  - {}\n", item.yaml()));
            }
        }
        Value::Null => line.push('\n'),
        v => line.push_str(&format!(" {}\n", v.yaml())),
    }
    match (known, frontmatter(src)) {
        (Some(f), _) => (f.range, line),
        (None, Some((yaml, _))) => {
            let end = yaml.as_ptr() as usize - src.as_ptr() as usize + yaml.len();
            (end..end, line)
        }
        (None, None) => (0..0, format!("---\n{line}---\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(src: &str, name: &str, value: Option<Value>) -> String {
        let (range, text) = field_edit(src, name, value.as_ref());
        let mut out = src.to_owned();
        out.replace_range(range, &text);
        out
    }

    #[test]
    fn values_have_types() {
        let src = "---\na: 1.5\nb: true\nc: \"5\"\nd: [x, 2]\ne:\n  - one\n  - \"[[Two]]\"\nf:\ng: 2024-01-02\nh: {k: [1]}\ni: |\n  l1\n  l2\n# note\n\"j k\": http://x.y\nl: \"a \\\"b\\\"\"\nm: [\"a, b\", c]\nn: oops: [\n---\nbody";
        let text = |s: &str| Value::Text(s.into());
        let want = [
            ("a", Value::Number(1.5)), ("b", Value::Bool(true)), ("c", text("5")), ("d", Value::List(vec![text("x"), Value::Number(2.0)])),
            ("e", Value::List(vec![text("one"), text("[[Two]]")])), ("f", Value::Null), ("g", text("2024-01-02")),
            ("h", Value::Map(vec![("k".into(), Value::List(vec![Value::Number(1.0)]))])), ("i", text("l1\nl2\n")), ("j k", text("http://x.y")),
            ("l", text("a \"b\"")), ("m", Value::List(vec![text("a, b"), text("c")])), ("n", text("oops: [")),
        ];
        let found = fields(src);
        assert_eq!(found.iter().map(|f| (f.name.as_str(), f.value.clone())).collect::<Vec<_>>(), want);
        assert_eq!(&src[found[4].range.clone()], "e:\n  - one\n  - \"[[Two]]\"\n");
        for odd in ["---\n---", "---\n:\n---\n", "---\n- a\n---\n", "---\n\"a\n---\n", "---\né: ü\n---\n", "---\na: -\nb: - x\n---\n"] {
            fields(odd);
        }
    }

    #[test]
    fn typed_values_keep_their_kind() {
        let text = |s: &str| Value::Text(s.into());
        for (typed, before, want) in [
            ("5", Value::Number(1.0), Value::Number(5.0)), ("5", text("a"), text("5")), ("", text("a"), Value::Null), ("x: y", Value::Null, text("x: y")),
            ("a, 2,", Value::List(vec![]), Value::List(vec![text("a"), Value::Number(2.0)])), ("", Value::List(vec![]), Value::List(vec![])), ("true", Value::Null, Value::Bool(true)),
        ] {
            assert_eq!(Value::typed(typed, &before), want, "{typed}");
        }
    }

    /// The quick way must agree with the YAML library.
    #[test]
    fn quick_values_are_right() {
        for v in ["1", "-1.5", "1e3", "abc", "a b", "'q'", "\"q\"", "true", "null", "~", "[a, b]", "- a\n- b", "2024-01-01", "a:b", ".5", "- 1\n- true", "007", "1.2.3", "12:30", "+1", "-", "a-b", "é"] {
            if let Some(quick) = simple(v) {
                assert_eq!(quick, parse_yaml(v).unwrap().into(), "{v}");
            }
        }
    }

    #[test]
    fn edits_touch_one_property() {
        let src = "---\na: 1 \n# keep\nb:\n  - x\nc: {z: 1}\n---\nText\n";
        assert_eq!(set(src, "a", Some(Value::Number(2.0))), src.replace("a: 1 ", "a: 2"));
        assert_eq!(set(src, "b", None), src.replace("b:\n  - x\n", ""));
        assert_eq!(set(src, "new", Some(Value::Bool(true))), src.replace("---\nText", "new: true\n---\nText"));
        assert_eq!(set("Text", "a", Some(Value::Null)), "---\na:\n---\nText");
        for value in ["", "5", "true", "a: b", "[[x]]", "#t", "l1\nl2", "- a", "-", " a ", "\"", "'x", "null", "a #b", "é", "2024-01-01", "@x", "x:", "\t"] {
            let value = Value::Text(value.into());
            for v in [value.clone(), Value::List(vec![value.clone(), Value::Number(3.0)])] {
                let new = set(src, "b", Some(v.clone()));
                assert_eq!(fields(&new).iter().find(|f| f.name == "b").unwrap().value, v, "{new}");
                assert_eq!(fields(&new).len(), 3);
            }
        }
    }
}
