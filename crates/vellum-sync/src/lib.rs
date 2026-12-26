//! Keeps a folder of notes in step with a bucket, so that several devices have the same notes.
//! With a password, the server only ever sees encrypted names and contents.

mod crypt;
mod engine;
#[cfg(feature = "fake")]
pub mod fake;
mod livesync;
mod s3;
mod web;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
pub use crypt::Cipher;
pub use web::fetch;
pub use engine::{Report, Run, Stop, run};
use serde::{Deserialize, Serialize};

/// Where a vault is kept online.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub endpoint: String,
    /// Can be empty where the address says it.
    pub region: String,
    pub bucket: String,
    /// The folder in the bucket. Its name is not encrypted.
    pub folder: String,
    pub key: String,
    pub secret: String,
    /// Without one, everything is stored as it is.
    pub password: String,
}

impl std::fmt::Debug for Config {
    /// Without the secrets.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Config({}, {}/{})", self.endpoint, self.bucket, self.folder)
    }
}

const LINK: &str = "vellum://sync#";

impl Config {
    pub fn is_complete(&self) -> bool {
        [&self.endpoint, &self.bucket, &self.key, &self.secret].iter().all(|s| !s.trim().is_empty())
    }

    /// Everything but the password, to set up another device.
    pub fn link(&self) -> String {
        let without = Config { password: String::new(), ..self.clone() };
        let json = serde_json::json!([without.endpoint, without.region, without.bucket, without.folder, without.key, without.secret, u8::from(!self.password.is_empty())]);
        LINK.to_owned() + &URL_SAFE_NO_PAD.encode(json.to_string())
    }

    /// Reads such a link. The second value says whether a password is needed.
    pub fn from_link(link: &str) -> Option<(Config, bool)> {
        let json = URL_SAFE_NO_PAD.decode(link.trim().strip_prefix(LINK)?).ok()?;
        let (endpoint, region, bucket, folder, key, secret, sealed): (String, String, String, String, String, String, u8) = serde_json::from_slice(&json).ok()?;
        Some((Config { endpoint, region, bucket, folder, key, secret, password: String::new() }, sealed != 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_leave_out_the_password() {
        let c = Config { endpoint: "https://x.y".into(), bucket: "b".into(), folder: "Notes ü".into(), key: "k".into(), secret: "s3cret".into(), password: "hidden".into(), ..Default::default() };
        let link = c.link();
        assert_eq!(Config::from_link(&format!(" {link}\n")), Some((Config { password: String::new(), ..c.clone() }, true)));
        assert!(!String::from_utf8(URL_SAFE_NO_PAD.decode(&link[LINK.len()..]).unwrap()).unwrap().contains("hidden"));
        assert!(!format!("{c:?}").contains("s3cret"));
        for bad in ["", "vellum://sync#", "vellum://sync#AAAA", "https://x"] {
            assert_eq!(Config::from_link(bad), None);
        }
    }
}
