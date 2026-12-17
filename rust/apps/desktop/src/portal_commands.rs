//! Tauri commands for the attendance portal, employees' complaints inbox,
//! Resend email and WhatsApp/SMS messaging configuration/outboxes, plus the
//! portal server lifecycle manager (bind on the configured port,
//! LAN-reachable while the desktop app is open and unlocked).

use super::{
    AppState, AppStateInner, CmdResult, CommandError, parse_id, with_service, with_service_blocking,
};
use hragents_core::attendance::AttendancePortalConfig;
use hragents_core::ids::{ComplaintId, EmailId, EmployeeId, MessageId, PunchId};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    ComplaintDetailView, ComplaintReplyInput, ComplaintView, EmailConfigInput, EmailConfigView,
    MessagingConfigInput, MessagingConfigView, PortalCredentialView, PortalPinIssued,
    PortalPunchView,
};
use std::path::Path;
use std::sync::Arc;
use tauri::State;

pub(crate) struct PortalManagerState {
    handle: Option<hragents_ipc::portal::PortalServerHandle>,
    runtime: Arc<hragents_ipc::portal::PortalRuntime>,
    last_error: Option<String>,
    enabled: bool,
    configured_port: u16,
    cert_path: Option<String>,
}

impl PortalManagerState {
    pub(crate) fn new() -> Self {
        Self {
            handle: None,
            runtime: Arc::new(hragents_ipc::portal::PortalRuntime::default()),
            last_error: None,
            enabled: false,
            configured_port: 17_890,
            cert_path: None,
        }
    }

    /// Stop the listener and drop every employee session (lock/sign-out).
    pub(crate) fn stop(&mut self) {
        self.handle = None;
        self.runtime.clear();
        self.last_error = None;
        self.cert_path = None;
    }
}

/// Status of the embedded employee attendance portal for the Settings
/// screen (how to share with employees) and tests.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PortalServerStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub urls: Vec<String>,
    pub tls_cert_path: Option<String>,
    pub error: Option<String>,
}

/// Every non-loopback IPv4 address of this machine (LAN/office Wi-Fi even
/// without an internet default route), private ranges first.
fn local_ipv4s() -> Vec<String> {
    let mut addresses = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for interface in interfaces {
            if let if_addrs::IfAddr::V4(v4) = interface.addr {
                let ip = v4.ip;
                if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
                    continue;
                }
                let text = ip.to_string();
                if !addresses.contains(&text) {
                    addresses.push(text);
                }
            }
        }
    }
    if addresses.is_empty()
        && let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0")
        && socket.connect("8.8.8.8:80").is_ok()
        && let Ok(local) = socket.local_addr()
        && !local.ip().is_loopback()
        && let std::net::IpAddr::V4(v4) = local.ip()
    {
        addresses.push(v4.to_string());
    }
    addresses.sort_by_key(|ip| {
        let private = ip.starts_with("10.")
            || ip.starts_with("192.168.")
            || ip
                .strip_prefix("172.")
                .and_then(|rest| rest.split('.').next())
                .and_then(|octet| octet.parse::<u8>().ok())
                .is_some_and(|octet| (16..=31).contains(&octet));
        (!private, ip.clone())
    });
    addresses
}

struct PortalTlsFiles {
    tls: hragents_ipc::portal::PortalTls,
    cert_path: Option<String>,
}

/// Load the persisted self-signed certificate for the current SAN list, or
/// generate a fresh one and store it in `<data_dir>/portal-tls/`. Operators
/// can replace the PEM files there with a company-CA-issued certificate for
/// that hostname/IP to remove the browser warning.
fn load_or_generate_portal_tls(data_dir: &Path, names: &[String]) -> PortalTlsFiles {
    let dir = data_dir.join("portal-tls");
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    let meta_path = dir.join("meta.json");
    let current_meta = serde_json::to_string(names).unwrap_or_default();
    if cert_path.is_file()
        && key_path.is_file()
        && std::fs::read_to_string(&meta_path).ok().as_deref() == Some(current_meta.as_str())
        && let (Ok(cert_pem), Ok(key_pem)) = (std::fs::read(&cert_path), std::fs::read(&key_path))
    {
        return PortalTlsFiles {
            tls: hragents_ipc::portal::PortalTls { cert_pem, key_pem },
            cert_path: Some(cert_path.display().to_string()),
        };
    }
    match hragents_ipc::portal::generate_self_signed_tls(names) {
        Ok(tls) => {
            let persisted = std::fs::create_dir_all(&dir).is_ok()
                && std::fs::write(&cert_path, &tls.cert_pem).is_ok()
                && std::fs::write(&key_path, &tls.key_pem).is_ok()
                && std::fs::write(&meta_path, &current_meta).is_ok();
            PortalTlsFiles {
                tls,
                cert_path: persisted.then(|| cert_path.display().to_string()),
            }
        }
        Err(error) => PortalTlsFiles {
            tls: hragents_ipc::portal::PortalTls {
                cert_pem: error.into_bytes(),
                key_pem: Vec::new(),
            },
            cert_path: None,
        },
    }
}

impl AppStateInner {
    /// Reconcile the running portal server with the saved config
    /// (`attendance.portal`): start, rebound or stop as needed. When the
    /// database is locked the config cannot be read and the current
    /// binding is left in place (requests answer 503 until unlock).
    pub(crate) fn sync_portal_server(&self) -> PortalServerStatus {
        let config = self.with_service_sync_no_touch(|service| service.attendance_portal_config());
        let mut state = self
            .portal
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Ok(config) = config {
            state.enabled = config.enabled;
            state.configured_port = config.port;
            let desired = config.enabled.then_some(config.port);
            let current = state.handle.as_ref().map(|handle| handle.port);
            if current != desired {
                // Dropping joins the old listener thread so the port is
                // released before rebinding.
                state.handle = None;
                state.runtime.clear();
                state.last_error = None;
                state.cert_path = None;
                if let Some(port) = desired {
                    let addresses = local_ipv4s();
                    let mut names = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
                    names.extend(addresses.iter().cloned());
                    let files = load_or_generate_portal_tls(&self.data_dir, &names);
                    if files.tls.key_pem.is_empty() {
                        state.last_error =
                            Some(String::from_utf8_lossy(&files.tls.cert_pem).into_owned());
                    } else {
                        match hragents_ipc::portal::start_portal_server(
                            Arc::clone(&self.service),
                            Arc::clone(&state.runtime),
                            port,
                            Some(files.tls),
                        ) {
                            Ok(handle) => {
                                state.handle = Some(handle);
                                state.cert_path = files.cert_path;
                            }
                            Err(error) => state.last_error = Some(error),
                        }
                    }
                }
            } else if desired.is_none() {
                state.last_error = None;
                state.cert_path = None;
            }
        }
        let running_port = state.handle.as_ref().map(|handle| handle.port);
        let port = running_port.unwrap_or(state.configured_port);
        let mut urls = Vec::new();
        if let Some(running_port) = running_port {
            for ip in local_ipv4s() {
                urls.push(format!("https://{ip}:{running_port}"));
            }
            urls.push(format!("https://127.0.0.1:{running_port}"));
        }
        PortalServerStatus {
            enabled: state.enabled,
            running: running_port.is_some(),
            port,
            urls,
            tls_cert_path: state.cert_path.clone(),
            error: state.last_error.clone(),
        }
    }

    /// Deliver queued automated/test emails without holding the service
    /// mutex during network I/O: snapshot jobs under the lock, send over
    /// HTTP with the lock released, then reacquire to record outcomes.
    pub(crate) fn drain_email_outbox_once(&self) {
        let jobs = match self.service.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(service) => match service.prepare_email_dispatch(20) {
                    Ok(jobs) => jobs,
                    Err(_) => return,
                },
                None => return,
            },
            Err(_) => return,
        };
        if jobs.is_empty() {
            return;
        }
        let outcomes: Vec<_> = jobs
            .into_iter()
            .map(|job| {
                let outcome = hragents_ipc::deliver_email_job(&job);
                (job, outcome)
            })
            .collect();
        if let Ok(mut guard) = self.service.lock()
            && let Some(service) = guard.as_mut()
        {
            for (job, outcome) in outcomes {
                if let Err(error) = service.apply_email_dispatch(&job, outcome) {
                    hragents_core::logging::warn(
                        "email",
                        &format!("record email dispatch failed: {error}"),
                    );
                }
            }
        }
    }

    /// Deliver queued WhatsApp/SMS rows without holding the service
    /// mutex during network I/O (same snapshot/send/record pattern as the
    /// email drain).
    pub(crate) fn drain_messaging_outbox_once(&self) {
        let jobs = match self.service.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(service) => match service.prepare_messaging_dispatch(20) {
                    Ok(jobs) => jobs,
                    Err(_) => return,
                },
                None => return,
            },
            Err(_) => return,
        };
        if jobs.is_empty() {
            return;
        }
        let outcomes: Vec<_> = jobs
            .into_iter()
            .map(|job| {
                let outcome = hragents_ipc::deliver_messaging_job(&job);
                (job, outcome)
            })
            .collect();
        if let Ok(mut guard) = self.service.lock()
            && let Some(service) = guard.as_mut()
        {
            for (job, outcome) in outcomes {
                if let Err(error) = service.apply_messaging_dispatch(&job, outcome) {
                    hragents_core::logging::warn(
                        "messaging",
                        &format!("record messaging dispatch failed: {error}"),
                    );
                }
            }
        }
    }

    /// Cheap periodic tick: skip when locked or when the service mutex is
    /// busy (a long job), otherwise reconcile.
    pub(crate) fn maybe_sync_portal_server(&self) {
        match self.service.try_lock() {
            Ok(guard) => {
                if guard.is_none() {
                    return;
                }
            }
            Err(_) => return,
        }
        let _ = self.sync_portal_server();
    }
}

fn parse_optional_date(raw: Option<String>) -> CmdResult<Option<BusinessDate>> {
    match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => BusinessDate::parse(value)
            .map(Some)
            .map_err(|error| CommandError {
                code: "E_DATE".into(),
                message: error.to_string(),
            }),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn attendance_portal_config(state: State<'_, AppState>) -> CmdResult<AttendancePortalConfig> {
    with_service(&state, |service| service.attendance_portal_config())
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_attendance_portal_config(
    state: State<'_, AppState>,
    config: AttendancePortalConfig,
) -> CmdResult<AttendancePortalConfig> {
    let saved = with_service(&state, |service| {
        service.save_attendance_portal_config(config)
    })?;
    let _ = state.sync_portal_server();
    Ok(saved)
}

#[tauri::command(rename_all = "snake_case")]
pub fn portal_server_status(state: State<'_, AppState>) -> CmdResult<PortalServerStatus> {
    Ok(state.sync_portal_server())
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_employee_portal_pin(
    state: State<'_, AppState>,
    employee_id: String,
    pin: Option<String>,
) -> CmdResult<PortalPinIssued> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.set_employee_portal_pin(employee_id, pin)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn revoke_employee_portal_credential(
    state: State<'_, AppState>,
    employee_id: String,
) -> CmdResult<()> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.revoke_employee_portal_credential(employee_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn employee_portal_status(state: State<'_, AppState>) -> CmdResult<Vec<PortalCredentialView>> {
    with_service(&state, |service| service.employee_portal_status())
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_portal_punches(
    state: State<'_, AppState>,
    status: Option<String>,
    work_date: Option<String>,
    limit: Option<u32>,
) -> CmdResult<Vec<PortalPunchView>> {
    let work_date = parse_optional_date(work_date)?;
    with_service(&state, |service| {
        service.list_portal_punches(status, work_date, limit)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn approve_portal_punch(
    state: State<'_, AppState>,
    punch_id: String,
    note: Option<String>,
) -> CmdResult<hragents_core::attendance::PortalPunch> {
    let punch_id: PunchId = parse_id(&punch_id)?;
    with_service(&state, |service| {
        service.approve_portal_punch(punch_id, note)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn reject_portal_punch(
    state: State<'_, AppState>,
    punch_id: String,
    reason: String,
) -> CmdResult<hragents_core::attendance::PortalPunch> {
    let punch_id: PunchId = parse_id(&punch_id)?;
    with_service(&state, |service| {
        service.reject_portal_punch(punch_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_complaints(
    state: State<'_, AppState>,
    status: Option<String>,
) -> CmdResult<Vec<ComplaintView>> {
    with_service(&state, |service| service.list_complaints(status))
}

#[tauri::command(rename_all = "snake_case")]
pub fn complaint_detail(
    state: State<'_, AppState>,
    complaint_id: String,
) -> CmdResult<ComplaintDetailView> {
    let complaint_id: ComplaintId = parse_id(&complaint_id)?;
    with_service(&state, |service| service.complaint_detail(complaint_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn reply_complaint(
    state: State<'_, AppState>,
    input: ComplaintReplyInput,
) -> CmdResult<ComplaintDetailView> {
    with_service(&state, |service| service.reply_complaint(input))
}

#[tauri::command(rename_all = "snake_case")]
pub fn email_config(state: State<'_, AppState>) -> CmdResult<EmailConfigView> {
    with_service(&state, |service| service.email_config())
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_email_config(
    state: State<'_, AppState>,
    input: EmailConfigInput,
) -> CmdResult<EmailConfigView> {
    with_service(&state, |service| service.save_email_config(input))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn send_test_email(
    state: State<'_, AppState>,
    to: String,
) -> CmdResult<hragents_core::email::EmailOutboxEntry> {
    with_service_blocking(&state, move |service| service.send_test_email(&to)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn send_candidate_message_email(
    state: State<'_, AppState>,
    message_id: String,
) -> CmdResult<hragents_core::email::EmailOutboxEntry> {
    let message_id: MessageId = parse_id(&message_id)?;
    with_service_blocking(&state, move |service| {
        service.send_candidate_message_email(message_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_email_outbox(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> CmdResult<Vec<hragents_core::email::EmailOutboxEntry>> {
    with_service(&state, |service| service.list_email_outbox(limit))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retry_email_outbox(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<hragents_core::email::EmailOutboxEntry> {
    let id: EmailId = parse_id(&id)?;
    with_service_blocking(&state, move |service| service.retry_email_outbox(id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dispatch_email_outbox(state: State<'_, AppState>) -> CmdResult<usize> {
    with_service_blocking(&state, move |service| service.dispatch_queued_emails(20)).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn messaging_config(state: State<'_, AppState>) -> CmdResult<MessagingConfigView> {
    with_service(&state, |service| service.messaging_config())
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_messaging_config(
    state: State<'_, AppState>,
    input: MessagingConfigInput,
) -> CmdResult<MessagingConfigView> {
    with_service(&state, |service| service.save_messaging_config(input))
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_messaging_outbox(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> CmdResult<Vec<hragents_core::messaging::MessagingOutboxEntry>> {
    with_service(&state, |service| service.list_messaging_outbox(limit))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retry_messaging_outbox(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<hragents_core::messaging::MessagingOutboxEntry> {
    let id: hragents_core::ids::MessagingId = parse_id(&id)?;
    with_service_blocking(&state, move |service| service.retry_messaging_outbox(id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dispatch_messaging_outbox(state: State<'_, AppState>) -> CmdResult<usize> {
    with_service_blocking(&state, move |service| service.dispatch_queued_messaging(20)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn send_candidate_message_messaging(
    state: State<'_, AppState>,
    message_id: String,
    channel: String,
) -> CmdResult<hragents_core::messaging::MessagingOutboxEntry> {
    let message_id: hragents_core::ids::MessageId = parse_id(&message_id)?;
    with_service_blocking(&state, move |service| {
        service.send_candidate_message_messaging(message_id, &channel)
    })
    .await
}
