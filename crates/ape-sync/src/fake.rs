//! A made-up bucket called “notes” for tests, which can be difficult on purpose.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// The contents, the version and the date.
pub type File = (Vec<u8>, String, String);

#[derive(Default)]
pub struct Bucket {
    pub files: Mutex<BTreeMap<String, File>>,
    count: AtomicUsize,
    /// Answers 501 to conditions, as some servers do.
    pub simple: AtomicBool,
    /// How many more requests to answer with 503.
    pub busy: AtomicUsize,
    /// The connection is closed when something is sent whose name ends like this.
    pub cut: Mutex<String>,
    /// Written by “someone else” right before the next PUT.
    pub race: Mutex<Option<(String, Vec<u8>)>>,
}

impl Bucket {
    /// Runs until the program ends. Returns its address as well.
    pub fn start() -> (Arc<Bucket>, String) {
        let bucket = Arc::new(Bucket::default());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let server = bucket.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = server.clone();
                std::thread::spawn(move || server.answer(stream));
            }
        });
        (bucket, endpoint)
    }

    pub fn keys(&self) -> Vec<String> {
        self.files.lock().unwrap().keys().cloned().collect()
    }

    pub fn clear(&self) {
        self.files.lock().unwrap().clear();
    }

    pub fn set(&self, key: &str, bytes: Vec<u8>, mtime: String) -> String {
        let etag = format!("v{}", self.count.fetch_add(1, Relaxed));
        self.files.lock().unwrap().insert(key.into(), (bytes, etag.clone(), mtime));
        etag
    }

    fn answer(&self, stream: TcpStream) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut stream = stream;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 {
                return Ok(());
            }
            let mut words = line.split(' ');
            let (method, target) = (words.next().unwrap().to_owned(), words.next().unwrap().to_owned());
            let mut headers = BTreeMap::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line)?;
                let Some((name, value)) = line.trim().split_once(':') else { break };
                headers.insert(name.to_lowercase(), value.trim().to_owned());
            }
            let mut body = vec![0; headers.get("content-length").map_or(0, |l| l.parse().unwrap())];
            reader.read_exact(&mut body)?;
            assert!(headers["authorization"].starts_with("AWS4-HMAC-SHA256 Credential=key/"));
            let (path, query) = target.split_once('?').unwrap_or((&target, ""));
            let key = decode(path.strip_prefix("/notes").unwrap()).trim_start_matches('/').to_owned();
            if method == "PUT" && Some(self.cut.lock().unwrap().as_str()).is_some_and(|c| !c.is_empty() && key.ends_with(c)) {
                return Ok(());
            }
            let (status, etag, mtime, out) = self.reply(&method, &key, query, &headers, body);
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nETag: \"{etag}\"\r\nx-amz-meta-mtime: {mtime}\r\n\r\n", out.len())?;
            if method != "HEAD" {
                stream.write_all(&out)?;
            }
        }
    }

    fn reply(&self, method: &str, key: &str, query: &str, headers: &BTreeMap<String, String>, body: Vec<u8>) -> (u16, String, String, Vec<u8>) {
        let status = |s: u16| (s, String::new(), String::new(), Vec::new());
        if self.busy.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() {
            return status(503);
        }
        if key.is_empty() && method == "HEAD" {
            return status(200);
        }
        if key.is_empty() {
            let part = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(decode);
            let (prefix, from) = (part("prefix").unwrap(), part("continuation-token").or(part("start-after")).unwrap_or_default());
            let files = self.files.lock().unwrap();
            let all: Vec<_> = files.iter().filter(|(k, _)| k.starts_with(&prefix) && **k > from).collect();
            // Small pages.
            let page = &all[..all.len().min(3)];
            let items: String = page.iter().map(|(k, f)| format!("<Contents><Key>{}</Key><ETag>&quot;{}&quot;</ETag><Size>{}</Size></Contents>", k.replace('&', "&amp;"), f.1, f.0.len())).collect();
            let more = if page.len() < all.len() { format!("<IsTruncated>true</IsTruncated><NextContinuationToken>{}</NextContinuationToken>", page[2].0.replace('&', "&amp;")) } else { String::new() };
            return (200, String::new(), String::new(), format!("<?xml version=\"1.0\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{items}{more}</ListBucketResult>").into_bytes());
        }
        if method == "PUT" {
            let race = self.race.lock().unwrap().take();
            if let Some((key, bytes)) = race {
                self.set(&key, bytes, "1700000000".into());
            }
            let there = self.files.lock().unwrap().get(key).map(|f| f.1.clone());
            let (new, is) = (headers.contains_key("if-none-match"), headers.get("if-match"));
            if self.simple.load(Relaxed) && (new || is.is_some()) {
                return status(501);
            }
            if new && there.is_some() || is.is_some_and(|i| there.is_none_or(|t| *i != format!("\"{t}\""))) {
                return status(412);
            }
            let etag = self.set(key, body, headers.get("x-amz-meta-mtime").cloned().unwrap_or_default());
            return (200, etag, String::new(), Vec::new());
        }
        let mut files = self.files.lock().unwrap();
        let Some((bytes, etag, mtime)) = files.get(key).cloned() else { return status(404) };
        if method == "DELETE" {
            files.remove(key);
            return status(204);
        }
        (200, etag, mtime, bytes)
    }
}

fn decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' { u8::from_str_radix(&String::from_utf8(vec![bytes.next().unwrap(), bytes.next().unwrap()]).unwrap(), 16).unwrap() } else { b });
    }
    String::from_utf8(out).unwrap()
}
