use crate::addons::Addons;
use crate::canvas::{self, Canvas};
use crate::commands::{self, COMMANDS, Command};
use crate::editor::{self, Editor, Outcome};
use crate::find::Find;
use crate::graph::Graph;
use crate::images::is_picture;
use crate::plugins::Host;
use crate::sync::Sync;
use crate::props::{self, Form};
use crate::reader::{self, Click, Reader};
use crate::settings::{data_folder, OpenTab, Session, Settings, Theme, save_session, sessions, write};
use crate::theme::{self, Look};
use crate::workspace::{RowKind, Workspace, has_view};
use eframe::egui::{self, Align, Key, Modifiers, RichText, Sense, Ui};
use jiff::ZonedDateTime;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use vellum_core::{Index, fuzzy, link_to, vault_id};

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
    lists: Lists,
    host: Option<Host>,
    sync: Sync,
    focus_editor: bool,
    was_focused: bool,
    vault_input: String,
    vault_error: Option<String>,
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
}

/// Contents of the side panel, gathered again only after a change.
#[derive(Default)]
struct Lists {
    index: Option<Arc<Index>>,
    tags: Vec<(String, usize)>,
    bookmarks: Vec<(String, String)>,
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
}

enum Dialog {
    Rename { from: String, to: String, started: bool },
    Folder { name: String, started: bool },
    Trash(String),
    Pdf { note: String, to: String },
    Settings { filter: String, capture: Option<&'static str> },
    Vault,
}

/// What the user did, applied once drawing is finished.
enum Action {
    Run(Command),
    Open(String, Option<usize>),
    Create(String),
    NewIn(String),
    Toggle(String),
    Activate(usize),
    Close(usize),
    Reload(usize),
    Overwrite(usize),
    Discard(usize),
    Click(Click),
    Outside(String),
    Overlay(OverlayKind),
    Dialog(Dialog),
    Rename(String, String),
    Trash(String),
    Folder(String),
    Template(String),
    Restore(PathBuf),
    Pdf(String, PathBuf),
    OpenLayout(String),
    SaveLayout(String),
    DropLayout(String),
    PluginCommand(String),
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
            lists: Lists::default(),
            host: None,
            sync: Sync::default(),
            focus_editor: false,
            was_focused: true,
            vault_input: String::new(),
            vault_error: None,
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

    fn open_vault(&mut self, ctx: &egui::Context, path: &Path) {
        let ctx = ctx.clone();
        match Workspace::open_vault(path, Arc::new(move || ctx.request_repaint())) {
            Ok(mut w) => {
                if !cfg!(test) && let Err(e) = remember(&w.root) {
                    eprintln!("vellum: could not remember this vault: {e}");
                }
                w.open_reading = self.settings.open_in_reading_view;
                if !cfg!(test) {
                    w.versions = data_folder().map(|f| f.join("versions").join(vault_id(&w.root)));
                }
                self.find = Find::default();
                let start = self.settings.plugins.get(&w.root).is_some_and(|p| p.start_with_vault);
                self.vault_error = None;
                (self.graph, self.host, self.lists, self.sync) = (None, None, Lists::default(), Sync::default());
                (self.readers, self.editors, self.canvases, self.split) = Default::default();
                self.session = self.settings_file.as_ref().and_then(|f| sessions(f).remove(&w.root)).unwrap_or_default();
                self.workspace = Some(w);
                self.open_session();
                self.addons = self.find_addons();
                if start && self.measure_from.is_none() {
                    self.plugins(|_| Ok(()));
                }
            }
            Err(e) => {
                self.vault_error = Some(format!("Could not open {}: {e}", path.display()));
                if let Some(w) = &mut self.workspace {
                    w.error = self.vault_error.clone();
                }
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
            saved: self.session.saved.clone(),
        };
        if session != self.session {
            if let Err(e) = save_session(file, &w.root, &session) {
                eprintln!("vellum: could not remember the open notes: {e}");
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

    /// Starts the plugin window if needed, then uses it.
    fn plugins(&mut self, then: impl FnOnce(&mut Host) -> std::io::Result<()>) {
        let Some(w) = &mut self.workspace else { return };
        // The plugin window reads notes from disk.
        if !w.save_all() {
            return;
        }
        if self.host.as_ref().is_none_or(Host::ended) {
            let full = self.settings.plugins.get(&w.root).is_some_and(|p| p.full_access);
            match Host::start(&w.root, full, w.waker()) {
                Ok(host) => self.host = Some(host),
                Err(e) => return w.error = Some(format!("Could not start the plugin window (vellum-plugins): {e}")),
            }
        }
        if let Err(e) = then(self.host.as_mut().unwrap()) {
            w.error = Some(format!("The plugin window does not answer: {e}"));
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let look = Look::new(&ctx, &self.settings);
        let Some(w) = &mut self.workspace else {
            self.welcome(ui);
            return;
        };
        w.poll();
        if let Some(file) = self.host.as_ref().and_then(Host::printed) {
            match file {
                (file, true) => w.notice = Some(format!("Saved {file}")),
                (file, false) => (w.notice, w.error) = (None, Some(format!("Could not make {file}"))),
            }
        }
        if let Some((result, asked)) = self.sync.finished() {
            // Shows what came in.
            w.scan();
            match result {
                Ok(text) if asked || text.contains("other version") => w.notice = Some(text),
                Err(e) if asked => (w.notice, w.error) = (None, Some(format!("Could not sync. {e}"))),
                _ => {}
            }
        }
        let minutes = self.settings.plugins.get(&w.root).map_or(0, |p| p.sync_minutes);
        if minutes > 0 && !w.is_loading() && self.measure_from.is_none() && !self.sync.is_running() {
            let wait = self.sync.due_in(minutes);
            if !wait.is_zero() {
                ctx.request_repaint_after(wait);
            } else if w.tabs.iter().any(|t| t.dirty) {
                // Soon saved.
                ctx.request_repaint_after(std::time::Duration::from_secs(2));
            } else {
                self.sync.start(&w.root, false, w.waker());
            }
        }
        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            w.scan();
            self.lists.index = None;
        }
        self.was_focused = focused;
        self.lists.update(w);
        let second = self.second();
        let Some(w) = &mut self.workspace else { return };

        let mut actions = Vec::new();
        if self.dialog.is_none() {
            shortcuts(&ctx, &self.bindings, self.overlay.is_some(), &mut actions);
        }
        for file in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(path) = file.path {
                w.attach(&path);
            }
        }
        // First, so that it goes along the whole window.
        egui::Panel::bottom("status").show(ui, |ui| status(ui, w, &self.lists, self.host.as_ref(), &self.sync, &mut actions));
        if self.left {
            egui::Panel::left("files").default_size(250.0).size_range(160.0..=480.0).show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for (side, name) in [(Side::Files, "Files"), (Side::Tags, "Tags"), (Side::Bookmarks, "Bookmarks")] {
                        ui.selectable_value(&mut self.side, side, name);
                    }
                });
                ui.separator();
                match self.side {
                    Side::Files => files(ui, w, &mut actions),
                    Side::Tags => tags(ui, &self.lists, &mut actions),
                    Side::Bookmarks => bookmarks(ui, &self.lists, w, &mut actions),
                }
            });
        }
        if self.right {
            egui::Panel::right("context").default_size(240.0).size_range(160.0..=480.0).show(ui, |ui| context(ui, w, &mut self.form, &look, &mut actions));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            tabs(ui, w, self.graph.is_some(), &mut actions);
            messages(ui, w, &mut actions);
            let side = self.split.as_ref().map_or(0, |s| s.active);
            let active = w.active;
            if self.graph.is_none()
                && self.find.shown
                && let Some(tab) = w.tabs.get_mut(active).filter(|t| !t.is_canvas() && !t.reading)
                && self.find.show(ui, tab, &mut self.editors[side])
            {
                self.focus_editor = true;
            }
            if let Some(graph) = &mut self.graph {
                let current = w.tab().map(|t| t.path.as_str());
                if let Some(path) = graph.show(ui, &w.index, current, &look) {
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
                let (readers, editors, canvases, addons) = (&mut self.readers, &mut self.editors, &mut self.canvases, &mut self.addons);
                ui.columns(shown.len(), |columns| {
                    for (side, (&i, ui)) in shown.iter().zip(columns).enumerate() {
                        let active = i == w.active;
                        // Clicking a note makes it the active one before it handles the click.
                        if !active && ui.rect_contains_pointer(ui.max_rect()) && ui.input(|i| i.pointer.any_pressed()) {
                            actions.push(Action::Activate(i));
                        }
                        let tab = &mut w.tabs[i];
                        if shown.len() > 1 {
                            ui.vertical_centered(|ui| ui.label(if active { RichText::new(tab.title()).strong() } else { RichText::new(tab.title()).weak() }));
                        }
                        let mut env = reader::Env { addons, root: &w.root, index: &w.index, look: &look };
                        let outcome = if tab.is_canvas() {
                            canvas::show(ui, tab, &mut canvases[side], &mut env, active).map(Action::Click)
                        } else if tab.reading && tab.is_base() {
                            reader::base(ui, tab, &mut readers[side], &mut env).map(Action::Click)
                        } else if tab.reading {
                            reader::show(ui, tab, &mut readers[side], &mut env).map(Action::Click)
                        } else {
                            editor::show(ui, tab, &mut editors[side], &mut env, active, focus).map(|o| match o {
                                Outcome::Follow => Action::Run(Command::Follow),
                                Outcome::Click(click) => Action::Click(click),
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
                ui.centered_and_justified(|ui| {
                    ui.weak("Ctrl+O  open a note\n\nCtrl+N  new note\n\nCtrl+P  all commands");
                });
            }
        });
        if let Some(overlay) = &mut self.overlay {
            overlay.show(&ctx, w, &self.settings, self.host.as_ref(), &self.addons, &mut actions);
        }
        if let Some(dialog) = &mut self.dialog {
            dialog.show(&ctx, w, &self.settings, &self.addons, &mut self.vault_input, &mut actions);
        }
        for action in actions {
            self.apply(&ctx, action);
        }
        self.keep_session();
        let w = self.workspace.as_mut().unwrap();
        if let Some(wait) = w.autosave() {
            ctx.request_repaint_after(wait);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !w.save_all() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        let w = self.workspace.as_mut().unwrap();
        match action {
            Action::Run(command) => {
                (self.overlay, self.dialog) = (None, None);
                self.focus_editor = true;
                return self.run(ctx, command);
            }
            Action::Open(path, at) => {
                self.graph = None;
                w.open(&path, at);
            }
            Action::Create(name) => {
                self.graph = None;
                w.create(&name);
            }
            Action::NewIn(folder) => {
                self.graph = None;
                w.create_untitled(&folder, "md");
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
                Click::Web(url) => {
                    let known = ["https://", "http://", "mailto:"].iter().any(|s| url.to_ascii_lowercase().starts_with(s));
                    let result = if known { launch(url.as_ref()) } else { Err(std::io::Error::other("only web and mail links can be opened")) };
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
                Click::Task(at) => {
                    if let Some(tab) = w.tabs.get_mut(w.active) {
                        tab.toggle_task(at);
                    }
                }
            },
            Action::Outside(path) => {
                if let Err(e) = launch(w.root.join(&path).as_os_str()) {
                    w.error = Some(format!("Could not open {path}: {e}"));
                }
            }
            Action::Overlay(kind) => {
                self.overlay = Some(Overlay { kind, query: String::new(), selected: 0 });
                w.found = None;
                return;
            }
            Action::Dialog(dialog) => return self.dialog = Some(dialog),
            Action::Rename(from, to) => w.rename(&from, &to),
            Action::Trash(path) => w.trash(&path),
            Action::Folder(name) => w.create_folder(&name),
            Action::Template(path) => w.insert_template(&path, &ZonedDateTime::now()),
            Action::Restore(file) => w.restore(&file),
            Action::OpenLayout(name) => {
                if w.save_all() && let Some(saved) = self.session.saved.get(&name).cloned() {
                    self.session = Session { saved: std::mem::take(&mut self.session.saved), ..saved };
                    self.graph = None;
                    self.open_session();
                    // So that it is written, although it is what is open now.
                    if let (Some(file), Some(w)) = (&self.settings_file, &self.workspace)
                        && let Err(e) = save_session(file, &w.root, &self.session)
                    {
                        eprintln!("vellum: could not remember the open notes: {e}");
                    }
                }
            }
            Action::SaveLayout(name) => {
                self.keep_session();
                let now = Session { saved: Default::default(), ..self.session.clone() };
                self.keep_layouts(|saved| _ = saved.insert(name.clone(), now), &format!("Saved the workspace “{name}”"));
            }
            Action::DropLayout(name) => self.keep_layouts(|saved| _ = saved.remove(&name), &format!("Removed the workspace “{name}”. Its notes are still there")),
            Action::Pdf(note, to) => {
                if !to.is_absolute() || !to.parent().is_some_and(Path::is_dir) {
                    w.error = Some(format!("{} is not in a folder that exists", to.display()));
                } else if to.exists() {
                    w.error = Some(format!("{} exists already. Choose another name, or move that file away.", to.display()));
                } else {
                    w.notice = Some("Making the PDF file…".into());
                    self.plugins(|h| h.pdf(&note, &to));
                }
            }
            Action::AddonCommand(id) => {
                if let Err(e) = self.addons.run_command(&id, w) {
                    w.error = Some(format!("The add-on could not do that. {e}"));
                }
            }
            Action::PluginCommand(id) => self.plugins(|h| h.run(&id)),
            Action::Vault(path) => {
                if w.save_all() {
                    self.open_vault(ctx, &path);
                }
            }
            Action::Settings(settings) => return self.change_settings(ctx, settings),
            Action::Dismiss => {}
        }
        self.lists.index = None;
        (self.overlay, self.dialog) = (None, None);
        self.focus_editor = true;
    }

    fn change_settings(&mut self, ctx: &egui::Context, settings: Settings) {
        self.settings = settings;
        self.bindings = commands::bindings(&self.settings);
        theme::apply(ctx, self.settings.theme);
        self.addons = self.find_addons();
        let Some(w) = &mut self.workspace else { return };
        w.open_reading = self.settings.open_in_reading_view;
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
                let link = w.index.find(&path).map_or(path.clone(), |i| link_to(&w.index, i, i));
                ctx.copy_text(format!("[[{link}]]"));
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
            Command::Settings => Action::Dialog(Dialog::Settings { filter: String::new(), capture: None }),
            Command::OpenVault => Action::Dialog(Dialog::Vault),
            Command::NewFolder => Action::Dialog(Dialog::Folder { name: String::new(), started: false }),
            Command::Rename => Action::Dialog(Dialog::Rename { from: path.clone(), to: path, started: false }),
            Command::Trash => Action::Dialog(Dialog::Trash(path)),
            Command::Pdf if w.tabs[active].is_plain() => return w.notice = Some("Only notes can be exported".into()),
            Command::Pdf => {
                let folder = std::env::var_os("HOME").map_or_else(|| w.root.clone(), PathBuf::from);
                let to = folder.join(format!("{}.pdf", w.tabs[active].title())).to_string_lossy().into_owned();
                Action::Dialog(Dialog::Pdf { note: path, to })
            }
            Command::NewNote => Action::NewIn(String::new()),
            Command::NewCanvas => {
                self.graph = None;
                return w.create_untitled("", "canvas");
            }
            Command::NewBase => {
                self.graph = None;
                return w.create_untitled("", "base");
            }
            Command::Close => Action::Close(active),
            Command::NextTab => Action::Activate((active + 1) % count),
            Command::PreviousTab => Action::Activate((active + count - 1) % count),
            Command::OpenOutside => match launch(w.root.join(&path).as_os_str()) {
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
            Command::DailyNote => {
                self.graph = None;
                return w.daily_note(&ZonedDateTime::now());
            }
            Command::Bookmark => {
                w.toggle_bookmark(&ZonedDateTime::now());
                self.lists.index = None;
                return;
            }
            Command::Graph | Command::LocalGraph => {
                let around = (command == Command::LocalGraph).then_some(path);
                self.graph = if self.graph.is_some() && around.is_none() { None } else { Some(Graph::new(w.index.clone(), around)) };
                return;
            }
            Command::Bold | Command::Italic | Command::Highlight | Command::Strike | Command::Code | Command::InsertLink | Command::ToggleTask => {
                let tab = &mut w.tabs[active];
                if tab.reading || tab.is_plain() || self.graph.is_some() {
                    return;
                }
                match command {
                    Command::Bold => tab.toggle_mark("**"),
                    Command::Italic => tab.toggle_mark("*"),
                    Command::Highlight => tab.toggle_mark("=="),
                    Command::Strike => tab.toggle_mark("~~"),
                    Command::Code => tab.toggle_mark("`"),
                    Command::ToggleTask => tab.toggle_task(tab.cursor),
                    _ => {
                        let at = tab.selection.clone();
                        let text = format!("[[{}]]", &tab.text[at.clone()]);
                        let end = at.end + 2;
                        tab.replace(at, &text, end..end);
                    }
                }
                return;
            }
            Command::LeftPanel => return self.left = !self.left,
            Command::RightPanel => return self.right = !self.right,
            Command::LivePreview => Action::Settings(Settings { live_preview: !self.settings.live_preview, ..self.settings.clone() }),
            Command::Theme => {
                let theme = if ctx.theme() == egui::Theme::Dark { Theme::Light } else { Theme::Dark };
                Action::Settings(Settings { theme, ..self.settings.clone() })
            }
            Command::Plugins => return self.plugins(Host::present),
            Command::Sync => {
                if w.save_all() {
                    self.sync.start(&w.root, true, w.waker());
                }
                return;
            }
            Command::OpenInPlugins => return self.plugins(|h| h.open(&path)),
        };
        self.apply(ctx, next);
    }

    fn welcome(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                ui.heading("Open a vault");
                ui.weak("The folder that holds your Markdown notes");
                ui.add_space(12.0);
                let input = ui.add(egui::TextEdit::singleline(&mut self.vault_input).desired_width(420.0).hint_text("/path/to/notes"));
                let submitted = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.button("Open").clicked() || submitted {
                    let path = PathBuf::from(self.vault_input.trim());
                    self.open_vault(&ui.ctx().clone(), &path);
                }
                if let Some(e) = &self.vault_error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
        });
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
fn launch(what: &std::ffi::OsStr) -> std::io::Result<()> {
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

fn shortcuts(ctx: &egui::Context, bindings: &[(Modifiers, Key, Command)], overlay: bool, actions: &mut Vec<Action>) {
    ctx.input_mut(|i| {
        for &(modifiers, key, command) in bindings {
            let opens = matches!(command, Command::Palette | Command::Switcher | Command::Search);
            if (!overlay || opens) && i.consume_key(modifiers, key) {
                actions.push(Action::Run(command));
            }
        }
        if overlay && i.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(Action::Dismiss);
        }
    });
}

fn files(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    let header = ui.horizontal(|ui| {
        let name = w.root.file_name().map_or("Vault".into(), |n| n.to_string_lossy());
        ui.strong(name);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.button("New").on_hover_text("Create a note").clicked() {
                actions.push(Action::NewIn(String::new()));
            }
        });
    });
    // Dropping on the vault's name moves something out of its folder.
    drop_target(ui, &header.response, "", actions);
    ui.add_space(2.0);
    if w.is_loading() {
        ui.weak("Indexing…");
        return;
    }
    if w.rows.is_empty() {
        ui.weak("No notes yet");
        return;
    }
    let open_path = w.tab().map(|t| t.path.as_str());
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, w.rows.len(), |ui, range| {
        for row in &w.rows[range] {
            let indent = "    ".repeat(row.depth);
            let (label, path, selected) = match &row.kind {
                RowKind::Folder { open, path } => (format!("{indent}{} {}", if *open { "⏷" } else { "⏵" }, row.name), path, false),
                RowKind::File(i) => {
                    let path = &w.index.entries[*i].path;
                    (format!("{indent}{}", row.name), path, open_path == Some(path))
                }
            };
            let button = egui::Button::selectable(selected, label).truncate().sense(Sense::click_and_drag());
            let response = ui.add_sized([ui.available_width(), height], button.right_text(""));
            response.dnd_set_drag_payload(path.clone());
            let folder = matches!(row.kind, RowKind::Folder { .. });
            if folder {
                drop_target(ui, &response, path, actions);
            }
            if response.clicked() {
                actions.push(if folder { Action::Toggle(path.clone()) } else { open(w, path) });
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
        ui.weak("No tags yet");
    }
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, lists.tags.len(), |ui, range| {
        for (tag, count) in &lists.tags[range] {
            let button = egui::Button::selectable(false, format!("#{tag}")).right_text(RichText::new(count.to_string()).weak()).truncate();
            if ui.add_sized([ui.available_width(), height], button).clicked() {
                actions.push(Action::Overlay(OverlayKind::Tag(tag.clone())));
            }
        }
    });
}

fn bookmarks(ui: &mut Ui, lists: &Lists, w: &Workspace, actions: &mut Vec<Action>) {
    if lists.bookmarks.is_empty() {
        ui.weak("Bookmark a note with the “Bookmark” command");
    }
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (title, path) in &lists.bookmarks {
            let button = egui::Button::selectable(false, title).right_text("").truncate();
            if ui.add_sized([ui.available_width(), 0.0], button).on_hover_text(path).clicked() {
                actions.push(open(w, path));
            }
        }
    });
}

fn context(ui: &mut Ui, w: &Workspace, form: &mut Form, look: &Look, actions: &mut Vec<Action>) {
    let Some(tab) = w.tab() else { return };
    let accent = ui.visuals().hyperlink_color;
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(6.0);
        if !tab.is_plain() {
            actions.extend(props::show(ui, tab, form, &look.colors).map(Action::Click));
        }
        ui.strong("Outline");
        if tab.note.headings.is_empty() {
            ui.weak("No headings");
        }
        for h in &tab.note.headings {
            let text = format!("{}{}", "    ".repeat(h.level as usize - 1), h.text);
            if ui.add(egui::Button::new(text).frame(false).truncate()).clicked() {
                actions.push(Action::Open(tab.path.clone(), Some(h.offset as usize)));
            }
        }
        ui.add_space(14.0);
        let here = w.index.find(&tab.path);
        let backlinks = here.map_or(&[][..], |i| w.index.backlinks(i));
        ui.strong(format!("Backlinks ({})", backlinks.len()));
        let mut last = None;
        for b in backlinks {
            // One line per note, leading to its first link here.
            if last.replace(b.source) == Some(b.source) {
                continue;
            }
            let entry = &w.index.entries[b.source];
            if ui.add(egui::Button::new(RichText::new(entry.name()).color(accent)).frame(false).truncate()).clicked() {
                let at = entry.note.as_ref().map(|n| n.links[b.link].offset as usize);
                actions.push(Action::Open(entry.path.clone(), at));
            }
        }
        ui.add_space(14.0);
        ui.strong("Links");
        let mut seen = std::collections::HashSet::new();
        for link in tab.note.links.iter().filter(|l| !l.target.is_empty() && seen.insert(&l.target)) {
            let target = here.and_then(|from| w.index.resolve(&link.target, from));
            let (name, color) = match target {
                Some(i) => (w.index.entries[i].name(), accent),
                None => (link.target.as_str(), ui.visuals().weak_text_color()),
            };
            if ui.add(egui::Button::new(RichText::new(name).color(color)).frame(false).truncate()).clicked() {
                actions.push(match target {
                    Some(i) => open(w, &w.index.entries[i].path),
                    None => Action::Click(Click::Vault(link.target.clone())),
                });
            }
        }
    });
}

fn status(ui: &mut Ui, w: &Workspace, lists: &Lists, host: Option<&Host>, sync: &Sync, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.weak(format!("{} notes", w.index.entries.iter().filter(|e| e.note.is_some()).count()));
        if let Some(host) = host.filter(|h| !h.ended()) {
            let text = if host.full_access { "Plugins running with full access" } else { "Plugins running" };
            if ui.add(egui::Button::new(RichText::new(text).weak()).frame(false)).clicked() {
                actions.push(Action::Run(Command::Plugins));
            }
        }
        if sync.is_running() {
            ui.weak("Syncing…");
        } else if let Some(Err(e)) = &sync.last {
            let text = RichText::new("Not synced").color(ui.visuals().warn_fg_color);
            if ui.add(egui::Button::new(text).frame(false)).on_hover_text(e).clicked() {
                actions.push(Action::Run(Command::Sync));
            }
        }
        if let Some(notice) = &w.notice {
            ui.weak(notice);
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if let Some(tab) = w.tab().filter(|t| !t.is_plain()) {
                ui.weak(format!("{} characters", lists.count.3));
                ui.weak(format!("{} words", lists.count.2));
                let mode = if tab.reading { "Reading" } else { "Editing" };
                if ui.add(egui::Button::new(RichText::new(mode).weak()).frame(false)).on_hover_text("Switch (Ctrl+E)").clicked() {
                    actions.push(Action::Run(Command::Reading));
                }
            }
        });
    });
}

fn tabs(ui: &mut Ui, w: &Workspace, graph: bool, actions: &mut Vec<Action>) {
    if w.tabs.is_empty() && !graph {
        return;
    }
    egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
        ui.horizontal(|ui| {
            if graph && ui.selectable_label(true, "Graph  ×").clicked() {
                actions.push(Action::Run(Command::Graph));
            }
            for (i, tab) in w.tabs.iter().enumerate() {
                let title = if tab.dirty { format!("{} •", tab.title()) } else { tab.title().to_owned() };
                let button = ui.selectable_label(i == w.active && !graph, title).on_hover_text(&tab.path);
                if button.clicked() {
                    actions.push(Action::Activate(i));
                }
                if button.middle_clicked() || ui.small_button("×").on_hover_text("Close (Ctrl+W)").clicked() {
                    actions.push(Action::Close(i));
                }
                ui.add_space(6.0);
            }
        });
    });
    ui.separator();
}

fn messages(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    if let Some(e) = &w.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    let i = w.active;
    if let Some(problem) = w.tab().and_then(|t| t.problem.as_ref()) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
            if ui.button("Keep my version").clicked() {
                actions.push(Action::Overwrite(i));
            }
            if ui.button("Load the file").clicked() {
                actions.push(Action::Reload(i));
            }
            if ui.button("Close without saving").clicked() {
                actions.push(Action::Discard(i));
            }
        });
    }
}

impl Dialog {
    fn show(&mut self, ctx: &egui::Context, w: &Workspace, settings: &Settings, addons: &Addons, vault: &mut String, actions: &mut Vec<Action>) {
        // Escape belongs to the field that waits for keys.
        let capturing = matches!(self, Dialog::Settings { capture: Some(_), .. });
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let modal = egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
            let mut answer = |ui: &mut Ui, name: &str, action: Action| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(name).clicked() || enter {
                        actions.push(action);
                    } else if ui.button("Cancel").clicked() {
                        actions.push(Action::Dismiss);
                    }
                });
            };
            match self {
                Dialog::Rename { from, to, started } => {
                    ui.set_width(440.0);
                    ui.strong("Rename or move");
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
                    ui.set_width(440.0);
                    ui.strong("New folder");
                    let end = name.len();
                    input(ui, name, started, end..end);
                    answer(ui, "Create", Action::Folder(name.clone()));
                }
                Dialog::Trash(path) => {
                    ui.set_width(440.0);
                    ui.strong(format!("Move “{path}” to the trash?"));
                    let links = w.index.find(path).map_or(0, |i| w.index.backlinks(i).len());
                    if links > 0 {
                        ui.weak(format!("{links} links lead to it."));
                    }
                    answer(ui, "Move to trash", Action::Trash(path.clone()));
                }
                Dialog::Pdf { note, to } => {
                    ui.set_width(440.0);
                    ui.strong("Export as PDF");
                    ui.add(egui::TextEdit::singleline(to).desired_width(f32::INFINITY)).request_focus();
                    ui.weak("The plugin window opens for this, so that plugins can draw their parts of the note.");
                    answer(ui, "Export", Action::Pdf(note.clone(), PathBuf::from(to.trim())));
                }
                Dialog::Vault => {
                    ui.set_width(440.0);
                    ui.strong("Open another vault");
                    ui.add(egui::TextEdit::singleline(vault).desired_width(f32::INFINITY)).request_focus();
                    answer(ui, "Open", Action::Vault(PathBuf::from(vault.trim())));
                }
                Dialog::Settings { filter, capture } => settings_page(ui, w, settings, addons, filter, capture, actions),
            }
        });
        if !capturing && modal.should_close() {
            actions.push(Action::Dismiss);
        }
    }
}

/// A text field that starts with part of its text selected.
fn input(ui: &mut Ui, text: &mut String, started: &mut bool, select: std::ops::Range<usize>) {
    let mut output = egui::TextEdit::singleline(text).desired_width(f32::INFINITY).show(ui);
    output.response.request_focus();
    if !std::mem::replace(started, true) {
        let cursor = |at: usize| egui::text::CCursor::new(text[..at].chars().count());
        output.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(cursor(select.start), cursor(select.end))));
        output.state.store(ui.ctx(), output.response.id);
    }
}

fn settings_page(ui: &mut Ui, w: &Workspace, old: &Settings, addons: &Addons, filter: &mut String, capture: &mut Option<&'static str>, actions: &mut Vec<Action>) {
    let mut new = old.clone();
    ui.set_width(560.0);
    let height = (ui.ctx().content_rect().height() - 120.0).clamp(160.0, 640.0);
    egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
        ui.set_width(ui.available_width() - 12.0);
        ui.strong("Appearance");
        ui.horizontal(|ui| {
            for (theme, name) in [(Theme::Dark, "Dark"), (Theme::Light, "Light"), (Theme::System, "Same as the desktop")] {
                ui.selectable_value(&mut new.theme, theme, name);
            }
        });
        ui.add(egui::Slider::new(&mut new.text_size, 9.0..=40.0).step_by(0.5).text("Text size"));
        ui.add(egui::Slider::new(&mut new.line_width, 300.0..=2000.0).step_by(10.0).text("Width of text"));
        ui.add_space(12.0);
        ui.strong("Editing");
        ui.checkbox(&mut new.live_preview, "Hide Markdown punctuation except where the cursor is");
        ui.checkbox(&mut new.open_in_reading_view, "Open notes in the reading view");
        ui.add_space(12.0);
        ui.strong("Sync with Git in this vault");
        let mut plugins = new.plugins.get(&w.root).cloned().unwrap_or_default();
        ui.add(egui::Slider::new(&mut plugins.sync_minutes, 0..=60).text("Minutes between syncs").custom_formatter(|n, _| if n == 0.0 { "Only when asked".into() } else { n.to_string() }));
        ui.weak("Records every change in the vault, gets what is new from the remote branch, and sends yours. The vault must be a Git repository of its own. If a note changed on both sides, both versions are kept.");
        ui.add_space(12.0);
        ui.strong("Community plugins in this vault");
        ui.checkbox(&mut plugins.start_with_vault, "Start the plugin window together with the vault");
        ui.checkbox(&mut plugins.full_access, "Give plugins full access");
        ui.weak("Lets plugins run programs and read or change any of your files. Some, such as Git, need this. Only turn it on if you trust every plugin in the vault. Applies when the plugin window is next started.");
        if ui.button("Browse, install and set up plugins").clicked() {
            actions.push(Action::PluginCommand("vellum:plugin-settings".into()));
        }
        ui.add_space(12.0);
        ui.strong("Vellum add-ons in this vault");
        if addons.all.is_empty() && addons.broken.is_empty() {
            ui.weak("None. They go in .vellum/addons, and run without the plugin window.");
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
            if ui.checkbox(&mut on, format!("{} {}", m.name, m.version)).changed() {
                if on {
                    plugins.addons.insert(m.id.clone(), m.permissions.clone());
                } else {
                    plugins.addons.remove(&m.id);
                }
            }
            ui.weak(format!("When you use it, it {rights}."));
        }
        for (name, why) in &addons.broken {
            ui.colored_label(ui.visuals().warn_fg_color, format!("{name} cannot be used: {why}"));
        }
        if plugins != new.plugins.get(&w.root).cloned().unwrap_or_default() {
            new.plugins.insert(w.root.clone(), plugins);
        }
        ui.add_space(12.0);
        ui.strong("Keys");
        ui.add(egui::TextEdit::singleline(filter).hint_text("Find a command").desired_width(f32::INFINITY));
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
                text += key.name();
                if key == Key::Escape {
                    *capture = None;
                } else if commands::parse_keys(&text).is_some() {
                    new.hotkeys.insert(id.to_owned(), text);
                    *capture = None;
                }
            }
        }
        let words = filter.to_lowercase();
        egui::Grid::new("keys").num_columns(3).striped(true).show(ui, |ui| {
            for c in COMMANDS.iter().filter(|c| matches(c.name, &words)) {
                ui.label(c.name);
                let keys = c.keys(old).to_owned();
                let taken = !keys.is_empty() && COMMANDS.iter().any(|o| o.id != c.id && commands::parse_keys(o.keys(old)) == commands::parse_keys(&keys));
                let text = if *capture == Some(c.id) { "Press keys…".into() } else if keys.is_empty() { "None".into() } else { keys.clone() };
                let text = if taken { RichText::new(text).color(ui.visuals().warn_fg_color) } else { RichText::new(text) };
                let button = ui.button(text);
                if taken { button.clone().on_hover_text("Another command has the same keys"); }
                if button.clicked() {
                    *capture = Some(c.id);
                }
                ui.horizontal(|ui| {
                    if !keys.is_empty() && ui.small_button("Remove").clicked() {
                        new.hotkeys.insert(c.id.to_owned(), String::new());
                    }
                    if old.hotkeys.contains_key(c.id) && ui.small_button("Reset").clicked() {
                        new.hotkeys.remove(c.id);
                    }
                });
                ui.end_row();
            }
        });
    });
    ui.add_space(8.0);
    if ui.button("Done").clicked() {
        actions.push(Action::Dismiss);
    }
    if new != *old {
        actions.push(Action::Settings(new));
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

impl Overlay {
    fn show(&mut self, ctx: &egui::Context, w: &mut Workspace, settings: &Settings, host: Option<&Host>, addons: &Addons, actions: &mut Vec<Action>) {
        let (up, down, enter, create) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.key_pressed(Key::Enter) && !i.modifiers.shift,
                i.consume_key(Modifiers::SHIFT, Key::Enter),
            )
        });
        let width = (ctx.content_rect().width() - 40.0).min(600.0);
        egui::Window::new("overlay")
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0])
            .fixed_size([width, 420.0])
            .show(ctx, |ui| {
                let hint = match &self.kind {
                    OverlayKind::Palette => "Run a command…",
                    OverlayKind::Switcher => "Find or create a note…",
                    OverlayKind::Search => "Search in all notes…",
                    OverlayKind::Template => "Choose a template…",
                    OverlayKind::Versions => "Restore a version of this note…",
                    OverlayKind::Workspaces(_) => "Choose a workspace, or type a name to save the open notes under…",
                    OverlayKind::Tag(tag) => &format!("Notes with #{tag}…"),
                };
                let input = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(hint).desired_width(f32::INFINITY));
                input.request_focus();
                if input.changed() {
                    self.selected = 0;
                    if self.kind == OverlayKind::Search {
                        w.search(self.query.clone());
                    }
                }
                let mut items = self.items(w, settings, host, addons);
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
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for (i, item) in items.iter().enumerate() {
                        let mut text = egui::text::LayoutJob::default();
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let format = |c| egui::TextFormat::simple(font.clone(), c);
                        text.append(&item.title, 0.0, format(ui.visuals().strong_text_color()));
                        text.append(&item.detail, 10.0, format(ui.visuals().weak_text_color()));
                        let row = ui.add(egui::Button::selectable(i == self.selected, text).truncate());
                        if row.clicked() {
                            chosen = Some(i);
                        }
                        if i == self.selected && (up || down) {
                            row.scroll_to_me(None);
                        }
                    }
                    if items.is_empty() && self.kind == OverlayKind::Template && name.is_empty() {
                        ui.weak("Notes in the templates folder appear here. It is “Templates” unless the vault says otherwise.");
                    } else if items.is_empty() && self.kind == OverlayKind::Versions {
                        ui.weak("There is no earlier version of this note yet. One is kept every few minutes while a note changes, for two weeks.");
                    } else if items.is_empty() && !name.is_empty() {
                        ui.weak(match self.kind {
                            OverlayKind::Switcher => "No match. Enter creates this note.",
                            OverlayKind::Search if w.found.as_ref().is_none_or(|f| f.query != self.query) => "Searching…",
                            _ => "No results",
                        });
                    } else if can_create {
                        ui.weak("Shift+Enter creates a new note");
                    }
                });
                if can_create && (create || enter && items.is_empty()) {
                    actions.push(Action::Create(name.to_owned()));
                } else if let Some(i) = chosen {
                    actions.push(items.swap_remove(i).action);
                }
            });
    }

    fn items(&self, w: &Workspace, settings: &Settings, host: Option<&Host>, addons: &Addons) -> Vec<Item> {
        let words = self.query.to_lowercase();
        let folder = |path: &str| path.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_owned());
        match &self.kind {
            OverlayKind::Palette => {
                let ours = COMMANDS.iter().filter(|c| c.command != Command::Palette && (!c.note || w.tab().is_some()) && matches(c.name, &words));
                let ours = ours.map(|c| Item { title: c.name.to_owned(), detail: c.keys(settings).to_owned(), action: Action::Run(c.command) });
                let theirs = host.filter(|h| !h.ended()).map(Host::commands).unwrap_or_default().into_iter().filter(|c| matches(&c.1, &words));
                let own = addons.commands().filter(|c| matches(&c.1, &words)).map(|(id, title)| Item { title, detail: "Add-on".into(), action: Action::AddonCommand(id) });
                ours.chain(own).chain(theirs.map(|(id, title)| Item { title, detail: "Plugin".into(), action: Action::PluginCommand(id) })).collect()
            }
            OverlayKind::Switcher => fuzzy(&w.index, self.query.trim(), 50)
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
    use std::time::Duration;

    type Test = Harness<'static, Option<App>>;

    fn start(root: &Path) -> Test {
        start_at(root, [1200.0, 800.0], 1.0)
    }

    fn start_at(root: &Path, size: [f32; 2], scale: f32) -> Test {
        let root = root.to_owned();
        let mut h = Harness::builder().with_step_dt(1.0 / 60.0).with_size(size).with_pixels_per_point(scale).wgpu().build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| App::new(ui.ctx(), Some(root.clone()), None)).show(ui);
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
        h.get_by_label_contains("⏵ Projects").click();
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
        until(&mut h, |w| w.error.is_some());
        assert!(workspace(&h).error.as_ref().unwrap().contains("not a Git repository"));
        app(&mut h).workspace.as_mut().unwrap().error = None;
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
        let (from, to) = (h.get_by_label("Austen   2").rect(), h.get_by_label("Herbert   1").rect());
        let (from, to) = (from.left_bottom() + egui::vec2(60.0, 60.0), to.left_bottom() + egui::vec2(60.0, 200.0));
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
        click(&mut h, from, 1);
        assert_eq!(workspace(&h).tab().unwrap().path, "Persuasion.md");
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
        assert_eq!((workspace(&h).tab().unwrap().folds.clone(), workspace(&h).tab().unwrap().cursor), (vec![0], 0));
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
        assert!(app(&mut h).host.is_none());
    }

    #[test]
    #[ignore = "needs a display, and vellum-plugins in PATH"]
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
    fn keys_can_be_changed_in_the_settings() {
        let d = vault();
        let file = d.path().join("settings.json");
        let mut h = start(d.path());
        app(&mut h).settings_file = Some(file.clone());
        app(&mut h).dialog = Some(Dialog::Settings { filter: "graph view".into(), capture: None });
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
        let fit = find(&h, "Fit");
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
        h.get_by_label("+").click();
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
        app(&mut h).workspace.as_mut().unwrap().set_property("Emma.md", "price", Some(&vellum_core::Value::Number(70.0)));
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

    /// `VELLUM_SHOTS=dir cargo test screenshots -- --ignored` renders the window to PNG files.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn screenshots() {
        let out = PathBuf::from(std::env::var_os("VELLUM_SHOTS").expect("set VELLUM_SHOTS"));
        let d = vault();
        let mut h = start_at(d.path(), [1200.0, 1150.0], 1.5);
        h.state_mut().as_mut().unwrap().workspace.as_mut().unwrap().open("Welcome.md", None);
        h.get_by_label_contains("⏵ Projects").click();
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
}
