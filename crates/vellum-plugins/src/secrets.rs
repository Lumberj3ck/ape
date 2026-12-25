//! Keys and passwords that plugins ask to keep. They are stored outside the vault, so that they
//! are not shared or synced with it, in a file that only this user can read.

use serde_json::{Map, Value};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

/// The same for a folder every time, and different for others (64-bit FNV-1a).
pub fn vault_id(root: &Path) -> String {
    let hash = root.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

pub fn load(file: &Path) -> io::Result<Value> {
    match fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice::<Map<String, Value>>(&bytes)?.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Map::new().into()),
        Err(e) => Err(e),
    }
}

pub fn save(file: &Path, json: &[u8]) -> io::Result<()> {
    serde_json::from_slice::<Map<String, Value>>(json)?;
    DirBuilder::new().recursive(true).mode(0o700).create(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let new = file.with_extension(format!("{}.new", std::process::id()));
    let result = (|| {
        let mut out = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        out.write_all(json)?;
        out.sync_all()?;
        fs::rename(&new, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_the_user_can_read_them() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("secrets/x.json");
        assert_eq!(load(&file).unwrap(), serde_json::json!({}));
        for json in [r#"{"k":"1"}"#, r#"{"k":"2"}"#] {
            save(&file, json.as_bytes()).unwrap();
            assert_eq!(load(&file).unwrap().to_string(), json);
        }
        assert!(save(&file, b"[]").is_err());
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        assert_ne!(vault_id(Path::new("/a")), vault_id(Path::new("/b")));
    }
}
