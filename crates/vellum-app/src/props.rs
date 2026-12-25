//! The properties of the active note, as a form.

use crate::reader::{Click, checkbox};
use crate::theme::Colors;
use crate::workspace::Tab;
use eframe::egui::{self, Key, RichText, Sense, Ui, vec2};
use vellum_core::{Value, fields};

#[derive(Default)]
pub struct Form {
    /// The note and version that `all` was read from.
    seen: Option<(String, u64)>,
    all: Vec<(String, Value)>,
    /// What is typed at the moment: the property, the place in a list, and the text.
    typed: Option<(String, Option<usize>, String)>,
    adding: Option<String>,
}

pub fn show(ui: &mut Ui, tab: &Tab, form: &mut Form, colors: &Colors) -> Option<Click> {
    let now = (tab.path.clone(), tab.version);
    if form.seen.as_ref() != Some(&now) {
        if form.seen.as_ref().is_some_and(|s| s.0 != now.0) {
            (form.typed, form.adding) = (None, None);
        }
        form.all = fields(&tab.text).into_iter().map(|f| (f.name, f.value)).collect();
        form.seen = Some(now);
    }
    let mut click = None;
    let set = |name: &str, value: Option<Value>| Some(Click::Set(tab.path.clone(), name.to_owned(), value));
    ui.horizontal(|ui| {
        ui.strong("Properties");
        if ui.small_button("+").on_hover_text("Add a property").clicked() {
            form.adding = Some(String::new());
        }
    });
    let typed = &mut form.typed;
    for (name, value) in &form.all {
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                let label = ui.add(egui::Label::new(RichText::new(name).color(colors.dim)).truncate().sense(Sense::click()));
                label.on_hover_text("Right-click to remove").context_menu(|ui| {
                    if ui.button(format!("Remove “{name}”")).clicked() {
                        click = set(name, None);
                        ui.close();
                    }
                });
                if let Value::Bool(done) = value {
                    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                    checkbox(ui.painter(), rect, *done, colors);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *done, name));
                    if response.clicked() {
                        click = set(name, Some(Value::Bool(!done)));
                    }
                }
            });
            match value {
                Value::Bool(_) => {}
                Value::List(all) if value.is_simple() => {
                    let mut removed = None;
                    ui.horizontal_wrapped(|ui| {
                        for (i, item) in all.iter().enumerate() {
                            if ui.small_button(format!("{}  ×", item.text())).on_hover_text("Remove").clicked() {
                                removed = Some(i);
                            }
                        }
                    });
                    if let Some(i) = removed {
                        let mut all = all.clone();
                        all.remove(i);
                        click = set(name, Some(Value::List(all)));
                    }
                    if let Some(text) = field(ui, typed, name, Some(all.len()), "", "Add…").filter(|t| !t.trim().is_empty()) {
                        let mut all = all.clone();
                        all.push(Value::typed(text.trim(), &Value::Null));
                        click = set(name, Some(Value::List(all)));
                    }
                }
                _ if !value.is_simple() => {
                    ui.add(egui::Label::new(value.text()).wrap()).on_hover_text("This can only be changed in the note");
                }
                _ => {
                    if let Some(text) = field(ui, typed, name, None, &value.text(), "Empty") {
                        click = set(name, Some(Value::typed(&text, value)));
                    }
                }
            }
        });
    }
    if let Some(name) = &mut form.adding {
        let input = ui.add(egui::TextEdit::singleline(name).hint_text("Name of the property").desired_width(f32::INFINITY));
        if input.lost_focus() {
            let name = name.trim().to_owned();
            let new = !name.is_empty() && !ui.input(|i| i.key_pressed(Key::Escape)) && !form.all.iter().any(|p| p.0 == name);
            if new {
                // These are always lists.
                let list = matches!(name.as_str(), "tags" | "aliases" | "cssclasses");
                click = set(&name, Some(if list { Value::List(Vec::new()) } else { Value::Null }));
                form.typed = Some((name, list.then_some(0), String::new()));
            }
            form.adding = None;
        } else if !input.has_focus() {
            input.request_focus();
        }
    }
    if form.all.is_empty() && form.adding.is_none() {
        ui.weak("None");
    }
    ui.add_space(14.0);
    click
}

/// A field that says what was typed once the user is done with it.
fn field(ui: &mut Ui, typed: &mut Option<(String, Option<usize>, String)>, name: &str, place: Option<usize>, old: &str, hint: &str) -> Option<String> {
    let here = typed.as_ref().is_some_and(|t| t.0 == name && t.1 == place);
    let mut text = if here { typed.as_ref().unwrap().2.clone() } else { old.to_owned() };
    let input = ui.add(egui::TextEdit::singleline(&mut text).id_salt(("value", place.is_some())).hint_text(hint).desired_width(f32::INFINITY));
    if here && text.is_empty() && old.is_empty() && !input.has_focus() && !input.lost_focus() {
        // A property that was just added.
        input.request_focus();
    }
    if input.lost_focus() {
        *typed = None;
        return (!ui.input(|i| i.key_pressed(Key::Escape)) && text != old).then_some(text);
    }
    if input.has_focus() {
        *typed = Some((name.to_owned(), place, text));
    }
    None
}
