//! CareerStore seam: JSON-file dev store (Node-compatible layout) and
//! PostgreSQL store (queries aligned to career-web/migrations/0001_init.sql).
//! Traits return boxed futures so the axum state stays concrete
//! (`Arc<dyn CareerStore>`) without an async-trait dependency.

use crate::error::StoreError;
use crate::models::{
    Account, Application, Profile, Psikotes, SessionRow, format_iso, normalize_email,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use sqlx::Row;
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Mutex;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait CareerStore: Send + Sync {
    fn list_jobs(&self) -> BoxFut<'_, Result<Vec<Value>, StoreError>>;
    fn get_job<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Option<Value>, StoreError>>;
    fn list_applications(&self) -> BoxFut<'_, Result<Vec<Application>, StoreError>>;
    fn get_application<'a>(
        &'a self,
        external_id: &'a str,
    ) -> BoxFut<'a, Result<Option<Application>, StoreError>>;
    fn create_application<'a>(
        &'a self,
        app: Application,
        account_id: Option<String>,
    ) -> BoxFut<'a, Result<Application, StoreError>>;
    fn list_applications_by_account<'a>(
        &'a self,
        account_id: &'a str,
    ) -> BoxFut<'a, Result<Vec<Application>, StoreError>>;
    fn claim_by_email<'a>(&'a self, account: Account) -> BoxFut<'a, Result<(), StoreError>>;
    fn account_by_email<'a>(
        &'a self,
        email: &'a str,
    ) -> BoxFut<'a, Result<Option<Account>, StoreError>>;
    fn account_by_id<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Option<Account>, StoreError>>;
    fn account_by_supabase_id<'a>(
        &'a self,
        supabase_id: &'a str,
    ) -> BoxFut<'a, Result<Option<Account>, StoreError>>;
    fn create_account<'a>(&'a self, account: Account) -> BoxFut<'a, Result<Account, StoreError>>;
    fn update_account<'a>(&'a self, account: Account) -> BoxFut<'a, Result<Account, StoreError>>;
    fn owner_of<'a>(
        &'a self,
        external_id: &'a str,
    ) -> BoxFut<'a, Result<Option<String>, StoreError>>;
    fn set_owner<'a>(
        &'a self,
        external_id: &'a str,
        account_id: &'a str,
    ) -> BoxFut<'a, Result<(), StoreError>>;
    fn save_psikotes<'a>(
        &'a self,
        external_id: &'a str,
        psikotes: Psikotes,
    ) -> BoxFut<'a, Result<Option<Application>, StoreError>>;
    fn create_session<'a>(
        &'a self,
        token_hash: String,
        account_id: String,
        expires_at: DateTime<Utc>,
    ) -> BoxFut<'a, Result<(), StoreError>>;
    fn resolve_session<'a>(
        &'a self,
        token_hash: &'a str,
        now: DateTime<Utc>,
    ) -> BoxFut<'a, Result<Option<String>, StoreError>>;
    fn delete_session<'a>(&'a self, token_hash: &'a str) -> BoxFut<'a, Result<(), StoreError>>;
    fn prune_sessions<'a>(&'a self, now: DateTime<Utc>) -> BoxFut<'a, Result<(), StoreError>>;
}

pub fn default_seed_candidates(primary: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    push(primary.to_path_buf());
    push(PathBuf::from("seed/jobs.json"));
    push(PathBuf::from("career-web/seed/jobs.json"));
    push(PathBuf::from("../career-web/seed/jobs.json"));
    push(PathBuf::from("tools/career-web/seed/jobs.json"));
    push(PathBuf::from("../tools/career-web/seed/jobs.json"));
    out
}

pub fn read_seed_jobs(candidates: &[PathBuf]) -> Vec<Value> {
    for candidate in candidates {
        if let Ok(text) = std::fs::read_to_string(candidate)
            && let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text)
        {
            return items;
        }
    }
    Vec::new()
}

pub fn next_external_id(existing: &[String]) -> String {
    let mut max = 0_i64;
    for id in existing {
        if let Some(rest) = id.strip_prefix("WEB-")
            && let Ok(n) = rest.parse::<i64>()
        {
            max = max.max(n);
        }
    }
    format!("WEB-{:04}", max + 1)
}

// ---------------------------------------------------------------------------
// JsonStore — same files as the Node harness: applications.json,
// accounts.json, application-owners.json, jobs.json (data override), plus
// sessions.json (Node kept sessions in memory; restart = re-login still
// holds if this file is ignored, but persisting is the Rust behaviour).
// ---------------------------------------------------------------------------

pub struct JsonStore {
    dir: PathBuf,
    seed_path: PathBuf,
    lock: Mutex<()>,
}

impl JsonStore {
    pub fn new(dir: PathBuf, seed_path: PathBuf) -> Self {
        Self {
            dir,
            seed_path,
            lock: Mutex::new(()),
        }
    }

    fn applications_file(&self) -> PathBuf {
        self.dir.join("applications.json")
    }
    fn accounts_file(&self) -> PathBuf {
        self.dir.join("accounts.json")
    }
    fn owners_file(&self) -> PathBuf {
        self.dir.join("application-owners.json")
    }
    fn sessions_file(&self) -> PathBuf {
        self.dir.join("sessions.json")
    }
    fn data_jobs_file(&self) -> PathBuf {
        self.dir.join("jobs.json")
    }

    fn ensure_dir(&self) -> Result<(), StoreError> {
        std::fs::create_dir_all(&self.dir).map_err(|e| StoreError::Io(e.to_string()))
    }

    fn load_json<T: for<'de> Deserialize<'de>>(&self, file: &Path, fallback: T) -> T {
        if let Ok(text) = std::fs::read_to_string(file)
            && let Ok(parsed) = serde_json::from_str::<T>(&text)
        {
            return parsed;
        }
        fallback
    }

    fn save_json<T: serde::Serialize>(&self, file: &Path, value: &T) -> Result<(), StoreError> {
        self.ensure_dir()?;
        let tmp = file.with_extension("json.tmp");
        let text =
            serde_json::to_string_pretty(value).map_err(|e| StoreError::Backend(e.to_string()))?;
        std::fs::write(&tmp, format!("{text}\n")).map_err(|e| StoreError::Io(e.to_string()))?;
        std::fs::rename(&tmp, file).map_err(|e| StoreError::Io(e.to_string()))?;
        Ok(())
    }

    fn lock_sync(&self) -> Result<std::sync::MutexGuard<'_, ()>, StoreError> {
        self.lock
            .lock()
            .map_err(|_| StoreError::Backend("store lock poisoned".to_owned()))
    }

    fn load_applications(&self) -> Vec<Application> {
        self.load_json(&self.applications_file(), Vec::<Application>::new())
    }
    fn load_accounts(&self) -> Vec<Account> {
        self.load_json(&self.accounts_file(), Vec::<Account>::new())
    }
    fn load_owners(&self) -> BTreeMap<String, String> {
        self.load_json(&self.owners_file(), BTreeMap::<String, String>::new())
    }
    fn load_sessions(&self) -> BTreeMap<String, SessionRow> {
        self.load_json(&self.sessions_file(), BTreeMap::<String, SessionRow>::new())
    }

    fn load_jobs_sync(&self) -> Vec<Value> {
        if let Ok(text) = std::fs::read_to_string(self.data_jobs_file())
            && let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text)
        {
            return items;
        }
        read_seed_jobs(&default_seed_candidates(&self.seed_path))
    }
}

impl CareerStore for JsonStore {
    fn list_jobs(&self) -> BoxFut<'_, Result<Vec<Value>, StoreError>> {
        Box::pin(async move { Ok(self.load_jobs_sync()) })
    }

    fn get_job<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Option<Value>, StoreError>> {
        Box::pin(async move {
            Ok(self
                .load_jobs_sync()
                .into_iter()
                .find(|job| job.get("id").and_then(Value::as_str) == Some(id)))
        })
    }

    fn list_applications(&self) -> BoxFut<'_, Result<Vec<Application>, StoreError>> {
        Box::pin(async move { Ok(self.load_applications()) })
    }

    fn get_application<'a>(
        &'a self,
        external_id: &'a str,
    ) -> BoxFut<'a, Result<Option<Application>, StoreError>> {
        Box::pin(async move {
            Ok(self
                .load_applications()
                .into_iter()
                .find(|app| app.external_id == external_id))
        })
    }

    fn create_application<'a>(
        &'a self,
        mut app: Application,
        account_id: Option<String>,
    ) -> BoxFut<'a, Result<Application, StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut applications = self.load_applications();
            let ids: Vec<String> = applications.iter().map(|a| a.external_id.clone()).collect();
            app.external_id = next_external_id(&ids);
            let stored = app.clone();
            applications.push(app);
            self.save_json(&self.applications_file(), &applications)?;
            if let Some(owner) = account_id {
                let mut owners = self.load_owners();
                owners.insert(stored.external_id.clone(), owner);
                self.save_json(&self.owners_file(), &owners)?;
            }
            Ok(stored)
        })
    }

    fn list_applications_by_account<'a>(
        &'a self,
        account_id: &'a str,
    ) -> BoxFut<'a, Result<Vec<Application>, StoreError>> {
        Box::pin(async move {
            let owners = self.load_owners();
            Ok(self
                .load_applications()
                .into_iter()
                .filter(|app| owners.get(&app.external_id).map(String::as_str) == Some(account_id))
                .collect())
        })
    }

    fn claim_by_email<'a>(&'a self, account: Account) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let applications = self.load_applications();
            let mut owners = self.load_owners();
            let mut changed = false;
            for app in &applications {
                if !owners.contains_key(&app.external_id)
                    && normalize_email(&app.email) == account.email
                {
                    owners.insert(app.external_id.clone(), account.id.clone());
                    changed = true;
                }
            }
            if changed {
                self.save_json(&self.owners_file(), &owners)?;
            }
            Ok(())
        })
    }

    fn account_by_email<'a>(
        &'a self,
        email: &'a str,
    ) -> BoxFut<'a, Result<Option<Account>, StoreError>> {
        Box::pin(async move {
            Ok(self
                .load_accounts()
                .into_iter()
                .find(|acc| acc.email == email))
        })
    }

    fn account_by_id<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Option<Account>, StoreError>> {
        Box::pin(async move { Ok(self.load_accounts().into_iter().find(|acc| acc.id == id)) })
    }

    fn account_by_supabase_id<'a>(
        &'a self,
        supabase_id: &'a str,
    ) -> BoxFut<'a, Result<Option<Account>, StoreError>> {
        Box::pin(async move {
            Ok(self
                .load_accounts()
                .into_iter()
                .find(|acc| acc.supabase_id.as_deref() == Some(supabase_id)))
        })
    }

    fn create_account<'a>(&'a self, account: Account) -> BoxFut<'a, Result<Account, StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut accounts = self.load_accounts();
            if accounts.iter().any(|acc| acc.email == account.email) {
                return Err(StoreError::Conflict(
                    "email sudah terdaftar — silakan masuk".to_owned(),
                ));
            }
            let stored = account.clone();
            accounts.push(account);
            self.save_json(&self.accounts_file(), &accounts)?;
            Ok(stored)
        })
    }

    fn update_account<'a>(&'a self, account: Account) -> BoxFut<'a, Result<Account, StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut accounts = self.load_accounts();
            if accounts
                .iter()
                .any(|acc| acc.email == account.email && acc.id != account.id)
            {
                return Err(StoreError::Conflict(
                    "email sudah digunakan akun lain".to_owned(),
                ));
            }
            let Some(slot) = accounts.iter_mut().find(|acc| acc.id == account.id) else {
                return Err(StoreError::NotFound);
            };
            *slot = account.clone();
            self.save_json(&self.accounts_file(), &accounts)?;
            Ok(account)
        })
    }

    fn owner_of<'a>(
        &'a self,
        external_id: &'a str,
    ) -> BoxFut<'a, Result<Option<String>, StoreError>> {
        Box::pin(async move { Ok(self.load_owners().get(external_id).cloned()) })
    }

    fn set_owner<'a>(
        &'a self,
        external_id: &'a str,
        account_id: &'a str,
    ) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut owners = self.load_owners();
            owners.insert(external_id.to_owned(), account_id.to_owned());
            self.save_json(&self.owners_file(), &owners)
        })
    }

    fn save_psikotes<'a>(
        &'a self,
        external_id: &'a str,
        psikotes: Psikotes,
    ) -> BoxFut<'a, Result<Option<Application>, StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut applications = self.load_applications();
            let Some(slot) = applications
                .iter_mut()
                .find(|a| a.external_id == external_id)
            else {
                return Ok(None);
            };
            slot.psikotes = Some(psikotes);
            let stored = slot.clone();
            self.save_json(&self.applications_file(), &applications)?;
            Ok(Some(stored))
        })
    }

    fn create_session<'a>(
        &'a self,
        token_hash: String,
        account_id: String,
        expires_at: DateTime<Utc>,
    ) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut sessions = self.load_sessions();
            sessions.insert(
                token_hash,
                SessionRow {
                    account_id,
                    expires_at_ms: expires_at.timestamp_millis(),
                },
            );
            self.save_json(&self.sessions_file(), &sessions)
        })
    }

    fn resolve_session<'a>(
        &'a self,
        token_hash: &'a str,
        now: DateTime<Utc>,
    ) -> BoxFut<'a, Result<Option<String>, StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut sessions = self.load_sessions();
            let Some(row) = sessions.get(token_hash) else {
                return Ok(None);
            };
            if row.expires_at_ms <= now.timestamp_millis() {
                sessions.remove(token_hash);
                self.save_json(&self.sessions_file(), &sessions)?;
                return Ok(None);
            }
            Ok(Some(row.account_id.clone()))
        })
    }

    fn delete_session<'a>(&'a self, token_hash: &'a str) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut sessions = self.load_sessions();
            if sessions.remove(token_hash).is_some() {
                self.save_json(&self.sessions_file(), &sessions)?;
            }
            Ok(())
        })
    }

    fn prune_sessions<'a>(&'a self, now: DateTime<Utc>) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let _guard = self.lock_sync()?;
            let mut sessions = self.load_sessions();
            let before = sessions.len();
            sessions.retain(|_, row| row.expires_at_ms > now.timestamp_millis());
            if sessions.len() != before {
                self.save_json(&self.sessions_file(), &sessions)?;
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// PostgresStore — tables/columns per career-web/migrations/0001_init.sql.
// ---------------------------------------------------------------------------

pub struct PostgresStore {
    pool: PgPool,
}

const APP_SELECT: &str = "SELECT a.external_id, a.job_id, a.job_title, a.full_name, \
    a.email::text AS email, a.phone, a.recruitment_source, a.major, a.university, \
    a.accreditation, a.gpa_centi, a.experience_months, a.address, a.headline, \
    a.consent, a.submitted_at, cv.filename AS cv_filename, \
    COALESCE(cv.extracted_text, '') AS cv_text, asm.payload AS psikotes_payload \
    FROM applications a \
    LEFT JOIN cv_documents cv ON cv.application_id = a.id \
    LEFT JOIN assessments asm ON asm.application_id = a.id AND asm.kind = 'psikotes'";

fn row_to_application(row: &sqlx::postgres::PgRow) -> Result<Application, StoreError> {
    let psikotes = row
        .try_get::<Option<Value>, _>("psikotes_payload")
        .map_err(StoreError::from)?
        .filter(|v| !v.is_null())
        .and_then(|v| serde_json::from_value::<Psikotes>(v).ok());
    let submitted: DateTime<Utc> = row.try_get("submitted_at").map_err(StoreError::from)?;
    Ok(Application {
        external_id: row.try_get("external_id").map_err(StoreError::from)?,
        job_id: row.try_get("job_id").map_err(StoreError::from)?,
        job_title: row.try_get("job_title").map_err(StoreError::from)?,
        full_name: row.try_get("full_name").map_err(StoreError::from)?,
        email: row.try_get("email").map_err(StoreError::from)?,
        phone: row.try_get("phone").map_err(StoreError::from)?,
        source: row
            .try_get("recruitment_source")
            .map_err(StoreError::from)?,
        major: row.try_get("major").map_err(StoreError::from)?,
        university: row.try_get("university").map_err(StoreError::from)?,
        accreditation: row.try_get("accreditation").map_err(StoreError::from)?,
        gpa_centi: row
            .try_get::<Option<i32>, _>("gpa_centi")
            .map_err(StoreError::from)?
            .map(i64::from),
        experience_months: i64::from(
            row.try_get::<i32, _>("experience_months")
                .map_err(StoreError::from)?,
        ),
        address: row.try_get("address").map_err(StoreError::from)?,
        headline: row.try_get("headline").map_err(StoreError::from)?,
        cv_filename: row
            .try_get::<Option<String>, _>("cv_filename")
            .map_err(StoreError::from)?
            .unwrap_or_default(),
        cv_text: row.try_get("cv_text").map_err(StoreError::from)?,
        consent: row.try_get("consent").map_err(StoreError::from)?,
        submitted_at: format_iso(&submitted),
        psikotes,
    })
}

fn row_to_account(row: &sqlx::postgres::PgRow) -> Result<Account, StoreError> {
    let gpa_centi: Option<i32> = row.try_get("gpa_centi").map_err(StoreError::from)?;
    let created: DateTime<Utc> = row.try_get("created_at").map_err(StoreError::from)?;
    let supabase_id: Option<uuid::Uuid> = row.try_get("supabase_id").map_err(StoreError::from)?;
    Ok(Account {
        id: row
            .try_get::<uuid::Uuid, _>("id")
            .map_err(StoreError::from)?
            .to_string(),
        email: row.try_get("email").map_err(StoreError::from)?,
        pw_hash: row
            .try_get::<Option<String>, _>("password_hash")
            .map_err(StoreError::from)?
            .unwrap_or_default(),
        pw_salt: String::new(),
        supabase_id: supabase_id.map(|u| u.to_string()),
        profile: Profile {
            full_name: row.try_get("full_name").map_err(StoreError::from)?,
            email: row.try_get("email").map_err(StoreError::from)?,
            phone: row.try_get("phone").map_err(StoreError::from)?,
            major: row.try_get("major").map_err(StoreError::from)?,
            university: row.try_get("university").map_err(StoreError::from)?,
            accreditation: row.try_get("accreditation").map_err(StoreError::from)?,
            gpa: gpa_centi.map(|c| f64::from(c) / 100.0),
            experience_months: i64::from(
                row.try_get::<i32, _>("experience_months")
                    .map_err(StoreError::from)?,
            ),
            address: row.try_get("address").map_err(StoreError::from)?,
            headline: row.try_get("headline").map_err(StoreError::from)?,
        },
        created_at: format_iso(&created),
    })
}

const ACCOUNT_COLS: &str = "id, email::text AS email, password_hash, full_name, \
    phone, major, university, accreditation, gpa_centi, experience_months, \
    address, headline, supabase_id, created_at";
const ACCOUNT_SELECT: &str = "SELECT id, email::text AS email, password_hash, full_name, \
    phone, major, university, accreditation, gpa_centi, experience_months, \
    address, headline, supabase_id, created_at FROM accounts";

fn profile_gpa_centi(profile: &Profile) -> Option<i32> {
    profile.gpa.map(|g| (g * 100.0).round() as i32)
}

fn pg_accreditation(value: &str) -> &str {
    match value {
        "" | "Unggul" | "A" | "B" | "C" => value,
        _ => "",
    }
}

fn parse_uuid(value: &str) -> Result<uuid::Uuid, StoreError> {
    value
        .parse::<uuid::Uuid>()
        .map_err(|_| StoreError::Backend("account id is not a uuid in postgres mode".to_owned()))
}

fn map_conflict(error: sqlx::Error, message: &str) -> StoreError {
    if let Some(db) = error.as_database_error()
        && db.code().as_deref() == Some("23505")
    {
        return StoreError::Conflict(message.to_owned());
    }
    StoreError::from(error)
}

fn row_to_job(row: &sqlx::postgres::PgRow) -> Result<Value, StoreError> {
    let requirements: Value = row.try_get("requirements").map_err(StoreError::from)?;
    let posted: Option<NaiveDate> = row.try_get("posted_on").map_err(StoreError::from)?;
    let expires: Option<NaiveDate> = row.try_get("expires_on").map_err(StoreError::from)?;
    let mut map = Map::new();
    let put = |map: &mut Map<String, Value>, key: &str, value: Value| {
        map.insert(key.to_owned(), value);
    };
    put(
        &mut map,
        "id",
        json!(row.try_get::<String, _>("id").map_err(StoreError::from)?),
    );
    put(
        &mut map,
        "title",
        json!(
            row.try_get::<String, _>("title")
                .map_err(StoreError::from)?
        ),
    );
    put(
        &mut map,
        "org_unit",
        json!(
            row.try_get::<String, _>("org_unit")
                .map_err(StoreError::from)?
        ),
    );
    put(
        &mut map,
        "location",
        json!(
            row.try_get::<String, _>("location")
                .map_err(StoreError::from)?
        ),
    );
    put(
        &mut map,
        "employment_type",
        json!(
            row.try_get::<String, _>("employment_type")
                .map_err(StoreError::from)?
        ),
    );
    put(
        &mut map,
        "description",
        json!(
            row.try_get::<String, _>("description")
                .map_err(StoreError::from)?
        ),
    );
    put(&mut map, "fad", requirements);
    if let Some(date) = posted {
        put(
            &mut map,
            "posted_on",
            json!(date.format("%Y-%m-%d").to_string()),
        );
    }
    if let Some(date) = expires {
        put(
            &mut map,
            "expires_on",
            json!(date.format("%Y-%m-%d").to_string()),
        );
    }
    Ok(Value::Object(map))
}

impl PostgresStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn connect(
        database_url: &str,
        seed_candidates: &[PathBuf],
    ) -> Result<Self, StoreError> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url)
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let store = Self::new(pool);
        store.ensure_schema().await?;
        store.seed_jobs_if_empty(seed_candidates).await?;
        Ok(store)
    }

    /// Dev fallback DDL (IF NOT EXISTS, mirrors 0001_init.sql including
    /// citext). Running the real migrations first is the supported path;
    /// this only bootstraps a scratch/local DB.
    pub async fn ensure_schema(&self) -> Result<(), StoreError> {
        let statements = [
            "CREATE EXTENSION IF NOT EXISTS citext",
            "CREATE TABLE IF NOT EXISTS jobs (id text PRIMARY KEY, title text NOT NULL DEFAULT '', org_unit text NOT NULL DEFAULT '', location text NOT NULL DEFAULT '', employment_type text NOT NULL DEFAULT '', description text NOT NULL DEFAULT '', requirements jsonb NOT NULL DEFAULT '{}'::jsonb, posted_on date, expires_on date, status text NOT NULL DEFAULT 'open' CHECK (status IN ('open','draft','closed')), created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now())",
            "CREATE TABLE IF NOT EXISTS accounts (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), email citext NOT NULL UNIQUE, password_hash text, full_name text NOT NULL DEFAULT '', phone text NOT NULL DEFAULT '', major text NOT NULL DEFAULT '', university text NOT NULL DEFAULT '', accreditation text NOT NULL DEFAULT '' CHECK (accreditation IN ('','Unggul','A','B','C')), gpa_centi integer CHECK (gpa_centi IS NULL OR gpa_centi BETWEEN 0 AND 400), experience_months integer NOT NULL DEFAULT 0 CHECK (experience_months >= 0), address text NOT NULL DEFAULT '', headline text NOT NULL DEFAULT '', supabase_id uuid UNIQUE, created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now())",
            "CREATE TABLE IF NOT EXISTS applications (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), external_id text NOT NULL UNIQUE, job_id text NOT NULL REFERENCES jobs(id) ON DELETE RESTRICT, job_title text NOT NULL DEFAULT '', account_id uuid REFERENCES accounts(id) ON DELETE SET NULL, full_name text NOT NULL DEFAULT '', email citext NOT NULL DEFAULT '', phone text NOT NULL DEFAULT '', source text NOT NULL DEFAULT 'web' CHECK (source IN ('web','seed','import')), recruitment_source text NOT NULL DEFAULT '', major text NOT NULL DEFAULT '', university text NOT NULL DEFAULT '', accreditation text NOT NULL DEFAULT '' CHECK (accreditation IN ('','Unggul','A','B','C')), gpa_centi integer CHECK (gpa_centi IS NULL OR gpa_centi BETWEEN 0 AND 400), experience_months integer NOT NULL DEFAULT 0 CHECK (experience_months >= 0), address text NOT NULL DEFAULT '', headline text NOT NULL DEFAULT '', consent boolean NOT NULL DEFAULT false, consent_at timestamptz, status text NOT NULL DEFAULT 'submitted' CHECK (status IN ('submitted','reviewed','shortlisted','hired','rejected','withdrawn')), submitted_at timestamptz NOT NULL DEFAULT now(), created_at timestamptz GENERATED ALWAYS AS (submitted_at) STORED)",
            "CREATE TABLE IF NOT EXISTS application_owners (application_id uuid PRIMARY KEY REFERENCES applications(id) ON DELETE CASCADE, account_id uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE)",
            "CREATE TABLE IF NOT EXISTS cv_documents (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), application_id uuid NOT NULL UNIQUE REFERENCES applications(id) ON DELETE CASCADE, filename text NOT NULL DEFAULT '', mime text NOT NULL DEFAULT '', size_bytes bigint NOT NULL DEFAULT 0 CHECK (size_bytes >= 0), storage_backend text NOT NULL CHECK (storage_backend IN ('pg','fs','supabase')), storage_path text, content bytea, extracted_text text, sha256 text CHECK (sha256 IS NULL OR sha256 ~ '^[0-9a-f]{64}$'), created_at timestamptz NOT NULL DEFAULT now(), CHECK (storage_backend <> 'pg' OR content IS NOT NULL), CHECK (storage_backend = 'pg' OR storage_path IS NOT NULL))",
            "CREATE TABLE IF NOT EXISTS assessments (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), application_id uuid NOT NULL REFERENCES applications(id) ON DELETE CASCADE, candidate_id text, kind text NOT NULL DEFAULT 'psikotes' CHECK (kind IN ('psikotes')), source text NOT NULL DEFAULT 'web_simulation', payload jsonb NOT NULL DEFAULT '{}'::jsonb, passed_standard boolean, created_at timestamptz NOT NULL DEFAULT now(), UNIQUE (application_id, kind))",
            "CREATE TABLE IF NOT EXISTS sessions (token_hash text PRIMARY KEY, account_id uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE, expires_at timestamptz NOT NULL, created_at timestamptz NOT NULL DEFAULT now())",
            "CREATE INDEX IF NOT EXISTS idx_applications_email_lower ON applications (lower(email))",
            "CREATE INDEX IF NOT EXISTS idx_application_owners_account_id ON application_owners (account_id)",
        ];
        for statement in statements {
            sqlx::query(statement)
                .execute(&self.pool)
                .await
                .map_err(StoreError::from)?;
        }
        Ok(())
    }

    async fn seed_jobs_if_empty(&self, candidates: &[PathBuf]) -> Result<(), StoreError> {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs")
            .fetch_one(&self.pool)
            .await
            .map_err(StoreError::from)?;
        if count > 0 {
            return Ok(());
        }
        for job in read_seed_jobs(candidates) {
            let Some(id) = job.get("id").and_then(Value::as_str) else {
                continue;
            };
            let text_of = |key: &str| {
                job.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let date_of = |key: &str| {
                job.get(key)
                    .and_then(Value::as_str)
                    .and_then(|s| NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok())
            };
            let requirements = job.get("fad").cloned().unwrap_or_else(|| json!({}));
            let status = job
                .get("status")
                .and_then(Value::as_str)
                .filter(|s| matches!(*s, "open" | "draft" | "closed"))
                .unwrap_or("open");
            sqlx::query(
                "INSERT INTO jobs (id, title, org_unit, location, employment_type, description, requirements, posted_on, expires_on, status) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT (id) DO NOTHING",
            )
            .bind(id)
            .bind(text_of("title"))
            .bind(text_of("org_unit"))
            .bind(text_of("location"))
            .bind(text_of("employment_type"))
            .bind(text_of("description"))
            .bind(requirements)
            .bind(date_of("posted_on"))
            .bind(date_of("expires_on"))
            .bind(status)
            .execute(&self.pool)
            .await
            .map_err(StoreError::from)?;
        }
        Ok(())
    }

    async fn fetch_application(
        &self,
        external_id: &str,
    ) -> Result<Option<Application>, StoreError> {
        let row = sqlx::query(&format!("{} WHERE a.external_id = $1", APP_SELECT))
            .bind(external_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(StoreError::from)?;
        row.as_ref().map(row_to_application).transpose()
    }
}

impl CareerStore for PostgresStore {
    fn list_jobs(&self) -> BoxFut<'_, Result<Vec<Value>, StoreError>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT id, title, org_unit, location, employment_type, description, requirements, posted_on, expires_on, status FROM jobs WHERE status = 'open' ORDER BY id",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(StoreError::from)?;
            rows.iter().map(row_to_job).collect()
        })
    }

    fn get_job<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Option<Value>, StoreError>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT id, title, org_unit, location, employment_type, description, requirements, posted_on, expires_on, status FROM jobs WHERE status = 'open' AND id = $1",
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(StoreError::from)?;
            row.as_ref().map(row_to_job).transpose()
        })
    }

    fn list_applications(&self) -> BoxFut<'_, Result<Vec<Application>, StoreError>> {
        Box::pin(async move {
            let rows = sqlx::query(&format!(
                "{} ORDER BY a.submitted_at ASC, a.external_id ASC",
                APP_SELECT
            ))
            .fetch_all(&self.pool)
            .await
            .map_err(StoreError::from)?;
            rows.iter().map(row_to_application).collect()
        })
    }

    fn get_application<'a>(
        &'a self,
        external_id: &'a str,
    ) -> BoxFut<'a, Result<Option<Application>, StoreError>> {
        Box::pin(async move { self.fetch_application(external_id).await })
    }

    fn create_application<'a>(
        &'a self,
        mut app: Application,
        account_id: Option<String>,
    ) -> BoxFut<'a, Result<Application, StoreError>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(StoreError::from)?;
            sqlx::query("SELECT pg_advisory_xact_lock(724001)")
                .execute(&mut *tx)
                .await
                .map_err(StoreError::from)?;
            let existing: Vec<String> = sqlx::query_scalar("SELECT external_id FROM applications")
                .fetch_all(&mut *tx)
                .await
                .map_err(StoreError::from)?;
            app.external_id = next_external_id(&existing);
            let owner_uuid = match &account_id {
                Some(id) => Some(parse_uuid(id)?),
                None => None,
            };
            let submitted: DateTime<Utc> = app.submitted_at.parse().unwrap_or_else(|_| Utc::now());
            let row = sqlx::query(
                "INSERT INTO applications (external_id, job_id, job_title, account_id, full_name, email, phone, source, recruitment_source, major, university, accreditation, gpa_centi, experience_months, address, headline, consent, consent_at, submitted_at) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,'web',$8,$9,$10,$11,$12,$13,$14,$15,$16, CASE WHEN $16 THEN $17::timestamptz ELSE NULL END, $17) \
                 RETURNING submitted_at",
            )
            .bind(&app.external_id)
            .bind(&app.job_id)
            .bind(&app.job_title)
            .bind(owner_uuid)
            .bind(&app.full_name)
            .bind(&app.email)
            .bind(&app.phone)
            .bind(&app.source)
            .bind(&app.major)
            .bind(&app.university)
            .bind(pg_accreditation(&app.accreditation))
            .bind(profile_gpa_centi_from_centi(app.gpa_centi))
            .bind(app.experience_months as i32)
            .bind(&app.address)
            .bind(&app.headline)
            .bind(app.consent)
            .bind(submitted)
            .fetch_one(&mut *tx)
            .await
            .map_err(StoreError::from)?;
            let stored_at: DateTime<Utc> = row.try_get("submitted_at").map_err(StoreError::from)?;
            app.submitted_at = format_iso(&stored_at);
            if let Some(owner) = owner_uuid {
                sqlx::query(
                    "INSERT INTO application_owners (application_id, account_id) \
                     SELECT id, $2 FROM applications WHERE external_id = $1 \
                     ON CONFLICT (application_id) DO NOTHING",
                )
                .bind(&app.external_id)
                .bind(owner)
                .execute(&mut *tx)
                .await
                .map_err(StoreError::from)?;
            }
            tx.commit().await.map_err(StoreError::from)?;
            Ok(app)
        })
    }

    fn list_applications_by_account<'a>(
        &'a self,
        account_id: &'a str,
    ) -> BoxFut<'a, Result<Vec<Application>, StoreError>> {
        Box::pin(async move {
            let Ok(uuid) = account_id.parse::<uuid::Uuid>() else {
                return Ok(Vec::new());
            };
            let rows = sqlx::query(&format!(
                "{} JOIN application_owners o ON o.application_id = a.id WHERE o.account_id = $1 ORDER BY a.submitted_at ASC, a.external_id ASC",
                APP_SELECT
            ))
            .bind(uuid)
            .fetch_all(&self.pool)
            .await
            .map_err(StoreError::from)?;
            rows.iter().map(row_to_application).collect()
        })
    }

    fn claim_by_email<'a>(&'a self, account: Account) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let Ok(uuid) = account.id.parse::<uuid::Uuid>() else {
                return Ok(());
            };
            sqlx::query(
                "INSERT INTO application_owners (application_id, account_id) \
                 SELECT a.id, $1 FROM applications a \
                 WHERE lower(a.email) = lower($2) \
                 AND NOT EXISTS (SELECT 1 FROM application_owners o WHERE o.application_id = a.id) \
                 ON CONFLICT (application_id) DO NOTHING",
            )
            .bind(uuid)
            .bind(&account.email)
            .execute(&self.pool)
            .await
            .map_err(StoreError::from)?;
            Ok(())
        })
    }

    fn account_by_email<'a>(
        &'a self,
        email: &'a str,
    ) -> BoxFut<'a, Result<Option<Account>, StoreError>> {
        Box::pin(async move {
            let row = sqlx::query(&format!(
                "{} WHERE lower(email) = lower($1)",
                ACCOUNT_SELECT
            ))
            .bind(email)
            .fetch_optional(&self.pool)
            .await
            .map_err(StoreError::from)?;
            row.as_ref().map(row_to_account).transpose()
        })
    }

    fn account_by_id<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Option<Account>, StoreError>> {
        Box::pin(async move {
            let Ok(uuid) = id.parse::<uuid::Uuid>() else {
                return Ok(None);
            };
            let row = sqlx::query(&format!("{} WHERE id = $1", ACCOUNT_SELECT))
                .bind(uuid)
                .fetch_optional(&self.pool)
                .await
                .map_err(StoreError::from)?;
            row.as_ref().map(row_to_account).transpose()
        })
    }

    fn account_by_supabase_id<'a>(
        &'a self,
        supabase_id: &'a str,
    ) -> BoxFut<'a, Result<Option<Account>, StoreError>> {
        Box::pin(async move {
            let Ok(uuid) = supabase_id.parse::<uuid::Uuid>() else {
                return Ok(None);
            };
            let row = sqlx::query(&format!("{} WHERE supabase_id = $1", ACCOUNT_SELECT))
                .bind(uuid)
                .fetch_optional(&self.pool)
                .await
                .map_err(StoreError::from)?;
            row.as_ref().map(row_to_account).transpose()
        })
    }

    fn create_account<'a>(&'a self, account: Account) -> BoxFut<'a, Result<Account, StoreError>> {
        Box::pin(async move {
            let supabase_uuid = match &account.supabase_id {
                Some(id) => Some(parse_uuid(id)?),
                None => None,
            };
            let hash = if account.pw_hash.is_empty() {
                None
            } else {
                Some(account.pw_hash.clone())
            };
            let row = sqlx::query(&format!(
                "INSERT INTO accounts (email, password_hash, full_name, phone, major, university, accreditation, gpa_centi, experience_months, address, headline, supabase_id) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING {}",
                ACCOUNT_COLS
            ))
            .bind(&account.email)
            .bind(hash)
            .bind(&account.profile.full_name)
            .bind(&account.profile.phone)
            .bind(&account.profile.major)
            .bind(&account.profile.university)
            .bind(pg_accreditation(&account.profile.accreditation))
            .bind(profile_gpa_centi(&account.profile))
            .bind(account.profile.experience_months as i32)
            .bind(&account.profile.address)
            .bind(&account.profile.headline)
            .bind(supabase_uuid)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_conflict(e, "email sudah terdaftar — silakan masuk"))?;
            row_to_account(&row)
        })
    }

    fn update_account<'a>(&'a self, account: Account) -> BoxFut<'a, Result<Account, StoreError>> {
        Box::pin(async move {
            let uuid = parse_uuid(&account.id)?;
            let supabase_uuid = match &account.supabase_id {
                Some(id) => Some(parse_uuid(id)?),
                None => None,
            };
            let hash = if account.pw_hash.is_empty() {
                None
            } else {
                Some(account.pw_hash.clone())
            };
            let row = sqlx::query(&format!(
                "UPDATE accounts SET email=$2, password_hash=$3, full_name=$4, phone=$5, major=$6, university=$7, accreditation=$8, gpa_centi=$9, experience_months=$10, address=$11, headline=$12, supabase_id=$13, updated_at=now() \
                 WHERE id=$1 RETURNING {}",
                ACCOUNT_COLS
            ))
            .bind(uuid)
            .bind(&account.email)
            .bind(hash)
            .bind(&account.profile.full_name)
            .bind(&account.profile.phone)
            .bind(&account.profile.major)
            .bind(&account.profile.university)
            .bind(pg_accreditation(&account.profile.accreditation))
            .bind(profile_gpa_centi(&account.profile))
            .bind(account.profile.experience_months as i32)
            .bind(&account.profile.address)
            .bind(&account.profile.headline)
            .bind(supabase_uuid)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_conflict(e, "email sudah digunakan akun lain"))?;
            match row {
                Some(row) => row_to_account(&row),
                None => Err(StoreError::NotFound),
            }
        })
    }

    fn owner_of<'a>(
        &'a self,
        external_id: &'a str,
    ) -> BoxFut<'a, Result<Option<String>, StoreError>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT o.account_id::text AS account_id FROM application_owners o \
                 JOIN applications a ON a.id = o.application_id WHERE a.external_id = $1",
            )
            .bind(external_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(StoreError::from)?;
            match row {
                Some(row) => Ok(Some(row.try_get("account_id").map_err(StoreError::from)?)),
                None => Ok(None),
            }
        })
    }

    fn set_owner<'a>(
        &'a self,
        external_id: &'a str,
        account_id: &'a str,
    ) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let uuid = parse_uuid(account_id)?;
            sqlx::query(
                "INSERT INTO application_owners (application_id, account_id) \
                 SELECT id, $2 FROM applications WHERE external_id = $1 \
                 ON CONFLICT (application_id) DO UPDATE SET account_id = EXCLUDED.account_id",
            )
            .bind(external_id)
            .bind(uuid)
            .execute(&self.pool)
            .await
            .map_err(StoreError::from)?;
            Ok(())
        })
    }

    fn save_psikotes<'a>(
        &'a self,
        external_id: &'a str,
        psikotes: Psikotes,
    ) -> BoxFut<'a, Result<Option<Application>, StoreError>> {
        Box::pin(async move {
            let payload =
                serde_json::to_value(&psikotes).map_err(|e| StoreError::Backend(e.to_string()))?;
            let result = sqlx::query(
                "INSERT INTO assessments (application_id, kind, source, payload, passed_standard) \
                 SELECT id, 'psikotes', $2, $3, $4 FROM applications WHERE external_id = $1 \
                 ON CONFLICT (application_id, kind) DO UPDATE SET source = EXCLUDED.source, payload = EXCLUDED.payload, passed_standard = EXCLUDED.passed_standard",
            )
            .bind(external_id)
            .bind(&psikotes.source)
            .bind(payload)
            .bind(psikotes.passed_standard)
            .execute(&self.pool)
            .await
            .map_err(StoreError::from)?;
            if result.rows_affected() == 0 {
                return Ok(None);
            }
            self.fetch_application(external_id).await
        })
    }

    fn create_session<'a>(
        &'a self,
        token_hash: String,
        account_id: String,
        expires_at: DateTime<Utc>,
    ) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let uuid = parse_uuid(&account_id)?;
            sqlx::query(
                "INSERT INTO sessions (token_hash, account_id, expires_at) VALUES ($1,$2,$3) \
                 ON CONFLICT (token_hash) DO UPDATE SET account_id = EXCLUDED.account_id, expires_at = EXCLUDED.expires_at",
            )
            .bind(token_hash)
            .bind(uuid)
            .bind(expires_at)
            .execute(&self.pool)
            .await
            .map_err(StoreError::from)?;
            Ok(())
        })
    }

    fn resolve_session<'a>(
        &'a self,
        token_hash: &'a str,
        now: DateTime<Utc>,
    ) -> BoxFut<'a, Result<Option<String>, StoreError>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT account_id::text AS account_id, expires_at FROM sessions WHERE token_hash = $1",
            )
            .bind(token_hash)
            .fetch_optional(&self.pool)
            .await
            .map_err(StoreError::from)?;
            let Some(row) = row else { return Ok(None) };
            let expires_at: DateTime<Utc> = row.try_get("expires_at").map_err(StoreError::from)?;
            if expires_at <= now {
                sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
                    .bind(token_hash)
                    .execute(&self.pool)
                    .await
                    .map_err(StoreError::from)?;
                return Ok(None);
            }
            Ok(Some(row.try_get("account_id").map_err(StoreError::from)?))
        })
    }

    fn delete_session<'a>(&'a self, token_hash: &'a str) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
                .bind(token_hash)
                .execute(&self.pool)
                .await
                .map_err(StoreError::from)?;
            Ok(())
        })
    }

    fn prune_sessions<'a>(&'a self, now: DateTime<Utc>) -> BoxFut<'a, Result<(), StoreError>> {
        Box::pin(async move {
            sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
                .bind(now)
                .execute(&self.pool)
                .await
                .map_err(StoreError::from)?;
            Ok(())
        })
    }
}

fn profile_gpa_centi_from_centi(value: Option<i64>) -> Option<i32> {
    value.map(|v| v as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Profile, Psikotes};
    use std::path::PathBuf;

    fn sample_account(email: &str) -> Account {
        Account {
            id: "acc-test1".to_owned(),
            email: email.to_owned(),
            pw_hash: "hash".to_owned(),
            pw_salt: String::new(),
            supabase_id: None,
            profile: Profile {
                full_name: "Contoh Sintetis".to_owned(),
                email: email.to_owned(),
                ..Profile::default()
            },
            created_at: crate::models::now_iso(),
        }
    }

    fn sample_application(email: &str) -> Application {
        Application {
            external_id: String::new(),
            job_id: "job-seed-001".to_owned(),
            job_title: "Software Engineer".to_owned(),
            full_name: "Contoh Sintetis".to_owned(),
            email: email.to_owned(),
            phone: String::new(),
            source: "Web Karir".to_owned(),
            major: "Informatika".to_owned(),
            university: "Universitas Indonesia".to_owned(),
            accreditation: "Unggul".to_owned(),
            gpa_centi: Some(375),
            experience_months: 36,
            address: String::new(),
            headline: String::new(),
            cv_filename: "CV-01.txt".to_owned(),
            cv_text: "Nama: Contoh Sintetis".to_owned(),
            consent: true,
            submitted_at: crate::models::now_iso(),
            psikotes: None,
        }
    }

    #[tokio::test]
    async fn json_store_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("seed/jobs.json");
        let store: std::sync::Arc<dyn CareerStore> =
            std::sync::Arc::new(JsonStore::new(tmp.path().to_path_buf(), seed));

        let jobs = store.list_jobs().await.unwrap();
        assert_eq!(jobs.len(), 2, "seed fallback must yield 2 jobs");

        let account = store
            .create_account(sample_account("contoh@example.com"))
            .await
            .unwrap();
        assert!(
            store
                .account_by_email("contoh@example.com")
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            store
                .create_account(sample_account("contoh@example.com"))
                .await
                .is_err_and(|e| matches!(e, StoreError::Conflict(_)))
        );

        let app = store
            .create_application(sample_application("contoh@example.com"), None)
            .await
            .unwrap();
        assert_eq!(app.external_id, "WEB-0001");
        store.claim_by_email(account.clone()).await.unwrap();
        assert_eq!(
            store.owner_of("WEB-0001").await.unwrap().as_deref(),
            Some(account.id.as_str())
        );
        let mine = store
            .list_applications_by_account(&account.id)
            .await
            .unwrap();
        assert_eq!(mine.len(), 1);

        let saved = store
            .save_psikotes(
                "WEB-0001",
                Psikotes {
                    source: "web_simulation".to_owned(),
                    dominant_bucket: "D".to_owned(),
                    aptitude_bp: 8000,
                    passed_standard: true,
                    external_ref: "WEB-0001-psikotes".to_owned(),
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.psikotes.unwrap().aptitude_bp, 8000);

        // Session expiry: past expiry resolves to None and is pruned.
        let now = Utc::now();
        store
            .create_session("hash-old".to_owned(), account.id.clone(), now)
            .await
            .unwrap();
        assert!(
            store
                .resolve_session("hash-old", now)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn postgres_round_trip_env_gated() {
        let Some(url) = std::env::var("CAREER_WEB_TEST_DATABASE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| {
                std::env::var("DATABASE_URL_TEST")
                    .ok()
                    .filter(|v| !v.is_empty())
            })
        else {
            eprintln!("CAREER_WEB_TEST_DATABASE_URL unset; skipping postgres store test");
            return;
        };
        let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("seed/jobs.json");
        let store = PostgresStore::connect(&url, &default_seed_candidates(&seed))
            .await
            .unwrap();
        let jobs = store.list_jobs().await.unwrap();
        assert!(!jobs.is_empty());
        let unique = format!("pg-test-{}@example.com", uuid::Uuid::new_v4());
        let account = store.create_account(sample_account(&unique)).await.unwrap();
        assert!(
            account.id.len() == 36,
            "pg account id should be uuid: {}",
            account.id
        );
        let app = store
            .create_application(sample_application(&unique), Some(account.id.clone()))
            .await
            .unwrap();
        assert!(app.external_id.starts_with("WEB-"));
        let fetched = store
            .get_application(&app.external_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fetched.email, unique);
    }
}
