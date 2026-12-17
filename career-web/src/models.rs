//! Wire models mirroring tools/career-web/server.mjs shapes exactly.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_CV_BODY_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_CV_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_CV_CHARS: usize = 200_000;
pub const MAX_PASSWORD_CHARS: usize = 1024;
pub const SESSION_COOKIE: &str = "cw_session";
pub const ACCREDITATIONS: [&str; 5] = ["", "Unggul", "A", "B", "C"];

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn today_utc() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

pub fn format_iso(dt: &DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn trim_string(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(v) => trim_value(v),
        None => String::new(),
    }
}

/// Node `trimString`: String(value).trim() for any JSON scalar.
pub fn trim_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_owned(),
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

pub fn trim_field(value: &Value, key: &str, max_length: usize) -> String {
    let t = trim_string(value, key);
    truncate_chars(&t, max_length)
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    s.chars().take(max_chars).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Profile {
    pub full_name: String,
    pub email: String,
    pub phone: String,
    pub major: String,
    pub university: String,
    pub accreditation: String,
    #[serde(default)]
    pub gpa: Option<f64>,
    #[serde(default)]
    pub experience_months: i64,
    pub address: String,
    pub headline: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    /// PHC argon2 string for Rust accounts; legacy Node scrypt hex when
    /// `pw_salt` is non-empty (verify-only compat, upgraded on login).
    #[serde(rename = "pw_hash", default)]
    pub pw_hash: String,
    #[serde(default)]
    pub pw_salt: String,
    /// Supabase user uuid when AUTH_PROVIDER=supabase (password_hash NULL there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supabase_id: Option<String>,
    pub profile: Profile,
    pub created_at: String,
}

impl Account {
    pub fn public_json(&self) -> Value {
        json!({
            "id": self.id,
            "email": self.email,
            "full_name": self.profile.full_name,
            "profile": self.profile,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Psikotes {
    pub source: String,
    pub dominant_bucket: String,
    pub aptitude_bp: i64,
    pub passed_standard: bool,
    pub external_ref: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Application {
    pub external_id: String,
    pub job_id: String,
    pub job_title: String,
    pub full_name: String,
    pub email: String,
    pub phone: String,
    pub source: String,
    pub major: String,
    pub university: String,
    pub accreditation: String,
    #[serde(default)]
    pub gpa_centi: Option<i64>,
    #[serde(default)]
    pub experience_months: i64,
    pub address: String,
    pub headline: String,
    pub cv_filename: String,
    pub cv_text: String,
    pub consent: bool,
    pub submitted_at: String,
    #[serde(default)]
    pub psikotes: Option<Psikotes>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    pub account_id: String,
    pub expires_at_ms: i64,
}

pub fn normalize_email(value: &str) -> String {
    value.trim().to_lowercase()
}

pub fn is_plausible_email(value: &str) -> bool {
    // Node: length<=254 && /^[^\s@]+@[^\s@]+\.[^\s@]+$/
    if value.len() > 254 || value.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = value.splitn(2, '@');
    let Some(local) = parts.next() else {
        return false;
    };
    let Some(domain) = parts.next() else {
        return false;
    };
    if local.is_empty() || domain.contains('@') {
        return false;
    }
    match domain.rfind('.') {
        Some(idx) => idx > 0 && idx < domain.len() - 1,
        None => false,
    }
}

pub fn is_safe_external_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn job_title(job: &Value) -> String {
    job.get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub fn job_expires_on(job: &Value) -> Option<String> {
    job.get("expires_on")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .filter(|s| !s.is_empty())
}

/// Node expiry: expires_on yyyy-mm-dd prefix < today's UTC date string.
pub fn is_job_expired(job: &Value, today: &str) -> bool {
    let Some(expires) = job_expires_on(job) else {
        return false;
    };
    if expires.len() < 10 {
        return false;
    }
    let date = &expires[..10];
    let valid = date.len() == 10
        && date.chars().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    valid && date < today
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_and_safe_id_rules() {
        assert!(is_plausible_email("budi@example.com"));
        assert!(!is_plausible_email("budi@example"));
        assert!(!is_plausible_email("budi example.com"));
        assert!(is_safe_external_id("WEB-0001"));
        assert!(!is_safe_external_id("../../etc/passwd"));
        assert!(!is_safe_external_id(""));
    }

    #[test]
    fn expiry_rule() {
        let expired = json!({"id":"j1","expires_on":"2000-01-01"});
        let future = json!({"id":"j2","expires_on":"2999-01-01"});
        let today_job = json!({"id":"j3","expires_on":"2026-12-17"});
        assert!(is_job_expired(&expired, "2026-12-17"));
        assert!(!is_job_expired(&future, "2026-12-17"));
        assert!(!is_job_expired(&today_job, "2026-12-17"));
    }
}
