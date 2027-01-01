//! The app on a phone: its layout, and what it says to and hears from the system around it.
//!
//! Everything goes through messages, so that all of it but the few lines that pass them on can be
//! tried on a computer.

use super::*;
use super::sheet::{Sheet, Sheets, approach};
use crate::touch::{self, Swipe, Touch, Touches};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::epaint::MarginF32;
use eframe::egui::output::OutputEvent;
use eframe::egui::{Event, Id, OutputCommand, RawInput, Rect, pos2, vec2};
use std::collections::VecDeque;
use std::sync::mpsc::Receiver;

/// What the system says.
#[derive(Clone, Debug)]
pub enum Message {
    Touch(Touch),
    /// The edges that the system draws on, in points, and whether a keyboard is one of them.
    Edges { left: f32, right: f32, top: f32, bottom: f32, keyboard: bool },
    Edit(Edit),
    Key(Key, Modifiers),
    Back,
    Paste(String),
    Copy,
    Cut,
    /// An address starting with `ape://`.
    Link(String),
    /// Text and files that another app shares.
    Share(String),
    ShareFile(PathBuf),
    Dark(bool),
    /// Whether folders of other apps can be read now.
    Access(bool),
    /// One that was chosen, where there is no way to look for them.
    Folder(PathBuf),
    Pause,
    Resume,
}

/// What the app wants from the system.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Field(Field),
    Keyboard(bool),
    Copy(String),
    Paste,
    Open(String),
    OpenFile(PathBuf),
    /// How the edges are drawn.
    Dark(bool),
    /// To show the app that was there before.
    Leave,
    Access,
    /// A finger was held long enough, which is felt.
    Held,
}

impl Message {
    /// What the part of the app in the language of the system calls it. Only what has a place on
    /// the screen is missing, since every system counts that differently.
    pub fn from_system(what: &str, text: String, n: [i32; 4]) -> Option<Message> {
        Some(match what {
            "edit" => Message::Edit(Edit { before: n[0], after: n[1], text, select: (n[2], n[3]) }),
            "key" => {
                let held = |bit: i32| n[0] & bit != 0;
                Message::Key(Key::from_name(&text)?, Modifiers { shift: held(1), ctrl: held(2), command: held(2), alt: held(4), mac_cmd: false })
            }
            "back" => Message::Back,
            "paste" => Message::Paste(text),
            "copy" => Message::Copy,
            "cut" => Message::Cut,
            "link" => Message::Link(text),
            "share" => Message::Share(text),
            "file" => Message::ShareFile(PathBuf::from(text)),
            "dark" => Message::Dark(n[0] != 0),
            "access" => Message::Access(n[0] != 0),
            "folder" => Message::Folder(PathBuf::from(text)),
            "pause" => Message::Pause,
            "resume" => Message::Resume,
            _ => return None,
        })
    }
}

impl Ask {
    /// The same the other way round.
    pub fn to_system(self) -> (&'static str, String, [i32; 4]) {
        let yes = i32::from;
        match self {
            Ask::Field(f) => ("field", f.text, [f.from as i32, f.to as i32, yes(f.secret) | yes(f.lines) << 1, f.edits as i32]),
            Ask::Keyboard(on) => ("keyboard", String::new(), [yes(on), 0, 0, 0]),
            Ask::Copy(text) => ("copy", text, [0; 4]),
            Ask::Paste => ("paste", String::new(), [0; 4]),
            Ask::Open(url) => ("open", url, [0; 4]),
            Ask::OpenFile(path) => ("file", path.to_string_lossy().into_owned(), [0; 4]),
            Ask::Dark(on) => ("dark", String::new(), [yes(on), 0, 0, 0]),
            Ask::Leave => ("leave", String::new(), [0; 4]),
            Ask::Access => ("access", String::new(), [0; 4]),
            Ask::Held => ("held", String::new(), [0; 4]),
        }
    }
}

/// A change by the keyboard: characters are counted from the start and the end of the old
/// selection, and the new selection from the end of the new text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub before: i32,
    pub after: i32,
    pub text: String,
    pub select: (i32, i32),
}

/// The text around the cursor, which keyboards need for their suggestions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub text: String,
    /// The selection, counted in UTF-16 as Java does.
    pub from: usize,
    pub to: usize,
    pub secret: bool,
    /// Whether it can have more than one line.
    pub lines: bool,
    /// How many edits were applied so far, so that the other side can tell what is outdated.
    pub edits: u32,
}

/// How much of a long note the keyboard gets to know, on either side of the cursor.
const AROUND: usize = 1500;

enum Typed {
    Edit(Edit),
    Key(Key, Modifiers),
}

#[derive(Default)]
struct Typing {
    waiting: VecDeque<Typed>,
    /// The part of an edit that needs the text to be there.
    select: Option<(i32, i32)>,
    applied: u32,
    /// The text in the field with the focus, and the characters before and after what is sent.
    text: String,
    field: Option<Id>,
    /// The last field that had it, which is what the keyboard writes for.
    last: Option<Id>,
    /// Whether that is the name of a note, after which its text comes.
    naming: bool,
    cut: (usize, usize),
    sent: Option<Field>,
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

fn selection(ctx: &egui::Context, id: Id) -> Option<std::ops::Range<usize>> {
    let range = egui::TextEdit::load_state(ctx, id)?.cursor.char_range()?;
    let (a, b) = (range.primary.index.0, range.secondary.index.0);
    Some(a.min(b)..a.max(b))
}

fn select(ctx: &egui::Context, id: Id, from: usize, to: usize) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        state.store(ctx, id);
    }
}

fn moved(at: usize, by: i32) -> usize {
    at.saturating_add_signed(by as isize)
}

impl Typing {
    /// Turns the next edit into input. They come one by one, since each one is about the text
    /// that the one before made.
    fn before(&mut self, ctx: &egui::Context, tab: Option<&mut crate::workspace::Tab>) {
        // Pressing a button can take the focus away for a moment.
        let Some(id) = ctx.memory(|m| m.focused()).filter(|_| self.is_busy()) else { return };
        let Some(old) = selection(ctx, id) else { return };
        let choose = |from: usize, to: usize| {
            select(ctx, id, from, to);
            // The editor looks at these before the toolkit does.
            if let Some(tab) = tab.filter(|t| editor_id(&t.path) == id) {
                let byte = |at: usize| tab.text.char_indices().nth(at).map_or(tab.text.len(), |c| c.0);
                (tab.selection, tab.cursor) = (byte(from)..byte(to), byte(to));
            }
        };
        if let Some((from, to)) = self.select.take() {
            choose(moved(old.start, from), moved(old.start, to));
        } else if let Some(typed) = self.waiting.pop_front() {
            let edit = match typed {
                Typed::Edit(edit) => edit,
                Typed::Key(key, modifiers) => {
                    ctx.input_mut(|i| {
                        i.modifiers = modifiers;
                        i.events.push(key_event(key, modifiers));
                    });
                    return ctx.request_repaint();
                }
            };
            self.applied += 1;
            let (from, to) = (moved(old.start, edit.before), moved(old.end, edit.after));
            let nothing = edit.text.is_empty() && from >= to;
            if nothing {
                choose(moved(from, edit.select.0), moved(from, edit.select.1));
            } else {
                let one = edit.text.is_empty() && old.is_empty() && to == old.end && from + 1 == old.start;
                if (from..to) != old && !one {
                    choose(from, to);
                }
                self.select = Some(edit.select).filter(|s| *s != (0, 0));
                let event = match edit.text.as_str() {
                    "" => key_event(Key::Backspace, Modifiers::NONE),
                    "\n" => key_event(Key::Enter, Modifiers::NONE),
                    t if t.contains('\n') => Event::Paste(edit.text),
                    _ => Event::Text(edit.text),
                };
                ctx.input_mut(|i| i.events.push(event));
            }
        }
        if self.is_busy() {
            ctx.request_repaint();
        }
    }

    /// Whether something typed is not in the text yet.
    fn is_busy(&self) -> bool {
        !self.waiting.is_empty() || self.select.is_some()
    }

    /// There is nothing left to type into.
    fn give_up(&mut self) {
        self.applied += self.waiting.iter().filter(|t| matches!(t, Typed::Edit(_))).count() as u32;
        self.waiting.clear();
        self.select = None;
    }

    /// What the keyboard should know now, if that changed.
    fn after(&mut self, ctx: &egui::Context, tab: Option<&crate::workspace::Tab>) -> Option<Field> {
        let id = ctx.memory(|m| m.focused()).filter(|id| egui::TextEdit::load_state(ctx, *id).is_some());
        if id != self.field {
            (self.field, self.cut, self.sent) = (id, (0, 0), None);
            self.text.clear();
        }
        let id = id?;
        let named = std::mem::replace(&mut self.naming, tab.is_some_and(|t| crate::reader::title_id(&t.path) == id));
        if self.last.replace(id) != Some(id) {
            // What was typed right after the name belongs to the text, if that does not depend on
            // what was there.
            let goes_on = named && tab.is_some_and(|t| editor_id(&t.path) == id);
            if !goes_on || self.waiting.iter().any(|t| !matches!(t, Typed::Edit(Edit { before: 0, after: 0, .. }))) {
                self.give_up();
            }
        }
        let note = tab.filter(|t| editor_id(&t.path) == id);
        if note.is_none() {
            ctx.output(|o| {
                for e in &o.events {
                    if let OutputEvent::FocusGained(i) | OutputEvent::ValueChanged(i) | OutputEvent::TextSelectionChanged(i) = e
                        && let Some(text) = &i.current_text_value
                    {
                        self.text.clone_from(text);
                    }
                }
            });
        }
        if self.is_busy() {
            return None;
        }
        let text = note.map_or(&self.text, |t| &t.text);
        let count = text.chars().count();
        let at = selection(ctx, id).unwrap_or(count..count);
        let at = at.start.min(count)..at.end.min(count);
        // It stays the same part of the text for as long as possible, since keyboards start anew
        // when it changes.
        let (start, end) = (self.cut.0, count.saturating_sub(self.cut.1));
        let fits = |edge: bool, room: usize| edge || (200..AROUND * 3).contains(&room);
        if start > at.start || at.end > end || !fits(start == 0 && at.start < AROUND * 3, at.start - start.min(at.start)) || !fits(end == count && count - at.end < AROUND * 3, end.max(at.end) - at.end) {
            self.cut = (at.start.saturating_sub(AROUND), count.saturating_sub(at.end + AROUND));
        }
        let (start, end) = (self.cut.0, count - self.cut.1);
        let part: String = text.chars().skip(start).take(end - start).collect();
        let units = |chars: usize| part.chars().take(chars).map(char::len_utf16).sum();
        let field = Field {
            from: units(at.start - start),
            to: units(at.end - start),
            secret: ctx.data(|d| d.get_temp::<Id>(Id::new("secret field"))) == Some(id),
            lines: note.is_some(),
            edits: self.applied,
            text: part,
        };
        (self.sent.as_ref() != Some(&field)).then(|| {
            self.sent = Some(field.clone());
            field
        })
    }
}

/// How high the line with the button that pastes is.
pub(super) const PASTE: f32 = 46.0;

fn editor_id(path: &str) -> Id {
    Id::new(("editor", path))
}

/// Tells the keyboard not to learn what is typed here.
pub fn secret(ui: &Ui, field: &egui::Response) {
    if field.has_focus() {
        ui.ctx().data_mut(|d| d.insert_temp(Id::new("secret field"), field.id));
    }
}

/// Scrolls to what is being written when the keyboard leaves less room for it.
pub fn keep_in_sight(ui: &Ui, id: Id, rect: Rect) {
    let room = ui.clip_rect().height();
    let before = ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or_insert_with(id.with("room"), || room), room));
    if kit::phone(ui) && before > room + 1.0 {
        ui.scroll_to_rect(rect.expand2(vec2(0.0, 24.0)), None);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Drawer {
    Left,
    Right,
}

pub struct Phone {
    inbox: Receiver<Message>,
    ask: Box<dyn FnMut(Ask)>,
    /// Holds the vaults.
    pub home: PathBuf,
    /// Messages for the app rather than the toolkit.
    news: Vec<Message>,
    touches: Touches,
    typing: Typing,
    /// The app is being left, but what was typed is not all in the text yet.
    pub(super) leaving: bool,
    /// Keys to press in the next frame.
    keys: Vec<Event>,
    pub(super) drawer: Option<Drawer>,
    /// The one that is on the screen, and how much of it.
    drawn: (Drawer, f32),
    pub(super) sheets: Sheets,
    /// Whether the keyboard was asked for, and whether it is there.
    keyboard: (bool, bool),
    /// When the keyboard went away by itself. Sometimes it comes back at once.
    closed: Option<f64>,
    /// When the last text field lost the focus, and the frames since.
    idle: Option<(f64, u32)>,
    /// Touches that came after something that is not typed yet.
    held: Vec<Touch>,
    dark: Option<bool>,
    system_dark: Option<bool>,
    edges: MarginF32,
    /// Vaults of other apps, once they can be looked for.
    found: Option<Vec<PathBuf>>,
    link: String,
}

impl Phone {
    pub fn new(home: PathBuf, inbox: Receiver<Message>, ask: impl FnMut(Ask) + 'static) -> Phone {
        Phone {
            inbox,
            ask: Box::new(ask),
            home,
            news: Vec::new(),
            touches: Touches::default(),
            typing: Typing::default(),
            leaving: false,
            keys: Vec::new(),
            drawer: None,
            drawn: (Drawer::Left, 0.0),
            sheets: Sheets::default(),
            keyboard: (false, false),
            closed: None,
            idle: None,
            held: Vec::new(),
            dark: None,
            system_dark: None,
            edges: MarginF32::ZERO,
            found: None,
            link: String::new(),
        }
    }

    pub fn ask(&mut self, what: Ask) {
        (self.ask)(what);
    }

    /// Adds what the system said to the input of a frame.
    pub fn input(&mut self, ctx: &egui::Context, raw: &mut RawInput) {
        let mut touches = std::mem::take(&mut self.held);
        let now = raw.time.unwrap_or_default();
        for message in self.inbox.try_iter() {
            match message {
                // It can take a moment until Android gives the keyboard the touches on it.
                Message::Touch(t) if t.phase == egui::TouchPhase::Start && self.keyboard.1 && t.at.y > ctx.viewport_rect().bottom() - self.edges.bottom => {}
                Message::Touch(t) => touches.push(t),
                Message::Edges { left, right, top, bottom, keyboard } => {
                    self.edges = MarginF32 { left, right, top, bottom };
                    if keyboard {
                        self.closed = None;
                    } else if self.keyboard == (true, true) {
                        self.closed = Some(now);
                    }
                    self.keyboard.1 = keyboard;
                }
                Message::Edit(edit) => self.typing.waiting.push_back(Typed::Edit(edit)),
                Message::Key(key, modifiers) if self.typing.is_busy() => self.typing.waiting.push_back(Typed::Key(key, modifiers)),
                Message::Key(key, modifiers) => {
                    raw.modifiers = modifiers;
                    raw.events.push(key_event(key, modifiers));
                }
                Message::Paste(text) => raw.events.push(Event::Paste(text)),
                Message::Copy => raw.events.push(Event::Copy),
                Message::Cut => raw.events.push(Event::Cut),
                Message::Dark(dark) => self.system_dark = Some(dark),
                other => self.news.push(other),
            }
        }
        if let Some(since) = self.closed {
            if now - since > 0.3 {
                // Closed by the user, who wants to read.
                (self.closed, self.keyboard.0) = (None, false);
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        raw.safe_area_insets = Some(egui::SafeAreaInsets(self.edges));
        raw.system_theme = self.system_dark.map(|d| if d { egui::Theme::Dark } else { egui::Theme::Light });
        if self.typing.is_busy() {
            // They could move the cursor away from where it was typed.
            std::mem::swap(&mut self.held, &mut touches);
        }
        // A finger can be gone already, and then it was not held.
        self.touches.apply(ctx, raw, &touches, !self.held.is_empty());
        if raw.events.iter().any(|e| matches!(e, egui::Event::PointerButton { button: egui::PointerButton::Secondary, pressed: true, .. })) {
            self.ask(Ask::Held);
        }
    }

    /// Passes on what a frame led to.
    fn output(&mut self, ctx: &egui::Context, tab: Option<&crate::workspace::Tab>) {
        for command in ctx.output(|o| o.commands.clone()) {
            match command {
                OutputCommand::CopyText(text) => self.ask(Ask::Copy(text)),
                OutputCommand::OpenUrl(url) => self.ask(Ask::Open(url.url)),
                _ => {}
            }
        }
        // The toolkit has its own way to the keyboard, which closes it whenever a button is pressed.
        ctx.output_mut(|o| o.ime = None);
        let field = self.typing.after(ctx, tab);
        let typing = self.typing.field.is_some();
        if let Some(field) = field {
            self.ask(Ask::Field(field));
        }
        // Pressing a button takes the focus away for a moment.
        let now = ctx.input(|i| i.time);
        self.idle = if typing { None } else { Some(self.idle.map_or((now, 0), |(since, frames)| (since, frames + 1))) };
        let gone = self.idle.is_some_and(|(since, frames)| now - since > 0.25 && frames > 2);
        if gone {
            self.typing.give_up();
        }
        if self.typing.is_busy() {
            ctx.request_repaint();
        }
        if typing && !self.keyboard.0 {
            self.keyboard.0 = true;
            self.ask(Ask::Keyboard(true));
        } else if self.keyboard.0 && gone {
            self.keyboard.0 = false;
            self.ask(Ask::Keyboard(false));
        } else if self.keyboard.0 && !typing {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let dark = ctx.theme() == egui::Theme::Dark;
        if self.dark.replace(dark) != Some(dark) {
            self.ask(Ask::Dark(dark));
        }
    }
}

/// Folders with notes that Obsidian and others made.
fn vaults_in(places: &[PathBuf]) -> Vec<PathBuf> {
    let folders = |p: &PathBuf| -> Vec<PathBuf> { std::fs::read_dir(p).map_or(Vec::new(), |d| d.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()) };
    let mut all: Vec<PathBuf> = places.iter().flat_map(folders).filter(|p| p.join(".obsidian").is_dir()).collect();
    all.sort();
    all.dedup();
    all
}

impl App {
    /// Call before the first frame.
    pub fn on_phone(&mut self, ctx: &egui::Context, phone: Phone) {
        self.phone = Some(phone);
        theme::for_fingers(ctx);
        if self.settings_file.as_ref().is_some_and(|f| !f.exists()) {
            self.settings.theme = Theme::System;
            theme::apply(ctx, Theme::System);
        }
        // It would start behind the keyboard, which opens for a note that is only to be read.
        self.focus_editor = false;
    }

    /// Opens a vault among those of the app, and makes it if it is not there.
    fn open_own(&mut self, ctx: &egui::Context, name: &str) {
        let Some(phone) = &self.phone else { return };
        let name: String = name.rsplit('/').find(|p| !p.is_empty()).unwrap_or("Notes").chars().filter(|c| !matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control()).collect();
        let name = name.trim_matches(['.', ' ']);
        let path = phone.home.join(if name.is_empty() { "Notes" } else { name });
        match std::fs::create_dir_all(&path) {
            Ok(()) => self.open_vault(ctx, &path),
            Err(e) => self.vault_error = Some(format!("Could not make {}: {e}", path.display())),
        }
        self.focus_editor = false;
    }

    /// Fills in how to sync from a link that another device shows. The user has yet to confirm it.
    fn use_link(&mut self, ctx: &egui::Context, link: &str) -> bool {
        let Some((config, _)) = ape_sync::Config::from_link(link) else { return false };
        if self.workspace.is_none() {
            self.open_own(ctx, &config.folder);
        }
        let Some(w) = &self.workspace else { return false };
        self.bucket = bucket::Form::new(None, &w.root);
        self.bucket.read_link(link);
        (self.overlay, self.dialog) = (None, Some(Dialog::Settings { page: Page::Sync, filter: String::new(), capture: None }));
        true
    }

    /// What the system said since the last frame. Returns whether to go on.
    pub(super) fn news(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(phone) = &mut self.phone else { return };
        let news = std::mem::take(&mut phone.news);
        let keys = std::mem::take(&mut phone.keys);
        ctx.input_mut(|i| i.events.extend(keys));
        phone.typing.before(ctx, self.workspace.as_mut().and_then(|w| w.tabs.get_mut(w.active)));
        if let Some(swipe) = phone.touches.swiped() {
            phone.drawer = match (phone.drawer, swipe) {
                (None, Swipe::Right) => Some(Drawer::Left),
                (None, Swipe::Left) => Some(Drawer::Right),
                (Some(Drawer::Left), Swipe::Left) | (Some(Drawer::Right), Swipe::Right) => None,
                (now, _) => now,
            };
        }
        for message in news {
            match message {
                Message::Link(link) if link.starts_with("ape://sync") => {
                    if !self.use_link(ctx, &link) {
                        self.say("That link is damaged. Show it again on the other device.");
                    }
                }
                Message::Access(true) => {
                    let shared = PathBuf::from("/storage/emulated/0");
                    self.phone.as_mut().unwrap().found = Some(vaults_in(&[shared.clone(), shared.join("Documents"), shared.join("Obsidian")]));
                }
                Message::Folder(path) => {
                    self.open_vault(ctx, &path);
                    self.focus_editor = false;
                }
                Message::Access(false) => self.say("Without that, only vaults of this app can be opened."),
                // The rest is about notes, so it waits until there are some.
                other if self.workspace.is_none() => self.phone.as_mut().unwrap().news.push(other),
                Message::Link(link) => match link.trim_start_matches("ape://") {
                    "new" => actions.push(Action::Run(Command::NewNote)),
                    "today" => actions.push(Action::Run(Command::DailyNote)),
                    "capture" => actions.push(Action::Run(Command::Capture)),
                    "search" => actions.push(Action::Run(Command::Switcher)),
                    _ => self.say("This link leads nowhere here"),
                },
                Message::Share(text) => actions.push(Action::Dialog(Dialog::Capture { text, task: false })),
                Message::ShareFile(file) => {
                    if self.workspace.as_ref().unwrap().tab().is_none_or(|t| t.is_plain()) {
                        self.daily(Then::Attach(file));
                    } else {
                        self.attach_shared(&file);
                    }
                }
                Message::Back => self.back(ctx, actions),
                // Saves at the end of the frame, which can have something typed in it.
                Message::Pause => self.phone.as_mut().unwrap().leaving = true,
                Message::Resume => {
                    if let Some(w) = &mut self.workspace {
                        w.scan();
                    }
                    if self.sync.age().is_none_or(|a| a > Duration::from_secs(15)) {
                        // Another device may have been used in the meantime.
                        self.synced.1 = Instant::now().checked_sub(Duration::from_secs(60)).or(self.synced.1);
                    }
                }
                _ => {}
            }
        }
    }

    fn say(&mut self, text: &str) {
        match &mut self.workspace {
            Some(w) => w.notice = Some(text.into()),
            None => self.vault_error = Some(text.into()),
        }
    }

    /// The system's back button: closes what is on top, then goes back through the notes.
    fn back(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let phone = self.phone.as_mut().unwrap();
        if egui::Popup::is_any_open(ctx) {
            egui::Popup::close_all(ctx);
        } else if self.overlay.is_some() || self.dialog.is_some() {
            actions.push(Action::Dismiss);
        } else if phone.sheets.open.take().is_some() || phone.drawer.take().is_some() {
            // That was it.
        } else if self.graph.is_some() {
            self.graph = None;
        } else if self.find.shown {
            self.find.shown = false;
        } else {
            let w = self.workspace.as_mut().unwrap();
            let was = (w.active, w.tab().map(|t| t.path.clone()));
            w.travel(true);
            if was == (w.active, w.tab().map(|t| t.path.clone())) {
                phone.ask(Ask::Leave);
            }
        }
    }

    /// Saves everything when the app is left. What was typed goes into the text one by one, so that can
    /// take a few frames more, and there is no time to wait for it later.
    pub(super) fn leave(&mut self, ctx: &egui::Context) {
        let Some(phone) = self.phone.as_mut().filter(|p| p.leaving) else { return };
        // Without a field, the rest is never typed.
        let field = ctx.memory(|m| m.focused()).is_some_and(|id| selection(ctx, id).is_some());
        phone.leaving = field && (phone.typing.is_busy() || !phone.keys.is_empty());
        if phone.leaving {
            ctx.request_repaint();
        } else if self.place.as_ref().is_some_and(|p| !p.by_hand) {
            return self.start_sync(false, false);
        }
        if let Some(w) = &mut self.workspace {
            w.save_all();
        }
    }

    pub(super) fn end_phone(&mut self, ctx: &egui::Context) {
        if let Some(phone) = &mut self.phone {
            phone.output(ctx, self.workspace.as_ref().and_then(|w| w.tab()));
        }
    }

    /// One thing at a time: the note, with everything else on top of it when asked for.
    pub(super) fn phone_layout(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        let c = look.colors;
        let screen = ctx.content_rect();
        let covered = self.overlay.is_some() || self.dialog.is_some();
        // These fill the screen.
        let page = self.overlay.is_some() || matches!(self.dialog, Some(Dialog::Settings { .. }));
        let phone = self.phone.as_ref().unwrap();
        let (drawer, drawn, sheet) = (phone.drawer, phone.drawn.1, phone.sheets.is_shown());
        let (graph, canvas) = (self.graph.is_some(), self.workspace.as_ref().and_then(|w| w.tab()).is_some_and(|t| t.is_canvas()));
        touch::begin(&ctx, Some(screen).filter(|_| !covered && !sheet && (drawer.is_some() || !graph && !canvas)));
        // Behind the edges as well, up to the end of the screen.
        ui.painter().rect_filled(ctx.viewport_rect(), 0.0, if page { c.panel } else { c.side });
        // What covers the app leaves out the edges, which have to look as dark.
        let shade = if page { 0.0 } else if covered { 100.0 } else { 110.0 * drawn };
        ui.painter().rect_filled(ctx.viewport_rect(), 0.0, egui::Color32::from_black_alpha(shade as u8));
        // The toolkit leaves the edges to the app.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(screen));
        let bar = |id: &'static str, top: bool| (if top { egui::Panel::top(id) } else { egui::Panel::bottom(id) }).exact_size(50.0).resizable(false).frame(egui::Frame::new().fill(c.side).inner_margin(egui::Margin::symmetric(4, 0)));
        bar("phone top", true).show(ui, |ui| self.top_bar(ui, look, actions));
        let typing = self.phone.as_ref().unwrap().keyboard.0;
        let editing = self.workspace.as_ref().and_then(|w| w.tab()).is_some_and(|t| ctx.memory(|m| m.has_focus(editor_id(&t.path))) || self.focus_editor && !t.reading);
        if editing && !covered && !graph {
            bar("phone keys", false).show(ui, |ui| self.toolbar(ui, actions));
        } else if !typing && !covered {
            bar("phone bottom", false).show(ui, |ui| self.bottom_bar(ui, actions));
        } else if typing && !covered {
            // The line with the button that pastes goes here.
            egui::Panel::bottom("phone paste").exact_size(PASTE).resizable(false).frame(egui::Frame::new()).show(ui, |_| {});
        }
        // The edges at the sides go on with the note.
        let beside = Rect::from_x_y_ranges(ctx.viewport_rect().x_range(), ui.available_rect_before_wrap().y_range());
        if beside.width() > screen.width() && !page {
            ui.painter().with_clip_rect(beside).rect_filled(beside, 0.0, c.panel);
            ui.painter().with_clip_rect(beside).rect_filled(beside, 0.0, egui::Color32::from_black_alpha(shade as u8));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(c.panel)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !covered && !sheet && drawer.is_none() {
                if graph {
                    touch::direct(ui, ui.max_rect());
                } else if canvas {
                    touch::held(ui, ui.max_rect());
                } else {
                    touch::edit(&ctx, ui.max_rect());
                }
            }
            if let Some(w) = &self.workspace {
                messages(ui, w, actions);
            }
            self.notes(ui, look, None, actions);
        });
        if typing && !editing && self.phone.as_ref().unwrap().typing.field.is_some() {
            self.paste_button(&ctx);
        }
        self.drawer(&ctx, screen, look, actions);
        self.sheet(&ctx, screen, look, actions);
    }

    fn top_bar(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let c = kit::colors(ui);
        let w = self.workspace.as_ref().unwrap();
        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if kit::button(ui, icon::MENU, "Files and more", false).clicked() {
                self.phone.as_mut().unwrap().drawer = Some(Drawer::Left);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if let Some(tab) = w.tab().filter(|_| self.graph.is_none()) {
                    if kit::button(ui, icon::ELLIPSIS_VERTICAL, "More", false).clicked() {
                        self.phone.as_mut().unwrap().sheets.open = Some(Sheet::Note);
                    }
                    if !tab.is_canvas() {
                        let (icon, name) = if tab.reading { (icon::SQUARE_PEN, "Edit") } else { (icon::BOOK_OPEN, "Read") };
                        if kit::button(ui, icon, name, false).clicked() {
                            actions.push(Action::Run(Command::Reading));
                        }
                    }
                }
                if self.place.is_some() {
                    let failed = matches!(self.sync.last, Some(Err(_)));
                    let button = kit::button(ui, if failed { icon::TRIANGLE_ALERT } else { icon::REFRESH_CW }, if failed { "Not synced" } else { "Sync" }, self.sync.is_running());
                    if button.clicked() {
                        actions.push(Action::Run(Command::Sync));
                    }
                }
                let tab = w.tab().filter(|_| self.graph.is_none());
                if let Some(tab) = tab.filter(|t| !t.is_plain() && (look.title || t.says_name())) {
                    // The note says its name itself.
                    if tab.dirty {
                        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 42.0), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.0, c.dim);
                    }
                    return;
                }
                let title = if self.graph.is_some() { "Graph" } else { w.tab().map_or("", |t| t.title()) };
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                let dirty = w.tab().is_some_and(|t| t.dirty);
                let text = kit::galley(ui, title, theme::bold(16.0), c.bright, rect.width() - 24.0);
                let folder = w.tab().filter(|_| self.graph.is_none()).and_then(|t| t.path.rsplit_once('/')).map_or("", |p| p.0);
                let lift = if folder.is_empty() { 0.0 } else { 8.0 };
                ui.painter().galley(pos2(rect.left() + 6.0, rect.center().y - text.size().y / 2.0 - lift), text.clone(), c.bright);
                if !folder.is_empty() {
                    let folder = kit::galley(ui, folder, egui::FontId::proportional(12.0), c.dim, rect.width() - 24.0);
                    ui.painter().galley(pos2(rect.left() + 6.0, rect.center().y + 3.0), folder, c.dim);
                }
                if dirty {
                    ui.painter().circle_filled(pos2(rect.left() + 16.0 + text.size().x, rect.center().y - lift), 3.0, c.dim);
                }
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Go to another note than {title}")));
                if response.clicked() {
                    actions.push(Action::Run(Command::Switcher));
                }
            });
        });
        let edge = ui.max_rect().expand2(vec2(4.0, 0.0));
        ui.painter().hline(edge.x_range(), edge.bottom(), egui::Stroke::new(1.0, c.line));
    }

    fn bottom_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let c = kit::colors(ui);
        let w = self.workspace.as_ref().unwrap();
        let items = [
            (icon::SEARCH, "Go to note", Command::Switcher),
            (icon::CALENDAR_DAYS, "Today's note", Command::DailyNote),
            (icon::PLUS, "New note", Command::NewNote),
            (icon::TERMINAL, "All commands", Command::Palette),
        ];
        let space = ui.max_rect();
        let wide = space.width() / 5.0;
        for n in 0..5 {
            let place = Rect::from_center_size(pos2(space.left() + wide * (n as f32 + 0.5), space.center().y), vec2(42.0, 42.0));
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(n));
            if let Some((icon, name, command)) = items.get(n) {
                if *command == Command::NewNote {
                    // What is done most is the easiest to find.
                    let (rect, response) = ui.allocate_exact_size(place.size(), Sense::click());
                    ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(50.0, 36.0)), 12.0, c.accent.gamma_multiply(if kit::over(&response) { 0.32 } else { 0.18 }));
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, kit::icon_font(22.0), c.accent);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *name));
                    if response.clicked() {
                        actions.push(Action::Run(*command));
                    }
                    continue;
                }
                if kit::button(ui, *icon, name, false).clicked() {
                    actions.push(Action::Run(*command));
                }
                continue;
            }
            let (rect, response) = ui.allocate_exact_size(place.size(), Sense::click());
            let square = Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0));
            ui.painter().rect_stroke(square, 5.0, egui::Stroke::new(1.6, c.muted), egui::StrokeKind::Middle);
            ui.painter().text(square.center(), egui::Align2::CENTER_CENTER, w.tabs.len(), theme::bold(12.0), c.muted);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Open notes"));
            if response.clicked() {
                self.phone.as_mut().unwrap().sheets.open = Some(Sheet::Tabs);
            }
        }
        let edge = space.expand2(vec2(4.0, 0.0));
        ui.painter().hline(edge.x_range(), edge.top(), egui::Stroke::new(1.0, c.line));
    }

    /// What keyboards of phones lack, above the keyboard.
    fn toolbar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let c = kit::colors(ui);
        let selected = self.workspace.as_ref().and_then(|w| w.tab()).is_some_and(|t| !t.selection.is_empty());
        let phone = self.phone.as_mut().unwrap();
        // It keeps the focus in the note.
        let pressed = std::cell::Cell::new(false);
        let mut hide = false;
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            hide = kit::button(ui, icon::KEYBOARD_OFF, "Hide keyboard", false).clicked();
            let rect = ui.available_rect_before_wrap();
            touch::wide(ui, rect);
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                egui::ScrollArea::horizontal().id_salt("keys").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let mut key = |ui: &mut Ui, icon, name: &str, event: Event| {
                        if kit::button(ui, icon, name, false).clicked() {
                            phone.keys.push(event);
                            pressed.set(true);
                        }
                    };
                    if selected {
                        key(ui, icon::SCISSORS, "Cut", Event::Cut);
                        key(ui, icon::COPY, "Copy", Event::Copy);
                    }
                    let mut paste = kit::button(ui, icon::PASTE, "Paste", false).clicked();
                    key(ui, icon::UNDO, "Undo", key_event(Key::Z, Modifiers::COMMAND));
                    key(ui, icon::REDO, "Redo", key_event(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT));
                    let mut run = |ui: &mut Ui, icon, name: &str, command| {
                        if kit::button(ui, icon, name, false).clicked() {
                            actions.push(Action::Run(command));
                            pressed.set(true);
                        }
                    };
                    run(ui, icon::BRACKETS, "Link", Command::InsertLink);
                    run(ui, icon::SQUARE_CHECK, "Checkbox", Command::ToggleTask);
                    run(ui, icon::LIST, "Bullet list", Command::Bullets);
                    key(ui, icon::INDENT, "Indent", key_event(Key::Tab, Modifiers::NONE));
                    key(ui, icon::OUTDENT, "Unindent", key_event(Key::Tab, Modifiers::SHIFT));
                    run(ui, icon::BOLD, "Bold", Command::Bold);
                    run(ui, icon::ITALIC, "Italic", Command::Italic);
                    run(ui, icon::HIGHLIGHTER, "Highlight", Command::Highlight);
                    run(ui, icon::HEADING, "Heading", Command::Heading);
                    key(ui, icon::HASH, "Tag", Event::Text("#".into()));
                    run(ui, icon::ARROW_UP, "Move line up", Command::LineUp);
                    run(ui, icon::ARROW_DOWN, "Move line down", Command::LineDown);
                    run(ui, icon::TABLE, "Table", Command::NewTable);
                    if std::mem::take(&mut paste) {
                        phone.ask(Ask::Paste);
                        pressed.set(true);
                    }
                });
            });
        });
        let edge = ui.max_rect().expand2(vec2(4.0, 0.0));
        ui.painter().hline(edge.x_range(), edge.top(), egui::Stroke::new(1.0, c.line));
        self.focus_editor |= pressed.get();
        if hide {
            self.focus_editor = false;
            ui.memory_mut(|m| m.focused().inspect(|id| m.surrender_focus(*id)));
        }
    }

    /// For fields that are not notes, such as those for keys: a line above the keyboard.
    fn paste_button(&mut self, ctx: &egui::Context) {
        let focused = ctx.memory(|m| m.focused());
        let screen = ctx.content_rect();
        egui::Area::new("paste".into()).fixed_pos(pos2(screen.left(), screen.bottom() - PASTE)).constrain(false).order(egui::Order::Tooltip).show(ctx, |ui| {
            let c = kit::colors(ui);
            let (rect, _) = ui.allocate_exact_size(vec2(screen.width(), PASTE), Sense::hover());
            // Behind the edges at the sides as well.
            let wide = Rect::from_x_y_ranges(ctx.viewport_rect().x_range(), rect.y_range());
            ui.set_clip_rect(wide);
            ui.painter().rect_filled(wide, 0.0, c.side);
            ui.painter().hline(wide.x_range(), rect.top(), egui::Stroke::new(1.0, c.line));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 2.0))).layout(egui::Layout::left_to_right(Align::Center)));
            let text = |ui: &mut Ui, name: &str, color| ui.add(egui::Button::new(RichText::new(name).size(15.0).color(color)).frame(false).min_size(vec2(72.0, 40.0))).clicked();
            if text(&mut ui, "Paste", c.text) {
                if let Some(id) = focused {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
                self.phone.as_mut().unwrap().ask(Ask::Paste);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if text(ui, "Done", c.accent) {
                    ctx.memory_mut(|m| m.focused().inspect(|id| m.surrender_focus(*id)));
                }
            });
        });
    }

    fn drawer(&mut self, ctx: &egui::Context, screen: Rect, look: &Look, actions: &mut Vec<Action>) {
        let c = look.colors;
        let wide = (screen.width() * 0.84).min(340.0);
        let phone = self.phone.as_mut().unwrap();
        let open = phone.drawer;
        let (side, part) = &mut phone.drawn;
        if let Some(open) = open {
            *side = open;
        }
        if let Some(way) = phone.touches.sideways() {
            // It is where the finger is.
            if open.is_none() {
                *side = if way > 0.0 { Drawer::Left } else { Drawer::Right };
            }
            let way = if *side == Drawer::Left { way } else { -way };
            *part = (if open.is_some() { 1.0 } else { 0.0 } + way / wide).clamp(0.0, 1.0);
        } else {
            *part = approach(ctx, *part, if open.is_some() { 1.0 } else { 0.0 });
        }
        let (side, part) = phone.drawn;
        if part > 0.0 {
            let whole = ctx.viewport_rect();
            let left = if side == Drawer::Left { screen.left() - wide * (1.0 - part) } else { screen.right() - wide * part };
            let area = |id: &'static str| egui::Area::new(Id::new(id)).order(egui::Order::Middle).constrain(false);
            let behind = area("drawer shade").fixed_pos(whole.min).show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(whole.size(), Sense::click());
                ui.painter().rect_filled(rect, 0.0, egui::Color32::from_black_alpha((110.0 * part) as u8));
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close sidebar"));
                response.clicked()
            });
            if behind.inner {
                self.phone.as_mut().unwrap().drawer = None;
            }
            let below = if self.phone.as_ref().unwrap().keyboard.0 { PASTE } else { 0.0 };
            let rect = Rect::from_min_size(pos2(left, screen.top()), vec2(wide, screen.height() - below));
            let shown = area("drawer").fixed_pos(rect.min).show(ctx, |ui| {
                ui.set_clip_rect(whole);
                ui.set_min_size(rect.size());
                let edge = if side == Drawer::Left { Rect::from_min_max(pos2(whole.left(), whole.top()), pos2(rect.right(), whole.bottom())) } else { Rect::from_min_max(pos2(rect.left(), whole.top()), whole.max) };
                ui.painter().rect_filled(edge, 0.0, c.side);
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))));
                ui.set_clip_rect(rect);
                let before = actions.len();
                if side == Drawer::Left {
                    ui.add_space(6.0);
                    self.side_panel(&mut ui, actions);
                } else if let Some(w) = &self.workspace {
                    ui.add_space(8.0);
                    context(&mut ui, w, &mut self.form, look, actions);
                }
                // What was chosen is under it, except for menus, after which the list goes on.
                actions[before..].iter().any(|a| !matches!(a, Action::Toggle(_) | Action::Scan | Action::Sheet(_) | Action::Click(Click::TaskIn(..) | Click::Set(..))))
            });
            ctx.move_to_top(shown.response.layer_id);
            if shown.inner {
                self.phone.as_mut().unwrap().drawer = None;
            }
        }
    }

    /// How to get to notes on a phone that has none yet.
    pub(super) fn phone_welcome(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let c = kit::colors(ui);
        self.news(&ctx, &mut Vec::new());
        touch::begin(&ctx, None);
        ui.painter().rect_filled(ctx.viewport_rect(), 0.0, c.side);
        if self.workspace.is_some() {
            return ctx.request_repaint();
        }
        let mut open = None;
        let phone = self.phone.as_mut().unwrap();
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(ctx.content_rect()));
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(22, 0))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space((ui.available_height() * 0.1).max(16.0));
                ui.label(RichText::new("Ape").font(theme::bold(32.0)).color(c.bright));
                ui.label(RichText::new("Notes that are yours, on every device").size(15.0).color(c.muted));
                let part = |ui: &mut Ui, title: &str, about: &str| {
                    ui.add_space(26.0);
                    ui.label(RichText::new(title).font(theme::bold(17.0)).color(c.bright));
                    if !about.is_empty() {
                        ui.add(egui::Label::new(RichText::new(about).size(13.5).color(c.muted)).wrap());
                    }
                    ui.add_space(8.0);
                };
                let own: Vec<PathBuf> = std::fs::read_dir(&phone.home).map_or(Vec::new(), |d| d.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).filter(|p| p.is_dir()).collect());
                let known = self.settings_file.as_ref().map(|f| sessions(f).into_keys().filter(|p| p.is_dir() && !own.contains(p)).collect::<Vec<_>>()).unwrap_or_default();
                if !own.is_empty() || !known.is_empty() {
                    part(ui, "Your vaults", "");
                    for path in own.iter().chain(&known) {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        if (Row { title: &name, icon: Some(icon::FOLDER), ..Row::default() }).show(ui).clicked() {
                            open = Some(path.clone());
                        }
                    }
                }
                part(ui, "Get notes from another device", "In Ape on the computer, open Settings, Sync, “Set up another device”, and scan the code with the camera of this phone. A link works as well:");
                let field = ui.add(egui::TextEdit::singleline(&mut phone.link).hint_text("ape://sync#…").desired_width(f32::INFINITY).margin(FIELD));
                if field.changed() && phone.link.trim_end().len() > 20 {
                    phone.news.push(Message::Link(std::mem::take(&mut phone.link).trim().to_owned()));
                    ctx.request_repaint();
                }
                part(ui, "Start with an empty vault", "It can be synced later.");
                if kit::primary(ui, "Create a vault").clicked() {
                    open = Some(phone.home.join("Notes"));
                }
                part(ui, "Use a folder on this phone", "Such as a vault of Obsidian. The notes stay where they are.");
                match &phone.found {
                    None => {
                        if ui.button(if cfg!(target_os = "ios") { "Choose a folder" } else { "Look for vaults" }).clicked() {
                            phone.ask(Ask::Access);
                        }
                    }
                    Some(found) => {
                        for path in found {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            if (Row { title: &name, icon: Some(icon::FOLDER), ..Row::default() }).show(ui).clicked() {
                                open = Some(path.clone());
                            }
                        }
                        if found.is_empty() {
                            kit::empty(ui, "There is none in the main folder, nor in Documents.");
                        }
                    }
                }
                if let Some(e) = &self.vault_error {
                    ui.add_space(12.0);
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.add_space(40.0);
            });
        });
        if phone.keyboard.0 {
            self.paste_button(&ctx);
        }
        if let Some(path) = open {
            if path.parent() == self.phone.as_ref().map(|p| p.home.as_path()) {
                self.open_own(&ctx, &path.file_name().unwrap_or_default().to_string_lossy());
            } else {
                self.open_vault(&ctx, &path);
            }
        }
        self.end_phone(&ctx);
    }
}
