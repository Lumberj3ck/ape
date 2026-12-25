//! Runs community plugins for a vault in a WebKit window. Started by the main app only
//! when plugins are used.

mod files;
mod programs;
mod secrets;
mod servers;
mod webkit;

use files::Files;
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;
use std::{env, io, thread};
use webkit::{Request, Response};

const HELP: &str = "\
Usage: vellum-plugins [--check] [--offline] [--debug] [--full-access] [--with-app] VAULT

Opens VAULT with the community plugins that are turned on in it.

  --check    Load the plugins, report which ones work, then exit
  --offline  Block web requests made by plugins
  --debug    Allow the web inspector and print the page's console
  --full-access
             Let plugins run programs, open local servers and use files outside the
             vault. Some plugins, such as Git, need this. Only use it with plugins
             that you trust: they can then do anything that you can.
  --with-app Print the plugins' commands as JSON, and close when standard input does

While running, reads JSON commands from standard input, one per line:
  {\"open\": \"Folder/Note.md\"}  Show a file
  {\"run\": \"plugin:command\"}   Run a command
  {\"present\": true}            Bring the window forward";

struct State {
    files: Files,
    /// Proves that a request comes from our page and not from a site shown inside it.
    token: String,
    check: bool,
    offline: bool,
    with_app: bool,
    /// Tells this vault from others in storage that they share.
    id: String,
    /// Keys and passwords that plugins keep.
    secrets: PathBuf,
    /// Where the user wants the next PDF file. The page cannot choose this.
    pdf: Mutex<Option<PathBuf>>,
    /// The whole disk, if plugins may use it.
    everything: Option<Files>,
}
static STATE: OnceLock<State> = OnceLock::new();

fn main() -> ExitCode {
    let (mut check, mut offline, mut debug, mut full_access, mut with_app, mut vault) = (false, false, false, false, false, None);
    let mut options = true;
    for arg in env::args_os().skip(1) {
        match arg.to_str().filter(|_| options) {
            Some("--") => options = false,
            Some("--with-app") => with_app = true,
            Some("-h" | "--help") => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            Some("--check") => check = true,
            Some("--offline") => offline = true,
            Some("--debug") => debug = true,
            Some("--full-access") => full_access = true,
            Some(option) if option.starts_with('-') => {
                eprintln!("vellum-plugins: unknown option {option}\n\n{HELP}");
                return ExitCode::FAILURE;
            }
            _ => vault = Some(PathBuf::from(arg)),
        }
    }
    let Some(vault) = vault else {
        eprintln!("{HELP}");
        return ExitCode::FAILURE;
    };
    match start(&vault, check, offline, debug, full_access, with_app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vellum-plugins: {e}");
            ExitCode::FAILURE
        }
    }
}

fn start(vault: &Path, check: bool, offline: bool, debug: bool, full_access: bool, with_app: bool) -> Result<(), String> {
    let files = Files::new(vault).map_err(|e| format!("could not open {}: {e}", vault.display()))?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let token = random.iter().map(|b| format!("{b:02x}")).collect();
    let name = files.root().file_name().map_or("Vault".into(), |n| n.to_string_lossy().into_owned());
    let everything = if full_access { Some(Files::new(Path::new("/")).map_err(|e| e.to_string())?) } else { None };
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?);
    let dir = |var: &str, fallback: &str| {
        let base = env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or(home.join(fallback));
        base.join("vellum/plugins").to_string_lossy().into_owned()
    };
    let id = secrets::vault_id(files.root());
    let secrets = Path::new(&dir("XDG_DATA_HOME", ".local/share")).with_file_name("secrets").join(format!("{id}.json"));
    STATE.set(State { files, token, check, offline, with_app, id, secrets, pdf: Mutex::default(), everything }).ok();
    thread::spawn(read_commands);
    webkit::run(&webkit::Options {
        title: &format!("{name} – Vellum plugins"),
        url: "vellum://app/",
        data_dir: &dir("XDG_DATA_HOME", ".local/share"),
        cache_dir: &dir("XDG_CACHE_HOME", ".cache"),
        debug,
        handler: handle,
    })
}

/// What has to be written differently in the address of a file.
const PATH: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.').remove(b'~');

fn read_commands() {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(command) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(path) = command["open"].as_str() {
            webkit::when_ready(format!("vellumOpen({})", Value::from(path)), true);
        } else if let Some(id) = command["run"].as_str() {
            webkit::when_ready(format!("vellumRun({})", Value::from(id)), true);
        } else if let (Some(path), Some(to), Some(state)) = (command["pdf"].as_str(), command["to"].as_str(), STATE.get()) {
            *state.pdf.lock().unwrap() = Some(to.into());
            webkit::when_ready(format!("vellumPdf({})", Value::from(path)), false);
        } else if command["present"] == true {
            webkit::when_ready("undefined".into(), true);
        }
    }
    if STATE.get().is_some_and(|s| s.with_app) {
        webkit::close();
    }
}

/// Must match the page's Content-Security-Policy.
const ONLINE_ONLY: &str = " http://localhost:* http://127.0.0.1:* ws://localhost:* ws://127.0.0.1:*";

macro_rules! asset {
    ($name:expr) => {
        (include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugin-host/dist/", $name)) as &[u8])
    };
}

macro_rules! fonts {
    ($($name:literal)*) => { &[$(($name, asset!(concat!("fonts/MathJax_", $name, ".woff")))),*] };
}

/// The letters and signs formulas are drawn with.
const MATH_FONTS: &[(&str, &[u8])] = fonts!(
    "AMS-Regular" "Calligraphic-Bold" "Calligraphic-Regular" "Fraktur-Bold" "Fraktur-Regular" "Main-Bold"
    "Main-Italic" "Main-Regular" "Math-BoldItalic" "Math-Italic" "Math-Regular" "SansSerif-Bold"
    "SansSerif-Italic" "SansSerif-Regular" "Script-Regular" "Size1-Regular" "Size2-Regular" "Size3-Regular"
    "Size4-Regular" "Typewriter-Regular" "Vector-Bold" "Vector-Regular" "Zero"
);

fn handle(r: Request) -> Response {
    let state = STATE.get().unwrap();
    let ok = |content_type: &str, body: Vec<u8>| Response { status: 200, content_type: content_type.into(), body };
    let refuse = |status, why: &str| Response { status, content_type: "text/plain; charset=utf-8".into(), body: why.into() };
    let Some(rest) = r.uri.strip_prefix("vellum://app/") else { return refuse(404, "not found") };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    match path {
        "" => {
            let page = include_str!("../../../plugin-host/src/index.html").replace("{{token}}", &state.token);
            let page = if state.offline { page.replace(" https:", "").replace(" wss:", "").replace(ONLINE_ONLY, "") } else { page };
            return ok("text/html; charset=utf-8", page.into());
        }
        "host.js" => return ok("text/javascript", asset!("host.js").into()),
        "host.css" => return ok("text/css", asset!("host.css").into()),
        "mermaid.js" => return ok("text/javascript", asset!("mermaid.js").into()),
        "mathjax.js" => return ok("text/javascript", asset!("mathjax.js").into()),
        "prism.js" => return ok("text/javascript", asset!("prism.js").into()),
        "pdf.js" => return ok("text/javascript", asset!("pdf.js").into()),
        "pdf.worker.mjs" => return ok("text/javascript", asset!("pdf.worker.mjs").into()),
        _ => {}
    }
    if let Some(name) = path.strip_prefix("output/chtml/fonts/woff-v2/MathJax_").and_then(|n| n.strip_suffix(".woff")) {
        return match MATH_FONTS.iter().find(|(n, _)| *n == name) {
            Some((_, font)) => ok("font/woff", font.to_vec()),
            None => refuse(404, "not found"),
        };
    }
    if let Some(path) = path.strip_prefix("vault/").and_then(|p| p.strip_prefix(&state.token)?.strip_prefix('/')) {
        let path = decode(path);
        return match state.files.read(&path) {
            Ok(body) => ok(content_type(&path), body),
            Err(_) => refuse(404, "not found"),
        };
    }
    let Some(operation) = path.strip_prefix("rpc/") else { return refuse(404, "not found") };
    if r.method != "POST" || r.token != state.token {
        return refuse(403, "not allowed");
    }
    match call(state, operation, query, &r.body) {
        Ok(Reply::Json(v)) => ok("application/json", v.to_string().into_bytes()),
        Ok(Reply::Bytes(b)) => ok("application/octet-stream", b),
        Err(e) => Response { status: 400, content_type: "application/json".into(), body: json!({ "code": node_code(&e), "message": e.to_string() }).to_string().into() },
    }
}

/// The name Node.js gives an error, which plugins compare with.
fn node_code(e: &io::Error) -> &'static str {
    use io::ErrorKind::*;
    match e.kind() {
        NotFound => "ENOENT",
        PermissionDenied => "EACCES",
        AlreadyExists => "EEXIST",
        DirectoryNotEmpty => "ENOTEMPTY",
        NotADirectory => "ENOTDIR",
        IsADirectory => "EISDIR",
        AddrInUse => "EADDRINUSE",
        AddrNotAvailable => "EADDRNOTAVAIL",
        BrokenPipe => "EPIPE",
        InvalidInput => "EINVAL",
        _ => "EIO",
    }
}

enum Reply {
    Json(Value),
    Bytes(Vec<u8>),
}

fn call(state: &State, operation: &str, query: &str, body: &[u8]) -> io::Result<Reply> {
    let denied = || io::Error::new(io::ErrorKind::PermissionDenied, "plugins have not been given full access");
    let arg = |name: &str| {
        query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(decode).unwrap_or_default()
    };
    let path = arg("path");
    let files = if arg("outside") == "true" { state.everything.as_ref().ok_or_else(denied)? } else { &state.files };
    let id = || arg("id").parse().map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    if operation.starts_with("program-") || operation.starts_with("server-") {
        state.everything.as_ref().ok_or_else(denied)?;
    }
    let done = |()| Reply::Json(Value::Null);
    match operation {
        "info" => {
            let mut info = json!({ "id": state.id, "secrets": secrets::load(&state.secrets)?, "basePath": state.files.root(), "check": state.check, "fullAccess": state.everything.is_some() });
            if state.everything.is_some() {
                let env: serde_json::Map<_, _> =
                    env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?.into()))).collect();
                info["env"] = env.into();
            }
            Ok(Reply::Json(info))
        }
        "entries" => files.entries().map(Reply::Json),
        "plugins" => files.plugins().map(Reply::Json),
        "stat" => files.stat(&path).map(Reply::Json),
        "list" => files.list(&path).map(Reply::Json),
        "read" => files.read(&path).map(Reply::Bytes),
        "write" => files.write(&path, body).map(done),
        "mkdir" => files.mkdir(&path).map(done),
        "remove" => files.remove(&path, arg("recursive") == "true").map(done),
        "rename" => files.rename(&path, &arg("to"), arg("replace") == "true").map(done),
        "chmod" => files.set_mode(&path, arg("mode").parse().map_err(|_| io::ErrorKind::InvalidInput)?).map(done),
        "trash" => {
            let full = files.for_trash(&path)?;
            Ok(Reply::Json(webkit::trash(&full.to_string_lossy()).is_ok().into()))
        }
        // Trying plugins out should not leave anything behind.
        "secrets" if state.check => Ok(done(())),
        "secrets" => secrets::save(&state.secrets, body).map(done),
        "request" if state.offline => Err(io::Error::other("web requests are turned off")),
        "request" => http(body),
        "program-start" => programs::start(&serde_json::from_slice(body)?).map(Reply::Json),
        "program-read" => programs::read(id()?).map(Reply::Bytes),
        "program-write" => programs::write(id()?, body, arg("end") == "true").map(done),
        "program-kill" => programs::kill(id()?, arg("signal").parse().unwrap_or(15)).map(done),
        "program-run" => {
            let (spec, input) = head_and_rest(body);
            programs::run(&serde_json::from_slice(spec)?, input).map(Reply::Bytes)
        }
        "server-listen" => servers::listen(&serde_json::from_slice(body)?).map(Reply::Json),
        "server-next" => servers::next(id()?).map(Reply::Bytes),
        "server-reply" => servers::reply(id()?, body, arg("end") == "true").map(done),
        "server-close" => {
            servers::close(id()?);
            Ok(done(()))
        }
        "open" => open_external(&arg("url")).map(done),
        "open-file" => launch(files.for_opening(&path, state.everything.is_some())?.as_os_str()).map(done),
        "print" => {
            let to = state.pdf.lock().unwrap().take().ok_or(io::ErrorKind::PermissionDenied)?;
            // Never replaces a file: this fails if there is one.
            std::fs::File::create_new(&to)?;
            let uri = format!("file://{}", percent_encoding::percent_encode(to.as_os_str().as_encoded_bytes(), PATH));
            let (sender, receiver) = mpsc::channel();
            webkit::print(uri, Box::new(move |ok| _ = sender.send(ok)));
            let ok = receiver.recv_timeout(Duration::from_secs(120)).unwrap_or(false) && std::fs::metadata(&to).is_ok_and(|m| m.len() > 0);
            if state.with_app {
                let _ = writeln!(io::stdout(), "{}", json!({ "printed": to, "ok": ok }));
            }
            if !ok {
                let _ = std::fs::remove_file(&to);
                return Err(io::Error::other("the note could not be printed"));
            }
            Ok(done(()))
        }
        "ready" | "stay" | "quit" => {
            match operation {
                "ready" => webkit::ready(),
                "stay" => webkit::stay(),
                _ => webkit::quit(),
            }
            Ok(done(()))
        }
        "commands" => {
            if state.with_app {
                // The app may have ended; then there is nobody to tell.
                let _ = writeln!(io::stdout(), "{}", json!({ "commands": serde_json::from_slice::<Value>(body)? }));
            }
            Ok(done(()))
        }
        "report" => {
            println!("{}", String::from_utf8_lossy(body));
            webkit::quit();
            Ok(done(()))
        }
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

/// Splits a message into its first line and the bytes after it.
fn head_and_rest(body: &[u8]) -> (&[u8], &[u8]) {
    let split = body.iter().position(|&b| b == b'\n').unwrap_or(body.len());
    (&body[..split], body.get(split + 1..).unwrap_or_default())
}

/// Web requests without the browser's cross-origin limits, as the plugin API promises.
/// The body is a JSON line describing the request, then its raw content. The answer has
/// the same form.
fn http(body: &[u8]) -> io::Result<Reply> {
    let (head, content) = head_and_rest(body);
    let head: Value = serde_json::from_slice(head)?;
    let url = head["url"].as_str().unwrap_or_default();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "only http and https addresses can be requested"));
    }
    let mut request = ureq::http::Request::builder().method(head["method"].as_str().unwrap_or("GET")).uri(url);
    for (name, value) in head["headers"].as_object().into_iter().flatten() {
        request = request.header(name, value.as_str().map_or_else(|| value.to_string(), str::to_owned));
    }
    let request = request.body(content).map_err(io::Error::other)?;
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).allow_non_standard_methods(true).build().into();
    let mut response = agent.run(request).map_err(io::Error::other)?;
    let mut headers = serde_json::Map::new();
    for (name, value) in response.headers() {
        headers.insert(name.to_string(), String::from_utf8_lossy(value.as_bytes()).into());
    }
    let mut out = json!({ "status": response.status().as_u16(), "headers": headers }).to_string().into_bytes();
    out.push(b'\n');
    response.body_mut().as_reader().read_to_end(&mut out)?;
    Ok(Reply::Bytes(out))
}

fn open_external(url: &str) -> io::Result<()> {
    if !["https://", "http://", "mailto:"].iter().any(|s| url.starts_with(s)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "only web and mail links can be opened"));
    }
    launch(url.as_ref())
}

/// Opens a file or address with the desktop's program for it.
fn launch(what: &std::ffi::OsStr) -> io::Result<()> {
    let mut child = Command::new("xdg-open").arg(what).spawn()?;
    thread::spawn(move || child.wait());
    Ok(())
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "css" => "text/css",
        "md" | "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn offline_pages_allow_no_remote_address() {
        let page = include_str!("../../../plugin-host/src/index.html");
        assert!(page.contains(super::ONLINE_ONLY) && page.contains(" https:") && page.contains(" wss:"));
        let policy = page.split("content=\"").nth(1).unwrap().split('"').next().unwrap();
        let offline = policy.replace(" https:", "").replace(" wss:", "").replace(super::ONLINE_ONLY, "");
        assert!(!offline.contains("http") && !offline.contains("ws"), "{offline}");
    }
}
