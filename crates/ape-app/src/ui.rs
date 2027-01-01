mod phone;
mod sheet;

pub use phone::{Ask, Edit, Field, Message, Phone, keep_in_sight, secret};

use crate::addons::Addons;
use crate::canvas::{self, Canvas};
use crate::commands::{self, COMMANDS, Command};
use crate::editor::{self, Editor, Outcome};
use crate::find::Find;
use crate::graph::Graph;
use crate::images::is_picture;
use crate::kit::{self, Row};
use crate::icon;
use sheet::Sheet;
use crate::obsidian::{self, Obsidian, Wanted};
use crate::bucket::{self, Chosen, Place};
use crate::sync::{How, Sync};
use crate::props::{self, Form};
use crate::reader::{self, Click, Reader};
use crate::palettes;
use crate::settings::{data_folder, Font, OpenTab, Session, Settings, Theme, save_session, sessions, write};
use crate::theme::{self, Look};
use crate::tables::{self, Table};
use crate::vim::{self, Effect, Vim};
use crate::wheel::Wheel;
use crate::daily::{self, Daily};
use crate::workspace::{DailyNames, RowKind, Workspace, has_view};
use eframe::egui::{self, Align, Key, Modifiers, RichText, Sense, Ui};
use jiff::civil::Date;
use jiff::{ToSpan, ZonedDateTime};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ape_core::tasks::{Task, When};
use ape_core::{Index, fuzzy, vault_id};
use ape_sync::Stop;

pub struct App {
    pub workspace: Option<Workspace>,
    /// Set to print the time to the first frame and exit.
    pub measure_from: Option<Instant>,
    pub settings: Settings,
    settings_file: Option<PathBuf>,
    bindings: Vec<(Modifiers, Key, Command)>,
    overlay: Option<Overlay>,
    dialog: Option<Dialog>,
    /// One for each side of the window.
    editors: [Editor; 2],
    readers: [Reader; 2],
    canvases: [Canvas; 2],
    form: Form,
    find: Find,
    split: Option<Split>,
    /// As it was last written.
    session: Session,
    addons: Addons,
    graph: Option<Graph>,
    side: Side,
    left: bool,
    right: bool,
    /// Whether there is room for both sidebars next to the note.
    roomy: bool,
    lists: Lists,
    /// PDF files that are being made, and what to say about them.
    /// Waits until the notes were read.
    later: Option<Then>,
    printing: Vec<std::sync::mpsc::Receiver<Result<String, String>>>,
    sync: Sync,
    /// The bucket of this vault, and what is being typed about it.
    place: Option<Place>,
    bucket: bucket::Form,
    /// The notes at the last sync, and when a change since then was noticed.
    synced: (Option<Arc<Index>>, Option<Instant>),
    focus_editor: bool,
    queue: crate::queue::Queue,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pasted: crate::images::Pasted,
    was_focused: bool,
    /// The last notice, and when it came up.
    toast: (String, f64),
    vault_input: String,
    vault_error: Option<String>,
    /// Set if this is a phone.
    phone: Option<Phone>,
    wheel: Wheel,
    vim: Vim,
}

/// A second note next to the active one.
struct Split {
    path: String,
    /// Which side the active note is on.
    active: usize,
    /// The active note in the last frame.
    was: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Files,
    Tags,
    Bookmarks,
    Calendar,
}

const SIDES: [(Side, char, &str); 4] =
    [(Side::Files, icon::FOLDER, "Files"), (Side::Tags, icon::TAGS, "Tags"), (Side::Bookmarks, icon::BOOKMARK, "Bookmarks"), (Side::Calendar, icon::CALENDAR, "Calendar")];

/// Contents of the side panel, gathered again only after a change.
#[derive(Default)]
struct Lists {
    index: Option<Arc<Index>>,
    tags: Vec<(String, usize)>,
    bookmarks: Vec<(String, String)>,
    /// How daily notes are called.
    daily: DailyNames,
    /// The first day of the month that the calendar shows, if it is not this one.
    month: Option<Date>,
    /// Tasks that are due soon, with the day they were gathered on.
    due: Option<(Date, Vec<Task>)>,
    /// The note and version counted, with its words and characters.
    count: (String, u64, usize, usize),
}

struct Overlay {
    kind: OverlayKind,
    query: String,
    selected: usize,
}

#[derive(Clone, PartialEq)]
enum OverlayKind {
    Palette,
    Switcher,
    Search,
    Template,
    Tag(String),
    Versions,
    /// Saved sets of open notes, with how many there are in each.
    Workspaces(Vec<(String, usize)>),
    Themes,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Appearance,
    Editor,
    Daily,
    Sync,
    Addons,
    Keys,
}

enum Dialog {
    Rename { from: String, to: String, started: bool },
    Folder { name: String, started: bool },
    Trash(String),
    Tag { from: String, to: String, started: bool },
    Capture { text: String, task: bool },
    /// Where daily notes go, and what to do once that is known.
    Daily { new: Daily, then: Then },
    Pdf { note: String, to: String },
    Settings { page: Page, filter: String, capture: Option<&'static str> },
    /// A sync would delete this many files here and there.
    Deletions { here: usize, there: usize, of: usize },
    Vault,
}

/// Something about a daily note.
#[derive(Clone)]
enum Then {
    Open(ZonedDateTime),
    Add(String),
    Attach(PathBuf),
}

/// What the user did, applied once drawing is finished.
enum Action {
    Run(Command),
    Open(String, Option<usize>),
    Create(String),
    NewIn(String),
    Toggle(String),
    Scan,
    Day(ZonedDateTime),
    Activate(usize),
    Close(usize),
    Reload(usize),
    Overwrite(usize),
    Discard(usize),
    Click(Click),
    Outside(String),
    Overlay(OverlayKind),
    Dialog(Dialog),
    Sheet(Sheet),
    Rename(String, String),
    Trash(String),
    Folder(String),
    RenameTag(String, String),
    Capture(String),
    /// Goes on in the text of the open note.
    Write,
    Daily(Daily, Option<Then>),
    Place(Option<Place>),
    SyncAnyway,
    Template(String),
    Restore(PathBuf),
    Pdf(String, PathBuf),
    OpenLayout(String),
    SaveLayout(String),
    DropLayout(String),
    AddonCommand(String),
    Vault(PathBuf),
    Settings(Settings),
    Dismiss,
}

impl App {
    pub fn new(ctx: &egui::Context, vault: Option<PathBuf>, settings_file: Option<PathBuf>) -> App {
        theme::install(ctx);
        let (settings, settings_file, problem) = match settings_file.as_deref().map(Settings::load) {
            Some(Ok(s)) => (s, settings_file, None),
            // Without a file to write to, a damaged one is kept for the user to repair.
            Some(Err(e)) => (Settings::default(), None, Some(format!("Could not read the settings, so changes to them will not be kept: {e}"))),
            None => (Settings::default(), None, None),
        };
        theme::apply(ctx, settings.theme);
        theme::paint(ctx, &settings);
        let mut app = App {
            workspace: None,
            measure_from: None,
            bindings: commands::bindings(&settings),
            settings,
            settings_file,
            overlay: None,
            dialog: None,
            editors: Default::default(),
            readers: Default::default(),
            canvases: Default::default(),
            form: Form::default(),
            find: Find::default(),
            split: None,
            session: Session::default(),
            addons: Addons::default(),
            graph: None,
            side: Side::Files,
            left: true,
            right: true,
            roomy: true,
            lists: Lists::default(),
            later: None,
            printing: Vec::new(),
            sync: Sync::default(),
            place: None,
            bucket: Default::default(),
            synced: Default::default(),
            toast: Default::default(),
            focus_editor: false,
            queue: Default::default(),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            pasted: Default::default(),
            was_focused: true,
            vault_input: String::new(),
            vault_error: None,
            phone: None,
            wheel: Wheel::default(),
            vim: Vim::default(),
        };
        if let Some(vault) = vault {
            app.vault_input = vault.to_string_lossy().into_owned();
            app.open_vault(ctx, &vault);
        }
        if let (Some(w), Some(problem)) = (&mut app.workspace, problem) {
            w.error = Some(problem);
        }
        app
    }

    /// Takes over what was changed in Obsidian's settings.
    /// Whether the app is being left, and has not saved everything yet.
    pub fn is_leaving(&self) -> bool {
        self.phone.as_ref().is_some_and(|p| p.leaving)
    }

    fn read_obsidian(&mut self, ctx: &egui::Context) {
        let Some(w) = &mut self.workspace else { return };
        let new = Obsidian::read(&w.root);
        w.open_reading = self.settings.open_in_reading_view.unwrap_or(new.reading);
        if new != self.settings.vault || new != w.vault {
            (w.vault, self.settings.vault) = (new.clone(), new);
            self.bindings = commands::bindings(&self.settings);
            theme::paint(ctx, &self.settings);
            self.vim.numbers = self.settings.line_numbers().then_some(false);
        }
    }

    fn open_vault(&mut self, ctx: &egui::Context, path: &Path) {
        let context = ctx.clone();
        let ctx = ctx.clone();
        match Workspace::open_vault(path, Arc::new(move || ctx.request_repaint())) {
            Ok(mut w) => {
                if !cfg!(test) && let Err(e) = remember(&w.root) {
                    eprintln!("ape: could not remember this vault: {e}");
                }
                if !cfg!(test) {
                    w.versions = data_folder().map(|f| f.join("versions").join(vault_id(&w.root)));
                }
                self.find = Find::default();
                self.vault_error = None;
                (self.graph, self.lists, self.sync) = (None, Lists::default(), Sync::default());
                self.synced = Default::default();
                self.place = match self.settings_file.as_ref().map_or(Ok(None), |f| bucket::load(f, &w.root)) {
                    Ok(place) => place,
                    Err(e) => {
                        w.error = Some(format!("Could not read how this vault is synced: {e}"));
                        None
                    }
                };
                (self.readers, self.editors, self.canvases, self.split) = Default::default();
                self.session = self.settings_file.as_ref().and_then(|f| sessions(f).remove(&w.root)).unwrap_or_default();
                self.workspace = Some(w);
                self.read_obsidian(&context);
                self.set_up_vim();
                self.open_session();
                if let Some(w) = self.workspace.as_mut().filter(|_| !self.session.recent.is_empty()) {
                    w.recent = self.session.recent.clone();
                }
                self.addons = self.find_addons();
            }
            Err(e) => {
                self.vault_error = Some(format!("Could not open {}: {e}", path.display()));
                if let Some(w) = &mut self.workspace {
                    w.error = self.vault_error.clone();
                }
            }
        }
    }

    fn uses_vim(&self) -> bool {
        self.phone.is_none() && self.settings.vim()
    }

    /// Takes the user's own keys from the file that people have for this in Obsidian as well.
    fn set_up_vim(&mut self) {
        self.vim.numbers = self.settings.line_numbers().then_some(false);
        let Some(w) = self.workspace.as_mut().filter(|_| self.phone.is_none() && self.settings.vim()) else { return };
        let file = std::fs::read_to_string(w.root.join(".obsidian.vimrc")).unwrap_or_default();
        let unknown = self.vim.configure(&file);
        if let Some(first) = unknown.first() {
            let more = if unknown.len() > 1 { format!(", and {} more", unknown.len() - 1) } else { String::new() };
            w.notice = Some(format!("Ape does not know this line in .obsidian.vimrc: {first}{more}"));
        }
    }

    /// Does what Vim's keys asked for.
    fn after_vim(&mut self, effects: Vec<Effect>, actions: &mut Vec<Action>) {
        for effect in effects {
            let Some(w) = &mut self.workspace else { return };
            match effect {
                Effect::Run(command) => actions.push(Action::Run(command)),
                Effect::Open(name) => actions.push(Action::Click(Click::Vault(name))),
                Effect::Say(text) => w.notice = Some(text).filter(|t| !t.is_empty()),
                Effect::Fold { all: true, open } => actions.push(Action::Run(if open == Some(false) { Command::FoldAll } else { Command::UnfoldAll })),
                Effect::Fold { open, .. } => {
                    let folded = w.tab().and_then(|t| t.note.headings.iter().rfind(|h| h.offset as usize <= t.cursor).map(|h| t.folds.contains(&(h.offset as usize))));
                    if open.is_none() || folded == open {
                        actions.push(Action::Run(Command::Fold));
                    }
                }
                // The editor does these itself.
                Effect::Copy(_) | Effect::Paste | Effect::Scroll(_) | Effect::ScrollBy(_) | Effect::Show(_) => {}
            }
        }
    }

    fn keep_layouts(&mut self, change: impl FnOnce(&mut std::collections::BTreeMap<String, Session>), done: &str) {
        let Some(w) = &mut self.workspace else { return };
        let mut session = self.session.clone();
        change(&mut session.saved);
        match self.settings_file.as_ref().map_or(Ok(()), |f| save_session(f, &w.root, &session)) {
            Ok(()) => (self.session, w.notice) = (session, Some(done.to_owned())),
            Err(e) => w.error = Some(format!("Could not save the workspaces: {e}")),
        }
    }

    /// Opens the notes of the session in place of those that are open now.
    fn open_session(&mut self) {
        let Some(w) = &mut self.workspace else { return };
        w.tabs.clear();
        for tab in &self.session.tabs {
            if !w.root.join(&tab.path).is_file() {
                continue;
            }
            w.open(&tab.path, None);
            if let Some(t) = w.tabs.last_mut() {
                t.reading = tab.reading;
                t.folds = tab.folds.iter().filter_map(|i| Some(t.note.headings.get(*i)?.offset as usize)).collect();
            }
        }
        let active = self.session.tabs.get(self.session.active).map(|t| &t.path);
        w.active = w.tabs.iter().position(|t| Some(&t.path) == active).unwrap_or(0);
        self.split = match (w.tab(), &self.session.second) {
            (Some(tab), Some(second)) => Some(Split { path: second.clone(), active: 0, was: tab.path.clone() }),
            _ => None,
        };
        (self.left, self.right) = (self.session.left, self.session.right);
    }

    fn keep_session(&mut self) {
        let (Some(w), Some(file)) = (&mut self.workspace, &self.settings_file) else { return };
        let session = Session {
            tabs: w.tabs.iter().map(|t| OpenTab {
                path: t.path.clone(),
                reading: t.reading,
                folds: t.folds.iter().filter_map(|f| t.note.headings.iter().position(|h| h.offset as usize == *f)).collect(),
            }).collect(),
            active: w.active,
            second: self.split.as_ref().map(|s| s.path.clone()),
            left: self.left,
            right: self.right,
            recent: w.recent.clone(),
            saved: self.session.saved.clone(),
        };
        if session != self.session {
            if let Err(e) = save_session(file, &w.root, &session) {
                eprintln!("ape: could not remember the open notes: {e}");
            }
            self.session = session;
        }
    }

    fn find_addons(&self) -> Addons {
        let Some(w) = &self.workspace else { return Addons::default() };
        let granted = self.settings.plugins.get(&w.root).map(|p| p.addons.clone()).unwrap_or_default();
        Addons::find(&w.root, &granted)
    }

    /// Finds the second note of a split, and gives up the split once it is closed.
    fn second(&mut self) -> Option<usize> {
        let w = self.workspace.as_ref()?;
        let split = self.split.as_mut()?;
        let active = w.tab()?.path.clone();
        if split.path == active {
            // The second note became the active one: the sides stay, the roles change.
            split.path = std::mem::replace(&mut split.was, active.clone());
            split.active = 1 - split.active;
        }
        split.was = active;
        let second = w.tabs.iter().position(|t| t.path == split.path && t.path != split.was);
        if second.is_none() {
            self.split = None;
        }
        second
    }

    /// Makes a PDF file, which takes a moment if there are pictures.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn print(&mut self, note: String, to: PathBuf) {
        let Some(w) = &mut self.workspace else { return };
        let text = match w.tabs.iter().find(|t| t.path == note) {
            Some(tab) => tab.text.clone(),
            None => match std::fs::read_to_string(w.root.join(&note)) {
                Ok(text) => text,
                Err(e) => return w.error = Some(format!("Could not read {note}: {e}")),
            },
        };
        w.notice = Some("Making the PDF file…".into());
        let addons = self.settings.plugins.get(&w.root).map(|p| p.addons.clone()).unwrap_or_default();
        let job = crate::pdf::Job { note, text, root: w.root.clone(), index: w.index.clone(), settings: self.settings.clone(), addons };
        let (sender, receiver) = std::sync::mpsc::channel();
        self.printing.push(receiver);
        let wake = w.waker();
        std::thread::spawn(move || {
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::pdf::make(&job))).unwrap_or_else(|_| Err("something in the note could not be drawn".into()));
            // Never in place of a file that came there in the meantime.
            let saved = made.and_then(|bytes| std::fs::File::create_new(&to).and_then(|mut f| std::io::Write::write_all(&mut f, &bytes)).map_err(|e| e.to_string()));
            let _ = sender.send(saved.map(|()| format!("Saved {}", to.display())).map_err(|e| format!("Could not make {}: {e}", to.display())));
            wake();
        });
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn print(&mut self, _: String, _: PathBuf) {}

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let look = Look::new(&ctx, &self.settings);
        let Some(w) = &mut self.workspace else {
            return if self.phone.is_some() { self.phone_welcome(ui) } else { self.welcome(ui) };
        };
        w.poll();
        self.printing.retain(|p| match p.try_recv() {
            Ok(Ok(text)) => { w.notice = Some(text); false }
            Ok(Err(text)) => { (w.notice, w.error) = (None, Some(text)); false }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
        if !w.is_loading() && let Some(then) = self.later.take() {
            self.daily(then);
        }
        let w = self.workspace.as_mut().unwrap();
        if let Some((result, asked)) = self.sync.finished() {
            // Shows what came in.
            w.scan();
            match result {
                Ok(text) if asked || text.contains("other version") => w.notice = Some(text),
                Err(Stop::Deletions { here, there, of }) if asked => self.dialog = Some(Dialog::Deletions { here, there, of }),
                Err(Stop::Failed(e)) if asked => (w.notice, w.error) = (None, Some(format!("Could not sync. {e}"))),
                _ => {}
            }
        }
        if self.measure_from.is_none() && !w.is_loading() && !self.sync.is_running() {
            let minutes = self.settings.plugins.get(&w.root).map_or(0, |p| p.sync_minutes);
            let wait = match &self.place {
                Some(p) if p.by_hand => None,
                Some(_) => {
                    if self.synced.0.as_ref().is_none_or(|i| !Arc::ptr_eq(i, &w.index)) {
                        self.synced = (Some(w.index.clone()), Some(Instant::now()));
                    }
                    Some(wait(self.sync.age(), self.synced.1.map(|c| c.elapsed()), matches!(self.sync.last, Some(Err(_)))))
                }
                None => (minutes > 0).then(|| self.sync.due_in(minutes)),
            };
            match wait {
                None => {}
                Some(wait) if !wait.is_zero() => ctx.request_repaint_after(wait),
                // Soon saved.
                Some(_) if w.tabs.iter().any(|t| t.dirty) => ctx.request_repaint_after(Duration::from_secs(2)),
                Some(_) => {
                    self.synced.1 = None;
                    self.sync.start(&w.root, how(self.place.as_ref(), &w.root, self.settings_file.as_deref(), false), false, w.waker());
                }
            }
        }
        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            w.scan();
            self.lists.index = None;
            if self.sync.age().is_some_and(|a| a > Duration::from_secs(60)) {
                // Another device may have been used in the meantime.
                self.synced.1.get_or_insert_with(Instant::now);
            }
        }
        if focused && !self.was_focused {
            // They may have been changed in Obsidian, or come from another device.
            self.read_obsidian(&ctx);
        }
        self.was_focused = focused;
        let Some(w) = &mut self.workspace else { return };
        self.lists.update(w);
        let second = self.second();
        let Some(w) = &mut self.workspace else { return };

        let mut actions = Vec::new();
        if self.dialog.is_none() {
            // Keys that the user did not choose give way to Vim's.
            let editor = w.tab().map(|t| egui::Id::new(("editor", &t.path)));
            let vim = (editor.is_some() && ctx.memory(|m| m.focused()) == editor && self.vim.takes_keys() && self.phone.is_none() && self.settings.vim()).then_some(&self.vim);
            let own = &self.settings.hotkeys;
            let given = |modifiers: Modifiers, key: Key, command: Command| {
                let name = key.name();
                let letter = name.chars().next().filter(|_| name.len() == 1 && modifiers == Modifiers::COMMAND);
                vim.is_some_and(|v| letter.is_some_and(|l| v.wants(l.to_ascii_lowercase()))) && !COMMANDS.iter().any(|c| c.command == command && own.contains_key(c.id))
            };
            shortcuts(&ctx, &self.bindings, self.overlay.is_some(), &given, &mut actions);
        }
        for file in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(path) = file.path {
                w.attach(&path);
            }
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(picture) = self.pasted.picture(&ctx)
            && w.tab().is_some_and(|t| !t.is_plain() && !t.reading && ctx.memory(|m| m.has_focus(egui::Id::new(("editor", &t.path)))))
        {
            let name = ZonedDateTime::now().strftime("Pasted image %Y%m%d%H%M%S.png").to_string();
            w.attach_from(&name, &picture[..]);
        }
        self.news(&ctx, &mut actions);
        if self.phone.is_some() {
            self.phone_layout(ui, &look, &mut actions);
        } else {
            self.desktop_layout(ui, &look, second, &mut actions);
        }
        let c = look.colors;
        let Some(w) = &mut self.workspace else { return };
        toast(&ctx, w, &mut self.toast, &c);
        if self.phone.is_none() {
            kit::window_edges(&ctx, &c);
        }
        if let Some(overlay) = &mut self.overlay {
            overlay.show(&ctx, w, &self.settings, &self.addons, &mut actions);
        }
        if let Some(dialog) = &mut self.dialog {
            let around = Around { settings: &self.settings, addons: &self.addons, place: self.place.as_ref(), sync: &self.sync };
            dialog.show(&ctx, w, &around, &mut self.bucket, &mut self.vault_input, &mut actions);
        }
        for action in actions {
            if self.workspace.is_some() {
                self.apply(&ctx, action);
            }
        }
        self.name_notes(&ctx);
        self.leave(&ctx);
        self.keep_session();
        self.end_phone(&ctx);
        let Some(w) = &mut self.workspace else { return };
        if let Some(wait) = w.autosave() {
            ctx.request_repaint_after(wait);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !w.save_all() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    /// Gives notes the names that were written above them, once one is done with that.
    fn name_notes(&mut self, ctx: &egui::Context) {
        let Some(w) = &mut self.workspace else { return };
        let all = ctx.input(|i| i.viewport().close_requested()) || self.phone.as_ref().is_some_and(|p| p.leaving);
        let focused = ctx.memory(|m| m.focused());
        for i in 0..w.tabs.len() {
            let path = w.tabs[i].path.clone();
            if !all && (w.tabs[i].name_now || focused == Some(reader::title_id(&path))) {
                continue;
            }
            let Some(name) = w.tabs[i].naming.take() else { continue };
            let name = name.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
            if name.is_empty() || name == w.tabs[i].title() {
                continue;
            }
            let (folder, file) = path.rsplit_once('/').map_or(("", path.as_str()), |(d, f)| (d, f));
            let extension = file.rsplit_once('.').map_or("md", |f| f.1);
            let to = format!("{folder}{}{name}.{extension}", if folder.is_empty() { "" } else { "/" });
            rename(ctx, w, &path, &to);
            self.lists.index = None;
        }
    }

    fn desktop_layout(&mut self, ui: &mut Ui, look: &Look, second: Option<usize>, actions: &mut Vec<Action>) {
        let c = look.colors;
        let ctx = ui.ctx().clone();
        let Some(w) = &mut self.workspace else { return };
        let shown = !w.tabs.is_empty();
        let side = |space: i8| egui::Frame::new().fill(c.side).inner_margin(egui::Margin::symmetric(space, 0));
        egui::Panel::left("ribbon").exact_size(44.0).resizable(false).frame(side(8)).show(ui, |ui| ribbon(ui, &mut self.left, &mut self.side, actions));
        if self.left {
            egui::Panel::left("files").default_size(260.0).size_range(180.0..=480.0).frame(side(8)).show(ui, |ui| {
                self.side_panel(ui, actions);
            });
        }
        self.roomy = ctx.content_rect().width() >= 860.0;
        let right = self.right && shown && (self.roomy || !self.left);
        if let Some(w) = self.workspace.as_ref().filter(|_| right) {
            egui::Panel::right("context").default_size(260.0).size_range(180.0..=480.0).frame(side(8)).show(ui, |ui| {
                let strip = egui::Rect::from_min_size(ui.max_rect().min, egui::vec2(ui.available_width(), kit::STRIP));
                kit::drag_area(ui, strip, "drag context");
                ui.allocate_ui_with_layout(strip.size(), egui::Layout::right_to_left(Align::Center), |ui| {
                    kit::window_buttons(ui);
                    ui.add_space(4.0);
                    if kit::button(ui, icon::PANEL_RIGHT, "Hide right sidebar", false).clicked() {
                        actions.push(Action::Run(Command::RightPanel));
                    }
                });
                context(ui, w, &mut self.form, look, actions);
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(c.panel)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(w) = &self.workspace {
                tabs(ui, w, self.graph.is_some(), !right, actions);
                messages(ui, w, actions);
            }
            if self.uses_vim() {
                vim::view::prompt(ui, &self.vim, &c);
            }
            self.notes(ui, look, second, actions);
        });
        if let Some(w) = self.workspace.as_ref().filter(|_| self.graph.is_none() && !self.vim.is_asking()) {
            let vim = Some(&self.vim).filter(|_| self.uses_vim() && w.tab().is_some_and(|t| !t.reading && !t.is_canvas()));
            status(&ctx, vim, &self.sync, &c, actions);
        }
    }

    /// Files, tags and so on, with the vault below.
    fn side_panel(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let strip = egui::Rect::from_min_size(ui.max_rect().min, egui::vec2(ui.available_width(), kit::STRIP));
        if kit::phone(ui) {
            // There is no left edge for these.
            ui.allocate_ui_with_layout(strip.size(), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                views(ui, &mut true, &mut self.side, actions);
            });
        } else {
            self.side_title(ui, strip, actions);
        }
        let Some(w) = &mut self.workspace else { return };
        egui::Panel::bottom("vault").exact_size(44.0).resizable(false).frame(egui::Frame::new()).show(ui, |ui| vault_menu(ui, w, self.settings_file.as_deref(), actions));
        ui.spacing_mut().item_spacing.y = 1.0;
        if kit::phone(ui) && self.side == Side::Files {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                file_buttons(ui, actions);
            });
            ui.add_space(6.0);
        }
        match self.side {
            Side::Files => files(ui, w, actions),
            Side::Tags => tags(ui, &self.lists, actions),
            Side::Bookmarks => bookmarks(ui, &self.lists, w, actions),
            Side::Calendar => calendar(ui, &mut self.lists, w, actions),
        }
    }

    /// Says what the panel shows, and moves the window.
    fn side_title(&self, ui: &mut Ui, strip: egui::Rect, actions: &mut Vec<Action>) {
        kit::drag_area(ui, strip, "drag files");
        let (_, top) = ui.allocate_exact_size(strip.size(), Sense::hover());
        let name = SIDES.iter().find(|s| s.0 == self.side).map_or("", |s| s.2);
        let c = kit::colors(ui);
        let text = kit::galley(ui, name, theme::bold(13.0), c.muted, strip.width());
        ui.painter().galley(egui::pos2(strip.left() + 8.0, strip.center().y - text.size().y / 2.0), text, c.muted);
        if self.side == Side::Files {
            // Dropping here moves something out of its folder.
            drop_target(ui, &top, "", actions);
        }
    }

    /// The open note, or two of them, or the graph.
    fn notes(&mut self, ui: &mut Ui, look: &Look, second: Option<usize>, actions: &mut Vec<Action>) {
        let c = look.colors;
        let uses_vim = self.uses_vim();
        let numbers = if uses_vim { self.vim.numbers } else { self.settings.line_numbers().then_some(false) }.filter(|_| self.phone.is_none());
        let Some(w) = &mut self.workspace else { return };
        let side = self.split.as_ref().map_or(0, |s| s.active);
        let active = w.active;
        if self.graph.is_none()
            && self.find.shown
            && let Some(tab) = w.tabs.get_mut(active).filter(|t| !t.is_canvas() && !t.reading)
        {
            let bar = egui::Frame::new().fill(c.side).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.find.show(ui, tab, &mut self.editors[side])
            });
            self.focus_editor |= bar.inner;
        }
        if let Some(graph) = &mut self.graph {
            let current = w.tab().map(|t| t.path.as_str());
            if let Some(path) = graph.show(ui, &w.index, current, look) {
                actions.push(open(w, &path));
            }
            return;
        }
        if !w.tabs.is_empty() {
            let focus = std::mem::take(&mut self.focus_editor) && self.overlay.is_none() && self.dialog.is_none();
            let mut shown = vec![w.active];
            if let (Some(second), Some(split)) = (second, &self.split) {
                shown.insert(1 - split.active, second);
            }
            let mut vim = Some(&mut self.vim).filter(|_| uses_vim);
            let counts = &self.lists.count;
            let (readers, editors, canvases, addons) = (&mut self.readers, &mut self.editors, &mut self.canvases, &mut self.addons);
            let split = shown.len() > 1;
            if split {
                let area = ui.available_rect_before_wrap();
                ui.painter().vline(area.center().x, area.y_range(), egui::Stroke::new(1.0, c.line));
            }
            ui.columns(shown.len(), |columns| {
                for (side, (&i, ui)) in shown.iter().zip(columns).enumerate() {
                    let active = i == w.active;
                    // Clicking a note makes it the active one before it handles the click.
                    if !active && ui.rect_contains_pointer(ui.max_rect()) && ui.input(|i| i.pointer.any_pressed()) {
                        actions.push(Action::Activate(i));
                    }
                    let links = w.index.find(&w.tabs[i].path).map_or(0, |i| w.index.backlinks(i).len());
                    let tab = &mut w.tabs[i];
                    if !kit::phone(ui) {
                        let count = (active && !tab.is_plain() && !tab.is_canvas()).then_some((counts.2, counts.3, links));
                        view_header(ui, tab, i, active, split, count, actions);
                    }
                    let mut env = reader::Env { addons, root: &w.root, index: &w.index, look, vault: &w.vault };
                    let outcome = if tab.is_canvas() {
                        canvas::show(ui, tab, &mut canvases[side], &mut env, active).map(Action::Click)
                    } else if tab.reading && tab.is_base() {
                        reader::base(ui, tab, &mut readers[side], &mut env).map(Action::Click)
                    } else if tab.reading {
                        reader::show(ui, tab, &mut readers[side], &mut env).map(Action::Click)
                    } else {
                        editors[side].numbers = numbers;
                        let vim = if active { vim.as_deref_mut() } else { None };
                        editor::show(ui, tab, &mut editors[side], &mut env, active, focus, vim).map(|o| match o {
                            Outcome::Follow => Action::Run(Command::Follow),
                            Outcome::Click(click) => Action::Click(click),
                            Outcome::Run(command) => Action::Run(command),
                            Outcome::Write => Action::Write,
                        })
                    };
                    if let Some(action) = outcome {
                        // Links are relative to the note they are in.
                        actions.push(Action::Activate(i));
                        actions.push(action);
                    }
                }
            });
        } else {
            nothing_open(ui, &self.settings, actions);
        }
        let effects = self.editors.iter_mut().flat_map(|e| std::mem::take(&mut e.effects)).collect();
        self.after_vim(effects, actions);
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        let write = self.phone.is_none() || matches!(action, Action::Create(_) | Action::NewIn(_) | Action::Template(_)) || matches!(action, Action::Dismiss) && self.focus_editor;
        let w = self.workspace.as_mut().unwrap();
        match action {
            Action::Run(command) => {
                (self.overlay, self.dialog) = (None, None);
                // On a phone, this brings up the keyboard.
                self.focus_editor = self.phone.is_none() || command.edits();
                return self.run(ctx, command);
            }
            Action::Open(path, at) => {
                self.graph = None;
                w.open(&path, at);
            }
            Action::Create(name) => {
                self.graph = None;
                let name = w.place_for(&name);
                w.create(&name);
            }
            Action::NewIn(folder) => {
                self.graph = None;
                w.create_untitled(&folder, "md");
                // It gets its name first, if that can be seen.
                if self.settings.title() && let Some(tab) = w.tabs.get_mut(w.active) {
                    tab.name_now = true;
                    (self.lists.index, self.overlay, self.dialog, self.focus_editor) = (None, None, None, false);
                    return;
                }
            }
            Action::Toggle(path) => return w.toggle_folder(&path),
            Action::Activate(i) => {
                self.graph = None;
                w.active = i;
            }
            Action::Close(i) => w.close(i),
            Action::Reload(i) => w.reload(i),
            Action::Overwrite(i) => {
                w.overwrite(i);
            }
            Action::Discard(i) => w.discard(i),
            Action::Click(click) => match click {
                Click::Vault(target) => {
                    let name = target.split('#').next().unwrap_or_default();
                    if let Some(path) = w.follow_target(&target, !is_picture(name)) {
                        return self.apply(ctx, Action::Outside(path));
                    }
                }
                Click::Web(url) if obsidian::address(&url).is_some() => return self.follow_address(ctx, &url),
                Click::Web(url) => {
                    let known = ["https://", "http://", "mailto:"].iter().any(|s| url.to_ascii_lowercase().starts_with(s));
                    let result = if known { launch(&mut self.phone, url.as_ref()) } else { Err(std::io::Error::other("only web and mail links can be opened")) };
                    if let Err(e) = result {
                        w.error = Some(format!("Could not open {url}: {e}"));
                    }
                }
                Click::Tag(tag) => return self.apply(ctx, Action::Overlay(OverlayKind::Tag(tag))),
                Click::File(path, part) => {
                    if w.index.find(&path).is_none() {
                        w.error = Some(format!("{path} is not in the vault"));
                    } else {
                        let action = open(w, &path);
                        self.apply(ctx, action);
                        let w = self.workspace.as_mut().unwrap();
                        if let Some(tab) = w.tabs.get_mut(w.active).filter(|t| t.path == path) {
                            tab.jump = canvas::part(tab, &part).or(tab.jump);
                        }
                    }
                    return;
                }
                Click::Set(path, name, value) => {
                    w.set_property(&path, &name, value.as_ref());
                    return;
                }
                Click::TaskIn(path, at, raw) => {
                    w.check_task(&path, at, &raw);
                    return;
                }
                Click::At(path, at) => return self.apply(ctx, Action::Open(path, Some(at))),
                // Only the reading view has a place to go to, and it does that itself.
                Click::Notes => {}
                Click::Task(at) => {
                    if let Some(tab) = w.tabs.get_mut(w.active) {
                        tab.toggle_task(at);
                    }
                }
            },
            Action::Outside(path) => {
                if let Err(e) = launch(&mut self.phone, w.root.join(&path).as_os_str()) {
                    w.error = Some(format!("Could not open {path}: {e}"));
                }
            }
            Action::Overlay(kind) => {
                self.overlay = Some(Overlay { kind, query: String::new(), selected: 0 });
                w.found = None;
                return;
            }
            Action::Dialog(dialog) => return self.dialog = Some(dialog),
            Action::Sheet(sheet) => {
                if let Some(phone) = &mut self.phone {
                    phone.sheets.open = Some(sheet);
                }
                return;
            }
            Action::Rename(from, to) => rename(ctx, w, &from, &to),
            Action::Trash(path) => w.trash(&path),
            Action::Folder(name) => w.create_folder(&name),
            // The page stays open and shows how it goes.
            Action::Place(place) => return self.set_place(place),
            Action::SyncAnyway => self.sync_now(true),
            Action::RenameTag(from, to) => w.rename_tag(&from, &to),
            Action::Capture(line) => return self.daily(Then::Add(line)),
            Action::Daily(new, then) => {
                if w.set_daily(&new) {
                    self.lists.index = None;
                    if let Some(then) = then {
                        self.focus_editor = self.phone.is_none();
                        self.daily(then);
                    }
                }
                return;
            }
            Action::Template(path) => w.insert_template(&path, &ZonedDateTime::now()),
            Action::Restore(file) => w.restore(&file),
            Action::Scan => w.scan(),
            Action::Day(day) => return self.daily(Then::Open(day)),
            Action::OpenLayout(name) => {
                if w.save_all() && let Some(saved) = self.session.saved.get(&name).cloned() {
                    self.session = Session { saved: std::mem::take(&mut self.session.saved), ..saved };
                    self.graph = None;
                    self.open_session();
                    // So that it is written, although it is what is open now.
                    if let (Some(file), Some(w)) = (&self.settings_file, &self.workspace)
                        && let Err(e) = save_session(file, &w.root, &self.session)
                    {
                        eprintln!("ape: could not remember the open notes: {e}");
                    }
                }
            }
            Action::SaveLayout(name) => {
                self.keep_session();
                let now = Session { saved: Default::default(), recent: Vec::new(), ..self.session.clone() };
                self.keep_layouts(|saved| _ = saved.insert(name.clone(), now), &format!("Saved the workspace “{name}”"));
            }
            Action::DropLayout(name) => self.keep_layouts(|saved| _ = saved.remove(&name), &format!("Removed the workspace “{name}”. Its notes are still there")),
            Action::Pdf(note, to) => {
                if !to.is_absolute() || !to.parent().is_some_and(Path::is_dir) {
                    w.error = Some(format!("{} is not in a folder that exists", to.display()));
                } else if to.exists() {
                    w.error = Some(format!("{} exists already. Choose another name, or move that file away.", to.display()));
                } else {
                    self.print(note, to);
                }
            }
            Action::AddonCommand(id) => {
                if let Err(e) = self.addons.run_command(&id, w) {
                    w.error = Some(format!("The add-on could not do that. {e}"));
                }
            }
            Action::Vault(path) => {
                if w.save_all() {
                    self.open_vault(ctx, &path);
                }
            }
            Action::Settings(settings) => {
                // A theme can come from a list, which has done its part.
                self.overlay = None;
                return self.change_settings(ctx, settings);
            }
            Action::Dismiss => {}
            Action::Write => return self.focus_editor = true,
        }
        self.lists.index = None;
        (self.overlay, self.dialog) = (None, None);
        self.focus_editor = write;
    }

    /// Goes where an `obsidian://` address leads, in this vault or another one that was opened
    /// before.
    pub fn follow_address(&mut self, ctx: &egui::Context, url: &str) {
        let Some(address) = obsidian::address(url) else { return };
        let here = |w: &Workspace, name: &str| w.root.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name));
        if let Some(name) = address.vault.filter(|n| !self.workspace.as_ref().is_some_and(|w| here(w, n))) {
            let known = self.settings_file.as_ref().map(|f| sessions(f)).unwrap_or_default();
            match obsidian::named(known.into_keys(), &name) {
                Some(root) => self.open_vault(ctx, &root),
                None => {
                    if let Some(w) = &mut self.workspace {
                        w.error = Some(format!("There is no vault called “{name}” that was opened before"));
                    }
                    return;
                }
            }
        }
        let Some(w) = &mut self.workspace else { return };
        let action = match address.wanted {
            Wanted::Vault => return,
            Wanted::File(name) => {
                let file = name.split('#').next().unwrap_or_default();
                let path = if w.root.join(file).is_file() { file.to_owned() } else { format!("{file}.md") };
                if w.root.join(&path).is_file() && !path.split('/').any(|p| p == "..") {
                    Action::Click(Click::File(path, name[file.len()..].to_owned()))
                } else {
                    // Only its name can be given as well.
                    match w.index.resolve(file, 0).filter(|_| !w.index.entries.is_empty() && !file.is_empty()) {
                        Some(i) => Action::Click(Click::File(w.index.entries[i].path.clone(), name[file.len()..].to_owned())),
                        None => return w.error = Some(format!("{file} is not in the vault")),
                    }
                }
            }
            Wanted::New(name, text) => {
                let name = w.place_for(&name);
                self.graph = None;
                w.create_with(name.trim_end_matches(".md"), &text);
                return;
            }
            Wanted::Today => Action::Run(Command::DailyNote),
            Wanted::Search(query) => {
                self.overlay = Some(Overlay { kind: OverlayKind::Search, query, selected: 0 });
                return;
            }
        };
        self.apply(ctx, action);
    }

    fn change_settings(&mut self, ctx: &egui::Context, settings: Settings) {
        self.settings = settings;
        self.bindings = commands::bindings(&self.settings);
        theme::apply(ctx, self.settings.theme);
        theme::paint(ctx, &self.settings);
        self.addons = self.find_addons();
        self.set_up_vim();
        let Some(w) = &mut self.workspace else { return };
        w.open_reading = self.settings.reading();
        if let Some(Err(e)) = self.settings_file.as_ref().map(|f| self.settings.save(f)) {
            w.error = Some(format!("Could not save the settings: {e}"));
        }
    }

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        let w = self.workspace.as_mut().unwrap();
        let path = w.tab().map(|t| t.path.clone());
        let needs_note = COMMANDS.iter().any(|c| c.command == command && c.note);
        if needs_note && path.is_none() {
            return;
        }
        let path = path.unwrap_or_default();
        let (active, count) = (w.active, w.tabs.len());
        let overlay = |kind| Action::Overlay(kind);
        let next = match command {
            Command::Palette => overlay(OverlayKind::Palette),
            Command::Switcher => overlay(OverlayKind::Switcher),
            Command::Search => overlay(OverlayKind::Search),
            Command::Reading if w.tabs[active].is_canvas() => return,
            Command::Template if w.tabs[active].is_plain() => return,
            Command::Template => overlay(OverlayKind::Template),
            Command::Versions => overlay(OverlayKind::Versions),
            Command::ChooseTheme => overlay(OverlayKind::Themes),
            Command::Workspaces => overlay(OverlayKind::Workspaces(self.session.saved.iter().map(|(name, s)| (name.clone(), s.tabs.len())).collect())),
            Command::Find | Command::Replace => {
                let tab = &mut w.tabs[active];
                if tab.is_canvas() {
                    return;
                }
                self.graph = None;
                tab.reading = false;
                self.focus_editor = false;
                return self.find.open(tab, command == Command::Replace);
            }
            Command::RandomNote => {
                let notes: Vec<_> = w.index.entries.iter().filter(|e| e.note.is_some() && e.path != path).collect();
                if notes.is_empty() {
                    return;
                }
                let at = ZonedDateTime::now().timestamp().as_nanosecond() as usize / 1000 % notes.len();
                Action::Open(notes[at].path.clone(), None)
            }
            Command::UniqueNote => {
                self.graph = None;
                w.create_with(&ZonedDateTime::now().strftime("%Y%m%d%H%M").to_string(), "");
                return;
            }
            Command::Duplicate if w.tabs[active].is_plain() => return w.notice = Some("Only notes can be copied".into()),
            Command::Duplicate => {
                let text = w.tabs[active].text.clone();
                w.create_with(path.trim_end_matches(".md"), &text);
                return;
            }
            Command::Extract => return w.extract(),
            Command::CopyLink => {
                let link = w.index.find(&path).map_or(format!("[[{path}]]"), |i| w.vault.links.to(&w.index, i, i));
                ctx.copy_text(link);
                return w.notice = Some("Copied".into());
            }
            Command::LineUp | Command::LineDown | Command::DeleteLine => {
                let tab = &mut w.tabs[active];
                if !tab.reading && !tab.is_canvas() && self.graph.is_none() {
                    match command {
                        Command::DeleteLine => tab.delete_lines(),
                        _ => tab.move_lines(command == Command::LineUp),
                    }
                }
                return;
            }
            Command::Tidy => {
                let tab = &mut w.tabs[active];
                if !tab.is_plain() {
                    let new = ape_core::tidy(&tab.text);
                    if new == tab.text {
                        return w.notice = Some("There was nothing to tidy up".into());
                    }
                    // The cursor stays in its line of text, counted without the empty ones.
                    let line = tab.text[..tab.cursor].matches('\n').count();
                    let said = tab.text.lines().take(line).filter(|l| !l.trim().is_empty()).count();
                    let mut at = 0;
                    let mut left = said;
                    for l in new.split_inclusive('\n') {
                        if !l.trim().is_empty() {
                            if left == 0 {
                                break;
                            }
                            left -= 1;
                        }
                        at += l.len();
                    }
                    let end = tab.text.len();
                    tab.replace(0..end, &new, at..at);
                }
                return;
            }
            Command::Fold | Command::FoldAll | Command::UnfoldAll => {
                let tab = &mut w.tabs[active];
                if command != Command::Fold {
                    tab.fold_all(command == Command::FoldAll);
                } else if let Some(h) = tab.note.headings.iter().rfind(|h| h.offset as usize <= tab.cursor) {
                    tab.fold(h.offset as usize);
                }
                return;
            }
            Command::Split => {
                self.graph = None;
                // The note moves to another column, which has no keyboard focus yet.
                self.focus_editor = true;
                self.split = match self.split {
                    Some(_) => None,
                    None if count > 1 => Some(Split { path: w.tabs[if active > 0 { active - 1 } else { 1 }].path.clone(), active: 0, was: path }),
                    None => return w.notice = Some("Open another note first, to show next to this one".into()),
                };
                return;
            }
            Command::Settings => Action::Dialog(Dialog::Settings { page: Page::default(), filter: String::new(), capture: None }),
            Command::OpenVault if self.phone.is_some() => {
                if w.save_all() {
                    (self.workspace, self.graph, self.place) = (None, None, None);
                }
                return;
            }
            Command::OpenVault => Action::Dialog(Dialog::Vault),
            Command::Capture => Action::Dialog(Dialog::Capture { text: String::new(), task: false }),
            Command::NewFolder => Action::Dialog(Dialog::Folder { name: String::new(), started: false }),
            Command::Rename => Action::Dialog(Dialog::Rename { from: path.clone(), to: path, started: false }),
            Command::Trash => Action::Dialog(Dialog::Trash(path)),
            Command::Pdf if w.tabs[active].is_plain() => return w.notice = Some("Only notes can be exported".into()),
            Command::Pdf => {
                let folder = std::env::var_os("HOME").map_or_else(|| w.root.clone(), PathBuf::from);
                let to = folder.join(format!("{}.pdf", w.tabs[active].title())).to_string_lossy().into_owned();
                Action::Dialog(Dialog::Pdf { note: path, to })
            }
            Command::NewNote => Action::NewIn(w.new_folder()),
            Command::NewCanvas => {
                self.graph = None;
                return w.create_untitled("", "canvas");
            }
            Command::NewBase => {
                self.graph = None;
                return w.create_untitled("", "base");
            }
            Command::Reopen => {
                self.graph = None;
                return w.reopen();
            }
            Command::Close => Action::Close(active),
            Command::NextTab => Action::Activate((active + 1) % count),
            Command::PreviousTab => Action::Activate((active + count - 1) % count),
            Command::OpenOutside => match launch(&mut self.phone, w.root.join(&path).as_os_str()) {
                Ok(()) => return,
                Err(e) => return w.error = Some(format!("Could not open {path}: {e}")),
            },
            Command::Save => {
                w.save(active);
                return;
            }
            Command::Back | Command::Forward => {
                self.graph = None;
                return w.travel(command == Command::Back);
            }
            Command::Follow => {
                self.graph = None;
                match w.follow_link() {
                    Some(path) => Action::Outside(path),
                    None => return,
                }
            }
            Command::Reading => {
                let tab = &mut w.tabs[active];
                tab.reading = !tab.reading;
                tab.jump = Some(tab.cursor);
                return;
            }
            Command::DailyNote => return self.daily(Then::Open(ZonedDateTime::now())),
            Command::Bookmark => {
                w.toggle_bookmark(&ZonedDateTime::now());
                self.lists.index = None;
                return;
            }
            Command::Graph | Command::LocalGraph => {
                let around = (command == Command::LocalGraph).then_some(path);
                self.graph = if self.graph.is_some() && around.is_none() { None } else { Some(Graph::new(w.index.clone(), around, w.vault.ignored.clone())) };
                return;
            }
            Command::Bold | Command::Italic | Command::Highlight | Command::Strike | Command::Plain | Command::Code | Command::InsertLink | Command::ToggleTask | Command::Bullets | Command::Numbers | Command::Heading => {
                let tab = &mut w.tabs[active];
                if tab.reading || tab.is_plain() || self.graph.is_some() {
                    return;
                }
                match command {
                    Command::Bold => tab.toggle_mark("**"),
                    Command::Italic => tab.toggle_mark("*"),
                    Command::Highlight => tab.toggle_mark("=="),
                    Command::Strike => tab.toggle_mark("~~"),
                    Command::Plain => tab.clear_marks(),
                    Command::Code => tab.toggle_mark("`"),
                    Command::Heading => tab.next_heading(),
                    Command::ToggleTask => tab.toggle_tasks(),
                    Command::Bullets | Command::Numbers => crate::write::list(tab, command == Command::Numbers),
                    _ => {
                        let at = tab.selection.clone();
                        let text = format!("[[{}]]", &tab.text[at.clone()]);
                        let end = at.end + 2;
                        tab.replace(at, &text, end..end);
                    }
                }
                return;
            }
            Command::NewTable | Command::AddColumn | Command::RemoveColumn | Command::RemoveRow | Command::SortTable => {
                let tab = &mut w.tabs[active];
                if tab.reading || tab.is_plain() || self.graph.is_some() {
                    return;
                }
                self.focus_editor = true;
                match (command, Table::at(tab)) {
                    (Command::NewTable, _) => tables::insert(tab),
                    (Command::AddColumn, Some(t)) => t.add_column(tab),
                    (Command::RemoveColumn, Some(t)) => t.remove_column(tab),
                    (Command::RemoveRow, Some(t)) => t.remove_row(tab),
                    (_, Some(t)) => t.sort(tab),
                    (_, None) => w.notice = Some("Put the cursor into a table first".into()),
                }
                return;
            }
            Command::LeftPanel | Command::RightPanel | Command::Calendar if self.phone.is_some() => {
                self.phone.as_mut().unwrap().drawer = Some(if command == Command::RightPanel { phone::Drawer::Right } else { phone::Drawer::Left });
                if command == Command::Calendar {
                    self.side = Side::Calendar;
                }
                return;
            }
            Command::Calendar => {
                (self.left, self.side) = (true, Side::Calendar);
                return;
            }
            Command::LeftPanel => return self.left = !self.left,
            Command::RightPanel => {
                // In a small window it takes the place of the other one.
                let hidden = !self.roomy && self.left;
                self.right = hidden || !self.right;
                self.left &= !hidden;
                return;
            }
            Command::LivePreview => Action::Settings(Settings { live_preview: Some(!self.settings.live()), ..self.settings.clone() }),
            Command::Theme => {
                let theme = if ctx.theme() == egui::Theme::Dark { Theme::Light } else { Theme::Dark };
                Action::Settings(Settings { theme, ..self.settings.clone() })
            }
            Command::Sync => {
                if self.place.is_none() && (self.phone.is_some() || !w.root.join(".git").exists()) {
                    // Nothing is set up yet.
                    Action::Dialog(Dialog::Settings { page: Page::Sync, filter: String::new(), capture: None })
                } else {
                    return self.sync_now(false);
                }
            }
        };
        if matches!(next, Action::Dialog(Dialog::Settings { .. })) {
            self.bucket = bucket::Form::new(self.place.as_ref(), &w.root);
        }
        self.apply(ctx, next);
    }

    fn sync_now(&mut self, delete_many: bool) {
        self.start_sync(delete_many, true);
    }

    fn start_sync(&mut self, delete_many: bool, asked: bool) {
        let Some(w) = &mut self.workspace else { return };
        if w.save_all() {
            self.synced = (Some(w.index.clone()), None);
            self.sync.start(&w.root, how(self.place.as_ref(), &w.root, self.settings_file.as_deref(), delete_many), asked, w.waker());
        }
    }

    /// Remembers another bucket for this vault, or none.
    fn set_place(&mut self, place: Option<Place>) {
        let (Some(w), Some(file)) = (&mut self.workspace, &self.settings_file) else { return };
        if let Err(e) = bucket::save(file, &w.root, place.as_ref()) {
            return w.error = Some(format!("Could not save how this vault is synced: {e}"));
        }
        let sync = place.is_some();
        // Stops one that is still going on with the old settings.
        self.sync = Sync::default();
        self.place = place;
        self.bucket = bucket::Form::new(self.place.as_ref(), &w.root);
        if sync {
            self.sync_now(false);
        }
    }

    fn welcome(&mut self, ui: &mut Ui) {
        let c = kit::colors(ui);
        kit::window_edges(&ui.ctx().clone(), &c);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(c.side).inner_margin(8)).show(ui, |ui| {
            let strip = egui::Rect::from_min_size(ui.max_rect().min, egui::vec2(ui.available_width(), kit::STRIP));
            kit::drag_area(ui, strip, "drag welcome");
            ui.allocate_ui_with_layout(strip.size(), egui::Layout::right_to_left(Align::Center), kit::window_buttons);
            ui.vertical_centered(|ui| {
                ui.set_max_width(420.0);
                ui.add_space(ui.available_height() * 0.2);
                ui.label(RichText::new("Ape").font(theme::bold(34.0)).color(c.bright));
                ui.label(RichText::new("Open the folder that holds your notes").color(c.muted));
                ui.add_space(22.0);
                let known = self.settings_file.as_ref().map(|f| sessions(f).into_keys().filter(|p| p.is_dir()).take(6).collect::<Vec<_>>()).unwrap_or_default();
                for path in known {
                    let name = path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
                    if (Row { title: &name, icon: Some(icon::FOLDER), ..Row::default() }).show(ui).on_hover_text(path.to_string_lossy()).clicked() {
                        self.open_vault(&ui.ctx().clone(), &path);
                    }
                }
                ui.add_space(10.0);
                let input = ui.add(egui::TextEdit::singleline(&mut self.vault_input).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(12, 9)).hint_text("/path/to/notes"));
                let submitted = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.add_space(10.0);
                if kit::primary(ui, "Open vault").clicked() || submitted {
                    let path = PathBuf::from(self.vault_input.trim());
                    self.open_vault(&ui.ctx().clone(), &path);
                }
                if let Some(e) = &self.vault_error {
                    ui.add_space(8.0);
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
        });
    }
}

impl App {
    /// Does something with a daily note, once it is known where these go.
    fn daily(&mut self, then: Then) {
        let Some(w) = &mut self.workspace else { return };
        self.dialog = None;
        if !w.has_daily() {
            // The notes tell, once they were read.
            if w.is_loading() {
                return self.later = Some(then);
            }
            if let Some(new) = w.daily_guess() {
                return self.dialog = Some(Dialog::Daily { new, then });
            }
        }
        match then {
            Then::Open(day) => {
                self.graph = None;
                w.daily_note(&day);
                // There is nothing to read in an empty one.
                self.focus_editor |= w.tab().is_some_and(|t| t.text.trim().is_empty());
            }
            Then::Add(line) => {
                w.capture(&line, &ZonedDateTime::now());
                self.lists.index = None;
                self.focus_editor = self.phone.is_none();
            }
            Then::Attach(file) => {
                w.daily_note(&ZonedDateTime::now());
                self.attach_shared(&file);
            }
        }
    }

    fn attach_shared(&mut self, file: &Path) {
        if let Some(w) = &mut self.workspace {
            w.attach(file);
        }
        // It was only put there for this.
        let _ = std::fs::remove_file(file);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
        if let Some(started) = self.measure_from.take() {
            println!("{:.1} ms to first frame", started.elapsed().as_secs_f64() * 1e3);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.queue.take(&mut raw.events) {
            ctx.request_repaint();
        }
        self.wheel.apply(ctx, raw, self.settings.scroll_speed.clamp(0.1, 10.0));
        if let Some(phone) = &mut self.phone {
            phone.input(ctx, raw);
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}

impl Lists {
    fn update(&mut self, w: &Workspace) {
        if self.index.as_ref().is_none_or(|i| !Arc::ptr_eq(i, &w.index)) {
            self.index = Some(w.index.clone());
            self.tags = w.tags();
            self.bookmarks = w.bookmarks();
            self.daily = w.daily_names().unwrap_or_default();
            self.due = None;
        }
        if let Some(tab) = w.tab().filter(|t| t.version != self.count.1 || t.path != self.count.0) {
            self.count = (tab.path.clone(), tab.version, tab.text.split_whitespace().count(), tab.text.chars().count());
        }
    }
}

fn remember(root: &Path) -> std::io::Result<()> {
    let Some(folder) = crate::settings::folder() else { return Ok(()) };
    write(&folder.join("last-vault"), root.as_os_str().as_encoded_bytes())
}

/// Opens a file or address with the program the desktop uses for it.
fn launch(phone: &mut Option<Phone>, what: &std::ffi::OsStr) -> std::io::Result<()> {
    if let Some(phone) = phone {
        let path = Path::new(what);
        phone.ask(if path.is_absolute() { Ask::OpenFile(path.to_owned()) } else { Ask::Open(what.to_string_lossy().into_owned()) });
        return Ok(());
    }
    let mut child = std::process::Command::new("xdg-open").arg(what).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn open(w: &Workspace, path: &str) -> Action {
    match w.index.find(path) {
        Some(i) if w.index.entries[i].note.is_none() && !has_view(path) => Action::Outside(path.to_owned()),
        _ => Action::Open(path.to_owned(), None),
    }
}

fn shortcuts(ctx: &egui::Context, bindings: &[(Modifiers, Key, Command)], overlay: bool, given: &dyn Fn(Modifiers, Key, Command) -> bool, actions: &mut Vec<Action>) {
    ctx.input_mut(|i| {
        for &(modifiers, key, command) in bindings {
            let opens = matches!(command, Command::Palette | Command::Switcher | Command::Search);
            if (!overlay || opens) && !given(modifiers, key, command) && i.consume_key(modifiers, key) {
                actions.push(Action::Run(command));
            }
        }
        if overlay && i.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(Action::Dismiss);
        }
    });
}

/// How long until a vault is synced by itself: soon after changes, and every few minutes, since
/// other devices do not say when they have something new.
fn wait(last: Option<Duration>, changed: Option<Duration>, failed: bool) -> Duration {
    let Some(last) = last else { return Duration::ZERO };
    let regular = Duration::from_secs(300).saturating_sub(last);
    let pause = Duration::from_secs(if failed { 60 } else { 10 }).saturating_sub(last);
    changed.map_or(regular, |c| regular.min(pause.max(Duration::from_secs(5).saturating_sub(c))))
}

fn how(place: Option<&Place>, root: &Path, settings: Option<&Path>, delete_many: bool) -> How {
    let folder = if cfg!(test) { settings.and_then(Path::parent).map(Path::to_owned) } else { data_folder() };
    match (place, folder) {
        (Some(p), Some(folder)) => How::Bucket { config: p.config.clone(), state: folder.join("sync").join(vault_id(root)), delete_many },
        _ => How::Git,
    }
}

/// The buttons along the left edge: what the sidebar shows, and what is often done with files.
/// Everything else is in the command palette.
fn ribbon(ui: &mut Ui, left: &mut bool, side: &mut Side, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.add_space(6.0);
    if kit::button(ui, icon::PANEL_LEFT, if *left { "Hide left sidebar" } else { "Show left sidebar" }, false).clicked() {
        *left = !*left;
    }
    ui.add_space(8.0);
    views(ui, left, side, actions);
    ui.add_space(4.0);
    let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(line.x_range().shrink(5.0), line.center().y, egui::Stroke::new(1.0, kit::colors(ui).line));
    ui.add_space(4.0);
    file_buttons(ui, actions);
}

/// What the sidebar can show. On a computer, the one that is shown already hides it.
fn views(ui: &mut Ui, left: &mut bool, side: &mut Side, actions: &mut Vec<Action>) {
    for (which, icon, name) in SIDES {
        let on = *left && *side == which;
        if kit::button(ui, icon, name, on).clicked() {
            (*left, *side) = (!on, which);
        }
    }
    if kit::button(ui, icon::SEARCH, "Search in all notes (Ctrl+Shift+F)", false).clicked() {
        actions.push(Action::Run(Command::Search));
    }
}

fn file_buttons(ui: &mut Ui, actions: &mut Vec<Action>) {
    for (icon, name, action) in [
        (icon::SQUARE_PEN, "New note (Ctrl+N)", Action::Run(Command::NewNote)),
        (icon::FOLDER_PLUS, "New folder", Action::Run(Command::NewFolder)),
        (icon::REFRESH_CW, "Look for changes", Action::Scan),
    ] {
        if kit::button(ui, icon, name, false).clicked() {
            actions.push(action);
        }
    }
}

/// The name of the vault, which leads to the others, and the settings.
fn vault_menu(ui: &mut Ui, w: &Workspace, settings: Option<&Path>, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    ui.painter().hline(ui.max_rect().x_range().expand(8.0), ui.max_rect().top(), egui::Stroke::new(1.0, c.line));
    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        if kit::button(ui, icon::SETTINGS, "Settings (Ctrl+,)", false).clicked() {
            actions.push(Action::Run(Command::Settings));
        }
        let name = w.root.file_name().map_or("Vault".into(), |n| n.to_string_lossy());
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 4.0, 30.0), Sense::click());
        if kit::over(&response) {
            ui.painter().rect_filled(rect, 6.0, c.hover);
        }
        ui.painter().text(rect.left_center() + egui::vec2(15.0, 0.0), egui::Align2::CENTER_CENTER, icon::CHEVRONS_UP_DOWN, kit::icon_font(14.0), c.dim);
        let text = kit::galley(ui, &name, theme::bold(13.0), c.text, rect.width() - 34.0);
        ui.painter().galley(egui::pos2(rect.left() + 28.0, rect.center().y - text.size().y / 2.0), text, c.text);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Switch vault"));
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(220.0);
            for path in settings.map(sessions).unwrap_or_default().into_keys().filter(|p| *p != w.root && p.is_dir()).take(10) {
                let name = path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
                if ui.button(name).on_hover_text(path.to_string_lossy()).clicked() {
                    actions.push(Action::Vault(path.clone()));
                }
            }
            if ui.button("Open another vault…").clicked() {
                actions.push(Action::Run(Command::OpenVault));
            }
        });
    });
}

fn files(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    if w.is_loading() {
        kit::empty(ui, "Reading your notes…");
        return;
    }
    if w.rows.is_empty() {
        kit::empty(ui, if kit::phone(ui) { "No notes yet. The button above makes one." } else { "No notes yet. Ctrl+N makes one." });
        return;
    }
    let open_path = w.tab().map(|t| t.path.as_str());
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, kit::row(ui), w.rows.len(), |ui, range| {
        for row in &w.rows[range] {
            let (path, open, selected) = match &row.kind {
                RowKind::Folder { open, path } => (path, Some(*open), false),
                RowKind::File(i) => (&w.index.entries[*i].path, None, open_path == Some(&w.index.entries[*i].path)),
            };
            // The kind of a file is only worth a word if it is not a note.
            let (title, kind) = match row.name.rsplit_once('.') {
                Some((name, end)) if open.is_none() && path.ends_with(&row.name) && end.len() < 7 => (name, end.to_uppercase()),
                _ => (row.name.as_str(), String::new()),
            };
            let sign = kit::phone(ui).then_some(if open.is_some() { icon::FOLDER } else { icon::FILE_TEXT });
            let response = Row { title, depth: row.depth, open, icon: sign, right: &kind, selected, ..Row::default() }.show(ui);
            response.dnd_set_drag_payload(path.clone());
            let folder = matches!(row.kind, RowKind::Folder { .. });
            if folder {
                drop_target(ui, &response, path, actions);
            }
            if response.clicked() {
                actions.push(if folder { Action::Toggle(path.clone()) } else { self::open(w, path) });
            }
            if kit::phone(ui) {
                if response.secondary_clicked() {
                    actions.push(Action::Sheet(Sheet::File { path: path.clone(), folder }));
                }
                continue;
            }
            response.context_menu(|ui| {
                let mut item = |name: &str, action: Action| {
                    if ui.button(name).clicked() {
                        actions.push(action);
                        ui.close();
                    }
                };
                if folder {
                    item("New note here", Action::NewIn(path.clone()));
                    item("New folder here", Action::Dialog(Dialog::Folder { name: format!("{path}/"), started: false }));
                } else {
                    item("Open in default program", Action::Outside(path.clone()));
                }
                item("Rename or move…", Action::Dialog(Dialog::Rename { from: path.clone(), to: path.clone(), started: false }));
                item("Move to trash…", Action::Dialog(Dialog::Trash(path.clone())));
            });
        }
    });
}

fn drop_target(ui: &Ui, response: &egui::Response, folder: &str, actions: &mut Vec<Action>) {
    if response.dnd_hover_payload::<String>().is_some() {
        ui.painter().rect_stroke(response.rect, 3.0, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
    }
    if let Some(from) = response.dnd_release_payload::<String>() {
        let name = from.rsplit('/').next().unwrap_or(&from);
        let to = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
        if *from != folder && *from != to {
            actions.push(Action::Rename(from.to_string(), to));
        }
    }
}

fn tags(ui: &mut Ui, lists: &Lists, actions: &mut Vec<Action>) {
    if lists.tags.is_empty() {
        kit::empty(ui, "No tags yet");
    }
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, kit::row(ui), lists.tags.len(), |ui, range| {
        for (tag, count) in &lists.tags[range] {
            let response = (Row { title: tag, icon: Some(icon::HASH), right: &count.to_string(), ..Row::default() }).show(ui);
            if response.clicked() {
                actions.push(Action::Overlay(OverlayKind::Tag(tag.clone())));
            }
            if kit::phone(ui) {
                if response.secondary_clicked() {
                    actions.push(Action::Sheet(Sheet::Tag(tag.clone())));
                }
                continue;
            }
            response.context_menu(|ui| {
                if ui.button("Rename tag…").clicked() {
                    actions.push(Action::Dialog(Dialog::Tag { from: tag.clone(), to: tag.clone(), started: false }));
                    ui.close();
                }
            });
        }
    });
}

fn bookmarks(ui: &mut Ui, lists: &Lists, w: &Workspace, actions: &mut Vec<Action>) {
    if lists.bookmarks.is_empty() {
        kit::empty(ui, "Bookmark a note from the menu in its corner");
    }
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (title, path) in &lists.bookmarks {
            if (Row { title, icon: Some(icon::BOOKMARK), ..Row::default() }).show(ui).on_hover_text(path).clicked() {
                actions.push(open(w, path));
            }
        }
    });
}

/// A month with a dot for every day that has a note, and what is to be done soon.
fn calendar(ui: &mut Ui, lists: &mut Lists, w: &Workspace, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    let now = ZonedDateTime::now();
    let today = now.date();
    let first = lists.month.unwrap_or(today).first_of_month();
    ui.horizontal(|ui| {
        ui.set_width(ui.available_width());
        ui.add_space(8.0);
        ui.label(RichText::new(first.strftime("%B").to_string()).font(theme::bold(15.0)).color(c.bright));
        ui.label(RichText::new(first.year().to_string()).size(15.0).color(c.dim));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut turn = |ui: &mut Ui, icon, name, months: i64| {
                if kit::small_button(ui, icon, name).clicked() {
                    lists.month = first.checked_add(months.months()).ok();
                }
            };
            turn(ui, icon::CHEVRON_RIGHT, "Next month", 1);
            turn(ui, icon::CHEVRON_LEFT, "Previous month", -1);
            if first != today.first_of_month() && kit::small_button(ui, icon::CALENDAR, "This month").clicked() {
                lists.month = None;
            }
        });
    });
    ui.add_space(4.0);
    let wide = ui.available_width() / 7.0;
    let begin = first.checked_sub(i64::from(first.weekday().to_monday_zero_offset()).days()).unwrap_or(first);
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), Sense::hover());
    let cell = |row: egui::Rect, n: i64| egui::Rect::from_min_size(egui::pos2(row.left() + wide * n as f32, row.top()), egui::vec2(wide, row.height()));
    for (n, name) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].iter().enumerate() {
        ui.painter().text(cell(row, n as i64).center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(11.0), c.dim);
    }
    for week in 0..6 {
        let day = |n: i64| begin.checked_add((week * 7 + n).days()).ok();
        if week > 3 && day(0).is_none_or(|d| d.month() != first.month()) {
            break;
        }
        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), Sense::hover());
        for n in 0..7 {
            let Some(date) = day(n) else { continue };
            let Ok(time) = date.at(12, 0, 0, 0).to_zoned_datetime(now.time_zone().clone()) else { continue };
            let path = format!("{}.md", lists.daily.path(&time));
            let there = w.index.find(&path).is_some();
            let area = cell(row, n).shrink(1.0);
            let response = ui.interact(area, ui.id().with(("day", week, n)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let open = w.tab().is_some_and(|t| t.path == path);
            if open || kit::over(&response) {
                ui.painter().rect_filled(area, 6.0, if open { c.active } else { c.hover });
            }
            let color = if date == today { c.accent } else if date.month() == first.month() { c.text } else { c.dim.gamma_multiply(0.7) };
            let font = if date == today { theme::bold(13.0) } else { egui::FontId::proportional(13.0) };
            ui.painter().text(area.center() - egui::vec2(0.0, 2.0), egui::Align2::CENTER_CENTER, date.day(), font, color);
            if there {
                ui.painter().circle_filled(area.center_bottom() - egui::vec2(0.0, 5.0), 2.0, c.accent);
            }
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, there, date.strftime("%-d %B %Y").to_string()));
            if response.on_hover_text(if there { "Open this day's note" } else { "Create a note for this day" }).clicked() {
                actions.push(Action::Day(time));
            }
        }
    }
    if lists.due.as_ref().is_none_or(|d| d.0 != today) {
        let until = today.checked_add(7.days()).unwrap_or(today);
        let mut all = ape_core::tasks::all(&w.index);
        all.retain(|t| !t.done && t.date(When::Due).is_some_and(|d| d <= until));
        all.sort_by_key(|t| t.date(When::Due));
        for t in &mut all {
            // As the text of a heading, which is without Markdown.
            if let Some(h) = ape_core::parse(&format!("# {}", t.text)).headings.pop() {
                t.text = h.text;
            }
        }
        lists.due = Some((today, all));
    }
    let due = &lists.due.as_ref().unwrap().1;
    ui.add_space(12.0);
    kit::section(ui, "Tasks for the next days", Some(due.len()));
    if due.is_empty() {
        kit::empty(ui, "Nothing is due. Add “📅 2026-03-14” to a task to see it here.");
    }
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, kit::row(ui), due.len(), |ui, rows| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (i, t) in due[rows.clone()].iter().enumerate() {
            ui.push_id(rows.start + i, |ui| {
                let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), kit::row(ui)), Sense::hover());
                let square = egui::Rect::from_center_size(row.left_center() + egui::vec2(16.0, 0.0), egui::Vec2::splat(14.0));
                let check = ui.interact(square.expand(4.0), ui.id().with("check"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                crate::reader::checkbox(ui.painter(), square, false, &c);
                let entry = &w.index.entries[t.entry];
                if check.clicked() {
                    actions.push(Action::Click(Click::TaskIn(entry.path.clone(), t.offset, t.raw.clone())));
                }
                let mut rest = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(row.left() + 26.0, row.top()), row.max)));
                let (day, _) = crate::query::near(t.date(When::Due).unwrap(), today, false, &c);
                if (Row { title: &t.text, right: &day, ..Row::default() }).show(&mut rest).on_hover_text(&entry.path).clicked() {
                    actions.push(Action::Open(entry.path.clone(), Some(t.offset)));
                }
            });
        }
    });
}

fn context(ui: &mut Ui, w: &Workspace, form: &mut Form, look: &Look, actions: &mut Vec<Action>) {
    let Some(tab) = w.tab() else { return };
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        if !tab.is_plain() {
            actions.extend(props::show(ui, tab, form, &w.vault.types, &look.colors).map(Action::Click));
        }
        kit::section(ui, "Outline", None);
        if tab.note.headings.is_empty() {
            kit::empty(ui, "No headings");
        }
        let top = tab.note.headings.iter().map(|h| h.level).min().unwrap_or(1);
        for h in &tab.note.headings {
            if (Row { title: &h.text, depth: usize::from(h.level - top), ..Row::default() }).show(ui).clicked() {
                actions.push(Action::Open(tab.path.clone(), Some(h.offset as usize)));
            }
        }
        ui.add_space(12.0);
        let here = w.index.find(&tab.path);
        let backlinks = here.map_or(&[][..], |i| w.index.backlinks(i));
        kit::section(ui, "Backlinks", Some(backlinks.len()));
        if backlinks.is_empty() {
            kit::empty(ui, "No note links here");
        }
        let mut last = None;
        for b in backlinks {
            // One line per note, leading to its first link here.
            if last.replace(b.source) == Some(b.source) {
                continue;
            }
            let entry = &w.index.entries[b.source];
            if (Row { title: entry.name(), icon: Some(icon::FILE_TEXT), ..Row::default() }).show(ui).clicked() {
                let at = entry.note.as_ref().map(|n| n.links[b.link].offset as usize);
                actions.push(Action::Open(entry.path.clone(), at));
            }
        }
        ui.add_space(12.0);
        let mut seen = std::collections::HashSet::new();
        let links: Vec<_> = tab.note.links.iter().filter(|l| !l.target.is_empty() && seen.insert(&l.target)).collect();
        kit::section(ui, "Links", Some(links.len()));
        for link in links {
            let target = here.and_then(|from| w.index.resolve(&link.target, from));
            let title = target.map_or(link.target.as_str(), |i| w.index.entries[i].name());
            let row = Row { title, icon: Some(if target.is_some() { icon::LINK } else { icon::FILE_PLUS }), faint: target.is_none(), ..Row::default() };
            if row.show(ui).clicked() {
                actions.push(match target {
                    Some(i) => open(w, &w.index.entries[i].path),
                    None => Action::Click(Click::Vault(link.target.clone())),
                });
            }
        }
        ui.add_space(40.0);
    });
}

/// In the corner, so that it takes no line of its own.
#[allow(clippy::too_many_arguments)]
fn status(ctx: &egui::Context, vim: Option<&Vim>, sync: &Sync, c: &theme::Colors, actions: &mut Vec<Action>) {
    let failed = if let Some(Err(e)) = &sync.last { Some(e) } else { None };
    if vim.is_none() && failed.is_none() && !sync.is_running() {
        return;
    }
    egui::Area::new("status".into()).anchor(egui::Align2::RIGHT_BOTTOM, [0.0, 0.0]).order(egui::Order::Middle).show(ctx, |ui| {
        let corner = egui::CornerRadius { nw: 8, ..Default::default() };
        egui::Frame::new().fill(c.side).stroke(egui::Stroke::new(1.0, c.line)).corner_radius(corner).inner_margin(egui::Margin::symmetric(12, 5)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let small = |text: String, color| RichText::new(text).size(12.0).color(color);
                if let Some(vim) = vim {
                    vim::view::mode(ui, vim, c);
                }
                if let Some(text) = sync.text() {
                    ui.label(small(text, c.muted));
                } else if let Some(e) = failed
                    && ui.add(egui::Label::new(small("Not synced".into(), ui.visuals().warn_fg_color)).sense(Sense::click())).on_hover_text(e).clicked()
                {
                    actions.push(Action::Run(Command::Sync));
                }
            });
        });
    });
}

/// Says what was done, for a few seconds. Problems stay until they are clicked.
fn toast(ctx: &egui::Context, w: &mut Workspace, last: &mut (String, f64), c: &theme::Colors) {
    let now = ctx.input(|i| i.time);
    let notice = w.notice.clone().unwrap_or_default();
    if notice != last.0 {
        *last = (notice.clone(), now);
    }
    let left = last.1 + 7.0 - now;
    let show = |id: &str, y: f32, icon: char, color, text: &str| {
        let area = egui::Area::new(egui::Id::new(id)).anchor(egui::Align2::RIGHT_TOP, [-16.0, y]).order(egui::Order::Foreground);
        let r = area.show(ctx, |ui| {
            let frame = egui::Frame::popup(ui.style()).fill(c.window).inner_margin(egui::Margin::symmetric(14, 11)).show(ui, |ui| {
                ui.set_max_width(360.0);
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(icon).font(kit::icon_font(16.0)).color(color));
                    ui.add(egui::Label::new(RichText::new(text).color(c.text)).wrap());
                });
            });
            ui.interact(frame.response.rect, ui.id().with("hide"), Sense::click()).on_hover_text("Click to hide").clicked()
        });
        (r.inner, r.response.rect.bottom())
    };
    let mut y = kit::STRIP + 12.0;
    if let Some(e) = &w.error {
        let (clicked, bottom) = show("error", y, icon::CIRCLE_X, ctx.global_style().visuals.error_fg_color, e);
        y = bottom + 8.0;
        if clicked {
            w.error = None;
        }
    }
    if !notice.is_empty() && left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        if show("notice", y, icon::INFO, c.accent, &notice).0 {
            last.1 = f64::MIN;
        }
    }
}

/// What can be done with a note.
fn more_menu(ui: &mut Ui, split: bool, run: &mut dyn FnMut(Command)) {
    let more = kit::button(ui, icon::ELLIPSIS_VERTICAL, "More", false);
    egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(210.0);
        let groups: [&[(&str, Command)]; 4] = [
            &[("Find…", Command::Find), ("Find and replace…", Command::Replace), ("Fold all sections", Command::FoldAll), ("Unfold all sections", Command::UnfoldAll)],
            &[(if split { "Close split" } else { "Show two notes side by side" }, Command::Split), ("Show local graph", Command::LocalGraph), ("Bookmark", Command::Bookmark), ("Copy link", Command::CopyLink)],
            &[("Rename or move…", Command::Rename), ("Make a copy", Command::Duplicate), ("Insert template…", Command::Template), ("Insert table", Command::NewTable), ("Earlier versions…", Command::Versions), ("Export as PDF…", Command::Pdf)],
            &[("Open in default program", Command::OpenOutside), ("Move to trash…", Command::Trash)],
        ];
        for (n, group) in groups.iter().enumerate() {
            if n > 0 {
                ui.separator();
            }
            for (name, command) in *group {
                if ui.button(*name).clicked() {
                    run(*command);
                }
            }
        }
    });
}

/// Where a note is, and what can be done with it.
fn view_header(ui: &mut Ui, tab: &crate::workspace::Tab, i: usize, active: bool, split: bool, count: Option<(usize, usize, usize)>, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), Sense::hover());
    let mut run = |command| actions.extend([Action::Activate(i), Action::Run(command)]);
    let inner = rect.shrink2(egui::vec2(10.0, 0.0));
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(Align::Center)));
    left.spacing_mut().item_spacing.x = 2.0;
    if kit::button(&mut left, icon::ARROW_LEFT, "Go back (Ctrl+Alt+Left)", false).clicked() {
        run(Command::Back);
    }
    if kit::button(&mut left, icon::ARROW_RIGHT, "Go forward (Ctrl+Alt+Right)", false).clicked() {
        run(Command::Forward);
    }
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 2.0;
    more_menu(&mut right, split, &mut run);
    if !tab.is_canvas() {
        let (icon, name) = if tab.reading { (icon::SQUARE_PEN, "Edit (Ctrl+E)") } else { (icon::BOOK_OPEN, "Read (Ctrl+E)") };
        if kit::button(&mut right, icon, name, false).clicked() {
            run(Command::Reading);
        }
    }
    let mut room = 90.0;
    if let Some((words, letters, links)) = count.filter(|_| rect.width() > 460.0) {
        let many = |n: usize, one: &str, more: &str| format!("{n} {}", if n == 1 { one } else { more });
        right.add_space(6.0);
        let text = RichText::new(many(words, "word", "words")).size(12.0).color(c.dim);
        right.label(text).on_hover_text(format!("{}\n{}", many(letters, "character", "characters"), many(links, "note links here", "notes link here")));
        room = rect.right() - right.min_rect().left() + 8.0;
    }
    let folder = tab.path.rsplit_once('/').map_or(String::new(), |(f, _)| f.replace('/', "  /  ") + "  /  ");
    let title = kit::galley(ui, tab.title(), egui::FontId::proportional(12.5), if active { c.text } else { c.dim }, rect.width() - 2.0 * room);
    let folder = kit::galley(ui, &folder, egui::FontId::proportional(12.5), c.dim, rect.width() - 2.0 * room - title.size().x);
    let start = rect.center() - egui::vec2((title.size().x + folder.size().x) / 2.0, title.size().y / 2.0);
    let next = start + egui::vec2(folder.size().x, 0.0);
    ui.painter().galley(start, folder, c.dim);
    ui.painter().galley(next, title, c.text);
}

fn nothing_open(ui: &mut Ui, settings: &Settings, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.36);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new("No note is open").font(theme::bold(17.0)).color(c.text));
        ui.add_space(6.0);
        for (name, command) in [("Create new note", Command::NewNote), ("Go to note", Command::Switcher), ("See all commands", Command::Palette)] {
            let keys = COMMANDS.iter().find(|i| i.command == command).map_or("", |i| i.keys(settings));
            let text = if keys.is_empty() || kit::phone(ui) { name.to_owned() } else { format!("{name} ({keys})") };
            if ui.add(egui::Label::new(RichText::new(text).color(c.accent)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.push(Action::Run(command));
            }
        }
    });
}

/// The strip along the top, with the open notes.
fn tabs(ui: &mut Ui, w: &Workspace, graph: bool, last: bool, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    let (strip, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), kit::STRIP), Sense::hover());
    ui.painter().hline(strip.x_range(), strip.bottom() - 0.5, egui::Stroke::new(1.0, c.line));
    kit::drag_area(ui, strip, "drag tabs");
    let mut space = strip;
    if last {
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(strip.shrink2(egui::vec2(8.0, 0.0))).layout(egui::Layout::right_to_left(Align::Center)));
        kit::window_buttons(&mut right);
        if !w.tabs.is_empty() && kit::button(&mut right, icon::PANEL_RIGHT, "Show right sidebar", false).clicked() {
            actions.push(Action::Run(Command::RightPanel));
        }
        space.max.x = right.min_rect().left() - 8.0;
    }
    space.min.x += 8.0;
    let count = w.tabs.len() + usize::from(graph);
    let wide = ((space.width() - 40.0) / count.max(1) as f32).clamp(64.0, 190.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(space).layout(egui::Layout::left_to_right(Align::Center)));
    egui::ScrollArea::horizontal().id_salt("tabs").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_height(kit::STRIP);
        for n in 0..count {
            let i = n.checked_sub(usize::from(graph));
            let tab = i.map(|i| &w.tabs[i]);
            let on = if graph { i.is_none() } else { i == Some(w.active) };
            let (whole, _) = ui.allocate_exact_size(egui::vec2(wide, kit::STRIP), Sense::hover());
            let rect = egui::Rect::from_min_max(whole.min + egui::vec2(0.0, 6.0), whole.max);
            let response = ui.interact(rect, ui.id().with(("tab", n)), Sense::click());
            let title = tab.map_or("Graph", |t| t.title());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, format!("Tab {title}")));
            let near = ui.rect_contains_pointer(rect);
            if on {
                ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, egui::Stroke::new(2.0, c.accent));
            } else if near {
                ui.painter().rect_filled(rect.shrink2(egui::vec2(3.0, 4.0)), 6.0, c.hover);
            }
            let color = if on { c.bright } else { c.muted };
            let text = kit::galley(ui, title, egui::FontId::proportional(12.5), color, rect.width() - 38.0);
            ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0), text, color);
            let end = egui::Rect::from_center_size(egui::pos2(rect.right() - 15.0, rect.center().y), egui::Vec2::splat(20.0));
            let close = ui.interact(end, response.id.with("close"), Sense::click());
            close.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Close {title}")));
            if tab.is_some_and(|t| t.dirty) && !kit::over(&close) {
                ui.painter().circle_filled(end.center(), 3.5, c.accent);
            } else if on || near {
                if kit::over(&close) {
                    ui.painter().rect_filled(end, 5.0, c.active);
                }
                ui.painter().text(end.center(), egui::Align2::CENTER_CENTER, icon::X, kit::icon_font(13.0), if kit::over(&close) { c.bright } else { c.dim });
            }
            let closing = close.clicked() || response.middle_clicked();
            match i {
                None if closing || response.clicked() => actions.push(Action::Run(Command::Graph)),
                Some(i) if closing => actions.push(Action::Close(i)),
                Some(i) if response.clicked() => actions.push(Action::Activate(i)),
                _ => {}
            }
            if let Some(tab) = tab {
                response.on_hover_text(&tab.path);
            }
        }
        ui.add_space(6.0);
        if kit::button(ui, icon::PLUS, "New note", false).clicked() {
            actions.push(Action::Run(Command::NewNote));
        }
    });
}

/// Renames something. Open notes keep their place.
fn rename(ctx: &egui::Context, w: &mut Workspace, from: &str, to: &str) {
    let editor = |path: &str| egui::Id::new(("editor", path));
    let was: Vec<(String, _)> = w.tabs.iter().map(|t| (t.path.clone(), egui::TextEdit::load_state(ctx, editor(&t.path)))).collect();
    w.rename(from, to);
    for (tab, (path, state)) in w.tabs.iter_mut().zip(was).filter(|(t, old)| t.path != old.0) {
        if let Some(state) = state {
            state.store(ctx, editor(&tab.path));
        }
        if ctx.memory(|m| m.has_focus(editor(&path))) {
            ctx.memory_mut(|m| m.request_focus(editor(&tab.path)));
        }
        if !tab.reading {
            tab.select = Some(tab.selection.clone());
        }
    }
}

/// What to do about a note that could not be saved.
fn messages(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    let i = w.active;
    let Some(problem) = w.tab().and_then(|t| t.problem.as_ref()) else { return };
    let color = ui.visuals().warn_fg_color;
    egui::Frame::new().fill(color.gamma_multiply(0.14)).inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(icon::TRIANGLE_ALERT).font(kit::icon_font(16.0)).color(color));
            ui.label(problem);
            for (name, action) in [("Keep my version", Action::Overwrite(i)), ("Load the file", Action::Reload(i)), ("Close without saving", Action::Discard(i))] {
                if ui.button(name).clicked() {
                    actions.push(action);
                }
            }
        });
    });
}

/// What the settings are about.
struct Around<'a> {
    settings: &'a Settings,
    addons: &'a Addons,
    place: Option<&'a Place>,
    sync: &'a Sync,
}

impl Dialog {
    fn show(&mut self, ctx: &egui::Context, w: &Workspace, around: &Around, form: &mut bucket::Form, vault: &mut String, actions: &mut Vec<Action>) {
        // Escape belongs to the field that waits for keys.
        let capturing = matches!(self, Dialog::Settings { capture: Some(_), .. });
        let enter = ctx.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
        let mut modal = egui::Modal::new(egui::Id::new("dialog"));
        if kit::phone_style(&ctx.global_style()) && matches!(self, Dialog::Settings { .. }) {
            // A page of its own, from the top of the screen.
            let area = egui::Modal::default_area(egui::Id::new("dialog")).anchor(egui::Align2::CENTER_TOP, [0.0, 0.0]);
            let frame = egui::Frame::new().fill(theme::now(ctx).panel).inner_margin(egui::Margin { left: 18, right: 18, top: 12, bottom: 4 });
            modal = modal.area(area).frame(frame).backdrop_color(egui::Color32::TRANSPARENT);
        } else if kit::phone_style(&ctx.global_style()) {
            modal = modal.frame(egui::Frame::popup(&ctx.global_style()).corner_radius(14).inner_margin(egui::Margin::symmetric(18, 16)));
        }
        let modal = modal.show(ctx, |ui| {
            let mut answer = |ui: &mut Ui, name: &str, action: Action| {
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(Align::Center), |ui| {
                    if kit::primary(ui, name).clicked() || enter {
                        actions.push(action);
                    } else if ui.button("Cancel").clicked() {
                        actions.push(Action::Dismiss);
                    }
                });
            };
            let title = |ui: &mut Ui, text: &str| {
                ui.set_width(440.0f32.min(ui.ctx().content_rect().width() - if kit::phone(ui) { 72.0 } else { 48.0 }));
                ui.label(RichText::new(text).font(theme::bold(17.0)).color(kit::colors(ui).bright));
                ui.add_space(6.0);
            };
            match self {
                Dialog::Rename { from, to, started } => {
                    title(ui, "Rename or move");
                    ui.weak("Links to it are updated.");
                    // The name without its extension is what people usually change.
                    let start = to.rfind('/').map_or(0, |i| i + 1);
                    let end = to.rfind('.').filter(|i| *i > start && w.index.find(from).is_some()).unwrap_or(to.len());
                    input(ui, to, started, start..end);
                    let to = to.trim().to_owned();
                    // Losing the extension would turn a note into something else.
                    // Without it, the file would no longer open here.
                    let missing = [".md", ".canvas", ".base"].into_iter().find(|e| from.ends_with(e) && !to.ends_with(e));
                    let to = format!("{to}{}", missing.unwrap_or_default());
                    answer(ui, "Rename", Action::Rename(from.clone(), to));
                }
                Dialog::Folder { name, started } => {
                    title(ui, "New folder");
                    let end = name.len();
                    input(ui, name, started, end..end);
                    answer(ui, "Create", Action::Folder(name.clone()));
                }
                Dialog::Tag { from, to, started } => {
                    title(ui, &format!("Rename #{from}"));
                    ui.weak("In every note, together with the tags below it. If the new name is in use, they become one tag.");
                    let end = to.len();
                    input(ui, to, started, 0..end);
                    answer(ui, "Rename", Action::RenameTag(from.clone(), to.clone()));
                }
                Dialog::Capture { text, task } => {
                    title(ui, "Add to today's note");
                    let field = ui.add(egui::TextEdit::multiline(text).desired_rows(2).return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)).hint_text("What is on your mind?").desired_width(f32::INFINITY).margin(FIELD));
                    keep_focus(&field, ());
                    ui.add_space(4.0);
                    if kit::check(ui, task, "As a task").clicked() {
                        field.request_focus();
                    }
                    // All of it belongs to the item.
                    let line = format!("- {}{}", if *task { "[ ] " } else { "" }, text.trim().lines().map(str::trim_end).collect::<Vec<_>>().join("\n  "));
                    answer(ui, "Add", if text.trim().is_empty() { Action::Dismiss } else { Action::Capture(line) });
                }
                Dialog::Daily { new, then } => {
                    title(ui, "Where do daily notes go?");
                    ui.weak("This vault does not say it, so here is what its notes look like. It is asked only once, and can be changed in the settings.");
                    // With a keyboard on the screen there is little space.
                    let high = (ui.ctx().content_rect().height() - 290.0).max(120.0);
                    egui::ScrollArea::vertical().max_height(high).show(ui, |ui| daily::fields(ui, w, new, false));
                    answer(ui, if matches!(then, Then::Open(_)) { "Open the note" } else { "Add" }, Action::Daily(new.clone(), Some(then.clone())));
                }
                Dialog::Trash(path) => {
                    title(ui, &format!("Move “{path}” to the trash?"));
                    let links = w.index.find(path).map_or(0, |i| w.index.backlinks(i).len());
                    if links > 0 {
                        ui.weak(if links == 1 { "1 link leads to it.".to_owned() } else { format!("{links} links lead to it.") });
                    }
                    answer(ui, "Move to trash", Action::Trash(path.clone()));
                }
                Dialog::Pdf { note, to } => {
                    title(ui, "Export as PDF");
                    keep_focus(&ui.add(egui::TextEdit::singleline(to).desired_width(f32::INFINITY).margin(FIELD)), ());
                    ui.weak("On A4 pages, as in the reading view.");
                    answer(ui, "Export", Action::Pdf(note.clone(), PathBuf::from(to.trim())));
                }
                Dialog::Vault => {
                    title(ui, "Open another vault");
                    keep_focus(&ui.add(egui::TextEdit::singleline(vault).desired_width(f32::INFINITY).margin(FIELD)), ());
                    answer(ui, "Open", Action::Vault(PathBuf::from(vault.trim())));
                }
                Dialog::Settings { page, filter, capture } => settings_page(ui, w, around, form, page, filter, capture, actions),
                Dialog::Deletions { here, there, of } => {
                    title(ui, "Delete that many files?");
                    let text = if here >= there {
                        format!("{here} of {of} files are no longer in the bucket. If you did not delete them on another device, the bucket may have been emptied, or its folder renamed. Going on moves them to the trash in this vault.")
                    } else {
                        format!("{there} of {of} files are no longer in this vault. If you did not delete them, a disk may be missing. Going on deletes them in the bucket, and then on your other devices.")
                    };
                    ui.add(egui::Label::new(text).wrap());
                    answer(ui, "Delete them", Action::SyncAnyway);
                }
            }
        });
        // A click beside it must not throw away what was written or shared.
        let kept = matches!(self, Dialog::Capture { text, .. } if !text.trim().is_empty()) && modal.backdrop_response.clicked();
        if !capturing && !kept && modal.should_close() {
            actions.push(Action::Dismiss);
        }
    }
}

/// The space around the text in the fields of dialogs.
pub(crate) const FIELD: egui::Margin = egui::Margin::symmetric(10, 7);

/// Keeps the keyboard in the only field there is. On a phone it only starts there, since closing the
/// keyboard shows more of the rest. `what` differs for what replaces each other in the same place.
fn keep_focus(field: &egui::Response, what: impl std::hash::Hash + std::fmt::Debug) {
    let (ctx, id) = (&field.ctx, field.id.with(("kept", what)));
    let now = ctx.cumulative_frame_nr();
    let last: Option<u64> = ctx.data_mut(|d| d.get_temp_mut_or_default::<Option<u64>>(id).replace(now));
    if !kit::phone_style(&ctx.global_style()) || last.is_none_or(|l| l + 1 < now) {
        field.request_focus();
    }
}

/// A text field that starts with part of its text selected.
fn input(ui: &mut Ui, text: &mut String, started: &mut bool, select: std::ops::Range<usize>) {
    let mut output = egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(FIELD).show(ui);
    keep_focus(&output.response, ());
    if !std::mem::replace(started, true) {
        output.response.request_focus();
        let cursor = |at: usize| egui::text::CCursor::new(text[..at].chars().count());
        output.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(cursor(select.start), cursor(select.end))));
        output.state.store(ui.ctx(), output.response.id);
    }
}

#[expect(clippy::too_many_arguments)]
fn settings_page(ui: &mut Ui, w: &Workspace, around: &Around, form: &mut bucket::Form, page: &mut Page, filter: &mut String, capture: &mut Option<&'static str>, actions: &mut Vec<Action>) {
    let (old, addons) = (around.settings, around.addons);
    let mut new = old.clone();
    let c = kit::colors(ui);
    let names = [
        (Page::Appearance, icon::PALETTE, "Appearance"),
        (Page::Editor, icon::SQUARE_PEN, "Editor"),
        (Page::Daily, icon::CALENDAR_DAYS, "Daily notes"),
        (Page::Sync, icon::REFRESH_CW, "Sync"),
        (Page::Addons, icon::BLOCKS, "Add-ons"),
        (Page::Keys, icon::KEYBOARD, "Hotkeys"),
    ];
    let phone = kit::phone(ui);
    let window = ui.ctx().content_rect().size();
    // Below it is the button that pastes.
    let below = if phone && ui.memory(|m| m.focused().is_some()) { phone::PASTE } else { 0.0 };
    let size = if phone { window - egui::vec2(36.0, 16.0 + below) } else { egui::vec2((window.x - 80.0).clamp(420.0, 860.0), (window.y - 100.0).clamp(200.0, 620.0)) };
    let (all, _) = ui.allocate_exact_size(size, Sense::hover());
    let body = if phone {
        all
    } else {
        // The list of pages reaches to the edge of the window it is in.
        let edge = ui.style().spacing.window_margin;
        let list = egui::Rect::from_min_max(all.min - edge.left_top(), egui::pos2(all.left() + 190.0, all.bottom() + edge.bottomf()));
        let round = ui.visuals().window_corner_radius.nw;
        ui.painter().rect_filled(list.shrink(1.0), egui::CornerRadius { nw: round, sw: round, ..Default::default() }, c.side);
        let mut pages = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink(12.0)));
        pages.spacing_mut().item_spacing.y = 2.0;
        pages.add_space(6.0);
        kit::section(&mut pages, "Settings", None);
        for (at, icon, name) in names {
            if (Row { title: name, icon: Some(icon), selected: *page == at, ..Row::default() }).show(&mut pages).clicked() {
                (*page, *capture) = (at, None);
            }
        }
        egui::Rect::from_min_max(egui::pos2(list.right() + 28.0, all.top() + 10.0), all.max - egui::vec2(10.0, 0.0))
    };
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let ui = &mut ui;
    ui.horizontal(|ui| {
        ui.label(RichText::new(names.iter().find(|n| n.0 == *page).unwrap().2).font(theme::bold(19.0)).color(c.bright));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if kit::button(ui, icon::X, "Close settings", false).clicked() {
                actions.push(Action::Dismiss);
            }
        });
    });
    if phone {
        ui.add_space(4.0);
        kit::segments(ui, &[(Page::Appearance, "Look"), (Page::Editor, "Editor"), (Page::Daily, "Daily notes"), (Page::Sync, "Sync")], page);
    }
    ui.add_space(6.0);
    if *page == Page::Keys {
        ui.add(egui::TextEdit::singleline(filter).hint_text("Find a command").desired_width(f32::INFINITY).margin(FIELD));
        ui.add_space(6.0);
    }
    let mut plugins = new.plugins.get(&w.root).cloned().unwrap_or_default();
    egui::ScrollArea::vertical().id_salt(*page as u8).auto_shrink(false).show(ui, |ui| {
        ui.set_width(ui.available_width() - if phone { 0.0 } else { 12.0 });
        ui.spacing_mut().item_spacing.y = 0.0;
        match page {
            Page::Appearance => {
                kit::wide_setting(ui, "Colours", "Light and dark have a theme each.", |ui| {
                    kit::segments(ui, &[(Theme::System, if phone { "Automatic" } else { "Same as the desktop" }), (Theme::Light, "Light"), (Theme::Dark, "Dark")], &mut new.theme);
                });
                themes(ui, &mut new);
                kit::wide_setting(ui, "Accent", "Of links and everything that is on or chosen.", |ui| accents(ui, &mut new));
                kit::setting(ui, "Colourful headings", "In the colours that the theme has for them.", |ui| kit::toggle(ui, &mut new.colorful, "Colourful headings"));
                kit::wide_setting(ui, "Font", "Of notes.", |ui| kit::segments(ui, &[(Font::OpenSans, "Open Sans"), (Font::Inter, "Inter")], &mut new.font));
                kit::wide_setting(ui, "Text size", "Of notes, both while reading and editing.", |ui| {
                    let mut size = f64::from(new.text_size);
                    let text = size.to_string();
                    if kit::slider(ui, &mut size, 9.0..=40.0, 0.5, "Text size", &text).changed() {
                        new.text_size = size as f32;
                    }
                });
                if phone {
                    return;
                }
                kit::wide_setting(ui, "Width of text", "Lines are easier to read if they are not too long.", |ui| {
                    let mut width = f64::from(new.line_width);
                    let text = width.to_string();
                    if kit::slider(ui, &mut width, 300.0..=2000.0, 10.0, "Width of text", &text).changed() {
                        new.line_width = width as f32;
                    }
                });
            }
            Page::Editor => {
                kit::setting(ui, "Live preview", "Hide Markdown punctuation except where the cursor is.", |ui| kit::own(ui, &mut new.live_preview, new.vault.live, "Live preview"));
                kit::setting(ui, "Open notes for reading", "New tabs start in the reading view.", |ui| kit::own(ui, &mut new.open_in_reading_view, new.vault.reading, "Open notes for reading"));
                kit::setting(ui, "Name above the note", "As a title, unless the note starts with a heading that says the same.", |ui| kit::own(ui, &mut new.title, new.vault.title, "Name above the note"));
                kit::setting(ui, "Pictures from the web", "Show them in notes. The sites they are on can see when you do.", |ui| kit::toggle(ui, &mut new.web_pictures, "Pictures from the web"));
                if phone {
                    return;
                }
                kit::wide_setting(ui, "Scroll speed", "Of wheels and touchpads.", |ui| {
                    let mut speed = f64::from(new.scroll_speed);
                    let text = format!("{speed:.1}×");
                    if kit::slider(ui, &mut speed, 0.4..=3.0, 0.1, "Scroll speed", &text).changed() {
                        new.scroll_speed = speed as f32;
                    }
                });
                kit::setting(ui, "Line numbers", "", |ui| kit::own(ui, &mut new.line_numbers, new.vault.line_numbers, "Line numbers"));
                let about = "Edit with the keys of Vim. Your own ones go in the file .obsidian.vimrc in the vault.";
                kit::setting(ui, "Vim mode", about, |ui| kit::own(ui, &mut new.vim, new.vault.vim, "Vim mode"));
            }
            Page::Daily => {
                let old = match w.daily() {
                    Ok(d) => d,
                    Err(e) => {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("The settings in the vault could not be read: {e}"));
                        return;
                    }
                };
                let mut new = old.clone();
                daily::fields(ui, w, &mut new, true);
                if let Some(guess) = w.daily_guess() {
                    ui.add_space(10.0);
                    if ui.button("Fill in from the notes here").clicked() {
                        new = guess;
                    }
                }
                if new != old {
                    actions.push(Action::Daily(new, None));
                }
            }
            Page::Sync => {
                let last = if around.place.is_some() { around.sync.last.as_ref() } else { None };
                match form.show(ui, around.place, last, around.sync.text()) {
                    Some(Chosen::Save(place)) => actions.push(Action::Place(Some(place))),
                    Some(Chosen::Forget) => actions.push(Action::Place(None)),
                    None => {}
                }
                if around.place.is_some() || kit::phone(ui) || !w.root.join(".git").exists() {
                    return;
                }
                let about = "Records every change in this vault, gets what is new from the remote branch, and sends yours. If a note changed on both sides, both versions are kept. The vault must be a Git repository of its own.";
                kit::setting(ui, "Sync with Git", about, |ui| {
                    if kit::primary(ui, "Sync now").clicked() {
                        actions.push(Action::Run(Command::Sync));
                    }
                });
                kit::setting(ui, "Minutes between syncs", "", |ui| {
                    let mut minutes = f64::from(plugins.sync_minutes);
                    let text = if minutes == 0.0 { "Only when asked".into() } else { minutes.to_string() };
                    if kit::slider(ui, &mut minutes, 0.0..=60.0, 1.0, "Minutes between syncs", &text).changed() {
                        plugins.sync_minutes = minutes as _;
                    }
                });
            }
            Page::Addons => {
                if addons.all.is_empty() && addons.broken.is_empty() {
                    ui.label(RichText::new("None in this vault. They go in .ape/addons.").color(c.muted));
                }
                for a in &addons.all {
                    let m = &a.manifest;
                    let may = |p: &str| m.permissions.iter().any(|x| x == p);
                    let rights = match (may("read"), may("write")) {
                        (true, true) => "can read all notes and create new ones",
                        (true, false) => "can read all notes",
                        (false, true) => "can read the open note and create new ones",
                        (false, false) => "can read and change the open note only",
                    };
                    let mut on = a.on;
                    let name = format!("{} {}", m.name, m.version);
                    if kit::setting(ui, &name, &format!("When you use it, it {rights}."), |ui| kit::toggle(ui, &mut on, &name)).changed() {
                        if on {
                            plugins.addons.insert(m.id.clone(), m.permissions.clone());
                        } else {
                            plugins.addons.remove(&m.id);
                        }
                    }
                }
                for (name, why) in &addons.broken {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("{name} cannot be used: {why}"));
                }
            }
            Page::Keys => hotkeys(ui, old, &mut new, filter, capture),
        }
    });
    if plugins != new.plugins.get(&w.root).cloned().unwrap_or_default() {
        new.plugins.insert(w.root.clone(), plugins);
    }
    if new != *old {
        actions.push(Action::Settings(new));
    }
}

/// The settings with a theme chosen.
fn with_theme(settings: &Settings, p: &theme::Palette) -> Settings {
    let mut new = settings.clone();
    *(if p.dark { &mut new.dark } else { &mut new.light }) = p.id.to_owned();
    if new.theme != Theme::System {
        new.theme = if p.dark { Theme::Dark } else { Theme::Light };
    }
    // Obsidian's accent goes with its own colors.
    if new.accent.is_none() && new.vault.accent.is_some() {
        new.accent = Some(String::new());
    }
    new
}

/// Every theme as a small window in its colors.
fn themes(ui: &mut Ui, new: &mut Settings) {
    let (c, gap) = (kit::colors(ui), 10.0);
    let least = if kit::phone(ui) { 140.0 } else { 104.0 };
    let columns = ((ui.available_width() + gap) / (least + gap)).floor().max(1.0);
    let wide = ((ui.available_width() + gap) / columns - gap).floor();
    for dark in [false, true] {
        ui.add_space(12.0);
        ui.label(RichText::new(if dark { "Dark theme" } else { "Light theme" }).size(if kit::phone(ui) { 15.0 } else { 14.0 }).color(c.text));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(gap, 8.0);
            for p in palettes::ALL.iter().filter(|p| p.dark == dark) {
                let on = theme::palette(if dark { &new.dark } else { &new.light }, dark) == p;
                let (rect, response) = ui.allocate_exact_size(egui::vec2(wide, 84.0), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, p.name));
                if ui.is_rect_visible(rect) {
                    let card = egui::Rect::from_min_size(rect.min, egui::vec2(wide, 62.0));
                    theme_card(ui.painter(), card, &theme::colors(p, &Settings { accent: Some(String::new()), ..new.clone() }));
                    let edge = if on { egui::Stroke::new(2.0, c.accent) } else { egui::Stroke::new(1.0, if kit::over(&response) { c.dim } else { c.line }) };
                    ui.painter().rect_stroke(card, 7.0, edge, egui::StrokeKind::Inside);
                    let color = if on { c.accent } else if kit::over(&response) { c.bright } else { c.muted };
                    let name = kit::galley(ui, p.name, egui::FontId::proportional(12.0), color, wide);
                    ui.painter().galley(egui::pos2(rect.center().x - name.size().x / 2.0, card.bottom() + 5.0), name, color);
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *new = with_theme(new, p);
                }
            }
        });
        ui.add_space(12.0);
        kit::line(ui);
    }
}

fn theme_card(painter: &egui::Painter, card: egui::Rect, c: &theme::Colors) {
    painter.rect_filled(card, 7.0, c.panel);
    let side = egui::Rect::from_min_size(card.min, egui::vec2(card.width() * 0.26, card.height()));
    painter.rect_filled(side, egui::CornerRadius { nw: 7, sw: 7, ..Default::default() }, c.side);
    painter.vline(side.right(), card.y_range().shrink(1.0), egui::Stroke::new(1.0, c.line));
    let bar = |x: f32, y: f32, wide: f32, high: f32, color| {
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(x, card.top() + y), egui::vec2(wide, high)), high / 2.0, color);
    };
    for (i, part) in [0.6, 0.45, 0.55].into_iter().enumerate() {
        bar(side.left() + 7.0, 14.0 + 10.0 * i as f32, side.width() * part, 3.0, if i == 0 { c.accent } else { c.dim });
    }
    let (left, room) = (side.right() + 9.0, card.right() - side.right() - 18.0);
    bar(left, 12.0, room * 0.55, 5.0, c.heads[0]);
    bar(left, 23.0, room * 0.92, 3.0, c.text);
    bar(left, 30.0, room * 0.4, 3.0, c.text);
    bar(left + room * 0.45, 30.0, room * 0.3, 3.0, c.accent);
    painter.rect_filled(egui::Rect::from_min_size(egui::pos2(left, card.top() + 39.0), egui::vec2(room, 13.0)), 3.0, c.code);
    bar(left + 5.0, 44.0, room * 0.2, 3.0, c.word);
    bar(left + 8.0 + room * 0.2, 44.0, room * 0.25, 3.0, c.call);
    bar(left + 11.0 + room * 0.45, 44.0, room * 0.25, 3.0, c.string);
}

/// Colors to choose from, of which the first is the one of the vault, or that of the theme.
fn accents(ui: &mut Ui, new: &mut Settings) {
    const ALL: [(&str, &str); 8] = [("", "As the theme"), ("2fa67c", "Green"), ("8a5cf5", "Violet"), ("4c8df6", "Blue"), ("e0559b", "Pink"), ("e5534b", "Red"), ("e08a2b", "Orange"), ("d0a215", "Yellow")];
    ui.spacing_mut().item_spacing.x = 7.0;
    let dark = ui.visuals().dark_mode;
    let mut all: Vec<(Option<String>, &str)> = ALL.iter().map(|(hex, name)| (Some((*hex).to_owned()), *name)).collect();
    match &new.vault.accent {
        Some(_) => all.insert(0, (None, "As in Obsidian")),
        None => all[0].0 = None,
    }
    for (value, name) in all {
        let shown = value.as_deref().or(new.vault.accent.as_deref()).filter(|v| !v.is_empty());
        let color = theme::with_accent(theme::palette(if dark { &new.dark } else { &new.light }, dark), shown).accent;
        let size = if kit::phone(ui) { 34.0 } else { 22.0 };
        let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::click());
        ui.painter().circle_filled(rect.center(), size * 0.36, color);
        let on = new.accent == value;
        if on || kit::over(&response) {
            ui.painter().circle_stroke(rect.center(), size * 0.48, egui::Stroke::new(1.5, if on { color } else { kit::colors(ui).line }));
        }
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
        if response.on_hover_text(name).clicked() {
            new.accent = value;
        }
    }
}

fn hotkeys(ui: &mut Ui, old: &Settings, new: &mut Settings, filter: &str, capture: &mut Option<&'static str>) {
    if let Some(id) = *capture {
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        if let Some((key, m)) = pressed {
            let mut text = String::new();
            for (held, name) in [(m.command, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
                if held {
                    text += name;
                }
            }
            // “,” rather than “Comma”; a “+” would look like the one between keys.
            text += Some(key.symbol_or_name()).filter(|s| s.is_ascii() && *s != "+").unwrap_or(key.name());
            if key == Key::Escape {
                *capture = None;
            } else if commands::parse_keys(&text).is_some() {
                new.hotkeys.insert(id.to_owned(), text);
                *capture = None;
            }
        }
    }
    let words = filter.to_lowercase();
    for c in COMMANDS.iter().filter(|c| matches(c.name, &words)) {
        ui.push_id(c.id, |ui| {
            kit::setting(ui, c.name, "", |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let keys = c.keys(old).to_owned();
                let taken = !keys.is_empty() && COMMANDS.iter().any(|o| o.id != c.id && commands::parse_keys(o.keys(old)) == commands::parse_keys(&keys));
                let text = if *capture == Some(c.id) { "Press keys…".into() } else if keys.is_empty() { "None".into() } else { keys.clone() };
                let text = RichText::new(text).size(12.5);
                let button = ui.button(if taken { text.color(ui.visuals().warn_fg_color) } else { text });
                if taken {
                    button.clone().on_hover_text("Another command has the same keys");
                }
                if button.clicked() {
                    *capture = Some(c.id);
                }
                if !keys.is_empty() && kit::small_button(ui, icon::X, "Remove").clicked() {
                    new.hotkeys.insert(c.id.to_owned(), String::new());
                }
                if old.hotkeys.contains_key(c.id) && kit::small_button(ui, icon::REFRESH_CW, "Reset").clicked() {
                    new.hotkeys.remove(c.id);
                }
            });
        });
    }
}

/// Whether every word in the lowercase query appears.
fn matches(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query.split_whitespace().all(|word| name.contains(word))
}

struct Item {
    title: String,
    detail: String,
    action: Action,
}

/// A line in the palette, the switcher or the search.
fn result(ui: &mut Ui, item: &Item, selected: bool, kind: &OverlayKind, c: &theme::Colors) -> egui::Response {
    // What was found in a note is worth a line of its own, and phones have no room next to a name.
    let phone = kit::phone(ui);
    let two = *kind == OverlayKind::Search || phone && !item.detail.is_empty();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if phone { 54.0 } else if two { 46.0 } else { 32.0 }), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, format!("{} {}", item.title, item.detail)));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if selected || kit::over(&response) {
        ui.painter().rect_filled(rect, 6.0, if selected { c.active } else { c.hover });
    }
    let (mut left, mut right) = (rect.left() + 10.0, rect.right() - 10.0);
    let color = if selected { c.bright } else { c.text };
    let (small, size) = if phone { (egui::FontId::proportional(13.0), 15.5) } else { (egui::FontId::proportional(12.0), 14.0) };
    if phone && matches!(kind, OverlayKind::Switcher | OverlayKind::Search | OverlayKind::Tag(_) | OverlayKind::Template) {
        ui.painter().text(egui::pos2(left + 12.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::FILE_TEXT, kit::icon_font(19.0), c.dim);
        left += 36.0;
    }
    if !two && !item.detail.is_empty() {
        right = if *kind == OverlayKind::Palette {
            kit::keys(ui, egui::pos2(right, rect.center().y), &item.detail)
        } else {
            let text = kit::galley(ui, &item.detail, small.clone(), c.dim, rect.width() * 0.45);
            let at = right - text.size().x;
            ui.painter().galley(egui::pos2(at, rect.center().y - text.size().y / 2.0), text, c.dim);
            at
        } - 12.0;
    }
    let title = kit::galley(ui, &item.title, egui::FontId::proportional(size), color, right - left);
    let edge = if phone { 8.0 } else { 5.0 };
    let y = if two { rect.top() + edge } else { rect.center().y - title.size().y / 2.0 };
    ui.painter().galley(egui::pos2(left, y), title, color);
    if two {
        let text = kit::galley(ui, item.detail.trim(), small, c.muted, right - left);
        ui.painter().galley(egui::pos2(left, rect.bottom() - edge - text.size().y), text, c.muted);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What was looked at before the note that is open, and then the rest.
fn recent(w: &Workspace) -> Vec<usize> {
    let current = w.tab().map(|t| t.path.as_str());
    let mut all: Vec<usize> = w.recent.iter().filter(|p| Some(p.as_str()) != current).filter_map(|p| w.index.find(p)).collect();
    let rest = fuzzy(&w.index, "", 50).into_iter().filter(|i| !all.contains(i) && Some(w.index.entries[*i].path.as_str()) != current && !w.vault.ignored.has(&w.index.entries[*i].path)).collect::<Vec<_>>();
    all.extend(rest);
    all.truncate(50);
    all
}

impl Overlay {
    fn show(&mut self, ctx: &egui::Context, w: &mut Workspace, settings: &Settings, addons: &Addons, actions: &mut Vec<Action>) {
        let (up, down, enter, create) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.key_pressed(Key::Enter) && !i.modifiers.shift,
                i.consume_key(Modifiers::SHIFT, Key::Enter),
            )
        });
        let screen = ctx.content_rect().size();
        let phone = kit::phone_style(&ctx.global_style());
        let typing = phone && ctx.memory(|m| m.focused().is_some());
        // What makes a new note has a line of its own below the list, where fingers can reach it.
        let make = phone && self.kind == OverlayKind::Switcher && !self.query.trim().is_empty();
        let below = if typing { phone::PASTE } else { 0.0 } + if make { 53.0 } else { 0.0 };
        let (top, height) = if phone { (0.0, screen.y - 73.0 - below) } else { (72.0, 380.0) };
        let width = if phone { screen.x } else { (screen.x - 40.0).min(640.0) };
        let c = theme::now(ctx);
        // On a phone, it is a page of its own.
        let frame = if phone { egui::Frame::new().fill(c.panel) } else { egui::Frame::window(&ctx.global_style()).inner_margin(0) };
        let mut back = false;
        egui::Window::new("overlay")
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, top])
            .frame(frame)
            .fixed_size([width, height + if phone { 73.0 + below } else { 80.0 }])
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let hint = match &self.kind {
                    OverlayKind::Palette => "Run a command…",
                    OverlayKind::Switcher => "Find or create a note…",
                    OverlayKind::Search => "Search in all notes…",
                    OverlayKind::Template => "Choose a template…",
                    OverlayKind::Versions => "Restore a version of this note…",
                    OverlayKind::Themes => "Choose a theme…",
                    OverlayKind::Workspaces(_) => "Choose a workspace, or type a name to save the open notes under…",
                    OverlayKind::Tag(tag) => &format!("Notes with #{tag}…"),
                };
                let field = egui::TextEdit::singleline(&mut self.query).hint_text(hint).desired_width(f32::INFINITY).font(egui::FontId::proportional(16.0));
                let input = if phone {
                    ui.horizontal(|ui| {
                        ui.set_height(56.0);
                        ui.add_space(4.0);
                        back = kit::button(ui, icon::ARROW_LEFT, "Back", false).clicked();
                        ui.add(field.frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 14))))
                    })
                    .inner
                } else {
                    ui.add(field.frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(18, 14))))
                };
                kit::line(ui);
                // Some are only looked through on a phone, where the keyboard would cover half of them.
                if !phone || matches!(self.kind, OverlayKind::Palette | OverlayKind::Switcher | OverlayKind::Search | OverlayKind::Workspaces(_)) {
                    keep_focus(&input, std::mem::discriminant(&self.kind));
                }
                if input.changed() {
                    self.selected = 0;
                    if self.kind == OverlayKind::Search {
                        w.search(self.query.clone());
                    }
                }
                let mut items = self.items(w, settings, addons, ui.style());
                if down {
                    self.selected += 1;
                }
                if up {
                    self.selected = self.selected.saturating_sub(1);
                }
                self.selected = self.selected.min(items.len().saturating_sub(1));
                let name = self.query.trim();
                let can_create = self.kind == OverlayKind::Switcher && !name.is_empty();
                let mut chosen = (enter && !items.is_empty()).then_some(self.selected);
                let note = |ui: &mut Ui, text: &str| {
                    ui.add_space(10.0);
                    kit::empty(ui, text);
                    ui.add_space(10.0);
                };
                egui::Frame::new().inner_margin(8).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(height).auto_shrink([true, !phone]).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for (i, item) in items.iter().enumerate() {
                            let row = result(ui, item, i == self.selected, &self.kind, &c);
                            if row.clicked() {
                                chosen = Some(i);
                            }
                            if i == self.selected && (up || down) {
                                row.scroll_to_me(None);
                            }
                        }
                        if items.is_empty() && self.kind == OverlayKind::Template && name.is_empty() {
                            note(ui, "Notes in the templates folder appear here. It is “Templates” unless the vault says otherwise.");
                        } else if items.is_empty() && self.kind == OverlayKind::Versions {
                            note(ui, "There is no earlier version of this note yet. One is kept every few minutes while a note changes, for two weeks.");
                        } else if items.is_empty() && !name.is_empty() {
                            note(ui, match self.kind {
                                OverlayKind::Switcher => if phone { "No note is called that yet." } else { "No match. Enter creates this note." },
                                OverlayKind::Search if w.found.as_ref().is_none_or(|f| f.query != self.query) => "Searching…",
                                _ => "No results",
                            });
                        }
                    });
                });
                let mut make = false;
                if phone && can_create {
                    // There is no Shift+Enter.
                    kit::line(ui);
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                        make = (Row { title: &format!("Create “{name}”"), icon: Some(icon::PLUS), ..Row::default() }).show(ui).clicked();
                    });
                }
                if !phone {
                    kit::line(ui);
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let hints = [("↑↓", "to move"), ("Enter", "to choose"), ("Shift+Enter", "to create"), ("Esc", "to close")];
                            for (keys, what) in hints.into_iter().filter(|h| can_create || h.0 != "Shift+Enter") {
                                ui.label(RichText::new(keys).font(theme::bold(11.5)).color(c.muted));
                                ui.label(RichText::new(what).size(11.5).color(c.dim));
                                ui.add_space(8.0);
                            }
                        });
                    });
                }
                if back {
                    actions.push(Action::Dismiss);
                } else if can_create && (make || create || enter && items.is_empty()) {
                    actions.push(Action::Create(name.to_owned()));
                } else if let Some(i) = chosen {
                    actions.push(items.swap_remove(i).action);
                }
            });
    }

    fn items(&self, w: &Workspace, settings: &Settings, addons: &Addons, style: &egui::Style) -> Vec<Item> {
        let words = self.query.to_lowercase();
        let folder = |path: &str| path.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_owned());
        match &self.kind {
            OverlayKind::Palette => {
                let phone = kit::phone_style(style);
                let ours = COMMANDS.iter().filter(|c| (!phone || c.command.on_phone()) && c.command != Command::Palette && (!c.note || w.tab().is_some()) && matches(c.name, &words));
                let ours = ours.map(|c| Item { title: c.name.to_owned(), detail: if phone { String::new() } else { c.keys(settings).to_owned() }, action: Action::Run(c.command) });
                let own = addons.commands().filter(|c| matches(&c.1, &words)).map(|(id, title)| Item { title, detail: "Add-on".into(), action: Action::AddonCommand(id) });
                ours.chain(own).collect()
            }
            OverlayKind::Switcher => (if words.trim().is_empty() { recent(w) } else { w.vault.ignored.last(&w.index, fuzzy(&w.index, self.query.trim(), 50)) })
                .into_iter()
                .map(|i| &w.index.entries[i])
                .map(|e| Item { title: e.name().to_owned(), detail: folder(&e.path), action: open(w, &e.path) })
                .collect(),
            OverlayKind::Template => w
                .templates()
                .into_iter()
                .filter(|p| matches(p, &words))
                .map(|p| Item { title: p.rsplit('/').next().unwrap_or(&p).trim_end_matches(".md").to_owned(), detail: String::new(), action: Action::Template(p) })
                .collect(),
            OverlayKind::Themes => {
                let item = |p: &'static theme::Palette| {
                    let chosen = [&settings.light, &settings.dark].iter().any(|id| *id == p.id);
                    let detail = format!("{}{}", if p.dark { "Dark" } else { "Light" }, if chosen { ", chosen" } else { "" });
                    let mut new = with_theme(settings, p);
                    if new.theme == Theme::System {
                        // It is to be seen now.
                        new.theme = if p.dark { Theme::Dark } else { Theme::Light };
                    }
                    Item { title: p.name.to_owned(), detail, action: Action::Settings(new) }
                };
                palettes::ALL.iter().filter(|p| matches(&format!("{} {}", p.name, if p.dark { "dark" } else { "light" }), &words)).map(item).collect()
            }
            OverlayKind::Workspaces(all) => {
                let name = self.query.trim();
                let open = all.iter().filter(|(n, _)| matches(n, &words)).map(|(n, count)| Item { title: n.clone(), detail: if *count == 1 { "1 note".into() } else { format!("{count} notes") }, action: Action::OpenLayout(n.clone()) });
                let mut items: Vec<Item> = open.collect();
                if !name.is_empty() {
                    let known = all.iter().any(|(n, _)| n == name);
                    let title = if known { format!("Replace “{name}” with the open notes") } else { format!("Save the open notes as “{name}”") };
                    items.push(Item { title, detail: String::new(), action: Action::SaveLayout(name.to_owned()) });
                    if known {
                        items.push(Item { title: format!("Remove “{name}”"), detail: String::new(), action: Action::DropLayout(name.to_owned()) });
                    }
                }
                items
            }
            OverlayKind::Versions => {
                let Some(tab) = w.tab() else { return Vec::new() };
                let now = ZonedDateTime::now();
                let item = |(at, file): (u64, PathBuf)| {
                    let at = jiff::Timestamp::from_millisecond(at as i64).ok()?.to_zoned_datetime(now.time_zone().clone());
                    let text = std::fs::read_to_string(&file).ok()?;
                    let size = text.chars().count() as i64 - tab.text.chars().count() as i64;
                    let size = match size {
                        0 => "same length".to_owned(),
                        n if n < 0 => format!("{} characters less than now", -n),
                        n => format!("{n} characters more than now"),
                    };
                    Some(Item { title: at.strftime("%A, %-d %B, %H:%M").to_string(), detail: size, action: Action::Restore(file) })
                };
                w.versions(&tab.path).into_iter().filter_map(item).filter(|i| matches(&i.title, &words)).collect()
            }
            OverlayKind::Tag(tag) => {
                let (tag, inside) = (tag.to_lowercase(), format!("{}/", tag.to_lowercase()));
                let has = |t: &String| {
                    let t = t.to_lowercase();
                    t == tag || t.starts_with(&inside)
                };
                let notes = w.index.entries.iter().filter(|e| e.note.as_ref().is_some_and(|n| n.tags.iter().any(has)) && matches(&e.path, &words));
                notes.take(500).map(|e| Item { title: e.name().to_owned(), detail: folder(&e.path), action: Action::Open(e.path.clone(), None) }).collect()
            }
            OverlayKind::Search => {
                let Some(found) = &w.found else { return Vec::new() };
                let results = found.results.iter().flat_map(|r| {
                    let entry = &found.index.entries[r.entry];
                    r.hits.iter().map(move |h| Item {
                        title: entry.name().to_owned(),
                        detail: h.text.clone(),
                        action: Action::Open(entry.path.clone(), Some(h.offset)),
                    })
                });
                results.take(200).collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::fs;

    type Test = Harness<'static, Option<App>>;

    fn start(root: &Path) -> Test {
        start_at(root, [1200.0, 800.0], 1.0)
    }

    fn start_at(root: &Path, size: [f32; 2], scale: f32) -> Test {
        let root = root.to_owned();
        let mut h = Harness::builder().with_step_dt(1.0 / 60.0).with_size(size).with_pixels_per_point(scale).wgpu().build_ui_state(
            move |ui, app: &mut Option<App>| {
                match app {
                    Some(app) => app.show(ui),
                    // Its fonts are there from the next frame on. The real one starts before the first.
                    None => *app = Some(App::new(ui.ctx(), Some(root.clone()), None)),
                }
            },
            None,
        );
        until(&mut h, |w| !w.is_loading());
        h
    }

    fn workspace(h: &Test) -> &Workspace {
        h.state().as_ref().unwrap().workspace.as_ref().unwrap()
    }

    fn until(h: &mut Test, done: impl Fn(&Workspace) -> bool) {
        let start = Instant::now();
        loop {
            h.step();
            if done(workspace(h)) {
                return h.run_steps(3);
            }
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn press(h: &mut Test, modifiers: Modifiers, key: Key) {
        h.key_press_modifiers(modifiers, key);
        h.run_steps(4);
    }

    fn type_text(h: &mut Test, text: &str) {
        h.event(egui::Event::Text(text.to_owned()));
        h.run_steps(4);
    }

    fn vault() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("Projects")).unwrap();
        for (p, t) in [
            ("Welcome.md", "# Welcome\n\nThis is a *native* note with **strong** text, `code` and a #tag/nested.\n\n## Links\n\nSee [[Projects/Engine|the engine]] and [[Missing]].\n\n- [ ] Open task\n- [x] Finished task\n\n> A quotation\n\n```rust\nfn main() {}\n```\n\n### Привет\n\nCyrillic text works too.\n"),
            ("Projects/Engine.md", "# Engine\n\nBack to [[Welcome]].\n"),
            ("Projects/Garden.md", "tomatoes and [[Welcome#Links]]\n"),
        ] {
            fs::write(d.path().join(p), t).unwrap();
        }
        d
    }

    #[test]
    fn open_edit_and_autosave() {
        let d = vault();
        let mut h = start(d.path());
        press(&mut h, Modifiers::COMMAND, Key::O);
        type_text(&mut h, "gard");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Garden.md");
        type_text(&mut h, "My ");
        assert!(workspace(&h).tab().unwrap().dirty);
        until(&mut h, |w| !w.tab().unwrap().dirty);
        assert_eq!(fs::read_to_string(d.path().join("Projects/Garden.md")).unwrap(), "My tomatoes and [[Welcome#Links]]\n");
    }

    #[test]
    fn switcher_creates_missing_notes() {
        let d = vault();
        let mut h = start(d.path());
        press(&mut h, Modifiers::COMMAND, Key::O);
        type_text(&mut h, "Ideas/qqq");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(workspace(&h).tab().unwrap().path, "Ideas/qqq.md");
        assert!(d.path().join("Ideas/qqq.md").exists());
    }

    #[test]
    fn search_opens_at_the_match() {
        let d = vault();
        let mut h = start(d.path());
        press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
        type_text(&mut h, "finished");
        until(&mut h, |w| w.found.as_ref().is_some_and(|f| f.query == "finished"));
        press(&mut h, Modifiers::NONE, Key::Enter);
        let tab = workspace(&h).tab().unwrap();
        assert_eq!(tab.path, "Welcome.md");
        assert!(tab.text[tab.cursor..].starts_with("Finished task"));
    }

    #[test]
    fn mouse_navigation() {
        let d = vault();
        let mut h = start(d.path());
        h.get_by_label("Projects").click();
        h.run_steps(4);
        h.get_by_label_contains("Engine").click();
        h.run_steps(4);
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Engine.md");
        press(&mut h, Modifiers::COMMAND, Key::W);
        assert!(workspace(&h).tab().is_none());
    }

    #[test]
    fn keyboard_follows_links() {
        let d = vault();
        let mut h = start(d.path());
        h.state_mut().as_mut().unwrap().workspace.as_mut().unwrap().open("Projects/Garden.md", Some(16));
        h.run_steps(4);
        press(&mut h, Modifiers::ALT, Key::Enter);
        let tab = workspace(&h).tab().unwrap();
        assert_eq!(tab.path, "Welcome.md");
        assert!(tab.text[tab.cursor..].starts_with("## Links"));
        assert_eq!(fs::read_to_string(d.path().join("Projects/Garden.md")).unwrap(), "tomatoes and [[Welcome#Links]]\n");
    }

    fn app(h: &mut Test) -> &mut App {
        h.state_mut().as_mut().unwrap()
    }

    fn command(h: &mut Test, name: &str) {
        press(h, Modifiers::COMMAND, Key::P);
        type_text(h, name);
        press(h, Modifiers::NONE, Key::Enter);
    }

    #[test]
    fn renaming_with_the_keyboard_updates_links() {
        let d = vault();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Engine.md", None);
        h.run_steps(4);
        press(&mut h, Modifiers::NONE, Key::F2);
        // Only the name is selected, so typing replaces it and keeps the folder.
        type_text(&mut h, "Motor");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Motor.md");
        assert!(fs::read_to_string(d.path().join("Welcome.md")).unwrap().contains("See [[Motor|the engine]]"));
        assert!(!d.path().join("Projects/Engine.md").exists());
    }

    #[test]
    fn reading_view_follows_links_and_checks_tasks() {
        let d = vault();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Welcome.md", None);
        h.run_steps(4);
        press(&mut h, Modifiers::COMMAND, Key::E);
        assert!(workspace(&h).tab().unwrap().reading);
        let ctx = h.ctx.clone();
        app(&mut h).apply(&ctx, Action::Click(Click::Task(workspace_task("Welcome", &d))));
        h.run_steps(2);
        assert!(workspace(&h).tab().unwrap().text.contains("- [x] Open task"));
        app(&mut h).apply(&ctx, Action::Click(Click::Vault("Projects/Garden".into())));
        h.run_steps(2);
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Garden.md");
    }

    fn workspace_task(name: &str, d: &tempfile::TempDir) -> usize {
        fs::read_to_string(d.path().join(format!("{name}.md"))).unwrap().find("[ ]").unwrap()
    }

    #[test]
    fn typing_a_link_offers_notes() {
        let d = vault();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
        h.run_steps(4);
        type_text(&mut h, "[[engi");
        press(&mut h, Modifiers::NONE, Key::Enter);
        type_text(&mut h, "! ");
        assert_eq!(workspace(&h).tab().unwrap().text, "[[Engine]]! tomatoes and [[Welcome#Links]]\n");
    }

    #[test]
    fn lists_continue_and_end() {
        let d = vault();
        fs::write(d.path().join("L.md"), "9. [ ] a").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("L.md", Some(8));
        h.run_steps(4);
        for (key, text) in [(Key::Enter, "b"), (Key::Enter, ""), (Key::Enter, "end")] {
            press(&mut h, Modifiers::NONE, key);
            type_text(&mut h, text);
        }
        assert_eq!(workspace(&h).tab().unwrap().text, "9. [ ] a\n10. [ ] b\nend");
    }

    /// What is typed during a slow frame arrives all at once, and has to end as if it had not.
    #[test]
    fn a_burst_of_keys_goes_where_it_was_meant_to() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["A.md", "B.md"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let mut h = start(dir.path());
        let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let text = |t: &str| t.chars().map(|c| egui::Event::Text(c.into())).collect::<Vec<_>>();
        let bold = || vec![key(Key::B, Modifiers::COMMAND)];
        let enter = || vec![key(Key::Enter, Modifiers::NONE)];
        let bolds = [text("the fox"), vec![key(Key::Space, Modifiers::NONE)], text(" "), bold(), text("jumps"), bold(), text(" over "), bold(), text("it"), vec![key(Key::S, Modifiers::COMMAND)]];
        let lists = [text("- one"), enter(), text("two"), enter(), vec![key(Key::Tab, Modifiers::NONE)], text("three"), vec![key(Key::S, Modifiers::COMMAND)]];
        for (name, all, want) in [("A.md", bolds.concat(), "the fox **jumps** over **it**"), ("B.md", lists.concat(), "- one\n- two\n\t- three")] {
            app(&mut h).workspace.as_mut().unwrap().open(name, Some(0));
            h.run_steps(3);
            h.input_mut().events.extend(all);
            for _ in 0..40 {
                let (ctx, mut raw) = (h.ctx.clone(), std::mem::take(h.input_mut()));
                eframe::App::raw_input_hook(app(&mut h), &ctx, &mut raw);
                *h.input_mut() = raw;
                h.step();
            }
            assert_eq!(workspace(&h).tab().unwrap().text, want);
        }
    }

    #[test]
    fn palette_runs_commands_and_formatting_keeps_the_selection() {
        let d = vault();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
        h.run_steps(4);
        press(&mut h, Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT, Key::ArrowRight);
        let selected = workspace(&h).tab().unwrap().selection.clone();
        assert_eq!(selected, 0..8);
        press(&mut h, Modifiers::COMMAND, Key::B);
        assert!(workspace(&h).tab().unwrap().text.starts_with("**tomatoes"));
        press(&mut h, Modifiers::COMMAND, Key::B);
        assert_eq!((workspace(&h).tab().unwrap().text.as_str(), workspace(&h).tab().unwrap().selection.clone()), ("tomatoes and [[Welcome#Links]]\n", selected));
        command(&mut h, "light dark");
        assert_eq!(h.ctx.theme(), egui::Theme::Light);
        command(&mut h, "graph view");
        assert!(app(&mut h).graph.is_some());
        press(&mut h, Modifiers::COMMAND, Key::G);
        assert!(app(&mut h).graph.is_none());
    }

    #[test]
    fn syncing_from_the_app() {
        let d = vault();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git").current_dir(d.path()).args(args).output().unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
            String::from_utf8(done.stdout).unwrap()
        };
        let mut h = start(d.path());
        command(&mut h, "sync vault");
        h.run_steps(2);
        assert!(h.query_by_label("Server address").is_some(), "nothing is set up yet");
        press(&mut h, Modifiers::NONE, Key::Escape);
        git(&["init", "--quiet"]);
        for (k, v) in [("user.name", "Test"), ("user.email", "test"), ("commit.gpgSign", "false"), ("core.hooksPath", "/dev/null")] {
            git(&["config", k, v]);
        }
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
        h.run_steps(4);
        type_text(&mut h, "typed just now ");
        command(&mut h, "sync vault");
        until(&mut h, |w| w.notice.as_ref().is_some_and(|n| n.contains("Recorded 3 files")) || w.error.is_some());
        assert!(git(&["show", "HEAD:Projects/Garden.md"]).contains("typed just now "));
    }

    #[test]
    fn two_devices_share_a_bucket() {
        let (bucket, endpoint) = ape_sync::fake::Bucket::start();
        let (one, two) = (vault(), tempfile::tempdir().unwrap());
        let configs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let device = |n: usize, folder: &Path| {
            let mut h = start(folder);
            app(&mut h).settings_file = Some(configs[n].path().join("settings.json"));
            h
        };
        let mut a = device(0, one.path());
        command(&mut a, "sync vault");
        a.run_steps(2);
        for (name, text) in [("Server address", endpoint.as_str()), ("Bucket", "notes"), ("Access key", "key"), ("Secret access key", "secret"), ("Encryption password", "pass")] {
            let field = a.get_by_role_and_label(egui::accesskit::Role::TextInput, name);
            field.focus();
            a.run_steps(2);
            type_text(&mut a, text);
        }
        a.get_by_label("Save and sync").scroll_to_me();
        a.run_steps(20);
        a.get_by_label("Save and sync").click();
        a.run_steps(3);
        let done = |h: &mut Test, asked: bool| {
            for _ in 0..400 {
                h.step();
                if !app(h).sync.is_running() && app(h).sync.last.is_some() && !(asked && workspace(h).is_loading()) {
                    return app(h).sync.last.clone().unwrap().unwrap();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("the sync did not end: {:?} {:?}", app(h).sync.text(), app(h).sync.last);
        };
        assert_eq!(done(&mut a, true), "Synced: 3 files sent");
        assert!(!bucket.keys().iter().any(|k| k.contains("Welcome")));
        a.run_steps(2);
        a.get_by_label("Set up another device").scroll_to_me();
        a.run_steps(20);
        a.get_by_label("Set up another device").click();
        a.run_steps(3);
        assert!(a.query_by_label("Code to set up another device").is_some());

        // The other device gets everything but the password from the link.
        let link = app(&mut a).place.as_ref().unwrap().config.link();
        let mut b = device(1, two.path());
        command(&mut b, "sync vault");
        b.run_steps(2);
        assert!(app(&mut b).bucket.read_link(&link));
        b.run_steps(2);
        b.get_by_role_and_label(egui::accesskit::Role::TextInput, "Encryption password").focus();
        b.run_steps(2);
        type_text(&mut b, "pass");
        b.get_by_label("Save and sync").scroll_to_me();
        b.run_steps(20);
        b.get_by_label("Save and sync").click();
        b.run_steps(3);
        assert_eq!(done(&mut b, true), "Synced: 3 files received");
        assert_eq!(fs::read_to_string(two.path().join("Projects/Garden.md")).unwrap(), "tomatoes and [[Welcome#Links]]\n");

        // Changes are sent without asking.
        press(&mut b, Modifiers::NONE, Key::Escape);
        fs::write(two.path().join("New.md"), "from b").unwrap();
        app(&mut b).workspace.as_mut().unwrap().scan();
        until(&mut b, |w| !w.is_loading() && w.index.find("New.md").is_some());
        app(&mut b).sync.last = None;
        b.run_steps(2);
        app(&mut b).synced.1 = Some(Instant::now() - Duration::from_secs(60));
        app(&mut b).sync.back_date(Duration::from_secs(60));
        b.run_steps(2);
        assert_eq!(done(&mut b, false), "Synced: 1 file sent");

        // Someone emptied the bucket, so it asks first.
        bucket.clear();
        press(&mut a, Modifiers::NONE, Key::Escape);
        command(&mut a, "sync vault");
        for _ in 0..200 {
            a.step();
            if a.query_by_label("Delete them").is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(a.query_by_label("Delete them").is_some());
        press(&mut a, Modifiers::NONE, Key::Escape);
        a.run_steps(3);
        assert!(one.path().join("Welcome.md").exists());
    }

    #[test]
    fn syncing_waits_for_a_pause() {
        let s = Duration::from_secs;
        assert_eq!(wait(None, None, false), s(0));
        assert_eq!(wait(Some(s(100)), None, false), s(200));
        assert_eq!((wait(Some(s(100)), Some(s(1)), false), wait(Some(s(100)), Some(s(9)), false)), (s(4), s(0)));
        assert_eq!((wait(Some(s(3)), Some(s(9)), false), wait(Some(s(3)), Some(s(9)), true)), (s(7), s(57)));
        assert_eq!(wait(Some(s(400)), None, true), s(0));
    }

    #[test]
    fn workspaces_are_kept() {
        let (d, config) = (vault(), tempfile::tempdir().unwrap());
        let file = config.path().join("settings.json");
        let mut h = start(d.path());
        app(&mut h).settings_file = Some(file.clone());
        let open = |h: &mut Test, p: &str| {
            app(h).workspace.as_mut().unwrap().open(p, None);
            h.run_steps(4);
        };
        let paths = |h: &Test| workspace(h).tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>();
        open(&mut h, "Welcome.md");
        open(&mut h, "Projects/Engine.md");
        command(&mut h, "save a workspace");
        type_text(&mut h, "Both");
        press(&mut h, Modifiers::NONE, Key::Enter);
        press(&mut h, Modifiers::COMMAND, Key::W);
        press(&mut h, Modifiers::COMMAND, Key::W);
        open(&mut h, "Projects/Garden.md");
        type_text(&mut h, "unsaved ");
        command(&mut h, "save a workspace");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!((paths(&h), workspace(&h).active), (vec!["Welcome.md".into(), "Projects/Engine.md".into()], 1));
        assert!(fs::read_to_string(d.path().join("Projects/Garden.md")).unwrap().contains("unsaved "));
        let saved = |file: &Path| crate::settings::sessions(file).into_values().next().unwrap().saved.len();
        assert_eq!(saved(&file), 1);
        command(&mut h, "save a workspace");
        type_text(&mut h, "Both");
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(saved(&file), 0);
    }

    #[test]
    fn cards_move_between_columns() {
        let d = vault();
        books(&d);
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Shelf.base", None);
        h.run_steps(4);
        h.get_by_label("Board").click();
        h.run_steps(4);
        // Austen's column comes first, with Emma on top.
        let (from, to) = (h.get_by_label("Austen").rect(), h.get_by_label("Herbert").rect());
        let (from, to) = (from.left_bottom() + egui::vec2(60.0, 60.0), to.left_bottom() + egui::vec2(60.0, 200.0));
        // The list of files has it as well.
        let first = |h: &Test| h.query_all_by_label("Emma").any(|n| (from.x - 60.0..to.x - 60.0).contains(&n.rect().left()));
        assert!(first(&h));
        h.drag_at(from);
        h.run_steps(2);
        for i in 1..=8 {
            h.hover_at(from.lerp(to, i as f32 / 8.0));
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(4);
        assert_eq!(fs::read_to_string(d.path().join("Emma.md")).unwrap(), "---\nprice: 7\nread: false\nauthor: \"[[Herbert]]\"\ncover: \"[[cover.svg]]\"\ntags: book\n---\n");
        assert_eq!(workspace(&h).tabs.len(), 1, "it was not a click");
        until(&mut h, |w| !w.is_loading());
        // The cards are asked for anew after that.
        let gone = Instant::now();
        while first(&h) {
            assert!(gone.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(2));
            h.step();
        }
        click(&mut h, from, 1);
        assert_eq!(workspace(&h).tab().unwrap().path, "Persuasion.md");
    }

    #[test]
    fn tables_are_edited_with_keys() {
        let d = vault();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().create_with("T", "|a|b|\n|-|-:|\n|long|2|\n\nend");
        h.run_steps(3);
        let text = |h: &Test| workspace(h).tab().unwrap().text.clone();
        let chosen = |h: &Test| { let t = workspace(h).tab().unwrap(); t.text[t.selection.clone()].to_owned() };
        app(&mut h).workspace.as_mut().unwrap().tabs[0].select = Some(1..1);
        h.run_steps(3);
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert_eq!(text(&h), "| a    |   b |\n| ---- | --: |\n| long |   2 |\n\nend");
        h.run_steps(2);
        assert_eq!(chosen(&h), "b");
        press(&mut h, Modifiers::NONE, Key::Tab);
        h.run_steps(2);
        assert_eq!(chosen(&h), "long");
        type_text(&mut h, "x|y");
        press(&mut h, Modifiers::SHIFT, Key::Tab);
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        type_text(&mut h, "new");
        press(&mut h, Modifiers::NONE, Key::Tab);
        h.run_steps(2);
        assert!(text(&h).contains("| new") && text(&h).ends_with("|\n\nend"), "{}", text(&h));
        command(&mut h, "add column to");
        command(&mut h, "remove row from");
        assert!(!text(&h).contains("new"));
        let before = workspace(&h).tab().unwrap().text.lines().next().unwrap().matches('|').count();
        command(&mut h, "remove column from");
        assert_eq!(text(&h).lines().next().unwrap().matches('|').count(), before - 1);
        // Enter in an empty last row leaves the table.
        for _ in 0..4 {
            press(&mut h, Modifiers::NONE, Key::Enter);
            h.run_steps(2);
            if !text(&h)[..workspace(&h).tab().unwrap().cursor].trim_end_matches(' ').rsplit('\n').next().unwrap().starts_with('|') {
                type_text(&mut h, "after");
                assert!(text(&h).contains("|\n\nafter"), "{}", text(&h));
                return;
            }
        }
        panic!("Enter never left the table: {}", text(&h));
    }

    #[test]
    fn tasks_are_checked_from_lists() {
        let d = vault();
        let today = ZonedDateTime::now().date();
        let next = today.checked_add(1.days()).unwrap();
        fs::write(d.path().join("Chores.md"), format!("- [ ] Water plants 🔁 every day 📅 {today}\n- [ ] Sweep\n")).unwrap();
        fs::write(d.path().join("Lists.md"), "```tasks\nnot done\nfilename includes chores\n```\n\n```dataview\nTABLE length(file.outlinks) AS Links FROM \"Projects\"\n```\n\n```dataview\nLIST FLATTEN x\n```\n").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Lists.md", None);
        press(&mut h, Modifiers::COMMAND, Key::E);
        h.run_steps(4);
        assert!(h.query_by_label_contains("This query cannot be answered: FLATTEN").is_some());
        assert!(h.query_by_role_and_label(egui::accesskit::Role::CheckBox, "Sweep").is_some());
        h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Water plants").click();
        h.run_steps(3);
        until(&mut h, |w| !w.is_loading());
        let day = format!("- [ ] Water plants 🔁 every day 📅 {next}\n- [x] Water plants 🔁 every day 📅 {today} ✅ {today}\n- [ ] Sweep\n");
        assert_eq!(fs::read_to_string(d.path().join("Chores.md")).unwrap(), day);
        // The one for tomorrow is there now, also next to the calendar.
        command(&mut h, "show calendar");
        h.run_steps(3);
        assert_eq!(h.query_all_by_label("Water plants").count(), 3, "its box, its text, and next to the calendar");
        h.get_by_label(&today.strftime("%-d %B %Y").to_string()).click();
        h.run_steps(4);
        assert!(d.path().join(format!("{today}.md")).exists());
        // What changed in the meantime is left alone.
        fs::write(d.path().join("Chores.md"), "- [ ] Something else\n").unwrap();
        app(&mut h).workspace.as_mut().unwrap().check_task("Chores.md", 2, "Sweep");
        assert!(workspace(&h).error.is_some());
        assert_eq!(fs::read_to_string(d.path().join("Chores.md")).unwrap(), "- [ ] Something else\n");
    }

    #[test]
    fn small_windows_show_one_sidebar() {
        let d = vault();
        let mut h = start_at(d.path(), [700.0, 500.0], 1.0);
        assert!(h.query_by_label("Show right sidebar").is_none(), "it is about a note");
        app(&mut h).workspace.as_mut().unwrap().open("Welcome.md", None);
        h.run_steps(3);
        assert!(h.query_by_label("Switch vault").is_some() && h.query_by_label("Outline").is_none());
        h.get_by_label("Show right sidebar").click();
        h.run_steps(3);
        assert!(h.query_by_label("Switch vault").is_none() && h.query_by_label("Outline").is_some());
        h.get_by_label("Hide right sidebar").click();
        h.run_steps(3);
        assert!(h.query_by_label("Switch vault").is_none() && h.query_by_label("Outline").is_none());
        // What is in the left one can be chosen at the edge, and the same again hides it.
        for (name, shown) in [("Tags", true), ("Files", true), ("Files", false)] {
            h.get_by_label(name).click();
            h.run_steps(3);
            assert_eq!(h.query_by_label("Switch vault").is_some(), shown, "{name}");
        }
    }

    #[test]
    fn notes_are_captured_tidied_and_retagged() {
        let d = vault();
        fs::write(d.path().join("One.md"), "---\ntags: [work]\n---\nabout #work/home  \n\n\n# End").unwrap();
        fs::write(d.path().join("Two.md"), "#work").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("One.md", None);
        app(&mut h).workspace.as_mut().unwrap().open("Two.md", None);
        h.run_steps(2);
        // The note before this one comes first.
        press(&mut h, Modifiers::COMMAND, Key::O);
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        assert_eq!(workspace(&h).tab().unwrap().path, "One.md");
        command(&mut h, "tidy up");
        assert_eq!(workspace(&h).tab().unwrap().text, "---\ntags: [work]\n---\nabout #work/home\n\n# End\n");

        h.get_by_label("Tags").click();
        h.run_steps(3);
        h.get_by_label_contains("work/home").click_secondary();
        h.run_steps(3);
        assert!(h.query_by_label("Rename tag…").is_some());
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(3);
        app(&mut h).dialog = Some(Dialog::Tag { from: "work".into(), to: "work".into(), started: false });
        h.run_steps(2);
        type_text(&mut h, "job");
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        assert_eq!(fs::read_to_string(d.path().join("Two.md")).unwrap(), "#job");
        assert_eq!(workspace(&h).tab().unwrap().text, "---\ntags: [job]\n---\nabout #job/home\n\n# End\n");

        for (n, line) in ["first", "second"].into_iter().enumerate() {
            press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::N);
            h.run_steps(2);
            type_text(&mut h, line);
            if n == 1 {
                h.get_by_label("As a task").click();
                h.run_steps(2);
            }
            press(&mut h, Modifiers::NONE, Key::Enter);
            h.run_steps(3);
        }
        let today = ZonedDateTime::now().date();
        assert_eq!(fs::read_to_string(d.path().join(format!("{today}.md"))).unwrap(), "- first\n- [ ] second\n");
        assert_eq!(workspace(&h).tab().unwrap().path, "One.md", "it does not open");
    }

    #[test]
    fn a_vault_from_obsidian() {
        let d = vault();
        let settings = |name: &str, text: &str| fs::write(d.path().join(".obsidian").join(name), text).unwrap();
        fs::create_dir(d.path().join(".obsidian")).unwrap();
        settings("app.json", r#"{"newFileLocation":"folder","newFileFolderPath":"In","useMarkdownLinks":true,"newLinkFormat":"relative","useTab":false,"tabSize":2,"userIgnoreFilters":["Projects/Gar"],"trashOption":"local"}"#);
        settings("appearance.json", r##"{"accentColor":"#8a5cf5"}"##);
        settings("hotkeys.json", r#"{"graph:open":[{"modifiers":["Alt"],"key":"J"}]}"#);
        settings("types.json", r#"{"types":{"done":"checkbox"}}"#);
        fs::write(d.path().join("Projects/List.md"), "---\nakas: x\naliases: [Engine room]\ndone:\n---\n\n- a\n").unwrap();
        let mut h = start(d.path());
        assert_ne!(theme::now(&h.ctx).accent, theme::DARK.colors.accent);
        press(&mut h, Modifiers::COMMAND, Key::N);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        assert_eq!(workspace(&h).tab().unwrap().path, "In/Untitled.md");
        // A link is written as the vault wants it.
        type_text(&mut h, "[[engine r");
        h.run_steps(3);
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(workspace(&h).tab().unwrap().text, "[Engine room](../Projects/List.md)");
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert!(workspace(&h).tab().unwrap().text.ends_with(")  "));
        // Its keys work, and what it hides is not in the graph.
        press(&mut h, Modifiers::ALT, Key::J);
        assert!(app(&mut h).graph.is_some());
        press(&mut h, Modifiers::ALT, Key::J);
        app(&mut h).workspace.as_mut().unwrap().search("tomatoes".into());
        until(&mut h, |w| w.found.as_ref().is_some_and(|f| f.query == "tomatoes"));
        assert!(workspace(&h).found.as_ref().unwrap().results.is_empty());
        // A property without a value has the kind it has in Obsidian.
        app(&mut h).workspace.as_mut().unwrap().open("Projects/List.md", None);
        h.run_steps(4);
        h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "done").click();
        h.run_steps(4);
        assert!(workspace(&h).tab().unwrap().text.contains("done: true"));
        // Addresses.
        let ctx = h.ctx.clone();
        let name = d.path().file_name().unwrap().to_string_lossy().into_owned();
        app(&mut h).follow_address(&ctx, &format!("obsidian://open?vault={name}&file=Projects%2FEngine"));
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Engine.md");
        app(&mut h).follow_address(&ctx, "obsidian://open?file=Welcome%23Links");
        assert_eq!(workspace(&h).tab().unwrap().path, "Welcome.md");
        app(&mut h).follow_address(&ctx, "obsidian://open?vault=Nowhere&file=x");
        assert!(workspace(&h).error.as_ref().unwrap().contains("Nowhere"));
        app(&mut h).follow_address(&ctx, "obsidian://open?file=..%2Fx");
        assert_eq!(workspace(&h).tab().unwrap().path, "Welcome.md");
        app(&mut h).workspace.as_mut().unwrap().trash("Projects/Engine.md");
        assert!(d.path().join(".trash/Projects/Engine.md").is_file());
        // What is changed in Obsidian counts from when this window is looked at again.
        settings("app.json", r#"{"newFileLocation":"current"}"#);
        app(&mut h).was_focused = false;
        h.run_steps(2);
        assert_eq!(app(&mut h).settings.vault.new_notes, crate::obsidian::NewNotes::Beside);
    }

    #[test]
    fn more_markdown() {
        let d = vault();
        let text = "a[^1]\n\n- [/] begun\n\n<details><summary>More</summary>\n\ninside [[Welcome]]\n\n</details>\n\n```query\ntomatoes\n```\n\n![[Paper.pdf]]\n\n[^1]: note\n";
        fs::write(d.path().join("M.md"), text).unwrap();
        fs::write(d.path().join("Paper.pdf"), "").unwrap();
        let mut h = start(d.path());
        until(&mut h, |w| w.index.find("Paper.pdf").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("M.md", None);
        for reading in [false, true] {
            app(&mut h).workspace.as_mut().unwrap().tabs[0].reading = reading;
            for _ in 0..200 {
                std::thread::sleep(Duration::from_millis(5));
                h.step();
                if h.query_by_label("tomatoes and [[Welcome#Links]]").is_some() {
                    break;
                }
            }
            h.get_by_label("tomatoes and [[Welcome#Links]]");
            h.get_by_role_and_label(egui::accesskit::Role::Link, "Paper.pdf");
        }
        h.get_by_label("Garden").click();
        h.run_steps(4);
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Garden.md");
        let w = app(&mut h).workspace.as_mut().unwrap();
        w.open("M.md", None);
        let at = text.find("[/]").unwrap();
        w.tabs[w.active].toggle_task(at);
        assert!(w.tab().unwrap().text.contains("- [ ] begun"));
        w.tabs[w.active].toggle_task(at);
        assert!(w.tab().unwrap().text.contains("- [x] begun"));
    }

    /// Pictures of everything that can be written in a note, in the folder `APE_SHOTS`.
    #[test]
    #[ignore = "writes pictures to APE_SHOTS"]
    fn screenshots_of_markdown() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = vault();
        fs::write(d.path().join("Math.md"), concat!(
            "# Formulas\n\nEuler wrote $e^{i\\pi} + 1 = 0$, and $\\frac{a}{b}$ stands in a line, with $\\sum_{k=1}^{n} k = \\frac{n(n+1)}{2}$ too.\n\n",
            "$$\n\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}\n$$\n\n",
            "$$\nA = \\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}, \\qquad f(x) = \\begin{cases} x^2 & x > 0 \\\\ 0 & \\text{otherwise} \\end{cases}\n$$\n\n",
            "A note[^1] and a second one[^why] with ^[one written in the line].\n\n",
            "Water is H<sub>2</sub>O, a square is x<sup>2</sup>, press <kbd>Ctrl</kbd>+<kbd>P</kbd>, <u>underlined</u>, <mark>marked</mark> and <span style=\"color:#e06c75\">red</span>.\n\n",
            "- a bullet\n- [ ] open\n- [x] done with **bold**\n- [/] begun\n- [-] given up\n- [>] moved\n- [!] important\n- [?] question\n\n",
            "<details><summary>More about it</summary>\n\nHidden **text**.\n\n</details>\n\n",
            "Text %%a comment%% goes on. ^block\n\n",
            "[^1]: The first, with *emphasis*.\n[^why]: Because.\n")).unwrap();
        fs::write(d.path().join("Charts.md"), concat!(
            "# Diagrams\n\n```mermaid\ngraph LR\n  A[Idea] --> B{Good?}\n  B -->|yes| C[Build]\n  B -->|no| A\n```\n\n",
            "```mermaid\nsequenceDiagram\n  Phone->>Bucket: changed files\n  Bucket-->>Desktop: new files\n```\n\n",
            "```mermaid\nnonsense here\n```\n\n",
            "```query\nwelcome\n```\n\n![[Paper.pdf]]\n\n> [!abstract] In short\n> A summary.\n")).unwrap();
        fs::write(d.path().join("Paper.pdf"), "%PDF-1.4").unwrap();
        let mut h = start_at(d.path(), [1100.0, 1250.0], 1.5);
        until(&mut h, |w| w.index.find("Paper.pdf").is_some());
        let shot = |h: &mut Test, name: &str| {
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(15));
                h.run_steps(1);
            }
            h.render().unwrap().save(out.join(format!("markdown-{name}.png"))).unwrap();
        };
        for (note, name) in [("Math.md", "math"), ("Charts.md", "charts")] {
            app(&mut h).workspace.as_mut().unwrap().open(note, None);
            shot(&mut h, &format!("{name}-live"));
            press(&mut h, Modifiers::COMMAND, Key::E);
            shot(&mut h, name);
            command(&mut h, "light dark");
            shot(&mut h, &format!("{name}-light"));
            command(&mut h, "light dark");
            press(&mut h, Modifiers::COMMAND, Key::E);
        }
    }

    #[test]
    fn themes_are_chosen_and_kept() {
        let d = vault();
        let mut h = start(d.path());
        let file = d.path().join("settings.json");
        app(&mut h).settings_file = Some(file.clone());
        assert_eq!(theme::now(&h.ctx), theme::colors(theme::DARK, &Settings::default()));
        command(&mut h, "choose theme");
        type_text(&mut h, "latte");
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        assert_eq!((h.ctx.theme(), app(&mut h).settings.light.as_str()), (egui::Theme::Light, "catppuccin-latte"));
        press(&mut h, Modifiers::COMMAND, Key::Comma);
        h.run_steps(2);
        h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "Gruvbox Light").click();
        h.run_steps(2);
        assert_eq!(theme::now(&h.ctx).panel, theme::palette("gruvbox-light", false).colors.panel);
        let kept = Settings::load(&file).unwrap();
        assert_eq!((kept.light.as_str(), kept.dark.as_str(), kept.theme), ("gruvbox-light", "material-dark", Theme::Light));
    }

    #[test]
    fn selected_text_has_buttons() {
        let d = vault();
        fs::write(d.path().join("F.md"), "# Title\n\nsome words here\n").unwrap();
        let mut h = start_at(d.path(), [1200.0, 700.0], 1.0);
        until(&mut h, |w| w.index.find("F.md").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("F.md", None);
        app(&mut h).focus_editor = true;
        h.run_steps(3);
        assert!(h.query_by_label("Strikethrough").is_none());
        app(&mut h).workspace.as_mut().unwrap().tabs[0].select = Some(14..19);
        h.run_steps(4);
        let text = |h: &Test| workspace(h).tab().unwrap().text.clone();
        for (button, want) in [("Strikethrough", "some ~~words~~ here"), ("Bold (Ctrl+B)", "some ~~**words**~~ here"), ("Clear formatting", "some words here")] {
            let at = h.get_by_label(button).rect().center();
            click(&mut h, at, 1);
            h.run_steps(4);
            assert_eq!(text(&h), format!("# Title\n\n{want}\n"));
        }
        // Text without a selection has none, and typing goes on.
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
        type_text(&mut h, "!");
        h.run_steps(3);
        assert_eq!(text(&h), "# Title\n\nsome words! here\n");
        assert!(h.query_by_label("Strikethrough").is_none());
        // The level of a heading is next to it.
        for _ in 0..2 {
            press(&mut h, Modifiers::NONE, Key::ArrowUp);
        }
        h.run_steps(3);
        h.get_by_label("Level of the heading").click();
        h.run_steps(3);
        h.get_by_label("Heading 3").click();
        h.run_steps(3);
        assert!(text(&h).starts_with("### Title\n"));
    }

    #[test]
    fn text_goes_next_to_pictures() {
        let d = vault();
        image::RgbImage::from_pixel(200, 150, image::Rgb([200, 30, 30])).save(d.path().join("red.png")).unwrap();
        fs::write(d.path().join("P.md"), "intro\n\n![[red.png#left|200x150]]\nnext to it\n\nbelow\n\n![[red.png|right|100]]\n\nalso next\n").unwrap();
        let mut h = start(d.path());
        until(&mut h, |w| w.index.find("red.png").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("P.md", None);
        app(&mut h).workspace.as_mut().unwrap().tabs[0].reading = true;
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(5));
            h.run_steps(1);
        }
        let shot = h.render().unwrap();
        let red = |x: u32, y: u32| shot.get_pixel(x, y).0[..3] == [200, 30, 30];
        let rows: Vec<u32> = (0..shot.height()).filter(|y| (0..shot.width()).any(|x| red(x, *y))).collect();
        let columns = |y: u32| ((0..shot.width()).find(|x| red(*x, y)).unwrap(), (0..shot.width()).rfind(|x| red(*x, y)).unwrap());
        let (first, second) = (rows[0] + 75, rows[rows.len() - 1] - 30);
        let ((left, end), (start, right)) = (columns(first), columns(second));
        assert_eq!((rows.len(), end - left, right - start), (150 + 75, 199, 99));
        assert!(start > left + 300 && left < 640, "{left} {start}");
        // Text next to the first one, and nothing below that until its end.
        let background = *shot.get_pixel(end + 100, rows[0] + 60);
        let text = |ys: std::ops::Range<u32>| ys.into_iter().any(|y| (end + 10..end + 120).any(|x| *shot.get_pixel(x, y) != background));
        assert!(text(rows[0]..rows[0] + 30) && !text(rows[0] + 40..rows[0] + 145));
    }

    /// The same note in every theme, in the folder `APE_SHOTS`.
    #[test]
    #[ignore = "writes pictures to APE_SHOTS"]
    fn screenshots_of_themes() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = vault();
        let text = concat!(
            "### Why another Markdown editor?\n\nNotes in **Markdown** are plain files, so they stay yours. Здесь можно писать и по-русски, with *emphasis* and ==marks==.\n\n",
            "It supports `table`, `quote`, `code block` and all of the [CommonMark Spec](https://commonmark.org) and [[Welcome|links between notes]], with #tags.\n\n",
            "| Author | Name | Notes |\n|:-:|:-:|---|\n| @jocs | Mark Text | An editor |\n| `x` | [[Welcome]] | Another row |\n\n",
            "## Code\n\n```js\nconst marktext = 'under development' // now\nfunction status(n) {\n  return marktext + 42\n}\n```\n\n",
            "> A quote that says something.\n\n- [ ] open\n- [x] done\n- a bullet\n\n$$\n\\int_0^\\infty f x dx\n$$\n");
        fs::write(d.path().join("Untitled.md"), text).unwrap();
        let mut h = start_at(d.path(), [1100.0, 860.0], 1.5);
        until(&mut h, |w| w.index.find("Untitled.md").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("Untitled.md", None);
        h.run_steps(4);
        for p in palettes::ALL {
            let settings = with_theme(&app(&mut h).settings, p);
            let ctx = h.ctx.clone();
            app(&mut h).apply(&ctx, Action::Settings(settings));
            h.run_steps(3);
            h.render().unwrap().save(out.join(format!("theme-{}.png", p.id))).unwrap();
        }
        let picture = image::RgbImage::from_fn(300, 220, |x, y| image::Rgb([(x * 255 / 300) as u8, (y * 255 / 220) as u8, 140]));
        picture.save(d.path().join("sky.png")).unwrap();
        let words = "The text goes next to the picture as far as that reaches, with **bold**, `code` and [[Welcome|links]], and what is left of it continues below, as wide as everything else. ".repeat(4);
        fs::write(d.path().join("Pictures.md"), format!("# Pictures\n\n![[sky.png#left|220]]\n{words}\n\n![[sky.png#right|160x120]]\n\nA short one.\n\n![[sky.png#center|140]]\n\nBefore ![[sky.png|100]] after.\n")).unwrap();
        app(&mut h).workspace.as_mut().unwrap().scan();
        until(&mut h, |w| w.index.find("sky.png").is_some() && w.index.find("Pictures.md").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("Pictures.md", None);
        for name in ["live", "reading"] {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(10));
                h.run_steps(1);
            }
            h.render().unwrap().save(out.join(format!("pictures-{name}.png"))).unwrap();
            press(&mut h, Modifiers::COMMAND, Key::E);
        }
        app(&mut h).workspace.as_mut().unwrap().open("Untitled.md", None);
        h.run_steps(3);
        let ctx = h.ctx.clone();
        let settings = Settings { colorful: true, ..with_theme(&app(&mut h).settings, theme::DARK) };
        app(&mut h).apply(&ctx, Action::Settings(settings.clone()));
        let word = text.find("Markdown editor").unwrap();
        app(&mut h).workspace.as_mut().unwrap().tabs[0].select = Some(word..word + 8);
        app(&mut h).focus_editor = true;
        h.run_steps(6);
        h.render().unwrap().save(out.join("theme-bar.png")).unwrap();
        press(&mut h, Modifiers::COMMAND, Key::E);
        h.run_steps(4);
        h.render().unwrap().save(out.join("theme-reading.png")).unwrap();
        app(&mut h).apply(&ctx, Action::Settings(Settings { font: Font::Inter, ..settings }));
        h.run_steps(4);
        h.render().unwrap().save(out.join("theme-inter.png")).unwrap();
        command(&mut h, "choose theme");
        type_text(&mut h, "dark");
        h.run_steps(4);
        h.render().unwrap().save(out.join("theme-choose.png")).unwrap();
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::COMMAND, Key::Comma);
        h.run_steps(4);
        h.render().unwrap().save(out.join("theme-settings.png")).unwrap();
    }

    /// Pictures of the features that came from plugins, in the folder `APE_SHOTS`.
    #[test]
    #[ignore = "writes pictures"]
    fn screenshots_of_queries() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = tempfile::Builder::new().prefix("Notes").rand_bytes(0).tempdir_in(tempfile::tempdir().unwrap().keep()).unwrap();
        let today = ZonedDateTime::now().date();
        let day = |n: i64| today.checked_add(n.days()).unwrap();
        fs::create_dir(d.path().join("Books")).unwrap();
        for (name, rating, author) in [("Dune", 9, "Herbert"), ("Emma", 7, "Austen"), ("Persuasion", 8, "Austen")] {
            fs::write(d.path().join(format!("Books/{name}.md")), format!("---\nrating: {rating}\nauthor: \"[[{author}]]\"\n---\n")).unwrap();
        }
        fs::write(d.path().join("Garden.md"), format!("- [ ] Water the **beans** 🔁 every 2 days 📅 {today}\n- [ ] Order compost ⏫ 📅 {}\n- [ ] Plan the [[Beds]] 📅 {}\n- [x] Buy seeds ✅ {today}\n", day(-1), day(3))).unwrap();
        for n in [-9, -6, -5, -2, -1] {
            fs::write(d.path().join(format!("{}.md", day(n))), "").unwrap();
        }
        fs::write(d.path().join("Today.md"), "# Dashboard\n\n```tasks\nnot done\n```\n\n## Books\n\n```dataview\nTABLE author, rating FROM \"Books\" SORT rating DESC\n```\n").unwrap();
        let mut h = start_at(d.path(), [1200.0, 760.0], 1.5);
        app(&mut h).workspace.as_mut().unwrap().open("Today.md", None);
        command(&mut h, "show calendar");
        for (name, light) in [("queries.png", false), ("queries-light.png", true)] {
            if light {
                command(&mut h, "light dark");
            }
            h.run_steps(5);
            h.render().unwrap().save(out.join(name)).unwrap();
        }
        press(&mut h, Modifiers::COMMAND, Key::P);
        h.run_steps(3);
        h.render().unwrap().save(out.join("palette.png")).unwrap();
        press(&mut h, Modifiers::NONE, Key::Escape);
        let config = ape_sync::Config { endpoint: "https://0123456789abcdef.r2.cloudflarestorage.com".into(), bucket: "notes".into(), folder: "Notes".into(), key: "0123456789abcdef0123456789abcdef".into(), secret: "0123456789abcdef".repeat(4), password: "long password".into(), ..Default::default() };
        app(&mut h).place = Some(Place { config, by_hand: true });
        app(&mut h).sync.last = Some(Ok("Synced: 3 files received, 1 file sent".into()));
        press(&mut h, Modifiers::COMMAND, Key::Comma);
        app(&mut h).dialog = Some(Dialog::Settings { page: Page::Sync, filter: String::new(), capture: None });
        h.run_steps(4);
        h.render().unwrap().save(out.join("sync.png")).unwrap();
        app(&mut h).bucket.show_code();
        h.run_steps(3);
        h.event(egui::Event::PointerMoved(egui::pos2(700.0, 500.0)));
        h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -2000.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE });
        h.run_steps(20);
        h.render().unwrap().save(out.join("sync-code.png")).unwrap();
    }

    #[test]
    fn sections_fold() {
        let d = vault();
        let text = "# One\nfirst\n\n| a |\n|--|\n\n## Sub\ndeep needle\n\n# Two\nlast\n";
        fs::write(d.path().join("F.md"), text).unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("F.md", None);
        h.run_steps(4);
        let two = text.find("# Two").unwrap();
        command(&mut h, "fold or unfold current");
        assert_eq!((workspace(&h).tab().unwrap().folds.clone(), workspace(&h).tab().unwrap().cursor), (vec![0], 2));
        // Down goes to the next heading in sight, and up comes back.
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        assert_eq!(workspace(&h).tab().unwrap().cursor, two);
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
        assert_eq!(workspace(&h).tab().unwrap().cursor, 5);
        // The fold stays with its heading while text is typed around it.
        type_text(&mut h, "!");
        assert_eq!(workspace(&h).tab().unwrap().folds, [0]);
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::COMMAND, Key::F);
        type_text(&mut h, "needle");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(workspace(&h).tab().unwrap().folds.is_empty(), "a match is shown");
        press(&mut h, Modifiers::NONE, Key::Escape);
        command(&mut h, "fold all");
        assert_eq!(workspace(&h).tab().unwrap().folds.len(), 3);
        command(&mut h, "toggle reading");
        h.run_steps(4);
        assert!(h.query_by_label_contains("deep needle").is_none() && h.query_by_label_contains("last").is_none());
        h.get_all_by_label("Unfold section").last().unwrap().click();
        h.run_steps(4);
        assert_eq!(workspace(&h).tab().unwrap().folds.len(), 2);
        assert!(workspace(&h).tab().unwrap().text == text.replacen("One", "One!", 1));
    }

    fn export(h: &mut Test, to: &Path) {
        command(h, "export current note as pdf");
        let Some(Dialog::Pdf { to: field, .. }) = &mut app(h).dialog else { panic!("no dialog") };
        *field = to.to_str().unwrap().to_owned();
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Enter);
        assert!(app(h).dialog.is_none());
    }

    #[test]
    fn exporting_never_replaces_a_file() {
        let d = vault();
        let mut h = start(d.path());
        for (to, why) in [("Welcome.md", "exists already"), ("no such folder/a.pdf", "not in a folder")] {
            app(&mut h).workspace.as_mut().unwrap().open("Welcome.md", None);
            export(&mut h, &d.path().join(to));
            assert!(workspace(&h).error.as_ref().unwrap().contains(why));
            app(&mut h).workspace.as_mut().unwrap().error = None;
        }
    }

    #[test]
    fn exporting_makes_a_pdf() {
        let (d, out) = (vault(), tempfile::tempdir().unwrap());
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Welcome.md", None);
        let to = out.path().join("Wélcome.pdf");
        export(&mut h, &to);
        until(&mut h, |w| w.error.is_some() || w.notice.as_ref().is_some_and(|n| n.contains("lcome.pdf")));
        println!("{:?} {:?}", workspace(&h).notice, workspace(&h).error);
        assert!(fs::read(&to).unwrap().starts_with(b"%PDF"));
    }

    #[test]
    fn notes_have_their_name_above_them() {
        let d = vault();
        let mut h = start(d.path());
        for reading in [false, true] {
            app(&mut h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
            let w = app(&mut h).workspace.as_mut().unwrap();
            w.tabs[w.active].reading = reading;
            h.run_steps(3);
            h.get_by_label("Name of Garden").click();
            h.run_steps(3);
            press(&mut h, Modifiers::NONE, Key::End);
            h.event(egui::Event::Text("/: bed?".into()));
            h.run_steps(2);
            press(&mut h, Modifiers::NONE, if reading { Key::Escape } else { Key::Enter });
            h.run_steps(3);
            // Escape leaves the name as it was, and what files cannot be called is not written.
            let name = workspace(&h).tab().unwrap().path.clone();
            assert_eq!(name, if reading { "Projects/Garden.md" } else { "Projects/Garden bed.md" });
            app(&mut h).workspace.as_mut().unwrap().rename(&name, "Projects/Garden.md");
            // This one starts with a heading that is the same.
            app(&mut h).workspace.as_mut().unwrap().open("Welcome.md", None);
            let w = app(&mut h).workspace.as_mut().unwrap();
            w.tabs[w.active].reading = reading;
            h.run_steps(3);
            assert!(h.query_by_label("Name of Welcome").is_none());
        }
        app(&mut h).settings.title = Some(false);
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
        h.run_steps(3);
        assert!(h.query_by_label("Name of Garden").is_none());
    }

    #[test]
    fn a_new_note_gets_its_name_first() {
        let d = vault();
        let mut h = start(d.path());
        press(&mut h, Modifiers::COMMAND, Key::N);
        h.run_steps(3);
        type_text(&mut h, "Trip");
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        type_text(&mut h, "first line");
        let tab = workspace(&h).tab().unwrap();
        assert_eq!((tab.path.as_str(), tab.text.as_str()), ("Trip.md", "first line"));
        // Renaming keeps the cursor and what can be undone.
        press(&mut h, Modifiers::NONE, Key::Home);
        app(&mut h).workspace.as_mut().unwrap().tabs[0].name_now = true;
        h.run_steps(3);
        type_text(&mut h, "Journey");
        press(&mut h, Modifiers::COMMAND, Key::P);
        h.run_steps(3);
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert_eq!(workspace(&h).tab().unwrap().path, "Journey.md");
        type_text(&mut h, "the ");
        assert_eq!(workspace(&h).tab().unwrap().text, "the first line");
        press(&mut h, Modifiers::COMMAND, Key::Z);
        press(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(workspace(&h).tab().unwrap().text, "");
        // Without names above notes, one starts in the text.
        app(&mut h).settings.title = Some(false);
        press(&mut h, Modifiers::COMMAND, Key::N);
        h.run_steps(3);
        type_text(&mut h, "text");
        assert_eq!(workspace(&h).tab().unwrap().text, "text");
    }

    #[test]
    fn writing_goes_on_after_every_key() {
        let d = vault();
        let long: String = (0..80).map(|i| format!("Line {i}\n\n")).collect();
        fs::write(d.path().join("Long.md"), &long).unwrap();
        fs::write(d.path().join("Head.md"), "# Head\n\n- [ ] one\n").unwrap();
        let mut h = start(d.path());
        let open = |h: &mut Test, name: &str| {
            app(h).workspace.as_mut().unwrap().open(name, None);
            h.run_steps(4);
        };
        let text = |h: &Test| workspace(h).tab().unwrap().text.clone();
        open(&mut h, "Head.md");
        press(&mut h, Modifiers::NONE, Key::Escape);
        type_text(&mut h, "My ");
        assert!(text(&h).starts_with("# My Head\n"));
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::End);
        press(&mut h, Modifiers::NONE, Key::Home);
        type_text(&mut h, "no ");
        assert!(text(&h).contains("- [ ] no one"));
        press(&mut h, Modifiers::NONE, Key::Home);
        press(&mut h, Modifiers::NONE, Key::Home);
        assert!(workspace(&h).tab().unwrap().cursor == text(&h).find("- [ ]").unwrap());
        open(&mut h, "Long.md");
        let at = |h: &Test| workspace(h).tab().unwrap().cursor;
        press(&mut h, Modifiers::NONE, Key::PageDown);
        let once = at(&h);
        press(&mut h, Modifiers::NONE, Key::PageDown);
        assert!(once > 50 && at(&h) > once + 50, "{once} {}", at(&h));
        press(&mut h, Modifiers::SHIFT, Key::PageUp);
        assert_eq!(at(&h), once);
        assert!(!workspace(&h).tab().unwrap().selection.is_empty());
        // The end is not at the very end of the window.
        press(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::End);
        h.run_steps(30);
        let bottom = h.get_by_role(egui::accesskit::Role::MultilineTextInput).rect().bottom();
        assert!(bottom < 800.0 - 60.0, "{bottom}");
    }

    #[test]
    fn a_click_goes_where_it_was_pressed() {
        let d = vault();
        fs::write(d.path().join("T.md"), "before\n\n| Name | Price |\n|---|---|\n| Tea | 3 |\n| Coffee | 4 |\n\nafter **bold** text [there](https://example.com/a/long/address) end\n").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("T.md", None);
        h.run_steps(5);
        let click = |h: &mut Test, at: egui::Pos2| {
            for pressed in [true, false] {
                h.event(egui::Event::PointerMoved(at));
                h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
                // A finger on a mouse takes longer than a frame.
                h.run_steps(4);
            }
        };
        // The table is drawn where its first letter makes room for it. This is its second of three rows.
        let galley = app(&mut h).editors[0].laid().unwrap();
        let origin = h.ctx.read_response(egui::Id::new(("editor", "T.md"))).unwrap().rect.min.to_vec2();
        let (top, end) = (galley.pos_from_cursor(egui::text::CCursor::new(8)).translate(origin), galley.pos_from_cursor(egui::text::CCursor::new(workspace(&h).tab().unwrap().text.find("\nafter").unwrap())).translate(origin));
        let tea = egui::pos2(top.left() + 60.0, top.top() + (end.top() - top.top()) * 0.5);
        click(&mut h, tea);
        let tab = workspace(&h).tab().unwrap();
        assert!(tab.text[..tab.cursor].ends_with("| Tea"), "{:?}", &tab.text[..tab.cursor]);
    }

    #[test]
    fn closed_tabs_come_back() {
        let d = vault();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
        h.run_steps(3);
        press(&mut h, Modifiers::COMMAND, Key::End);
        let at = workspace(&h).tab().unwrap().cursor;
        press(&mut h, Modifiers::COMMAND, Key::W);
        assert!(workspace(&h).tab().is_none_or(|t| t.path != "Projects/Garden.md"));
        press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
        h.run_steps(2);
        let tab = workspace(&h).tab().unwrap();
        assert_eq!((tab.path.as_str(), tab.cursor), ("Projects/Garden.md", at));
    }

    #[test]
    fn keys_can_be_changed_in_the_settings() {
        let d = vault();
        let file = d.path().join("settings.json");
        let mut h = start(d.path());
        app(&mut h).settings_file = Some(file.clone());
        app(&mut h).dialog = Some(Dialog::Settings { page: Page::Keys, filter: "graph view".into(), capture: None });
        h.run_steps(4);
        h.get_by_label("Ctrl+G").click();
        h.run_steps(2);
        press(&mut h, Modifiers::ALT, Key::J);
        assert_eq!(Settings::load(&file).unwrap().hotkeys["graph"], "Alt+J");
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert!(app(&mut h).dialog.is_none());
        press(&mut h, Modifiers::ALT, Key::J);
        assert!(app(&mut h).graph.is_some());
    }

    #[test]
    fn two_notes_side_by_side() {
        let d = vault();
        let mut h = start(d.path());
        for p in ["Welcome.md", "Projects/Garden.md"] {
            app(&mut h).workspace.as_mut().unwrap().open(p, None);
        }
        h.run_steps(4);
        press(&mut h, Modifiers::COMMAND, Key::Backslash);
        type_text(&mut h, "right? ");
        let sides = |h: &mut Test| app(h).split.as_ref().map(|s| (s.path.clone(), s.active));
        assert_eq!(sides(&mut h), Some(("Welcome.md".into(), 0)));
        assert!(workspace(&h).tabs[1].text.starts_with("right? tomatoes"));
        // A click in the other half goes there, and the notes stay where they are.
        let at = egui::pos2(800.0, 300.0);
        h.hover_at(at);
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            h.run_steps(2);
        }
        type_text(&mut h, "#here");
        assert_eq!(sides(&mut h), Some(("Projects/Garden.md".into(), 1)));
        assert!(workspace(&h).tabs[0].text.contains("#here") && !workspace(&h).tabs[1].text.contains("#here"));
        press(&mut h, Modifiers::COMMAND, Key::W);
        assert_eq!((sides(&mut h), workspace(&h).tabs.len()), (None, 1));
    }

    fn mouse(h: &mut Test, at: egui::Pos2, pressed: bool) {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }

    fn click(h: &mut Test, at: egui::Pos2, times: usize) {
        h.event(egui::Event::PointerMoved(at));
        h.run_steps(1);
        for pressed in [true, false].repeat(times) {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            h.run_steps(1);
        }
        h.run_steps(4);
    }

    #[test]
    fn open_notes_come_back() {
        let (d, config) = (vault(), tempfile::tempdir().unwrap());
        let file = config.path().join("settings.json");
        let run = |ctx: &egui::Context, app: &mut App| {
            for _ in 0..3 {
                let _ = ctx.run_ui(egui::RawInput::default(), |ui| app.show(ui));
            }
        };
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Some(d.path().to_owned()), Some(file.clone()));
        let w = app.workspace.as_mut().unwrap();
        for p in ["Welcome.md", "Projects/Garden.md", "Projects/Engine.md"] {
            w.open(p, None);
        }
        w.tabs[0].reading = true;
        app.left = false;
        app.run(&ctx, Command::Split);
        run(&ctx, &mut app);
        fs::remove_file(d.path().join("Welcome.md")).unwrap();
        let mut app = App::new(&ctx, Some(d.path().to_owned()), Some(file.clone()));
        run(&ctx, &mut app);
        let w = app.workspace.as_ref().unwrap();
        assert_eq!(w.tabs.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), ["Projects/Garden.md", "Projects/Engine.md"]);
        assert_eq!((w.active, w.error.as_deref(), app.left, app.split.is_some()), (1, None, false, true));
        fs::write(config.path().join("sessions.json"), "{").unwrap();
        assert!(App::new(&ctx, Some(d.path().to_owned()), Some(file)).workspace.unwrap().tabs.is_empty());
    }

    #[test]
    fn canvas() {
        let d = vault();
        fs::write(d.path().join("Plan.canvas"), canvas::tests::SAMPLE).unwrap();
        let mut h = start(d.path());
        until(&mut h, |w| w.index.find("Plan.canvas").is_some());
        let go = |h: &mut Test, path: &str| {
            let action = open(workspace(h), path);
            let ctx = h.ctx.clone();
            app(h).apply(&ctx, action);
            h.run_steps(4);
        };
        go(&mut h, "Plan.canvas");
        assert_eq!(workspace(&h).tab().unwrap().title(), "Plan");
        let json = |h: &Test| serde_json::from_str::<serde_json::Value>(&workspace(h).tab().unwrap().text).unwrap();
        // The window is large enough to show it at its full size, or nearly.
        let find = |h: &Test, text: &str| h.get_by_label_contains(text).rect().center();
        assert_eq!(workspace(&h).tab().unwrap().text, canvas::tests::SAMPLE);
        let fit = find(&h, "Show everything");
        // Bold and other commands for text do not touch it.
        press(&mut h, Modifiers::COMMAND, Key::B);
        assert_eq!(workspace(&h).tab().unwrap().text, canvas::tests::SAMPLE);

        // A new card, from a double click on an empty place.
        let empty = fit + egui::vec2(-60.0, 60.0);
        click(&mut h, empty, 2);
        type_text(&mut h, "new ");
        type_text(&mut h, "card");
        assert_eq!(json(&h)["nodes"][3]["text"], "new card");
        click(&mut h, empty + egui::vec2(-300.0, 0.0), 1);
        press(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(json(&h)["nodes"][3]["text"], "");
        press(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(workspace(&h).tab().unwrap().text, canvas::tests::SAMPLE);
        press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        assert_eq!(json(&h)["nodes"].as_array().unwrap().len(), 4);

        // Moving it, then deleting it.
        let before = json(&h)["nodes"][3]["x"].as_i64().unwrap();
        mouse(&mut h, empty, true);
        for step in 1..=5 {
            h.event(egui::Event::PointerMoved(empty - egui::vec2(20.0 * step as f32, 0.0)));
            h.run_steps(1);
        }
        mouse(&mut h, empty - egui::vec2(100.0, 0.0), false);
        h.run_steps(2);
        assert!(json(&h)["nodes"][3]["x"].as_i64().unwrap() <= before - 90, "{} {before}", json(&h)["nodes"][3]["x"]);
        press(&mut h, Modifiers::NONE, Key::Delete);
        assert_eq!(json(&h)["nodes"].as_array().unwrap().len(), 3);

        // It is saved like a note, and follows a file that is renamed.
        app(&mut h).workspace.as_mut().unwrap().rename("Projects/Engine.md", "Motor.md");
        h.run_steps(2);
        let saved = fs::read_to_string(d.path().join("Plan.canvas")).unwrap();
        assert_eq!(saved, canvas::tests::SAMPLE.replace("Projects/Engine.md", "Motor.md"));
        until(&mut h, |w| w.tab().is_some_and(|t| t.text == saved));

        // One that is damaged stays as it is.
        fs::write(d.path().join("Bad.canvas"), "{\"nodes\":[").unwrap();
        app(&mut h).workspace.as_mut().unwrap().scan();
        until(&mut h, |w| w.index.find("Bad.canvas").is_some());
        go(&mut h, "Bad.canvas");
        click(&mut h, empty, 2);
        type_text(&mut h, "x");
        assert!(!workspace(&h).tab().unwrap().dirty);
    }

    /// Types letters as a keyboard does, with a key for each.
    fn keys(h: &mut Test, text: &str) {
        for c in text.chars() {
            if let Some(key) = Key::from_name(&c.to_uppercase().to_string()) {
                h.event(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            }
            h.event(egui::Event::Text(c.to_string()));
            h.step();
        }
        h.run_steps(3);
    }

    #[test]
    fn vim_mode() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join(".obsidian")).unwrap();
        fs::write(d.path().join(".obsidian/app.json"), r#"{"vimMode": true, "showLineNumber": true}"#).unwrap();
        fs::write(d.path().join(".obsidian.vimrc"), "imap jk <Esc>\nnmap Q :obcommand switcher:open<CR>\n").unwrap();
        fs::write(d.path().join("a.md"), "one two\nthree\n# Part\nin it\n# Other\n[[b]]\n").unwrap();
        fs::write(d.path().join("b.md"), "other\n").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("a.md", None);
        app(&mut h).focus_editor = true;
        h.run_steps(4);
        let text = |h: &Test| workspace(h).tab().unwrap().text.clone();
        keys(&mut h, "dw");
        assert!(text(&h).starts_with("two\nthree"), "{}", text(&h));
        keys(&mut h, "ihey ");
        assert!(text(&h).starts_with("hey two\n"));
        press(&mut h, Modifiers::NONE, Key::Escape);
        keys(&mut h, "x");
        assert!(text(&h).starts_with("heytwo\n"));
        keys(&mut h, "Aabjk");
        assert!(text(&h).starts_with("heytwoab\n"), "{}", text(&h));
        assert_eq!(app(&mut h).vim.mode, vim::Mode::Normal);
        press(&mut h, Modifiers::COMMAND, Key::R);
        keys(&mut h, "uu");
        assert!(text(&h).starts_with("hey two\n"), "{}", text(&h));
        // What is selected here is what other commands work with.
        keys(&mut h, "0vee");
        assert_eq!(workspace(&h).tab().unwrap().selection, 0..7);
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert_eq!(workspace(&h).tab().unwrap().selection, 6..6);
        // Folded sections are passed by, and opened by searching.
        keys(&mut h, "/Part");
        assert!(app(&mut h).vim.is_asking());
        press(&mut h, Modifiers::NONE, Key::Enter);
        keys(&mut h, "zcj");
        assert!(text(&h)[workspace(&h).tab().unwrap().cursor..].starts_with("Other"));
        keys(&mut h, "/in it");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(workspace(&h).tab().unwrap().folds.is_empty());
        keys(&mut h, "G0k0gd");
        assert_eq!(workspace(&h).tab().unwrap().path, "b.md");
        // It takes this one from the app, but not the others.
        press(&mut h, Modifiers::COMMAND, Key::E);
        assert!(!workspace(&h).tab().unwrap().reading);
        keys(&mut h, "Q");
        assert!(app(&mut h).overlay.is_some());
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::COMMAND, Key::P);
        assert!(app(&mut h).overlay.is_some());
        press(&mut h, Modifiers::NONE, Key::Escape);
        keys(&mut h, ":q");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(workspace(&h).tab().unwrap().path, "a.md");
        let off = Settings { vim: Some(false), ..app(&mut h).settings.clone() };
        let ctx = h.ctx.clone();
        app(&mut h).change_settings(&ctx, off);
        app(&mut h).focus_editor = true;
        h.run_steps(3);
        type_text(&mut h, "dw");
        assert!(text(&h).contains("dw"));
    }

    #[test]
    #[ignore = "writes pictures to APE_SHOTS"]
    fn screenshots_of_vim() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = vault();
        let mut h = start_at(d.path(), [1100.0, 760.0], 1.5);
        let on = Settings { vim: Some(true), line_numbers: Some(true), ..Settings::default() };
        let ctx = h.ctx.clone();
        app(&mut h).change_settings(&ctx, on);
        app(&mut h).workspace.as_mut().unwrap().open("Welcome.md", None);
        app(&mut h).focus_editor = true;
        h.run_steps(4);
        let shot = |h: &mut Test, typed: &str, name: &str| {
            keys(h, typed);
            h.run_steps(8);
            h.render().unwrap().save(out.join(format!("vim-{name}.png"))).unwrap();
        };
        shot(&mut h, "jjw", "normal");
        shot(&mut h, "Vjjjj", "lines");
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::COMMAND, Key::Q);
        shot(&mut h, "jjjjll", "block");
        press(&mut h, Modifiers::NONE, Key::Escape);
        shot(&mut h, "/text", "search");
        press(&mut h, Modifiers::NONE, Key::Enter);
        shot(&mut h, ":set rnu", "prompt");
        press(&mut h, Modifiers::NONE, Key::Enter);
        shot(&mut h, "G", "end");
    }

    #[test]
    fn finding_and_replacing() {
        let d = vault();
        let mut h = start(d.path());
        let one = "One\n\ntwo ONE two\n\n| one | b |\n|--|--|\n| c | one |\n";
        fs::write(d.path().join("F.md"), one).unwrap();
        app(&mut h).workspace.as_mut().unwrap().open("F.md", None);
        h.run_steps(4);
        press(&mut h, Modifiers::COMMAND, Key::F);
        type_text(&mut h, "one");
        h.get_by_label("1 of 4");
        press(&mut h, Modifiers::NONE, Key::Enter);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.get_by_label("3 of 4");
        press(&mut h, Modifiers::SHIFT, Key::Enter);
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert!(!app(&mut h).find.shown);
        // Typing replaces the match that the search ended at.
        type_text(&mut h, "x");
        assert_eq!(workspace(&h).tab().unwrap().text, one.replace("ONE", "x"));
        press(&mut h, Modifiers::COMMAND, Key::H);
        h.get_by_label("Replace all").click();
        h.run_steps(4);
        assert_eq!(workspace(&h).tab().unwrap().text, "\n\ntwo x two\n\n|  | b |\n|--|--|\n| c |  |\n");
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(workspace(&h).tab().unwrap().text, one.replace("ONE", "x"));
    }

    #[test]
    fn properties_are_a_form() {
        let d = vault();
        fs::write(d.path().join("P.md"), "---\ndone: false\nrating: 4\ntags: [a]\n---\nText\n").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("P.md", None);
        h.run_steps(4);
        let text = |h: &Test| workspace(h).tab().unwrap().text.clone();
        h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "done").click();
        h.run_steps(4);
        assert!(text(&h).starts_with("---\ndone: true\n"), "{}", text(&h));
        h.get_all_by_value("4").next().unwrap().click();
        h.run_steps(4);
        press(&mut h, Modifiers::COMMAND, Key::A);
        type_text(&mut h, "5");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(text(&h).contains("\nrating: 5\n"), "{}", text(&h));
        h.get_by_label("Add property").click();
        h.run_steps(4);
        type_text(&mut h, "status");
        press(&mut h, Modifiers::NONE, Key::Enter);
        type_text(&mut h, "open: yes");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(text(&h), "---\ndone: true\nrating: 5\ntags: [a]\nstatus: \"open: yes\"\n---\nText\n");
        h.get_by_label("a  ×").click();
        h.run_steps(4);
        assert!(text(&h).contains("\ntags: []\n"), "{}", text(&h));
    }

    const SHELF: &str = "filters: file.hasTag(\"book\")\nformulas: {half: price / 2}\nviews:\n  - type: table\n    name: Priced\n    order: [file.name, read, price, formula.half, author]\n    sort: [{property: price}]\n    summaries: {price: Sum}\n  - type: cards\n    name: Covers\n    image: note.cover\n    order: [file.name, author, price]\n    groupBy: {property: read}\n  - type: list\n    name: Plain\n    order: [file.name, author]\n  - type: kanban\n    name: Board\n    groupBy: {property: author}\n    order: [file.name, price]\n";

    fn books(d: &tempfile::TempDir) {
        for (name, price, read, author) in [("Dune", 12, true, "Herbert"), ("Emma", 7, false, "Austen"), ("Persuasion", 9, true, "Austen")] {
            let text = format!("---\nprice: {price}\nread: {read}\nauthor: \"[[{author}]]\"\ncover: \"[[cover.svg]]\"\ntags: book\n---\n");
            fs::write(d.path().join(format!("{name}.md")), text).unwrap();
        }
        fs::write(d.path().join("cover.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120"><rect width="200" height="120" fill="#456"/><circle cx="100" cy="60" r="40" fill="#fc8"/><text x="70" y="66" font-size="20">Cover</text></svg>"##).unwrap();
        fs::write(d.path().join("Shelf.base"), SHELF).unwrap();
        fs::write(d.path().join("Uses.md"), "Before\n\n![[Shelf.base#Plain]]\n\nAfter\n").unwrap();
    }

    #[test]
    fn bases() {
        let d = vault();
        books(&d);
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("Shelf.base", None);
        h.run_steps(4);
        h.get_by_label("3 results");
        // The second row is Persuasion, whose box is in the second column.
        let line = (app(&mut h).settings.text_size * 1.9).round();
        let shown = h.get_by_label("Priced").rect();
        let table = h.get_by_label("3 results").rect().bottom();
        let mut seen = Vec::new();
        for dy in 0..12 {
            // Finds the first row by what a click on its name opens.
            click(&mut h, egui::pos2(shown.left() + 20.0, table + 8.0 + dy as f32 * line / 2.0), 1);
            let path = workspace(&h).tab().unwrap().path.clone();
            if path != "Shelf.base" {
                seen.push(path);
                app(&mut h).workspace.as_mut().unwrap().open("Shelf.base", None);
                h.run_steps(3);
            }
        }
        seen.dedup();
        assert_eq!(seen, ["Emma.md", "Persuasion.md", "Dune.md"]);
        app(&mut h).workspace.as_mut().unwrap().set_property("Emma.md", "price", Some(&ape_core::Value::Number(70.0)));
        assert!(app(&mut h).workspace.as_mut().unwrap().save_all());
        assert!(fs::read_to_string(d.path().join("Emma.md")).unwrap().starts_with("---\nprice: 70\nread"));
        for view in ["Covers", "Plain", "Board"] {
            h.get_by_label(view).click();
            h.run_steps(4);
        }
        // As text, and back.
        press(&mut h, Modifiers::COMMAND, Key::E);
        assert!(!workspace(&h).tab().unwrap().reading);
        type_text(&mut h, "#");
        assert!(workspace(&h).tab().unwrap().text.starts_with("#filters"));
        press(&mut h, Modifiers::COMMAND, Key::E);
        h.run_steps(3);
        app(&mut h).workspace.as_mut().unwrap().open("Uses.md", None);
        h.run_steps(6);
        h.get_by_label("3 results");
    }

    #[test]
    fn live_preview_can_be_used() {
        let d = vault();
        fs::write(d.path().join("L.md"), "first\n\n- [ ] task\n\n> [!tip] Go to\n> [[Projects/Engine|the engine]]\n").unwrap();
        let mut h = start(d.path());
        app(&mut h).workspace.as_mut().unwrap().open("L.md", None);
        h.run_steps(4);
        type_text(&mut h, "#ta");
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert!(workspace(&h).tab().unwrap().text.starts_with("#tag/nestedfirst"));
        type_text(&mut h, " [[Welcome#lin");
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(workspace(&h).tab().unwrap().text.starts_with("#tag/nested [[Welcome#Links]]first"));
        let start = h.get_by_role(egui::accesskit::Role::MultilineTextInput).rect().min;
        let line = 23.0;
        click(&mut h, start + egui::vec2(12.0, line * 2.5), 1);
        assert!(workspace(&h).tab().unwrap().text.contains("- [x] task"));
        click(&mut h, start + egui::vec2(40.0, line * 4.0 + 58.0), 1);
        assert_eq!(workspace(&h).tab().unwrap().path, "Projects/Engine.md");
        // Clicking its background instead shows the source.
        app(&mut h).workspace.as_mut().unwrap().open("L.md", None);
        h.run_steps(3);
        click(&mut h, start + egui::vec2(400.0, line * 4.0 + 58.0), 1);
        let tab = workspace(&h).tab().unwrap();
        assert!(tab.cursor >= tab.text.find("> [!tip]").unwrap(), "{}", tab.cursor);
    }

    /// `cargo test --release large_note -- --ignored --nocapture`
    #[test]
    #[ignore = "measures time"]
    fn large_note() {
        let part = "## Part\n\nSome **bold** text with a [[Welcome]] link, #tag and `code`, long enough to wrap around once or maybe even twice in the window.\n\n- [ ] task\n- item\n\n| a | b |\n|--|--:|\n| 1 | 2 |\n\n> [!tip] Tip\n> body\n\n";
        for kilobytes in [10, 100, 1000] {
            let d = vault();
            fs::write(d.path().join("Big.md"), part.repeat(kilobytes * 1024 / part.len())).unwrap();
            // Without the accessibility tree that the other tests rely on.
            let ctx = egui::Context::default();
            let mut app = App::new(&ctx, Some(d.path().to_owned()), None);
            let mut time = 0.0;
            let mut frame = |app: &mut App, events: Vec<egui::Event>| {
                time += 1.0 / 60.0;
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
                let started = std::time::Instant::now();
                let output = ctx.run_ui(egui::RawInput { events, time: Some(time), screen_rect, ..Default::default() }, |ui| app.show(ui));
                ctx.tessellate(output.shapes, output.pixels_per_point);
                started.elapsed()
            };
            while app.workspace.as_ref().unwrap().is_loading() {
                frame(&mut app, vec![]);
            }
            app.workspace.as_mut().unwrap().open("Big.md", None);
            let first = frame(&mut app, vec![]);
            for _ in 0..5 {
                frame(&mut app, vec![]);
            }
            let mut key = Vec::new();
            for _ in 0..15 {
                key.push(frame(&mut app, vec![egui::Event::Text("x".into())]));
                frame(&mut app, vec![]);
            }
            key.sort();
            let still = (0..20).map(|_| frame(&mut app, vec![])).sum::<Duration>() / 20;
            println!("{kilobytes} KB: first frame {first:.1?}, key press {:.1?}, other frames {still:.1?}", key[7]);
        }
    }

    /// `cargo test --release scrolling_time -- --ignored --nocapture`
    #[test]
    #[ignore = "measures time"]
    fn scrolling_time() {
        let part = "## Part\n\nSome **bold** text with a [[Welcome]] link, #tag and `code`, long enough to wrap around once or maybe even twice in the window.\n\n- [ ] task\n- item\n\n| a | b |\n|--|--:|\n| N | 2 |\n\n> [!tip] Tip\n> body N, with words that are long enough to wrap around in the window, so that it is higher than what was expected of it at first, before it was seen by anyone\n\n```rust\nfn mainN() {}\n```\n\n";
        for (kilobytes, reading) in [(10, false), (100, false), (1000, false), (10, true), (100, true), (1000, true)] {
            let d = vault();
            fs::write(d.path().join("Big.md"), (0..kilobytes * 1024 / part.len()).map(|i| part.replace('N', &i.to_string())).collect::<String>()).unwrap();
            let ctx = egui::Context::default();
            let mut app = App::new(&ctx, Some(d.path().to_owned()), None);
            let mut time = 0.0;
            let mut frame = |app: &mut App, events: Vec<egui::Event>| {
                time += 1.0 / 60.0;
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
                let started = std::time::Instant::now();
                let output = ctx.run_ui(egui::RawInput { events, time: Some(time), screen_rect, ..Default::default() }, |ui| app.show(ui));
                ctx.tessellate(output.shapes, output.pixels_per_point);
                started.elapsed()
            };
            while app.workspace.as_ref().unwrap().is_loading() {
                frame(&mut app, vec![]);
            }
            app.workspace.as_mut().unwrap().open("Big.md", None);
            if reading {
                app.run(&ctx, Command::Reading);
            }
            frame(&mut app, vec![egui::Event::PointerMoved(egui::pos2(600.0, 400.0))]);
            for _ in 0..5 {
                frame(&mut app, vec![]);
            }
            let mut all = Vec::new();
            for i in 0..120 {
                let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, -1.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE };
                all.push(frame(&mut app, if i % 6 == 0 { vec![wheel] } else { vec![] }));
            }
            let slow = all.iter().filter(|t| t.as_millis() >= 16).count();
            all.sort();
            println!("{kilobytes} KB{}: middle {:.1?}, 90% {:.1?}, slowest {:.1?}, too slow {slow} of 120", if reading { " reading" } else { "" }, all[60], all[108], all[119]);
        }
    }

    /// Names above notes that start in different ways, in the folder `APE_SHOTS`.
    #[test]
    #[ignore = "writes pictures to APE_SHOTS"]
    fn screenshots_of_names() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = vault();
        let all = [("Shopping", "Milk, bread and **coffee**.\n\n- [ ] Oranges\n- [x] Rice\n"), ("Trip to the mountains in spring", "---\ntags: [travel]\n---\n## Packing\n\nWarm clothes.\n"), ("Empty", "")];
        for (name, text) in all {
            fs::write(d.path().join(format!("{name}.md")), text).unwrap();
        }
        let mut h = start_at(d.path(), [900.0, 480.0], 1.0);
        let mut p = Handset::new(Some(d.path()), 1.0);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, keyboard: false });
        p.say(Message::Dark(false));
        p.loaded();
        for (n, (name, _)) in all.iter().enumerate() {
            let path = format!("{name}.md");
            for reading in [false, true] {
                let w = app(&mut h).workspace.as_mut().unwrap();
                w.open(&path, None);
                w.tabs[w.active].reading = reading;
                h.run_steps(6);
                h.render().unwrap().save(out.join(format!("name-{n}-{reading}.png"))).unwrap();
                let w = app(&mut p.h).workspace.as_mut().unwrap();
                w.open(&path, None);
                w.tabs[w.active].reading = reading;
                p.frames(10);
                p.h.render().unwrap().save(out.join(format!("name-phone-{n}-{reading}.png"))).unwrap();
            }
        }
    }

    /// A copy of the vault in `docs/demo`, called Field notes.
    fn demo() -> tempfile::TempDir {
        fn copy(from: &Path, to: &Path) {
            for e in fs::read_dir(from).unwrap().map(Result::unwrap) {
                let to = to.join(e.file_name());
                if e.path().is_dir() {
                    fs::create_dir(&to).unwrap();
                    copy(&e.path(), &to);
                } else {
                    fs::copy(e.path(), &to).unwrap();
                }
            }
        }
        let d = tempfile::Builder::new().prefix("Field notes").rand_bytes(0).tempdir_in(tempfile::tempdir().unwrap().keep()).unwrap();
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/demo"), d.path());
        d
    }

    /// The pictures of the README: `APE_SHOTS=docs/images cargo test pictures_of_the_readme -- --ignored`
    #[test]
    #[ignore = "writes pictures to APE_SHOTS"]
    fn pictures_of_the_readme() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = demo();
        let mut h = start_at(d.path(), [1280.0, 860.0], 1.5);
        let wait = |h: &mut Test, n: usize| {
            for _ in 0..n {
                std::thread::sleep(Duration::from_millis(10));
                h.run_steps(1);
            }
        };
        let shot = |h: &mut Test, name: &str| {
            wait(h, 60);
            let picture = h.render().unwrap();
            // Without the edge that the window has in tests.
            image::imageops::crop_imm(&picture, 12, 12, picture.width() - 24, picture.height() - 24).to_image().save(out.join(format!("{name}.png"))).unwrap();
        };
        let open = |h: &mut Test, path: &str| app(h).workspace.as_mut().unwrap().open(path, None);
        open(&mut h, "Great apes.md");
        press(&mut h, Modifiers::COMMAND, Key::E);
        // The first diagram takes a while.
        wait(&mut h, 300);
        shot(&mut h, "dark");
        open(&mut h, "Field trip.canvas");
        shot(&mut h, "canvas");
        command(&mut h, "light dark");
        open(&mut h, "Species.base");
        shot(&mut h, "base");
        open(&mut h, "Great apes.md");
        wait(&mut h, 200);
        shot(&mut h, "reading");
        open(&mut h, "Today.md");
        press(&mut h, Modifiers::COMMAND, Key::E);
        command(&mut h, "show calendar");
        shot(&mut h, "tasks");
        press(&mut h, Modifiers::COMMAND, Key::P);
        shot(&mut h, "palette");
        press(&mut h, Modifiers::NONE, Key::Escape);
        command(&mut h, "show calendar");
        command(&mut h, "light dark");
        open(&mut h, "Great apes.md");
        press(&mut h, Modifiers::COMMAND, Key::G);
        wait(&mut h, 400);
        // Close enough for the names.
        h.hover_at(egui::pos2(640.0, 440.0));
        h.event(egui::Event::Zoom(1.35));
        wait(&mut h, 5);
        h.event(egui::Event::PointerGone);
        shot(&mut h, "graph");

        let mut p = Handset::new(Some(d.path()), 2.0);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, keyboard: false });
        p.say(Message::Dark(false));
        p.loaded();
        app(&mut p.h).workspace.as_mut().unwrap().open("Great apes.md", None);
        for (name, dark) in [("phone", false), ("phone-dark", true)] {
            p.say(Message::Dark(dark));
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(10));
                p.frames(1);
            }
            p.h.render().unwrap().save(out.join(format!("{name}.png"))).unwrap();
        }
        p.tap("Files and more");
        p.frames(30);
        p.h.render().unwrap().save(out.join("phone-files.png")).unwrap();
    }

    /// `APE_SHOTS=dir cargo test screenshots -- --ignored` renders the window to PNG files.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn screenshots() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let d = vault();
        let mut h = start_at(d.path(), [1200.0, 1150.0], 1.5);
        h.state_mut().as_mut().unwrap().workspace.as_mut().unwrap().open("Welcome.md", None);
        h.get_by_label("Projects").click();
        h.run_steps(6);
        h.render().unwrap().save(out.join("editor.png")).unwrap();
        let links = workspace(&h).tab().unwrap().text.find("## Links").unwrap();
        app(&mut h).workspace.as_mut().unwrap().tabs[0].fold(links);
        h.hover_at(egui::pos2(600.0, 125.0));
        h.run_steps(6);
        h.render().unwrap().save(out.join("fold.png")).unwrap();
        app(&mut h).workspace.as_mut().unwrap().tabs[0].fold(links);
        press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
        type_text(&mut h, "welcome");
        until(&mut h, |w| w.found.as_ref().is_some_and(|f| f.query == "welcome"));
        h.render().unwrap().save(out.join("search.png")).unwrap();
        press(&mut h, Modifiers::NONE, Key::Escape);

        let picture = image::RgbImage::from_fn(300, 90, |x, y| image::Rgb([(x * 255 / 300) as u8, (y * 255 / 90) as u8, 140]));
        picture.save(d.path().join("sky.png")).unwrap();
        fs::write(
            d.path().join("Show.md"),
            "---\ntags: [demo, reading]\nup: \"[[Welcome]]\"\n---\n# Reading view\n\nWith **bold**, *italic*, ==highlight==, `code`, a [[Welcome|link]], #tag and $e^{i\\pi} = -1$.\n\n\
             > [!tip] A callout\n> with a body\n\n> [!warning]- Folded\n> hidden\n\n1. one\n2. two\n   - [ ] open\n   - [x] done\n\n| Name | Value |\n|--|--:|\n| **a** | 1 |\n| b | [[Welcome]] |\n\n\
             ```rust\n// a comment\nfn main() { println!(\"hi {}\", 42); }\n```\n\n![[sky.png|200]]\n\n![[Projects/Engine]]\n",
        )
        .unwrap();
        app(&mut h).workspace.as_mut().unwrap().scan();
        until(&mut h, |w| w.index.find("Show.md").is_some() && w.index.find("sky.png").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("Show.md", None);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            h.run_steps(1);
        }
        h.render().unwrap().save(out.join("live.png")).unwrap();
        press(&mut h, Modifiers::COMMAND, Key::E);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            h.run_steps(1);
        }
        h.render().unwrap().save(out.join("reading.png")).unwrap();
        press(&mut h, Modifiers::COMMAND, Key::E);
        press(&mut h, Modifiers::COMMAND, Key::F);
        type_text(&mut h, "in");
        h.render().unwrap().save(out.join("find.png")).unwrap();
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::COMMAND, Key::E);
        press(&mut h, Modifiers::COMMAND, Key::Backslash);
        h.render().unwrap().save(out.join("split.png")).unwrap();
        press(&mut h, Modifiers::COMMAND, Key::Backslash);
        command(&mut h, "light dark");
        h.run_steps(3);
        h.render().unwrap().save(out.join("reading-light.png")).unwrap();
        fs::write(d.path().join("Plan.canvas"), canvas::tests::SAMPLE).unwrap();
        app(&mut h).workspace.as_mut().unwrap().open("Plan.canvas", None);
        for _ in 0..4 {
            click(&mut h, egui::pos2(500.0, 500.0), 1);
        }
        h.render().unwrap().save(out.join("canvas.png")).unwrap();
        books(&d);
        app(&mut h).workspace.as_mut().unwrap().scan();
        until(&mut h, |w| w.index.find("Shelf.base").is_some());
        app(&mut h).workspace.as_mut().unwrap().open("Shelf.base", None);
        h.run_steps(4);
        h.render().unwrap().save(out.join("base-table.png")).unwrap();
        for view in ["Covers", "Board"] {
            // These places are in pixels of the picture.
            let at = h.get_by_label(view).rect().center() / 1.5;
            click(&mut h, at, 1);
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(10));
                h.run_steps(1);
            }
            h.render().unwrap().save(out.join(format!("base-{view}.png"))).unwrap();
        }
        app(&mut h).workspace.as_mut().unwrap().open("Projects/Engine.md", None);
        press(&mut h, Modifiers::COMMAND, Key::E);
        h.run_steps(3);
        // The link in “Back to Welcome.”
        h.event(egui::Event::PointerMoved(egui::pos2(380.0, 126.0)));
        h.run_steps(90);
        h.render().unwrap().save(out.join("preview.png")).unwrap();
        app(&mut h).workspace.as_mut().unwrap().open("Uses.md", None);
        h.run_steps(6);
        h.render().unwrap().save(out.join("base-embedded.png")).unwrap();
        press(&mut h, Modifiers::COMMAND, Key::Comma);
        h.run_steps(3);
        h.render().unwrap().save(out.join("settings.png")).unwrap();
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::COMMAND, Key::G);
        h.run_steps(200);
        h.render().unwrap().save(out.join("graph.png")).unwrap();
    }

    /// A phone with its owner: what the app asked the system for ends up in the list.
    struct Handset {
        h: Test,
        say: std::sync::mpsc::Sender<Message>,
        asked: std::rc::Rc<std::cell::RefCell<Vec<Ask>>>,
        _home: tempfile::TempDir,
        /// Seconds from one frame to the next.
        pace: f64,
    }

    impl Handset {
        fn new(vault: Option<&Path>, scale: f32) -> Handset {
            let (say, inbox) = std::sync::mpsc::channel();
            let (asked, home, vault) = (std::rc::Rc::<std::cell::RefCell<Vec<Ask>>>::default(), tempfile::tempdir().unwrap(), vault.map(Path::to_owned));
            let (list, folder) = (asked.clone(), home.path().to_owned());
            let mut inbox = Some(inbox);
            let h = Harness::builder().with_step_dt(1.0 / 60.0).with_size([412.0, 892.0]).with_pixels_per_point(scale).wgpu().build_ui_state(
                move |ui, app: &mut Option<App>| match app {
                    Some(app) => app.show(ui),
                    None => {
                        let mut new = App::new(ui.ctx(), vault.clone(), Some(folder.join("settings/settings.json")));
                        let list = list.clone();
                        new.on_phone(ui.ctx(), Phone::new(folder.join("vaults"), inbox.take().unwrap(), move |a| list.borrow_mut().push(a)));
                        *app = Some(new);
                    }
                },
                None,
            );
            let mut p = Handset { h, say, asked, _home: home, pace: 1.0 / 60.0 };
            p.say.send(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false }).unwrap();
            p.frames(4);
            p
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                let mut raw = std::mem::take(self.h.input_mut());
                let ctx = self.h.ctx.clone();
                raw.time = Some(ctx.input(|i| i.time) + self.pace);
                if let Some(app) = self.h.state_mut().as_mut() {
                    eframe::App::raw_input_hook(app, &ctx, &mut raw);
                }
                *self.h.input_mut() = raw;
                self.h.step();
            }
        }

        fn loaded(&mut self) {
            for _ in 0..2000 {
                self.frames(1);
                if !workspace(&self.h).is_loading() {
                    return self.frames(3);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("timed out");
        }

        fn say(&mut self, message: Message) {
            self.say.send(message).unwrap();
            self.frames(4);
        }

        fn finger(&mut self, points: &[(f32, f32)]) {
            use egui::TouchPhase::*;
            for (i, (x, y)) in points.iter().enumerate() {
                let phase = if i == 0 { Start } else if i + 1 == points.len() { End } else { Move };
                self.say.send(Message::Touch(crate::touch::Touch { id: 1, phase, at: egui::pos2(*x, *y) })).unwrap();
                self.frames(1);
            }
            self.frames(12);
        }

        fn tap(&mut self, name: &str) {
            let at = self.h.get_all_by_label(name).next().unwrap_or_else(|| panic!("no {name}")).rect().center() / self.h.ctx.pixels_per_point();
            self.finger(&[(at.x, at.y), (at.x, at.y)]);
        }

        /// Next to the open sidebar.
        fn aside(&mut self, x: f32) {
            assert!(self.h.query_by_label("Close sidebar").is_some());
            self.finger(&[(x, 500.0), (x, 500.0)]);
            self.frames(20);
        }

        fn field(&self) -> Field {
            self.asked.borrow().iter().rev().find_map(|a| if let Ask::Field(f) = a { Some(f.clone()) } else { None }).expect("no field")
        }

        fn keyboard(&self) -> Option<bool> {
            self.asked.borrow().iter().rev().find_map(|a| if let Ask::Keyboard(k) = a { Some(*k) } else { None })
        }

        fn edit(&mut self, before: i32, after: i32, text: &str) {
            self.say(Message::Edit(Edit { before, after, text: text.into(), select: (0, 0) }));
        }

        fn text(&self) -> String {
            workspace(&self.h).tab().unwrap().text.clone()
        }
    }

    const TYPING: Message = Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 330.0, keyboard: true };
    const PLAN: &str = "---\ntags: [garden, spring]\ndue: 2026-12-30\n---\n\nSee [[Projects/Garden]], #garden and [web](https://example.com/a).\n\n- [ ] Order seeds\n\n| Bed | Plant |\n|---|---|\n| 1 | Tomato |\n| 2 | Bean |\n";

    impl Handset {
        fn with(files: &[(&str, &str)], open: &str) -> (Handset, tempfile::TempDir) {
            let v = vault();
            for (name, text) in files {
                fs::write(v.path().join(name), text).unwrap();
            }
            let mut p = Handset::new(Some(v.path()), 1.0);
            p.loaded();
            app(&mut p.h).workspace.as_mut().unwrap().open(open, None);
            p.frames(20);
            (p, v)
        }

        fn at(&mut self, x: f32, y: f32) {
            self.finger(&[(x, y), (x, y)]);
            self.frames(20);
        }

        fn hold(&mut self, x: f32, y: f32) {
            let touch = |phase| Message::Touch(crate::touch::Touch { id: 1, phase, at: egui::pos2(x, y) });
            self.say.send(touch(egui::TouchPhase::Start)).unwrap();
            self.frames(40);
            self.say.send(touch(egui::TouchPhase::End)).unwrap();
            self.frames(20);
        }

        fn run(&mut self, action: Action) {
            let ctx = self.h.ctx.clone();
            app(&mut self.h).apply(&ctx, action);
            self.frames(20);
        }

        /// Where a place in the open note is on the screen, if it is a line of text.
        fn place(&mut self, find: &str) -> egui::Pos2 {
            let (at, path) = { let t = workspace(&self.h).tab().unwrap(); (t.text.find(find).unwrap() + 1, t.path.clone()) };
            let app = app(&mut self.h);
            let (galley, id) = (app.editors[0].laid().unwrap(), egui::Id::new(("editor", &path)));
            let text = workspace(&self.h).tab().unwrap().text[..at].chars().count();
            let origin = self.h.ctx.read_response(id).unwrap().rect.min.to_vec2();
            galley.pos_from_cursor(egui::text::CCursor::new(text)).translate(origin).center()
        }
    }

    #[test]
    fn a_tap_follows_what_looks_like_a_link() {
        let new = || Handset::with(&[("Plan.md", PLAN)], "Plan.md");
        let (mut p, _v) = new();
        let at = p.place("Garden]]");
        p.at(at.x, at.y);
        assert_eq!((workspace(&p.h).tab().unwrap().path.as_str(), p.keyboard()), ("Projects/Garden.md", None));

        let (mut p, _v) = new();
        let at = p.place("web](");
        p.at(at.x, at.y);
        assert_eq!((p.asked.borrow().iter().filter(|a| **a == Ask::Open("https://example.com/a".into())).count(), p.keyboard()), (1, None));

        let (mut p, _v) = new();
        let at = p.place("garden and");
        p.at(at.x, at.y);
        assert!(app(&mut p.h).overlay.as_ref().is_some_and(|o| o.kind == OverlayKind::Tag("garden".into())));
        // Its notes are there to choose from, not to be searched.
        assert_eq!(p.keyboard(), None);

        // Next to them, it writes, and then they are text like the rest.
        let (mut p, _v) = new();
        let at = p.place("See");
        p.at(at.x, at.y);
        p.say(TYPING);
        assert_eq!(p.keyboard(), Some(true));
        let at = p.place("arden]]");
        p.at(at.x, at.y);
        assert_eq!(workspace(&p.h).tab().unwrap().path, "Plan.md");
        // Being in a link is no reason to suggest others, but writing in it is.
        assert!(p.h.query_by_label("Garden").is_none());
        p.edit(0, 0, "a");
        p.edit(-1, 0, "");
        assert!(p.h.query_by_label("Garden").is_some());
    }

    #[test]
    fn boxes_and_tables_are_easy_to_hit() {
        for (x, y) in [(-14.0, 0.0), (0.0, -10.0), (0.0, 10.0), (4.0, 0.0)] {
            let (mut p, _v) = Handset::with(&[("Plan.md", PLAN)], "Plan.md");
            let at = p.place("- [ ] Order");
            p.at(30.0 + x, at.y + y);
            assert!(p.text().contains("- [x] Order") && p.keyboard().is_none(), "{x} {y}");
        }
        let (mut p, _v) = Handset::with(&[("Plan.md", PLAN)], "Plan.md");
        // It takes the room of its first line, and this is the row in the middle.
        let at = p.place("| Bed") + egui::vec2(230.0, 0.0);
        p.at(at.x, at.y);
        let tab = workspace(&p.h).tab().unwrap();
        assert!(tab.text[..tab.cursor].ends_with("Tomato"), "{:?}", &tab.text[..tab.cursor]);
    }

    #[test]
    fn the_keyboard_can_be_closed_and_stays_closed() {
        for n in 0..3 {
            let (mut p, _v) = Handset::with(&[], "Welcome.md");
            p.run(match n {
                0 => Action::Overlay(OverlayKind::Switcher),
                1 => Action::Dialog(Dialog::Rename { from: "Welcome.md".into(), to: "Welcome.md".into(), started: false }),
                _ => Action::Dialog(Dialog::Capture { text: "x".into(), task: false }),
            });
            p.say(TYPING);
            assert_eq!(p.keyboard(), Some(true));
            if n == 2 {
                // That is no reason to close it.
                p.tap("As a task");
                p.frames(40);
                assert_eq!(p.keyboard(), Some(true));
            }
            p.tap("Done");
            p.frames(60);
            assert_eq!(p.keyboard(), Some(false), "{n}");
            p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false });
            p.frames(60);
            assert_eq!(p.keyboard(), Some(false), "{n}");
        }
        // A list that leads to another one writes there as well.
        let (mut p, _v) = Handset::with(&[], "Welcome.md");
        p.run(Action::Overlay(OverlayKind::Palette));
        p.say(TYPING);
        p.tap("Open quick switcher ");
        p.frames(40);
        p.edit(0, 0, "Gard");
        assert!(app(&mut p.h).overlay.as_ref().is_some_and(|o| o.kind == OverlayKind::Switcher && o.query == "Gard"));
    }

    #[test]
    fn everything_fits_next_to_the_keyboard() {
        let many: Vec<(String, String)> = (0..20).map(|i| (format!("Number {i}.md"), "x\n".into())).collect();
        let many: Vec<(&str, &str)> = many.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let (mut p, _v) = Handset::with(&many, "Welcome.md");
        let seen = |p: &Handset, name: &str| {
            let all = egui::Rect::from_min_max(egui::pos2(0.0, 28.0), egui::pos2(412.0, 892.0 - 330.0 - phone::PASTE));
            let rect = p.h.get_all_by_label(name).next().unwrap_or_else(|| panic!("no {name}")).rect();
            assert!(all.contains_rect(rect), "{name}: {rect:?}");
        };
        p.run(Action::Run(Command::Replace));
        p.say(TYPING);
        p.edit(0, 0, "e");
        for name in ["Previous", "Next", "Close", "Replace", "All"] {
            seen(&p, name);
        }
        p.tap("Close");
        assert!(!app(&mut p.h).find.shown);
        // A name that others contain can be used too.
        p.run(Action::Overlay(OverlayKind::Switcher));
        p.say(TYPING);
        p.edit(0, 0, "Number");
        seen(&p, "Create “Number”");
        p.tap("Create “Number”");
        assert_eq!(workspace(&p.h).tab().unwrap().path, "Number.md");
    }

    #[test]
    fn cards_can_be_changed_with_a_finger() {
        let board = r#"{"nodes":[{"id":"a","type":"text","text":"Hello","x":0,"y":0,"width":240,"height":160}],"edges":[]}"#;
        let (mut p, _v) = Handset::with(&[("Board.canvas", board)], "Board.canvas");
        let nodes = |p: &Handset| serde_json::from_str::<serde_json::Value>(&p.text()).unwrap()["nodes"].as_array().unwrap().clone();
        let middle = egui::pos2(206.0, 460.0);
        // Dragging moves it.
        p.finger(&[(middle.x, middle.y), (middle.x, middle.y + 20.0), (middle.x, middle.y + 60.0), (middle.x, middle.y + 60.0)]);
        assert_eq!((nodes(&p)[0]["x"].as_f64(), nodes(&p)[0]["y"].as_f64()), (Some(0.0), Some(60.0)));
        p.hold(middle.x, middle.y + 60.0);
        assert!(p.h.query_by_label("Red").is_some());
        // Going back closes only the menu.
        p.say(Message::Back);
        assert!(p.h.query_by_label("Red").is_none() && !p.asked.borrow().contains(&Ask::Leave));
        p.hold(middle.x, middle.y + 60.0);
        p.tap("Red");
        assert_eq!(nodes(&p)[0]["color"], "1");
        p.hold(middle.x, middle.y + 60.0);
        p.tap("Delete");
        assert!(nodes(&p).is_empty());
        // A new one is written where the keyboard does not cover it.
        p.hold(200.0, 700.0);
        p.tap("Add card");
        p.say(TYPING);
        p.edit(0, 0, "New");
        assert_eq!(nodes(&p)[0]["text"], "New");
        let field = p.h.ctx.memory(|m| m.focused()).unwrap();
        assert!(p.h.ctx.read_response(field).unwrap().rect.bottom() < 892.0 - 330.0 - phone::PASTE);
    }

    #[test]
    fn properties_can_be_changed_with_a_finger() {
        let (mut p, _v) = Handset::with(&[("Plan.md", PLAN)], "Plan.md");
        app(&mut p.h).phone.as_mut().unwrap().drawer = Some(phone::Drawer::Right);
        p.frames(20);
        p.tap("Remove garden");
        p.tap("Property due");
        p.tap("Remove “due”");
        assert!(p.text().starts_with("---\ntags:\n  - spring\n---\n"), "{}", p.text());
        p.tap("Add property");
        p.say(TYPING);
        p.edit(0, 0, "owner");
        p.say(Message::Key(Key::Enter, Modifiers::NONE));
        p.edit(0, 0, "me");
        p.tap("Done");
        p.frames(30);
        assert!(p.text().contains("\nowner: me\n---\n"), "{}", p.text());
    }

    #[test]
    fn a_keyboard_can_correct_a_word_when_something_is_pressed() {
        // iPhones do that at the first touch, or when the keyboard goes away.
        for variant in 0..7usize {
            let v = vault();
            let mut p = Handset::new(Some(v.path()), 1.0);
            p.loaded();
            p.say(Message::Link("ape://new".into()));
            p.frames(30);
            assert_eq!(p.keyboard(), Some(true));
            p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 335.0, keyboard: true });
            p.edit(0, 0, "\n");
            p.frames(5);
            p.edit(0, 0, "Third");
            p.frames(60);
            let at = p.h.get_by_label("Files and more").rect().center();
            use egui::TouchPhase::*;
            let touch = |phase| Message::Touch(crate::touch::Touch { id: 1, phase, at });
            let edit = || Message::Edit(Edit { before: -5, after: -4, text: "t".into(), select: (4, 4) });
            // Each with the frames after it.
            let steps = match variant {
                0 => [(edit(), 0), (touch(Start), 0), (touch(End), 0)],
                1 => [(touch(Start), 0), (edit(), 0), (touch(End), 0)],
                2 => [(touch(Start), 1), (edit(), 2), (touch(End), 0)],
                3 => [(touch(Start), 4), (edit(), 0), (touch(End), 0)],
                4 => [(touch(Start), 4), (touch(End), 30), (edit(), 0)],
                // It was not held when the frames are what takes long.
                5 => [(touch(Start), 4), (edit(), 0), (touch(End), 0)],
                _ => [(touch(Start), 1), (edit(), 0), (touch(End), 0)],
            };
            p.pace = [1.0 / 60.0, 0.1, 0.3][variant.saturating_sub(4)];
            for (message, frames) in steps {
                p.say.send(message).unwrap();
                p.frames(frames);
            }
            p.frames(40);
            p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false });
            p.frames(60);
            assert!(p.h.query_by_label("Close sidebar").is_some(), "{variant}");
            assert_eq!(p.keyboard(), Some(false));
            assert_eq!(p.text(), if variant == 4 { "Third" } else { "third" });
        }
    }

    #[test]
    fn suggestions_can_be_pressed() {
        let v = vault();
        fs::write(v.path().join("Tagged.md"), "#garden/herbs\n\n# Basil\n\n# Mint\n").unwrap();
        let start = "[[Tagged#Basil]]\n";
        fs::write(v.path().join("Write.md"), start).unwrap();
        // With a mouse.
        let mut h = super::tests::start(v.path());
        app(&mut h).workspace.as_mut().unwrap().open("Write.md", None);
        app(&mut h).focus_editor = true;
        app(&mut h).workspace.as_mut().unwrap().tabs[0].jump = Some(start.len());
        h.run_steps(3);
        type_text(&mut h, "[[Gard");
        h.run_steps(3);
        h.get_by_label("Garden").click();
        h.run_steps(3);
        assert_eq!(workspace(&h).tab().unwrap().text, format!("{start}[[Garden]]"));
        type_text(&mut h, "!");
        h.run_steps(3);
        assert_eq!(workspace(&h).tab().unwrap().text, format!("{start}[[Garden]]!"), "it goes on");
        app(&mut h).workspace.as_mut().unwrap().save_all();

        // With a finger.
        for (typed, name, whole) in [("[[Gard", "Garden", "[[Garden]]"), ("#gar", "garden/herbs", "#garden/herbs"), ("[[Tagged#Mi", "Mint", "[[Tagged#Mint]]")] {
            fs::write(v.path().join("Write.md"), start).unwrap();
            let mut p = Handset::new(Some(v.path()), 1.0);
            p.loaded();
            app(&mut p.h).workspace.as_mut().unwrap().open("Write.md", None);
            p.frames(5);
            p.finger(&[(200.0, 400.0), (200.0, 400.0)]);
            p.frames(5);
            p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 335.0, keyboard: true });
            for letter in typed.chars() {
                p.edit(0, 0, &letter.to_string());
            }
            p.frames(5);
            p.tap(name);
            p.frames(40);
            assert_eq!(p.text(), format!("{start}{whole}"));
            assert_eq!(p.keyboard(), Some(true), "the keyboard stays");
            p.edit(0, 0, "!");
            p.frames(4);
            assert_eq!(p.text(), format!("{start}{whole}!"));
        }
    }

    #[test]
    fn notes_are_written_on_a_phone() {
        let v = vault();
        let long: String = (0..400).map(|i| format!("Line {i} of a long note\n\n")).collect();
        fs::write(v.path().join("Long.md"), &long).unwrap();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        // From the sidebar, which goes away again.
        p.tap("Files and more");
        p.frames(15);
        p.tap("Long");
        p.frames(15);
        assert_eq!(workspace(&p.h).tab().unwrap().path, "Long.md");
        assert!(p.h.query_by_label("Close sidebar").is_none());
        // Nobody asked to write yet.
        assert_eq!(p.keyboard(), None);

        // Scrolling, even over text that is being edited.
        let top = |p: &Handset| p.h.get_by_role(egui::accesskit::Role::MultilineTextInput).rect().top();
        let before = top(&p);
        p.finger(&[(200.0, 600.0), (200.0, 560.0), (200.0, 500.0), (200.0, 420.0), (200.0, 420.0)]);
        assert!(top(&p) < before - 150.0, "{} {before}", top(&p));
        p.finger(&[(200.0, 400.0), (200.0, 400.0)]);
        p.finger(&[(120.0, 400.0), (120.0, 400.0)]);
        assert_eq!(p.keyboard(), Some(true));
        let before = top(&p);
        p.finger(&[(200.0, 600.0), (200.0, 560.0), (200.0, 500.0), (200.0, 420.0), (200.0, 420.0)]);
        assert!(top(&p) < before - 150.0);
        assert!(workspace(&p.h).tab().unwrap().selection.is_empty());

        // The keyboard knows the text around the cursor, and edits are made there.
        let field = p.field();
        assert!(field.lines && !field.secret && field.from == field.to && field.text.len() < long.len() / 2);
        let at = workspace(&p.h).tab().unwrap().cursor;
        p.edit(0, 0, "Hél");
        p.edit(-3, 0, "Hello 🌱");
        assert_eq!(&p.text()[at..at + "Hello 🌱".len()], "Hello 🌱");
        let now = p.field();
        assert_eq!((now.edits, now.from), (field.edits + 2, field.from + 8));
        assert!(now.text[..].contains("Hello 🌱"));
        p.edit(-1, 0, "");
        assert_eq!(&p.text()[at..at + 6], "Hello ");
        assert!(!p.text().contains('🌱'));

        // Below a short text is its end.
        let v2 = vault();
        fs::write(v2.path().join("Short.md"), "Milk\nEggs").unwrap();
        let mut q = Handset::new(Some(v2.path()), 1.0);
        q.loaded();
        q.tap("Files and more");
        q.frames(15);
        q.tap("Short");
        q.frames(15);
        q.finger(&[(200.0, 700.0), (200.0, 700.0)]);
        assert_eq!((q.keyboard(), q.field().from), (Some(true), 9));
        q.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 320.0, keyboard: true });
        // A touch that was meant for the keyboard.
        q.finger(&[(200.0, 800.0), (200.0, 800.0)]);
        assert_eq!(q.keyboard(), Some(true));
        q.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false });
        q.frames(30);
        q.finger(&[(24.0, 106.0), (24.0, 106.0)]);
        assert_eq!((q.keyboard(), q.field().from), (Some(true), 0));

        // The line stays visible above the keyboard, also when that comes up.
        // It still glides from before, and a tap would only stop it.
        p.frames(150);
        p.finger(&[(120.0, 780.0), (120.0, 780.0)]);
        let cursor = |p: &Handset| {
            let (tab, text) = (workspace(&p.h).tab().unwrap(), p.h.get_by_role(egui::accesskit::Role::MultilineTextInput).rect());
            text.top() + text.height() * tab.text[..tab.cursor].matches('\n').count() as f32 / tab.text.matches('\n').count() as f32
        };
        assert!((600.0..900.0).contains(&cursor(&p)), "{}", cursor(&p));
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 420.0, keyboard: true });
        p.frames(40);
        assert!((100.0..892.0 - 420.0).contains(&cursor(&p)), "{}", cursor(&p));

        // Closing the keyboard means to go on reading.
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 320.0, keyboard: true });
        assert!(p.h.query_by_label("Checkbox").is_some());
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false });
        p.frames(3);
        // It could still come back.
        assert!(p.h.query_by_label("Checkbox").is_some());
        p.frames(30);
        assert!(p.h.query_by_label("Checkbox").is_none() && p.h.query_by_label("New note").is_some());
        // It is saved when the app is left.
        p.say(Message::Pause);
        assert!(fs::read_to_string(v.path().join("Long.md")).unwrap().contains("Hello "));
    }

    /// Android can end the app right after that, and draws nothing anymore.
    #[test]
    fn the_last_letters_are_saved_when_the_app_is_left() {
        let (mut p, v) = Handset::with(&[("Now.md", "")], "Now.md");
        let saved = || fs::read_to_string(v.path().join("Now.md")).unwrap();
        p.at(200.0, 300.0);
        for letter in ["z", "e", "b", "r", "a"] {
            p.say.send(Message::Edit(Edit { text: letter.into(), ..Default::default() })).unwrap();
        }
        p.say.send(Message::Pause).unwrap();
        p.frames(1);
        assert!(app(&mut p.h).is_leaving(), "{:?}", p.text());
        for _ in 0..20 {
            if !app(&mut p.h).is_leaving() {
                break;
            }
            p.frames(1);
        }
        assert!(!app(&mut p.h).is_leaving());
        assert_eq!((p.text().as_str(), saved().as_str()), ("zebra", "zebra"));

        // With nothing to write into, there is nothing to wait for.
        p.h.ctx.memory_mut(|m| m.stop_text_input());
        p.say.send(Message::Edit(Edit { text: "x".into(), ..Default::default() })).unwrap();
        p.say.send(Message::Pause).unwrap();
        p.frames(2);
        assert!(!app(&mut p.h).is_leaving());
    }

    /// As on an old phone that is busy with something else.
    #[test]
    fn the_keyboard_stays_when_frames_are_slow() {
        let v = vault();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        p.tap("New note");
        p.frames(20);
        p.edit(0, 0, "\n");
        p.frames(5);
        p.pace = 0.4;
        p.edit(0, 0, "Hello");
        for letter in ["\n", "a", "b"] {
            p.say.send(Message::Edit(Edit { before: 0, after: 0, text: letter.into(), select: (0, 0) })).unwrap();
        }
        p.tap("Checkbox");
        assert_eq!(p.text(), "Hello\n- [ ] ab");
        for name in ["Indent", "Bold", "Undo", "Link"] {
            p.tap(name);
        }
        assert_eq!(p.keyboard(), Some(true));
        assert!(!p.asked.borrow().contains(&Ask::Keyboard(false)));
        let now = p.text();
        p.edit(0, 0, "z");
        assert_eq!(p.text().len(), now.len() + 1);
    }

    #[test]
    fn nothing_is_lost_while_a_note_gets_its_name() {
        let v = vault();
        for pace in [1.0 / 60.0, 0.4] {
            let mut p = Handset::new(Some(v.path()), 1.0);
            p.loaded();
            p.tap("New note");
            p.frames(20);
            p.pace = pace;
            let name = if pace < 0.1 { "Trip" } else { "Tour" };
            for t in [name, "\n", "a", "b", "\n", "c"] {
                p.say.send(Message::Edit(Edit { before: 0, after: 0, text: t.into(), select: (0, 0) })).unwrap();
            }
            p.frames(30);
            assert_eq!((workspace(&p.h).tab().unwrap().path.clone(), p.text().as_str()), (format!("{name}.md"), "ab\nc"));
            assert!(!p.asked.borrow().contains(&Ask::Keyboard(false)));
        }
        // Leaving the app counts as being done as well.
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        p.tap("New note");
        p.frames(20);
        p.edit(0, 0, "Left");
        p.say(Message::Pause);
        p.frames(10);
        assert!(v.path().join("Left.md").exists());
    }

    #[test]
    fn shared_text_is_not_thrown_away_by_a_tap() {
        let (mut p, v) = Handset::with(&[], "Welcome.md");
        p.say(Message::Share("one\ntwo".into()));
        p.say(TYPING);
        p.at(200.0, 60.0);
        assert!(app(&mut p.h).dialog.is_some());
        p.tap("Add");
        p.frames(20);
        let today = ZonedDateTime::now().date();
        assert_eq!(fs::read_to_string(v.path().join(format!("{today}.md"))).unwrap(), "- one\n  two\n");
    }

    #[test]
    fn backspace_on_a_phone_takes_the_whole_box() {
        let (mut p, _v) = Handset::with(&[("A.md", "- [ ] milk")], "A.md");
        let at = p.place("milk");
        p.at(at.x, at.y);
        p.say(TYPING);
        p.run(Action::Run(Command::ToggleTask));
        let end = p.text().len();
        app(&mut p.h).workspace.as_mut().unwrap().tabs[0].select = Some(end..end);
        p.frames(4);
        p.edit(0, 0, "\n");
        assert_eq!(p.text(), "- [x] milk\n- [ ] ");
        p.edit(-1, 0, "");
        assert_eq!(p.text(), "- [x] milk\n");
        // And letters one by one, as always.
        p.edit(-1, 0, "");
        p.edit(-1, 0, "");
        assert_eq!(p.text(), "- [x] mil");
    }

    #[test]
    fn lists_go_on_and_buttons_work_above_the_keyboard() {
        let v = vault();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        p.tap("New note");
        p.frames(20);
        p.edit(0, 0, "\n");
        p.frames(5);
        assert_eq!((p.keyboard(), p.text().as_str()), (Some(true), ""));
        p.edit(0, 0, "- [ ] milk");
        p.edit(0, 0, "\n");
        p.edit(0, 0, "bread");
        assert_eq!(p.text(), "- [ ] milk\n- [ ] bread");
        p.tap("Indent");
        assert_eq!(p.text(), "- [ ] milk\n\t- [ ] bread");
        p.tap("Undo");
        p.tap("Undo");
        assert!(!p.text().contains('\t'), "{:?}", p.text());
        p.tap("Redo");
        // The keyboard stayed all the time.
        assert!(!p.asked.borrow().contains(&Ask::Keyboard(false)));
        p.tap("Paste");
        assert_eq!(p.asked.borrow().iter().filter(|a| **a == Ask::Paste).count(), 1);
        p.say(Message::Paste(" and\nmore".into()));
        assert!(p.text().ends_with(" and\nmore"), "{:?}", p.text());
        // Several edits that come at once are made one after the other.
        for word in ["\n", "one ", "two ", "three"] {
            p.say.send(Message::Edit(Edit { text: word.into(), ..Default::default() })).unwrap();
        }
        p.frames(10);
        assert!(p.text().ends_with("one two three"), "{:?}", p.text());
        p.tap("Hide keyboard");
        p.frames(20);
        assert_eq!(p.keyboard(), Some(false));

        // Holding a word selects it, and it can be copied.
        let at = p.h.get_by_role(egui::accesskit::Role::MultilineTextInput).rect().left_top() + egui::vec2(50.0, 14.0);
        p.finger(&[(at.x, at.y), (at.x, at.y)]);
        p.say.send(Message::Touch(crate::touch::Touch { id: 2, phase: egui::TouchPhase::Start, at })).unwrap();
        p.frames(40);
        p.say.send(Message::Touch(crate::touch::Touch { id: 2, phase: egui::TouchPhase::End, at })).unwrap();
        p.frames(5);
        assert!(!workspace(&p.h).tab().unwrap().selection.is_empty());
        p.tap("Copy");
        assert!(p.asked.borrow().iter().any(|a| matches!(a, Ask::Copy(t) if !t.is_empty())), "{:?}", p.asked.borrow());
    }

    #[test]
    fn a_new_phone_is_set_up_with_a_code() {
        let (bucket, endpoint) = ape_sync::fake::Bucket::start();
        let v = vault();
        let config = ape_sync::Config { endpoint, bucket: "notes".into(), folder: "Garden notes".into(), key: "key".into(), secret: "secret".into(), password: "pass".into(), ..Default::default() };
        let state = tempfile::tempdir().unwrap();
        ape_sync::run(&ape_sync::Run { config: &config, root: v.path(), state: state.path(), delete_many: false, progress: &|_, _| {}, stop: &Default::default() }).unwrap();
        let mut p = Handset::new(None, 1.0);
        assert!(p.h.query_by_label("Create a vault").is_some());
        p.say(Message::Link(config.link()));
        p.loaded();
        assert!(p.h.state().as_ref().unwrap().place.is_none(), "nothing happens without a confirmation");
        let ready = |p: &Handset| !egui_kittest::kittest::NodeT::accesskit_node(&p.h.get_by_label("Save and sync")).is_disabled();
        assert!(!ready(&p), "nothing may be sent without the password");
        let at = p.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Encryption password").rect().center();
        p.finger(&[(at.x, at.y), (at.x, at.y)]);
        p.edit(0, 0, "pass");
        // The keyboard sees dots, and does not learn them.
        let field = p.field();
        assert!(field.secret && field.text.chars().count() == 4 && !field.text.contains('p'), "{field:?}");
        assert!(ready(&p));
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false });
        // A field further down is not covered by the keyboard.
        let secret = |p: &Handset| p.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Secret access key").rect();
        p.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Secret access key").scroll_to_me();
        p.frames(30);
        let at = secret(&p).center();
        assert!(at.y > 500.0, "{at}");
        p.finger(&[(at.x, at.y), (at.x, at.y)]);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 420.0, keyboard: true });
        p.frames(40);
        assert!(secret(&p).bottom() < 892.0 - 420.0 && secret(&p).top() > 100.0, "{}", secret(&p));
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 28.0, bottom: 20.0, keyboard: false });
        p.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Encryption password").scroll_to_me();
        p.frames(30);
        let at = p.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Encryption password").rect().center();
        p.finger(&[(at.x, at.y), (at.x, at.y)]);
        assert!(app(&mut p.h).sync.last.is_none() && app(&mut p.h).place.is_none());
        p.say(Message::Key(egui::Key::Enter, egui::Modifiers::NONE));
        for _ in 0..500 {
            p.frames(1);
            if app(&mut p.h).sync.last.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app(&mut p.h).sync.last.clone().unwrap().unwrap(), "Synced: 3 files received");
        let root = workspace(&p.h).root.clone();
        assert!(root.ends_with("vaults/Garden notes") && root.join("Projects/Garden.md").is_file());

        // What another app shares goes into today's note, and is sent when the app is left.
        p.say(Message::Back);
        p.say(Message::Share("https://example.org/article".into()));
        p.tap("Add");
        let count = bucket.keys().len();
        p.say(Message::Pause);
        for _ in 0..400 {
            p.frames(1);
            if bucket.keys().len() > count {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(bucket.keys().len() > count);
        // Back goes to the note before, and then out of the app.
        for _ in 0..4 {
            p.say(Message::Back);
        }
        assert!(p.asked.borrow().contains(&Ask::Leave));
    }

    #[test]
    fn fingers_reach_the_sides_and_menus() {
        let v = vault();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        p.say(Message::Link("ape://today".into()));
        assert!(workspace(&p.h).tab().is_some());
        p.finger(&[(100.0, 500.0), (160.0, 502.0), (260.0, 505.0), (260.0, 505.0)]);
        p.frames(15);
        assert!(p.h.query_by_label("Welcome").is_some());
        // Holding a file opens its menu.
        let at = p.h.get_by_label("Welcome").rect().center();
        p.say.send(Message::Touch(crate::touch::Touch { id: 1, phase: egui::TouchPhase::Start, at })).unwrap();
        p.frames(40);
        p.say.send(Message::Touch(crate::touch::Touch { id: 1, phase: egui::TouchPhase::End, at })).unwrap();
        p.frames(5);
        assert!(p.h.query_by_label("Rename or move…").is_some());
        assert_eq!(p.asked.borrow().iter().filter(|a| **a == Ask::Held).count(), 1);
        // Back leads to the list again, and then to the note.
        p.say(Message::Back);
        p.frames(30);
        assert!(p.h.query_by_label("Close menu").is_none() && p.h.query_by_label("Close sidebar").is_some());
        p.say(Message::Back);
        p.frames(20);
        assert!(p.h.query_by_label("Close sidebar").is_none());
        p.finger(&[(300.0, 500.0), (240.0, 502.0), (140.0, 505.0), (140.0, 505.0)]);
        p.frames(15);
        assert!(p.h.query_by_label("Backlinks").is_some());
        p.aside(20.0);
        assert!(p.h.query_by_label("Backlinks").is_none());
        // Things that need a computer are not offered.
        p.tap("All commands");
        assert!(p.h.query_all_by_label_contains("PDF").next().is_none());
    }

    #[test]
    fn sheets_come_up_from_below() {
        let v = vault();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        for name in ["Projects/Garden.md", "Welcome.md"] {
            app(&mut p.h).workspace.as_mut().unwrap().open(name, None);
        }
        p.frames(3);
        let up = |p: &Handset| p.h.query_by_label("Close menu").is_some();
        // The whole of it can be reached: it is as high as what is in it.
        p.tap("More");
        p.frames(30);
        assert!(up(&p));
        let bottom = p.h.get_by_label("Move to trash…").rect().bottom();
        assert!(bottom > 700.0 && bottom < 892.0, "{bottom}");
        // It is pulled down, and a short pull leaves it.
        let top = p.h.get_by_label("Find").rect().top() - 50.0;
        p.finger(&[(206.0, top), (206.0, top + 20.0), (206.0, top + 40.0), (206.0, top + 40.0)]);
        p.frames(30);
        assert!(up(&p));
        p.finger(&[(206.0, top), (206.0, top + 60.0), (206.0, top + 160.0), (206.0, top + 160.0)]);
        p.frames(30);
        assert!(!up(&p));
        // By its title too.
        p.tap("More");
        p.frames(30);
        let title = p.h.get_by_label("Find").rect().top() - 25.0;
        p.finger(&[(206.0, title), (206.0, title + 60.0), (206.0, title + 160.0), (206.0, title + 160.0)]);
        p.frames(30);
        assert!(!up(&p));
        // Notes are changed and closed.
        let count = workspace(&p.h).tabs.len();
        p.tap("Open notes");
        p.frames(30);
        p.tap("Garden");
        p.frames(30);
        assert!(!up(&p));
        assert_eq!(workspace(&p.h).tab().unwrap().path, "Projects/Garden.md");
        p.tap("Open notes");
        p.frames(30);
        p.tap("Close Garden");
        p.frames(10);
        assert_eq!(workspace(&p.h).tabs.len(), count - 1);
        assert!(up(&p), "others may be closed too");
        p.say(Message::Back);
        p.frames(30);
        assert!(!up(&p));
        // Next to it is as good as Back.
        p.tap("More");
        p.frames(30);
        p.finger(&[(206.0, 40.0), (206.0, 40.0)]);
        p.frames(30);
        assert!(!up(&p));
        // The sidebar goes with the finger, and back if it was not far.
        p.finger(&[(100.0, 500.0), (125.0, 500.0), (150.0, 500.0), (110.0, 500.0), (110.0, 500.0)]);
        p.frames(30);
        assert!(p.h.query_by_label("Close sidebar").is_none());
    }

    #[test]
    fn nothing_lights_up_below_a_finger_that_scrolls() {
        fn lit(p: &Handset) -> usize {
            let hover = theme::now(&p.h.ctx).hover;
            let wide = |s: &egui::epaint::ClippedShape| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == hover && r.rect.width() > 150.0);
            p.h.output().shapes.iter().filter(|s| wide(s)).count()
        }
        let v = vault();
        for i in 0..60 {
            fs::write(v.path().join(format!("File {i:02}.md")), "").unwrap();
        }
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        p.tap("Files and more");
        p.frames(20);
        let touch = |p: &mut Handset, phase, y: f32| {
            p.say.send(Message::Touch(crate::touch::Touch { id: 1, phase, at: egui::pos2(150.0, y) })).unwrap();
            p.frames(1);
        };
        assert_eq!(lit(&p), 0);
        touch(&mut p, egui::TouchPhase::Start, 600.0);
        p.frames(8);
        assert_eq!(lit(&p), 1, "a finger that rests");
        let before = p.h.get_by_label("File 05").rect().top();
        for i in 1..15 {
            touch(&mut p, egui::TouchPhase::Move, 600.0 - 20.0 * i as f32);
            assert_eq!(lit(&p), 0, "while scrolling");
        }
        assert!(p.h.query_by_label("File 05").is_none_or(|f| f.rect().top() < before - 100.0));
        touch(&mut p, egui::TouchPhase::End, 320.0);
        for _ in 0..60 {
            p.frames(1);
            assert_eq!(lit(&p), 0, "while it rolls on");
        }
    }

    /// A vault that came through a bucket of LiveSync, which leaves out what is in `.obsidian`.
    fn vault_without_settings() -> tempfile::TempDir {
        let v = vault();
        for (path, text) in [("Daily/2026-01-02.md", "old"), ("Daily/2026-01-03.md", "old"), ("Templates/Daily note.md", "# {{title}}\n\n## Plan\n"), ("2026-01-04.md", "in the wrong place")] {
            fs::create_dir_all(v.path().join(path).parent().unwrap()).unwrap();
            fs::write(v.path().join(path), text).unwrap();
        }
        v
    }

    #[test]
    fn a_phone_asks_once_where_daily_notes_go() {
        let v = vault_without_settings();
        let day = ZonedDateTime::now().strftime("%Y-%m-%d").to_string();
        let mut p = Handset::new(Some(v.path()), 1.0);
        // Before the notes were read, such as from the icon of the app.
        p.say(Message::Link("ape://today".into()));
        p.loaded();
        p.frames(5);
        assert!(!v.path().join(format!("{day}.md")).exists());
        assert!(p.h.query_by_label("Where do daily notes go?").is_some());
        p.tap("Open the note");
        p.frames(5);
        let tab = workspace(&p.h).tab().unwrap();
        assert_eq!((tab.path.clone(), tab.text.clone()), (format!("Daily/{day}.md"), format!("# {day}\n\n## Plan\n")));
        let kept: serde_json::Value = serde_json::from_slice(&fs::read(v.path().join(".obsidian/daily-notes.json")).unwrap()).unwrap();
        assert_eq!(kept, serde_json::json!({"folder": "Daily", "template": "Templates/Daily note"}));
        app(&mut p.h).workspace.as_mut().unwrap().open("Welcome.md", None);
        p.frames(3);
        p.tap("Today's note");
        p.frames(5);
        assert!(p.h.query_by_label("Where do daily notes go?").is_none());
        assert_eq!(workspace(&p.h).tab().unwrap().path, format!("Daily/{day}.md"));
    }

    #[test]
    fn what_is_shared_waits_for_the_answer() {
        let v = vault_without_settings();
        let day = ZonedDateTime::now().strftime("%Y-%m-%d").to_string();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        p.say(Message::Share("milk".into()));
        p.frames(5);
        p.tap("Add");
        p.frames(5);
        assert!(p.h.query_by_label("Where do daily notes go?").is_some());
        p.tap("Add");
        p.frames(5);
        assert_eq!(fs::read_to_string(v.path().join(format!("Daily/{day}.md"))).unwrap(), format!("# {day}\n\n## Plan\n- milk\n"));
        assert!(app(&mut p.h).dialog.is_none());
    }

    #[test]
    fn the_settings_say_where_daily_notes_go() {
        let v = vault_without_settings();
        fs::create_dir_all(v.path().join(".obsidian")).unwrap();
        let file = v.path().join(".obsidian/daily-notes.json");
        fs::write(&file, r#"{"autorun":true,"folder":"Old"}"#).unwrap();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        app(&mut p.h).dialog = Some(Dialog::Settings { page: Page::Daily, filter: String::new(), capture: None });
        p.frames(5);
        p.tap("Template for daily notes");
        p.frames(5);
        // What fits is offered, and taken with a finger.
        p.tap("Templates/Daily note");
        p.frames(5);
        let kept: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(kept, serde_json::json!({"autorun": true, "folder": "Old", "template": "Templates/Daily note"}));
        // A damaged file is not replaced.
        fs::write(&file, "{").unwrap();
        p.frames(5);
        app(&mut p.h).workspace.as_mut().unwrap().set_daily(&Daily::default());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{");
    }

    #[test]
    fn the_bar_of_a_phone_only_says_what_the_page_does_not() {
        let v = vault();
        fs::write(v.path().join("Shelf.base"), "views:\n  - type: table\n    name: All\n").unwrap();
        let mut p = Handset::new(Some(v.path()), 1.0);
        p.loaded();
        for (path, bar, page) in [("Projects/Garden.md", false, true), ("Welcome.md", false, false), ("Shelf.base", true, false)] {
            app(&mut p.h).workspace.as_mut().unwrap().open(path, None);
            p.frames(4);
            let name = path.rsplit('/').next().unwrap().split('.').next().unwrap();
            assert_eq!(p.h.query_by_label(&format!("Go to another note than {name}")).is_some(), bar, "{path}");
            assert_eq!(p.h.query_by_label(&format!("Name of {name}")).is_some(), page, "{path}");
        }
    }

    #[test]
    #[ignore = "writes pictures to APE_SHOTS"]
    fn screenshots_of_a_phone() {
        let out = PathBuf::from(std::env::var_os("APE_SHOTS").expect("set APE_SHOTS"));
        let v = vault();
        fs::write(v.path().join("Garden plan.md"), "# Garden plan\n\nWhat to do in **spring**, with links to [[Projects/Garden]] and #outside.\n\n- [ ] Order seeds 📅 2026-12-28\n- [x] Clean the shed\n- Beds\n  - tomatoes\n  - beans\n\n> Plant after the last frost.\n\n| Bed | Plant | Row |\n|---|---|---|\n| 1 | Tomato | 3 |\n| 2 | Bean | 5 |\n\n## Notes\n\nThe soil needs `compost` first.\n").unwrap();
        let mut p = Handset::new(None, 2.0);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, keyboard: false });
        p.say(Message::Dark(false));
        let shot = |p: &mut Handset, name: &str| p.h.render().unwrap().save(out.join(format!("phone-{name}.png"))).unwrap();
        shot(&mut p, "welcome");
        let mut p = Handset::new(Some(v.path()), 2.0);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, keyboard: false });
        p.say(Message::Dark(false));
        p.loaded();
        app(&mut p.h).workspace.as_mut().unwrap().open("Garden plan.md", None);
        p.frames(5);
        shot(&mut p, "note");
        p.tap("Files and more");
        p.frames(20);
        shot(&mut p, "files");
        let ctx = p.h.ctx.clone();
        app(&mut p.h).apply(&ctx, Action::Sheet(Sheet::File { path: "Projects".into(), folder: true }));
        p.frames(30);
        shot(&mut p, "hold");
        p.say(Message::Back);
        p.frames(30);
        p.aside(400.0);
        p.finger(&[(200.0, 170.0), (200.0, 170.0)]);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 320.0, keyboard: true });
        p.edit(0, 0, " [[Gar");
        p.frames(5);
        shot(&mut p, "typing");
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, keyboard: false });
        p.say(Message::Dark(true));
        p.frames(30);
        p.tap("Go to note");
        shot(&mut p, "switcher");
        p.say(Message::Back);
        app(&mut p.h).dialog = Some(Dialog::Settings { page: Page::Sync, filter: String::new(), capture: None });
        p.frames(30);
        shot(&mut p, "sync");
        app(&mut p.h).dialog = Some(Dialog::Settings { page: Page::Appearance, filter: String::new(), capture: None });
        p.frames(30);
        shot(&mut p, "settings");
        p.say(Message::Back);
        p.tap("More");
        p.frames(30);
        shot(&mut p, "menu");
        p.say(Message::Back);
        p.frames(30);
        app(&mut p.h).workspace.as_mut().unwrap().open("Projects/Garden.md", None);
        app(&mut p.h).workspace.as_mut().unwrap().open("Welcome.md", None);
        p.frames(3);
        p.tap("Open notes");
        p.frames(30);
        shot(&mut p, "tabs");
        p.say(Message::Back);
        p.frames(30);
        // Half way open.
        for (i, x) in [100.0, 130.0, 200.0, 280.0].into_iter().enumerate() {
            let phase = if i == 0 { egui::TouchPhase::Start } else { egui::TouchPhase::Move };
            p.say.send(Message::Touch(crate::touch::Touch { id: 1, phase, at: egui::pos2(x, 500.0) })).unwrap();
            p.frames(1);
        }
        p.frames(2);
        shot(&mut p, "drawer");
        app(&mut p.h).dialog = Some(Dialog::Settings { page: Page::Editor, filter: String::new(), capture: None });
        p.frames(30);
        shot(&mut p, "editor");
        let v = vault_without_settings();
        let mut p = Handset::new(Some(v.path()), 2.0);
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, keyboard: false });
        p.say(Message::Dark(false));
        p.loaded();
        p.tap("Today's note");
        p.frames(30);
        shot(&mut p, "daily-ask");
        p.say(Message::Edges { left: 0.0, right: 0.0, top: 0.0, bottom: 320.0, keyboard: true });
        p.tap("Folder of daily notes");
        p.frames(30);
        shot(&mut p, "daily-ask-typing");
        app(&mut p.h).dialog = Some(Dialog::Settings { page: Page::Daily, filter: String::new(), capture: None });
        p.frames(30);
        shot(&mut p, "daily");
        p.tap("Template for daily notes");
        p.frames(10);
        shot(&mut p, "daily-choose");
    }
}
