//! What `tasks` and `dataview` blocks in notes show.

use crate::kit;
use crate::theme::{Colors, Look, bold};
use crate::{icon, reader};
use eframe::egui::{self, CursorIcon, RichText, Sense, Ui, vec2};
use jiff::ZonedDateTime;
use jiff::civil::Date;
use std::sync::Arc;
use vellum_core::tasks::{Answer, Query, Task, When};
use vellum_core::{Index, Shown, dataview};

/// How many tasks are drawn before asking.
const MANY: usize = 100;

#[derive(Default)]
pub struct State {
    made: Option<Made>,
    /// Whether all of a long list is shown.
    pub whole: bool,
}

struct Made {
    source: String,
    index: Arc<Index>,
    this: Option<usize>,
    day: Date,
    result: Result<Shown, String>,
}

impl State {
    /// Works it out again only after a change.
    pub fn update(&mut self, language: &str, source: &str, index: &Arc<Index>, this: Option<usize>) {
        let now = ZonedDateTime::now();
        let same = |m: &Made| m.source == source && Arc::ptr_eq(&m.index, index) && m.this == this && m.day == now.date();
        if self.made.as_ref().is_some_and(same) {
            return;
        }
        let result = match language {
            "tasks" => Query::parse(source, index, this, now.date()).map(|q| Shown::Tasks(q.answer(index, None))),
            _ => dataview(source, index, this, &now),
        };
        self.made = Some(Made { source: source.to_owned(), index: index.clone(), this, day: now.date(), result });
    }

    pub fn result(&self) -> Option<&Result<Shown, String>> {
        self.made.as_ref().map(|m| &m.result)
    }
}

/// How near a day is, in as few words as possible, and its color.
pub fn near(day: Date, today: Date, done: bool, c: &Colors) -> (String, egui::Color32) {
    let away = today.until(day).map_or(0, |s| s.get_days());
    let text = match away {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..7 => day.strftime("%A").to_string(),
        _ if day.year() == today.year() => day.strftime("%-d %b").to_string(),
        _ => day.strftime("%-d %b %Y").to_string(),
    };
    let late = egui::Color32::from_rgb(229, 83, 80);
    (text, if done { c.dim } else if away < 0 { late } else if away == 0 { c.accent } else { c.muted })
}

pub enum Chosen {
    Check(Task),
    Open(Task),
}

/// Draws a list of tasks. `text` draws what one says.
pub fn tasks(ui: &mut Ui, answer: &Answer, state: &mut bool, index: &Index, look: &Look, mut text: impl FnMut(&mut Ui, &Task)) -> Option<Chosen> {
    let (c, size, today) = (&look.colors, look.size, ZonedDateTime::now().date());
    let mut chosen = None;
    if answer.total == 0 {
        ui.label(RichText::new("No tasks").size(size - 1.0).color(c.dim));
    }
    let mut left = if *state { usize::MAX } else { MANY };
    for (g, group) in answer.groups.iter().enumerate().take_while(|_| left > 0).collect::<Vec<_>>() {
        if left == 0 {
            break;
        }
        if !group.name.is_empty() {
            ui.add_space(if g > 0 { size * 0.8 } else { 0.0 });
            ui.horizontal(|ui| {
                ui.label(RichText::new(&group.name).font(bold(size)).color(c.bright));
                ui.label(RichText::new(group.tasks.len().to_string()).size(size - 2.0).color(c.dim));
            });
            ui.add_space(size * 0.25);
        }
        for (i, t) in group.tasks.iter().take(left).enumerate() {
            ui.push_id((g, i), |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (rect, response) = ui.allocate_exact_size(vec2(size * 1.6, (size * 1.55).round()), Sense::click());
                    let square = egui::Rect::from_center_size(rect.left_center() + vec2(size * 0.6, -size * 0.07), egui::Vec2::splat(size * 0.95));
                    reader::checkbox(ui.painter(), square, t.done, c);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, t.done, &t.text));
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        chosen = Some(Chosen::Check(t.clone()));
                    }
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        text(ui, t);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                            let note = |ui: &mut Ui, icon: Option<char>, words: &str, color| {
                                if let Some(icon) = icon {
                                    ui.label(RichText::new(icon).font(kit::icon_font(size - 4.0)).color(color));
                                }
                                let r = ui.label(RichText::new(words).size(size - 3.0).color(color));
                                ui.add_space(8.0);
                                r
                            };
                            if t.priority != 2 {
                                let color = if t.priority > 2 { egui::Color32::from_rgb(230, 145, 40) } else { c.dim };
                                note(ui, None, ["Lowest", "Low", "", "Medium", "High", "Highest"][usize::from(t.priority)], color);
                            }
                            for (when, icon, name) in [(When::Due, icon::CALENDAR, ""), (When::Scheduled, icon::CALENDAR_DAYS, "planned "), (When::Start, icon::CHEVRON_RIGHT, "from "), (When::Done, icon::CIRCLE_CHECK, "")] {
                                if let Some(day) = t.date(when) {
                                    let (words, color) = near(day, today, t.done || when != When::Due, c);
                                    note(ui, Some(icon), &format!("{name}{words}"), color);
                                }
                            }
                            if let Some(rule) = &t.repeats {
                                note(ui, Some(icon::REFRESH_CW), rule, c.dim);
                            }
                            let from = note(ui, Some(icon::FILE_TEXT), index.entries[t.entry].name(), c.dim);
                            if from.interact(Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(&index.entries[t.entry].path).clicked() {
                                chosen = Some(Chosen::Open(t.clone()));
                            }
                        });
                        ui.add_space(size * 0.35);
                    });
                });
            });
        }
        left = left.saturating_sub(group.tasks.len());
    }
    let shown: usize = answer.groups.iter().map(|g| g.tasks.len()).sum();
    if shown > MANY && !*state && ui.button(format!("Show all {shown}")).clicked() {
        *state = true;
    }
    chosen
}
