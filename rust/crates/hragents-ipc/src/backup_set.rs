//! Encrypted backup set: database, uploaded documents, and the key vault.
//!
//! The archive is a plain ZIP container (no meaningful compression on
//! ciphertext). Every member is hashed in `manifest.json`, and restore verifies
//! hashes before opening the database. The raw install key is never included;
//! the password-bound vault travels with the archive, and a restore on another
//! machine uses the exported recovery key.

use crate::{AppError, AppResult};
use hragents_core::error::DomainError;
use hragents_store::{Store, keyfile, security};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "hragents-backup-set/1";
/// Written into a pre-restore snapshot only after every member has been
/// copied in. Rollback refuses snapshots without it, so a crash halfway
/// through snapshot creation can never be mistaken for a complete copy.
pub const SNAPSHOT_SENTINEL: &str = "snapshot-complete";
const MANIFEST: &str = "manifest.json";
const DB_MEMBER: &str = "hragents.db";
const KEY_MEMBER: &str = "hragents.key";
const KEYS_MEMBER: &str = "hragents.keys.json";
const DOCS_PREFIX: &str = "documents/";
/// Restore-side resource ceilings. A `.hrbackup` can come from another
/// machine, so its manifest must not be able to force unbounded memory or
/// disk use before any hash is checked.
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_EXTRACTED_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const MAX_DOCUMENT_MEMBERS: usize = 1_000_000;

/// Best-effort fsync of a file's parent directory so a rename/copy into
/// it is itself durable. Directory sync is a no-op or error on some
/// platforms (Windows) — failure here must never fail the operation.
fn sync_parent_dir(path: &Path) {
    if let Some(parent) = path.parent()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub created_at_ms: i64,
    pub schema_version: i64,
    pub audit_entries: usize,
    pub key_included: bool,
    #[serde(default)]
    pub keys_included: bool,
    /// `omitted` for a password-bound vault, or the legacy protection mode.
    #[serde(default)]
    pub key_protection: String,
    pub documents: usize,
    pub files: BTreeMap<String, String>,
}

pub fn create(
    archive: &Path,
    db: &Path,
    documents_dir: &Path,
    key_file: Option<&Path>,
    keys_file: Option<&Path>,
    key_override: Option<&str>,
) -> AppResult<u64> {
    if !db.exists() {
        return Err(AppError::Export(format!(
            "database not found: {}",
            db.display()
        )));
    }
    if archive.exists() {
        return Err(AppError::Export(format!(
            "backup path already exists: {}",
            archive.display()
        )));
    }
    let staging = archive.with_extension("hrbackup-tmp");
    remove_if_exists(&staging)?;
    let mut staging_guard = FileGuard {
        path: &staging,
        armed: true,
    };

    // A backup set must never carry the raw install key. Require the
    // password-bound vault, which is portable with the recovery key, and
    // refuse a legacy install that has only `hragents.key`.
    let vault_present = keys_file.is_some_and(|path| path.is_file());
    if !vault_present {
        return Err(AppError::Domain(DomainError::validation(
            "E_BACKUP_NEEDS_VAULT",
            "create a password-bound key vault and export the recovery key before making a backup set; the raw install key is never written into the archive",
        )));
    }

    let mut sources: Vec<(String, PathBuf)> = vec![(DB_MEMBER.to_owned(), db.to_path_buf())];
    if let Some(keys_file) = keys_file.filter(|path| path.is_file()) {
        sources.push((KEYS_MEMBER.to_owned(), keys_file.to_path_buf()));
    }
    let mut documents = 0usize;
    if documents_dir.is_dir() {
        let entries = fs::read_dir(documents_dir)
            .map_err(|error| AppError::Export(format!("read documents: {error}")))?;
        for entry in entries {
            let entry = entry.map_err(|error| AppError::Export(format!("read entry: {error}")))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| AppError::Export("document name is not UTF-8".into()))?;
            // Torn staging files are not documents: rotation temps,
            // legacy-encryption temps, and in-flight durable uploads
            // (a concurrent upload's staging name must never enter a
            // backup set — the atomic rename makes the final name the
            // only publishable one).
            if name.ends_with(".rotate-tmp")
                || name.ends_with(".enc-tmp")
                || name.contains(".uploading-")
            {
                continue;
            }
            sources.push((format!("{DOCS_PREFIX}{name}"), path));
            documents += 1;
        }
    }

    let plaintext = keyfile::is_plaintext_sqlite(db)?;
    let key = match key_override {
        Some(key) => Some(key.to_owned()),
        None if plaintext => None,
        None => key_file
            .filter(|path| path.is_file())
            .map(keyfile::read_key)
            .transpose()?,
    };
    if !plaintext && key.is_none() {
        return Err(AppError::Domain(DomainError::validation(
            "E_BACKUP_KEY_REQUIRED",
            "the database is encrypted; unlock the app or supply the 64-hex recovery key to create a backup set",
        )));
    }
    let store = match key.as_deref() {
        Some(key) => Store::open_encrypted(db, key)?,
        None => Store::open(db)?,
    };
    store.checkpoint()?;
    // Hash AFTER the checkpoint and after opening the store (which may
    // run migrations): hashing before could freeze pre-checkpoint bytes
    // in the manifest while the archive carries post-checkpoint ones.
    let mut files = BTreeMap::new();
    for (name, path) in &sources {
        files.insert(name.clone(), sha256_file(path)?);
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        created_at_ms: hragents_core::time::UtcInstant::now().millis(),
        schema_version: store.schema_version()?,
        // Incremental (anchor-trusted tail) with full fallback: backup
        // creation must not re-hash a multi-year chain every night.
        // Restore still runs the authoritative full verification.
        audit_entries: store.verify_audit_incremental()?.0.entries,
        key_included: false,
        keys_included: vault_present,
        key_protection: "omitted".into(),
        documents,
        files,
    };
    drop(store);

    let file = create_private_file(&staging)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o600);
    zip.start_file(MANIFEST, options)
        .map_err(|error| AppError::Export(format!("write manifest: {error}")))?;
    zip.write_all(
        &serde_json::to_vec_pretty(&manifest)
            .map_err(|error| AppError::Export(format!("serialize manifest: {error}")))?,
    )
    .map_err(|error| AppError::Export(format!("write manifest: {error}")))?;
    for (name, path) in &sources {
        zip.start_file(name.as_str(), options)
            .map_err(|error| AppError::Export(format!("add {name}: {error}")))?;
        let mut source = fs::File::open(path)
            .map_err(|error| AppError::Export(format!("open {name}: {error}")))?;
        std::io::copy(&mut source, &mut zip)
            .map_err(|error| AppError::Export(format!("copy {name}: {error}")))?;
    }
    let zip_file = zip
        .finish()
        .map_err(|error| AppError::Export(format!("finish backup set: {error}")))?;
    // Durability: a "successful" backup must survive power loss — flush
    // the archive bytes before the rename installs it, and the parent
    // directory after, so neither the data nor its name can tear.
    zip_file
        .sync_all()
        .map_err(|error| AppError::Export(format!("sync backup set: {error}")))?;
    drop(zip_file);
    security::protect_path(&staging).map_err(AppError::Export)?;
    fs::rename(&staging, archive)
        .map_err(|error| AppError::Export(format!("install backup set: {error}")))?;
    sync_parent_dir(archive);
    staging_guard.armed = false;
    security::protect_path(archive).map_err(AppError::Export)?;
    Ok(fs::metadata(archive)
        .map_err(|error| AppError::Export(format!("stat backup set: {error}")))?
        .len())
}

pub fn restore(archive: &Path, dest: &Path, key_override: Option<&str>) -> AppResult<Manifest> {
    if dest.exists() {
        return Err(AppError::Export(format!(
            "restore destination already exists: {}",
            dest.display()
        )));
    }
    let staging = dest.with_extension("restore-staging");
    remove_dir_if_exists(&staging)?;
    let mut staging_guard = DirGuard {
        path: &staging,
        armed: true,
    };
    security::protect_dir(&staging).map_err(AppError::Export)?;

    let file = fs::File::open(archive)
        .map_err(|error| AppError::Export(format!("open backup set: {error}")))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|error| AppError::Export(format!("read backup set: {error}")))?;
    let manifest: Manifest = {
        let mut manifest = zip
            .by_name(MANIFEST)
            .map_err(|error| AppError::Export(format!("manifest missing: {error}")))?;
        if manifest.size() > MAX_MANIFEST_BYTES {
            return Err(AppError::Export(format!(
                "backup manifest exceeds the {} MiB restore limit",
                MAX_MANIFEST_BYTES / (1024 * 1024)
            )));
        }
        let mut raw = Vec::new();
        manifest
            .by_ref()
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_end(&mut raw)
            .map_err(|error| AppError::Export(format!("read manifest: {error}")))?;
        if raw.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(AppError::Export(
                "backup manifest exceeds the restore limit".into(),
            ));
        }
        serde_json::from_slice(&raw)
            .map_err(|error| AppError::Export(format!("parse manifest: {error}")))?
    };
    if manifest.format != FORMAT {
        return Err(AppError::Export(format!(
            "unsupported backup format {}",
            manifest.format
        )));
    }
    // The manifest is attacker-controlled until the hashes verify, so
    // cross-check it against itself and the physical zip before extracting
    // anything: no raw-key member (ever), no unlisted zip members, and
    // counts that agree with the file table.
    if manifest.key_included || manifest.files.contains_key(KEY_MEMBER) {
        return Err(AppError::Export(
            "backup set contains the raw install key; refusing to restore it".into(),
        ));
    }
    if zip.by_name(KEY_MEMBER).is_ok() {
        return Err(AppError::Export(
            "backup set contains the raw install key; refusing to restore it".into(),
        ));
    }
    for index in 0..zip.len() {
        let member = zip
            .by_index(index)
            .map_err(|error| AppError::Export(format!("read backup member: {error}")))?;
        let name = member
            .name()
            .map_err(|error| AppError::Export(format!("read backup member name: {error}")))?
            .into_owned();
        if name != MANIFEST && !manifest.files.contains_key(&name) {
            return Err(AppError::Export(format!(
                "backup contains unlisted member {name}"
            )));
        }
    }
    if !manifest.files.contains_key(DB_MEMBER) {
        return Err(AppError::Export(
            "backup manifest has no database member".into(),
        ));
    }
    if manifest.keys_included != manifest.files.contains_key(KEYS_MEMBER) {
        return Err(AppError::Export(
            "backup manifest key-vault flag disagrees with its file table".into(),
        ));
    }
    if manifest.documents > MAX_DOCUMENT_MEMBERS {
        return Err(AppError::Export(
            "backup manifest document count exceeds the restore limit".into(),
        ));
    }
    let document_members = manifest
        .files
        .keys()
        .filter(|name| name.starts_with(DOCS_PREFIX))
        .count();
    let keys_members = usize::from(manifest.keys_included);
    if document_members != manifest.documents
        || manifest.files.len() != manifest.documents + 1 + keys_members
    {
        return Err(AppError::Export(
            "backup manifest counts disagree with its file table".into(),
        ));
    }
    if !(1..=hragents_store::SCHEMA_VERSION).contains(&manifest.schema_version) {
        return Err(AppError::Export(format!(
            "backup manifest schema version {} is not supported by this binary",
            manifest.schema_version
        )));
    }
    let mut total_written: u64 = 0;
    for (name, expected) in &manifest.files {
        if !valid_member_name(name) {
            return Err(AppError::Export(format!("unexpected backup member {name}")));
        }
        let mut member = zip
            .by_name(name)
            .map_err(|error| AppError::Export(format!("member {name} missing: {error}")))?;
        let output = staging.join(name);
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                AppError::Export(format!("create {}: {error}", parent.display()))
            })?;
            security::protect_path(parent).map_err(AppError::Export)?;
        }
        // Size caps before extraction: a restored archive must not be
        // able to fill the staging disk (zip-bomb) — members are bounded
        // well above any real company database/documents payload.
        const MAX_MEMBER_BYTES: u64 = 8 * 1024 * 1024 * 1024;
        if member.size() > MAX_MEMBER_BYTES {
            return Err(AppError::Export(format!(
                "backup member {name} exceeds the 8 GiB restore limit"
            )));
        }
        let mut handle = create_private_file(&output)?;
        let mut hasher = Sha256::new();
        let mut written: u64 = 0;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = member
                .read(&mut buffer)
                .map_err(|error| AppError::Export(format!("read {name}: {error}")))?;
            if read == 0 {
                break;
            }
            written += read as u64;
            total_written += read as u64;
            if written > MAX_MEMBER_BYTES {
                return Err(AppError::Export(format!(
                    "backup member {name} exceeds the 8 GiB restore limit"
                )));
            }
            if total_written > MAX_TOTAL_EXTRACTED_BYTES {
                return Err(AppError::Export(
                    "backup set exceeds the 16 GiB total restore limit".into(),
                ));
            }
            hasher.update(&buffer[..read]);
            handle
                .write_all(&buffer[..read])
                .map_err(|error| AppError::Export(format!("write {name}: {error}")))?;
        }
        // Flush before the hash-verified member is ever trusted or the
        // staging tree is installed: an unsynced member can tear on
        // power loss while its hash already matched in page cache.
        handle
            .sync_all()
            .map_err(|error| AppError::Export(format!("sync {name}: {error}")))?;
        drop(handle);
        let actual = encode_hex(&hasher.finalize());
        if &actual != expected {
            return Err(AppError::Export(format!(
                "hash mismatch for {name}: expected {expected}, got {actual}"
            )));
        }
    }

    let db = staging.join(DB_MEMBER);
    let keys_file = staging.join(KEYS_MEMBER);
    let plaintext = keyfile::is_plaintext_sqlite(&db)?;
    // The raw-key member is refused above, so an encrypted database can
    // only open with the operator-supplied recovery key.
    let key = if plaintext {
        None
    } else {
        match key_override {
            Some(key) => Some(key.to_owned()),
            None if keys_file.is_file() => {
                return Err(AppError::Export(
                    "this backup uses a password-bound key vault; restore with the 64-hex recovery key"
                        .into(),
                ));
            }
            None => None,
        }
    };
    // Cross-check the manifest's schema claim against the restored file
    // through a no-migrate open (a migrating open would rewrite the very
    // version being checked). The audit-entry count is verified HERE,
    // before migration: every migration step appends its own
    // schema.migrated audit rows, so a pre-upgrade backup restored on a
    // newer binary legitimately gains entries during the migrating
    // open below — comparing after migration made every older-schema
    // backup unrestorable on the current binary.
    let (restored_version, restored_entries) = match key.as_deref() {
        Some(key) => {
            let store = Store::open_read_only_encrypted(&db, key)?;
            (store.schema_version()?, store.verify_audit()?.entries)
        }
        None => {
            let store = Store::open_read_only(&db)?;
            (store.schema_version()?, store.verify_audit()?.entries)
        }
    };
    if restored_version != manifest.schema_version {
        return Err(AppError::Export(format!(
            "restored database schema {restored_version} disagrees with the backup manifest ({})",
            manifest.schema_version
        )));
    }
    if restored_entries != manifest.audit_entries {
        return Err(AppError::Export(format!(
            "audit entries changed: manifest {}, restored {restored_entries}",
            manifest.audit_entries
        )));
    }
    let store = match key.as_deref() {
        Some(key) => Store::open_encrypted(&db, key)?,
        None => Store::open(&db)?,
    };
    if store.integrity_check()? != "ok" {
        return Err(AppError::Export(
            "restored database integrity failed".into(),
        ));
    }
    // Post-migration the chain must still verify end-to-end (migration
    // appends only its own schema.migrated receipts).
    store.verify_audit()?;
    drop(store);
    fs::rename(&staging, dest)
        .map_err(|error| AppError::Export(format!("install restored data: {error}")))?;
    sync_parent_dir(dest);
    staging_guard.armed = false;
    security::protect_dir(dest).map_err(AppError::Export)?;
    for name in [DB_MEMBER, KEY_MEMBER, KEYS_MEMBER] {
        let path = dest.join(name);
        if path.is_file() {
            security::protect_path(&path).map_err(AppError::Export)?;
        }
    }
    let documents = dest.join(DOCS_PREFIX);
    if documents.is_dir() {
        security::protect_dir(&documents).map_err(AppError::Export)?;
    }
    if let Some(key) = key.as_deref() {
        let store = Store::open_encrypted(dest.join(DB_MEMBER), key)?;
        let (seq, head) = store.audit_tail()?;
        if let Some(head) = head {
            hragents_store::audit_anchor::write(
                dest,
                key,
                seq,
                &head,
                hragents_core::time::UtcInstant::now().millis(),
            )
            .map_err(AppError::Export)?;
        }
    }
    Ok(manifest)
}

struct FileGuard<'a> {
    path: &'a Path,
    armed: bool,
}

impl Drop for FileGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(self.path);
        }
    }
}

struct DirGuard<'a> {
    path: &'a Path,
    armed: bool,
}

impl Drop for DirGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(self.path);
        }
    }
}

fn create_private_file(path: &Path) -> AppResult<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| AppError::Export(format!("create {}: {error}", path.display())))
    }
    #[cfg(not(unix))]
    {
        let file = fs::File::create(path)
            .map_err(|error| AppError::Export(format!("create {}: {error}", path.display())))?;
        security::protect_path(path).map_err(AppError::Export)?;
        Ok(file)
    }
}

fn valid_member_name(name: &str) -> bool {
    // The raw key member is never valid on restore (see the manifest
    // cross-checks in `restore`); this validator is defense in depth.
    if name == DB_MEMBER || name == KEYS_MEMBER {
        return true;
    }
    let Some(document) = name.strip_prefix(DOCS_PREFIX) else {
        return false;
    };
    !document.is_empty()
        && document != "."
        && document != ".."
        && !document.contains('/')
        && !document.contains('\\')
}

fn sha256_file(path: &Path) -> AppResult<String> {
    let mut file =
        fs::File::open(path).map_err(|error| AppError::Export(format!("open file: {error}")))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| AppError::Export(format!("read file: {error}")))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(encode_hex(&hasher.finalize()))
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn remove_if_exists(path: &Path) -> AppResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::Export(format!(
            "remove {}: {error}",
            path.display()
        ))),
    }
}

fn remove_dir_if_exists(path: &Path) -> AppResult<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::Export(format!(
            "remove {}: {error}",
            path.display()
        ))),
    }
}

/// Members the desktop restore moves aside before installing a backup.
pub const RESTORE_FILE_MEMBERS: [&str; 5] = [
    "hragents.db",
    "hragents.db-wal",
    "hragents.db-shm",
    "hragents.keys.json",
    "hragents.key",
];

/// Roll a live data directory back to its pre-restore snapshot after an
/// interrupted restore. Only runs when the snapshot still holds the database:
/// a snapshot without `hragents.db` means the crash happened mid-snapshot and
/// the live tree must be left untouched for manual recovery. Partially
/// installed files from the failed restore are removed first so they cannot
/// mix with the snapshot. Returns the restored member names.
pub fn rollback_snapshot(data_dir: &Path, snapshot: &Path) -> AppResult<Vec<String>> {
    if !snapshot.join(DB_MEMBER).is_file() || !snapshot.join(SNAPSHOT_SENTINEL).is_file() {
        return Err(AppError::Export(format!(
            "snapshot is incomplete (no {} or {} in {}); leaving the live data untouched for manual recovery",
            DB_MEMBER,
            SNAPSHOT_SENTINEL,
            snapshot.display()
        )));
    }
    // Copy (never move) out of the snapshot: a crash or failure midway
    // through rollback leaves the snapshot intact so the repair can be
    // retried idempotently instead of stranding a half-restored live tree.
    let mut restored = Vec::new();
    for name in RESTORE_FILE_MEMBERS {
        let from = snapshot.join(name);
        if from.exists() {
            let live = data_dir.join(name);
            remove_if_exists(&live)?;
            fs::copy(&from, &live)
                .map_err(|error| AppError::Export(format!("restore rollback {name}: {error}")))?;
            security::protect_path(&live).map_err(AppError::Export)?;
            restored.push(name.to_owned());
        }
    }
    let live_docs = data_dir.join("documents");
    let snapshot_docs = snapshot.join("documents");
    // Never delete the live document vault unless the snapshot holds a
    // copy to put back: a snapshot taken before any documents existed
    // (or an interrupted snapshot) must not turn rollback into data loss.
    if snapshot_docs.exists() {
        remove_dir_if_exists(&live_docs)?;
        copy_tree(&snapshot_docs, &live_docs)
            .map_err(|error| AppError::Export(format!("restore rollback documents: {error}")))?;
        security::protect_dir(&live_docs).map_err(AppError::Export)?;
        restored.push("documents".to_owned());
    }
    Ok(restored)
}

/// Recursively copy a directory tree (documents vaults are flat, but this
/// stays correct if subdirectories ever appear).
pub fn copy_tree(source: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            // Copy through the writer handle and sync it: snapshot/
            // rollback copies must be durable before any sentinel or
            // install step trusts them (a read-only reopen + sync is
            // denied on Windows, and copied ACLs can be restrictive).
            let mut source = fs::File::open(&from)?;
            let mut dest = fs::File::create(&to)?;
            std::io::copy(&mut source, &mut dest)?;
            dest.sync_all()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plaintext_archive(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let db = dir.join("hragents.db");
        drop(Store::open(&db).unwrap());
        let documents = dir.join("documents");
        fs::create_dir_all(&documents).unwrap();
        fs::write(documents.join("cv.txt"), b"candidate cv").unwrap();
        let key_file = dir.join("hragents.key");
        fs::write(&key_file, b"raw key that must never be archived").unwrap();
        let keys_file = dir.join("hragents.keys.json");
        fs::write(&keys_file, b"{}").unwrap();
        let archive = dir.join("set.hrbackup");
        create(
            &archive,
            &db,
            &documents,
            Some(&key_file),
            Some(&keys_file),
            None,
        )
        .unwrap();
        (db, keys_file, archive)
    }

    fn read_manifest(archive: &Path) -> (Manifest, Vec<String>) {
        let file = fs::File::open(archive).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let manifest = {
            let mut member = zip.by_name(MANIFEST).unwrap();
            let mut raw = String::new();
            member.read_to_string(&mut raw).unwrap();
            serde_json::from_str(&raw).unwrap()
        };
        let mut names = Vec::with_capacity(zip.len());
        for index in 0..zip.len() {
            let name = zip.by_index(index).unwrap().name().unwrap().into_owned();
            names.push(name);
        }
        (manifest, names)
    }

    #[test]
    fn backup_set_requires_a_key_vault() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        drop(Store::open(&db).unwrap());
        let documents = dir.path().join("documents");
        fs::create_dir_all(&documents).unwrap();
        let key_file = dir.path().join("hragents.key");
        fs::write(&key_file, b"raw key").unwrap();

        let error = create(
            &dir.path().join("no-vault.hrbackup"),
            &db,
            &documents,
            Some(&key_file),
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code(), "E_BACKUP_NEEDS_VAULT");
    }

    #[test]
    fn backup_set_omits_the_raw_key_when_a_vault_exists() {
        let dir = tempfile::tempdir().unwrap();
        let (_db, _keys_file, archive) = plaintext_archive(dir.path());

        let (manifest, names) = read_manifest(&archive);
        assert!(!manifest.key_included);
        assert!(manifest.keys_included);
        assert_eq!(manifest.key_protection, "omitted");
        assert!(!manifest.files.contains_key(KEY_MEMBER));
        assert!(!names.iter().any(|name| name == KEY_MEMBER));
        assert!(names.iter().any(|name| name == KEYS_MEMBER));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&archive).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "archive must not be group/world readable");
        }
        #[cfg(windows)]
        assert!(security::dacl_is_protected(&archive).unwrap());
    }

    #[test]
    fn restore_protects_the_staging_tree() {
        let dir = tempfile::tempdir().unwrap();
        let (_db, _keys_file, archive) = plaintext_archive(dir.path());
        let restored = dir.path().join("restored");
        let manifest = restore(&archive, &restored, None).unwrap();
        assert_eq!(manifest.documents, 1);
        assert!(restored.join(DB_MEMBER).is_file());
        assert!(restored.join(KEYS_MEMBER).is_file());
        assert!(restored.join(DOCS_PREFIX).join("cv.txt").is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&restored), 0o700);
            assert_eq!(mode(&restored.join(DB_MEMBER)), 0o600);
            assert_eq!(mode(&restored.join(KEYS_MEMBER)), 0o600);
            assert_eq!(mode(&restored.join(DOCS_PREFIX)), 0o700);
            assert_eq!(mode(&restored.join(DOCS_PREFIX).join("cv.txt")), 0o600);
        }
        #[cfg(windows)]
        {
            assert!(security::dacl_is_protected(&restored).unwrap());
            assert!(security::dacl_is_protected(&restored.join(DB_MEMBER)).unwrap());
            assert!(security::dacl_is_protected(&restored.join(KEYS_MEMBER)).unwrap());
            assert!(security::dacl_is_protected(&restored.join(DOCS_PREFIX)).unwrap());
        }
    }

    fn craft_archive(dir: &Path, manifest: &Manifest, extra_members: &[&str]) -> PathBuf {
        let archive = dir.join("crafted.hrbackup");
        let file = fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file(MANIFEST, options).unwrap();
        zip.write_all(&serde_json::to_vec_pretty(manifest).unwrap())
            .unwrap();
        zip.start_file(DB_MEMBER, options).unwrap();
        zip.write_all(b"dummy database").unwrap();
        for name in extra_members {
            zip.start_file(*name, options).unwrap();
            zip.write_all(b"payload").unwrap();
        }
        zip.finish().unwrap();
        archive
    }

    fn dummy_manifest() -> Manifest {
        let mut files = BTreeMap::new();
        files.insert(DB_MEMBER.to_owned(), "0".repeat(64));
        Manifest {
            format: FORMAT.into(),
            created_at_ms: 0,
            schema_version: hragents_store::SCHEMA_VERSION,
            audit_entries: 0,
            key_included: false,
            keys_included: false,
            key_protection: "omitted".into(),
            documents: 0,
            files,
        }
    }

    #[test]
    fn restore_rejects_a_manifest_that_claims_the_raw_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest = dummy_manifest();
        manifest.key_included = true;
        let archive = craft_archive(dir.path(), &manifest, &[]);
        let error = restore(&archive, &dir.path().join("out"), None).unwrap_err();
        assert!(error.to_string().contains("raw install key"), "{error}");
    }

    #[test]
    fn restore_rejects_a_key_member_and_unlisted_members() {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest = dummy_manifest();
        manifest.files.insert(KEY_MEMBER.to_owned(), "0".repeat(64));
        let archive = craft_archive(dir.path(), &manifest, &[KEY_MEMBER]);
        let error = restore(&archive, &dir.path().join("out"), None).unwrap_err();
        assert!(error.to_string().contains("raw install key"), "{error}");

        let manifest = dummy_manifest();
        let archive = craft_archive(dir.path(), &manifest, &["evil.txt"]);
        let error = restore(&archive, &dir.path().join("out2"), None).unwrap_err();
        assert!(error.to_string().contains("unlisted member"), "{error}");
    }

    #[test]
    fn restore_rejects_manifest_counts_that_disagree_with_the_file_table() {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest = dummy_manifest();
        manifest.documents = 3;
        let archive = craft_archive(dir.path(), &manifest, &[]);
        let error = restore(&archive, &dir.path().join("out"), None).unwrap_err();
        assert!(error.to_string().contains("counts disagree"), "{error}");

        let mut manifest = dummy_manifest();
        manifest.schema_version = 99;
        let archive = craft_archive(dir.path(), &manifest, &[]);
        let error = restore(&archive, &dir.path().join("out2"), None).unwrap_err();
        assert!(error.to_string().contains("not supported"), "{error}");
    }

    #[test]
    fn restore_accepts_an_older_schema_backup_on_the_current_binary() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        {
            let store = Store::open(&db).unwrap();
            store.checkpoint().unwrap();
        }
        // Simulate a backup taken by the previous schema generation:
        // migrations 24+ removed from the ledger, user_version rewound.
        // The audit chain is untouched (raw SQL appends nothing).
        let older = hragents_store::SCHEMA_VERSION - 2;
        let audit_entries = {
            let store = Store::open(&db).unwrap();
            store
                .execute_batch(&format!(
                    "DELETE FROM schema_migrations WHERE version > {older}; PRAGMA user_version = {older};"
                ))
                .unwrap();
            store.verify_audit().unwrap().entries
        };
        // Craft a truthful manifest for the rewound database.
        let mut files = BTreeMap::new();
        files.insert(DB_MEMBER.to_owned(), sha256_file(&db).unwrap());
        let manifest = Manifest {
            format: FORMAT.into(),
            created_at_ms: 0,
            schema_version: older,
            audit_entries,
            key_included: false,
            keys_included: false,
            key_protection: "omitted".into(),
            documents: 0,
            files,
        };
        let archive = dir.path().join("older.hrbackup");
        {
            let file = fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file(MANIFEST, options).unwrap();
            zip.write_all(&serde_json::to_vec_pretty(&manifest).unwrap())
                .unwrap();
            zip.start_file(DB_MEMBER, options).unwrap();
            zip.write_all(&fs::read(&db).unwrap()).unwrap();
            zip.finish().unwrap();
        }
        // Restore on the current binary: migration appends its own
        // schema.migrated rows during the migrating open, which must
        // not trip the manifest audit-count check.
        let dest = dir.path().join("restored-older");
        restore(&archive, &dest, None).unwrap();
        let migrated = Store::open_read_only(dest.join(DB_MEMBER)).unwrap();
        assert_eq!(
            migrated.schema_version().unwrap(),
            hragents_store::SCHEMA_VERSION
        );
        assert!(migrated.verify_audit().unwrap().entries > audit_entries);
    }

    #[test]
    fn rollback_without_snapshot_documents_preserves_live_documents() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let snapshot = dir.path().join("snapshot");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&snapshot).unwrap();
        fs::write(snapshot.join(DB_MEMBER), b"old database").unwrap();
        fs::write(snapshot.join(SNAPSHOT_SENTINEL), b"complete").unwrap();
        let live_docs = live.join("documents");
        fs::create_dir_all(&live_docs).unwrap();
        fs::write(live_docs.join("keep.txt"), b"precious").unwrap();

        let restored = rollback_snapshot(&live, &snapshot).unwrap();
        assert!(restored.contains(&DB_MEMBER.to_owned()));
        assert!(!restored.contains(&"documents".to_owned()));
        assert_eq!(
            fs::read(live.join("documents").join("keep.txt")).unwrap(),
            b"precious"
        );
    }

    #[test]
    fn rollback_snapshot_restores_the_pre_restore_tree() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let snapshot = dir.path().join("snapshot");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&snapshot).unwrap();
        // Snapshot holds the complete pre-restore set.
        fs::write(snapshot.join(DB_MEMBER), b"old database").unwrap();
        fs::write(snapshot.join(KEYS_MEMBER), b"old vault").unwrap();
        fs::write(snapshot.join(SNAPSHOT_SENTINEL), b"complete").unwrap();
        let snapshot_docs = snapshot.join("documents");
        fs::create_dir_all(&snapshot_docs).unwrap();
        fs::write(snapshot_docs.join("old.txt"), b"old document").unwrap();
        // Live holds the partial failed install.
        fs::write(live.join(DB_MEMBER), b"partial new database").unwrap();

        let restored = rollback_snapshot(&live, &snapshot).unwrap();
        assert!(restored.contains(&DB_MEMBER.to_owned()));
        assert!(restored.contains(&KEYS_MEMBER.to_owned()));
        assert!(restored.contains(&"documents".to_owned()));
        assert_eq!(fs::read(live.join(DB_MEMBER)).unwrap(), b"old database");
        assert_eq!(fs::read(live.join(KEYS_MEMBER)).unwrap(), b"old vault");
        assert_eq!(
            fs::read(live.join("documents").join("old.txt")).unwrap(),
            b"old document"
        );
        // Copy rollback leaves the snapshot intact for an idempotent retry.
        assert!(snapshot.join(DB_MEMBER).exists());
        let restored_again = rollback_snapshot(&live, &snapshot).unwrap();
        assert!(restored_again.contains(&DB_MEMBER.to_owned()));
        assert_eq!(fs::read(live.join(DB_MEMBER)).unwrap(), b"old database");
    }

    #[test]
    fn rollback_snapshot_refuses_a_snapshot_without_the_completion_sentinel() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let snapshot = dir.path().join("snapshot");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&snapshot).unwrap();
        // Database copied but the snapshot never completed: crash mid-copy.
        fs::write(snapshot.join(DB_MEMBER), b"old database").unwrap();
        fs::write(live.join(DB_MEMBER), b"live database").unwrap();

        let error = rollback_snapshot(&live, &snapshot).unwrap_err();
        assert_eq!(error.code(), "E_EXPORT");
        assert_eq!(fs::read(live.join(DB_MEMBER)).unwrap(), b"live database");
    }

    #[test]
    fn rollback_snapshot_refuses_an_incomplete_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let snapshot = dir.path().join("snapshot");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&snapshot).unwrap();
        // Crash mid-snapshot: the old keys made it, the database did not.
        fs::write(snapshot.join(KEYS_MEMBER), b"old vault").unwrap();
        fs::write(live.join(DB_MEMBER), b"live database").unwrap();

        let error = rollback_snapshot(&live, &snapshot).unwrap_err();
        assert_eq!(error.code(), "E_EXPORT");
        // The live tree is untouched for manual recovery.
        assert_eq!(fs::read(live.join(DB_MEMBER)).unwrap(), b"live database");
        assert!(snapshot.join(KEYS_MEMBER).is_file());
    }
}
