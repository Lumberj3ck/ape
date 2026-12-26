//! Formulas, set as in a book. What cannot be read as one is shown by `math` instead.

use crate::images::render;
use eframe::egui::{self, Color32, Galley, Pos2, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use eframe::egui::epaint::text::PlacedRow;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgOptions, render_to_svg};
use ratex_types::{Color, DisplayList, MathStyle};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Longer ones would keep the window waiting.
const LONGEST: usize = 8000;
/// How long the picture of one is kept after it was last on the screen.
const KEEP: Duration = Duration::from_secs(60);
const KNOWN: usize = 4000;
/// The letters of formulas are smaller than others of the same size.
const LARGER: f32 = 1.16;

/// How large a formula is, in parts of the text size.
pub struct Formula {
    list: DisplayList,
    pub width: f32,
    /// Above and below the line that letters stand on.
    pub height: f32,
    pub depth: f32,
}

type Key = (String, bool);

#[derive(Default)]
struct Store {
    known: HashMap<Key, Option<Arc<Formula>>>,
    drawn: HashMap<(Key, u32, Color32), (TextureHandle, Instant)>,
}

fn store(ctx: &egui::Context) -> Arc<Mutex<Store>> {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Store>>>(egui::Id::new("formulas")).clone())
}

fn read(tex: &str, display: bool) -> Option<Formula> {
    if tex.trim().is_empty() || tex.len() > LONGEST {
        return None;
    }
    let all = ratex_parser::parse(tex).ok()?;
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let laid = layout(&all, &LayoutOptions::default().with_style(style).with_color(Color::BLACK));
    validate_layout(&laid).ok()?;
    let list = to_display_list(&laid);
    let size = |n: f64| n as f32 * LARGER;
    let formula = Formula { width: size(list.width), height: size(list.height), depth: size(list.depth), list };
    (formula.width > 0.0 && formula.width < 500.0 && formula.height + formula.depth < 200.0).then_some(formula)
}

/// Nothing if it cannot be read. `display` is for those on a line of their own.
pub fn get(ctx: &egui::Context, tex: &str, display: bool) -> Option<Arc<Formula>> {
    let store = store(ctx);
    let mut store = store.lock().unwrap();
    let key = (tex.to_owned(), display);
    if let Some(known) = store.known.get(&key) {
        return known.clone();
    }
    // While one is written, every letter makes another one.
    if store.known.len() > KNOWN {
        store.known.clear();
    }
    let new = std::panic::catch_unwind(|| read(tex, display)).ok().flatten().map(Arc::new);
    store.known.insert(key, new.clone());
    new
}

/// Draws a formula whose first letter stands at `at`.
pub fn paint(ui: &Ui, tex: &str, display: bool, at: Pos2, size: f32, color: Color32) {
    let Some(formula) = get(ui.ctx(), tex, display) else { return };
    let whole = Rect::from_min_max(pos2(at.x, at.y - formula.height * size), pos2(at.x + formula.width * size, at.y + formula.depth * size));
    if !ui.is_rect_visible(whole) {
        return;
    }
    let scale = ui.pixels_per_point();
    let store = store(ui.ctx());
    let mut store = store.lock().unwrap();
    let now = Instant::now();
    let letters = size * LARGER * scale;
    let key = ((tex.to_owned(), display), letters.to_bits(), color);
    // Room at the edges, for letters that lean out of theirs.
    let room = (letters * 0.25).ceil();
    // The line that letters stand on is between two pixels.
    let above = (formula.height * size * scale).ceil() + room;
    if !store.drawn.contains_key(&key) {
        store.drawn.retain(|_, d| now - d.1 < KEEP);
        let mut list = formula.list.clone();
        let own = Color::new(f32::from(color.r()) / 255.0, f32::from(color.g()) / 255.0, f32::from(color.b()) / 255.0, 1.0);
        recolor(&mut list, own);
        let options = SvgOptions { font_size: f64::from(letters), padding: f64::from(room), stroke_width: f64::from(letters * 0.04), embed_glyphs: true, font_dir: String::new() };
        let svg = render_to_svg(&list, &options);
        let down = above - room - formula.height * size * scale;
        let size = [(formula.width * size * scale + 2.0 * room).ceil(), above + (formula.depth * size * scale).ceil() + room];
        let Ok(image) = render(svg.as_bytes(), size, down) else { return };
        let texture = ui.ctx().load_texture("formula", image, TextureOptions::LINEAR);
        store.drawn.insert(key.clone(), (texture, now));
    }
    let drawn = store.drawn.get_mut(&key).unwrap();
    drawn.1 = now;
    let snap = |n: f32| (n * scale).round() / scale;
    let corner = pos2(snap(at.x) - room / scale, snap(at.y) - above / scale);
    let [w, h] = drawn.0.size();
    let area = Rect::from_min_size(corner, vec2(w as f32, h as f32) / scale);
    ui.painter().image(drawn.0.id(), area, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// Gives everything that has no color of its own the one of the text.
fn recolor(list: &mut DisplayList, to: Color) {
    use ratex_types::DisplayItem as I;
    for item in &mut list.items {
        match item {
            I::GlyphPath { color, .. } | I::Line { color, .. } | I::Rect { color, .. } | I::Path { color, .. } => {
                if *color == Color::BLACK {
                    *color = to;
                }
            }
        }
    }
}

/// How high a line must be to have room for a formula in it.
pub fn line_height(formula: &Formula, size: f32) -> f32 {
    ((formula.height + 0.5) * size).max(size * crate::theme::LINE).round()
}

/// Where letters stand in a line of text.
pub fn baseline(row: &PlacedRow, galley_top: f32, size: f32) -> f32 {
    let letter = row.glyphs.iter().filter(|g| g.font_height > 2.0).max_by(|a, b| a.font_height.total_cmp(&b.font_height));
    galley_top + letter.map_or(row.rect().bottom() - size * 0.55, |g| row.pos.y + g.pos.y)
}

/// The two parts of a formula in a line: a first letter, which can begin a line, and the rest with
/// the room that the formula needs in front of it.
pub fn placeholder(job: &mut egui::text::LayoutJob, text: &str, width: f32, height: f32) {
    let first = text.chars().next().map_or(0, char::len_utf8);
    let tiny = egui::text::TextFormat { font_id: egui::FontId::proportional(0.1), color: Color32::TRANSPARENT, line_height: Some(height), ..Default::default() };
    job.append(&text[..first], 0.0, tiny.clone());
    job.append(&text[first..], width, tiny);
}

/// The place in a line of text at which a formula begins, `chars` after the start of the text.
pub fn place(galley: &Galley, chars: usize) -> Option<(usize, f32)> {
    let mut start = 0;
    for (i, row) in galley.rows.iter().enumerate() {
        let end = start + row.char_count_including_newline().0;
        if chars < end {
            return Some((i, row.rect().left() + row.x_offset((chars - start).into())));
        }
        start = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_read() {
        for tex in ["E = mc^2", r"\frac{a}{b}", r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}", r"\ce{H2O}", r"\text{für alle } x"] {
            let f = read(tex, true).unwrap_or_else(|| panic!("{tex}"));
            assert!(f.width > 0.5 && f.height > 0.3, "{tex}");
        }
        assert!(read(r"\frac{", false).is_none());
        assert!(read("", false).is_none());
        assert!(read(&"{".repeat(7000), false).is_none());
        assert!(read(r"\frac{a}{b}", true).unwrap().height > read(r"\frac{a}{b}", false).unwrap().height);
        // One that makes itself longer and longer ends.
        read(r"\def\a{\a\a}\a", false);
    }
}
