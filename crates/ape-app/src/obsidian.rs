//! What Obsidian's settings say about a vault, so that it is the same in both.

use crate::commands::{COMMANDS, of_obsidian};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ape_core::{Index, LinkPath, Links};

#[derive(Clone, Debug, PartialEq)]
pub struct Obsidian {
    pub vim: bool,
    pub line_numbers: bool,
    /// Whether lines only end where Markdown says so.
    pub strict: bool,
    /// Whether text is only as wide as is easy to read.
    pub narrow: bool,
    pub live: bool,
    pub reading: bool,
    pub title: bool,
    pub links: Links,
    pub new_notes: NewNotes,
    /// What a step to the right is written as in a list.
    pub indent: String,
    /// Whether deleted files go to a folder in the vault.
    pub own_trash: bool,
    pub ignored: Ignored,
    /// As six hexadecimal digits.
    pub accent: Option<String>,
    /// Keys by Ape's names for the commands. Empty means none.
    pub keys: BTreeMap<String, String>,
    /// What kind of value each property has.
    pub types: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum NewNotes {
    #[default]
    Root,
    /// Next to the note that is open.
    Beside,
    Folder(String),
}

impl Default for Obsidian {
    fn default() -> Obsidian {
        Obsidian {
            vim: false,
            line_numbers: false,
            strict: false,
            narrow: true,
            live: true,
            reading: false,
            title: true,
            links: Links::default(),
            new_notes: NewNotes::Root,
            indent: "\t".into(),
            own_trash: false,
            ignored: Ignored::default(),
            accent: None,
            keys: BTreeMap::new(),
            types: BTreeMap::new(),
        }
    }
}

/// Files that should not be in the way when looking for something else.
#[derive(Clone, Debug, Default)]
pub struct Ignored {
    text: Vec<String>,
    folders: Vec<String>,
    patterns: Vec<regex::Regex>,
}

impl PartialEq for Ignored {
    fn eq(&self, other: &Ignored) -> bool {
        self.text == other.text
    }
}

impl Ignored {
    /// Paths, or patterns between slashes.
    pub fn new(text: Vec<String>) -> Ignored {
        let pattern = |t: &str| t.strip_prefix('/').and_then(|t| t.strip_suffix('/')).filter(|t| !t.is_empty()).map(str::to_owned);
        Ignored {
            patterns: text.iter().filter_map(|t| regex::Regex::new(&pattern(t)?).ok()).collect(),
            folders: text.iter().filter(|t| !t.is_empty() && pattern(t).is_none()).cloned().collect(),
            text,
        }
    }

    pub fn has(&self, path: &str) -> bool {
        self.folders.iter().any(|f| path.starts_with(f.as_str())) || self.patterns.iter().any(|p| p.is_match(path))
    }
}

impl Ignored {
    /// Puts them after the others.
    pub fn last(&self, index: &Index, mut all: Vec<usize>) -> Vec<usize> {
        all.sort_by_key(|i| self.has(&index.entries[*i].path));
        all
    }
}

impl Obsidian {
    /// Files that are missing or damaged mean the usual settings.
    pub fn read(root: &Path) -> Obsidian {
        let file = |name: &str| -> Value { std::fs::read(root.join(".obsidian").join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() };
        let app = file("app.json");
        let usual = Obsidian::default();
        let on = |name: &str, usual: bool| app[name].as_bool().unwrap_or(usual);
        let text = |name: &str| app[name].as_str().unwrap_or_default();
        let path = match text("newLinkFormat") {
            "relative" => LinkPath::Relative,
            "absolute" => LinkPath::Whole,
            _ => LinkPath::Shortest,
        };
        let new_notes = match text("newFileLocation") {
            "current" => NewNotes::Beside,
            "folder" => Some(text("newFileFolderPath").trim_matches('/')).filter(|f| !f.is_empty()).map_or(NewNotes::Root, |f| NewNotes::Folder(f.to_owned())),
            _ => NewNotes::Root,
        };
        let spaces = app["tabSize"].as_u64().unwrap_or(4).clamp(1, 16) as usize;
        let look = file("appearance.json");
        let accent = look["accentColor"].as_str().and_then(|c| c.strip_prefix('#')).map(str::to_owned);
        Obsidian {
            vim: on("vimMode", false),
            line_numbers: on("showLineNumber", false),
            strict: on("strictLineBreaks", false),
            narrow: on("readableLineLength", true),
            live: on("livePreview", true),
            reading: text("defaultViewMode") == "preview",
            title: app["showInlineTitle"].as_bool().or(look["showInlineTitle"].as_bool()).unwrap_or(true),
            links: Links { path, markdown: on("useMarkdownLinks", false) },
            new_notes,
            indent: if on("useTab", true) { usual.indent } else { " ".repeat(spaces) },
            own_trash: text("trashOption") == "local",
            ignored: Ignored::new(app["userIgnoreFilters"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_owned)).collect()),
            accent: accent.filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())),
            keys: keys(&file("hotkeys.json")),
            types: file("types.json")["types"].as_object().into_iter().flatten().filter_map(|(name, t)| Some((name.clone(), t.as_str()?.to_owned()))).collect(),
        }
    }
}

/// Reads `hotkeys.json`, where each command has a list of keys, which can be empty.
fn keys(file: &Value) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for (id, value) in file.as_object().into_iter().flatten() {
        let Some(info) = of_obsidian(id).and_then(|c| COMMANDS.iter().find(|i| i.command == c)) else { continue };
        let Some(list) = value.as_array() else { continue };
        let written = |k: &Value| -> Option<String> {
            let mut all = Vec::new();
            for m in k["modifiers"].as_array()? {
                all.push(match m.as_str()? {
                    "Mod" | "Ctrl" | "Meta" => "Ctrl",
                    "Shift" => "Shift",
                    "Alt" => "Alt",
                    _ => return None,
                });
            }
            all.sort_by_key(|m| ["Ctrl", "Alt", "Shift"].iter().position(|o| o == m));
            all.dedup();
            let key = k["key"].as_str()?;
            let key = match key {
                " " => "Space".to_owned(),
                "Esc" => "Escape".to_owned(),
                k if k.chars().count() == 1 => k.to_uppercase(),
                k => k.to_owned(),
            };
            all.push(&key);
            Some(all.join("+")).filter(|k| crate::commands::parse_keys(k).is_some())
        };
        match list.iter().find_map(written) {
            Some(keys) => _ = all.insert(info.id.to_owned(), keys),
            // Another of Obsidian's commands can be the same one here.
            None if list.is_empty() => _ = all.entry(info.id.to_owned()).or_default(),
            None => {}
        }
    }
    all
}

/// What an `obsidian://` address asks for.
#[derive(Debug, PartialEq)]
pub struct Address {
    pub vault: Option<String>,
    pub wanted: Wanted,
}

#[derive(Debug, PartialEq)]
pub enum Wanted {
    Vault,
    File(String),
    /// A new note, with its text.
    New(String, String),
    Search(String),
    Today,
}

/// Reads `obsidian://open?vault=Notes&file=A%2FB`, and the short form `obsidian://vault/Notes/A/B`.
pub fn address(url: &str) -> Option<Address> {
    let decode = |t: &str| percent_encoding::percent_decode_str(&t.replace('+', "%20")).decode_utf8_lossy().into_owned();
    let plain = |t: &str| percent_encoding::percent_decode_str(t).decode_utf8_lossy().into_owned();
    let rest = url.get(..11).filter(|s| s.eq_ignore_ascii_case("obsidian://")).map(|_| &url[11..])?;
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let action = action.trim_end_matches('/');
    if let Some(path) = action.strip_prefix("vault/") {
        let (vault, file) = path.split_once('/').unwrap_or((path, ""));
        return Some(Address { vault: Some(plain(vault)), wanted: if file.is_empty() { Wanted::Vault } else { Wanted::File(plain(file)) } });
    }
    let all: Vec<(&str, String)> = query.split('&').filter_map(|p| p.split_once('=')).map(|(n, v)| (n, decode(v))).collect();
    let get = |name: &str| all.iter().find(|p| p.0 == name).map(|p| p.1.clone()).filter(|v| !v.is_empty());
    let wanted = match action {
        "open" => get("file").map_or(Wanted::Vault, Wanted::File),
        "new" => Wanted::New(get("file").or(get("name")).unwrap_or_else(|| "Untitled".into()), get("content").unwrap_or_default()),
        "search" => Wanted::Search(get("query").unwrap_or_default()),
        "daily" => Wanted::Today,
        _ => return None,
    };
    Some(Address { vault: get("vault"), wanted })
}

/// The vault with this name among some folders.
pub fn named(vaults: impl IntoIterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
    vaults.into_iter().find(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_a_vault() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Obsidian::read(d.path()), Obsidian::default());
        std::fs::create_dir(d.path().join(".obsidian")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(d.path().join(".obsidian").join(name), text).unwrap();
        write("app.json", r#"{"newFileLocation":"folder","newFileFolderPath":"/In/","newLinkFormat":"relative","useMarkdownLinks":true,"useTab":false,"tabSize":2,"userIgnoreFilters":["Old/","/\\.excalidraw/","/(/"],"trashOption":"local","strictLineBreaks":true,"showInlineTitle":false,"defaultViewMode":"preview"}"#);
        write("appearance.json", r##"{"accentColor":"#8a5cf5"}"##);
        write("hotkeys.json", r#"{"graph:open":[{"modifiers":["Shift","Mod"],"key":"g"}],"editor:toggle-bold":[],"app:go-back":[{"modifiers":["Alt"],"key":"ArrowLeft"}],"some-plugin:x":[{"modifiers":[],"key":"F3"}],"editor:toggle-code":[{"modifiers":[],"key":"x"}]}"#);
        write("types.json", r#"{"types":{"due":"date"}}"#);
        let o = Obsidian::read(d.path());
        assert_eq!((o.new_notes, o.links, o.indent.as_str()), (NewNotes::Folder("In".into()), Links { path: LinkPath::Relative, markdown: true }, "  "));
        assert!(!o.title && Obsidian::default().title);
        assert!(o.strict && o.reading && o.own_trash && o.narrow && o.live);
        assert!(o.ignored.has("Old/a.md") && o.ignored.has("b/x.excalidraw.md") && !o.ignored.has("Older.md"));
        assert_eq!(o.accent.as_deref(), Some("8a5cf5"));
        assert_eq!(o.types["due"], "date");
        let keys: Vec<_> = o.keys.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert!(keys.contains(&("graph", "Ctrl+Shift+G")) && keys.contains(&("bold", "")) && keys.iter().any(|k| k.1 == "Alt+ArrowLeft") && keys.len() == 3, "{keys:?}");
        write("app.json", "{");
        assert_eq!(Obsidian::read(d.path()).new_notes, NewNotes::Root);
    }

    #[test]
    fn addresses() {
        let read = |url: &str| address(url).map(|a| (a.vault.unwrap_or_default(), a.wanted));
        assert_eq!(read("obsidian://open?vault=My%20notes&file=A%2FB%20c"), Some(("My notes".into(), Wanted::File("A/B c".into()))));
        assert_eq!(read("Obsidian://vault/Notes/A/B%20c+d"), Some(("Notes".into(), Wanted::File("A/B c+d".into()))));
        assert_eq!(read("obsidian://new?name=x&content=a%0Ab"), Some((String::new(), Wanted::New("x".into(), "a\nb".into()))));
        assert_eq!(read("obsidian://search?vault=n&query=a+b"), Some(("n".into(), Wanted::Search("a b".into()))));
        assert_eq!(read("obsidian://daily"), Some((String::new(), Wanted::Today)));
        assert_eq!(read("obsidian://hook-get-address"), None);
        assert_eq!(read("https://a"), None);
        assert_eq!(read("obsidian:/é"), None);
    }
}
