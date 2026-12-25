//! Vellum's own plugins: small WebAssembly programs in `.vellum/addons/<id>/` of a vault. They
//! run inside this program, but can only use what it hands to them.
//!
//! `addon.json` says what an add-on offers, so that nothing is loaded until it is used:
//! `{"id", "name", "version", "commands": [{"id", "name"}], "blocks": ["lang"], "permissions": ["read", "write"]}`.
//!
//! `addon.wasm` exports `memory`, `alloc(length) -> address` and `run(address, length) -> i64`.
//! `run` gets JSON and answers with JSON, whose address and length are the upper and lower
//! halves of the result. It may import `vellum.call`, which has the same form as `run`.

use crate::workspace::Workspace;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::{fs, io};
use vellum_core::{Block, Index, document};
use wasmi::{Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder};

/// Instructions one call may take. Blocks are drawn with the rest of a note, so they get less.
const COMMAND_WORK: u64 = 800_000_000;
const BLOCK_WORK: u64 = 80_000_000;
const MEMORY: usize = 64 << 20;
/// The longest message in either direction.
const MESSAGE: usize = 16 << 20;

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub commands: Vec<Command>,
    /// Languages of code blocks that it draws.
    pub blocks: Vec<String>,
    pub permissions: Vec<String>,
}

impl Default for Manifest {
    fn default() -> Manifest {
        Manifest { id: String::new(), name: String::new(), version: "0".into(), commands: vec![], blocks: vec![], permissions: vec![] }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Command {
    pub id: String,
    pub name: String,
}

pub struct Addon {
    pub manifest: Manifest,
    pub on: bool,
    program: PathBuf,
    module: Option<Module>,
}

/// What a block turned into, or why it did not.
type Drawn = Result<Rc<Vec<Block>>, String>;

#[derive(Default)]
pub struct Addons {
    pub all: Vec<Addon>,
    /// Folders that hold something else.
    pub broken: Vec<(String, String)>,
    drawn: HashMap<(String, String), Drawn>,
    seen: Option<Arc<Index>>,
}

struct Host {
    root: PathBuf,
    index: Arc<Index>,
    may_read: bool,
    limits: StoreLimits,
}

impl Addons {
    /// Finds the add-ons in a vault. `granted` has those turned on, with what they were allowed
    /// to do then: one that has come to ask for more stays off until it is turned on again.
    pub fn find(root: &Path, granted: &std::collections::BTreeMap<String, Vec<String>>) -> Addons {
        let mut found = Addons::default();
        let folder = root.join(".vellum/addons");
        let Ok(entries) = fs::read_dir(&folder) else { return found };
        for entry in entries.flatten().filter(|e| e.path().is_dir()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let read = || -> io::Result<Manifest> {
                let manifest: Manifest = serde_json::from_slice(&fs::read(entry.path().join("addon.json"))?)?;
                if manifest.id != name {
                    return Err(io::Error::other(format!("it calls itself “{}”", manifest.id)));
                }
                Ok(manifest)
            };
            match read() {
                Ok(mut manifest) => {
                    if manifest.name.is_empty() {
                        manifest.name = name;
                    }
                    let on = granted.get(&manifest.id).is_some_and(|g| manifest.permissions.iter().all(|p| g.contains(p)));
                    found.all.push(Addon { manifest, on, program: entry.path().join("addon.wasm"), module: None });
                }
                Err(e) => found.broken.push((name, e.to_string())),
            }
        }
        found.all.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        found
    }

    /// Ids for `run_command`, and names.
    pub fn commands(&self) -> impl Iterator<Item = (String, String)> {
        self.all.iter().filter(|a| a.on).flat_map(|a| {
            let m = &a.manifest;
            m.commands.iter().map(|c| (format!("{}:{}", m.id, c.id), format!("{}: {}", m.name, c.name)))
        })
    }

    pub fn run_command(&mut self, id: &str, w: &mut Workspace) -> Result<(), String> {
        let (addon, command) = id.split_once(':').unwrap_or((id, ""));
        let addon = self.all.iter_mut().find(|a| a.on && a.manifest.id == addon).ok_or("It is turned off")?;
        let mut input = json!({ "command": command });
        if let Some(tab) = w.tab().filter(|t| !t.is_canvas()) {
            input["note"] = json!({ "path": tab.path, "text": tab.text, "selection": [tab.selection.start, tab.selection.end] });
        }
        let answer = addon.run(&input, &w.root, &w.index, COMMAND_WORK)?;
        let may_write = addon.manifest.permissions.iter().any(|p| p == "write");
        apply(&answer, w, may_write)
    }

    /// Whether an add-on draws code blocks in this language.
    pub fn draws(&self, language: &str) -> bool {
        self.all.iter().any(|a| a.on && a.manifest.blocks.iter().any(|b| b == language))
    }

    /// Draws a code block, or returns `None` when no add-on does.
    pub fn block(&mut self, language: &str, text: &str, root: &Path, index: &Arc<Index>) -> Option<Drawn> {
        let addon = self.all.iter_mut().find(|a| a.on && a.manifest.blocks.iter().any(|b| b == language))?;
        // The answer may depend on other notes.
        if self.seen.as_ref().is_none_or(|i| !Arc::ptr_eq(i, index)) {
            self.seen = Some(index.clone());
            self.drawn.clear();
        }
        let key = (language.to_owned(), text.to_owned());
        let drawn = self.drawn.entry(key).or_insert_with(|| {
            let answer = addon.run(&json!({ "block": language, "text": text }), root, index, BLOCK_WORK)?;
            let markdown = answer["markdown"].as_str().ok_or("It did not answer with any Markdown")?;
            Ok(Rc::new(document(markdown)))
        });
        Some(drawn.clone().map_err(|e| format!("{}: {e}", addon.manifest.name)))
    }
}

fn apply(answer: &Value, w: &mut Workspace, may_write: bool) -> Result<(), String> {
    if let Some(new) = answer.get("create") {
        if !may_write {
            return Err("It may not create notes".into());
        }
        let (Some(path), Some(text)) = (new["path"].as_str(), new["text"].as_str()) else { return Err("It did not say what to create".into()) };
        let path = vellum_core::create(&w.root, path).map_err(|e| format!("Could not create {path}: {e}"))?;
        w.open(&path, None);
        if let Some(tab) = w.tabs.get_mut(w.active).filter(|t| t.path == path) {
            tab.replace(0..tab.text.len(), text, 0..0);
        }
        w.scan();
        return Ok(());
    }
    if let (Some(text), Some(tab)) = (answer["insert"].as_str(), w.tabs.get_mut(w.active).filter(|t| !t.is_canvas())) {
        let range = match &answer["range"] {
            Value::Null => tab.selection.clone(),
            range => {
                let at = |i: usize| range[i].as_u64().map(|n| n as usize).filter(|&n| tab.text.is_char_boundary(n));
                match (at(0), at(1)) {
                    (Some(start), Some(end)) if start <= end => start..end,
                    _ => return Err("It gave a place that is not in the note".into()),
                }
            }
        };
        let end = range.start + text.len();
        tab.replace(range, text, end..end);
    }
    if let Some(notice) = answer["notice"].as_str() {
        w.notice = Some(notice.to_owned());
    }
    Ok(())
}

impl Addon {
    fn run(&mut self, input: &Value, root: &Path, index: &Arc<Index>, work: u64) -> Result<Value, String> {
        let module = match &self.module {
            Some(m) => m,
            None => {
                let mut config = Config::default();
                config.consume_fuel(true);
                let code = fs::read(&self.program).map_err(|e| format!("Could not read addon.wasm: {e}"))?;
                self.module.insert(Module::new(&Engine::new(&config), &code[..]).map_err(|e| format!("addon.wasm is not valid: {e}"))?)
            }
        };
        let host = Host {
            root: root.to_owned(),
            index: index.clone(),
            may_read: self.manifest.permissions.iter().any(|p| p == "read"),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY).instances(1).memories(1).tables(4).table_elements(100_000).build(),
        };
        // A fresh start each time, so that a failed call leaves nothing behind.
        let mut store = Store::new(module.engine(), host);
        store.limiter(|h| &mut h.limits);
        store.set_fuel(work).map_err(|e| e.to_string())?;
        let mut linker = Linker::new(module.engine());
        linker.func_wrap("vellum", "call", call).map_err(|e| e.to_string())?;
        let failed = |e: wasmi::Error| if e.to_string().contains("fuel") { "It took too long and was stopped".into() } else { format!("It failed: {e}") };
        let instance = linker.instantiate_and_start(&mut store, module).map_err(failed)?;
        let memory = instance.get_memory(&store, "memory").ok_or("It does not export its memory")?;
        let alloc = instance.get_typed_func::<i32, i32>(&store, "alloc").map_err(|e| e.to_string())?;
        let run = instance.get_typed_func::<(i32, i32), i64>(&store, "run").map_err(|e| e.to_string())?;
        let input = input.to_string();
        let at = alloc.call(&mut store, input.len() as i32).map_err(failed)?;
        memory.write(&mut store, at as u32 as usize, input.as_bytes()).map_err(|_| "It has no room for the note")?;
        let answer = run.call(&mut store, (at, input.len() as i32)).map_err(failed)?;
        let bytes = slice(memory.data(&store), (answer >> 32) as u32, answer as u32).ok_or("Its answer is outside its memory")?;
        let answer: Value = serde_json::from_slice(bytes).map_err(|e| format!("Its answer is not valid JSON: {e}"))?;
        match answer["error"].as_str() {
            Some(e) => Err(e.to_owned()),
            None => Ok(answer),
        }
    }
}

fn slice(memory: &[u8], at: u32, len: u32) -> Option<&[u8]> {
    if len as usize > MESSAGE {
        return None;
    }
    memory.get(at as usize..(at as usize).checked_add(len as usize)?)
}

/// What an add-on asks for while it runs: `{"notes": true}` or `{"read": "path"}`.
fn call(mut caller: Caller<'_, Host>, at: i32, len: i32) -> Result<i64, wasmi::Error> {
    let error = |why: &str| wasmi::Error::new(why.to_owned());
    let memory: Memory = caller.get_export("memory").and_then(Extern::into_memory).ok_or_else(|| error("no memory"))?;
    let question: Value = slice(memory.data(&caller), at as u32, len as u32).and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
    let answer = answer(caller.data(), &question).to_string();
    // Reading many notes is work too, although not the add-on's own.
    let left = caller.get_fuel()?.saturating_sub(10_000 + answer.len() as u64 * 4);
    caller.set_fuel(left)?;
    let alloc = caller.get_export("alloc").and_then(Extern::into_func).ok_or_else(|| error("no alloc"))?;
    let at = alloc.typed::<i32, i32>(&caller)?.call(&mut caller, answer.len() as i32)?;
    memory.write(&mut caller, at as u32 as usize, answer.as_bytes()).map_err(|_| error("no room for the answer"))?;
    Ok((i64::from(at as u32) << 32) | answer.len() as i64)
}

fn answer(host: &Host, question: &Value) -> Value {
    if !host.may_read {
        return json!({ "error": "this add-on may not read other notes" });
    }
    if question["notes"] == true {
        let notes = host.index.entries.iter().filter_map(|e| {
            let n = e.note.as_ref()?;
            Some(json!({ "path": e.path, "tags": n.tags, "tasksOpen": n.tasks_open, "tasksDone": n.tasks_done }))
        });
        return notes.collect();
    }
    // Only what the index has, which never leads outside the vault.
    let path = question["read"].as_str().filter(|p| host.index.find(p).is_some_and(|i| host.index.entries[i].note.is_some()));
    match path.map(|p| fs::read_to_string(host.root.join(p))) {
        Some(Ok(text)) => json!({ "text": text }),
        Some(Err(e)) => json!({ "error": e.to_string() }),
        None => json!({ "error": "there is no such note" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// An add-on that answers with fixed text, or with the host's answer to `ask`.
    fn addon(dir: &Path, id: &str, extra: &str, answer: &str, body: Option<&str>) {
        let folder = dir.join(".vellum/addons").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("addon.json"), format!(r#"{{"id":"{id}","commands":[{{"id":"go","name":"Go"}}]{extra}}}"#)).unwrap();
        let text = answer.replace('\\', "\\\\").replace('"', "\\\"");
        let body = body.map_or_else(|| format!("(i64.or (i64.shl (i64.const 8) (i64.const 32)) (i64.const {}))", answer.len()), str::to_owned);
        let code = format!(
            r#"(module (import "vellum" "call" (func $call (param i32 i32) (result i64))) (memory (export "memory") 1)
            (global $next (mut i32) (i32.const 4096)) (data (i32.const 8) "{text}")
            (func (export "alloc") (param i32) (result i32) (global.get $next) (global.set $next (i32.add (global.get $next) (local.get 0))))
            (func (export "run") (param i32 i32) (result i64) {body}))"#
        );
        fs::write(folder.join("addon.wasm"), wat::parse_str(code).unwrap()).unwrap();
    }

    fn vault() -> (tempfile::TempDir, Workspace) {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("A.md"), "héllo").unwrap();
        fs::write(d.path().join("secret.txt"), "s").unwrap();
        let mut w = Workspace::open_vault(d.path(), Arc::new(|| {})).unwrap();
        while w.is_loading() || w.index.entries.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            w.poll();
        }
        w.open("A.md", None);
        (d, w)
    }

    fn find(d: &Path, on: &[(&str, &[&str])]) -> Addons {
        let granted: BTreeMap<String, Vec<String>> = on.iter().map(|(i, p)| (i.to_string(), p.iter().map(|p| p.to_string()).collect())).collect();
        Addons::find(&d.canonicalize().unwrap(), &granted)
    }

    #[test]
    fn commands_change_the_note_and_blocks_are_drawn() {
        let (d, mut w) = vault();
        addon(d.path(), "ins", "", r#"{"insert":"X","range":[0,3],"notice":"done"}"#, None);
        addon(d.path(), "blk", r#","blocks":["box"]"#, r##"{"markdown":"# T"}"##, None);
        let mut a = find(d.path(), &[("ins", &[]), ("blk", &[])]);
        assert_eq!(a.commands().map(|c| c.0).collect::<Vec<_>>(), ["blk:go", "ins:go"]);
        a.run_command("ins:go", &mut w).unwrap();
        assert_eq!((w.tabs[0].text.as_str(), w.notice.as_deref()), ("Xllo", Some("done")));
        let blocks = a.block("box", "t", &w.root, &w.index).unwrap().unwrap();
        assert!(matches!(&blocks[..], [Block::Heading { level: 1, .. }]));
        assert!(a.block("other", "t", &w.root, &w.index).is_none());
    }

    #[test]
    fn nothing_runs_or_grows_without_permission() {
        let (d, mut w) = vault();
        addon(d.path(), "new", r#","permissions":["write"]"#, r#"{"create":{"path":"N","text":"t"}}"#, None);
        addon(d.path(), "sly", "", r#"{"create":{"path":"N","text":"t"}}"#, None);
        for on in [&[] as &[(&str, &[&str])], &[("new", &[])]] {
            let mut a = find(d.path(), on);
            assert!(a.commands().next().is_none());
            assert!(a.run_command("new:go", &mut w).is_err());
        }
        assert!(find(d.path(), &[("sly", &[])]).run_command("sly:go", &mut w).is_err());
        assert!(!d.path().join("N.md").exists());
        find(d.path(), &[("new", &["write"])]).run_command("new:go", &mut w).unwrap();
        assert_eq!((w.tab().unwrap().path.as_str(), w.tab().unwrap().text.as_str()), ("N.md", "t"));
    }

    #[test]
    fn reading_is_limited_to_notes() {
        let (d, w) = vault();
        let host = |may_read| Host { root: w.root.clone(), index: w.index.clone(), may_read, limits: StoreLimits::default() };
        assert_eq!(answer(&host(true), &json!({ "read": "A.md" })), json!({ "text": "héllo" }));
        assert_eq!(answer(&host(true), &json!({ "notes": true }))[0]["path"], "A.md");
        for path in ["secret.txt", "../A.md", "/etc/hostname", ".vellum/x"] {
            assert!(answer(&host(true), &json!({ "read": path }))["error"].is_string(), "{path}");
        }
        assert!(answer(&host(false), &json!({ "read": "A.md" }))["error"].is_string());
        // The same through a real module, which passes the host's answer on.
        addon(d.path(), "ask", r#","blocks":["q"],"permissions":["read"]"#, r#"{"read":"A.md"}"#, Some("(call $call (i32.const 8) (i32.const 15))"));
        let mut a = find(d.path(), &[("ask", &["read"])]);
        assert_eq!(a.block("q", "", &w.root, &w.index).unwrap().unwrap_err(), "ask: It did not answer with any Markdown");
        assert!(find(d.path(), &[]).block("q", "", &w.root, &w.index).is_none());
    }

    /// Needs `cargo build --release --target wasm32-unknown-unknown` in `addons/overview`.
    #[test]
    #[ignore = "needs the example add-on to be built"]
    fn the_example_works() {
        let (d, _) = vault();
        let mut long = String::from("---\ntags: [p]\n---\n- [ ] é\n- [x] b\n");
        long += &"line z\nline a\n".repeat(20_000);
        fs::write(d.path().join("Long.md"), &long).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../addons/overview");
        let to = d.path().join(".vellum/addons/overview");
        fs::create_dir_all(&to).unwrap();
        fs::copy(from.join("addon.json"), to.join("addon.json")).unwrap();
        fs::copy(from.join("target/wasm32-unknown-unknown/release/overview.wasm"), to.join("addon.wasm")).unwrap();
        let mut w = Workspace::open_vault(d.path(), Arc::new(|| {})).unwrap();
        while w.is_loading() || w.index.find("Long.md").is_none() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            w.poll();
        }
        w.open("Long.md", None);
        let mut a = find(d.path(), &[("overview", &["read"])]);
        for round in ["first", "second"] {
            let start = std::time::Instant::now();
            let blocks = a.block("overview", round, &w.root, &w.index).unwrap().unwrap();
            println!("{round} block: {:?}", start.elapsed());
            assert!(matches!(&blocks[..], [Block::Table { rows, .. }] if rows.len() == 1));
        }
        let blocks = a.block("overview", "#p", &w.root, &w.index).unwrap().unwrap();
        assert!(matches!(&blocks[..], [Block::Table { rows, .. }] if rows.len() == 2));
        w.tabs[0].selection = long.find("line").unwrap()..long.len() - 1;
        let start = std::time::Instant::now();
        a.run_command("overview:sort", &mut w).unwrap();
        println!("sorting 40,000 lines: {:?}", start.elapsed());
        assert!(w.tabs[0].text.contains("- [x] b\nline a\nline a\n") && w.tabs[0].text.len() == long.len());
    }

    #[test]
    fn bad_programs_are_stopped() {
        let (d, mut w) = vault();
        for (id, body, why) in [
            ("spin", "(loop $l (br $l)) (i64.const 0)", "too long"),
            ("far", "(i64.const -1)", "outside its memory"),
            ("trap", "unreachable", "failed"),
            ("grow", "(if (i32.eq (memory.grow (i32.const 5000)) (i32.const -1)) (then unreachable)) (i64.const 0)", "failed"),
        ] {
            addon(d.path(), id, "", "", Some(body));
            let started = std::time::Instant::now();
            let e = find(d.path(), &[(id, &[])]).run_command(&format!("{id}:go"), &mut w).unwrap_err();
            println!("{id}: {e} ({:?})", started.elapsed());
            assert!(e.contains(why), "{id}: {e}");
        }
        fs::write(d.path().join(".vellum/addons/spin/addon.wasm"), "junk").unwrap();
        assert!(find(d.path(), &[("spin", &[])]).run_command("spin:go", &mut w).unwrap_err().contains("not valid"));
        fs::write(d.path().join(".vellum/addons/far/addon.json"), "{").unwrap();
        assert_eq!(find(d.path(), &[]).broken[0].0, "far");
    }
}
