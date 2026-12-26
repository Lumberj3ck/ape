//! Buckets of the plugin Self-hosted LiveSync. It does not store files, but “journals”: lists of
//! new versions of files and of the pieces they consist of. Journals are only ever added, so two
//! devices can write at once, and versions that do not follow from each other are a conflict.

mod format;

use crate::s3::{Client, Error, If, Object};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use format::{Damage, Doc, Format, Record, Revisions, Settings};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

const MILESTONE: &str = "_00000000-milestone.json";
const PARAMETERS: &str = "_obsidian_livesync_journal_sync_parameters.json";
/// A journal is sent when it has this many bytes or files.
const FULL: (usize, usize) = (8 << 20, 200);
/// How many earlier versions of a file are remembered, to merge changes with.
const EARLIER: usize = 3;
const REVISIONS: usize = 1000;

/// LiveSync writes down once by which rules files are named, and a new device refuses to sync if it
/// gets files without it. Everyone writes exactly the same, so it is no conflict.
const RULES: &str = "obsydian_livesync_version";
const RULES_RECORD: &str = concat!(
    r#"{"version":13,"type":"versioninfo","used_features":["nfc-path-identity-v1"],"_id":"obsydian_livesync_version","#,
    r#""_rev":"1-19afa1b88c93a96ffb2bd737e2452a37","_revisions":{"start":1,"ids":["19afa1b88c93a96ffb2bd737e2452a37"]}}"#, "\n"
);

/// What was in the journals so far. Without the pieces, which can be read again.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    /// Which database it is. LiveSync can begin a new one in the same place.
    base: String,
    round: u32,
    /// Says which password fitted, so that another one is noticed.
    fitted: String,
    journals: Vec<String>,
    files: BTreeMap<String, Versions>,
    /// Which journal a piece is in.
    pieces: HashMap<String, u32>,
    /// Whether the naming rules are in a journal.
    rules: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Versions {
    last: Vec<Doc>,
    earlier: Vec<Doc>,
}

#[derive(Default)]
struct Outgoing {
    records: Vec<u8>,
    files: Vec<Doc>,
    pieces: HashSet<String>,
    failed: bool,
}

/// The pieces that were read in this run, in a file without a name.
struct Pieces {
    file: File,
    end: u64,
    at: HashMap<String, (u64, usize)>,
}

/// New versions, and the names of the pieces.
type Contents = (Vec<Doc>, Vec<String>);

pub struct LiveSync {
    prefix: String,
    format: Format,
    state: PathBuf,
    store: Mutex<Store>,
    pieces: Mutex<Pieces>,
    outgoing: Mutex<Outgoing>,
    /// Whether the password was seen to be the right one.
    proven: AtomicBool,
    password: String,
}

/// Versions of one file that do not follow from each other.
pub struct Conflict {
    pub path: String,
    pub first: Doc,
    pub others: Vec<Doc>,
}

fn generation(rev: &str) -> (u64, &str) {
    rev.split_once('-').map_or((0, rev), |(n, hash)| (n.parse().unwrap_or(0), hash))
}

impl Doc {
    fn is_file(&self) -> bool {
        // Settings and other plugins have a prefix.
        ["plain", "newnote"].contains(&self.kind.as_str()) && !["i:", "ix:", "ps:", "h:"].iter().any(|p| self.id.starts_with(p) || self.path.starts_with(p))
    }

    /// Whether this version is `rev` or came from it.
    fn follows(&self, rev: &str) -> bool {
        let (n, hash) = generation(rev);
        let ids = &self.revisions.ids;
        match self.revisions.start.checked_sub(n) {
            Some(back) if (back as usize) < ids.len() => ids[back as usize] == hash,
            // Too long ago to be remembered.
            Some(_) => ids.len() >= REVISIONS,
            None => false,
        }
    }

    fn path(&self) -> &str {
        if self.path.is_empty() { self.id.strip_prefix('/').unwrap_or(&self.id) } else { &self.path }
    }
}

impl Versions {
    fn add(&mut self, mut doc: Doc) {
        if doc.revisions.ids.is_empty() {
            let (start, id) = generation(&doc.rev);
            doc.revisions = Revisions { start, ids: vec![id.to_owned()] };
        }
        doc.revisions.ids.truncate(REVISIONS);
        if self.last.iter().any(|d| d.follows(&doc.rev)) {
            return;
        }
        let (before, others) = std::mem::take(&mut self.last).into_iter().partition(|d| doc.follows(&d.rev));
        (self.last, self.earlier) = (others, [before, std::mem::take(&mut self.earlier)].concat());
        self.earlier.truncate(EARLIER);
        self.last.push(doc);
    }

    /// The versions that still count, the one that every device takes first.
    fn standing(&self) -> Vec<&Doc> {
        let mut standing: Vec<&Doc> = self.last.iter().filter(|d| !d.gone).collect();
        // A change wins over a deletion.
        standing.sort_by_key(|d| (d.deleted, std::cmp::Reverse(generation(&d.rev))));
        standing
    }

    fn file(&self) -> Option<&Doc> {
        self.standing().first().copied().filter(|d| !d.deleted)
    }
}

/// Whether there is a LiveSync database, and where.
fn find(client: &Client, folder: &str) -> Result<Option<(String, Vec<u8>)>, String> {
    let read = |prefix: &str| match client.get(&format!("{prefix}{MILESTONE}")) {
        Ok(got) => Ok(Some(got.bytes)),
        Err(Error::Missing) => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    if folder.is_empty() {
        return Ok(read("")?.map(|m| (String::new(), m)));
    }
    // Its “folder” is any beginning of a name.
    for prefix in [format!("{folder}/"), folder.to_owned()] {
        if let Some(milestone) = read(&prefix)? {
            return Ok(Some((prefix, milestone)));
        }
    }
    if client.list(&format!("{folder}/")).map_err(|e| e.to_string())?.is_empty() && read("")?.is_some() {
        return Err(format!("LiveSync keeps its notes at the top of this bucket, not in the folder “{folder}”. Leave the folder empty to use them"));
    }
    Ok(None)
}

impl LiveSync {
    /// Nothing if the bucket is not one of LiveSync.
    pub fn open(client: &Client, folder: &str, password: &str, state: &Path) -> Result<Option<LiveSync>, String> {
        #[derive(Deserialize)]
        struct Milestone {
            #[serde(default)]
            created: f64,
            #[serde(default)]
            tweak_values: BTreeMap<String, Settings>,
        }
        let Some((prefix, milestone)) = find(client, folder)? else { return Ok(None) };
        let damaged = |e| format!("The settings of LiveSync in the bucket could not be read: {e}");
        let mut milestone: Milestone = serde_json::from_slice(&milestone).map_err(damaged)?;
        let settings = milestone.tweak_values.remove("PREFERRED").or_else(|| milestone.tweak_values.into_values().next());
        let settings = settings.ok_or("The settings of LiveSync are missing in the bucket. Sync once in Obsidian first")?;
        if let Some(problem) = settings.problem() {
            return Err(problem.into());
        }
        if settings.encrypt && password.is_empty() {
            return Err("LiveSync encrypted the notes in this bucket. Enter its end-to-end encryption passphrase as the password".into());
        }
        if !settings.encrypt && !password.is_empty() {
            return Err("LiveSync does not encrypt the notes in this bucket. Leave the password empty, or turn on end-to-end encryption in LiveSync".into());
        }
        let salt = match client.get(&format!("{prefix}{PARAMETERS}")) {
            Ok(got) => {
                let json: serde_json::Value = serde_json::from_slice(&got.bytes).map_err(damaged)?;
                json["pbkdf2salt"].as_str().and_then(|s| STANDARD.decode(s).ok()).filter(|s| !s.is_empty())
            }
            Err(Error::Missing) => None,
            Err(e) => return Err(e.to_string()),
        };
        let format = Format::new(settings, password, salt.clone());
        let base = salt.as_ref().map_or_else(|| milestone.created.to_string(), |s| STANDARD.encode(s));
        let state = state.join("livesync.json");
        let store = fs::read(&state).ok().and_then(|b| serde_json::from_slice::<Store>(&b).ok()).filter(|s| s.base == base);
        // The password itself is in a file next to this one.
        let password = crate::s3::hex(&Sha256::digest(format!("{base} {password}")));
        // Without a name at once, so that nothing stays behind.
        let hidden = state.with_file_name("pieces");
        let file = File::options().read(true).write(true).create(true).truncate(true).open(&hidden).and_then(|f| fs::remove_file(&hidden).map(|()| f));
        Ok(Some(LiveSync {
            format,
            pieces: Mutex::new(Pieces { file: file.map_err(|e| e.to_string())?, end: 0, at: HashMap::new() }),
            outgoing: Mutex::default(),
            proven: AtomicBool::new(store.as_ref().is_some_and(|s| s.fitted == password)),
            store: Mutex::new(store.unwrap_or(Store { base, ..Default::default() })),
            prefix, state, password,
        }))
    }

    /// What identifies the database, once the journals were received.
    pub fn place(&self) -> String {
        let store = self.store.lock().unwrap();
        format!("{} {} {}", self.prefix, store.base, store.round)
    }

    pub fn id(&self, path: &str) -> String {
        self.format.id(path)
    }

    /// Reads all journals that are new.
    pub fn receive(&self, client: &Client, progress: &(dyn Fn(usize, usize) + Sync), stop: &AtomicBool) -> Result<(), String> {
        let mut there: Vec<String> = client.list(&self.prefix).map_err(|e| e.to_string())?.into_iter()
            .filter_map(|o| o.key.strip_prefix(&self.prefix).filter(|k| !k.starts_with('_') && !k.contains('/')).map(str::to_owned))
            .collect();
        there.sort();
        let new: Vec<String> = {
            let mut store = self.store.lock().unwrap();
            let present: HashSet<&String> = there.iter().collect();
            // It was emptied, so what was known says nothing about what is there now.
            if !store.journals.is_empty() && !store.journals.iter().any(|j| present.contains(j)) {
                *store = Store { base: store.base.clone(), round: store.round + 1, ..Default::default() };
            }
            let seen: HashSet<&String> = store.journals.iter().collect();
            there.iter().filter(|k| !seen.contains(k)).cloned().collect()
        };
        // A wrong password would give files other names, and nobody could read what is sent.
        let last = there.iter().rev().find(|k| !new.contains(k));
        if let Some(last) = last.filter(|_| !self.proven.load(Ordering::Relaxed)) {
            self.journal(client, last).map_err(|e| e.to_string())?;
        }
        if new.is_empty() {
            return Ok(());
        }
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let failed: Mutex<Option<String>> = Mutex::new(None);
        let read: Mutex<BTreeMap<&String, Contents>> = Mutex::default();
        thread::scope(|s| {
            for _ in 0..new.len().min(6) {
                s.spawn(|| {
                    while !stop.load(Ordering::Relaxed) && failed.lock().unwrap().is_none() && let Some(name) = new.get(next.fetch_add(1, Ordering::Relaxed)) {
                        match self.journal(client, name) {
                            Ok(contents) => _ = read.lock().unwrap().insert(name, contents),
                            Err(e) => *failed.lock().unwrap() = Some(e.to_string()),
                        }
                        progress(done.fetch_add(1, Ordering::Relaxed) + 1, new.len());
                    }
                });
            }
        });
        // In the order they were written, and even if there was a problem with others.
        for (name, (docs, pieces)) in read.into_inner().unwrap() {
            self.store.lock().unwrap().add(name, docs, pieces);
        }
        self.save()?;
        match failed.into_inner().unwrap() {
            Some(e) => Err(e),
            None if stop.load(Ordering::Relaxed) => Err("The sync was stopped".into()),
            None => Ok(()),
        }
    }

    /// Reads one journal, and keeps its pieces for later.
    fn journal(&self, client: &Client, name: &str) -> Result<Contents, Error> {
        let sealed = client.get(&format!("{}{name}", self.prefix))?.bytes;
        let records = self.format.unpack(&sealed).map_err(|e| Error::Fatal(match e {
            Damage::Sealed if !self.proven.load(Ordering::Relaxed) => "The password is not the end-to-end encryption passphrase that LiveSync uses for this bucket".into(),
            _ => format!("The journal {name} in the bucket is damaged, so nothing was synced"),
        }))?;
        self.proven.store(true, Ordering::Relaxed);
        drop(sealed);
        let damaged = || Error::Fatal(format!("The journal {name} in the bucket is damaged, so nothing was synced"));
        let text = std::str::from_utf8(&records).map_err(|_| damaged())?;
        let mut docs = Vec::new();
        let mut pieces: Vec<(String, String)> = Vec::new();
        for line in text.split_terminator('\n') {
            match self.format.read(line).ok_or_else(damaged)? {
                Record::Piece(id, data) => pieces.push((id, data)),
                Record::Doc(doc) => docs.push(*doc),
            }
        }
        for doc in &mut docs {
            pieces.extend(doc.eden.drain().map(|(id, eden)| (id, eden.data)));
        }
        let mut all = self.pieces.lock().unwrap();
        let start = all.end;
        let mut bytes = Vec::new();
        let mut at = Vec::new();
        for (id, data) in pieces.iter().filter(|(id, _)| !all.at.contains_key(id)) {
            at.push((id.clone(), (start + bytes.len() as u64, data.len())));
            bytes.extend_from_slice(data.as_bytes());
        }
        all.file.write_all_at(&bytes, start).map_err(|e| Error::Fatal(e.to_string()))?;
        all.end += bytes.len() as u64;
        all.at.extend(at);
        Ok((docs, pieces.into_iter().map(|p| p.0).collect()))
    }

    /// The files there are, by path, as if they were objects of their own. `here` are the files of
    /// this device, whose spelling is used where LiveSync sees no difference.
    pub fn files<'a>(&self, here: impl Iterator<Item = &'a String>) -> HashMap<String, Object> {
        let names: HashMap<String, &String> = here.map(|p| (self.id(p), p)).collect();
        let store = self.store.lock().unwrap();
        let mut files: HashMap<String, Object> = HashMap::new();
        for (id, versions) in &store.files {
            let Some(doc) = versions.file() else { continue };
            let object = Object { key: id.clone(), etag: doc.rev.clone(), size: doc.size.max(0.0) as u64 };
            let right = self.id(doc.path()) == *id;
            let path = names.get(id).map_or(doc.path(), |p| p.as_str());
            // Two entries for one file are left over from other settings.
            if right || !files.contains_key(path) {
                files.insert(path.to_owned(), object);
            }
        }
        files
    }

    pub fn conflicts(&self) -> Vec<Conflict> {
        let store = self.store.lock().unwrap();
        let conflict = |v: &Versions| {
            let mut standing = v.standing().into_iter().cloned();
            let first = standing.next()?;
            let others: Vec<Doc> = standing.collect();
            (!others.is_empty()).then(|| Conflict { path: first.path().to_owned(), first, others })
        };
        store.files.values().filter_map(conflict).collect()
    }

    /// What both versions come from, if it is still known.
    pub fn origin(&self, a: &Doc, b: &Doc) -> Option<Doc> {
        let store = self.store.lock().unwrap();
        let earlier = &store.files.get(&a.id)?.earlier;
        earlier.iter().filter(|d| a.follows(&d.rev) && b.follows(&d.rev) && !d.deleted).max_by_key(|d| generation(&d.rev).0).cloned()
    }

    fn piece(&self, client: &Client, id: &str) -> Result<String, Error> {
        for again in [false, true] {
            {
                let pieces = self.pieces.lock().unwrap();
                if let Some(&(at, length)) = pieces.at.get(id) {
                    let mut bytes = vec![0; length];
                    pieces.file.read_exact_at(&mut bytes, at).map_err(|e| Error::Other(e.to_string()))?;
                    return String::from_utf8(bytes).map_err(|e| Error::Other(e.to_string()));
                }
            }
            let name = {
                let store = self.store.lock().unwrap();
                store.pieces.get(id).and_then(|i| store.journals.get(*i as usize)).cloned()
            };
            match name {
                Some(name) if !again => _ = self.journal(client, &name)?,
                _ => break,
            }
        }
        Err(Error::Other("a part of it is missing in the bucket. Open it in Obsidian on the device it comes from, and sync there".into()))
    }

    pub fn read(&self, client: &Client, doc: &Doc) -> Result<Vec<u8>, Error> {
        let pieces = doc.children.iter().map(|id| self.piece(client, id)).collect::<Result<Vec<_>, _>>()?;
        let bytes = Format::join(doc.kind == "plain", &pieces).ok_or_else(|| Error::Other("it is stored in a form that is not supported".into()))?;
        if bytes.len() as f64 == doc.size { Ok(bytes) } else { Err(Error::Other("it is not whole in the bucket".into())) }
    }

    /// The contents, the version and the date.
    pub fn get(&self, client: &Client, object: &Object) -> Result<(Vec<u8>, String, Option<f64>), Error> {
        let doc = self.store.lock().unwrap().files.get(&object.key).and_then(Versions::file).cloned().filter(|d| d.rev == object.etag).ok_or(Error::Changed)?;
        Ok((self.read(client, &doc)?, doc.rev, (doc.mtime > 0.0).then_some(doc.mtime / 1000.0)))
    }

    /// Adds a version to the next journal. It is only there once that was sent.
    pub fn put(&self, path: &str, bytes: &[u8], mtime: f64, only: If) -> Result<String, Error> {
        let id = self.id(path);
        let parent = {
            let store = self.store.lock().unwrap();
            let versions = store.files.get(&id);
            match (only, versions.and_then(Versions::file)) {
                (If::Is(rev), Some(doc)) if doc.rev == rev => Some(doc.clone()),
                (If::New, None) => versions.and_then(|v| v.standing().first().copied().or(v.last.first())).cloned(),
                _ => return Err(Error::Changed),
            }
        };
        let (text, pieces) = self.format.split(path, bytes);
        let mtime = (mtime * 1000.0).floor();
        let doc = Doc {
            // Others see a new spelling as another file.
            path: parent.as_ref().filter(|p| !p.deleted && !p.gone).map_or(path, |p| p.path()).to_owned(),
            kind: if text { "plain" } else { "newnote" }.into(),
            ctime: parent.as_ref().map(|p| p.ctime).filter(|t| *t > 0.0).unwrap_or(mtime),
            children: pieces.iter().map(|p| p.0.clone()).collect(),
            size: bytes.len() as f64,
            id, mtime, ..Default::default()
        };
        self.write(parent.as_ref(), doc, pieces).map(|d| d.rev)
    }

    /// Adds a version after one that is perhaps not sent yet itself.
    pub fn replace(&self, doc: &Doc, bytes: &[u8], mtime: f64) -> Result<Doc, Error> {
        let (text, pieces) = self.format.split(doc.path(), bytes);
        let new = Doc {
            kind: if text { "plain" } else { "newnote" }.into(),
            children: pieces.iter().map(|p| p.0.clone()).collect(),
            size: bytes.len() as f64,
            mtime, ..doc.clone()
        };
        self.write(Some(doc), new, pieces)
    }

    pub fn has(&self, path: &str) -> bool {
        let id = self.id(path);
        self.store.lock().unwrap().files.get(&id).and_then(Versions::file).is_some() || self.outgoing.lock().unwrap().files.iter().any(|d| d.id == id)
    }

    /// Marks a file as deleted.
    pub fn delete(&self, object: &Object) -> Result<String, Error> {
        let parent = self.store.lock().unwrap().files.get(&object.key).and_then(Versions::file).cloned().filter(|d| d.rev == object.etag).ok_or(Error::Changed)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
        self.write(Some(&parent), Doc { deleted: true, mtime: now, ..parent.clone() }, Vec::new()).map(|d| d.rev)
    }

    /// Ends one side of a conflict.
    pub fn give_up(&self, doc: &Doc) -> Result<(), Error> {
        self.write(Some(doc), Doc { gone: true, ..doc.clone() }, Vec::new()).map(|_| ())
    }

    fn write(&self, parent: Option<&Doc>, mut doc: Doc, pieces: Vec<(String, String)>) -> Result<Doc, Error> {
        if let Some(problem) = self.format.problem() {
            return Err(Error::Fatal(problem.into()));
        }
        let before = parent.map(|p| p.revisions.clone()).unwrap_or_default();
        // The same change on two devices gets the same name, and is no conflict then.
        let what = serde_json::json!([before.ids.first(), doc.id, doc.path, doc.kind, doc.children, doc.size, doc.mtime, doc.deleted, doc.gone]).to_string();
        let name = crate::s3::hex(&Sha256::digest(what)[..16]);
        doc.revisions = Revisions { start: before.start + 1, ids: std::iter::once(name.clone()).chain(before.ids).take(REVISIONS).collect() };
        doc.rev = format!("{}-{name}", doc.revisions.start);
        let mut out = self.outgoing.lock().unwrap();
        if out.failed {
            return Err(Error::Fatal("The changes could not be sent".into()));
        }
        for (id, data) in pieces {
            if !self.store.lock().unwrap().pieces.contains_key(&id) && !out.pieces.contains(&id) {
                Format::write_piece(&id, &data, &mut out.records);
                out.pieces.insert(id);
            }
        }
        out.records.extend(serde_json::to_vec(&doc).map_err(|e| Error::Other(e.to_string()))?);
        out.records.push(b'\n');
        out.files.push(doc.clone());
        Ok(doc)
    }

    /// Sends what was written, if it is much or `all` is wanted.
    pub fn send(&self, client: &Client, all: bool) -> Result<(), Error> {
        let mut out = self.outgoing.lock().unwrap();
        if out.files.is_empty() || !all && out.records.len() < FULL.0 && out.files.len() < FULL.1 {
            return Ok(());
        }
        let rules = self.format.has_rules() && !self.store.lock().unwrap().rules;
        if rules {
            out.records.extend_from_slice(RULES_RECORD.as_bytes());
        }
        let result = self.send_now(client, &out.records);
        out.failed = result.is_err();
        let sent = std::mem::take(&mut *out);
        out.failed = sent.failed;
        let name = result?;
        self.proven.store(true, Ordering::Relaxed);
        {
            let mut store = self.store.lock().unwrap();
            store.add(&name, sent.files, sent.pieces.into_iter().collect());
            store.rules |= rules;
        }
        self.save().map_err(Error::Fatal)
    }

    fn send_now(&self, client: &Client, records: &[u8]) -> Result<String, Error> {
        let packed = self.format.pack(records);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        for later in 0..20 {
            let name = format!("{:013}-docs.jsonl.gz", now + later);
            match client.put(&format!("{}{name}", self.prefix), &packed, now as f64 / 1000.0, If::New) {
                Ok(_) => return Ok(name),
                // Another device took the same moment.
                Err(Error::Changed) => {}
                Err(e) => return Err(e),
            }
        }
        Err(Error::Other("The changes could not be sent, since other devices send all the time".into()))
    }

    /// Whether these versions are still to be sent.
    pub fn waiting(&self) -> BTreeSet<String> {
        self.outgoing.lock().unwrap().files.iter().map(|d| d.rev.clone()).collect()
    }

    fn save(&self) -> Result<(), String> {
        let mut store = self.store.lock().unwrap();
        if self.proven.load(Ordering::Relaxed) {
            store.fitted.clone_from(&self.password);
        }
        let json = serde_json::to_vec(&*store).map_err(|e| e.to_string())?;
        drop(store);
        let new = self.state.with_extension("new");
        File::create(&new).and_then(|mut f| f.write_all(&json)).and_then(|()| fs::rename(&new, &self.state)).map_err(|e| format!("Could not remember what was synced: {e}"))
    }
}

impl Store {
    fn add(&mut self, journal: &str, files: Vec<Doc>, pieces: Vec<String>) {
        let number = self.journals.len() as u32;
        self.journals.push(journal.to_owned());
        for id in pieces {
            self.pieces.entry(id).or_insert(number);
        }
        for doc in files {
            self.rules |= doc.id == RULES;
            // The end of a version does not always say what it was a version of.
            if doc.is_file() || doc.gone && self.files.contains_key(&doc.id) {
                self.files.entry(doc.id.clone()).or_default().add(doc);
            }
        }
    }
}
