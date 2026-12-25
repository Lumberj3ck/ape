//! File operations for plugins. Every path is relative to the vault and stays inside it.

use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use std::{fs, io};

pub struct Files {
    root: PathBuf,
}

fn denied(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}

impl Files {
    pub fn new(root: &Path) -> io::Result<Files> {
        Ok(Files { root: root.canonicalize()? })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The real location of a path in the vault, which need not exist yet.
    fn locate(&self, path: &str) -> io::Result<PathBuf> {
        let relative = Path::new(path.trim_start_matches('/'));
        if relative.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
            return Err(denied("the path leaves the vault"));
        }
        let full = self.root.join(relative);
        // The nearest part that exists must not lead outside through a symlink.
        // `symlink_metadata` also finds dangling links, which then fail to resolve.
        let existing = full.ancestors().find(|p| p.symlink_metadata().is_ok()).ok_or(io::ErrorKind::NotFound)?;
        if !existing.canonicalize()?.starts_with(&self.root) {
            return Err(denied("the path leaves the vault"));
        }
        Ok(full)
    }

    /// Like `locate`, but refuses the vault folder itself.
    fn locate_inside(&self, path: &str) -> io::Result<PathBuf> {
        let full = self.locate(path)?;
        if full.components().eq(self.root.components()) { Err(denied("that is the vault itself")) } else { Ok(full) }
    }

    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(self.locate(path)?)
    }

    pub fn write(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let full = self.locate_inside(path)?;
        // Writing to a link changes the file it points to, which `locate` has checked.
        let full = full.canonicalize().unwrap_or(full);
        let name = full.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
        let tmp = full.with_file_name(format!(".{name}.{:?}.vellum", std::thread::current().id()));
        let result = fs::write(&tmp, data).and_then(|()| {
            if let Ok(meta) = fs::metadata(&full) {
                fs::set_permissions(&tmp, meta.permissions())?;
            }
            fs::rename(&tmp, &full)
        });
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    pub fn mkdir(&self, path: &str) -> io::Result<()> {
        fs::create_dir_all(self.locate(path)?)
    }

    pub fn remove(&self, path: &str, recursive: bool) -> io::Result<()> {
        let full = self.locate_inside(path)?;
        if !full.symlink_metadata()?.is_dir() {
            fs::remove_file(full)
        } else if recursive {
            fs::remove_dir_all(full)
        } else {
            fs::remove_dir(full)
        }
    }

    /// `replace` overwrites a file, but never a folder.
    pub fn rename(&self, from: &str, to: &str, replace: bool) -> io::Result<()> {
        let (from, to) = (self.locate_inside(from)?, self.locate_inside(to)?);
        if to.symlink_metadata().is_ok_and(|m| m.is_dir() || !replace) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::create_dir_all(to.parent().unwrap())?;
        fs::rename(from, to)
    }

    pub fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        fs::set_permissions(self.locate_inside(path)?, fs::Permissions::from_mode(mode & 0o777))
    }

    /// The absolute path of a document or folder, for opening it with the desktop's program for
    /// it. Without `any`, only of kinds that cannot run anything.
    pub fn for_opening(&self, path: &str, any: bool) -> io::Result<PathBuf> {
        const DOCUMENTS: &[&str] = &[
            "md", "txt", "csv", "json", "canvas", "pdf", "epub", "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "mp3", "ogg", "wav", "flac", "m4a", "mp4", "webm", "mov",
            "mkv", "docx", "xlsx", "pptx", "odt", "ods", "odp",
        ];
        // What is opened is where a link leads to, whatever the link is called.
        let full = self.locate(path)?.canonicalize()?;
        let extension = full.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        if any || full.is_dir() || DOCUMENTS.contains(&extension.as_str()) {
            return Ok(full);
        }
        Err(denied("plugins may only open documents, pictures and recordings until you turn on full access for this vault"))
    }

    /// The absolute path, for handing to the desktop's trash.
    pub fn for_trash(&self, path: &str) -> io::Result<PathBuf> {
        let full = self.locate_inside(path)?;
        full.symlink_metadata()?;
        Ok(full)
    }

    pub fn stat(&self, path: &str) -> io::Result<Value> {
        match fs::metadata(self.locate(path)?) {
            Ok(meta) => Ok(describe(&meta)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
            Err(e) => Err(e),
        }
    }

    pub fn list(&self, path: &str) -> io::Result<Value> {
        let prefix = path.trim_matches('/');
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(self.locate(path)?)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { continue };
            let path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if entry.file_type()?.is_dir() { folders.push(path) } else { files.push(path) }
        }
        files.sort();
        folders.sort();
        Ok(json!({ "files": files, "folders": folders }))
    }

    /// Every visible file and folder, without following symlinks.
    pub fn entries(&self) -> io::Result<Value> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<Value>) -> io::Result<()> {
            for entry in fs::read_dir(dir)?.flatten() {
                let Ok(name) = entry.file_name().into_string() else { continue };
                let (Ok(kind), false) = (entry.file_type(), name.starts_with('.')) else { continue };
                let path = format!("{prefix}{name}");
                if kind.is_dir() {
                    out.push(json!({ "path": path, "folder": true }));
                    // An unreadable folder should not hide the rest of the vault.
                    let _ = walk(&entry.path(), &format!("{path}/"), out);
                } else if kind.is_file()
                    && let Ok(meta) = entry.metadata()
                {
                    out.push(json!({ "path": path, "folder": false, "stat": describe(&meta) }));
                }
            }
            Ok(())
        }
        let mut out = Vec::new();
        walk(&self.root, "", &mut out)?;
        Ok(Value::Array(out))
    }

    /// The plugins turned on in this vault, in Obsidian's own folder layout.
    pub fn plugins(&self) -> io::Result<Value> {
        let enabled: Vec<String> = match self.read(".obsidian/community-plugins.json") {
            Ok(text) => serde_json::from_slice(&text)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let text = |path: String| self.read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
        let load = |id: &str| -> io::Result<Value> {
            if id.contains(['/', '\\']) {
                return Err(denied("not a plugin id"));
            }
            let dir = format!(".obsidian/plugins/{id}");
            let manifest: Value = serde_json::from_str(&text(format!("{dir}/manifest.json"))?)?;
            Ok(json!({ "id": id, "manifest": manifest, "code": text(format!("{dir}/main.js"))?, "css": text(format!("{dir}/styles.css")).ok() }))
        };
        Ok(enabled.iter().map(|id| load(id).unwrap_or_else(|e| json!({ "id": id, "error": e.to_string() }))).collect())
    }
}

fn describe(meta: &fs::Metadata) -> Value {
    let ms = |t: io::Result<std::time::SystemTime>| {
        t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
    };
    let mtime = ms(meta.modified());
    json!({
        "type": if meta.is_dir() { "folder" } else { "file" },
        "ctime": meta.created().map_or(mtime, |t| ms(Ok(t))),
        "mtime": mtime,
        "mode": meta.permissions().mode(),
        "size": if meta.is_dir() { 0 } else { meta.len() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn setup() -> (tempfile::TempDir, tempfile::TempDir, Files) {
        let (vault, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(outside.path().join("secret"), "s").unwrap();
        fs::create_dir(vault.path().join("a")).unwrap();
        fs::write(vault.path().join("a/n.md"), "text").unwrap();
        symlink(outside.path(), vault.path().join("link")).unwrap();
        symlink(outside.path().join("new"), vault.path().join("dangling")).unwrap();
        let files = Files::new(vault.path()).unwrap();
        (vault, outside, files)
    }

    #[test]
    fn nothing_outside_the_vault_is_reachable() {
        let (_v, outside, f) = setup();
        for p in ["../x", "a/../../x", "link/secret", "link/new", "dangling", "dangling/x"] {
            assert!(f.read(p).is_err(), "read {p}");
            assert!(f.write(p, b"x").is_err(), "write {p}");
            assert!(f.mkdir(p).is_err(), "mkdir {p}");
            assert!(f.remove(p, true).is_err(), "remove {p}");
            assert!(f.rename("a/n.md", p, true).is_err(), "rename to {p}");
            assert!(f.for_trash(p).is_err(), "trash {p}");
        }
        // An absolute path is taken relative to the vault.
        assert!(f.read("/etc/passwd").is_err());
        let left: Vec<_> = fs::read_dir(outside.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["secret"]);
    }

    #[test]
    fn the_vault_itself_cannot_be_removed() {
        let (v, _o, f) = setup();
        for p in ["", "/", ".", "./"] {
            assert!(f.remove(p, true).is_err(), "{p:?}");
            assert!(f.rename(p, "b", true).is_err(), "{p:?}");
            assert!(f.for_trash(p).is_err(), "{p:?}");
        }
        assert!(v.path().join("a/n.md").exists());
    }

    #[test]
    fn everyday_operations() {
        let (v, _o, f) = setup();
        f.write("a/n.md", b"new").unwrap();
        assert_eq!(f.read("/a/n.md").unwrap(), b"new");
        assert!(f.remove("a", false).is_err());
        f.write("a/o.md", b"old").unwrap();
        assert!(f.rename("a/n.md", "a/o.md", false).is_err());
        f.rename("a/n.md", "a/o.md", true).unwrap();
        f.rename("a/o.md", "b/m.md", false).unwrap();
        assert!(f.rename("b/m.md", "a", true).is_err());
        assert_eq!(f.stat("a/n.md").unwrap(), Value::Null);
        assert_eq!(f.stat("b/m.md").unwrap()["size"], 3);
        assert_eq!(f.list("b").unwrap(), json!({ "files": ["b/m.md"], "folders": [] }));
        f.remove("b", true).unwrap();
        let paths: Vec<_> = f.entries().unwrap().as_array().unwrap().iter().map(|e| e["path"].clone()).collect();
        assert_eq!(paths, ["a"]);
        assert_eq!(fs::read_dir(v.path().join("a")).unwrap().count(), 0);
    }

    #[test]
    fn plugins_are_read_from_the_vault() {
        let (_v, _o, f) = setup();
        assert_eq!(f.plugins().unwrap(), json!([]));
        f.mkdir(".obsidian/plugins/good").unwrap();
        f.write(".obsidian/community-plugins.json", br#"["good", "gone", "../x"]"#).unwrap();
        f.write(".obsidian/plugins/good/manifest.json", br#"{"id":"good"}"#).unwrap();
        f.write(".obsidian/plugins/good/main.js", b"code").unwrap();
        let p = f.plugins().unwrap();
        assert_eq!((&p[0]["code"], &p[0]["css"]), (&json!("code"), &Value::Null));
        assert!(p[1]["error"].is_string() && p[2]["error"].is_string());
    }

    #[test]
    fn only_documents_are_opened() {
        let d = tempfile::tempdir().unwrap();
        let files = Files::new(d.path()).unwrap();
        for name in ["a.PDF", "run.desktop", "x.sh", "none"] {
            fs::write(d.path().join(name), "").unwrap();
        }
        std::os::unix::fs::symlink("x.sh", d.path().join("fake.png")).unwrap();
        for (name, ok) in [("a.PDF", true), ("", true), ("run.desktop", false), ("x.sh", false), ("none", false), ("fake.png", false), ("../", false), ("gone.pdf", false)] {
            assert_eq!(files.for_opening(name, false).is_ok(), ok, "{name}");
        }
        assert!(files.for_opening("x.sh", true).is_ok());
    }
}
