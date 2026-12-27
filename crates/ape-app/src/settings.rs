//! What the user can change. Kept in `~/.config/ape/settings.json`.

use crate::obsidian::Obsidian;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    #[default]
    Dark,
    Light,
}

/// What notes are written with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Font {
    #[default]
    OpenSans,
    Inter,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
/// What has no value is as the vault says, which can be set in Obsidian.
pub struct Settings {
    pub theme: Theme,
    /// The ids of the themes for a light and a dark window.
    pub light: String,
    pub dark: String,
    /// Give headings the colors of the theme.
    pub colorful: bool,
    pub font: Font,
    pub text_size: f32,
    pub line_width: f32,
    /// How far a wheel or touchpad scrolls, compared to the usual.
    pub scroll_speed: f32,
    /// Hide Markdown punctuation except on the line being edited.
    pub live_preview: Option<bool>,
    pub open_in_reading_view: Option<bool>,
    /// Show the name of a note above its text.
    pub title: Option<bool>,
    /// Six hexadecimal digits.
    pub accent: Option<String>,
    /// Load pictures that are not in the vault. Their sites can see when.
    pub web_pictures: bool,
    /// Vim's keys in the editor.
    pub vim: Option<bool>,
    pub line_numbers: Option<bool>,
    /// Command ids and their keys, where they differ from the usual ones. Empty means none.
    pub hotkeys: BTreeMap<String, String>,
    /// By the path of the vault.
    pub plugins: BTreeMap<PathBuf, Plugins>,
    /// What the open vault says.
    #[serde(skip)]
    pub vault: Obsidian,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
/// What is chosen for one vault. The name is from when it had Obsidian's plugins, too.
pub struct Plugins {
    /// Ape add-ons that are on, with what they were allowed to do when turned on.
    pub addons: BTreeMap<String, Vec<String>>,
    /// Minutes between automatic syncs with Git. 0 means only when asked.
    pub sync_minutes: u32,
}

/// What was open in a vault, to continue there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<OpenTab>,
    pub active: usize,
    /// The note shown next to the active one.
    pub second: Option<String>,
    pub left: bool,
    pub right: bool,
    /// Files looked at, the latest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
    /// Other sets of open notes, by the name they were saved under.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub saved: BTreeMap<String, Session>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenTab {
    pub path: String,
    pub reading: bool,
    /// Which headings are folded, counted from the first in the note.
    pub folds: Vec<usize>,
}

impl Default for Session {
    fn default() -> Session {
        Session { tabs: Vec::new(), active: 0, second: None, left: true, right: true, recent: Vec::new(), saved: BTreeMap::new() }
    }
}

/// Every vault's session, in a file next to the settings. Not worth an error if it is damaged.
pub fn sessions(settings: &Path) -> BTreeMap<PathBuf, Session> {
    fs::read(settings.with_file_name("sessions.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_session(settings: &Path, vault: &Path, session: &Session) -> io::Result<()> {
    let mut all = sessions(settings);
    all.insert(vault.to_owned(), session.clone());
    write(&settings.with_file_name("sessions.json"), &serde_json::to_vec_pretty(&all)?)
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            theme: Theme::default(),
            light: crate::theme::LIGHT.id.into(),
            dark: crate::theme::DARK.id.into(),
            colorful: false,
            font: Font::default(),
            text_size: 15.5,
            line_width: 750.0,
            scroll_speed: 1.0,
            live_preview: None,
            open_in_reading_view: None,
            title: None,
            accent: None,
            web_pictures: true,
            vim: None,
            line_numbers: None,
            hotkeys: BTreeMap::new(),
            plugins: BTreeMap::new(),
            vault: Obsidian::default(),
        }
    }
}

impl Settings {
    pub fn live(&self) -> bool {
        self.live_preview.unwrap_or(self.vault.live)
    }

    pub fn reading(&self) -> bool {
        self.open_in_reading_view.unwrap_or(self.vault.reading)
    }

    pub fn title(&self) -> bool {
        self.title.unwrap_or(self.vault.title)
    }

    pub fn vim(&self) -> bool {
        self.vim.unwrap_or(self.vault.vim)
    }

    pub fn line_numbers(&self) -> bool {
        self.line_numbers.unwrap_or(self.vault.line_numbers)
    }

    pub fn accent(&self) -> Option<&str> {
        self.accent.as_deref().or(self.vault.accent.as_deref()).filter(|a| !a.is_empty())
    }

    /// A missing file means the usual settings. A damaged one is an error, so that it is not
    /// silently replaced.
    pub fn load(file: &Path) -> io::Result<Settings> {
        let mut s: Settings = match fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e),
        };
        s.text_size = if s.text_size.is_finite() { s.text_size.clamp(9.0, 40.0) } else { 15.5 };
        s.line_width = if s.line_width.is_finite() { s.line_width.clamp(300.0, 4000.0) } else { 750.0 };
        Ok(s)
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        write(file, &serde_json::to_vec_pretty(self)?)
    }
}

/// Replaces a small file in one step, so that a crash cannot leave half of it.
pub fn write(file: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let mut temporary = file.as_os_str().to_owned();
    temporary.push(".ape-new");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, file)
}

pub fn folder() -> Option<PathBuf> {
    base("XDG_CONFIG_HOME", ".config")
}

/// For what is worth keeping, but not a setting.
pub fn data_folder() -> Option<PathBuf> {
    base("XDG_DATA_HOME", ".local/share")
}

/// Takes over what was kept while the app was called Vellum.
pub fn move_old_folders() {
    for new in [folder(), data_folder()].into_iter().flatten() {
        if let Err(e) = take_over(&new.with_file_name("vellum"), &new) {
            eprintln!("ape: could not take over {}: {e}", new.with_file_name("vellum").display());
        }
    }
}

/// Changes the paths of vaults in all that is kept, after their folder was moved. iPhones do that
/// with every update of an app.
pub fn vaults_moved(old: &Path, new: &Path) -> io::Result<()> {
    if let (Some(settings), Some(data)) = (folder(), data_folder()) { change_paths(&settings, &data, old, new) } else { Ok(()) }
}

fn change_paths(settings: &Path, data: &Path, old: &Path, new: &Path) -> io::Result<()> {
    let (Some(from), Some(to)) = (old.to_str(), new.to_str()) else { return Ok(()) };
    if from == to || !settings.is_dir() {
        return Ok(());
    }
    // As they are in JSON, and not in the middle of a name.
    let quoted = |s: &str| serde_json::to_string(s).map(|s| s[1..s.len() - 1].to_owned()).map_err(io::Error::other);
    let (from_json, to_json) = (quoted(from)?, quoted(to)?);
    let mut vaults = std::collections::BTreeSet::new();
    for file in fs::read_dir(settings)?.flatten().map(|f| f.path()).filter(|f| f.is_file()) {
        let Ok(text) = fs::read_to_string(&file) else { continue };
        let changed = if file.extension().is_some_and(|e| e == "json") {
            for (at, _) in text.match_indices(&format!("\"{from_json}")) {
                let end = text[at + 1..].find('"').map_or(text.len(), |e| at + 1 + e);
                if let Ok(path) = serde_json::from_str::<String>(&format!("\"{}\"", &text[at + 1..end])) {
                    vaults.insert(path);
                }
            }
            text.replace(&format!("\"{from_json}/"), &format!("\"{to_json}/")).replace(&format!("\"{from_json}\""), &format!("\"{to_json}\""))
        } else {
            match Path::new(&text).strip_prefix(old) {
                Ok(rest) => new.join(rest).to_string_lossy().into_owned(),
                Err(_) => continue,
            }
        };
        if changed != text {
            // It can hold the keys of a bucket, so who may read it must stay the same.
            let who = fs::metadata(&file)?.permissions();
            let mut temporary = file.clone().into_os_string();
            temporary.push(".ape-new");
            let _ = fs::remove_file(&temporary);
            let mut out = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
            out.write_all(changed.as_bytes())?;
            out.set_permissions(who)?;
            fs::rename(&temporary, &file)?;
        }
    }
    // These are called after the path of their vault.
    for vault in vaults {
        let Ok(rest) = Path::new(&vault).strip_prefix(old) else { continue };
        let now = if rest.as_os_str().is_empty() { new.to_owned() } else { new.join(rest) };
        for kind in ["versions", "sync"] {
            let (was, is) = (data.join(kind).join(ape_core::vault_id(Path::new(&vault))), data.join(kind).join(ape_core::vault_id(&now)));
            if was.is_dir() && !is.exists() {
                fs::rename(was, is)?;
            }
        }
    }
    Ok(())
}

fn take_over(old: &Path, new: &Path) -> io::Result<()> {
    if old.is_dir() && !new.exists() { fs::rename(old, new) } else { Ok(()) }
}

fn base(variable: &str, usual: &str) -> Option<PathBuf> {
    let base = env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(usual)))?;
    Some(base.join("ape"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_folders_are_taken_over_once() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("vellum"), d.path().join("ape"));
        take_over(&old, &new).unwrap();
        assert!(!new.exists());
        fs::create_dir(&old).unwrap();
        fs::write(old.join("a"), "1").unwrap();
        take_over(&old, &new).unwrap();
        assert_eq!(fs::read_to_string(new.join("a")).unwrap(), "1");
        // What is there already is kept.
        fs::create_dir(&old).unwrap();
        take_over(&old, &new).unwrap();
        assert!(old.exists() && new.join("a").exists());
    }

    #[test]
    fn vaults_can_move() {
        let d = tempfile::tempdir().unwrap();
        let (settings, data) = (d.path().join("config"), d.path().join("data"));
        fs::create_dir_all(&settings).unwrap();
        let (old, new) = (Path::new("/var/A \u{fc}/Documents"), Path::new("/var/B/Documents"));
        let text = |home: &Path| format!(r#"{{"{0}/Notes":{{"tabs":["a.md"]}},"/other/Notes":1,"x":"in {0}/Notes","{0} 2":2}}"#, home.display());
        fs::write(settings.join("buckets.json"), text(old)).unwrap();
        fs::write(settings.join("last-vault"), old.join("Notes").to_str().unwrap()).unwrap();
        fs::write(settings.join("damaged.json"), "{").unwrap();
        let sync = |home: &Path| data.join("sync").join(ape_core::vault_id(&home.join("Notes")));
        fs::create_dir_all(sync(old)).unwrap();
        fs::write(sync(old).join("known"), "1").unwrap();
        change_paths(&settings, &data, old, new).unwrap();
        // Only whole paths, not what was written about them.
        let want = text(old).replacen(&format!("{}/Notes", old.display()), "/var/B/Documents/Notes", 1);
        assert_eq!(fs::read_to_string(settings.join("buckets.json")).unwrap(), want);
        assert_eq!(fs::read_to_string(settings.join("last-vault")).unwrap(), "/var/B/Documents/Notes");
        assert_eq!(fs::read_to_string(sync(new).join("known")).unwrap(), "1");
        assert!(!sync(old).exists());
    }

    #[test]
    fn survives_missing_partial_and_damaged_files() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a/settings.json");
        assert_eq!(Settings::load(&file).unwrap(), Settings::default());
        let mut s = Settings { theme: Theme::Light, ..Default::default() };
        s.hotkeys.insert("graph".into(), "Alt+G".into());
        s.save(&file).unwrap();
        assert_eq!(Settings::load(&file).unwrap(), s);
        fs::write(&file, r#"{"text_size": 900, "unknown": 1}"#).unwrap();
        assert_eq!(Settings::load(&file).unwrap(), Settings { text_size: 40.0, ..Default::default() });
        fs::write(&file, "{").unwrap();
        assert!(Settings::load(&file).is_err());
    }
}
