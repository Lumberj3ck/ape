//! Which bucket each vault is synced with, and the page that sets this up.

use crate::theme::bold;
use crate::{icon, kit};
use eframe::egui::{self, Color32, Rect, RichText, Sense, TextEdit, Ui, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::{fs, mem};
use vellum_sync::{Config, Report};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    #[serde(flatten)]
    pub config: Config,
    /// Sync only when asked.
    pub by_hand: bool,
}

/// The places of all vaults, in a file next to the settings that only this user can read.
fn all(settings: &Path) -> io::Result<BTreeMap<PathBuf, Place>> {
    match fs::read(settings.with_file_name("buckets.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e),
    }
}

pub fn load(settings: &Path, vault: &Path) -> io::Result<Option<Place>> {
    Ok(all(settings)?.remove(vault))
}

pub fn save(settings: &Path, vault: &Path, place: Option<&Place>) -> io::Result<()> {
    // A damaged file is an error here too, since it may hold the only copy of a password.
    let mut all = all(settings)?;
    match place {
        Some(p) => _ = all.insert(vault.to_owned(), p.clone()),
        None => _ = all.remove(vault),
    }
    let (file, new) = (settings.with_file_name("buckets.json"), settings.with_file_name("buckets.json.vellum-new"));
    fs::create_dir_all(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let _ = fs::remove_file(&new);
    let mut out = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    out.write_all(&serde_json::to_vec_pretty(&all)?)?;
    out.sync_all()?;
    fs::rename(new, file)
}

/// What a sync did, in one sentence.
pub fn text(r: &Report) -> String {
    let files = |n: usize| if n == 1 { "1 file".to_owned() } else { format!("{n} files") };
    let mut parts = Vec::new();
    for (n, what) in [(r.received, "received"), (r.sent, "sent"), (r.deleted_here, "moved to the trash here"), (r.deleted_there, "deleted on the other devices")] {
        if n > 0 {
            parts.push(format!("{} {what}", files(n)));
        }
    }
    let mut text = if parts.is_empty() { "Everything is in sync".to_owned() } else { format!("Synced: {}", parts.join(", ")) };
    if !r.merged.is_empty() {
        text += &format!(". Merged changes from two devices in: {}", r.merged.join(", "));
    }
    if !r.copies.is_empty() {
        text += &format!(". Changed on two devices, so the other version is in: {}", r.copies.join(", "));
    }
    if !r.skipped.is_empty() {
        text += &format!(". Left out, because they are larger than 200 MB: {}", r.skipped.join(", "));
    }
    text
}

/// What is being typed on the page.
#[derive(Default)]
pub struct Form {
    place: Place,
    link: String,
    code: bool,
    note: String,
    /// Whether a link said that a password is needed.
    sealed: bool,
}

pub enum Chosen {
    Save(Place),
    Forget,
}

impl Form {
    pub fn new(place: Option<&Place>, vault: &Path) -> Form {
        // The plugin Remotely Save uses the vault's name as well.
        let folder = vault.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let place = place.cloned().unwrap_or_else(|| Place { config: Config { folder, ..Default::default() }, ..Default::default() });
        Form { place, ..Default::default() }
    }

    #[cfg(test)]
    pub fn show_code(&mut self) {
        self.code = true;
    }

    /// Takes over what a link from another device says.
    pub fn read_link(&mut self, link: &str) -> bool {
        let Some((config, sealed)) = Config::from_link(link) else { return false };
        self.place.config = Config { password: mem::take(&mut self.place.config.password), ..config };
        self.sealed = sealed;
        self.note = if sealed { "Now enter the encryption password of the other device, then sync.".into() } else { "Everything is filled in.".into() };
        self.link.clear();
        true
    }

    pub fn show(&mut self, ui: &mut Ui, saved: Option<&Place>, last: Option<&Result<String, String>>, running: Option<String>) -> Option<Chosen> {
        let c = kit::colors(ui);
        let mut chosen = None;
        let about = "Works with Cloudflare R2, Amazon S3, Backblaze B2 and every other S3-compatible bucket. Notes are encrypted on this device before they are sent. A bucket that the plugins Remotely Save or Self-hosted LiveSync already use works too, also together with them.";
        ui.add(egui::Label::new(RichText::new(about).size(12.0).color(c.dim)).wrap());
        ui.add_space(8.0);
        if saved.is_none() {
            let changed = kit::wide_setting(ui, "Link from another device", "Fills in everything but the password.", |ui| field(ui, &mut self.link, "vellum://sync#…", false, "Link from another device")).changed();
            if changed && !self.link.trim().is_empty() && !self.read_link(&self.link.clone()) {
                self.note = "That is not a whole link.".into();
            }
        }
        if !self.note.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(&self.note).color(c.accent));
        }
        let config = &mut self.place.config;
        let sealed = self.sealed;
        let entered = std::cell::Cell::new(false);
        let password = |ui: &mut Ui, config: &mut Config| {
            let about = if config.password.is_empty() { if sealed { "The one that the other device uses." } else { "Without one, the server can read your notes. For LiveSync, its end-to-end encryption passphrase." } } else { "The same on every device. Nobody can get your notes back from the bucket if it is lost." };
            let hint = if sealed { "" } else { "not encrypted" };
            let field = kit::wide_setting(ui, "Encryption password", about, |ui| field(ui, &mut config.password, hint, true, "Encryption password"));
            entered.set(field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        };
        // The only thing that is left to do after a link.
        if self.sealed {
            password(ui, config);
        }
        kit::wide_setting(ui, "Server address", "For R2, the “S3 API” address in the settings of the bucket.", |ui| field(ui, &mut config.endpoint, "https://….r2.cloudflarestorage.com", false, "Server address"));
        kit::wide_setting(ui, "Bucket", "", |ui| field(ui, &mut config.bucket, "notes", false, "Bucket"));
        kit::wide_setting(ui, "Folder in the bucket", "The same on every device. Its name is not encrypted. For LiveSync, its bucket prefix, which is mostly empty.", |ui| field(ui, &mut config.folder, "", false, "Folder in the bucket"));
        kit::wide_setting(ui, "Region", "Only if the address does not say it.", |ui| field(ui, &mut config.region, "automatic", false, "Region"));
        kit::wide_setting(ui, "Access key", "", |ui| field(ui, &mut config.key, "", false, "Access key"));
        kit::wide_setting(ui, "Secret access key", "", |ui| field(ui, &mut config.secret, "", true, "Secret access key"));
        if !self.sealed {
            password(ui, config);
        }
        let mut automatic = !self.place.by_hand;
        if kit::setting(ui, "Sync by itself", "On start, soon after changes, and every few minutes.", |ui| kit::toggle(ui, &mut automatic, "Sync by itself")).changed() {
            self.place.by_hand = !automatic;
        }
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            // Without the password, it would send notes that the other devices cannot read, but others can.
            let ready = self.place.config.is_complete() && running.is_none() && !(self.sealed && self.place.config.password.is_empty());
            let name = if saved == Some(&self.place) { "Sync now" } else { "Save and sync" };
            if ui.add_enabled_ui(ready, |ui| kit::primary(ui, name)).inner.clicked() || ready && sealed && entered.get() {
                chosen = Some(Chosen::Save(self.place.clone()));
            }
            if saved.is_some() {
                if ui.button(if self.code { "Hide code" } else { "Set up another device" }).clicked() {
                    self.code = !self.code;
                }
                if ui.button("Stop syncing here").on_hover_text("The files stay, here and in the bucket").clicked() {
                    chosen = Some(Chosen::Forget);
                }
            }
        });
        ui.add_space(8.0);
        match (running, last) {
            (Some(text), _) => _ = ui.label(RichText::new(text).color(c.muted)),
            (_, Some(Ok(text))) if saved.is_some() => _ = ui.label(RichText::new(text).color(c.muted)),
            (_, Some(Err(e))) => {
                ui.horizontal_top(|ui| {
                    let color = ui.visuals().warn_fg_color;
                    ui.label(RichText::new(icon::TRIANGLE_ALERT).font(kit::icon_font(15.0)).color(color));
                    ui.add(egui::Label::new(RichText::new(e).color(color)).wrap());
                });
            }
            _ => {}
        }
        if let Some(place) = saved.filter(|_| self.code) {
            let link = place.config.link();
            ui.add_space(12.0);
            ui.label(RichText::new("Scan this with the phone").font(bold(14.0)).color(c.bright));
            ui.add(egui::Label::new(RichText::new("It opens Vellum there with everything filled in but the password. It contains the access key, so do not show it to others.").size(12.0).color(c.dim)).wrap());
            ui.add_space(8.0);
            code(ui, &link);
            ui.add_space(8.0);
            if ui.button("Copy as a link").clicked() {
                ui.ctx().copy_text(link);
            }
        }
        ui.add_space(16.0);
        chosen
    }
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, hidden: bool, name: &str) -> egui::Response {
    let width = if kit::phone(ui) { ui.available_width() } else { ui.available_width().min(280.0) };
    let response = ui.add(TextEdit::singleline(text).password(hidden).hint_text(hint).desired_width(width).margin(egui::Margin::symmetric(10, 7)));
    if hidden {
        crate::ui::secret(ui, &response);
    }
    if response.has_focus() {
        crate::ui::keep_in_sight(ui, response.id, response.rect);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
    response
}

/// A QR code, always dark on white, since some cameras need that.
fn code(ui: &mut Ui, text: &str) {
    let Ok(code) = qrcode::QrCode::new(text) else { return };
    let count = code.width();
    // With the empty edge that readers expect.
    let dot = (ui.available_width().min(300.0) / (count + 8) as f32).floor().max(2.0);
    let (rect, response) = ui.allocate_exact_size(vec2(dot, dot) * (count + 8) as f32, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Code to set up another device"));
    ui.painter().rect_filled(rect, 4.0, Color32::WHITE);
    for (i, color) in code.to_colors().into_iter().enumerate() {
        if color == qrcode::Color::Dark {
            let at = rect.min + vec2((i % count + 4) as f32, (i / count + 4) as f32) * dot;
            ui.painter().rect_filled(Rect::from_min_size(at, vec2(dot, dot)), 0.0, Color32::BLACK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn places_are_private_and_never_lost() {
        let d = tempfile::tempdir().unwrap();
        let settings = d.path().join("vellum/settings.json");
        let place = Place { config: Config { bucket: "b".into(), password: "p".into(), ..Default::default() }, by_hand: true };
        assert_eq!(load(&settings, Path::new("/a")).unwrap(), None);
        save(&settings, Path::new("/a"), Some(&place)).unwrap();
        save(&settings, Path::new("/b"), Some(&Place::default())).unwrap();
        save(&settings, Path::new("/b"), None).unwrap();
        assert_eq!((load(&settings, Path::new("/a")).unwrap(), load(&settings, Path::new("/b")).unwrap()), (Some(place.clone()), None));
        let file = settings.with_file_name("buckets.json");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        fs::write(&file, "{").unwrap();
        assert!(load(&settings, Path::new("/a")).is_err() && save(&settings, Path::new("/a"), Some(&place)).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{");
    }
}
