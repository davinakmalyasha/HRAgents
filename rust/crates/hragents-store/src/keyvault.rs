//! Password-bound key custody for the desktop edition (ADR 0017).
//!
//! The database key is wrapped by a stable vault key, and each operator's
//! Argon2id-derived key wraps that vault key. The 64-hex recovery key is the
//! database key itself, so an operator who loses the vault file can still open
//! the database and rebuild the wraps.
//!
//! This file is not a plaintext secret store. It contains only salts, nonces,
//! AEAD ciphertexts, KDF parameters, and public operator/company metadata.

use crate::{StoreError, StoreResult};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const KEYS_FILE_NAME: &str = "hragents.keys.json";
pub const KEYS_FORMAT: &str = "hragents-keys/2";
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const MAX_OPERATORS: usize = 3;
/// Bounds on KDF parameters accepted from a key file. The parameters are
/// file-supplied (a restored backup can contain a crafted vault), and
/// Argon2 work/memory scale with them — an unbounded file would force
/// huge memory/CPU at every login attempt.
const MAX_M_COST_KIB: u32 = 256 * 1024;
const MAX_T_COST: u32 = 10;
const MAX_P_COST: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        // 64 MiB, three passes, one lane. Calibrated to the ADR; older or
        // faster parameters still verify because they are stored in the file.
        Self {
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    /// Fast parameters for unit tests only. Production callers use `default`.
    pub fn test() -> Self {
        Self {
            m_cost: 1024,
            t_cost: 1,
            p_cost: 1,
        }
    }

    fn argon2(self) -> StoreResult<Argon2<'static>> {
        let params = Params::new(self.m_cost, self.t_cost, self.p_cost, Some(KEY_LEN))
            .map_err(|error| StoreError::Key(format!("invalid Argon2 parameters: {error}")))?;
        Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Wrapped {
    nonce: String,
    ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OperatorWrap {
    operator_id: String,
    username: String,
    display_name: String,
    salt: String,
    nonce: String,
    wrapped_vk: String,
    #[serde(default)]
    failed_attempts: u32,
    #[serde(default)]
    locked_until_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultFile {
    format: String,
    #[serde(default)]
    company: Option<String>,
    kdf: KdfParams,
    dummy_salt: String,
    db_key: Wrapped,
    operators: Vec<OperatorWrap>,
}

#[derive(Debug, Clone)]
pub struct VaultOperator {
    pub operator_id: String,
    pub username: String,
    pub display_name: String,
}

#[derive(Debug)]
pub struct UnlockedKeys {
    pub db_key: String,
    pub operator_id: String,
    pub username: String,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct KeyVault {
    data_dir: PathBuf,
    file: VaultFile,
}

impl KeyVault {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(KEYS_FILE_NAME)
    }

    pub fn exists(data_dir: &Path) -> bool {
        Self::path(data_dir).is_file()
    }

    pub fn load(data_dir: &Path) -> StoreResult<Option<Self>> {
        let path = Self::path(data_dir);
        if !path.is_file() {
            return Ok(None);
        }
        let raw = fs::read(&path)
            .map_err(|error| StoreError::Key(format!("read {}: {error}", path.display())))?;
        let file: VaultFile = serde_json::from_slice(&raw)
            .map_err(|error| StoreError::Key(format!("parse {}: {error}", path.display())))?;
        if file.format != KEYS_FORMAT {
            return Err(StoreError::Key(format!(
                "unsupported key file format {} (expected {KEYS_FORMAT})",
                file.format
            )));
        }
        if file.operators.is_empty() {
            return Err(StoreError::Key("key file has no operators".into()));
        }
        if file.kdf.m_cost > MAX_M_COST_KIB
            || file.kdf.t_cost > MAX_T_COST
            || file.kdf.p_cost > MAX_P_COST
        {
            return Err(StoreError::Key(
                "key file KDF parameters exceed supported bounds".into(),
            ));
        }
        Ok(Some(Self {
            data_dir: data_dir.to_path_buf(),
            file,
        }))
    }

    pub fn company(&self) -> Option<&str> {
        self.file.company.as_deref()
    }

    pub fn operator_count(&self) -> usize {
        self.file.operators.len()
    }

    /// Create a fresh vault. When `db_key` is None a new data key is generated;
    /// the returned string is the 64-hex recovery key.
    pub fn create(
        data_dir: &Path,
        company: Option<&str>,
        operator: VaultOperator,
        password: &str,
        db_key: Option<&str>,
        kdf: KdfParams,
    ) -> StoreResult<(Self, String)> {
        if password.chars().count() < 12 {
            return Err(StoreError::Key(
                "password must be at least 12 characters".into(),
            ));
        }
        let db_key = match db_key {
            Some(key) => {
                decode_hex_key(key)?;
                key.to_ascii_lowercase()
            }
            None => generate_key()?,
        };
        let mut vault_key = [0_u8; KEY_LEN];
        getrandom::fill(&mut vault_key)
            .map_err(|error| StoreError::Key(format!("random vault key: {error}")))?;
        let vault_key = Zeroizing::new(vault_key);

        let mut file = VaultFile {
            format: KEYS_FORMAT.to_owned(),
            company: company.map(str::to_owned),
            kdf,
            dummy_salt: random_hex(SALT_LEN)?,
            db_key: wrap_with_key(
                &vault_key,
                &decode_hex_key(&db_key)?,
                b"hragents-keys/2|db-key",
            )?,
            operators: Vec::new(),
        };
        file.operators
            .push(operator_wrap(&operator, password, &vault_key, kdf)?);
        let vault = Self {
            data_dir: data_dir.to_path_buf(),
            file,
        };
        vault.write()?;
        Ok((vault, db_key))
    }

    /// Verify a username/password and return the database key. Failed attempts
    /// are persisted so a process restart does not reset the backoff.
    ///
    /// An operator may transiently have TWO wraps (old + new password)
    /// during a password change — see [`KeyVault::begin_password_change`].
    /// Every wrap for the username is tried; strikes accrue on each
    /// tried wrap, and a locked wrap is skipped while others remain.
    pub fn unlock(&mut self, username: &str, password: &str) -> StoreResult<UnlockedKeys> {
        let username = username.trim().to_lowercase();
        let now = now_ms();
        let indices: Vec<usize> = self
            .file
            .operators
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.username == username)
            .map(|(index, _)| index)
            .collect();
        if indices.is_empty() {
            // Run the KDF anyway so an unknown username is not a fast path.
            let mut discard = Zeroizing::new([0_u8; KEY_LEN]);
            self.file
                .kdf
                .argon2()?
                .hash_password_into(
                    password.as_bytes(),
                    &decode_hex_fixed::<SALT_LEN>(&self.file.dummy_salt)?,
                    discard.as_mut(),
                )
                .map_err(|_| StoreError::Key("key derivation failed".into()))?;
            return Err(StoreError::Key("invalid username or password".into()));
        }
        let mut tried: Vec<usize> = Vec::new();
        let mut last_error: Option<StoreError> = None;
        let mut retry_after_ms: i64 = 0;
        for index in &indices {
            let operator = self.file.operators[*index].clone();
            if let Some(until) = operator.locked_until_ms
                && until > now
            {
                retry_after_ms = retry_after_ms.max(until - now);
                continue;
            }
            tried.push(*index);
            match try_unlock_entry(&operator, password, self.file.kdf, &self.file.db_key) {
                Ok(unlocked) => {
                    self.file.operators[*index].failed_attempts = 0;
                    self.file.operators[*index].locked_until_ms = None;
                    // Counter reset is bookkeeping, not authentication: a
                    // failed write (disk full, AV lock) must not fail a login
                    // whose password just verified.
                    if let Err(error) = self.write() {
                        hragents_core::logging::warn(
                            "keyvault",
                            &format!("persist counter reset after unlock failed: {error}"),
                        );
                    }
                    return Ok(unlocked);
                }
                Err(error) => last_error = Some(error),
            }
        }
        if tried.is_empty() {
            return Err(StoreError::Key(format!(
                "too many failed attempts; try again in {} seconds",
                (retry_after_ms / 1000).max(1)
            )));
        }
        let mut max_next = 0u32;
        for index in &tried {
            let next = self.file.operators[*index]
                .failed_attempts
                .saturating_add(1);
            self.file.operators[*index].failed_attempts = next;
            self.file.operators[*index].locked_until_ms = lockout_until(next, now);
            max_next = max_next.max(next);
        }
        self.write()?;
        if max_next >= 5 {
            return Err(StoreError::Key(
                "too many failed attempts; wait before trying again".into(),
            ));
        }
        Err(last_error.unwrap_or_else(|| StoreError::Key("invalid username or password".into())))
    }

    pub fn add_operator(
        &mut self,
        operator: VaultOperator,
        password: &str,
        current_username: &str,
        current_password: &str,
    ) -> StoreResult<()> {
        if self.file.operators.len() >= MAX_OPERATORS {
            return Err(StoreError::Key(
                "this installation already has three operators".into(),
            ));
        }
        let username = operator.username.trim().to_lowercase();
        if self
            .file
            .operators
            .iter()
            .any(|entry| entry.username == username)
        {
            return Err(StoreError::Key("that username already exists".into()));
        }
        let vault_key = self.unlock_vk(current_username, current_password)?;
        let wrap = operator_wrap(
            &VaultOperator {
                username,
                ..operator
            },
            password,
            &vault_key,
            self.file.kdf,
        )?;
        self.file.operators.push(wrap);
        self.write()
    }

    /// Phase 1 of a password change: add a NEW wrap for the operator
    /// alongside the existing one (both passwords now unlock), without
    /// removing anything. Idempotent: stale same-username wraps from an
    /// earlier interrupted attempt are dropped first, keeping the first
    /// wrap the old password opens. The caller changes the database
    /// credential next, then calls `finish_password_change`.
    pub fn begin_password_change(
        &mut self,
        username: &str,
        old_password: &str,
        new_password: &str,
    ) -> StoreResult<()> {
        if new_password.chars().count() < 12 {
            return Err(StoreError::Key(
                "password must be at least 12 characters".into(),
            ));
        }
        let username = username.trim().to_lowercase();
        let vault_key = self.unlock_vk_any(&username, old_password)?;
        // Keep the first old-password wrap; drop other same-username
        // wraps (stale duals from an interrupted earlier attempt).
        let mut kept_old = false;
        let mut operators: Vec<OperatorWrap> = Vec::with_capacity(self.file.operators.len() + 1);
        let mut identity: Option<VaultOperator> = None;
        for entry in self.file.operators.drain(..) {
            if entry.username != username {
                operators.push(entry);
                continue;
            }
            if kept_old {
                continue;
            }
            if unlock_vk_entry(&entry, old_password, self.file.kdf).is_ok() {
                identity = Some(VaultOperator {
                    operator_id: entry.operator_id.clone(),
                    username: entry.username.clone(),
                    display_name: entry.display_name.clone(),
                });
                operators.push(entry);
                kept_old = true;
            }
        }
        let identity =
            identity.ok_or_else(|| StoreError::Key("invalid username or password".into()))?;
        operators.push(operator_wrap(
            &identity,
            new_password,
            &vault_key,
            self.file.kdf,
        )?);
        self.file.operators = operators;
        self.write()
    }

    /// Phase 2 of a password change: drop every same-username wrap
    /// except the first the new password opens. Refuses (keeping all
    /// wraps) when the new password opens none — the change has not
    /// happened yet, so removing the old wrap would lock the operator out.
    pub fn finish_password_change(
        &mut self,
        username: &str,
        new_password: &str,
    ) -> StoreResult<()> {
        let username = username.trim().to_lowercase();
        self.unlock_vk_any(&username, new_password)?;
        let mut kept_new = false;
        let mut operators: Vec<OperatorWrap> = Vec::with_capacity(self.file.operators.len());
        for entry in self.file.operators.drain(..) {
            if entry.username != username {
                operators.push(entry);
                continue;
            }
            if kept_new {
                continue;
            }
            if unlock_vk_entry(&entry, new_password, self.file.kdf).is_ok() {
                kept_new = true;
                operators.push(entry);
            }
        }
        if !kept_new {
            return Err(StoreError::Key("invalid username or password".into()));
        }
        self.file.operators = operators;
        // Reset strikes on the surviving wrap, as a completed
        // password change should.
        for entry in &mut self.file.operators {
            if entry.username == username {
                entry.failed_attempts = 0;
                entry.locked_until_ms = None;
            }
        }
        self.write()
    }

    /// Re-wrap the existing vault key for one operator after a password
    /// change, crash-convergently: begin (dual-wrap) + finish (drop old).
    /// A crash between the phases leaves both passwords working, and
    /// re-running the whole change converges.
    pub fn change_password(
        &mut self,
        username: &str,
        old_password: &str,
        new_password: &str,
    ) -> StoreResult<()> {
        self.begin_password_change(username, old_password, new_password)?;
        self.finish_password_change(username, new_password)
    }

    /// Remove an operator's wrap. Refuses to remove the last operator.
    pub fn remove_operator(&mut self, operator_id: &str) -> StoreResult<()> {
        if self.file.operators.len() <= 1 {
            return Err(StoreError::Key(
                "the last operator cannot be removed".into(),
            ));
        }
        let before = self.file.operators.len();
        self.file
            .operators
            .retain(|operator| operator.operator_id != operator_id);
        if self.file.operators.len() == before {
            return Err(StoreError::Key("operator not found".into()));
        }
        self.write()
    }

    /// Replace the wrapped data key after a SQLCipher rekey. The vault key and
    /// operator passwords stay valid; the recovery key changes.
    pub fn set_db_key(&mut self, db_key: &str, username: &str, password: &str) -> StoreResult<()> {
        decode_hex_key(db_key)?;
        let vault_key = self.unlock_vk(username, password)?;
        self.file.db_key = wrap_with_key(
            &vault_key,
            &decode_hex_key(db_key)?,
            b"hragents-keys/2|db-key",
        )?;
        self.write()
    }

    /// Rebuild the file after a recovery-key open. A fresh vault key is created;
    /// any previous operator wraps are intentionally discarded.
    pub fn rebuild(
        data_dir: &Path,
        company: Option<&str>,
        operator: VaultOperator,
        password: &str,
        db_key: &str,
        kdf: KdfParams,
    ) -> StoreResult<Self> {
        let (vault, _) = Self::create(data_dir, company, operator, password, Some(db_key), kdf)?;
        Ok(vault)
    }

    fn unlock_vk(&self, username: &str, password: &str) -> StoreResult<Zeroizing<[u8; KEY_LEN]>> {
        let username = username.trim().to_lowercase();
        let operator = self
            .file
            .operators
            .iter()
            .find(|entry| entry.username == username)
            .ok_or_else(|| StoreError::Key("invalid username or password".into()))?;
        unlock_vk_entry(operator, password, self.file.kdf)
    }

    /// Try every wrap for the username (password-change transitions
    /// carry two); succeeds when any wrap opens with the password.
    fn unlock_vk_any(
        &self,
        username: &str,
        password: &str,
    ) -> StoreResult<Zeroizing<[u8; KEY_LEN]>> {
        let username = username.trim().to_lowercase();
        let mut last_error = None;
        for entry in &self.file.operators {
            if entry.username != username {
                continue;
            }
            match unlock_vk_entry(entry, password, self.file.kdf) {
                Ok(vault_key) => return Ok(vault_key),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| StoreError::Key("invalid username or password".into())))
    }

    fn write(&self) -> StoreResult<()> {
        if let Some(parent) = self.data_dir.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|error| StoreError::Key(format!("create data dir: {error}")))?;
        }
        fs::create_dir_all(&self.data_dir)
            .map_err(|error| StoreError::Key(format!("create data dir: {error}")))?;
        let path = Self::path(&self.data_dir);
        let staging = path.with_extension("keys-tmp");
        let raw = serde_json::to_vec_pretty(&self.file)?;
        write_private(&staging, &raw)?;
        fs::rename(&staging, &path).map_err(|error| {
            let _ = fs::remove_file(&staging);
            StoreError::Key(format!("replace {}: {error}", path.display()))
        })?;
        // Vault wraps are the only path back into the database key;
        // the rename must be durable before the caller proceeds
        // (e.g. rotation custody transfer deletes the journal next).
        crate::security::sync_dir(&self.data_dir).map_err(StoreError::Key)?;
        crate::security::protect_path(&path).map_err(StoreError::Key)
    }
}

fn unlock_vk_entry(
    operator: &OperatorWrap,
    password: &str,
    kdf: KdfParams,
) -> StoreResult<Zeroizing<[u8; KEY_LEN]>> {
    let kek = derive_kek(
        password,
        &decode_hex_fixed::<SALT_LEN>(&operator.salt)?,
        kdf,
    )?;
    unwrap_with_key(
        &kek,
        &decode_hex(&operator.nonce)?,
        &decode_hex(&operator.wrapped_vk)?,
        &operator_aad(&operator.operator_id, &operator.username),
    )
    .map(Zeroizing::new)
}

fn try_unlock_entry(
    operator: &OperatorWrap,
    password: &str,
    kdf: KdfParams,
    db_key: &Wrapped,
) -> StoreResult<UnlockedKeys> {
    let vault_key = unlock_vk_entry(operator, password, kdf)?;
    let db_key_bytes = unwrap_with_key(
        &vault_key,
        &decode_hex(&db_key.nonce)?,
        &decode_hex(&db_key.ciphertext)?,
        b"hragents-keys/2|db-key",
    )?;
    Ok(UnlockedKeys {
        db_key: encode_hex(&db_key_bytes),
        operator_id: operator.operator_id.clone(),
        username: operator.username.clone(),
        display_name: operator.display_name.clone(),
    })
}

fn operator_wrap(
    operator: &VaultOperator,
    password: &str,
    vault_key: &[u8; KEY_LEN],
    kdf: KdfParams,
) -> StoreResult<OperatorWrap> {
    if password.chars().count() < 12 {
        return Err(StoreError::Key(
            "password must be at least 12 characters".into(),
        ));
    }
    let salt = random_bytes::<SALT_LEN>()?;
    let kek = derive_kek(password, &salt, kdf)?;
    let username = operator.username.trim().to_lowercase();
    let wrapped = wrap_with_key(
        &kek,
        vault_key,
        &operator_aad(&operator.operator_id, &username),
    )?;
    Ok(OperatorWrap {
        operator_id: operator.operator_id.clone(),
        username,
        display_name: operator.display_name.clone(),
        salt: encode_hex(&salt),
        nonce: wrapped.nonce,
        wrapped_vk: wrapped.ciphertext,
        failed_attempts: 0,
        locked_until_ms: None,
    })
}

fn derive_kek(
    password: &str,
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> StoreResult<Zeroizing<[u8; KEY_LEN]>> {
    let mut kek = Zeroizing::new([0_u8; KEY_LEN]);
    kdf.argon2()?
        .hash_password_into(password.as_bytes(), salt, kek.as_mut())
        .map_err(|_| StoreError::Key("key derivation failed".into()))?;
    Ok(kek)
}

fn wrap_with_key(key: &[u8; KEY_LEN], plaintext: &[u8], aad: &[u8]) -> StoreResult<Wrapped> {
    let cipher = ChaCha20Poly1305::new(&Key::try_from(&key[..]).expect("key is 32 bytes"));
    let nonce = random_bytes::<NONCE_LEN>()?;
    let ciphertext = cipher
        .encrypt(
            &Nonce::try_from(nonce.as_ref()).expect("nonce is 12 bytes"),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| StoreError::Key("key wrapping failed".into()))?;
    Ok(Wrapped {
        nonce: encode_hex(&nonce),
        ciphertext: encode_hex(&ciphertext),
    })
}

fn unwrap_with_key(
    key: &[u8; KEY_LEN],
    nonce: &[u8],
    ciphertext: &[u8],
    aad: &[u8],
) -> StoreResult<[u8; KEY_LEN]> {
    let cipher = ChaCha20Poly1305::new(&Key::try_from(&key[..]).expect("key is 32 bytes"));
    let plaintext = cipher
        .decrypt(
            &Nonce::try_from(nonce).expect("nonce is 12 bytes"),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| StoreError::Key("invalid password or corrupt key file".into()))?;
    if plaintext.len() != KEY_LEN {
        return Err(StoreError::Key("wrapped key has the wrong length".into()));
    }
    let mut out = [0_u8; KEY_LEN];
    out.copy_from_slice(&plaintext);
    Ok(out)
}

fn operator_aad(operator_id: &str, username: &str) -> Vec<u8> {
    format!("{KEYS_FORMAT}|operator|{operator_id}|{username}|vk").into_bytes()
}

fn lockout_until(failures: u32, now: i64) -> Option<i64> {
    let seconds = match failures {
        0..=4 => return None,
        5 => 30,
        6..=7 => 300,
        8..=9 => 900,
        _ => 3600,
    };
    Some(now + seconds * 1000)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

pub fn generate_key() -> StoreResult<String> {
    Ok(encode_hex(&random_bytes::<KEY_LEN>()?))
}

pub fn is_valid_recovery_key(value: &str) -> bool {
    let normalized: String = value
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '-')
        .collect();
    normalized.len() == KEY_LEN * 2 && normalized.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn normalize_recovery_key(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn random_bytes<const N: usize>() -> StoreResult<[u8; N]> {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes)
        .map_err(|error| StoreError::Key(format!("system random generator: {error}")))?;
    Ok(bytes)
}

fn random_hex(len: usize) -> StoreResult<String> {
    let mut bytes = vec![0_u8; len];
    getrandom::fill(&mut bytes)
        .map_err(|error| StoreError::Key(format!("system random generator: {error}")))?;
    Ok(encode_hex(&bytes))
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

fn decode_hex(value: &str) -> StoreResult<Vec<u8>> {
    let value = value.trim();
    if !value.is_ascii() || !value.len().is_multiple_of(2) {
        return Err(StoreError::Key("hex value has an odd length".into()));
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    for index in (0..value.len()).step_by(2) {
        out.push(
            u8::from_str_radix(&value[index..index + 2], 16)
                .map_err(|_| StoreError::Key("invalid hex value".into()))?,
        );
    }
    Ok(out)
}

fn decode_hex_fixed<const N: usize>(value: &str) -> StoreResult<[u8; N]> {
    let bytes = decode_hex(value)?;
    if bytes.len() != N {
        return Err(StoreError::Key(format!(
            "expected {N} bytes, found {}",
            bytes.len()
        )));
    }
    let mut out = [0_u8; N];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn decode_hex_key(value: &str) -> StoreResult<[u8; KEY_LEN]> {
    decode_hex_fixed::<KEY_LEN>(&normalize_recovery_key(value))
}

fn write_private(path: &Path, bytes: &[u8]) -> StoreResult<()> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| StoreError::Key(format!("create {}: {error}", path.display())))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| StoreError::Key(format!("write {}: {error}", path.display())))?;
    crate::security::protect_path(path).map_err(StoreError::Key)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operator() -> VaultOperator {
        VaultOperator {
            operator_id: "op-1".into(),
            username: "rina".into(),
            display_name: "Rina".into(),
        }
    }

    fn vault(dir: &Path) -> (KeyVault, String) {
        KeyVault::create(
            dir,
            Some("Nusantara Labs"),
            operator(),
            "correct horse battery staple",
            None,
            KdfParams::test(),
        )
        .unwrap()
    }

    #[test]
    fn create_and_unlock_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, recovery) = vault(dir.path());
        assert!(is_valid_recovery_key(&recovery));
        assert_eq!(vault.company(), Some("Nusantara Labs"));
        assert!(vault.unlock("rina", "wrong password").is_err());
        let unlocked = vault
            .unlock("rina", "correct horse battery staple")
            .unwrap();
        assert_eq!(unlocked.db_key, recovery);
        assert_eq!(unlocked.operator_id, "op-1");
    }

    #[test]
    fn lockout_persists_and_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, _) = vault(dir.path());
        for _ in 0..5 {
            let _ = vault.unlock("rina", "wrong password");
        }
        let error = vault
            .unlock("rina", "correct horse battery staple")
            .unwrap_err();
        assert!(error.to_string().contains("too many failed attempts"));
        // A fresh read from disk keeps the lockout.
        let mut reloaded = KeyVault::load(dir.path()).unwrap().unwrap();
        assert!(
            reloaded
                .unlock("rina", "correct horse battery staple")
                .is_err()
        );
    }

    #[test]
    fn password_change_rewraps_vault_key() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, recovery) = vault(dir.path());
        vault
            .change_password(
                "rina",
                "correct horse battery staple",
                "a new correct horse battery",
            )
            .unwrap();
        let unlocked = vault.unlock("rina", "a new correct horse battery").unwrap();
        assert_eq!(unlocked.db_key, recovery);
        assert!(
            vault
                .unlock("rina", "correct horse battery staple")
                .is_err()
        );
    }

    #[test]
    fn dual_wrap_transition_unlocks_with_both_passwords_until_finish() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, recovery) = vault(dir.path());
        // Phase 1 (begin): both passwords unlock — the state a crash
        // here leaves behind must never lock the operator out.
        vault
            .begin_password_change(
                "rina",
                "correct horse battery staple",
                "a new correct horse battery",
            )
            .unwrap();
        drop(vault);
        // Reload from disk, as a restarted process would.
        let mut vault = KeyVault::load(dir.path()).unwrap().unwrap();
        let unlocked_old = vault
            .unlock("rina", "correct horse battery staple")
            .unwrap();
        let unlocked_new = vault.unlock("rina", "a new correct horse battery").unwrap();
        assert_eq!(unlocked_old.db_key, recovery);
        assert_eq!(unlocked_new.db_key, recovery);
        // Re-running begin is idempotent (no wrap pile-up).
        vault
            .begin_password_change(
                "rina",
                "correct horse battery staple",
                "a new correct horse battery",
            )
            .unwrap();
        // Phase 2 (finish): only the new password unlocks afterwards.
        vault
            .finish_password_change("rina", "a new correct horse battery")
            .unwrap();
        assert!(vault.unlock("rina", "a new correct horse battery").is_ok());
        assert!(
            vault
                .unlock("rina", "correct horse battery staple")
                .is_err()
        );
        // finish refuses when the new password opens nothing.
        let mut vault = KeyVault::load(dir.path()).unwrap().unwrap();
        assert!(
            vault
                .finish_password_change("rina", "correct horse battery staple")
                .is_err()
        );
        assert!(vault.unlock("rina", "a new correct horse battery").is_ok());
    }

    #[test]
    fn data_key_rotation_keeps_operator_password() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, old_recovery) = vault(dir.path());
        let new_recovery = generate_key().unwrap();
        vault
            .set_db_key(&new_recovery, "rina", "correct horse battery staple")
            .unwrap();
        let unlocked = vault
            .unlock("rina", "correct horse battery staple")
            .unwrap();
        assert_eq!(unlocked.db_key, new_recovery);
        assert_ne!(unlocked.db_key, old_recovery);
    }

    #[test]
    fn add_operator_wraps_the_same_vault_key() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, recovery) = vault(dir.path());
        vault
            .add_operator(
                VaultOperator {
                    operator_id: "op-2".into(),
                    username: "budi".into(),
                    display_name: "Budi".into(),
                },
                "another correct horse",
                "rina",
                "correct horse battery staple",
            )
            .unwrap();
        let budi = vault.unlock("budi", "another correct horse").unwrap();
        assert_eq!(budi.db_key, recovery);
        assert_eq!(vault.operator_count(), 2);
        vault.remove_operator("op-2").unwrap();
        assert!(vault.unlock("budi", "another correct horse").is_err());
    }

    #[test]
    fn remove_operator_refuses_last() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, _) = vault(dir.path());
        assert!(vault.remove_operator("op-1").is_err());
    }

    #[test]
    fn load_rejects_unbounded_kdf_parameters() {
        let dir = tempfile::tempdir().unwrap();
        let (_vault, _) = vault(dir.path());
        let path = KeyVault::path(dir.path());
        let raw = fs::read_to_string(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        value["kdf"]["m_cost"] = serde_json::json!(u32::MAX);
        fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();
        let error = KeyVault::load(dir.path()).unwrap_err();
        assert!(
            error.to_string().contains("KDF parameters exceed"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn unknown_operator_is_not_a_fast_path() {
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, _) = vault(dir.path());
        assert!(vault.unlock("nobody", "whatever").is_err());
    }
}
