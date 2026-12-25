//! Encryption of files and their names, in the format of rclone's “crypt” with names in Base64.
//! It is documented at <https://rclone.org/crypt/>, and the Remotely Save plugin uses it as well,
//! so both can read what is written here.

use aes::Aes256;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use crypto_secretbox::aead::{self, Aead};
use crypto_secretbox::{Key, Nonce, XSalsa20Poly1305};

const MAGIC: &[u8; 8] = b"RCLONE\0\0";
const NONCE: usize = 24;
const TAG: usize = 16;
const CHUNK: usize = 64 * 1024;
/// What rclone uses when no second password is set.
const SALT: [u8; 16] = [0xa8, 0x0d, 0xf4, 0x3a, 0x8f, 0xbd, 0x03, 0x08, 0xa7, 0xca, 0xb8, 0x3e, 0x58, 0x1f, 0x86, 0xb1];

type Block = [u8; 16];

pub struct Cipher {
    data: XSalsa20Poly1305,
    names: Aes256,
    tweak: Block,
}

impl Cipher {
    /// Takes a moment on purpose, so that guessing passwords is slow.
    pub fn new(password: &str) -> Cipher {
        let mut key = [0; 80];
        let params = scrypt::Params::new(14, 8, 1).expect("valid parameters");
        scrypt::scrypt(password.as_bytes(), &SALT, &params, &mut key).expect("valid length");
        Cipher {
            data: aead::KeyInit::new(Key::from_slice(&key[..32])),
            names: Aes256::new_from_slice(&key[32..64]).expect("32 bytes"),
            tweak: key[64..].try_into().expect("16 bytes"),
        }
    }

    pub fn seal(&self, text: &[u8]) -> Vec<u8> {
        let mut nonce: [u8; NONCE] = rand::random();
        let mut out = Vec::with_capacity(sealed_size(text.len()));
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        for chunk in text.chunks(CHUNK) {
            out.extend(self.data.encrypt(Nonce::from_slice(&nonce), chunk).expect("chunks are small"));
            next(&mut nonce);
        }
        out
    }

    /// Fails if the password is another one, or anything was changed.
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, &'static str> {
        let rest = sealed.strip_prefix(MAGIC).filter(|r| r.len() >= NONCE).ok_or("it is not encrypted, or not in the format of rclone")?;
        let (nonce, body) = rest.split_at(NONCE);
        let mut nonce: [u8; NONCE] = nonce.try_into().expect("24 bytes");
        let mut out = Vec::with_capacity(body.len());
        for chunk in body.chunks(CHUNK + TAG) {
            out.extend(self.data.decrypt(Nonce::from_slice(&nonce), chunk).map_err(|_| "it was encrypted with another password, or is damaged")?);
            next(&mut nonce);
        }
        Ok(out)
    }

    /// Every part of the path on its own, and always the same way.
    pub fn seal_path(&self, path: &str) -> String {
        let part = |p: &str| {
            let pad = 16 - p.len() % 16;
            let mut bytes = p.as_bytes().to_vec();
            bytes.resize(p.len() + pad, pad as u8);
            self.eme(&mut bytes, true);
            URL_SAFE_NO_PAD.encode(bytes)
        };
        path.split('/').map(part).collect::<Vec<_>>().join("/")
    }

    pub fn open_path(&self, sealed: &str) -> Option<String> {
        let part = |p: &str| {
            let mut bytes = URL_SAFE_NO_PAD.decode(p).ok()?;
            if bytes.is_empty() || bytes.len() % 16 != 0 || bytes.len() > 2048 {
                return None;
            }
            self.eme(&mut bytes, false);
            let pad = usize::from(*bytes.last()?);
            let len = bytes.len().checked_sub(pad).filter(|_| (1..=16).contains(&pad))?;
            if bytes[len..].iter().any(|b| usize::from(*b) != pad) {
                return None;
            }
            bytes.truncate(len);
            String::from_utf8(bytes).ok()
        };
        sealed.split('/').map(part).collect::<Option<Vec<_>>>().map(|p| p.join("/"))
    }

    fn aes(&self, block: &mut Block, encrypt: bool) {
        if encrypt { self.names.encrypt_block(block.into()) } else { self.names.decrypt_block(block.into()) }
    }

    /// ECB-Mix-ECB (Halevi and Rogaway, 2003): every byte of the result depends on all others.
    fn eme(&self, bytes: &mut [u8], encrypt: bool) {
        let mut blocks: Vec<Block> = bytes.chunks_exact(16).map(|b| b.try_into().expect("16 bytes")).collect();
        let mut mask = [0; 16];
        self.aes(&mut mask, true);
        let mut masks = Vec::with_capacity(blocks.len());
        for block in &mut blocks {
            double(&mut mask);
            masks.push(mask);
            xor(block, &mask);
            self.aes(block, encrypt);
        }
        let mut mixed = self.tweak;
        blocks.iter().for_each(|b| xor(&mut mixed, b));
        let mut mid = mixed;
        self.aes(&mut mid, encrypt);
        let mut m = mixed;
        xor(&mut m, &mid);
        let mut first = mid;
        xor(&mut first, &self.tweak);
        for block in blocks.iter_mut().skip(1) {
            double(&mut m);
            xor(block, &m);
            xor(&mut first, block);
        }
        blocks[0] = first;
        for ((block, mask), out) in blocks.iter_mut().zip(&masks).zip(bytes.chunks_exact_mut(16)) {
            self.aes(block, encrypt);
            xor(block, mask);
            out.copy_from_slice(block);
        }
    }
}

/// Whether something begins as encrypted files do.
pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn sealed_size(len: usize) -> usize {
    MAGIC.len() + NONCE + len + len.div_ceil(CHUNK) * TAG
}

fn xor(a: &mut Block, b: &Block) {
    a.iter_mut().zip(b).for_each(|(a, b)| *a ^= b);
}

/// Multiplies by two in GF(2^128), with the lowest byte first.
fn double(b: &mut Block) {
    let n = u128::from_le_bytes(*b);
    *b = ((n << 1) ^ if n >> 127 == 1 { 135 } else { 0 }).to_le_bytes();
}

/// Counts up, with the lowest byte first.
fn next(nonce: &mut [u8; NONCE]) {
    for b in nonce {
        *b = b.wrapping_add(1);
        if *b != 0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_comes_back() {
        let c = Cipher::new("correct horse");
        for len in [0, 1, 15, 16, 17, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 5] {
            let text: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
            let sealed = c.seal(&text);
            assert_eq!(sealed.len(), sealed_size(len));
            assert_eq!(c.open(&sealed).unwrap(), text);
            assert_ne!(c.seal(&text), sealed, "never twice the same");
        }
        for path in ["a", "Notes/Über uns 🌱.md", "a/b/c/exactly 16 bytes", &"long ".repeat(40)] {
            let sealed = c.seal_path(path);
            assert!(!sealed.contains("Notes") && sealed == c.seal_path(path));
            assert_eq!(c.open_path(&sealed).unwrap(), path);
        }
    }

    #[test]
    fn changes_and_other_passwords_are_noticed() {
        let c = Cipher::new("one");
        let mut sealed = c.seal(&[7; CHUNK + 100]);
        assert!(Cipher::new("two").open(&sealed).is_err());
        for at in [0, 10, 40, CHUNK + 60] {
            sealed[at] ^= 1;
            assert!(c.open(&sealed).is_err(), "{at}");
            sealed[at] ^= 1;
        }
        // Chunks in another order.
        let two = c.seal(&[7; 2 * CHUNK]);
        let (a, b) = two[32..].split_at(CHUNK + TAG);
        assert!(c.open(&[&two[..32], b, a].concat()).is_err());
        assert!(c.open(b"# A note").is_err() && c.open(b"").is_err());
        for bad in ["", "Welcome.md", "a", "AAAA", "a/b"] {
            assert_eq!(c.open_path(bad), None, "{bad}");
        }
    }
}
