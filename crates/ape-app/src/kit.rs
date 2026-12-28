//! The parts that the window is made of, drawn here so that they look like one thing.

use crate::icon;
use crate::theme::{self, Colors, bold};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Galley, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextWrapMode, Ui, ViewportCommand, WidgetInfo, WidgetText, WidgetType, pos2, vec2};
use egui::epaint::text::TextFormat;

/// Height of the strip along the top of the window.
pub const STRIP: f32 = 40.0;
const ROW: f32 = 27.0;
const SMALL: f32 = 13.0;

/// Whether things have to be large enough for fingers, which `theme::for_fingers` sets.
pub fn phone(ui: &Ui) -> bool {
    phone_style(ui.style())
}

pub fn phone_style(style: &egui::Style) -> bool {
    style.spacing.interact_size.y > 35.0
}

/// Whether to show that a click would do something here. Under a finger that scrolls, the pointer
/// stays where it came down, and what passes below it is not meant.
pub fn over(response: &Response) -> bool {
    response.hovered() && (!phone_style(&response.ctx.global_style()) || crate::touch::rests(&response.ctx))
}

/// Whether this is drawn for a PDF file, where nothing can be opened or scrolled.
pub fn paper(ui: &Ui) -> bool {
    ui.ctx().data(|d| d.get_temp::<Links>(egui::Id::new("paper")).is_some())
}

/// Where links to the web are on paper.
pub type Links = Vec<(Rect, String)>;

pub fn row(ui: &Ui) -> f32 {
    if phone(ui) { 44.0 } else { ROW }
}

/// The room on both sides of a note together. On the left are the arrows and levels of headings.
pub fn margins(space: f32) -> f32 {
    if space > 500.0 { 108.0 } else { 56.0 }
}

pub fn colors(ui: &Ui) -> Colors {
    theme::now(ui.ctx())
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// An icon that does something. `name` is what it does, also for screen readers.
pub fn button(ui: &mut Ui, icon: char, name: &str, on: bool) -> Response {
    sized_button(ui, icon, name, on, 28.0, 17.0)
}

pub fn small_button(ui: &mut Ui, icon: char, name: &str) -> Response {
    sized_button(ui, icon, name, false, 22.0, 14.0)
}

fn sized_button(ui: &mut Ui, icon: char, name: &str, on: bool, space: f32, size: f32) -> Response {
    let c = colors(ui);
    let more = if phone(ui) { 1.0 } else { 0.0 };
    let (space, size) = (space + 14.0 * more, size + 4.0 * more);
    let (rect, response) = ui.allocate_exact_size(vec2(space, space), Sense::click());
    if over(&response) {
        ui.painter().rect_filled(rect, 6.0, c.active);
    }
    let color = if on { c.accent } else if over(&response) { c.bright } else { c.muted };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, icon_font(size), color);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, name));
    response.on_hover_text(name)
}

/// A line in a list, as wide as the list.
#[derive(Default)]
pub struct Row<'a> {
    pub title: &'a str,
    pub depth: usize,
    pub icon: Option<char>,
    /// Whether what is inside is shown.
    pub open: Option<bool>,
    pub right: &'a str,
    pub selected: bool,
    /// Leads to something that is not there.
    pub faint: bool,
}

impl Row<'_> {
    pub fn show(self, ui: &mut Ui) -> Response {
        let c = colors(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), row(ui)), if phone(ui) { Sense::click() } else { Sense::click_and_drag() });
        let small = if phone(ui) { 15.0 } else { SMALL };
        response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, self.selected, self.title));
        if !ui.is_rect_visible(rect) {
            return response;
        }
        if self.selected || over(&response) {
            ui.painter().rect_filled(rect, 5.0, if self.selected { c.active } else { c.hover });
        }
        const STEP: f32 = 17.0;
        for i in 0..self.depth {
            let x = (rect.left() + 13.0 + STEP * i as f32).round() + 0.5;
            ui.painter().vline(x, rect.y_range().expand(1.0), Stroke::new(1.0, c.line));
        }
        let mut left = rect.left() + 8.0 + STEP * self.depth as f32;
        let color = if self.faint { c.dim } else if self.selected || over(&response) { c.bright } else { c.muted };
        if let Some(open) = self.open {
            ui.painter().text(pos2(left + 5.0, rect.center().y), Align2::CENTER_CENTER, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, icon_font(13.0), c.dim);
            left += 16.0;
        }
        if let Some(i) = self.icon {
            ui.painter().text(pos2(left + 7.0, rect.center().y), Align2::CENTER_CENTER, i, icon_font(14.0), c.dim);
            left += 22.0;
        }
        let mut end = rect.right() - 8.0;
        if !self.right.is_empty() {
            end = ui.painter().text(pos2(end, rect.center().y), Align2::RIGHT_CENTER, self.right, FontId::proportional(small - 1.5), c.dim).left() - 8.0;
        }
        let text = galley(ui, self.title, FontId::proportional(small), color, end - left);
        ui.painter().galley(pos2(left, rect.center().y - text.size().y / 2.0), text, color);
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

/// One line of text, cut off with "…" where it does not fit.
pub fn galley(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<Galley> {
    WidgetText::from(egui::RichText::new(text).font(font).color(color)).into_galley(ui, Some(TextWrapMode::Truncate), width.max(0.0), egui::TextStyle::Body)
}

/// The name of a part of a side panel.
pub fn section(ui: &mut Ui, title: &str, count: Option<usize>) {
    let c = colors(ui);
    ui.add_space(4.0);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, title));
    let r = ui.painter().text(rect.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, title, bold(12.0), c.muted);
    if let Some(n) = count {
        ui.painter().text(pos2(r.right() + 7.0, rect.center().y), Align2::LEFT_CENTER, n, FontId::proportional(11.5), c.dim);
    }
}

/// Something to say where a list would be.
pub fn empty(ui: &mut Ui, text: &str) {
    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: if phone(ui) { 6 } else { 2 }, bottom: 4 }).show(ui, |ui| {
        let size = if phone(ui) { 14.0 } else { 12.5 };
        ui.add(egui::Label::new(egui::RichText::new(text).size(size).color(colors(ui).dim)).wrap());
    });
}

/// A box to tick, with what it is for next to it.
pub fn check(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let c = colors(ui);
    let (high, box_, size) = if phone(ui) { (42.0, 20.0, 15.0) } else { (24.0, 15.0, 13.5) };
    let text = galley(ui, name, FontId::proportional(size), c.text, ui.available_width() - box_ - 10.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(box_ + 10.0 + text.size().x, high), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, name));
    crate::reader::checkbox(ui.painter(), Rect::from_center_size(pos2(rect.left() + box_ / 2.0, rect.center().y), vec2(box_, box_)), *on, &c);
    ui.painter().galley(pos2(rect.left() + box_ + 10.0, rect.center().y - text.size().y / 2.0), text, c.text);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let c = colors(ui);
    let scale = if phone(ui) { 1.25 } else { 1.0 };
    let (rect, mut response) = ui.allocate_exact_size(vec2(38.0, 21.0) * scale, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, name));
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let off = if over(&response) { c.dim } else { c.dim.gamma_multiply(0.6) };
    ui.painter().rect_filled(rect, 10.5 * scale, off.lerp_to_gamma(c.accent, t));
    let x = egui::lerp(rect.left() + 10.5 * scale..=rect.right() - 10.5 * scale, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.5 * scale, Color32::WHITE);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A number and what sets it, for a layout from right to left.
pub fn slider(ui: &mut Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, name: &str, text: &str) -> Response {
    let c = colors(ui);
    let (rect, mut response) = ui.allocate_exact_size(vec2(150.0, 22.0), Sense::click_and_drag());
    crate::touch::direct(ui, rect);
    let (low, high) = (*range.start(), *range.end());
    let track = rect.shrink2(vec2(8.0, 0.0));
    let old = *value;
    if let Some(p) = response.interact_pointer_pos() {
        let part = f64::from(((p.x - track.left()) / track.width()).clamp(0.0, 1.0));
        *value = (low + ((high - low) * part / step).round() * step).clamp(low, high);
    }
    if response.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let (less, more) = ui.input(|i| (i.num_presses(egui::Key::ArrowLeft), i.num_presses(egui::Key::ArrowRight)));
        *value = (*value + (more as f64 - less as f64) * step).clamp(low, high);
    }
    if *value != old {
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::slider(true, *value, name));
    let x = track.left() + track.width() * ((*value - low) / (high - low)) as f32;
    let bar = |from, to, color| ui.painter().rect_filled(Rect::from_x_y_ranges(from..=to, track.center().y - 2.0..=track.center().y + 2.0), 2.0, color);
    bar(track.left(), track.right(), c.active);
    bar(track.left(), x, c.accent);
    let ring = Stroke::new(1.0, if over(&response) || response.has_focus() { c.accent } else { c.dim.gamma_multiply(0.7) });
    ui.painter().circle(pos2(x, track.center().y), 7.5, Color32::WHITE, ring);
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).size(13.0).color(c.muted));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A setting whose control needs a line of its own on a phone.
pub fn wide_setting<R>(ui: &mut Ui, name: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    if !phone(ui) {
        return setting(ui, name, about, control);
    }
    let c = colors(ui);
    ui.add_space(12.0);
    ui.label(egui::RichText::new(name).size(15.0).color(c.text));
    if !about.is_empty() {
        ui.add_space(3.0);
        ui.add(egui::Label::new(egui::RichText::new(about).size(13.0).color(c.dim)).wrap());
    }
    ui.add_space(7.0);
    let inner = ui.horizontal_wrapped(control).inner;
    ui.add_space(12.0);
    line(ui);
    inner
}

/// A switch for something that is as the vault says until it is used.
pub fn own(ui: &mut Ui, value: &mut Option<bool>, vault: bool, name: &str) -> Response {
    let mut on = value.unwrap_or(vault);
    let response = toggle(ui, &mut on, name);
    if response.changed() {
        *value = Some(on);
    }
    response
}

/// A setting: what it is on the left, and what changes it on the right.
pub fn setting<R>(ui: &mut Ui, name: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    let c = colors(ui);
    let more = if phone(ui) { 1.5 } else { 0.0 };
    ui.add_space(9.0 + 3.0 * more);
    let space = ui.available_rect_before_wrap();
    let font = |size| FontId::proportional(size);
    let title = ui.painter().layout(name.to_owned(), font(14.0 + more), c.text, space.width() * 0.62);
    let about = (!about.is_empty()).then(|| ui.painter().layout(about.to_owned(), font(12.0 + more), c.dim, space.width() * if phone(ui) { 0.76 } else { 0.52 }));
    let high = title.size().y + about.as_ref().map_or(0.0, |a| a.size().y + 4.0);
    // What changes it is in the middle of its text, however long that is.
    let (rect, _) = ui.allocate_exact_size(vec2(space.width(), high.max(28.0)), Sense::hover());
    let top = pos2(rect.left(), rect.center().y - high / 2.0);
    let below = top + vec2(0.0, title.size().y + 4.0);
    ui.painter().galley(top, title, c.text);
    if let Some(about) = about {
        ui.painter().galley(below, about, c.dim);
    }
    let inner = control(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center))));
    ui.add_space(9.0 + 3.0 * more);
    line(ui);
    inner
}

pub fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, colors(ui).line));
}

/// One of a few things, side by side in a box.
pub fn segments<T: Copy + PartialEq>(ui: &mut Ui, all: &[(T, &str)], now: &mut T) {
    let c = colors(ui);
    let (high, size, pad) = if phone(ui) { (40.0, 14.5, 16.0) } else { (28.0, 13.0, 12.0) };
    let texts: Vec<_> = all.iter().map(|(_, name)| ui.painter().layout_no_wrap((*name).to_owned(), FontId::proportional(size), c.text)).collect();
    let full = texts.iter().map(|t| t.size().x + 2.0 * pad).sum::<f32>();
    // They fill the line on a phone.
    let wide = if phone(ui) { ui.available_width() } else { full + 6.0 };
    let more = (wide - 6.0 - full) / all.len() as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
    ui.painter().rect_filled(rect, high * 0.3, c.hover);
    let mut left = rect.left() + 3.0;
    for ((value, name), text) in all.iter().zip(texts) {
        let part = Rect::from_min_size(pos2(left, rect.top() + 3.0), vec2(text.size().x + 2.0 * pad + more, high - 6.0));
        left = part.right();
        let response = ui.interact(part, ui.id().with(("segment", *name)), Sense::click());
        let on = *now == *value;
        response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, *name));
        if on {
            ui.painter().rect_filled(part, high * 0.23, c.accent.gamma_multiply(0.2));
        }
        ui.painter().galley_with_override_text_color(part.center() - text.size() / 2.0, text, if on { c.accent } else if over(&response) { c.bright } else { c.muted });
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *now = *value;
        }
    }
}

/// The button that does what a dialog is for.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let c = colors(ui);
    let on = if c.accent.r() as u32 + c.accent.g() as u32 * 2 + c.accent.b() as u32 / 2 > 480 { Color32::from_rgb(18, 24, 24) } else { Color32::WHITE };
    ui.add(egui::Button::new(egui::RichText::new(text).color(on)).fill(c.accent)).on_hover_cursor(CursorIcon::PointingHand)
}

/// Keys, drawn small and in a box, from right to left before `right`. Returns where it starts.
pub fn keys(ui: &Ui, right: Pos2, text: &str) -> f32 {
    let c = colors(ui);
    let text = galley(ui, text, FontId::proportional(11.5), c.muted, 200.0);
    let rect = Rect::from_min_max(pos2(right.x - text.size().x - 12.0, right.y - 10.0), pos2(right.x, right.y + 10.0));
    ui.painter().rect_filled(rect, 4.0, c.active);
    ui.painter().galley(rect.center() - text.size() / 2.0, text, c.muted);
    rect.left()
}

/// The empty part of the top of the window, which moves it.
pub fn drag_area(ui: &Ui, rect: Rect, id: &str) {
    let response = ui.interact(rect, ui.id().with(id), Sense::click_and_drag());
    if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if response.double_clicked() {
        maximize(ui.ctx());
    }
}

fn maximize(ctx: &egui::Context) {
    let now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!now));
}

/// Minimize, maximize and close. For a layout from right to left.
pub fn window_buttons(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 2.0;
    if button(ui, icon::X, "Close window", false).clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    if sized_button(ui, icon::SQUARE, "Maximize", false, 28.0, 13.0).clicked() {
        maximize(ui.ctx());
    }
    if button(ui, icon::MINUS, "Minimize", false).clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

/// Lets the window be resized at its edges, since it has no frame from the desktop.
pub fn window_edges(ctx: &egui::Context, c: &Colors) {
    use egui::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
        return;
    }
    let all = ctx.content_rect();
    let edge = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("window edge")));
    edge.rect_stroke(all, 0.0, Stroke::new(1.0, c.line), StrokeKind::Inside);
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    const NEAR: f32 = 5.0;
    let (left, right, top, bottom) = (p.x < all.left() + NEAR, p.x > all.right() - NEAR, p.y < all.top() + NEAR, p.y > all.bottom() - NEAR);
    let (direction, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (D::West, CursorIcon::ResizeWest),
        (_, true, ..) => (D::East, CursorIcon::ResizeEast),
        (_, _, true, _) => (D::North, CursorIcon::ResizeNorth),
        (_, _, _, true) => (D::South, CursorIcon::ResizeSouth),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

/// Marks text that `boxes` draws something behind, since the toolkit's own backgrounds are as
/// high as the line and have sharp corners. Nothing else uses `expand_bg` without a background.
pub fn behind(format: &mut TextFormat, what: Behind) {
    (format.background, format.expand_bg) = (Color32::TRANSPARENT, what as u32 as f32);
}

/// The room to leave on both sides of code in a line, for the box behind it.
pub const CHIP: f32 = 5.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Behind {
    Code = 1001,
    Highlight = 1002,
    /// Lines of code, with a box as wide as the text can be.
    Block = 1003,
    /// A line under the text. The toolkit's own is at the bottom of the line.
    Under = 1004,
}

pub fn boxes(ui: &Ui, galley: &Galley, at: Pos2, width: f32, c: &Colors) -> Shape {
    let kind = |f: &TextFormat| {
        let kind = [Behind::Code, Behind::Highlight, Behind::Block, Behind::Under].into_iter().find(|b| *b as u32 as f32 == f.expand_bg);
        kind.map(|k| (k, f.color))
    };
    let mut sections = galley.job.sections.iter().map(|s| (s.byte_range.end.0, kind(&s.format))).peekable();
    if !galley.job.sections.iter().any(|s| kind(&s.format).is_some()) {
        return Shape::Noop;
    }
    let mut shapes = Vec::new();
    let mut byte = 0;
    let mut block: Option<Rect> = None;
    let seen = ui.clip_rect();
    let mut kind_at = |byte: usize| {
        while sections.next_if(|(end, _)| *end <= byte).is_some() {}
        sections.peek().and_then(|s| s.1)
    };
    let finish = |block: &mut Option<Rect>, shapes: &mut Vec<Shape>| {
        if let Some(r) = block.take().filter(|r| r.intersects(seen)) {
            shapes.push(Shape::rect_filled(r.expand2(vec2(10.0, 4.0)), 6.0, c.code));
        }
    };
    for row in &galley.rows {
        let rect = row.rect().translate(at.to_vec2());
        if rect.top() > seen.bottom() {
            break;
        }
        type Run = ((Behind, Color32), Rect);
        let (mut run, mut whole): (Option<Run>, bool) = (None, false);
        let flush = |run: &mut Option<Run>, shapes: &mut Vec<Shape>| {
            if let Some(((what, color), r)) = run.take() {
                if what == Behind::Under {
                    shapes.push(Shape::hline(r.x_range(), r.bottom() - r.height() * 0.1, Stroke::new(1.0, color)));
                    return;
                }
                let color = if what == Behind::Code { c.code } else { c.highlight };
                shapes.push(Shape::rect_filled(r.expand2(vec2(if what == Behind::Code { CHIP - 1.0 } else { 1.0 }, 1.5)), CornerRadius::same(4), color));
            }
        };
        for glyph in &row.glyphs {
            let what = kind_at(byte);
            byte += glyph.chr.len_utf8();
            let block = what.is_some_and(|w| w.0 == Behind::Block);
            whole |= block;
            match what.filter(|_| !block && rect.bottom() > seen.top()) {
                Some(what) => {
                    let base = rect.top() + glyph.pos.y - glyph.font_ascent;
                    let g = Rect::from_min_size(pos2(rect.left() + glyph.pos.x, base), vec2(glyph.advance_width, glyph.font_height));
                    match &mut run {
                        Some((old, r)) if *old == what => *r = r.union(g),
                        _ => {
                            flush(&mut run, &mut shapes);
                            run = Some((what, g));
                        }
                    }
                }
                None => flush(&mut run, &mut shapes),
            }
        }
        flush(&mut run, &mut shapes);
        if row.ends_with_newline {
            whole |= row.glyphs.is_empty() && kind_at(byte).is_some_and(|w| w.0 == Behind::Block);
            byte += 1;
        }
        if whole {
            let r = Rect::from_min_max(pos2(at.x, rect.top()), pos2(at.x + width, rect.bottom()));
            block = Some(block.map_or(r, |b| b.union(r)));
        } else {
            finish(&mut block, &mut shapes);
        }
    }
    finish(&mut block, &mut shapes);
    Shape::Vec(shapes)
}
