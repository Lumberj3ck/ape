//! Syncs in the background, with a bucket or with Git.
//!
//! For Git, it keeps a vault that is a repository in step with its remote, using the installed
//! `git`.
//!
//! Notes never get conflict markers: where both sides changed the same lines, this side's note
//! stays, and the other one is put next to it.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use std::{env, fs, thread};
use vellum_sync::{Config, Run, Stop};

use crate::bucket;

/// A command that takes longer waits for something that will not come.
const PATIENCE: Duration = Duration::from_secs(300);

#[derive(Debug, Default, PartialEq)]
pub struct Done {
    /// Files that changed there, and here.
    pub received: usize,
    pub sent: usize,
    /// Notes that were kept in both versions: where the other one is now.
    pub copies: Vec<String>,
    /// Whether there is a remote. Without one, changes are only recorded.
    pub remote: bool,
}

impl Done {
    pub fn text(&self) -> String {
        let files = |n: usize| if n == 1 { "1 file".to_owned() } else { format!("{n} files") };
        let mut text = match (self.remote, self.received, self.sent) {
            (false, _, 0) => "Nothing new to record. This repository has no remote branch to sync with".to_owned(),
            (false, _, n) => format!("Recorded {} in Git. There is no remote branch to sync with", files(n)),
            (true, 0, 0) => "Everything is in sync".to_owned(),
            (true, got, sent) => format!("Synced: {} received, {} sent", files(got), files(sent)),
        };
        if !self.copies.is_empty() {
            text += &format!(". Changed on both sides, so the other version is in: {}", self.copies.join(", "));
        }
        text
    }
}

/// A sync that runs in the background, and how the last one went.
#[derive(Default)]
pub struct Sync {
    running: Option<(Receiver<Result<String, Stop>>, bool)>,
    started: Option<Instant>,
    /// How many files are done, and how many there are.
    progress: Arc<(AtomicUsize, AtomicUsize)>,
    stop: Arc<AtomicBool>,
    pub last: Option<Result<String, String>>,
}

pub enum How {
    Git,
    /// With a private folder to remember the last sync in, and whether many deletions are fine.
    Bucket { config: Config, state: PathBuf, delete_many: bool },
}

impl Drop for Sync {
    /// What is done so far is remembered.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Sync {
    /// What it is doing, if it is.
    pub fn text(&self) -> Option<String> {
        self.is_running().then(|| match (self.progress.0.load(Ordering::Relaxed), self.progress.1.load(Ordering::Relaxed)) {
            (_, 0..20) => "Syncing…".into(),
            (done, all) => format!("Syncing {done} of {all}…"),
        })
    }

    /// Makes the last sync seem older.
    #[cfg(test)]
    pub fn back_date(&mut self, by: Duration) {
        self.started = self.started.and_then(|s| s.checked_sub(by));
    }

    /// How long ago the last sync began.
    pub fn age(&self) -> Option<Duration> {
        self.started.map(|s| s.elapsed())
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn start(&mut self, root: &Path, how: How, asked: bool, wake: Arc<dyn Fn() + Send + std::marker::Sync>) {
        if self.is_running() {
            return;
        }
        let (sender, receiver) = channel();
        let root = root.to_owned();
        self.progress.1.store(0, Ordering::Relaxed);
        let (progress, stop) = (self.progress.clone(), self.stop.clone());
        thread::spawn(move || {
            let result = match how {
                How::Git => sync(&Git::new(&root)).map(|d| d.text()).map_err(Stop::Failed),
                How::Bucket { config, state, delete_many } => {
                    let show = |done: usize, all: usize| {
                        progress.0.store(done, Ordering::Relaxed);
                        progress.1.store(all, Ordering::Relaxed);
                        if done.is_multiple_of(16) {
                            wake();
                        }
                    };
                    let report = vellum_sync::run(&Run { config: &config, root: &root, state: &state, delete_many, progress: &show, stop: &stop });
                    report.and_then(|r| match r.failed.first() {
                        None => Ok(bucket::text(&r)),
                        Some((path, why)) => Err(Stop::Failed(format!("{path}: {why}{}", if r.failed.len() > 1 { format!(". The same goes for {} more files", r.failed.len() - 1) } else { String::new() }))),
                    })
                }
            };
            // The receiver is gone if the vault was closed.
            let _ = sender.send(result);
            wake();
        });
        (self.running, self.started) = (Some((receiver, asked)), Some(Instant::now()));
    }

    /// The result of a sync that has just ended, and whether the user asked for it.
    pub fn finished(&mut self) -> Option<(Result<String, Stop>, bool)> {
        let (receiver, asked) = self.running.as_ref()?;
        let result = match receiver.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(Stop::Failed("The sync ended unexpectedly".into())),
        };
        let asked = *asked;
        self.running = None;
        self.last = Some(result.clone().map_err(|e| match e {
            Stop::Failed(e) => e,
            Stop::Deletions { .. } => "Most files would be deleted, so it stopped to ask".into(),
        }));
        Some((result, asked))
    }

    /// How long until the next automatic sync.
    pub fn due_in(&self, minutes: u32) -> Duration {
        self.started.map_or(Duration::ZERO, |s| Duration::from_secs(u64::from(minutes) * 60).saturating_sub(s.elapsed()))
    }
}

struct Git {
    root: PathBuf,
    /// Extra settings from the environment.
    env: Vec<(&'static str, String)>,
}

impl Git {
    fn new(root: &Path) -> Git {
        let mut git = Git { root: root.to_owned(), env: Vec::new() };
        // Asking for a password would wait forever, since nobody sees the question.
        if env::var_os("GIT_SSH_COMMAND").is_none() && git.run(&["config", "core.sshCommand"]).is_err() {
            git.env.push(("GIT_SSH_COMMAND", "ssh -o BatchMode=yes".into()));
        }
        git
    }

    fn run(&self, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new("git");
        command.current_dir(&self.root).args(["-c", "core.quotePath=false"]).args(args);
        command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").env("LC_ALL", "C").envs(self.env.iter().map(|(k, v)| (k, v)));
        // Would lead to another repository than the one of the vault.
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(name);
        }
        // A group of its own, so that helpers such as ssh end with it.
        let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn();
        let mut child = child.map_err(|e| if e.kind() == io::ErrorKind::NotFound { "Git is not installed".to_owned() } else { format!("Could not start Git: {e}") })?;
        fn read(mut from: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
            thread::spawn(move || {
                let mut all = Vec::new();
                let _ = from.read_to_end(&mut all);
                all
            })
        }
        let (out, err) = (read(child.stdout.take().unwrap()), read(child.stderr.take().unwrap()));
        let started = Instant::now();
        let mut pause = Duration::from_millis(1);
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if started.elapsed() > PATIENCE {
                // Asked to end, Git removes its lock files.
                let _ = Command::new("kill").args(["-TERM", "--", &format!("-{}", child.id())]).status();
                let _ = child.wait();
                return Err(format!("“git {}” took too long and was stopped", args[0]));
            }
            thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(50));
        };
        let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        if status.success() {
            return Ok(String::from_utf8_lossy(&out).into_owned());
        }
        let text = [err, out].iter().map(|b| String::from_utf8_lossy(b).trim().to_owned()).find(|t| !t.is_empty()).unwrap_or_default();
        Err(format!("“git {}” failed. {text}", args[0]))
    }

    fn line(&self, args: &[&str]) -> Result<String, String> {
        self.run(args).map(|s| s.trim().to_owned())
    }

    /// Paths, as commands print them with `-z`.
    fn paths(&self, args: &[&str]) -> Result<Vec<String>, String> {
        Ok(self.run(args)?.split('\0').filter(|p| !p.is_empty()).map(str::to_owned).collect())
    }

    /// Paths in conflict, and which versions there are: 2 is this side's, and 3 the other's.
    fn conflicts(&self) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut all: Vec<(String, Vec<u8>)> = Vec::new();
        for entry in self.paths(&["ls-files", "--unmerged", "-z"])? {
            let Some((info, path)) = entry.split_once('\t') else { continue };
            let stage = info.bytes().last().unwrap_or(b'0') - b'0';
            match all.iter_mut().find(|(p, _)| p == path) {
                Some((_, stages)) => stages.push(stage),
                None => all.push((path.to_owned(), vec![stage])),
            }
        }
        Ok(all)
    }
}

fn sync(git: &Git) -> Result<Done, String> {
    let top = git.line(&["rev-parse", "--show-toplevel"]).map_err(|e| if e.contains("not a git repository") { "This vault is not a Git repository".to_owned() } else { e })?;
    if fs::canonicalize(&top).ok() != fs::canonicalize(&git.root).ok() {
        return Err(format!("The vault is only a part of the Git repository in {top}, so it is left alone"));
    }
    let open = git.conflicts()?;
    if !open.is_empty() {
        let names: Vec<_> = open.into_iter().map(|c| c.0).collect();
        return Err(format!("A merge is waiting to be finished in Git: {}", names.join(", ")));
    }

    let mut done = Done::default();
    git.run(&["add", "--all"])?;
    let changed = git.paths(&["diff", "--cached", "--name-only", "-z"])?.len();
    if changed > 0 {
        let now = jiff::ZonedDateTime::now();
        git.run(&["commit", "--quiet", "-m", &format!("Notes of {}", now.strftime("%Y-%m-%d %H:%M"))])?;
    }

    let branch = git.line(&["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
    let setting = |name: &str| git.line(&["config", &format!("branch.{branch}.{name}")]).ok().filter(|v| !v.is_empty());
    let (Some(remote), Some(theirs)) = (setting("remote"), setting("merge")) else {
        done.sent = changed;
        return Ok(done);
    };
    done.remote = true;
    // Someone else may send something between the two steps.
    for attempt in 0.. {
        git.run(&["fetch", "--quiet", &remote])?;
        // A new remote has no branch yet.
        let known = git.line(&["rev-parse", "--verify", "--quiet", "@{upstream}"]).is_ok();
        let ahead = |of: &str, than: &str| git.line(&["rev-list", "--count", of, &format!("^{than}")]).map(|n| n != "0");
        // Nor has a new repository a first commit.
        let before = git.line(&["rev-parse", "--verify", "--quiet", "HEAD"]).ok();
        match &before {
            None if !known => return Ok(done),
            None => {
                merge(git, &mut done)?;
                done.received += git.paths(&["ls-files", "-z"])?.len();
            }
            Some(before) if known && ahead("@{upstream}", "HEAD")? => {
                merge(git, &mut done)?;
                done.received += git.paths(&["diff", "--name-only", "-z", before, "HEAD"])?.len();
            }
            Some(_) => {}
        }
        if known && !ahead("HEAD", "@{upstream}")? {
            return Ok(done);
        }
        let sending = if known { git.paths(&["diff", "--name-only", "-z", "@{upstream}", "HEAD"])?.len() } else { git.paths(&["ls-files", "-z"])?.len() };
        match git.run(&["push", "--quiet", &remote, &format!("HEAD:{theirs}")]) {
            Ok(_) => {
                done.sent = sending;
                return Ok(done);
            }
            Err(e) if attempt == 2 || !(e.contains("fetch first") || e.contains("non-fast-forward")) => return Err(e),
            Err(_) => {}
        }
    }
    unreachable!()
}

fn merge(git: &Git, done: &mut Done) -> Result<(), String> {
    let Err(why) = git.run(&["merge", "--quiet", "--no-edit", "@{upstream}"]) else { return Ok(()) };
    let conflicts = git.conflicts()?;
    if conflicts.is_empty() {
        return Err(why);
    }
    let result = keep_both(git, &conflicts);
    if result.is_err() {
        // Back to how it was. The changes here are recorded already.
        git.run(&["merge", "--abort"])?;
    }
    done.copies.extend(result?);
    Ok(())
}

fn keep_both(git: &Git, conflicts: &[(String, Vec<u8>)]) -> Result<Vec<String>, String> {
    let mut copies = Vec::new();
    for (path, versions) in conflicts {
        let (ours, theirs) = (versions.contains(&2), versions.contains(&3));
        let file = git.root.join(path);
        // Settings of the app are not worth a second file.
        if ours && theirs && !path.starts_with('.') {
            git.run(&["checkout", "--theirs", "--", path])?;
            let copy = free_name(&git.root, path);
            fs::rename(&file, git.root.join(&copy)).map_err(|e| format!("Could not keep the other version of {path}: {e}"))?;
            copies.push(copy);
        }
        if ours {
            git.run(&["checkout", "--ours", "--", path])?;
        } else if theirs {
            // Deleted here and changed there: a change is worth more.
            git.run(&["checkout", "--theirs", "--", path])?;
        }
    }
    git.run(&["add", "--all"])?;
    git.run(&["commit", "--quiet", "--no-edit"])?;
    Ok(copies)
}

fn free_name(root: &Path, path: &str) -> String {
    let (folder, name) = path.rsplit_once('/').map_or((String::new(), path), |(f, n)| (format!("{f}/"), n));
    let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    let names = (1..).map(|n| if n == 1 { format!("{folder}{stem} (other version){end}") } else { format!("{folder}{stem} (other version {n}){end}") });
    names.into_iter().find(|n| !root.join(n).exists()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the settings of whoever runs the tests.
    fn git(root: PathBuf) -> Git {
        let name = |k| (k, "Test".to_owned());
        Git { root, env: vec![("GIT_CONFIG_GLOBAL", "/dev/null".into()), ("GIT_CONFIG_NOSYSTEM", "1".into()), name("GIT_AUTHOR_NAME"), name("GIT_COMMITTER_NAME"), name("GIT_AUTHOR_EMAIL"), name("GIT_COMMITTER_EMAIL")] }
    }

    /// Two copies of a vault with the same remote.
    fn two(d: &Path) -> [Git; 2] {
        let at = git(d.to_owned());
        at.run(&["init", "--quiet", "--bare", "-b", "main", "remote"]).unwrap();
        ["a", "b"].map(|n| {
            at.run(&["clone", "--quiet", "remote", n]).unwrap();
            let g = git(d.join(n));
            g.run(&["checkout", "--quiet", "-B", "main"]).unwrap();
            g.run(&["config", "branch.main.remote", "origin"]).unwrap();
            g.run(&["config", "branch.main.merge", "refs/heads/main"]).unwrap();
            g
        })
    }

    fn write(g: &Git, path: &str, text: &str) {
        fs::create_dir_all(g.root.join(path).parent().unwrap()).unwrap();
        fs::write(g.root.join(path), text).unwrap();
    }

    fn read(g: &Git, path: &str) -> String {
        fs::read_to_string(g.root.join(path)).unwrap()
    }

    #[test]
    fn changes_go_both_ways() {
        let d = tempfile::tempdir().unwrap();
        let [a, b] = two(d.path());
        write(&a, "Dir/Nöte.md", "one\ntwo\nthree\nfour\nfive\n");
        let s = sync(&a).unwrap();
        assert_eq!((s.received, s.sent, s.remote), (0, 1, true));
        assert_eq!(sync(&a).unwrap().text(), "Everything is in sync");
        assert_eq!(sync(&b).unwrap().received, 1);
        // Different lines of one note are put together.
        write(&a, "Dir/Nöte.md", "ONE\ntwo\nthree\nfour\nfive\n");
        write(&b, "Dir/Nöte.md", "one\ntwo\nthree\nfour\nFIVE\n");
        write(&b, "New.md", "new");
        sync(&a).unwrap();
        let s = sync(&b).unwrap();
        assert_eq!((s.received, s.sent, s.copies.len()), (1, 2, 0));
        sync(&a).unwrap();
        assert_eq!((read(&a, "Dir/Nöte.md"), read(&a, "New.md")), ("ONE\ntwo\nthree\nfour\nFIVE\n".into(), "new".into()));
    }

    #[test]
    fn nothing_is_lost_in_a_conflict() {
        let d = tempfile::tempdir().unwrap();
        let [a, b] = two(d.path());
        for f in ["Dir/Nöte.md", "Gone.md", "Kept.md", ".obsidian/app.json"] {
            write(&a, f, "start\n");
        }
        sync(&a).unwrap();
        sync(&b).unwrap();
        for (g, name) in [(&a, "a"), (&b, "b")] {
            write(g, "Dir/Nöte.md", &format!("from {name}\n"));
            write(g, ".obsidian/app.json", &format!("from {name}\n"));
        }
        write(&a, "Gone.md", "changed\n");
        fs::remove_file(b.root.join("Gone.md")).unwrap();
        fs::remove_file(a.root.join("Kept.md")).unwrap();
        write(&b, "Kept.md", "changed\n");
        sync(&a).unwrap();
        let s = sync(&b).unwrap();
        assert_eq!(s.copies, ["Dir/Nöte (other version).md"]);
        assert!(s.text().contains("Dir/Nöte (other version).md"));
        sync(&a).unwrap();
        for g in [&a, &b] {
            assert_eq!((read(g, "Dir/Nöte.md"), read(g, "Dir/Nöte (other version).md")), ("from b\n".into(), "from a\n".into()));
            assert_eq!((read(g, "Gone.md"), read(g, "Kept.md"), read(g, ".obsidian/app.json")), ("changed\n".into(), "changed\n".into(), "from b\n".into()));
            assert_eq!(g.run(&["status", "--porcelain"]).unwrap(), "");
        }
        write(&b, "Dir/Nöte.md", "x");
        assert_eq!(free_name(&b.root, "Dir/Nöte.md"), "Dir/Nöte (other version 2).md");
    }

    #[test]
    fn other_repositories_are_left_alone() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(sync(&git(d.path().to_owned())), Err("This vault is not a Git repository".into()));
        let top = git(d.path().to_owned());
        top.run(&["init", "--quiet"]).unwrap();
        write(&top, "notes/A.md", "a");
        assert!(sync(&git(d.path().join("notes"))).unwrap_err().contains("only a part"));
        assert!(top.run(&["rev-parse", "--verify", "HEAD"]).is_err(), "nothing was recorded");
        let s = sync(&top).unwrap();
        assert_eq!((s.sent, s.remote), (1, false));
        let [a, _] = two(&d.path().join("notes"));
        write(&a, "A.md", "a");
        a.run(&["remote", "set-url", "origin", "/nowhere"]).unwrap();
        assert!(sync(&a).unwrap_err().contains("fetch"));
        assert_eq!(a.line(&["log", "--format=%an"]).unwrap(), "Test", "recorded although it could not be sent");
    }
}
