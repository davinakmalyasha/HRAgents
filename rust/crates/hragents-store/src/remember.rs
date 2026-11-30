//! Optional "stay signed in" record.
//!
//! The operator may opt into a 90-day passwordless start on this Windows
//! account. The record holds the SQLCipher database key sealed with DPAPI
//! (`keyfile::seal_file`), so it cannot be read by another Windows user or
//! copied to another machine. It is not part of any backup, and signing out,
//! disabling the option, or reaching the expiry deletes it.
//!
//! This is a deliberate, disclosed trade-off: during the window, anyone who
//! can already use this Windows account can open HRAgents without the HR
//! password. The password still gates enabling the option, and the idle lock
//! still closes the database.

use crate::keyfile;
use crate::{StoreError, StoreResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const RECORD_FILE_NAME: &str = "hragents.remember.json";
pub const WINDOW_DAYS: i64 = 90;
const WINDOW_MS: i64 = WINDOW_DAYS * 24 * 60 * 60 * 1000;
const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RememberedSignIn {
    pub version: u32,
    pub username: String,
    pub db_key: String,
    /// Unix milliseconds. After this instant the record is useless and is
    /// removed on the next read.
    pub expires_at_ms: i64,
}

pub fn record_path(data_dir: &Path) -> PathBuf {
    data_dir.join(RECORD_FILE_NAME)
}

/// 90 days from now, in Unix milliseconds.
pub fn window_end_ms(now_ms: i64) -> i64 {
    now_ms.saturating_add(WINDOW_MS)
}

pub fn save(
    data_dir: &Path,
    username: &str,
    db_key: &str,
    expires_at_ms: i64,
) -> StoreResult<RememberedSignIn> {
    let record = RememberedSignIn {
        version: FORMAT_VERSION,
        username: username.trim().to_lowercase(),
        db_key: db_key.to_owned(),
        expires_at_ms,
    };
    let bytes = serde_json::to_vec(&record)
        .map_err(|error| StoreError::Key(format!("encode sign-in record: {error}")))?;
    keyfile::seal_file(&record_path(data_dir), &bytes)?;
    Ok(record)
}

/// Load the record if it is present, readable, current, and the key is
/// well-formed. Anything else — expiry, tampering, a leftover from a rotated
/// key — is removed so the app falls back to the password gate.
pub fn load(data_dir: &Path, now_ms: i64) -> StoreResult<Option<RememberedSignIn>> {
    let path = record_path(data_dir);
    let Some(bytes) = keyfile::open_sealed_file(&path)? else {
        return Ok(None);
    };
    let record = serde_json::from_slice::<RememberedSignIn>(&bytes).map_err(|_| {
        StoreError::Key(
            "the stay-signed-in record is unreadable; sign in with your password".into(),
        )
    });
    let record = match record {
        Ok(record) => record,
        Err(error) => {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
    };
    if record.version != FORMAT_VERSION
        || record.expires_at_ms <= now_ms
        || !keyfile::is_valid_key(&record.db_key)
        || record.username.is_empty()
    {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    }
    Ok(Some(record))
}

/// Forget the record. A missing file is success: the desired state is "off".
pub fn clear(data_dir: &Path) -> StoreResult<()> {
    match std::fs::remove_file(record_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(StoreError::Key(format!(
            "remove stay-signed-in record: {error}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn round_trips_and_clears() {
        let dir = temp();
        let key = "ab".repeat(32);
        let expires = window_end_ms(1_000);
        let saved = save(dir.path(), "Rina", &key, expires).unwrap();
        assert_eq!(saved.username, "rina");

        let loaded = load(dir.path(), 2_000).unwrap().expect("record");
        assert_eq!(loaded.db_key, key);
        assert_eq!(loaded.expires_at_ms, expires);

        clear(dir.path()).unwrap();
        assert!(load(dir.path(), 2_000).unwrap().is_none());
        // Clearing twice stays a no-op.
        clear(dir.path()).unwrap();
    }

    #[test]
    fn expired_records_are_removed() {
        let dir = temp();
        save(dir.path(), "rina", &"cd".repeat(32), window_end_ms(1_000)).unwrap();
        assert!(
            load(dir.path(), window_end_ms(1_000) + 1)
                .unwrap()
                .is_none()
        );
        assert!(
            !record_path(dir.path()).exists(),
            "expired record must be deleted"
        );
    }

    #[test]
    fn malformed_keys_are_rejected_and_removed() {
        let dir = temp();
        save(dir.path(), "rina", "not-a-key", window_end_ms(1_000)).unwrap();
        assert!(load(dir.path(), 2_000).unwrap().is_none());
        assert!(!record_path(dir.path()).exists());
    }

    #[test]
    fn window_is_ninety_days() {
        let start = 1_000_000;
        assert_eq!(window_end_ms(start) - start, 90 * 24 * 60 * 60 * 1000);
    }
}
