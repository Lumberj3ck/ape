//! An open vault: tabs, saving, and background work. Contains no drawing code.

use crate::fold;
use crate::canvas;
use crate::daily::Daily;
use crate::history::History;
use crate::obsidian::{NewNotes, Obsidian};
use crate::settings::write as write_file;
use crate::write::{self, content};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use ape_core::{
    Index, Link, Note, SaveError, SearchResult, Span, Stamp, body_start, create, create_folder, fill_template, field_edit, is_note, load, parse, rename, save, search,
    dates, spans, trash,
};

const AUTOSAVE_AFTER: Duration = Duration::from_secs(1);
/// How often a version of a note is kept while it changes, and for how long.
const VERSION_EVERY: Duration = Duration::from_secs(5 * 60);
const VERSION_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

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
    /// Selected bytes, in order.
    pub selection: Range<usize>,
    /// What the editor should select, without scrolling to the middle as `jump` does.
    pub select: Option<Range<usize>>,
    pub reading: bool,
    /// Headings, by their offset, whose sections are folded away.
    pub folds: Vec<usize>,
    /// What is being typed as its new name.
    pub naming: Option<String>,
    /// Set to start with naming it.
    pub name_now: bool,
    history: History,
    stamp: Stamp,
    edited_at: Instant,
}

impl Tab {
    pub fn title(&self) -> &str {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        file.rsplit_once('.').map_or(file, |(name, _)| name)
    }

    /// Whether the note starts with a heading that says its name.
    pub fn says_name(&self) -> bool {
        self.note.headings.first().is_some_and(|h| {
            let before = self.text.get(ape_core::body_start(&self.text)..h.offset as usize);
            h.level == 1 && h.text.trim().to_lowercase() == self.title().trim().to_lowercase() && before.is_some_and(|b| b.trim().is_empty())
        })
    }

    /// Whether it is a drawing in JSON rather than Markdown.
    pub fn is_canvas(&self) -> bool {
        is_canvas(&self.path)
    }

    pub fn is_base(&self) -> bool {
        self.path.ends_with(".base")
    }

    /// Whether it is something else than Markdown.
    pub fn is_plain(&self) -> bool {
        self.is_canvas() || self.is_base()
    }

    /// Call after changing `text`.
    pub fn edited(&mut self) {
        self.edited_with(None);
    }

    /// As `edited`, with what `analyse` said about the new text if that is known already.
    pub fn edited_with(&mut self, known: Option<(Note, Vec<Span>)>) {
        self.change(known, true);
    }

    fn change(&mut self, known: Option<(Note, Vec<Span>)>, typed: bool) {
        self.dirty = true;
        self.edited_at = Instant::now();
        self.note_step(typed);
        self.refresh(known);
    }

    fn note_step(&mut self, typed: bool) {
        // Canvases have their own.
        if !self.is_canvas() {
            self.history.saw(&self.text, self.selection.clone(), typed);
        }
    }

    /// Undoes the last step, or does it again.
    pub fn undo(&mut self, redo: bool) {
        if let Some((text, select)) = self.history.step(redo) {
            self.text = text;
            (self.cursor, self.selection, self.select) = (select.end, select.clone(), Some(select));
            self.change(None, false);
        }
    }

    /// Replaces part of the text and moves the cursor or selection.
    pub fn replace(&mut self, range: Range<usize>, with: &str, select: Range<usize>) {
        self.text.replace_range(range, with);
        self.change(None, false);
        self.cursor = select.end;
        self.selection = select.clone();
        self.select = Some(select);
    }

    #[cfg(test)]
    pub fn with(text: &str) -> Tab {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.md"), text).unwrap();
        let mut w = Workspace::open_vault(folder.path(), Arc::new(|| ())).unwrap();
        w.open("a.md", None);
        w.tabs.remove(0)
    }

    /// Puts marks such as `**` around the selection, or takes them away. In the middle of a word, that
    /// is the word.
    pub fn toggle_mark(&mut self, mark: &str) {
        let Range { mut start, mut end } = self.selection.clone();
        if self.text[start..end].contains('\n') {
            return self.mark_lines(mark);
        }
        let n = mark.len();
        // `*` next to another `*` is part of `**`.
        let single = |c: Option<char>| n > 1 || c != mark.chars().next();
        if start == end {
            let line = self.line(start);
            let (before, after) = (&self.text[line.start..start], &self.text[end..line.end]);
            let opened = !before.ends_with(mark) && before.matches(mark).count() % 2 == 1;
            if opened && after.starts_with(mark) && single(after[n..].chars().next()) {
                // What follows is no longer part of it.
                let at = end + n;
                (self.cursor, self.selection, self.select) = (at, at..at, Some(at..at));
                return;
            }
            let word = |c: &char| c.is_alphanumeric();
            let (left, right) = (before.chars().rev().take_while(word), after.chars().take_while(word));
            let (left, right) = (left.map(char::len_utf8).sum::<usize>(), right.map(char::len_utf8).sum::<usize>());
            if left > 0 && right > 0 {
                let at = start;
                self.selection = start - left..end + right;
                let long = self.text.len();
                self.toggle_mark(mark);
                let at = if self.text.len() > long { at + n } else { at - n };
                (self.cursor, self.selection, self.select) = (at, at..at, Some(at..at));
                return;
            }
        } else {
            // Spaces at the ends would keep the marks from being some, and so would a bullet.
            let line = self.line(start);
            start = start.max((line.start + content(&self.text[line])).min(end));
            let inner = &self.text[start..end];
            if inner.trim().is_empty() {
                return;
            }
            start += inner.len() - inner.trim_start().len();
            end -= inner.len() - inner.trim_end().len();
        }
        let outside = self.text[..start].ends_with(mark) && self.text[end..].starts_with(mark);
        if outside && single(self.text[..start - n].chars().next_back()) && single(self.text[end + n..].chars().next()) {
            let inner = self.text[start..end].to_owned();
            return self.replace(start - n..end + n, &inner, start - n..end - n);
        }
        let inner = &self.text[start..end];
        if inner.len() >= 2 * n && inner.starts_with(mark) && inner.ends_with(mark) && single(inner[n..].chars().next()) {
            let inner = inner[n..inner.len() - n].to_owned();
            return self.replace(start..end, &inner, start..start + inner.len());
        }
        let new = format!("{mark}{inner}{mark}");
        self.replace(start..end, &new, start + n..end + n);
    }

    /// The same for each of the selected lines, since marks end with their paragraph or item.
    fn mark_lines(&mut self, mark: &str) {
        let Range { start, end } = self.selection.clone();
        let mut parts = Vec::new();
        let mut at = start;
        for piece in self.text[start..end].split('\n') {
            let line = self.line(at);
            let from = at.max(line.start + content(&self.text[line])).min(at + piece.len());
            let inner = &self.text[from..at + piece.len()];
            if !inner.trim().is_empty() {
                let from = from + inner.len() - inner.trim_start().len();
                parts.push(from..from + inner.trim().len());
            }
            at += piece.len() + 1;
        }
        let n = mark.len();
        let is_marked = |p: &Range<usize>| p.len() > 2 * n && self.text[p.clone()].starts_with(mark) && self.text[p.clone()].ends_with(mark);
        let off = parts.iter().all(is_marked);
        let mut text = self.text[start..end].to_owned();
        for p in parts.into_iter().rev() {
            let inner = &self.text[p.clone()];
            let new = if off { inner[n..inner.len() - n].to_owned() } else if is_marked(&p) { continue } else { format!("{mark}{inner}{mark}") };
            text.replace_range(p.start - start..p.end - start, &new);
        }
        let to = start + text.len();
        self.replace(start..end, &text, start..to);
    }

    /// Takes away every mark in the selection, and those right around it.
    pub fn clear_marks(&mut self) {
        let Range { mut start, mut end } = self.selection.clone();
        let mark = |c: char| "*_~=`".contains(c);
        let (before, after) = (&self.text[..start], &self.text[end..]);
        let same = before.chars().rev().zip(after.chars()).take_while(|(a, b)| a == b && mark(*a)).count();
        // All of these are one byte long.
        (start, end) = (start - same, end + same);
        let marks = |s: &&Span| s.style.markup && s.range.start < end && start < s.range.end;
        let mut new = String::new();
        let mut at = start;
        for span in self.spans.iter().filter(marks) {
            let range = span.range.start.max(start)..span.range.end.min(end);
            if !self.text[range.clone()].is_empty() && self.text[range.clone()].chars().all(mark) {
                new += &self.text[at..range.start];
                at = range.end;
            }
        }
        new += &self.text[at..end];
        self.replace(start..end, &new, start..start + new.len());
    }

    /// Makes the line with the cursor a heading of this level, or plain text with 0.
    pub fn set_heading(&mut self, level: usize) {
        let line = self.line(self.cursor);
        let text = &self.text[line.clone()];
        let old = text.bytes().take_while(|b| *b == b'#').count();
        let item = !text.trim_start().starts_with('>') && !list_marker(text).is_empty();
        // It takes the place of a bullet.
        let gone = if (1..=6).contains(&old) && text[old..].starts_with(' ') { old + 1 } else if item && level > 0 { content(text) } else { 0 };
        let new = if level > 0 { "#".repeat(level) + " " } else { String::new() };
        let at = self.cursor.max(line.start + gone) + new.len() - gone;
        self.replace(line.start..line.start + gone, &new, at..at);
    }

    /// Folds the section of a heading, or opens it again.
    pub fn fold(&mut self, heading: usize) {
        if let Some(i) = self.folds.iter().position(|f| *f == heading) {
            self.folds.remove(i);
        } else if let Some(range) = fold::section(&self.text, &self.note.headings, heading) {
            self.folds.push(heading);
            self.leave(&range);
        }
    }

    /// Folds every section, or none.
    pub fn fold_all(&mut self, fold: bool) {
        self.folds.clear();
        if fold {
            let headings = self.note.headings.iter().map(|h| h.offset as usize);
            self.folds = headings.filter(|h| fold::section(&self.text, &self.note.headings, *h).is_some()).collect();
            for range in fold::hidden(&self.text, &self.note.headings, &self.folds) {
                self.leave(&range);
            }
        }
    }

    /// Takes the cursor out of what was just folded, to the end of its heading.
    fn leave(&mut self, range: &Range<usize>) {
        if fold::hides(range, self.selection.start, &self.text) || fold::hides(range, self.selection.end, &self.text) {
            let at = range.start - 1;
            (self.cursor, self.selection, self.select) = (at, at..at, Some(at..at));
        }
    }

    pub fn line(&self, at: usize) -> Range<usize> {
        let start = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        start..self.text[at..].find('\n').map_or(self.text.len(), |i| at + i)
    }

    /// Checks or unchecks the selected tasks. Lines that are none become some first.
    pub fn toggle_tasks(&mut self) {
        let Range { start, end } = self.selection.clone();
        if !self.text[start..end].contains('\n') {
            return self.toggle_task(self.cursor);
        }
        let mut lines = Vec::new();
        let mut at = self.line(start).start;
        while at < end {
            let line = self.line(at);
            at = line.end + 1;
            if !self.text[line.clone()].trim().is_empty() {
                lines.push(line.start);
            }
        }
        // `None` for what is no task yet.
        let done = |at: &usize| {
            let text = &self.text[self.line(*at)];
            let after = text[list_marker(text).end..].strip_prefix('[').filter(|_| !list_marker(text).is_empty());
            after.and_then(|a| a.chars().next().filter(|c| a[c.len_utf8()..].starts_with(']'))).map(|c| c != ' ')
        };
        let wanted = lines.iter().map(done).min().flatten();
        lines.retain(|l| done(l) == wanted);
        let (before, long) = (self.selection.clone(), self.text.len());
        self.history.hold(true);
        for at in lines.into_iter().rev() {
            self.toggle_task(at);
        }
        self.history.hold(false);
        let to = (before.end + self.text.len()).saturating_sub(long).max(before.start);
        self.selection = before.clone();
        self.note_step(false);
        (self.cursor, self.selection, self.select) = (to, before.start..to, Some(before.start..to));
    }

    /// Checks or unchecks the task on this line, or turns the line into a task.
    pub fn toggle_task(&mut self, at: usize) {
        let line = self.line(at);
        let text = &self.text[line.clone()];
        let marker = list_marker(text);
        // With dates and repeated tasks there is more to do.
        let today = jiff::ZonedDateTime::now().date();
        if !marker.is_empty() && let Some(new) = ape_core::tasks::check(text, today) && new.len() != text.len() {
            // Keep the cursor on the same text; what repeats comes in above it.
            let added = new.rfind('\n').map_or(0, |i| i + 1);
            let at = match self.cursor {
                at if at < line.start => at,
                at if at <= line.end => (at + added).min(line.start + new.len()),
                at => (at + new.len()) - line.len(),
            };
            return self.replace(line, &new, at..at);
        }
        let after = &text[marker.end..];
        let state = after.strip_prefix('[').and_then(|r| r.chars().next()).filter(|c| after[1 + c.len_utf8()..].starts_with(']'));
        let (range, new) = match state {
            Some(state) => (marker.end + 1..marker.end + 1 + state.len_utf8(), if state == ' ' { "x" } else { " " }),
            _ if marker.is_empty() => (marker.end..marker.end, "- [ ] "),
            _ => (marker.end..marker.end, "[ ] "),
        };
        let range = line.start + range.start..line.start + range.end;
        // Keep the cursor on the same text.
        let grown = new.len() - range.len();
        let at = if self.cursor >= range.end { self.cursor + grown } else { self.cursor };
        self.replace(range, new, at..at);
    }

    /// A list item with everything below it that is further in, and how far in it is itself.
    pub fn item(&self, at: usize) -> Option<(Range<usize>, usize)> {
        let line = self.line(at);
        let deep = |line: &str| line.chars().take_while(|c| [' ', '\t'].contains(c)).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        let text = &self.text[line.clone()];
        let own = deep(text);
        if self.is_plain() || list_marker(text).is_empty() || text.trim_start().starts_with('>') {
            return None;
        }
        let mut end = line.end;
        while end < self.text.len() {
            let next = self.line(end + 1);
            let text = &self.text[next.clone()];
            if text.trim().is_empty() || deep(text) <= own {
                break;
            }
            end = next.end;
        }
        Some((line.start..end, own))
    }

    /// The items to swap: the one with the cursor, and the one before or after it in its list.
    fn neighbors(&self, up: bool) -> Option<(Range<usize>, Range<usize>)> {
        let (item, deep) = self.item(self.selection.start)?;
        if self.selection.end > item.end {
            return None;
        }
        if !up {
            if item.end == self.text.len() {
                return None;
            }
            let (next, d) = self.item(item.end + 1)?;
            return (d == deep).then_some((item, next));
        }
        let mut at = item.start;
        while at > 0 {
            at = self.line(at - 1).start;
            let (before, d) = self.item(at)?;
            if d <= deep {
                return (d == deep && before.end + 1 == item.start).then_some((item, before));
            }
        }
        None
    }

    /// Swaps the lines with the cursor or selection and the one above or below. List items move
    /// with what belongs to them.
    pub fn move_lines(&mut self, up: bool) {
        if let Some((item, other)) = self.neighbors(up) {
            return write::swap(self, item, other, up);
        }
        let lines = self.line(self.selection.start).start..self.line(self.selection.end).end;
        let other = if up {
            if lines.start == 0 {
                return;
            }
            self.line(lines.start - 1)
        } else {
            if lines.end == self.text.len() {
                return;
            }
            self.line(lines.end + 1)
        };
        write::swap(self, lines, other, up);
    }

    /// Makes the line a heading, or a smaller one, and plain text after the third level.
    pub fn next_heading(&mut self) {
        let text = &self.text[self.line(self.cursor)];
        let level = text.bytes().take_while(|b| *b == b'#').count();
        let old = if text[level..].starts_with(' ') { level } else { 0 };
        self.set_heading(if old < 3 { old + 1 } else { 0 });
    }

    pub fn delete_lines(&mut self) {
        write::delete_lines(self);
    }

    fn refresh(&mut self, known: Option<(Note, Vec<Span>)>) {
        if self.is_plain() {
            self.spans = plain_spans(&self.text);
        } else {
            (self.note, self.spans) = known.unwrap_or_else(|| (parse(&self.text), spans(&self.text)));
        }
        self.version += 1;
    }
}

/// Creates a folder that only this user can look into.
fn make_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)
}

/// Returns freed memory to the system. A scan needs a lot for a short time, which the allocator
/// would otherwise keep.
fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(keep: usize) -> std::ffi::c_int;
        }
        // SAFETY: glibc allows this at any time and from any thread.
        unsafe { malloc_trim(0) };
    }
}

pub fn is_canvas(path: &str) -> bool {
    path.ends_with(".canvas")
}

/// Whether a file that is not a note opens in a tab.
pub fn has_view(path: &str) -> bool {
    is_canvas(path) || path.ends_with(".base")
}

/// All of a text as it is, in the font for code.
pub fn plain_spans(text: &str) -> Vec<Span> {
    let style = ape_core::Style { code: true, ..Default::default() };
    if text.is_empty() { Vec::new() } else { vec![Span { range: 0..text.len(), style }] }
}

/// The bullet or number that starts a list item, after any indentation. Empty where there is
/// none, at the place it would be.
pub fn list_marker(line: &str) -> Range<usize> {
    let start = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
    let rest = &line[start..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let len = match rest.as_bytes().get(digits) {
        Some(b'-' | b'*' | b'+') if digits == 0 => 1,
        Some(b'.' | b')') if (1..=9).contains(&digits) => digits + 1,
        _ => return start..start,
    };
    if rest[len..].starts_with([' ', '\t']) { start..start + len + 1 } else { start..start }
}

/// How the notes of days are called.
#[derive(Clone, Default)]
pub struct DailyNames {
    format: String,
    folder: Option<String>,
    template: Option<String>,
}

impl DailyNames {
    pub fn new(daily: &Daily) -> DailyNames {
        let get = |text: &str| Some(text.trim()).filter(|s| !s.is_empty()).map(str::to_owned);
        let folder = get(&daily.folder).map(|f| f.trim_matches('/').to_owned()).filter(|f| !f.is_empty());
        DailyNames { format: get(&daily.format).unwrap_or_else(|| "YYYY-MM-DD".into()), folder, template: get(&daily.template) }
    }

    /// Without `.md`.
    pub fn path(&self, day: &jiff::ZonedDateTime) -> String {
        let name = dates::format(day, &self.format);
        self.folder.as_ref().map_or(name.clone(), |f| format!("{f}/{name}"))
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
    /// The change count when it began, and `None` when nothing changed.
    Scanned(u64, Result<Option<Arc<Index>>, String>),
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
    /// What Obsidian's settings say.
    pub vault: Obsidian,
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// Visible lines of the file tree.
    pub rows: Vec<Row>,
    pub found: Option<Found>,
    pub error: Option<String>,
    /// Something worth telling that is not a problem.
    pub notice: Option<String>,
    /// Folders without any files, which the index does not know.
    empty_folders: Vec<String>,
    /// Whether new tabs start in the reading view.
    pub open_reading: bool,
    /// Where earlier versions of notes are kept, if they are.
    pub versions: Option<PathBuf>,
    /// Paths visited, and the place in them.
    history: Vec<String>,
    place: usize,
    /// What was looked at last, the latest first.
    pub recent: Vec<String>,
    /// Tabs that were closed, and where the cursor was.
    closed: Vec<(String, usize)>,
    /// Counts renames and similar changes, which make a running scan out of date.
    changes: u64,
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
            vault: Obsidian::default(),
            tabs: Vec::new(),
            active: 0,
            rows: Vec::new(),
            found: None,
            error: None,
            notice: None,
            empty_folders: Vec::new(),
            versions: None,
            open_reading: false,
            history: Vec::new(),
            place: 0,
            recent: Vec::new(),
            closed: Vec::new(),
            changes: 0,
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

    pub fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.wake.clone()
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
        let (root, previous, first, changes) = (self.root.clone(), self.index.clone(), !self.loaded, self.changes);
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
            send(Message::Scanned(changes, match Index::scan(&root, Some(&previous)) {
                Ok(new) if new.entries == previous.entries => Ok(None),
                Ok(new) => {
                    if let Err(e) = new.write_cache(&root) {
                        eprintln!("ape: could not save the index: {e}");
                    }
                    Ok(Some(Arc::new(new)))
                }
                Err(e) => Err(format!("Could not read the vault: {e}")),
            }));
            drop(previous);
            give_back_memory();
        });
    }

    /// Takes in finished background work.
    pub fn poll(&mut self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Cached(index) if !self.loaded => {
                    self.loaded = true;
                    self.set_index(index);
                }
                Message::Cached(_) => {}
                Message::Scanned(changes, _) if changes != self.changes => {
                    self.scanning = false;
                    self.scan_again = false;
                    self.scan();
                }
                Message::Scanned(_, result) => {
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
        let (root, index, ignored) = (self.root.clone(), self.index.clone(), self.vault.ignored.clone());
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        thread::spawn(move || {
            let mut results = search(&root, &index, &query);
            results.retain(|r| !ignored.has(&index.entries[r.entry].path));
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
        self.empty_folders.retain(|f| self.root.join(f).is_dir());
        for path in &self.empty_folders {
            let mut folder = &mut self.tree;
            for name in path.split('/') {
                folder = folder.folders.entry((name.to_lowercase(), name.to_owned())).or_default();
            }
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

    /// Opens the folders that lead to a file.
    fn reveal(&mut self, path: &str) {
        let mut added = false;
        for (i, _) in path.match_indices('/') {
            added |= self.open_folders.insert(path[..i].to_owned());
        }
        if added {
            self.build_rows();
        }
    }

    /// Shows a note, reusing its tab if there is one.
    pub fn open(&mut self, path: &str, at: Option<usize>) {
        self.show(path, at);
        if self.tab().is_some_and(|t| t.path == path) && self.history.get(self.place).is_none_or(|p| p != path) {
            self.history.truncate(self.place + 1);
            self.history.push(path.to_owned());
            self.place = self.history.len() - 1;
        }
    }

    /// Moves through the notes visited, skipping any that are gone.
    pub fn travel(&mut self, back: bool) {
        let mut at = self.place;
        loop {
            at = if back { at.wrapping_sub(1) } else { at + 1 };
            let Some(path) = self.history.get(at).cloned() else { return };
            if self.root.join(&path).is_file() {
                self.place = at;
                return self.show(&path, None);
            }
        }
    }

    fn show(&mut self, path: &str, at: Option<usize>) {
        (self.error, self.notice) = (None, None);
        self.reveal(path);
        if let Some(i) = self.tabs.iter().position(|t| t.path == path) {
            self.active = i;
            self.tabs[i].jump = at.or(self.tabs[i].jump);
            return self.looked_at(path);
        }
        match load(&self.root.join(path)) {
            Ok((text, stamp)) => {
                let start = body_start(&text);
                // Typing before the first heading's `#` would make it none.
                let start = start + content(text[start..].lines().next().unwrap_or(""));
                let select = at.is_none().then_some(start..start);
                let mut tab = Tab {
                    path: path.to_owned(),
                    text,
                    note: Note::default(),
                    spans: Vec::new(),
                    version: 0,
                    dirty: false,
                    problem: None,
                    jump: at,
                    cursor: 0,
                    selection: 0..0,
                    select,
                    // What a base shows is of more use than how it is written.
                    reading: self.open_reading || path.ends_with(".base"),
                    folds: Vec::new(),
                    naming: None,
                    name_now: false,
                    history: History::default(),
                    stamp,
                    edited_at: Instant::now(),
                };
                tab.note_step(false);
                tab.refresh(None);
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
                self.looked_at(path);
            }
            Err(e) => self.error = Some(format!("Could not open {path}: {e}")),
        }
    }

    fn looked_at(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(30);
    }

    /// Follows the link under the cursor. Returns a file that is not a note, for the caller to
    /// open. A link to a missing note creates it.
    pub fn follow_link(&mut self) -> Option<String> {
        let tab = self.tab()?;
        let at = tab.cursor as u32;
        let link = tab.note.links.iter().find(|l| (l.offset..=l.end).contains(&at)).cloned()?;
        self.follow(&link)
    }

    /// Follows a link written as `Note#Part`.
    pub fn follow_target(&mut self, target: &str, wiki: bool) -> Option<String> {
        let (target, subpath) = target.split_once('#').map_or((target, None), |(t, s)| (t, Some(s.to_owned())));
        self.follow(&Link { target: target.to_owned(), subpath, embed: false, wiki, offset: 0, end: 0 })
    }

    fn follow(&mut self, link: &Link) -> Option<String> {
        let tab = self.tab()?;
        let path = tab.path.clone();
        if link.target.is_empty() {
            let at = link.subpath.as_ref().and_then(|s| locate(&tab.note, &tab.text, s));
            self.open(&path, at);
            return None;
        }
        // A brand new note may not be indexed yet.
        let from = self.index.find(&path);
        match from.and_then(|from| self.index.resolve(&link.target, from)) {
            Some(i) if self.index.entries[i].note.is_some() => {
                let path = self.index.entries[i].path.clone();
                self.open(&path, None);
                if let (Some(subpath), Some(tab)) = (&link.subpath, self.tabs.get_mut(self.active)) {
                    tab.jump = locate(&tab.note, &tab.text, subpath);
                }
            }
            Some(i) if has_view(&self.index.entries[i].path) => {
                let path = self.index.entries[i].path.clone();
                self.open(&path, None);
            }
            Some(i) => return Some(self.index.entries[i].path.clone()),
            None if from.is_none() || !self.loaded => {
                self.error = Some("The vault is still being indexed; try again in a moment".into());
            }
            None if link.wiki && !link.embed => {
                let name = self.place_for(&link.target);
                self.create(&name);
            }
            None => self.error = Some(format!("{} does not exist", link.target)),
        }
        None
    }

    /// Renames or moves a note, attachment or folder. Links to it are updated.
    pub fn rename(&mut self, from: &str, to: &str) {
        (self.error, self.notice) = (None, None);
        if from == to || !self.settle() {
            return;
        }
        let report = match rename(&self.root, &self.index, from, to) {
            Ok(report) => report,
            Err(e) => return self.error = Some(format!("Could not rename {from}: {e}")),
        };
        let moved = |path: &str| match path.strip_prefix(from) {
            Some("") => Some(to.to_owned()),
            Some(rest) if rest.starts_with('/') => Some(format!("{to}{rest}")),
            _ => None,
        };
        let change = |path: &mut String| {
            if let Some(new) = moved(path) {
                *path = new;
            }
        };
        self.tabs.iter_mut().for_each(|t| change(&mut t.path));
        if let Some(v) = &self.versions && v.join(from).is_dir() && !v.join(to).exists() {
            let to = v.join(to);
            let _ = make_private(to.parent().unwrap_or(v)).and_then(|()| std::fs::rename(v.join(from), to));
        }
        self.history.iter_mut().for_each(change);
        self.recent.iter_mut().for_each(change);
        self.closed.iter_mut().for_each(|c| change(&mut c.0));
        self.empty_folders.iter_mut().for_each(change);
        self.open_folders = self.open_folders.drain().map(|p| moved(&p).unwrap_or(p)).collect();
        if let Err(e) = self.change_bookmarks(&mut |b| {
            if let Some(new) = b["path"].as_str().and_then(moved) {
                b["path"] = new.into();
            }
            true
        }) {
            self.error = Some(format!("Could not update the bookmarks: {e}"));
        }
        if let Some((path, why)) = report.failed.first() {
            self.error = Some(format!("Links in {} notes could not be updated, for example {path}: {why}", report.failed.len()));
        }
        let on_canvases = self.update_canvases(&moved);
        match report.updated.len() + on_canvases {
            0 => {}
            1 => self.notice = Some("Updated links in 1 file".into()),
            n => self.notice = Some(format!("Updated links in {n} files")),
        }
        self.refresh_now();
        self.reload_changed();
    }

    /// Gives a tag another name in every note.
    pub fn rename_tag(&mut self, from: &str, to: &str) {
        (self.error, self.notice) = (None, None);
        if !self.settle() {
            return;
        }
        let report = match ape_core::rename_tag(&self.root, &self.index, from, to) {
            Ok(report) => report,
            Err(e) => return self.error = Some(format!("Could not rename #{from}: {e}")),
        };
        self.notice = Some(match report.updated.len() {
            1 => "Changed the tag in 1 note".into(),
            n => format!("Changed the tag in {n} notes"),
        });
        if let Some((path, why)) = report.failed.first() {
            self.error = Some(format!("The tag could not be changed in {} notes, for example {path}: {why}", report.failed.len()));
        }
        self.refresh_now();
        self.reload_changed();
    }

    /// Corrects the paths on canvases after something moved. Returns how many changed.
    fn update_canvases(&mut self, moved: &dyn Fn(&str) -> Option<String>) -> usize {
        let mut changed = 0;
        for entry in self.index.entries.iter().filter(|e| is_canvas(&e.path)) {
            let path = self.root.join(moved(&entry.path).unwrap_or_else(|| entry.path.clone()));
            let result = load(&path).map_err(SaveError::from).and_then(|(text, stamp)| match canvas::renamed(&text, moved) {
                Some(new) => save(&path, &new, Some(stamp)).map(|_| 1),
                None => Ok(0),
            });
            match result {
                Ok(n) => changed += n,
                Err(e) => self.error = Some(format!("The cards in {} could not be updated: {e}", entry.path)),
            }
        }
        changed
    }

    /// Moves a file or folder to the desktop's trash.
    pub fn trash(&mut self, path: &str) {
        (self.error, self.notice) = (None, None);
        let inside = |p: &str| p.strip_prefix(path).is_some_and(|r| r.is_empty() || r.starts_with('/'));
        // The trash should hold the latest text.
        for i in 0..self.tabs.len() {
            if inside(&self.tabs[i].path) && !self.save(i) {
                self.active = i;
                return;
            }
        }
        if let Err(e) = trash(&self.root, path, self.vault.own_trash) {
            return self.error = Some(format!("Could not move {path} to the trash: {e}"));
        }
        for i in (0..self.tabs.len()).rev() {
            if inside(&self.tabs[i].path) {
                self.discard(i);
            }
        }
        self.refresh_now();
    }

    pub fn create_folder(&mut self, path: &str) {
        match create_folder(&self.root, path) {
            Ok(()) => {
                let path = path.trim().trim_matches('/').to_owned();
                self.reveal(&path);
                self.empty_folders.push(path);
                self.set_index(self.index.clone());
            }
            Err(e) => self.error = Some(format!("Could not create {path}: {e}")),
        }
    }

    /// Saves everything and brings the index up to date at once. Returns whether that worked.
    fn settle(&mut self) -> bool {
        if !self.loaded {
            self.error = Some("The vault is still being indexed; try again in a moment".into());
            return false;
        }
        if !self.save_all() {
            return false;
        }
        self.refresh_now();
        self.error.is_none()
    }

    fn refresh_now(&mut self) {
        self.changes += 1;
        match Index::scan(&self.root, Some(&self.index)) {
            Ok(index) => {
                self.set_index(Arc::new(index));
                // Writes the new index to disk, among other things.
                self.scan();
            }
            Err(e) => self.error = Some(format!("Could not read the vault: {e}")),
        }
    }

    /// A settings file in the format that Obsidian uses, so that a vault can be used with both.
    pub(crate) fn vault_settings(&self, name: &str) -> std::io::Result<Value> {
        match std::fs::read(self.root.join(".obsidian").join(name)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
            Err(e) => Err(e),
        }
    }

    /// The path of the daily note of a day, without its ending, and its template.
    pub fn daily_names(&self) -> std::io::Result<DailyNames> {
        Ok(DailyNames::new(&self.daily()?))
    }

    /// Opens the note for a day, creating it from its template if needed.
    pub fn daily_note(&mut self, now: &jiff::ZonedDateTime) {
        let names = match self.daily_names() {
            Ok(n) => n,
            Err(e) => return self.error = Some(format!("Could not read the daily note settings: {e}")),
        };
        let path = names.path(now);
        let exists = self.root.join(format!("{path}.md")).exists();
        self.create(&path);
        if let (false, Some(template), None) = (exists, names.template.as_deref(), &self.error) {
            self.insert_template(template, now);
        }
    }

    /// Adds a line to the end of today's note without opening it.
    pub fn capture(&mut self, line: &str, now: &jiff::ZonedDateTime) {
        (self.error, self.notice) = (None, None);
        let names = match self.daily_names() {
            Ok(n) => n,
            Err(e) => return self.error = Some(format!("Could not read the daily note settings: {e}")),
        };
        let name = names.path(now);
        let path = format!("{name}.md");
        let add = |text: &str| format!("{}{line}\n", if text.is_empty() || text.ends_with('\n') { "" } else { "\n" });
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.path == path) {
            let (end, selection) = (tab.text.len(), tab.selection.clone());
            tab.replace(end..end, &add(&tab.text), selection);
            return self.notice = Some(format!("Added to {}", tab.title()));
        }
        let file = self.root.join(&path);
        let title = name.rsplit('/').next().unwrap_or(&name);
        let result = if file.exists() {
            load(&file).map_err(|e| e.to_string())
        } else {
            let template = names.template.as_deref().map_or(Ok(String::new()), |t| {
                let t = if is_note(t) { t.to_owned() } else { format!("{t}.md") };
                load(&self.root.join(&t)).map(|(text, _)| text).map_err(|e| format!("the template {t}: {e}"))
            });
            template.and_then(|t| {
                create(&self.root, &name).map_err(|e| e.to_string())?;
                let (_, stamp) = load(&file).map_err(|e| e.to_string())?;
                Ok((fill_template(&t, title, &|f| dates::format(now, f)), stamp))
            })
        };
        match result.and_then(|(text, stamp)| save(&file, &format!("{text}{}", add(&text)), Some(stamp)).map_err(|e| e.to_string())) {
            Ok(_) => {
                self.notice = Some(format!("Added to {title}"));
                self.scan();
            }
            Err(e) => self.error = Some(format!("Could not add to {path}: {e}")),
        }
    }

    /// Notes in the templates folder.
    pub fn templates(&self) -> Vec<String> {
        let folder = self.daily().map(|d| d.templates).unwrap_or_default();
        let folder = Some(folder.trim_matches('/')).filter(|f| !f.is_empty()).unwrap_or("Templates").to_owned() + "/";
        self.index.entries.iter().filter(|e| e.note.is_some() && e.path.starts_with(&folder)).map(|e| e.path.clone()).collect()
    }

    pub fn insert_template(&mut self, path: &str, now: &jiff::ZonedDateTime) {
        let path = if is_note(path) { path.to_owned() } else { format!("{path}.md") };
        let template = match load(&self.root.join(&path)) {
            Ok((text, _)) => text,
            Err(e) => return self.error = Some(format!("Could not read the template {path}: {e}")),
        };
        let Some(tab) = self.tabs.get_mut(self.active).filter(|t| !t.is_plain()) else { return };
        let text = fill_template(&template, tab.title(), &|f| dates::format(now, f));
        let at = tab.selection.clone();
        let end = at.start + text.len();
        tab.replace(at, &text, end..end);
    }

    fn change_bookmarks(&mut self, change: &mut dyn FnMut(&mut Value) -> bool) -> std::io::Result<()> {
        fn walk(parent: &mut Value, change: &mut dyn FnMut(&mut Value) -> bool) {
            if let Some(items) = parent.get_mut("items").and_then(Value::as_array_mut) {
                items.retain_mut(&mut *change);
                items.iter_mut().for_each(|i| walk(i, change));
            }
        }
        let old = self.vault_settings("bookmarks.json")?;
        let mut new = old.clone();
        walk(&mut new, change);
        if new == old {
            return Ok(());
        }
        write_file(&self.root.join(".obsidian/bookmarks.json"), &serde_json::to_vec_pretty(&new)?)
    }

    /// Titles and paths of bookmarked files.
    pub fn bookmarks(&self) -> Vec<(String, String)> {
        fn walk(items: &Value, out: &mut Vec<(String, String)>) {
            for i in items.as_array().into_iter().flatten() {
                if let ("file", Some(path)) = (i["type"].as_str().unwrap_or_default(), i["path"].as_str()) {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    let title = i["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(name.strip_suffix(".md").unwrap_or(name));
                    out.push((title.to_owned(), path.to_owned()));
                }
                walk(&i["items"], out);
            }
        }
        let mut out = Vec::new();
        walk(&self.vault_settings("bookmarks.json").unwrap_or_default()["items"], &mut out);
        out
    }

    pub fn toggle_bookmark(&mut self, now: &jiff::ZonedDateTime) {
        let Some(path) = self.tab().map(|t| t.path.clone()) else { return };
        let result = if self.bookmarks().iter().any(|b| b.1 == path) {
            self.change_bookmarks(&mut |b| b["type"] != "file" || b["path"] != path.as_str())
        } else {
            self.vault_settings("bookmarks.json").and_then(|mut all| {
                let new = json!({ "type": "file", "ctime": now.timestamp().as_millisecond(), "path": path });
                match all["items"].as_array_mut() {
                    Some(items) => items.push(new),
                    None => all["items"] = json!([new]),
                }
                write_file(&self.root.join(".obsidian/bookmarks.json"), &serde_json::to_vec_pretty(&all)?)
            })
        };
        if let Err(e) = result {
            self.error = Some(format!("Could not change the bookmarks: {e}"));
        }
    }

    /// Tags in the vault with how many notes have them, in alphabetical order.
    pub fn tags(&self) -> Vec<(String, usize)> {
        let mut all: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for note in self.index.entries.iter().filter_map(|e| e.note.as_ref()) {
            for tag in &note.tags {
                all.entry(tag.to_lowercase()).or_insert_with(|| (tag.clone(), 0)).1 += 1;
            }
        }
        all.into_values().collect()
    }

    /// Checks or unchecks a task in any note, if it still says the same.
    pub fn check_task(&mut self, path: &str, at: usize, raw: &str) {
        self.error = None;
        let place = |text: &str| {
            let fits = |i: usize| text.get(i..).is_some_and(|t| t.starts_with('[') && t.get(3..).and_then(|t| t.lines().next()).is_some_and(|l| l.trim() == raw));
            // It may have moved since the vault was read.
            fits(at).then_some(at).or_else(|| text.match_indices('[').map(|(i, _)| i).filter(|i| fits(*i)).min_by_key(|i| i.abs_diff(at)))
        };
        let changed = format!("The task in {path} has changed since this list was made");
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.path == path) {
            match place(&tab.text) {
                Some(at) => tab.toggle_task(at),
                None => self.error = Some(changed),
            }
            return;
        }
        let file = self.root.join(path);
        let result = load(&file).map_err(SaveError::from).and_then(|(text, stamp)| {
            let Some(at) = place(&text) else { return Ok(false) };
            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
            let Some(new) = ape_core::tasks::check(&text[start..end], jiff::ZonedDateTime::now().date()) else { return Ok(false) };
            save(&file, &format!("{}{new}{}", &text[..start], &text[end..]), Some(stamp)).map(|_| true)
        });
        match result {
            Ok(true) => self.scan(),
            Ok(false) => {
                self.error = Some(changed);
                self.scan();
            }
            Err(e) => self.error = Some(format!("Could not change {path}: {e}")),
        }
    }

    /// Changes a property of a note, or takes it away.
    pub fn set_property(&mut self, path: &str, name: &str, value: Option<&ape_core::Value>) {
        self.error = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.path == path) {
            let (range, text) = field_edit(&tab.text, name, value);
            let grown = text.len() as isize - range.len() as isize;
            let moved = |at: usize| if at >= range.end { at.saturating_add_signed(grown) } else { at.min(range.start) };
            let at = moved(tab.selection.start)..moved(tab.selection.end);
            tab.text.replace_range(range, &text);
            (tab.cursor, tab.selection) = (at.end, at);
            return tab.edited();
        }
        let file = self.root.join(path);
        let result = load(&file).map_err(SaveError::from).and_then(|(mut text, stamp)| {
            let (range, new) = field_edit(&text, name, value);
            text.replace_range(range, &new);
            save(&file, &text, Some(stamp))
        });
        match result {
            Ok(_) => self.scan(),
            Err(e) => self.error = Some(format!("Could not change {path}: {e}")),
        }
    }

    /// Copies a file into the vault and embeds it at the cursor.
    pub fn attach(&mut self, file: &Path) {
        let name = file.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        match (name, std::fs::File::open(file)) {
            (Some(name), Ok(source)) => self.attach_from(&name, source),
            (None, _) => self.error = Some(format!("Could not add {}: its name cannot be read", file.display())),
            (_, Err(e)) => self.error = Some(format!("Could not add {}: {e}", file.display())),
        }
    }

    /// The same for what is not a file yet.
    pub fn attach_from(&mut self, name: &str, source: impl std::io::Read) {
        if self.tab().is_none() {
            return;
        }
        match self.copy_in(name, source) {
            Ok(path) => {
                self.refresh_now();
                let tab = &self.tabs[self.active];
                let link = match (self.index.find(&path), self.index.find(&tab.path)) {
                    (Some(target), Some(from)) => self.vault.links.to(&self.index, target, from),
                    _ => format!("[[{path}]]"),
                };
                let tab = &mut self.tabs[self.active];
                if tab.is_canvas() {
                    match canvas::with_file(&tab.text, &path) {
                        Ok(text) => {
                            tab.text = text;
                            tab.edited();
                        }
                        Err(e) => self.error = Some(format!("This canvas cannot be read: {e}")),
                    }
                    return;
                }
                let (at, text) = (tab.selection.end, format!("!{link}"));
                tab.replace(at..at, &text, at + text.len()..at + text.len());
            }
            Err(e) => self.error = Some(format!("Could not add {name}: {e}")),
        }
    }

    fn copy_in(&self, name: &str, mut source: impl std::io::Read) -> std::io::Result<String> {
        let settings = self.vault_settings("app.json")?;
        let folder = settings["attachmentFolderPath"].as_str().unwrap_or("/");
        let here = self.tab().and_then(|t| t.path.rsplit_once('/')).map_or("", |(d, _)| d);
        // `./x` is next to the note.
        let folder = match folder.strip_prefix("./").or((folder == ".").then_some("")) {
            Some(rest) => format!("{here}/{rest}"),
            None => folder.to_owned(),
        };
        let folder = folder.trim_matches('/');
        if folder.split('/').any(|p| p == "..") {
            return Err(std::io::Error::other("the attachment folder is outside the vault"));
        }
        let (stem, extension) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
        std::fs::create_dir_all(self.root.join(folder))?;
        for n in 0.. {
            let name = if n == 0 { name.to_owned() } else { format!("{stem} {n}{extension}") };
            let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            match std::fs::File::create_new(self.root.join(&path)) {
                Ok(mut new) => {
                    std::io::copy(&mut source, &mut new)?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    /// The folder for new notes. Empty for the top of the vault.
    pub fn new_folder(&self) -> String {
        match &self.vault.new_notes {
            NewNotes::Root => String::new(),
            NewNotes::Beside => self.tab().and_then(|t| t.path.rsplit_once('/')).map_or(String::new(), |(d, _)| d.to_owned()),
            NewNotes::Folder(folder) => folder.clone(),
        }
    }

    /// Where a new note with this name goes, if the name does not say it.
    pub fn place_for(&self, name: &str) -> String {
        let folder = self.new_folder();
        let name = name.trim();
        if folder.is_empty() || name.contains('/') || self.root.join(format!("{}.md", name.trim_end_matches(".md"))).exists() { name.to_owned() } else { format!("{folder}/{name}") }
    }

    /// Creates a note and opens it, or opens the existing one.
    pub fn create(&mut self, name: &str) {
        match create(&self.root, name) {
            Ok(path) => {
                self.open(&path, None);
                self.scan();
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let name = name.trim();
                let path = if is_note(name) || has_view(name) { name.to_owned() } else { format!("{name}.md") };
                self.open(&path, None);
            }
            Err(e) => self.error = Some(format!("Could not create “{name}”: {e}")),
        }
    }

    pub fn create_untitled(&mut self, folder: &str, extension: &str) {
        let folder = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        for n in 0.. {
            let name = if n == 0 { format!("{folder}Untitled") } else { format!("{folder}Untitled {n}") };
            let path = format!("{name}.{extension}");
            if !self.root.join(&path).exists() {
                return self.create(&path);
            }
        }
    }

    /// Creates a note with this text and opens it. Another name is found if this one is taken.
    pub fn create_with(&mut self, name: &str, text: &str) -> Option<String> {
        let name = (0..).map(|n| if n == 0 { name.to_owned() } else { format!("{name} {n}") }).find(|n| !self.root.join(format!("{n}.md")).exists())?;
        let path = match create(&self.root, &name) {
            Ok(path) => path,
            Err(e) => {
                self.error = Some(format!("Could not create “{name}”: {e}"));
                return None;
            }
        };
        self.open(&path, None);
        let tab = self.tabs.get_mut(self.active).filter(|t| t.path == path)?;
        let end = text.len();
        tab.replace(0..0, text, end..end);
        self.save(self.active);
        Some(path)
    }

    /// Moves the selected text to a new note, and leaves a link to it.
    pub fn extract(&mut self) {
        let from = self.active;
        let Some(tab) = self.tab().filter(|t| !t.is_plain() && !t.reading) else { return };
        let range = tab.selection.clone();
        let text = tab.text[range.clone()].trim().to_owned();
        if text.is_empty() {
            return self.notice = Some("Select the text to move first".into());
        }
        let first = text.lines().next().unwrap_or_default();
        let name: String = first.trim_start_matches(['#', ' ', '-', '*', '>']).chars().map(|c| if "\\/:*?\"<>|#^[]".contains(c) { ' ' } else { c }).take(60).collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = name.trim_matches(['.', ' ']);
        let folder = tab.path.rsplit_once('/').map_or(String::new(), |p| format!("{}/", p.0));
        let name = format!("{folder}{}", if name.is_empty() { "Untitled" } else { name });
        let Some(path) = self.create_with(&name, &text) else { return };
        // The link needs an index that knows the new note.
        self.refresh_now();
        let source = self.tabs[from].path.clone();
        let link = match (self.index.find(&path), self.index.find(&source)) {
            (Some(new), Some(old)) => self.vault.links.to(&self.index, new, old),
            _ => format!("[[{}]]", path.trim_end_matches(".md")),
        };
        let end = range.start + link.len();
        self.tabs[from].replace(range, &link, end..end);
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
        if !self.tabs[i].dirty && !force {
            return true;
        }
        self.keep_version(&self.tabs[i].path, force);
        let tab = &mut self.tabs[i];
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

    /// Keeps the file that is about to be replaced, if the last one kept is old enough.
    fn keep_version(&self, path: &str, always: bool) {
        let Some(folder) = self.versions.as_ref().map(|v| v.join(path)) else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let known = self.versions(path);
        if !always && known.first().is_some_and(|v| now.saturating_sub(v.0) < VERSION_EVERY.as_millis() as u64) {
            return;
        }
        let result = (|| {
            let old = std::fs::read(self.root.join(path))?;
            if known.first().is_some_and(|v| std::fs::read(&v.1).is_ok_and(|b| b == old)) {
                return Ok(());
            }
            make_private(&folder)?;
            std::fs::write(folder.join(now.to_string()), old)
        })();
        match result {
            Ok(()) => {
                for (_, file) in known.iter().filter(|v| now.saturating_sub(v.0) > VERSION_FOR.as_millis() as u64) {
                    let _ = std::fs::remove_file(file);
                }
            }
            // The note itself matters more, so this does not keep it from being saved.
            Err(e) => eprintln!("ape: could not keep the earlier version of a note: {e}"),
        }
    }

    /// Earlier versions of a file, with when they were kept in milliseconds since 1970. The latest
    /// comes first.
    pub fn versions(&self, path: &str) -> Vec<(u64, PathBuf)> {
        let Some(folder) = self.versions.as_ref().map(|v| v.join(path)) else { return Vec::new() };
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut all: Vec<_> = files.filter_map(|f| Some((f.file_name().to_str()?.parse().ok()?, f.path()))).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }

    /// Puts an earlier version into the active tab. What it had is kept as another version.
    pub fn restore(&mut self, file: &Path) {
        let i = self.active;
        if self.tabs.is_empty() || !self.save(i) {
            return;
        }
        match std::fs::read_to_string(file) {
            Ok(text) => {
                self.keep_version(&self.tabs[i].path, true);
                let tab = &mut self.tabs[i];
                let all = 0..tab.text.len();
                tab.replace(all, &text, 0..0);
                self.notice = Some("Restored. The version before this is in the list as well.".into());
            }
            Err(e) => self.error = Some(format!("Could not read this version: {e}")),
        }
    }

    /// Discards the tab's text in favour of the file.
    pub fn reload(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        match load(&self.root.join(&tab.path)) {
            Ok((text, stamp)) => {
                (tab.text, tab.stamp) = (text, stamp);
                (tab.dirty, tab.problem) = (false, None);
                tab.note_step(false);
                tab.refresh(None);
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

    /// Opens what was closed last.
    pub fn reopen(&mut self) {
        while let Some((path, at)) = self.closed.pop() {
            if self.root.join(&path).is_file() {
                let open = self.tabs.iter().any(|t| t.path == path);
                self.open(&path, None);
                if let Some(tab) = self.tabs.get_mut(self.active).filter(|t| !open && t.path == path) {
                    let at = tab.text.floor_char_boundary(at);
                    (tab.cursor, tab.selection, tab.select) = (at, at..at, Some(at..at));
                }
                return;
            }
        }
        self.notice = Some("No tab was closed".into());
    }

    /// Closes a tab without saving it.
    pub fn discard(&mut self, i: usize) {
        let tab = self.tabs.remove(i);
        self.closed.retain(|c| c.0 != tab.path);
        self.closed.push((tab.path, tab.cursor));
        if self.active > i || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }
}

/// Finds a heading or `^block` in a note.
pub fn locate(note: &Note, text: &str, subpath: &str) -> Option<usize> {
    if subpath.starts_with('^') {
        return text.lines().find(|l| l.trim_end().ends_with(subpath)).map(|l| l.as_ptr() as usize - text.as_ptr() as usize);
    }
    // `[[Note#Chapter#Section]]` means the innermost one.
    let heading = subpath.rsplit('#').next()?.trim().to_lowercase();
    note.headings.iter().find(|h| h.text.to_lowercase() == heading).map(|h| h.offset as usize)
}

/// The text that `![[Note#Part]]` shows: a section up to the next heading of its level, or a
/// block.
pub fn section(note: &Note, text: &str, subpath: &str) -> Option<Range<usize>> {
    let start = locate(note, text, subpath)?;
    let end = if subpath.starts_with('^') {
        text[start..].find("\n\n").map(|i| start + i)
    } else {
        let level = note.headings.iter().find(|h| h.offset as usize == start)?.level;
        note.headings.iter().find(|h| h.offset as usize > start && h.level <= level).map(|h| h.offset as usize)
    };
    // A block starts where its paragraph does.
    let start = if subpath.starts_with('^') { text[..start].rfind("\n\n").map_or(0, |i| i + 2) } else { start };
    Some(start..end.unwrap_or(text.len()))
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
            assert_eq!(w.follow_link(), None);
            settle(&mut w);
            (w.tab().unwrap().path.clone(), w.tab().unwrap().jump, w.error.clone())
        };
        assert_eq!(follow(3), ("B.md".into(), Some(7), None));
        assert_eq!(follow(15), ("sub/New.md".into(), None, None));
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

    fn now() -> jiff::ZonedDateTime {
        "2026-03-02T10:20:00[UTC]".parse().unwrap()
    }

    #[test]
    fn renaming_keeps_tabs_history_and_bookmarks() {
        let (d, mut w) = setup(&[
            ("A.md", "[[Old]] "),
            ("f/Old.md", "text"),
            (".obsidian/bookmarks.json", r#"{"items":[{"type":"group","items":[{"type":"file","path":"f/Old.md","x":1}]},{"type":"search","query":"q"}]}"#),
        ]);
        w.open("f/Old.md", None);
        w.open("A.md", None);
        type_text(&mut w, "more");
        w.rename("f", "g/h");
        w.rename("g/h/Old.md", "New.md");
        settle(&mut w);
        assert_eq!((w.error.as_deref(), w.notice.as_deref()), (None, Some("Updated links in 1 file")));
        assert_eq!(w.tabs[1].text, "[[New]] more");
        assert_eq!(fs::read_to_string(d.path().join("A.md")).unwrap(), "[[New]] more");
        assert_eq!(w.tabs[0].path, "New.md");
        w.travel(true);
        assert_eq!(w.tab().unwrap().path, "New.md");
        w.travel(false);
        assert_eq!(w.tab().unwrap().path, "A.md");
        assert_eq!(w.bookmarks(), [("New".to_owned(), "New.md".to_owned())]);
        let raw: Value = serde_json::from_slice(&fs::read(d.path().join(".obsidian/bookmarks.json")).unwrap()).unwrap();
        assert_eq!(raw, json!({"items":[{"type":"group","items":[{"type":"file","path":"New.md","x":1}]},{"type":"search","query":"q"}]}));
        w.rename("New.md", "A.md");
        assert!(w.error.is_some() && w.tabs[0].path == "New.md");
    }

    #[test]
    fn bookmarks_and_tags() {
        let (d, mut w) = setup(&[("A.md", "#x #Y"), ("B.md", "#X")]);
        assert_eq!(w.tags(), [("x".to_owned(), 2), ("Y".to_owned(), 1)]);
        w.open("A.md", None);
        w.toggle_bookmark(&now());
        assert_eq!(w.bookmarks().len(), 1);
        w.toggle_bookmark(&now());
        assert!(w.bookmarks().is_empty());
        // A damaged file is left alone.
        let file = d.path().join(".obsidian/bookmarks.json");
        fs::write(&file, "{").unwrap();
        w.toggle_bookmark(&now());
        assert!(w.error.is_some() && fs::read_to_string(file).unwrap() == "{");
    }

    #[test]
    fn daily_notes_use_the_vaults_settings() {
        let (d, mut w) = setup(&[
            ("T/Day.md", "# {{title}} {{time}}\n"),
            (".obsidian/daily-notes.json", r#"{"folder":"Days","format":"YYYY/MM-DD","template":"T/Day"}"#),
            (".obsidian/templates.json", r#"{"folder":"T"}"#),
        ]);
        w.daily_note(&now());
        assert_eq!((w.tab().unwrap().path.as_str(), w.tab().unwrap().text.as_str()), ("Days/2026/03-02.md", "# 03-02 10:20\n"));
        type_text(&mut w, "mine");
        w.daily_note(&now());
        assert!(w.save_all());
        assert_eq!(fs::read_to_string(d.path().join("Days/2026/03-02.md")).unwrap(), "# 03-02 10:20\nmine");
        assert_eq!(w.templates(), ["T/Day.md"]);
    }

    #[test]
    fn attachments_never_replace_files() {
        let (d, mut w) = setup(&[("n/A.md", ""), ("n/files/p.png", "old"), (".obsidian/app.json", r#"{"attachmentFolderPath":"./files"}"#)]);
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("p.png"), "new").unwrap();
        w.open("n/A.md", None);
        w.attach(&other.path().join("p.png"));
        assert_eq!(w.error, None);
        assert_eq!(w.tab().unwrap().text, "![[p 1.png]]");
        assert_eq!(fs::read_to_string(d.path().join("n/files/p.png")).unwrap(), "old");
        assert_eq!(fs::read_to_string(d.path().join("n/files/p 1.png")).unwrap(), "new");
    }

    #[test]
    fn earlier_versions_come_back() {
        let (d, mut w) = setup(&[("F/a.md", "first")]);
        let kept = tempfile::tempdir().unwrap();
        w.versions = Some(kept.path().join("v"));
        w.open("F/a.md", None);
        for text in ["second", "third"] {
            w.tabs[0].text = text.into();
            w.tabs[0].edited();
            assert!(w.save(0));
        }
        // The second change came too soon after the first for another version.
        let all = w.versions("F/a.md");
        assert_eq!(all.iter().map(|v| std::fs::read_to_string(&v.1).unwrap()).collect::<Vec<_>>(), ["first"]);
        w.rename("F", "G");
        settle(&mut w);
        let all = w.versions("G/a.md");
        assert_eq!(all.len(), 1);
        std::thread::sleep(Duration::from_millis(3));
        w.restore(&all[0].1);
        assert_eq!(w.tabs[0].text, "first");
        assert!(w.save_all());
        assert_eq!(std::fs::read_to_string(d.path().join("G/a.md")).unwrap(), "first");
        let all = w.versions("G/a.md");
        assert_eq!(all.iter().map(|v| std::fs::read_to_string(&v.1).unwrap()).collect::<Vec<_>>(), ["third", "first"]);
    }

    #[test]
    fn lines_and_parts_move() {
        let (d, mut w) = setup(&[("F/a.md", "one\ntwo\nthree")]);
        w.open("F/a.md", None);
        let mut step = |at: Range<usize>, f: &dyn Fn(&mut Tab), want: &str, selected: Range<usize>| {
            let tab = &mut w.tabs[0];
            tab.selection = at;
            f(tab);
            assert_eq!((tab.text.as_str(), tab.selection.clone()), (want, selected));
        };
        step(5..5, &|t| t.move_lines(true), "two\none\nthree", 1..1);
        step(1..1, &|t| t.move_lines(true), "two\none\nthree", 1..1);
        step(1..5, &|t| t.move_lines(false), "three\ntwo\none", 7..11);
        step(7..11, &|t| t.move_lines(false), "three\ntwo\none", 7..11);
        step(12..12, &|t| t.delete_lines(), "three\ntwo", 9..9);
        step(0..2, &|t| t.delete_lines(), "two", 0..0);
        step(1..1, &|t| t.delete_lines(), "", 0..0);
        let set = |w: &mut Workspace, text: &str| {
            w.tabs[0].text = text.into();
            w.tabs[0].edited();
        };
        set(&mut w, "- a\n  - b\n  text\n- c\n  - d\n\nend");
        let mut step = |at: usize, up: bool, want: &str| {
            w.tabs[0].selection = at..at;
            w.tabs[0].move_lines(up);
            assert_eq!(w.tabs[0].text, want);
        };
        step(0, false, "- c\n  - d\n- a\n  - b\n  text\n\nend");
        step(12, true, "- a\n  - b\n  text\n- c\n  - d\n\nend");
        step(24, true, "- a\n  - b\n  text\n  - d\n- c\n\nend");
        set(&mut w, "- a\n- b");
        w.tabs[0].selection = 7..7;
        w.tabs[0].move_lines(false);
        assert_eq!(w.tabs[0].text, "- a\n- b");
        w.tabs[0].text = "A\n# Big: idea?\nmore\nB".into();
        w.tabs[0].edited();
        w.tabs[0].selection = 2..19;
        w.extract();
        assert_eq!(w.tab().unwrap().path, "F/Big idea.md");
        assert_eq!(w.tabs[0].text, "A\n[[Big idea]]\nB");
        assert_eq!(std::fs::read_to_string(d.path().join("F/Big idea.md")).unwrap(), "# Big: idea?\nmore");
    }

    #[test]
    fn marks_and_tasks() {
        let (_d, mut w) = setup(&[("A.md", "one two")]);
        w.open("A.md", None);
        let t = &mut w.tabs[0];
        t.selection = 4..7;
        for (mark, want) in [("**", "one **two**"), ("*", "one ***two***"), ("**", "one *two*"), ("*", "one two")] {
            t.toggle_mark(mark);
            assert_eq!((t.text.as_str(), &t.text[t.selection.clone()]), (want, "two"));
        }
        for want in ["- [ ] one two", "- [x] one two", "- [ ] one two"] {
            t.toggle_task(0);
            assert_eq!(t.text, want);
        }
        t.replace(0..t.text.len(), "a\n  12. é\n> - q", 0..0);
        t.toggle_task(6);
        t.toggle_task(t.text.len());
        assert_eq!(t.text, "a\n  12. [ ] é\n> - [ ] q");
    }

    #[test]
    fn sections() {
        let text = "# A\n\na\n\n## B\n\nb\n\nitem ^id\n\n# C\n";
        let note = parse(text);
        let get = |s| section(&note, text, s).map(|r| &text[r]);
        assert_eq!(get("B"), Some("## B\n\nb\n\nitem ^id\n\n"));
        assert_eq!(get("a"), Some(&text[..text.len() - 4]));
        assert_eq!(get("^id"), Some("item ^id"));
        assert_eq!(get("none"), None);
    }
}
