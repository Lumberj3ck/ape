use crate::editor::{self, ACCENT};
use crate::workspace::{RowKind, Workspace};
use eframe::egui::{self, Align, Color32, Key, Modifiers, RichText, Ui};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use vellum_core::fuzzy;

pub struct App {
    pub workspace: Option<Workspace>,
    /// Set to print the time to the first frame and exit.
    pub measure_from: Option<Instant>,
    overlay: Option<Overlay>,
    cache: editor::Cache,
    focus_editor: bool,
    was_focused: bool,
    vault_input: String,
    vault_error: Option<String>,
}

struct Overlay {
    kind: OverlayKind,
    query: String,
    selected: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum OverlayKind {
    Switcher,
    Search,
}

/// What the user did, applied once drawing is finished.
enum Action {
    Open(String, Option<usize>),
    Create(String),
    Untitled,
    Follow,
    Toggle(String),
    Activate(usize),
    Close(usize),
    Save(usize),
    Reload(usize),
    Overwrite(usize),
    Discard(usize),
    Overlay(OverlayKind),
    CloseOverlay,
}

impl App {
    pub fn new(ctx: &egui::Context, vault: Option<PathBuf>) -> App {
        ctx.set_theme(egui::Theme::Dark);
        ctx.style_mut_of(egui::Theme::Dark, |s| {
            s.visuals.panel_fill = Color32::from_rgb(30, 32, 34);
            s.visuals.window_fill = Color32::from_rgb(38, 41, 43);
            s.visuals.selection.bg_fill = Color32::from_rgb(48, 84, 76);
            s.visuals.hyperlink_color = ACCENT;
            s.spacing.item_spacing.y = 4.0;
            s.interaction.selectable_labels = false;
        });
        let mut app = App {
            workspace: None,
            measure_from: None,
            overlay: None,
            cache: Default::default(),
            focus_editor: false,
            was_focused: true,
            vault_input: String::new(),
            vault_error: None,
        };
        if let Some(vault) = vault {
            app.vault_input = vault.to_string_lossy().into_owned();
            app.open_vault(ctx, &vault);
        }
        app
    }

    fn open_vault(&mut self, ctx: &egui::Context, path: &Path) {
        let ctx = ctx.clone();
        match Workspace::open_vault(path, Arc::new(move || ctx.request_repaint())) {
            Ok(w) => {
                if !cfg!(test) && let Err(e) = remember(&w.root) {
                    eprintln!("vellum: could not remember this vault: {e}");
                }
                self.workspace = Some(w);
                self.vault_error = None;
            }
            Err(e) => self.vault_error = Some(format!("Could not open {}: {e}", path.display())),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(w) = &mut self.workspace else {
            self.welcome(ui);
            return;
        };
        w.poll();
        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            w.scan();
        }
        self.was_focused = focused;

        let mut actions = shortcuts(&ctx, w, self.overlay.is_some());
        egui::Panel::left("files").default_size(250.0).size_range(160.0..=480.0).show(ui, |ui| files(ui, w, &mut actions));
        egui::Panel::right("context").default_size(240.0).size_range(160.0..=480.0).show(ui, |ui| context(ui, w, &mut actions));
        egui::CentralPanel::default().show(ui, |ui| {
            tabs(ui, w, &mut actions);
            messages(ui, w, &mut actions);
            let active = w.active;
            if let Some(tab) = w.tabs.get_mut(active) {
                let focus = std::mem::take(&mut self.focus_editor) && self.overlay.is_none();
                if editor::show(ui, tab, &mut self.cache, focus) {
                    actions.push(Action::Follow);
                }
            } else {
                ui.centered_and_justified(|ui| {
                    ui.weak("Ctrl+O  open a note\n\nCtrl+N  new note\n\nCtrl+Shift+F  search");
                });
            }
        });
        if let Some(overlay) = &mut self.overlay {
            overlay.show(&ctx, w, &mut actions);
        }
        for action in actions {
            self.apply(action);
        }
        let w = self.workspace.as_mut().unwrap();
        if let Some(wait) = w.autosave() {
            ctx.request_repaint_after(wait);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !w.save_all() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    fn apply(&mut self, action: Action) {
        let w = self.workspace.as_mut().unwrap();
        match action {
            Action::Open(path, at) => w.open(&path, at),
            Action::Create(name) => w.create(&name),
            Action::Untitled => w.create_untitled(),
            Action::Follow => w.follow_link(),
            Action::Toggle(path) => return w.toggle_folder(&path),
            Action::Activate(i) => w.active = i,
            Action::Close(i) => w.close(i),
            Action::Save(i) => {
                w.save(i);
            }
            Action::Reload(i) => w.reload(i),
            Action::Overwrite(i) => {
                w.overwrite(i);
            }
            Action::Discard(i) => w.discard(i),
            Action::Overlay(kind) => {
                self.overlay = Some(Overlay { kind, query: String::new(), selected: 0 });
                w.found = None;
                return;
            }
            Action::CloseOverlay => {}
        }
        self.overlay = None;
        self.focus_editor = true;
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

fn remember(root: &Path) -> std::io::Result<()> {
    let Some(file) = crate::last_vault_file() else { return Ok(()) };
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(file, root.as_os_str().as_encoded_bytes())
}

fn shortcuts(ctx: &egui::Context, w: &Workspace, overlay: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    ctx.input_mut(|i| {
        // Longer combinations first: egui lets a shorter one match with Shift held.
        if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
            actions.push(Action::Overlay(OverlayKind::Search));
        }
        if i.consume_key(Modifiers::COMMAND, Key::O) {
            actions.push(Action::Overlay(OverlayKind::Switcher));
        }
        if i.consume_key(Modifiers::COMMAND, Key::N) {
            actions.push(Action::Untitled);
        }
        if !overlay && w.tab().is_some() {
            if i.consume_key(Modifiers::COMMAND, Key::S) {
                actions.push(Action::Save(w.active));
            }
            if i.consume_key(Modifiers::COMMAND, Key::W) {
                actions.push(Action::Close(w.active));
            }
            if i.consume_key(Modifiers::ALT, Key::Enter) {
                actions.push(Action::Follow);
            }
        }
        if overlay && i.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(Action::CloseOverlay);
        }
    });
    actions
}

fn files(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let name = w.root.file_name().map_or("Vault".into(), |n| n.to_string_lossy());
        ui.strong(name);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.button("New").on_hover_text("Ctrl+N").clicked() {
                actions.push(Action::Untitled);
            }
        });
    });
    ui.separator();
    if w.is_loading() {
        ui.weak("Indexing…");
        return;
    }
    if w.rows.is_empty() {
        ui.weak("No notes yet");
        return;
    }
    let open = w.tab().map(|t| t.path.as_str());
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, w.rows.len(), |ui, range| {
        for row in &w.rows[range] {
            let indent = "    ".repeat(row.depth);
            let (label, selected) = match &row.kind {
                RowKind::Folder { open, .. } => (format!("{indent}{} {}", if *open { "⏷" } else { "⏵" }, row.name), false),
                RowKind::File(i) => (format!("{indent}{}", row.name), open == Some(&w.index.entries[*i].path)),
            };
            let button = egui::Button::selectable(selected, label).truncate();
            if ui.add_sized([ui.available_width(), height], button.right_text("")).clicked() {
                match &row.kind {
                    RowKind::Folder { path, .. } => actions.push(Action::Toggle(path.clone())),
                    RowKind::File(i) => {
                        let entry = &w.index.entries[*i];
                        if entry.note.is_some() {
                            actions.push(Action::Open(entry.path.clone(), None));
                        }
                    }
                }
            }
        }
    });
}

fn context(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    let Some(tab) = w.tab() else { return };
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(6.0);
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
        let backlinks = w.index.find(&tab.path).map_or(&[][..], |i| w.index.backlinks(i));
        ui.strong(format!("Backlinks ({})", backlinks.len()));
        let mut last = None;
        for b in backlinks {
            // One line per note, leading to its first link here.
            if last.replace(b.source) == Some(b.source) {
                continue;
            }
            let entry = &w.index.entries[b.source];
            if ui.add(egui::Button::new(RichText::new(entry.name()).color(ACCENT)).frame(false).truncate()).clicked() {
                let at = entry.note.as_ref().map(|n| n.links[b.link].offset as usize);
                actions.push(Action::Open(entry.path.clone(), at));
            }
        }
    });
}

fn tabs(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    if w.tabs.is_empty() {
        return;
    }
    egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
        ui.horizontal(|ui| {
            for (i, tab) in w.tabs.iter().enumerate() {
                let title = if tab.dirty { format!("{} •", tab.title()) } else { tab.title().to_owned() };
                let button = ui.selectable_label(i == w.active, title).on_hover_text(&tab.path);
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

struct Item {
    title: String,
    detail: String,
    action: Action,
}

impl Overlay {
    fn show(&mut self, ctx: &egui::Context, w: &mut Workspace, actions: &mut Vec<Action>) {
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
                let hint = match self.kind {
                    OverlayKind::Switcher => "Find or create a note…",
                    OverlayKind::Search => "Search in all notes…",
                };
                let input = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(hint).desired_width(f32::INFINITY));
                input.request_focus();
                if input.changed() {
                    self.selected = 0;
                    if self.kind == OverlayKind::Search {
                        w.search(self.query.clone());
                    }
                }
                let mut items = self.items(w);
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
                    if items.is_empty() && !name.is_empty() {
                        ui.weak(match self.kind {
                            OverlayKind::Switcher => "No match. Enter creates this note.",
                            OverlayKind::Search if w.found.as_ref().is_some_and(|f| f.query == self.query) => "No results",
                            OverlayKind::Search => "Searching…",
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

    fn items(&self, w: &Workspace) -> Vec<Item> {
        match self.kind {
            OverlayKind::Switcher => fuzzy(&w.index, self.query.trim(), 50)
                .into_iter()
                .map(|i| &w.index.entries[i])
                .filter(|e| e.note.is_some())
                .map(|e| Item {
                    title: e.name().to_owned(),
                    detail: e.path.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_owned()),
                    action: Action::Open(e.path.clone(), None),
                })
                .collect(),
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
        let root = root.to_owned();
        let mut h = Harness::builder().with_size([1200.0, 800.0]).with_pixels_per_point(1.0).wgpu().build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| App::new(ui.ctx(), Some(root.clone()))).show(ui);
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

    /// `VELLUM_SHOTS=dir cargo test screenshots -- --ignored` renders the window to PNG files.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn screenshots() {
        let out = PathBuf::from(std::env::var_os("VELLUM_SHOTS").expect("set VELLUM_SHOTS"));
        let d = vault();
        let mut h = start(d.path());
        h.set_pixels_per_point(2.0);
        h.state_mut().as_mut().unwrap().workspace.as_mut().unwrap().open("Welcome.md", None);
        h.get_by_label_contains("⏵ Projects").click();
        h.run_steps(6);
        h.render().unwrap().save(out.join("editor.png")).unwrap();
        press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
        type_text(&mut h, "welcome");
        until(&mut h, |w| w.found.as_ref().is_some_and(|f| f.query == "welcome"));
        h.render().unwrap().save(out.join("search.png")).unwrap();
    }
}
