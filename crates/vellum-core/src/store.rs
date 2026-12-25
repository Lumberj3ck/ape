use crate::index::{is_markdown, mtime_ns};
use std::io::{self, Write};
use std::path::Path;
use std::{fmt, fs};

/// Identifies the version of a file that was read, to notice outside edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    mtime_ns: u64,
    size: u64,
}

impl Stamp {
    pub fn of(path: &Path) -> io::Result<Stamp> {
        let meta = fs::metadata(path)?;
        Ok(Stamp { mtime_ns: mtime_ns(&meta), size: meta.len() })
    }
}

#[derive(Debug)]
pub enum SaveError {
    /// The file is no longer the version that was loaded. Nothing was written.
    ChangedOnDisk,
    Io(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SaveError::ChangedOnDisk => f.write_str("the file changed on disk"),
            SaveError::Io(e) => e.fmt(f),
        }
    }
}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        SaveError::Io(e)
    }
}

/// Fails on text that is not UTF-8, because saving it back would corrupt it.
pub fn load(path: &Path) -> io::Result<(String, Stamp)> {
    let stamp = Stamp::of(path)?;
    Ok((fs::read_to_string(path)?, stamp))
}

/// Replaces the file atomically, so a crash leaves either the old or the new text.
/// With `expected`, refuses if the file was changed or removed since.
pub fn save(path: &Path, text: &str, expected: Option<Stamp>) -> Result<Stamp, SaveError> {
    if let Some(expected) = expected
        && Stamp::of(path).ok() != Some(expected)
    {
        return Err(SaveError::ChangedOnDisk);
    }
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput).map_err(io::Error::from)?;
    let tmp = path.with_file_name(format!(".{}.{}.vellum", name.to_string_lossy(), std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        if let Ok(meta) = fs::metadata(path) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Stamp::of(path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

/// Refuses names that other programs or systems cannot handle.
pub(crate) fn check_name(name: &str) -> io::Result<()> {
    for part in name.split('/') {
        if part.trim().is_empty() || part.starts_with('.') || part.contains(['\\', ':', '*', '?', '"', '<', '>', '|', '\0']) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "that is not a valid name"));
        }
    }
    Ok(())
}

/// Refuses a folder that leads outside the vault, for example through a symlink. It need not
/// exist yet.
pub(crate) fn inside(root: &Path, folder: &Path) -> io::Result<()> {
    let existing = folder.ancestors().find(|p| p.exists()).ok_or(io::ErrorKind::NotFound)?;
    if existing.canonicalize()?.starts_with(root.canonicalize()?) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "that folder is outside the vault"))
    }
}

/// Creates an empty note or canvas and returns its path within the vault. Never replaces a file
/// or writes outside `root`.
pub fn create(root: &Path, name: &str) -> io::Result<String> {
    let name = name.trim().trim_matches('/');
    check_name(name)?;
    let name = if is_markdown(name) || name.ends_with(".canvas") || name.ends_with(".base") { name.to_owned() } else { format!("{name}.md") };
    let path = root.join(&name);
    let folder = path.parent().unwrap();
    inside(root, folder)?;
    fs::create_dir_all(folder)?;
    fs::File::create_new(&path)?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn save_round_trip_keeps_permissions_and_leaves_no_temp_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, "one").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        let (_, stamp) = load(&p).unwrap();
        let stamp = save(&p, "two é", Some(stamp)).unwrap();
        save(&p, "three", Some(stamp)).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "three");
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn outside_edits_and_deletes_are_not_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, "one").unwrap();
        let (_, stamp) = load(&p).unwrap();
        fs::write(&p, "edited elsewhere").unwrap();
        assert!(matches!(save(&p, "mine", Some(stamp)), Err(SaveError::ChangedOnDisk)));
        assert_eq!(fs::read_to_string(&p).unwrap(), "edited elsewhere");
        fs::remove_file(&p).unwrap();
        assert!(matches!(save(&p, "mine", Some(stamp)), Err(SaveError::ChangedOnDisk)));
        assert!(!p.exists());
        save(&p, "mine", None).unwrap();
    }

    #[test]
    fn create_stays_in_the_vault_and_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
        assert_eq!(create(d.path(), "a/New note").unwrap(), "a/New note.md");
        assert_eq!(create(d.path(), "v1.2").unwrap(), "v1.2.md");
        assert_eq!(create(d.path(), "a/New note").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        for bad in ["", "../x", "a/../../x", ".hidden", "a//b", "a:b", "link/x", "link/deep/x"] {
            assert!(create(d.path(), bad).is_err(), "{bad}");
        }
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn non_utf8_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, b"\xff\xfe").unwrap();
        assert!(load(&p).is_err());
    }
}
