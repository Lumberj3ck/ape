//! Canvases: cards and arrows on an endless surface, in the open JSON Canvas format
//! (jsoncanvas.org). Fields that are not known here are kept.

use crate::images::is_picture;
use crate::reader::{self, Click, Env, Memory, Pointer};
use crate::theme::Look;
use crate::workspace::{Tab, locate};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use ape_core::{Block, document};

const SIDES: [(&str, Vec2); 4] = [("top", vec2(0.0, -1.0)), ("right", vec2(1.0, 0.0)), ("bottom", vec2(0.0, 1.0)), ("left", vec2(-1.0, 0.0))];
const COLORS: [(&str, u32); 6] = [("Red", 0xe05252), ("Orange", 0xe0883e), ("Yellow", 0xd8b93c), ("Green", 0x4fae62), ("Cyan", 0x45a8b0), ("Purple", 0x8d6fd1)];
const CARD: Vec2 = vec2(260.0, 120.0);
const NOTE: Vec2 = vec2(400.0, 400.0);

#[derive(Default)]
pub struct Canvas {
    /// The canvas and version that `model` was read from.
    seen: Option<(String, u64)>,
    model: Model,
    problem: Option<String>,
    /// The point in the middle, and the scale; 0 until everything was brought into view.
    middle: Vec2,
    zoom: f32,
    selected: HashSet<String>,
    held: Option<Held>,
    editing: Option<Editing>,
    undo: Vec<String>,
    redo: Vec<String>,
    /// Cards as they were drawn: their text, and how high it is and how far it is scrolled.
    texts: HashMap<String, (String, Rc<Vec<Block>>)>,
    scroll: HashMap<String, (f32, f32)>,
    memory: Memory,
    /// How much room there was, which a keyboard on the screen takes from.
    high: f32,
}

/// What the mouse button holds.
enum Held {
    /// Cards with where they were, and how far the mouse went.
    Cards(Vec<(usize, Rect)>, Vec2),
    Corner(usize, Rect, Vec2),
    /// A new arrow from a side of a card.
    Arrow(usize, usize),
    /// Everything between here and the mouse gets selected.
    Area(Pos2),
}

/// The text of a card, or the label of a group or arrow.
struct Editing {
    id: String,
    text: String,
    started: bool,
    /// Whether the state before it can be brought back already.
    kept: bool,
}

#[derive(Default)]
struct Model {
    rest: Map<String, Value>,
    nodes: Vec<Item>,
    edges: Vec<Item>,
}

struct Item {
    id: String,
    all: Map<String, Value>,
    /// Empty for arrows.
    rect: Rect,
}

impl Item {
    fn new(value: Value) -> Result<Item, String> {
        let Value::Object(all) = value else { return Err("a card or arrow is not an object".into()) };
        let get = |name: &str| all.get(name).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let rect = Rect::from_min_size(pos2(get("x"), get("y")), vec2(get("width"), get("height")));
        Ok(Item { id: all.get("id").and_then(Value::as_str).unwrap_or_default().to_owned(), rect, all })
    }

    fn str(&self, name: &str) -> &str {
        self.all.get(name).and_then(Value::as_str).unwrap_or_default()
    }

    fn kind(&self) -> &str {
        self.str("type")
    }

    /// The field that a person can edit here.
    fn field(&self) -> Option<&'static str> {
        match self.kind() {
            "text" => Some("text"),
            "group" | "" => Some("label"),
            _ => None,
        }
    }

    fn color(&self) -> Option<Color32> {
        let color = self.str("color");
        match color.parse::<usize>() {
            Ok(n @ 1..=6) => Some(hex(COLORS[n - 1].1)),
            _ => Some(hex(u32::from_str_radix(color.strip_prefix('#').filter(|c| c.len() == 6)?, 16).ok()?)),
        }
    }

    fn place(&mut self, rect: Rect) {
        self.rect = rect;
        for (name, value) in [("x", rect.left()), ("y", rect.top()), ("width", rect.width()), ("height", rect.height())] {
            self.all.insert(name.into(), (value.round() as i64).into());
        }
    }
}

fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

impl Model {
    fn read(text: &str) -> Result<Model, String> {
        let mut rest = match text.trim() {
            "" => Map::new(),
            text => serde_json::from_str::<Map<String, Value>>(text).map_err(|e| e.to_string())?,
        };
        let mut list = |name: &str| match rest.shift_remove(name) {
            Some(Value::Array(all)) => all.into_iter().map(Item::new).collect::<Result<Vec<_>, _>>(),
            None => Ok(Vec::new()),
            _ => Err(format!("“{name}” is not a list")),
        };
        Ok(Model { nodes: list("nodes")?, edges: list("edges")?, rest })
    }

    /// One line for each card and arrow, as Obsidian does, which keeps differences small.
    fn write(&self) -> String {
        let list = |items: &[Item]| {
            let lines: Vec<String> = items.iter().map(|i| format!("\t\t{}", Value::Object(i.all.clone()))).collect();
            if lines.is_empty() { "[]".to_owned() } else { format!("[\n{}\n\t]", lines.join(",\n")) }
        };
        let mut out = format!("{{\n\t\"nodes\":{},\n\t\"edges\":{}", list(&self.nodes), list(&self.edges));
        for (name, value) in &self.rest {
            out += &format!(",\n\t{}:{value}", Value::from(name.as_str()));
        }
        out + "\n}"
    }

    fn node(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    fn new_id(&self) -> String {
        let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        loop {
            // SplitMix64, which is enough for names that only have to differ.
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let id = format!("{:016x}", z ^ (z >> 31));
            if !self.nodes.iter().chain(&self.edges).any(|i| i.id == id) {
                return id;
            }
        }
    }

    fn add(&mut self, mut node: Value, rect: Rect) -> String {
        let id = self.new_id();
        node["id"] = id.clone().into();
        let mut item = Item::new(node).expect("an object");
        item.place(rect);
        // Groups lie underneath.
        let at = if item.kind() == "group" { 0 } else { self.nodes.len() };
        self.nodes.insert(at, item);
        id
    }

    fn remove(&mut self, ids: &HashSet<String>) {
        self.nodes.retain(|n| !ids.contains(&n.id));
        self.edges.retain(|e| !ids.contains(&e.id) && !ids.contains(e.str("fromNode")) && !ids.contains(e.str("toNode")));
    }

    /// The bend of an arrow, or nothing if one of its cards is missing.
    fn curve(&self, edge: &Item) -> Option<[Pos2; 4]> {
        let end = |node: &str, side: &str, normal: usize| {
            let rect = self.nodes[self.node(edge.str(node))?].rect;
            let side = SIDES.iter().position(|s| s.0 == edge.str(side)).unwrap_or(normal);
            Some((side_of(rect, side), SIDES[side].1))
        };
        let ((a, da), (b, db)) = (end("fromNode", "fromSide", 1)?, end("toNode", "toSide", 3)?);
        Some(bend(a, da, b, db))
    }
}

fn side_of(rect: Rect, side: usize) -> Pos2 {
    rect.center() + rect.size() / 2.0 * SIDES[side].1
}

fn nearest_side(rect: Rect, p: Pos2) -> usize {
    (0..4).min_by(|&a, &b| side_of(rect, a).distance(p).total_cmp(&side_of(rect, b).distance(p))).unwrap()
}

fn bend(a: Pos2, da: Vec2, b: Pos2, db: Vec2) -> [Pos2; 4] {
    let far = (a.distance(b) / 2.0).clamp(40.0, 200.0);
    [a, a + da * far, b + db * far, b]
}

fn along([a, b, c, d]: [Pos2; 4], t: f32) -> Pos2 {
    let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
    ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
}

/// Changes the path of a file on every card that shows it. Returns the new text if there is one.
pub fn renamed(text: &str, moved: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let mut model = Model::read(text).ok()?;
    let mut changed = false;
    for node in model.nodes.iter_mut().filter(|n| n.kind() == "file") {
        if let Some(new) = moved(node.str("file")) {
            node.all.insert("file".into(), new.into());
            changed = true;
        }
    }
    changed.then(|| model.write())
}

/// Adds a card for a file below everything else.
pub fn with_file(text: &str, path: &str) -> Result<String, String> {
    let mut model = Model::read(text)?;
    let all = model.nodes.iter().fold(Rect::NOTHING, |r, n| r.union(n.rect));
    let at = if model.nodes.is_empty() { Pos2::ZERO } else { all.left_bottom() + vec2(0.0, 40.0) };
    model.add(json!({ "type": "file", "file": path }), Rect::from_min_size(at, NOTE));
    Ok(model.write())
}

pub fn show(ui: &mut Ui, tab: &mut Tab, canvas: &mut Canvas, env: &mut Env, active: bool) -> Option<Click> {
    if canvas.seen.as_ref().is_none_or(|(p, v)| *p != tab.path || *v != tab.version) {
        if canvas.seen.as_ref().is_none_or(|(p, _)| *p != tab.path) {
            *canvas = Canvas::default();
        }
        // Undoing would take back what another program did as well.
        (canvas.undo, canvas.redo, canvas.held) = Default::default();
        (canvas.model, canvas.problem) = match Model::read(&tab.text) {
            Ok(model) => (model, None),
            Err(e) => (Model::default(), Some(e)),
        };
        canvas.seen = Some((tab.path.clone(), tab.version));
    }
    if let Some(problem) = &canvas.problem {
        // It is left alone, so that a damaged file is not lost.
        ui.colored_label(ui.visuals().error_fg_color, format!("This canvas cannot be read: {problem}"));
        return None;
    }
    let mut screen = Screen { canvas, tab, env, rect: Rect::NOTHING, click: None, remove: false };
    screen.show(ui, active);
    screen.click
}

struct Screen<'a, 'b> {
    canvas: &'a mut Canvas,
    tab: &'a mut Tab,
    env: &'a mut Env<'b>,
    rect: Rect,
    click: Option<Click>,
    /// Whether what is selected goes away once everything is drawn.
    remove: bool,
}

impl Screen<'_, '_> {
    fn out(&self, p: Pos2) -> Pos2 {
        self.rect.center() + (p.to_vec2() - self.canvas.middle) * self.canvas.zoom
    }

    fn out_rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.out(r.min), self.out(r.max))
    }

    fn back(&self, p: Pos2) -> Pos2 {
        ((p - self.rect.center()) / self.canvas.zoom + self.canvas.middle).to_pos2()
    }

    /// Writes the model to the note, which saves it like any other.
    fn changed(&mut self) {
        self.canvas.redo.clear();
        let new = self.canvas.model.write();
        let old = std::mem::replace(&mut self.tab.text, new);
        self.canvas.undo.push(old);
        self.write();
    }

    fn write(&mut self) {
        self.tab.edited();
        self.canvas.seen = Some((self.tab.path.clone(), self.tab.version));
    }

    fn travel(&mut self, back: bool) {
        let c = &mut *self.canvas;
        let (from, to) = if back { (&mut c.undo, &mut c.redo) } else { (&mut c.redo, &mut c.undo) };
        let Some(text) = from.pop() else { return };
        to.push(std::mem::replace(&mut self.tab.text, text));
        c.model = Model::read(&self.tab.text).unwrap_or_default();
        c.editing = None;
        self.write();
    }

    fn edit(&mut self, id: &str) {
        let c = &mut *self.canvas;
        let item = c.model.nodes.iter().chain(&c.model.edges).find(|i| i.id == id);
        if let Some((item, field)) = item.and_then(|i| Some((i, i.field()?))) {
            c.editing = Some(Editing { id: id.to_owned(), text: item.str(field).to_owned(), started: false, kept: false });
            c.selected = HashSet::from([id.to_owned()]);
        }
    }

    fn add_card(&mut self, at: Pos2) -> String {
        let id = self.canvas.model.add(json!({ "type": "text", "text": "" }), Rect::from_center_size(at, CARD));
        self.changed();
        self.edit(&id);
        id
    }

    fn fit(&mut self) {
        let all = self.canvas.model.nodes.iter().fold(Rect::NOTHING, |r, n| r.union(n.rect));
        (self.canvas.middle, self.canvas.zoom) = if all.is_finite() {
            let zoom = (self.rect.size() / (all.size() + Vec2::splat(80.0))).min_elem();
            (all.center().to_vec2(), zoom.clamp(0.05, 1.0))
        } else {
            (Vec2::ZERO, 1.0)
        };
    }

    fn show(&mut self, ui: &mut Ui, active: bool) {
        let (rect, ground) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.rect = rect;
        if self.canvas.zoom == 0.0 {
            self.fit();
        }
        if std::mem::replace(&mut self.canvas.high, rect.height()) > rect.height() + 1.0
            && let Some(i) = self.canvas.editing.as_ref().and_then(|e| self.canvas.model.node(&e.id))
        {
            // The card being written goes where it can still be seen, at least its beginning.
            let card = self.out_rect(self.canvas.model.nodes[i].rect).expand(16.0);
            let under = (card.bottom() - rect.bottom()).max(0.0).min((card.top() - rect.top()).max(0.0));
            let above = (rect.top() - card.top()).max(0.0);
            self.canvas.middle.y += (under - above) / self.canvas.zoom;
        }
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        self.navigate(ui, &ground);

        // Groups lie underneath everything, then arrows, then cards.
        let nodes = &self.canvas.model.nodes;
        let (groups, cards): (Vec<usize>, Vec<usize>) = (0..nodes.len()).partition(|&i| nodes[i].kind() == "group");
        for i in groups {
            self.node(ui, i);
        }
        self.edges(ui, &ground);
        for i in cards {
            self.node(ui, i);
        }
        self.handles(ui);
        self.ground(ui, &ground);
        self.held(ui);
        self.label(ui);
        self.buttons(ui);
        if active {
            self.keys(ui);
        }
        if self.remove {
            self.delete();
        }
    }

    fn navigate(&mut self, ui: &Ui, ground: &egui::Response) {
        let Some(p) = ui.ctx().pointer_hover_pos().filter(|p| self.rect.contains(*p) && ui.ctx().layer_id_at(*p) == Some(ui.layer_id())) else { return };
        let (mut scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        // A single selected card scrolls instead, as far as it can.
        let c = &mut *self.canvas;
        if let (1, Some(i)) = (c.selected.len(), c.selected.iter().next().and_then(|id| c.model.node(id)))
            && scroll.y != 0.0
        {
            let card = Rect::from_center_size(self.rect.center() + (c.model.nodes[i].rect.center().to_vec2() - c.middle) * c.zoom, c.model.nodes[i].rect.size() * c.zoom);
            if let Some((height, at)) = c.scroll.get_mut(&c.model.nodes[i].id).filter(|(h, _)| card.contains(p) && *h > card.height()) {
                *at = (*at - scroll.y).clamp(0.0, *height - card.height());
                scroll = Vec2::ZERO;
            }
        }
        if pinch != 1.0 {
            let under = self.back(p);
            self.canvas.zoom = (self.canvas.zoom * pinch).clamp(0.05, 4.0);
            // Keep what is under the pointer in place.
            self.canvas.middle += under - self.back(p);
        } else {
            self.canvas.middle -= scroll / self.canvas.zoom;
        }
        if ground.dragged_by(PointerButton::Middle) || ui.input(|i| i.pointer.middle_down()) {
            self.canvas.middle -= ui.input(|i| i.pointer.delta()) / self.canvas.zoom;
        }
    }

    fn node(&mut self, ui: &mut Ui, i: usize) {
        let (id, inner) = (self.canvas.model.nodes[i].id.clone(), self.canvas.model.nodes[i].rect);
        let rect = self.out_rect(inner);
        if !ui.is_rect_visible(rect.expand(24.0)) {
            return;
        }
        let c = self.env.look.colors;
        let zoom = self.canvas.zoom;
        let color = self.canvas.model.nodes[i].color();
        let selected = self.canvas.selected.contains(&id);
        let group = self.canvas.model.nodes[i].kind() == "group";
        let border = if selected { Stroke::new(2.0, c.accent) } else { Stroke::new(1.0, color.unwrap_or(c.line)) };
        let fill = match color {
            Some(color) if group => color.gamma_multiply(0.08),
            Some(color) => mix(c.window, color, 0.14),
            None if group => c.line.gamma_multiply(0.15),
            None => c.window,
        };
        ui.painter().rect(rect, 6.0, fill, border, StrokeKind::Inside);

        let editing = self.canvas.editing.as_ref().is_some_and(|e| e.id == id);
        let response = ui.interact(rect, ui.id().with(("card", &id)), Sense::click_and_drag());
        self.press(ui, &response, i);
        if group {
            if !editing {
                let label = self.canvas.model.nodes[i].str("label");
                ui.painter().text(rect.left_top() - vec2(0.0, 4.0), Align2::LEFT_BOTTOM, label, FontId::proportional((15.0 * zoom).max(9.0)), color.unwrap_or(c.dim));
            }
            return;
        }
        if editing {
            return self.editor(ui, rect);
        }
        let look = Look { size: self.env.look.size * zoom, width: f32::INFINITY, ..*self.env.look };
        // Too small to read, and slow to lay out for a large canvas.
        if look.size < 3.5 {
            return;
        }
        let file = self.canvas.model.nodes[i].kind() == "file";
        let found = if file { self.env.index.find(self.canvas.model.nodes[i].str("file")) } else { None };
        let picture = found.is_some_and(|f| is_picture(&self.env.index.entries[f].path));
        if file && !picture {
            let name = found.map_or(self.canvas.model.nodes[i].str("file"), |f| self.env.index.entries[f].name());
            ui.painter().text(rect.left_top() - vec2(0.0, 3.0), Align2::LEFT_BOTTOM, name, FontId::proportional((13.0 * zoom).max(8.0)), c.dim);
        }
        let space = if picture { rect.shrink(1.0) } else { rect.shrink2(vec2(14.0, 10.0) * zoom.min(1.0)) };
        let scrolled = self.canvas.scroll.get(&id).map_or(0.0, |s| s.1);
        let builder = egui::UiBuilder::new().max_rect(space.translate(vec2(0.0, -scrolled))).id_salt(("content", &id)).layout(egui::Layout::top_down(egui::Align::Min));
        let content = &mut ui.new_child(builder);
        content.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        let pointer = Pointer { at: response.hover_pos(), clicked: response.clicked() };
        let env = &mut Env { addons: self.env.addons, root: self.env.root, index: self.env.index, look: &look, vault: self.env.vault };
        let node = &self.canvas.model.nodes[i];
        let from = env.index.find(&self.tab.path);
        let click = match (node.kind(), found) {
            ("file", Some(found)) => {
                let part = node.str("subpath").strip_prefix('#');
                reader::file(content, found, part, env, &mut self.canvas.memory, pointer)
            }
            ("file", None) => {
                content.colored_label(c.dim, "This file is not in the vault");
                None
            }
            (kind, _) => {
                let text = if kind == "link" { node.str("url") } else { node.str("text") };
                if self.canvas.texts.get(&id).is_none_or(|(t, _)| t != text) {
                    // An address is not Markdown, although it can look like it.
                    let shown = if kind == "link" { format!("<{text}>") } else { text.to_owned() };
                    self.canvas.texts.insert(id.clone(), (text.to_owned(), Rc::new(document(&shown))));
                }
                let blocks = self.canvas.texts[&id].1.clone();
                reader::blocks(content, &blocks, env, &mut self.canvas.memory, from, pointer)
            }
        };
        let height = content.min_rect().height() + (rect.height() - space.height());
        self.canvas.scroll.entry(id).and_modify(|s| *s = (height, s.1.min((height - rect.height()).max(0.0)))).or_insert((height, 0.0));
        match click {
            Some(Click::Task(at)) => {
                let text = self.canvas.model.nodes[i].str("text").to_owned();
                if let Some(state) = text.as_bytes().get(at + 1) {
                    let new = if *state == b' ' { "x" } else { " " };
                    self.canvas.model.nodes[i].all.insert("text".into(), format!("{}{new}{}", &text[..at + 1], &text[at + 2..]).into());
                    self.changed();
                }
            }
            Some(click) => self.click = Some(click),
            None => {}
        }
    }

    /// Selecting, moving and opening a card, and its menu.
    fn press(&mut self, ui: &Ui, response: &egui::Response, i: usize) {
        let id = self.canvas.model.nodes[i].id.clone();
        let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if response.clicked() || response.secondary_clicked() || response.drag_started_by(PointerButton::Primary) {
            if self.canvas.editing.as_ref().is_some_and(|e| e.id != id) {
                self.canvas.editing = None;
            }
            if more && response.clicked() {
                if !self.canvas.selected.remove(&id) {
                    self.canvas.selected.insert(id.clone());
                }
            } else if !self.canvas.selected.contains(&id) || response.clicked() {
                self.canvas.selected = HashSet::from([id.clone()]);
            }
        }
        if response.drag_started_by(PointerButton::Primary) {
            let model = &self.canvas.model;
            let picked: Vec<Rect> = model.nodes.iter().filter(|n| n.kind() == "group" && self.canvas.selected.contains(&n.id)).map(|n| n.rect).collect();
            // What lies inside a group moves with it.
            let moves = |n: &Item| self.canvas.selected.contains(&n.id) || picked.iter().any(|g| g.contains_rect(n.rect));
            let cards = model.nodes.iter().enumerate().filter(|(_, n)| moves(n)).map(|(i, n)| (i, n.rect)).collect();
            self.canvas.held = Some(Held::Cards(cards, self.gone(ui)));
        }
        if response.double_clicked() {
            let node = &self.canvas.model.nodes[i];
            match node.kind() {
                "file" => self.click = Some(Click::File(node.str("file").to_owned(), node.str("subpath").trim_start_matches('#').to_owned())),
                "link" => self.click = Some(Click::Web(node.str("url").to_owned())),
                _ => self.edit(&id),
            }
        }
        response.context_menu(|ui| self.menu(ui, &id));
    }

    fn menu(&mut self, ui: &mut Ui, id: &str) {
        let editable = self.canvas.model.nodes.iter().chain(&self.canvas.model.edges).find(|i| i.id == id).and_then(Item::field);
        if let Some(field) = editable
            && ui.button(if field == "text" { "Edit" } else { "Change label" }).clicked()
        {
            self.edit(id);
        }
        let mut color = None;
        ui.horizontal(|ui| {
            for (i, (name, rgb)) in COLORS.iter().enumerate() {
                let size = if crate::kit::phone(ui) { 38.0 } else { 18.0 };
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
                ui.painter().circle_filled(rect.center(), size * 0.33 + 1.0, hex(*rgb));
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *name));
                if response.on_hover_text(*name).clicked() {
                    color = Some(Some((i + 1).to_string()));
                }
            }
        });
        if ui.button("No color").clicked() {
            color = Some(None);
        }
        if let Some(color) = color {
            let c = &mut *self.canvas;
            for item in c.model.nodes.iter_mut().chain(&mut c.model.edges).filter(|i| c.selected.contains(&i.id)) {
                match &color {
                    Some(color) => item.all.insert("color".into(), color.as_str().into()),
                    None => item.all.shift_remove("color"),
                };
            }
            self.changed();
            ui.close();
        }
        if ui.button("Delete").clicked() {
            self.remove = true;
        }
    }

    fn delete(&mut self) {
        let ids = std::mem::take(&mut self.canvas.selected);
        if !ids.is_empty() {
            self.canvas.model.remove(&ids);
            self.changed();
        }
    }

    /// The text field of the card being edited.
    fn editor(&mut self, ui: &mut Ui, rect: Rect) {
        let size = self.env.look.size * self.canvas.zoom.max(0.6);
        let space = rect.shrink2(vec2(14.0, 10.0) * self.canvas.zoom.min(1.0));
        let builder = egui::UiBuilder::new().max_rect(space).layout(egui::Layout::top_down(egui::Align::Min));
        let content = &mut ui.new_child(builder);
        content.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("card editor").auto_shrink(false).show(content, |ui| self.field(ui, size, true));
    }

    fn field(&mut self, ui: &mut Ui, size: f32, lines: bool) {
        let Some(editing) = &mut self.canvas.editing else { return };
        let edit = if lines { egui::TextEdit::multiline(&mut editing.text) } else { egui::TextEdit::singleline(&mut editing.text) };
        let edit = edit.id(ui.id().with(("field", &editing.id))).font(FontId::proportional(size)).desired_width(f32::INFINITY);
        let response = ui.add(if lines { edit.frame(egui::Frame::NONE).lock_focus(true) } else { edit });
        if !editing.started {
            editing.started = true;
            response.request_focus();
        }
        if response.changed() {
            let (id, text, kept) = (editing.id.clone(), editing.text.clone(), std::mem::replace(&mut editing.kept, true));
            let model = &mut self.canvas.model;
            if let Some(item) = model.nodes.iter_mut().chain(&mut model.edges).find(|i| i.id == id) {
                item.all.insert(item.field().unwrap_or("label").into(), text.into());
                self.changed();
                // All typing in one go is undone together.
                if kept {
                    self.canvas.undo.pop();
                }
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) || (!lines && response.lost_focus()) {
            self.canvas.editing = None;
        }
    }

    /// Edits the label of a group or arrow, on top of everything.
    fn label(&mut self, ui: &mut Ui) {
        let Some(id) = self.canvas.editing.as_ref().map(|e| e.id.clone()) else { return };
        let model = &self.canvas.model;
        let at = match (model.node(&id), model.edges.iter().find(|e| e.id == id)) {
            (Some(i), _) if model.nodes[i].kind() == "group" => self.out(model.nodes[i].rect.left_top()) - vec2(0.0, 28.0),
            (Some(_), _) => return,
            (None, Some(edge)) => match model.curve(edge) {
                Some(curve) => self.out(along(curve, 0.5)) - vec2(90.0, 12.0),
                None => return,
            },
            (None, None) => return self.canvas.editing = None,
        };
        let builder = egui::UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(180.0, 24.0))).layout(egui::Layout::top_down(egui::Align::Min));
        let content = &mut ui.new_child(builder);
        self.field(content, 14.0, false);
    }

    fn edges(&mut self, ui: &mut Ui, ground: &egui::Response) {
        let c = self.env.look.colors;
        let zoom = self.canvas.zoom;
        let pointer = ground.interact_pointer_pos().or(ground.hover_pos());
        let mut hit = None;
        for edge in &self.canvas.model.edges {
            let Some(curve) = self.canvas.model.curve(edge) else { continue };
            let curve = curve.map(|p| self.out(p));
            let bounds = Rect::from_points(&curve).expand(20.0);
            if !ui.is_rect_visible(bounds) {
                continue;
            }
            let points: Vec<Pos2> = (0..=24).map(|i| along(curve, i as f32 / 24.0)).collect();
            if let Some(p) = pointer.filter(|p| bounds.contains(*p))
                && points.windows(2).any(|w| distance(p, w[0], w[1]) < 7.0)
            {
                hit = Some(edge.id.clone());
            }
            let color = if self.canvas.selected.contains(&edge.id) { c.accent } else { edge.color().unwrap_or(c.dim) };
            let stroke = Stroke::new((2.0 * zoom).max(1.0), color);
            ui.painter().add(Shape::line(points, stroke));
            if edge.all.get("toEnd").and_then(Value::as_str) != Some("none") {
                arrow(ui, curve[3], curve[3] - curve[2], zoom, color);
            }
            if edge.str("fromEnd") == "arrow" {
                arrow(ui, curve[0], curve[0] - curve[1], zoom, color);
            }
            let label = edge.str("label");
            if !label.is_empty() && self.canvas.editing.as_ref().is_none_or(|e| e.id != edge.id) {
                let galley = ui.painter().layout(label.to_owned(), FontId::proportional((13.0 * zoom).max(8.0)), c.text, 220.0 * zoom);
                let rect = Align2::CENTER_CENTER.anchor_size(along(curve, 0.5), galley.size());
                ui.painter().rect_filled(rect.expand(3.0), 3.0, c.panel);
                ui.painter().galley(rect.min, galley, c.text);
            }
        }
        if hit.is_some() && ground.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ground.clicked() || ground.secondary_clicked() {
            self.canvas.editing = None;
            self.canvas.selected = hit.clone().into_iter().collect();
        }
        if ground.double_clicked() {
            match (hit, ground.interact_pointer_pos()) {
                (Some(id), _) => self.edit(&id),
                (None, Some(p)) => {
                    let at = self.back(p);
                    self.add_card(at);
                }
                _ => {}
            }
        }
    }

    /// The corner that changes the size of a card, and the dots that arrows start from.
    fn handles(&mut self, ui: &mut Ui) {
        let c = self.env.look.colors;
        let mut selected = self.canvas.selected.iter();
        let (Some(id), None) = (selected.next().cloned(), selected.next()) else { return };
        let Some(i) = self.canvas.model.node(&id) else { return };
        let rect = self.out_rect(self.canvas.model.nodes[i].rect);
        // More room for fingers, on the outside, since the inside is for holding the card.
        let more = if crate::kit::phone(ui) { (rect.size().min_elem() * 0.4).clamp(0.0, 20.0) } else { 0.0 };
        let corner = ui.interact(Rect::from_center_size(rect.max + Vec2::splat(more / 2.0), Vec2::splat(16.0 + more)), ui.id().with("corner"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeNwSe);
        ui.painter().circle(rect.max, 4.5, c.panel, Stroke::new(1.5, c.accent));
        if corner.drag_started() {
            self.canvas.held = Some(Held::Corner(i, self.canvas.model.nodes[i].rect, self.gone(ui)));
        }
        for (side, (name, _)) in SIDES.iter().enumerate() {
            let at = side_of(rect, side);
            let dot = ui.interact(Rect::from_center_size(at + SIDES[side].1 * more / 2.0, Vec2::splat(14.0 + more)), ui.id().with(name), Sense::drag()).on_hover_cursor(CursorIcon::Crosshair);
            ui.painter().circle(at, if dot.hovered() { 6.0 } else { 4.0 }, c.accent, Stroke::new(1.0, c.panel));
            if dot.drag_started() {
                self.canvas.held = Some(Held::Arrow(i, side));
            }
        }
    }

    fn ground(&mut self, ui: &mut Ui, ground: &egui::Response) {
        if ground.drag_started_by(PointerButton::Primary) {
            self.canvas.editing = None;
            if ui.input(|i| i.modifiers.shift) {
                self.canvas.held = ui.input(|i| i.pointer.press_origin()).map(|p| Held::Area(self.back(p)));
            }
        }
        if ground.dragged_by(PointerButton::Primary) && self.canvas.held.is_none() {
            self.canvas.middle -= ground.drag_delta() / self.canvas.zoom;
        }
        if let (Some(path), Some(p)) = (ground.dnd_release_payload::<String>(), ui.ctx().pointer_interact_pos())
            && self.env.index.find(&path).is_some()
        {
            let at = self.back(p);
            let id = self.canvas.model.add(json!({ "type": "file", "file": *path }), Rect::from_center_size(at, NOTE));
            self.canvas.selected = HashSet::from([id]);
            self.changed();
        }
        ground.context_menu(|ui| {
            if let Some(id) = self.canvas.selected.iter().next().cloned() {
                return self.menu(ui, &id);
            }
            let at = self.back(ui.min_rect().min);
            if ui.button("Add card").clicked() {
                self.add_card(at);
            }
            if ui.button("Add group").clicked() {
                let id = self.canvas.model.add(json!({ "type": "group", "label": "Group" }), Rect::from_min_size(at, NOTE));
                self.changed();
                self.edit(&id);
            }
            if !crate::kit::phone(ui) {
                ui.weak("Drag a note here from the list to add it");
            }
        });
    }

    /// How far the pointer went before that counted as dragging, without what it goes in this frame.
    fn gone(&self, ui: &Ui) -> Vec2 {
        ui.input(|i| match (i.pointer.interact_pos(), i.pointer.press_origin()) {
            (Some(now), Some(from)) => (now - from - i.pointer.delta()) / self.canvas.zoom,
            _ => Vec2::ZERO,
        })
    }

    /// Follows the mouse until the button is released.
    fn held(&mut self, ui: &mut Ui) {
        let Some(mut held) = self.canvas.held.take() else { return };
        let zoom = self.canvas.zoom;
        let (delta, released) = ui.input(|i| (i.pointer.delta() / zoom, !i.pointer.primary_down()));
        let Some(p) = ui.ctx().pointer_interact_pos() else { return };
        let accent = self.env.look.colors.accent;
        match &mut held {
            Held::Cards(cards, moved) => {
                *moved += delta;
                for (i, from) in cards {
                    let rect = from.translate(*moved);
                    self.canvas.model.nodes[*i].place(Rect::from_min_size(rect.min.round(), rect.size()));
                }
            }
            Held::Corner(i, from, moved) => {
                *moved += delta;
                self.canvas.model.nodes[*i].place(Rect::from_min_size(from.min, (from.size() + *moved).max(vec2(60.0, 40.0)).round()));
            }
            Held::Arrow(i, side) => {
                let a = side_of(self.canvas.model.nodes[*i].rect, *side);
                let curve = bend(a, SIDES[*side].1, self.back(p), Vec2::ZERO).map(|p| self.out(p));
                ui.painter().add(Shape::line((0..=24).map(|i| along(curve, i as f32 / 24.0)).collect(), Stroke::new(2.0, accent)));
            }
            Held::Area(from) => {
                let area = Rect::from_two_pos(*from, self.back(p));
                ui.painter().rect(self.out_rect(area), 0.0, accent.gamma_multiply(0.1), Stroke::new(1.0, accent), StrokeKind::Inside);
                self.canvas.selected = self.canvas.model.nodes.iter().filter(|n| area.intersects(n.rect)).map(|n| n.id.clone()).collect();
            }
        }
        if !released {
            self.canvas.held = Some(held);
            return;
        }
        match held {
            Held::Cards(..) | Held::Corner(..) => self.changed(),
            Held::Area(_) => {}
            Held::Arrow(i, side) => {
                let (at, from) = (self.back(p), self.canvas.model.nodes[i].id.clone());
                let other = self.canvas.model.nodes.iter().rfind(|n| n.kind() != "group" && n.rect.expand(8.0 / zoom).contains(at)).map(|n| (n.id.clone(), n.rect));
                if other.as_ref().is_some_and(|o| o.0 == from) {
                    return;
                }
                let (to, to_side) = match other {
                    Some((id, rect)) => (id, nearest_side(rect, at)),
                    // Dropped on nothing, it leads to a new card.
                    None => {
                        let opposite = (side + 2) % 4;
                        let middle = at - SIDES[opposite].1 * CARD / 2.0;
                        (self.canvas.model.add(json!({ "type": "text", "text": "" }), Rect::from_center_size(middle, CARD)), opposite)
                    }
                };
                let new = json!({ "id": self.canvas.model.new_id(), "fromNode": from, "fromSide": SIDES[side].0, "toNode": to, "toSide": SIDES[to_side].0 });
                self.canvas.model.edges.push(Item::new(new).expect("an object"));
                self.changed();
                let empty = self.canvas.model.node(&to).is_some_and(|i| self.canvas.model.nodes[i].kind() == "text" && self.canvas.model.nodes[i].str("text").is_empty());
                if empty {
                    self.edit(&to);
                }
            }
        }
    }

    fn buttons(&mut self, ui: &mut Ui) {
        let size = if crate::kit::phone(ui) { vec2(142.0, 42.0) } else { vec2(110.0, 24.0) };
        let place = Rect::from_min_size(self.rect.right_top() + vec2(-size.x - 8.0, 8.0), size);
        let bar = &mut ui.new_child(egui::UiBuilder::new().max_rect(place).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if crate::kit::button(bar, crate::icon::PLUS, "Zoom in", false).clicked() {
            self.canvas.zoom = (self.canvas.zoom * 1.25).min(4.0);
        }
        if crate::kit::button(bar, crate::icon::SQUARE, "Show everything", false).clicked() {
            self.fit();
        }
        if crate::kit::button(bar, crate::icon::MINUS, "Zoom out", false).clicked() {
            self.canvas.zoom = (self.canvas.zoom * 0.8).max(0.05);
        }
        if self.canvas.model.nodes.is_empty() {
            ui.painter().text(self.rect.center(), Align2::CENTER_CENTER, if crate::kit::phone(ui) { "Tap twice to add a card" } else { "Double-click to add a card" }, FontId::proportional(15.0), self.env.look.colors.dim);
        }
    }

    fn keys(&mut self, ui: &Ui) {
        // Keys belong to whatever has a text field open.
        if ui.memory(|m| m.focused().is_some()) || self.canvas.editing.is_some() {
            return;
        }
        let key = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::NONE, Key::Delete) || key(Modifiers::NONE, Key::Backspace) {
            self.delete();
        }
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || key(Modifiers::COMMAND, Key::Y) {
            self.travel(false);
        } else if key(Modifiers::COMMAND, Key::Z) {
            self.travel(true);
        }
        if key(Modifiers::COMMAND, Key::A) {
            self.canvas.selected = self.canvas.model.nodes.iter().map(|n| n.id.clone()).collect();
        }
        if let (true, Some(id)) = (self.canvas.selected.len() == 1 && key(Modifiers::NONE, Key::Enter), self.canvas.selected.iter().next().cloned()) {
            self.edit(&id);
        }
    }
}

fn arrow(ui: &Ui, tip: Pos2, direction: Vec2, zoom: f32, color: Color32) {
    let (d, size) = (direction.normalized(), (11.0 * zoom).max(5.0));
    let (base, side) = (tip - d * size, d.rot90() * size * 0.55);
    ui.painter().add(Shape::convex_polygon(vec![tip, base + side, base - side], color, Stroke::NONE));
}

fn distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn mix(a: Color32, b: Color32, share: f32) -> Color32 {
    a.lerp_to_gamma(b, share)
}

/// Where a part of a note is, for opening it from a card.
pub fn part(tab: &Tab, part: &str) -> Option<usize> {
    if part.is_empty() { None } else { locate(&tab.note, &tab.text, part) }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const SAMPLE: &str = "{\n\t\"nodes\":[\n\t\t{\"id\":\"g\",\"type\":\"group\",\"x\":-20,\"y\":-60,\"width\":660,\"height\":260,\"label\":\"Plan\"},\n\t\t{\"id\":\"a\",\"type\":\"text\",\"text\":\"# A\\n- [ ] é\",\"x\":0,\"y\":0,\"width\":250,\"height\":140,\"color\":\"4\",\"zz\":{\"b\":1,\"a\":2}},\n\t\t{\"id\":\"b\",\"type\":\"file\",\"file\":\"Projects/Engine.md\",\"x\":360,\"y\":0,\"width\":260,\"height\":180}\n\t],\n\t\"edges\":[\n\t\t{\"id\":\"e\",\"fromNode\":\"a\",\"fromSide\":\"right\",\"toNode\":\"b\",\"toSide\":\"left\",\"label\":\"uses\"}\n\t],\n\t\"other\":[1]\n}";

    #[test]
    fn unknown_fields_and_their_order_survive() {
        assert_eq!(Model::read(SAMPLE).unwrap().write(), SAMPLE);
        assert_eq!(Model::read(" ").unwrap().write(), "{\n\t\"nodes\":[],\n\t\"edges\":[]\n}");
        for bad in ["{", "[]", "{\"nodes\":1}", "{\"nodes\":[1]}"] {
            assert!(Model::read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn changes() {
        let mut m = Model::read(SAMPLE).unwrap();
        let ids: HashSet<String> = (0..50).map(|_| m.add(json!({ "type": "text" }), Rect::ZERO)).collect();
        assert_eq!(ids.len(), 50);
        m.remove(&ids);
        m.remove(&HashSet::from(["b".to_owned()]));
        assert_eq!((m.nodes.len(), m.edges.len()), (2, 0));
        let new = renamed(SAMPLE, &|p| (p == "Projects/Engine.md").then(|| "E.md".into())).unwrap();
        assert_eq!(new, SAMPLE.replace("Projects/Engine.md", "E.md"));
        assert_eq!(renamed(SAMPLE, &|_| None), None);
        let added = Model::read(&with_file(SAMPLE, "x.png").unwrap()).unwrap();
        assert_eq!(added.nodes[3].rect.min, pos2(-20.0, 240.0));
    }
}
