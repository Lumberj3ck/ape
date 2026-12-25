//! Starts and talks to the plugin window, a separate program that is only used on request.

use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::{env, thread};

#[derive(Default)]
struct Shared {
    /// Ids and names of the commands that plugins offer.
    commands: Vec<(String, String)>,
    ended: bool,
    /// Files that were printed since the app last asked.
    printed: Vec<(String, bool)>,
}

/// The window closes by itself, after saving, when this is dropped.
pub struct Host {
    input: ChildStdin,
    shared: Arc<Mutex<Shared>>,
    pub full_access: bool,
}

impl Host {
    pub fn start(vault: &Path, full_access: bool, wake: Arc<dyn Fn() + Send + Sync>) -> io::Result<Host> {
        let mut command = Command::new(program());
        command.arg("--with-app").stdin(Stdio::piped()).stdout(Stdio::piped());
        if full_access {
            command.arg("--full-access");
        }
        let mut child = command.arg("--").arg(vault).spawn()?;
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let theirs = shared.clone();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                if let Some(list) = message["commands"].as_array() {
                    let text = |v: &Value| v.as_str().map(str::to_owned);
                    theirs.lock().unwrap().commands = list.iter().filter_map(|c| Some((text(&c["id"])?, text(&c["name"])?))).collect();
                    wake();
                }
                if let Some(file) = message["printed"].as_str() {
                    theirs.lock().unwrap().printed.push((file.to_owned(), message["ok"] == true));
                    wake();
                }
            }
            let _ = child.wait();
            theirs.lock().unwrap().ended = true;
            wake();
        });
        Ok(Host { input, shared, full_access })
    }

    pub fn ended(&self) -> bool {
        self.shared.lock().unwrap().ended
    }

    pub fn commands(&self) -> Vec<(String, String)> {
        self.shared.lock().unwrap().commands.clone()
    }

    pub fn open(&mut self, path: &str) -> io::Result<()> {
        self.send(json!({ "open": path }))
    }

    pub fn run(&mut self, command: &str) -> io::Result<()> {
        self.send(json!({ "run": command }))
    }

    /// Prints a note to a PDF file.
    pub fn pdf(&mut self, note: &str, to: &Path) -> io::Result<()> {
        self.send(json!({ "pdf": note, "to": to }))
    }

    /// A file that was asked for, and whether it is there now.
    pub fn printed(&self) -> Option<(String, bool)> {
        self.shared.lock().unwrap().printed.pop()
    }

    pub fn present(&mut self) -> io::Result<()> {
        self.send(json!({ "present": true }))
    }

    fn send(&mut self, message: Value) -> io::Result<()> {
        writeln!(self.input, "{message}")?;
        self.input.flush()
    }
}

/// Installed next to this program, or found through PATH.
fn program() -> PathBuf {
    let beside = env::current_exe().ok().map(|p| p.with_file_name("vellum-plugins")).filter(|p| p.is_file());
    beside.unwrap_or_else(|| "vellum-plugins".into())
}
