//! Tauri commands for compliance: employee retention, erasure, breach.

use super::{AppState, CmdResult, parse_id, with_service};
use hragents_core::compliance::{
    BreachIncident, BreachSeverity, ErasureRequest, RetentionHold, RetentionPolicy, SubjectType,
};
use hragents_core::ids::{EmployeeId, ErasureRequestId};
use hragents_core::time::BusinessDate;
use tauri::State;

use hragents_ipc::{
    AnonymizeEmployeeInput, ArchiveEmployeeInput, EmployeeArchiveVerification,
    EmployeeRetentionPreview, EmployeeRetentionResult, RetentionDueItem, RetentionPolicyInput,
};

fn parse_subject_type(raw: &str) -> CmdResult<SubjectType> {
    match raw {
        "candidate" => Ok(SubjectType::Candidate),
        "employee" => Ok(SubjectType::Employee),
        other => Err(super::CommandError {
            code: "E_SUBJECT_TYPE".into(),
            message: format!("unknown subject type {other}"),
        }),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn seed_retention_policies(state: State<'_, AppState>) -> CmdResult<Vec<RetentionPolicy>> {
    with_service(&state, |service| service.seed_retention_policies())
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_retention_policies(state: State<'_, AppState>) -> CmdResult<Vec<RetentionPolicy>> {
    with_service(&state, |service| service.list_retention_policies())
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_retention_policy(
    state: State<'_, AppState>,
    input: RetentionPolicyInput,
) -> CmdResult<RetentionPolicy> {
    with_service(&state, |service| service.create_retention_policy(input))
}

#[tauri::command(rename_all = "snake_case")]
pub fn update_retention_policy(
    state: State<'_, AppState>,
    policy_id: String,
    input: RetentionPolicyInput,
) -> CmdResult<RetentionPolicy> {
    with_service(&state, |service| {
        service.update_retention_policy(&policy_id, input)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_retention_hold(
    state: State<'_, AppState>,
    subject_type: String,
    subject_id: String,
    reason: String,
    until: Option<BusinessDate>,
) -> CmdResult<RetentionHold> {
    let subject_type = parse_subject_type(&subject_type)?;
    with_service(&state, |service| {
        service.create_retention_hold(subject_type, &subject_id, &reason, until)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn release_retention_hold(state: State<'_, AppState>, hold_id: String) -> CmdResult<()> {
    with_service(&state, |service| service.release_retention_hold(&hold_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_retention_holds(state: State<'_, AppState>) -> CmdResult<Vec<RetentionHold>> {
    with_service(&state, |service| service.list_retention_holds())
}

#[tauri::command(rename_all = "snake_case")]
pub fn retention_sweep(state: State<'_, AppState>) -> CmdResult<Vec<RetentionDueItem>> {
    // The business date is server-side truth: a renderer-supplied date
    // must never move retention windows (a future date would mark every
    // candidate due for purge).
    let today = hragents_core::time::BusinessDate::today();
    with_service(&state, |service| service.retention_sweep(today))
}

#[tauri::command(rename_all = "snake_case")]
pub fn purge_retention(state: State<'_, AppState>, password: String) -> CmdResult<Vec<String>> {
    let today = hragents_core::time::BusinessDate::today();
    with_service(&state, |service| {
        service.reauth(&password)?;
        service.purge_retention_due(today)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn employee_retention_preview(
    state: State<'_, AppState>,
    employee_id: String,
) -> CmdResult<EmployeeRetentionPreview> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.employee_retention_preview(employee_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn anonymize_employee(
    state: State<'_, AppState>,
    input: AnonymizeEmployeeInput,
) -> CmdResult<EmployeeRetentionResult> {
    with_service(&state, |service| service.anonymize_employee(input))
}

#[tauri::command(rename_all = "snake_case")]
pub fn archive_and_anonymize_employee(
    state: State<'_, AppState>,
    mut input: ArchiveEmployeeInput,
) -> CmdResult<EmployeeRetentionResult> {
    // The archive destination is a native save-dialog choice, consumed
    // single-use like every other export path — never a renderer string.
    let approved = state.take_approved_path(&input.path)?;
    input.path = approved.to_string_lossy().into_owned();
    with_service(&state, |service| {
        service.archive_and_anonymize_employee(input)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn verify_employee_archive(
    state: State<'_, AppState>,
    path: String,
    passphrase: String,
) -> CmdResult<EmployeeArchiveVerification> {
    let approved = state.take_approved_path(&path)?;
    with_service(&state, |service| {
        service.verify_employee_archive(&approved, &passphrase)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn employee_archives(
    state: State<'_, AppState>,
    employee_id: String,
) -> CmdResult<Vec<hragents_core::compliance::EmployeeArchiveRecord>> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| service.employee_archives(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_erasure_request(
    state: State<'_, AppState>,
    subject_type: String,
    subject_id: String,
    reason: String,
) -> CmdResult<ErasureRequest> {
    let subject_type = parse_subject_type(&subject_type)?;
    with_service(&state, |service| {
        service.create_erasure_request(subject_type, &subject_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn approve_erasure(
    state: State<'_, AppState>,
    request_id: String,
) -> CmdResult<ErasureRequest> {
    let request_id: ErasureRequestId = parse_id(&request_id)?;
    with_service(&state, |service| service.approve_erasure(request_id))
}

fn parse_consent_purpose(value: &str) -> CmdResult<hragents_core::compliance::ConsentPurpose> {
    use hragents_core::compliance::ConsentPurpose;
    Ok(match value {
        "recruitment" => ConsentPurpose::Recruitment,
        "employment" => ConsentPurpose::Employment,
        "payroll" => ConsentPurpose::Payroll,
        "background_check" => ConsentPurpose::BackgroundCheck,
        "marketing" => ConsentPurpose::Marketing,
        "interview_ai_processing" => ConsentPurpose::InterviewAiProcessing,
        other => {
            return Err(super::CommandError {
                code: "E_PURPOSE".into(),
                message: format!("unknown consent purpose {other}"),
            });
        }
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn grant_consent(
    state: State<'_, AppState>,
    subject_type: String,
    subject_id: String,
    purpose: String,
    source: String,
) -> CmdResult<hragents_core::compliance::ConsentRecord> {
    let subject_type = parse_subject_type(&subject_type)?;
    let purpose = parse_consent_purpose(&purpose)?;
    with_service(&state, |service| {
        service.grant_consent(subject_type, &subject_id, purpose, &source)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn withdraw_consent(
    state: State<'_, AppState>,
    subject_type: String,
    subject_id: String,
    reason: String,
    purpose: Option<String>,
) -> CmdResult<hragents_core::compliance::ConsentRecord> {
    let subject_type = parse_subject_type(&subject_type)?;
    let purpose = purpose.as_deref().map(parse_consent_purpose).transpose()?;
    with_service(&state, |service| {
        service.withdraw_consent(subject_type, &subject_id, &reason, purpose)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn consent_for(
    state: State<'_, AppState>,
    subject_type: String,
    subject_id: String,
) -> CmdResult<Option<hragents_core::compliance::ConsentRecord>> {
    let subject_type = parse_subject_type(&subject_type)?;
    with_service(&state, |service| {
        service.consent_for(subject_type, &subject_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn reject_erasure(
    state: State<'_, AppState>,
    request_id: String,
    reason: String,
) -> CmdResult<ErasureRequest> {
    let request_id: ErasureRequestId = parse_id(&request_id)?;
    with_service(&state, |service| {
        service.reject_erasure(request_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn execute_erasure(
    state: State<'_, AppState>,
    request_id: String,
) -> CmdResult<ErasureRequest> {
    let request_id: ErasureRequestId = parse_id(&request_id)?;
    with_service(&state, |service| service.execute_erasure(request_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn effect_status(state: State<'_, AppState>) -> CmdResult<hragents_ipc::EffectStatusView> {
    with_service(&state, |service| service.effect_status())
}

#[tauri::command(rename_all = "snake_case")]
pub fn retry_dead_letter_effect(state: State<'_, AppState>, effect_id: String) -> CmdResult<usize> {
    with_service(&state, |service| {
        service.retry_dead_letter_effect(&effect_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_erasure_requests(state: State<'_, AppState>) -> CmdResult<Vec<ErasureRequest>> {
    with_service(&state, |service| service.list_erasure_requests())
}

#[tauri::command(rename_all = "snake_case")]
pub fn erasure_blockers(
    state: State<'_, AppState>,
    subject_id: String,
) -> CmdResult<Vec<RetentionHold>> {
    with_service(&state, |service| service.erasure_blockers(&subject_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn report_breach(
    state: State<'_, AppState>,
    title: String,
    description: String,
    severity: String,
) -> CmdResult<BreachIncident> {
    let severity = match severity.as_str() {
        "low" => BreachSeverity::Low,
        "medium" => BreachSeverity::Medium,
        "high" => BreachSeverity::High,
        "critical" => BreachSeverity::Critical,
        other => {
            return Err(super::CommandError {
                code: "E_SEVERITY".into(),
                message: format!("unknown severity {other}"),
            });
        }
    };
    with_service(&state, |service| {
        service.report_breach(&title, &description, severity)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn contain_breach(
    state: State<'_, AppState>,
    breach_id: String,
    step: String,
) -> CmdResult<BreachIncident> {
    with_service(&state, |service| service.contain_breach(&breach_id, &step))
}

#[tauri::command(rename_all = "snake_case")]
pub fn mark_breach_notified(
    state: State<'_, AppState>,
    breach_id: String,
) -> CmdResult<BreachIncident> {
    with_service(&state, |service| service.mark_breach_notified(&breach_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn close_breach(state: State<'_, AppState>, breach_id: String) -> CmdResult<BreachIncident> {
    with_service(&state, |service| service.close_breach(&breach_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_breaches(state: State<'_, AppState>) -> CmdResult<Vec<BreachIncident>> {
    with_service(&state, |service| service.list_breaches())
}
