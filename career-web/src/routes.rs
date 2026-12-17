//! HTTP handlers mirroring tools/career-web/server.mjs contract
//! (statuses, Bahasa messages, export shape) plus the spec aliases
//! (/api/me, /api/me/profile, /api/me/applications, /api/psychotest/:id,
//! multipart CV upload). Handlers depend only on the store/auth/cv seams.

use crate::auth::AuthProvider;
use crate::config::Config;
use crate::cv_storage::CvStorage;
use crate::error::ApiError;
use crate::extract::{extract_from_bytes, extract_from_text};
use crate::models::{
    ACCREDITATIONS, Account, Application, MAX_CV_BODY_BYTES, MAX_CV_BYTES, MAX_CV_CHARS,
    MAX_PASSWORD_CHARS, Profile, Psikotes, SESSION_COOKIE, is_job_expired, is_plausible_email,
    is_safe_external_id, job_title, normalize_email, now_iso, today_utc, trim_field, trim_string,
    trim_value, truncate_chars,
};
use crate::store::CareerStore;
use axum::body::Body;
use axum::extract::{FromRequest, Multipart, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde_json::{Value, json};
use std::path::{Component, PathBuf};
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn CareerStore>,
    pub auth: Arc<dyn AuthProvider>,
    pub cv: Arc<dyn CvStorage>,
    pub config: Arc<Config>,
}

pub fn router(state: AppState) -> Router {
    let cors_origins = state.config.cors_origins.clone();
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/jobs", get(list_jobs))
        .route("/api/jobs/{id}", get(get_job))
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        .route("/api/me", get(me))
        .route("/api/me/overview", get(overview))
        .route("/api/profile", get(profile_get).put(profile_put))
        .route(
            "/api/me/profile",
            patch(profile_put).put(profile_put).get(profile_get),
        )
        .route("/api/my-applications", get(my_applications))
        .route("/api/me/applications", get(my_applications))
        .route("/api/cv/extract", post(cv_extract))
        .route("/api/apply", post(apply))
        .route("/api/apply/{id}/psikotes", post(psikotes_handler))
        .route("/api/psychotest/{id}", post(psikotes_handler))
        .route("/api/apply/{id}/cv", get(download_cv))
        .route("/api/export", get(export_handler))
        .fallback(static_fallback);
    let app = if cors_origins.is_empty() {
        app
    } else {
        let origins: Vec<HeaderValue> = cors_origins
            .iter()
            .filter_map(|origin| HeaderValue::from_str(origin).ok())
            .collect();
        app.layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::list(origins))
                .allow_credentials(true)
                .allow_methods([
                    axum::http::Method::GET,
                    axum::http::Method::POST,
                    axum::http::Method::PUT,
                    axum::http::Method::PATCH,
                ])
                .allow_headers([
                    axum::http::header::CONTENT_TYPE,
                    axum::http::header::AUTHORIZATION,
                ]),
        )
    };
    app.with_state(state)
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn json_response(status: u16, value: &Value, extra_headers: &[(String, String)]) -> Response {
    let mut builder = axum::response::Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8");
    for (name, val) in extra_headers {
        builder = builder.header(name.as_str(), val.as_str());
    }
    let body = format!("{value}\n");
    builder.body(Body::from(body)).unwrap_or_else(|_| {
        axum::response::Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::from("{\"error\":\"kesalahan internal server\"}\n"))
            .expect("static response")
    })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or_default();
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(";");
    for part in raw.split(';') {
        if let Some(eq) = part.find('=')
            && part[..eq].trim() == SESSION_COOKIE
        {
            return Some(percent_decode(part[eq + 1..].trim()));
        }
    }
    None
}

async fn current_account(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<Account>, ApiError> {
    let Some(token) = cookie_token(headers) else {
        return Ok(None);
    };
    let account = state.auth.resolve(&token).await.map_err(ApiError::from)?;
    Ok(account)
}

async fn require_account(state: &AppState, headers: &HeaderMap) -> Result<Account, ApiError> {
    current_account(state, headers)
        .await?
        .ok_or_else(|| ApiError::unauthorized("silakan masuk terlebih dahulu"))
}

async fn read_json_object(req: Request, max_bytes: usize) -> Result<Value, ApiError> {
    if let Some(len) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        && len > max_bytes
    {
        return Err(ApiError::new(
            413,
            format!("ukuran body permintaan melebihi batas {max_bytes} byte"),
        ));
    }
    let bytes = axum::body::to_bytes(req.into_body(), max_bytes)
        .await
        .map_err(|error| {
            let text = error.to_string();
            if text.contains("length limit") || text.contains("too large") {
                ApiError::new(
                    413,
                    format!("ukuran body permintaan melebihi batas {max_bytes} byte"),
                )
            } else {
                ApiError::bad_request("body permintaan bukan JSON yang valid")
            }
        })?;
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(json!({}));
    }
    let parsed: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::bad_request("body permintaan bukan JSON yang valid"))?;
    if !parsed.is_object() {
        return Err(ApiError::bad_request(
            "body permintaan harus berupa objek JSON",
        ));
    }
    Ok(parsed)
}

fn json_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                // JS Number("") === 0; Node relies on this in a few places.
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        _ => None,
    }
}

fn body_nonempty_string(body: &Value, key: &str) -> bool {
    matches!(body.get(key), Some(Value::String(s)) if !s.trim().is_empty())
}

fn present_not_empty(body: &Value, key: &str) -> bool {
    match body.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// Node normalizeGpaCenti.
fn normalize_gpa_centi(body: &Value) -> Result<Option<i64>, ApiError> {
    if present_not_empty(body, "gpa_centi") {
        let num = body
            .get("gpa_centi")
            .and_then(json_number)
            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 400.0)
            .ok_or_else(|| ApiError::bad_request("gpa_centi harus angka antara 0 dan 400"))?;
        return Ok(Some(num.round() as i64));
    }
    if present_not_empty(body, "gpa") {
        let num = body
            .get("gpa")
            .and_then(json_number)
            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 4.0)
            .ok_or_else(|| ApiError::bad_request("gpa harus angka antara 0 dan 4.0"))?;
        return Ok(Some((num * 100.0).round() as i64));
    }
    Ok(None)
}

fn normalize_experience(body: &Value) -> Result<i64, ApiError> {
    if present_not_empty(body, "experience_months") {
        let num = body
            .get("experience_months")
            .and_then(json_number)
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| ApiError::bad_request("pengalaman (bulan) harus angka non-negatif"))?;
        return Ok(num.trunc() as i64);
    }
    Ok(0)
}

/// Node normalizeProfile(body, base).
fn normalize_profile(body: &Value, base: Profile) -> Result<Profile, ApiError> {
    let mut profile = base;
    for field in [
        "full_name",
        "phone",
        "major",
        "university",
        "address",
        "headline",
    ] {
        if let Some(value) = body.get(field) {
            let text = truncate_chars(&trim_value(value), 500);
            match field {
                "full_name" => profile.full_name = text,
                "phone" => profile.phone = text,
                "major" => profile.major = text,
                "university" => profile.university = text,
                "address" => profile.address = text,
                _ => profile.headline = text,
            }
        }
    }
    if let Some(value) = body.get("email") {
        profile.email = truncate_chars(&normalize_email(&trim_value(value)), 500);
    }
    if let Some(value) = body.get("accreditation") {
        let acc = trim_value(value);
        if !ACCREDITATIONS.contains(&acc.as_str()) {
            return Err(ApiError::bad_request(
                "akreditasi harus Unggul, A, B, C, atau kosong",
            ));
        }
        profile.accreditation = acc;
    }
    if let Some(value) = body.get("gpa") {
        if value.is_null() || (value.as_str() == Some("")) {
            profile.gpa = None;
        } else {
            let num = json_number(value)
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 4.0)
                .ok_or_else(|| ApiError::bad_request("gpa harus angka antara 0 dan 4.0"))?;
            profile.gpa = Some((num * 100.0).round() / 100.0);
        }
    }
    if let Some(value) = body.get("experience_months") {
        if value.is_null() || (value.as_str() == Some("")) {
            profile.experience_months = 0;
        } else {
            let num = json_number(value)
                .filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| {
                    ApiError::bad_request("pengalaman (bulan) harus angka non-negatif")
                })?;
            profile.experience_months = num.trunc() as i64;
        }
    }
    Ok(profile)
}

fn overview_profile(account: &Account) -> Profile {
    let p = &account.profile;
    Profile {
        full_name: p.full_name.trim().to_owned(),
        email: {
            let e = p.email.trim().to_owned();
            if e.is_empty() {
                account.email.clone()
            } else {
                e
            }
        },
        phone: p.phone.trim().to_owned(),
        major: p.major.trim().to_owned(),
        university: p.university.trim().to_owned(),
        accreditation: p.accreditation.trim().to_owned(),
        gpa: p.gpa,
        experience_months: p.experience_months,
        address: p.address.trim().to_owned(),
        headline: p.headline.trim().to_owned(),
    }
}

fn profile_completeness_pct(profile: &Profile) -> i64 {
    let checks = [
        !profile.full_name.trim().is_empty(),
        !profile.email.trim().is_empty(),
        !profile.phone.trim().is_empty(),
        !profile.major.trim().is_empty(),
        !profile.university.trim().is_empty(),
        !profile.accreditation.trim().is_empty(),
        profile.gpa.is_some(),
        profile.experience_months > 0,
        !profile.address.trim().is_empty(),
        !profile.headline.trim().is_empty(),
    ];
    checks.iter().filter(|v| **v).count() as i64 * 10
}

fn session_cookie_header(token: &str, ttl_secs: i64) -> String {
    format!("{SESSION_COOKIE}={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={ttl_secs}")
}

fn password_chars(password: &str) -> usize {
    password.chars().count()
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

async fn health() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn list_jobs(State(state): State<AppState>) -> Result<Response, ApiError> {
    let jobs = state.store.list_jobs().await?;
    Ok(json_response(200, &Value::Array(jobs), &[]))
}

async fn get_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    match state.store.get_job(&id).await? {
        Some(job) => Ok(json_response(200, &job, &[])),
        None => Err(ApiError::not_found("lowongan tidak ditemukan")),
    }
}

async fn register(State(state): State<AppState>, req: Request) -> Result<Response, ApiError> {
    let headers = req.headers().clone();
    let presented = cookie_token(&headers);
    let body = read_json_object(req, crate::models::MAX_BODY_BYTES).await?;
    let full_name = trim_field(&body, "full_name", 500);
    let email = normalize_email(&trim_string(&body, "email"));
    let password = match body.get("password") {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    if full_name.is_empty() {
        return Err(ApiError::bad_request("nama lengkap wajib diisi"));
    }
    if !is_plausible_email(&email) {
        return Err(ApiError::bad_request("email yang valid wajib diisi"));
    }
    if password_chars(&password) < 8 {
        return Err(ApiError::bad_request("kata sandi minimal 8 karakter"));
    }
    if password_chars(&password) > MAX_PASSWORD_CHARS {
        return Err(ApiError::bad_request(format!(
            "kata sandi terlalu panjang (maksimal {MAX_PASSWORD_CHARS} karakter)"
        )));
    }
    let outcome = state
        .auth
        .register(&full_name, &email, &password, presented)
        .await
        .map_err(ApiError::from)?;
    let cookie = session_cookie_header(&outcome.token, state.config.session_ttl_secs);
    Ok(json_response(
        201,
        &json!({ "account": outcome.account.public_json() }),
        &[("Set-Cookie".to_owned(), cookie)],
    ))
}

async fn login(State(state): State<AppState>, req: Request) -> Result<Response, ApiError> {
    let headers = req.headers().clone();
    let presented = cookie_token(&headers);
    let body = read_json_object(req, crate::models::MAX_BODY_BYTES).await?;
    let email = normalize_email(&trim_string(&body, "email"));
    let password = match body.get("password") {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let outcome = state
        .auth
        .login(&email, &password, presented)
        .await
        .map_err(ApiError::from)?;
    let cookie = session_cookie_header(&outcome.token, state.config.session_ttl_secs);
    Ok(json_response(
        200,
        &json!({ "account": outcome.account.public_json() }),
        &[("Set-Cookie".to_owned(), cookie)],
    ))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    if let Some(token) = cookie_token(&headers) {
        let _ = state.auth.logout(&token).await;
    }
    Ok(json_response(
        200,
        &json!({ "ok": true }),
        &[(
            "Set-Cookie".to_owned(),
            format!("{SESSION_COOKIE}=; HttpOnly; Path=/; SameSite=Lax; Max-Age=0"),
        )],
    ))
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let account = require_account(&state, &headers).await?;
    Ok(json_response(
        200,
        &json!({ "account": account.public_json() }),
        &[],
    ))
}

async fn profile_get(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    me(State(state), headers).await
}

async fn profile_put(State(state): State<AppState>, req: Request) -> Result<Response, ApiError> {
    let headers = req.headers().clone();
    let account = require_account(&state, &headers).await?;
    let body = read_json_object(req, crate::models::MAX_BODY_BYTES).await?;
    let profile = normalize_profile(&body, account.profile.clone())?;
    if !is_plausible_email(&profile.email) {
        return Err(ApiError::bad_request("email yang valid wajib diisi"));
    }
    if profile.full_name.is_empty() {
        return Err(ApiError::bad_request("nama lengkap wajib diisi"));
    }
    if let Some(other) = state.store.account_by_email(&profile.email).await?
        && other.id != account.id
    {
        return Err(ApiError::conflict("email sudah digunakan akun lain"));
    }
    let mut stored = account.clone();
    stored.email = profile.email.clone();
    stored.profile = profile;
    let updated = state.store.update_account(stored).await?;
    state.store.claim_by_email(updated.clone()).await?;
    Ok(json_response(
        200,
        &json!({ "account": updated.public_json() }),
        &[],
    ))
}

async fn overview(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let account = require_account(&state, &headers).await?;
    state.store.claim_by_email(account.clone()).await?;
    let mine = state
        .store
        .list_applications_by_account(&account.id)
        .await?;
    let mut latest: Option<&Application> = None;
    for app in &mine {
        let replace = match latest {
            None => true,
            Some(current) => app.submitted_at >= current.submitted_at,
        };
        if replace {
            latest = Some(app);
        }
    }
    let psikotes_done = mine.iter().filter(|a| a.psikotes.is_some()).count() as i64;
    let total = mine.len() as i64;
    let profile = overview_profile(&account);
    let payload = json!({
        "profile_completeness_pct": profile_completeness_pct(&profile),
        "applications_total": total,
        "psikotes_done": psikotes_done,
        "psikotes_pending": total - psikotes_done,
        "latest_application": latest.map(|app| json!({
            "external_id": app.external_id,
            "job_title": app.job_title,
            "submitted_at": app.submitted_at,
            "has_psikotes": app.psikotes.is_some(),
        })),
        "profile": profile,
    });
    Ok(json_response(200, &payload, &[]))
}

async fn my_applications(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let account = require_account(&state, &headers).await?;
    let mine = state
        .store
        .list_applications_by_account(&account.id)
        .await?;
    let items: Vec<Value> = mine
        .iter()
        .map(|app| {
            json!({
                "external_id": app.external_id,
                "job_id": app.job_id,
                "job_title": app.job_title,
                "submitted_at": app.submitted_at,
                "has_psikotes": app.psikotes.is_some(),
                "psikotes": app.psikotes.as_ref().map(|p| json!({
                    "dominant_bucket": p.dominant_bucket,
                    "aptitude_bp": p.aptitude_bp,
                    "passed_standard": p.passed_standard,
                })),
            })
        })
        .collect();
    Ok(json_response(200, &json!({ "applications": items }), &[]))
}

fn decode_cv_base64(raw: &str) -> Result<Vec<u8>, ApiError> {
    let mut cleaned_input = raw.trim();
    if cleaned_input.to_lowercase().starts_with("data:")
        && let Some(idx) = cleaned_input.find(',')
    {
        cleaned_input = &cleaned_input[idx + 1..];
    }
    let cleaned: String = cleaned_input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            if c == '-' {
                '+'
            } else if c == '_' {
                '/'
            } else {
                c
            }
        })
        .collect();
    let valid_chars = cleaned
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=');
    let padding = cleaned.chars().rev().take_while(|&c| c == '=').count();
    let body_valid = cleaned[..cleaned.len().saturating_sub(padding)]
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/');
    if !valid_chars || !body_valid || cleaned.len() % 4 == 1 {
        return Err(ApiError::bad_request("cv_base64 bukan base64 yang valid"));
    }
    let max_b64_chars = (MAX_CV_BYTES.div_ceil(3)) * 4;
    if cleaned.len() > max_b64_chars {
        return Err(ApiError::new(413, "file CV melebihi batas 8 MB"));
    }
    let padded = {
        let mut s = cleaned.clone();
        while !s.len().is_multiple_of(4) {
            s.push('=');
        }
        s
    };
    base64::engine::general_purpose::STANDARD
        .decode(padded.as_bytes())
        .map_err(|_| ApiError::bad_request("cv_base64 bukan base64 yang valid"))
}

async fn cv_extract(State(state): State<AppState>, req: Request) -> Result<Response, ApiError> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_lowercase();
    let outcome = if content_type.starts_with("multipart/form-data") {
        extract_multipart(state.clone(), req).await?
    } else {
        let body = read_json_object(req, MAX_CV_BODY_BYTES).await?;
        extract_json_cv(&body)?
    };
    if outcome.text.trim().is_empty() {
        return Err(ApiError::new(
            422,
            "teks CV tidak terbaca — PDF mungkin hasil pindai (gambar) atau kosong; coba berkas .txt",
        ));
    }
    let payload = json!({
        "parser": outcome.parser,
        "char_count": outcome.text.chars().count(),
        "cv_text": outcome.text,
        "fields": outcome.fields,
    });
    Ok(json_response(200, &payload, &[]))
}

fn extract_json_cv(body: &Value) -> Result<crate::extract::ExtractOutcome, ApiError> {
    let mut filename = trim_string(body, "filename");
    if filename.is_empty() {
        filename = trim_string(body, "cv_filename");
    }
    let ext = filename
        .rsplit('.')
        .next()
        .filter(|part| !part.is_empty() && *part != filename)
        .map(str::to_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "txt" | "md" | "markdown" | "text" | "csv" => {
            let text = match body.get("cv_text") {
                Some(Value::String(s)) => s.clone(),
                _ => String::new(),
            };
            Ok(extract_from_text(&filename, &text))
        }
        "pdf" | "docx" => {
            let b64 = match body.get("cv_base64") {
                Some(Value::String(s)) if !s.trim().is_empty() => s.clone(),
                _ => {
                    return Err(ApiError::bad_request(format!(
                        "cv_base64 wajib diisi untuk berkas {}",
                        ext.to_uppercase()
                    )));
                }
            };
            let bytes = decode_cv_base64(&b64)?;
            if bytes.is_empty() {
                return Err(ApiError::bad_request("file CV kosong"));
            }
            if bytes.len() > MAX_CV_BYTES {
                return Err(ApiError::new(413, "file CV melebihi batas 8 MB"));
            }
            extract_from_bytes(&filename, &bytes)
        }
        other => Err(ApiError::bad_request(format!(
            "jenis berkas tidak didukung (.{}) — gunakan .txt, .pdf, atau .docx",
            if other.is_empty() { "?" } else { other }
        ))),
    }
}

async fn extract_multipart(
    state: AppState,
    req: Request,
) -> Result<crate::extract::ExtractOutcome, ApiError> {
    let mut multipart = <Multipart as FromRequest<AppState>>::from_request(req, &state)
        .await
        .map_err(|_| ApiError::bad_request("body permintaan bukan multipart yang valid"))?;
    let mut total: usize = 0;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut file_name: Option<String> = None;
    let mut filename_field: Option<String> = None;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::bad_request("body permintaan bukan multipart yang valid"))?
    {
        let name = field.name().unwrap_or_default().to_owned();
        let field_filename = field.file_name().map(ToOwned::to_owned);
        let is_file = matches!(
            name.as_str(),
            "file" | "cv" | "document" | "cv_file" | "upload"
        ) || field_filename.is_some();
        if name == "filename" {
            let mut text = String::new();
            while let Some(chunk) = field
                .chunk()
                .await
                .map_err(|_| ApiError::bad_request("multipart tidak valid"))?
            {
                total += chunk.len();
                if total > MAX_CV_BODY_BYTES {
                    return Err(ApiError::new(
                        413,
                        format!("ukuran body permintaan melebihi batas {MAX_CV_BODY_BYTES} byte"),
                    ));
                }
                text.push_str(&String::from_utf8_lossy(&chunk));
            }
            filename_field = Some(text.trim().to_owned());
            continue;
        }
        let mut collected: Vec<u8> = Vec::new();
        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|_| ApiError::bad_request("multipart tidak valid"))?
        {
            total += chunk.len();
            if total > MAX_CV_BODY_BYTES {
                return Err(ApiError::new(
                    413,
                    format!("ukuran body permintaan melebihi batas {MAX_CV_BODY_BYTES} byte"),
                ));
            }
            if is_file && file_bytes.is_none() {
                collected.extend_from_slice(&chunk);
            }
        }
        if is_file && file_bytes.is_none() {
            file_name = field_filename.or_else(|| filename_field.clone());
            file_bytes = Some(collected);
        }
    }
    let Some(bytes) = file_bytes else {
        return Err(ApiError::bad_request("berkas CV wajib diisi"));
    };
    let filename = file_name
        .filter(|s| !s.trim().is_empty())
        .or(filename_field)
        .unwrap_or_else(|| "cv.txt".to_owned());
    extract_from_bytes(&filename, &bytes)
}

async fn apply(State(state): State<AppState>, req: Request) -> Result<Response, ApiError> {
    let headers = req.headers().clone();
    let account = current_account(&state, &headers).await?;
    let body = read_json_object(req, crate::models::MAX_BODY_BYTES).await?;

    if !body_nonempty_string(&body, "full_name") {
        return Err(ApiError::bad_request("nama lengkap wajib diisi"));
    }
    if !body_nonempty_string(&body, "email") {
        return Err(ApiError::bad_request("email wajib diisi"));
    }
    if !body_nonempty_string(&body, "job_id") {
        return Err(ApiError::bad_request("job_id wajib diisi"));
    }
    let cv_text_direct = matches!(body.get("cv_text"), Some(Value::String(s)) if !s.is_empty());
    let has_b64_fallback =
        matches!(body.get("cv_base64"), Some(Value::String(s)) if !s.trim().is_empty());
    let cv_ref_raw = trim_string(&body, "cv_ref");
    let cv_ref_owned = if cv_ref_raw.is_empty() {
        trim_string(&body, "cv_text_ref")
    } else {
        cv_ref_raw
    };
    if !cv_text_direct && !has_b64_fallback && cv_ref_owned.is_empty() {
        return Err(ApiError::bad_request("cv_text wajib diisi"));
    }
    if body.get("consent") != Some(&Value::Bool(true)) {
        return Err(ApiError::bad_request("persetujuan wajib diberikan"));
    }
    let gpa_centi = normalize_gpa_centi(&body)?;
    let experience_months = normalize_experience(&body)?;

    let job_id = trim_string(&body, "job_id");
    let Some(job) = state.store.get_job(&job_id).await? else {
        return Err(ApiError::bad_request("lowongan tidak ditemukan"));
    };
    if is_job_expired(&job, &today_utc()) {
        return Err(ApiError::bad_request(
            "lowongan sudah ditutup (masa berlaku berakhir)",
        ));
    }

    let cv_text_resolved: String = if cv_text_direct {
        match body.get("cv_text") {
            Some(Value::String(s)) => truncate_chars(s, MAX_CV_CHARS),
            _ => String::new(),
        }
    } else if has_b64_fallback {
        let b64 = match body.get("cv_base64") {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let bytes = decode_cv_base64(&b64)?;
        if bytes.is_empty() {
            return Err(ApiError::bad_request("file CV kosong"));
        }
        let mut filename = trim_field(&body, "cv_filename", 500);
        if filename.is_empty() {
            filename = trim_string(&body, "filename");
        }
        if filename.is_empty() {
            filename = "cv.pdf".to_owned();
        }
        truncate_chars(&extract_from_bytes(&filename, &bytes)?.text, MAX_CV_CHARS)
    } else {
        // cv_ref: only the owner (or the unclaimed same-email owner-to-be)
        // may reuse a previously stored CV by reference.
        let ref_id = cv_ref_owned.clone();
        if !is_safe_external_id(&ref_id) {
            return Err(ApiError::bad_request("cv_text wajib diisi"));
        }
        let Some(ref_account) = &account else {
            return Err(ApiError::bad_request("cv_text wajib diisi"));
        };
        let owner = state.store.owner_of(&ref_id).await?;
        let allowed = match &owner {
            Some(owner_id) => owner_id == &ref_account.id,
            None => match state.store.get_application(&ref_id).await? {
                Some(app) => normalize_email(&app.email) == ref_account.email,
                None => false,
            },
        };
        if !allowed {
            return Err(ApiError::bad_request("cv_text wajib diisi"));
        }
        match state.cv.get(&ref_id).await.map_err(ApiError::from)? {
            Some(doc) => truncate_chars(&String::from_utf8_lossy(&doc.bytes), MAX_CV_CHARS),
            None => match state.store.get_application(&ref_id).await? {
                Some(app) => truncate_chars(&app.cv_text, MAX_CV_CHARS),
                None => return Err(ApiError::bad_request("cv_text wajib diisi")),
            },
        }
    };
    if cv_text_resolved.trim().is_empty() && cv_text_direct {
        // Node rejects whitespace-only cv_text via isNonEmptyString above;
        // the direct branch already enforced non-empty strings.
        return Err(ApiError::bad_request("cv_text wajib diisi"));
    }

    let mut cv_filename = trim_field(&body, "cv_filename", 500);
    if cv_filename.is_empty() && has_b64_fallback {
        cv_filename = trim_string(&body, "filename");
    }
    let source_raw = trim_field(&body, "source", 500);
    let application = Application {
        external_id: String::new(),
        job_id: job_id.clone(),
        job_title: job_title(&job),
        full_name: trim_field(&body, "full_name", 500),
        email: trim_field(&body, "email", 500),
        phone: trim_field(&body, "phone", 500),
        source: if source_raw.is_empty() {
            "Web Karir".to_owned()
        } else {
            source_raw
        },
        major: trim_field(&body, "major", 500),
        university: trim_field(&body, "university", 500),
        accreditation: trim_field(&body, "accreditation", 500),
        gpa_centi,
        experience_months,
        address: trim_field(&body, "address", 500),
        headline: trim_field(&body, "headline", 500),
        cv_filename: cv_filename.clone(),
        cv_text: cv_text_resolved.clone(),
        consent: true,
        submitted_at: now_iso(),
        psikotes: None,
    };
    let created = state
        .store
        .create_application(application, account.as_ref().map(|a| a.id.clone()))
        .await?;
    state
        .cv
        .put(
            &created.external_id,
            &cv_filename,
            cv_text_resolved.into_bytes(),
        )
        .await
        .map_err(ApiError::from)?;
    Ok(json_response(
        201,
        &json!({
            "id": created.external_id,
            "external_id": created.external_id,
            "account_linked": account.is_some(),
        }),
        &[],
    ))
}

async fn psikotes_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Result<Response, ApiError> {
    let headers = req.headers().clone();
    let Some(account) = current_account(&state, &headers).await? else {
        return Err(ApiError::unauthorized(
            "silakan masuk terlebih dahulu untuk mengerjakan psikotes",
        ));
    };
    let body = read_json_object(req, crate::models::MAX_BODY_BYTES).await?;
    let bucket = trim_string(&body, "dominant_bucket").to_uppercase();
    if !["D", "I", "S", "C"].contains(&bucket.as_str()) {
        return Err(ApiError::bad_request(
            "dominant_bucket harus salah satu dari D, I, S, C",
        ));
    }
    let Some(aptitude_value) = body.get("aptitude_bp").filter(|v| !v.is_null()) else {
        return Err(ApiError::bad_request("aptitude_bp wajib diisi"));
    };
    let aptitude_num = json_number(aptitude_value)
        .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 10000.0)
        .ok_or_else(|| ApiError::bad_request("aptitude_bp harus angka antara 0 dan 10000"))?;
    let aptitude_bp = aptitude_num.round() as i64;

    if !is_safe_external_id(&id) {
        return Err(ApiError::not_found("lamaran tidak ditemukan"));
    }
    let Some(_application) = state.store.get_application(&id).await? else {
        return Err(ApiError::not_found("lamaran tidak ditemukan"));
    };
    match state.store.owner_of(&id).await? {
        Some(owner) if owner != account.id => {
            return Err(ApiError::not_found("lamaran tidak ditemukan"));
        }
        Some(_) => {}
        None => {
            state.store.set_owner(&id, &account.id).await?;
        }
    }
    let psikotes = Psikotes {
        source: "web_simulation".to_owned(),
        dominant_bucket: bucket,
        aptitude_bp,
        passed_standard: aptitude_bp >= 6000,
        external_ref: format!("{id}-psikotes"),
    };
    let saved = state
        .store
        .save_psikotes(&id, psikotes)
        .await?
        .ok_or_else(|| ApiError::not_found("lamaran tidak ditemukan"))?;
    Ok(json_response(
        200,
        &json!({
            "id": id,
            "external_id": id,
            "psikotes": saved.psikotes,
        }),
        &[],
    ))
}

async fn download_cv(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let account = require_account(&state, &headers).await?;
    if !is_safe_external_id(&id) {
        return Err(ApiError::not_found("lamaran tidak ditemukan"));
    }
    let Some(application) = state.store.get_application(&id).await? else {
        return Err(ApiError::not_found("lamaran tidak ditemukan"));
    };
    match state.store.owner_of(&id).await? {
        Some(owner) if owner != account.id => {
            return Err(ApiError::not_found("lamaran tidak ditemukan"));
        }
        Some(_) => {}
        None => {
            if normalize_email(&application.email) != account.email {
                return Err(ApiError::not_found("lamaran tidak ditemukan"));
            }
            state.store.set_owner(&id, &account.id).await?;
        }
    }
    let bytes = match state.cv.get(&id).await.map_err(ApiError::from)? {
        Some(doc) => doc.bytes,
        None => {
            let fallback = application.cv_text.clone().into_bytes();
            let _ = state
                .cv
                .put(&id, &application.cv_filename.clone(), fallback.clone())
                .await;
            fallback
        }
    };
    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{id}-cv.txt\""),
        )
        .body(Body::from(bytes))
        .map_err(|_| ApiError::internal())
}

pub fn export_payload(applications: Vec<Application>) -> Value {
    json!({
        "format": hragents_core::hiring::WEB_APPLICATIONS_FORMAT,
        "exported_at": now_iso(),
        "applications": applications,
    })
}

async fn export_handler(State(state): State<AppState>) -> Result<Response, ApiError> {
    let applications = state.store.list_applications().await?;
    Ok(json_response(
        200,
        &export_payload(applications),
        &[(
            "Content-Disposition".to_owned(),
            "attachment; filename=\"hragents-web-applications.json\"".to_owned(),
        )],
    ))
}

// ---------------------------------------------------------------------------
// Static frontend + SPA fallback
// ---------------------------------------------------------------------------

const SPA_PREFIXES: [&str; 7] = [
    "/jobs/",
    "/login",
    "/register",
    "/profile",
    "/my-applications",
    "/psikotes",
    "/dashboard",
];

fn resolve_frontend_dist(configured: &std::path::Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![configured.to_path_buf()];
    for extra in [
        "frontend/dist",
        "./frontend/dist",
        "career-web/frontend/dist",
        "../frontend/dist",
        "../career-web/frontend/dist",
        "tools/career-web",
        "../tools/career-web",
    ] {
        let path = PathBuf::from(extra);
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    }
    candidates
        .into_iter()
        .find(|dir| dir.join("index.html").is_file())
}

fn mime_for(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "map" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn serve_file(path: &std::path::Path, head_only: bool) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => {
            let len = bytes.len().to_string();
            let body = if head_only {
                Body::empty()
            } else {
                Body::from(bytes)
            };
            axum::response::Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime_for(path))
                .header(header::CONTENT_LENGTH, len)
                .body(body)
                .unwrap_or_else(|_| {
                    axum::response::Response::builder()
                        .status(StatusCode::INTERNAL_SERVER_ERROR)
                        .body(Body::empty())
                        .expect("static response")
                })
        }
        Err(_) => json_response(404, &json!({ "error": "tidak ditemukan" }), &[]),
    }
}

async fn static_fallback(State(state): State<AppState>, req: Request) -> Response {
    let method = req.method().clone();
    if method != axum::http::Method::GET && method != axum::http::Method::HEAD {
        return json_response(404, &json!({ "error": "tidak ditemukan" }), &[]);
    }
    let head_only = method == axum::http::Method::HEAD;
    let path = req.uri().path().to_owned();
    if path.starts_with("/api/") || path == "/api" {
        return json_response(404, &json!({ "error": "tidak ditemukan" }), &[]);
    }
    let Some(dist) = resolve_frontend_dist(&state.config.frontend_dist) else {
        return json_response(404, &json!({ "error": "tidak ditemukan" }), &[]);
    };
    let rel = if path == "/" {
        "index.html".to_owned()
    } else {
        path.trim_start_matches('/').to_owned()
    };
    let rel_path = PathBuf::from(&rel);
    let safe = rel_path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && !rel.is_empty();
    if safe {
        let candidate = dist.join(&rel_path);
        if candidate.is_file() {
            return serve_file(&candidate, head_only);
        }
    }
    let last_segment = path.rsplit('/').next().unwrap_or_default();
    let spa = SPA_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(prefix))
        || !last_segment.contains('.');
    if spa {
        let index = dist.join("index.html");
        if index.is_file() {
            return serve_file(&index, head_only);
        }
    }
    json_response(404, &json!({ "error": "tidak ditemukan" }), &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::LocalAuth;
    use crate::cv_storage::FsStorage;
    use crate::store::JsonStore;
    use axum::body::to_bytes;
    use axum::http::Request as HttpRequest;
    use std::path::PathBuf;
    use tower::ServiceExt as _;

    fn test_state(dir: &std::path::Path) -> AppState {
        let store: Arc<dyn CareerStore> = Arc::new(JsonStore::new(
            dir.to_path_buf(),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("seed/jobs.json"),
        ));
        let auth: Arc<dyn AuthProvider> = Arc::new(LocalAuth::new(store.clone(), 3600));
        let cv: Arc<dyn CvStorage> = Arc::new(FsStorage::new(dir));
        let config = Config {
            frontend_dist: PathBuf::from("tools/career-web"),
            ..Config::default()
        };
        AppState {
            store,
            auth,
            cv,
            config: Arc::new(config),
        }
    }

    async fn call(
        state: AppState,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: Option<String>,
    ) -> (StatusCode, HeaderMap, Value) {
        let mut builder = HttpRequest::builder().method(method).uri(uri);
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        let body = match body {
            Some(text) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(text)
            }
            None => Body::empty(),
        };
        let response = router(state)
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, value)
    }

    fn cookie_of(headers: &HeaderMap) -> String {
        let raw = headers
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        raw.split(';').next().unwrap_or_default().to_owned()
    }

    #[tokio::test]
    async fn http_happy_and_error_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let state = test_state(tmp.path());

        let (status, _, body) = call(state.clone(), "GET", "/api/health", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({ "ok": true }));

        let (status, _, body) = call(state.clone(), "GET", "/api/jobs", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_array().unwrap().len(), 2);

        let (status, _, _) = call(state.clone(), "GET", "/api/jobs/nope", None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _, _) = call(state.clone(), "GET", "/api/me/overview", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, headers, body) = call(
            state.clone(),
            "POST",
            "/api/auth/register",
            None,
            Some(
                json!({
                    "full_name": "Contoh Sintetis",
                    "email": "contoh@example.com",
                    "password": "password-123",
                })
                .to_string(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "body={body}");
        let cookie = cookie_of(&headers);
        assert!(cookie.starts_with("cw_session="), "cookie={cookie}");

        let payload = json!({
            "job_id": "job-seed-001",
            "full_name": "Contoh Sintetis",
            "email": "contoh@example.com",
            "gpa": 3.75,
            "experience_months": 36,
            "cv_filename": "CV-01.txt",
            "cv_text": "Nama: Contoh Sintetis\nEmail: contoh@example.com\n",
            "consent": true,
        });
        let (status, _, body) = call(
            state.clone(),
            "POST",
            "/api/apply",
            Some(&cookie),
            Some(payload.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "body={body}");
        assert_eq!(body["external_id"], "WEB-0001");
        let ext_id = body["external_id"].as_str().unwrap().to_owned();

        // Guest psikotes -> 401, logged-in -> 200, boundary 6000 passes.
        let guest = call(
            state.clone(),
            "POST",
            &format!("/api/apply/{ext_id}/psikotes"),
            None,
            Some(json!({ "dominant_bucket": "D", "aptitude_bp": 8000 }).to_string()),
        )
        .await;
        assert_eq!(guest.0, StatusCode::UNAUTHORIZED);
        let (status, _, body) = call(
            state.clone(),
            "POST",
            &format!("/api/psychotest/{ext_id}"),
            Some(&cookie),
            Some(json!({ "dominant_bucket": "D", "aptitude_bp": 6000 }).to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["psikotes"]["passed_standard"], true);

        let (status, _, body) = call(state.clone(), "GET", "/api/export", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["format"], "hragents-web-applications/1");
        let apps = body["applications"].as_array().unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0]["gpa_centi"], 375);
        assert_eq!(apps[0]["psikotes"]["aptitude_bp"], 6000);
    }

    #[tokio::test]
    async fn http_expired_job_rejected_and_missing_consent() {
        let tmp = tempfile::tempdir().unwrap();
        let expired = json!([{
            "id": "job-expired-001",
            "title": "Expired Role",
            "org_unit": "Operasional",
            "location": "Surabaya",
            "employment_type": "full_time",
            "description": "contoh",
            "expires_on": "2000-01-01",
            "fad": { "min_gpa_centi": 300, "required_majors": ["Informatika"], "min_experience_months": 0, "min_accreditation": "B" }
        }]);
        std::fs::write(
            tmp.path().join("jobs.json"),
            format!("{}\n", serde_json::to_string_pretty(&expired).unwrap()),
        )
        .unwrap();
        let state = test_state(tmp.path());
        let payload = json!({
            "job_id": "job-expired-001",
            "full_name": "Contoh Sintetis",
            "email": "contoh@example.com",
            "cv_text": "isi cv",
            "consent": true,
        });
        let (status, _, body) = call(
            state.clone(),
            "POST",
            "/api/apply",
            None,
            Some(payload.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].as_str().unwrap().contains("ditutup"));

        let no_consent = json!({
            "job_id": "job-expired-001",
            "full_name": "Contoh Sintetis",
            "email": "contoh@example.com",
            "cv_text": "isi cv",
        });
        let (status, _, _) = call(
            state,
            "POST",
            "/api/apply",
            None,
            Some(no_consent.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn http_cv_extract_json_and_multipart() {
        let tmp = tempfile::tempdir().unwrap();
        let state = test_state(tmp.path());
        let cv01 = include_str!("../seed/cvs/CV-01.txt");
        let (status, _, body) = call(
            state.clone(),
            "POST",
            "/api/cv/extract",
            None,
            Some(json!({ "filename": "CV-01.txt", "cv_text": cv01 }).to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["fields"]["full_name"], "Budi Santoso");
        assert_eq!(body["fields"]["gpa"], 3.75);

        // Multipart: build a one-field body by hand.
        let boundary = "----careerWebTestBoundary1234";
        let mut form = Vec::new();
        form.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        form.extend_from_slice(
            b"Content-Disposition: form-data; name=\"file\"; filename=\"CV-01.txt\"\r\nContent-Type: text/plain\r\n\r\n",
        );
        form.extend_from_slice(cv01.as_bytes());
        form.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let request = HttpRequest::builder()
            .method("POST")
            .uri("/api/cv/extract")
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(form))
            .unwrap();
        let response = router(state).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["fields"]["university"], "Universitas Indonesia");
    }
}
