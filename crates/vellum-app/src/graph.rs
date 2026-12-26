//! The graph of notes and links between them.

use crate::obsidian::Ignored;
use crate::theme::Look;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, vec2};
use std::collections::HashMap;
use std::sync::Arc;
use vellum_core::Index;

struct Node {
    entry: usize,
    links: u32,
    at: Vec2,
    speed: Vec2,
}

pub struct Graph {
    index: Arc<Index>,
    /// Only this note and those linked to it.
    around: Option<String>,
    ignored: Ignored,
    nodes: Vec<Node>,
    edges: Vec<(u32, u32)>,
    /// How much things still move; 0 when settled.
    heat: f32,
    pan: Vec2,
    /// 0 until it was first shown.
    zoom: f32,
    /// Whether the user has moved the view, which otherwise keeps everything in sight.
    moved: bool,
    dragged: Option<usize>,
}

impl Graph {
    pub fn new(index: Arc<Index>, around: Option<String>, ignored: Ignored) -> Graph {
        let mut g = Graph { index, around, ignored, nodes: Vec::new(), edges: Vec::new(), heat: 1.0, pan: Vec2::ZERO, zoom: 0.0, moved: false, dragged: None };
        g.build(&HashMap::new());
        g
    }

    /// Takes in a changed vault. Notes that were there stay where they are.
    fn update(&mut self, index: &Arc<Index>) {
        if Arc::ptr_eq(index, &self.index) {
            return;
        }
        let old = self.nodes.iter().map(|n| (self.index.entries[n.entry].path.clone(), n.at)).collect();
        self.index = index.clone();
        self.build(&old);
        self.heat = self.heat.max(0.3);
    }

    fn build(&mut self, old: &HashMap<String, Vec2>) {
        let index = &self.index;
        let mut pairs = Vec::new();
        for source in 0..index.entries.len() {
            for b in index.backlinks(source) {
                if b.source != source {
                    pairs.push((b.source.min(source), b.source.max(source)));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        pairs.retain(|(a, b)| !self.ignored.has(&index.entries[*a].path) && !self.ignored.has(&index.entries[*b].path));
        let mut shown: Vec<bool> = index.entries.iter().map(|e| e.note.is_some() && !self.ignored.has(&e.path)).collect();
        if let Some(centre) = self.around.as_ref().and_then(|p| index.find(p)) {
            shown.fill(false);
            shown[centre] = true;
            for &(a, b) in &pairs {
                if a == centre || b == centre {
                    shown[a] = true;
                    shown[b] = true;
                }
            }
        } else {
            // Attachments appear when a note uses them.
            for &(a, b) in &pairs {
                shown[a] = true;
                shown[b] = true;
            }
        }
        let mut place = vec![u32::MAX; shown.len()];
        self.nodes.clear();
        for entry in (0..shown.len()).filter(|&i| shown[i]) {
            place[entry] = self.nodes.len() as u32;
            // A spiral spreads new notes evenly without needing random numbers.
            let n = self.nodes.len() as f32;
            let at = old.get(&index.entries[entry].path).copied().unwrap_or_else(|| Vec2::angled(n * 2.399_963) * 14.0 * (n + 0.5).sqrt());
            self.nodes.push(Node { entry, links: 0, at, speed: Vec2::ZERO });
        }
        self.edges = pairs.iter().map(|&(a, b)| (place[a], place[b])).filter(|&(a, b)| a != u32::MAX && b != u32::MAX).collect();
        for &(a, b) in &self.edges {
            self.nodes[a as usize].links += 1;
            self.nodes[b as usize].links += 1;
        }
    }

    /// Moves everything a little: notes push each other apart and links pull together.
    fn step(&mut self) {
        let points: Vec<Vec2> = self.nodes.iter().map(|n| n.at).collect();
        let tree = Tree::new(&points);
        let heat = self.heat;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.speed += (tree.push(&points, i) * 900.0 - n.at * 0.04) * heat;
        }
        for &(a, b) in &self.edges {
            let (a, b) = (a as usize, b as usize);
            let apart = self.nodes[b].at - self.nodes[a].at;
            // Notes with many links would otherwise be pulled about by every one of them.
            let strength = 0.5 / self.nodes[a].links.min(self.nodes[b].links).max(1) as f32;
            let pull = apart * ((apart.length() - 60.0) / apart.length().max(1.0) * strength * heat);
            let share = self.nodes[a].links as f32 / (self.nodes[a].links + self.nodes[b].links) as f32;
            self.nodes[a].speed += pull * (1.0 - share);
            self.nodes[b].speed -= pull * share;
        }
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.speed *= 0.6;
            if self.dragged != Some(i) {
                n.at += n.speed.clamp(Vec2::splat(-60.0), Vec2::splat(60.0));
            }
        }
        self.heat *= 0.985;
        if self.heat < 0.01 {
            self.heat = 0.0;
        }
    }

    /// Returns the note that was clicked.
    pub fn show(&mut self, ui: &mut Ui, index: &Arc<Index>, current: Option<&str>, look: &Look) -> Option<String> {
        self.update(index);
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if self.heat > 0.0 {
            self.step();
            ui.ctx().request_repaint();
        }
        if !self.moved && self.dragged.is_none() && !self.nodes.is_empty() {
            let mut all = Rect::NOTHING;
            self.nodes.iter().for_each(|n| all.extend_with(n.at.to_pos2()));
            let space = (rect.size() - Vec2::splat(90.0)).max(Vec2::splat(50.0));
            self.zoom = (space / all.size().max(Vec2::splat(1.0))).min_elem().clamp(0.02, 1.6);
            self.pan = -all.center().to_vec2() * self.zoom;
        }
        if let Some(p) = response.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let by = ui.ctx().options(|o| o.input_options.scroll_zoom_speed) * 0.8;
            let new = (self.zoom * pinch * (scroll * by).exp()).clamp(0.02, 8.0);
            // Keep what is under the pointer in place.
            let from_centre = p - rect.center() - self.pan;
            self.pan += from_centre * (1.0 - new / self.zoom);
            self.moved |= new != self.zoom;
            self.zoom = new;
        }
        let (pan, zoom) = (self.pan, self.zoom);
        let place = move |v: Vec2| -> Pos2 { rect.center() + pan + v * zoom };
        let radius = |n: &Node| (3.0 + (n.links as f32).sqrt() * 1.6) * zoom.sqrt().max(0.35);
        let near = |p: Pos2, nodes: &[Node]| {
            let hit = nodes.iter().enumerate().map(|(i, n)| (i, place(n.at).distance(p) - radius(n))).min_by(|a, b| a.1.total_cmp(&b.1));
            hit.filter(|h| h.1 < 5.0).map(|h| h.0)
        };
        let hovered = self.dragged.or_else(|| near(response.hover_pos()?, &self.nodes));
        if response.drag_started() {
            self.dragged = ui.input(|i| i.pointer.press_origin()).and_then(|p| near(p, &self.nodes));
        }
        if response.dragged() {
            match self.dragged {
                Some(i) => {
                    self.nodes[i].at += response.drag_delta() / zoom;
                    self.heat = self.heat.max(0.25);
                }
                None => {
                    self.pan += response.drag_delta();
                    self.moved = true;
                }
            }
        }
        if response.drag_stopped() {
            self.dragged = None;
        }

        let c = &look.colors;
        let painter = ui.painter_at(rect);
        for &(a, b) in &self.edges {
            let (p, q) = (place(self.nodes[a as usize].at), place(self.nodes[b as usize].at));
            if !rect.intersects(Rect::from_two_pos(p, q)) {
                continue;
            }
            let lit = hovered.is_some_and(|h| h == a as usize || h == b as usize);
            painter.line_segment([p, q], Stroke::new(1.0, if lit { c.accent } else { c.line }));
        }
        let names = ((zoom - 0.6) * 2.0).clamp(0.0, 1.0);
        for (i, n) in self.nodes.iter().enumerate() {
            let p = place(n.at);
            if !rect.expand(60.0).contains(p) {
                continue;
            }
            let entry = &self.index.entries[n.entry];
            let here = current == Some(&entry.path);
            let color = if here || hovered == Some(i) {
                c.accent
            } else if entry.note.is_none() {
                c.line
            } else {
                c.dim
            };
            painter.circle_filled(p, radius(n), color);
            let strength = if here || hovered == Some(i) { 1.0 } else { names };
            if strength > 0.05 {
                let color: Color32 = c.text.gamma_multiply(strength);
                painter.text(p + vec2(0.0, radius(n) + 3.0), Align2::CENTER_TOP, entry.name(), FontId::proportional(11.0), color);
            }
        }
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let clicked = response.clicked().then_some(hovered).flatten()?;
        Some(self.index.entries[self.nodes[clicked].entry].path.clone())
    }
}

/// Squares within squares. A far one acts as a single point, so that pushing every note away
/// from every other one does not take time proportional to the square of their number.
struct Tree {
    cells: Vec<Cell>,
}

struct Cell {
    centre: Vec2,
    half: f32,
    /// Where its points are on average, and how many there are.
    mean: Vec2,
    count: f32,
    /// The first of four, or 0 if it is not divided.
    children: usize,
    point: Option<usize>,
}

impl Tree {
    fn new(points: &[Vec2]) -> Tree {
        let half = points.iter().map(|p| p.abs().max_elem()).fold(1.0, f32::max);
        let mut tree = Tree { cells: vec![Cell::new(Vec2::ZERO, half)] };
        for i in 0..points.len() {
            tree.insert(points, 0, i);
        }
        for cell in &mut tree.cells {
            cell.mean /= cell.count.max(1.0);
        }
        tree
    }

    fn insert(&mut self, points: &[Vec2], mut at: usize, point: usize) {
        loop {
            let cell = &mut self.cells[at];
            cell.mean += points[point];
            cell.count += 1.0;
            // Points in the same place cannot be separated by dividing further.
            if cell.count == 1.0 || (cell.children == 0 && cell.half < 0.01) {
                cell.point = Some(point);
                return;
            }
            if cell.children == 0 {
                let (centre, half) = (cell.centre, cell.half / 2.0);
                let first = self.cells.len();
                let moved = self.cells[at].point.take();
                self.cells[at].children = first;
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    self.cells.push(Cell::new(centre + vec2(x, y) * half, half));
                }
                if let Some(moved) = moved {
                    let child = self.child(at, points[moved]);
                    let c = &mut self.cells[child];
                    (c.mean, c.count, c.point) = (points[moved], 1.0, Some(moved));
                }
            }
            at = self.child(at, points[point]);
        }
    }

    fn child(&self, at: usize, p: Vec2) -> usize {
        let c = &self.cells[at];
        c.children + usize::from(p.x >= c.centre.x) + 2 * usize::from(p.y >= c.centre.y)
    }

    fn push(&self, points: &[Vec2], i: usize) -> Vec2 {
        let p = points[i];
        let mut total = Vec2::ZERO;
        let mut waiting = vec![0];
        while let Some(at) = waiting.pop() {
            let c = &self.cells[at];
            if c.count == 0.0 || c.point == Some(i) && c.count == 1.0 {
                continue;
            }
            let away = p - c.mean;
            let distance = away.length_sq();
            if c.children == 0 || c.half * c.half * 4.0 < distance {
                // Notes in the same place are sent in different directions.
                let away = if distance < 0.01 { Vec2::angled(i as f32) } else { away };
                total += away * (c.count / distance.max(4.0));
            } else {
                waiting.extend(c.children..c.children + 4);
            }
        }
        total
    }
}

impl Cell {
    fn new(centre: Vec2, half: f32) -> Cell {
        Cell { centre, half, mean: Vec2::ZERO, count: 0.0, children: 0, point: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn linked_notes_end_up_closer() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..60 {
            // Two groups of thirty, each around its first note.
            let hub = i / 30 * 30;
            fs::write(d.path().join(format!("{i:02}.md")), format!("[[{hub:02}]]")).unwrap();
        }
        let index = Arc::new(Index::scan(d.path(), None).unwrap());
        let mut g = Graph::new(index.clone(), None, Ignored::default());
        assert_eq!((g.nodes.len(), g.edges.len()), (60, 58));
        assert!(!g.moved);
        while g.heat > 0.0 {
            g.step();
        }
        assert!(g.nodes.iter().all(|n| n.at.is_finite() && n.at.length() < 5000.0));
        let mean = |pick: &dyn Fn(usize, usize) -> bool| {
            let all: Vec<f32> = (0..60).flat_map(|a| (0..a).map(move |b| (a, b))).filter(|&(a, b)| pick(a, b)).map(|(a, b)| (g.nodes[a].at - g.nodes[b].at).length()).collect();
            all.iter().sum::<f32>() / all.len() as f32
        };
        assert!(mean(&|a, b| a / 30 == b / 30) * 1.3 < mean(&|a, b| a / 30 != b / 30));
        assert_eq!(Graph::new(index.clone(), Some("01.md".into()), Ignored::default()).nodes.len(), 2);
        assert_eq!(Graph::new(index, Some("00.md".into()), Ignored::default()).nodes.len(), 30);
    }

    #[test]
    fn notes_in_one_place_are_separated() {
        let points = vec![Vec2::new(3.0, 3.0); 50];
        let tree = Tree::new(&points);
        assert!((0..50).all(|i| tree.push(&points, i).is_finite()));
    }
}
