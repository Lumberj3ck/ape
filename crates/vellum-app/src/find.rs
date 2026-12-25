//! Finding and replacing inside of the active note.

use crate::editor::Editor;
use crate::{icon, kit};
use crate::workspace::Tab;
use eframe::egui::{self, Key, Modifiers, Ui};
use std::ops::Range;
use vellum_core::find_all;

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
        let mut bar = |ui: &mut Ui, this: &mut Find| {
            let input = ui.add(egui::TextEdit::singleline(&mut this.query).id_salt("find").hint_text("Find in this note").desired_width(260.0).margin(egui::Margin::symmetric(9, 5)));
            if std::mem::take(&mut this.focus) {
                input.request_focus();
                let end = egui::text::CCursor::new(this.query.chars().count());
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), input.id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                    state.store(ui.ctx(), input.id);
                }
            }
            if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                step = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                input.request_focus();
            }
            let count = this.found.len();
            ui.weak(if this.query.is_empty() { String::new() } else if count == 0 { "No matches".into() } else { format!("{} of {count}", this.at + 1) });
            if kit::button(ui, icon::CHEVRON_UP, "Previous (Shift+Enter)", false).clicked() {
                step = -1;
            }
            if kit::button(ui, icon::CHEVRON_DOWN, "Next (Enter)", false).clicked() {
                step = 1;
            }
            if kit::button(ui, icon::X, "Close (Escape)", false).clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                close = true;
            }
        };
        ui.horizontal(|ui| bar(ui, self));
        if self.replace {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.with).id_salt("replace").hint_text("Replace with").desired_width(260.0).margin(egui::Margin::symmetric(9, 5)));
                if ui.button("Replace").clicked() {
                    change = Some(false);
                }
                if ui.button("Replace all").clicked() {
                    change = Some(true);
                }
            });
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
