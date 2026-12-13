//! Crash-safe install-key rotation.
//!
//! A sealed journal records the old and new keys before any data is touched.
//! The database is rekeyed first, documents are re-encrypted idempotently, and
//! the key file is swapped last. If the process stops at any point, the next
//! launch resumes from the journal (restoring the encrypted pre-rotation copy
//! if the database itself was interrupted mid-rekey).

use crate::{Store, StoreError, StoreResult, document_crypto, keyfile, security};
use hragents_core::audit::AuditActor;
use hragents_core::time::UtcInstant;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const JOURNAL_FILE: &str = "hragents.rotate";
const DB_BACKUP_FILE: &str = "hragents.db.pre-rotate";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub old_key: String,
    pub new_key: String,
    pub db_backup: String,
}

pub fn journal_path(data_dir: &Path) -> PathBuf {
    data_dir.join(JOURNAL_FILE)
}

fn backup_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DB_BACKUP_FILE)
}

/// Flush a just-copied file to stable storage. The pre-rotation copy is
/// the only way back from a torn rekey, so it must survive power loss,
/// not just process exit.
fn sync_file(path: &Path) -> StoreResult<()> {
    // Read+write handle: sync_all on a read-only handle is E_ACCESSDENIED
    // on Windows.
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| StoreError::Key(format!("open {} for sync: {error}", path.display())))?;
    file.sync_all()
        .map_err(|error| StoreError::Key(format!("sync {}: {error}", path.display())))?;
    Ok(())
}

/// Copy the encrypted database and seal the journal. Must be called after a
/// WAL checkpoint and before `rekey`.
pub fn begin(data_dir: &Path, db_path: &Path, old_key: &str, new_key: &str) -> StoreResult<()> {
    if !keyfile::is_valid_key(old_key) || !keyfile::is_valid_key(new_key) {
        return Err(StoreError::Key(
            "rotation keys must be 64 hexadecimal characters".into(),
        ));
    }
    let backup = backup_path(data_dir);
    remove_file_if_exists(&backup)?;
    fs::copy(db_path, &backup)
        .map_err(|error| StoreError::Key(format!("copy pre-rotation database: {error}")))?;
    sync_file(&backup)?;
    let journal = Journal {
        old_key: old_key.to_owned(),
        new_key: new_key.to_owned(),
        db_backup: DB_BACKUP_FILE.to_owned(),
    };
    keyfile::seal_file(
        &journal_path(data_dir),
        &serde_json::to_vec(&journal)
            .map_err(|error| StoreError::Key(format!("serialize journal: {error}")))?,
    )
}

/// Re-encrypt every document from the old key to the new one. Idempotent: files
/// already readable with the new key are left alone.
pub fn rotate_documents(
    documents_dir: &Path,
    old_key: Option<&[u8; 32]>,
    new_key: &[u8; 32],
) -> StoreResult<usize> {
    if !documents_dir.exists() {
        return Ok(0);
    }
    let mut rotated = 0usize;
    let entries = fs::read_dir(documents_dir)
        .map_err(|error| StoreError::Key(format!("read documents: {error}")))?;
    for entry in entries {
        let entry = entry.map_err(|error| StoreError::Key(format!("read entry: {error}")))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        // Stale staging files from an interrupted rotation are not
        // documents: remove them instead of leaving them to accumulate
        // (and to be swept into backups).
        if path.extension().and_then(std::ffi::OsStr::to_str) == Some("rotate-tmp") {
            let _ = fs::remove_file(&path);
            continue;
        }
        let stored = fs::read(&path)
            .map_err(|error| StoreError::Key(format!("read {}: {error}", path.display())))?;
        let plaintext = if document_crypto::is_encrypted(&stored) {
            match document_crypto::decrypt(new_key, &stored) {
                Ok(_) => continue,
                Err(_) => {
                    let old_key = old_key.ok_or_else(|| {
                        StoreError::Key(format!(
                            "{} is encrypted with an unknown key",
                            path.display()
                        ))
                    })?;
                    document_crypto::decrypt(old_key, &stored).map_err(|_| {
                        StoreError::Key(format!(
                            "{} cannot be decrypted with either rotation key",
                            path.display()
                        ))
                    })?
                }
            }
        } else {
            // Legacy plaintext document: encrypt it with the new key.
            stored
        };
        let encrypted = document_crypto::encrypt(new_key, &plaintext)?;
        // Durable replace: staging + fsync (errors propagate — a torn
        // rename over the only copy bricks the document) + rename +
        // directory sync.
        security::write_blob_durably(&path, &encrypted).map_err(StoreError::Key)?;
        rotated += 1;
    }
    Ok(rotated)
}

pub fn finish(data_dir: &Path) -> StoreResult<()> {
    // Remove the old-key backup first. If that fails, keep the journal so the
    // next launch retries instead of leaving a decryptable pre-rotation copy.
    remove_file_if_exists(&backup_path(data_dir))?;
    remove_file_if_exists(&journal_path(data_dir))?;
    // Make the deletions durable before reporting rotation complete:
    // a resurrected journal or backup after power loss would restart a
    // finished rotation against already-rotated keys.
    security::sync_dir(data_dir).map_err(StoreError::Key)
}

fn load_journal(data_dir: &Path) -> StoreResult<Option<Journal>> {
    let Some(raw) = keyfile::open_sealed_file(&journal_path(data_dir))? else {
        return Ok(None);
    };
    let journal: Journal = serde_json::from_slice(&raw)
        .map_err(|error| StoreError::Key(format!("parse rotation journal: {error}")))?;
    if !keyfile::is_valid_key(&journal.old_key) || !keyfile::is_valid_key(&journal.new_key) {
        return Err(StoreError::Key(
            "rotation journal contains an invalid key".into(),
        ));
    }
    Ok(Some(journal))
}

/// The pending rotation journal, if any, without completing it. Recovery
/// flows use this to require the supplied recovery key to match one of the
/// journal's key generations before the journal key becomes authority.
pub fn pending_journal(data_dir: &Path) -> StoreResult<Option<Journal>> {
    load_journal(data_dir)
}

/// Move a damaged/interrupted journal (and its pre-rotation backup) aside
/// so login/recovery can proceed. Callers must only invoke this after the
/// recovery key has proven authority by opening the database; the moved
/// files are kept under a quarantined name for inspection, never deleted.
pub fn quarantine_journal(data_dir: &Path) -> StoreResult<Option<PathBuf>> {
    let journal = journal_path(data_dir);
    if !journal.exists() {
        return Ok(None);
    }
    let stamp = UtcInstant::now().millis();
    let quarantined = data_dir.join(format!("{JOURNAL_FILE}.quarantined-{stamp}"));
    fs::rename(&journal, &quarantined).map_err(|error| {
        StoreError::Key(format!(
            "quarantine rotation journal {}: {error}",
            journal.display()
        ))
    })?;
    let backup = backup_path(data_dir);
    if backup.exists() {
        let quarantined_backup = data_dir.join(format!("{DB_BACKUP_FILE}.quarantined-{stamp}"));
        let _ = fs::rename(&backup, &quarantined_backup);
    }
    sync_parent_dir(data_dir);
    Ok(Some(quarantined))
}

fn sync_parent_dir(dir: &Path) {
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
    }
}

/// Resume an interrupted rotation's data rekey. Returns the active (new)
/// key when a journal was found.
///
/// This deliberately does NOT finish the rotation: the journal and the
/// pre-rotation backup survive until the caller has transferred key
/// custody (vault rewrap in vault mode, keyfile rewrite in legacy mode,
/// vault rebuild in recovery) and then calls `finish`. Finishing inside
/// `resume` — before any caller rewraps the vault — would brick the
/// install on a crash between the rekey and the rewrap, with no journal
/// left to recover from.
pub fn resume(data_dir: &Path, db_path: &Path) -> StoreResult<Option<String>> {
    let Some(journal) = load_journal(data_dir)? else {
        return Ok(None);
    };
    let old_key = journal.old_key.clone();
    let new_key = journal.new_key.clone();

    let new_opens = probe_opens(db_path, &new_key);
    if !new_opens {
        let old_opens = db_path.exists() && probe_opens(db_path, &old_key);
        if old_opens {
            let mut store = Store::open_encrypted(db_path, &old_key)?;
            store.rekey(&new_key)?;
        } else {
            let backup = data_dir.join(&journal.db_backup);
            if !backup.exists() {
                return Err(StoreError::Key(
                    "rotation interrupted and the pre-rotation backup is missing".into(),
                ));
            }
            remove_sidecars(db_path)?;
            fs::copy(&backup, db_path)
                .map_err(|error| StoreError::Key(format!("restore pre-rotation db: {error}")))?;
            sync_file(db_path)?;
            let mut store = Store::open_encrypted(db_path, &old_key)?;
            store.rekey(&new_key)?;
        }
    }

    let documents_dir = data_dir.join("documents");
    rotate_documents(
        &documents_dir,
        Some(&document_crypto::derive_key(&old_key)),
        &document_crypto::derive_key(&new_key),
    )?;
    // No legacy keyfile write here: in vault mode the DPAPI keyfile is
    // retired, and writing it would silently re-introduce auto-unlock.
    // Legacy callers rewrite the keyfile themselves before `finish`.

    let mut store = Store::open_encrypted(db_path, &new_key)?;
    store.append_audit(
        &AuditActor::system("key-rotation-resume"),
        "security.key_rotation_resumed",
        "system",
        "install-key",
        serde_json::json!({"documents": true, "reauth": false}),
        UtcInstant::now(),
    )?;
    Ok(Some(new_key))
}

/// Probe whether `key` opens a real installation database — without the
/// side effect of creating one. `Store::open_encrypted` on a missing
/// path migrates a fresh empty DB that "opens" with any key; treating
/// that as success would skip the backup restore and then `finish()`
/// would delete the only pre-rotation copy. An operator-less database
/// is likewise treated as empty (rotation only begins on a set-up
/// installation, which always has its operator row).
fn probe_opens(db_path: &Path, key: &str) -> bool {
    if !db_path.exists() {
        return false;
    }
    // No-migrate read-only probe: `open_encrypted` would migrate (and
    // snapshot) the database as a side effect of merely testing a key.
    match Store::open_read_only_encrypted(db_path, key) {
        Ok(store) => {
            let has_operator = store.query_count("operator").is_ok_and(|count| count > 0);
            let has_company = store.company_name().is_ok_and(|name| name.is_some());
            has_operator || has_company
        }
        Err(_) => false,
    }
}

fn remove_sidecars(db_path: &Path) -> StoreResult<()> {
    for suffix in ["-wal", "-shm"] {
        remove_file_if_exists(&PathBuf::from(format!("{}{suffix}", db_path.display())))?;
    }
    Ok(())
}

fn remove_file_if_exists(path: &Path) -> StoreResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(StoreError::Key(format!(
            "remove {}: {error}",
            path.display()
        ))),
    }
}
