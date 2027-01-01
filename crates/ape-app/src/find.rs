//! Finding and replacing inside of the active note.

use crate::editor::Editor;
use crate::{icon, kit};
use crate::workspace::Tab;
use eframe::egui::{self, Key, Modifiers, Ui};
use std::ops::Range;
use ape_core::find_all;

/// One line of the bar.
fn line(ui: &mut Ui, inside: impl FnOnce(&mut Ui)) {
    if kit::phone(ui) {
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 42.0), egui::Layout::right_to_left(egui::Align::Center), inside);
    } else {
        ui.horizontal(inside);
    }
}

fn field<'a>(ui: &Ui, text: &'a mut String, id: &str, hint: &str) -> egui::TextEdit<'a> {
    let (wide, high) = if kit::phone(ui) { (ui.available_width(), 9) } else { (260.0, 5) };
    egui::TextEdit::singleline(text).id_salt(id).hint_text(hint).desired_width(wide).margin(egui::Margin::symmetric(9, high))
}

#[derive(Default)]
pub struct Find {
    pub shown: bool,
    query: String,
    with: String,
    replace: bool,
    /// Which match is shown.
    at: usize,
    /// Set to put the keyboard into the field.
    focus: bool,
    seen: Option<(String, u64, String)>,
    found: Vec<Range<usize>>,
}

impl Find {
    /// Starts with what is selected.
    pub fn open(&mut self, tab: &Tab, replace: bool) {
        let selected = &tab.text[tab.selection.clone()];
        if !selected.is_empty() && !selected.contains('\n') {
            self.query = selected.to_owned();
        }
        (self.shown, self.replace, self.focus, self.seen) = (true, replace, true, None);
    }

    /// Draws the bar. Returns whether to close it.
    pub fn show(&mut self, ui: &mut Ui, tab: &mut Tab, editor: &mut Editor) -> bool {
        let mut step = 0isize;
        let mut close = false;
        let mut change = None;
        // From one field to the other.
        let (mut down, mut up, mut self_id) = (false, false, egui::Id::NULL);
        let replaces = self.replace;
        let mut again = false;
        let mut bar = |ui: &mut Ui, this: &mut Find| {
            let phone = kit::phone(ui);
            // On a phone, the field gets what the buttons leave, which come first and from the right.
            let mut buttons = |ui: &mut Ui, this: &mut Find| {
                let count = this.found.len();
                let count = if this.query.is_empty() { String::new() } else if count == 0 { if phone { "None".into() } else { "No matches".into() } } else if phone { format!("{}/{count}", this.at + 1) } else { format!("{} of {count}", this.at + 1) };
                if !phone {
                    ui.weak(&count);
                }
                let mut all = [(icon::CHEVRON_UP, "Previous (Shift+Enter)", "Previous", 0), (icon::CHEVRON_DOWN, "Next (Enter)", "Next", 1), (icon::X, "Close (Escape)", "Close", 2)];
                if phone {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    all.reverse();
                }
                for (icon, name, short, what) in all {
                    if kit::button(ui, icon, if phone { short } else { name }, false).clicked() {
                        match what {
                            0 => step = -1,
                            1 => step = 1,
                            _ => close = true,
                        }
                    }
                }
                if phone && !count.is_empty() {
                    ui.add_space(4.0);
                    ui.weak(&count);
                    ui.add_space(8.0);
                }
            };
            if phone {
                buttons(ui, this);
            }
            let input = ui.add(field(ui, &mut this.query, "find", "Find in this note"));
            if std::mem::take(&mut this.focus) {
                input.request_focus();
                let end = egui::text::CCursor::new(this.query.chars().count());
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), input.id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                    state.store(ui.ctx(), input.id);
                }
            }
            if !phone {
                buttons(ui, this);
            }
            if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                step = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                input.request_focus();
            }
            down = replaces && input.lost_focus() && ui.input(|i| i.key_pressed(Key::Tab) && !i.modifiers.shift);
            self_id = input.id;
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                close = true;
            }
        };
        line(ui, |ui| bar(ui, self));
        if self.replace {
            line(ui, |ui| {
                let phone = kit::phone(ui);
                let mut buttons = |ui: &mut Ui| {
                    let all = [("Replace", false), (if phone { "All" } else { "Replace all" }, true)];
                    for (name, every) in if phone { [all[1], all[0]] } else { all } {
                        if ui.button(name).clicked() {
                            change = Some(every);
                        }
                    }
                };
                if phone {
                    buttons(ui);
                }
                let input = ui.add(field(ui, &mut self.with, "replace", "Replace with"));
                if down {
                    input.request_focus();
                }
                let pressed = |k| ui.input(|i| i.key_pressed(k));
                up = input.lost_focus() && pressed(Key::Tab) && ui.input(|i| i.modifiers.shift);
                if input.lost_focus() && pressed(Key::Enter) {
                    again = true;
                    input.request_focus();
                }
                if !phone {
                    buttons(ui);
                }
            });
        }
        if again {
            change = Some(false);
        }
        if up {
            ui.memory_mut(|m| m.request_focus(self_id));
        }
        self.search(tab, editor);
        match change {
            Some(false) if !self.found.is_empty() => {
                let range = self.found[self.at].clone();
                let end = range.start + self.with.len();
                let old = self.at;
                tab.replace(range, &self.with, end..end);
                tab.select = None;
                self.search(tab, editor);
                // The next one took its place, unless it was the last, or the new text matches too.
                let next = self.found.iter().position(|f| f.start >= end);
                self.at = next.unwrap_or(0);
                editor.reveal = !self.found.is_empty() || old > 0;
            }
            Some(true) if !self.found.is_empty() => {
                let mut text = String::with_capacity(tab.text.len());
                let mut last = 0;
                for f in &self.found {
                    text.push_str(&tab.text[last..f.start]);
                    text.push_str(&self.with);
                    last = f.end;
                }
                text.push_str(&tab.text[last..]);
                let all = 0..tab.text.len();
                tab.replace(all, &text, 0..0);
                tab.select = None;
                self.search(tab, editor);
            }
            _ => {}
        }
        if step != 0 && !self.found.is_empty() {
            self.at = (self.at as isize + step).rem_euclid(self.found.len() as isize) as usize;
            editor.reveal = true;
        }
        editor.found = self.found.clone();
        editor.current = self.found.get(self.at).cloned();
        if close {
            // The keyboard goes on where the search ended.
            tab.select = editor.current.take().or(Some(tab.selection.clone()));
            editor.found.clear();
            self.shown = false;
        }
        close
    }

    fn search(&mut self, tab: &Tab, editor: &mut Editor) {
        let now = (tab.path.clone(), tab.version, self.query.clone());
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        let typed = self.seen.as_ref().is_none_or(|s| s.0 != now.0 || s.2 != now.2);
        self.found = find_all(&tab.text, &self.query);
        if typed {
            // The first one from the cursor on.
            self.at = self.found.iter().position(|f| f.start >= tab.selection.start).unwrap_or(0);
            editor.reveal = !self.found.is_empty();
        }
        self.at = self.at.min(self.found.len().saturating_sub(1));
        self.seen = Some(now);
    }
}
