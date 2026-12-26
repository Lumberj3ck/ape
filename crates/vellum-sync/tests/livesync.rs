//! Buckets of the plugin Self-hosted LiveSync. Those in `livesync/new` and `livesync/old` were
//! written by its own program (1.0.58) from the files in `livesync/vault`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vellum_sync::fake::Bucket;
use vellum_sync::{Config, Report, Run, Stop, run};

const PASSWORD: &str = "correct horse 🐎";

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/livesync").join(name)
}

fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(folder: &Path, path: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(folder).unwrap().flatten() {
            let path = format!("{path}{}", e.file_name().to_str().unwrap());
            if path == ".trash" {
                continue;
            }
            if e.path().is_dir() { walk(&e.path(), &(path + "/"), out) } else { _ = out.insert(path, fs::read(e.path()).unwrap()) }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, "", &mut out);
    out
}

struct Device {
    folder: tempfile::TempDir,
    config: Config,
}

impl Device {
    fn new(endpoint: &str) -> Device {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("vault")).unwrap();
        let config = Config { endpoint: endpoint.into(), bucket: "notes".into(), key: "key".into(), secret: "secret".into(), password: PASSWORD.into(), ..Default::default() };
        Device { folder, config }
    }

    fn root(&self) -> PathBuf {
        self.folder.path().join("vault")
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.root().join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap_or_else(|e| format!("({:?})", e.kind()))
    }

    fn try_sync(&self) -> Result<Report, Stop> {
        run(&Run { config: &self.config, root: &self.root(), state: &self.folder.path().join("state"), delete_many: false, progress: &|_, _| {}, stop: &AtomicBool::new(false) })
    }

    fn sync(&self) -> Report {
        let r = self.try_sync().unwrap();
        assert_eq!(r.failed, []);
        r
    }

    fn error(&self) -> String {
        match self.try_sync() {
            Err(Stop::Failed(e)) => e,
            other => panic!("{other:?}"),
        }
    }
}

fn fill(bucket: &Bucket, name: &str, prefix: &str) {
    for (key, bytes) in files(&sample(name)) {
        bucket.set(&format!("{prefix}{key}"), bytes, String::new());
    }
}

/// A bucket that LiveSync began, and two devices with everything in it.
fn setup() -> (Arc<Bucket>, Device, Device) {
    let (bucket, endpoint) = Bucket::start();
    fill(&bucket, "new", "");
    let (a, b) = (Device::new(&endpoint), Device::new(&endpoint));
    a.sync();
    b.sync();
    (bucket, a, b)
}

/// Both devices sync without seeing what the other one sends. Then they see it.
fn at_once(bucket: &Bucket, a: &Device, b: &Device) {
    let before = bucket.keys();
    a.sync();
    let mut hidden = Vec::new();
    for key in bucket.keys().into_iter().filter(|k| !before.contains(k)) {
        hidden.push((key.clone(), bucket.files.lock().unwrap().remove(&key).unwrap()));
    }
    assert!(!hidden.is_empty());
    b.sync();
    bucket.files.lock().unwrap().extend(hidden);
}

#[test]
fn reads_what_the_plugin_wrote() {
    let (bucket, endpoint) = Bucket::start();
    for (name, prefix, folder, password) in [("new", "", "", PASSWORD), ("old", "", "", "short"), ("new", "My notes/", "My notes", PASSWORD), ("new", "a-", "a-", PASSWORD)] {
        bucket.clear();
        fill(&bucket, name, prefix);
        let mut d = Device::new(&endpoint);
        d.config.folder = folder.into();
        d.config.password = password.into();
        let before = bucket.keys();
        assert_eq!(d.sync().received, 7, "{name} {prefix}");
        assert!(files(&d.root()) == files(&sample("vault")), "{name} {prefix}");
        assert_eq!(d.sync(), Report::default());
        assert_eq!(bucket.keys(), before);
    }
}

#[test]
fn mistakes_have_their_own_words() {
    let (bucket, endpoint) = Bucket::start();
    fill(&bucket, "new", "");
    let before = bucket.keys();
    let mut d = Device::new(&endpoint);
    d.write("mine.md", "x");
    let mut is = |folder: &str, password: &str, want: &str| {
        (d.config.folder, d.config.password) = (folder.into(), password.into());
        let e = d.error();
        assert!(e.contains(want), "{e}");
    };
    is("", "wrong", "not the end-to-end encryption passphrase");
    is("", "wrong", "not the end-to-end encryption passphrase");
    is("", "", "LiveSync encrypted the notes");
    is("Notes", PASSWORD, "Leave the folder empty");
    // Its settings are gone.
    bucket.files.lock().unwrap().remove("_00000000-milestone.json");
    is("", PASSWORD, "not its settings");
    is("", "", "not its settings");
    assert_eq!(bucket.keys().len(), before.len() - 1);
    assert_eq!(files(&d.root()).len(), 1);
}

#[test]
fn changes_go_both_ways() {
    let (bucket, a, b) = setup();
    let count = bucket.keys().len();
    a.write("Hello.md", "changed");
    a.write("new.md", "\\fa\r\nb");
    fs::remove_file(a.root().join("days.md")).unwrap();
    fs::rename(a.root().join("sub/Käse.md"), a.root().join("Brot.md")).unwrap();
    let r = a.sync();
    assert_eq!((r.sent, r.deleted_there), (3, 2));
    // All in one journal.
    assert_eq!(bucket.keys().len(), count + 1);
    let r = b.sync();
    assert_eq!((r.received, r.deleted_here, r.sent), (3, 2, 0));
    assert!(files(&a.root()) == files(&b.root()));
    // A name that was used before.
    b.write("days.md", "again");
    b.sync();
    a.sync();
    assert_eq!(a.read("days.md"), "again");
}

#[test]
fn little_is_sent_for_a_small_change() {
    let (bucket, a, b) = setup();
    let before = bucket.keys();
    let mut picture = fs::read(a.root().join("picture.png")).unwrap();
    picture[59_000] ^= 1;
    fs::write(a.root().join("picture.png"), &picture).unwrap();
    a.sync();
    let new = bucket.keys().into_iter().find(|k| !before.contains(k)).unwrap();
    // Only works if the pieces are cut and named just as LiveSync does.
    let size = bucket.files.lock().unwrap()[&new].0.len();
    assert!(size < 40_000, "{size}");
    b.sync();
    assert!(fs::read(b.root().join("picture.png")).unwrap() == picture);
}

#[test]
fn changes_at_the_same_time() {
    let (bucket, a, b) = setup();
    a.write("days.md", "one\n2\n3\n4\n5\n6\n7\n");
    b.write("days.md", "1\n2\n3\n4\n5\n6\nseven\n");
    a.write("Hello.md", "from a");
    b.write("Hello.md", "from b");
    a.write("same.md", "same");
    b.write("same.md", "same");
    fs::remove_file(a.root().join("long.md")).unwrap();
    b.write("long.md", "still needed");
    at_once(&bucket, &a, &b);
    let r = a.sync();
    assert_eq!((r.merged, r.copies), (vec!["days.md".to_owned()], vec!["Hello (other version).md".to_owned()]));
    assert_eq!(b.sync().copies, Vec::<String>::new());
    a.sync();
    for d in [&a, &b] {
        assert_eq!(d.read("days.md"), "one\n2\n3\n4\n5\n6\nseven\n");
        let mut both = [d.read("Hello.md"), d.read("Hello (other version).md")];
        both.sort();
        assert_eq!(both, ["from a", "from b"]);
        assert_eq!((d.read("same.md"), d.read("long.md")), ("same".into(), "still needed".into()));
    }
    assert!(files(&a.root()) == files(&b.root()));
    let count = bucket.keys().len();
    assert_eq!((a.sync(), b.sync()), (Report::default(), Report::default()));
    assert_eq!(bucket.keys().len(), count);
}

#[test]
fn both_end_a_conflict_at_the_same_time() {
    let (bucket, a, b) = setup();
    a.write("Hello.md", "from a");
    b.write("Hello.md", "from b");
    at_once(&bucket, &a, &b);
    at_once(&bucket, &a, &b);
    a.sync();
    b.sync();
    a.sync();
    assert!(files(&a.root()) == files(&b.root()));
    assert_eq!(files(&a.root()).keys().filter(|k| k.starts_with("Hello")).count(), 2);
}

#[test]
fn nothing_is_taken_as_sent_that_was_not() {
    let (bucket, a, b) = setup();
    a.write("Hello.md", "important");
    fs::remove_file(a.root().join("days.md")).unwrap();
    *bucket.cut.lock().unwrap() = "-docs.jsonl.gz".into();
    assert!(a.error().contains("closed the connection"));
    bucket.cut.lock().unwrap().clear();
    assert_eq!(a.read("Hello.md"), "important");
    let r = a.sync();
    assert_eq!((r.sent, r.deleted_there, r.received), (1, 1, 0));
    b.sync();
    assert_eq!((b.read("Hello.md"), b.read("days.md")), ("important".into(), "(NotFound)".into()));
}

#[test]
fn an_emptied_bucket_deletes_nothing() {
    let (bucket, a, b) = setup();
    bucket.files.lock().unwrap().retain(|k, _| k.starts_with('_'));
    let r = a.sync();
    assert_eq!((r.sent, r.deleted_here), (7, 0));
    let r = b.sync();
    assert_eq!((r.sent, r.deleted_here, r.copies.len()), (0, 0, 0));
    assert!(files(&b.root()) == files(&sample("vault")));
}

#[test]
fn a_damaged_journal_stops_everything() {
    let (bucket, a, _) = setup();
    a.write("Hello.md", "mine");
    bucket.set("1999999999999-docs.jsonl.gz", vec![7; 500], String::new());
    let count = bucket.keys().len();
    assert!(a.error().contains("password") || a.error().contains("damaged"));
    assert_eq!((a.read("Hello.md"), bucket.keys().len()), ("mine".into(), count));
}

#[test]
fn a_password_typed_wrong_later_sends_nothing() {
    let (bucket, mut a, _) = setup();
    let count = bucket.keys().len();
    a.config.password = "correct hose".into();
    a.write("Hello.md", "mine");
    assert!(a.error().contains("not the end-to-end encryption passphrase"));
    assert_eq!(bucket.keys().len(), count);
}

#[test]
fn names_that_differ_only_in_case() {
    let (_bucket, a, b) = setup();
    a.write("hello.md", "another file");
    let r = a.try_sync().unwrap();
    assert_eq!(r.failed.len(), 1);
    assert!(r.failed[0].0 == "hello.md" && r.failed[0].1.contains("“Hello.md”"));
    b.sync();
    assert!(files(&b.root()) == files(&sample("vault")));
    // A new spelling is no deletion.
    fs::remove_file(a.root().join("hello.md")).unwrap();
    fs::rename(a.root().join("Hello.md"), a.root().join("HELLO.md")).unwrap();
    a.sync();
    b.sync();
    assert_eq!(b.read("Hello.md"), a.read("HELLO.md"));
    b.write("Hello.md", "new text");
    b.sync();
    a.sync();
    assert_eq!((a.read("HELLO.md"), a.read("Hello.md")), ("new text".into(), "(NotFound)".into()));
}

#[test]
fn many_files_are_sent_in_few_journals() {
    let (bucket, a, b) = setup();
    let count = bucket.keys().len();
    for i in 0..450 {
        a.write(&format!("{i}.md"), &format!("note {i}"));
    }
    assert_eq!(a.sync().sent, 450);
    assert!(bucket.keys().len() <= count + 4, "{}", bucket.keys().len());
    assert_eq!(b.sync().received, 450);
    assert!(files(&a.root()) == files(&b.root()));
}

/// A new device of LiveSync refuses to sync if it gets files without these rules.
#[test]
fn the_rules_for_names_are_sent_once() {
    let rules = |bucket: &Bucket| -> Vec<serde_json::Value> {
        let files = bucket.files.lock().unwrap();
        let journals = files.iter().filter(|(k, _)| k.ends_with(".jsonl.gz")).map(|(_, f)| std::io::read_to_string(flate2::read::DeflateDecoder::new(&f.0[..])).unwrap());
        journals.flat_map(|j| j.lines().filter(|l| l.contains("versioninfo")).map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<_>>()).collect()
    };
    for (name, want) in [("new", 1), ("old", 0)] {
        let (bucket, endpoint) = Bucket::start();
        // As LiveSync leaves it after a sync without any files. Not encrypted, to look into it.
        let milestone = fs::read_to_string(sample(name).join("_00000000-milestone.json")).unwrap().replace(r#""encrypt":true"#, r#""encrypt":false"#);
        bucket.set("_00000000-milestone.json", milestone.into_bytes(), String::new());
        let (mut a, mut b) = (Device::new(&endpoint), Device::new(&endpoint));
        (a.config.password, b.config.password) = (String::new(), String::new());
        a.write("a.md", "one");
        a.sync();
        a.write("a.md", "two!");
        a.sync();
        b.write("b.md", "three");
        b.sync();
        a.sync();
        assert_eq!((a.read("b.md"), b.read("a.md")), ("three".into(), "two!".into()));
        let found = rules(&bucket);
        assert_eq!(found.len(), want, "{name}");
        for rules in found {
            assert_eq!((&rules["_id"], &rules["used_features"][0]), (&"obsydian_livesync_version".into(), &"nfc-path-identity-v1".into()));
        }
    }
}
