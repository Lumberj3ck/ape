//! Programs started by plugins. Only reachable when the user has given the vault's plugins
//! full access.

use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Output {
    /// Stream number (1 or 2) and what was written to it.
    chunks: VecDeque<(u8, Vec<u8>)>,
    streams_open: u8,
    exit: Option<Value>,
}

struct Running {
    pid: u32,
    stdin: Mutex<Option<ChildStdin>>,
    output: Mutex<Output>,
    changed: Condvar,
}

fn table() -> &'static Mutex<HashMap<u64, Arc<Running>>> {
    static TABLE: OnceLock<Mutex<HashMap<u64, Arc<Running>>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

fn find(id: u64) -> io::Result<Arc<Running>> {
    table().lock().unwrap().get(&id).cloned().ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// `{file, args, shell, cwd, env}`, where a shell gets `file` as its script.
fn spawn(spec: &Value) -> io::Result<Child> {
    let file = spec["file"].as_str().filter(|f| !f.is_empty()).ok_or(io::ErrorKind::InvalidInput)?;
    let mut command = if spec["shell"] == true {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", file]);
        c
    } else {
        let mut c = Command::new(file);
        c.args(spec["args"].as_array().into_iter().flatten().filter_map(Value::as_str));
        c
    };
    if let Some(cwd) = spec["cwd"].as_str() {
        // Otherwise a missing folder is reported as a missing program.
        std::fs::metadata(cwd)?;
        command.current_dir(cwd);
    }
    if let Some(env) = spec["env"].as_object() {
        command.env_clear().envs(env.iter().filter_map(|(k, v)| Some((k, v.as_str()?))));
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
}

pub fn start(spec: &Value) -> io::Result<Value> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut child = spawn(spec)?;
    let (pid, id) = (child.id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let running = Arc::new(Running {
        pid,
        stdin: Mutex::new(child.stdin.take()),
        output: Mutex::new(Output { streams_open: 2, ..Default::default() }),
        changed: Condvar::new(),
    });
    let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let pump = |n: u8, mut from: Box<dyn Read + Send>| {
        let running = running.clone();
        thread::spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let read = from.read(&mut buffer).unwrap_or(0);
                let mut out = running.output.lock().unwrap();
                if read == 0 {
                    out.streams_open -= 1;
                } else {
                    out.chunks.push_back((n, buffer[..read].to_vec()));
                }
                running.changed.notify_all();
                if read == 0 {
                    break;
                }
            }
        });
    };
    pump(1, Box::new(stdout));
    pump(2, Box::new(stderr));
    table().lock().unwrap().insert(id, running.clone());
    thread::spawn(move || {
        let status = loop {
            // Reaping happens under the lock that `kill` takes, so a signal never reaches
            // another process that got the same number.
            let mut out = running.output.lock().unwrap();
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(s)) => {
                    out.exit = Some(json!({ "code": s.code(), "signal": s.signal() }));
                    break;
                }
                Err(_) => {
                    out.exit = Some(json!({ "code": null, "signal": null }));
                    break;
                }
            }
            // Closing its output is nearly always the last thing a program does.
            let wait = if out.streams_open == 0 { 1 } else { 15 };
            drop(running.changed.wait_timeout(out, Duration::from_millis(wait)).unwrap());
        };
        running.changed.notify_all();
        status
    });
    Ok(json!({ "id": id, "pid": pid }))
}

/// Waits for output or the end. The answer is a JSON line with the sizes, then the bytes.
pub fn read(id: u64) -> io::Result<Vec<u8>> {
    let running = find(id)?;
    let mut out = running.output.lock().unwrap();
    while out.chunks.is_empty() && !(out.streams_open == 0 && out.exit.is_some()) {
        out = running.changed.wait(out).unwrap();
    }
    let chunks: Vec<_> = out.chunks.drain(..).collect();
    let exit = if out.streams_open == 0 { out.exit.clone() } else { None };
    if exit.is_some() {
        table().lock().unwrap().remove(&id);
    }
    let sizes: Vec<_> = chunks.iter().map(|(n, c)| json!([n, c.len()])).collect();
    let mut answer = json!({ "chunks": sizes, "exit": exit }).to_string().into_bytes();
    answer.push(b'\n');
    chunks.iter().for_each(|(_, c)| answer.extend_from_slice(c));
    Ok(answer)
}

/// Writes to the program's input, and closes it if `end` is set.
pub fn write(id: u64, data: &[u8], end: bool) -> io::Result<()> {
    let running = find(id)?;
    let mut stdin = running.stdin.lock().unwrap();
    let result = match stdin.as_mut() {
        Some(pipe) if !data.is_empty() => pipe.write_all(data).and_then(|()| pipe.flush()),
        None if !data.is_empty() => Err(io::ErrorKind::BrokenPipe.into()),
        _ => Ok(()),
    };
    if end {
        *stdin = None;
    }
    result
}

pub fn kill(id: u64, signal: i32) -> io::Result<()> {
    let running = find(id)?;
    let out = running.output.lock().unwrap();
    if out.exit.is_some() {
        return Err(io::ErrorKind::NotFound.into());
    }
    // SAFETY: a plain system call. The process has not been reaped, see `start`.
    if unsafe { libc::kill(running.pid as i32, signal) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Runs a program to its end. The answer is a JSON line, then its output and its errors.
pub fn run(spec: &Value, input: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = spawn(spec)?;
    let mut stdin = child.stdin.take().unwrap();
    let (mut stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let deadline = spec["timeout"].as_u64().filter(|&t| t > 0).map(|t| Instant::now() + Duration::from_millis(t));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut timed_out = false;
    let status = thread::scope(|s| {
        s.spawn(move || stdin.write_all(input));
        s.spawn(|| stdout.read_to_end(&mut out));
        s.spawn(|| stderr.read_to_end(&mut err));
        loop {
            if let Some(status) = child.try_wait()? {
                return io::Result::Ok(status);
            }
            if !timed_out && deadline.is_some_and(|d| Instant::now() > d) {
                timed_out = true;
                child.kill()?;
            }
            thread::sleep(Duration::from_millis(1));
        }
    })?;
    let mut answer =
        json!({ "code": status.code(), "signal": status.signal(), "timedOut": timed_out, "stdout": out.len() }).to_string().into_bytes();
    answer.push(b'\n');
    answer.append(&mut out);
    answer.append(&mut err);
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(answer: Vec<u8>) -> (Value, String) {
        let at = answer.iter().position(|&b| b == b'\n').unwrap();
        (serde_json::from_slice(&answer[..at]).unwrap(), String::from_utf8(answer[at + 1..].to_vec()).unwrap())
    }

    /// Everything a program wrote, and how it ended.
    fn finish(id: u64) -> (String, Value) {
        let mut text = String::new();
        loop {
            let (head, bytes) = split(read(id).unwrap());
            text += &bytes;
            if !head["exit"].is_null() {
                return (text, head["exit"].clone());
            }
        }
    }

    #[test]
    fn talks_to_a_running_program() {
        let id = start(&json!({ "file": "cat", "args": [] })).unwrap()["id"].as_u64().unwrap();
        write(id, b"one ", false).unwrap();
        write(id, b"two", true).unwrap();
        assert_eq!(finish(id), ("one two".into(), json!({ "code": 0, "signal": null })));
        assert!(read(id).is_err() && kill(id, 15).is_err());
    }

    #[test]
    fn a_program_can_be_stopped() {
        let id = start(&json!({ "file": "sleep", "args": ["30"] })).unwrap()["id"].as_u64().unwrap();
        kill(id, 15).unwrap();
        assert_eq!(finish(id).1, json!({ "code": null, "signal": 15 }));
    }

    #[test]
    fn runs_to_the_end() {
        let (head, text) = split(run(&json!({ "file": "cat; echo $X >&2; exit 3", "shell": true, "env": { "X": "err", "PATH": "/usr/bin:/bin" } }), b"in").unwrap());
        assert_eq!((head["code"].as_i64(), head["stdout"].as_u64(), text.as_str()), (Some(3), Some(2), "inerr\n"));
        let (head, _) = split(run(&json!({ "file": "sleep", "args": ["30"], "timeout": 50 }), b"").unwrap());
        assert_eq!(head["timedOut"], true);
        assert_eq!(run(&json!({ "file": "no-such-program" }), b"").unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
