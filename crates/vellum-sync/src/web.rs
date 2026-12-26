//! Files from anywhere on the web.

use std::sync::LazyLock;
use std::time::Duration;

/// Loads a file, unless it is larger than `most` bytes.
pub fn fetch(url: &str, most: u64) -> Result<Vec<u8>, String> {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .max_redirects(5)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(60)))
            .user_agent("Mozilla/5.0 (compatible)")
            .build()
            .new_agent()
    });
    let url = if url.starts_with("//") { format!("https:{url}") } else { url.to_owned() };
    if !["https://", "http://"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s))) {
        return Err("this kind of address cannot be loaded".into());
    }
    let mut reply = AGENT.get(&url).call().map_err(|e| e.to_string())?;
    reply.body_mut().with_config().limit(most).read_to_vec().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn files_up_to_a_size() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.png", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming().take(3) {
                let mut stream = stream.unwrap();
                let mut asked = [0; 1000];
                let n = stream.read(&mut asked).unwrap();
                assert!(!String::from_utf8_lossy(&asked[..n]).to_lowercase().contains("cookie"));
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello").unwrap();
            }
        });
        assert_eq!(fetch(&url, 100).unwrap(), b"hello");
        assert!(fetch(&url, 3).is_err());
        assert!(fetch("file:///etc/hosts", 100).is_err());
        assert!(fetch("é", 100).is_err());
    }
}
