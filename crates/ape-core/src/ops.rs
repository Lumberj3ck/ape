//! Changes to a vault that involve more than one file.

use crate::index::{Index, is_markdown};
use crate::parse::{Link, parse};
use crate::store::{SaveError, check_name, inside, load, save};
use std::path::Path;
use std::{fs, io};

#[derive(Debug, Default)]
pub struct Renamed {
    /// Notes whose links were updated, by their new paths.
    pub updated: Vec<String>,
    /// Notes whose links could not be updated, and why.
    pub failed: Vec<(String, String)>,
}

/// Moves a file or folder and updates every link that would otherwise break or change its
/// meaning. Both paths are relative to the vault and include any extension.
pub fn rename(root: &Path, index: &Index, from: &str, to: &str) -> io::Result<Renamed> {
    let to = to.trim().trim_matches('/');
    check_name(to)?;
    let (old, new) = (root.join(from), root.join(to));
    old.symlink_metadata()?;
    inside(root, old.parent().unwrap())?;
    inside(root, new.parent().unwrap())?;
    // Only changing the case of a name finds the same file on some disks.
    let same = new.symlink_metadata().is_ok() && new.canonicalize()? == old.canonicalize()?;
    if new.symlink_metadata().is_ok() && !same {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "there is already something with that name"));
    }
    if to.starts_with(&format!("{from}/")) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a folder cannot be moved into itself"));
    }
    fs::create_dir_all(new.parent().unwrap())?;
    fs::rename(&old, &new)?;

    let moved = |path: &str| -> Option<String> {
        if path == from {
            Some(to.to_owned())
        } else {
            path.strip_prefix(from)?.strip_prefix('/').map(|rest| format!("{to}/{rest}"))
        }
    };
    let after = index.renamed(&moved);
    let mut report = Renamed::default();
    for (source, entry) in index.entries.iter().enumerate() {
        let Some(note) = &entry.note else { continue };
        let source_moved = moved(&entry.path);
        let affected = source_moved.is_some()
            || note.links.iter().any(|l| index.resolve(&l.target, source).is_some_and(|t| moved(&index.entries[t].path).is_some()))
            // A new name can also capture links that pointed elsewhere, or nowhere.
            || note.links.iter().any(|l| names(&l.target, to));
        if !affected {
            continue;
        }
        let path = source_moved.unwrap_or_else(|| entry.path.clone());
        match update_links(root, &path, index, source, &after, &moved) {
            Ok(true) => report.updated.push(path),
            Ok(false) => {}
            Err(e) => report.failed.push((path, e.to_string())),
        }
    }
    Ok(report)
}

/// Whether a link by name could mean this path.
fn names(target: &str, path: &str) -> bool {
    let name = |s: &str| {
        let s = s.rsplit('/').next().unwrap_or(s).to_lowercase();
        s.strip_suffix(".md").map(str::to_owned).unwrap_or(s)
    };
    !target.is_empty() && name(target) == name(path)
}

fn update_links(
    root: &Path, path: &str, before: &Index, source: usize, after: &Index, moved: &dyn Fn(&str) -> Option<String>,
) -> Result<bool, SaveError> {
    let file = root.join(path);
    let (mut text, stamp) = load(&file)?;
    let from = after.find(path).ok_or(io::Error::from(io::ErrorKind::NotFound))?;
    // Read again, because the index may be older than the file.
    let note = parse(&text);
    let mut changed = false;
    for link in note.links.iter().rev().filter(|l| !l.target.is_empty()) {
        let Some(target) = before.resolve(&link.target, source) else { continue };
        let old = &before.entries[target].path;
        let new = moved(old).unwrap_or_else(|| old.clone());
        let Some(wanted) = after.find(&new) else { continue };
        if after.resolve(&link.target, from) == Some(wanted) {
            continue;
        }
        let Some((start, end)) = target_range(&text, link) else { continue };
        text.replace_range(start..end, &link_text(after, wanted, from, link));
        changed = true;
    }
    if changed {
        save(&file, &text, Some(stamp))?;
    }
    Ok(changed)
}

/// Where a link's target is written, without its `#part` or title.
fn target_range(text: &str, link: &Link) -> Option<(usize, usize)> {
    let start = link.offset as usize;
    let source = text.get(start..link.end as usize)?;
    if link.wiki {
        let open = source.find("[[")? + 2;
        let rest = &source[open..];
        let len = rest.find(['#', '|', ']', '\\']).unwrap_or(rest.len());
        return Some((start + open, start + open + len));
    }
    let open = source.rfind("](")? + 2;
    let rest = &source[open..];
    let skip = rest.len() - rest.trim_start().len();
    let (skip, rest, angled) = match rest[skip..].strip_prefix('<') {
        Some(r) => (skip + 1, r, true),
        None => (skip, &rest[skip..], false),
    };
    let len = if angled { rest.find(['#', '>'])? } else { rest.find(|c: char| c == '#' || c == ')' || c.is_whitespace())? };
    Some((start + open + skip, start + open + skip + len))
}

fn link_text(index: &Index, target: usize, from: usize, link: &Link) -> String {
    let entry = &index.entries[target];
    if !link.wiki {
        return encode(&entry.path);
    }
    let keeps_extension = entry.note.is_none() || link.target.to_lowercase().ends_with(".md");
    let short = if keeps_extension { entry.path.rsplit('/').next().unwrap() } else { entry.name() };
    if index.resolve(short, from) == Some(target) {
        return short.to_owned();
    }
    if keeps_extension { entry.path.clone() } else { entry.path[..entry.path.len() - 3].to_owned() }
}

/// How a link says where a file is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LinkPath {
    /// Only its name, if that is enough.
    #[default]
    Shortest,
    /// From the note with the link.
    Relative,
    /// From the top of the vault.
    Whole,
}

/// How links are written in a vault.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Links {
    pub path: LinkPath,
    /// As `[name](path.md)` rather than `[[path]]`.
    pub markdown: bool,
}

impl Links {
    /// What a link from one file to another names it. Notes only have their `.md` in Markdown.
    pub fn path(&self, index: &Index, target: usize, from: &str) -> String {
        let entry = &index.entries[target];
        let keep = self.markdown || entry.note.is_none();
        let whole = if keep { entry.path.as_str() } else { &entry.path[..entry.path.len() - 3] };
        match self.path {
            LinkPath::Shortest => {
                let short = whole.rsplit('/').next().unwrap();
                if index.resolve_at(short, from) == Some(target) { short } else { whole }.to_owned()
            }
            LinkPath::Whole => whole.to_owned(),
            LinkPath::Relative => {
                let folder = from.rsplit_once('/').map_or("", |(d, _)| d);
                let here: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
                let there: Vec<&str> = whole.split('/').collect();
                let same = here.iter().zip(&there[..there.len() - 1]).take_while(|(a, b)| a == b).count();
                let up = std::iter::repeat_n("..", here.len() - same);
                up.chain(there[same..].iter().copied()).collect::<Vec<_>>().join("/")
            }
        }
    }

    /// A whole link. `part` is a heading or `^id`, and `label` what is shown instead of the name.
    pub fn write(&self, path: &str, part: &str, label: Option<&str>) -> String {
        let part_after = |encoded: bool| match part {
            "" => String::new(),
            p if encoded => format!("#{}", encode(p)),
            p => format!("#{p}"),
        };
        if !self.markdown {
            return format!("[[{path}{}{}]]", part_after(false), label.map_or(String::new(), |l| format!("|{l}")));
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let name = name.strip_suffix(".md").unwrap_or(name);
        let usual = [name, part.trim_start_matches('^')].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" > ");
        let label = label.unwrap_or(&usual).replace(['[', ']'], " ");
        format!("[{label}]({}{})", encode(path), part_after(true))
    }

    pub fn to(&self, index: &Index, target: usize, from: usize) -> String {
        self.write(&self.path(index, target, &index.entries[from].path), "", None)
    }
}

fn encode(path: &str) -> String {
    const UNSAFE: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS.add(b' ').add(b'%').add(b'(').add(b')').add(b'<').add(b'>').add(b'#').add(b'?').add(b'\\');
    percent_encoding::utf8_percent_encode(path, UNSAFE).to_string()
}

/// Moves a file or folder to the desktop's trash, or to the folder `.trash` in the vault if it is
/// to be there, or on a phone, which has no other.
pub fn trash(root: &Path, path: &str, own: bool) -> io::Result<()> {
    if path.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let full = root.join(path);
    full.symlink_metadata()?;
    inside(root, full.parent().unwrap())?;
    if own {
        return trash_inside(root, path);
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    return ::trash::delete(full).map_err(io::Error::other);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    return trash_inside(root, path);
}

/// Keeps what is there already, by adding a number to the name.
fn trash_inside(root: &Path, path: &str) -> io::Result<()> {
    let trash = root.join(".trash");
    let to = trash.join(path);
    fs::create_dir_all(to.parent().unwrap())?;
    inside(root, to.parent().unwrap())?;
    let (stem, end) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())));
    let mut free = to.clone();
    let mut n = 2;
    while free.symlink_metadata().is_ok() {
        free = to.with_file_name(format!("{stem} {n}{end}"));
        n += 1;
    }
    fs::rename(root.join(path), free)
}

pub fn create_folder(root: &Path, name: &str) -> io::Result<()> {
    let name = name.trim().trim_matches('/');
    check_name(name)?;
    let path = root.join(name);
    inside(root, &path)?;
    fs::create_dir_all(path.parent().unwrap())?;
    fs::create_dir(path)
}

/// Fills in `{{title}}`, `{{date}}` and `{{time}}`, the last two with an optional format as in
/// `{{date:YYYY-MM-DD}}`.
pub fn fill_template(template: &str, title: &str, now: &dyn Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else { break };
        out.push_str(&rest[..start]);
        let inside = &rest[start + 2..start + len];
        let (name, format) = inside.split_once(':').map_or((inside, None), |(n, f)| (n, Some(f.trim())));
        match name.trim().to_lowercase().as_str() {
            "title" => out.push_str(title),
            "date" => out.push_str(&now(format.unwrap_or("YYYY-MM-DD"))),
            "time" => out.push_str(&now(format.unwrap_or("HH:mm"))),
            // Not ours, for example a plugin's own placeholder.
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out + rest
}

/// Whether a path is a note, which decides how it can be opened.
pub fn is_note(path: &str) -> bool {
    is_markdown(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, &str)]) -> (tempfile::TempDir, Index) {
        let d = tempfile::tempdir().unwrap();
        for (p, t) in files {
            fs::create_dir_all(d.path().join(p).parent().unwrap()).unwrap();
            fs::write(d.path().join(p), t).unwrap();
        }
        let index = Index::scan(d.path(), None).unwrap();
        (d, index)
    }

    fn read(d: &tempfile::TempDir, p: &str) -> String {
        fs::read_to_string(d.path().join(p)).unwrap()
    }

    #[test]
    fn the_trash_of_a_phone_keeps_everything() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("In")).unwrap();
        for text in ["one", "two"] {
            fs::write(d.path().join("In/A.md"), text).unwrap();
            trash_inside(d.path(), "In/A.md").unwrap();
        }
        trash_inside(d.path(), "In").unwrap();
        let read = |p: &str| fs::read_to_string(d.path().join(".trash").join(p)).unwrap();
        assert_eq!((read("In/A.md"), read("In/A 2.md")), ("one".into(), "two".into()));
        assert!(!d.path().join("In").exists() && d.path().join(".trash/In 2").is_dir());
    }

    #[test]
    fn renaming_updates_every_kind_of_link() {
        let (d, i) = vault(&[
            ("A.md", "[[Old]] [[old#H|x]] ![[Old]] [m](Old.md) [n](<Old.md#H> \"t\") [[Older]] `[[Old]]`\n\n| [[Old\\|y]] |\n|--|\n"),
            ("Old.md", "[[Old]] [[A]]"),
            ("Older.md", ""),
        ]);
        let r = rename(d.path(), &i, "Old.md", "d/New name.md").unwrap();
        assert_eq!((r.updated.len(), r.failed.len()), (2, 0));
        assert_eq!(
            read(&d, "A.md"),
            "[[New name]] [[New name#H|x]] ![[New name]] [m](d/New%20name.md) [n](<d/New%20name.md#H> \"t\") [[Older]] `[[Old]]`\n\n| [[New name\\|y]] |\n|--|\n"
        );
        assert_eq!(read(&d, "d/New name.md"), "[[New name]] [[A]]");
        assert!(!d.path().join("Old.md").exists());
    }

    #[test]
    fn links_keep_their_meaning_when_names_clash() {
        // `[[Note]]` means a/Note.md. Moving x.md to Note.md would take the link over.
        let (d, i) = vault(&[("Home.md", "[[Note]] [[x]]"), ("a/Note.md", ""), ("x.md", "")]);
        rename(d.path(), &i, "x.md", "Note.md").unwrap();
        assert_eq!(read(&d, "Home.md"), "[[a/Note]] [[Note]]");
    }

    #[test]
    fn moving_a_folder_updates_paths_and_relative_links() {
        let (d, i) = vault(&[("Home.md", "[[p/One]] ![[pic.png]]"), ("p/One.md", "[up](../Home.md) [[Two]] [s](Two.md)"), ("p/Two.md", ""), ("p/pic.png", "")]);
        rename(d.path(), &i, "p", "q/r").unwrap();
        assert_eq!(read(&d, "Home.md"), "[[One]] ![[pic.png]]");
        let one = read(&d, "q/r/One.md");
        let after = Index::scan(d.path(), None).unwrap();
        let from = after.find("q/r/One.md").unwrap();
        let targets: Vec<_> = after.entries[from].note.as_ref().unwrap().links.iter().map(|l| after.resolve(&l.target, from).map(|t| after.entries[t].path.as_str())).collect();
        assert_eq!(targets, [Some("Home.md"), Some("q/r/Two.md"), Some("q/r/Two.md")], "{one}");
    }

    #[test]
    fn nothing_is_replaced_and_nothing_leaves_the_vault() {
        let (d, i) = vault(&[("A.md", "a"), ("B.md", "b"), ("f/x.md", "")]);
        for to in ["B.md", "../C.md", "", ".hidden.md", "a:b.md"] {
            assert!(rename(d.path(), &i, "A.md", to).is_err(), "{to}");
        }
        assert!(rename(d.path(), &i, "f", "f/g").is_err());
        assert!(trash(d.path(), "../x", false).is_err() && trash(d.path(), "", true).is_err());
        assert_eq!((read(&d, "A.md").as_str(), read(&d, "B.md").as_str()), ("a", "b"));
    }

    #[test]
    fn templates() {
        let now = |f: &str| format!("<{f}>");
        assert_eq!(fill_template("# {{title}}\n{{date}} {{ time : H }} {{other}} {{", "T", &now), "# T\n<YYYY-MM-DD> <H> {{other}} {{");
    }

    #[test]
    fn links_in_every_style() {
        let d = tempfile::tempdir().unwrap();
        for p in ["a/b/From.md", "a/To it.md", "c/Two.md", "d/Two.md", "c/p.png"] {
            fs::create_dir_all(d.path().join(p).parent().unwrap()).unwrap();
            fs::write(d.path().join(p), "").unwrap();
        }
        let index = Index::scan(d.path(), None).unwrap();
        let from = index.find("a/b/From.md").unwrap();
        for (to, want) in [
            ("a/To it.md", ["[[To it]]", "[[../To it]]", "[[a/To it]]", "[To it](To%20it.md)", "[To it](../To%20it.md)", "[To it](a/To%20it.md)"]),
            ("d/Two.md", ["[[d/Two]]", "[[../../d/Two]]", "[[d/Two]]", "[Two](d/Two.md)", "[Two](../../d/Two.md)", "[Two](d/Two.md)"]),
            ("c/p.png", ["[[p.png]]", "[[../../c/p.png]]", "[[c/p.png]]", "[p.png](p.png)", "[p.png](../../c/p.png)", "[p.png](c/p.png)"]),
        ] {
            let target = index.find(to).unwrap();
            let styles = [false, true].into_iter().flat_map(|markdown| [LinkPath::Shortest, LinkPath::Relative, LinkPath::Whole].map(|path| Links { path, markdown }));
            for (style, want) in styles.zip(want) {
                let link = style.to(&index, target, from);
                assert_eq!(link, want);
                let links = parse(&link).links;
                assert_eq!(index.resolve(&links[0].target, from), Some(target), "{link}");
            }
        }
        // From a note that is too new to be in the index.
        let two = index.find("d/Two.md").unwrap();
        let from_new = |path| Links { path, markdown: false }.path(&index, two, "new/Note.md");
        assert_eq!([LinkPath::Shortest, LinkPath::Relative].map(from_new), ["d/Two", "../d/Two"]);
        let markdown = Links { markdown: true, ..Links::default() };
        assert_eq!(markdown.write("a/N.md", "One two", None), "[N > One two](a/N.md#One%20two)");
        assert_eq!(markdown.write("", "^id", Some("x]y")), "[x y](#^id)");
        assert_eq!(Links::default().write("N", "Part", Some("x")), "[[N#Part|x]]");
    }
}
