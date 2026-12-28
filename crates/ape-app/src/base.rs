//! Bases: files of a vault shown as a table, cards, columns or a list.

use crate::images::{Images, Picture, is_picture};
use crate::reader::{Click, checkbox};
use crate::theme::{Look, bold};
use crate::{icon, kit};
use eframe::egui::{self, Align2, CursorIcon, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use jiff::ZonedDateTime;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use ape_core::{Base, Index, Line, Table, Val, Value};

/// How many rows a base inside of a note shows at once.
const EMBEDDED: f32 = 12.0;
const CARD: f32 = 210.0;

#[derive(Default)]
pub struct State {
    made: Option<Made>,
    /// The view chosen here, by its place.
    view: Option<usize>,
    sort: Option<(String, bool)>,
    only: String,
    /// Names of groups that are closed.
    closed: HashSet<String>,
    /// The cell being written in: the file, its property, the text, and what it was.
    editing: Option<Editing>,
}

struct Editing {
    entry: String,
    property: String,
    text: String,
    old: Value,
    started: bool,
}

/// What was worked out, and what from.
struct Made {
    source: String,
    index: Arc<Index>,
    this: Option<usize>,
    wish: (Option<usize>, Option<(String, bool)>, String),
    result: Result<(Base, usize, Table, Vec<f32>), String>,
}

pub struct Place<'a> {
    pub root: &'a Path,
    pub index: &'a Arc<Index>,
    pub look: &'a Look,
    pub images: &'a mut Images,
    /// The file that shows the base.
    pub this: Option<usize>,
    /// The view to begin with.
    pub name: Option<&'a str>,
    /// Whether it is a part of a note.
    pub embedded: bool,
    /// Without anything to choose, for a query that says it all.
    pub plain: bool,
}

/// A card on its way to another column: the note, and the column it came from.
struct Card(String, usize);

enum Strip {
    Group(usize),
    Heads,
    Row(usize, usize),
    Totals(usize),
}

pub fn show(ui: &mut Ui, source: &str, state: &mut State, place: &mut Place) -> Option<Click> {
    let wish = (state.view, state.sort.clone(), state.only.clone());
    let current = |m: &Made| m.source == source && Arc::ptr_eq(&m.index, place.index) && m.this == place.this && m.wish == wish;
    if !state.made.as_ref().is_some_and(current) {
        let result = Base::parse(source).map(|base| {
            let named = || base.views.iter().position(|v| Some(v.name.as_str()) == place.name);
            let view = state.view.or_else(named).unwrap_or(0).min(base.views.len() - 1);
            let table = base.table(view, state.sort.as_ref(), &state.only, place.index, place.this, &ZonedDateTime::now());
            let widths = widths(&table, place);
            (base, view, table, widths)
        });
        state.made = Some(Made { source: source.to_owned(), index: place.index.clone(), this: place.this, wish, result });
    }
    let State { made, view, sort, only, closed, editing } = state;
    let (base, current, table, widths) = match &made.as_ref()?.result {
        Ok(r) => r,
        Err(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return None;
        }
    };
    let (index, look) = (place.index, place.look);
    if !place.plain {
    let phone = kit::phone(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        for (i, v) in base.views.iter().enumerate() {
            if ui.selectable_label(i == *current, &v.name).clicked() {
                (*view, *sort) = (Some(i), None);
            }
        }
        if phone {
            // Another line for what does not fit next to the views.
            ui.end_row();
        }
        let copy = |ui: &mut Ui| {
            for (name, csv) in [("As Markdown table", false), ("As CSV", true)] {
                if ui.button(if phone { format!("Copy {}{}", name[..1].to_lowercase(), &name[1..]) } else { name.to_owned() }).clicked() {
                    ui.ctx().copy_text(export(table, index, csv));
                    ui.close();
                }
            }
        };
        if phone {
            let wide = ui.available_width() - 170.0;
            ui.add(egui::TextEdit::singleline(only).hint_text("Filter").desired_width(wide).margin(egui::Margin::symmetric(10, 9)));
        }
        ui.weak(if table.total == 1 { "1 result".to_owned() } else { format!("{} results", table.total) });
        if phone {
            let button = kit::button(ui, icon::COPIES, "Copy", false);
            egui::Popup::menu(&button).show(copy);
        } else {
            ui.add(egui::TextEdit::singleline(only).hint_text("Filter").desired_width(130.0).margin(egui::Margin::symmetric(8, 5)));
            ui.menu_button("Copy", copy);
        }
    });
    ui.add_space(6.0);
    }
    let kind = base.views[*current].kind.as_str();
    let mut draw = Draw { place, table, widths, sort, base, view: *current, editing, click: None };
    let line = if kit::phone(ui) { (look.size * 1.9).round().max(42.0) } else { (look.size * 1.9).round() };
    match kind {
        "cards" => draw.cards(ui, closed),
        "kanban" => draw.board(ui),
        "list" => draw.list(ui),
        _ => {
            let grouped = table.groups.iter().any(|g| g.value.is_some());
            let mut strips = if grouped { Vec::new() } else { vec![Strip::Heads] };
            for (g, group) in table.groups.iter().enumerate() {
                if grouped {
                    strips.push(Strip::Group(g));
                    if closed.contains(&name(group.value.as_ref(), index)) {
                        continue;
                    }
                    strips.push(Strip::Heads);
                }
                strips.extend((0..group.rows.len()).map(|r| Strip::Row(g, r)));
                if group.summaries.iter().any(Option::is_some) {
                    strips.push(Strip::Totals(g));
                }
            }
            let mut area = egui::ScrollArea::both().id_salt("table").auto_shrink([false, draw.place.embedded]);
            if draw.place.embedded && !crate::kit::paper(ui) {
                area = area.max_height(line * EMBEDDED);
            }
            area.show_viewport(ui, |ui, seen| {
                let size = vec2(widths.iter().sum(), line * strips.len() as f32);
                let (all, _) = ui.allocate_exact_size(size, Sense::hover());
                let first = (seen.top() / line).max(0.0) as usize;
                let last = ((seen.bottom() / line).ceil().max(0.0) as usize).min(strips.len());
                for (i, strip) in strips.iter().enumerate().take(last).skip(first) {
                    let rect = Rect::from_min_size(all.min + vec2(0.0, line * i as f32), vec2(size.x, line));
                    match strip {
                        Strip::Group(g) => draw.group(ui, rect, *g, closed),
                        Strip::Heads => draw.heads(ui, rect),
                        Strip::Row(g, r) => draw.row(ui, rect, *g, *r),
                        Strip::Totals(g) => draw.totals(ui, rect, *g),
                    }
                }
            });
        }
    }
    if table.total == 0 {
        ui.weak("No files match");
    }
    draw.click
}

/// Columns as wide as what is in them, within reason.
fn widths(table: &Table, place: &Place) -> Vec<f32> {
    let rows = || table.groups.iter().flat_map(|g| &g.rows).take(300);
    let letter = place.look.size * 0.53;
    let width = |i: usize, title: &str| {
        let longest = rows().map(|r| r.cells[i].as_ref().map_or(20, |v| text(v, place.index).chars().take(60).count())).max().unwrap_or(0);
        (longest.max(title.chars().count() + 2) as f32 * letter + 22.0).clamp(80.0, 340.0)
    };
    table.columns.iter().enumerate().map(|(i, c)| width(i, &c.title)).collect()
}

fn name(value: Option<&Val>, index: &Index) -> String {
    value.filter(|v| !v.is_empty()).map_or_else(|| "None".into(), |v| text(v, index))
}

fn text(v: &Val, index: &Index) -> String {
    match v {
        Val::File(i) => index.entries[*i].name().to_owned(),
        v => v.text(index).replace('\n', " "),
    }
}

/// The parts of a value, with what those that are links lead to.
fn pieces(v: &Val, index: &Index, out: &mut Vec<(String, Option<Click>)>) {
    match v {
        Val::List(all) => {
            for (i, v) in all.iter().enumerate() {
                if i > 0 {
                    out.push((", ".into(), None));
                }
                pieces(v, index, out);
            }
        }
        Val::Link(l) => out.push((text(v, index), Some(match l.entry {
            Some(i) => Click::File(index.entries[i].path.clone(), l.target.split_once('#').map_or(String::new(), |p| format!("#{}", p.1))),
            None => Click::Vault(l.target.clone()),
        }))),
        Val::File(i) => out.push((text(v, index), Some(Click::File(index.entries[*i].path.clone(), String::new())))),
        Val::Url(url, _) => out.push((text(v, index), Some(Click::Web(url.clone())))),
        Val::Image(inner) => pieces(inner, index, out),
        Val::Text(t) if t.starts_with('#') && t.len() > 1 && !t.contains(char::is_whitespace) => out.push((t.clone(), Some(Click::Tag(t[1..].to_owned())))),
        v => out.push((text(v, index), None)),
    }
}

fn export(table: &Table, index: &Index, csv: bool) -> String {
    let cell = |v: &Result<Val, String>| v.as_ref().map_or(String::new(), |v| text(v, index));
    let line = |cells: Vec<String>| {
        if csv {
            // Quoted where needed, as in RFC 4180.
            let quote = |c: String| if c.contains([',', '"', '\n']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c };
            cells.into_iter().map(quote).collect::<Vec<_>>().join(",") + "\n"
        } else {
            format!("| {} |\n", cells.iter().map(|c| c.replace('|', "\\|")).collect::<Vec<_>>().join(" | "))
        }
    };
    let mut out = line(table.columns.iter().map(|c| c.title.clone()).collect());
    if !csv {
        out += &line(table.columns.iter().map(|_| "---".to_owned()).collect());
    }
    for row in table.groups.iter().flat_map(|g| &g.rows) {
        out += &line(row.cells.iter().map(cell).collect());
    }
    out
}

struct Draw<'a, 'b> {
    place: &'a mut Place<'b>,
    table: &'a Table,
    widths: &'a [f32],
    sort: &'a mut Option<(String, bool)>,
    base: &'a Base,
    view: usize,
    editing: &'a mut Option<Editing>,
    click: Option<Click>,
}

impl Draw<'_, '_> {
    fn columns(&self, rect: Rect) -> impl Iterator<Item = (usize, Rect)> + use<> {
        let mut x = rect.left();
        let (y, widths) = (rect.y_range(), self.widths.to_vec());
        widths.into_iter().enumerate().map(move |(i, w)| {
            x += w;
            (i, Rect::from_x_y_ranges(x - w..=x, y))
        })
    }

    fn font(&self) -> FontId {
        FontId::proportional(self.place.look.size - 1.0)
    }

    fn group(&mut self, ui: &Ui, rect: Rect, g: usize, closed: &mut HashSet<String>) {
        let c = self.place.look.colors;
        let group = &self.table.groups[g];
        let title = name(group.value.as_ref(), self.place.index);
        let sign = if closed.contains(&title) { icon::CHEVRON_RIGHT } else { icon::CHEVRON_DOWN };
        ui.painter().text(rect.left_center() + vec2(9.0, 2.0), Align2::CENTER_CENTER, sign, kit::icon_font(15.0), c.dim);
        let shown = ui.painter().text(rect.left_center() + vec2(22.0, 2.0), Align2::LEFT_CENTER, &title, bold(self.place.look.size), c.bright);
        ui.painter().text(shown.right_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, group.rows.len(), self.font(), c.dim);
        let response = ui.interact(rect, ui.id().with(("group", g)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() && !closed.remove(&title) {
            closed.insert(title);
        }
    }

    fn heads(&mut self, ui: &Ui, rect: Rect) {
        let c = self.place.look.colors;
        for (i, cell) in self.columns(rect) {
            let column = &self.table.columns[i];
            let set = &self.base.views[self.view].sort;
            let now = self.sort.as_ref().or(set.first()).filter(|s| s.0.trim_start_matches("note.") == column.property.trim_start_matches("note."));
            let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
            let title = painter.text(cell.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, &column.title, bold(self.place.look.size - 1.0), c.muted);
            if let Some(s) = now {
                painter.text(title.right_center() + vec2(11.0, 0.0), Align2::CENTER_CENTER, if s.1 { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, kit::icon_font(13.0), c.muted);
            }
            let response = ui.interact(cell, ui.id().with(("head", rect.top() as i32, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() {
                *self.sort = match &*self.sort {
                    Some((p, false)) if *p == column.property => Some((p.clone(), true)),
                    Some((p, true)) if *p == column.property => None,
                    _ => Some((column.property.clone(), false)),
                };
            }
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, c.line));
    }

    fn row(&mut self, ui: &mut Ui, rect: Rect, g: usize, r: usize) {
        let row = &self.table.groups[g].rows[r];
        let c = self.place.look.colors;
        for (i, cell) in self.columns(rect) {
            ui.push_id((row.entry, g, i), |ui| self.cell(ui, cell, row, i));
            ui.painter().vline(cell.right(), cell.y_range(), Stroke::new(0.5, c.line));
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(0.5, c.line));
    }

    fn cell(&mut self, ui: &mut Ui, cell: Rect, row: &Line, i: usize) {
        let look = self.place.look;
        let entry = &self.place.index.entries[row.entry];
        let property = &self.table.columns[i].property;
        let own = property.strip_prefix("note.").unwrap_or(property);
        let editable = entry.note.is_some() && (property.starts_with("note.") || !property.starts_with("file.") && !property.starts_with("formula."));
        if let Some(e) = self.editing.as_mut().filter(|e| e.entry == entry.path && e.property == own) {
            let edit = ui.put(cell.shrink(1.0), egui::TextEdit::singleline(&mut e.text).font(FontId::proportional(look.size - 1.0)).vertical_align(egui::Align::Center));
            if !std::mem::replace(&mut e.started, true) {
                edit.request_focus();
            } else if edit.has_focus() {
                crate::ui::keep_in_sight(ui, edit.id, cell);
            } else if edit.lost_focus() {
                if !ui.input(|i| i.key_pressed(Key::Escape)) && e.text != e.old.text() {
                    self.click = Some(Click::Set(e.entry.clone(), e.property.clone(), Some(Value::typed(&e.text, &e.old))));
                }
                *self.editing = None;
            }
            return;
        }
        // Below the links, which come later.
        let under = editable.then(|| ui.interact(cell, ui.id().with("cell"), Sense::click()));
        if under.is_some_and(|u| u.double_clicked()) {
            let known = entry.note.iter().flat_map(|n| &n.properties).find(|p| p.0 == own);
            let old = known.map_or(Value::Null, |p| p.1.clone());
            // A comma inside of an item would split it.
            let whole = !matches!(&old, Value::List(all) if all.iter().any(|v| v.text().contains(',')));
            if old.is_simple() && whole {
                *self.editing = Some(Editing { entry: entry.path.clone(), property: known.map_or(own, |p| &p.0).to_owned(), text: old.text(), old, started: false });
            }
        }
        match &row.cells[i] {
            Err(e) => {
                let shown = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                shown.text(cell.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, e, self.font(), ui.visuals().error_fg_color);
                ui.interact(cell, ui.id().with("why"), Sense::hover()).on_hover_text(e);
            }
            Ok(Val::Bool(done)) => {
                let square = Rect::from_center_size(cell.left_center() + vec2(17.0, 0.0), vec2(1.0, 1.0) * look.size * 0.95);
                checkbox(ui.painter(), square, *done, &look.colors);
                if editable && ui.interact(square.expand(if kit::phone(ui) { 12.0 } else { 3.0 }), ui.id().with("check"), Sense::click()).clicked() {
                    self.click = Some(Click::Set(entry.path.clone(), own.to_owned(), Some(Value::Bool(!done))));
                }
            }
            Ok(v) => self.value(ui, cell.shrink2(vec2(8.0, 0.0)), v, row, property, false),
        }
    }

    /// Writes a value in one line, as far as there is room.
    fn value(&mut self, ui: &Ui, space: Rect, v: &Val, row: &Line, property: &str, strong: bool) {
        let c = self.place.look.colors;
        let index = self.place.index;
        let mut all = Vec::new();
        // The name of a file leads to it.
        if matches!(property, "file.name" | "file.basename" | "file.path" | "file.file") {
            let entry = &index.entries[row.entry];
            let shown = if property == "file.path" { entry.path.clone() } else { entry.name().to_owned() };
            all.push((shown, Some(Click::File(entry.path.clone(), String::new()))));
        } else {
            pieces(v, index, &mut all);
        }
        let painter = ui.painter().with_clip_rect(space.expand2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
        let font = if strong { bold(self.place.look.size) } else { self.font() };
        let mut x = space.left();
        for (i, (text, click)) in all.into_iter().enumerate() {
            if x >= space.right() {
                break;
            }
            let color = if click.is_some() && !strong { c.accent } else if strong { c.bright } else { c.text };
            let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(space.right() - x);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let at = Rect::from_min_size(pos2(x, space.center().y - galley.size().y / 2.0), galley.size());
            x = at.right();
            painter.galley(at.min, galley, color);
            if let Some(click) = click {
                let response = ui.interact(at.intersect(space), ui.id().with(("link", property, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if response.clicked() {
                    self.click = Some(click);
                }
            }
        }
    }

    fn totals(&mut self, ui: &Ui, rect: Rect, g: usize) {
        let c = self.place.look.colors;
        for (i, cell) in self.columns(rect) {
            if let Some((name, result)) = &self.table.groups[g].summaries[i] {
                ui.painter().with_clip_rect(cell.intersect(ui.clip_rect())).text(cell.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, format!("{name} {result}"), self.font(), c.dim);
            }
        }
    }

    fn card_height(&self) -> f32 {
        let line = self.place.look.size * 1.5;
        let picture = if self.base.views[self.view].image.is_some() { 130.0 } else { 0.0 };
        picture + 16.0 + line * self.table.columns.len() as f32
    }

    fn card(&mut self, ui: &mut Ui, rect: Rect, g: usize, r: usize, sense: Sense) -> egui::Response {
        let look = self.place.look;
        let c = look.colors;
        let row = &self.table.groups[g].rows[r];
        let entry = &self.place.index.entries[row.entry];
        ui.painter().rect(rect, 8.0, c.window, Stroke::new(1.0, c.line), StrokeKind::Inside);
        ui.push_id((row.entry, g), |ui| {
            let whole = ui.interact(rect, ui.id().with("card"), sense).on_hover_cursor(CursorIcon::PointingHand);
            let title = Path::new(&entry.path).file_stem().unwrap_or_default().to_string_lossy();
            whole.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &*title));
            if whole.clicked() {
                self.click = Some(Click::File(entry.path.clone(), String::new()));
            }
            let mut top = rect.top();
            if self.base.views[self.view].image.is_some() {
                let space = Rect::from_min_size(rect.min, vec2(rect.width(), 130.0)).shrink(1.0);
                if let Some(v) = &row.image {
                    self.picture(ui, space, v, row.entry);
                }
                top += 130.0;
            }
            let line = look.size * 1.5;
            top += 8.0;
            for (i, column) in self.table.columns.iter().enumerate() {
                let mut space = Rect::from_min_size(pos2(rect.left() + 10.0, top + line * i as f32), vec2(rect.width() - 20.0, line));
                match &row.cells[i] {
                    Ok(v) if i == 0 => self.value(ui, space, v, row, &column.property, true),
                    Ok(v) if !v.is_empty() => {
                        let title = ui.painter().text(space.left_center(), Align2::LEFT_CENTER, format!("{}  ", column.title), FontId::proportional(look.size - 3.0), c.dim);
                        space.min.x = title.right().min(space.center().x);
                        self.value(ui, space, v, row, &column.property, false);
                    }
                    _ => {}
                }
            }
            whole
        })
        .inner
    }

    fn picture(&mut self, ui: &Ui, space: Rect, v: &Val, from: usize) {
        let index = self.place.index;
        let entry = match v {
            Val::Link(l) => l.entry,
            Val::File(i) => Some(*i),
            Val::Image(inner) => return self.picture(ui, space, inner, from),
            v => index.resolve(&v.text(index), from),
        };
        let Some(entry) = entry.map(|e| &index.entries[e]).filter(|e| is_picture(&e.path)) else { return };
        if let Picture::Ready(texture, full) = self.place.images.get(ui.ctx(), &self.place.root.join(&entry.path), entry.version() as i64) {
            // Fills the space and cuts off what is left over.
            let full = *full;
            let scale = (space.width() / full.x).max(space.height() / full.y);
            let part = space.size() / (full * scale);
            let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
            egui::Image::new((texture.id(), space.size())).uv(uv).corner_radius(egui::CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }).paint_at(ui, space);
        }
    }

    fn cards(&mut self, ui: &mut Ui, closed: &mut HashSet<String>) {
        let (gap, high) = (12.0, self.card_height());
        let wide = ui.available_width() - 16.0;
        let across = ((wide + gap) / (CARD + gap)).floor().max(1.0);
        let width = (wide + gap) / across - gap;
        let title = self.place.look.size * 2.0;
        let mut area = egui::ScrollArea::vertical().id_salt("cards").auto_shrink([false, self.place.embedded]);
        if self.place.embedded && !crate::kit::paper(ui) {
            area = area.max_height(high * 2.5);
        }
        area.show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min;
            let mut y = 0.0;
            for (g, group) in self.table.groups.iter().enumerate() {
                if group.value.is_some() {
                    self.group(ui, Rect::from_min_size(origin + vec2(0.0, y), vec2(wide, title)), g, closed);
                    y += title + 4.0;
                    if closed.contains(&name(group.value.as_ref(), self.place.index)) {
                        continue;
                    }
                }
                for start in (0..group.rows.len()).step_by(across as usize) {
                    if y + high >= seen.top() && y <= seen.bottom() {
                        for r in start..(start + across as usize).min(group.rows.len()) {
                            let x = (r - start) as f32 * (width + gap);
                            self.card(ui, Rect::from_min_size(origin + vec2(x, y), vec2(width, high)), g, r, Sense::click());
                        }
                    }
                    y += high + gap;
                }
            }
            ui.allocate_exact_size(vec2(wide, y), Sense::hover());
        });
    }

    /// What a note gets when its card is dropped on another column: the same as the notes there.
    fn moved(&self, path: &str, g: usize) -> Option<Click> {
        let property = self.base.views[self.view].group_property()?;
        let group = &self.table.groups[g];
        let of = |note: usize| self.place.index.entries[note].note.as_ref()?.properties.iter().find(|p| p.0 == property).map(|p| p.1.clone());
        let known = group.rows.first().and_then(|r| of(r.entry));
        let value = match &group.value {
            Some(v) if !v.is_empty() => Some(known.unwrap_or_else(|| Value::typed(&text(v, self.place.index), &Value::Null))),
            _ => None,
        };
        Some(Click::Set(path.to_owned(), property.to_owned(), value))
    }

    fn board(&mut self, ui: &mut Ui) {
        let movable = self.base.views[self.view].group_property().is_some();
        let (gap, high, wide) = (12.0, self.card_height(), CARD + 20.0);
        let height = if self.place.embedded { high * 3.0 } else { ui.available_height() - 12.0 };
        egui::ScrollArea::horizontal().id_salt("board").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                for (g, group) in self.table.groups.iter().enumerate() {
                    let column = Rect::from_min_size(ui.cursor().min, vec2(wide, height));
                    let over = movable && egui::DragAndDrop::has_payload_of_type::<Card>(ui.ctx()) && ui.rect_contains_pointer(column);
                    if over {
                        ui.painter().rect_filled(column.expand2(vec2(2.0, 0.0)), 8.0, self.place.look.colors.accent.gamma_multiply(0.12));
                        if ui.input(|i| i.pointer.any_released())
                            && let Some(card) = egui::DragAndDrop::take_payload::<Card>(ui.ctx())
                            && card.1 != g
                        {
                            self.click = self.moved(&card.0, g);
                        }
                    }
                    ui.push_id(g, |ui| ui.vertical(|ui| {
                        ui.set_width(wide);
                        let title = name(group.value.as_ref(), self.place.index);
                        let (size, c) = (self.place.look.size, self.place.look.colors);
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&title).font(bold(size)).color(c.bright));
                            ui.label(RichText::new(group.rows.len().to_string()).size(size - 1.5).color(c.dim));
                        });
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical().max_height((height - 44.0).max(high)).auto_shrink([false, true]).show_rows(ui, high + gap, group.rows.len(), |ui, rows| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for r in rows {
                                let (rect, _) = ui.allocate_exact_size(vec2(CARD, high + gap), Sense::hover());
                                let sense = if movable { Sense::click_and_drag() } else { Sense::click() };
                                let grip = self.card(ui, Rect::from_min_size(rect.min, vec2(CARD, high)), g, r, sense);
                                let entry = &self.place.index.entries[group.rows[r].entry];
                                if movable && entry.note.is_some() {
                                    grip.dnd_set_drag_payload(Card(entry.path.clone(), g));
                                    if grip.dragged() && let Some(at) = ui.input(|i| i.pointer.hover_pos()) {
                                        ui.set_cursor_icon(CursorIcon::Grabbing);
                                        let front = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, grip.id));
                                        let galley = front.layout_no_wrap(entry.name().to_owned(), self.font(), self.place.look.colors.bright);
                                        let area = Rect::from_min_size(at + vec2(12.0, 6.0), galley.size() + vec2(20.0, 10.0));
                                        front.rect(area, 6.0, self.place.look.colors.window, Stroke::new(1.0, self.place.look.colors.accent), StrokeKind::Inside);
                                        front.galley(area.min + vec2(10.0, 5.0), galley, self.place.look.colors.bright);
                                    }
                                }
                            }
                        });
                    }));
                }
            });
        });
    }

    fn list(&mut self, ui: &mut Ui) {
        let line = (self.place.look.size * 1.6).round();
        let rows: Vec<(usize, Option<usize>)> = self.table.groups.iter().enumerate().flat_map(|(g, group)| group.value.iter().map(move |_| (g, None)).chain((0..group.rows.len()).map(move |r| (g, Some(r))))).collect();
        let mut area = egui::ScrollArea::vertical().id_salt("list").auto_shrink([false, self.place.embedded]);
        if self.place.embedded && !crate::kit::paper(ui) {
            area = area.max_height(line * EMBEDDED);
        }
        let c = self.place.look.colors;
        ui.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui, line, rows.len(), |ui, seen| {
            for (g, r) in &rows[seen] {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), line), Sense::hover());
                let group = &self.table.groups[*g];
                let Some(r) = r else {
                    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name(group.value.as_ref(), self.place.index), bold(self.place.look.size), c.bright);
                    continue;
                };
                let row = &group.rows[*r];
                ui.painter().circle_filled(rect.left_center() + vec2(8.0, 0.0), 2.2, c.dim);
                ui.push_id((row.entry, g), |ui| {
                    let mut x = rect.left() + 20.0;
                    for (i, v) in row.cells.iter().enumerate() {
                        let Ok(v) = v else { continue };
                        if v.is_empty() || x >= rect.right() {
                            continue;
                        }
                        let property = &self.table.columns[i].property;
                        let shown = if property == "file.name" { self.place.index.entries[row.entry].name().to_owned() } else { text(v, self.place.index) };
                        let wide = ui.fonts_mut(|f| f.layout_no_wrap(shown, self.font(), c.text).size().x);
                        self.value(ui, Rect::from_x_y_ranges(x..=(x + wide + 2.0).min(rect.right()), rect.y_range()), v, row, property, false);
                        x += wide + 16.0;
                    }
                });
            }
        });
    }
}
