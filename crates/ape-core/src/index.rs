use crate::parse::{Note, parse};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

/// Bump whenever `Entry`, `Note` or the parser's output changes.
const CACHE_VERSION: u32 = 4;

/// Entries per independently decodable block of the cache.
const CACHE_BLOCK: usize = 512;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Path relative to the vault, `/`-separated.
    pub path: String,
    mtime_ns: u64,
    /// When it was created, or changed if that is not known.
    ctime_ns: u64,
    pub size: u64,
    /// `None` for attachments.
    pub note: Option<Note>,
}

impl Entry {
    /// Changes when the file does.
    pub fn version(&self) -> u64 {
        self.mtime_ns
    }

    /// When it was created and last changed.
    pub fn times(&self) -> [jiff::Timestamp; 2] {
        [self.ctime_ns, self.mtime_ns].map(|t| jiff::Timestamp::from_nanosecond(t.into()).unwrap_or_default())
    }

    /// File name, without `.md` for notes.
    pub fn name(&self) -> &str {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        stem(file, self.note.is_some())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backlink {
    pub source: usize,
    /// Position in the source note's `links`.
    pub link: usize,
}

/// A snapshot of a vault. Rebuilding is cheap, so it is never mutated in place.
#[derive(Default)]
pub struct Index {
    /// Sorted by path.
    pub entries: Vec<Entry>,
    /// Lowercase paths; notes without `.md`.
    by_path: FxHashMap<String, usize>,
    /// Lowercase `Entry::name`.
    by_name: FxHashMap<String, Vec<usize>>,
    backlinks: Vec<Vec<Backlink>>,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    version: u32,
    root: String,
    /// Each holds up to `CACHE_BLOCK` entries, so they can be decoded in parallel.
    blocks: Vec<Vec<u8>>,
}

impl Index {
    /// The index saved by the last run. May be out of date; follow with `scan`.
    pub fn from_cache(root: &Path) -> Option<Index> {
        Self::read_cache(&cache_file(root)?, root)
    }

    fn read_cache(file: &Path, root: &Path) -> Option<Index> {
        let cache: Cache = postcard::from_bytes(&fs::read(file).ok()?).ok()?;
        if cache.version != CACHE_VERSION || cache.root != root.to_string_lossy() {
            return None;
        }
        let blocks: Vec<Vec<Entry>> =
            cache.blocks.par_iter().map(|b| postcard::from_bytes(b)).collect::<Result<_, _>>().ok()?;
        Some(Index::build(blocks.into_iter().flatten().collect()))
    }

    pub fn write_cache(&self, root: &Path) -> io::Result<()> {
        match cache_file(root) {
            Some(file) => self.write_cache_to(&file, root),
            None => Ok(()),
        }
    }

    fn write_cache_to(&self, file: &Path, root: &Path) -> io::Result<()> {
        let blocks =
            self.entries.par_chunks(CACHE_BLOCK).map(postcard::to_stdvec).collect::<Result<_, _>>();
        let cache = Cache {
            version: CACHE_VERSION,
            root: root.to_string_lossy().into_owned(),
            blocks: blocks.map_err(io::Error::other)?,
        };
        let bytes = postcard::to_stdvec(&cache).map_err(io::Error::other)?;
        fs::create_dir_all(file.parent().unwrap())?;
        let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, bytes)?;
        fs::rename(tmp, file)
    }

    /// Reads the vault, reparsing only files whose size or mtime differ from `previous`.
    pub fn scan(root: &Path, previous: Option<&Index>) -> io::Result<Index> {
        fs::read_dir(root)?;
        let mut entries: Vec<Entry> = walk(root, "")
            .into_par_iter()
            .filter_map(|file| {
                let known = previous.and_then(|p| {
                    let e = &p.entries[p.find(&file.path)?];
                    (e.mtime_ns == file.mtime_ns && e.size == file.size).then(|| e.clone())
                });
                if known.is_some() {
                    return known;
                }
                let note = if is_markdown(&file.path) {
                    // A file that vanished mid-scan is simply not in the vault.
                    let bytes = fs::read(root.join(&file.path)).ok()?;
                    Some(parse(&String::from_utf8_lossy(&bytes)))
                } else {
                    None
                };
                Some(Entry { note, ..file })
            })
            .collect();
        entries.par_sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(Index::build(entries))
    }

    /// What the index will be once files are renamed; `moved` gives new paths.
    pub(crate) fn renamed(&self, moved: &dyn Fn(&str) -> Option<String>) -> Index {
        let mut entries = self.entries.clone();
        for e in &mut entries {
            if let Some(path) = moved(&e.path) {
                e.path = path;
            }
        }
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Index::build(entries)
    }

    fn build(entries: Vec<Entry>) -> Index {
        let mut index = Index { backlinks: vec![Vec::new(); entries.len()], ..Default::default() };
        for (i, e) in entries.iter().enumerate() {
            index.by_path.insert(stem(&e.path.to_lowercase(), e.note.is_some()).to_owned(), i);
            index.by_name.entry(e.name().to_lowercase()).or_default().push(i);
        }
        index.entries = entries;
        let resolved: Vec<(usize, Backlink)> = index
            .entries
            .par_iter()
            .enumerate()
            .flat_map_iter(|(source, e)| {
                let links = e.note.as_ref().map_or(&[][..], |n| &n.links);
                let index = &index;
                links.iter().enumerate().filter_map(move |(link, l)| {
                    let target = index.resolve(&l.target, source)?;
                    (target != source).then_some((target, Backlink { source, link }))
                })
            })
            .collect();
        for (target, backlink) in resolved {
            index.backlinks[target].push(backlink);
        }
        index
    }

    pub fn find(&self, path: &str) -> Option<usize> {
        self.entries.binary_search_by(|e| e.path.as_str().cmp(path)).ok()
    }

    pub fn backlinks(&self, entry: usize) -> &[Backlink] {
        &self.backlinks[entry]
    }

    /// Finds the file a link points to, ignoring case. An exact path from the vault
    /// root wins, then a path relative to `from`, then the least nested match by name.
    pub fn resolve(&self, target: &str, from: usize) -> Option<usize> {
        if target.is_empty() {
            return Some(from);
        }
        self.resolve_at(target, &self.entries[from].path)
    }

    /// The same for a link in the file at this path, which can be too new to be known here.
    pub fn resolve_at(&self, target: &str, from: &str) -> Option<usize> {
        let target = target.trim_start_matches('/').to_lowercase();
        let named = |t: &str| self.by_name.get(t.rsplit('/').next().unwrap_or(t));
        // `[[Note.v2]]` and `[[Note.md]]` are both valid ways to name a note.
        let (target, candidates) = match named(&target) {
            Some(c) => (target.as_str(), c),
            None => {
                let short = target.strip_suffix(".md")?;
                (short, named(short)?)
            }
        };
        // Nearly every link is a plain, unambiguous name.
        if let ([only], false) = (&candidates[..], target.contains('/')) {
            return Some(*only);
        }
        if let Some(&i) = self.by_path.get(target) {
            return Some(i);
        }
        let folder = from.rsplit_once('/').map_or("", |(d, _)| d).to_lowercase();
        if let Some(&i) = join(&folder, target).and_then(|p| self.by_path.get(&p)) {
            return Some(i);
        }
        let suffix = format!("/{target}");
        candidates
            .iter()
            .copied()
            .filter(|&i| {
                let e = &self.entries[i];
                let path = e.path.to_lowercase();
                !target.contains('/') || stem(&path, e.note.is_some()).ends_with(&suffix)
            })
            .min_by_key(|&i| {
                let path = &self.entries[i].path;
                (path.matches('/').count(), path.len(), i)
            })
    }
}

fn stem(path: &str, is_note: bool) -> &str {
    if is_note { &path[..path.len() - 3] } else { path }
}

/// Joins and normalises; `None` if the result would leave the vault.
fn join(folder: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

pub(crate) fn is_markdown(path: &str) -> bool {
    path.len() > 3 && path.as_bytes()[path.len() - 3..].eq_ignore_ascii_case(b".md")
}

/// Lists files, skipping dotfiles. Symlinks are not followed, so a scan can never
/// leave the vault or loop.
fn walk(root: &Path, folder: &str) -> Vec<Entry> {
    let Ok(dir) = fs::read_dir(root.join(folder)) else { return Vec::new() };
    let children: Vec<_> = dir.flatten().collect();
    children
        .into_par_iter()
        .flat_map_iter(|child| {
            let name = child.file_name();
            let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else { return Vec::new() };
            let path = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
            match child.file_type() {
                Ok(t) if t.is_dir() => walk(root, &path),
                Ok(t) if t.is_file() => match child.metadata() {
                    Ok(m) => vec![Entry { path, mtime_ns: mtime_ns(&m), ctime_ns: m.created().ok().and_then(since_epoch).unwrap_or(mtime_ns(&m)), size: m.len(), note: None }],
                    Err(_) => Vec::new(),
                },
                _ => Vec::new(),
            }
        })
        .collect()
}

pub(crate) fn mtime_ns(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(since_epoch).unwrap_or(0)
}

fn since_epoch(time: std::time::SystemTime) -> Option<u64> {
    Some(time.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64)
}

/// Kept outside the vault so it never reaches the user's sync or Git history.
fn cache_file(root: &Path) -> Option<PathBuf> {
    let base = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".cache")))?;
    Some(base.join("ape").join(format!("{}.idx", vault_id(root))))
}

/// A name for what is kept about a vault outside of it.
pub fn vault_id(root: &Path) -> String {
    // FNV-1a: std's hasher may change between Rust releases.
    let hash = root.to_string_lossy().bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    fn resolved(index: &Index, target: &str, from: &str) -> Option<String> {
        index.resolve(target, index.find(from).unwrap()).map(|i| index.entries[i].path.clone())
    }

    #[test]
    fn resolves_like_a_vault() {
        let v = vault(&[
            ("Home.md", ""), ("a/Note.md", ""), ("a/b/Note.md", ""), ("a/b/Only.md", ""),
            ("img/p.png", ""), ("Note.v2.md", ""), ("a/b/src.md", ""),
        ]);
        let i = Index::scan(v.path(), None).unwrap();
        let r = |t, f| resolved(&i, t, f);
        assert_eq!(r("only", "Home.md").as_deref(), Some("a/b/Only.md"));
        assert_eq!(r("Note", "Home.md").as_deref(), Some("a/Note.md"));
        assert_eq!(r("b/Note", "Home.md").as_deref(), Some("a/b/Note.md"));
        assert_eq!(r("Note", "a/b/src.md").as_deref(), Some("a/b/Note.md"));
        assert_eq!(r("../Note.md", "a/b/src.md").as_deref(), Some("a/Note.md"));
        assert_eq!(r("p.png", "Home.md").as_deref(), Some("img/p.png"));
        assert_eq!(r("Note.v2", "Home.md").as_deref(), Some("Note.v2.md"));
        assert_eq!(r("", "Home.md").as_deref(), Some("Home.md"));
        assert_eq!(r("x/Only", "Home.md"), None);
        assert_eq!(r("../../../etc/passwd", "a/b/src.md"), None);
    }

    #[test]
    fn backlinks_skip_self_and_missing() {
        let v = vault(&[("A.md", "[[B]] [[A]] [[Gone]]"), ("B.md", "x [[a]]"), ("C.md", "[[B]] [[B#h]]")]);
        let i = Index::scan(v.path(), None).unwrap();
        let from = |p: &str| -> Vec<_> {
            i.backlinks(i.find(p).unwrap()).iter().map(|b| (i.entries[b.source].name(), b.link)).collect()
        };
        assert_eq!(from("B.md"), [("A", 0), ("C", 0), ("C", 1)]);
        assert_eq!(from("A.md"), [("B", 0)]);
    }

    #[test]
    fn hidden_files_and_symlinks_are_skipped() {
        let v = vault(&[("A.md", ""), (".obsidian/app.json", ""), (".trash/B.md", "")]);
        let outside = vault(&[("Secret.md", "")]);
        std::os::unix::fs::symlink(outside.path(), v.path().join("link")).unwrap();
        let i = Index::scan(v.path(), None).unwrap();
        assert_eq!(i.entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["A.md"]);
    }

    #[test]
    fn incremental_scan_matches_a_fresh_one() {
        let v = vault(&[("A.md", "[[B]]"), ("B.md", ""), ("C.md", "#old")]);
        let first = Index::scan(v.path(), None).unwrap();
        fs::write(v.path().join("C.md"), "#new and longer").unwrap();
        fs::write(v.path().join("D.md"), "[[B]]").unwrap();
        fs::remove_file(v.path().join("A.md")).unwrap();
        let second = Index::scan(v.path(), Some(&first)).unwrap();
        assert_eq!(second.entries, Index::scan(v.path(), None).unwrap().entries);
        let b = second.find("B.md").unwrap();
        assert_eq!(second.backlinks(b).len(), 1);
    }

    #[test]
    fn cache_round_trip_and_rejection() {
        let v = vault(&[("A.md", "# H\n[[B]] #t"), ("B.md", "")]);
        let i = Index::scan(v.path(), None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub/x.idx");
        i.write_cache_to(&file, v.path()).unwrap();
        let back = Index::read_cache(&file, v.path()).unwrap();
        assert_eq!(back.entries, i.entries);
        assert_eq!(back.backlinks, i.backlinks);
        assert!(Index::read_cache(&file, Path::new("/other")).is_none());
        fs::write(&file, b"\x01garbage").unwrap();
        assert!(Index::read_cache(&file, v.path()).is_none());
    }

    #[test]
    fn missing_vault_is_an_error() {
        assert!(Index::scan(Path::new("/nonexistent-vault"), None).is_err());
    }
}
