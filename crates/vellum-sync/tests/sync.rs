//! Two devices and a made-up bucket.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use vellum_sync::fake::Bucket;
use vellum_sync::{Config, Report, Run, Stop, run};

struct Device {
    folder: tempfile::TempDir,
    config: Config,
}

impl Device {
    fn root(&self) -> PathBuf {
        self.folder.path().join("vault")
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.root().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap_or_else(|e| format!("({:?})", e.kind()))
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.root().join(path)).unwrap();
    }

    fn files(&self) -> Vec<String> {
        fn walk(folder: PathBuf, path: String, out: &mut Vec<String>) {
            for e in fs::read_dir(folder).unwrap().flatten() {
                let path = format!("{path}{}", e.file_name().to_str().unwrap());
                if e.path().is_dir() { walk(e.path(), path + "/", out) } else { out.push(path) }
            }
        }
        let mut out = Vec::new();
        walk(self.root(), String::new(), &mut out);
        out.sort();
        out
    }

    fn try_sync(&self, delete_many: bool) -> Result<Report, Stop> {
        run(&Run { config: &self.config, root: &self.root(), state: &self.folder.path().join("state"), delete_many, progress: &|done, all| assert!(done <= all), stop: &AtomicBool::new(false) })
    }

    fn sync(&self) -> Report {
        let r = self.try_sync(false).unwrap();
        assert_eq!(r.failed, []);
        r
    }
}

fn setup(password: &str) -> (Arc<Bucket>, Device, Device) {
    let (bucket, endpoint) = Bucket::start();
    let device = || {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("vault")).unwrap();
        let config = Config { endpoint: endpoint.clone(), bucket: "notes".into(), folder: "My vault".into(), key: "key".into(), secret: "secret".into(), password: password.into(), ..Default::default() };
        Device { folder, config }
    };
    (bucket, device(), device())
}

#[test]
fn changes_go_both_ways() {
    for password in ["", "pass word"] {
        let (bucket, a, b) = setup(password);
        for n in 0..8 {
            a.write(&format!("F/n{n} & ü.md"), &format!("note {n}"));
        }
        a.write(".obsidian/bookmarks.json", "{}");
        a.write(".obsidian/workspace.json", "only here");
        a.write(".git/config", "only here");
        b.write("mine.md", "from b");
        assert_eq!(a.sync().sent, 9);
        let r = b.sync();
        assert_eq!((r.received, r.sent), (9, 1));
        assert_eq!(a.sync().received, 1);
        assert_eq!((b.read("F/n3 & ü.md"), a.read("mine.md")), ("note 3".into(), "from b".into()));
        assert!(!b.files().iter().any(|f| f.contains("workspace") || f.contains(".git")));
        // The date of a note is part of it.
        let time = |d: &Device| fs::metadata(d.root().join("mine.md")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        assert!(time(&a).abs_diff(time(&b)) <= 1);
        let all: Vec<u8> = bucket.files.lock().unwrap().iter().flat_map(|(k, f)| [k.as_bytes(), &f.0].concat()).collect();
        assert_eq!(all.windows(6).any(|w| w == b"note 3"), password.is_empty());
        assert_eq!(all.windows(4).any(|w| w == b"mine"), password.is_empty());

        a.write("F/n1 & ü.md", "changed");
        a.remove("F/n2 & ü.md");
        assert_eq!((a.sync(), a.sync()), (Report { sent: 1, deleted_there: 1, ..Default::default() }, Report::default()));
        assert_eq!(b.sync(), Report { received: 1, deleted_here: 1, ..Default::default() });
        assert_eq!((b.read("F/n1 & ü.md"), b.read("F/n2 & ü.md"), b.read(".trash/F/n2 & ü.md")), ("changed".into(), "(NotFound)".into(), "note 2".into()));
        assert_eq!((a.sync(), b.sync()), (Report::default(), Report::default()));
    }
}

#[test]
fn both_changes_are_kept() {
    let (_, a, b) = setup("x");
    a.write("note.md", "one\ntwo\nthree\nfour\nfive\n");
    a.write("same.md", "a\n");
    a.write("picture.png", "old");
    a.write("gone.md", "was");
    a.sync();
    b.sync();
    a.write("note.md", "ONE\ntwo\nthree\nfour\nfive\n");
    b.write("note.md", "one\ntwo\nthree\nfour\nFIVE\n");
    a.write("same.md", "from a\n");
    b.write("same.md", "from b\n");
    a.write("picture.png", "a's");
    b.write("picture.png", "b's");
    // A change is worth more than a deletion.
    a.remove("gone.md");
    b.write("gone.md", "still needed");
    a.write("2026-12-25.md", "# Day\n- from a\n");
    b.write("2026-12-25.md", "# Day\n- from b\n");
    a.sync();
    let r = b.sync();
    assert_eq!((r.merged, r.copies.len()), (vec!["2026-12-25.md".into(), "note.md".into()], 2));
    a.sync();
    for d in [&a, &b] {
        assert_eq!(d.read("note.md"), "ONE\ntwo\nthree\nfour\nFIVE\n");
        assert_eq!((d.read("same.md"), d.read("same (other version).md")), ("from b\n".into(), "from a\n".into()));
        assert_eq!((d.read("picture.png"), d.read("picture (other version).png")), ("b's".into(), "a's".into()));
        assert_eq!(d.read("gone.md"), "still needed");
        assert_eq!(d.read("2026-12-25.md"), "# Day\n- from b\n- from a\n");
        assert_eq!(d.sync(), Report::default());
    }
}

#[test]
fn the_first_sync_of_two_full_vaults() {
    let (_, a, b) = setup("x");
    for d in [&a, &b] {
        d.write("same.md", "same");
    }
    a.write("other.md", "a");
    b.write("other.md", "b");
    a.sync();
    let r = b.sync();
    assert_eq!((r.received, r.copies), (0, vec!["other (other version).md".into()]));
    a.sync();
    assert_eq!(a.files(), ["other (other version).md", "other.md", "same.md"]);
    // A device that forgot what it synced compares everything again and changes nothing.
    fs::remove_dir_all(b.folder.path().join("state")).unwrap();
    assert_eq!(b.sync(), Report::default());
}

#[test]
fn another_device_is_never_overwritten() {
    for simple in [false, true] {
        let (bucket, a, b) = setup("");
        bucket.simple.store(simple, Relaxed);
        a.write("n.md", "1\n2\n3\n");
        a.sync();
        b.sync();
        a.write("n.md", "1a\n2\n3\n");
        // Where conditions are refused, this comes with the first try, before the question.
        *bucket.race.lock().unwrap() = Some(("My vault/n.md".into(), b"1\n2\n3b\n".to_vec()));
        assert_eq!(a.sync().merged, ["n.md"]);
        b.sync();
        assert_eq!((a.read("n.md"), b.read("n.md")), ("1a\n2\n3b\n".into(), "1a\n2\n3b\n".into()));
    }
}

#[test]
fn mistakes_do_not_delete_everything() {
    let (bucket, a, b) = setup("x");
    for n in 0..6 {
        a.write(&format!("{n}.md"), "text");
    }
    a.sync();
    b.sync();
    let wrong = |config: Config| Device { folder: tempfile::tempdir().unwrap(), config };
    for (config, why) in [
        (Config { password: "y".into(), ..a.config.clone() }, "password does not fit"),
        (Config { password: String::new(), ..a.config.clone() }, "encrypted"),
        (Config { key: String::new(), ..a.config.clone() }, "not set up"),
        (Config { endpoint: "http://127.0.0.1:9".into(), ..a.config.clone() }, "Could not reach"),
        (Config { folder: "../x".into(), ..a.config.clone() }, "not valid"),
    ] {
        let d = wrong(config);
        fs::create_dir(d.root()).unwrap();
        let Err(Stop::Failed(e)) = d.try_sync(false) else { panic!("{why}") };
        assert!(e.contains(why), "{e}");
        assert_eq!(d.files(), Vec::<String>::new());
    }
    // Someone emptied the bucket.
    bucket.files.lock().unwrap().clear();
    assert_eq!(a.try_sync(false), Err(Stop::Deletions { here: 6, there: 0, of: 6 }));
    assert_eq!(a.files().len(), 6);
    assert_eq!(a.try_sync(true).unwrap().deleted_here, 6);
    assert_eq!(a.files().len(), 6, "in the trash");
    // The folder of the vault is not there, for example a disk that is not connected.
    let (bucket, a, _) = setup("");
    for n in 0..6 {
        a.write(&format!("{n}.md"), "text");
    }
    a.sync();
    fs::rename(a.root(), a.folder.path().join("away")).unwrap();
    assert!(matches!(a.try_sync(true), Err(Stop::Failed(_))));
    fs::create_dir(a.root()).unwrap();
    assert_eq!(a.try_sync(false), Err(Stop::Deletions { here: 0, there: 6, of: 6 }));
    assert_eq!(bucket.files.lock().unwrap().len(), 6);
}

#[test]
fn bad_names_and_links_stay_out() {
    let (bucket, a, _) = setup("");
    for name in ["../evil.md", "/etc/evil.md", ".git/hooks/pre-commit", ".obsidian/plugins/x/main.js", "a//b.md", "link/evil.md", "ok.md", "folder/", "_remotely-save-metadata-on-remote.json"] {
        bucket.set(&format!("My vault/{name}"), b"x".to_vec(), "1700000000".into());
    }
    bucket.set("Another/file.md", b"x".to_vec(), String::new());
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), a.root().join("link")).unwrap();
    let r = a.try_sync(false).unwrap();
    assert_eq!((r.received, r.failed.len()), (1, 1));
    assert!(r.failed[0].1.contains("outside the vault"));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    assert_eq!(fs::read_dir(a.folder.path()).unwrap().count(), 2);
    // A synced file that became a link is not a deletion.
    a.remove("ok.md");
    std::os::unix::fs::symlink("/etc/hostname", a.root().join("ok.md")).unwrap();
    a.try_sync(false).unwrap();
    assert!(bucket.files.lock().unwrap().contains_key("My vault/ok.md"));
}

#[test]
fn busy_servers_and_interruptions() {
    let (bucket, a, b) = setup("x");
    for n in 0..30 {
        a.write(&format!("{n}.md"), &format!("text {n}"));
    }
    bucket.busy.store(2, Relaxed);
    // Stopped after a while, it goes on where it was.
    let stop = AtomicBool::new(false);
    let result = run(&Run { config: &a.config, root: &a.root(), state: &a.folder.path().join("state"), delete_many: false, progress: &|done, _| stop.store(done >= 5, Relaxed), stop: &stop });
    assert_eq!(result, Err(Stop::Failed("The sync was stopped".into())));
    let there = bucket.files.lock().unwrap().len();
    assert!((5..30).contains(&there), "{there}");
    assert_eq!(a.sync().sent, 30 - there);
    assert_eq!(b.sync().received, 30);
    assert_eq!(a.files(), b.files());
    // One file that does not work is no reason to leave out the others.
    let plain = Device { folder: tempfile::tempdir().unwrap(), config: Config { folder: "Plain".into(), password: String::new(), ..a.config.clone() } };
    plain.write("1.md", "x");
    plain.write("2.md", "x");
    *bucket.cut.lock().unwrap() = "Plain/1.md".into();
    let r = plain.try_sync(false).unwrap();
    assert_eq!((r.sent, r.failed), (1, vec![("1.md".into(), "The server closed the connection".into())]));
    bucket.cut.lock().unwrap().clear();
    assert_eq!(plain.sync().sent, 1);
    // Only the last texts are remembered.
    a.write("1.md", "new");
    a.sync();
    assert_eq!(fs::read_dir(a.folder.path().join("state/texts")).unwrap().count(), 30);
}
