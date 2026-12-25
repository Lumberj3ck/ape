//! Local web servers opened by plugins. Only reachable when the user has given the vault's
//! plugins full access.

use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const MAX_HEAD: u64 = 64 * 1024;
const MAX_BODY: u64 = 512 * 1024 * 1024;

trait Connection: Read + Write + Send {}
impl<T: Read + Write + Send> Connection for T {}
type Stream = BufReader<Box<dyn Connection>>;

struct Server {
    address: std::net::SocketAddr,
    /// `None` once the server is closed.
    waiting: Mutex<Option<VecDeque<Vec<u8>>>>,
    changed: Condvar,
}

#[derive(Default)]
struct Tables {
    servers: Mutex<HashMap<u64, Arc<Server>>>,
    replies: Mutex<HashMap<u64, Stream>>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(Default::default)
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn tls(key: &str, cert: &str) -> io::Result<Arc<ServerConfig>> {
    let bad = |e: &dyn std::fmt::Display| io::Error::new(io::ErrorKind::InvalidInput, format!("bad certificate or key: {e}"));
    let chain = CertificateDer::pem_slice_iter(cert.as_bytes()).collect::<Result<Vec<_>, _>>().map_err(|e| bad(&e))?;
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|e| bad(&e))?;
    // Deprecated only for lacking post-quantum key exchange, which a local server can do without.
    #[expect(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| bad(&e))?;
    Ok(Arc::new(builder.with_no_client_auth().with_single_cert(chain, key).map_err(|e| bad(&e))?))
}

/// `{port, host, key, cert}`. Without a host, only this computer can connect.
pub fn listen(spec: &Value) -> io::Result<Value> {
    let config = match (spec["key"].as_str(), spec["cert"].as_str()) {
        (Some(key), Some(cert)) => Some(tls(key, cert)?),
        _ => None,
    };
    let port = u16::try_from(spec["port"].as_u64().unwrap_or(0)).map_err(|_| io::ErrorKind::InvalidInput)?;
    let host = spec["host"].as_str().filter(|h| !h.is_empty()).unwrap_or("127.0.0.1");
    let listener = TcpListener::bind(&(host, port).to_socket_addrs()?.collect::<Vec<_>>()[..])?;
    let address = listener.local_addr()?;
    let server = Arc::new(Server { address, waiting: Mutex::new(Some(VecDeque::new())), changed: Condvar::new() });
    let id = next_id();
    tables().servers.lock().unwrap().insert(id, server.clone());
    thread::spawn(move || {
        for socket in listener.incoming() {
            if server.waiting.lock().unwrap().is_none() {
                break;
            }
            let Ok(socket) = socket else {
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            let (server, config) = (server.clone(), config.clone());
            thread::spawn(move || {
                let _ = accept(socket, config, &server);
            });
        }
    });
    Ok(json!({ "id": id, "address": address.ip().to_string(), "port": address.port() }))
}

fn accept(socket: TcpStream, config: Option<Arc<ServerConfig>>, server: &Server) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(30)))?;
    socket.set_write_timeout(Some(Duration::from_secs(30)))?;
    let remote = socket.peer_addr()?;
    let stream: Box<dyn Connection> = match config {
        Some(config) => Box::new(StreamOwned::new(ServerConnection::new(config).map_err(io::Error::other)?, socket)),
        None => Box::new(socket),
    };
    let mut stream = BufReader::new(stream);
    let (mut head, body) = match read_request(&mut stream) {
        Ok(request) => request,
        Err(e) => {
            if e.kind() == io::ErrorKind::InvalidData {
                let _ = stream.get_mut().write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = stream.get_mut().flush();
            }
            return Err(e);
        }
    };
    let id = next_id();
    head["id"] = id.into();
    head["remoteAddress"] = remote.ip().to_string().into();
    head["remotePort"] = remote.port().into();
    let mut message = head.to_string().into_bytes();
    message.push(b'\n');
    message.extend(body);
    let mut waiting = server.waiting.lock().unwrap();
    if let Some(queue) = waiting.as_mut() {
        tables().replies.lock().unwrap().insert(id, stream);
        queue.push_back(message);
        server.changed.notify_all();
    }
    Ok(())
}

fn read_request(stream: &mut Stream) -> io::Result<(Value, Vec<u8>)> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why);
    let line = |stream: &mut Stream, left: &mut u64| {
        let mut text = Vec::new();
        *left -= stream.by_ref().take(*left).read_until(b'\n', &mut text)? as u64;
        if text.pop() != Some(b'\n') {
            return Err(bad("the request is cut off"));
        }
        text.pop_if(|b| *b == b'\r');
        Ok(String::from_utf8_lossy(&text).into_owned())
    };
    let left = &mut MAX_HEAD.clone();
    let first = line(stream, left)?;
    let [method, url, version] = first.split(' ').collect::<Vec<_>>()[..] else { return Err(bad("not an HTTP request")) };
    let version = version.strip_prefix("HTTP/").ok_or_else(|| bad("not an HTTP request"))?;
    let mut headers = Vec::new();
    loop {
        let text = line(stream, left)?;
        if text.is_empty() {
            break;
        }
        let (name, value) = text.split_once(':').ok_or_else(|| bad("a header has no value"))?;
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    let header = |name: &str| headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
    if header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
        stream.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        stream.get_mut().flush()?;
    }
    let mut body = Vec::new();
    if header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        loop {
            let size = line(stream, &mut 1024)?;
            let size = u64::from_str_radix(size.split(';').next().unwrap().trim(), 16).map_err(|_| bad("bad chunk"))?;
            if size > MAX_BODY - body.len() as u64 {
                return Err(bad("the request is too large"));
            }
            if size == 0 {
                while !line(stream, left)?.is_empty() {}
                break;
            }
            if stream.by_ref().take(size).read_to_end(&mut body)? as u64 != size || !line(stream, &mut 1024)?.is_empty() {
                return Err(bad("bad chunk"));
            }
        }
    } else if let Some(size) = header("content-length") {
        let size: u64 = size.parse().map_err(|_| bad("bad length"))?;
        if size > MAX_BODY {
            return Err(bad("the request is too large"));
        }
        if stream.by_ref().take(size).read_to_end(&mut body)? as u64 != size {
            return Err(bad("the request is cut off"));
        }
    }
    Ok((json!({ "method": method, "url": url, "httpVersion": version, "headers": headers }), body))
}

/// Waits for the next request: a JSON line, then the body. Empty once the server is closed.
pub fn next(id: u64) -> io::Result<Vec<u8>> {
    let Some(server) = tables().servers.lock().unwrap().get(&id).cloned() else { return Ok(Vec::new()) };
    let mut waiting = server.waiting.lock().unwrap();
    loop {
        match waiting.as_mut().map(VecDeque::pop_front) {
            None => return Ok(Vec::new()),
            Some(Some(message)) => return Ok(message),
            Some(None) => waiting = server.changed.wait(waiting).unwrap(),
        }
    }
}

/// Sends raw response bytes to a waiting client, and hangs up if `end` is set.
pub fn reply(id: u64, data: &[u8], end: bool) -> io::Result<()> {
    let mut stream = tables().replies.lock().unwrap().remove(&id).ok_or(io::ErrorKind::BrokenPipe)?;
    // A client that went away is forgotten.
    stream.get_mut().write_all(data)?;
    stream.get_mut().flush()?;
    if !end {
        tables().replies.lock().unwrap().insert(id, stream);
    }
    Ok(())
}

pub fn close(id: u64) {
    let Some(server) = tables().servers.lock().unwrap().remove(&id) else { return };
    *server.waiting.lock().unwrap() = None;
    server.changed.notify_all();
    // Wakes the accepting thread, which then lets go of the port.
    let mut address = server.address;
    if address.ip().is_unspecified() {
        address.set_ip(if address.is_ipv4() { [127, 0, 0, 1].into() } else { std::net::Ipv6Addr::LOCALHOST.into() });
    }
    let _ = TcpStream::connect_timeout(&address, Duration::from_secs(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(port: u64, request: &str) -> String {
        let mut socket = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        socket.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn serves_requests_until_closed() {
        let info = listen(&json!({ "port": 0 })).unwrap();
        let (id, port) = (info["id"].as_u64().unwrap(), info["port"].as_u64().unwrap());
        assert_eq!(info["address"], "127.0.0.1");
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let message = next(id).unwrap();
                let at = message.iter().position(|&b| b == b'\n').unwrap();
                let head: Value = serde_json::from_slice(&message[..at]).unwrap();
                let rid = head["id"].as_u64().unwrap();
                reply(rid, format!("{} {} ", head["method"], head["url"]).as_bytes(), false).unwrap();
                reply(rid, &message[at + 1..], true).unwrap();
            }
        });
        assert_eq!(ask(port, "PUT /a HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc"), "\"PUT\" \"/a\" abc");
        assert_eq!(ask(port, "POST /b HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), "\"POST\" \"/b\" abcde");
        assert!(ask(port, "nonsense\r\n\r\n").starts_with("HTTP/1.1 400"));
        server.join().unwrap();
        close(id);
        assert!(next(id).unwrap().is_empty());
    }
}
