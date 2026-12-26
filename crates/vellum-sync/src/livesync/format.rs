//! How the plugin Self-hosted LiveSync names, splits, packs and encrypts files. Follows its library
//! (<https://github.com/vrtmrz/livesync-commonlib>, MIT licence).

use aes_gcm::aead::array::typenum::{U12, U16};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::aes::Aes256;
use aes_gcm::{AesGcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::read::{DeflateDecoder, DeflateEncoder};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::sync::{Mutex, OnceLock};
use twox_hash::XxHash64;
use unicode_normalization::UnicodeNormalization;

use crate::s3::hex;

/// No journal is nearly as large. Stops made-up ones that would fill the memory.
const LARGEST_JOURNAL: u64 = 1 << 30;

type Key = [u8; 32];

/// The settings that all devices share, as the bucket has them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub encrypt: bool,
    use_path_obfuscation: bool,
    handle_filename_case_sensitive: bool,
    #[serde(rename = "E2EEAlgorithm")]
    algorithm: String,
    hash_alg: String,
    use_dynamic_iteration_count: bool,
    custom_chunk_size: f64,
    minimum_chunk_size: f64,
    id_derivation_version: u32,
    path_normalization_version: u32,
}

impl Settings {
    /// Why this bucket cannot be used, if so.
    pub fn problem(&self) -> Option<&'static str> {
        if self.encrypt && self.use_path_obfuscation && self.id_derivation_version != 0 {
            Some("LiveSync names the files in this bucket with a key of its own (“ID derivation”), which Vellum does not support yet")
        } else if self.id_derivation_version > 1 || self.path_normalization_version > 1 || !["", "v2", "forceV1"].contains(&self.algorithm.as_str()) {
            Some("This bucket was made by a newer LiveSync than Vellum knows")
        } else {
            None
        }
    }
}

pub struct Format {
    settings: Settings,
    password: String,
    /// For the newer encryption. Everyone who uses the bucket has the same.
    salt: Option<Vec<u8>>,
    main: OnceLock<Key>,
    /// For the older encryption, by salt.
    old: Mutex<HashMap<([u8; 16], bool), Key>>,
    /// Goes into the names of pieces.
    mark: String,
    obfuscation: String,
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Key {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("any length works");
    parts.iter().for_each(|p| mac.update(p));
    mac.finalize().into_bytes().into()
}

/// JavaScript counts text this way.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

impl Format {
    pub fn new(settings: Settings, password: &str, salt: Option<Vec<u8>>) -> Format {
        let units: Vec<u16> = password.encode_utf16().collect();
        let part = String::from_utf16_lossy(&units[..units.len() * 3 / 4]);
        Format {
            mark: mixed_hash(&format!("a83hrf7f\u{3}y7sa8g31{part}")),
            obfuscation: hex(&Sha256::digest(password)),
            settings, password: password.to_owned(), salt, main: OnceLock::new(), old: Mutex::default(),
        }
    }

    fn is_new(&self) -> bool {
        self.settings.algorithm == "v2"
    }

    /// Whether LiveSync writes down the rules for names. It must not be done with the older ones.
    pub fn has_rules(&self) -> bool {
        self.settings.path_normalization_version == 1
    }

    /// Why nothing can be written, if so.
    pub fn problem(&self) -> Option<&'static str> {
        (self.settings.encrypt && self.is_new() && self.salt.is_none()).then_some("LiveSync has not finished setting up this bucket. Sync once in Obsidian first")
    }

    // Encryption

    fn new_key(&self, salt: &[u8], own: &[u8]) -> Key {
        let main = self.main.get_or_init(|| {
            let mut key = Key::default();
            pbkdf2::pbkdf2_hmac::<Sha256>(self.password.as_bytes(), salt, 310_000, &mut key);
            key
        });
        // HKDF, for a single block.
        mac(&mac(own, &[main]), &[&[1]])
    }

    fn old_key(&self, salt: [u8; 16], dynamic: bool) -> Key {
        let mut keys = self.old.lock().unwrap();
        *keys.entry((salt, dynamic)).or_insert_with(|| {
            let short = 15 - length(&self.password) as i64;
            let rounds = if dynamic { (short.max(0) * 1000 + 121 - short) as u32 } else { 100_000 };
            let mut key = Key::default();
            pbkdf2::pbkdf2_hmac::<Sha256>(&Sha256::digest(&self.password), &salt, rounds, &mut key);
            key
        })
    }

    fn open_old(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let (iv, rest) = sealed.split_first_chunk::<16>()?;
        let (salt, body) = rest.split_first_chunk::<16>()?;
        let first = self.settings.use_dynamic_iteration_count;
        [first, !first].into_iter().find_map(|dynamic| {
            AesGcm::<Aes256, U16>::new(&self.old_key(*salt, dynamic).into()).decrypt(&Nonce::<U16>::from(*iv), body).ok()
        })
    }

    fn open_new(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let (iv, rest) = sealed.split_first_chunk::<12>()?;
        let (own, body) = rest.split_first_chunk::<32>()?;
        AesGcm::<Aes256, U12>::new(&self.new_key(self.salt.as_ref()?, own).into()).decrypt(&Nonce::<U12>::from(*iv), body).ok()
    }

    /// Nothing if the password is another one.
    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let new = if self.settings.algorithm == "forceV1" { None } else { self.open_new(sealed) };
        new.or_else(|| self.open_old(sealed))
    }

    fn seal(&self, text: &[u8]) -> Vec<u8> {
        if let Some(salt) = self.salt.as_ref().filter(|_| self.is_new()) {
            let (iv, own): ([u8; 12], [u8; 32]) = (rand::random(), rand::random());
            let body = AesGcm::<Aes256, U12>::new(&self.new_key(salt, &own).into()).encrypt(&Nonce::<U12>::from(iv), text).expect("journals are small");
            [&iv[..], &own, &body].concat()
        } else {
            let (iv, salt): ([u8; 16], [u8; 16]) = (rand::random(), rand::random());
            let body = AesGcm::<Aes256, U16>::new(&self.old_key(salt, self.settings.use_dynamic_iteration_count).into()).encrypt(&Nonce::<U16>::from(iv), text).expect("journals are small");
            [&iv[..], &salt, &body].concat()
        }
    }

    pub fn pack(&self, records: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        DeflateEncoder::new(records, flate2::Compression::new(8)).read_to_end(&mut out).expect("memory does not fail");
        if self.settings.encrypt { self.seal(&out) } else { out }
    }

    pub fn unpack(&self, journal: &[u8]) -> Result<Vec<u8>, Damage> {
        let open;
        let packed = if self.settings.encrypt {
            open = self.open(journal).ok_or(Damage::Sealed)?;
            &open
        } else {
            journal
        };
        let mut out = Vec::new();
        DeflateDecoder::new(packed).take(LARGEST_JOURNAL).read_to_end(&mut out).map_err(|_| Damage::Broken)?;
        if out.last().is_none_or(|b| *b == b'\n') { Ok(out) } else { Err(Damage::Broken) }
    }

    // Names

    /// The name of a file in the database, the same for all paths that LiveSync takes for one file.
    pub fn id(&self, path: &str) -> String {
        let mut path = if self.settings.path_normalization_version == 1 { path.nfc().collect() } else { path.to_owned() };
        if !self.settings.handle_filename_case_sensitive {
            path = path.to_lowercase();
        }
        if self.settings.encrypt && self.settings.use_path_obfuscation {
            format!("f:{}", hex(&Sha256::digest(format!("{}:{path}", self.obfuscation))))
        } else if path.starts_with('_') {
            format!("/{path}")
        } else {
            path
        }
    }

    /// The name of a piece, made from what is in it.
    fn piece_id(&self, piece: &str) -> String {
        let (sign, mark) = if self.settings.encrypt { ("+", format!("-{}", self.mark)) } else { ("", String::new()) };
        // Other ways to name pieces are old. A name that differs only means that a piece is sent again.
        let end = if self.settings.hash_alg == "xxhash64" { "" } else { "-vellum" };
        format!("h:{sign}{}", base36(XxHash64::oneshot(0, format!("{piece}{mark}-{}{end}", length(piece)).as_bytes())))
    }

    // Pieces

    /// Splits a file where LiveSync would, so that pieces that did not change need not be sent again.
    /// Returns whether it is text as well.
    pub fn split(&self, path: &str, bytes: &[u8]) -> (bool, Vec<(String, String)>) {
        let is = |ends: &[&str]| ends.iter().any(|e| path.ends_with(e));
        let text = is(&[".md", ".txt", ".svg", ".html", ".csv", ".css", ".js", ".xml", ".canvas"]) && std::str::from_utf8(bytes).is_ok();
        let size = bytes.len();
        let plain = (text || is(&[".md", ".txt", ".canvas"])) && size < 4 << 20;
        let mut unit = 64;
        while plain && size as f64 / (unit * 4) as f64 > 500.0 {
            unit += 32;
        }
        let allowed = (102_400.0 * (self.settings.custom_chunk_size + 1.0)).clamp(30.0 * 1024.0, 1e9) as usize;
        let max = allowed.min(if plain { unit * 16 } else { 4 << 20 });
        let quarter = (max / 4).max(1);
        let min = (if plain { unit * 2 } else { quarter }).max(self.settings.minimum_chunk_size.max(0.0) as usize).min(max);
        let average = if plain { (unit * 4).clamp(min, max) } else { quarter };

        const WINDOW: usize = 48;
        let weight = (1..WINDOW).fold(1u32, |w, _| w.wrapping_mul(31));
        let (mut hash, mut start) = (0u32, 0);
        let mut pieces = Vec::new();
        let mut cut = |part: &[u8]| {
            let piece = if text { String::from_utf8_lossy(part).into_owned() } else { STANDARD.encode(part) };
            pieces.push((self.piece_id(&piece), piece));
        };
        for (i, byte) in bytes.iter().enumerate() {
            let length = i - start;
            if (length >= max || length >= min && hash as usize % average == 1) && !(text && byte & 0xc0 == 0x80) {
                cut(&bytes[start..i]);
                start = i;
            }
            let left = i.checked_sub(WINDOW).map_or(0, |j| u32::from(bytes[j]));
            hash = hash.wrapping_sub(left.wrapping_mul(weight)).wrapping_mul(31).wrapping_add(u32::from(*byte));
        }
        if start < size {
            cut(&bytes[start..]);
        }
        (text, pieces)
    }

    pub fn join(text: bool, pieces: &[String]) -> Option<Vec<u8>> {
        if text {
            return Some(pieces.concat().into_bytes());
        }
        // Each on its own, or cut anywhere by old versions.
        let each = pieces.iter().map(|p| STANDARD.decode(p).ok()).collect::<Option<Vec<_>>>();
        each.map(|e| e.concat()).or_else(|| STANDARD.decode(pieces.concat()).ok())
    }

    /// One line of a journal.
    pub fn read(&self, line: &str) -> Option<Record> {
        let Some(compact) = line.strip_prefix('~') else {
            let doc: Doc = serde_json::from_str(line).ok()?;
            return Some(match doc.data {
                Some(data) if doc.id.starts_with("h:") => Record::Piece(doc.id, data),
                _ => Record::Doc(Box::new(doc)),
            });
        };
        let (id, raw) = compact.split_once('\u{1f}')?;
        if !id.starts_with("h:") {
            return None;
        }
        let data = unescape(raw);
        let meant = data != raw && (escape(&data) == raw || raw.contains('\r') && data.contains('\n'));
        // Old versions did not mark text that only looks as if it was escaped.
        let literal = !meant || self.piece_id(raw) == id && self.piece_id(&data) != id;
        Some(Record::Piece(id.to_owned(), if literal { raw.to_owned() } else { data }))
    }

    pub fn write_piece(id: &str, data: &str, out: &mut Vec<u8>) {
        if data.starts_with(ESCAPED) && !data.contains(['\n', '\r']) {
            out.extend(serde_json::json!({ "_id": id, "_rev": "", "type": "leaf", "data": data }).to_string().into_bytes());
        } else {
            out.extend(format!("~{id}\u{1f}{}", escape(data)).into_bytes());
        }
        out.push(b'\n');
    }
}

#[derive(Debug, PartialEq)]
pub enum Damage {
    /// Not with this password.
    Sealed,
    Broken,
}

pub enum Record {
    Piece(String, String),
    Doc(Box<Doc>),
}

/// A version of a file, or of something else that the plugin keeps.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Doc {
    #[serde(rename = "_id")]
    pub id: String,
    #[serde(rename = "_rev")]
    pub rev: String,
    #[serde(rename = "_revisions")]
    pub revisions: Revisions,
    /// The version is not one any more: the other side of a conflict was chosen.
    #[serde(rename = "_deleted", skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    /// The file was deleted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "type", deserialize_with = "or_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub path: String,
    #[serde(deserialize_with = "or_default")]
    pub mtime: f64,
    #[serde(deserialize_with = "or_default")]
    pub ctime: f64,
    #[serde(deserialize_with = "or_default")]
    pub size: f64,
    #[serde(deserialize_with = "or_default")]
    pub children: Vec<String>,
    /// Pieces that were not worth their own record, in an old experiment.
    #[serde(deserialize_with = "or_default")]
    pub eden: HashMap<String, Eden>,
    #[serde(skip_serializing, deserialize_with = "or_default")]
    pub data: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Revisions {
    pub start: u64,
    /// The newest first.
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Eden {
    pub data: String,
    #[serde(default)]
    pub epoch: f64,
}

/// Something of another kind is as good as nothing: it is in no file.
fn or_default<'de, D: Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

const ESCAPED: &str = "\\f";

fn escape(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 16);
    out += ESCAPED;
    for c in text.chars() {
        match c {
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\\' => out += "\\\\",
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let Some(mut rest) = text.strip_prefix(ESCAPED) else { return text.to_owned() };
    let mut out = String::with_capacity(rest.len());
    while let Some(i) = rest.find('\\') {
        out += &rest[..i];
        let (c, length) = match rest.as_bytes().get(i + 1) {
            Some(b'n') => ('\n', 2),
            Some(b'r') => ('\r', 2),
            Some(b'\\') => ('\\', 2),
            _ => ('\\', 1),
        };
        out.push(c);
        rest = &rest[i + length..];
    }
    out + rest
}

fn base36(mut n: u64) -> String {
    let mut out = Vec::new();
    while n > 0 || out.is_empty() {
        out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).expect("letters and digits")
}

/// MurmurHash3 and FNV-1a, with the rounding of JavaScript's numbers.
fn mixed_hash(text: &str) -> String {
    let int = |x: f64| x as i64 as u32;
    let times = |a: u32, signed: bool, b: u32| int(if signed { f64::from(a as i32) } else { f64::from(a) } * f64::from(b));
    let units: Vec<u16> = format!("{}{text}", length(text)).encode_utf16().collect();
    let (mut h, mut f) = (1u32, 2_166_136_261u32);
    for unit in &units {
        let unit = u32::from(*unit);
        f = (f ^ unit).wrapping_mul(0x0100_0193);
        h ^= times(times(unit, false, 0xcc9e_2d51).rotate_left(15), true, 0x1b87_3593);
        h = int(f64::from(h.rotate_left(13) as i32) * 5.0 + f64::from(0xe654_6b64u32));
    }
    h ^= units.len() as u32;
    h = (h ^ h >> 16).wrapping_mul(0x85eb_ca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    base36(h.into()) + &base36(f.into())
}
