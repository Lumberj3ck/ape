//! The few requests to an S3-compatible bucket that syncing needs, signed with AWS Signature
//! Version 4. Works with Cloudflare R2, Amazon S3, Backblaze B2, MinIO and others.

use crate::Config;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Larger files would have to be held in memory while they are encrypted.
pub const LARGEST: u64 = 200 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// What is there is not what was expected, so nothing was done.
    Changed,
    Missing,
    /// Nothing else will work either: no network, or a wrong key.
    Fatal(String),
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Changed => f.write_str("it was changed by another device at the same time"),
            Error::Missing => f.write_str("it is not there any more"),
            Error::Fatal(e) | Error::Other(e) => f.write_str(e),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub key: String,
    pub etag: String,
    pub size: u64,
}

pub struct Got {
    pub bytes: Vec<u8>,
    pub etag: String,
    /// When the file was changed, in seconds, if whoever sent it said so.
    pub mtime: Option<f64>,
}

/// What must be true for a file to be written.
#[derive(Clone, Copy, Debug)]
pub enum If<'a> {
    New,
    Is(&'a str),
}

pub struct Client {
    agent: ureq::Agent,
    origin: String,
    host: String,
    /// Before the bucket, for servers that are not at the root.
    path: String,
    bucket: String,
    region: String,
    key: String,
    secret: String,
    /// Whether the server refused conditions, which are then checked by asking first.
    simple: AtomicBool,
}

struct Reply {
    status: u16,
    etag: String,
    mtime: Option<f64>,
    body: Vec<u8>,
}

impl Client {
    pub fn new(config: &Config) -> Result<Client, String> {
        let endpoint = config.endpoint.trim().trim_end_matches('/');
        let endpoint = if endpoint.contains("://") { endpoint.to_owned() } else { format!("https://{endpoint}") };
        let (scheme, rest) = endpoint.split_once("://").unwrap_or_default();
        let (host, path) = rest.split_once('/').map_or((rest, String::new()), |(h, p)| (h, format!("/{p}")));
        if !["https", "http"].contains(&scheme) || host.is_empty() || host.ends_with(':') || host.contains(['@', '?', '#', ' ']) {
            return Err("The address of the server is not valid".into());
        }
        let bucket = config.bucket.trim().to_owned();
        if bucket.is_empty() || bucket.contains('/') {
            return Err("The name of the bucket is missing or not valid".into());
        }
        // Cloudflare shows the address with the bucket at the end.
        let path = path.strip_suffix(&format!("/{bucket}")).map_or(path.clone(), str::to_owned);
        let region = match config.region.trim() {
            "" if host.ends_with(".r2.cloudflarestorage.com") => "auto",
            "" => host.strip_prefix("s3.").and_then(|h| h.split('.').next()).filter(|r| r.contains('-')).unwrap_or("us-east-1"),
            region => region,
        };
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // A signature is for one place only.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(600)))
            .max_idle_connections_per_host(12)
            .user_agent("vellum")
            .build()
            .new_agent();
        // The port that everyone expects is left out, as the HTTP library does.
        let usual = if scheme == "https" { ":443" } else { ":80" };
        let host = host.strip_suffix(usual).unwrap_or(host).to_owned();
        Ok(Client {
            agent, origin: format!("{scheme}://{host}"), host, path, bucket, region: region.to_owned(),
            key: config.key.trim().to_owned(), secret: config.secret.trim().to_owned(), simple: AtomicBool::new(false),
        })
    }

    /// Everything whose key begins with `prefix`.
    pub fn list(&self, prefix: &str) -> Result<Vec<Object>, Error> {
        let mut all = Vec::new();
        let mut next: Option<String> = None;
        loop {
            // In alphabetical order, as the signature wants them.
            let mut query = Vec::new();
            query.extend(next.as_deref().map(|t| ("continuation-token", t)));
            query.extend([("list-type", "2"), ("prefix", prefix)]);
            let reply = self.send("GET", "", &query, &[], &[])?;
            if reply.status != 200 {
                return Err(self.failed(&reply));
            }
            let text = String::from_utf8(reply.body).map_err(|_| Error::Other("The server's answer is not text".into()))?;
            let page = roxmltree::Document::parse(&text).map_err(|_| Error::Fatal("That address answers, but not like an S3 server".into()))?;
            let root = page.root_element();
            if root.tag_name().name() != "ListBucketResult" {
                return Err(Error::Fatal("That address answers, but not like an S3 server".into()));
            }
            fn child<'a>(of: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
                of.children().find(|c| c.tag_name().name() == name).and_then(|c| c.text())
            }
            for entry in root.children().filter(|c| c.tag_name().name() == "Contents") {
                all.push(Object {
                    key: child(entry, "Key").unwrap_or_default().to_owned(),
                    etag: tag(child(entry, "ETag").unwrap_or_default()),
                    size: child(entry, "Size").and_then(|s| s.parse().ok()).unwrap_or(0),
                });
            }
            if child(root, "IsTruncated") != Some("true") {
                return Ok(all);
            }
            let token = child(root, "NextContinuationToken").map(str::to_owned);
            // Without a new one this would go on forever, or look as if files were deleted.
            if token.is_none() || token == next {
                return Err(Error::Other("The server did not send the whole list of files".into()));
            }
            next = token;
        }
    }

    pub fn get(&self, key: &str) -> Result<Got, Error> {
        let reply = self.send("GET", key, &[], &[], &[])?;
        match reply.status {
            200 => Ok(Got { bytes: reply.body, etag: reply.etag, mtime: reply.mtime }),
            _ => Err(self.failed(&reply)),
        }
    }

    /// The version that is there now.
    pub fn head(&self, key: &str) -> Result<String, Error> {
        let reply = self.send("HEAD", key, &[], &[], &[])?;
        if reply.status == 200 { Ok(reply.etag) } else { Err(self.failed(&reply)) }
    }

    /// Writes a file and returns its version. Never replaces what another device just wrote.
    pub fn put(&self, key: &str, body: &[u8], mtime: f64, only: If) -> Result<String, Error> {
        // Remotely Save and rclone read these.
        let time = format!("{mtime:.3}");
        let quoted;
        let condition = match only {
            If::New => ("if-none-match", "*"),
            If::Is(etag) => {
                quoted = format!("\"{etag}\"");
                ("if-match", quoted.as_str())
            }
        };
        let mut headers = vec![condition, ("x-amz-meta-mtime", time.as_str())];
        if !self.simple.load(Ordering::Relaxed) {
            let reply = self.send("PUT", key, &[], &headers, body)?;
            match (reply.status, &only) {
                (200 | 201 | 204, _) => return self.version(key, reply),
                // Not every server knows conditions.
                (501, _) => self.simple.store(true, Ordering::Relaxed),
                (404, If::Is(_)) if code(&reply.body) != "NoSuchBucket" => return Err(Error::Changed),
                _ => return Err(self.failed(&reply)),
            }
        }
        match (self.head(key), only) {
            (Err(Error::Missing), If::New) => {}
            (Ok(there), If::Is(etag)) if there == etag => {}
            (Ok(_) | Err(Error::Missing), _) => return Err(Error::Changed),
            (Err(e), _) => return Err(e),
        }
        headers.remove(0);
        let reply = self.send("PUT", key, &[], &headers, body)?;
        if (200..300).contains(&reply.status) { self.version(key, reply) } else { Err(self.failed(&reply)) }
    }

    fn version(&self, key: &str, reply: Reply) -> Result<String, Error> {
        if reply.etag.is_empty() { self.head(key) } else { Ok(reply.etag) }
    }

    pub fn delete(&self, key: &str, etag: &str) -> Result<(), Error> {
        // Conditions on deletions are rarely supported.
        match self.head(key) {
            Ok(there) if there == etag => {}
            Ok(_) => return Err(Error::Changed),
            Err(Error::Missing) => return Ok(()),
            Err(e) => return Err(e),
        }
        let reply = self.send("DELETE", key, &[], &[], &[])?;
        if matches!(reply.status, 200..300 | 404) { Ok(()) } else { Err(self.failed(&reply)) }
    }

    fn failed(&self, reply: &Reply) -> Error {
        let text = String::from_utf8_lossy(&reply.body);
        let code = code(&reply.body);
        let fatal = |e: &str| Error::Fatal(e.to_owned());
        match (code.as_str(), reply.status) {
            ("NoSuchBucket", _) => fatal(&format!("There is no bucket called “{}”", self.bucket)),
            ("SignatureDoesNotMatch", _) => fatal("The secret access key is wrong"),
            ("InvalidAccessKeyId" | "InvalidArgument" | "Unauthorized", 400..=403) => fatal("The access key is wrong"),
            ("RequestTimeTooSkewed", _) => fatal("The clock of this device is wrong, so the server refuses it"),
            ("AccessDenied", _) => fatal("The access key may not use this bucket. It needs to read and write objects"),
            (_, 409 | 412) => Error::Changed,
            (_, 404) => Error::Missing,
            (_, 401 | 403) => fatal("The server refused the access key"),
            (_, status) => {
                let message = roxmltree::Document::parse(&text).ok().and_then(|d| d.descendants().find(|n| n.tag_name().name() == "Message").and_then(|n| n.text()).map(str::to_owned));
                Error::Other(format!("The server answered with {status}{}", message.map_or(String::new(), |m| format!(": {m}"))))
            }
        }
    }

    /// Tries again after problems that usually pass.
    fn send(&self, method: &str, key: &str, query: &[(&str, &str)], headers: &[(&str, &str)], body: &[u8]) -> Result<Reply, Error> {
        let mut wait = Duration::from_millis(400);
        for attempt in 0.. {
            match self.once(method, key, query, headers, body) {
                Ok(r) if attempt < 3 && (r.status == 429 || r.status >= 500 && r.status != 501) => {}
                Ok(r) => return Ok(r),
                Err(_) if attempt < 2 => {}
                // It is there, but does not want this file. Others may still work.
                Err(ureq::Error::Io(e)) if matches!(e.kind(), ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::BrokenPipe) => return Err(Error::Other("The server closed the connection".into())),
                Err(e) => return Err(Error::Fatal(format!("Could not reach {}: {e}", self.host))),
            }
            std::thread::sleep(wait);
            wait *= 3;
        }
        unreachable!()
    }

    fn once(&self, method: &str, key: &str, query: &[(&str, &str)], headers: &[(&str, &str)], body: &[u8]) -> Result<Reply, ureq::Error> {
        let slash = if key.is_empty() { "" } else { "/" };
        let path = format!("{}/{}{slash}{}", self.path, encode(&self.bucket, true), encode(key, false));
        let query = query.iter().map(|(k, v)| format!("{}={}", encode(k, true), encode(v, true))).collect::<Vec<_>>().join("&");
        let now = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
        let hash = hex(&Sha256::digest(body));
        let mut signed: Vec<(&str, &str)> = vec![("host", &self.host), ("x-amz-content-sha256", &hash), ("x-amz-date", &now)];
        signed.extend(headers);
        signed.sort_unstable();
        let authorization = self.sign(method, &path, &query, &signed, &hash, &now);

        let uri = format!("{}{path}{}{query}", self.origin, if query.is_empty() { "" } else { "?" });
        let mut request = ureq::http::Request::builder().method(method).uri(uri).header("authorization", authorization);
        for (name, value) in signed.iter().filter(|h| h.0 != "host") {
            request = request.header(*name, *value);
        }
        let mut response = if method == "PUT" { self.agent.run(request.body(body)?)? } else { self.agent.run(request.body(())?)? };
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let etag = tag(&header("etag").unwrap_or_default());
        let mtime = header("x-amz-meta-mtime").and_then(|t| t.parse::<f64>().ok()).filter(|t| t.is_finite() && *t > 0.0);
        // An old version of the plugin wrote thousandths of a second.
        let mtime = mtime.map(|t| if t >= 1e12 { t / 1000.0 } else { t });
        let status = response.status().as_u16();
        // A little more, for the encryption.
        let body = if method == "HEAD" { Vec::new() } else { response.body_mut().with_config().limit(LARGEST + LARGEST / 64).read_to_vec()? };
        Ok(Reply { status, etag, mtime, body })
    }

    fn sign(&self, method: &str, path: &str, query: &str, headers: &[(&str, &str)], hash: &str, now: &str) -> String {
        let names = headers.iter().map(|h| h.0).collect::<Vec<_>>().join(";");
        let lines: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
        let request = format!("{method}\n{path}\n{query}\n{lines}\n{names}\n{hash}");
        let day = &now[..8];
        let scope = format!("{day}/{}/s3/aws4_request", self.region);
        let text = format!("AWS4-HMAC-SHA256\n{now}\n{scope}\n{}", hex(&Sha256::digest(request)));
        let mut key = format!("AWS4{}", self.secret).into_bytes();
        for part in [day, &self.region, "s3", "aws4_request", &text] {
            key = hmac(&key, part);
        }
        format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={}", self.key, hex(&key))
    }
}

fn hmac(key: &[u8], text: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any length works");
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Versions come with quotes, and some servers mark them as weak.
fn tag(text: &str) -> String {
    text.trim().trim_start_matches("W/").trim_matches('"').to_owned()
}

fn code(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let document = roxmltree::Document::parse(&text);
    document.ok().and_then(|d| d.descendants().find(|n| n.tag_name().name() == "Code").and_then(|n| n.text()).map(str::to_owned)).unwrap_or_default()
}

fn encode(text: &str, slash: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            b'/' if !slash => out.push('/'),
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example from Amazon's documentation of the signature.
    #[test]
    fn signature() {
        let config = Config {
            endpoint: "https://examplebucket.s3.amazonaws.com".into(), bucket: "b".into(), region: "us-east-1".into(),
            key: "AKIAIOSFODNN7EXAMPLE".into(), secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(), ..Default::default()
        };
        let empty = hex(&Sha256::digest(b""));
        let headers = [("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", empty.as_str()), ("x-amz-date", "20130524T000000Z")];
        let signed = Client::new(&config).unwrap().sign("GET", "/test.txt", "", &headers, &empty, "20130524T000000Z");
        assert!(signed.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{signed}");
    }

    #[test]
    fn addresses() {
        let client = |endpoint: &str, region: &str| Client::new(&Config { endpoint: endpoint.into(), region: region.into(), bucket: "notes".into(), ..Default::default() });
        let is = |endpoint: &str, want: [&str; 3]| {
            let c = client(endpoint, "").unwrap();
            assert_eq!([c.origin.as_str(), &c.path, &c.region], want);
        };
        is("abc.r2.cloudflarestorage.com", ["https://abc.r2.cloudflarestorage.com", "", "auto"]);
        is("https://abc.r2.cloudflarestorage.com/notes/", ["https://abc.r2.cloudflarestorage.com", "", "auto"]);
        is("https://s3.eu-central-1.amazonaws.com", ["https://s3.eu-central-1.amazonaws.com", "", "eu-central-1"]);
        is("https://s3.us-west-004.backblazeb2.com:443", ["https://s3.us-west-004.backblazeb2.com", "", "us-west-004"]);
        is("http://nas:9000/s3", ["http://nas:9000", "/s3", "us-east-1"]);
        assert_eq!(client("x.y", " eu-1 ").unwrap().region, "eu-1");
        for bad in ["", "ftp://x", "https://", "https://a@b", "a b"] {
            assert!(client(bad, "").is_err(), "{bad}");
        }
        assert_eq!(encode("a b/ü~+", false), "a%20b/%C3%BC~%2B");
    }
}
