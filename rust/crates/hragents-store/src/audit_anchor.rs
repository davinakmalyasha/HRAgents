use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditAnchor {
    pub seq: i64,
    pub head_hash: String,
    pub mac: String,
    pub updated_at_millis: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAnchorState {
    Ok,
    Missing,
    FileOnly,
    KeychainOnly,
    Mismatch,
    InvalidMac,
    Truncated,
    Diverged,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorSlotState {
    Present,
    Absent,
    Unsupported,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorSlotStatus {
    pub state: AnchorSlotState,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditAnchorStatus {
    pub state: AuditAnchorState,
    pub anchor_seq: Option<i64>,
    pub live_seq: i64,
    pub detail: String,
    pub file: AnchorSlotStatus,
    pub keychain: AnchorSlotStatus,
    pub repairable: bool,
}

#[derive(Serialize, Deserialize)]
struct CredentialPayload {
    instance: String,
    anchor: AuditAnchor,
}

pub fn anchor_path(data_dir: &Path) -> PathBuf {
    data_dir.join("audit.anchor.json")
}

fn instance_id(data_dir: &Path) -> String {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
    digest
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn credential_target(data_dir: &Path) -> String {
    format!("HRAgents.audit-anchor.{}", instance_id(data_dir))
}

/// Write the current chain head to both anchor slots. The MAC is keyed by the
/// database key, so editing the database without the key cannot move the
/// anchor. A failure after the first slot is written is reported; verification
/// will show the partial state instead of silently recreating it.
pub fn write(
    data_dir: &Path,
    key: &str,
    seq: i64,
    head_hash: &str,
    now_millis: i64,
) -> Result<(), String> {
    write_anchor(
        data_dir,
        AuditAnchor {
            seq,
            head_hash: head_hash.to_owned(),
            mac: sign(key, seq, head_hash),
            updated_at_millis: now_millis,
        },
    )
}

fn write_anchor(data_dir: &Path, anchor: AuditAnchor) -> Result<(), String> {
    #[cfg(windows)]
    write_keychain(data_dir, &anchor)?;
    write_file(data_dir, &anchor)?;
    #[cfg(windows)]
    {
        let file = read_file(data_dir)?;
        let keychain = read_keychain(data_dir)?;
        if file.as_ref() != Some(&anchor) || keychain.as_ref() != Some(&anchor) {
            return Err("audit anchor read-back mismatch after writing both slots".into());
        }
    }
    Ok(())
}

fn write_file(data_dir: &Path, anchor: &AuditAnchor) -> Result<(), String> {
    let path = anchor_path(data_dir);
    let temporary = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(anchor).map_err(|error| error.to_string())?;
    std::fs::write(&temporary, bytes).map_err(|error| error.to_string())?;
    // Flush the temp file before the rename and the directory entry after
    // it: a crash between the keychain write and a durable file rename is
    // exactly how the two slots end up disagreeing.
    {
        let handle = std::fs::OpenOptions::new()
            .write(true)
            .open(&temporary)
            .map_err(|error| error.to_string())?;
        handle.sync_all().map_err(|error| error.to_string())?;
    }
    let _ = crate::security::protect_path(&temporary);
    std::fs::rename(&temporary, &path).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent()
        && let Ok(dir) = std::fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    let _ = crate::security::protect_path(&path);
    Ok(())
}

fn read_file(data_dir: &Path) -> Result<Option<AuditAnchor>, String> {
    let bytes = match std::fs::read(anchor_path(data_dir)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    serde_json::from_slice(&bytes).map_err(|error| format!("invalid audit anchor file: {error}"))
}

pub fn read(data_dir: &Path) -> Option<AuditAnchor> {
    read_file(data_dir).ok().flatten()
}

/// Remove both slots. Used by restore and key rotation before the replacement
/// chain is anchored. A keychain failure stops the reset so a stale file cannot
/// be left behind unnoticed.
pub fn delete(data_dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    delete_keychain(data_dir)?;
    match std::fs::remove_file(anchor_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Repair a partial anchor by copying the intact slot to both locations. A
/// mismatch is never auto-repaired.
pub fn repair(data_dir: &Path) -> Result<(), String> {
    let file = read_file(data_dir)?;
    #[cfg(windows)]
    let keychain = read_keychain(data_dir)?;
    #[cfg(not(windows))]
    let keychain: Option<AuditAnchor> = None;
    match (file, keychain) {
        (Some(anchor), None) => write_anchor(data_dir, anchor),
        (None, Some(anchor)) => write_anchor(data_dir, anchor),
        (Some(file), Some(keychain)) => {
            // Both slots present but disagreeing: only a prefix chain (one
            // slot strictly newer) is repairable, by copying the newer
            // anchor to both. Same-seq disagreement is a true mismatch.
            if file.seq == keychain.seq {
                return Err("audit anchor repair requires exactly one intact slot".into());
            }
            let newer = if file.seq > keychain.seq {
                file
            } else {
                keychain
            };
            write_anchor(data_dir, newer)
        }
        _ => Err("audit anchor repair requires exactly one intact slot".into()),
    }
}

pub fn verify(
    data_dir: &Path,
    key: &str,
    live_seq: i64,
    live_head: Option<&str>,
    hash_at: impl Fn(i64) -> Option<String>,
) -> AuditAnchorStatus {
    let file = read_file(data_dir);
    #[cfg(windows)]
    let keychain = read_keychain(data_dir);
    #[cfg(not(windows))]
    let keychain: Result<Option<AuditAnchor>, String> = Ok(None);
    verify_slots(
        file,
        keychain,
        keychain_supported(),
        key,
        live_seq,
        live_head,
        hash_at,
    )
}

fn verify_slots(
    file: Result<Option<AuditAnchor>, String>,
    keychain: Result<Option<AuditAnchor>, String>,
    keychain_supported: bool,
    key: &str,
    live_seq: i64,
    live_head: Option<&str>,
    hash_at: impl Fn(i64) -> Option<String>,
) -> AuditAnchorStatus {
    let file_status = match &file {
        Ok(Some(_)) => AnchorSlotStatus {
            state: AnchorSlotState::Present,
            detail: "protected sidecar present".into(),
        },
        Ok(None) => AnchorSlotStatus {
            state: AnchorSlotState::Absent,
            detail: "protected sidecar absent".into(),
        },
        Err(error) => AnchorSlotStatus {
            state: AnchorSlotState::Error,
            detail: error.clone(),
        },
    };
    let keychain_status = if !keychain_supported {
        AnchorSlotStatus {
            state: AnchorSlotState::Unsupported,
            detail: "OS keychain anchor is only available on Windows".into(),
        }
    } else {
        match &keychain {
            Ok(Some(_)) => AnchorSlotStatus {
                state: AnchorSlotState::Present,
                detail: "Windows Credential Manager entry present".into(),
            },
            Ok(None) => AnchorSlotStatus {
                state: AnchorSlotState::Absent,
                detail: "Windows Credential Manager entry absent".into(),
            },
            Err(error) => AnchorSlotStatus {
                state: AnchorSlotState::Error,
                detail: error.clone(),
            },
        }
    };

    if file_status.state == AnchorSlotState::Error
        || keychain_status.state == AnchorSlotState::Error
    {
        return AuditAnchorStatus {
            state: AuditAnchorState::Unavailable,
            anchor_seq: None,
            live_seq,
            detail: format!(
                "audit anchor could not be read: file={}; keychain={}",
                file_status.detail, keychain_status.detail
            ),
            file: file_status,
            keychain: keychain_status,
            repairable: false,
        };
    }

    let file = file.unwrap_or(None);
    let keychain = if keychain_supported {
        keychain.unwrap_or(None)
    } else {
        None
    };
    let (state, anchor, repairable, detail) = match (file.as_ref(), keychain.as_ref()) {
        (None, None) => (
            AuditAnchorState::Missing,
            None,
            false,
            if live_seq == 0 {
                "no audit anchor exists yet".to_owned()
            } else {
                "both audit anchor slots are missing; restore a backup or explicitly re-anchor the verified database".into()
            },
        ),
        (Some(file), None) if !keychain_supported => {
            (AuditAnchorState::Ok, Some(file), false, String::new())
        }
        (Some(file), None) => (
            AuditAnchorState::FileOnly,
            Some(file),
            true,
            "the sidecar exists but the OS keychain anchor is missing".into(),
        ),
        (None, Some(keychain)) => (
            AuditAnchorState::KeychainOnly,
            Some(keychain),
            true,
            "the OS keychain anchor exists but the protected sidecar is missing".into(),
        ),
        (Some(file), Some(keychain)) if !same_anchor(file, keychain) => {
            // A crash between the two slot writes leaves the slots at
            // successive audit heads. When both anchors are MAC-valid and
            // each matches the live chain at its own seq (one is a prefix
            // of the other), the newer slot is authoritative — this is a
            // torn write, not tampering. Anything else stays a mismatch.
            match prefix_anchor(file, keychain, key, &hash_at) {
                Some(newer) => (
                    AuditAnchorState::Ok,
                    Some(newer),
                    true,
                    "anchor slots form a verified prefix chain; the newer slot was accepted and will be refreshed to both slots"
                        .into(),
                ),
                None => (
                    AuditAnchorState::Mismatch,
                    None,
                    false,
                    "the two audit anchor slots disagree; do not pay until the installation is restored or explicitly re-anchored".into(),
                ),
            }
        }
        (Some(anchor), _) => (AuditAnchorState::Ok, Some(anchor), false, String::new()),
    };

    let Some(anchor) = anchor else {
        return AuditAnchorStatus {
            state,
            anchor_seq: None,
            live_seq,
            detail,
            file: file_status,
            keychain: keychain_status,
            repairable,
        };
    };
    if anchor.mac != sign(key, anchor.seq, &anchor.head_hash) {
        return AuditAnchorStatus {
            state: AuditAnchorState::InvalidMac,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "the audit anchor MAC does not match; the anchor was edited or belongs to another key generation".into(),
            file: file_status,
            keychain: keychain_status,
            repairable: false,
        };
    }
    if anchor.seq > live_seq {
        return AuditAnchorStatus {
            state: AuditAnchorState::Truncated,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: format!(
                "the anchor records {} entries but the database has only {live_seq}; the audit tail was truncated",
                anchor.seq
            ),
            file: file_status,
            keychain: keychain_status,
            repairable: false,
        };
    }
    let Some(hash) = hash_at(anchor.seq) else {
        return AuditAnchorStatus {
            state: AuditAnchorState::Diverged,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "the anchored audit entry is missing".into(),
            file: file_status,
            keychain: keychain_status,
            repairable: false,
        };
    };
    if hash != anchor.head_hash {
        return AuditAnchorStatus {
            state: AuditAnchorState::Diverged,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "the anchored audit hash does not match the database".into(),
            file: file_status,
            keychain: keychain_status,
            repairable: false,
        };
    }
    if state != AuditAnchorState::Ok {
        return AuditAnchorStatus {
            state,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail,
            file: file_status,
            keychain: keychain_status,
            repairable,
        };
    }
    AuditAnchorStatus {
        state: AuditAnchorState::Ok,
        anchor_seq: Some(anchor.seq),
        live_seq,
        detail: if !detail.is_empty() {
            detail
        } else if live_head == Some(anchor.head_hash.as_str()) {
            "audit head matches both anchor slots".into()
        } else {
            "anchored prefix verified in both slots; later entries are not yet anchored".into()
        },
        file: file_status,
        keychain: keychain_status,
        repairable,
    }
}

/// Resolve a torn two-slot write: both anchors MAC-valid, at different
/// seqs, and each matching the live chain at its own seq. Returns the
/// newer anchor.
fn prefix_anchor<'a>(
    left: &'a AuditAnchor,
    right: &'a AuditAnchor,
    key: &str,
    hash_at: &impl Fn(i64) -> Option<String>,
) -> Option<&'a AuditAnchor> {
    if left.mac != sign(key, left.seq, &left.head_hash)
        || right.mac != sign(key, right.seq, &right.head_hash)
    {
        return None;
    }
    let (newer, older) = if left.seq > right.seq {
        (left, right)
    } else if right.seq > left.seq {
        (right, left)
    } else {
        return None;
    };
    if hash_at(newer.seq).as_deref() != Some(newer.head_hash.as_str())
        || hash_at(older.seq).as_deref() != Some(older.head_hash.as_str())
    {
        return None;
    }
    Some(newer)
}

fn same_anchor(left: &AuditAnchor, right: &AuditAnchor) -> bool {
    left.seq == right.seq && left.head_hash == right.head_hash && left.mac == right.mac
}

fn sign(key: &str, seq: i64, head_hash: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts any key");
    mac.update(b"hragents-audit-anchor-v1");
    mac.update(&seq.to_be_bytes());
    mac.update(head_hash.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(windows)]
fn keychain_supported() -> bool {
    true
}

#[cfg(not(windows))]
fn keychain_supported() -> bool {
    false
}

#[cfg(windows)]
mod windows_credential {
    use super::{AuditAnchor, CredentialPayload, credential_target};
    use std::ptr;
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn not_found() -> bool {
        std::io::Error::last_os_error().raw_os_error() == Some(ERROR_NOT_FOUND as i32)
    }

    pub(super) fn read_keychain(data_dir: &std::path::Path) -> Result<Option<AuditAnchor>, String> {
        let target: Vec<u16> = credential_target(data_dir)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut credential: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe {
            CredReadW(
                target.as_ptr(),
                CRED_TYPE_GENERIC,
                0,
                &mut credential as *mut *mut CREDENTIALW,
            )
        };
        if ok == 0 {
            if not_found() {
                return Ok(None);
            }
            return Err(format!(
                "Windows Credential Manager read failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        if credential.is_null() {
            return Err("Windows Credential Manager returned a null credential".into());
        }
        let bytes = unsafe {
            let value = &*credential;
            if value.CredentialBlob.is_null() || value.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(value.CredentialBlob, value.CredentialBlobSize as usize)
                    .to_vec()
            }
        };
        unsafe { CredFree(credential.cast()) };
        if bytes.is_empty() {
            return Err("Windows Credential Manager anchor is empty".into());
        }
        let payload: CredentialPayload = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid keychain anchor: {error}"))?;
        if payload.instance != super::instance_id(data_dir) {
            return Err("Windows Credential Manager anchor belongs to another installation".into());
        }
        Ok(Some(payload.anchor))
    }

    pub(super) fn write_keychain(
        data_dir: &std::path::Path,
        anchor: &AuditAnchor,
    ) -> Result<(), String> {
        let payload = CredentialPayload {
            instance: super::instance_id(data_dir),
            anchor: anchor.clone(),
        };
        let mut blob = serde_json::to_vec(&payload).map_err(|error| error.to_string())?;
        let mut target: Vec<u16> = credential_target(data_dir)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut username: Vec<u16> = "hragents"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| "anchor is too large")?,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: username.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&credential, 0) };
        if ok == 0 {
            return Err(format!(
                "Windows Credential Manager write failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    pub(super) fn delete_keychain(data_dir: &std::path::Path) -> Result<(), String> {
        let target: Vec<u16> = credential_target(data_dir)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 && !not_found() {
            return Err(format!(
                "Windows Credential Manager delete failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
use windows_credential::{delete_keychain, read_keychain, write_keychain};

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(key: &str, seq: i64, head: &str) -> AuditAnchor {
        AuditAnchor {
            seq,
            head_hash: head.into(),
            mac: sign(key, seq, head),
            updated_at_millis: 1,
        }
    }

    #[test]
    fn verification_distinguishes_missing_partial_and_mismatch() {
        let key = "test-key";
        let value = anchor(key, 1, "head");
        let missing = verify_slots(Ok(None), Ok(None), true, key, 1, Some("head"), |_| {
            Some("head".into())
        });
        assert_eq!(missing.state, AuditAnchorState::Missing);
        let file_only = verify_slots(
            Ok(Some(value.clone())),
            Ok(None),
            true,
            key,
            1,
            Some("head"),
            |_| Some("head".into()),
        );
        assert_eq!(file_only.state, AuditAnchorState::FileOnly);
        assert!(file_only.repairable);
        let keychain_only = verify_slots(
            Ok(None),
            Ok(Some(value.clone())),
            true,
            key,
            1,
            Some("head"),
            |_| Some("head".into()),
        );
        assert_eq!(keychain_only.state, AuditAnchorState::KeychainOnly);
        assert!(keychain_only.repairable);
        let unsupported = verify_slots(
            Ok(Some(value.clone())),
            Ok(None),
            false,
            key,
            1,
            Some("head"),
            |_| Some("head".into()),
        );
        assert_eq!(unsupported.state, AuditAnchorState::Ok);
        let other = anchor(key, 1, "other");
        let mismatch = verify_slots(
            Ok(Some(value)),
            Ok(Some(other)),
            true,
            key,
            1,
            Some("head"),
            |_| Some("head".into()),
        );
        assert_eq!(mismatch.state, AuditAnchorState::Mismatch);
        assert!(!mismatch.repairable);
    }

    #[test]
    fn torn_write_prefix_mismatch_resolves_to_the_newer_slot() {
        let key = "test-key";
        let older = anchor(key, 2, "head2");
        let newer = anchor(key, 3, "head3");
        let hash_at = |seq: i64| match seq {
            2 => Some("head2".to_string()),
            3 => Some("head3".to_string()),
            _ => None,
        };
        let torn = verify_slots(
            Ok(Some(older)),
            Ok(Some(newer.clone())),
            true,
            key,
            3,
            Some("head3"),
            hash_at,
        );
        assert_eq!(torn.state, AuditAnchorState::Ok);
        assert_eq!(torn.anchor_seq, Some(3));
        assert!(torn.repairable);

        // Same-seq disagreement is a true mismatch, never a prefix chain.
        let fork = anchor(key, 3, "forked");
        let hash_at = |seq: i64| match seq {
            3 => Some("head3".to_string()),
            _ => None,
        };
        let forked = verify_slots(
            Ok(Some(fork)),
            Ok(Some(newer)),
            true,
            key,
            3,
            Some("head3"),
            hash_at,
        );
        assert_eq!(forked.state, AuditAnchorState::Mismatch);
        assert!(!forked.repairable);
    }

    #[test]
    fn verification_detects_bad_mac_truncation_and_divergence() {
        let key = "test-key";
        let mut value = anchor(key, 2, "head");
        value.mac = "bad".into();
        let invalid = verify_slots(
            Ok(Some(value.clone())),
            Ok(Some(value)),
            true,
            key,
            2,
            Some("head"),
            |_| Some("head".into()),
        );
        assert_eq!(invalid.state, AuditAnchorState::InvalidMac);
        let value = anchor(key, 2, "head");
        let truncated = verify_slots(
            Ok(Some(value.clone())),
            Ok(Some(value.clone())),
            true,
            key,
            1,
            Some("head"),
            |_| Some("head".into()),
        );
        assert_eq!(truncated.state, AuditAnchorState::Truncated);
        let diverged = verify_slots(
            Ok(Some(value.clone())),
            Ok(Some(value)),
            true,
            key,
            2,
            Some("head"),
            |_| Some("different".into()),
        );
        assert_eq!(diverged.state, AuditAnchorState::Diverged);
    }

    #[cfg(windows)]
    #[test]
    fn partial_slots_are_detected_and_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let key = "test-key";
        let value = anchor(key, 3, "head");
        write_keychain(dir.path(), &value).unwrap();
        let status = verify(dir.path(), key, 3, Some("head"), |_| Some("head".into()));
        assert_eq!(status.state, AuditAnchorState::KeychainOnly);
        assert!(status.repairable);
        repair(dir.path()).unwrap();
        assert_eq!(
            verify(dir.path(), key, 3, Some("head"), |_| Some("head".into())).state,
            AuditAnchorState::Ok
        );
        std::fs::remove_file(anchor_path(dir.path())).unwrap();
        repair(dir.path()).unwrap();
        assert_eq!(
            verify(dir.path(), key, 3, Some("head"), |_| Some("head".into())).state,
            AuditAnchorState::Ok
        );
        delete(dir.path()).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn credential_manager_round_trip_is_instance_scoped_and_cleaned_up() {
        let dir = tempfile::tempdir().unwrap();
        let value = anchor("test-key", 3, "head");
        write_keychain(dir.path(), &value).unwrap();
        assert_eq!(read_keychain(dir.path()).unwrap(), Some(value));
        delete_keychain(dir.path()).unwrap();
        assert_eq!(read_keychain(dir.path()).unwrap(), None);
    }
}
