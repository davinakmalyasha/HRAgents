//! Embedded employee attendance portal (served by the desktop app while
//! the database is open): login with employee number + PIN, geofenced
//! slide-to-punch check-in/check-out with device location, personal
//! attendance history, and complaints with a two-way HR thread.
//!
//! The transport lives here (HTTPS via rustls with a self-signed
//! certificate, 0.0.0.0 on the configured port; plain HTTP is kept as an
//! explicit fallback for loopback tests) so the full server can be
//! integration-tested without Tauri; the desktop shell starts/stops it
//! from `attendance.portal` settings. HTTPS is required for browsers to
//! expose device geolocation on phones, and protects PINs/tokens on the
//! office LAN.

use super::{AppError, AppService};
use hragents_core::attendance::PunchKind;
use hragents_core::complaints::{Complaint, ComplaintCategory, ComplaintMessage};
use hragents_core::ids::{ComplaintId, EmployeeId};
use hragents_core::time::{BusinessDate, UtcInstant};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PORTAL_HTML: &str = include_str!("assets/portal.html");
pub const CANDIDATE_INTERVIEW_HTML: &str = include_str!("assets/candidate_interview.html");
const SESSION_TTL_SECS: u64 = 12 * 3600;
const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_TLS_CONNECTIONS: usize = 64;
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(5);

pub type SharedService = Arc<Mutex<Option<AppService>>>;

/// PEM certificate + private key material for the embedded portal HTTPS
/// server. Generated self-signed per install (or supplied by the operator
/// through the persisted `portal-tls` directory).
#[derive(Debug, Clone)]
pub struct PortalTls {
    pub cert_pem: Vec<u8>,
    pub key_pem: Vec<u8>,
}

/// Generate a self-signed ECDSA P-256 certificate valid for the given DNS
/// names / IP literals (cache them in the caller so phones only have to
/// accept the warning once per install/LAN address).
pub fn generate_self_signed_tls(names: &[String]) -> Result<PortalTls, String> {
    let certified = rcgen::generate_simple_self_signed(names.to_vec())
        .map_err(|error| format!("portal certificate generation: {error}"))?;
    Ok(PortalTls {
        cert_pem: certified.cert.pem().into_bytes(),
        key_pem: certified.key_pair.serialize_pem().into_bytes(),
    })
}

struct PortalSession {
    employee_id: EmployeeId,
    expires_at: Instant,
    /// Credential generation (`created_at`) the token was issued under;
    /// re-validated against the store on every request so a PIN reset
    /// invalidates live tokens immediately.
    credential_epoch: UtcInstant,
}

/// Failed-login window cap per employee-number key. The durable
/// per-credential lockout (5 strikes) is the primary brute-force gate;
/// this in-memory layer additionally blunts repeated guessing against
/// unknown numbers, which would otherwise each burn a dummy Argon2
/// verify under the service lock.
const LOGIN_FAILURE_MAX: usize = 20;
const LOGIN_FAILURE_WINDOW: Duration = Duration::from_secs(60);
const LOGIN_FAILURE_KEYS_MAX: usize = 8192;

/// In-memory bearer-token sessions for the portal (token -> employee).
pub struct PortalRuntime {
    sessions: Mutex<HashMap<String, PortalSession>>,
    login_failures: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Default for PortalRuntime {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            login_failures: Mutex::new(HashMap::new()),
        }
    }
}

impl PortalRuntime {
    fn issue(&self, employee_id: EmployeeId, credential_epoch: UtcInstant) -> String {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes).expect("os randomness");
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        if let Ok(mut sessions) = self.sessions.lock() {
            let now = Instant::now();
            sessions.retain(|_, session| session.expires_at > now);
            sessions.insert(
                token.clone(),
                PortalSession {
                    employee_id,
                    expires_at: now + Duration::from_secs(SESSION_TTL_SECS),
                    credential_epoch,
                },
            );
        }
        token
    }

    fn employee_for(&self, token: &str) -> Option<(EmployeeId, UtcInstant)> {
        let sessions = self.sessions.lock().ok()?;
        let session = sessions.get(token)?;
        (session.expires_at > Instant::now())
            .then_some((session.employee_id, session.credential_epoch))
    }

    fn login_throttled(&self, key: &str) -> bool {
        let Ok(mut failures) = self.login_failures.lock() else {
            return false;
        };
        let now = Instant::now();
        if let Some(cutoff) = now.checked_sub(LOGIN_FAILURE_WINDOW) {
            failures.retain(|_, stamps| {
                stamps.retain(|stamp| *stamp >= cutoff);
                !stamps.is_empty()
            });
        }
        failures
            .get(key)
            .is_some_and(|stamps| stamps.len() >= LOGIN_FAILURE_MAX)
    }

    fn record_login_failure(&self, key: &str) {
        let Ok(mut failures) = self.login_failures.lock() else {
            return;
        };
        if failures.len() >= LOGIN_FAILURE_KEYS_MAX && !failures.contains_key(key) {
            failures.clear();
        }
        failures
            .entry(key.to_owned())
            .or_default()
            .push(Instant::now());
    }

    fn clear_login_failures(&self, key: &str) {
        if let Ok(mut failures) = self.login_failures.lock() {
            failures.remove(key);
        }
    }

    fn revoke(&self, token: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(token);
        }
    }

    /// Drop every live employee session (app lock, sign-out, portal stop).
    pub fn clear(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.clear();
        }
        if let Ok(mut failures) = self.login_failures.lock() {
            failures.clear();
        }
    }
}

/// Simple HTTP response produced by the portal dispatcher.
pub struct PortalResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
}

impl PortalResponse {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body: value.to_string(),
        }
    }

    fn html(body: &str) -> Self {
        Self {
            status: 200,
            content_type: "text/html; charset=utf-8",
            body: body.to_owned(),
        }
    }

    fn error(status: u16, code: &str, message: &str) -> Self {
        Self::json(status, json!({"code": code, "message": message}))
    }

    fn from_app_error(error: &AppError) -> Self {
        let code = error.code().to_owned();
        let (status, message) = match error {
            AppError::Domain(domain) => {
                let status = match domain {
                    hragents_core::error::DomainError::Conflict { code, .. }
                        if *code == "E_INTERVIEW_EXPIRED" =>
                    {
                        410
                    }
                    hragents_core::error::DomainError::Validation { .. } => 422,
                    hragents_core::error::DomainError::Conflict { .. } => 409,
                    hragents_core::error::DomainError::Forbidden => 403,
                    hragents_core::error::DomainError::NotFound { .. } => 404,
                    _ => 400,
                };
                (status, domain.to_string())
            }
            AppError::Unauthenticated => (401, "silakan masuk terlebih dahulu".to_owned()),
            // Never leak store paths/SQL or other internals to portal clients.
            _ => (
                500,
                "terjadi kesalahan pada server portal; coba lagi".to_owned(),
            ),
        };
        Self::error(status, &code, &message)
    }
}

fn security_headers() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; font-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Frame-Options", "DENY"),
        ("Referrer-Policy", "no-referrer"),
        (
            "Permissions-Policy",
            "geolocation=(self), camera=(), microphone=()",
        ),
    ]
}

fn parse_body(body: &[u8]) -> Result<Value, PortalResponse> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice::<Value>(body)
        .map_err(|_| PortalResponse::error(400, "E_PORTAL_BODY", "permintaan tidak valid (JSON)"))
}

fn token_from_auth(auth: Option<&str>) -> Option<String> {
    let value = auth?.trim();
    let token = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
        .unwrap_or(value)
        .trim();
    (!token.is_empty()).then(|| token.to_owned())
}

fn punch_json(punch: &hragents_core::attendance::PortalPunch) -> Value {
    json!({
        "id": punch.id,
        "work_date": punch.work_date,
        "kind": punch.kind.as_str(),
        "at": punch.at,
        "minute": punch.minute,
        "distance_m": punch.distance_m,
        "accuracy_m": punch.accuracy_m,
        "location_name": punch.location_name,
        "radius_m": punch.radius_m,
        "status": punch.status.as_str(),
        "review_note": punch.review_note,
        "reviewed_at": punch.reviewed_at,
        "created_at": punch.created_at,
    })
}

fn complaint_json(complaint: &Complaint) -> Value {
    json!({
        "id": complaint.id,
        "anonymous": complaint.anonymous,
        "category": complaint.category.as_str(),
        "title": complaint.title,
        "body": complaint.body,
        "status": complaint.status.as_str(),
        "created_at": complaint.created_at,
        "updated_at": complaint.updated_at,
    })
}

fn message_json(message: &ComplaintMessage) -> Value {
    json!({
        "id": message.id,
        "complaint_id": message.complaint_id,
        "author": message.author.as_str(),
        "body": message.body,
        "created_at": message.created_at,
    })
}

fn health_response(available: bool) -> PortalResponse {
    PortalResponse::json(
        200,
        json!({"ok": true, "available": available, "portal": "attendance"}),
    )
}

/// Pure request dispatcher, also used directly by integration tests.
#[allow(clippy::too_many_arguments)]
pub fn dispatch_portal(
    service: Option<&mut AppService>,
    runtime: &PortalRuntime,
    method: &str,
    url: &str,
    auth: Option<&str>,
    body: &[u8],
) -> PortalResponse {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let method = method.to_ascii_uppercase();
    if method == "GET" && (path == "/" || path == "/index.html") {
        return PortalResponse::html(PORTAL_HTML);
    }
    if method == "GET" && path == "/candidate-interview" {
        return PortalResponse::html(CANDIDATE_INTERVIEW_HTML);
    }
    if method == "GET" && path == "/api/health" {
        return health_response(service.is_some());
    }
    if body.len() > MAX_BODY_BYTES {
        return PortalResponse::error(413, "E_PORTAL_BODY", "permintaan terlalu besar");
    }
    let Some(service) = service else {
        return PortalResponse::error(
            503,
            "PORTAL_UNAVAILABLE",
            "Portal sementara tidak tersedia (aplikasi HR terkunci atau belum terbuka).",
        );
    };
    let value = match parse_body(body) {
        Ok(value) => value,
        Err(response) => return response,
    };
    // ---- Candidate async interview (bearer invitation token) ----
    if path == "/api/candidate-interview" || path.starts_with("/api/candidate-interview/") {
        let query_token = query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == "token").then(|| percent_decode_form_part(value))
        });
        if method == "GET" && path == "/api/candidate-interview" {
            let Some(token) = query_token else {
                return PortalResponse::error(
                    401,
                    "E_INTERVIEW_TOKEN",
                    "token wawancara tidak ada",
                );
            };
            return match service.portal_candidate_interview(&token) {
                Ok(view) => PortalResponse::json(200, view),
                Err(error) => PortalResponse::from_app_error(&error),
            };
        }
        if method == "POST" {
            // Mutations take the invitation token from the Authorization
            // header only; the query-string form is for the initial GET
            // view (the link the candidate opens).
            let Some(token) = token_from_auth(auth) else {
                return PortalResponse::error(
                    401,
                    "E_INTERVIEW_TOKEN",
                    "token wawancara tidak ada",
                );
            };
            let result = match path {
                "/api/candidate-interview/open" => service.portal_candidate_interview_open(&token),
                "/api/candidate-interview/begin" => {
                    service.portal_candidate_interview_begin(&token)
                }
                "/api/candidate-interview/answers" => {
                    let question_id = value
                        .get("question_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let text = value.get("text").and_then(Value::as_str).unwrap_or("");
                    service.portal_candidate_interview_answer(&token, question_id, text)
                }
                "/api/candidate-interview/submit" => {
                    service.portal_candidate_interview_submit(&token)
                }
                _ => {
                    return PortalResponse::error(
                        404,
                        "E_PORTAL_NOT_FOUND",
                        "endpoint wawancara tidak dikenal",
                    );
                }
            };
            return match result {
                Ok(view) => PortalResponse::json(200, view),
                Err(error) => PortalResponse::from_app_error(&error),
            };
        }
    }
    // ---- Unauthenticated ----
    if method == "POST" && path == "/api/login" {
        let employee_no = value
            .get("employee_no")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let pin = value.get("pin").and_then(Value::as_str).unwrap_or("");
        let throttle_key = employee_no.to_ascii_lowercase();
        if runtime.login_throttled(&throttle_key) {
            return PortalResponse::error(
                429,
                "E_PORTAL_THROTTLED",
                "terlalu banyak percobaan masuk; coba lagi sebentar lagi",
            );
        }
        return match service.portal_login(employee_no, pin) {
            Ok(employee) => {
                runtime.clear_login_failures(&throttle_key);
                let epoch = service
                    .portal_session_epoch(employee.employee_id)
                    .ok()
                    .flatten()
                    .unwrap_or_else(UtcInstant::now);
                let token = runtime.issue(employee.employee_id, epoch);
                PortalResponse::json(
                    200,
                    json!({
                        "token": token,
                        "employee": employee,
                        "expires_in_seconds": SESSION_TTL_SECS,
                        "today": BusinessDate::today().to_string(),
                    }),
                )
            }
            Err(error) => {
                if error.code() == "E_PORTAL_LOGIN" {
                    runtime.record_login_failure(&throttle_key);
                }
                PortalResponse::from_app_error(&error)
            }
        };
    }
    let token = match token_from_auth(auth) {
        Some(token) => token,
        None => {
            return PortalResponse::error(401, "E_PORTAL_AUTH", "silakan masuk terlebih dahulu");
        }
    };
    let (employee_id, epoch_at_issue) = match runtime.employee_for(&token) {
        Some(session) => session,
        None => {
            return PortalResponse::error(
                401,
                "E_PORTAL_AUTH",
                "sesi berakhir; silakan masuk kembali",
            );
        }
    };
    if method == "POST" && path == "/api/logout" {
        runtime.revoke(&token);
        return PortalResponse::json(200, json!({"ok": true}));
    }
    // Credential revocation, PIN reset, employee exit, and portal disable
    // invalidate existing bearer tokens immediately (not after 12 hours):
    // entitlement and the credential generation are re-checked per request.
    match service.portal_session_epoch(employee_id) {
        Ok(Some(current_epoch)) if current_epoch == epoch_at_issue => {}
        Ok(_) => {
            runtime.revoke(&token);
            return PortalResponse::error(
                401,
                "E_PORTAL_AUTH",
                "sesi berakhir; silakan masuk kembali",
            );
        }
        Err(error) => return PortalResponse::from_app_error(&error),
    }
    match (method.as_str(), path) {
        ("GET", "/api/me") => match service.portal_employee(employee_id) {
            Ok(employee) => PortalResponse::json(
                200,
                json!({"employee": employee, "today": BusinessDate::today().to_string()}),
            ),
            Err(error) => PortalResponse::from_app_error(&error),
        },
        ("GET", "/api/attendance") => {
            let days = query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(key, _)| *key == "days")
                .and_then(|(_, value)| value.parse::<u32>().ok())
                .unwrap_or(14);
            match service.portal_attendance(employee_id, days) {
                Ok(punches) => PortalResponse::json(
                    200,
                    json!({
                        "punches": punches.iter().map(punch_json).collect::<Vec<_>>(),
                        "today": BusinessDate::today().to_string(),
                    }),
                ),
                Err(error) => PortalResponse::from_app_error(&error),
            }
        }
        ("POST", "/api/punch") => {
            let Some(kind) = value
                .get("kind")
                .and_then(Value::as_str)
                .and_then(PunchKind::parse)
            else {
                return PortalResponse::error(422, "E_PORTAL_KIND", "jenis absensi tidak dikenal");
            };
            let (Some(latitude), Some(longitude)) = (
                value.get("latitude").and_then(Value::as_f64),
                value.get("longitude").and_then(Value::as_f64),
            ) else {
                return PortalResponse::error(
                    422,
                    "E_PORTAL_GEO",
                    "lokasi perangkat tidak tersedia; izinkan akses lokasi untuk absensi",
                );
            };
            let accuracy_m = value.get("accuracy_m").and_then(Value::as_f64);
            match service.portal_punch(employee_id, kind, latitude, longitude, accuracy_m) {
                Ok(result) => {
                    let mut payload = json!(result);
                    if let Some(map) = payload.as_object_mut()
                        && let Some(punch) = map.get_mut("punch")
                    {
                        *punch = punch_json(&result.punch);
                    }
                    PortalResponse::json(201, payload)
                }
                Err(error) => PortalResponse::from_app_error(&error),
            }
        }
        ("GET", "/api/complaints") => match service.portal_list_complaints(employee_id) {
            Ok(complaints) => PortalResponse::json(
                200,
                json!({
                    "complaints": complaints.iter().map(complaint_json).collect::<Vec<_>>(),
                }),
            ),
            Err(error) => PortalResponse::from_app_error(&error),
        },
        ("POST", "/api/complaints") => {
            let Some(category) = value
                .get("category")
                .and_then(Value::as_str)
                .and_then(ComplaintCategory::parse)
            else {
                return PortalResponse::error(
                    422,
                    "E_COMPLAINT",
                    "kategori pengaduan tidak dikenal",
                );
            };
            let title = value.get("title").and_then(Value::as_str).unwrap_or("");
            let body_text = value.get("body").and_then(Value::as_str).unwrap_or("");
            let anonymous = value
                .get("anonymous")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match service.portal_create_complaint(
                employee_id,
                category,
                title,
                body_text,
                anonymous,
            ) {
                Ok(complaint) => {
                    PortalResponse::json(201, json!({"complaint": complaint_json(&complaint)}))
                }
                Err(error) => PortalResponse::from_app_error(&error),
            }
        }
        (method_now, path_now) => {
            if let Some(rest) = path_now.strip_prefix("/api/complaints/") {
                let (id_part, suffix) = match rest.split_once('/') {
                    Some((id, suffix)) => (id, Some(suffix)),
                    None => (rest, None),
                };
                let Ok(complaint_id) = id_part.parse::<ComplaintId>() else {
                    return PortalResponse::error(404, "E_NOT_FOUND", "pengaduan tidak ditemukan");
                };
                if method_now == "GET" && suffix.is_none() {
                    let complaint = match service.portal_owned_complaint(employee_id, complaint_id)
                    {
                        Ok(complaint) => complaint,
                        Err(error) => return PortalResponse::from_app_error(&error),
                    };
                    return match service.portal_complaint_messages(employee_id, complaint_id) {
                        Ok(messages) => PortalResponse::json(
                            200,
                            json!({
                                "complaint": complaint_json(&complaint),
                                "messages": messages.iter().map(message_json).collect::<Vec<_>>(),
                            }),
                        ),
                        Err(error) => PortalResponse::from_app_error(&error),
                    };
                }
                if method_now == "POST" && suffix == Some("messages") {
                    let body_text = value.get("body").and_then(Value::as_str).unwrap_or("");
                    return match service.portal_add_complaint_message(
                        employee_id,
                        complaint_id,
                        body_text,
                    ) {
                        Ok(message) => {
                            PortalResponse::json(201, json!({"message": message_json(&message)}))
                        }
                        Err(error) => PortalResponse::from_app_error(&error),
                    };
                }
            }
            PortalResponse::error(404, "E_NOT_FOUND", "endpoint tidak ditemukan")
        }
    }
}

/// Running portal server; dropping the handle stops it and waits for the
/// listener to be released (so a restart can rebind the port).
pub struct PortalServerHandle {
    pub port: u16,
    shutdown: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Drop for PortalServerHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Public entry point for provider webhooks (used by the transport and
/// by integration tests): routes `/api/webhooks/*` to the signed handlers.
pub fn dispatch_webhook_request(
    service: &mut AppService,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    content_type: Option<&str>,
    body: &[u8],
) -> Option<PortalResponse> {
    dispatch_webhook(
        service,
        &method.to_ascii_uppercase(),
        path,
        headers,
        content_type,
        body,
    )
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn percent_decode_form_part(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3])
                    .ok()
                    .and_then(|text| u8::from_str_radix(text, 16).ok());
                match hex {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_form_params(body: &[u8]) -> Result<Vec<(String, String)>, PortalResponse> {
    let text = std::str::from_utf8(body)
        .map_err(|_| PortalResponse::error(400, "E_PORTAL_BODY", "permintaan tidak valid"))?;
    let mut params = Vec::new();
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        params.push((
            percent_decode_form_part(key),
            percent_decode_form_part(value),
        ));
    }
    Ok(params)
}

/// Provider webhooks hosted on the same HTTPS boundary as the attendance
/// portal: Twilio status/inbound callbacks (form body, `X-Twilio-Signature`),
/// Meta WhatsApp status webhooks (JSON), and the certified psych-test
/// provider result push (JSON, `X-Psych-Signature`). Every endpoint fails
/// closed on a missing or invalid signature.
fn content_type_is(content_type: Option<&str>, expected: &str) -> bool {
    content_type.is_some_and(|value| {
        value
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case(expected)
    })
}

fn dispatch_webhook(
    service: &mut AppService,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    content_type: Option<&str>,
    body: &[u8],
) -> Option<PortalResponse> {
    if !matches!(
        path,
        "/api/webhooks/twilio" | "/api/webhooks/meta" | "/api/webhooks/psych-provider"
    ) {
        return None;
    }
    if body.len() > MAX_BODY_BYTES {
        return Some(PortalResponse::error(
            413,
            "E_PORTAL_BODY",
            "permintaan terlalu besar",
        ));
    }
    if method != "POST" {
        return Some(PortalResponse::error(
            405,
            "E_WEBHOOK_METHOD",
            "webhook hanya menerima POST",
        ));
    }
    match path {
        "/api/webhooks/twilio" => {
            let is_form = content_type_is(content_type, "application/x-www-form-urlencoded");
            if !is_form {
                return Some(PortalResponse::error(
                    415,
                    "E_PORTAL_BODY",
                    "permintaan harus berformat form-urlencoded",
                ));
            }
            let Some(signature) = header_value(headers, "x-twilio-signature") else {
                return Some(PortalResponse::error(
                    401,
                    "E_WEBHOOK_SIGNATURE",
                    "missing X-Twilio-Signature",
                ));
            };
            let params = match parse_form_params(body) {
                Ok(params) => params,
                Err(response) => return Some(response),
            };
            let host = header_value(headers, "host");
            match service.handle_twilio_webhook(host, &params, signature) {
                Ok(value) => Some(PortalResponse::json(200, value)),
                Err(error) if error.code() == "E_WEBHOOK_SIGNATURE" => Some(PortalResponse::error(
                    401,
                    "E_WEBHOOK_SIGNATURE",
                    "webhook signature verification failed",
                )),
                Err(error) => Some(PortalResponse::from_app_error(&error)),
            }
        }
        "/api/webhooks/meta" => {
            if !content_type_is(content_type, "application/json") {
                return Some(PortalResponse::error(
                    415,
                    "E_PORTAL_BODY",
                    "permintaan harus berformat application/json",
                ));
            }
            let value: Value = match serde_json::from_slice(body) {
                Ok(value) => value,
                Err(_) => {
                    return Some(PortalResponse::error(
                        400,
                        "E_PORTAL_BODY",
                        "permintaan tidak valid (JSON)",
                    ));
                }
            };
            match service.apply_meta_webhook_counted(&value) {
                Ok((updated, skipped)) => Some(PortalResponse::json(
                    200,
                    json!({"ok": true, "updated": updated.len(), "skipped": skipped}),
                )),
                Err(error) => Some(PortalResponse::from_app_error(&error)),
            }
        }
        "/api/webhooks/psych-provider" => {
            if !content_type_is(content_type, "application/json") {
                return Some(PortalResponse::error(
                    415,
                    "E_PORTAL_BODY",
                    "permintaan harus berformat application/json",
                ));
            }
            let Some(signature) = header_value(headers, "x-psych-signature") else {
                return Some(PortalResponse::error(
                    401,
                    "E_WEBHOOK_SIGNATURE",
                    "missing X-Psych-Signature",
                ));
            };
            let payload = match std::str::from_utf8(body) {
                Ok(text) => text,
                Err(_) => {
                    return Some(PortalResponse::error(
                        400,
                        "E_PORTAL_BODY",
                        "permintaan tidak valid",
                    ));
                }
            };
            match service.apply_psych_provider_webhook(payload, signature) {
                Ok(assessment) => Some(PortalResponse::json(
                    200,
                    json!({
                        "ok": true,
                        "assessment_id": assessment.id,
                        "application_id": assessment.application_id,
                        "passed_standard": assessment.passed_standard,
                    }),
                )),
                Err(error)
                    if matches!(
                        error.code(),
                        "E_PSYCH_PROVIDER_SIGNATURE" | "E_WEBHOOK_SIGNATURE"
                    ) =>
                {
                    Some(PortalResponse::error(
                        401,
                        error.code(),
                        "webhook signature verification failed",
                    ))
                }
                Err(error) => Some(PortalResponse::from_app_error(&error)),
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn process_request(
    service: &SharedService,
    runtime: &PortalRuntime,
    method: &str,
    url: &str,
    auth: Option<&str>,
    headers: &[(String, String)],
    content_type: Option<&str>,
    body_len: usize,
    body: &[u8],
) -> PortalResponse {
    let (path, _) = url.split_once('?').unwrap_or((url, ""));
    let method_upper = method.to_ascii_uppercase();
    if method_upper == "GET" && (path == "/" || path == "/index.html") {
        return PortalResponse::html(PORTAL_HTML);
    }
    if method_upper == "GET" && path == "/candidate-interview" {
        return PortalResponse::html(CANDIDATE_INTERVIEW_HTML);
    }
    if method_upper == "GET" && path == "/api/health" {
        // Health answers without waiting on a busy service mutex: a busy
        // mutex means the unlocked service exists.
        let available = match service.try_lock() {
            Ok(guard) => guard.is_some(),
            Err(_) => true,
        };
        return health_response(available);
    }
    if body_len > MAX_BODY_BYTES {
        return PortalResponse::error(413, "E_PORTAL_BODY", "permintaan terlalu besar");
    }
    if method_upper == "POST" && path.starts_with("/api/webhooks/") {
        let mut guard = match service.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return PortalResponse::error(
                    503,
                    "PORTAL_UNAVAILABLE",
                    "Portal sementara tidak tersedia.",
                );
            }
        };
        let Some(app) = guard.as_mut() else {
            return PortalResponse::error(
                503,
                "PORTAL_UNAVAILABLE",
                "Portal sementara tidak tersedia.",
            );
        };
        return dispatch_webhook(app, &method_upper, path, headers, content_type, body)
            .unwrap_or_else(|| {
                PortalResponse::error(404, "E_WEBHOOK_UNKNOWN", "unknown webhook endpoint")
            });
    }
    if method_upper == "POST" {
        let json_type = content_type.is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        });
        if !json_type {
            return PortalResponse::error(
                415,
                "E_PORTAL_BODY",
                "permintaan harus berformat application/json",
            );
        }
    }
    let mut guard = match service.lock() {
        Ok(guard) => guard,
        Err(_) => {
            return PortalResponse::error(
                503,
                "PORTAL_UNAVAILABLE",
                "Portal sementara tidak tersedia.",
            );
        }
    };
    dispatch_portal(guard.as_mut(), runtime, method, url, auth, body)
}

/// Start the portal server on `0.0.0.0:<port>` (LAN-reachable while the
/// HR app is open and unlocked). With [`PortalTls`] the socket speaks
/// HTTPS (required for mobile browser geolocation); `None` keeps the
/// plain-HTTP transport bound to loopback only, for local tests — PINs
/// and tokens must never cross the LAN in cleartext.
pub fn start_portal_server(
    service: SharedService,
    runtime: Arc<PortalRuntime>,
    port: u16,
    tls: Option<PortalTls>,
) -> Result<PortalServerHandle, String> {
    if let Some(tls) = tls {
        return start_https_server(service, runtime, port, tls);
    }
    let server = tiny_http::Server::http(("127.0.0.1", port))
        .map_err(|error| format!("portal bind 127.0.0.1:{port}: {error}"))?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_flag = Arc::clone(&shutdown);
    let join = std::thread::Builder::new()
        .name(format!("hragents-portal-{port}"))
        .spawn(move || {
            while !shutdown_flag.load(Ordering::Relaxed) {
                match server.recv_timeout(Duration::from_millis(250)) {
                    Ok(Some(request)) => handle_request(request, &service, &runtime),
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        })
        .map_err(|error| format!("portal thread: {error}"))?;
    Ok(PortalServerHandle {
        port,
        shutdown,
        join: Some(join),
    })
}

fn handle_request(
    mut request: tiny_http::Request,
    service: &SharedService,
    runtime: &PortalRuntime,
) {
    let method = request.method().as_str().to_owned();
    let url = request.url().to_owned();
    let mut auth = None;
    let mut content_type = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    for header in request.headers() {
        let name = header.field.as_str().as_str().to_ascii_lowercase();
        let value = header.value.as_str().to_owned();
        headers.push((name.clone(), value.clone()));
        if name == "authorization" {
            auth = Some(value);
        } else if name == "content-type" {
            content_type = Some(value);
        }
    }
    let mut body = Vec::new();
    let read_result = request
        .as_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut body);
    let response = if read_result.is_err() {
        PortalResponse::error(400, "E_PORTAL_BODY", "permintaan tidak terbaca")
    } else {
        process_request(
            service,
            runtime,
            &method,
            &url,
            auth.as_deref(),
            &headers,
            content_type.as_deref(),
            body.len(),
            &body,
        )
    };
    let _ = respond(request, response);
}

fn respond(request: tiny_http::Request, response: PortalResponse) -> std::io::Result<()> {
    let header_content = tiny_http::Header::from_bytes("Content-Type", response.content_type)
        .expect("static header");
    let header_cache =
        tiny_http::Header::from_bytes("Cache-Control", "no-store").expect("static header");
    let header_conn = tiny_http::Header::from_bytes("Connection", "close").expect("static header");
    let status = tiny_http::StatusCode(response.status);
    let mut http_response = tiny_http::Response::from_string(response.body)
        .with_status_code(status)
        .with_header(header_content)
        .with_header(header_cache)
        .with_header(header_conn);
    for (name, value) in security_headers() {
        if let Ok(header) = tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()) {
            http_response = http_response.with_header(header);
        }
    }
    request.respond(http_response)
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn write_http_response(
    stream: &mut (impl Write + Read),
    response: PortalResponse,
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        response.status,
        status_reason(response.status),
        response.content_type,
        response.body.len()
    );
    for (name, value) in security_headers() {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(response.body.as_bytes())?;
    stream.flush()
}

fn start_https_server(
    service: SharedService,
    runtime: Arc<PortalRuntime>,
    port: u16,
    tls: PortalTls,
) -> Result<PortalServerHandle, String> {
    let mut cert_reader = std::io::Cursor::new(tls.cert_pem.as_slice());
    let certs = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("portal certificate: {error}"))?;
    if certs.is_empty() {
        return Err("portal certificate contains no certificates".to_owned());
    }
    let mut key_reader = std::io::Cursor::new(tls.key_pem.as_slice());
    let key = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|error| format!("portal private key: {error}"))?
        .ok_or_else(|| "portal private key is missing".to_owned())?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| format!("portal TLS versions: {error}"))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|error| format!("portal TLS certificate/key: {error}"))?;
    let config = Arc::new(config);
    let listener = TcpListener::bind(("0.0.0.0", port))
        .map_err(|error| format!("portal bind 0.0.0.0:{port}: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("portal listener: {error}"))?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_flag = Arc::clone(&shutdown);
    let active = Arc::new(AtomicUsize::new(0));
    let join = std::thread::Builder::new()
        .name(format!("hragents-portal-tls-{port}"))
        .spawn(move || {
            while !shutdown_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        if active.load(Ordering::Relaxed) >= MAX_TLS_CONNECTIONS {
                            drop(stream);
                            continue;
                        }
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(HEADER_READ_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(HEADER_READ_TIMEOUT));
                        let _ = stream.set_nodelay(true);
                        active.fetch_add(1, Ordering::Relaxed);
                        let service = Arc::clone(&service);
                        let runtime = Arc::clone(&runtime);
                        let config = Arc::clone(&config);
                        let connection_active = Arc::clone(&active);
                        if std::thread::Builder::new()
                            .name("hragents-portal-conn".to_owned())
                            .spawn(move || {
                                handle_tls_connection(stream, config, &service, &runtime);
                                connection_active.fetch_sub(1, Ordering::Relaxed);
                            })
                            .is_err()
                        {
                            active.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        })
        .map_err(|error| format!("portal thread: {error}"))?;
    Ok(PortalServerHandle {
        port,
        shutdown,
        join: Some(join),
    })
}

fn handle_tls_connection(
    tcp: TcpStream,
    config: Arc<rustls::ServerConfig>,
    service: &SharedService,
    runtime: &PortalRuntime,
) {
    let Ok(connection) = rustls::ServerConnection::new(config) else {
        return;
    };
    let mut stream = rustls::StreamOwned::new(connection, tcp);
    // Read the request head (bounded) up to the blank line.
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let mut header_end = None;
    while header_end.is_none() {
        if buffer.len() > MAX_HEADER_BYTES {
            let _ = write_http_response(
                &mut stream,
                PortalResponse::error(431, "E_PORTAL_BODY", "header permintaan terlalu besar"),
            );
            return;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    header_end = Some(index);
                }
            }
            Err(_) => return,
        }
    }
    let Some(header_end) = header_end else {
        return;
    };
    let head_text = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head_text.split("\r\n");
    let Some(request_line) = lines.next() else {
        return;
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target), Some(_version)) = (parts.next(), parts.next(), parts.next())
    else {
        let _ = write_http_response(
            &mut stream,
            PortalResponse::error(400, "E_PORTAL_BODY", "permintaan tidak valid"),
        );
        return;
    };
    if !target.starts_with('/') {
        let _ = write_http_response(
            &mut stream,
            PortalResponse::error(400, "E_PORTAL_BODY", "permintaan tidak valid"),
        );
        return;
    }
    let mut auth = None;
    let mut content_type = None;
    let mut content_length: Option<usize> = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_owned();
        headers.push((name.clone(), value.clone()));
        match name.as_str() {
            "authorization" => auth = Some(value.clone()),
            "content-type" => content_type = Some(value.clone()),
            "content-length" => content_length = value.parse::<usize>().ok(),
            _ => {}
        }
    }
    let declared_length = content_length.unwrap_or(0);
    if declared_length > MAX_BODY_BYTES {
        let _ = write_http_response(
            &mut stream,
            PortalResponse::error(413, "E_PORTAL_BODY", "permintaan terlalu besar"),
        );
        return;
    }
    let mut body = vec![0u8; declared_length];
    let body_start = header_end + 4;
    let already = buffer.len().saturating_sub(body_start);
    let copy_len = already.min(declared_length);
    if copy_len > 0 {
        body[..copy_len].copy_from_slice(&buffer[body_start..body_start + copy_len]);
    }
    if copy_len < declared_length && stream.read_exact(&mut body[copy_len..]).is_err() {
        return;
    }
    let response = process_request(
        service,
        runtime,
        method,
        target,
        auth.as_deref(),
        &headers,
        content_type.as_deref(),
        declared_length,
        &body,
    );
    let _ = write_http_response(&mut stream, response);
}
