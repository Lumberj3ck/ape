//! Where the notes of days go. The vault says it in files that Obsidian shares, but these do not
//! come along with every kind of sync, so without them it is worked out from the notes and asked.

use crate::kit;
use crate::workspace::Workspace;
use ape_core::dates;
use eframe::egui::{self, Ui};
use jiff::civil::Date;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DAILY: &str = "daily-notes.json";
const TEMPLATES: &str = "templates.json";
/// How names of days are commonly written.
const FORMATS: [&str; 9] = ["YYYY-MM-DD", "YYYYMMDD", "YYYY.MM.DD", "YYYY_MM_DD", "YYYY MM DD", "DD-MM-YYYY", "DD.MM.YYYY", "MM-DD-YYYY", "YY-MM-DD"];
/// And the folders that they are in.
const FOLDERS: [&str; 9] = ["YYYY", "MM", "YYYY-MM", "MM-MMMM", "MM MMMM", "MM-MMM", "MMMM", "MMMM YYYY", "[W]WW"];

/// What the vault says, as it is written there. Empty is what is usual.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Daily {
    pub folder: String,
    pub format: String,
    pub template: String,
    /// The folder with templates.
    pub templates: String,
}

/// The day at the start of a name, and what comes after it.
fn read<'a>(name: &'a str, format: &str) -> Option<(Date, &'a str)> {
    let (mut year, mut month, mut day) = (0, 0, 0);
    let (mut name, mut format) = (name, format);
    while let Some(c) = format.chars().next() {
        let token = ["YYYY", "YY", "MM", "DD"].into_iter().find(|t| format.starts_with(t));
        let Some(token) = token else {
            name = name.strip_prefix(c)?;
            format = &format[c.len_utf8()..];
            continue;
        };
        let digits = name.get(..token.len()).filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
        let n: i16 = digits.parse().ok()?;
        match token {
            "YYYY" => year = n,
            "YY" => year = 2000 + n,
            "MM" => month = n as i8,
            _ => day = n as i8,
        }
        name = &name[token.len()..];
        format = &format[token.len()..];
    }
    let day = Date::new(year, month, day).ok().filter(|d| (1900..2200).contains(&d.year()))?;
    Some((day, name))
}

/// The folder and format that a note was named by, if it is one of a day. There can be two, as
/// nobody knows which number of `03-04-2026` is the month.
fn named_by(path: &str) -> Vec<(String, String)> {
    let path = path.strip_suffix(".md").unwrap_or(path);
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if !name.contains(|c: char| c.is_ascii_digit()) {
        return Vec::new();
    }
    let mut all = Vec::new();
    for format in FORMATS {
        let Some((day, rest)) = read(name, format) else { continue };
        let Ok(day) = day.to_zoned_datetime(jiff::tz::TimeZone::UTC) else { continue };
        let Some(end) = ["", " dddd", " ddd", "-dddd", "-ddd", ", dddd"].into_iter().find(|e| dates::format(&day, e) == rest) else { continue };
        let (mut folder, mut format) = (folder, format!("{format}{end}"));
        while !folder.is_empty() {
            let (above, last) = folder.rsplit_once('/').unwrap_or(("", folder));
            let Some(f) = FOLDERS.into_iter().find(|f| dates::format(&day, f) == last) else { break };
            (folder, format) = (above, format!("{f}/{format}"));
        }
        all.push((folder.to_owned(), format));
    }
    all
}

/// What the notes look like, if that is something else than what is usual.
fn guess<'a>(notes: impl Iterator<Item = &'a str>, templates: &str) -> Option<Daily> {
    let mut named: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut found: Vec<&str> = Vec::new();
    for path in notes {
        for by in named_by(path) {
            *named.entry(by).or_default() += 1;
        }
        let lower = path.to_lowercase();
        let (folder, name) = lower.rsplit_once('/').unwrap_or(("", &lower));
        let kept = if templates.is_empty() { folder.contains("template") } else { path.strip_prefix(templates).is_some_and(|p| p.starts_with('/')) };
        if (kept || name.contains("template")) && ["daily", "day", "journal", "diary", "today"].iter().any(|w| name.contains(w)) && !["birthday", "holiday"].iter().any(|w| name.contains(w)) {
            found.push(path);
        }
    }
    // One such name can be anything. Of as many, the format that is more common, which is earlier.
    let place = |format: &str| FORMATS.iter().position(|f| format.contains(f));
    let most = named.into_iter().filter(|(_, n)| *n > 1).max_by(|(a, n), (b, m)| n.cmp(m).then_with(|| place(&b.1).cmp(&place(&a.1))));
    let (folder, format) = most.map(|m| m.0).unwrap_or_default();
    // “Daily note” before “Weekday plan”.
    found.sort_by_key(|p| (!p.to_lowercase().contains("daily"), p.len(), *p));
    let template = found.first().map(|p| p.strip_suffix(".md").unwrap_or(p).to_owned()).unwrap_or_default();
    let format = if format == FORMATS[0] { String::new() } else { format };
    let daily = Daily { folder, format, template, templates: templates.to_owned() };
    (daily != Daily { templates: templates.to_owned(), ..Default::default() }).then_some(daily)
}

impl Workspace {
    pub fn daily(&self) -> std::io::Result<Daily> {
        let (daily, templates) = (self.vault_settings(DAILY)?, self.vault_settings(TEMPLATES)?);
        let get = |from: &Value, name: &str| from[name].as_str().unwrap_or_default().to_owned();
        Ok(Daily { folder: get(&daily, "folder"), format: get(&daily, "format"), template: get(&daily, "template"), templates: get(&templates, "folder") })
    }

    /// Whether the vault has settings for daily notes, even if they are what is usual.
    pub fn has_daily(&self) -> bool {
        self.root.join(".obsidian").join(DAILY).exists()
    }

    /// What to suggest to a vault that says nothing.
    pub fn daily_guess(&self) -> Option<Daily> {
        if self.has_daily() {
            return None;
        }
        let templates = self.daily().map(|d| d.templates).unwrap_or_default();
        guess(self.index.entries.iter().filter(|e| e.note.is_some()).map(|e| e.path.as_str()), templates.trim_matches('/'))
    }

    /// Writes them where Obsidian does, next to what else is there.
    pub fn set_daily(&mut self, new: &Daily) -> bool {
        let result = self.daily().and_then(|old| {
            let change = |file: &str, always: bool, values: &[(&str, &str, &str)]| {
                if !always && values.iter().all(|(_, old, new)| old == new) {
                    return Ok(());
                }
                let mut all = self.vault_settings(file)?;
                if !all.is_object() {
                    all = json!({});
                }
                for (name, old, new) in values {
                    if old != new {
                        all[*name] = json!(new);
                    }
                }
                crate::settings::write(&self.root.join(".obsidian").join(file), &serde_json::to_vec_pretty(&all)?)
            };
            // Also if it is all as usual, so that nobody has to ask again.
            change(DAILY, !self.has_daily(), &[("folder", &old.folder, &new.folder), ("format", &old.format, &new.format), ("template", &old.template, &new.template)])?;
            change(TEMPLATES, false, &[("folder", &old.templates, &new.templates)])
        });
        if let Err(e) = &result {
            self.error = Some(format!("Could not change the daily note settings: {e}"));
        }
        result.is_ok()
    }
}

/// A field for something in the vault, with what fits below it while it is used.
fn field(ui: &mut Ui, name: &str, about: &str, hint: &str, text: &mut String, all: &dyn Fn() -> Vec<String>) {
    let c = kit::colors(ui);
    let phone = kit::phone(ui);
    ui.add_space(if phone { 12.0 } else { 9.0 });
    let label = ui.label(egui::RichText::new(name).size(if phone { 15.0 } else { 14.0 }).color(c.text));
    if !about.is_empty() {
        ui.add_space(3.0);
        ui.add(egui::Label::new(egui::RichText::new(about).size(if phone { 13.0 } else { 12.0 }).color(c.dim)).wrap());
    }
    ui.add_space(5.0);
    let id = ui.id().with(name);
    let edit = ui.add(egui::TextEdit::singleline(text).id(id).hint_text(hint).desired_width(f32::INFINITY).margin(crate::ui::FIELD)).labelled_by(label.id);
    // The field is left before the click on something below it ends.
    let (now, down) = ui.input(|i| (i.time, i.pointer.any_down()));
    let last: Option<f64> = ui.data(|d| d.get_temp(id));
    let used = edit.has_focus() || last.is_some_and(|l| now - l < 0.3 || down);
    if edit.has_focus() || (used && down) {
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    if used {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        let typed = text.trim_matches('/').to_lowercase();
        let fits: Vec<String> = all().into_iter().filter(|p| p.to_lowercase().contains(&typed) && p != text).take(4).collect();
        for path in fits {
            if (kit::Row { title: &path, ..Default::default() }).show(ui).clicked() {
                *text = path;
                ui.data_mut(|d| d.remove_temp::<f64>(id));
            }
        }
    }
    if edit.has_focus() {
        // With what is suggested, if there is room for it.
        let all = egui::Rect::from_min_max(edit.rect.min, egui::pos2(edit.rect.right(), ui.cursor().top().max(edit.rect.bottom())));
        crate::ui::keep_in_sight(ui, id, all);
    }
    ui.add_space(if phone { 6.0 } else { 4.0 });
}

/// The settings, both in their page and when they are asked for.
pub fn fields(ui: &mut Ui, w: &Workspace, new: &mut Daily, templates: bool) {
    let notes = || w.index.entries.iter().filter(|e| e.note.is_some()).map(|e| e.path.as_str());
    let folders = || {
        let mut all: Vec<String> = notes().filter_map(|p| p.rsplit_once('/')).flat_map(|(f, _)| f.match_indices('/').map(|(i, _)| f[..i].to_owned()).chain([f.to_owned()]).collect::<Vec<_>>()).collect();
        all.sort_by_key(|f| (f.matches('/').count(), f.to_lowercase()));
        all.dedup();
        all
    };
    let kept = new.templates.trim_matches('/').to_lowercase();
    let kept = if kept.is_empty() { "template".to_owned() } else { kept };
    let empty = new.template.trim().is_empty();
    let bare = || {
        // All of them only once something is typed.
        let mut all: Vec<String> = notes().filter(|p| !empty || p.to_lowercase().contains(&kept)).map(|p| p.strip_suffix(".md").unwrap_or(p).to_owned()).collect();
        all.sort_by_key(|p| (!p.to_lowercase().contains(&kept), p.to_lowercase()));
        all
    };
    field(ui, "Folder of daily notes", "", "The top of the vault", &mut new.folder, &folders);
    field(ui, "Name of daily notes", "YYYY, MM and DD stand for the date, and a / makes folders.", "YYYY-MM-DD", &mut new.format, &Vec::new);
    field(ui, "Template for daily notes", "What a new one starts with.", "None", &mut new.template, &bare);
    if templates {
        field(ui, "Folder of templates", "For the command “Insert template”.", "Templates", &mut new.templates, &folders);
    }
    let c = kit::colors(ui);
    ui.add_space(6.0);
    let template = new.template.trim();
    let there = |p: &str| w.index.find(p).is_some() || w.index.find(&format!("{p}.md")).is_some();
    if !template.is_empty() && !w.is_loading() && !there(template) {
        ui.colored_label(ui.visuals().warn_fg_color, format!("There is no note “{template}” in this vault"));
    }
    let today = crate::workspace::DailyNames::new(new).path(&jiff::ZonedDateTime::now());
    ui.add(egui::Label::new(egui::RichText::new(format!("Today's note is {today}")).size(13.0).color(c.muted)).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(notes: &[&str]) -> Option<(String, String, String)> {
        guess(notes.iter().copied(), "").map(|d| (d.folder, d.format, d.template))
    }

    #[test]
    fn notes_say_where_days_go() {
        let is = |f: &str, n: &str, t: &str| Some((f.to_owned(), n.to_owned(), t.to_owned()));
        // One was already made in the wrong place.
        assert_eq!(found(&["2026-12-27.md", "Daily/2026-12-24.md", "Daily/2026-12-25.md", "Templates/Daily note.md", "Templates/Meeting.md"]), is("Daily", "", "Templates/Daily note"));
        assert_eq!(found(&["J/2026/12-December/2026-12-24 Thursday.md", "J/2026/11-November/2026-11-02 Monday.md"]), is("J", "YYYY/MM-MMMM/YYYY-MM-DD dddd", ""));
        assert_eq!(found(&["Log/24.12.2026.md", "Log/25.12.2026.md", "Log/x.md"]), is("Log", "DD.MM.YYYY", ""));
        assert_eq!(found(&["D/03-04-2026.md", "D/13-04-2026.md"]), is("D", "DD-MM-YYYY", ""));
        assert_eq!(found(&["D/03-04-2026.md", "D/04-13-2026.md"]), is("D", "MM-DD-YYYY", ""));
    }

    #[test]
    fn nothing_special_is_not_asked() {
        assert_eq!(found(&[]), None);
        assert_eq!(found(&["2026-12-24.md", "2026-12-25.md", "Plan.md"]), None);
        assert_eq!(found(&["Meetings/2026-12-24.md", "Trips/2026-13-45.md", "Birthday template.md", "Projects/Day trip.md"]), None);
    }
}
