//! The reading view: a note as it is meant to look.

use crate::addons::Addons;
use crate::base;
use crate::fold;
use crate::formula;
use crate::icon;
use crate::kit::{self, Behind};
use crate::obsidian::Obsidian;
use crate::query;
use crate::images::{Images, Picture, is_picture};
use crate::theme::{LINE, Look, bold};
use crate::workspace::{Tab, section};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{self, Color32, CursorIcon, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use ape_core::{Align, Block, Footnote, Index, Inline, Item, Look as Style, Shown, Target, Value, document, document_with, parse};

/// Next to what is in the cell of a table.
const PAD: f32 = 12.0;

/// Notes inside notes inside notes.
const DEPTH: usize = 4;

#[derive(Default)]
pub struct Reader {
    shown: Option<(String, u64, Shared)>,
    look: Option<Look>,
    /// Heights of blocks at a width, so that those out of sight need no layout.
    heights: HashMap<usize, (f32, f32)>,
    /// Whether to go to the footnotes.
    down: bool,
    memory: Memory,
}

impl Memory {
    /// Whether pictures are still on their way.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub fn busy(&self) -> bool {
        self.images.busy()
    }
}

type Shared = Rc<Vec<Block>>;

/// What drawing needs to know about everything else.
pub struct Env<'a> {
    pub addons: &'a mut Addons,
    pub root: &'a Path,
    pub index: &'a Arc<Index>,
    pub look: &'a Look,
    /// What Obsidian's settings say.
    pub vault: &'a Obsidian,
}

/// What stays while blocks are drawn.
#[derive(Default)]
pub struct Memory {
    images: Images,
    embeds: HashMap<String, (i64, Option<Shared>)>,
    /// Callouts that were opened or closed.
    turned: HashSet<egui::Id>,
    /// How wide the content of table cells is.
    cells: HashMap<egui::Id, f32>,
    bases: HashMap<egui::Id, base::State>,
    queries: HashMap<egui::Id, query::State>,
    searches: HashMap<egui::Id, query::Search>,
}

/// The mouse, for blocks that lie on something else that handles it.
#[derive(Clone, Copy, Default)]
pub struct Pointer {
    pub at: Option<Pos2>,
    pub clicked: bool,
}

/// Draws blocks on top of something else, such as a card. Text cannot be selected there.
pub fn blocks(ui: &mut Ui, blocks: &[Block], env: &mut Env, memory: &mut Memory, from: Option<usize>, pointer: Pointer) -> Option<Click> {
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look: env.look, memory, depth: 0, click: None, over: Some(pointer), whole: false, all: blocks, done: false };
    ui.spacing_mut().item_spacing.y = 0.0;
    draw.blocks(ui, blocks);
    draw.click
}

/// Draws a part of a note for a PDF file, and returns where its blocks are.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn page(ui: &mut Ui, all: &[Block], part: Range<usize>, env: &mut Env, memory: &mut Memory, from: Option<usize>) -> Vec<Rect> {
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look: env.look, memory, depth: 0, click: None, over: Some(Pointer::default()), whole: false, all, done: false };
    ui.spacing_mut().item_spacing.y = 0.0;
    part.map(|i| ui.push_id(i, |ui| ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        draw.block(ui, &all[i], i == 0);
    }).response.rect).inner).collect()
}

/// Fills a card with a picture or a note.
pub fn file(ui: &mut Ui, entry: usize, part: Option<&str>, env: &mut Env, memory: &mut Memory, pointer: Pointer) -> Option<Click> {
    let target = env.index.entries[entry].path.clone();
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from: Some(entry), look: env.look, memory, depth: 0, click: None, over: Some(pointer), whole: true, all: &[], done: false };
    ui.spacing_mut().item_spacing.y = 0.0;
    draw.entry(ui, entry, part, "", &target);
    draw.click
}

/// Shows what a link leads to while the mouse rests on it.
pub fn preview(response: &egui::Response, target: &str, env: &mut Env, memory: &mut Memory, from: Option<usize>) {
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look: env.look, memory, depth: 0, click: None, over: Some(Pointer::default()), whole: true, all: &[], done: false };
    draw.preview(response, target);
}

#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// A link in the vault, possibly with `#part`.
    Vault(String),
    Web(String),
    Tag(String),
    /// A file by its path in the vault, and a part of it or nothing.
    File(String, String),
    /// The footnotes at the end.
    Notes,
    /// The byte offset of a checkbox.
    Task(usize),
    /// A task in any note: its path, where it is, and what it says.
    TaskIn(String, usize, String),
    /// A place in a file.
    At(String, usize),
    /// A property of a note gets another value, or goes away.
    Set(String, String, Option<Value>),
}

/// Whether the name of a note is above it. One that starts with it does not need it twice.
pub fn titled(tab: &Tab, look: &Look) -> bool {
    look.title && !tab.is_plain() && !tab.says_name()
}

pub fn title_id(path: &str) -> egui::Id {
    egui::Id::new(("title", path))
}

/// The name of a note above it, which is changed by writing there. Returns whether to go on in the
/// text.
pub fn title(ui: &mut Ui, tab: &mut Tab, look: &Look, width: f32) -> bool {
    let id = title_id(&tab.path);
    let c = look.colors;
    let size = look.heading(1);
    let mut done = false;
    if ui.memory(|m| m.has_focus(id)) {
        ui.input_mut(|i| {
            for event in &mut i.events {
                // Neither files nor links can have these.
                if let egui::Event::Text(t) | egui::Event::Paste(t) = event {
                    t.retain(|c| !c.is_control() && !"\\/:*?\"<>|#^[]".contains(c));
                }
            }
            i.events.retain(|e| !matches!(e, egui::Event::Text(t) | egui::Event::Paste(t) if t.is_empty()));
            let mut key = |k| i.consume_key(egui::Modifiers::NONE, k);
            done = key(egui::Key::Enter) || key(egui::Key::Tab) || key(egui::Key::ArrowDown);
            if key(egui::Key::Escape) {
                (tab.naming, done) = (None, true);
            }
        });
    }
    let mut name = tab.naming.clone().unwrap_or_else(|| tab.title().to_owned());
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = LayoutJob::simple(text.as_str().to_owned(), look.text(size, true), c.heads[0], wrap);
        if let Some(part) = job.sections.first_mut() {
            part.format.line_height = Some((size * 1.3).round());
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let edit = egui::TextEdit::multiline(&mut name).id(id).frame(Frame::NONE).margin(0).desired_rows(1).desired_width(width);
    let mut output = edit.hint_text(RichText::new("Name").font(look.text(size, true))).layouter(&mut layouter).show(ui);
    ui.add_space((look.size * 0.3).round());
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::TextInput);
        node.set_label(format!("Name of {}", tab.title()));
    });
    if std::mem::take(&mut tab.name_now) {
        output.response.request_focus();
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(name.chars().count()));
        output.state.cursor.set_char_range(Some(all));
        output.state.store(ui.ctx(), id);
        tab.naming = Some(name);
    } else if !done && output.response.has_focus() {
        tab.naming = Some(name);
    }
    // Escape and Tab are handled here.
    let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    if done {
        output.response.surrender_focus();
    }
    done
}

/// A `.base` file on its own.
pub fn base(ui: &mut Ui, tab: &Tab, reader: &mut Reader, env: &mut Env) -> Option<Click> {
    let memory = &mut reader.memory;
    let state = memory.bases.entry(egui::Id::new(("base", &tab.path))).or_default();
    let mut place = base::Place { root: env.root, index: env.index, look: env.look, images: &mut memory.images, this: env.index.find(&tab.path), name: None, embedded: false, plain: false };
    Frame::new().inner_margin(12).show(ui, |ui| ui.push_id(&tab.path, |ui| base::show(ui, &tab.text, state, &mut place)).inner).inner
}

pub fn show(ui: &mut Ui, tab: &mut Tab, reader: &mut Reader, env: &mut Env) -> Option<Click> {
    let look = env.look;
    if reader.shown.as_ref().is_none_or(|(p, v, _)| *p != tab.path || *v != tab.version) {
        reader.shown = Some((tab.path.clone(), tab.version, Rc::new(joined(document_with(&tab.text, look.strict)))));
        reader.heights.clear();
    }
    if reader.look.replace(*look).is_none_or(|l| l != *look) {
        reader.heights.clear();
    }
    let blocks = reader.shown.as_ref().unwrap().2.clone();
    let jump = tab.jump.take().map(|at| {
        fold::open(&mut tab.folds, &tab.text, &tab.note.headings, at);
        // The last heading at or before the place asked for.
        blocks.iter().rposition(|b| matches!(b, Block::Heading { offset, .. } if *offset <= at)).unwrap_or(0)
    });
    let jump = if std::mem::take(&mut reader.down) { Some(blocks.len() - 1) } else { jump };
    let from = env.index.find(&tab.path);
    let titled = titled(tab, look);
    let mut toggle = None;
    // The level of the folded heading that hides what comes.
    let mut under = None;
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look, memory: &mut reader.memory, depth: 0, click: None, over: None, whole: false, all: &blocks, done: false };
    egui::ScrollArea::vertical().id_salt(("reader", &tab.path)).auto_shrink(false).show(ui, |ui| {
        let space = ui.available_width();
        // As wide as in the editor, so that nothing moves when changing between them.
        let width = (space - if kit::phone(ui) { 44.0 } else { kit::margins(space) }).clamp(120.0, look.width);
        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((space - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                if titled {
                    title(ui, tab, look, width);
                }
                for (i, block) in blocks.iter().enumerate() {
                    let heading = match block {
                        Block::Heading { level, offset, .. } => Some((*level, *offset)),
                        _ => None,
                    };
                    if under.is_some_and(|under| heading.is_none_or(|(level, _)| level > under)) {
                        continue;
                    }
                    let folded = heading.is_some_and(|(_, at)| tab.folds.contains(&at));
                    under = heading.filter(|_| folded).map(|(level, _)| level);
                    let known = reader.heights.get(&i).filter(|(w, _)| *w == width).map(|(_, h)| *h);
                    if let (Some(height), None) = (known, jump)
                        && !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, vec2(width, height)))
                    {
                        ui.allocate_space(vec2(width, height));
                        continue;
                    }
                    let rect = ui.push_id(i, |ui| ui.vertical(|ui| {
                        ui.set_width(width);
                        draw.block(ui, block, i == 0 && !titled);
                    }).response.rect).inner;
                    reader.heights.insert(i, (width, rect.height()));
                    if let Some((level, at)) = heading
                        && (folded || fold::section(&tab.text, &tab.note.headings, at).is_some())
                    {
                        // Without the space above it.
                        let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - look.heading(level) * 1.5), rect.max);
                        if fold::arrow(ui, line, folded, false, ui.id().with(("fold", at)), look) {
                            toggle = Some(at);
                        }
                    }
                    if jump == Some(i) {
                        ui.scroll_to_rect(rect, Some(egui::Align::TOP));
                    }
                }
                ui.add_space(120.0);
            });
        });
    });
    let mut click = draw.click;
    if click == Some(Click::Notes) {
        (reader.down, click) = (true, None);
        ui.ctx().request_repaint();
    }
    if let Some(at) = toggle {
        tab.fold(at);
        ui.ctx().request_repaint();
    }
    click
}

struct Draw<'a> {
    addons: &'a mut Addons,
    root: &'a Path,
    index: &'a Arc<Index>,
    /// The note being drawn, which links are relative to.
    from: Option<usize>,
    look: &'a Look,
    memory: &'a mut Memory,
    depth: usize,
    click: Option<Click>,
    /// Set where something underneath handles the mouse.
    over: Option<Pointer>,
    /// Whether a file fills the whole space, without a line and title of its own.
    whole: bool,
    /// The whole note, with its footnotes at the end.
    all: &'a [Block],
    /// Whether this is about something that is done.
    done: bool,
}

impl Draw<'_> {
    fn blocks(&mut self, ui: &mut Ui, blocks: &[Block]) {
        for (i, block) in blocks.iter().enumerate() {
            ui.push_id(i, |ui| self.block(ui, block, i == 0));
        }
    }

    /// Draws something with another look.
    fn with(&mut self, look: &Look, draw: impl FnOnce(&mut Draw)) {
        let mut inner = Draw { look, addons: self.addons, memory: self.memory, click: None, ..*self };
        draw(&mut inner);
        let click = inner.click;
        self.click = self.click.take().or(click);
    }

    fn block(&mut self, ui: &mut Ui, block: &Block, first: bool) {
        let size = self.look.size;
        let c = self.look.colors;
        if !first {
            ui.add_space(match block {
                Block::Heading { level, .. } => size * if *level <= 2 { 1.5 } else { 1.2 },
                _ => size * 0.75,
            });
        }
        match block {
            Block::Properties(all) => {
                Frame::new().inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 10 }).show(ui, |ui| {
                    let widest = (ui.available_width() - 160.0).max(80.0);
                    egui::Grid::new("properties").min_row_height(0.0).num_columns(2).spacing([28.0, 7.0]).show(ui, |ui| {
                        for (name, value) in all {
                            ui.label(RichText::new(name).color(c.muted).size(size - 1.5).line_height(Some(((size - 1.5) * LINE).round())));
                            let value = document(value);
                            match &value[..] {
                                [Block::Paragraph(text)] => {
                                    ui.vertical(|ui| {
                                        ui.set_max_width(widest);
                                        self.text(ui, text, size - 1.5, false);
                                    });
                                }
                                _ => {
                                    ui.label("");
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            Block::Heading { level, text, .. } => {
                let bright = c.heads[usize::from(level.clamp(&1, &6) - 1)];
                let colored = Look { colors: crate::theme::Colors { bright, ..c }, ..*self.look };
                self.with(&colored, |draw| draw.text(ui, text, colored.heading(*level), true));
            }
            Block::Paragraph(text) => self.text(ui, text, size, false),
            Block::List { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(size * 0.2);
                    }
                    ui.push_id(i, |ui| self.item(ui, item, start.map(|s| s + i as u64)));
                }
            }
            Block::Quote(blocks) => {
                let r = Frame::new().inner_margin(Margin { left: 16, ..Margin::ZERO }).show(ui, |ui| self.blocks(ui, blocks)).response.rect;
                ui.painter().vline(r.left() + 2.0, r.y_range(), Stroke::new(2.0, c.accent));
            }
            Block::Callout { kind, title, folded, body } => self.callout(ui, kind, title, *folded, body),
            Block::Code { language, text } if language == "base" => self.base(ui, text, None, false),
            Block::Code { language, text } if language == "query" => {
                let id = ui.id().with("search");
                let mut search = self.memory.searches.remove(&id).unwrap_or_default();
                if let Some((path, at)) = search.show(ui, text, self.root, self.index, self.look) {
                    self.click = Some(Click::At(path, at));
                }
                self.memory.searches.insert(id, search);
            }
            Block::Code { language, text } if language == "mermaid" => self.diagram(ui, text),
            Block::Code { language, text } if matches!(language.as_str(), "tasks" | "dataview") => self.query(ui, language, text),
            Block::Code { language, text } => {
                // An add-on's answer can hold a block for another one, but not without end.
                if self.depth < DEPTH && let Some(drawn) = self.addons.block(language, text, self.root, self.index) {
                    match drawn {
                        Ok(blocks) => {
                            let mut inner = Draw { depth: self.depth + 1, addons: self.addons, memory: self.memory, click: None, ..*self };
                            inner.blocks(ui, &blocks);
                            let click = inner.click;
                            self.click = self.click.take().or(click);
                        }
                        Err(e) => {
                            ui.colored_label(ui.visuals().error_fg_color, e);
                        }
                    }
                    return;
                }
                let r = Frame::new().fill(c.code).corner_radius(8).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if kit::paper(ui) {
                        ui.add(egui::Label::new(highlight(language, text, self.look)).selectable(false).wrap());
                        return;
                    }
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        ui.add(egui::Label::new(highlight(language, text, self.look)).selectable(self.over.is_none()).extend());
                    });
                });
                if ui.rect_contains_pointer(r.response.rect) {
                    let corner = egui::Rect::from_min_size(r.response.rect.right_top() + vec2(-34.0, 6.0), vec2(28.0, 28.0));
                    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner));
                    if kit::button(&mut corner, icon::COPY, "Copy", false).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                }
            }
            Block::Table { align, rows } => {
                let table = ui.id();
                let widths = self.columns(ui, rows, size - 0.5);
                let shown = egui::ScrollArea::horizontal().show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    let start = ui.cursor().min;
                    let wide = widths.iter().map(|w| w + PAD * 2.0).sum::<f32>();
                    let (mut top, mut tops) = (start.y, Vec::new());
                    for (i, row) in rows.iter().enumerate() {
                        let (mut left, mut high) = (start.x + PAD, 0.0f32);
                        for (n, (cell, &column)) in row.iter().zip(&widths).enumerate() {
                            let share = match align.get(n) {
                                Some(Align::Center) => 0.5,
                                Some(Align::Right) => 1.0,
                                _ => 0.0,
                            };
                            // The width of what is in it comes from the last time it was drawn.
                            let id = table.with((i, n));
                            let old = self.memory.cells.get(&id).copied().unwrap_or(0.0);
                            let space = Rect::from_min_size(pos2(left, top + 6.0), vec2(column, 0.0)).translate(vec2(((column - old) * share).max(0.0), 0.0));
                            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(space).id_salt((i, n)).layout(egui::Layout::top_down(egui::Align::Min)));
                            self.text(&mut inside, cell, size - 0.5, i == 0);
                            let used = inside.min_rect();
                            high = high.max(used.height());
                            left += column + PAD * 2.0;
                            if share > 0.0 && used.width() != old {
                                self.memory.cells.insert(id, used.width());
                                ui.ctx().request_discard("a table cell got another width");
                            }
                        }
                        top += high.max((size * LINE).round()) + 12.0;
                        tops.push(top);
                    }
                    let (area, _) = ui.allocate_exact_size(vec2(wide, top - start.y), Sense::hover());
                    let area = area.shrink(0.5);
                    let line = Stroke::new(1.0, c.grid);
                    ui.painter().rect_stroke(area, 3.0, line, egui::StrokeKind::Inside);
                    let mut x = start.x;
                    for w in &widths[..widths.len().max(1) - 1] {
                        x += w + PAD * 2.0;
                        ui.painter().vline(x, area.y_range(), line);
                    }
                    for y in &tops[..tops.len().max(1) - 1] {
                        ui.painter().hline(area.x_range(), *y, line);
                    }
                });
                if shown.content_size.x > shown.inner_rect.width() + 1.0 {
                    crate::touch::wide(ui, shown.inner_rect);
                }
            }
            Block::Math(tex) => match formula::get(ui.ctx(), tex, true) {
                Some(formula) => {
                    let space = ui.available_width();
                    let full = formula.width * size;
                    // One that is a little too wide is made smaller, and others can be moved.
                    let size = if full > space { size * (space / full).max(0.7) } else { size };
                    let area = vec2(formula.width * size, (formula.height + formula.depth) * size + 8.0);
                    let draw = |ui: &mut Ui| {
                        let (rect, response) = ui.allocate_exact_size(vec2(area.x.max(space), area.y), Sense::click());
                        let at = pos2(rect.center().x - area.x / 2.0, rect.top() + 4.0 + formula.height * size);
                        formula::paint(ui, tex, true, at, size, c.text);
                        if self.over.is_none() {
                            response.context_menu(|ui| {
                                if ui.button("Copy as TeX").clicked() {
                                    ui.ctx().copy_text(tex.clone());
                                    ui.close();
                                }
                            });
                        }
                    };
                    if area.x > space + 1.0 {
                        let shown = egui::ScrollArea::horizontal().show(ui, draw);
                        crate::touch::wide(ui, shown.inner_rect);
                    } else {
                        draw(ui);
                    }
                }
                None => {
                    ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(crate::math::plain(tex)).size(size + 2.0).color(c.text)).selectable(self.over.is_none())));
                }
            },
            Block::Footnotes(all) => {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, c.line));
                let smaller = Look { size: size - 1.5, ..*self.look };
                let mut inner = Draw { look: &smaller, addons: self.addons, memory: self.memory, click: None, ..*self };
                for (i, note) in all.iter().enumerate() {
                    let item = Item { task: None, blocks: note.blocks.clone() };
                    ui.push_id(i, |ui| inner.item(ui, &item, Some(i as u64 + 1)));
                    ui.add_space(size * 0.2);
                }
                let click = inner.click;
                self.click = self.click.take().or(click);
            }
            Block::Rule => {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, c.line));
            }
        }
    }

    /// How wide the columns of a table are. Together they fill the space, and only if that is too
    /// little, the widest are made narrower.
    fn columns(&self, ui: &Ui, rows: &[Vec<Vec<Inline>>], size: f32) -> Vec<f32> {
        let mut widths = vec![0.0f32; rows.iter().map(Vec::len).max().unwrap_or(0)];
        for (i, row) in rows.iter().enumerate() {
            for (cell, width) in row.iter().zip(&mut widths) {
                let (mut text, mut most) = (String::new(), 0.0f32);
                let mut more = 2.0;
                for part in cell {
                    match part {
                        Inline::Text { text: t, look, .. } => {
                            text += t;
                            more += if look.code { kit::CHIP * 2.0 + t.len() as f32 } else { 0.0 };
                        }
                        Inline::Break => text.push('\n'),
                        Inline::Embed { .. } => most = 160.0,
                    }
                }
                let strong = i == 0 || cell.iter().any(|t| matches!(t, Inline::Text { look, .. } if look.strong));
                let text = ui.painter().layout_no_wrap(text, self.look.text(size, strong), Color32::PLACEHOLDER);
                *width = width.max(most.max(text.size().x + more).ceil());
            }
        }
        let space = ui.available_width() - PAD * 2.0 * widths.len() as f32 - 1.0;
        // On paper, there is no way to see what is too wide.
        fit(&mut widths, space, if kit::paper(ui) { 30.0 } else { 90.0 });
        widths
    }

    fn item(&mut self, ui: &mut Ui, item: &Item, number: Option<u64>) {
        let (size, c) = (self.look.size, self.look.colors);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mark_width = if number.is_some() { size * 1.9 } else { size * 1.5 };
            let line = vec2(mark_width, (size * LINE).round());
            let clickable = item.task.is_some() && self.depth == 0;
            let (rect, response) = ui.allocate_exact_size(line, if clickable { Sense::click() } else { Sense::hover() });
            let painter = ui.painter();
            // Letters sit a little above the middle of their line.
            let rect = rect.translate(vec2(0.0, -size * 0.07));
            let middle = egui::pos2(rect.left() + size * 0.6, rect.center().y);
            match (item.task, number) {
                (Some((done, offset)), _) => {
                    let square = egui::Rect::from_center_size(middle, egui::Vec2::splat(size * 0.95));
                    task_box(painter, square, done, &c);
                    if clickable && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.click = Some(Click::Task(offset));
                    }
                }
                (None, Some(n)) => {
                    let at = egui::pos2(rect.left() + size * 1.5, rect.center().y);
                    painter.text(at, egui::Align2::RIGHT_CENTER, format!("{n}."), self.look.text(size, false), c.dim);
                }
                (None, None) => {
                    painter.circle_filled(middle, size * 0.16, c.dim);
                }
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                for (i, block) in item.blocks.iter().enumerate() {
                    // Items and the lists inside them stay close together.
                    let close = i == 0 || matches!(block, Block::List { .. });
                    if i > 0 && close {
                        ui.add_space(size * 0.2);
                    }
                    // What is below a task can still be open.
                    let done = i == 0 && matches!(item.task, Some(('x' | 'X' | '-', _)));
                    let before = self.done;
                    self.done = done || (before && item.task.is_none());
                    ui.push_id(i, |ui| self.block(ui, block, close));
                    self.done = before;
                }
            });
        });
    }

    fn callout(&mut self, ui: &mut Ui, kind: &str, title: &[Inline], folded: Option<bool>, body: &[Block]) {
        let color = match kind {
            "tip" | "hint" | "important" => Color32::from_rgb(38, 166, 154),
            "success" | "check" | "done" => Color32::from_rgb(76, 175, 80),
            "question" | "help" | "faq" | "warning" | "caution" | "attention" => Color32::from_rgb(230, 145, 40),
            "failure" | "fail" | "missing" | "danger" | "error" | "bug" => Color32::from_rgb(229, 83, 80),
            "example" => Color32::from_rgb(140, 110, 220),
            "quote" | "cite" | "details" => Color32::from_rgb(140, 145, 150),
            "abstract" | "summary" | "tldr" => Color32::from_rgb(30, 170, 200),
            _ => Color32::from_rgb(66, 140, 220),
        };
        let sign = match kind {
            "tip" | "hint" | "important" => icon::FLAME,
            "success" | "check" | "done" => icon::CIRCLE_CHECK,
            "question" | "help" | "faq" => icon::CIRCLE_HELP,
            "warning" | "caution" | "attention" => icon::TRIANGLE_ALERT,
            "failure" | "fail" | "missing" | "danger" | "error" => icon::CIRCLE_X,
            "bug" => icon::BUG,
            "example" => icon::LIST,
            "quote" | "cite" => icon::QUOTE,
            "todo" => icon::SQUARE_CHECK,
            "abstract" | "summary" | "tldr" => icon::TEXT,
            _ => icon::INFO,
        };
        let id = ui.id().with("fold");
        let open = folded.is_none_or(|f| f == self.memory.turned.contains(&id)) || kit::paper(ui);
        let size = self.look.size;
        let frame = Frame::new().fill(color.gamma_multiply(0.11)).corner_radius(8).inner_margin(Margin::symmetric(16, 12));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let head = ui.horizontal_top(|ui| {
                let sign_at = |ui: &mut Ui, sign, size: f32| {
                    let (rect, _) = ui.allocate_exact_size(vec2(size + 2.0, (self.look.size * LINE).round()), Sense::hover());
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, sign, kit::icon_font(size), color);
                };
                if kind != "details" {
                    sign_at(ui, sign, size * 1.1);
                }
                if folded.is_some() {
                    sign_at(ui, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, size * 0.9);
                }
                let colored = Look { colors: crate::theme::Colors { bright: color, ..self.look.colors }, ..*self.look };
                self.with(&colored, |draw| draw.text(ui, title, size, true));
            });
            if folded.is_some() {
                let head = ui.interact(head.response.rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if head.clicked() && !self.memory.turned.remove(&id) {
                    self.memory.turned.insert(id);
                }
            }
            if open && !body.is_empty() {
                ui.add_space(size * 0.4);
                self.blocks(ui, body);
            }
        });
    }

    /// Draws a paragraph, with pictures and embedded notes on lines of their own, or next to the
    /// text if they are at a side.
    fn text(&mut self, ui: &mut Ui, all: &[Inline], size: f32, strong: bool) {
        let mut run = Run::default();
        // Lines end before more text only, since pictures start a line anyway.
        let mut ends = 0;
        let mut beside: Option<Beside> = None;
        for (i, part) in all.iter().enumerate() {
            if let Inline::Text { .. } = part {
                for _ in 0..std::mem::take(&mut ends) {
                    if run.chars > 0 {
                        run.add("\n", self.format(&Style::default(), false, size, strong));
                    }
                }
            }
            match part {
                Inline::Text { text, look, link } => {
                    let start = run.chars;
                    if look.math && let Some(formula) = formula::get(ui.ctx(), text, false) {
                        let format = self.format(look, link.is_some(), size, strong);
                        // It is copied as it is written.
                        let source = format!("${text}$");
                        formula::placeholder(&mut run.job, &source, formula.width * size, formula::line_height(&formula, size));
                        run.chars += source.chars().count();
                        run.formulas.push((start, text.clone(), size, format.color));
                    } else {
                        let shown = if look.math { crate::math::plain(text) } else { text.clone() };
                        run.add(&shown, self.format(look, link.is_some(), size, strong));
                    }
                    let click = match link {
                        Some(Target::Vault(t)) => Some(Click::Vault(t.clone())),
                        Some(Target::Web(t)) => Some(Click::Web(t.clone())),
                        Some(Target::Note(name)) => {
                            run.notes.push((start..run.chars, name.clone()));
                            Some(Click::Notes)
                        }
                        None if look.tag => Some(Click::Tag(text.trim_start_matches('#').to_owned())),
                        None => None,
                    };
                    if let Some(click) = click {
                        run.links.push((start..run.chars, click));
                    }
                }
                Inline::Break => ends += 1,
                Inline::Embed { target, label } => {
                    self.flow(ui, std::mem::take(&mut run), &mut beside);
                    ends = 0;
                    clear(ui, &mut beside);
                    let side = side(target, label).filter(|s| *s != Side::Center && !self.whole);
                    if let Some(side) = side && let Some((texture, full)) = self.photo(ui, target) {
                        let space = ui.available_width();
                        let photo = photo_size(full, label, space);
                        if photo.x < space * 0.72 {
                            let left = if side == Side::Left { ui.cursor().left() } else { ui.cursor().left() + space - photo.x };
                            let area = Rect::from_min_size(pos2(left, ui.cursor().top() + 4.0), photo);
                            egui::Image::new((texture.id(), photo)).corner_radius(4).paint_at(ui, area);
                            beside = Some(Beside { area, side });
                            continue;
                        }
                    }
                    ui.push_id(("embed", i), |ui| self.embed(ui, target, label));
                }
            }
        }
        self.flow(ui, run, &mut beside);
        clear(ui, &mut beside);
    }

    /// Draws text next to a picture as far as that goes down, and the rest below it.
    fn flow(&mut self, ui: &mut Ui, run: Run, beside: &mut Option<Beside>) {
        let Some(Beside { area, side }) = beside.as_ref().filter(|_| !run.job.text.trim().is_empty()) else { return self.run(ui, run) };
        const GAP: f32 = 20.0;
        let (top, space) = (ui.cursor().top(), ui.available_rect_before_wrap());
        let lines = if *side == Side::Left { area.right() + GAP..=space.right() } else { space.left()..=area.left() - GAP };
        let mut job = run.job.clone();
        job.wrap.max_width = lines.end() - lines.start();
        let galley = ui.painter().layout_job(job);
        let high = area.bottom() - top;
        // A line that is mostly next to the picture still belongs there.
        let fit = galley.rows.iter().take_while(|r| r.rect().center().y < high).count();
        let chars = galley.rows[..fit].iter().map(|r| r.char_count_including_newline().0).sum();
        let (first, rest) = if fit < galley.rows.len() { run.split(chars) } else { (run, Run::default()) };
        let narrow = Rect::from_x_y_ranges(lines, top..=top + high.max(0.0));
        let mut next = ui.new_child(egui::UiBuilder::new().max_rect(narrow).id_salt("beside").layout(egui::Layout::top_down(egui::Align::Min)));
        self.run(&mut next, first);
        ui.add_space(next.min_rect().height());
        if !rest.job.text.is_empty() {
            clear(ui, beside);
            self.run(ui, rest);
        }
    }

    /// The picture that a link leads to, once it is loaded.
    fn photo(&mut self, ui: &Ui, target: &Target) -> Option<(egui::TextureHandle, egui::Vec2)> {
        let picture = match target {
            Target::Web(url) if self.look.web && !is_page(url) => self.memory.images.web(ui.ctx(), url),
            Target::Vault(target) => {
                let found = self.index.resolve(target.split('#').next()?, self.from?)?;
                let entry = &self.index.entries[found];
                if !is_picture(&entry.path) {
                    return None;
                }
                self.memory.images.get(ui.ctx(), &self.root.join(&entry.path), entry.version() as i64)
            }
            _ => return None,
        };
        if let Picture::Ready(texture, full) = picture { Some((texture.clone(), *full)) } else { None }
    }

    fn run(&mut self, ui: &mut Ui, mut run: Run) {
        if run.job.text.trim().is_empty() {
            return;
        }
        run.job.wrap.max_width = ui.available_width();
        let (at, galley, response) = egui::Label::new(run.job).selectable(self.over.is_none()).layout_in_ui(ui);
        let (hover, clicked) = self.over.map_or((response.hover_pos(), response.clicked()), |p| (p.at, p.clicked));
        let under = hover.filter(|p| ui.clip_rect().contains(*p)).and_then(|p| {
            let p = p - at;
            galley.rows.iter().any(|r| r.rect().contains(p.to_pos2())).then_some(())?;
            // The cursor goes to the nearest gap, which can be on either side of a letter.
            let place = galley.cursor_from_pos(p).index.0;
            run.links.iter().find(|(r, _)| r.contains(&place) || (r.end == place && place > r.start))
        });
        if let Some((_, click)) = under {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            if clicked {
                self.click = Some(click.clone());
            }
            if let (Click::Vault(target), 0) = (click, self.depth) {
                let target = target.clone();
                self.preview(&response, &target);
            }
        }
        if let (Some((range, Click::Notes)), 0) = (under, self.depth)
            && let Some((_, name)) = run.notes.iter().find(|n| n.0 == *range)
            && let Some(Block::Footnotes(all)) = self.all.last()
            && let Some(Footnote { blocks, .. }) = all.iter().find(|n| n.name == *name)
        {
            response.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(440.0);
                let mut inner = Draw { depth: DEPTH - 1, over: Some(Pointer::default()), addons: self.addons, memory: self.memory, click: None, ..*self };
                inner.blocks(ui, blocks);
            });
        }
        for (start, tex, size, color) in &run.formulas {
            // Its room comes after the first letter.
            if let Some((row, left)) = formula::place(&galley, *start) {
                let row = &galley.rows[row];
                formula::paint(ui, tex, false, pos2(at.x + left, formula::baseline(row, at.y, *size)), *size, *color);
            }
        }
        if kit::paper(ui) {
            let all = run.links.iter().filter_map(|(range, click)| if let Click::Web(url) = click { Some((range, url)) } else { None });
            let found: kit::Links = all.flat_map(|(range, url)| places(&galley, range).into_iter().map(move |r| (r.translate(at.to_vec2()), url.clone()))).collect();
            ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<kit::Links>(egui::Id::new("paper")).extend(found));
        }
        ui.painter().add(kit::boxes(ui, &galley, at, galley.size().x, &self.look.colors));
        if self.over.is_some() {
            ui.painter().galley(at, galley, self.look.colors.text);
            return;
        }
        LabelSelectionState::label_text_selection(ui, &response, at, galley, self.look.colors.text, Stroke::NONE);
    }

    fn format(&self, style: &Style, link: bool, size: f32, strong: bool) -> TextFormat {
        let c = &self.look.colors;
        let color = if let Some([r, g, b]) = style.color {
            Color32::from_rgb(r, g, b)
        } else if link || style.tag {
            c.accent
        } else if self.done {
            c.dim
        } else if strong || style.strong || style.highlight {
            c.bright
        } else {
            c.text
        };
        let mut format = TextFormat {
            font_id: if style.code {
                self.look.code(size - 1.5)
            } else {
                self.look.text(size, strong || style.strong)
            },
            line_height: Some((size * LINE).round()),
            color,
            italics: style.emphasis || style.math,
            strikethrough: if style.strike || self.done { Stroke::new(1.0, color) } else { Stroke::NONE },
            ..Default::default()
        };
        if style.raised || style.lowered {
            format.font_id.size *= 0.75;
            format.line_height = Some((size * 1.2).round());
            format.valign = if style.raised { egui::Align::TOP } else { egui::Align::BOTTOM };
        }
        if style.key {
            format.font_id = self.look.code(size - 2.5);
        }
        if style.highlight {
            kit::behind(&mut format, Behind::Highlight);
        } else if style.underline || link {
            kit::behind(&mut format, Behind::Under);
        } else if style.code || style.key {
            kit::behind(&mut format, Behind::Code);
        }
        format
    }

    fn link(&mut self, ui: &mut Ui, text: &str, click: Click) {
        let text = RichText::new(text).color(self.look.colors.accent).size(self.look.size);
        if ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.click = Some(click);
        }
    }

    fn preview(&mut self, response: &egui::Response, target: &str) {
        let (name, part) = target.split_once('#').map_or((target, None), |(n, p)| (n, Some(p)));
        let found = if name.is_empty() { self.from } else { self.from.and_then(|from| self.index.resolve(name, from)) };
        let Some(found) = found.filter(|f| self.index.entries[*f].note.is_some() || is_picture(&self.index.entries[*f].path)) else { return };
        response.clone().on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(440.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            // Notes inside of it are not drawn, only named.
            let mut inner = Draw { from: Some(found), depth: DEPTH - 1, whole: true, over: Some(Pointer::default()), addons: self.addons, memory: self.memory, click: None, ..*self };
            let area = egui::ScrollArea::vertical().max_height(320.0).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            area.show(ui, |ui| inner.entry(ui, found, part, "", target));
        });
    }

    fn query(&mut self, ui: &mut Ui, language: &str, source: &str) {
        let id = ui.id().with("query");
        let mut state = self.memory.queries.remove(&id).unwrap_or_default();
        state.update(language, source, self.index, self.from);
        let mut whole = state.whole || kit::paper(ui);
        match state.result() {
            Some(Ok(Shown::Files(base))) => self.base(ui, base, None, true),
            Some(Ok(Shown::Tasks(answer))) => {
                let (index, look) = (self.index.clone(), self.look);
                let chosen = query::tasks(ui, answer, &mut whole, &index, look, |ui, t| {
                    for block in document(&t.text) {
                        if let Block::Paragraph(text) = block { self.text(ui, &text, look.size, false) }
                    }
                });
                let path = |entry: usize| index.entries[entry].path.clone();
                match chosen {
                    Some(query::Chosen::Check(t)) => self.click = Some(Click::TaskIn(path(t.entry), t.offset, t.raw)),
                    Some(query::Chosen::Open(t)) => self.click = Some(Click::At(path(t.entry), t.offset)),
                    None => {}
                }
            }
            Some(Err(e)) => {
                Frame::new().fill(self.look.colors.code).corner_radius(8).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("This query cannot be answered: {e}")).color(ui.visuals().warn_fg_color));
                    ui.add_space(6.0);
                    ui.label(RichText::new(source.trim_end()).monospace().color(self.look.colors.muted));
                });
            }
            None => {}
        }
        state.whole = whole;
        self.memory.queries.insert(id, state);
    }

    fn base(&mut self, ui: &mut Ui, source: &str, name: Option<&str>, plain: bool) {
        let id = ui.id().with("base");
        let mut state = self.memory.bases.remove(&id).unwrap_or_default();
        let mut place = base::Place { root: self.root, index: self.index, look: self.look, images: &mut self.memory.images, this: self.from, name, embedded: true, plain };
        let frame = if plain { Frame::new() } else { Frame::new().stroke(Stroke::new(1.0, self.look.colors.line)).corner_radius(8).inner_margin(12) };
        let click = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            base::show(ui, source, &mut state, &mut place)
        }).inner;
        self.memory.bases.insert(id, state);
        self.click = self.click.take().or(click);
    }

    fn diagram(&mut self, ui: &mut Ui, source: &str) {
        match self.memory.images.diagram(ui.ctx(), source, self.look) {
            Picture::Loading => {
                ui.add(egui::Spinner::new());
            }
            Picture::Ready(texture, full) => {
                let size = *full * (ui.available_width() / full.x.max(1.0)).min(1.0);
                ui.vertical_centered(|ui| ui.add(egui::Image::new((texture.id(), size))));
            }
            Picture::Failed(why) => {
                let why = format!("This diagram cannot be drawn: {why}");
                Frame::new().fill(self.look.colors.code).corner_radius(8).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(why).color(ui.visuals().warn_fg_color));
                    ui.add_space(6.0);
                    ui.label(RichText::new(source.trim_end()).monospace().color(self.look.colors.muted));
                });
            }
        }
    }

    /// A picture with the size and at the side that the link to it asks for.
    fn picture(ui: &mut Ui, texture: &egui::TextureHandle, full: egui::Vec2, target: &Target, label: &str, whole: bool) {
        let space = ui.available_size();
        let size = if whole { full * (space.x / full.x).min(space.y / full.y) } else { photo_size(full, label, space.x) };
        let align = match side(target, label).filter(|_| !whole) {
            Some(Side::Center) => egui::Align::Center,
            Some(Side::Right) => egui::Align::Max,
            _ => egui::Align::Min,
        };
        let left = (space.x - size.x).max(0.0) * align.to_factor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(left);
            ui.add(egui::Image::new((texture.id(), size)).corner_radius(4));
        });
    }

    /// A file that has no picture, to be opened with another program.
    fn card(&mut self, ui: &mut Ui, name: &str, about: &str, click: Click) {
        let c = self.look.colors;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().min(420.0), 46.0), Sense::click());
        ui.painter().rect(rect, 8.0, if kit::over(&response) { c.hover } else { c.code }, Stroke::new(1.0, c.line), egui::StrokeKind::Inside);
        ui.painter().text(pos2(rect.left() + 24.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::FILE_TEXT, kit::icon_font(19.0), c.muted);
        let title = kit::galley(ui, name, FontId::proportional(14.0), c.text, rect.width() - 60.0);
        ui.painter().galley(pos2(rect.left() + 46.0, rect.top() + 6.0), title, c.text);
        ui.painter().text(pos2(rect.left() + 46.0, rect.bottom() - 7.0), egui::Align2::LEFT_BOTTOM, about, FontId::proportional(11.5), c.dim);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, name));
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.click = Some(click);
        }
    }

    fn embed(&mut self, ui: &mut Ui, target: &Target, label: &str) {
        let link = target;
        let target = match target {
            Target::Web(url) => {
                if self.look.web && !is_page(url) {
                    match self.memory.images.web(ui.ctx(), url) {
                        Picture::Loading => {
                            ui.add(egui::Spinner::new());
                            return;
                        }
                        Picture::Ready(texture, full) => {
                            let (texture, full) = (texture.clone(), *full);
                            Self::picture(ui, &texture, full, link, label, self.whole);
                            return;
                        }
                        Picture::Failed(_) => {}
                    }
                }
                let name = label.rsplit('|').next_back().filter(|l| l.parse::<f32>().is_err() && !l.is_empty()).unwrap_or(url);
                let site = url.split("//").nth(1).and_then(|u| u.split('/').next()).unwrap_or("On the web");
                return self.card(ui, name, site, Click::Web(url.clone()));
            }
            Target::Note(_) => return,
            Target::Vault(target) => target,
        };
        let (name, part) = target.split_once('#').map_or((target.as_str(), None), |(n, p)| (n, Some(p)));
        let found = if name.is_empty() { self.from } else { self.from.and_then(|from| self.index.resolve(name, from)) };
        let Some(found) = found else { return self.link(ui, &format!("{target} (not found)"), Click::Vault(target.clone())) };
        self.entry(ui, found, part, label, target);
    }

    fn entry(&mut self, ui: &mut Ui, found: usize, part: Option<&str>, label: &str, target: &str) {
        let c = self.look.colors;
        let entry = &self.index.entries[found];
        let version = entry.version() as i64;
        if entry.note.is_none() {
            if entry.path.ends_with(".base") {
                let key = entry.path.clone();
                if self.memory.embeds.get(&key).is_none_or(|(v, _)| *v != version) {
                    // Kept as a block of code, which is what it means when written in a note.
                    let blocks = std::fs::read_to_string(self.root.join(&entry.path)).ok().map(|text| Rc::new(vec![Block::Code { language: "base".into(), text }]));
                    self.memory.embeds.insert(key.clone(), (version, blocks));
                }
                match self.memory.embeds[&key].1.clone().as_deref().map(Vec::as_slice) {
                    Some([Block::Code { text, .. }]) => self.base(ui, text, part, false),
                    _ => self.link(ui, &entry.path, Click::Vault(target.to_owned())),
                }
                return;
            }
            if !is_picture(&entry.path) {
                let name = entry.path.rsplit('/').next().unwrap_or(&entry.path);
                let kind = name.rsplit_once('.').map_or("File".into(), |(_, e)| format!("{} file", e.to_uppercase()));
                return self.card(ui, name, &kind, Click::Vault(target.to_owned()));
            }
            match self.memory.images.get(ui.ctx(), &self.root.join(&entry.path), version) {
                Picture::Loading => {
                    ui.add(egui::Spinner::new());
                }
                Picture::Failed(why) => {
                    ui.colored_label(c.dim, format!("{}: {why}", entry.path));
                }
                Picture::Ready(texture, full) => {
                    let (texture, full) = (texture.clone(), *full);
                    Self::picture(ui, &texture, full, &Target::Vault(target.to_owned()), label, self.whole);
                }
            }
            return;
        }
        if self.depth >= DEPTH {
            return self.link(ui, target, Click::Vault(target.to_owned()));
        }
        let key = format!("{}#{}", entry.path, part.unwrap_or_default());
        if self.memory.embeds.get(&key).is_none_or(|(v, _)| *v != version) {
            let blocks = std::fs::read_to_string(self.root.join(&entry.path)).ok().and_then(|text| {
                let range = part.map_or(Some(0..text.len()), |p| section(&parse(&text), &text, p))?;
                let mut blocks = joined(document_with(&text[range], self.look.strict));
                blocks.retain(|b| !matches!(b, Block::Properties(_)));
                Some(Rc::new(blocks))
            });
            self.memory.embeds.insert(key.clone(), (version, blocks));
        }
        let blocks = self.memory.embeds[&key].1.clone();
        let whole = self.whole;
        let r = Frame::new().inner_margin(if whole { Margin::ZERO } else { Margin { left: 16, top: 4, bottom: 4, right: 0 } }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !whole {
                self.link(ui, &if let Some(p) = part { format!("{} › {}", entry.name(), p.trim_start_matches('^')) } else { entry.name().to_owned() }, Click::Vault(target.to_owned()));
            }
            let all = blocks.as_ref().map_or(&[][..], |b| b.as_slice());
            let mut inner = Draw { from: Some(found), depth: self.depth + 1, whole: false, all, done: false, addons: self.addons, memory: self.memory, click: None, ..*self };
            match blocks {
                Some(ref blocks) => inner.blocks(ui, blocks),
                None => {
                    ui.colored_label(c.dim, "This part of the note was not found");
                }
            }
            let click = inner.click;
            self.click = self.click.take().or(click);
        });
        if whole {
            return;
        }
        let rect = r.response.rect;
        ui.painter().vline(rect.left() + 1.0, rect.y_range(), Stroke::new(2.0, c.line));
    }
}

pub fn checkbox(painter: &egui::Painter, square: egui::Rect, done: bool, c: &crate::theme::Colors) {
    let stroke = Stroke::new(1.5, if done { c.accent } else { c.dim });
    painter.rect(square, 3.0, if done { c.accent } else { Color32::TRANSPARENT }, stroke, egui::StrokeKind::Inside);
    if done {
        let p = |x: f32, y: f32| square.min + square.size() * vec2(x, y);
        painter.line(vec![p(0.24, 0.52), p(0.43, 0.72), p(0.77, 0.3)], Stroke::new(1.8, c.panel));
    }
}

/// The box of a task. Besides the usual two, there are signs for tasks that are begun, given up,
/// moved and so on.
pub fn task_box(painter: &egui::Painter, square: Rect, state: char, c: &crate::theme::Colors) {
    let sign = |icon: char, color| _ = painter.text(square.center(), egui::Align2::CENTER_CENTER, icon, kit::icon_font(square.width() * 1.05), color);
    let orange = Color32::from_rgb(230, 145, 40);
    match state {
        ' ' => checkbox(painter, square, false, c),
        'x' | 'X' => checkbox(painter, square, true, c),
        '/' => {
            painter.rect_filled(Rect::from_min_max(square.min, pos2(square.center().x, square.bottom())), 3.0, c.accent);
            painter.rect_stroke(square, 3.0, Stroke::new(1.5, c.accent), egui::StrokeKind::Inside);
        }
        '-' => {
            painter.rect_filled(square, 3.0, c.dim);
            painter.hline(square.x_range().shrink(square.width() * 0.24), square.center().y, Stroke::new(1.8, c.panel));
        }
        '>' => sign(icon::ARROW_RIGHT, c.accent),
        '<' => sign(icon::CALENDAR, c.accent),
        '!' => sign(icon::TRIANGLE_ALERT, orange),
        '?' => sign(icon::CIRCLE_HELP, orange),
        'b' => sign(icon::BOOKMARK, c.accent),
        'i' => sign(icon::INFO, c.accent),
        '"' => sign(icon::QUOTE, c.muted),
        'I' | 'f' => sign(icon::FLAME, orange),
        'u' => sign(icon::ARROW_UP, c.accent),
        'd' => sign(icon::ARROW_DOWN, c.accent),
        other => {
            painter.rect_stroke(square, 3.0, Stroke::new(1.5, c.accent), egui::StrokeKind::Inside);
            painter.text(square.center(), egui::Align2::CENTER_CENTER, other, bold(square.width() * 0.72), c.accent);
        }
    }
}

/// Makes columns as wide as the space, or if they need more, takes it from the widest ones. They
/// stay wide enough to be read, even if that is too wide.
fn fit(widths: &mut [f32], space: f32, least: f32) {
    let sum: f32 = widths.iter().sum();
    if sum <= space {
        // Wide columns get more of the rest, but narrow ones get some too.
        let whole = sum + 60.0 * widths.len() as f32;
        for w in widths {
            *w += (space - sum) * (*w + 60.0) / whole;
        }
        return;
    }
    let mut order = widths.to_vec();
    order.sort_by(f32::total_cmp);
    let (mut left, mut most) = (space, least);
    for (i, w) in order.iter().enumerate() {
        most = left / (order.len() - i) as f32;
        if *w > most {
            break;
        }
        left -= w;
    }
    for w in widths {
        *w = w.min(most.max(least));
    }
}

/// Where some characters are, for every row that has any.
fn places(galley: &egui::Galley, range: &Range<usize>) -> Vec<Rect> {
    let (mut start, mut found) = (0, Vec::new());
    for row in &galley.rows {
        let end = start + row.glyphs.len();
        let (from, to) = (range.start.max(start), range.end.min(end));
        if from < to {
            found.push(Rect::from_x_y_ranges(row.pos.x + row.x_offset((from - start).into())..=row.pos.x + row.x_offset((to - start).into()), row.rect().y_range()));
        }
        start += row.char_count_including_newline().0;
    }
    found
}

/// Where a picture goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Left,
    Center,
    Right,
}

/// A picture with text next to it.
struct Beside {
    area: Rect,
    side: Side,
}

/// Goes below a picture that is at a side.
fn clear(ui: &mut Ui, beside: &mut Option<Beside>) {
    if let Some(b) = beside.take() {
        ui.add_space((b.area.bottom() + 6.0 - ui.cursor().top()).max(0.0));
    }
}

/// The side that a link asks for: `![[a.png#left]]`, or `![[a.png|left]]`, which can have a size too.
fn side(target: &Target, label: &str) -> Option<Side> {
    let (Target::Vault(t) | Target::Web(t)) = target else { return None };
    t.rsplit_once('#').map(|t| t.1).into_iter().chain(label.split('|')).find_map(|word| match word.trim() {
        "left" => Some(Side::Left),
        "right" => Some(Side::Right),
        "center" | "centre" => Some(Side::Center),
        _ => None,
    })
}

/// The size a label asks for, such as `100` or `100x50`, but not wider than the space.
fn photo_size(full: egui::Vec2, label: &str, space: f32) -> egui::Vec2 {
    let number = |t: &str| t.trim().parse::<f32>().ok().filter(|n| *n > 0.0 && n.is_finite());
    let asked = label.rsplit('|').find_map(|part| match part.split_once('x') {
        Some((w, h)) => Some(vec2(number(w)?, number(h)?)),
        None => number(part).map(|w| full * (w / full.x)),
    });
    let size = asked.unwrap_or(full);
    size * (space / size.x.max(1.0)).min(1.0)
}

/// Sites whose addresses are embedded as pictures, but are not.
fn is_page(url: &str) -> bool {
    ["youtube.com/", "youtu.be/", "vimeo.com/", "twitter.com/", "x.com/"].iter().any(|s| url.contains(s))
}

/// A paragraph with only a picture at a side together with the one after it, whose text goes next
/// to the picture.
pub fn beside(picture: &[Inline], text: &[Inline]) -> Option<Vec<Inline>> {
    let at_side = |t: &Inline| matches!(t, Inline::Embed { target, label } if side(target, label).is_some_and(|s| s != Side::Center));
    let first = matches!(text.first()?, Inline::Text { .. });
    (first && picture.iter().any(at_side) && picture.iter().all(|t| at_side(t) || *t == Inline::Break)).then(|| [picture, text].concat())
}

pub fn joined(mut blocks: Vec<Block>) -> Vec<Block> {
    for i in (1..blocks.len()).rev() {
        if let (Block::Paragraph(a), Block::Paragraph(b)) = (&blocks[i - 1], &blocks[i])
            && let Some(both) = beside(a, b)
        {
            blocks[i - 1] = Block::Paragraph(both);
            blocks.remove(i);
        }
    }
    blocks
}

/// Text drawn together, and what its parts do when clicked.
#[derive(Default)]
struct Run {
    job: LayoutJob,
    chars: usize,
    links: Vec<(Range<usize>, Click)>,
    /// Numbers of footnotes, with their names.
    notes: Vec<(Range<usize>, String)>,
    /// Whether the last part was code, whose box needs room after it.
    code: bool,
    /// Where they are, and their size and color.
    formulas: Vec<(usize, String, f32, Color32)>,
}

impl Run {
    fn add(&mut self, text: &str, format: TextFormat) {
        let code = format.expand_bg == Behind::Code as u32 as f32;
        let space = if code != self.code { kit::CHIP } else { 0.0 };
        self.code = code;
        self.job.append(text, space, format);
        self.chars += text.chars().count();
    }

    /// The first characters and the rest.
    fn split(self, at: usize) -> (Run, Run) {
        let (mut first, mut rest) = (Run::default(), Run::default());
        let byte = self.job.text.char_indices().nth(at).map_or(self.job.text.len(), |(i, _)| i);
        for s in &self.job.sections {
            let range = s.byte_range.start.0..s.byte_range.end.0;
            for (part, run) in [(range.start.min(byte)..range.end.min(byte), &mut first), (range.start.max(byte)..range.end.max(byte), &mut rest)] {
                if !part.is_empty() {
                    let space = if part.start == range.start { s.leading_space } else { 0.0 };
                    // A line that ends here needs no empty one after it.
                    let text = &self.job.text[part.clone()];
                    let text = if part.end == byte { text.strip_suffix('\n').unwrap_or(text) } else { text };
                    run.job.append(text, space, s.format.clone());
                    run.chars += text.chars().count();
                }
            }
        }
        for (range, click) in self.links {
            if range.start < at {
                first.links.push((range.start..range.end.min(at), click.clone()));
            }
            if range.end > at {
                rest.links.push((range.start.max(at) - at..range.end - at, click));
            }
        }
        for (range, name) in self.notes {
            let (run, from) = if range.start < at { (&mut first, 0) } else { (&mut rest, at) };
            run.notes.push((range.start - from..range.end - from, name));
        }
        for (start, tex, size, color) in self.formulas {
            let (run, from) = if start < at { (&mut first, 0) } else { (&mut rest, at) };
            run.formulas.push((start - from, tex, size, color));
        }
        (first, rest)
    }
}

const KEYWORDS: &str = " abstract and as async await begin bool break case catch char class const continue def default defer del delete do done double elif else elseif elsif end enum except export extends extern false False fi final finally float fn for foreach from func function global go goto if impl implements import in int interface is lambda let local long loop match mod module mut new nil None not null or package pass private protected pub public raise ref return select self short signed static string struct super switch then this throw trait true True try type typedef typeof union unless unsafe unsigned until use using var virtual void where while with yield SELECT FROM WHERE INSERT INTO UPDATE DELETE JOIN LEFT RIGHT INNER ON GROUP BY ORDER HAVING LIMIT CREATE TABLE AND OR NOT NULL AS SET VALUES ";

/// Colours comments, strings, numbers and common words. It does not know any language in
/// detail, which keeps it small and quick.
pub fn highlight(language: &str, text: &str, look: &Look) -> LayoutJob {
    let c = &look.colors;
    let mut job = LayoutJob::default();
    let mut add = |t: &str, color| {
        job.append(t, 0.0, TextFormat { font_id: look.code(look.size - 2.0), color, line_height: Some((look.size * 1.4).round()), ..Default::default() });
    };
    let language = language.to_lowercase();
    if matches!(language.as_str(), "" | "text" | "txt" | "plain" | "md" | "markdown" | "mermaid" | "dataview" | "tasks" | "query") {
        add(text, c.written);
        return job;
    }
    let hash = matches!(language.as_str(), "py" | "python" | "sh" | "bash" | "zsh" | "shell" | "fish" | "rb" | "ruby" | "yaml" | "yml" | "toml" | "r" | "perl" | "make" | "makefile" | "dockerfile" | "nix");
    let dashes = matches!(language.as_str(), "sql" | "lua" | "haskell" | "hs" | "ada");
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let line = rest.find('\n').unwrap_or(rest.len());
        let word_end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        let (len, color) = if (hash && first == '#') || (dashes && rest.starts_with("--")) || (!hash && !dashes && rest.starts_with("//")) {
            (line, c.comment)
        } else if !hash && rest.starts_with("/*") {
            (rest.find("*/").map_or(rest.len(), |i| i + 2), c.comment)
        } else if matches!(first, '"' | '`') || (first == '\'' && rest[1..line.max(1)].contains('\'')) {
            let limit = if first == '`' { rest.len() } else { line };
            let mut escaped = false;
            let end = rest[1..limit].char_indices().find(|(_, ch)| {
                let ends = *ch == first && !escaped;
                escaped = *ch == '\\' && !escaped;
                ends
            });
            (end.map_or(limit, |(i, _)| i + 2), c.string)
        } else if first.is_ascii_digit() {
            (rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_').unwrap_or(rest.len()), c.number)
        } else if word_end > 0 {
            let call = rest[word_end..].starts_with(['(', '!']) && !rest[word_end..].starts_with("!=");
            (word_end, if KEYWORDS.contains(&format!(" {} ", &rest[..word_end])) { c.word } else if call { c.call } else { c.written })
        } else {
            (first.len_utf8(), c.written)
        };
        add(&rest[..len], color);
        rest = &rest[len..];
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DARK;

    #[test]
    fn highlighting_keeps_all_text() {
        let look = Look { colors: DARK.colors, size: 15.0, width: 700.0, live: true, title: true, web: false, strict: false, font: Default::default() };
        for (language, text) in [("rust", "let a = 'x'; // é\nfn b<'a>() { \"q\\\"\" }"), ("py", "# c\nx = 'it''s' + \"\n1.5e3"), ("js", "`a\nb` /* x"), ("c", "'"), ("", "a")] {
            let job = highlight(language, text, &look);
            assert_eq!(job.text, text);
        }
        assert_eq!(highlight("rust", "let x = 1", &look).sections.len(), 3);
    }

    #[test]
    fn pictures_go_where_they_are_told() {
        let vault = |t: &str| Target::Vault(t.into());
        for (target, label, want) in [
            ("a.webp#left", "325x416", (Some(Side::Left), vec2(325.0, 416.0))), ("a.png", "right|100", (Some(Side::Right), vec2(100.0, 50.0))), ("a.png", "Alt text|center|50", (Some(Side::Center), vec2(50.0, 25.0))),
            ("a.png", "", (None, vec2(200.0, 100.0))), ("a.png#part", "axb", (None, vec2(200.0, 100.0))), ("a.png", "0", (None, vec2(200.0, 100.0))), ("a.png", "1000", (None, vec2(600.0, 300.0))),
        ] {
            assert_eq!((side(&vault(target), label), photo_size(vec2(200.0, 100.0), label, 600.0)), want, "{target}|{label}");
        }
        // Text goes next to a picture at a side, also from the next paragraph.
        let blocks = |t: &str| joined(document(t)).len();
        assert_eq!((blocks("![[a.png#left]]\n\nb\n\nc"), blocks("![[a.png]]\n\nb"), blocks("![[a.png#left]]\n\n# b"), blocks("![[a.png#left]]")), (2, 2, 2, 1));
    }

    #[test]
    fn text_is_split_with_what_is_in_it() {
        let mut run = Run::default();
        for t in ["é one\n", "two ", "three"] {
            run.add(t, TextFormat::default());
        }
        run.links = vec![(2..5, Click::Notes), (6..12, Click::Tag("x".into()))];
        run.notes = vec![(6..12, "n".into())];
        run.formulas = vec![(10, "f".into(), 1.0, Color32::RED)];
        let (a, b) = run.split(6);
        assert_eq!((a.job.text.as_str(), b.job.text.as_str()), ("é one", "two three"));
        assert_eq!((a.links, b.links), (vec![(2..5, Click::Notes)], vec![(0..6, Click::Tag("x".into()))]));
        assert_eq!((b.notes, b.formulas[0].0, a.chars, b.chars), (vec![(0..6, "n".into())], 4, 5, 9));
    }

    #[test]
    fn columns_fill_the_space() {
        for (mut widths, space, want) in [(vec![40.0, 40.0], 300.0, vec![150.0, 150.0]), (vec![50.0, 900.0], 400.0, vec![50.0, 350.0]), (vec![500.0; 5], 300.0, vec![90.0; 5]), (vec![], 300.0, vec![])] {
            fit(&mut widths, space, 90.0);
            assert_eq!(widths, want);
        }
    }
}
