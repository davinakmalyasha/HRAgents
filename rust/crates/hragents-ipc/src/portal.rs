//! Embedded employee attendance portal (served by the desktop app while
//! the database is open): login with employee number + PIN, geofenced
//! slide-to-punch check-in/check-out with device location, personal
//! attendance history, and complaints with a two-way HR thread.
//!
//! The HTTP transport lives here (tiny_http, 0.0.0.0 on the configured
//! port) so the full server can be integration-tested without Tauri; the
//! desktop shell only starts/stops it from `attendance.portal` settings.

use super::{AppError, AppService};
use hragents_core::attendance::PunchKind;
use hragents_core::complaints::ComplaintCategory;
use hragents_core::ids::{ComplaintId, EmployeeId};
use hragents_core::time::BusinessDate;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PORTAL_HTML: &str = include_str!("assets/portal.html");
const SESSION_TTL_SECS: u64 = 12 * 3600;
const MAX_BODY_BYTES: usize = 64 * 1024;

pub type SharedService = Arc<Mutex<Option<AppService>>>;

struct PortalSession {
    employee_id: EmployeeId,
    expires_at: Instant,
}

/// In-memory bearer-token sessions for the portal (token -> employee).
pub struct PortalRuntime {
    sessions: Mutex<HashMap<String, PortalSession>>,
}

impl Default for PortalRuntime {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

impl PortalRuntime {
    fn issue(&self, employee_id: EmployeeId) -> String {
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
                },
            );
        }
        token
    }

    fn employee_for(&self, token: &str) -> Option<EmployeeId> {
        let sessions = self.sessions.lock().ok()?;
        let session = sessions.get(token)?;
        (session.expires_at > Instant::now()).then_some(session.employee_id)
    }

    fn revoke(&self, token: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(token);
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
        let message = match error {
            AppError::Domain(domain) => domain.to_string(),
            other => other.to_string(),
        };
        let status = match error {
            AppError::Domain(domain) => match domain {
                hragents_core::error::DomainError::Validation { .. } => 422,
                hragents_core::error::DomainError::Conflict { .. } => 409,
                hragents_core::error::DomainError::Forbidden => 403,
                hragents_core::error::DomainError::NotFound { .. } => 404,
                _ => 400,
            },
            AppError::Unauthenticated => 401,
            _ => 500,
        };
        Self::error(status, &code, &message)
    }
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
    if method == "GET" && path == "/api/health" {
        return PortalResponse::json(200, json!({"ok": true, "portal": "attendance"}));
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
    // ---- Unauthenticated ----
    if method == "POST" && path == "/api/login" {
        let employee_no = value
            .get("employee_no")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let pin = value.get("pin").and_then(Value::as_str).unwrap_or("");
        return match service.portal_login(employee_no, pin) {
            Ok(employee) => {
                let token = runtime.issue(employee.employee_id);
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
            Err(error) => PortalResponse::from_app_error(&error),
        };
    }
    let token = match token_from_auth(auth) {
        Some(token) => token,
        None => {
            return PortalResponse::error(401, "E_PORTAL_AUTH", "silakan masuk terlebih dahulu");
        }
    };
    let employee_id = match runtime.employee_for(&token) {
        Some(employee_id) => employee_id,
        None => {
            return PortalResponse::error(
                401,
                "E_PORTAL_AUTH",
                "sesi berakhir; silakan masuk kembali",
            );
        }
    };
    match (method.as_str(), path) {
        ("POST", "/api/logout") => {
            runtime.revoke(&token);
            PortalResponse::json(200, json!({"ok": true}))
        }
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
                Ok(punches) => PortalResponse::json(200, json!({"punches": punches})),
                Err(error) => PortalResponse::from_app_error(&error),
            }
        }
        ("POST", "/api/punch") => {
            let Some(kind) = value
                .get("kind")
                .and_then(Value::as_str)
                .and_then(PunchKind::parse)
            else {
                return PortalResponse::error(422, "E_PORTAL_GEO", "jenis absensi tidak dikenal");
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
                Ok(result) => PortalResponse::json(201, json!(result)),
                Err(error) => PortalResponse::from_app_error(&error),
            }
        }
        ("GET", "/api/complaints") => match service.portal_list_complaints(employee_id) {
            Ok(complaints) => PortalResponse::json(200, json!({"complaints": complaints})),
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
                Ok(complaint) => PortalResponse::json(201, json!({"complaint": complaint})),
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
                    let list = match service.portal_list_complaints(employee_id) {
                        Ok(list) => list,
                        Err(error) => return PortalResponse::from_app_error(&error),
                    };
                    let Some(complaint) = list.into_iter().find(|item| item.id == complaint_id)
                    else {
                        return PortalResponse::error(
                            404,
                            "E_NOT_FOUND",
                            "pengaduan tidak ditemukan",
                        );
                    };
                    return match service.portal_complaint_messages(employee_id, complaint_id) {
                        Ok(messages) => PortalResponse::json(
                            200,
                            json!({"complaint": complaint, "messages": messages}),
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
                        Ok(message) => PortalResponse::json(201, json!({"message": message})),
                        Err(error) => PortalResponse::from_app_error(&error),
                    };
                }
            }
            PortalResponse::error(404, "E_NOT_FOUND", "endpoint tidak ditemukan")
        }
    }
}

/// Running portal HTTP server; dropping the handle stops it and waits
/// for the listener to be released (so a restart can rebind the port).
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

/// Start the portal HTTP server on `0.0.0.0:<port>` (LAN-reachable while
/// the HR app is open and unlocked).
pub fn start_portal_server(
    service: SharedService,
    runtime: Arc<PortalRuntime>,
    port: u16,
) -> Result<PortalServerHandle, String> {
    let server = tiny_http::Server::http(("0.0.0.0", port))
        .map_err(|error| format!("portal bind 0.0.0.0:{port}: {error}"))?;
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
    let auth = request
        .headers()
        .iter()
        .find(|header| {
            header
                .field
                .as_str()
                .as_str()
                .eq_ignore_ascii_case("authorization")
        })
        .map(|header| header.value.as_str().to_owned());
    let mut body = Vec::new();
    let read_result = request
        .as_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut body);
    let response = if read_result.is_err() {
        PortalResponse::error(400, "E_PORTAL_BODY", "permintaan tidak terbaca")
    } else if body.len() > MAX_BODY_BYTES {
        PortalResponse::error(413, "E_PORTAL_BODY", "permintaan terlalu besar")
    } else {
        let mut guard = match service.lock() {
            Ok(guard) => guard,
            Err(_) => {
                let response = PortalResponse::error(
                    503,
                    "PORTAL_UNAVAILABLE",
                    "Portal sementara tidak tersedia.",
                );
                let _ = respond(request, response);
                return;
            }
        };
        dispatch_portal(
            guard.as_mut(),
            runtime,
            &method,
            &url,
            auth.as_deref(),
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
    let http_response = tiny_http::Response::from_string(response.body)
        .with_status_code(status)
        .with_header(header_content)
        .with_header(header_cache)
        .with_header(header_conn);
    request.respond(http_response)
}
