//! The properties of the active note, as a form.

use crate::reader::{Click, checkbox};
use crate::theme::Colors;
use crate::{icon, kit};
use crate::workspace::Tab;
use std::collections::BTreeMap;
use eframe::egui::{self, Key, RichText, Sense, Ui, vec2};
use ape_core::{Value, fields};

#[derive(Default)]
pub struct Form {
    /// The note and version that `all` was read from.
    seen: Option<(String, u64)>,
    all: Vec<(String, Value)>,
    /// What is typed at the moment: the property, the place in a list, and the text.
    typed: Option<(String, Option<usize>, String)>,
    adding: Option<String>,
}

/// `types` says what kind of value each property has, for those without one.
pub fn show(ui: &mut Ui, tab: &Tab, form: &mut Form, types: &BTreeMap<String, String>, colors: &Colors) -> Option<Click> {
    let now = (tab.path.clone(), tab.version);
    if form.seen.as_ref() != Some(&now) {
        if form.seen.as_ref().is_some_and(|s| s.0 != now.0) {
            (form.typed, form.adding) = (None, None);
        }
        form.all = fields(&tab.text).into_iter().map(|f| (f.value == Value::Null).then(|| empty(types, &f.name)).map_or((f.name.clone(), f.value), |v| (f.name, v))).collect();
        form.seen = Some(now);
    }
    let mut click = None;
    let set = |name: &str, value: Option<Value>| Some(Click::Set(tab.path.clone(), name.to_owned(), value));
    kit::section(ui, "Properties", None);
    let typed = &mut form.typed;
    let phone = kit::phone(ui);
    for (name, value) in &form.all {
        ui.push_id(name, |ui| {
            ui.add_space(3.0);
            let (rect, label) = ui.allocate_exact_size(vec2(ui.available_width(), if phone { 34.0 } else { 22.0 }), Sense::click());
            let sign = match (name.as_str(), value) {
                ("tags", _) => icon::TAGS,
                (_, Value::Bool(_)) => icon::SQUARE_CHECK,
                (_, Value::List(_)) => icon::LIST,
                (_, Value::Number(_)) => icon::HASH,
                _ if is_date(&value.text()) => icon::CALENDAR,
                _ => icon::TEXT,
            };
            ui.painter().text(rect.left_center() + vec2(15.0, 0.0), egui::Align2::CENTER_CENTER, sign, kit::icon_font(13.0), colors.dim);
            let text = kit::galley(ui, name, egui::FontId::proportional(if phone { 14.0 } else { 12.5 }), colors.muted, rect.width() - 64.0);
            ui.painter().galley(egui::pos2(rect.left() + 30.0, rect.center().y - text.size().y / 2.0), text, colors.muted);
            if let Value::Bool(done) = value {
                let square = egui::Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), if phone { vec2(20.0, 20.0) } else { vec2(16.0, 16.0) });
                let response = ui.interact(square.expand(if phone { 9.0 } else { 0.0 }), ui.id().with("check"), Sense::click());
                checkbox(ui.painter(), square, *done, colors);
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *done, name));
                if response.clicked() {
                    click = set(name, Some(Value::Bool(!done)));
                }
            }
            let menu = |ui: &mut Ui| {
                if ui.button(format!("Remove “{name}”")).clicked() {
                    click = set(name, None);
                    ui.close();
                }
            };
            if phone {
                // Nothing says that holding it does something, so a tap is enough.
                label.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Property {name}")));
                let pressed = label.clicked() || label.secondary_clicked();
                egui::Popup::menu(&label).open_memory(pressed.then_some(egui::SetOpenCommand::Toggle)).show(menu);
            } else {
                label.on_hover_text("Right-click to remove").context_menu(menu);
            }
            match value {
                Value::Bool(_) => {}
                Value::List(all) if value.is_simple() => {
                    let mut removed = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(26.0);
                        ui.spacing_mut().button_padding = vec2(7.0, 2.0);
                        for (i, item) in all.iter().enumerate() {
                            if phone {
                                if chip(ui, &item.text(), colors) {
                                    removed = Some(i);
                                }
                                continue;
                            }
                            if ui.add(egui::Button::new(RichText::new(format!("{}  ×", item.text())).size(12.0).color(colors.accent)).fill(colors.accent.gamma_multiply(0.14)).corner_radius(9)).on_hover_text("Remove").clicked() {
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
        let input = ui.add(egui::TextEdit::singleline(name).hint_text("Name of the property").desired_width(f32::INFINITY).margin(if phone { egui::Margin::symmetric(10, 10) } else { egui::Margin::symmetric(4, 2) }));
        if input.has_focus() {
            crate::ui::keep_in_sight(ui, input.id, input.rect);
        }
        if input.lost_focus() {
            let name = name.trim().to_owned();
            let new = !name.is_empty() && !ui.input(|i| i.key_pressed(Key::Escape)) && !form.all.iter().any(|p| p.0 == name);
            if new {
                let value = empty(types, &name);
                let list = matches!(value, Value::List(_));
                if !matches!(value, Value::Bool(_)) {
                    form.typed = Some((name.clone(), list.then_some(0), String::new()));
                }
                click = set(&name, Some(value));
            }
            form.adding = None;
        } else if !input.has_focus() {
            input.request_focus();
        }
    }
    if form.adding.is_none() && (kit::Row { title: "Add property", icon: Some(icon::PLUS), faint: true, ..Default::default() }).show(ui).clicked() {
        form.adding = Some(String::new());
    }
    ui.add_space(14.0);
    click
}

/// One of several values. Only its cross removes it, which a finger could hit by accident.
fn chip(ui: &mut Ui, text: &str, colors: &Colors) -> bool {
    let text = kit::galley(ui, text, egui::FontId::proportional(14.0), colors.accent, ui.available_width().min(220.0) - 46.0);
    let (rect, _) = ui.allocate_exact_size(vec2(text.size().x + 46.0, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, 10.0, colors.accent.gamma_multiply(0.14));
    let name = format!("Remove {}", text.text());
    ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0), text, colors.accent);
    let cross = egui::Rect::from_min_max(egui::pos2(rect.right() - 34.0, rect.top()), rect.max);
    let response = ui.interact(cross, ui.next_auto_id().with("cross"), Sense::click());
    ui.painter().text(cross.center(), egui::Align2::CENTER_CENTER, icon::X, kit::icon_font(14.0), colors.accent);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
    response.clicked()
}

/// What a property with nothing in it is.
fn empty(types: &BTreeMap<String, String>, name: &str) -> Value {
    match types.get(name).map(String::as_str) {
        Some("checkbox") => Value::Bool(false),
        Some("multitext" | "tags" | "aliases") => Value::List(Vec::new()),
        // These are always lists.
        None if matches!(name, "tags" | "aliases" | "cssclasses") => Value::List(Vec::new()),
        _ => Value::Null,
    }
}

fn is_date(text: &str) -> bool {
    text.len() >= 10 && text.bytes().take(10).enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
}

/// A field that says what was typed once the user is done with it.
fn field(ui: &mut Ui, typed: &mut Option<(String, Option<usize>, String)>, name: &str, place: Option<usize>, old: &str, hint: &str) -> Option<String> {
    let here = typed.as_ref().is_some_and(|t| t.0 == name && t.1 == place);
    let mut text = if here { typed.as_ref().unwrap().2.clone() } else { old.to_owned() };
    let (top, bottom) = if kit::phone(ui) { (7, 12) } else { (2, 3) };
    let frame = egui::Frame::new().inner_margin(egui::Margin { left: 30, right: 8, top, bottom });
    let input = ui.add(egui::TextEdit::singleline(&mut text).id_salt(("value", place.is_some())).hint_text(hint).desired_width(f32::INFINITY).frame(frame));
    if here && text.is_empty() && old.is_empty() && !input.has_focus() && !input.lost_focus() {
        // A property that was just added.
        input.request_focus();
    }
    if input.lost_focus() {
        *typed = None;
        return (!ui.input(|i| i.key_pressed(Key::Escape)) && text != old).then_some(text);
    }
    if input.has_focus() {
        crate::ui::keep_in_sight(ui, input.id, input.rect);
        *typed = Some((name.to_owned(), place, text));
    }
    None
}
