//! Decides what to do with every file. What was there after the last sync is remembered, so a
//! file that is missing on one side is known to be deleted there or new on the other.
//!
//! Nothing is ever lost on purpose: a change wins over a deletion, notes changed on both sides
//! are merged or kept in both versions, and files deleted elsewhere go to `.trash`.

use crate::Config;
use crate::crypt::{Cipher, is_sealed};
use crate::livesync::LiveSync;
use crate::s3::{Client, Error, If, LARGEST, Object, hex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, io, thread};

/// Settings that belong to the notes. The others are about one device, or plugin code.
const SETTINGS: [&str; 4] = [".obsidian/daily-notes.json", ".obsidian/templates.json", ".obsidian/bookmarks.json", ".obsidian/types.json"];
/// Longer notes are not merged.
const TEXT: u64 = 1 << 20;
/// Files from this size on are not sent many at a time.
const LARGE: u64 = 4 << 20;

pub struct Run<'a> {
    pub config: &'a Config,
    /// The vault.
    pub root: &'a Path,
    /// A private folder to remember the last sync in, one for each vault.
    pub state: &'a Path,
    /// Whether to go on although most files would be deleted on one side.
    pub delete_many: bool,
    /// Is told how many files are done, and how many there are.
    pub progress: &'a (dyn Fn(usize, usize) + Sync),
    pub stop: &'a AtomicBool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub received: usize,
    pub sent: usize,
    pub deleted_here: usize,
    pub deleted_there: usize,
    /// Notes where changes from both sides came together.
    pub merged: Vec<String>,
    /// The other versions of notes that could not be merged.
    pub copies: Vec<String>,
    /// Files that are too large.
    pub skipped: Vec<String>,
    /// Files with names that cannot be read with this password.
    pub foreign: usize,
    pub failed: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// So many files would be deleted that it is probably a mistake.
    Deletions { here: usize, there: usize, of: usize },
    Failed(String),
}

impl<T: Into<String>> From<T> for Stop {
    fn from(e: T) -> Stop {
        Stop::Failed(e.into())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    /// What it was synced with. With another place, all of this means nothing.
    place: String,
    files: BTreeMap<String, Known>,
}

/// A file as it was on both sides after the last sync.
#[derive(Clone, Serialize, Deserialize)]
struct Known {
    #[serde(flatten)]
    here: Stat,
    hash: String,
    etag: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Stat {
    mtime: u64,
    size: u64,
}

impl Stat {
    fn of(path: &Path) -> io::Result<Stat> {
        let m = fs::symlink_metadata(path)?;
        if !m.is_file() {
            return Err(io::Error::other("there is something else with that name"));
        }
        let mtime = m.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Ok(Stat { mtime, size: m.len() })
    }

    fn seconds(self) -> f64 {
        self.mtime as f64 / 1e9
    }
}

enum Job<'a> {
    /// Gets a file that is new or changed there, in place of the one here.
    Pull(&'a Object, Option<Stat>),
    Push(Stat, Option<&'a str>),
    /// It changed on both sides, or is on both without being known.
    Both(&'a Object, Stat),
    DeleteHere(Stat),
    DeleteThere(&'a Object),
}

struct Worker<'a> {
    run: &'a Run<'a>,
    client: Client,
    cipher: Option<Cipher>,
    /// If the bucket is one of LiveSync, everything about it.
    live: Option<LiveSync>,
    prefix: String,
    known: Mutex<State>,
    /// What to remember once it was really sent, by the new version.
    waiting: Mutex<Vec<(String, String, Option<Known>)>>,
    report: Mutex<Report>,
    /// Something changed in the meantime, so another look is needed.
    again: AtomicBool,
    fatal: Mutex<Option<String>>,
    saved: Mutex<Instant>,
}

pub fn run(run: &Run) -> Result<Report, Stop> {
    if !run.config.is_complete() {
        return Err("The bucket is not set up yet".into());
    }
    fs::DirBuilder::new().recursive(true).mode(0o700).create(run.state).map_err(|e| format!("Could not create {}: {e}", run.state.display()))?;
    let lock = fs::File::create(run.state.join("lock")).map_err(|e| e.to_string())?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Err("This vault is being synced already".into()),
        // Android has no such locks here, but also no second process that could get at the state.
        Err(fs::TryLockError::Error(e)) if e.kind() == std::io::ErrorKind::Unsupported => {}
        Err(fs::TryLockError::Error(e)) => return Err(format!("Could not lock {}: {e}", run.state.display()).into()),
    }
    let config = run.config;
    let folder = config.folder.trim().trim_matches('/');
    if folder.split('/').any(|p| p == "." || p == "..") {
        return Err("The folder in the bucket is not valid".into());
    }
    let client = Client::new(config)?;
    let address = format!("{} {}", config.endpoint.trim().trim_end_matches('/'), config.bucket.trim());
    let mut place = format!("1 {address} {folder} {}", !config.password.is_empty());
    let known = fs::read(run.state.join("state.json")).ok().and_then(|b| serde_json::from_slice::<State>(&b).ok());
    let live = if known.as_ref().is_some_and(|s| s.place == place && !s.files.is_empty()) { None } else { LiveSync::open(&client, folder, &config.password, run.state)? };
    if let Some(live) = &live {
        live.receive(&client, run.progress, run.stop)?;
        place = format!("livesync {address} {}", live.place());
    }
    let known = known.filter(|s| s.place == place);
    let cipher = (live.is_none() && !config.password.is_empty()).then(|| Cipher::new(&config.password));
    let worker = Worker {
        run, client, cipher, live,
        waiting: Mutex::default(),
        prefix: if folder.is_empty() { String::new() } else { format!("{folder}/") },
        known: Mutex::new(known.unwrap_or(State { place, files: BTreeMap::new() })),
        report: Mutex::default(),
        again: AtomicBool::new(false),
        fatal: Mutex::new(None),
        saved: Mutex::new(Instant::now()),
    };
    let mut result = Ok(());
    for round in 0..4 {
        worker.again.store(false, Ordering::Relaxed);
        worker.waiting.lock().unwrap().clear();
        worker.report.lock().unwrap().failed.clear();
        result = worker.pass(round > 0);
        if result.is_err() || !worker.again.load(Ordering::Relaxed) {
            break;
        }
    }
    worker.save()?;
    worker.forget_texts();
    result?;
    let mut report = worker.report.into_inner().unwrap();
    report.merged.sort();
    report.copies.sort();
    report.failed.sort();
    Ok(report)
}

impl Worker<'_> {
    fn pass(&self, again: bool) -> Result<(), Stop> {
        let mut here = scan(self.run.root).map_err(|e| format!("Could not read the vault: {e}"))?;
        let there = match &self.live {
            Some(live) => self.list_live(live, &mut here, again)?,
            None => self.list()?,
        };
        let known = self.known.lock().unwrap().files.clone();
        let paths: BTreeSet<&String> = here.keys().chain(there.keys()).chain(known.keys()).collect();
        let mut jobs: Vec<(&str, u64, Job)> = Vec::new();
        let mut gone = Vec::new();
        let (mut delete_here, mut delete_there) = (0, 0);
        let mut skipped = Vec::new();
        for path in paths {
            let (l, r, k) = (here.get(path).copied(), there.get(path), known.get(path));
            let size = l.map_or(0, |l| l.size).max(r.map_or(0, |r| r.size));
            if size > LARGEST {
                skipped.push(path.clone());
                continue;
            }
            // Something that is not a plain file is neither synced nor missing.
            if l.is_none() && self.run.root.join(path).symlink_metadata().is_ok() {
                continue;
            }
            let same_there = |k: &Known| r.is_some_and(|r| r.etag == k.etag);
            let job = match (l, r, k) {
                (None, None, _) => {
                    gone.push(path);
                    continue;
                }
                (Some(l), Some(r), None) => Job::Both(r, l),
                (None, Some(r), Some(k)) if same_there(k) => {
                    delete_there += 1;
                    Job::DeleteThere(r)
                }
                (None, Some(r), _) => Job::Pull(r, None),
                (Some(l), None, None) => Job::Push(l, None),
                (Some(l), r, Some(k)) => match (self.unchanged(path, l, k), r) {
                    (true, Some(_)) if same_there(k) => continue,
                    (true, Some(r)) => Job::Pull(r, Some(l)),
                    (true, None) => {
                        delete_here += 1;
                        Job::DeleteHere(l)
                    }
                    (false, Some(_)) if same_there(k) => Job::Push(l, Some(&k.etag)),
                    (false, Some(r)) => Job::Both(r, l),
                    (false, None) => Job::Push(l, None),
                },
            };
            jobs.push((path, size, job));
        }
        let of = known.len();
        let many = |n: usize| n >= 3 && n * 2 > of;
        if !self.run.delete_many && (many(delete_here) || many(delete_there)) {
            return Err(Stop::Deletions { here: delete_here, there: delete_there, of });
        }
        self.report.lock().unwrap().skipped = skipped;
        {
            let mut state = self.known.lock().unwrap();
            gone.into_iter().for_each(|p| _ = state.files.remove(p));
        }

        let (large, small): (Vec<_>, Vec<_>) = jobs.into_iter().partition(|j| j.1 >= LARGE);
        let (done, total) = (AtomicUsize::new(0), large.len() + small.len());
        for (jobs, threads) in [(&small, 10), (&large, 2)] {
            let next = AtomicUsize::new(0);
            thread::scope(|s| {
                for _ in 0..threads.min(jobs.len()) {
                    s.spawn(|| {
                        while !self.run.stop.load(Ordering::Relaxed) && self.fatal.lock().unwrap().is_none()
                            && let Some((path, _, job)) = jobs.get(next.fetch_add(1, Ordering::Relaxed))
                        {
                            self.work(path, job);
                            (self.run.progress)(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                        }
                    });
                }
            });
        }
        if let Some(e) = self.fatal.lock().unwrap().take() {
            return Err(e.into());
        }
        if self.run.stop.load(Ordering::Relaxed) {
            return Err("The sync was stopped".into());
        }
        Ok(self.send(true).map_err(|e| e.to_string())?)
    }

    /// Sends what waits in LiveSync's next journal, and remembers it only then.
    fn send(&self, all: bool) -> Result<(), Error> {
        let Some(live) = &self.live else { return Ok(()) };
        live.send(&self.client, all)?;
        let mut waiting = self.waiting.lock().unwrap();
        if waiting.is_empty() {
            return Ok(());
        }
        let unsent = live.waiting();
        let mut state = self.known.lock().unwrap();
        waiting.retain(|(path, version, known)| {
            if unsent.contains(version) {
                return true;
            }
            match known {
                Some(k) => _ = state.files.insert(path.clone(), k.clone()),
                None => _ = state.files.remove(path),
            }
            false
        });
        Ok(())
    }

    /// The files in a bucket of LiveSync. Takes those out of `here` that it cannot keep apart.
    fn list_live(&self, live: &LiveSync, here: &mut HashMap<String, Stat>, again: bool) -> Result<HashMap<String, Object>, Stop> {
        if again {
            live.receive(&self.client, self.run.progress, self.run.stop)?;
        }
        // It keeps settings apart from files.
        here.retain(|path, _| !path.starts_with('.'));
        {
            let state = self.known.lock().unwrap();
            let mut paths: Vec<&String> = here.keys().collect();
            paths.sort_by_key(|p| (!state.files.contains_key(*p), *p));
            let mut names: HashMap<String, &String> = HashMap::new();
            let mut same = Vec::new();
            for path in paths {
                match names.entry(live.id(path)) {
                    std::collections::hash_map::Entry::Vacant(e) => _ = e.insert(path),
                    std::collections::hash_map::Entry::Occupied(e) => same.push((path.clone(), format!("LiveSync cannot keep it apart from “{}”. Rename one of them", e.get()))),
                }
            }
            for (path, _) in &same {
                here.remove(path);
            }
            self.report.lock().unwrap().failed.extend(same);
        }
        if self.settle(live)? {
            self.send(true).map_err(|e| e.to_string())?;
        }
        Ok(live.files(here.keys()).into_iter().filter(|(path, _)| is_wanted(path) && !path.starts_with('.')).collect())
    }

    /// Brings together what devices wrote at the same time, or keeps both.
    fn settle(&self, live: &LiveSync) -> Result<bool, Stop> {
        let mut settled = false;
        for conflict in live.conflicts() {
            let fatal = |e: Error| match e {
                Error::Fatal(e) => Err(Stop::Failed(e)),
                // Such as a part that is still on its way. The next sync tries again.
                _ => Ok(()),
            };
            let (path, mut first) = (conflict.path, conflict.first);
            for other in conflict.others {
                let result = (|| {
                    if other.deleted || other.children == first.children {
                        return live.give_up(&other);
                    }
                    let (ours, theirs) = (live.read(&self.client, &first)?, live.read(&self.client, &other)?);
                    if ours == theirs {
                        return live.give_up(&other);
                    }
                    let origin = live.origin(&first, &other).and_then(|o| live.read(&self.client, &o).ok());
                    if is_text(&path, ours.len().max(theirs.len()) as u64) && let Some(text) = merge_bytes(&path, origin.as_deref(), &ours, &theirs) {
                        first = live.replace(&first, text.as_bytes(), first.mtime.max(other.mtime))?;
                        live.give_up(&other)?;
                        self.report.lock().unwrap().merged.push(path.clone());
                        return Ok(());
                    }
                    let copy = other_name(&path, |p| self.run.root.join(p).symlink_metadata().is_err() && !live.has(p));
                    live.put(&copy, &theirs, other.mtime / 1000.0, If::New)?;
                    live.give_up(&other)?;
                    self.report.lock().unwrap().copies.push(copy);
                    Ok(())
                })();
                match result {
                    Ok(()) => settled = true,
                    Err(e) => fatal(e)?,
                }
            }
        }
        Ok(settled)
    }

    /// The files in the bucket, by their real names.
    fn list(&self) -> Result<HashMap<String, Object>, Stop> {
        let mut files = HashMap::new();
        let (mut readable, mut foreign) = (0, 0);
        for object in self.client.list(&self.prefix).map_err(|e| e.to_string())? {
            let name = object.key.strip_prefix(&self.prefix).unwrap_or_default();
            // Folders, and notes that old versions of the plugin made for themselves.
            if name.is_empty() || name.ends_with('/') || name.starts_with("_remotely-save-metadata") {
                continue;
            }
            // Without their settings nobody can say how to read these.
            if name.ends_with("-docs.jsonl.gz") && name.len() == 13 + "-docs.jsonl.gz".len() {
                return Err("There are notes of LiveSync in the bucket, but not its settings. Sync once in Obsidian first".into());
            }
            let path = match &self.cipher {
                Some(c) => c.open_path(name),
                None => Some(name.to_owned()),
            };
            let Some(path) = path else {
                foreign += 1;
                continue;
            };
            readable += 1;
            if is_wanted(&path) {
                files.insert(path, object);
            }
        }
        if readable == 0 && foreign > 0 {
            return Err("The password does not fit to what is in the bucket, or the files there are not from Remotely Save, rclone or LiveSync".into());
        }
        self.report.lock().unwrap().foreign = foreign;
        Ok(files)
    }

    fn unchanged(&self, path: &str, now: Stat, known: &Known) -> bool {
        if now == known.here {
            return true;
        }
        // Copied or touched, perhaps with the same text.
        let same = now.size == known.here.size && fs::read(self.run.root.join(path)).is_ok_and(|b| hash(&b) == known.hash);
        if same && let Some(k) = self.known.lock().unwrap().files.get_mut(path) {
            k.here = now;
        }
        same
    }

    fn work(&self, path: &str, job: &Job) {
        let result = match job {
            Job::Pull(r, was) => self.pull(path, r, *was),
            Job::Push(l, etag) => self.push(path, *l, etag.map_or(If::New, If::Is)),
            Job::Both(r, l) => self.both(path, r, *l),
            Job::DeleteHere(l) => self.delete_here(path, *l),
            Job::DeleteThere(r) => self.delete_there(path, r),
        };
        let result = result.and_then(|()| self.send(false));
        match result {
            Ok(()) => {}
            // The next look will show what there is now.
            Err(Error::Changed | Error::Missing) => {
                self.again.store(true, Ordering::Relaxed);
                self.report.lock().unwrap().failed.push((path.to_owned(), "it keeps changing".into()));
            }
            Err(Error::Fatal(e)) => *self.fatal.lock().unwrap() = Some(e),
            Err(Error::Other(e)) => self.report.lock().unwrap().failed.push((path.to_owned(), e)),
        }
        let mut saved = self.saved.lock().unwrap();
        if saved.elapsed() > Duration::from_secs(5) {
            *saved = Instant::now();
            // At the end it is tried again, and then told.
            let _ = self.save();
        }
    }

    fn delete_there(&self, path: &str, object: &Object) -> Result<(), Error> {
        match &self.live {
            Some(live) => {
                let version = live.delete(object)?;
                self.waiting.lock().unwrap().push((path.to_owned(), version, None));
            }
            None => {
                self.client.delete(&object.key, &object.etag)?;
                self.known.lock().unwrap().files.remove(path);
            }
        }
        self.report.lock().unwrap().deleted_there += 1;
        Ok(())
    }

    fn key(&self, path: &str) -> String {
        self.prefix.clone() + &self.cipher.as_ref().map_or(path.to_owned(), |c| c.seal_path(path))
    }

    /// What is there now, with its version and date.
    fn get(&self, object: &Object) -> Result<(Vec<u8>, String, Option<f64>), Error> {
        if let Some(live) = &self.live {
            return live.get(&self.client, object);
        }
        let got = self.client.get(&object.key)?;
        let bytes = match &self.cipher {
            Some(c) => c.open(&got.bytes).map_err(|e| Error::Other(format!("Could not read it: {e}")))?,
            None if is_sealed(&got.bytes) => return Err(Error::Fatal("The files in the bucket are encrypted. Enter their password".into())),
            None => got.bytes,
        };
        Ok((bytes, got.etag, got.mtime))
    }

    fn put(&self, path: &str, bytes: &[u8], mtime: f64, only: If) -> Result<String, Error> {
        if let Some(live) = &self.live {
            return live.put(path, bytes, mtime, only);
        }
        match &self.cipher {
            Some(c) => self.client.put(&self.key(path), &c.seal(bytes), mtime, only),
            None => self.client.put(&self.key(path), bytes, mtime, only),
        }
    }

    /// Reads a file, if it is still the one that was seen.
    fn read(&self, path: &str, seen: Stat) -> Result<Vec<u8>, Error> {
        let file = self.run.root.join(path);
        let bytes = fs::read(&file).map_err(local)?;
        if Stat::of(&file).ok() == Some(seen) && bytes.len() as u64 == seen.size { Ok(bytes) } else { Err(Error::Changed) }
    }

    fn pull(&self, path: &str, object: &Object, was: Option<Stat>) -> Result<(), Error> {
        let (bytes, etag, mtime) = self.get(object)?;
        let here = self.write(path, &bytes, mtime, was)?;
        self.remember(path, here, &bytes, etag);
        self.report.lock().unwrap().received += 1;
        Ok(())
    }

    fn push(&self, path: &str, seen: Stat, only: If) -> Result<(), Error> {
        let bytes = self.read(path, seen)?;
        let etag = self.put(path, &bytes, seen.seconds(), only)?;
        self.remember(path, seen, &bytes, etag);
        self.report.lock().unwrap().sent += 1;
        Ok(())
    }

    fn both(&self, path: &str, object: &Object, seen: Stat) -> Result<(), Error> {
        let ours = self.read(path, seen)?;
        let (theirs, etag, mtime) = self.get(object)?;
        if ours == theirs {
            self.remember(path, seen, &ours, etag);
            return Ok(());
        }
        if let Some(text) = self.merged(path, &ours, &theirs) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            // First there. If writing here fails, the next sync merges the rest.
            let etag = self.put(path, text.as_bytes(), now, If::Is(&etag))?;
            let here = self.write(path, text.as_bytes(), Some(now), Some(seen))?;
            self.remember(path, here, text.as_bytes(), etag);
            self.report.lock().unwrap().merged.push(path.to_owned());
            return Ok(());
        }
        // A second file with settings would help nobody.
        if !path.starts_with('.') {
            let copy = other_name(path, |p| match fs::read(self.run.root.join(p)) {
                Ok(b) if b == theirs => true,
                _ => self.run.root.join(p).symlink_metadata().is_err(),
            });
            if self.run.root.join(&copy).symlink_metadata().is_err() {
                self.write(&copy, &theirs, mtime, None)?;
                self.report.lock().unwrap().copies.push(copy);
                // So that it is sent as well.
                self.again.store(true, Ordering::Relaxed);
            }
        }
        let etag = self.put(path, &ours, seen.seconds(), If::Is(&etag))?;
        self.remember(path, seen, &ours, etag);
        self.report.lock().unwrap().sent += 1;
        Ok(())
    }

    /// Both changes in one text, if they are in different places.
    fn merged(&self, path: &str, ours: &[u8], theirs: &[u8]) -> Option<String> {
        if !is_text(path, ours.len().max(theirs.len()) as u64) {
            return None;
        }
        let was = self.known.lock().unwrap().files.get(path).map(|k| k.hash.clone());
        let was = match was {
            Some(hash) => Some(fs::read(self.run.state.join("texts").join(hash)).ok()?),
            None => None,
        };
        merge_bytes(path, was.as_deref(), ours, theirs)
    }

    fn delete_here(&self, path: &str, seen: Stat) -> Result<(), Error> {
        let file = self.run.root.join(path);
        if Stat::of(&file).ok() != Some(seen) {
            return Err(Error::Changed);
        }
        let trash = self.run.root.join(".trash");
        let name = other_name(path, |p| trash.join(p).symlink_metadata().is_err());
        let name = if trash.join(path).symlink_metadata().is_err() { path.to_owned() } else { name };
        let to = trash.join(name);
        self.folder(to.parent().unwrap())?;
        fs::rename(&file, to).map_err(local)?;
        // Folders that are empty now. Those that are not stay.
        for folder in file.ancestors().skip(1).take_while(|f| *f != self.run.root) {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        self.known.lock().unwrap().files.remove(path);
        self.report.lock().unwrap().deleted_here += 1;
        Ok(())
    }

    /// Creates a folder, unless a link leads out of the vault on the way there.
    fn folder(&self, folder: &Path) -> Result<(), Error> {
        let there = folder.ancestors().find(|p| p.symlink_metadata().is_ok()).ok_or(Error::Missing)?;
        let inside = there.canonicalize().and_then(|t| Ok(t.starts_with(self.run.root.canonicalize()?))).map_err(local)?;
        if !inside {
            return Err(Error::Other("its folder is a link to a place outside the vault".into()));
        }
        fs::create_dir_all(folder).map_err(local)
    }

    /// Replaces a file in one step, if it is still the one that was seen.
    fn write(&self, path: &str, bytes: &[u8], mtime: Option<f64>, seen: Option<Stat>) -> Result<Stat, Error> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let file = self.run.root.join(path);
        let folder = file.parent().unwrap();
        self.folder(folder)?;
        let temporary = folder.join(format!(".{}-{}.vellum", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let result = (|| {
            let mut out = fs::File::create_new(&temporary).map_err(local)?;
            io::Write::write_all(&mut out, bytes).map_err(local)?;
            if let Ok(old) = fs::metadata(&file) {
                out.set_permissions(old.permissions()).map_err(local)?;
            }
            if let Some(time) = mtime.filter(|t| (0.0..1e11).contains(t)).map(|t| UNIX_EPOCH + Duration::from_micros((t * 1e6).round() as u64)) {
                let _ = out.set_modified(time);
            }
            out.sync_all().map_err(local)?;
            let now = match file.symlink_metadata() {
                Ok(_) => Some(Stat::of(&file).map_err(local)?),
                Err(_) => None,
            };
            if now != seen {
                return Err(Error::Changed);
            }
            fs::rename(&temporary, &file).map_err(local)?;
            Stat::of(&file).map_err(local)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn remember(&self, path: &str, here: Stat, bytes: &[u8], etag: String) {
        let hash = hash(bytes);
        if is_text(path, bytes.len() as u64) {
            let texts = self.run.state.join("texts");
            let file = texts.join(&hash);
            if !file.exists() {
                // Without it, the note is kept in both versions instead of merged.
                let _ = fs::create_dir_all(&texts).and_then(|()| fs::write(&file, bytes));
            }
        }
        let known = Known { here, hash, etag };
        if self.live.is_some() {
            self.waiting.lock().unwrap().push((path.to_owned(), known.etag.clone(), Some(known)));
        } else {
            self.known.lock().unwrap().files.insert(path.to_owned(), known);
        }
    }

    fn save(&self) -> Result<(), String> {
        let json = serde_json::to_vec(&*self.known.lock().unwrap()).map_err(|e| e.to_string())?;
        let (file, temporary) = (self.run.state.join("state.json"), self.run.state.join(format!("state.{:?}.new", thread::current().id())));
        fs::write(&temporary, json).and_then(|()| fs::rename(&temporary, &file)).map_err(|e| format!("Could not remember what was synced: {e}"))
    }

    /// Removes the texts of versions that are no longer the last.
    fn forget_texts(&self) {
        let state = self.known.lock().unwrap();
        let needed: HashSet<&str> = state.files.values().map(|k| k.hash.as_str()).collect();
        for file in fs::read_dir(self.run.state.join("texts")).into_iter().flatten().flatten() {
            if file.file_name().to_str().is_none_or(|n| !needed.contains(n)) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

fn local(e: io::Error) -> Error {
    if e.kind() == io::ErrorKind::NotFound { Error::Changed } else { Error::Other(e.to_string()) }
}

fn hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn is_text(path: &str, size: u64) -> bool {
    path.ends_with(".md") && size <= TEXT
}

/// Whether a note is called after a day.
fn is_day(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md");
    name.chars().filter(char::is_ascii_digit).count() >= 6 && name.chars().all(|c| c.is_ascii_digit() || "-_. ".contains(c))
}

/// Whether a path is synced at all. Also refuses those that would lead out of the vault.
fn is_wanted(path: &str) -> bool {
    SETTINGS.contains(&path) || path.split('/').all(|p| !p.is_empty() && !p.starts_with('.')) && !path.contains(|c: char| c == '\\' || c.is_control())
}

/// Both changes in one text, if they are in different places of what was there before.
fn merge_bytes(path: &str, was: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> Option<String> {
    let (ours, theirs) = (std::str::from_utf8(ours).ok()?, std::str::from_utf8(theirs).ok()?);
    match was {
        Some(was) => merge(std::str::from_utf8(was).ok()?, ours, theirs),
        // Two devices began the same day's note.
        None if is_day(path) => {
            let same: usize = ours.split_inclusive('\n').zip(theirs.split_inclusive('\n')).take_while(|(a, b)| a == b && a.ends_with('\n')).map(|(a, _)| a.len()).sum();
            join(&ours[..same], &ours[same..], &theirs[same..])
        }
        None => None,
    }
}

fn merge(was: &str, ours: &str, theirs: &str) -> Option<String> {
    diffy::merge(was, ours, theirs).ok().or_else(|| join(was, ours.strip_prefix(was)?, theirs.strip_prefix(was)?))
}

/// Two things that were added at the end, one after the other.
fn join(was: &str, ours: &str, theirs: &str) -> Option<String> {
    let new_line = was.is_empty() || was.ends_with('\n') || ours.starts_with('\n') && theirs.starts_with('\n');
    let between = if ours.is_empty() || ours.ends_with('\n') || theirs.starts_with('\n') { "" } else { "\n" };
    new_line.then(|| format!("{was}{ours}{between}{theirs}"))
}

/// The first name for another version of a file that fits.
fn other_name(path: &str, fits: impl Fn(&str) -> bool) -> String {
    let start = path.rfind('/').map_or(0, |i| i + 1);
    let end = path[start..].rfind('.').filter(|i| *i > 0).map_or(path.len(), |i| start + i);
    let (name, extension) = path.split_at(end);
    let names = (1..).map(|n| if n == 1 { format!("{name} (other version){extension}") } else { format!("{name} (other version {n}){extension}") });
    names.into_iter().find(|n| fits(n)).unwrap()
}

/// All files that are synced. Fails if any folder cannot be read, since its files would look
/// deleted.
fn scan(root: &Path) -> io::Result<HashMap<String, Stat>> {
    let mut files = HashMap::new();
    let mut folders: Vec<(PathBuf, String)> = vec![(root.to_owned(), String::new())];
    while let Some((folder, path)) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let (name, kind) = (entry.file_name(), entry.file_type()?);
            let Some(name) = name.to_str() else { continue };
            let path = format!("{path}{name}");
            if kind.is_dir() && (!name.starts_with('.') || path == ".obsidian") {
                folders.push((entry.path(), path + "/"));
            } else if kind.is_file() && is_wanted(&path) {
                match Stat::of(&entry.path()) {
                    Ok(stat) => _ = files.insert(path, stat),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_merged() {
        let is = |was: &str, ours: &str, theirs: &str, want: Option<&str>| assert_eq!(merge(was, ours, theirs).as_deref(), want);
        is("a\nb\nc\nd\ne\n", "A\nb\nc\nd\ne\n", "a\nb\nc\nd\nE\n", Some("A\nb\nc\nd\nE\n"));
        is("a\n", "b\n", "c\n", None);
        is("x\n", "x\n- one\n", "x\n- two\n", Some("x\n- one\n- two\n"));
        is("x\n", "x\n- one", "x\n- two", Some("x\n- one\n- two"));
        is("x", "x\n- one", "x\n- two", Some("x\n- one\n- two"));
        is("hel", "hello", "help", None);
    }

    #[test]
    fn paths() {
        for good in ["a.md", "a b/ü.png", ".obsidian/bookmarks.json"] {
            assert!(is_wanted(good), "{good}");
        }
        for bad in ["", "/etc/x", "../x", "a/../../x", "a//b", ".git/config", "a/.hidden", ".obsidian/plugins/x/main.js", ".obsidian/../../daily-notes.json", "a\\b", "a\nb"] {
            assert!(!is_wanted(bad), "{bad}");
        }
        assert!(is_day("Daily/2026-12-25.md") && is_day("20261225.md") && !is_day("Plan 2026.md") && !is_day("2026.md"));
        assert_eq!(other_name("a.b/c.d.md", |n| n.contains('2')), "a.b/c.d (other version 2).md");
        assert_eq!(other_name("a.b/c", |_| true), "a.b/c (other version)");
    }
}
