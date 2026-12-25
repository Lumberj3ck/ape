//! The reading view: a note as it is meant to look.

use crate::addons::Addons;
use crate::base;
use crate::fold;
use crate::icon;
use crate::kit::{self, Behind};
use crate::query;
use crate::images::{Images, Picture, is_picture};
use crate::theme::{Look, bold};
use crate::workspace::{Tab, section};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{self, Color32, CursorIcon, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use vellum_core::{Align, Block, Index, Inline, Item, Look as Style, Shown, Target, Value, document, parse};

/// Notes inside notes inside notes.
const DEPTH: usize = 4;

#[derive(Default)]
pub struct Reader {
    shown: Option<(String, u64, Shared)>,
    /// Heights of blocks at a width, so that those out of sight need no layout.
    heights: HashMap<usize, (f32, f32)>,
    memory: Memory,
}

type Shared = Rc<Vec<Block>>;

/// What drawing needs to know about everything else.
pub struct Env<'a> {
    pub addons: &'a mut Addons,
    pub root: &'a Path,
    pub index: &'a Arc<Index>,
    pub look: &'a Look,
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
}

/// The mouse, for blocks that lie on something else that handles it.
#[derive(Clone, Copy, Default)]
pub struct Pointer {
    pub at: Option<Pos2>,
    pub clicked: bool,
}

/// Draws blocks on top of something else, such as a card. Text cannot be selected there.
pub fn blocks(ui: &mut Ui, blocks: &[Block], env: &mut Env, memory: &mut Memory, from: Option<usize>, pointer: Pointer) -> Option<Click> {
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look: env.look, memory, depth: 0, click: None, over: Some(pointer), whole: false };
    ui.spacing_mut().item_spacing.y = 0.0;
    draw.blocks(ui, blocks);
    draw.click
}

/// Fills a card with a picture or a note.
pub fn file(ui: &mut Ui, entry: usize, part: Option<&str>, env: &mut Env, memory: &mut Memory, pointer: Pointer) -> Option<Click> {
    let target = env.index.entries[entry].path.clone();
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from: Some(entry), look: env.look, memory, depth: 0, click: None, over: Some(pointer), whole: true };
    ui.spacing_mut().item_spacing.y = 0.0;
    draw.entry(ui, entry, part, "", &target);
    draw.click
}

/// Shows what a link leads to while the mouse rests on it.
pub fn preview(response: &egui::Response, target: &str, env: &mut Env, memory: &mut Memory, from: Option<usize>) {
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look: env.look, memory, depth: 0, click: None, over: Some(Pointer::default()), whole: true };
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
    /// The byte offset of a checkbox.
    Task(usize),
    /// A task in any note: its path, where it is, and what it says.
    TaskIn(String, usize, String),
    /// A place in a file.
    At(String, usize),
    /// A property of a note gets another value, or goes away.
    Set(String, String, Option<Value>),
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
        reader.shown = Some((tab.path.clone(), tab.version, Rc::new(document(&tab.text))));
        reader.heights.clear();
    }
    let blocks = reader.shown.as_ref().unwrap().2.clone();
    let jump = tab.jump.take().map(|at| {
        fold::open(&mut tab.folds, &tab.text, &tab.note.headings, at);
        // The last heading at or before the place asked for.
        blocks.iter().rposition(|b| matches!(b, Block::Heading { offset, .. } if *offset <= at)).unwrap_or(0)
    });
    let from = env.index.find(&tab.path);
    let mut toggle = None;
    // The level of the folded heading that hides what comes.
    let mut under = None;
    let mut draw = Draw { addons: env.addons, root: env.root, index: env.index, from, look, memory: &mut reader.memory, depth: 0, click: None, over: None, whole: false };
    egui::ScrollArea::vertical().id_salt(("reader", &tab.path)).auto_shrink(false).show(ui, |ui| {
        let space = ui.available_width();
        let width = (space - 56.0).clamp(120.0, look.width);
        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((space - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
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
                        draw.block(ui, block, i == 0);
                    }).response.rect).inner;
                    reader.heights.insert(i, (width, rect.height()));
                    if let Some((level, at)) = heading
                        && (folded || fold::section(&tab.text, &tab.note.headings, at).is_some())
                    {
                        // Without the space above it.
                        let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - look.heading(level) * 1.5), rect.max);
                        if fold::arrow(ui, line, folded, ui.id().with(("fold", at)), look) {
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
    let click = draw.click;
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
}

impl Draw<'_> {
    fn blocks(&mut self, ui: &mut Ui, blocks: &[Block]) {
        for (i, block) in blocks.iter().enumerate() {
            ui.push_id(i, |ui| self.block(ui, block, i == 0));
        }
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
                            ui.label(RichText::new(name).color(c.muted).size(size - 1.5).line_height(Some(((size - 1.5) * 1.55).round())));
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
            Block::Heading { level, text, .. } => self.text(ui, text, self.look.heading(*level), true),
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
                let shown = egui::ScrollArea::horizontal().show(ui, |ui| {
                    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                    let widest = (ui.available_width() / columns.max(1) as f32 - 26.0).max(90.0);
                    let (mut lefts, mut tops) = (Vec::new(), Vec::new());
                    let grid = Frame::new().inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| egui::Grid::new("table").min_row_height(0.0).spacing([24.0, 13.0]).max_col_width(widest).show(ui, |ui| {
                        for (i, row) in rows.iter().enumerate() {
                            tops.push(ui.cursor().top());
                            for (n, cell) in row.iter().enumerate() {
                                if n == lefts.len() {
                                    lefts.push(ui.cursor().left());
                                }
                                let share = match align.get(n) {
                                    Some(Align::Center) => 0.5,
                                    Some(Align::Right) => 1.0,
                                    _ => 0.0,
                                };
                                let id = |row: usize| table.with((row, n));
                                let content = |draw: &mut Self, ui: &mut Ui| {
                                    ui.push_id(n, |ui| {
                                        ui.vertical(|ui| {
                                            ui.set_max_width(widest);
                                            draw.text(ui, cell, size - 0.5, i == 0);
                                        })
                                        .response
                                        .rect
                                        .width()
                                    })
                                    .inner
                                };
                                if share == 0.0 {
                                    content(self, ui);
                                    continue;
                                }
                                // The widths come from the last time it was drawn.
                                let width = |draw: &Self, row| draw.memory.cells.get(&id(row)).copied().unwrap_or(0.0);
                                let column = (0..rows.len()).map(|row| width(self, row)).fold(0.0, f32::max);
                                let old = width(self, i);
                                let new = ui
                                    .horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                        ui.add_space((column - old) * share);
                                        content(self, ui)
                                    })
                                    .inner;
                                if new != old {
                                    self.memory.cells.insert(id(i), new);
                                    ui.ctx().request_discard("a table cell got another width");
                                }
                            }
                            ui.end_row();
                        }
                    }));
                    let area = grid.response.rect.shrink(0.5);
                    let line = Stroke::new(1.0, c.line);
                    ui.painter().rect_stroke(area, 6.0, line, egui::StrokeKind::Inside);
                    for x in lefts.iter().skip(1) {
                        ui.painter().vline(x - 12.0, area.y_range(), line);
                    }
                    for y in tops.iter().skip(1) {
                        ui.painter().hline(area.x_range(), y - 6.5, line);
                    }
                });
                if shown.content_size.x > shown.inner_rect.width() + 1.0 {
                    crate::touch::wide(ui, shown.inner_rect);
                }
            }
            Block::Math(tex) => {
                ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(crate::math::plain(tex)).size(size + 2.0).color(c.text)).selectable(self.over.is_none())));
            }
            Block::Html(html) => {
                let text = without_tags(html);
                if !text.is_empty() {
                    ui.add(egui::Label::new(RichText::new(text).size(size)).selectable(self.over.is_none()));
                }
            }
            Block::Rule => {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, c.line));
            }
        }
    }

    fn item(&mut self, ui: &mut Ui, item: &Item, number: Option<u64>) {
        let (size, c) = (self.look.size, self.look.colors);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mark_width = if number.is_some() { size * 1.9 } else { size * 1.5 };
            let line = vec2(mark_width, (size * 1.55).round());
            let clickable = item.task.is_some() && self.depth == 0;
            let (rect, response) = ui.allocate_exact_size(line, if clickable { Sense::click() } else { Sense::hover() });
            let painter = ui.painter();
            // Letters sit a little above the middle of their line.
            let rect = rect.translate(vec2(0.0, -size * 0.07));
            let middle = egui::pos2(rect.left() + size * 0.6, rect.center().y);
            match (item.task, number) {
                (Some((done, offset)), _) => {
                    let square = egui::Rect::from_center_size(middle, egui::Vec2::splat(size * 0.95));
                    checkbox(painter, square, done, &c);
                    if clickable && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.click = Some(Click::Task(offset));
                    }
                }
                (None, Some(n)) => {
                    let at = egui::pos2(rect.left() + size * 1.5, rect.center().y);
                    painter.text(at, egui::Align2::RIGHT_CENTER, format!("{n}."), FontId::proportional(size), c.dim);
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
                    ui.push_id(i, |ui| self.block(ui, block, close));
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
            "quote" | "cite" => Color32::from_rgb(140, 145, 150),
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
            _ => icon::INFO,
        };
        let id = ui.id().with("fold");
        let open = folded.is_none_or(|f| f == self.memory.turned.contains(&id));
        let size = self.look.size;
        let frame = Frame::new().fill(color.gamma_multiply(0.11)).corner_radius(8).inner_margin(Margin::symmetric(16, 12));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let head = ui.horizontal_top(|ui| {
                let sign_at = |ui: &mut Ui, sign, size: f32| {
                    let (rect, _) = ui.allocate_exact_size(vec2(size + 2.0, (self.look.size * 1.55).round()), Sense::hover());
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, sign, kit::icon_font(size), color);
                };
                sign_at(ui, sign, size * 1.1);
                if folded.is_some() {
                    sign_at(ui, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, size * 0.9);
                }
                let colored = Look { colors: crate::theme::Colors { bright: color, ..self.look.colors }, ..*self.look };
                let mut inner = Draw { look: &colored, addons: self.addons, memory: self.memory, click: None, ..*self };
                inner.text(ui, title, size, true);
                let click = inner.click;
                self.click = self.click.take().or(click);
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

    /// Draws a paragraph, with pictures and embedded notes on lines of their own.
    fn text(&mut self, ui: &mut Ui, all: &[Inline], size: f32, strong: bool) {
        let mut run = Run::default();
        for (i, part) in all.iter().enumerate() {
            match part {
                Inline::Text { text, look, link } => {
                    let start = run.chars;
                    let shown = if look.math { crate::math::plain(text) } else { text.clone() };
                    run.add(&shown, self.format(look, link.is_some(), size, strong));
                    let click = match link {
                        Some(Target::Vault(t)) => Some(Click::Vault(t.clone())),
                        Some(Target::Web(t)) => Some(Click::Web(t.clone())),
                        None if look.tag => Some(Click::Tag(text.trim_start_matches('#').to_owned())),
                        None => None,
                    };
                    if let Some(click) = click {
                        run.links.push((start..run.chars, click));
                    }
                }
                Inline::Break => run.add("\n", self.format(&Style::default(), false, size, strong)),
                Inline::Embed { target, label } => {
                    self.run(ui, std::mem::take(&mut run));
                    ui.push_id(("embed", i), |ui| self.embed(ui, target, label));
                }
            }
        }
        self.run(ui, run);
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
        ui.painter().add(kit::boxes(ui, &galley, at, galley.size().x, &self.look.colors));
        if self.over.is_some() {
            ui.painter().galley(at, galley, self.look.colors.text);
            return;
        }
        LabelSelectionState::label_text_selection(ui, &response, at, galley, self.look.colors.text, Stroke::NONE);
    }

    fn format(&self, style: &Style, link: bool, size: f32, strong: bool) -> TextFormat {
        let c = &self.look.colors;
        let color = if link || style.tag {
            c.accent
        } else if strong || style.strong {
            c.bright
        } else {
            c.text
        };
        let mut format = TextFormat {
            font_id: if style.code {
                FontId::monospace(size - 1.5)
            } else if strong || style.strong {
                bold(size)
            } else {
                FontId::proportional(size)
            },
            line_height: Some((size * 1.55).round()),
            color,
            italics: style.emphasis || style.math,
            strikethrough: if style.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
            ..Default::default()
        };
        if style.highlight {
            kit::behind(&mut format, Behind::Highlight);
        } else if style.code {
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
        let mut whole = state.whole;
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

    fn embed(&mut self, ui: &mut Ui, target: &Target, label: &str) {
        let target = match target {
            // Loading it would tell the site that this note was read.
            Target::Web(url) => return self.link(ui, if label.is_empty() { url } else { label }, Click::Web(url.clone())),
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
                return self.link(ui, &format!("📎 {}", entry.path), Click::Vault(target.to_owned()));
            }
            match self.memory.images.get(ui.ctx(), &self.root.join(&entry.path), version) {
                Picture::Loading => {
                    ui.add(egui::Spinner::new());
                }
                Picture::Failed(why) => {
                    ui.colored_label(c.dim, format!("{}: {why}", entry.path));
                }
                Picture::Ready(texture, full) => {
                    let full = *full;
                    // `![[a.png|100]]` or `|100x50`.
                    let label = label.rsplit('|').next().unwrap_or(label);
                    let (w, h) = label.split_once('x').map_or((label, None), |(w, h)| (w, Some(h)));
                    let size = match (w.trim().parse::<f32>().ok(), h.map(|h| h.trim().parse::<f32>())) {
                        (Some(w), Some(Ok(h))) => vec2(w, h),
                        (Some(w), None) => full * (w / full.x),
                        _ => full,
                    };
                    let space = ui.available_size();
                    let size = if self.whole { full * (space.x / full.x).min(space.y / full.y) } else { size * (space.x / size.x.max(1.0)).min(1.0) };
                    ui.add(egui::Image::new((texture.id(), size)).corner_radius(4));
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
                let mut blocks = document(&text[range]);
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
            let mut inner = Draw { from: Some(found), depth: self.depth + 1, whole: false, addons: self.addons, memory: self.memory, click: None, ..*self };
            match blocks {
                Some(blocks) => inner.blocks(ui, &blocks),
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

/// Text drawn together, and what its parts do when clicked.
#[derive(Default)]
struct Run {
    job: LayoutJob,
    chars: usize,
    links: Vec<(Range<usize>, Click)>,
}

impl Run {
    fn add(&mut self, text: &str, format: TextFormat) {
        self.job.append(text, 0.0, format);
        self.chars += text.chars().count();
    }
}

fn without_tags(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find(if rest[start..].starts_with("<!--") { "-->" } else { ">" }) else { break };
        rest = &rest[start + end + if rest[start..].starts_with("<!--") { 3 } else { 1 }..];
    }
    if !rest.contains('<') {
        out.push_str(rest);
    }
    out.trim().to_owned()
}

const KEYWORDS: &str = " abstract and as async await begin bool break case catch char class const continue def default defer del delete do done double elif else elseif elsif end enum except export extends extern false False fi final finally float fn for foreach from func function global go goto if impl implements import in int interface is lambda let local long loop match mod module mut new nil None not null or package pass private protected pub public raise ref return select self short signed static string struct super switch then this throw trait true True try type typedef typeof union unless unsafe unsigned until use using var virtual void where while with yield SELECT FROM WHERE INSERT INTO UPDATE DELETE JOIN LEFT RIGHT INNER ON GROUP BY ORDER HAVING LIMIT CREATE TABLE AND OR NOT NULL AS SET VALUES ";

/// Colours comments, strings, numbers and common words. It does not know any language in
/// detail, which keeps it small and quick.
pub fn highlight(language: &str, text: &str, look: &Look) -> LayoutJob {
    let c = &look.colors;
    let dark = c.panel.r() < 128;
    let pick = |on_dark: u32, on_light: u32| {
        let hex = if dark { on_dark } else { on_light };
        Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    };
    let (word, string, number) = (pick(0xc792ea, 0x7b3fb0), pick(0xa5cf8b, 0x3d7a1f), pick(0xf0a070, 0xb35310));
    let mut job = LayoutJob::default();
    let mut add = |t: &str, color| {
        job.append(t, 0.0, TextFormat { font_id: FontId::monospace(look.size - 2.0), color, line_height: Some((look.size * 1.4).round()), ..Default::default() });
    };
    let language = language.to_lowercase();
    if matches!(language.as_str(), "" | "text" | "txt" | "plain" | "md" | "markdown" | "mermaid" | "dataview" | "tasks" | "query") {
        add(text, c.text);
        return job;
    }
    let hash = matches!(language.as_str(), "py" | "python" | "sh" | "bash" | "zsh" | "shell" | "fish" | "rb" | "ruby" | "yaml" | "yml" | "toml" | "r" | "perl" | "make" | "makefile" | "dockerfile" | "nix");
    let dashes = matches!(language.as_str(), "sql" | "lua" | "haskell" | "hs" | "ada");
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let line = rest.find('\n').unwrap_or(rest.len());
        let word_end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        let (len, color) = if (hash && first == '#') || (dashes && rest.starts_with("--")) || (!hash && !dashes && rest.starts_with("//")) {
            (line, c.dim)
        } else if !hash && rest.starts_with("/*") {
            (rest.find("*/").map_or(rest.len(), |i| i + 2), c.dim)
        } else if matches!(first, '"' | '`') || (first == '\'' && rest[1..line.max(1)].contains('\'')) {
            let limit = if first == '`' { rest.len() } else { line };
            let mut escaped = false;
            let end = rest[1..limit].char_indices().find(|(_, ch)| {
                let ends = *ch == first && !escaped;
                escaped = *ch == '\\' && !escaped;
                ends
            });
            (end.map_or(limit, |(i, _)| i + 2), string)
        } else if first.is_ascii_digit() {
            (rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_').unwrap_or(rest.len()), number)
        } else if word_end > 0 {
            (word_end, if KEYWORDS.contains(&format!(" {} ", &rest[..word_end])) { word } else { c.text })
        } else {
            (first.len_utf8(), c.text)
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
        let look = Look { colors: DARK, size: 15.0, width: 700.0, live: true };
        for (language, text) in [("rust", "let a = 'x'; // é\nfn b<'a>() { \"q\\\"\" }"), ("py", "# c\nx = 'it''s' + \"\n1.5e3"), ("js", "`a\nb` /* x"), ("c", "'"), ("", "a")] {
            let job = highlight(language, text, &look);
            assert_eq!(job.text, text);
        }
        assert_eq!(highlight("rust", "let x = 1", &look).sections.len(), 3);
    }

    #[test]
    fn html_becomes_its_text() {
        assert_eq!(without_tags("<div class=\"a\">é <b>x</b><!-- <no> --></div>\n<broken"), "é x");
    }
}
