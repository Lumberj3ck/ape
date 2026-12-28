//! What comes up from the bottom of a phone's screen: menus, and the notes that are open.

use super::*;
use crate::touch;
use eframe::egui::{Id, Rect, pos2, vec2};

#[derive(Clone, PartialEq)]
pub(super) enum Sheet {
    /// What can be done with the note.
    Note,
    /// The notes that are open.
    Tabs,
    /// What can be done with a file or folder, by its path.
    File { path: String, folder: bool },
    Tag(String),
}

/// One of them, and how far it is up.
#[derive(Default)]
pub(super) struct Sheets {
    pub open: Option<Sheet>,
    /// The one that is on the screen, which stays for a moment after it is closed.
    shown: Option<Sheet>,
    part: f32,
    /// How far a finger pulled it down.
    pull: f32,
}

impl Sheets {
    pub fn is_shown(&self) -> bool {
        self.open.is_some() || self.part > 0.0
    }
}

/// Goes on towards `to`, fast at first.
pub(super) fn approach(ctx: &egui::Context, now: f32, to: f32) -> f32 {
    if now == to {
        return to;
    }
    ctx.request_repaint();
    let passed = ctx.input(|i| i.stable_dt).min(0.05);
    let step = ((to - now) * (1.0 - (-18.0 * passed).exp())).abs().max(passed * 1.2);
    if (to - now).abs() <= step { to } else { now + step.copysign(to - now) }
}

const ROW: f32 = 50.0;

fn row(ui: &mut Ui, icon: char, name: &str, color: egui::Color32) -> bool {
    let c = kit::colors(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    if response.is_pointer_button_down_on() || kit::over(&response) {
        ui.painter().rect_filled(rect, 10.0, c.active);
    }
    let sign = if color == c.text { c.muted } else { color };
    ui.painter().text(pos2(rect.left() + 26.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, kit::icon_font(20.0), sign);
    let text = kit::galley(ui, name, egui::FontId::proportional(15.5), color, rect.width() - 64.0);
    ui.painter().galley(pos2(rect.left() + 52.0, rect.center().y - text.size().y / 2.0), text, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    response.clicked()
}

/// Some of them in a box of their own.
fn group(ui: &mut Ui, inside: impl FnOnce(&mut Ui)) {
    let c = kit::colors(ui);
    egui::Frame::new().fill(c.hover).corner_radius(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        inside(ui);
    });
    ui.add_space(10.0);
}

/// Large buttons next to each other for what is used most.
fn tiles(ui: &mut Ui, all: &[(char, &str, Command)], actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    let gap = 8.0;
    let wide = (ui.available_width() - gap * (all.len() - 1) as f32) / all.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (icon, name, command) in all {
            let (rect, response) = ui.allocate_exact_size(vec2(wide, 66.0), Sense::click());
            ui.painter().rect_filled(rect, 12.0, if kit::over(&response) { c.active } else { c.hover });
            ui.painter().text(rect.center() - vec2(0.0, 10.0), egui::Align2::CENTER_CENTER, icon, kit::icon_font(21.0), c.text);
            ui.painter().text(rect.center() + vec2(0.0, 17.0), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.5), c.muted);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *name));
            if response.clicked() {
                actions.push(Action::Run(*command));
            }
        }
    });
    ui.add_space(10.0);
}

fn title(ui: &mut Ui, name: &str, folder: &str) {
    let c = kit::colors(ui);
    let wide = ui.available_width() - 12.0;
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let name = kit::galley(ui, name, theme::bold(17.0), c.bright, wide);
            ui.label(name);
            if !folder.is_empty() {
                let folder = kit::galley(ui, folder, egui::FontId::proportional(13.0), c.dim, wide);
                ui.label(folder);
            }
        });
    });
    ui.add_space(12.0);
}

/// The start of a note without its Markdown.
fn beginning(text: &str) -> String {
    // A link reads as its other name.
    static NAMED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\[\[[^\]|\n]*\|([^\]\n]*)\]\]|\[([^\]\n]*)\]\([^)\n]*\)|\*{1,2}([^*\s][^*\n]*)\*{1,2}").unwrap());
    let mut end = text.len().min(ape_core::body_start(text) + 4000);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let body = NAMED.replace_all(&text[ape_core::body_start(text)..end], "$1$2$3");
    let lines = body.lines().map(|l| l.trim_start_matches(['#', '>', ' ', '\t', '-', '*']).replace("**", "").replace("==", "").replace("[[", "").replace("]]", "").replace('`', ""));
    let mut out = String::new();
    for line in lines.filter(|l| !l.trim().is_empty()).take(8) {
        out.push_str(line.trim());
        out.push('\n');
        if out.len() > 400 {
            break;
        }
    }
    out
}

fn note(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) {
    let Some(tab) = w.tab() else { return };
    let c = kit::colors(ui);
    title(ui, tab.title(), tab.path.rsplit_once('/').map_or("", |p| p.0));
    tiles(ui, &[(icon::SEARCH, "Find", Command::Find), (icon::BOOKMARK, "Bookmark", Command::Bookmark), (icon::LINK, "Copy link", Command::CopyLink), (icon::GIT_FORK, "Graph", Command::LocalGraph)], actions);
    let mut some = |ui: &mut Ui, all: &[(char, &str, Command)]| {
        group(ui, |ui| {
            for (icon, name, command) in all {
                let color = if *command == Command::Trash { ui.visuals().error_fg_color } else { c.text };
                if row(ui, *icon, name, color) {
                    actions.push(Action::Run(*command));
                }
            }
        });
    };
    some(ui, &[(icon::SQUARE_PEN, "Rename or move…", Command::Rename), (icon::COPIES, "Make a copy", Command::Duplicate), (icon::TEMPLATE, "Insert template…", Command::Template), (icon::TABLE, "Insert table", Command::NewTable)]);
    some(ui, &[(icon::REPLACE, "Find and replace…", Command::Replace), (icon::FOLD, "Fold all sections", Command::FoldAll), (icon::UNFOLD, "Unfold all sections", Command::UnfoldAll), (icon::HISTORY, "Earlier versions…", Command::Versions)]);
    some(ui, &[(icon::EXTERNAL, "Open in another app", Command::OpenOutside), (icon::TRASH, "Move to trash…", Command::Trash)]);
}

fn file(ui: &mut Ui, path: &str, folder: bool, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
    title(ui, name.strip_suffix(".md").unwrap_or(name), above);
    group(ui, |ui| {
        if folder {
            if row(ui, icon::SQUARE_PEN, "New note here", c.text) {
                actions.push(Action::NewIn(path.to_owned()));
            }
            if row(ui, icon::FOLDER_PLUS, "New folder here", c.text) {
                actions.push(Action::Dialog(Dialog::Folder { name: format!("{path}/"), started: false }));
            }
        } else if row(ui, icon::EXTERNAL, "Open in another app", c.text) {
            actions.push(Action::Outside(path.to_owned()));
        }
        if row(ui, icon::FILE_TEXT, "Rename or move…", c.text) {
            actions.push(Action::Dialog(Dialog::Rename { from: path.to_owned(), to: path.to_owned(), started: false }));
        }
        let red = ui.visuals().error_fg_color;
        if row(ui, icon::TRASH, "Move to trash…", red) {
            actions.push(Action::Dialog(Dialog::Trash(path.to_owned())));
        }
    });
}

fn tag(ui: &mut Ui, tag: &str, actions: &mut Vec<Action>) {
    let c = kit::colors(ui);
    title(ui, &format!("#{tag}"), "");
    group(ui, |ui| {
        if row(ui, icon::SEARCH, "Show its notes", c.text) {
            actions.push(Action::Overlay(OverlayKind::Tag(tag.to_owned())));
        }
        if row(ui, icon::SQUARE_PEN, "Rename tag…", c.text) {
            actions.push(Action::Dialog(Dialog::Tag { from: tag.to_owned(), to: tag.to_owned(), started: false }));
        }
    });
}

/// Every open note as a small page. Returns whether to stay.
fn tabs(ui: &mut Ui, w: &Workspace, actions: &mut Vec<Action>) -> bool {
    let c = kit::colors(ui);
    let mut stay = false;
    let text = match w.tabs.len() {
        0 => "No note is open".to_owned(),
        1 => "1 open note".to_owned(),
        n => format!("{n} open notes"),
    };
    title(ui, &text, "");
    let gap = 10.0;
    let size = vec2((ui.available_width() - gap) / 2.0, 148.0);
    let mut i = 0;
    while i < w.tabs.len() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for i in i..(i + 2).min(w.tabs.len()) {
                let tab = &w.tabs[i];
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, i == w.active, tab.title()));
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let edge = if i == w.active { egui::Stroke::new(2.0, c.accent) } else { egui::Stroke::new(1.0, c.line) };
                ui.painter().rect(rect, 12.0, c.panel, edge, egui::StrokeKind::Inside);
                let inner = rect.shrink(12.0);
                let name = kit::galley(ui, tab.title(), theme::bold(14.0), c.bright, inner.width() - 26.0);
                let high = name.size().y;
                ui.painter().galley(inner.min, name, c.bright);
                let page = Rect::from_min_max(inner.min + vec2(0.0, high + 8.0), inner.max);
                let mut job = egui::text::LayoutJob::simple(beginning(&tab.text), egui::FontId::proportional(11.5), c.muted, page.width());
                job.wrap.max_rows = (page.height() / 15.0) as usize;
                let text = ui.painter().layout_job(job);
                ui.painter().with_clip_rect(page.intersect(ui.clip_rect())).galley(page.min, text, c.muted);
                let place = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + 20.0), vec2(38.0, 38.0));
                let close = ui.interact(place, ui.id().with(("close", i)), Sense::click());
                close.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Close {}", tab.title())));
                ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, icon::X, kit::icon_font(16.0), c.dim);
                if close.clicked() {
                    actions.push(Action::Close(i));
                    stay = w.tabs.len() > 1;
                } else if response.clicked() {
                    actions.push(Action::Activate(i));
                }
            }
        });
        ui.add_space(gap);
        i += 2;
    }
    group(ui, |ui| {
        if row(ui, icon::PLUS, "New note", c.accent) {
            actions.push(Action::Run(Command::NewNote));
        }
        if w.tabs.len() > 1 && row(ui, icon::X, "Close all", c.text) {
            actions.extend((0..w.tabs.len()).rev().map(Action::Close));
        }
    });
    stay
}

impl App {
    pub(super) fn sheet(&mut self, ctx: &egui::Context, screen: Rect, look: &Look, actions: &mut Vec<Action>) {
        let (Some(phone), Some(w)) = (&mut self.phone, &self.workspace) else { return };
        let s = &mut phone.sheets;
        if let Some(open) = &s.open {
            if s.part == 0.0 {
                s.pull = 0.0;
            }
            s.shown = Some(open.clone());
        }
        s.part = approach(ctx, s.part, if s.open.is_some() { 1.0 } else { 0.0 });
        let Some(what) = s.shown.clone().filter(|_| s.part > 0.0) else { return };
        let c = look.colors;
        let whole = ctx.viewport_rect();
        let area = |id: &'static str| egui::Area::new(Id::new(id)).order(egui::Order::Foreground).constrain(false);
        let shade = area("sheet shade").fixed_pos(whole.min).show(ctx, |ui| {
            ui.set_clip_rect(whole);
            let (rect, response) = ui.allocate_exact_size(whole.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, egui::Color32::from_black_alpha((110.0 * s.part) as u8));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close menu"));
            response.clicked()
        });
        // Its height is known from the last frame, and at first it is under the screen.
        let id = Id::new("sheet height");
        let known = ctx.data(|d| d.get_temp::<f32>(id));
        let most = screen.height() * 0.86;
        let high = known.unwrap_or(most).min(most);
        let below = whole.bottom() - screen.bottom();
        let wide = screen.width().min(560.0);
        let top = screen.bottom() - high * s.part + s.pull + below * (1.0 - s.part);
        let count = actions.len();
        let mut stay = false;
        let mut done = shade.inner;
        let shown = area("sheet").fixed_pos(pos2(screen.center().x - wide / 2.0, top)).show(ctx, |ui| {
            ui.set_clip_rect(whole);
            let page = Rect::from_min_max(pos2(screen.center().x - wide / 2.0, top), pos2(screen.center().x + wide / 2.0, whole.bottom() + 20.0));
            ui.painter().rect_filled(page, egui::CornerRadius { nw: 18, ne: 18, sw: 0, se: 0 }, c.window);
            ui.set_width(wide);
            // Otherwise it stays as low as it was in the last frame.
            ui.set_max_height(most);
            let (handle, _) = ui.allocate_exact_size(vec2(wide, 26.0), Sense::hover());
            // The title belongs to it, which is easier to get hold of.
            let hold = Rect::from_min_size(handle.min, vec2(wide, 62.0));
            let grip = ui.interact(hold, ui.id().with("grip"), Sense::drag());
            ui.painter().rect_filled(Rect::from_center_size(handle.center(), vec2(38.0, 4.5)), 2.5, c.line.lerp_to_gamma(c.dim, 0.5));
            touch::direct(ui, hold);
            s.pull = (s.pull + grip.drag_delta().y).max(0.0);
            if grip.drag_stopped() {
                done |= s.pull > 70.0;
            } else if !grip.dragged() && s.open.is_some() && s.pull > 0.0 {
                s.pull = approach(ctx, s.pull / 100.0, 0.0) * 100.0;
            }
            let inside = egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 2, bottom: 6 }).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(most - 40.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match &what {
                        Sheet::Note => note(ui, w, actions),
                        Sheet::Tabs => stay = tabs(ui, w, actions),
                        Sheet::File { path, folder } => file(ui, path, *folder, actions),
                        Sheet::Tag(name) => tag(ui, name, actions),
                    }
                }).content_size.y
            });
            26.0 + inside.inner.min(most - 40.0) + 8.0
        });
        if known != Some(shown.inner) {
            ctx.data_mut(|d| d.insert_temp(id, shown.inner));
            ctx.request_repaint();
        }
        ctx.move_to_top(shade.response.layer_id);
        ctx.move_to_top(shown.response.layer_id);
        if done || actions.len() > count && !stay {
            s.open = None;
        }
        if actions[count..].iter().any(|a| matches!(a, Action::NewIn(_))) {
            phone.drawer = None;
        }
    }
}
