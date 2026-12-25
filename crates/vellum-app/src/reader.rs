//! The reading view: a note as it is meant to look.

use crate::addons::Addons;
use crate::images::{Images, Picture, is_picture};
use crate::theme::{Look, bold};
use crate::workspace::{Tab, section};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{self, Color32, CursorIcon, FontId, Frame, Margin, RichText, Sense, Stroke, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use vellum_core::{Block, Index, Inline, Item, Look as Style, Target, document, parse};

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

/// What stays while blocks are drawn.
#[derive(Default)]
struct Memory {
    images: Images,
    embeds: HashMap<String, (i64, Option<Shared>)>,
    /// Callouts that were opened or closed.
    turned: HashSet<egui::Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// A link in the vault, possibly with `#part`.
    Vault(String),
    Web(String),
    Tag(String),
    /// The byte offset of a checkbox.
    Task(usize),
}

pub fn show(ui: &mut Ui, tab: &mut Tab, reader: &mut Reader, addons: &mut Addons, root: &Path, index: &Arc<Index>, look: &Look) -> Option<Click> {
    if reader.shown.as_ref().is_none_or(|(p, v, _)| *p != tab.path || *v != tab.version) {
        reader.shown = Some((tab.path.clone(), tab.version, Rc::new(document(&tab.text))));
        reader.heights.clear();
    }
    let blocks = reader.shown.as_ref().unwrap().2.clone();
    let jump = tab.jump.take().map(|at| {
        // The last heading at or before the place asked for.
        blocks.iter().rposition(|b| matches!(b, Block::Heading { offset, .. } if *offset <= at)).unwrap_or(0)
    });
    let mut draw = Draw { addons, root, index, from: index.find(&tab.path), look, memory: &mut reader.memory, depth: 0, click: None };
    egui::ScrollArea::vertical().id_salt(("reader", &tab.path)).auto_shrink(false).show(ui, |ui| {
        let space = ui.available_width();
        let width = (space - 32.0).clamp(120.0, look.width);
        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((space - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, block) in blocks.iter().enumerate() {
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
                    if jump == Some(i) {
                        ui.scroll_to_rect(rect, Some(egui::Align::TOP));
                    }
                }
                ui.add_space(120.0);
            });
        });
    });
    draw.click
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
                Frame::new().stroke(Stroke::new(1.0, c.line)).corner_radius(6).inner_margin(10).show(ui, |ui| {
                    let widest = (ui.available_width() - 160.0).max(80.0);
                    egui::Grid::new("properties").num_columns(2).spacing([20.0, 5.0]).show(ui, |ui| {
                        for (name, value) in all {
                            ui.label(RichText::new(name).color(c.dim).size(size - 1.5));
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
                ui.painter().vline(r.left() + 2.0, r.y_range(), Stroke::new(3.0, c.accent));
            }
            Block::Callout { kind, title, folded, body } => self.callout(ui, kind, title, *folded, body),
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
                let r = Frame::new().fill(c.code).corner_radius(6).inner_margin(12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        ui.add(egui::Label::new(highlight(language, text, self.look)).selectable(true).extend());
                    });
                });
                if ui.rect_contains_pointer(r.response.rect) {
                    let corner = egui::Rect::from_min_size(r.response.rect.right_top() + vec2(-58.0, 6.0), vec2(52.0, 22.0));
                    if ui.put(corner, egui::Button::new("Copy").small()).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                }
            }
            Block::Table { rows, .. } => {
                egui::ScrollArea::horizontal().show(ui, |ui| {
                    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                    let widest = (ui.available_width() / columns.max(1) as f32 - 14.0).max(90.0);
                    egui::Grid::new("table").striped(true).spacing([14.0, 8.0]).max_col_width(widest).show(ui, |ui| {
                        for (i, row) in rows.iter().enumerate() {
                            for (n, cell) in row.iter().enumerate() {
                                ui.push_id(n, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width(widest);
                                        self.text(ui, cell, size - 0.5, i == 0);
                                    })
                                });
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            Block::Math(tex) => {
                ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(crate::math::plain(tex)).size(size + 2.0).color(c.text)).selectable(true)));
            }
            Block::Html(html) => {
                let text = without_tags(html);
                if !text.is_empty() {
                    ui.add(egui::Label::new(RichText::new(text).size(size)).selectable(true));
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
            let middle = egui::pos2(rect.left() + size * 0.6, rect.center().y);
            match (item.task, number) {
                (Some((done, offset)), _) => {
                    let square = egui::Rect::from_center_size(middle, egui::Vec2::splat(size * 0.95));
                    let stroke = Stroke::new(1.5, if done { c.accent } else { c.dim });
                    painter.rect(square, 3.0, if done { c.accent } else { Color32::TRANSPARENT }, stroke, egui::StrokeKind::Inside);
                    if done {
                        let p = |x: f32, y: f32| square.min + square.size() * vec2(x, y);
                        painter.line(vec![p(0.24, 0.52), p(0.43, 0.72), p(0.77, 0.3)], Stroke::new(1.8, c.panel));
                    }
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
        let id = ui.id().with("fold");
        let open = folded.is_none_or(|f| f == self.memory.turned.contains(&id));
        let size = self.look.size;
        let frame = Frame::new().fill(color.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(14, 10));
        let r = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let head = ui.horizontal_top(|ui| {
                if folded.is_some() {
                    ui.label(RichText::new(if open { "⏷" } else { "⏵" }).color(color).size(size));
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
        let rect = r.response.rect;
        ui.painter().vline(rect.left() + 1.5, rect.y_range().shrink(2.0), Stroke::new(3.0, color));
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
        let (at, galley, response) = egui::Label::new(run.job).selectable(true).layout_in_ui(ui);
        let under = response.hover_pos().and_then(|p| {
            let p = p - at;
            galley.rows.iter().any(|r| r.rect().contains(p.to_pos2())).then_some(())?;
            // The cursor goes to the nearest gap, which can be on either side of a letter.
            let place = galley.cursor_from_pos(p).index.0;
            run.links.iter().find(|(r, _)| r.contains(&place) || (r.end == place && place > r.start))
        });
        if let Some((_, click)) = under {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            if response.clicked() {
                self.click = Some(click.clone());
            }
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
        TextFormat {
            font_id: if style.code {
                FontId::monospace(size - 1.5)
            } else if strong || style.strong {
                bold(size)
            } else {
                FontId::proportional(size)
            },
            line_height: Some((size * 1.55).round()),
            color,
            background: if style.code {
                c.code
            } else if style.highlight {
                c.highlight
            } else {
                Color32::TRANSPARENT
            },
            italics: style.emphasis || style.math,
            strikethrough: if style.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
            ..Default::default()
        }
    }

    fn embed(&mut self, ui: &mut Ui, target: &Target, label: &str) {
        let c = self.look.colors;
        let link = |ui: &mut Ui, draw: &mut Self, text: &str, click: Click| {
            if ui.add(egui::Label::new(RichText::new(text).color(c.accent)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                draw.click = Some(click);
            }
        };
        let target = match target {
            // Loading it would tell the site that this note was read.
            Target::Web(url) => return link(ui, self, if label.is_empty() { url } else { label }, Click::Web(url.clone())),
            Target::Vault(target) => target,
        };
        let (name, part) = target.split_once('#').map_or((target.as_str(), None), |(n, p)| (n, Some(p)));
        let found = if name.is_empty() { self.from } else { self.from.and_then(|from| self.index.resolve(name, from)) };
        let Some(found) = found else { return link(ui, self, &format!("{target} (not found)"), Click::Vault(target.clone())) };
        let entry = &self.index.entries[found];
        let version = entry.version() as i64;
        if entry.note.is_none() {
            if !is_picture(&entry.path) {
                return link(ui, self, &format!("📎 {}", entry.path), Click::Vault(target.clone()));
            }
            match self.memory.images.get(ui.ctx(), &self.root.join(&entry.path), version) {
                Picture::Loading => {
                    ui.add(egui::Spinner::new());
                }
                Picture::Failed(why) => {
                    ui.colored_label(c.dim, format!("{}: {why}", entry.path));
                }
                Picture::Ready(texture) => {
                    let full = texture.size_vec2();
                    // `![[a.png|100]]` or `|100x50`.
                    let label = label.rsplit('|').next().unwrap_or(label);
                    let (w, h) = label.split_once('x').map_or((label, None), |(w, h)| (w, Some(h)));
                    let size = match (w.trim().parse::<f32>().ok(), h.map(|h| h.trim().parse::<f32>())) {
                        (Some(w), Some(Ok(h))) => vec2(w, h),
                        (Some(w), None) => full * (w / full.x),
                        _ => full,
                    };
                    let size = size * (ui.available_width() / size.x.max(1.0)).min(1.0);
                    ui.add(egui::Image::new((texture.id(), size)).corner_radius(4));
                }
            }
            return;
        }
        if self.depth >= DEPTH {
            return link(ui, self, target, Click::Vault(target.clone()));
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
        let r = Frame::new().inner_margin(Margin { left: 16, top: 4, bottom: 4, right: 0 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            link(ui, self, &if let Some(p) = part { format!("{} › {}", entry.name(), p.trim_start_matches('^')) } else { entry.name().to_owned() }, Click::Vault(target.clone()));
            let mut inner = Draw { from: Some(found), depth: self.depth + 1, addons: self.addons, memory: self.memory, click: None, ..*self };
            match blocks {
                Some(blocks) => inner.blocks(ui, &blocks),
                None => {
                    ui.colored_label(c.dim, "This part of the note was not found");
                }
            }
            let click = inner.click;
            self.click = self.click.take().or(click);
        });
        let rect = r.response.rect;
        ui.painter().vline(rect.left() + 1.0, rect.y_range(), Stroke::new(2.0, c.line));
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
fn highlight(language: &str, text: &str, look: &Look) -> LayoutJob {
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
