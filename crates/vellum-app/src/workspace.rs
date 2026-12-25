//! An open vault: tabs, saving, and background work. Contains no drawing code.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use vellum_core::{Index, Note, SaveError, SearchResult, Span, Stamp, create, load, parse, save, search, spans};

const AUTOSAVE_AFTER: Duration = Duration::from_secs(1);

pub struct Tab {
    pub path: String,
    pub text: String,
    pub note: Note,
    pub spans: Vec<Span>,
    /// Increases with every change to `text`.
    pub version: u64,
    pub dirty: bool,
    /// Why the last save failed. Autosave stays off until the user decides.
    pub problem: Option<String>,
    /// Byte offset the editor should move to.
    pub jump: Option<usize>,
    /// Byte offset of the text cursor.
    pub cursor: usize,
    stamp: Stamp,
    edited_at: Instant,
}

impl Tab {
    pub fn title(&self) -> &str {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        &file[..file.len() - 3]
    }

    /// Call after changing `text`.
    pub fn edited(&mut self) {
        self.dirty = true;
        self.edited_at = Instant::now();
        self.refresh();
    }

    fn refresh(&mut self) {
        self.note = parse(&self.text);
        self.spans = spans(&self.text);
        self.version += 1;
    }
}

#[derive(Default)]
struct Folder {
    /// Keyed by lowercase name first, so siblings sort without regard to case.
    folders: BTreeMap<(String, String), Folder>,
    files: Vec<(String, usize)>,
}

pub struct Row {
    pub depth: usize,
    pub name: String,
    pub kind: RowKind,
}

pub enum RowKind {
    Folder { path: String, open: bool },
    File(usize),
}

enum Message {
    Cached(Arc<Index>),
    /// `None` when nothing changed.
    Scanned(Result<Option<Arc<Index>>, String>),
    Found(String, Arc<Index>, Vec<SearchResult>),
}

pub struct Found {
    pub query: String,
    /// The index the results refer to.
    pub index: Arc<Index>,
    pub results: Vec<SearchResult>,
}

pub struct Workspace {
    pub root: PathBuf,
    pub index: Arc<Index>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// Visible lines of the file tree.
    pub rows: Vec<Row>,
    pub found: Option<Found>,
    pub error: Option<String>,
    tree: Folder,
    open_folders: HashSet<String>,
    scanning: bool,
    scan_again: bool,
    loaded: bool,
    searching: bool,
    next_search: Option<String>,
    sender: mpsc::Sender<Message>,
    receiver: mpsc::Receiver<Message>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Workspace {
    /// Returns at once; the index arrives later through `poll`. `wake` is called from
    /// other threads whenever there is something to poll.
    pub fn open_vault(root: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Workspace> {
        let root = root.canonicalize()?;
        std::fs::read_dir(&root)?;
        let (sender, receiver) = mpsc::channel();
        let mut w = Workspace {
            root,
            index: Arc::default(),
            tabs: Vec::new(),
            active: 0,
            rows: Vec::new(),
            found: None,
            error: None,
            tree: Folder::default(),
            open_folders: HashSet::new(),
            scanning: false,
            scan_again: false,
            loaded: false,
            searching: false,
            next_search: None,
            sender,
            receiver,
            wake,
        };
        w.scan();
        Ok(w)
    }

    pub fn is_loading(&self) -> bool {
        !self.loaded
    }

    /// Brings the index up to date in the background.
    pub fn scan(&mut self) {
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        let (root, previous, first) = (self.root.clone(), self.index.clone(), !self.loaded);
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        thread::spawn(move || {
            let send = |m| {
                // The receiver is gone only when the vault was closed.
                let _ = sender.send(m);
                wake();
            };
            let mut previous = previous;
            if first && let Some(cached) = Index::from_cache(&root) {
                previous = Arc::new(cached);
                send(Message::Cached(previous.clone()));
            }
            send(Message::Scanned(match Index::scan(&root, Some(&previous)) {
                Ok(new) if new.entries == previous.entries => Ok(None),
                Ok(new) => {
                    if let Err(e) = new.write_cache(&root) {
                        eprintln!("vellum: could not save the index: {e}");
                    }
                    Ok(Some(Arc::new(new)))
                }
                Err(e) => Err(format!("Could not read the vault: {e}")),
            }));
        });
    }

    /// Takes in finished background work.
    pub fn poll(&mut self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Cached(index) => {
                    self.loaded = true;
                    self.set_index(index);
                }
                Message::Scanned(result) => {
                    self.scanning = false;
                    self.loaded = true;
                    match result {
                        Ok(Some(index)) => self.set_index(index),
                        Ok(None) => {}
                        Err(e) => self.error = Some(e),
                    }
                    self.reload_changed();
                    if std::mem::take(&mut self.scan_again) {
                        self.scan();
                    }
                }
                Message::Found(query, index, results) => {
                    self.searching = false;
                    self.found = Some(Found { query, index, results });
                    if let Some(query) = self.next_search.take() {
                        self.search(query);
                    }
                }
            }
        }
    }

    pub fn search(&mut self, query: String) {
        if self.searching {
            self.next_search = Some(query);
            return;
        }
        self.searching = true;
        let (root, index) = (self.root.clone(), self.index.clone());
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        thread::spawn(move || {
            let results = search(&root, &index, &query);
            let _ = sender.send(Message::Found(query, index, results));
            wake();
        });
    }

    fn set_index(&mut self, index: Arc<Index>) {
        self.tree = Folder::default();
        for (i, entry) in index.entries.iter().enumerate() {
            let mut folder = &mut self.tree;
            if let Some((path, _)) = entry.path.rsplit_once('/') {
                for name in path.split('/') {
                    folder = folder.folders.entry((name.to_lowercase(), name.to_owned())).or_default();
                }
            }
            folder.files.push((entry.name().to_lowercase(), i));
        }
        self.index = index;
        self.build_rows();
    }

    fn build_rows(&mut self) {
        fn add(folder: &mut Folder, path: &str, depth: usize, index: &Index, open: &HashSet<String>, rows: &mut Vec<Row>) {
            for ((_, name), child) in &mut folder.folders {
                let path = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
                let is_open = open.contains(&path);
                rows.push(Row { depth, name: name.clone(), kind: RowKind::Folder { path: path.clone(), open: is_open } });
                if is_open {
                    add(child, &path, depth + 1, index, open, rows);
                }
            }
            folder.files.sort();
            for &(_, i) in &folder.files {
                rows.push(Row { depth, name: index.entries[i].name().to_owned(), kind: RowKind::File(i) });
            }
        }
        self.rows.clear();
        add(&mut self.tree, "", 0, &self.index, &self.open_folders, &mut self.rows);
    }

    pub fn toggle_folder(&mut self, path: &str) {
        if !self.open_folders.remove(path) {
            self.open_folders.insert(path.to_owned());
        }
        self.build_rows();
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    /// Shows a note, reusing its tab if there is one.
    pub fn open(&mut self, path: &str, at: Option<usize>) {
        self.error = None;
        if let Some(i) = self.tabs.iter().position(|t| t.path == path) {
            self.active = i;
            self.tabs[i].jump = at.or(self.tabs[i].jump);
            return;
        }
        match load(&self.root.join(path)) {
            Ok((text, stamp)) => {
                let mut tab = Tab {
                    path: path.to_owned(),
                    text,
                    note: Note::default(),
                    spans: Vec::new(),
                    version: 0,
                    dirty: false,
                    problem: None,
                    jump: at.or(Some(0)),
                    cursor: 0,
                    stamp,
                    edited_at: Instant::now(),
                };
                tab.refresh();
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
            }
            Err(e) => self.error = Some(format!("Could not open {path}: {e}")),
        }
    }

    /// Follows the link under the cursor. A link to a missing note creates it.
    pub fn follow_link(&mut self) {
        let Some(tab) = self.tab() else { return };
        let at = tab.cursor as u32;
        let Some(link) = tab.note.links.iter().find(|l| (l.offset..=l.end).contains(&at)).cloned() else { return };
        let path = tab.path.clone();
        if link.target.is_empty() {
            let at = link.subpath.and_then(|s| locate(&tab.note, &tab.text, &s));
            self.open(&path, at);
            return;
        }
        // A brand new note may not be indexed yet.
        let from = self.index.find(&path);
        match from.and_then(|from| self.index.resolve(&link.target, from)) {
            Some(i) if self.index.entries[i].note.is_some() => {
                let path = self.index.entries[i].path.clone();
                self.open(&path, None);
                if let (Some(subpath), Some(tab)) = (link.subpath, self.tabs.get_mut(self.active)) {
                    tab.jump = locate(&tab.note, &tab.text, &subpath);
                }
            }
            Some(i) => self.error = Some(format!("{} is not a note", self.index.entries[i].path)),
            None if from.is_none() || !self.loaded => {
                self.error = Some("The vault is still being indexed; try again in a moment".into());
            }
            None if link.wiki && !link.embed => self.create(&link.target),
            None => self.error = Some(format!("{} does not exist", link.target)),
        }
    }

    /// Creates a note and opens it, or opens the existing one.
    pub fn create(&mut self, name: &str) {
        match create(&self.root, name) {
            Ok(path) => {
                self.open(&path, None);
                self.scan();
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.open(&format!("{}.md", name.trim().trim_end_matches(".md")), None);
            }
            Err(e) => self.error = Some(format!("Could not create “{name}”: {e}")),
        }
    }

    pub fn create_untitled(&mut self) {
        for n in 0.. {
            let name = if n == 0 { "Untitled".to_owned() } else { format!("Untitled {n}") };
            if !self.root.join(format!("{name}.md")).exists() {
                return self.create(&name);
            }
        }
    }

    /// Saves a tab if needed. Returns whether everything in it is on disk.
    pub fn save(&mut self, i: usize) -> bool {
        self.write(i, false)
    }

    /// Replaces whatever is on disk with the text in the tab.
    pub fn overwrite(&mut self, i: usize) -> bool {
        self.write(i, true)
    }

    fn write(&mut self, i: usize, force: bool) -> bool {
        let tab = &mut self.tabs[i];
        if !tab.dirty && !force {
            return true;
        }
        match save(&self.root.join(&tab.path), &tab.text, (!force).then_some(tab.stamp)) {
            Ok(stamp) => {
                tab.stamp = stamp;
                tab.dirty = false;
                tab.problem = None;
                self.scan();
                true
            }
            Err(SaveError::ChangedOnDisk) => {
                tab.problem = Some("This note was changed or removed by another program.".into());
                false
            }
            Err(e) => {
                tab.problem = Some(format!("Could not save: {e}"));
                false
            }
        }
    }

    /// Discards the tab's text in favour of the file.
    pub fn reload(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        match load(&self.root.join(&tab.path)) {
            Ok((text, stamp)) => {
                (tab.text, tab.stamp) = (text, stamp);
                (tab.dirty, tab.problem) = (false, None);
                tab.refresh();
            }
            Err(e) => tab.problem = Some(format!("Could not reload: {e}")),
        }
    }

    fn reload_changed(&mut self) {
        for i in 0..self.tabs.len() {
            let tab = &self.tabs[i];
            let on_disk = Stamp::of(&self.root.join(&tab.path));
            if !tab.dirty && on_disk.is_ok_and(|s| s != tab.stamp) {
                self.reload(i);
            }
        }
    }

    /// Saves tabs that have been idle, and returns when to call again.
    pub fn autosave(&mut self) -> Option<Duration> {
        let mut next: Option<Duration> = None;
        for i in 0..self.tabs.len() {
            let tab = &self.tabs[i];
            if !tab.dirty || tab.problem.is_some() {
                continue;
            }
            match AUTOSAVE_AFTER.checked_sub(tab.edited_at.elapsed()).filter(|d| !d.is_zero()) {
                Some(wait) => next = Some(next.map_or(wait, |n| n.min(wait))),
                None => {
                    self.save(i);
                }
            }
        }
        next
    }

    /// Returns whether it is safe to exit; otherwise shows the tab that is not.
    pub fn save_all(&mut self) -> bool {
        for i in 0..self.tabs.len() {
            if !self.save(i) {
                self.active = i;
                return false;
            }
        }
        true
    }

    /// Stays open if the text could not be saved.
    pub fn close(&mut self, i: usize) {
        if !self.save(i) {
            self.active = i;
            return;
        }
        self.discard(i);
    }

    /// Closes a tab without saving it.
    pub fn discard(&mut self, i: usize) {
        self.tabs.remove(i);
        if self.active > i || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }
}

/// Finds a heading or `^block` in a note.
fn locate(note: &Note, text: &str, subpath: &str) -> Option<usize> {
    if subpath.starts_with('^') {
        return text.lines().find(|l| l.trim_end().ends_with(subpath)).map(|l| l.as_ptr() as usize - text.as_ptr() as usize);
    }
    // `[[Note#Chapter#Section]]` means the innermost one.
    let heading = subpath.rsplit('#').next()?.trim().to_lowercase();
    note.headings.iter().find(|h| h.text.to_lowercase() == heading).map(|h| h.offset as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let mut w = Workspace::open_vault(dir.path(), Arc::new(|| {})).unwrap();
        settle(&mut w);
        (dir, w)
    }

    fn settle(w: &mut Workspace) {
        let start = Instant::now();
        while w.scanning || w.searching {
            assert!(start.elapsed() < Duration::from_secs(20), "background work did not finish");
            thread::sleep(Duration::from_millis(1));
            w.poll();
        }
    }

    fn type_text(w: &mut Workspace, text: &str) {
        let tab = &mut w.tabs[w.active];
        tab.text.push_str(text);
        tab.edited();
    }

    #[test]
    fn tree_puts_folders_first_and_ignores_case() {
        let (_d, mut w) = setup(&[("b.md", ""), ("A.md", ""), ("Zed/x.md", ""), ("alpha/y.md", "")]);
        let names = |w: &Workspace| w.rows.iter().map(|r| (r.depth, r.name.clone())).collect::<Vec<_>>();
        let n = |d, s: &str| (d, s.to_owned());
        assert_eq!(names(&w), [n(0, "alpha"), n(0, "Zed"), n(0, "A"), n(0, "b")]);
        w.toggle_folder("Zed");
        assert_eq!(names(&w), [n(0, "alpha"), n(0, "Zed"), n(1, "x"), n(0, "A"), n(0, "b")]);
    }

    #[test]
    fn saving_updates_backlinks() {
        let (d, mut w) = setup(&[("A.md", "a"), ("B.md", "b")]);
        w.open("A.md", None);
        type_text(&mut w, " [[B]]");
        assert!(w.save(0));
        settle(&mut w);
        assert_eq!(fs::read_to_string(d.path().join("A.md")).unwrap(), "a [[B]]");
        assert_eq!(w.index.backlinks(w.index.find("B.md").unwrap()).len(), 1);
    }

    #[test]
    fn conflicting_edits_are_never_lost() {
        let (d, mut w) = setup(&[("A.md", "a")]);
        let file = d.path().join("A.md");
        w.open("A.md", None);
        type_text(&mut w, " mine");
        fs::write(&file, "theirs, longer").unwrap();
        assert!(!w.save_all());
        w.close(0);
        assert_eq!(w.tabs.len(), 1);
        assert_eq!(w.autosave(), None);
        assert_eq!((fs::read_to_string(&file).unwrap().as_str(), w.tabs[0].text.as_str()), ("theirs, longer", "a mine"));
        assert!(w.overwrite(0));
        assert_eq!(fs::read_to_string(&file).unwrap(), "a mine");
    }

    #[test]
    fn outside_edits_reach_clean_tabs_only() {
        let (d, mut w) = setup(&[("A.md", "a"), ("B.md", "b")]);
        w.open("A.md", None);
        w.open("B.md", None);
        type_text(&mut w, " mine");
        fs::write(d.path().join("A.md"), "new a").unwrap();
        fs::write(d.path().join("B.md"), "new b").unwrap();
        settle(&mut w);
        w.scan();
        settle(&mut w);
        assert_eq!((w.tabs[0].text.as_str(), w.tabs[1].text.as_str()), ("new a", "b mine"));
    }

    #[test]
    fn following_links() {
        let (d, mut w) = setup(&[("A.md", "[[B#Two]] [[sub/New]] [[../out]]"), ("B.md", "# One\n\n## Two\n")]);
        let mut follow = |cursor| {
            w.open("A.md", None);
            w.tabs[w.active].cursor = cursor;
            w.follow_link();
            settle(&mut w);
            (w.tab().unwrap().path.clone(), w.tab().unwrap().jump, w.error.clone())
        };
        assert_eq!(follow(3), ("B.md".into(), Some(7), None));
        assert_eq!(follow(15), ("sub/New.md".into(), Some(0), None));
        let (path, _, error) = follow(28);
        assert!(path == "A.md" && error.is_some());
        assert!(!d.path().parent().unwrap().join("out.md").exists());
    }

    #[test]
    fn closing_keeps_a_valid_active_tab() {
        let (_d, mut w) = setup(&[("A.md", ""), ("B.md", ""), ("C.md", "")]);
        for p in ["A.md", "B.md", "C.md"] {
            w.open(p, None);
        }
        w.close(0);
        assert_eq!(w.tab().unwrap().path, "C.md");
        w.close(1);
        assert_eq!(w.tab().unwrap().path, "B.md");
        w.close(0);
        assert!(w.tab().is_none());
    }

    #[test]
    fn search_runs_the_latest_query() {
        let (_d, mut w) = setup(&[("A.md", "apple"), ("B.md", "banana")]);
        for q in ["a", "ap", "banana"] {
            w.search(q.into());
        }
        settle(&mut w);
        let f = w.found.unwrap();
        assert_eq!((f.query.as_str(), f.results.len()), ("banana", 1));
    }
}
