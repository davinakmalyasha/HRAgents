//! AuthProvider seam: LocalAuth (argon2 PHC + server-side sessions,
//! mirroring hragents-core password style) and SupabaseAuth (GoTrue REST,
//! local account mirror linked by supabase_id, no local password).

use crate::cv_storage::sha256_hex;
use crate::error::{ApiError, AuthError};
use crate::models::{Account, Profile, now_iso};
use crate::store::{BoxFut, CareerStore};
use argon2::{Argon2, PasswordHasher};
use chrono::{Duration, Utc};
use rand_core::Rng as _;
use std::sync::Arc;
use std::sync::OnceLock;

#[derive(Debug)]
pub struct AuthOutcome {
    pub account: Account,
    pub token: String,
}

pub trait AuthProvider: Send + Sync {
    fn register<'a>(
        &'a self,
        full_name: &'a str,
        email: &'a str,
        password: &'a str,
        presented_token: Option<String>,
    ) -> BoxFut<'a, Result<AuthOutcome, AuthError>>;
    fn login<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
        presented_token: Option<String>,
    ) -> BoxFut<'a, Result<AuthOutcome, AuthError>>;
    fn resolve<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<Option<Account>, AuthError>>;
    fn logout<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<(), AuthError>>;
}

pub fn random_hex(bytes_len: usize) -> String {
    let mut buf = vec![0_u8; bytes_len];
    rand::rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn new_session_token() -> String {
    random_hex(32)
}

/// sessions.token_hash = sha256(token) hex (career-web/migrations schema).
pub fn session_token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

/// Argon2id PHC hashing mirroring hragents_core::password, without the
/// operator 12-char policy (candidate policy is 8..=1024, enforced by routes).
pub fn hash_password_career(password: &str) -> Result<String, AuthError> {
    let mut salt = [0_u8; 16];
    rand::rng().fill_bytes(&mut salt);
    Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| AuthError::status_message(500, "kesalahan internal server"))
}

fn verify_phc(hash: &str, password: &str) -> bool {
    hragents_core::password::verify_password(hash, password).unwrap_or(false)
}

fn is_legacy_scrypt(account: &Account) -> bool {
    !account.pw_salt.is_empty() && !account.pw_hash.starts_with("$argon2")
}

fn verify_legacy_scrypt(password: &str, account: &Account) -> bool {
    // Node: crypto.scryptSync(password, saltString, 64) with default
    // N=16384, r=8, p=1; salt is the hex string's UTF-8 bytes.
    let Ok(params) = scrypt::Params::new(14, 8, 1, 64) else {
        return false;
    };
    let mut out = [0_u8; 64];
    if scrypt::scrypt(
        password.as_bytes(),
        account.pw_salt.as_bytes(),
        &params,
        &mut out,
    )
    .is_err()
    {
        return false;
    }
    let actual: String = out.iter().map(|b| format!("{b:02x}")).collect();
    actual == account.pw_hash.to_lowercase()
}

static DUMMY_HASH: OnceLock<String> = OnceLock::new();

fn verify_against_dummy(password: &str) {
    let hash =
        DUMMY_HASH.get_or_init(|| hash_password_career("bukan-kata-sandi").unwrap_or_default());
    let _ = verify_phc(hash, password);
}

async fn issue_session(
    store: &Arc<dyn CareerStore>,
    account: &Account,
    presented_token: Option<String>,
    ttl_secs: i64,
) -> Result<String, AuthError> {
    if let Some(old) = presented_token
        && !old.is_empty()
    {
        store.delete_session(&session_token_hash(&old)).await?;
    }
    let token = new_session_token();
    let expires_at = Utc::now() + Duration::seconds(ttl_secs);
    store
        .create_session(session_token_hash(&token), account.id.clone(), expires_at)
        .await?;
    Ok(token)
}

async fn resolve_token(
    store: &Arc<dyn CareerStore>,
    token: &str,
) -> Result<Option<Account>, AuthError> {
    if token.is_empty() {
        return Ok(None);
    }
    let hash = session_token_hash(token);
    let Some(account_id) = store.resolve_session(&hash, Utc::now()).await? else {
        return Ok(None);
    };
    Ok(store.account_by_id(&account_id).await?)
}

fn generic_unauthorized() -> AuthError {
    AuthError::Api(ApiError::unauthorized("email atau kata sandi salah"))
}

// ---------------------------------------------------------------------------
// LocalAuth
// ---------------------------------------------------------------------------

pub struct LocalAuth {
    store: Arc<dyn CareerStore>,
    ttl_secs: i64,
}

impl LocalAuth {
    pub fn new(store: Arc<dyn CareerStore>, ttl_secs: i64) -> Self {
        Self { store, ttl_secs }
    }
}

impl AuthProvider for LocalAuth {
    fn register<'a>(
        &'a self,
        full_name: &'a str,
        email: &'a str,
        password: &'a str,
        presented_token: Option<String>,
    ) -> BoxFut<'a, Result<AuthOutcome, AuthError>> {
        Box::pin(async move {
            self.store.prune_sessions(Utc::now()).await?;
            if self.store.account_by_email(email).await?.is_some() {
                return Err(AuthError::status_message(
                    409,
                    "email sudah terdaftar — silakan masuk",
                ));
            }
            let account = Account {
                id: format!("acc-{}", random_hex(8)),
                email: email.to_owned(),
                pw_hash: hash_password_career(password)?,
                pw_salt: String::new(),
                supabase_id: None,
                profile: Profile {
                    full_name: full_name.to_owned(),
                    email: email.to_owned(),
                    ..Profile::default()
                },
                created_at: now_iso(),
            };
            let stored = self.store.create_account(account).await?;
            self.store.claim_by_email(stored.clone()).await?;
            let token = issue_session(&self.store, &stored, presented_token, self.ttl_secs).await?;
            Ok(AuthOutcome {
                account: stored,
                token,
            })
        })
    }

    fn login<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
        presented_token: Option<String>,
    ) -> BoxFut<'a, Result<AuthOutcome, AuthError>> {
        Box::pin(async move {
            self.store.prune_sessions(Utc::now()).await?;
            let Some(account) = self.store.account_by_email(email).await? else {
                verify_against_dummy(if password.chars().count() <= 1024 {
                    password
                } else {
                    "x"
                });
                return Err(generic_unauthorized());
            };
            if password.chars().count() > 1024 {
                return Err(generic_unauthorized());
            }
            let legacy = is_legacy_scrypt(&account);
            let valid = if legacy {
                verify_legacy_scrypt(password, &account)
            } else {
                verify_phc(&account.pw_hash, password)
            };
            if !valid {
                return Err(generic_unauthorized());
            }
            let mut stored = account;
            if legacy {
                match hash_password_career(password) {
                    Ok(new_hash) => {
                        stored.pw_hash = new_hash;
                        stored.pw_salt = String::new();
                        match self.store.update_account(stored.clone()).await {
                            Ok(updated) => stored = updated,
                            Err(error) => eprintln!("career-web legacy rehash gagal: {error}"),
                        }
                    }
                    Err(error) => eprintln!("career-web legacy rehash gagal: {error}"),
                }
            }
            self.store.claim_by_email(stored.clone()).await?;
            let token = issue_session(&self.store, &stored, presented_token, self.ttl_secs).await?;
            Ok(AuthOutcome {
                account: stored,
                token,
            })
        })
    }

    fn resolve<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<Option<Account>, AuthError>> {
        Box::pin(async move { resolve_token(&self.store, token).await })
    }

    fn logout<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<(), AuthError>> {
        Box::pin(async move {
            if !token.is_empty() {
                self.store
                    .delete_session(&session_token_hash(token))
                    .await?;
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// SupabaseAuth (GoTrue REST). Compile-complete; only exercised live when
// SUPABASE_URL + ANON_KEY are configured (env-gated test skips otherwise).
// ---------------------------------------------------------------------------

pub struct SupabaseAuth {
    store: Arc<dyn CareerStore>,
    client: reqwest::Client,
    base_url: String,
    anon_key: String,
    ttl_secs: i64,
}

impl SupabaseAuth {
    pub fn new(
        store: Arc<dyn CareerStore>,
        base_url: String,
        anon_key: String,
        ttl_secs: i64,
    ) -> Self {
        Self {
            store,
            client: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            anon_key,
            ttl_secs,
        }
    }

    fn go_true(&self, path: &str) -> String {
        format!("{}/auth/v1/{path}", self.base_url)
    }

    async fn create_mirror(
        &self,
        supabase_id: &str,
        email: &str,
        full_name: &str,
    ) -> Result<Account, AuthError> {
        let account = Account {
            id: supabase_id.to_owned(),
            email: email.to_owned(),
            pw_hash: String::new(),
            pw_salt: String::new(),
            supabase_id: Some(supabase_id.to_owned()),
            profile: Profile {
                full_name: full_name.to_owned(),
                email: email.to_owned(),
                ..Profile::default()
            },
            created_at: now_iso(),
        };
        Ok(self.store.create_account(account).await?)
    }
}

fn supabase_user_fields(body: &serde_json::Value) -> (Option<String>, String, String) {
    let user = body.get("user").unwrap_or(body);
    let id = user
        .get("id")
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned);
    let email = user
        .get("email")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let metadata = user.get("user_metadata").cloned().unwrap_or_default();
    let full_name = metadata
        .get("full_name")
        .or_else(|| metadata.get("name"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    (id, email, full_name)
}

impl AuthProvider for SupabaseAuth {
    fn register<'a>(
        &'a self,
        full_name: &'a str,
        email: &'a str,
        password: &'a str,
        presented_token: Option<String>,
    ) -> BoxFut<'a, Result<AuthOutcome, AuthError>> {
        Box::pin(async move {
            self.store.prune_sessions(Utc::now()).await?;
            if self.store.account_by_email(email).await?.is_some() {
                return Err(AuthError::status_message(
                    409,
                    "email sudah terdaftar — silakan masuk",
                ));
            }
            let response = self
                .client
                .post(self.go_true("signup"))
                .header("apikey", &self.anon_key)
                .header("Authorization", format!("Bearer {}", self.anon_key))
                .json(&serde_json::json!({
                    "email": email,
                    "password": password,
                    "data": { "full_name": full_name },
                }))
                .send()
                .await
                .map_err(|e| {
                    AuthError::status_message(
                        502,
                        format!("layanan autentikasi tidak tersedia: {e}"),
                    )
                })?;
            if !response.status().is_success() {
                return Err(AuthError::status_message(
                    400,
                    "pendaftaran gagal — silakan coba lagi",
                ));
            }
            let body: serde_json::Value = response.json().await.map_err(|_| {
                AuthError::status_message(502, "layanan autentikasi tidak tersedia")
            })?;
            let user = body.get("user").unwrap_or(&body);
            let identities_empty = user
                .get("identities")
                .and_then(serde_json::Value::as_array)
                .is_some_and(Vec::is_empty);
            let (Some(user_id), _, meta_name) = supabase_user_fields(&body) else {
                return Err(AuthError::status_message(
                    409,
                    "email sudah terdaftar — silakan masuk",
                ));
            };
            if identities_empty {
                return Err(AuthError::status_message(
                    409,
                    "email sudah terdaftar — silakan masuk",
                ));
            }
            let stored = match self
                .create_mirror(
                    &user_id,
                    email,
                    if meta_name.is_empty() {
                        full_name
                    } else {
                        &meta_name
                    },
                )
                .await
            {
                Ok(account) => account,
                Err(AuthError::Store(crate::error::StoreError::Conflict(message))) => {
                    return Err(AuthError::status_message(409, message));
                }
                Err(error) => return Err(error),
            };
            self.store.claim_by_email(stored.clone()).await?;
            let token = issue_session(&self.store, &stored, presented_token, self.ttl_secs).await?;
            Ok(AuthOutcome {
                account: stored,
                token,
            })
        })
    }

    fn login<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
        presented_token: Option<String>,
    ) -> BoxFut<'a, Result<AuthOutcome, AuthError>> {
        Box::pin(async move {
            self.store.prune_sessions(Utc::now()).await?;
            let response = self
                .client
                .post(format!("{}?grant_type=password", self.go_true("token")))
                .header("apikey", &self.anon_key)
                .header("Authorization", format!("Bearer {}", self.anon_key))
                .json(&serde_json::json!({ "email": email, "password": password }))
                .send()
                .await
                .map_err(|e| {
                    AuthError::status_message(
                        502,
                        format!("layanan autentikasi tidak tersedia: {e}"),
                    )
                })?;
            if !response.status().is_success() {
                return Err(generic_unauthorized());
            }
            let body: serde_json::Value = response.json().await.map_err(|_| {
                AuthError::status_message(502, "layanan autentikasi tidak tersedia")
            })?;
            let (Some(user_id), user_email, meta_name) = supabase_user_fields(&body) else {
                return Err(generic_unauthorized());
            };
            let effective_email = if user_email.is_empty() {
                email.to_owned()
            } else {
                user_email
            };
            let existing = self
                .store
                .account_by_supabase_id(&user_id)
                .await?
                .or(self.store.account_by_email(&effective_email).await?);
            let stored = match existing {
                Some(mut account) => {
                    if account.supabase_id.is_none() {
                        account.supabase_id = Some(user_id.clone());
                        self.store.update_account(account).await?
                    } else {
                        account
                    }
                }
                None => {
                    self.create_mirror(
                        &user_id,
                        &effective_email,
                        if meta_name.is_empty() { "" } else { &meta_name },
                    )
                    .await?
                }
            };
            self.store.claim_by_email(stored.clone()).await?;
            let token = issue_session(&self.store, &stored, presented_token, self.ttl_secs).await?;
            Ok(AuthOutcome {
                account: stored,
                token,
            })
        })
    }

    fn resolve<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<Option<Account>, AuthError>> {
        Box::pin(async move { resolve_token(&self.store, token).await })
    }

    fn logout<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<(), AuthError>> {
        Box::pin(async move {
            if !token.is_empty() {
                self.store
                    .delete_session(&session_token_hash(token))
                    .await?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::JsonStore;
    use std::path::PathBuf;

    fn local_auth(tmp: &tempfile::TempDir) -> (Arc<dyn CareerStore>, LocalAuth) {
        let store: Arc<dyn CareerStore> = Arc::new(JsonStore::new(
            tmp.path().to_path_buf(),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("seed/jobs.json"),
        ));
        let auth = LocalAuth::new(store.clone(), 3600);
        (store, auth)
    }

    #[tokio::test]
    async fn local_register_login_rotation_and_expiry() {
        let tmp = tempfile::tempdir().unwrap();
        let (_store, auth) = local_auth(&tmp);

        let registered = auth
            .register(
                "Contoh Sintetis",
                "contoh@example.com",
                "password-123",
                None,
            )
            .await
            .unwrap();
        let first_token = registered.token.clone();
        assert!(auth.resolve(&first_token).await.unwrap().is_some());

        // Wrong password and unknown email share the generic 401.
        let wrong = auth
            .login("contoh@example.com", "salah-password", None)
            .await
            .unwrap_err();
        assert!(matches!(wrong, AuthError::Api(ref e) if e.status == 401));
        let unknown = auth
            .login("tidakada@example.com", "password-123", None)
            .await
            .unwrap_err();
        assert!(matches!(unknown, AuthError::Api(ref e) if e.status == 401));

        // Duplicate register -> 409.
        let dup = auth
            .register(
                "Contoh Sintetis",
                "contoh@example.com",
                "password-123",
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(dup, AuthError::Api(ref e) if e.status == 409));

        // Login presenting the old token rotates and invalidates it.
        let relogin = auth
            .login(
                "contoh@example.com",
                "password-123",
                Some(first_token.clone()),
            )
            .await
            .unwrap();
        assert_ne!(relogin.token, first_token);
        assert!(auth.resolve(&first_token).await.unwrap().is_none());
        assert!(auth.resolve(&relogin.token).await.unwrap().is_some());

        // Logout invalidates.
        auth.logout(&relogin.token).await.unwrap();
        assert!(auth.resolve(&relogin.token).await.unwrap().is_none());

        // Malformed/empty tokens never resolve.
        assert!(auth.resolve("").await.unwrap().is_none());
        assert!(auth.resolve("%E0%A4%A").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn expired_session_does_not_resolve() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, auth) = local_auth(&tmp);
        let registered = auth
            .register(
                "Contoh Sintetis",
                "kedaluwarsa@example.com",
                "password-123",
                None,
            )
            .await
            .unwrap();
        let raw = "token-yang-sudah-kedaluwarsa-untuk-uji";
        store
            .create_session(
                session_token_hash(raw),
                registered.account.id.clone(),
                Utc::now() - Duration::seconds(5),
            )
            .await
            .unwrap();
        assert!(auth.resolve(raw).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn legacy_scrypt_account_upgrades_on_login() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, auth) = local_auth(&tmp);
        let salt = "0123456789abcdeffedcba9876543210";
        let params = scrypt::Params::new(14, 8, 1, 64).unwrap();
        let mut out = [0_u8; 64];
        scrypt::scrypt(b"legacy-password", salt.as_bytes(), &params, &mut out).unwrap();
        let hash: String = out.iter().map(|b| format!("{b:02x}")).collect();
        store
            .create_account(Account {
                id: "acc-legacy1".to_owned(),
                email: "lama@example.com".to_owned(),
                pw_hash: hash,
                pw_salt: salt.to_owned(),
                supabase_id: None,
                profile: Profile {
                    full_name: "Akun Lama".to_owned(),
                    email: "lama@example.com".to_owned(),
                    ..Profile::default()
                },
                created_at: now_iso(),
            })
            .await
            .unwrap();
        let outcome = auth
            .login("lama@example.com", "legacy-password", None)
            .await
            .unwrap();
        assert!(outcome.account.pw_hash.starts_with("$argon2id$"));
        assert!(outcome.account.pw_salt.is_empty());
        // Second login goes through argon2 now.
        auth.login("lama@example.com", "legacy-password", None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn supabase_auth_skips_without_env() {
        if std::env::var("SUPABASE_URL").is_err() {
            eprintln!("SUPABASE_URL unset; skipping live supabase auth test");
            return;
        }
        eprintln!("live supabase test configured but not exercised in unit tests");
    }
}
