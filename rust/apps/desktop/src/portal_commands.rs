//! Tauri commands for the attendance portal, employees' complaints inbox,
//! and the Resend email configuration/outbox, plus the portal server
//! lifecycle manager (bind on the configured port, LAN-reachable while
//! the desktop app is open and unlocked).

use super::{
    AppState, AppStateInner, CmdResult, CommandError, parse_id, with_service, with_service_blocking,
};
use hragents_core::attendance::AttendancePortalConfig;
use hragents_core::ids::{ComplaintId, EmailId, EmployeeId, MessageId, PunchId};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    ComplaintDetailView, ComplaintReplyInput, ComplaintView, EmailConfigInput, EmailConfigView,
    PortalCredentialView, PortalPinIssued, PortalPunchView,
};
use std::sync::Arc;
use tauri::State;

pub(crate) struct PortalManagerState {
    handle: Option<hragents_ipc::portal::PortalServerHandle>,
    runtime: Arc<hragents_ipc::portal::PortalRuntime>,
    last_error: Option<String>,
    enabled: bool,
    configured_port: u16,
}

impl PortalManagerState {
    pub(crate) fn new() -> Self {
        Self {
            handle: None,
            runtime: Arc::new(hragents_ipc::portal::PortalRuntime::default()),
            last_error: None,
            enabled: false,
            configured_port: 17_890,
        }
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
    pub error: Option<String>,
}

fn local_ipv4() -> Option<String> {
    // UDP connect() sends no packets; it only asks the OS which source
    // address would route to the internet (the LAN address).
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    socket
        .local_addr()
        .ok()
        .map(|address| address.ip().to_string())
        .filter(|ip| ip != "0.0.0.0")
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
                state.last_error = None;
                if let Some(port) = desired {
                    match hragents_ipc::portal::start_portal_server(
                        Arc::clone(&self.service),
                        Arc::clone(&state.runtime),
                        port,
                    ) {
                        Ok(handle) => state.handle = Some(handle),
                        Err(error) => state.last_error = Some(error),
                    }
                }
            }
        }
        let running_port = state.handle.as_ref().map(|handle| handle.port);
        let port = running_port.unwrap_or(state.configured_port);
        let mut urls = Vec::new();
        if let Some(running_port) = running_port {
            if let Some(ip) = local_ipv4() {
                urls.push(format!("http://{ip}:{running_port}"));
            }
            urls.push(format!("http://127.0.0.1:{running_port}"));
        }
        PortalServerStatus {
            enabled: state.enabled,
            running: running_port.is_some(),
            port,
            urls,
            error: state.last_error.clone(),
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
