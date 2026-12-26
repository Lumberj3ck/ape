//! Vim in the window: which keys it gets, and what it shows.

use super::{At, Effect, Key, Mode, Page, Vim, Visual};
use crate::theme::{Colors, Look};
use crate::workspace::Tab;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Event, FontId, Galley, Modifiers, Rect, Ui, pos2, style::ScrollAnimation, vec2};
use std::ops::Range;

/// How long to wait for the rest of a mapping.
const PATIENCE: f64 = 1.0;

/// What is kept about an editor between frames.
#[derive(Default)]
pub struct View {
    seen: Range<usize>,
    lines: usize,
    /// Events that come after something that has to be done first.
    held: Vec<Event>,
    /// Frames to wait for the clipboard.
    asked: u8,
    /// When the last key came.
    last: f64,
    follow: bool,
    scroll: Option<At>,
    by: f32,
    show: Option<usize>,
}

fn characters(text: &str, at: usize) -> usize {
    text[..text.floor_char_boundary(at)].chars().count()
}

fn bytes(text: &str, characters: usize) -> usize {
    text.char_indices().nth(characters).map_or(text.len(), |(i, _)| i)
}

/// Keys that are not letters, and letters held with Ctrl.
fn special(key: egui::Key, modifiers: Modifiers) -> Option<Key> {
    use egui::Key as K;
    if modifiers.command && !modifiers.alt {
        return match key {
            K::OpenBracket => Some(Key::Escape),
            K::Z if modifiers.shift => Some(Key::Ctrl('r')),
            key => key.name().chars().next().filter(|c| key.name().len() == 1 && c.is_ascii_alphabetic()).map(|c| Key::Ctrl(c.to_ascii_lowercase())),
        };
    }
    Some(match key {
        K::Escape => Key::Escape,
        K::Enter => Key::Enter,
        K::Backspace => Key::Back,
        K::Delete => Key::Delete,
        K::Tab => Key::Tab,
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        _ => return None,
    })
}

impl View {
    /// Gives Vim the keys of this frame, before the text field sees them. `laid` is the text as it
    /// was shown last. Returns what the app has to do.
    pub fn feed(&mut self, ui: &Ui, id: egui::Id, vim: &mut Vim, tab: &mut Tab, laid: Option<(&Galley, &str)>, hidden: &[Range<usize>]) -> Vec<Effect> {
        vim.look(&tab.path, &tab.text, &tab.selection, tab.cursor);
        let row = |at: usize, down: bool| {
            let (galley, text) = laid?;
            let from = CCursor::new(characters(text, at.min(text.len())));
            let (to, _) = if down { galley.cursor_down_one_row(&from, None) } else { galley.cursor_up_one_row(&from, None) };
            Some(bytes(text, to.index.0))
        };
        let path = tab.path.clone();
        let page = Page { path: &path, hidden, seen: self.seen.clone(), lines: self.lines.max(4), row: &row };
        let mut events = std::mem::take(&mut self.held);
        events.extend(ui.input_mut(|i| std::mem::take(&mut i.events)));
        let modifiers = ui.input(|i| i.modifiers);
        let now = ui.input(|i| i.time);
        let old = tab.text.clone();
        let (mut effects, mut kept) = (Vec::new(), Vec::new());
        // Whether the text field still has to write something.
        let mut writes = false;
        let mut events = events.into_iter();
        for event in events.by_ref() {
            let key = matches!(event, Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(egui::ImeEvent::Commit(_)));
            if !key {
                kept.push(event);
                continue;
            }
            self.last = now;
            if !vim.takes_keys() {
                let leaves = match &event {
                    Event::Key { key: egui::Key::Escape, .. } => true,
                    Event::Key { key: egui::Key::OpenBracket, modifiers, .. } => modifiers.command,
                    Event::Copy => tab.selection.is_empty(),
                    _ => false,
                };
                if leaves && writes {
                    self.held.push(event);
                    break;
                }
                if leaves {
                    effects.extend(vim.leave(&mut tab.text, &page));
                    continue;
                }
                if let Event::Text(t) = &event
                    && let Some(c) = t.chars().next().filter(|c| t.len() == c.len_utf8() && !writes)
                    && let Some(more) = vim.insert(c, &mut tab.text, &page)
                {
                    effects.extend(more);
                    continue;
                }
                writes = true;
                kept.push(event);
                continue;
            }
            if self.asked > 0 && !matches!(event, Event::Paste(_)) {
                self.held.push(event);
                continue;
            }
            let visual = matches!(vim.mode, Mode::Visual(_));
            let more = match event {
                Event::Key { key, modifiers, .. } => special(key, modifiers).map(|key| vim.press(key, &mut tab.text, &page)),
                Event::Text(t) | Event::Ime(egui::ImeEvent::Commit(t)) => Some(t.chars().flat_map(|c| vim.press(Key::Char(c), &mut tab.text, &page)).collect()),
                Event::Paste(t) if self.asked > 0 || modifiers.shift || vim.is_asking() => {
                    self.asked = 0;
                    Some(vim.pasted(&t, &mut tab.text, &page))
                }
                Event::Paste(_) => Some(vim.press(Key::Ctrl('v'), &mut tab.text, &page)),
                // Copies what is selected, as everywhere else.
                Event::Copy | Event::Cut if visual => {
                    let keys = ['"', '+', if matches!(event, Event::Copy) { 'y' } else { 'd' }];
                    Some(keys.into_iter().flat_map(|c| vim.press(Key::Char(c), &mut tab.text, &page)).collect())
                }
                Event::Copy => Some(vim.press(Key::Escape, &mut tab.text, &page)),
                Event::Cut => Some(vim.press(Key::Ctrl('x'), &mut tab.text, &page)),
                _ => None,
            };
            for effect in more.into_iter().flatten() {
                if effect == Effect::Paste {
                    self.asked = 4;
                }
                effects.push(effect);
            }
        }
        self.held.extend(events);
        if self.asked > 0 {
            self.asked -= 1;
        }
        if !self.held.is_empty() || self.asked > 0 {
            ui.ctx().request_repaint();
        }
        ui.input_mut(|i| i.events = kept);
        if vim.is_waiting() {
            if now - self.last >= PATIENCE {
                effects.extend(vim.go_on(&mut tab.text, &page));
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(PATIENCE - (now - self.last)));
            }
        }
        let changed = tab.text != old;
        if changed {
            tab.edited();
        }
        if vim.mode != Mode::Insert || changed || !effects.is_empty() || tab.cursor != vim.at {
            let (range, at) = vim.selection(&tab.text);
            // The mouse can still be selecting something.
            if (range != tab.selection || at != tab.cursor || changed) && !ui.input(|i| i.pointer.any_down()) {
                self.follow |= tab.cursor != at || changed;
                (tab.selection, tab.cursor, tab.select) = (range.clone(), at, None);
                self.place(ui, id, &tab.text, &range, at);
            }
        }
        effects.retain(|e| self.done(ui, e));
        effects
    }

    fn place(&self, ui: &Ui, id: egui::Id, text: &str, range: &Range<usize>, at: usize) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let other = if at == range.start { range.end } else { range.start };
        let (at, other) = (CCursor::new(characters(text, at)), CCursor::new(characters(text, other)));
        state.cursor.set_char_range(Some(CCursorRange::two(other, at)));
        state.store(ui.ctx(), id);
    }

    /// Does what only concerns the editor. Returns whether something is left to do.
    fn done(&mut self, ui: &Ui, effect: &Effect) -> bool {
        match effect {
            Effect::Copy(text) => ui.ctx().copy_text(text.clone()),
            Effect::Paste => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Effect::Scroll(at) => self.scroll = Some(*at),
            Effect::ScrollBy(lines) => self.by += lines,
            Effect::Show(at) => self.show = Some(*at),
            _ => return true,
        }
        false
    }

    /// The place that must be visible, for which sections are opened.
    pub fn shows(&self) -> Option<usize> {
        self.show
    }

    /// Scrolls, draws the cursor, and remembers what is on the screen.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ui: &Ui, vim: &Vim, tab: &Tab, galley: &Galley, origin: egui::Pos2, under: egui::layers::ShapeIdx, look: &Look, focused: bool) {
        let clip = ui.clip_rect();
        let text = tab.text.as_str();
        let high = (look.size * crate::theme::LINE).round();
        let place = |at: usize| galley.pos_from_cursor(CCursor { index: characters(text, at).into(), prefer_next_row: true }).translate(origin.to_vec2());
        let at = place(vim.at.min(text.len()));
        let still = ScrollAnimation::none();
        if self.by != 0.0 {
            ui.scroll_with_delta_animation(vec2(0.0, -std::mem::take(&mut self.by) * high), still);
            ui.ctx().request_repaint();
        } else if let Some(to) = self.scroll.take() {
            let align = match to {
                At::Top => egui::Align::Min,
                At::Middle => egui::Align::Center,
                At::Bottom => egui::Align::Max,
            };
            ui.scroll_to_rect_animation(at.expand2(vec2(0.0, 6.0)), Some(align), still);
            self.follow = false;
        } else if let Some(shown) = self.show.take() {
            ui.scroll_to_rect_animation(place(shown.min(text.len())).expand2(vec2(0.0, high * 3.0)), None, still);
            self.follow = false;
        } else if std::mem::take(&mut self.follow) {
            ui.scroll_to_rect_animation(at.expand2(vec2(0.0, high)), None, still);
        }
        self.lines = (clip.height() / high) as usize;
        let mut start = 0;
        let mut seen: Option<Range<usize>> = None;
        for row in &galley.rows {
            let rest = &text[start..];
            let end = start + bytes(rest, row.char_count_including_newline().0);
            let rect = row.rect().translate(origin.to_vec2());
            if rect.height() > 0.0 && rect.top() >= clip.top() - 1.0 && rect.bottom() <= clip.bottom() + 1.0 {
                seen = Some(seen.map_or(start, |s| s.start)..start);
            } else if seen.is_some() {
                break;
            }
            start = end;
        }
        self.seen = seen.unwrap_or(0..0);
        if vim.mode == Mode::Insert {
            return;
        }
        let c = &look.colors;
        let next = place(super::next(text, vim.at.min(text.len())));
        let wide = if next.top() == at.top() && next.left() > at.left() + 1.0 { next.left() - at.left() } else { look.size * 0.5 };
        let block = |rect: Rect| rect.shrink2(vec2(0.0, rect.height() * 0.13)).translate(vec2(0.0, -rect.height() * 0.05));
        let cursor = block(Rect::from_min_size(at.min, vec2(wide, at.height())));
        let shape = if !focused {
            egui::Shape::Rect(egui::epaint::RectShape::stroke(cursor, 2.0, egui::Stroke::new(1.0, c.accent), egui::StrokeKind::Inside))
        } else if vim.mode == Mode::Replace {
            let line = Rect::from_min_max(pos2(cursor.left(), cursor.bottom() - 3.0), cursor.max);
            egui::Shape::rect_filled(line, 0.0, c.accent)
        } else {
            egui::Shape::rect_filled(cursor, 2.0, c.accent.gamma_multiply(0.75))
        };
        let mut shapes = vec![shape];
        if let Some((lines, columns)) = vim.block(text) {
            let color = ui.visuals().selection.bg_fill;
            for n in lines.start..=lines.end {
                let line = super::motion::line(text, n);
                let (a, b) = (super::at_column(text, line, columns.start), super::at_column(text, line, columns.end.saturating_add(1)));
                let (a, b) = (place(a), place(b));
                if a.top() == b.top() && b.left() > a.left() {
                    shapes.insert(0, egui::Shape::rect_filled(Rect::from_min_max(a.min, b.max), 0.0, color));
                }
            }
        }
        ui.painter().set(under, egui::Shape::Vec(shapes));
    }
}

/// The line at the bottom where commands are written.
pub fn prompt(ui: &mut Ui, vim: &Vim, c: &Colors) {
    let (text, asking) = vim.status();
    if !asking {
        return;
    }
    egui::Panel::bottom("vim").resizable(false).frame(egui::Frame::new().fill(c.side).inner_margin(egui::Margin::symmetric(14, 7))).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let galley = ui.painter().layout(text, FontId::monospace(13.5), c.bright, ui.available_width() - 10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), egui::Sense::hover());
        let end = galley.pos_from_cursor(galley.end()).translate(rect.min.to_vec2());
        ui.painter().galley(rect.min, galley, c.bright);
        ui.painter().rect_filled(Rect::from_min_size(end.min, vec2(8.0, end.height())), 1.0, c.accent);
    });
}

/// The mode, for the line about the note.
pub fn mode(ui: &mut Ui, vim: &Vim, c: &Colors) {
    let typed = vim.typed();
    if !typed.is_empty() {
        ui.label(egui::RichText::new(typed).size(12.0).family(egui::FontFamily::Monospace).color(c.text));
    }
    let color = match vim.mode {
        Mode::Normal => c.muted,
        Mode::Visual(Visual::Letters | Visual::Lines | Visual::Block) => c.accent,
        Mode::Insert | Mode::Replace => c.bright,
    };
    ui.label(egui::RichText::new(vim.status().0).font(crate::theme::bold(11.5)).color(color));
}
