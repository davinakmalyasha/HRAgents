//! Application services and DTOs shared by the Tauri command layer and the
//! local CLI. Tauri commands are thin wrappers over these methods, so the same
//! behaviour is testable without a webview.

use hragents_agents::{ExtractionRequest, Extractor, KeywordExtractor};
use hragents_core::Role;
use hragents_core::approvals::ApprovalRequest;
use hragents_core::audit::{AuditActor, AuditEntry};

/// One filtered page of the audit viewer (newest first) with the
/// filtered total for pager disclosure.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditPageView {
    pub entries: Vec<AuditEntry>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}
use hragents_core::auth::{AuthService, Operator, Session, SessionPolicy};
use hragents_core::compensation::Compensation;
use hragents_core::compliance::{ConsentPurpose, ConsentRecord, SubjectType};
use hragents_core::error::DomainError;
use hragents_core::hiring::{
    Application, ApplicationStage, Candidate, ConsentStatus, Evaluation, Evidence, Job, JobStatus,
    PolicyOutcome, Rubric, RunScores, dck_completeness, evaluate_policy,
};
use hragents_core::ids::*;
use hragents_core::leave::{LeaveBalance, LeaveRequest, LeaveStatus, LeaveType};
use hragents_core::loans::EmployeeLoan;
use hragents_core::money::Money;
use hragents_core::notifications::Notification;
use hragents_core::password::hash_password;
use hragents_core::payroll::{
    AdjustmentChainLink, AnnualTaxReconciliation, PayrollInput, PayrollKind, PayrollLine,
    PayrollOperatorInput, PayrollRun, RateEntry, RateTable, RateTableKind, effective_baseline_line,
    suggested_severance, validate_adjustment_chain,
};
use hragents_core::people::{
    Contract, ContractKind, ContractStatus, Document, DocumentOwnerType, DocumentStatus, Employee,
    OnboardingPlan, OnboardingStep,
};
use hragents_core::policy::PolicyDocument;
use hragents_core::statutory::{
    ReviewScope, ReviewSubjectKind, StatutoryReview, StatutoryReviewStatus,
};
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_store::{Store, StoreError, StoreTx, document_crypto};

pub mod agent_helpers;
pub mod agent_loop;
mod attendance_reports;
pub mod backup_set;
mod batch_stream;
pub mod candidate_interview;
mod candidate_interview_services;
mod complaints_services;
mod compliance_services;
pub mod document_replace;
mod email_services;
mod employee_retention;
mod growth_services;
mod hiring_services;
pub mod import;
pub mod interview_services;
mod messaging_services;
mod offer_letter;
pub mod portal;
mod portal_services;
mod psych_services;
pub mod scheduler;

pub use candidate_interview_services::{
    CandidateInterviewAnswerView, CandidateInterviewInput, CandidateInterviewInviteView,
    CandidateInterviewView, CandidateQuestionInput,
};
pub use complaints_services::{ComplaintDetailView, ComplaintReplyInput, ComplaintView};
pub use compliance_services::{DeadLetterEffectView, EffectStatusView};
pub use compliance_services::{RetentionDueItem, RetentionPolicyInput};
pub use email_services::{EmailConfigInput, EmailConfigView, EmailDispatchJob, deliver_email_job};
pub use employee_retention::{
    AnonymizeEmployeeInput, ArchiveEmployeeInput, EmployeeArchiveVerification,
    EmployeeRetentionPreview, EmployeeRetentionResult,
};
pub use hiring_services::{
    CandidatePacketExport, FinalReviewInput, JobBoardExportInput, JobBoardExportView,
    JobRequisitionInput, PsychProviderResultInput, RecommendationView, RecordAssessmentInput,
    SaveMessageTemplateInput, WebApplicationImportFile, WebApplicationInput, WebImportOutcome,
};
pub use hragents_store::PayrollRunSummary;
pub use interview_services::InterviewView;
pub use messaging_services::{
    MessagingConfigInput, MessagingConfigView, MessagingDispatchJob, MessagingTransportConfig,
    deliver_messaging_job,
};
pub use portal_services::{
    PortalCredentialView, PortalEmployeeView, PortalPinIssued, PortalPunchResult, PortalPunchView,
};
pub use psych_services::{PsychProviderConfig, PsychProviderConfigInput, PsychProviderConfigView};
use rust_xlsxwriter::{Format, Workbook};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{message}")]
    Setup { code: &'static str, message: String },
    #[error("not authenticated")]
    Unauthenticated,
    #[error("export failed: {0}")]
    Export(String),
    #[error("{0}")]
    Money(#[from] hragents_core::money::MoneyError),
    #[error("agent failed: {0}")]
    Agent(String),
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Domain(error) => error.code(),
            Self::Store(_) => "E_STORE",
            Self::Setup { code, .. } => code,
            Self::Unauthenticated => "E_UNAUTHENTICATED",
            Self::Export(_) => "E_EXPORT",
            Self::Money(_) => "E_MONEY",
            Self::Agent(_) => "E_AGENT",
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Bounded page returned by list commands so a 10k-headcount directory
/// never has to hydrate in a single response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionView {
    pub operator_id: String,
    pub display_name: String,
    pub role: Role,
    pub started_at: UtcInstant,
    pub last_activity_at: UtcInstant,
    pub locked: bool,
    pub reauth_fresh: bool,
}

impl SessionView {
    pub fn from_session(session: &Session, policy: SessionPolicy, now: UtcInstant) -> Self {
        Self {
            operator_id: session.operator_id.to_string(),
            display_name: session.operator_name.clone(),
            role: session.role,
            started_at: session.started_at,
            last_activity_at: session.last_activity_at,
            locked: session.locked,
            reauth_fresh: session.has_fresh_reauth(now, policy),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyProfileView {
    pub legal_name: String,
    pub npwp: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupInput {
    pub company_name: String,
    pub operator_name: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateEmployeeInput {
    pub employee_no: String,
    pub full_name: String,
    pub job_title: String,
    pub org_unit: String,
    pub hire_date: BusinessDate,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub ptkp_status: Option<String>,
    pub dependents: u8,
    pub jkk_risk_class: Option<u8>,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateEmployeeInput {
    pub version: i64,
    pub employee_no: String,
    pub full_name: String,
    pub preferred_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub job_title: String,
    pub org_unit: String,
    pub manager_id: Option<String>,
    #[serde(default)]
    pub shift_id: Option<String>,
    pub status: String,
    pub hire_date: BusinessDate,
    pub end_date: Option<BusinessDate>,
    pub birth_date: Option<BusinessDate>,
    pub ptkp_status: Option<String>,
    pub dependents: u8,
    pub jkk_risk_class: Option<u8>,
    pub npwp: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
    pub bpjs_kesehatan_no: Option<String>,
    pub bpjs_ketenagakerjaan_no: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetCompensationInput {
    pub employee_id: EmployeeId,
    pub effective_from: BusinessDate,
    pub base_salary: i64,
    pub fixed_allowances: i64,
    pub variable_allowances: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateContractInput {
    pub employee_id: EmployeeId,
    pub kind: String,
    pub start_date: BusinessDate,
    pub end_date: Option<BusinessDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportCandidateInput {
    pub full_name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub source: String,
    pub headline: Option<String>,
    pub job_id: JobId,
    pub consent: ConsentStatus,
    pub document: Option<DocumentInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchFileInput {
    pub filename: String,
    pub mime_type: String,
    pub base64: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchItemOutcome {
    pub filename: String,
    pub status: String,
    pub candidate_id: Option<String>,
    pub application_id: Option<String>,
    pub document_id: Option<String>,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchOutcome {
    pub batch_id: String,
    pub imported: usize,
    pub duplicates: usize,
    pub failed: usize,
    pub items: Vec<BatchItemOutcome>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmployeeCsvOutcome {
    pub imported: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttendanceCsvOutcome {
    pub imported: usize,
    /// Rows already present with identical times (idempotent re-import).
    pub skipped: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchScoreOutcome {
    pub scored: usize,
    pub skipped_no_consent: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchFileMeta {
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchStageProgress {
    pub staged_bytes: i64,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportBatchItemView {
    pub filename: String,
    pub status: String,
    pub sha256: Option<String>,
    pub bytes: i64,
    pub candidate_id: Option<String>,
    pub application_id: Option<String>,
    pub document_id: Option<String>,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportBatchView {
    pub id: String,
    pub source: String,
    pub status: String,
    pub total_files: i64,
    pub total_bytes: i64,
    pub created_at: i64,
    pub completed_at: Option<i64>,
    pub items: Vec<ImportBatchItemView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentInput {
    pub filename: String,
    pub mime_type: String,
    /// Accepts a base64 string (the desktop file-picker path) or a JSON
    /// number array (legacy/tests): a 25 MB CV as a number array is a
    /// ~100 MB JSON payload, so the renderer sends base64.
    #[serde(deserialize_with = "deserialize_bytes_flexible")]
    pub bytes: Vec<u8>,
    pub expires_on: Option<BusinessDate>,
    pub tags: Vec<String>,
}

fn deserialize_bytes_flexible<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct FlexibleBytes;
    impl<'de> serde::de::Visitor<'de> for FlexibleBytes {
        type Value = Vec<u8>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a base64 string or an array of byte values")
        }

        fn visit_str<E>(self, value: &str) -> Result<Vec<u8>, E>
        where
            E: serde::de::Error,
        {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD
                .decode(value)
                .map_err(|error| serde::de::Error::custom(error.to_string()))
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Vec<u8>, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut bytes = Vec::new();
            while let Some(byte) = seq.next_element::<u8>()? {
                bytes.push(byte);
            }
            Ok(bytes)
        }
    }
    deserializer.deserialize_any(FlexibleBytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluateInput {
    pub application_id: ApplicationId,
    pub rubric: Rubric,
    pub runs: Vec<RunScores>,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationView {
    pub evaluation: Evaluation,
    pub policy: PolicyOutcome,
    pub candidate_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordLeaveInput {
    pub employee_id: EmployeeId,
    pub leave_type_id: LeaveTypeId,
    pub start_date: BusinessDate,
    pub end_date: BusinessDate,
    pub days_x2: i32,
    pub reason: String,
    #[serde(default)]
    pub half_day_start: bool,
    #[serde(default)]
    pub half_day_end: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaveView {
    pub request: LeaveRequest,
    pub balance: LeaveBalance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaveCalendarEntry {
    pub request_id: String,
    pub employee_id: EmployeeId,
    pub employee_name: String,
    pub leave_type: String,
    pub paid: bool,
    pub status: LeaveStatus,
    pub half_day: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaveCalendarDay {
    pub date: BusinessDate,
    pub working_day: bool,
    pub holiday: Option<String>,
    pub approved: Vec<LeaveCalendarEntry>,
    pub pending: Vec<LeaveCalendarEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaveCalendar {
    pub year: i32,
    pub month: u32,
    pub days: Vec<LeaveCalendarDay>,
    pub approved_requests: usize,
    pub pending_requests: usize,
    pub approved_days_x2: i32,
    pub pending_days_x2: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateLoanInput {
    pub employee_id: EmployeeId,
    pub principal_sen: i64,
    pub monthly_installment_sen: i64,
    pub start_date: BusinessDate,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollView {
    pub run: PayrollRun,
    pub blocking: usize,
}

/// One employee's proposed payroll input for a period. Attendance-derived
/// absence and overtime are shown separately and are never priced until an
/// operator confirms them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollPreviewLine {
    pub input: PayrollInput,
    pub employee_no: String,
    pub job_title: String,
    pub working_days: u32,
    pub eligible_workdays: u32,
    pub non_employed_workdays: u32,
    pub present_days: u32,
    pub paid_leave_x2: i32,
    pub unpaid_leave_x2: i32,
    pub missing_checkin_x2: i32,
    pub proposed_absence_x2: i32,
    pub proposed_overtime_minutes: i64,
    pub unused_leave_x2: i32,
    pub leave_payout_per_day: Money,
    pub active_loan_id: Option<LoanId>,
    pub loan_outstanding: Money,
    pub suggested_severance: Money,
    pub requires_confirmation: bool,
    pub anomalies: Vec<String>,
}

/// An eligible employee the preview could not price (no compensation
/// effective at period start, or a dangling shift assignment). Listed
/// instead of failing the whole company preview: incomplete records
/// are visible before payroll day, and compute refuses to run while
/// any exist — nobody is silently dropped from a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollPreviewIncomplete {
    pub employee_id: EmployeeId,
    pub employee_no: String,
    pub full_name: String,
    /// Stable reason codes: `missing_compensation` | `missing_shift` |
    /// `missing_baseline` (Adjustment previews only).
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollPreview {
    pub period: BusinessDate,
    pub kind: PayrollKind,
    pub lines: Vec<PayrollPreviewLine>,
    pub incomplete: Vec<PayrollPreviewIncomplete>,
    pub blocking: usize,
    pub requires_confirmation: bool,
    pub thr_policy: String,
    pub thr_policy_confirmed: bool,
    pub thr_pph21_withhold: bool,
    pub thr_pph21_confirmed: bool,
    pub review_ready: bool,
    pub reviews: Vec<StatutoryReviewStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordStatutoryReviewInput {
    pub subject_kind: ReviewSubjectKind,
    pub subject_id: String,
    pub scope: ReviewScope,
    pub reviewer_name: String,
    pub reviewer_firm: Option<String>,
    pub reviewer_reference: String,
    pub reviewed_on: BusinessDate,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatutoryPacketExport {
    pub xlsx_path: String,
    pub json_path: String,
    pub packet_hash: String,
    pub xlsx_bytes: u64,
    pub json_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnualReportExport {
    pub path: String,
    pub report_hash: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollPeriodInfo {
    pub period: BusinessDate,
    pub working_days: u32,
    pub holidays: Vec<hragents_core::calendar::PublicHoliday>,
}

/// The only renderer-supplied payroll input on the company path. The preview
/// is rebuilt server-side, so a caller cannot change salaries, working days, or
/// leave by editing this object.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PayrollDecision {
    pub employee_id: EmployeeId,
    #[serde(default)]
    pub deduct_missing_checkin_x2: i32,
    #[serde(default)]
    pub approved_overtime_minutes: i64,
    #[serde(default)]
    pub bonus: i64,
    #[serde(default)]
    pub additional_allowance: i64,
    #[serde(default)]
    pub other_deductions: i64,
    #[serde(default)]
    pub loan_deduction: i64,
    #[serde(default)]
    pub loan_id: Option<LoanId>,
    #[serde(default)]
    pub severance_pay: i64,
    #[serde(default)]
    pub unused_leave_days_x2: i32,
    #[serde(default)]
    pub leave_payout_per_day: i64,
    #[serde(default)]
    pub leave_payout_divisor_days: u32,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayslipItem {
    pub label: String,
    pub amount: Money,
}

/// Display labels for the server-rendered payslip HTML export,
/// supplied by the UI locale (amounts are always server-computed;
/// every interpolated string is HTML-escaped before writing).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayslipLabelsInput {
    pub title: String,
    pub earnings: String,
    pub deductions: String,
    pub employer_contributions: String,
    pub gross: String,
    pub total_deductions: String,
    pub employer_cost: String,
    pub take_home: String,
}

impl PayslipLabelsInput {
    fn validate(&self) -> AppResult<()> {
        for (name, value) in [
            ("title", &self.title),
            ("earnings", &self.earnings),
            ("deductions", &self.deductions),
            ("employer_contributions", &self.employer_contributions),
            ("gross", &self.gross),
            ("total_deductions", &self.total_deductions),
            ("employer_cost", &self.employer_cost),
            ("take_home", &self.take_home),
        ] {
            if value.trim().is_empty() || value.chars().count() > 100 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYSLIP_LABELS",
                    format!("payslip label {name} must be 1-100 characters"),
                )));
            }
        }
        Ok(())
    }
}

pub(crate) fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// IDR formatting mirroring the UI's `formatIdr`: grouped thousands
/// with `.`, decimal comma with two digits, `Rp` prefix, `-` sign.
pub(crate) fn format_idr_sen(sen: i64) -> String {
    let negative = sen < 0;
    let absolute = sen.unsigned_abs();
    let whole = (absolute / 100).to_string();
    let cents = absolute % 100;
    let mut grouped = String::new();
    for (index, ch) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    format!("{}Rp{grouped},{cents:02}", if negative { "-" } else { "" })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayslipView {
    pub run_id: PayrollRunId,
    pub kind: PayrollKind,
    pub period: BusinessDate,
    pub status: hragents_core::payroll::RunStatus,
    pub company: Option<String>,
    pub employee_name: String,
    pub employee_no: Option<String>,
    pub job_title: Option<String>,
    pub earnings: Vec<PayslipItem>,
    pub deductions: Vec<PayslipItem>,
    pub employer_contributions: Vec<PayslipItem>,
    pub gross: Money,
    pub total_deductions: Money,
    pub net: Money,
    pub employer_cost: Money,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodayView {
    pub approvals: Vec<ApprovalRequest>,
    pub open_onboarding: Vec<String>,
    pub expiring_documents: Vec<Document>,
    pub recent_audit: Vec<AuditEntry>,
    pub headcount: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperatorView {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: Role,
    pub active: bool,
    pub created_at: UtcInstant,
}

pub(crate) struct ApprovalTarget<'a> {
    pub kind: hragents_core::approvals::ApprovalKind,
    pub subject_type: &'a str,
    pub subject_id: &'a str,
}

pub(crate) struct ApprovalDecision<'a> {
    pub approve: bool,
    pub note: &'a str,
    pub operator_id: OperatorId,
}

/// Global-search result with an honest truncation flag: per-kind
/// caps (10/10/10, 30 total) mean "no highlight" can mean "beyond the
/// cap", so the UI discloses when more matches exist than shown.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchView {
    pub hits: Vec<SearchHit>,
    pub truncated: bool,
}

pub fn search_store(store: &Store, query: &str) -> AppResult<SearchView> {
    let mut hits = Vec::new();
    let mut truncated = false;
    // Sentinel fetch (cap + 1) per kind detects truncation without
    // separate COUNT queries.
    let employees = store.search_employees(query, 11)?;
    truncated |= employees.len() > 10;
    for employee in employees.into_iter().take(10) {
        hits.push(SearchHit {
            kind: "employee".into(),
            id: employee.id.to_string(),
            title: employee.full_name,
            subtitle: format!("{} · {}", employee.job_title, employee.org_unit),
            parent_kind: None,
            parent_id: None,
        });
    }
    let candidates = store.search_candidates(query, 11)?;
    truncated |= candidates.len() > 10;
    for candidate in candidates.into_iter().take(10) {
        hits.push(SearchHit {
            kind: "candidate".into(),
            id: candidate.id.to_string(),
            title: candidate.full_name,
            subtitle: candidate
                .headline
                .unwrap_or_else(|| candidate.source.clone()),
            parent_kind: None,
            parent_id: None,
        });
    }
    let documents = store.search_documents(query, 11)?;
    truncated |= documents.len() > 10;
    for (document_id, owner_type, owner_id, filename) in documents.into_iter().take(10) {
        hits.push(SearchHit {
            kind: "document".into(),
            id: document_id,
            title: filename,
            subtitle: format!("{owner_type} document"),
            parent_kind: Some(owner_type),
            parent_id: Some(owner_id),
        });
    }
    // Jobs and policy docs make search useful beyond names. Both are
    // bounded SQL substring searches — never whole-table loads.
    if query.trim().chars().count() >= 2 {
        let room = 30usize.saturating_sub(hits.len());
        let jobs = store.search_jobs(query, room + 1)?;
        truncated |= jobs.len() > room;
        for job in jobs.into_iter().take(room) {
            hits.push(SearchHit {
                kind: "job".into(),
                id: job.id.to_string(),
                title: job.title.clone(),
                subtitle: format!("{} · {:?}", job.org_unit, job.status),
                parent_kind: None,
                parent_id: None,
            });
        }
        let room = 30usize.saturating_sub(hits.len());
        let docs = store.search_policy_documents(query, room + 1)?;
        truncated |= docs.len() > room;
        for doc in docs.into_iter().take(room) {
            hits.push(SearchHit {
                kind: "policy".into(),
                id: doc.slug.clone(),
                title: doc.title.clone(),
                subtitle: doc.body.chars().take(80).collect(),
                parent_kind: None,
                parent_id: None,
            });
        }
    }
    Ok(SearchView { hits, truncated })
}

fn decoded_base64_len(value: &str) -> i64 {
    let padding = value.bytes().rev().take_while(|byte| *byte == b'=').count();
    ((value.len() / 4) * 3).saturating_sub(padding) as i64
}

fn open_approval_in(
    tx: &mut StoreTx<'_>,
    actor: &AuditActor,
    target: ApprovalTarget<'_>,
    title: String,
    summary: String,
    priority: hragents_core::approvals::Priority,
    now: UtcInstant,
) -> hragents_store::StoreResult<Option<ApprovalRequest>> {
    if tx.list_approvals(false)?.iter().any(|approval| {
        approval.kind == target.kind
            && approval.subject_type == target.subject_type
            && approval.subject_id == target.subject_id
            && approval.status == hragents_core::approvals::ApprovalStatus::Open
    }) {
        return Ok(None);
    }
    let mut approval = ApprovalRequest::new(
        target.kind,
        title,
        summary,
        target.subject_type,
        target.subject_id,
        now,
    );
    approval.priority = priority;
    approval.requested_by = actor.actor_id.parse().ok();
    // Every queue item needs a deadline so Today can sort and reminders can
    // escalate it. Seven days is the default; a caller can set a tighter one
    // later without changing the approval row shape.
    approval.due_on = Some(now.business_date().add_days(7));
    tx.save_approval(&approval)?;
    tx.append_audit(
        actor,
        "approval.created",
        "approval",
        &approval.id,
        serde_json::json!({"kind": format!("{:?}", target.kind), "subject": approval.subject_id}),
        now,
    )?;
    Ok(Some(approval))
}

fn close_approval_in(
    tx: &mut StoreTx<'_>,
    actor: &AuditActor,
    target: ApprovalTarget<'_>,
    decision: ApprovalDecision<'_>,
    now: UtcInstant,
) -> hragents_store::StoreResult<()> {
    let existing = tx.list_approvals(false)?.into_iter().find(|approval| {
        approval.kind == target.kind
            && approval.subject_type == target.subject_type
            && approval.subject_id == target.subject_id
            && approval.status == hragents_core::approvals::ApprovalStatus::Open
    });
    let Some(mut approval) = existing else {
        return Ok(());
    };
    if decision.approve {
        approval.approve(decision.operator_id, decision.note, now)?;
    } else {
        approval.reject(decision.operator_id, decision.note, now)?;
    }
    tx.save_approval(&approval)?;
    tx.append_audit(
        actor,
        if decision.approve {
            "approval.approved"
        } else {
            "approval.rejected"
        },
        "approval",
        &approval.id,
        serde_json::json!({"subject": target.subject_id, "note": decision.note}),
        now,
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub kind: String,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
}

/// One operator, one company, one unlocked session. Every consequential method
/// takes its actor from `self.session`; no command body can supply an actor.
pub struct AppService {
    store: Store,
    documents_dir: std::path::PathBuf,
    document_key: Option<[u8; 32]>,
    previous_document_key: Option<[u8; 32]>,
    database_key: Option<String>,
    data_dir: Option<std::path::PathBuf>,
    auth: AuthService,
    session: Option<Session>,
    operator: Option<Operator>,
    provider_key_memory: Option<String>,
    resend_key_memory: Option<String>,
    messaging_keys_memory: std::collections::HashMap<String, String>,
    /// (seq, millis) of the last successful audit-anchor refresh; drives
    /// the 100-entry / 60-second throttle in `refresh_audit_anchor`.
    last_anchor_refresh: Option<(i64, i64)>,
    /// Single-entry payroll preview cache keyed by a content
    /// fingerprint (see `payroll_preview_fingerprint`). Display path
    /// only: compute always re-derives fresh.
    preview_cache: Option<(String, PayrollPreview)>,
}

/// Open the desktop database with SQLCipher, migrating a legacy plaintext
/// file in place first. Returns the key so backups can use the same secret.
#[cfg(feature = "sqlcipher")]
pub fn unlock_encrypted_database(data_dir: &Path, db_path: &Path) -> AppResult<String> {
    let resumed = hragents_store::rotation::resume(data_dir, db_path)?;
    let mut establish_anchor = resumed.is_some();
    let key = match &resumed {
        Some(key) => key.clone(),
        None => {
            let key = hragents_store::keyfile::unlock_key_for(data_dir, db_path)?;
            let plaintext_old = db_path.with_extension("plaintext-old");
            if db_path.exists() && hragents_store::keyfile::is_plaintext_sqlite(db_path)? {
                Store::encrypt_plaintext_in_place(db_path, &key)?;
                establish_anchor = true;
            } else if !db_path.exists() && plaintext_old.exists() {
                // Conversion crashed between staging the plaintext aside
                // and installing the encrypted copy: resume it (the
                // store-level resume installs the verified staging
                // copy or restores the plaintext and re-converts).
                Store::encrypt_plaintext_in_place(db_path, &key)?;
                establish_anchor = true;
            } else if db_path.exists() && plaintext_old.exists() {
                // Conversion already installed; a crash before cleanup
                // left the plaintext copy beside the encrypted DB.
                // Remove it (and stale plaintext sidecars) so the
                // pre-encryption database cannot linger unprotected.
                let _ = std::fs::remove_file(&plaintext_old);
                for suffix in ["-wal", "-shm"] {
                    let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                        "{}{suffix}",
                        db_path.display()
                    )));
                }
                if let Some(parent) = db_path.parent() {
                    let _ = hragents_store::security::sync_dir(parent);
                }
            }
            key
        }
    };
    // Legacy plaintext conversion and interrupted rotation are trusted setup
    // paths. Establish both anchors for the resulting chain before login.
    if establish_anchor {
        let store = Store::open_encrypted(db_path, &key)?;
        let (seq, head) = store.audit_tail()?;
        if let Some(head) = head {
            hragents_store::audit_anchor::write(
                data_dir,
                &key,
                seq,
                &head,
                UtcInstant::now().millis(),
            )
            .map_err(AppError::Export)?;
        }
    }
    // Legacy mode has no vault to rewrap: the keyfile is the custody, so it
    // is rewritten here and only then may the journal finish. A crash
    // before this point leaves the journal for the next launch to resume.
    if let Some(new_key) = &resumed {
        hragents_store::keyfile::write_key(data_dir, new_key)?;
        hragents_store::rotation::finish(data_dir)?;
    }
    Ok(key)
}

/// True when the file starts with the encrypted-document magic. Reads at
/// most the magic length out of the file.
fn document_file_is_encrypted(path: &Path) -> AppResult<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|error| AppError::Export(format!("read document: {error}")))?;
    let mut header = [0u8; 4];
    let read = file
        .read(&mut header)
        .map_err(|error| AppError::Export(format!("read document: {error}")))?;
    Ok(document_crypto::is_encrypted(&header[..read]))
}

/// Startup reconciliation for document blobs no database row references
/// (crash between the durable rename and the committing transaction, or
/// stale staging files): staging leftovers are deleted, other orphans
/// are quarantined under `.orphans/` for operator inspection instead of
/// being silently destroyed — an orphan may be the only copy of a
/// document whose row never committed. Referenced blobs are never
/// touched. Runs before the legacy-encryption sweep so a plaintext
/// orphan is quarantined rather than encrypted into the vault. Sweep
/// failures are logged, never fatal: a sign-in must not brick on GC.
fn sweep_orphan_documents(store: &Store, dir: &Path) {
    let referenced = match store.document_storage_names() {
        Ok(names) => names,
        Err(error) => {
            hragents_core::logging::warn(
                "documents",
                &format!("orphan sweep skipped, cannot list stored documents: {error}"),
            );
            return;
        }
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut orphans: Vec<std::path::PathBuf> = Vec::new();
    let mut staging_removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_staging = name.contains(".uploading-")
            || name.ends_with(".rotate-tmp")
            || name.ends_with(".enc-tmp");
        if is_staging {
            if std::fs::remove_file(&path).is_ok() {
                staging_removed += 1;
            }
            continue;
        }
        if !referenced.contains(&name) {
            orphans.push(path);
        }
    }
    let mut quarantined: Vec<String> = Vec::new();
    if !orphans.is_empty() {
        let quarantine = dir.join(".orphans");
        if hragents_store::security::protect_dir(&quarantine).is_ok() {
            for path in orphans {
                let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                    continue;
                };
                if std::fs::rename(&path, quarantine.join(&name)).is_ok() {
                    quarantined.push(name);
                }
            }
        }
    }
    if staging_removed > 0 || !quarantined.is_empty() {
        hragents_core::logging::warn(
            "documents",
            &format!(
                "orphan sweep: removed {staging_removed} staging file(s), quarantined {} unreferenced blob(s) under documents/.orphans/: {}",
                quarantined.len(),
                quarantined.join(", ")
            ),
        );
    }
}

/// Reap import-staging trees of batches that already reached a terminal
/// state (completed/cancelled) or whose batch row no longer exists.
/// Commit/cancel remove their trees inline, but a crash or a failed
/// remove leaves encrypted chunks behind forever without this sweep;
/// staging/committing batches are resumable and never touched.
/// Best-effort: failures are logged, never fatal at sign-in.
fn sweep_terminal_import_staging(store: &Store, documents_dir: &Path) {
    let Some(parent) = documents_dir.parent() else {
        return;
    };
    let root = parent.join("import-staging");
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut reaped = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(batch_id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        // Mirror import_staging_dir's id validation: never act on a
        // directory name that could not have come from a real batch.
        let well_formed = batch_id
            .strip_prefix("IB-")
            .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        if !well_formed {
            continue;
        }
        let terminal = match store.import_batch_status(&batch_id) {
            Ok(status) => status == "completed" || status == "cancelled",
            // Row purged after completion: the tree is pure orphan.
            Err(_) => true,
        };
        if terminal && std::fs::remove_dir_all(&path).is_ok() {
            reaped += 1;
        }
    }
    if reaped > 0 {
        hragents_core::logging::warn(
            "batch-import",
            &format!("startup GC reaped {reaped} terminal-batch staging tree(s)"),
        );
    }
}

fn encrypt_legacy_documents(dir: &Path, key: &[u8; 32]) -> AppResult<()> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| AppError::Export(format!("read documents directory: {error}")))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| AppError::Export(format!("read document entry: {error}")))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        // Stale staging from an interrupted sweep: delete, never encrypt
        // (it passes the magic check and would enter backups as a blob).
        if path
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|ext| ext == "enc-tmp")
        {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        // Header-only magic check: at sign-in this sweep must not read
        // every vault file fully just to learn it is already encrypted.
        if document_file_is_encrypted(&path)? {
            continue;
        }
        let stored = std::fs::read(&path)
            .map_err(|error| AppError::Export(format!("read document: {error}")))?;
        let encrypted = document_crypto::encrypt(key, &stored)?;
        // Durable replace: staging + fsync + rename + dir sync, so a
        // power loss cannot leave torn ciphertext over the only copy.
        hragents_store::security::write_blob_durably(&path, &encrypted)
            .map_err(AppError::Export)?;
    }
    Ok(())
}

struct PayrollRunRequest<'a> {
    inputs: Vec<PayrollInput>,
    operator_inputs: Vec<PayrollOperatorInput>,
    confirmations: &'a [PayrollDecision],
    thr_policy: Option<&'a str>,
    thr_pph21_withhold: Option<bool>,
}

impl AppService {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let path = path.as_ref();
        Self::assemble(Store::open(path)?, path, None)
    }

    /// Open the app database through SQLCipher. The desktop shell always uses
    /// this path; `open` remains for tests, demos, and the plain CLI.
    pub fn open_encrypted(path: impl AsRef<Path>, key: &str) -> AppResult<Self> {
        let path = path.as_ref();
        Self::assemble(Store::open_encrypted(path, key)?, path, Some(key))
    }

    fn assemble(store: Store, path: &Path, passphrase: Option<&str>) -> AppResult<Self> {
        let documents_dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("documents");
        std::fs::create_dir_all(&documents_dir)
            .map_err(|error| AppError::Export(error.to_string()))?;
        hragents_store::security::protect_dir(&documents_dir).map_err(AppError::Export)?;
        sweep_orphan_documents(&store, &documents_dir);
        sweep_terminal_import_staging(&store, &documents_dir);
        // Interrupted employee archives (sealed file landed, anonymize
        // never committed) are resumable by re-running the archive
        // flow; surface them loudly instead of letting the sealed PII
        // file sit unrecorded beside the data.
        match store.settings_with_prefix("archive_pending:") {
            Ok(keys) if !keys.is_empty() => {
                hragents_core::logging::warn(
                    "retention",
                    &format!(
                        "{} interrupted employee archive(s) await finalization ({}); re-run archive-and-anonymize for the employee to resume",
                        keys.len(),
                        keys.join(", ")
                    ),
                );
            }
            _ => {}
        }
        match store.settings_with_prefix("backup_pending:") {
            Ok(keys) if !keys.is_empty() => {
                hragents_core::logging::warn(
                    "backup",
                    &format!(
                        "{} incomplete backup-set creation(s) without an audit receipt ({}); verify the destination archive before relying on it",
                        keys.len(),
                        keys.join(", ")
                    ),
                );
            }
            _ => {}
        }
        let document_key = passphrase.map(document_crypto::derive_key);
        if let Some(key) = &document_key {
            encrypt_legacy_documents(&documents_dir, key)?;
        }
        Ok(Self {
            store,
            documents_dir,
            document_key,
            previous_document_key: None,
            database_key: passphrase.map(str::to_owned),
            data_dir: Some(
                path.parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .to_path_buf(),
            ),
            auth: AuthService::default(),
            session: None,
            operator: None,
            provider_key_memory: None,
            resend_key_memory: None,
            messaging_keys_memory: std::collections::HashMap::new(),
            last_anchor_refresh: None,
            preview_cache: None,
        })
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let documents_dir =
            std::env::temp_dir().join(format!("hragents-docs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&documents_dir)
            .map_err(|error| AppError::Export(error.to_string()))?;
        hragents_store::security::protect_dir(&documents_dir).map_err(AppError::Export)?;
        Ok(Self {
            store: Store::open_in_memory()?,
            documents_dir,
            document_key: None,
            previous_document_key: None,
            database_key: None,
            data_dir: None,
            auth: AuthService::default(),
            session: None,
            operator: None,
            provider_key_memory: None,
            resend_key_memory: None,
            messaging_keys_memory: std::collections::HashMap::new(),
            last_anchor_refresh: None,
            preview_cache: None,
        })
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }

    pub fn company_name(&self) -> AppResult<Option<String>> {
        Ok(self.store.company_name()?)
    }

    pub fn company_profile(&self) -> AppResult<CompanyProfileView> {
        self.require_read()?;
        let (legal_name, npwp, address) =
            self.store()
                .company_details()?
                .ok_or_else(|| AppError::Setup {
                    code: "E_COMPANY",
                    message: "the company profile has not been created".into(),
                })?;
        Ok(CompanyProfileView {
            legal_name,
            npwp,
            address,
        })
    }

    pub fn update_company(
        &mut self,
        legal_name: &str,
        npwp: Option<&str>,
        address: Option<&str>,
    ) -> AppResult<CompanyProfileView> {
        let now = UtcInstant::now();
        // Legal identity (name/NPWP/address) is administration, not a
        // payroll-seat entitlement.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        if legal_name.trim().chars().count() < 2 {
            return Err(AppError::Domain(DomainError::validation(
                "E_COMPANY_NAME",
                "company name needs at least two characters",
            )));
        }
        let legal_name = legal_name.trim();
        let npwp = npwp.filter(|value| !value.trim().is_empty());
        let address = address.filter(|value| !value.trim().is_empty());
        self.transact_audit(
            "company.updated",
            "company",
            legal_name,
            serde_json::json!({
                "legal_name": legal_name,
                "npwp_set": npwp.is_some(),
                "address_set": address.is_some(),
            }),
            now,
            |tx| {
                tx.update_company(legal_name, npwp, address)?;
                Ok(())
            },
        )?;
        self.company_profile()
    }

    pub fn setup_required(&self) -> AppResult<bool> {
        Ok(self.store.operator_count()? == 0)
    }

    /// First run: create the company and the first HR operator, then open a
    /// session. There is no admin role and no self-registration after this.
    pub fn setup_first_run(&mut self, input: SetupInput) -> AppResult<SessionView> {
        if !self.setup_required()? {
            return Err(AppError::Setup {
                code: "E_ALREADY_SETUP",
                message: "this installation already has an operator".into(),
            });
        }
        if input.company_name.trim().len() < 2 {
            return Err(AppError::Setup {
                code: "E_COMPANY_NAME",
                message: "company name is required".into(),
            });
        }
        if input.operator_name.trim().len() < 2 {
            return Err(AppError::Setup {
                code: "E_OPERATOR_NAME",
                message: "operator name is required".into(),
            });
        }
        let now = UtcInstant::now();
        let password_hash = hash_password(&input.password).map_err(|error| AppError::Setup {
            code: "E_PASSWORD",
            message: error.to_string(),
        })?;
        self.store
            .set_company(&input.company_name, None, None, now)?;
        let operator = Operator::new(
            input.username.trim().to_lowercase(),
            input.operator_name.trim(),
            password_hash,
            now,
        );
        self.store.insert_operator(&operator)?;
        let outcome = self
            .auth
            .login(&operator, &input.password, now)
            .map_err(AppError::Domain)?;
        self.session = Some(outcome.session.clone());
        self.operator = Some(operator.clone());
        self.append_audit(
            "operator.created",
            "operator",
            &operator.id.to_string(),
            serde_json::json!({"username": operator.username, "role": operator.role.as_str()}),
            now,
        )?;
        self.append_audit(
            "company.created",
            "company",
            &input.company_name,
            serde_json::json!({"name": input.company_name}),
            now,
        )?;
        if let Err(error) = self.purge_ask_history() {
            hragents_core::logging::warn(
                "ask",
                &format!(
                    "retention purge at sign-in failed (history may outlive retention): {error:?}"
                ),
            );
        }
        if let Err(error) = self.refresh_audit_anchor() {
            hragents_core::logging::warn(
                "audit",
                &format!("anchor refresh deferred after write: {error:?}"),
            );
        }
        Ok(SessionView::from_session(
            &outcome.session,
            self.auth.policy(),
            now,
        ))
    }

    /// Recovery-key authority: enroll a new operator when the old account is
    /// lost or no active operator remains. The caller must have opened the
    /// database with the 64-hex recovery key; that is the authority for this
    /// action, and the enrollment is written to the audit chain before login.
    pub fn enroll_operator_after_recovery(
        &mut self,
        username: &str,
        display_name: &str,
        password: &str,
    ) -> AppResult<SessionView> {
        let username = username.trim().to_lowercase();
        let display_name = display_name.trim();
        if username.chars().count() < 3
            || !username
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "._-".contains(character))
        {
            return Err(AppError::Setup {
                code: "E_USERNAME",
                message: "use at least three letters, digits, dot, dash, or underscore".into(),
            });
        }
        if display_name.chars().count() < 2 {
            return Err(AppError::Setup {
                code: "E_OPERATOR_NAME",
                message: "the operator name needs at least two characters".into(),
            });
        }
        if self.store.operator_by_username(&username)?.is_some() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_USERNAME_TAKEN",
                "an operator with that username already exists; recover that account instead",
            )));
        }
        let now = UtcInstant::now();
        let password_hash = hash_password(password).map_err(|error| AppError::Setup {
            code: "E_PASSWORD",
            message: error.to_string(),
        })?;
        let operator = Operator::new(&username, display_name, password_hash, now);
        let operator_id = operator.id.to_string();
        let display = operator.display_name.clone();
        self.store.transact(|tx| {
            tx.insert_operator(&operator)?;
            tx.append_audit(
                &AuditActor::system("recovery"),
                "operator.enrolled_recovery",
                "operator",
                &operator_id,
                serde_json::json!({
                    "username": username,
                    "display_name": display,
                    "method": "recovery_key",
                    "reauth": true,
                }),
                now,
            )?;
            Ok(())
        })?;
        self.login(&username, password)
    }

    pub fn login(&mut self, username: &str, password: &str) -> AppResult<SessionView> {
        let operator = self
            .store
            .operator_by_username(&username.trim().to_lowercase())?
            .ok_or(AppError::Unauthenticated)?;
        let now = UtcInstant::now();
        let outcome = self.auth.login(&operator, password, now)?;
        self.ensure_audit_anchor()?;
        // Transparent hash upgrade on successful login (older PHC params).
        if let Some(new_hash) = &outcome.rehashed_password {
            let mut upgraded = operator.clone();
            upgraded.password_hash = new_hash.clone();
            let actor = outcome.session.actor();
            let subject_id = upgraded.id.to_string();
            if let Err(error) = self.store.transact(|tx| {
                tx.save_operator(&upgraded)?;
                tx.append_audit(
                    &actor,
                    "operator.password_rehashed",
                    "operator",
                    &subject_id,
                    serde_json::json!({"reason": "argon2_parameter_upgrade"}),
                    now,
                )?;
                Ok(())
            }) {
                // In-memory hash is upgraded below regardless; a failed
                // persist retries on the next login. Log the divergence.
                hragents_core::logging::warn(
                    "auth",
                    &format!("password hash upgrade persist deferred: {error:?}"),
                );
            }
            self.operator = Some(upgraded);
        } else {
            self.operator = Some(operator);
        }
        self.session = Some(outcome.session.clone());
        self.append_audit(
            "session.login",
            "operator",
            &outcome.session.operator_id.to_string(),
            serde_json::json!({"result": "ok"}),
            now,
        )?;
        if let Err(error) = self.purge_ask_history() {
            hragents_core::logging::warn(
                "ask",
                &format!(
                    "retention purge at sign-in failed (history may outlive retention): {error:?}"
                ),
            );
        }
        if let Err(error) = self.refresh_audit_anchor() {
            hragents_core::logging::warn(
                "audit",
                &format!("anchor refresh deferred after write: {error:?}"),
            );
        }
        Ok(SessionView::from_session(
            &outcome.session,
            self.auth.policy(),
            now,
        ))
    }

    /// Login after the key vault has already authenticated the password. The
    /// vault unwrap is the password proof; this checks the account is present
    /// and active, then opens a session without a second Argon2 pass.
    pub fn login_verified(&mut self, username: &str) -> AppResult<SessionView> {
        let operator = self
            .store
            .operator_by_username(&username.trim().to_lowercase())?
            .ok_or(AppError::Unauthenticated)?;
        if !operator.active {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        let now = UtcInstant::now();
        self.ensure_audit_anchor()?;
        let session = Session {
            id: hragents_core::ids::SessionId::new(),
            operator_id: operator.id,
            operator_name: operator.display_name.clone(),
            role: operator.role,
            started_at: now,
            last_activity_at: now,
            // Deliberately None: a vault-verified sign-in proves the
            // password at unlock time, but consequential gates (payroll
            // approval, erasure, rejection) demand a *fresh* password via
            // the reauth flow. Stamping reauth here would let a remembered
            // session sail through those gates with no password at all.
            last_reauth_at: None,
            locked: false,
        };
        self.session = Some(session.clone());
        self.operator = Some(operator);
        self.append_audit(
            "session.login",
            "operator",
            &session.operator_id.to_string(),
            serde_json::json!({"result": "ok", "method": "key_vault"}),
            now,
        )?;
        if let Err(error) = self.purge_ask_history() {
            hragents_core::logging::warn(
                "ask",
                &format!(
                    "retention purge at sign-in failed (history may outlive retention): {error:?}"
                ),
            );
        }
        if let Err(error) = self.refresh_audit_anchor() {
            hragents_core::logging::warn(
                "audit",
                &format!("anchor refresh deferred after write: {error:?}"),
            );
        }
        Ok(SessionView::from_session(&session, self.auth.policy(), now))
    }

    /// Restore a locked session after the vault re-authenticated the operator.
    /// The original absolute start time is preserved.
    pub fn restore_session(
        &mut self,
        username: &str,
        started_at: UtcInstant,
    ) -> AppResult<SessionView> {
        let operator = self
            .store
            .operator_by_username(&username.trim().to_lowercase())?
            .ok_or(AppError::Unauthenticated)?;
        if !operator.active {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        self.ensure_audit_anchor()?;
        let now = UtcInstant::now();
        let policy = self.auth.policy();
        if now.seconds_since(started_at) >= policy.absolute_timeout_seconds {
            return Err(AppError::Unauthenticated);
        }
        let session = Session {
            id: hragents_core::ids::SessionId::new(),
            operator_id: operator.id,
            operator_name: operator.display_name.clone(),
            role: operator.role,
            started_at,
            last_activity_at: now,
            last_reauth_at: Some(now),
            locked: false,
        };
        self.session = Some(session.clone());
        self.operator = Some(operator);
        self.append_audit(
            "session.unlock",
            "operator",
            &session.operator_id.to_string(),
            serde_json::json!({"method": "key_vault"}),
            now,
        )?;
        if let Err(error) = self.purge_ask_history() {
            hragents_core::logging::warn(
                "ask",
                &format!(
                    "retention purge at sign-in failed (history may outlive retention): {error:?}"
                ),
            );
        }
        Ok(SessionView::from_session(&session, policy, now))
    }

    pub fn session_username(&self) -> Option<&str> {
        self.operator
            .as_ref()
            .map(|operator| operator.username.as_str())
    }

    /// Recovery-key path: the data key already opened the database, so the
    /// recovery key is the authority. Set a new password hash for the named
    /// operator, write the audit row, and let the caller rebuild the vault.
    pub fn reset_password_for_recovery(
        &mut self,
        username: &str,
        new_password: &str,
    ) -> AppResult<()> {
        let mut operator = self
            .store
            .operator_by_username(&username.trim().to_lowercase())?
            .ok_or(AppError::Unauthenticated)?;
        let hash = hash_password(new_password).map_err(|error| AppError::Setup {
            code: "E_PASSWORD",
            message: error.to_string(),
        })?;
        operator.password_hash = hash;
        let now = UtcInstant::now();
        // Credential change and its audit receipt commit together (same
        // pattern as update_operator_password): a crash must never leave
        // a changed password with no trace. The recovery caller sets a
        // session with login_verified before this.
        let actor = self.actor()?;
        let subject_id = operator.id.to_string();
        let operator_for_tx = operator.clone();
        self.store.transact(|tx| {
            tx.save_operator(&operator_for_tx)?;
            tx.append_audit(
                &actor,
                "security.recovery_password_reset",
                "operator",
                &subject_id,
                serde_json::json!({"method": "recovery_key"}),
                now,
            )?;
            Ok(())
        })?;
        self.operator = Some(operator);
        Ok(())
    }

    pub fn update_operator_password(&mut self, new_password: &str) -> AppResult<()> {
        self.require_reauth()?;
        let username = self
            .session_username()
            .ok_or(AppError::Unauthenticated)?
            .to_owned();
        let mut operator = self
            .store
            .operator_by_username(&username)?
            .ok_or(AppError::Unauthenticated)?;
        let hash = hash_password(new_password).map_err(|error| AppError::Setup {
            code: "E_PASSWORD",
            message: error.to_string(),
        })?;
        operator.password_hash = hash;
        // Password change and its audit receipt commit together: a crash
        // must never leave a changed credential with no trace.
        let actor = self.actor()?;
        let subject_id = operator.id.to_string();
        let operator_for_tx = operator.clone();
        self.store.transact(|tx| {
            tx.save_operator(&operator_for_tx)?;
            tx.append_audit(
                &actor,
                "operator.password_changed",
                "operator",
                &subject_id,
                serde_json::json!({}),
                UtcInstant::now(),
            )?;
            Ok(())
        })?;
        self.operator = Some(operator);
        Ok(())
    }

    pub fn logout(&mut self) -> AppResult<()> {
        if let Some(session) = self.session.as_ref() {
            let now = UtcInstant::now();
            self.append_audit(
                "session.logout",
                "operator",
                &session.operator_id.to_string(),
                serde_json::json!({}),
                now,
            )?;
        }
        self.session = None;
        self.operator = None;
        Ok(())
    }

    pub fn lock(&mut self) -> AppResult<()> {
        let now = UtcInstant::now();
        let policy = self.auth.policy();
        let session = self.session.as_mut().ok_or(AppError::Unauthenticated)?;
        if !session.is_active(now, policy) {
            return Err(AppError::Unauthenticated);
        }
        self.auth.lock(session);
        Ok(())
    }

    pub fn unlock(&mut self, password: &str) -> AppResult<SessionView> {
        let operator = self.operator.clone().ok_or(AppError::Unauthenticated)?;
        let now = UtcInstant::now();
        let session = self.auth.unlock(&operator, password, now)?;
        self.ensure_audit_anchor()?;
        self.session = Some(session.clone());
        self.append_audit(
            "session.unlock",
            "operator",
            &session.operator_id.to_string(),
            serde_json::json!({}),
            now,
        )?;
        if let Err(error) = self.refresh_audit_anchor() {
            hragents_core::logging::warn(
                "audit",
                &format!("anchor refresh deferred after write: {error:?}"),
            );
        }
        Ok(SessionView::from_session(&session, self.auth.policy(), now))
    }

    pub fn reauth(&mut self, password: &str) -> AppResult<SessionView> {
        let operator = self.operator.clone().ok_or(AppError::Unauthenticated)?;
        let now = UtcInstant::now();
        let session = self.session.as_mut().ok_or(AppError::Unauthenticated)?;
        match self.auth.mark_reauth(session, &operator, password, now) {
            Ok(()) => {}
            Err(error) => {
                // Failed re-authentication is a security event: record it
                // (the in-memory lockout counter bounds guessing between
                // restarts; the audit row makes attempts reconstructible).
                let operator_id = operator.id.to_string();
                let _ = self.append_audit(
                    "session.reauth_failed",
                    "operator",
                    &operator_id,
                    serde_json::json!({
                        "failed_attempts": self.auth.reauth_failed_attempts(),
                    }),
                    now,
                );
                return Err(error.into());
            }
        }
        let session = session.clone();
        self.append_audit(
            "session.reauth",
            "operator",
            &session.operator_id.to_string(),
            serde_json::json!({}),
            now,
        )?;
        Ok(SessionView::from_session(&session, self.auth.policy(), now))
    }

    /// Re-authenticate and require the administrator lane, returning the
    /// session actor for attribution. Used by command-layer flows that
    /// operate on the store directly (legacy import): the slice writes
    /// are then credited to the named human, never to a system actor.
    pub fn reauth_admin_actor(
        &mut self,
        password: &str,
    ) -> AppResult<hragents_core::audit::AuditActor> {
        self.reauth(password)?;
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.actor()
    }

    /// Gate for read-only previews of administrator operations.
    pub fn require_full_access(&self) -> AppResult<()> {
        let role = self.require_read()?.role;
        if role.is_full_access() {
            Ok(())
        } else {
            Err(AppError::Domain(DomainError::Forbidden))
        }
    }

    pub fn current_session(&self) -> AppResult<SessionView> {
        let session = self.session.as_ref().ok_or(AppError::Unauthenticated)?;
        let now = UtcInstant::now();
        let policy = self.auth.policy();
        // A locked session still returns its view so the UI can show the lock
        // screen. An absolutely-expired session is unauthenticated so the UI
        // returns to login instead of failing every command silently.
        if !session.locked && !session.is_active(now, policy) {
            return Err(AppError::Unauthenticated);
        }
        Ok(SessionView::from_session(session, policy, now))
    }

    fn require_active(&mut self) -> AppResult<&mut Session> {
        // Mutation chokepoint (internal path): read-only auditor seats
        // fail closed on every write that requires an active session.
        // `require_read` remains open for reads.
        self.require_mutation_role()?;
        let now = UtcInstant::now();
        let policy = self.auth.policy();
        let session = self.session.as_mut().ok_or(AppError::Unauthenticated)?;
        if !session.is_active(now, policy) {
            return Err(AppError::Unauthenticated);
        }
        session.last_activity_at = now;
        Ok(session)
    }

    /// Role gate: the signed-in operator must hold one of the given roles.
    /// Legacy installs carry `hr_operator` (full access), so this only
    /// bites when an admin issues narrower roles.
    fn require_role(&self, allowed: &[Role]) -> AppResult<Role> {
        let session = self.session.as_ref().ok_or(AppError::Unauthenticated)?;
        if allowed.contains(&session.role) {
            Ok(session.role)
        } else {
            Err(AppError::Domain(DomainError::Forbidden))
        }
    }

    fn current_role(&self) -> AppResult<Role> {
        Ok(self.session.as_ref().ok_or(AppError::Unauthenticated)?.role)
    }

    /// Load an employee and refuse further HR actions once they have
    /// exited. Exited records stay readable for payroll/retention, but
    /// new leave, loans, check-ins, and compensation changes must not
    /// silently accumulate against a finished employment.
    fn require_not_exited(&self, employee_id: EmployeeId) -> AppResult<Employee> {
        let employee = self.store.employee(employee_id)?;
        if employee.status == hragents_core::people::EmploymentStatus::Exited {
            return Err(AppError::Domain(DomainError::conflict(
                "E_EMPLOYEE_EXITED",
                "this employee has exited; the record is read-only for new HR actions",
            )));
        }
        Ok(employee)
    }

    /// Read-only auditor seats mutate nothing. Checked at the two chokepoints
    /// every mutation passes through (`require_active`/`require_reauth` call
    /// sites are too numerous to gate individually), so reads keep working
    /// while every write fails closed with E_FORBIDDEN_ROLE.
    fn require_mutation_role(&self) -> AppResult<Role> {
        let role = self.current_role()?;
        if role.can_mutate() {
            Ok(role)
        } else {
            Err(AppError::Domain(
                hragents_core::error::DomainError::Forbidden,
            ))
        }
    }

    /// Re-authenticate, then return the 64-hex install key for offline storage.
    /// The key is never written to the audit payload.
    pub fn recovery_key(&mut self, password: &str) -> AppResult<String> {
        self.reauth(password)?;
        // The 64-hex value is the master database key: export is an
        // administrator-lane action, never a payroll-seat entitlement.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let key = self.database_key.clone().ok_or(AppError::Setup {
            code: "E_NOT_ENCRYPTED",
            message: "this database is not encrypted".into(),
        })?;
        let operator_id = self.require_active()?.operator_id.to_string();
        self.append_audit(
            "security.recovery_key_exported",
            "operator",
            &operator_id,
            serde_json::json!({"format": "hex", "bits": 256}),
            UtcInstant::now(),
        )?;
        Ok(key)
    }

    /// Persist the outcome of an automatic backup so Settings can show
    /// "last successful backup" (and the last failure) instead of the
    /// safety net failing silently for weeks. Best-effort by design:
    /// a telemetry write must never mask the backup result itself.
    pub fn record_backup_outcome(&mut self, success: bool, detail: &str) {
        let now = UtcInstant::now();
        let previous = self
            .store
            .setting("backup.health")
            .ok()
            .flatten()
            .and_then(|value| {
                if let Some(text) = value.as_str() {
                    serde_json::from_str(text).ok()
                } else {
                    Some(value)
                }
            })
            .unwrap_or_else(|| serde_json::json!({}));
        let mut health = previous.as_object().cloned().unwrap_or_default();
        if success {
            health.insert("last_success_at".into(), serde_json::json!(now.millis()));
            health.remove("last_error");
            health.remove("last_error_at");
        } else {
            health.insert("last_error".into(), serde_json::json!(detail));
            health.insert("last_error_at".into(), serde_json::json!(now.millis()));
        }
        let value = serde_json::Value::Object(health);
        if let Err(error) = self.store.transact(|tx| {
            tx.set_setting("backup.health", &value, now)?;
            Ok(())
        }) {
            hragents_core::logging::warn(
                "backup",
                &format!("recording backup outcome failed: {error:?}"),
            );
        }
    }

    #[cfg(feature = "sqlcipher")]
    /// Full audited key rotation: rekey SQLCipher, re-encrypt every document,
    /// and atomically swap the key file. A sealed journal makes an interrupted
    /// rotation resumable on the next launch.
    pub fn rotate_database_key(&mut self, password: &str) -> AppResult<String> {
        self.reauth(password)?;
        // Rotation invalidates every other operator's recovery path:
        // administrator lane only, like operator administration.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let old_key = self.database_key.clone().ok_or(AppError::Setup {
            code: "E_NOT_ENCRYPTED",
            message: "this database is not encrypted".into(),
        })?;
        let new_key = hragents_store::keyfile::generate_key()?;
        let old_document = self
            .document_key
            .unwrap_or_else(|| document_crypto::derive_key(&old_key));
        let new_document = document_crypto::derive_key(&new_key);
        let data_dir = self
            .documents_dir
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        self.store.checkpoint()?;
        hragents_store::rotation::begin(&data_dir, self.store.path(), &old_key, &new_key)?;
        self.store.rekey(&new_key)?;
        // Both anchors are keyed by the old generation. Remove both before the
        // new chain head is written so a crash cannot leave one stale slot.
        hragents_store::audit_anchor::delete(&data_dir).map_err(AppError::Export)?;
        self.database_key = Some(new_key.clone());
        self.document_key = Some(new_document);
        self.previous_document_key = Some(old_document);
        let rotated = hragents_store::rotation::rotate_documents(
            &self.documents_dir,
            Some(&old_document),
            &new_document,
        )?;
        // Key custody is updated by the command layer (keys.json). Writing a
        // legacy DPAPI key file here would silently re-introduce auto-unlock.
        self.previous_document_key = None;

        let operator_id = self.require_active()?.operator_id.to_string();
        self.append_audit(
            "security.key_rotated",
            "operator",
            &operator_id,
            serde_json::json!({"documents_reencrypted": rotated, "reauth": true}),
            UtcInstant::now(),
        )?;
        // Two-phase finish: the journal and pre-rotation backup stay in
        // place until the command layer confirms the vault (the only
        // copy of the new key operators can unlock with) has been
        // rewrapped. Deleting the journal here — before custody moves —
        // could leave a vault holding the retired key with no recovery
        // path back. `finish_key_rotation` completes the rotation; a
        // crash before it resumes from the journal on next login.
        Ok(new_key)
    }

    /// Complete a rotation whose custody transfer (vault rewrap by the
    /// command layer) has succeeded: write the fresh audit anchor under
    /// the new key FIRST, then delete the journal and pre-rotation
    /// backup. The reverse order bricks recovery if power dies between
    /// the two steps (no journal to resume from, no anchor to log in
    /// against); anchor-first is idempotent on resume.
    #[cfg(feature = "sqlcipher")]
    pub fn finish_key_rotation(&mut self) -> AppResult<()> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let data_dir = self
            .documents_dir
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        // Anchor BEFORE journal deletion: a crash after the anchor is
        // written but before the journal goes leaves a resumable
        // journal; the reverse leaves neither and bricks login.
        // Slots were deleted during rotation: the throttled refresh would
        // skip and leave the install anchorless (next login hard-fails).
        self.force_refresh_audit_anchor()?;
        hragents_store::rotation::finish(&data_dir)?;
        Ok(())
    }

    pub fn record_recovery_event(&mut self) -> AppResult<()> {
        let operator_id = self.require_active()?.operator_id.to_string();
        self.append_audit(
            "security.recovered",
            "operator",
            &operator_id,
            serde_json::json!({"method": "recovery_key", "rewrapped": true}),
            UtcInstant::now(),
        )?;
        Ok(())
    }

    /// Audit a security event from the command layer (vault creation, lock,
    /// migration) without exposing the generic audit API.
    pub fn record_security_event(
        &mut self,
        action: &str,
        payload: serde_json::Value,
    ) -> AppResult<()> {
        let operator_id = self.require_active()?.operator_id.to_string();
        self.append_audit(action, "operator", &operator_id, payload, UtcInstant::now())?;
        Ok(())
    }

    /// Set the absolute session cap for this process. Used by the desktop
    /// shell only when the operator opted into a 90-day keep-signed-in window.
    pub fn set_session_absolute_timeout_seconds(&mut self, seconds: i64) {
        self.auth.set_absolute_timeout_seconds(seconds);
    }

    fn require_reauth(&mut self) -> AppResult<&Session> {
        self.require_mutation_role()?;
        let now = UtcInstant::now();
        self.require_active()?;
        let session = self.require_read()?;
        self.auth.require_reauth(session, now)?;
        Ok(session)
    }

    fn actor(&self) -> AppResult<hragents_core::audit::AuditActor> {
        Ok(self
            .session
            .as_ref()
            .ok_or(AppError::Unauthenticated)?
            .actor())
    }

    /// Read gate: a read requires a session that is unlocked and inside the
    /// absolute (and optional idle) window. Presence alone is not enough.
    pub(crate) fn require_read(&self) -> AppResult<&Session> {
        let session = self.session.as_ref().ok_or(AppError::Unauthenticated)?;
        if !session.is_active(UtcInstant::now(), self.auth.policy()) {
            return Err(AppError::Unauthenticated);
        }
        Ok(session)
    }

    pub(crate) fn require_session_pub(&self) -> AppResult<&Session> {
        self.require_read()
    }

    pub(crate) fn require_active_pub(&mut self) -> AppResult<&mut Session> {
        // Mutation chokepoint: read-only auditor seats fail closed here.
        self.require_mutation_role()?;
        self.require_active()
    }

    /// Full HR seat (operator/admin) with an active unlocked session.
    /// Payroll-preparer/approver/auditor seats are refused on HR-only
    /// surfaces (portal config & credentials, complaints, email sends,
    /// hiring/interview workflow mutations).
    pub(crate) fn require_hr_active_pub(&mut self) -> AppResult<&mut Session> {
        let session = self.require_active_pub()?;
        if matches!(session.role, Role::HrOperator | Role::HrAdmin) {
            Ok(session)
        } else {
            Err(AppError::Domain(DomainError::Forbidden))
        }
    }

    /// Full HR seat with a fresh re-authentication window.
    pub(crate) fn require_hr_reauth_pub(&mut self) -> AppResult<&Session> {
        let session = self.require_reauth_pub()?;
        if matches!(session.role, Role::HrOperator | Role::HrAdmin) {
            Ok(session)
        } else {
            Err(AppError::Domain(DomainError::Forbidden))
        }
    }

    pub(crate) fn require_reauth_pub(&mut self) -> AppResult<&Session> {
        self.require_mutation_role()?;
        self.require_reauth()
    }

    pub(crate) fn append_audit_pub(
        &mut self,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: serde_json::Value,
        now: UtcInstant,
    ) -> AppResult<AuditEntry> {
        self.append_audit(action, subject_type, subject_id, payload, now)
    }

    /// One domain write and its audit receipt in one transaction. Use this for
    /// every mutation whose receipt must survive a crash with the record.
    pub(crate) fn transact_audit<T>(
        &mut self,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: serde_json::Value,
        now: UtcInstant,
        write: impl FnOnce(&mut StoreTx<'_>) -> hragents_store::StoreResult<T>,
    ) -> AppResult<T> {
        let actor = self.actor()?;
        self.transact_audit_as(actor, action, subject_type, subject_id, payload, now, write)
    }

    /// [`Self::transact_audit`] with an explicit actor. For system jobs
    /// (scheduler housekeeping) whose receipts must name the job, not
    /// whichever operator happens to be signed in. The mutation-role gate
    /// still applies: a read-only auditor session enables no writes, by
    /// human or by job.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn transact_audit_as<T>(
        &mut self,
        actor: hragents_core::audit::AuditActor,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: serde_json::Value,
        now: UtcInstant,
        write: impl FnOnce(&mut StoreTx<'_>) -> hragents_store::StoreResult<T>,
    ) -> AppResult<T> {
        self.require_mutation_role()?;
        Ok(self.store_mut().transact(|tx| {
            let value = write(tx)?;
            tx.append_audit(&actor, action, subject_type, subject_id, payload, now)?;
            Ok(value)
        })?)
    }

    fn append_audit(
        &mut self,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: serde_json::Value,
        now: UtcInstant,
    ) -> AppResult<AuditEntry> {
        if !matches!(
            action,
            "session.login"
                | "session.logout"
                | "session.lock"
                | "session.unlock"
                | "session.reauth_failed"
                // Audited sensitive reads: the receipt is the audit trail
                // of the read itself, not a domain mutation, so read-only
                // auditor seats may (and must) leave one. Without this,
                // auditors were blocked from single audited reads yet
                // could dump the same data through unaudited bulk reads.
                | "compensation.viewed"
                | "compensation.list_viewed"
                | "payroll.preview_viewed"
                | "payroll.run_viewed"
                | "payroll.annual_reconciliation_viewed"
                | "payslip.viewed"
                | "document.viewed"
                | "audit.exported"
        ) {
            self.require_mutation_role()?;
        }
        let actor = self.actor()?;
        Ok(self
            .store
            .append_audit(&actor, action, subject_type, subject_id, payload, now)?)
    }

    // ------------------------------------------------------------------
    // Employees and onboarding
    // ------------------------------------------------------------------

    pub fn create_employee(&mut self, input: CreateEmployeeInput) -> AppResult<Employee> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let mut employee = Employee::new(
            input.employee_no,
            input.full_name,
            input.job_title,
            input.org_unit,
            input.hire_date,
            now,
        );
        employee.email = input.email;
        employee.phone = input.phone;
        employee.ptkp_status = input.ptkp_status;
        employee.dependents = input.dependents;
        employee.jkk_risk_class = input.jkk_risk_class;
        employee.bank_name = input.bank_name;
        employee.bank_account = input.bank_account;
        employee.validate()?;
        // Named error instead of the raw UNIQUE-constraint store failure:
        // the UI maps codes to operator guidance, and a constraint
        // violation reads like data corruption.
        if self.store.employee_by_no(&employee.employee_no)?.is_some() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_EMPLOYEE_NO_EXISTS",
                format!(
                    "employee number {} already exists; choose a different number",
                    employee.employee_no
                ),
            )));
        }
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_employee(&employee)?;
            tx.append_audit(
                &actor,
                "employee.created",
                "employee",
                &employee.id.to_string(),
                serde_json::json!({
                    "employee_no": employee.employee_no,
                    "name": employee.full_name,
                    "org_unit": employee.org_unit,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(employee)
    }

    /// Import employees from a header CSV. All rows validate first; a single
    /// bad row returns errors and writes nothing. This is the Excel migration
    /// path a real HR team needs before the app is useful.
    /// Hard caps for CSV imports: the renderer passes the whole file as
    /// one string, so without bounds a huge payload exhausts memory
    /// before any row validation runs.
    fn check_csv_bounds(csv: &str) -> AppResult<()> {
        if csv.len() > 10 * 1024 * 1024 {
            return Err(AppError::Domain(DomainError::validation(
                "E_CSV_TOO_LARGE",
                "CSV imports are limited to 10 MB",
            )));
        }
        if csv.lines().count() > 50_000 {
            return Err(AppError::Domain(DomainError::validation(
                "E_CSV_TOO_LARGE",
                "CSV imports are limited to 50,000 rows",
            )));
        }
        Ok(())
    }

    pub fn import_employees_csv(&mut self, csv: &str) -> AppResult<EmployeeCsvOutcome> {
        let now = UtcInstant::now();
        // Bulk-create is employee administration, same lane as
        // `create_employee`: payroll seats must not mint employees
        // (including bank/NPWP/BPJS fields) through the import door.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        Self::check_csv_bounds(csv)?;
        // Keep raw line indices so reported error lines match the file
        // the operator sees, blank lines included.
        let mut lines = csv
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty());
        let (_, header) = lines.next().ok_or_else(|| {
            AppError::Domain(DomainError::validation("E_CSV_EMPTY", "CSV is empty"))
        })?;
        let delimiter = detect_csv_delimiter(header);
        let headers: Vec<String> = parse_csv_line_delim(header, delimiter)
            .into_iter()
            .map(|value| value.trim().trim_start_matches('\u{feff}').to_lowercase())
            .collect();
        let index = |name: &str| headers.iter().position(|header| header == name);
        let required = [
            "employee_no",
            "full_name",
            "job_title",
            "org_unit",
            "hire_date",
        ];
        let missing: Vec<&str> = required
            .iter()
            .copied()
            .filter(|name| index(name).is_none())
            .collect();
        if !missing.is_empty() {
            return Ok(EmployeeCsvOutcome {
                imported: 0,
                errors: vec![format!(
                    "missing required column(s): {}",
                    missing.join(", ")
                )],
            });
        }
        let mut employees = Vec::new();
        // Optional payroll-readiness columns (base_salary_sen,
        // allowance_sen, contract_kind, contract_end_date, leave_type,
        // entitlement_days): a migrated workforce must land
        // payroll-ready in one import, not as unpaid husks that block
        // the whole preview until hand-completed per person.
        let mut compensations: Vec<Option<Compensation>> = Vec::new();
        let mut contracts: Vec<Option<Contract>> = Vec::new();
        let mut entitlements: Vec<Option<LeaveBalance>> = Vec::new();
        let mut errors = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let leave_types_by_name: std::collections::BTreeMap<String, LeaveTypeId> = self
            .store
            .list_leave_types()?
            .into_iter()
            .map(|row| (row.name.trim().to_lowercase(), row.id))
            .collect();
        let operator_name = self.require_active_pub()?.operator_name.clone();
        for (raw_index, line) in lines {
            let line_number = raw_index - 1;
            let row = parse_csv_line_delim(line, delimiter);
            let value = |name: &str| {
                index(name)
                    .and_then(|position| row.get(position))
                    .map(|value| value.trim().to_owned())
                    .unwrap_or_default()
            };
            let employee_no = value("employee_no");
            if employee_no.is_empty() {
                errors.push(format!("line {}: employee_no is required", line_number + 2));
                continue;
            }
            if !seen.insert(employee_no.clone()) {
                errors.push(format!(
                    "line {}: duplicate employee_no {employee_no}",
                    line_number + 2
                ));
                continue;
            }
            if self.store.employee_by_no(&employee_no)?.is_some() {
                errors.push(format!(
                    "line {}: employee_no {employee_no} already exists",
                    line_number + 2
                ));
                continue;
            }
            let hire_date = match parse_import_date(&value("hire_date")) {
                Some(date) => date,
                None => {
                    errors.push(format!(
                        "line {}: hire_date must be YYYY-MM-DD, DD/MM/YYYY, or DD-MM-YYYY",
                        line_number + 2
                    ));
                    continue;
                }
            };
            let mut employee = Employee::new(
                employee_no,
                value("full_name"),
                value("job_title"),
                value("org_unit"),
                hire_date,
                now,
            );
            let optional = |name: &str| {
                let value = value(name);
                (!value.is_empty()).then_some(value)
            };
            employee.email = optional("email");
            employee.phone = optional("phone");
            employee.ptkp_status = optional("ptkp_status");
            // Invalid numerics are hard errors, never silent zeroes: a
            // typo must not quietly change PTKP dependents or JKK class
            // (both drive statutory contributions).
            let dependents_raw = value("dependents");
            match dependents_raw.parse::<u8>() {
                Ok(dependents) => employee.dependents = dependents,
                Err(_) if dependents_raw.is_empty() => employee.dependents = 0,
                Err(_) => {
                    errors.push(format!(
                        "line {}: dependents must be a number 0-255",
                        line_number + 2
                    ));
                    continue;
                }
            }
            let jkk_raw = value("jkk_risk_class");
            match jkk_raw.parse::<u8>() {
                Ok(class) => employee.jkk_risk_class = Some(class),
                Err(_) if jkk_raw.is_empty() => employee.jkk_risk_class = None,
                Err(_) => {
                    errors.push(format!(
                        "line {}: jkk_risk_class must be a number 0-255",
                        line_number + 2
                    ));
                    continue;
                }
            }
            employee.npwp = optional("npwp");
            employee.bank_name = optional("bank_name");
            employee.bank_account = optional("bank_account");
            employee.bpjs_kesehatan_no = optional("bpjs_kesehatan_no");
            employee.bpjs_ketenagakerjaan_no = optional("bpjs_ketenagakerjaan_no");
            if let Err(error) = employee.validate() {
                errors.push(format!("line {}: {error}", line_number + 2));
                continue;
            }
            // --- optional compensation (sen integers, never floats) ---
            let parse_sen = |name: &str| -> Result<Option<i64>, String> {
                let raw = value(name);
                if raw.is_empty() {
                    return Ok(None);
                }
                match raw.parse::<i64>() {
                    Ok(sen) if sen >= 0 => Ok(Some(sen)),
                    _ => Err(format!(
                        "line {}: {name} must be a non-negative integer (sen)",
                        line_number + 2
                    )),
                }
            };
            let (base_sen, allowance_sen) =
                match (parse_sen("base_salary_sen"), parse_sen("allowance_sen")) {
                    (Ok(base), Ok(allowance)) => (base, allowance),
                    (Err(message), _) | (_, Err(message)) => {
                        errors.push(message);
                        continue;
                    }
                };
            let compensation = match (base_sen, allowance_sen) {
                (None, None) => None,
                (Some(base), allowance) => {
                    match Compensation::new(
                        employee.id,
                        hire_date,
                        Money::from_sen(base),
                        Money::from_sen(allowance.unwrap_or(0)),
                        Money::ZERO,
                        operator_name.clone(),
                        now,
                    ) {
                        Ok(row) => Some(row),
                        Err(error) => {
                            errors.push(format!("line {}: {error}", line_number + 2));
                            continue;
                        }
                    }
                }
                (None, Some(_)) => {
                    errors.push(format!(
                        "line {}: base_salary_sen is required when allowance_sen is given",
                        line_number + 2
                    ));
                    continue;
                }
            };
            // --- optional contract ---
            let contract_raw = value("contract_kind").to_lowercase();
            let contract = if contract_raw.is_empty() {
                None
            } else {
                let kind = match contract_raw.as_str() {
                    "permanent" => ContractKind::Permanent,
                    "fixed_term" => ContractKind::FixedTerm,
                    "probation" => ContractKind::Probation,
                    "intern" => ContractKind::Intern,
                    _ => {
                        errors.push(format!(
                            "line {}: contract_kind must be permanent, fixed_term, probation, or intern",
                            line_number + 2
                        ));
                        continue;
                    }
                };
                let end_raw = value("contract_end_date");
                let end_date = if end_raw.is_empty() {
                    None
                } else {
                    match parse_import_date(&end_raw) {
                        Some(date) => Some(date),
                        None => {
                            errors.push(format!(
                                "line {}: contract_end_date must be YYYY-MM-DD, DD/MM/YYYY, or DD-MM-YYYY",
                                line_number + 2
                            ));
                            continue;
                        }
                    }
                };
                if kind == ContractKind::FixedTerm && end_date.is_none() {
                    errors.push(format!(
                        "line {}: contract_end_date is required for a fixed_term contract",
                        line_number + 2
                    ));
                    continue;
                }
                Some(Contract {
                    id: ContractId::new(),
                    employee_id: employee.id,
                    kind,
                    start_date: hire_date,
                    end_date,
                    status: ContractStatus::Active,
                    document_id: None,
                    created_at: now,
                })
            };
            // --- optional leave entitlement (named type must exist) ---
            let entitlement_type = value("leave_type");
            let entitlement_days_raw = value("entitlement_days");
            let entitlement = if entitlement_type.is_empty() && entitlement_days_raw.is_empty() {
                None
            } else if entitlement_type.is_empty() || entitlement_days_raw.is_empty() {
                errors.push(format!(
                    "line {}: leave_type and entitlement_days must be given together",
                    line_number + 2
                ));
                continue;
            } else {
                let Some(leave_type_id) = leave_types_by_name
                    .get(&entitlement_type.trim().to_lowercase())
                    .copied()
                else {
                    errors.push(format!(
                        "line {}: unknown leave_type {entitlement_type}",
                        line_number + 2
                    ));
                    continue;
                };
                match entitlement_days_raw.parse::<i32>() {
                    Ok(days) if (0..=365).contains(&days) => Some(LeaveBalance {
                        employee_id: employee.id,
                        leave_type_id,
                        year: hire_date.year(),
                        entitled_x2: days * 2,
                        adjustment_x2: 0,
                        used_x2: 0,
                        pending_x2: 0,
                    }),
                    _ => {
                        errors.push(format!(
                            "line {}: entitlement_days must be an integer 0-365",
                            line_number + 2
                        ));
                        continue;
                    }
                }
            };
            compensations.push(compensation);
            contracts.push(contract);
            entitlements.push(entitlement);
            employees.push(employee);
        }
        if !errors.is_empty() {
            return Ok(EmployeeCsvOutcome {
                imported: 0,
                errors,
            });
        }
        if employees.is_empty() {
            return Ok(EmployeeCsvOutcome {
                imported: 0,
                errors: vec!["no data rows found".into()],
            });
        }
        let actor = self.actor()?;
        let imported = employees.len();
        self.store.transact(|tx| {
            for (index, employee) in employees.iter().enumerate() {
                tx.save_employee(employee)?;
                if let Some(compensation) = &compensations[index] {
                    tx.save_compensation(compensation)?;
                }
                if let Some(contract) = &contracts[index] {
                    tx.save_contract(contract)?;
                }
                if let Some(balance) = &entitlements[index] {
                    tx.save_leave_balance(balance)?;
                }
                tx.append_audit(
                    &actor,
                    "employee.imported",
                    "employee",
                    &employee.id.to_string(),
                    serde_json::json!({
                        "employee_no": employee.employee_no,
                        "name": employee.full_name,
                        "org_unit": employee.org_unit,
                        "source": "csv",
                        "compensation": compensations[index].is_some(),
                        "contract": contracts[index].is_some(),
                        "entitlement": entitlements[index].is_some(),
                    }),
                    now,
                )?;
            }
            Ok(())
        })?;
        Ok(EmployeeCsvOutcome {
            imported,
            errors: Vec::new(),
        })
    }

    pub fn set_compensation(&mut self, input: SetCompensationInput) -> AppResult<Compensation> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        let now = UtcInstant::now();
        let operator_name = self.require_active()?.operator_name.clone();
        // Corrections effective on/before the exit date stay possible
        // (final-pay reproducibility is date-based); new pay terms
        // starting after exit are refused.
        let employee = self.store.employee(input.employee_id)?;
        if employee.status == hragents_core::people::EmploymentStatus::Exited
            && employee
                .end_date
                .is_none_or(|end| input.effective_from > end)
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_EMPLOYEE_EXITED",
                "this employee has exited; compensation cannot be changed for dates after employment ended",
            )));
        }
        let compensation = Compensation::new(
            input.employee_id,
            input.effective_from,
            Money::from_sen(input.base_salary),
            Money::from_sen(input.fixed_allowances),
            Money::from_sen(input.variable_allowances),
            operator_name,
            now,
        )?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_compensation(&compensation)?;
            tx.append_audit(
                &actor,
                "compensation.saved",
                "employee",
                &input.employee_id.to_string(),
                serde_json::json!({
                    "effective_from": input.effective_from.to_string(),
                    "base_salary_sen": input.base_salary,
                    "fixed_allowances_sen": input.fixed_allowances,
                    "variable_allowances_sen": input.variable_allowances,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(compensation)
    }

    pub fn list_compensations(&mut self, employee_id: EmployeeId) -> AppResult<Vec<Compensation>> {
        self.require_read()?;
        let rows = self.store.list_compensations(employee_id)?;
        // Same audited-read policy as `compensation_for`: bulk salary
        // reads leave a receipt (count only, never amounts).
        self.append_audit(
            "compensation.list_viewed",
            "employee",
            &employee_id.to_string(),
            serde_json::json!({"rows": rows.len()}),
            UtcInstant::now(),
        )?;
        Ok(rows)
    }

    pub fn compensation_for(
        &mut self,
        employee_id: EmployeeId,
        on: BusinessDate,
    ) -> AppResult<Option<Compensation>> {
        self.require_read()?;
        let compensation = self.store.compensation_for(employee_id, on)?;
        // Compensation is the most sensitive read in the product: audit it
        // like payslip views (actor + subject + effective date only, no amounts).
        self.append_audit(
            "compensation.viewed",
            "employee",
            &employee_id.to_string(),
            serde_json::json!({"effective_on": on.to_string(), "found": compensation.is_some()}),
            UtcInstant::now(),
        )?;
        Ok(compensation)
    }

    /// The company payroll path. The preview is rebuilt server-side; a decision
    /// can only confirm or reject attendance-derived amounts, never change a
    /// salary, working day, leave balance, or service month.
    pub fn compute_payroll_from_preview(
        &mut self,
        kind: PayrollKind,
        period: BusinessDate,
        decisions: Vec<PayrollDecision>,
    ) -> AppResult<PayrollView> {
        // Maker seat only: an approver must never prepare a run through
        // the preview path (parity with `compute_payroll`). Without this,
        // seat separation depended on a second operator existing.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        self.require_active()?;
        let preview = self.payroll_preview_for_kind_fresh(period, kind)?;
        // The preview lists unpriceable employees instead of failing;
        // compute is where the roster must be complete — a run that
        // silently excludes people who expected pay is the failure
        // mode this gate exists to prevent.
        if !preview.incomplete.is_empty() {
            let names: Vec<String> = preview
                .incomplete
                .iter()
                .map(|item| format!("{} ({})", item.full_name, item.reasons.join(", ")))
                .collect();
            return Err(AppError::Domain(DomainError::validation(
                "E_PAYROLL_INCOMPLETE",
                format!(
                    "complete these employee records before computing payroll: {}",
                    names.join("; ")
                ),
            )));
        }
        let (policy, confirmed) = self.thr_policy_state()?;
        let (thr_pph21_withhold, thr_pph21_confirmed) = self.thr_pph21_state()?;
        if kind == PayrollKind::Thr && !confirmed {
            return Err(AppError::Domain(DomainError::validation(
                "E_THR_POLICY_REQUIRED",
                "confirm whether absence prorates THR before running a THR payroll",
            )));
        }
        if kind == PayrollKind::Thr && !thr_pph21_confirmed {
            return Err(AppError::Domain(DomainError::validation(
                "E_THR_PPH21_POLICY_REQUIRED",
                "confirm whether THR withholds PPh 21 before running a THR payroll",
            )));
        }
        self.require_reviews_for_compute(kind, period)?;
        let mut by_employee = BTreeMap::new();
        for decision in decisions {
            if by_employee.insert(decision.employee_id, decision).is_some() {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_DUPLICATE_DECISION",
                    "an employee has more than one payroll decision",
                )));
            }
        }
        let mut inputs = Vec::with_capacity(preview.lines.len());
        let mut applied = Vec::new();
        let mut operator_inputs = Vec::with_capacity(preview.lines.len());
        for line in &preview.lines {
            let decision = by_employee.remove(&line.input.employee_id);
            if line.requires_confirmation && decision.is_none() {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_CONFIRMATION_REQUIRED",
                    format!(
                        "confirm the attendance advisory for {} before running payroll",
                        line.input.employee_name
                    ),
                )));
            }
            let deduct = decision
                .as_ref()
                .map_or(0, |decision| decision.deduct_missing_checkin_x2);
            let overtime = decision
                .as_ref()
                .map_or(0, |decision| decision.approved_overtime_minutes);
            let note = decision
                .as_ref()
                .map_or("", |decision| decision.note.trim());
            if deduct < 0 || deduct > line.missing_checkin_x2 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_DEDUCTION",
                    format!(
                        "{}: deduct between 0 and {} missing half-day(s)",
                        line.input.employee_name, line.missing_checkin_x2
                    ),
                )));
            }
            if overtime < 0 || overtime > line.proposed_overtime_minutes {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_OVERTIME",
                    format!(
                        "{}: approved overtime must be between 0 and {} minute(s)",
                        line.input.employee_name, line.proposed_overtime_minutes
                    ),
                )));
            }
            let manual = decision.as_ref();
            let bonus = manual.map_or(0, |decision| decision.bonus);
            let additional = manual.map_or(0, |decision| decision.additional_allowance);
            let other = manual.map_or(0, |decision| decision.other_deductions);
            let loan_deduction = manual.map_or(0, |decision| decision.loan_deduction);
            let loan_id = manual.and_then(|decision| decision.loan_id);
            let severance = manual.map_or(0, |decision| decision.severance_pay);
            let unused_leave = manual.map_or(0, |decision| decision.unused_leave_days_x2);
            let leave_per_day = manual.map_or(0, |decision| decision.leave_payout_per_day);
            let leave_divisor = manual
                .map(|decision| decision.leave_payout_divisor_days)
                .filter(|value| *value > 0)
                .unwrap_or(line.input.leave_payout_divisor_days);
            for (label, amount) in [
                ("bonus", bonus),
                ("additional allowance", additional),
                ("other deductions", other),
                ("loan deduction", loan_deduction),
                ("severance", severance),
                ("leave payout day rate", leave_per_day),
            ] {
                if amount < 0 {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_PAYROLL_NEGATIVE_INPUT",
                        format!("{}: {label} cannot be negative", line.input.employee_name),
                    )));
                }
            }
            if unused_leave < 0 || unused_leave > line.unused_leave_x2 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_LEAVE_PAYOUT",
                    format!(
                        "{}: unused leave must be between 0 and {} half-day(s)",
                        line.input.employee_name, line.unused_leave_x2
                    ),
                )));
            }
            if kind != PayrollKind::Final
                && (severance > 0 || unused_leave > 0 || leave_per_day > 0)
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_KIND_INPUT",
                    format!(
                        "{}: severance and leave payout are only allowed on a final settlement",
                        line.input.employee_name
                    ),
                )));
            }
            if kind == PayrollKind::Thr && (bonus > 0 || additional > 0) {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_KIND_INPUT",
                    format!(
                        "{}: bonus and additional allowance are not part of a THR run",
                        line.input.employee_name
                    ),
                )));
            }
            if kind == PayrollKind::Adjustment && (loan_deduction > 0 || loan_id.is_some()) {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_KIND_INPUT",
                    format!(
                        "{}: loan repayments are excluded from adjustment runs; correct the loan through a new monthly run instead",
                        line.input.employee_name
                    ),
                )));
            }
            let mut input = line.input.clone();
            if loan_deduction > 0 {
                let loan_id = loan_id.or(line.active_loan_id).ok_or_else(|| {
                    AppError::Domain(DomainError::validation(
                        "E_LOAN_REQUIRED",
                        format!(
                            "{}: select the loan that this deduction repays",
                            line.input.employee_name
                        ),
                    ))
                })?;
                let loan = self.store.loan(loan_id)?;
                if loan.employee_id != line.input.employee_id {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_LOAN_EMPLOYEE",
                        format!(
                            "{}: the selected loan belongs to another employee",
                            line.input.employee_name
                        ),
                    )));
                }
                if loan.start_date > period.end_of_month() {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_LOAN_START",
                        format!(
                            "{}: the selected loan starts after this payroll period",
                            line.input.employee_name
                        ),
                    )));
                }
                if loan.status != hragents_core::loans::LoanStatus::Active {
                    return Err(AppError::Domain(DomainError::conflict(
                        "E_LOAN_CLOSED",
                        format!(
                            "{}: the selected loan is already closed",
                            line.input.employee_name
                        ),
                    )));
                }
                if Money::from_sen(loan_deduction) > loan.outstanding {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_LOAN_OVERPAYMENT",
                        format!(
                            "{}: the loan deduction exceeds the outstanding balance {}",
                            line.input.employee_name, loan.outstanding
                        ),
                    )));
                }
            } else if loan_id.is_some() {
                return Err(AppError::Domain(DomainError::validation(
                    "E_LOAN_DEDUCTION",
                    format!(
                        "{}: a loan was selected without a deduction",
                        line.input.employee_name
                    ),
                )));
            }
            let requires_note = deduct > 0
                || overtime > 0
                || bonus > 0
                || additional > 0
                || other > 0
                || loan_deduction > 0
                || severance > 0
                || unused_leave > 0
                || leave_per_day > 0;
            if requires_note && note.len() < 10 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_NOTE",
                    format!(
                        "{}: a manual payroll input needs a reason of at least 10 characters",
                        line.input.employee_name
                    ),
                )));
            }
            input.bonus = Money::from_sen(bonus);
            input.additional_allowance = Money::from_sen(additional);
            input.other_deductions = Money::from_sen(other);
            input.loan_deduction = Money::from_sen(loan_deduction);
            input.severance_pay = Money::from_sen(severance);
            input.unused_leave_days_x2 = unused_leave;
            input.leave_payout_per_day = if leave_per_day > 0 {
                Money::from_sen(leave_per_day)
            } else if unused_leave > 0 {
                line.leave_payout_per_day
            } else {
                Money::ZERO
            };
            input.leave_payout_divisor_days = leave_divisor;
            input.thr_pph21_withhold = thr_pph21_withhold;
            // THR absence proration counts only unpaid-leave absences
            // (plus the operator-confirmed deduction): days before hire or
            // after exit are not absences. The proration denominator is
            // the employee's eligible workdays, not the full month.
            let deterministic_x2 = if kind == PayrollKind::Thr {
                input.working_days = line.eligible_workdays;
                i64::from(line.unpaid_leave_x2)
            } else {
                i64::from(input.absence_days) * 2 + i64::from(input.absence_half_days)
            };
            let total_x2 = deterministic_x2 + i64::from(deduct);
            if total_x2 > i64::from(input.working_days) * 2 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_ABSENCE",
                    format!(
                        "{}: the confirmed deduction exceeds the period's working days",
                        line.input.employee_name
                    ),
                )));
            }
            input.absence_days = u32::try_from(total_x2 / 2).unwrap_or(u32::MAX);
            input.absence_half_days = u32::try_from(total_x2 % 2).unwrap_or(0);
            input.overtime_minutes = overtime;
            input.thr_absence_proration = policy == "prorate_by_absence";
            if !note.is_empty() {
                input.note = Some(note.to_owned());
            }
            operator_inputs.push(PayrollOperatorInput {
                employee_id: Some(line.input.employee_id),
                bonus: input.bonus,
                additional_allowance: input.additional_allowance,
                other_deductions: input.other_deductions,
                loan_deduction: input.loan_deduction,
                loan_id,
                severance_pay: input.severance_pay,
                unused_leave_days_x2: input.unused_leave_days_x2,
                leave_payout_per_day: input.leave_payout_per_day,
                note: input.note.clone(),
            });
            if let Some(decision) = decision {
                applied.push(decision);
            }
            inputs.push(input);
        }
        if !by_employee.is_empty() {
            let ids = by_employee
                .keys()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(AppError::Domain(DomainError::validation(
                "E_PAYROLL_UNKNOWN_EMPLOYEE",
                format!("payroll decisions reference unknown employee(s): {ids}"),
            )));
        }
        self.compute_payroll_with_confirmations(
            kind,
            period,
            PayrollRunRequest {
                inputs,
                operator_inputs,
                confirmations: &applied,
                thr_policy: Some(&policy),
                thr_pph21_withhold: Some(thr_pph21_withhold),
            },
        )
    }

    fn thr_policy_state(&self) -> AppResult<(String, bool)> {
        let policy = self
            .store()
            .setting("payroll.thr_policy")?
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| "no_absence_proration".to_owned());
        if !matches!(
            policy.as_str(),
            "no_absence_proration" | "prorate_by_absence"
        ) {
            return Err(AppError::Domain(DomainError::validation(
                "E_THR_POLICY",
                "payroll.thr_policy must be no_absence_proration or prorate_by_absence",
            )));
        }
        let confirmed = self
            .store()
            .setting("payroll.thr_policy_confirmed")?
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        Ok((policy, confirmed))
    }

    /// Confirm the THR policy once. The choice is consequential, so the caller
    /// must reauthenticate and the change is audited in the same transaction.
    pub fn set_thr_policy(&mut self, policy: &str) -> AppResult<()> {
        // A consequential company policy: checker/full-access lanes only.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        self.require_reauth()?;
        if !matches!(policy, "no_absence_proration" | "prorate_by_absence") {
            return Err(AppError::Domain(DomainError::validation(
                "E_THR_POLICY",
                "policy must be no_absence_proration or prorate_by_absence",
            )));
        }
        let actor = self.actor()?;
        let now = UtcInstant::now();
        let policy_value = serde_json::json!(policy);
        let confirmed = serde_json::json!(true);
        self.store.transact(|tx| {
            tx.set_setting("payroll.thr_policy", &policy_value, now)?;
            tx.set_setting("payroll.thr_policy_confirmed", &confirmed, now)?;
            tx.append_audit(
                &actor,
                "payroll.thr_policy_set",
                "setting",
                "payroll.thr_policy",
                serde_json::json!({"policy": policy}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    fn thr_pph21_state(&self) -> AppResult<(bool, bool)> {
        let withhold = self
            .store()
            .setting("payroll.thr_pph21_withhold")?
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        let confirmed = self
            .store()
            .setting("payroll.thr_pph21_confirmed")?
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        Ok((withhold, confirmed))
    }

    /// Confirm whether THR withholds PPh 21 at the TER rate. Deferring is
    /// allowed, but it is a named policy choice because it shifts the tax to
    /// the annual reconciliation.
    pub fn set_thr_pph21_policy(&mut self, withhold: bool) -> AppResult<()> {
        // Same checker/full-access lane as `set_thr_policy`: a preparer
        // must not choose an annual-tax-deferring policy unilaterally.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        self.require_reauth()?;
        let actor = self.actor()?;
        let now = UtcInstant::now();
        self.store.transact(|tx| {
            tx.set_setting(
                "payroll.thr_pph21_withhold",
                &serde_json::json!(withhold),
                now,
            )?;
            tx.set_setting("payroll.thr_pph21_confirmed", &serde_json::json!(true), now)?;
            tx.append_audit(
                &actor,
                "payroll.thr_pph21_policy_set",
                "setting",
                "payroll.thr_pph21_withhold",
                serde_json::json!({"withhold": withhold}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn create_contract(&mut self, input: CreateContractInput) -> AppResult<Contract> {
        let now = UtcInstant::now();
        // Contracts are durable employment terms (and payroll inputs):
        // same lane as employee creation.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        self.store.employee(input.employee_id)?;
        let kind = match input.kind.as_str() {
            "permanent" => ContractKind::Permanent,
            "fixed_term" => ContractKind::FixedTerm,
            "probation" => ContractKind::Probation,
            "intern" => ContractKind::Intern,
            other => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_CONTRACT_KIND",
                    format!("unknown contract kind {other}"),
                )));
            }
        };
        if input.end_date.is_some_and(|end| end < input.start_date) {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONTRACT_DATES",
                "contract end date cannot precede the start date",
            )));
        }
        let mut contract = Contract {
            id: hragents_core::ids::ContractId::new(),
            employee_id: input.employee_id,
            kind,
            start_date: input.start_date,
            end_date: input.end_date,
            status: ContractStatus::Draft,
            document_id: None,
            created_at: now,
        };
        contract.activate()?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_contract(&contract)?;
            tx.append_audit(
                &actor,
                "contract.created",
                "contract",
                &contract.id.to_string(),
                serde_json::json!({
                    "employee_id": contract.employee_id.to_string(),
                    "kind": contract.kind,
                    "start_date": contract.start_date.to_string(),
                    "end_date": contract.end_date.map(|date| date.to_string()),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(contract)
    }

    pub fn list_contracts(&self, employee_id: Option<EmployeeId>) -> AppResult<Vec<Contract>> {
        self.require_read()?;
        let mut contracts = self.store.list_contracts()?;
        if let Some(employee_id) = employee_id {
            contracts.retain(|contract| contract.employee_id == employee_id);
        }
        Ok(contracts)
    }

    pub fn terminate_contract(
        &mut self,
        id: hragents_core::ids::ContractId,
        on: BusinessDate,
    ) -> AppResult<Contract> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let mut contract = self
            .store
            .list_contracts()?
            .into_iter()
            .find(|contract| contract.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "contract",
                    id: id.to_string(),
                })
            })?;
        contract.terminate(on)?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_contract(&contract)?;
            tx.append_audit(
                &actor,
                "contract.terminated",
                "contract",
                &contract.id.to_string(),
                serde_json::json!({
                    "employee_id": contract.employee_id.to_string(),
                    "on": on.to_string(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(contract)
    }

    pub fn update_employee(
        &mut self,
        id: EmployeeId,
        input: UpdateEmployeeInput,
    ) -> AppResult<Employee> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let mut employee = self.store.employee(id)?;
        if employee.version != input.version {
            return Err(AppError::Domain(DomainError::conflict(
                "E_EMPLOYEE_VERSION",
                "this record changed since it was opened; reopen it and try again",
            )));
        }
        let status = match input.status.as_str() {
            "active" => hragents_core::people::EmploymentStatus::Active,
            "probation" => hragents_core::people::EmploymentStatus::Probation,
            "notice" => hragents_core::people::EmploymentStatus::Notice,
            "exited" => hragents_core::people::EmploymentStatus::Exited,
            other => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_EMPLOYEE_STATUS",
                    format!("unknown employment status {other}"),
                )));
            }
        };
        // Exiting is a gated lifecycle event (reauth + approved final run),
        // never a plain field edit. Already-exited records pass through so
        // unrelated corrections stay possible.
        if status == hragents_core::people::EmploymentStatus::Exited
            && employee.status != hragents_core::people::EmploymentStatus::Exited
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_EXIT_VIA_OFFBOARDING",
                "employees exit only through the offboarding flow (People → Offboarding), which requires re-authentication and an approved final payroll run",
            )));
        }
        employee.employee_no = input.employee_no;
        employee.full_name = input.full_name;
        employee.preferred_name = input.preferred_name;
        employee.email = input.email;
        employee.phone = input.phone;
        employee.job_title = input.job_title;
        employee.org_unit = input.org_unit;
        employee.manager_id = input
            .manager_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map(|value| {
                value.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation("E_MANAGER", "invalid manager id"))
                })
            })
            .transpose()?;
        // Manager must exist, not be the employee themselves, and the
        // chain must stay acyclic (corporate org trees break reports
        // otherwise). Walk at most 64 hops.
        if let Some(manager_id) = employee.manager_id {
            if manager_id == employee.id {
                return Err(AppError::Domain(DomainError::validation(
                    "E_MANAGER_SELF",
                    "an employee cannot be their own manager",
                )));
            }
            let mut cursor = Some(manager_id);
            let mut hops = 0usize;
            while let Some(current) = cursor {
                hops += 1;
                if hops > 64 || current == employee.id {
                    return Err(AppError::Domain(DomainError::conflict(
                        "E_MANAGER_CYCLE",
                        "the manager chain would contain a cycle",
                    )));
                }
                let manager = self.store.employee(current).map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_MANAGER_NOT_FOUND",
                        "the selected manager does not exist",
                    ))
                })?;
                cursor = manager.manager_id;
            }
        }
        // Assigned shift must exist; empty clears back to the company default.
        employee.shift_id = match input
            .shift_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            None => None,
            Some(raw) => {
                let shift_id: ShiftId = raw.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation("E_SHIFT", "invalid shift id"))
                })?;
                if !self
                    .store
                    .list_shifts()?
                    .iter()
                    .any(|shift| shift.id == shift_id)
                {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_SHIFT_NOT_FOUND",
                        "the selected shift does not exist",
                    )));
                }
                Some(shift_id)
            }
        };
        employee.status = status;
        employee.hire_date = input.hire_date;
        employee.end_date = input.end_date;
        employee.birth_date = input.birth_date;
        employee.ptkp_status = input.ptkp_status;
        employee.dependents = input.dependents;
        employee.jkk_risk_class = input.jkk_risk_class;
        employee.npwp = input.npwp;
        employee.bank_name = input.bank_name;
        employee.bank_account = input.bank_account;
        employee.bpjs_kesehatan_no = input.bpjs_kesehatan_no;
        employee.bpjs_ketenagakerjaan_no = input.bpjs_ketenagakerjaan_no;
        employee.updated_at = now;
        employee.version += 1;
        employee.validate()?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_employee(&employee)?;
            tx.append_audit(
                &actor,
                "employee.updated",
                "employee",
                &employee.id.to_string(),
                serde_json::json!({
                    "employee_no": employee.employee_no,
                    "status": employee.status.as_str(),
                    "version": employee.version,
                    "payroll_profile": {
                        "ptkp": employee.ptkp_status,
                        "dependents": employee.dependents,
                        "jkk": employee.jkk_risk_class,
                        "npwp": employee.npwp.is_some(),
                        "bank": employee.bank_name,
                        "bank_account": employee.bank_account.is_some(),
                        "bpjs_kesehatan": employee.bpjs_kesehatan_no.is_some(),
                        "bpjs_ketenagakerjaan": employee.bpjs_ketenagakerjaan_no.is_some(),
                    }
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(employee)
    }

    pub fn employee(&self, id: EmployeeId) -> AppResult<Employee> {
        self.require_read()?;
        Ok(self.store.employee(id)?)
    }

    pub fn list_employees(&self) -> AppResult<Vec<Employee>> {
        self.require_read()?;
        Ok(self.store.list_employees()?)
    }

    pub fn list_employees_page(&self, limit: usize, offset: usize) -> AppResult<Page<Employee>> {
        self.require_read()?;
        let limit = limit.clamp(1, 1_000);
        let (items, total) = self.store.list_employees_paged(limit, offset)?;
        Ok(Page {
            items,
            total,
            limit,
            offset,
        })
    }

    pub fn search_employees(&self, query: &str, limit: usize) -> AppResult<Vec<Employee>> {
        self.require_read()?;
        // Clamp like `list_employees_page`: an unclamped `usize::MAX` limit
        // wraps negative in SQL, where LIMIT -1 means "no limit".
        let limit = limit.clamp(1, 1_000);
        Ok(self.store.search_employees(query, limit)?)
    }

    pub fn start_onboarding(
        &mut self,
        employee_id: EmployeeId,
        template: Option<&str>,
    ) -> AppResult<OnboardingPlan> {
        let now = UtcInstant::now();
        self.require_active()?;
        let employee = self.store.employee(employee_id)?;
        let template = template.unwrap_or("Standard onboarding");
        let steps = default_onboarding_steps(template);
        let plan = OnboardingPlan::start(employee.id, template, steps, now)?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_onboarding_plan(&plan)?;
            tx.append_audit(
                &actor,
                "onboarding.started",
                "onboarding_plan",
                &plan.id.to_string(),
                serde_json::json!({
                    "employee_id": employee.id.to_string(),
                    "employee_name": employee.full_name,
                    "steps": plan.steps.len(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(plan)
    }

    pub fn onboarding_for(&self, employee_id: EmployeeId) -> AppResult<Option<OnboardingPlan>> {
        self.require_read()?;
        Ok(self.store.onboarding_plan_for(employee_id)?)
    }

    pub fn complete_onboarding_step(
        &mut self,
        employee_id: EmployeeId,
        step_key: &str,
    ) -> AppResult<OnboardingPlan> {
        let now = UtcInstant::now();
        let actor_name = {
            let session = self.require_active()?;
            session.operator_name.clone()
        };
        let mut plan = self
            .store
            .onboarding_plan_for(employee_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "onboarding_plan",
                    id: employee_id.to_string(),
                })
            })?;
        plan.complete_step(step_key, &actor_name, now)?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_onboarding_plan(&plan)?;
            tx.append_audit(
                &actor,
                "onboarding.step_completed",
                "onboarding_plan",
                &plan.id.to_string(),
                serde_json::json!({"employee_id": employee_id.to_string(), "step": step_key}),
                now,
            )?;
            Ok(())
        })?;
        Ok(plan)
    }

    /// Skip one onboarding step with a mandatory reason. Skipped required
    /// steps count toward completion exactly like the completion path —
    /// the reason is the audit trail for why the step did not happen.
    pub fn skip_onboarding_step(
        &mut self,
        employee_id: EmployeeId,
        step_key: &str,
        reason: &str,
    ) -> AppResult<OnboardingPlan> {
        let now = UtcInstant::now();
        self.require_active()?;
        let mut plan = self
            .store
            .onboarding_plan_for(employee_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "onboarding_plan",
                    id: employee_id.to_string(),
                })
            })?;
        plan.skip_step(step_key, reason, now)?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_onboarding_plan(&plan)?;
            tx.append_audit(
                &actor,
                "onboarding.step_skipped",
                "onboarding_plan",
                &plan.id.to_string(),
                serde_json::json!({
                    "employee_id": employee_id.to_string(),
                    "step": step_key,
                    "reason": reason.trim(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(plan)
    }

    // ------------------------------------------------------------------
    // Documents
    // ------------------------------------------------------------------

    pub fn upload_document(
        &mut self,
        owner_type: DocumentOwnerType,
        owner_id: &str,
        filename: &str,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> AppResult<Document> {
        self.upload_document_with_expiry(owner_type, owner_id, filename, mime_type, bytes, None)
    }

    pub fn upload_document_with_expiry(
        &mut self,
        owner_type: DocumentOwnerType,
        owner_id: &str,
        filename: &str,
        mime_type: &str,
        bytes: Vec<u8>,
        expires_on: Option<BusinessDate>,
    ) -> AppResult<Document> {
        let now = UtcInstant::now();
        self.require_active()?;
        if bytes.is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_EMPTY",
                "the selected file is empty",
            )));
        }
        if bytes.len() > 25 * 1024 * 1024 {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_TOO_LARGE",
                "documents are limited to 25 MB",
            )));
        }
        let mut candidate_owner: Option<CandidateId> = None;
        match owner_type {
            DocumentOwnerType::Employee => {
                let employee_id: EmployeeId = owner_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation("E_OWNER", "invalid employee owner"))
                })?;
                self.store.employee(employee_id)?;
            }
            DocumentOwnerType::Candidate => {
                let candidate_id: CandidateId = owner_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_OWNER",
                        "invalid candidate owner",
                    ))
                })?;
                self.store.candidate(candidate_id)?;
                candidate_owner = Some(candidate_id);
            }
            DocumentOwnerType::PayrollRun => {
                // A payroll document must point at a real run; arbitrary
                // owner strings previously created orphan documents.
                let run_id: hragents_core::ids::PayrollRunId = owner_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_OWNER",
                        "invalid payroll run owner",
                    ))
                })?;
                self.store.payroll_run(run_id)?;
            }
            // Company documents attach to the singleton company row, so
            // there is no per-id existence to validate.
            DocumentOwnerType::Company => {}
        }
        let safe_name = std::path::Path::new(filename)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("document");
        let extension = std::path::Path::new(safe_name)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .map(|ext| format!(".{}", ext.to_lowercase()))
            .unwrap_or_default();
        let id = DocumentId::new();
        let stored_name = format!("{id}{extension}");
        let path = self.documents_dir.join(&stored_name);
        let on_disk = match &self.document_key {
            Some(key) => document_crypto::encrypt(key, &bytes)?,
            None => bytes.clone(),
        };
        // Durable staging write: the blob is fsynced and atomically
        // renamed into place before the row commits, so a crash can
        // never leave a torn blob behind a committed document row.
        hragents_store::security::write_blob_durably(&path, &on_disk).map_err(AppError::Export)?;
        let document = Document {
            id,
            owner_type,
            owner_id: owner_id.to_owned(),
            filename: safe_name.to_owned(),
            mime_type: mime_type.to_owned(),
            sha256: hragents_core::audit::hex_sha256(&bytes),
            size_bytes: bytes.len() as i64,
            status: DocumentStatus::Pending,
            expires_on,
            uploaded_at: now,
            verified_at: None,
            verified_by: None,
            rejection_reason: None,
            tags: Vec::new(),
        };
        let actor = self.actor()?;
        let storage_path = path.display().to_string();
        // Candidate uploads must join the denormalized document list
        // (import/paste paths do; delete cleans it) or DCK/export miss the
        // document. Loaded pre-transaction: StoreTx has no candidate read.
        let candidate_link = candidate_owner
            .map(|candidate_id| self.store.candidate(candidate_id))
            .transpose()?
            .filter(|candidate| !candidate.document_ids.contains(&id))
            .map(|mut candidate| {
                candidate.document_ids.push(id);
                candidate
            });
        if let Err(error) = self.store.transact(|tx| {
            // Document row first: candidate_documents references it.
            tx.save_document(&document, &storage_path)?;
            if let Some(candidate) = &candidate_link {
                tx.save_candidate(candidate)?;
            }
            tx.append_audit(
                &actor,
                "document.uploaded",
                "document",
                &document.id.to_string(),
                serde_json::json!({
                    "filename": document.filename,
                    "mime_type": document.mime_type,
                    "size_bytes": document.size_bytes,
                    "sha256": document.sha256,
                    "owner_type": format!("{owner_type:?}"),
                    "owner_id": owner_id,
                }),
                now,
            )?;
            Ok(())
        }) {
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(document)
    }

    /// Delete one document: row + blob (post-commit effect) + audit in
    /// one transaction, with a mandatory reason. Reference guards keep
    /// the vault consistent: interview transcripts are evidence and
    /// can never be deleted here; an offer letter may only be deleted
    /// before the offer is sent (later states keep it as the signed
    /// record). Candidate denormalized document lists are cleaned in
    /// the same transaction.
    pub fn delete_document(&mut self, document_id: DocumentId, reason: &str) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        if reason.trim().chars().count() < 5 {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_DELETE_REASON",
                "deleting a document needs a reason of at least 5 characters",
            )));
        }
        let document = self.store().document(document_id)?;
        let path = self.store().document_path(document_id)?;
        let mut candidate_update: Option<hragents_core::hiring::Candidate> = None;
        let mut offer_updates: Vec<hragents_core::hiring_comms::Offer> = Vec::new();
        if document.owner_type == DocumentOwnerType::Candidate {
            let candidate_id: CandidateId = document.owner_id.parse().map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_OWNER",
                    "invalid candidate owner",
                ))
            })?;
            let mut candidate = self.store().candidate(candidate_id)?;
            for application in self.store().applications_for_candidate(candidate_id)? {
                for view in self.list_interview_sessions(application.id)? {
                    if view.session.transcript_document_id == Some(document_id) {
                        return Err(AppError::Domain(DomainError::conflict(
                            "E_DOCUMENT_IN_USE",
                            "this document is an interview transcript; transcripts are evidence and cannot be deleted",
                        )));
                    }
                }
                for mut offer in self.store().list_offers(Some(application.id))? {
                    if offer.letter_document_id == Some(document_id) {
                        if matches!(
                            offer.status,
                            hragents_core::hiring_comms::OfferStatus::Sent
                                | hragents_core::hiring_comms::OfferStatus::Accepted
                                | hragents_core::hiring_comms::OfferStatus::Declined
                                | hragents_core::hiring_comms::OfferStatus::Expired
                        ) {
                            return Err(AppError::Domain(DomainError::conflict(
                                "E_DOCUMENT_IN_USE",
                                "this document is the letter of an offer that has already been sent; it is part of the signed record",
                            )));
                        }
                        offer.letter_document_id = None;
                        offer_updates.push(offer);
                    }
                }
            }
            if candidate.document_ids.contains(&document_id) {
                candidate.document_ids.retain(|id| *id != document_id);
                candidate_update = Some(candidate);
            }
        }
        let actor = self.actor()?;
        let subject_id = document_id.to_string();
        let filename = document.filename.clone();
        let owner_type_label = format!("{:?}", document.owner_type);
        let owner_id = document.owner_id.clone();
        let reason = reason.trim().to_owned();
        self.store_mut().transact(|tx| {
            if let Some(candidate) = &candidate_update {
                tx.save_candidate(candidate)?;
            }
            for offer in &offer_updates {
                tx.save_offer(offer)?;
            }
            tx.delete_document(document_id)?;
            tx.enqueue_effect(
                hragents_store::EFFECT_DELETE_DOCUMENTS,
                &serde_json::json!({
                    "paths": [path],
                    "document_id": subject_id,
                }),
                now,
            )?;
            tx.append_audit(
                &actor,
                "document.deleted",
                "document",
                &subject_id,
                serde_json::json!({
                    "filename": filename,
                    "reason": reason,
                    "owner_type": owner_type_label,
                    "owner_id": owner_id,
                }),
                now,
            )?;
            Ok(())
        })?;
        if let Err(error) = self.drain_pending_effects(now) {
            hragents_core::logging::warn(
                "documents",
                &format!("post-delete blob removal deferred (will retry): {error:?}"),
            );
        }
        Ok(())
    }

    pub fn list_documents(
        &self,
        owner_type: DocumentOwnerType,
        owner_id: &str,
    ) -> AppResult<Vec<Document>> {
        self.require_read()?;
        Ok(self.store.list_documents(owner_type, owner_id)?)
    }

    /// Company-wide document search: full-text when a query is given
    /// (filenames and extracted text), newest-first otherwise. Backs the
    /// global Documents vault.
    pub fn search_all_documents(&self, query: &str, limit: usize) -> AppResult<Vec<Document>> {
        self.search_documents_filtered(query, limit, None, None, None)
    }

    /// Vault search with server-side owner/status/expiry filters (applied
    /// before the limit, unlike client-side filtering of a capped page).
    pub fn search_documents_filtered(
        &self,
        query: &str,
        limit: usize,
        owner_type: Option<DocumentOwnerType>,
        status: Option<&str>,
        expires_before: Option<&str>,
    ) -> AppResult<Vec<Document>> {
        self.require_read()?;
        let limit = limit.clamp(1, 500);
        Ok(self.store.search_all_documents_filtered(
            query.trim(),
            limit,
            owner_type,
            status,
            expires_before,
        )?)
    }

    /// Read and decrypt one document file. Every consumer of stored document
    /// bytes goes through this helper so an encrypted install and a plaintext
    /// test harness behave the same way.
    pub(crate) fn decode_document_file(&self, path: &str) -> AppResult<Vec<u8>> {
        let stored = std::fs::read(path)
            .map_err(|error| AppError::Export(format!("read document: {error}")))?;
        Ok(match &self.document_key {
            Some(current) => match document_crypto::decrypt(current, &stored) {
                Ok(bytes) => bytes,
                Err(error) => match &self.previous_document_key {
                    Some(previous) => document_crypto::decrypt(previous, &stored)?,
                    None => return Err(error.into()),
                },
            },
            None => stored,
        })
    }

    /// Integrity-gated document bytes for every consumer of stored blobs
    /// (reads, CV extraction, batch scoring, interview transcripts): on
    /// an encrypted install a headerless (stripped) blob must never be
    /// served as plaintext, and any byte drift from the recorded upload
    /// hash fails closed. Previously only `read_document` checked, so
    /// extraction paths scored planted plaintext as genuine.
    pub(crate) fn verified_document_bytes(
        &self,
        document: &Document,
        path: &str,
    ) -> AppResult<Vec<u8>> {
        let bytes = self.decode_document_file(path)?;
        if self.document_key.is_some() {
            let stored = std::fs::read(path)
                .map_err(|error| AppError::Export(format!("read document: {error}")))?;
            if !hragents_store::document_crypto::is_encrypted(&stored) {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_DOCUMENT_NOT_ENCRYPTED",
                    "the stored document is not encrypted on an encrypted install; treating it as tampered",
                )));
            }
        }
        let actual = hragents_core::audit::hex_sha256(&bytes);
        if actual != document.sha256 {
            return Err(AppError::Domain(DomainError::conflict(
                "E_DOCUMENT_HASH",
                "the stored bytes do not match the hash recorded at upload",
            )));
        }
        Ok(bytes)
    }

    pub fn read_document(&mut self, id: DocumentId) -> AppResult<(Document, Vec<u8>)> {
        let now = UtcInstant::now();
        // Audited read: auditor seats may view evidence documents (the
        // `document.viewed` receipt above is allowlisted for them).
        self.require_read()?;
        let document = self.store.document(id)?;
        let path = self.store.document_path(id)?;
        let bytes = self.verified_document_bytes(&document, &path)?;
        self.append_audit(
            "document.viewed",
            "document",
            &document.id.to_string(),
            serde_json::json!({"filename": document.filename, "size_bytes": document.size_bytes}),
            now,
        )?;
        Ok((document, bytes))
    }

    pub fn verify_document(&mut self, id: DocumentId) -> AppResult<Document> {
        let now = UtcInstant::now();
        let actor_name = self.require_active()?.operator_name.clone();
        let mut document = self.store.document(id)?;
        let path = self.store.document_path(id)?;
        let _bytes = self.verified_document_bytes(&document, &path)?;
        document.verify(actor_name, now)?;
        let actor = self.actor()?;
        let subject_id = document.id.to_string();
        self.store.transact(|tx| {
            tx.save_document(&document, &path)?;
            tx.append_audit(
                &actor,
                "document.verified",
                "document",
                &subject_id,
                serde_json::json!({"filename": document.filename}),
                now,
            )?;
            Ok(())
        })?;
        Ok(document)
    }

    // ------------------------------------------------------------------
    // Hiring
    // ------------------------------------------------------------------

    pub fn create_job(&mut self, title: &str, org_unit: &str) -> AppResult<Job> {
        self.create_job_detailed(title, org_unit, "Jakarta", "full_time", 1)
    }

    /// Create a job with the operator-entered terms (location, employment
    /// type, openings) instead of silent hardcoded defaults. The simple
    /// `create_job` above remains for agent/CLI/test callers.
    pub fn create_job_detailed(
        &mut self,
        title: &str,
        org_unit: &str,
        location: &str,
        employment_type: &str,
        openings: u16,
    ) -> AppResult<Job> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        if title.trim().is_empty() || org_unit.trim().is_empty() || location.trim().is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_TERMS",
                "job title, org unit, and location are required",
            )));
        }
        if openings == 0 {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_OPENINGS",
                "a job needs at least one opening",
            )));
        }
        let job = Job {
            id: JobId::new(),
            title: title.trim().to_owned(),
            org_unit: org_unit.trim().to_owned(),
            location: location.trim().to_owned(),
            employment_type: employment_type.trim().to_owned(),
            status: JobStatus::Open,
            openings,
            rubric_id: None,
            created_at: now,
            description: None,
            requisition_no: None,
            requested_by: None,
            justification: None,
            approved_by: None,
            approved_at: None,
            posting_channels: Vec::new(),
            fad_required_majors: Vec::new(),
            fad_min_gpa_centi: None,
            fad_min_experience_months: None,
            fad_min_accreditation: None,
            expires_on: None,
        };
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_job(&job)?;
            tx.append_audit(
                &actor,
                "job.created",
                "job",
                &job.id.to_string(),
                serde_json::json!({"title": job.title, "org_unit": job.org_unit}),
                now,
            )?;
            Ok(())
        })?;
        Ok(job)
    }

    pub fn list_jobs(&self) -> AppResult<Vec<Job>> {
        self.require_read()?;
        Ok(self.store.list_jobs()?)
    }

    pub fn job_rubric(&self, job_id: JobId) -> AppResult<Option<Rubric>> {
        self.require_read()?;
        Ok(self.store.job_rubric(job_id)?)
    }

    pub fn save_job_rubric(&mut self, job_id: JobId, rubric: Rubric) -> AppResult<Rubric> {
        let now = UtcInstant::now();
        self.require_active()?;
        // Fail closed on unknown jobs; validate before writing.
        let _ = self.store.job(job_id)?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_job_rubric(job_id, &rubric)?;
            tx.append_audit(
                &actor,
                "job.rubric_saved",
                "job",
                &job_id.to_string(),
                serde_json::json!({
                    "rubric_id": rubric.id,
                    "dimensions": rubric.dimensions.len(),
                    "merit_floor_bp": rubric.merit_floor_bp,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(rubric)
    }

    pub fn list_policy_documents(&self) -> AppResult<Vec<PolicyDocument>> {
        self.require_read()?;
        Ok(self.store.list_policy_documents()?)
    }

    pub fn save_policy_document(&mut self, doc: PolicyDocument) -> AppResult<PolicyDocument> {
        let now = UtcInstant::now();
        self.require_active()?;
        // Normalise slug the same way the store does for idempotency.
        let mut normalised = doc.clone();
        normalised.slug = normalised.slug.trim().to_lowercase();
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_policy_document(&normalised)?;
            tx.append_audit(
                &actor,
                "policy.saved",
                "policy_document",
                &normalised.slug,
                serde_json::json!({"title": normalised.title}),
                now,
            )?;
            Ok(())
        })?;
        Ok(normalised)
    }

    pub fn delete_policy_document(&mut self, slug: &str) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_active()?;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.delete_policy_document(slug)?;
            tx.append_audit(
                &actor,
                "policy.deleted",
                "policy_document",
                slug,
                serde_json::json!({}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn import_candidate(
        &mut self,
        input: ImportCandidateInput,
    ) -> AppResult<(Candidate, Application)> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        if input.full_name.trim().is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_IMPORT",
                "a candidate needs a full name",
            )));
        }
        let job = self.store.job(input.job_id)?;
        if job.status != hragents_core::hiring::JobStatus::Open {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_CLOSED",
                "that job is not open; publish/approve it first (or reopen it) and choose another job",
            )));
        }
        let mut candidate = Candidate::new(input.full_name, input.source, now);
        candidate.email = input.email;
        candidate.phone = input.phone;
        candidate.headline = input.headline;
        candidate.consent = input.consent;
        let mut document_file: Option<(Document, std::path::PathBuf)> = None;
        if let Some(document) = input.document {
            if document.bytes.is_empty() || document.bytes.len() > 25 * 1024 * 1024 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_SIZE",
                    "documents must be between 1 byte and 25 MB",
                )));
            }
            let sha256 = hragents_core::audit::hex_sha256(&document.bytes);
            let size_bytes = document.bytes.len() as i64;
            let document_id = DocumentId::new();
            let safe_name = std::path::Path::new(&document.filename)
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .filter(|name| !name.is_empty())
                .unwrap_or("document");
            let extension = std::path::Path::new(safe_name)
                .extension()
                .and_then(std::ffi::OsStr::to_str)
                .map(|ext| format!(".{}", ext.to_lowercase()))
                .unwrap_or_default();
            let path = self.documents_dir.join(format!("{document_id}{extension}"));
            let on_disk = match &self.document_key {
                Some(key) => document_crypto::encrypt(key, &document.bytes)?,
                None => document.bytes.clone(),
            };
            hragents_store::security::write_blob_durably(&path, &on_disk)
                .map_err(AppError::Export)?;
            let stored = Document {
                id: document_id,
                owner_type: DocumentOwnerType::Candidate,
                owner_id: candidate.id.to_string(),
                filename: safe_name.to_owned(),
                mime_type: document.mime_type,
                sha256,
                size_bytes,
                status: DocumentStatus::Pending,
                expires_on: document.expires_on,
                uploaded_at: now,
                verified_at: None,
                verified_by: None,
                rejection_reason: None,
                tags: document.tags,
            };
            candidate.document_ids.push(stored.id);
            document_file = Some((stored, path));
        }
        let actor = self.actor()?;
        let mut consent_record = None;
        if candidate.consent == ConsentStatus::Granted {
            let mut record = ConsentRecord::new(
                SubjectType::Candidate,
                candidate.id.to_string(),
                ConsentPurpose::Recruitment,
                "import",
                now,
            );
            record.grant(now)?;
            consent_record = Some(record);
        }
        let mut application = Application::new(candidate.id, input.job_id, now);
        application.stage = ApplicationStage::Imported;
        let result = self.store.transact(|tx| {
            if let Some((stored, path)) = &document_file {
                tx.save_document(stored, &path.display().to_string())?;
            }
            if let Some(record) = &consent_record {
                tx.save_consent(record)?;
                tx.append_audit(
                    &actor,
                    "consent.granted",
                    "consent",
                    &record.id.to_string(),
                    serde_json::json!({
                        "subject_id": candidate.id.to_string(),
                        "purpose": "recruitment",
                        "source": "import",
                    }),
                    now,
                )?;
            }
            tx.save_candidate(&candidate)?;
            tx.save_application(&application)?;
            tx.append_audit(
                &actor,
                "candidate.imported",
                "candidate",
                &candidate.id.to_string(),
                serde_json::json!({
                    "name": candidate.full_name,
                    "application_id": application.id.to_string(),
                    "job_id": input.job_id.to_string(),
                    "documents": candidate.document_ids.len(),
                }),
                now,
            )?;
            Ok(())
        });
        if let Err(error) = result {
            if let Some((_, path)) = &document_file {
                let _ = std::fs::remove_file(path);
            }
            return Err(error.into());
        }
        if candidate.consent.permits_processing() {
            self.queue_automated_email(
                "application.received",
                candidate.email.clone(),
                &format!("Lamaran Anda untuk {} telah diterima", job.title),
                &format!(
                    "Halo {}, terima kasih telah melamar posisi {}. Tim HR akan meninjau lamaran Anda dan menghubungi Anda untuk tahap berikutnya.",
                    candidate.full_name, job.title
                ),
            );
            let report = dck_completeness(&candidate, !candidate.document_ids.is_empty());
            if !report.complete {
                let missing: Vec<&str> = report
                    .fields
                    .iter()
                    .filter(|field| !field.present)
                    .map(|field| field.label.as_str())
                    .collect();
                self.queue_automated_email(
                    "application.dck_incomplete",
                    candidate.email.clone(),
                    "Lengkapi data lamaran Anda",
                    &format!(
                        "Halo {}, lamaran Anda untuk {} sudah kami terima. Mohon lengkapi data berikut: {}. Terima kasih.",
                        candidate.full_name,
                        job.title,
                        missing.join(", ")
                    ),
                );
            }
        }
        Ok((candidate, application))
    }

    /// Legacy base64 batch entry point. It now feeds the same encrypted,
    /// resumable staging pipeline as the chunked UI path; there is no second
    /// implementation of validation, dedupe, or document writes.
    pub fn import_candidates_batch(
        &mut self,
        job_id: JobId,
        files: Vec<BatchFileInput>,
    ) -> AppResult<BatchOutcome> {
        use base64::Engine;
        if files.is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_EMPTY",
                "a batch needs at least one file",
            )));
        }
        if files.len() > 100 {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_TOO_LARGE",
                "a batch is capped at 100 files",
            )));
        }
        let meta = files
            .iter()
            .map(|file| BatchFileMeta {
                filename: file.filename.clone(),
                mime_type: file.mime_type.clone(),
                size_bytes: decoded_base64_len(&file.base64),
            })
            .collect();
        let batch_id = self.begin_import_batch(job_id, meta)?;
        for (position, file) in files.iter().enumerate() {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&file.base64)
                .map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_DOCUMENT_ENCODING",
                        format!("{} is not valid base64", file.filename),
                    ))
                })?;
            if bytes.is_empty() {
                continue;
            }
            self.stage_import_bytes(&batch_id, position as i64, 0, &bytes, true)?;
        }
        self.commit_import_batch(&batch_id)
    }

    /// The rubric an evaluation must use. Once a job has a saved rubric
    /// it is authoritative: a caller-supplied different rubric is
    /// rejected, so a crafted rubric (e.g. one unknown dimension scored
    /// 0) can never drag a strong candidate under the job's merit floor
    /// — or inflate a weak one over it. The first evaluation on a job
    /// without a saved rubric adopts the caller's rubric as the job
    /// rubric (audited), after which it is frozen the same way; the
    /// RubricEditor remains the explicit way to change it.
    pub(crate) fn frozen_rubric_for(
        &mut self,
        application: &Application,
        caller: &Rubric,
    ) -> AppResult<Rubric> {
        caller.validate()?;
        match self.store.job_rubric(application.job_id)? {
            Some(saved) => {
                if saved != *caller {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_RUBRIC_MISMATCH",
                        format!(
                            "evaluations must use the job's saved rubric {} ({}); the supplied rubric {} does not match — reload the job rubric or update it in the rubric editor first",
                            saved.id, saved.name, caller.id
                        ),
                    )));
                }
                Ok(saved)
            }
            None => {
                let actor = self.actor()?;
                let job_id = application.job_id;
                let now = UtcInstant::now();
                self.store.transact(|tx| {
                    tx.save_job_rubric(job_id, caller)?;
                    tx.append_audit(
                        &actor,
                        "rubric.adopted_on_evaluate",
                        "job",
                        &job_id.to_string(),
                        serde_json::json!({
                            "rubric_id": caller.id,
                            "merit_floor_bp": caller.merit_floor_bp,
                            "dimensions": caller.dimensions.len(),
                        }),
                        now,
                    )?;
                    Ok(())
                })?;
                Ok(caller.clone())
            }
        }
    }

    pub fn evaluate_candidate(&mut self, input: EvaluateInput) -> AppResult<EvaluationView> {
        let now = UtcInstant::now();
        self.require_active()?;
        let application = self.store.application(input.application_id)?;
        let candidate = self.store.candidate(application.candidate_id)?;
        // Caller-supplied runs/evidence are only trustworthy when the
        // candidate consents to processing. Without this check a
        // withdrawn candidate could be scored and ranked anyway; the
        // Blocked policy outcome was computed but never enforced.
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; evaluation is blocked",
            )));
        }
        let rubric = self.frozen_rubric_for(&application, &input.rubric)?;
        // Every evidence quote must cite a stored document that belongs to
        // this candidate — fabricated provenance is rejected, matching the
        // file/provider extraction paths.
        for item in &input.evidence {
            let document = self.store.document(item.source_document_id)?;
            if document.owner_type != DocumentOwnerType::Candidate
                || document.owner_id != candidate.id.to_string()
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_OWNER",
                    "evidence cites a document that does not belong to the candidate",
                )));
            }
        }
        let evaluation =
            Evaluation::from_runs(application.id, &rubric, &input.runs, input.evidence, now)?;
        let policy = evaluate_policy(candidate.consent, Some(&evaluation), &rubric);
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_evaluation(&evaluation)?;
            tx.append_audit(
                &actor,
                "candidate.evaluated",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "candidate_id": candidate.id.to_string(),
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "runs": evaluation.runs,
                    "flags": evaluation.flags,
                    "policy": format!("{policy:?}"),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(EvaluationView {
            evaluation,
            policy,
            candidate_name: candidate.full_name,
        })
    }

    /// Deterministic extraction from pasted/imported CV text, followed by the
    /// same scorer and policy gate as any other evaluation. The extractor
    /// produces evidence and scores; it never decides.
    /// Persist pasted CV text as an encrypted document so evidence always has
    /// an auditable source. The caller removes the file if its transaction
    /// fails.
    pub(crate) fn create_pasted_document(
        &self,
        candidate_id: CandidateId,
        document_text: &str,
        display_name: &str,
    ) -> AppResult<(Document, std::path::PathBuf)> {
        let now = UtcInstant::now();
        let document = Document {
            id: DocumentId::new(),
            owner_type: DocumentOwnerType::Candidate,
            owner_id: candidate_id.to_string(),
            filename: display_name.to_owned(),
            mime_type: "text/plain".into(),
            sha256: hragents_core::audit::hex_sha256(document_text.as_bytes()),
            size_bytes: document_text.len() as i64,
            status: DocumentStatus::Pending,
            expires_on: None,
            uploaded_at: now,
            verified_at: None,
            verified_by: None,
            rejection_reason: None,
            tags: vec!["pasted-text".into()],
        };
        let path = self.documents_dir.join(format!("{}.txt", document.id));
        let on_disk = match &self.document_key {
            Some(key) => document_crypto::encrypt(key, document_text.as_bytes())?,
            None => document_text.as_bytes().to_vec(),
        };
        hragents_store::security::write_blob_durably(&path, &on_disk).map_err(AppError::Export)?;
        // A protection failure must not orphan the blob: no row will
        // ever reference it (the startup sweep only quarantines).
        if let Err(error) = hragents_store::security::protect_path(&path) {
            let _ = std::fs::remove_file(&path);
            return Err(AppError::Export(error));
        }
        Ok((document, path))
    }

    pub fn evaluate_from_text(
        &mut self,
        application_id: ApplicationId,
        document_text: &str,
        rubric: Rubric,
    ) -> AppResult<EvaluationView> {
        let now = UtcInstant::now();
        self.require_active()?;
        let application = self.store.application(application_id)?;
        let mut candidate = self.store.candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; extraction and scoring are blocked",
            )));
        }
        // Pasted text always gets its own document row and hash. Reusing the
        // candidate's first attachment would make evidence point at an
        // unrelated CV and would make the pasted text unauditable.
        let rubric = self.frozen_rubric_for(&application, &rubric)?;
        let (document, path) =
            self.create_pasted_document(candidate.id, document_text, "pasted-cv.txt")?;
        let document_id = document.id;
        candidate.document_ids.push(document.id);
        let request = ExtractionRequest {
            document_text: document_text.to_owned(),
            document_id: Some(document_id),
            dimensions: rubric.dimensions.clone(),
        };
        let extracted = KeywordExtractor::new()
            .extract(&request)
            .map_err(|error| AppError::Agent(error.to_string()))?;
        let evaluation = Evaluation::from_runs(
            application.id,
            &rubric,
            &extracted.runs,
            extracted.evidence,
            now,
        )?;
        let policy = evaluate_policy(candidate.consent, Some(&evaluation), &rubric);
        let actor = self.actor()?;
        let candidate_for_save = candidate.clone();
        let result = self.store.transact(|tx| {
            tx.save_document(&document, &path.display().to_string())?;
            tx.save_candidate(&candidate_for_save)?;
            tx.save_evaluation(&evaluation)?;
            tx.append_audit(
                &actor,
                "candidate.extracted",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "candidate_id": candidate.id.to_string(),
                    "runs": evaluation.runs,
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "evidence": evaluation.evidence.len(),
                    "extractor": "keyword-offline-v1",
                }),
                now,
            )?;
            tx.append_audit(
                &actor,
                "candidate.evaluated",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "policy": format!("{policy:?}"),
                }),
                now,
            )?;
            Ok(())
        });
        if let Err(error) = result {
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(EvaluationView {
            evaluation,
            policy,
            candidate_name: candidate.full_name,
        })
    }

    /// Candidate-initiated withdrawal recorded by a named HR operator.
    /// Withdrawal is administrative closure (no candidate outreach/data
    /// processing) so it also works for pending/withdrawn consent and
    /// closes records that can never be processed again.
    pub fn withdraw_application(
        &mut self,
        application_id: ApplicationId,
        reason: &str,
    ) -> AppResult<Application> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let operator_id = self.require_active()?.operator_id;
        if reason.trim().chars().count() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_REJECT_REASON",
                "recording a withdrawal needs a reason of at least 10 characters",
            )));
        }
        let mut application = self.store.application(application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        application.stage = hragents_core::hiring::ApplicationStage::Withdrawn;
        application.rejection_reason = Some(reason.trim().to_owned());
        application.updated_at = now;
        let actor = self.actor()?;
        let subject_id = application.id.to_string();
        self.store.transact(|tx| {
            tx.save_application(&application)?;
            tx.append_audit(
                &actor,
                "application.withdrawn",
                "application",
                &subject_id,
                serde_json::json!({
                    "reason": reason.trim(),
                    "operator_id": operator_id.to_string(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(application)
    }

    /// Create the override request for an above-floor rejection. Returns None
    /// when the candidate is below the floor, has no evaluation, or already has
    /// an open/approved request.
    pub fn request_rejection_override(
        &mut self,
        application_id: ApplicationId,
        reason: &str,
    ) -> AppResult<Option<ApprovalRequest>> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let application = self.store.application(application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        let candidate = self.store.candidate(application.candidate_id)?;
        let Some(evaluation) = self.store.evaluation_for(application_id)? else {
            return Ok(None);
        };
        let rubric = self
            .store
            .job_rubric(application.job_id)?
            .unwrap_or_else(default_rubric);
        if evaluation.overall_bp < rubric.merit_floor_bp {
            return Ok(None);
        }
        let existing = self
            .store
            .list_approvals(false)?
            .into_iter()
            .find(|approval| {
                approval.kind == hragents_core::approvals::ApprovalKind::RejectionOverride
                    && approval.subject_type == "application"
                    && approval.subject_id == application.id.to_string()
                    && approval.status == hragents_core::approvals::ApprovalStatus::Open
            });
        if let Some(existing) = existing {
            return Ok(Some(existing));
        }
        let mut approval = ApprovalRequest::new(
            hragents_core::approvals::ApprovalKind::RejectionOverride,
            format!("Reject {} above the merit floor", candidate.full_name),
            format!(
                "Score {} bp is at or above the {} bp floor; reason: {}",
                evaluation.overall_bp,
                rubric.merit_floor_bp,
                reason.trim()
            ),
            "application",
            application.id.to_string(),
            now,
        );
        approval.priority = hragents_core::approvals::Priority::High;
        approval.due_on = Some(now.business_date().add_days(7));
        let actor = self.actor()?;
        // Record who requested the override so decide_approval can enforce
        // separation of duties (the requester cannot also sign off when a
        // second operator account exists).
        approval.requested_by = actor.actor_id.parse().ok();
        self.store.transact(|tx| {
            tx.save_approval(&approval)?;
            tx.append_audit(
                &actor,
                "approval.rejection_override_requested",
                "approval",
                &approval.id,
                serde_json::json!({
                    "application_id": application.id.to_string(),
                    "overall_bp": evaluation.overall_bp,
                    "merit_floor_bp": rubric.merit_floor_bp,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(Some(approval))
    }

    /// Rejection is a named-human, re-authenticated action with a reason. It is
    /// never automatic, and an agent cannot reach this method.
    pub fn reject_candidate(
        &mut self,
        application_id: ApplicationId,
        reason: &str,
    ) -> AppResult<Application> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let operator_id = self.require_reauth()?.operator_id;
        let mut application = self.store.application(application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        let candidate = self.store.candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is withdrawn; the record cannot be processed",
            )));
        }
        if let Some(evaluation) = self.store.evaluation_for(application_id)? {
            let rubric = self
                .store
                .job_rubric(application.job_id)?
                .unwrap_or_else(default_rubric);
            if evaluation.overall_bp >= rubric.merit_floor_bp {
                let approved = self
                    .store
                    .list_approvals(false)?
                    .into_iter()
                    .any(|approval| {
                        approval.kind == hragents_core::approvals::ApprovalKind::RejectionOverride
                            && approval.subject_type == "application"
                            && approval.subject_id == application.id.to_string()
                            && approval.status == hragents_core::approvals::ApprovalStatus::Approved
                    });
                if !approved {
                    return Err(AppError::Domain(DomainError::conflict(
                        "E_APPROVAL_REQUIRED",
                        "this score is at or above the merit floor; request and sign the rejection override first",
                    )));
                }
            }
        }
        application.reject(operator_id, reason, now)?;
        let actor = self.actor()?;
        let subject_id = application.id.to_string();
        let candidate_id = candidate.id.to_string();
        self.store.transact(|tx| {
            tx.save_application(&application)?;
            tx.append_audit(
                &actor,
                "candidate.rejected",
                "application",
                &subject_id,
                serde_json::json!({
                    "candidate_id": candidate_id,
                    "reason": reason,
                    "reauth": true,
                }),
                now,
            )?;
            Ok(())
        })?;
        if candidate.consent.permits_processing() {
            self.queue_automated_email(
                "candidate.rejected",
                candidate.email.clone(),
                "Hasil lamaran Anda",
                &format!(
                    "Halo {}, terima kasih telah melamar dan mengikuti proses rekrutmen kami. Setelah meninjau lamaran Anda, kami belum dapat melanjutkan ke tahap berikutnya. Kami menghargai waktu dan minat Anda.",
                    candidate.full_name
                ),
            );
        }
        Ok(application)
    }

    pub fn evaluation_for(&self, application_id: ApplicationId) -> AppResult<Option<Evaluation>> {
        self.require_read()?;
        Ok(self.store.evaluation_for(application_id)?)
    }

    pub fn list_candidates(&self) -> AppResult<Vec<Candidate>> {
        self.require_read()?;
        Ok(self.store.list_candidates()?)
    }

    /// Bounded candidate search (FTS over name/email/headline): an empty
    /// query returns the newest page, a non-empty one the best matches.
    /// Picker surfaces use this instead of loading every candidate.
    pub fn search_candidates(&self, query: &str, limit: usize) -> AppResult<Vec<Candidate>> {
        self.require_read()?;
        let limit = limit.clamp(1, 1_000);
        if query.trim().is_empty() {
            return Ok(self.store.list_candidates_paged(limit, 0)?.0);
        }
        Ok(self.store.search_candidates(query, limit)?)
    }

    pub fn list_candidates_page(&self, limit: usize, offset: usize) -> AppResult<Page<Candidate>> {
        self.require_read()?;
        let limit = limit.clamp(1, 1_000);
        let (items, total) = self.store.list_candidates_paged(limit, offset)?;
        Ok(Page {
            items,
            total,
            limit,
            offset,
        })
    }

    pub fn candidate(&self, id: CandidateId) -> AppResult<Candidate> {
        self.require_read()?;
        Ok(self.store.candidate(id)?)
    }

    pub fn list_applications(&self, job_id: Option<JobId>) -> AppResult<Vec<Application>> {
        self.require_read()?;
        Ok(self.store.list_applications(job_id)?)
    }

    pub fn list_applications_page(
        &self,
        job_id: Option<JobId>,
        stage: Option<String>,
        query: Option<String>,
        sort: Option<String>,
        limit: usize,
        offset: usize,
    ) -> AppResult<Page<Application>> {
        self.require_read()?;
        let limit = limit.clamp(1, 1_000);
        let stage_text = match stage.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => {
                let parsed = crate::attendance_reports::stage_from_str(raw)?;
                Some(
                    match parsed {
                        hragents_core::hiring::ApplicationStage::Imported => "imported",
                        hragents_core::hiring::ApplicationStage::Screening => "screening",
                        hragents_core::hiring::ApplicationStage::Review => "review",
                        hragents_core::hiring::ApplicationStage::Interview => "interview",
                        hragents_core::hiring::ApplicationStage::Offer => "offer",
                        hragents_core::hiring::ApplicationStage::Hired => "hired",
                        hragents_core::hiring::ApplicationStage::Rejected => "rejected",
                        hragents_core::hiring::ApplicationStage::Withdrawn => "withdrawn",
                    }
                    .to_owned(),
                )
            }
        };
        let sort = sort
            .as_deref()
            .filter(|value| matches!(*value, "newest" | "oldest" | "name" | "stage" | "priority"))
            .unwrap_or("newest");
        let (items, total) = self.store.list_applications_paged(
            job_id,
            stage_text.as_deref(),
            query.as_deref(),
            sort,
            limit,
            offset,
        )?;
        Ok(Page {
            items,
            total,
            limit,
            offset,
        })
    }

    /// One application by id (deep-link focus resolution under paging).
    pub fn application(&self, id: ApplicationId) -> AppResult<Application> {
        self.require_read()?;
        Ok(self.store.application(id)?)
    }

    /// All applications for one candidate (deep-link focus resolution).
    pub fn applications_for_candidate(
        &self,
        candidate_id: CandidateId,
    ) -> AppResult<Vec<Application>> {
        self.require_read()?;
        Ok(self.store.applications_for_candidate(candidate_id)?)
    }

    // ------------------------------------------------------------------
    // Leave
    // ------------------------------------------------------------------

    pub fn create_leave_type(&mut self, name: &str, days: i32) -> AppResult<LeaveType> {
        self.create_leave_type_full(name, days, true)
    }

    pub fn create_leave_type_full(
        &mut self,
        name: &str,
        days: i32,
        paid: bool,
    ) -> AppResult<LeaveType> {
        let now = UtcInstant::now();
        self.require_active()?;
        if name.trim().len() < 2 {
            return Err(AppError::Domain(DomainError::validation(
                "E_LEAVE_TYPE_NAME",
                "a leave type needs a name",
            )));
        }
        if !(1..=365).contains(&days) {
            return Err(AppError::Domain(DomainError::validation(
                "E_LEAVE_TYPE_DAYS",
                "annual leave days must be between 1 and 365",
            )));
        }
        let mut leave_type = LeaveType::annual(name.trim(), days);
        leave_type.paid = paid;
        let actor = self.actor()?;
        let subject_id = leave_type.id.to_string();
        let name_label = leave_type.name.clone();
        self.store.transact(|tx| {
            tx.save_leave_type(&leave_type)?;
            tx.append_audit(
                &actor,
                "leave.type_created",
                "leave_type",
                &subject_id,
                serde_json::json!({"name": name_label, "days": days, "paid": paid}),
                now,
            )?;
            Ok(())
        })?;
        Ok(leave_type)
    }

    pub fn list_leave_types(&self) -> AppResult<Vec<LeaveType>> {
        self.require_read()?;
        Ok(self.store.list_leave_types()?)
    }

    pub fn public_holidays(&self) -> AppResult<Vec<hragents_core::calendar::PublicHoliday>> {
        self.require_read()?;
        Ok(self.store.list_public_holidays()?)
    }

    pub fn add_public_holiday(
        &mut self,
        date: BusinessDate,
        name: &str,
    ) -> AppResult<hragents_core::calendar::PublicHoliday> {
        let now = UtcInstant::now();
        self.require_active()?;
        if name.trim().len() < 2 {
            return Err(AppError::Domain(DomainError::validation(
                "E_HOLIDAY_NAME",
                "a public holiday needs a name",
            )));
        }
        let holiday = hragents_core::calendar::PublicHoliday {
            date,
            name: name.trim().to_owned(),
        };
        let actor = self.actor()?;
        let date_label = date.to_string();
        let name_label = holiday.name.clone();
        self.store.transact(|tx| {
            tx.save_public_holiday(&holiday, now)?;
            tx.append_audit(
                &actor,
                "calendar.holiday_added",
                "public_holiday",
                &date_label,
                serde_json::json!({"name": name_label}),
                now,
            )?;
            Ok(())
        })?;
        Ok(holiday)
    }

    pub fn remove_public_holiday(&mut self, date: BusinessDate) -> AppResult<bool> {
        let now = UtcInstant::now();
        self.require_active()?;
        let actor = self.actor()?;
        let date_label = date.to_string();
        let removed = self.store.transact(|tx| {
            let removed = tx.remove_public_holiday(date)?;
            if removed {
                tx.append_audit(
                    &actor,
                    "calendar.holiday_removed",
                    "public_holiday",
                    &date_label,
                    serde_json::json!({}),
                    now,
                )?;
            }
            Ok(removed)
        })?;
        Ok(removed)
    }

    /// Month grid for the leave calendar: holidays, working days, and every
    /// approved or pending request that overlaps the month. Day counts are
    /// still derived from the work calendar, never from the renderer.
    pub fn leave_calendar(&self, year: i32, month: u32) -> AppResult<LeaveCalendar> {
        self.require_read()?;
        if !(2000..=2100).contains(&year) || !(1..=12).contains(&month) {
            return Err(AppError::Domain(DomainError::validation(
                "E_CALENDAR_MONTH",
                "the calendar month is outside the supported range",
            )));
        }
        let start = BusinessDate::parse(&format!("{year:04}-{month:02}-01")).map_err(|_| {
            AppError::Domain(DomainError::validation(
                "E_CALENDAR_MONTH",
                "the calendar month is not a valid date",
            ))
        })?;
        let end = start.end_of_month();
        let calendar = self.work_calendar()?;
        let holidays = self.store.list_public_holidays()?;
        let holiday_names: HashMap<BusinessDate, String> = holidays
            .iter()
            .map(|holiday| (holiday.date, holiday.name.clone()))
            .collect();
        let employees: HashMap<EmployeeId, String> = self
            .store
            .list_employees()?
            .into_iter()
            .map(|employee| (employee.id, employee.full_name))
            .collect();
        let leave_types: HashMap<LeaveTypeId, LeaveType> = self
            .store
            .list_leave_types()?
            .into_iter()
            .map(|leave_type| (leave_type.id, leave_type))
            .collect();
        let requests: Vec<LeaveRequest> = self
            .store
            .list_leave_requests(None)?
            .into_iter()
            .filter(|request| {
                matches!(request.status, LeaveStatus::Approved | LeaveStatus::Pending)
                    && request.end_date >= start
                    && request.start_date <= end
            })
            .collect();
        let mut days = Vec::new();
        let mut date = start;
        while date <= end {
            let mut approved = Vec::new();
            let mut pending = Vec::new();
            for request in &requests {
                if date < request.start_date || date > request.end_date {
                    continue;
                }
                let half_day = (date == request.start_date && request.half_day_start)
                    || (date == request.end_date && request.half_day_end);
                let leave_type = leave_types.get(&request.leave_type_id);
                let entry = LeaveCalendarEntry {
                    request_id: request.id.to_string(),
                    employee_id: request.employee_id,
                    employee_name: employees
                        .get(&request.employee_id)
                        .cloned()
                        .unwrap_or_else(|| request.employee_id.to_string()),
                    leave_type: leave_type
                        .map(|leave_type| leave_type.name.clone())
                        .unwrap_or_else(|| "Unknown leave type".into()),
                    paid: leave_type.is_some_and(|leave_type| leave_type.paid),
                    status: request.status,
                    half_day,
                };
                match request.status {
                    LeaveStatus::Approved => approved.push(entry),
                    LeaveStatus::Pending => pending.push(entry),
                    _ => {}
                }
            }
            days.push(LeaveCalendarDay {
                date,
                working_day: calendar.is_workday(date),
                holiday: holiday_names.get(&date).cloned(),
                approved,
                pending,
            });
            date = date.add_days(1);
        }
        Ok(LeaveCalendar {
            year,
            month,
            days,
            approved_requests: requests
                .iter()
                .filter(|request| request.status == LeaveStatus::Approved)
                .count(),
            pending_requests: requests
                .iter()
                .filter(|request| request.status == LeaveStatus::Pending)
                .count(),
            approved_days_x2: requests
                .iter()
                .filter(|request| request.status == LeaveStatus::Approved)
                .map(|request| request.days_x2)
                .sum(),
            pending_days_x2: requests
                .iter()
                .filter(|request| request.status == LeaveStatus::Pending)
                .map(|request| request.days_x2)
                .sum(),
        })
    }

    pub fn list_leave_requests(&self, status: Option<LeaveStatus>) -> AppResult<Vec<LeaveRequest>> {
        self.list_leave_requests_filtered(status, None, None)
    }

    /// Leave requests filtered in SQL by status, employee, and/or an
    /// overlap date window, so per-employee and team-coverage screens
    /// never load the company's whole leave history.
    pub fn list_leave_requests_filtered(
        &self,
        status: Option<LeaveStatus>,
        employee_id: Option<EmployeeId>,
        range: Option<(BusinessDate, BusinessDate)>,
    ) -> AppResult<Vec<LeaveRequest>> {
        self.require_read()?;
        Ok(self
            .store
            .list_leave_requests_filtered(status, employee_id, range)?)
    }

    pub fn leave_balances(&self, year: i32) -> AppResult<Vec<LeaveBalance>> {
        self.require_read()?;
        Ok(self.store.list_leave_balances(year)?)
    }

    /// Add a second or third local operator. Reauth is required; the caller
    /// must also add the vault wrap before the account can unlock the database.
    pub fn create_operator(
        &mut self,
        display_name: &str,
        username: &str,
        password: &str,
        role: Role,
    ) -> AppResult<OperatorView> {
        let now = UtcInstant::now();
        self.require_reauth()?;
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let active_operators = self
            .store
            .list_operators()?
            .iter()
            .filter(|operator| operator.active)
            .count();
        if active_operators >= 3 {
            return Err(AppError::Domain(DomainError::validation(
                "E_OPERATOR_LIMIT",
                "this installation supports at most three active HR operators",
            )));
        }
        let username = username.trim().to_lowercase();
        if username.len() < 2 {
            return Err(AppError::Domain(DomainError::validation(
                "E_OPERATOR_USERNAME",
                "a username needs at least two characters",
            )));
        }
        if self.store.operator_by_username(&username)?.is_some() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OPERATOR_EXISTS",
                "that username already exists",
            )));
        }
        let hash = hash_password(password).map_err(|error| AppError::Setup {
            code: "E_PASSWORD",
            message: error.to_string(),
        })?;
        let mut operator = Operator::new(username, display_name.trim(), hash, now);
        operator.role = role;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.insert_operator(&operator)?;
            tx.append_audit(
                &actor,
                "operator.created",
                "operator",
                &operator.id.to_string(),
                serde_json::json!({"username": operator.username, "role": operator.role.as_str()}),
                now,
            )?;
            Ok(())
        })?;
        Ok(OperatorView {
            id: operator.id.to_string(),
            username: operator.username,
            display_name: operator.display_name,
            role: operator.role,
            active: operator.active,
            created_at: operator.created_at,
        })
    }

    /// Guards for permanently removing a disabled operator's vault
    /// wrap (the vault mutation itself is desktop-side, beside every
    /// other vault write). Wrap removal frees a seat-cap slot for
    /// good: a disabled operator whose wrap lingers counts against
    /// the three-operator ceiling forever, yet can never sign in
    /// while disabled — and reactivation (which needs the wrap) must
    /// be a deliberate, visible choice the admin makes by NOT
    /// removing it.
    pub fn check_remove_operator_vault_wrap(&mut self, operator_id: OperatorId) -> AppResult<()> {
        let current_id = self.require_reauth()?.operator_id;
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        if operator_id == current_id {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_DISABLE",
                "you cannot remove the vault wrap of the operator you are signed in as",
            )));
        }
        let target = self
            .store
            .list_operators()?
            .into_iter()
            .find(|operator| operator.id == operator_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "operator",
                    id: operator_id.to_string(),
                })
            })?;
        if target.active {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OPERATOR_ACTIVE",
                "disable the operator before removing their vault wrap; while active, wrap retention keeps reactivation possible",
            )));
        }
        Ok(())
    }

    pub fn set_operator_active(
        &mut self,
        operator_id: OperatorId,
        active: bool,
    ) -> AppResult<OperatorView> {
        let now = UtcInstant::now();
        let current_id = self.require_reauth()?.operator_id;
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        if operator_id == current_id && !active {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_DISABLE",
                "you cannot disable the operator you are signed in as",
            )));
        }
        let mut operator = self
            .store
            .list_operators()?
            .into_iter()
            .find(|operator| operator.id == operator_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "operator",
                    id: operator_id.to_string(),
                })
            })?;
        if !active && operator.active {
            let active_count = self
                .store
                .list_operators()?
                .iter()
                .filter(|operator| operator.active)
                .count();
            if active_count <= 1 {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_LAST_OPERATOR",
                    "the last active operator cannot be disabled",
                )));
            }
        }
        if active && !operator.active {
            // Re-enabling must respect the same three-active-operator
            // ceiling as creation.
            let active_count = self
                .store
                .list_operators()?
                .iter()
                .filter(|operator| operator.active)
                .count();
            if active_count >= 3 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_OPERATOR_LIMIT",
                    "this installation supports at most three active HR operators",
                )));
            }
        }
        operator.active = active;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_operator(&operator)?;
            tx.append_audit(
                &actor,
                if active {
                    "operator.enabled"
                } else {
                    "operator.disabled"
                },
                "operator",
                &operator.id.to_string(),
                serde_json::json!({"username": operator.username}),
                now,
            )?;
            Ok(())
        })?;
        Ok(OperatorView {
            id: operator.id.to_string(),
            username: operator.username,
            display_name: operator.display_name,
            role: operator.role,
            active: operator.active,
            created_at: operator.created_at,
        })
    }

    /// Change an operator's role. Admin + re-auth + audited. Refuses to
    /// narrow the last full-access operator and to change your own role.
    pub fn set_operator_role(
        &mut self,
        operator_id: OperatorId,
        role: Role,
    ) -> AppResult<OperatorView> {
        let now = UtcInstant::now();
        let current_id = self.require_reauth()?.operator_id;
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        if operator_id == current_id {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_ROLE",
                "you cannot change your own role; ask another administrator",
            )));
        }
        let mut operator = self
            .store
            .list_operators()?
            .into_iter()
            .find(|item| item.id == operator_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "operator",
                    id: operator_id.to_string(),
                })
            })?;
        if operator.active && operator.role.is_full_access() && !role.is_full_access() {
            let full_access_active = self
                .store
                .list_operators()?
                .iter()
                .filter(|item| item.active && item.role.is_full_access())
                .count();
            if full_access_active <= 1 {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_LAST_ADMIN",
                    "the last full-access operator cannot be narrowed",
                )));
            }
        }
        let previous = operator.role.as_str().to_owned();
        operator.role = role;
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_operator(&operator)?;
            tx.append_audit(
                &actor,
                "operator.role_changed",
                "operator",
                &operator.id.to_string(),
                serde_json::json!({
                    "username": operator.username,
                    "from": previous,
                    "to": role.as_str(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(OperatorView {
            id: operator.id.to_string(),
            username: operator.username,
            display_name: operator.display_name,
            role: operator.role,
            active: operator.active,
            created_at: operator.created_at,
        })
    }

    pub fn list_operators(&self) -> AppResult<Vec<OperatorView>> {
        self.require_read()?;
        Ok(self
            .store
            .list_operators()?
            .into_iter()
            .map(|operator| OperatorView {
                id: operator.id.to_string(),
                username: operator.username,
                display_name: operator.display_name,
                role: operator.role,
                active: operator.active,
                created_at: operator.created_at,
            })
            .collect())
    }

    pub fn set_leave_entitlement(
        &mut self,
        employee_id: EmployeeId,
        leave_type_id: LeaveTypeId,
        year: i32,
        days: i32,
    ) -> AppResult<LeaveBalance> {
        let now = UtcInstant::now();
        self.require_active()?;
        // Bounds: negative or absurd entitlements would corrupt balances
        // (and `days * 2` would overflow at the extremes).
        if !(0..=365).contains(&days) {
            return Err(AppError::Domain(DomainError::validation(
                "E_LEAVE_ENTITLEMENT",
                "leave entitlement must be between 0 and 365 days",
            )));
        }
        let entitled_x2 = days.checked_mul(2).ok_or_else(|| {
            AppError::Domain(DomainError::validation(
                "E_LEAVE_ENTITLEMENT",
                "leave entitlement is out of range",
            ))
        })?;
        let (balance, action) =
            if let Some(existing) = self.store.leave_balance(employee_id, leave_type_id, year)? {
                let mut balance = existing;
                let delta = entitled_x2
                    .checked_sub(balance.entitled_x2)
                    .ok_or_else(|| {
                        AppError::Domain(DomainError::validation(
                            "E_LEAVE_ENTITLEMENT",
                            "leave entitlement change is out of range",
                        ))
                    })?;
                balance.adjust(delta, "operator entitlement update")?;
                (balance, "leave.entitlement_updated")
            } else {
                (
                    LeaveBalance::new(employee_id, leave_type_id, year, entitled_x2),
                    "leave.entitlement_set",
                )
            };
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_leave_balance(&balance)?;
            tx.append_audit(
                &actor,
                action,
                "leave_balance",
                &format!("{employee_id}:{leave_type_id}:{year}"),
                serde_json::json!({"days": days}),
                now,
            )?;
            Ok(())
        })?;
        Ok(balance)
    }

    /// Deterministic working-day count for a leave range, using the company
    /// work week and public holidays. The UI uses it to fill the day count
    /// instead of asking HR to count weekends by hand.
    pub fn leave_workdays(
        &self,
        start: BusinessDate,
        end: BusinessDate,
        half_day_start: bool,
        half_day_end: bool,
    ) -> AppResult<i32> {
        self.require_read()?;
        if end < start {
            return Err(AppError::Domain(DomainError::validation(
                "E_LEAVE_DATES",
                "end date cannot precede start date",
            )));
        }
        Ok(self
            .work_calendar()?
            .leave_workdays_x2(start, end, half_day_start, half_day_end))
    }

    pub fn record_leave(&mut self, input: RecordLeaveInput) -> AppResult<LeaveView> {
        let now = UtcInstant::now();
        let operator_id = self.require_active()?.operator_id;
        self.require_not_exited(input.employee_id)?;
        if input.start_date.year() != input.end_date.year() {
            return Err(AppError::Domain(DomainError::validation(
                "E_LEAVE_YEAR_SPLIT",
                "leave that crosses a year boundary must be recorded as two requests, one per year",
            )));
        }
        if let Some(overlap) = self
            .store
            .list_leave_requests(None)?
            .into_iter()
            .find(|other| {
                other.employee_id == input.employee_id
                    && matches!(other.status, LeaveStatus::Pending | LeaveStatus::Approved)
                    && other.start_date <= input.end_date
                    && other.end_date >= input.start_date
            })
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_LEAVE_OVERLAP",
                format!(
                    "this employee already has leave from {} to {} ({:?})",
                    overlap.start_date, overlap.end_date, overlap.status
                ),
            )));
        }
        let mut balance = self
            .store
            .leave_balance(
                input.employee_id,
                input.leave_type_id,
                input.start_date.year(),
            )?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "leave_balance",
                    id: input.employee_id.to_string(),
                })
            })?;
        // Recorded days must equal the working-day count for the range
        // (company workweek + holidays, honouring half-day flags).
        // Core `LeaveRequest::record` only bounds against calendar days,
        // so a weekend-inflated count would drift balance and payroll.
        let expected_days_x2 = self.leave_workdays(
            input.start_date,
            input.end_date,
            input.half_day_start,
            input.half_day_end,
        )?;
        if input.days_x2 != expected_days_x2 {
            return Err(AppError::Domain(DomainError::validation(
                "E_LEAVE_DAYS",
                format!(
                    "recorded leave is {} half-day(s) but the range contains {} working half-day(s); recount with the work calendar",
                    input.days_x2, expected_days_x2
                ),
            )));
        }
        let mut request = LeaveRequest::record(
            input.employee_id,
            input.leave_type_id,
            input.start_date,
            input.end_date,
            input.days_x2,
            operator_id,
            &input.reason,
            now,
        )?;
        request.half_day_start = input.half_day_start;
        request.half_day_end = input.half_day_end;
        request.submit(&mut balance)?;
        let actor = self.actor()?;
        let subject_id = request.id.to_string();
        let title = format!("Leave request · {} day(s)", f64::from(input.days_x2) / 2.0);
        let summary = format!(
            "{} → {} · {}",
            input.start_date, input.end_date, input.reason
        );
        self.store.transact(|tx| {
            tx.save_balance_and_request(&balance, &request)?;
            tx.append_audit(
                &actor,
                "leave.recorded",
                "leave_request",
                &subject_id,
                serde_json::json!({
                    "employee_id": input.employee_id.to_string(),
                    "days_x2": input.days_x2,
                    "start": input.start_date.to_string(),
                    "end": input.end_date.to_string(),
                }),
                now,
            )?;
            open_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::Leave,
                    subject_type: "leave_request",
                    subject_id: &subject_id,
                },
                title,
                summary,
                hragents_core::approvals::Priority::Normal,
                now,
            )?;
            Ok(())
        })?;
        Ok(LeaveView { request, balance })
    }

    pub fn decide_leave(
        &mut self,
        request_id: LeaveRequestId,
        approve: bool,
        note: &str,
    ) -> AppResult<LeaveView> {
        let now = UtcInstant::now();
        let operator_id = self.require_active()?.operator_id;
        let mut request = self.store.leave_request(request_id)?;
        let mut balance = self
            .store
            .leave_balance(
                request.employee_id,
                request.leave_type_id,
                request.start_date.year(),
            )?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "leave_balance",
                    id: request.employee_id.to_string(),
                })
            })?;
        let decision = if approve {
            hragents_core::leave::LeaveDecision::Approve
        } else {
            hragents_core::leave::LeaveDecision::Reject
        };
        // Separation of duties, mirroring decide_approval: the operator who
        // recorded a leave request may not also approve it while a second
        // active operator account exists. Single-operator installs stay
        // usable, but the self-sign-off is flagged in the audit payload.
        let mut self_sign_off_single_operator = false;
        if approve && request.recorded_by == operator_id {
            if self.another_hr_operator_exists(operator_id)? {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_SELF_APPROVAL",
                    "the operator who recorded this leave cannot also approve it while another HR operator account exists; sign in as a second HR operator to approve",
                )));
            }
            self_sign_off_single_operator = true;
        }
        request.decide(&mut balance, decision, operator_id, note, now)?;
        let actor = self.actor()?;
        let subject_id = request.id.to_string();
        let employee_id = request.employee_id.to_string();
        self.store.transact(|tx| {
            tx.save_balance_and_request(&balance, &request)?;
            tx.append_audit(
                &actor,
                if approve {
                    "leave.approved"
                } else {
                    "leave.rejected"
                },
                "leave_request",
                &subject_id,
                serde_json::json!({
                    "note": note,
                    "employee_id": employee_id,
                    "self_sign_off_single_operator": self_sign_off_single_operator,
                }),
                now,
            )?;
            // The Today queue is a projection of open approvals. Deciding the
            // leave must close its item in the same transaction, or the queue
            // keeps asking for a decision that was already made.
            close_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::Leave,
                    subject_type: "leave_request",
                    subject_id: &subject_id,
                },
                ApprovalDecision {
                    approve,
                    note,
                    operator_id,
                },
                now,
            )?;
            Ok(())
        })?;
        Ok(LeaveView { request, balance })
    }

    /// Cancel an approved leave request (withdrawn or mistyped dates):
    /// the days return to the balance in the same transaction, and the
    /// request stops counting in payroll attendance. A reason is
    /// mandatory (core-enforced) because this reverses a decision.
    pub fn cancel_leave(
        &mut self,
        request_id: LeaveRequestId,
        reason: &str,
    ) -> AppResult<LeaveView> {
        let now = UtcInstant::now();
        let operator_id = self.require_active()?.operator_id;
        let mut request = self.store.leave_request(request_id)?;
        let mut balance = self
            .store
            .leave_balance(
                request.employee_id,
                request.leave_type_id,
                request.start_date.year(),
            )?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "leave_balance",
                    id: request.employee_id.to_string(),
                })
            })?;
        request.cancel(&mut balance, operator_id, reason, now)?;
        let actor = self.actor()?;
        let subject_id = request.id.to_string();
        let employee_id = request.employee_id.to_string();
        let days_x2 = request.days_x2;
        self.store.transact(|tx| {
            tx.save_balance_and_request(&balance, &request)?;
            tx.append_audit(
                &actor,
                "leave.cancelled",
                "leave_request",
                &subject_id,
                serde_json::json!({
                    "reason": reason.trim(),
                    "employee_id": employee_id,
                    "days_x2": days_x2,
                }),
                now,
            )?;
            close_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::Leave,
                    subject_type: "leave_request",
                    subject_id: &subject_id,
                },
                ApprovalDecision {
                    approve: false,
                    note: reason,
                    operator_id,
                },
                now,
            )?;
            Ok(())
        })?;
        Ok(LeaveView { request, balance })
    }

    // ------------------------------------------------------------------
    // Payroll
    // ------------------------------------------------------------------

    /// Save an operator-entered rate table as **unverified**. Verification is a
    /// separate, re-authenticated action with a source note; a client can never
    /// mark its own table verified.
    pub fn upsert_rate_table(&mut self, mut table: RateTable) -> AppResult<RateTable> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        self.require_active()?;
        table.verified = false;
        table.verified_by = None;
        table.verified_at = None;
        for entry in &table.entries {
            entry.validate()?;
        }
        if table
            .effective_to
            .is_some_and(|end| end < table.effective_from)
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_RATE_EFFECTIVE_RANGE",
                "a table cannot end before it starts",
            )));
        }
        validate_rate_table_shape(&table)?;
        for existing in self.store.all_rate_tables()? {
            if existing.id != table.id
                && existing.kind == table.kind
                && ranges_overlap(
                    table.effective_from,
                    table.effective_to,
                    existing.effective_from,
                    existing.effective_to,
                )
            {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_RATE_TABLE_OVERLAP",
                    format!(
                        "{} already has a table effective from {} that overlaps this range",
                        table.kind.as_str(),
                        existing.effective_from
                    ),
                )));
            }
        }
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_rate_table(&table)?;
            tx.append_audit(
                &actor,
                "rate_table.saved",
                "rate_table",
                &table.id.to_string(),
                serde_json::json!({
                    "kind": table.kind.as_str(),
                    "effective_from": table.effective_from.to_string(),
                    "entries": table.entries.len(),
                    "verified": false,
                }),
                now,
            )?;
            Ok(())
        })?;
        let table = self
            .store
            .all_rate_tables()?
            .into_iter()
            .find(|saved| saved.kind == table.kind && saved.effective_from == table.effective_from)
            .ok_or_else(|| {
                AppError::Store(hragents_store::StoreError::Corrupt(
                    "saved rate table could not be reloaded".into(),
                ))
            })?;
        Ok(table)
    }

    pub fn verify_rate_table(
        &mut self,
        id: RateTableId,
        source_note: &str,
    ) -> AppResult<RateTable> {
        // The preparer seat prepares rates but cannot verify its own
        // work (see `Role::PayrollPreparer`): verification is a checker act.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        let now = UtcInstant::now();
        let operator_name = self.require_reauth()?.operator_name.clone();
        let mut table = self
            .store
            .all_rate_tables()?
            .into_iter()
            .find(|table| table.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "rate_table",
                    id: id.to_string(),
                })
            })?;
        // Shape is re-checked at verification time too: tables stored
        // before a shape rule existed (or seeded directly) must not become
        // verified without meeting it.
        validate_rate_table_shape(&table)?;
        table.verify(operator_name, source_note, now)?;
        let actor = self.actor()?;
        let subject_id = table.id.to_string();
        self.store.transact(|tx| {
            tx.save_rate_table(&table)?;
            tx.append_audit(
                &actor,
                "rate_table.verified",
                "rate_table",
                &subject_id,
                serde_json::json!({
                    "kind": table.kind.as_str(),
                    "effective_from": table.effective_from.to_string(),
                    "source_note": source_note,
                    "reauth": true,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(table)
    }

    /// Set the payroll workweek mask. This changes proration in every
    /// future run, so it is a consequential, audited write behind fresh
    /// re-auth — the renderer preference path (`setting_set`) must never
    /// be able to move payroll silently.
    /// Current payroll workweek mask (bit 0 = Monday … bit 6 = Sunday).
    pub fn workweek_mask(&self) -> AppResult<u8> {
        self.require_read()?;
        Ok(self.work_calendar()?.workweek_mask())
    }

    pub fn set_workweek_mask(&mut self, mask: u8) -> AppResult<()> {
        if !(1..=127).contains(&mask) {
            return Err(AppError::Domain(DomainError::validation(
                "E_WORKWEEK_MASK",
                "the workweek mask must mark at least one day (1..=127)",
            )));
        }
        let now = UtcInstant::now();
        self.require_reauth()?;
        let actor = self.actor()?;
        let value = serde_json::json!(mask);
        self.store.transact(|tx| {
            tx.set_setting("payroll.workweek_mask", &value, now)?;
            tx.append_audit(
                &actor,
                "payroll.workweek_changed",
                "setting",
                "payroll.workweek_mask",
                serde_json::json!({"mask": mask, "reauth": true}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    /// Set the idle-lock timeout. Security-relevant (it decides how fast
    /// an unattended unlocked session locks), so it requires fresh
    /// re-auth and lands an audit receipt in the same transaction —
    /// never a silent renderer preference write.
    pub fn set_idle_lock_minutes(&mut self, minutes: u64) -> AppResult<()> {
        if !(1..=120).contains(&minutes) {
            return Err(AppError::Domain(DomainError::validation(
                "E_IDLE_LOCK",
                "idle lock must be between 1 and 120 minutes",
            )));
        }
        let now = UtcInstant::now();
        self.require_reauth()?;
        let actor = self.actor()?;
        let value = serde_json::json!(minutes);
        self.store.transact(|tx| {
            tx.set_setting("security.idle_lock_minutes", &value, now)?;
            tx.append_audit(
                &actor,
                "security.idle_lock_changed",
                "setting",
                "security.idle_lock_minutes",
                serde_json::json!({"minutes": minutes, "reauth": true}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    /// Set Ask-history retention (days). Retention is a compliance
    /// decision, so it requires fresh re-auth and an audit receipt.
    pub fn set_ask_retention_days(&mut self, days: u64) -> AppResult<()> {
        if !(1..=3_650).contains(&days) {
            return Err(AppError::Domain(DomainError::validation(
                "E_RETENTION_DAYS",
                "ask retention must be between 1 and 3,650 days",
            )));
        }
        let now = UtcInstant::now();
        self.require_reauth()?;
        let actor = self.actor()?;
        let value = serde_json::json!(days);
        self.store.transact(|tx| {
            tx.set_setting("ask.retention_days", &value, now)?;
            tx.append_audit(
                &actor,
                "ask.retention_changed",
                "setting",
                "ask.retention_days",
                serde_json::json!({"days": days, "reauth": true}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn work_calendar(&self) -> AppResult<hragents_core::calendar::WorkCalendar> {
        self.require_read()?;
        let mask = self
            .store
            .setting("payroll.workweek_mask")?
            .and_then(|value| value.as_u64())
            .unwrap_or(u64::from(hragents_core::calendar::MON_FRI_MASK)) as u8;
        let holidays = self
            .store
            .list_public_holidays()?
            .into_iter()
            .map(|holiday| holiday.date);
        Ok(hragents_core::calendar::WorkCalendar::new(mask, holidays))
    }

    /// Build a payroll proposal for every employee in the period. Hire/exit
    /// proration, approved unpaid leave, and holidays are deterministic and go
    /// into the input. Missing check-ins and overtime are evidence only: they
    /// are reported and never priced until a named operator confirms them.
    pub fn payroll_period_info(&self, period: BusinessDate) -> AppResult<PayrollPeriodInfo> {
        self.require_read()?;
        let calendar = self.work_calendar()?;
        Ok(PayrollPeriodInfo {
            period,
            working_days: calendar.working_days_in_month(period.start_of_month()),
            holidays: self.store().list_public_holidays()?,
        })
    }

    pub fn payroll_preview(&mut self, period: BusinessDate) -> AppResult<PayrollPreview> {
        self.payroll_preview_for_kind(period, PayrollKind::Monthly)
    }

    /// Kind-aware preview: the statutory-review gate shown to the
    /// operator must be the gate compute will enforce for THIS kind
    /// (Final additionally requires the severance-formula review).
    /// Employees who cannot be priced land in `incomplete` instead of
    /// failing the whole preview; compute refuses while any remain.
    /// Content fingerprint over every input that can influence a
    /// payroll preview (strict projections for the large tables,
    /// hashed review output, raw setting values). `audit_log` is
    /// deliberately excluded — preview appends its own receipt per
    /// call, which must not self-invalidate the cache.
    fn payroll_preview_fingerprint(
        &self,
        kind: PayrollKind,
        period: BusinessDate,
    ) -> AppResult<String> {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        let mut add = |text: &str| {
            hasher.update(text.as_bytes());
            hasher.update(b"\n");
        };
        for key in [
            "payroll.thr_policy",
            "payroll.thr_policy_confirmed",
            "payroll.thr_pph21_withhold",
            "payroll.thr_pph21_confirmed",
            "payroll.leave_payout_divisor_days",
            "payroll.workweek_mask",
        ] {
            let value = self
                .store
                .setting(key)?
                .map(|value| value.to_string())
                .unwrap_or_default();
            add(&format!("setting:{key}={value}"));
        }
        let month_start = period.start_of_month();
        let month_end = period.end_of_month();
        for row in self.store.preview_employee_rows(month_start, month_end)? {
            add(&format!("emp:{row:?}"));
        }
        for row in self.store.preview_compensation_rows(month_end)? {
            add(&format!("comp:{row:?}"));
        }
        for row in self.store.preview_checkin_rows(month_start, month_end)? {
            add(&format!("chk:{row:?}"));
        }
        for row in self
            .store
            .preview_leave_request_rows(month_start, month_end)?
        {
            add(&format!("lreq:{row:?}"));
        }
        for row in self.store.preview_leave_balance_rows(period.year())? {
            add(&format!("lbal:{row:?}"));
        }
        for row in self.store.preview_loan_rows(month_end)? {
            add(&format!("loan:{row:?}"));
        }
        for row in self.store.list_shifts()? {
            add(&format!(
                "shift:{}|{}|{}|{}|{}",
                row.id, row.name, row.workdays_mask, row.end_minute, row.grace_minutes
            ));
        }
        for holiday in self.store.list_public_holidays()? {
            add(&format!("hol:{}", holiday.date));
        }
        for leave_type in self.store.list_leave_types()? {
            add(&format!("ltype:{}:{}", leave_type.id, leave_type.paid));
        }
        let rate_tables = self.store.rate_tables(period)?;
        for table_kind in [
            hragents_core::payroll::RateTableKind::BpjsKesehatan,
            hragents_core::payroll::RateTableKind::BpjsKetenagakerjaanJht,
            hragents_core::payroll::RateTableKind::BpjsKetenagakerjaanJp,
            hragents_core::payroll::RateTableKind::BpjsJkk,
            hragents_core::payroll::RateTableKind::BpjsJkm,
            hragents_core::payroll::RateTableKind::Pph21Ter,
            hragents_core::payroll::RateTableKind::Pph21Ptkp,
            hragents_core::payroll::RateTableKind::Pph21Annual,
            hragents_core::payroll::RateTableKind::OvertimePremium,
            hragents_core::payroll::RateTableKind::ThrFormula,
            hragents_core::payroll::RateTableKind::SeveranceFormula,
            hragents_core::payroll::RateTableKind::MinimumWage,
        ] {
            let Some(table) = rate_tables.get(table_kind) else {
                continue;
            };
            add(&format!(
                "rate:{}:{}:{}:{}",
                table_kind.as_str(),
                table.id,
                table.verified,
                table.content_hash()
            ));
            if table_kind == hragents_core::payroll::RateTableKind::SeveranceFormula {
                // content_hash sorts entries; severance lookup is
                // position-ordered first-match — include the order.
                for (position, entry) in table.entries.iter().enumerate() {
                    add(&format!(
                        "sev:{}:{:?}:{:?}",
                        position, entry.key, entry.multiplier_bp
                    ));
                }
            }
        }
        add(
            &serde_json::to_string(&self.review_issues_for_kind(kind, period)?)
                .map_err(|error| AppError::Export(error.to_string()))?,
        );
        Ok(hragents_core::audit::hex_sha256(&hasher.finalize()))
    }

    /// Cached preview for display paths (dialog reopen). The cache is
    /// keyed by (kind, period, content fingerprint); a hit still
    /// appends the preview_viewed receipt (audit semantics unchanged).
    /// Compute never uses this — it re-derives fresh.
    pub fn payroll_preview_for_kind(
        &mut self,
        period: BusinessDate,
        kind: PayrollKind,
    ) -> AppResult<PayrollPreview> {
        self.require_read()?;
        let fingerprint = self.payroll_preview_fingerprint(kind, period)?;
        let cache_key = format!("{kind:?}:{period}:{fingerprint}");
        let hit = self
            .preview_cache
            .as_ref()
            .filter(|(key, _)| *key == cache_key)
            .map(|(_, preview)| preview.clone());
        if let Some(preview) = hit {
            self.append_audit(
                "payroll.preview_viewed",
                "payroll_period",
                &period.to_string(),
                serde_json::json!({}),
                UtcInstant::now(),
            )?;
            return Ok(preview);
        }
        let preview = self.payroll_preview_for_kind_fresh(period, kind)?;
        self.preview_cache = Some((cache_key, preview.clone()));
        Ok(preview)
    }

    fn payroll_preview_for_kind_fresh(
        &mut self,
        period: BusinessDate,
        kind: PayrollKind,
    ) -> AppResult<PayrollPreview> {
        self.require_read()?;
        // Bulk salary read: one audited receipt per preview (the Payslip
        // screen opens previews repeatedly; per-employee rows would flood
        // the chain without adding reconstruction value).
        self.append_audit(
            "payroll.preview_viewed",
            "payroll_period",
            &period.to_string(),
            serde_json::json!({}),
            UtcInstant::now(),
        )?;
        let (thr_policy, thr_policy_confirmed) = self.thr_policy_state()?;
        let (thr_pph21_withhold, thr_pph21_confirmed) = self.thr_pph21_state()?;
        let rate_tables = self.store.rate_tables(period)?;
        let leave_divisor = self
            .store
            .setting("payroll.leave_payout_divisor_days")?
            .and_then(|value| value.as_u64())
            .map_or(30, |value| u32::try_from(value).unwrap_or(30).max(1));
        let leave_balances = self.store.list_leave_balances(period.year())?;
        let loans = self
            .store
            .active_loans_started_on_or_before(period.end_of_month())?;
        let calendar = self.work_calendar()?;
        let holidays: Vec<BusinessDate> = calendar.holidays().iter().copied().collect();
        let month_start = period.start_of_month();
        let month_end = period.end_of_month();
        let shifts = self.store.list_shifts()?;
        let leave_types: HashMap<LeaveTypeId, LeaveType> = self
            .store
            .list_leave_types()?
            .into_iter()
            .map(|leave_type| (leave_type.id, leave_type))
            .collect();
        // Approved leave overlapping this period only (SQL window), then
        // grouped once by employee: the per-employee loop below must not
        // rescan the company's whole leave history per head.
        let approved_leave = self.store.list_leave_requests_filtered(
            Some(LeaveStatus::Approved),
            None,
            Some((month_start, month_end)),
        )?;
        let mut leave_by_employee: HashMap<
            hragents_core::ids::EmployeeId,
            Vec<&hragents_core::leave::LeaveRequest>,
        > = HashMap::new();
        for request in &approved_leave {
            leave_by_employee
                .entry(request.employee_id)
                .or_default()
                .push(request);
        }
        // Paid unused-leave balance per employee: the SUM across paid
        // leave types (the payout ceiling is the total paid balance the
        // employee could be paid out, not the single largest type).
        let mut unused_leave_by_employee: HashMap<hragents_core::ids::EmployeeId, i32> =
            HashMap::new();
        for balance in &leave_balances {
            if leave_types
                .get(&balance.leave_type_id)
                .is_some_and(|leave_type| leave_type.paid)
            {
                let entry = unused_leave_by_employee
                    .entry(balance.employee_id)
                    .or_insert(0);
                *entry = entry.saturating_add(balance.available_x2());
            }
        }
        let mut loans_by_employee: HashMap<
            hragents_core::ids::EmployeeId,
            Vec<&hragents_core::loans::EmployeeLoan>,
        > = HashMap::new();
        for loan in &loans {
            loans_by_employee
                .entry(loan.employee_id)
                .or_default()
                .push(loan);
        }
        let mut checkins_by_employee: HashMap<
            hragents_core::ids::EmployeeId,
            Vec<hragents_core::attendance::Checkin>,
        > = HashMap::new();
        for checkin in self.store.list_checkins_in_range(month_start, month_end)? {
            checkins_by_employee
                .entry(checkin.employee_id)
                .or_default()
                .push(checkin);
        }
        let shifts_by_id: HashMap<hragents_core::ids::ShiftId, &hragents_core::attendance::Shift> =
            shifts.iter().map(|shift| (shift.id, shift)).collect();
        // One compensation preload for the whole roster (rows effective
        // on/before month-end cover both the as-of-eligible-start pick
        // and mid-period change detection) instead of one statement
        // preparation per employee at 10k scale.
        let mut compensations_by_employee: HashMap<
            hragents_core::ids::EmployeeId,
            Vec<Compensation>,
        > = HashMap::new();
        for row in self.store.compensations_effective_on_or_before(month_end)? {
            compensations_by_employee
                .entry(row.employee_id)
                .or_default()
                .push(row);
        }
        // Adjustment previews price corrected values against the
        // approved Monthly baseline: employees without a baseline line
        // are incomplete (compute refuses them with a blocking
        // anomaly instead of silently pricing a full monthly line).
        let adjustment_baseline_employees: std::collections::HashSet<EmployeeId> =
            if kind == PayrollKind::Adjustment {
                match self.adjustment_baseline_run(period)? {
                    Some(baseline_run) => baseline_run
                        .lines
                        .iter()
                        .map(|line| line.employee_id)
                        .collect(),
                    None => std::collections::HashSet::new(),
                }
            } else {
                std::collections::HashSet::new()
            };
        let mut lines = Vec::new();
        let mut incomplete: Vec<PayrollPreviewIncomplete> = Vec::new();
        for employee in self.store.list_employees()? {
            if employee.hire_date > month_end {
                continue;
            }
            if employee.end_date.is_some_and(|end| end < month_start) {
                continue;
            }
            let eligible_start = employee.hire_date.max(month_start);
            let eligible_end = employee.end_date.unwrap_or(month_end).min(month_end);
            // Resolve compensation as of the eligible start, not period
            // start: offer onboarding (and any mid-month hire) makes pay
            // effective on the hire date, so a period-start lookup would
            // report "missing" for every normal mid-month hire. The
            // preloaded rows serve both this and the mid-period-change
            // detection below (effective-descending per employee).
            let comp_rows: &[Compensation] = compensations_by_employee
                .get(&employee.id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let Some(compensation) = comp_rows
                .iter()
                .filter(|row| row.effective_from <= eligible_start)
                .max_by_key(|row| row.effective_from)
                .cloned()
            else {
                incomplete.push(PayrollPreviewIncomplete {
                    employee_id: employee.id,
                    employee_no: employee.employee_no.clone(),
                    full_name: employee.full_name.clone(),
                    reasons: vec!["missing_compensation".to_owned()],
                });
                continue;
            };
            if kind == PayrollKind::Adjustment
                && !adjustment_baseline_employees.contains(&employee.id)
            {
                incomplete.push(PayrollPreviewIncomplete {
                    employee_id: employee.id,
                    employee_no: employee.employee_no.clone(),
                    full_name: employee.full_name.clone(),
                    reasons: vec!["missing_baseline".to_owned()],
                });
                continue;
            }
            // Per-employee calendar: the assigned shift's workweek (plus
            // company holidays) drives proration for this employee; an
            // unassigned employee keeps the company workweek. A dangling
            // shift reference is a hard error below, never a silent
            // fallthrough to some other shift's calendar.
            let assigned_shift = employee
                .shift_id
                .and_then(|sid| shifts_by_id.get(&sid).copied());
            if employee.shift_id.is_some() && assigned_shift.is_none() {
                incomplete.push(PayrollPreviewIncomplete {
                    employee_id: employee.id,
                    employee_no: employee.employee_no.clone(),
                    full_name: employee.full_name.clone(),
                    reasons: vec!["missing_shift".to_owned()],
                });
                continue;
            }
            let employee_calendar = hragents_core::calendar::WorkCalendar::new(
                assigned_shift
                    .map_or_else(|| calendar.workweek_mask(), |shift| shift.workdays_mask),
                holidays.iter().copied(),
            );
            let employee_working_days = employee_calendar.working_days_in_month(month_start);
            let eligible_workdays =
                employee_calendar.working_days_between(eligible_start, eligible_end);
            let non_employed_workdays = employee_working_days.saturating_sub(eligible_workdays);

            let checkins = checkins_by_employee
                .get(&employee.id)
                .map(|rows| {
                    rows.iter()
                        .filter(|checkin| {
                            checkin.date >= eligible_start && checkin.date <= eligible_end
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut per_day: BTreeMap<BusinessDate, (i64, i64)> = BTreeMap::new();
            for checkin in checkins {
                // Only workday check-ins count as presence. A Saturday
                // check-in must not offset a weekday absence (matching
                // `attendance_summary`), or missing-check-in deductions
                // silently vanish.
                if !employee_calendar.is_workday(checkin.date) {
                    continue;
                }
                per_day
                    .entry(checkin.date)
                    .and_modify(|slot| {
                        slot.0 = slot.0.min(checkin.in_minute);
                        slot.1 = slot.1.max(checkin.out_minute);
                    })
                    .or_insert((checkin.in_minute, checkin.out_minute));
            }
            let present_days = per_day.len() as u32;
            // Overtime measurement shift: the assigned shift, otherwise
            // the company default (first defined shift) — single-shift
            // installs are unchanged. (Dangling references already
            // continued above with a hard error pending.)
            let employee_shift = assigned_shift.or_else(|| shifts.first());
            let proposed_overtime_minutes = match employee_shift {
                Some(shift) => per_day
                    .values()
                    .map(|(_, out_minute)| shift.overtime_minutes(*out_minute))
                    .sum(),
                None => 0,
            };

            let mut paid_leave_x2 = 0_i32;
            let mut unpaid_leave_x2 = 0_i32;
            let mut anomalies = Vec::new();
            // A compensation row becoming effective inside the eligible
            // window means a single-rate preview cannot price the whole
            // period: surface it instead of silently using the rate at
            // eligible start for days after the change.
            let later_compensation = comp_rows
                .iter()
                .filter(|row| {
                    row.effective_from > eligible_start && row.effective_from <= eligible_end
                })
                .min_by_key(|row| row.effective_from)
                .cloned();
            let has_mid_period_comp_change = later_compensation.is_some();
            if let Some(later) = later_compensation {
                anomalies.push(format!(
                    "compensation changes on {} inside this period; preview prices the whole period at the rate effective {} — confirm any mid-period adjustment in the decision",
                    later.effective_from, eligible_start
                ));
            }
            let mut missing_leave_type_seen = false;
            for request in leave_by_employee.get(&employee.id).into_iter().flatten() {
                if request.end_date < eligible_start || request.start_date > eligible_end {
                    continue;
                }
                let overlap_start = request.start_date.max(eligible_start);
                let overlap_end = request.end_date.min(eligible_end);
                // Half-day flags belong to the request's own edges. When
                // the overlap is clamped to this period's window, the
                // original start/end flag must not migrate to the clamped
                // edge (that misstates pay by half a day at month bounds).
                let overlap_x2 = employee_calendar.leave_workdays_x2(
                    overlap_start,
                    overlap_end,
                    request.half_day_start && overlap_start == request.start_date,
                    request.half_day_end && overlap_end == request.end_date,
                );
                let full_x2 = employee_calendar.leave_workdays_x2(
                    request.start_date,
                    request.end_date,
                    request.half_day_start,
                    request.half_day_end,
                );
                if request.days_x2 != full_x2 {
                    anomalies.push(format!(
                        "approved leave {} records {} half-day(s) but the work calendar gives {}",
                        request.id, request.days_x2, full_x2
                    ));
                }
                match leave_types.get(&request.leave_type_id) {
                    Some(leave_type) if leave_type.paid => paid_leave_x2 += overlap_x2,
                    Some(_) => unpaid_leave_x2 += overlap_x2,
                    None => {
                        missing_leave_type_seen = true;
                        unpaid_leave_x2 += overlap_x2;
                        anomalies.push(format!(
                            "leave type {} is missing; treated as unpaid",
                            request.leave_type_id
                        ));
                    }
                }
            }

            let missing_checkin_x2 = (i64::from(eligible_workdays) * 2
                - i64::from(present_days) * 2
                - i64::from(paid_leave_x2)
                - i64::from(unpaid_leave_x2))
            .max(0) as i32;
            let deterministic_absence_x2 =
                i32::try_from(non_employed_workdays).unwrap_or(i32::MAX) * 2 + unpaid_leave_x2;
            let proposed_absence_x2 = deterministic_absence_x2 + missing_checkin_x2;

            if missing_checkin_x2 > 0 {
                anomalies.push(format!(
                    "{} half-day(s) have no check-in and no approved leave; confirm before deducting",
                    missing_checkin_x2
                ));
            }
            if proposed_overtime_minutes > 0 {
                anomalies.push(format!(
                    "{} overtime minute(s) need approval before they can be paid",
                    proposed_overtime_minutes
                ));
            }
            if employee_shift.is_none() {
                anomalies.push(
                    "no shift is defined; lateness and overtime cannot be measured".to_owned(),
                );
            }

            let unused_leave_x2 = unused_leave_by_employee
                .get(&employee.id)
                .copied()
                .unwrap_or(0)
                .max(0);
            let mut employee_loans: Vec<&EmployeeLoan> = loans_by_employee
                .get(&employee.id)
                .into_iter()
                .flatten()
                .copied()
                .filter(|loan| {
                    loan.status == hragents_core::loans::LoanStatus::Active
                        && loan.start_date <= eligible_end
                })
                .collect();
            employee_loans.sort_by_key(|loan| loan.start_date);
            if employee_loans.len() > 1 {
                anomalies.push(
                    "more than one active loan exists; the oldest is proposed, choose the \
                     intended loan in the decision"
                        .to_owned(),
                );
            }
            let active_loan = employee_loans.first().copied();
            let monthly_wage = compensation
                .base_salary
                .checked_add(compensation.fixed_allowances)?;
            let leave_payout_per_day = monthly_wage.mul_ratio(1, i64::from(leave_divisor))?;

            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                compensation.base_salary,
            );
            input.fixed_allowances = compensation.fixed_allowances;
            input.variable_allowances = compensation.variable_allowances;
            input.working_days = employee_working_days;
            input.absence_days = u32::try_from(deterministic_absence_x2 / 2).unwrap_or(u32::MAX);
            input.absence_half_days = u32::try_from(deterministic_absence_x2 % 2).unwrap_or(0);
            // Service measured to the eligible end (exit date when the
            // employee leaves mid-period), not to month-end: a mid-month
            // leaver must not gain a phantom month of THR/severance service.
            input.service_months = employee.hire_date.months_between(eligible_end);
            input.unused_leave_days_x2 = unused_leave_x2;
            input.leave_payout_per_day = leave_payout_per_day;
            input.leave_payout_divisor_days = leave_divisor;
            // Attendance and overtime stay out of the priced input by default.
            input.overtime_minutes = 0;
            input.thr_absence_proration = false;
            input.thr_pph21_withhold = thr_pph21_withhold;
            let suggested_severance =
                suggested_severance(monthly_wage, input.service_months, &rate_tables, period)
                    .unwrap_or(Money::ZERO);

            let requires_confirmation = missing_checkin_x2 > 0
                || proposed_overtime_minutes > 0
                || has_mid_period_comp_change
                || missing_leave_type_seen
                || employee_loans.len() > 1
                || employee_shift.is_none();
            lines.push(PayrollPreviewLine {
                input,
                employee_no: employee.employee_no.clone(),
                job_title: employee.job_title.clone(),
                working_days: employee_working_days,
                eligible_workdays,
                non_employed_workdays,
                present_days,
                paid_leave_x2,
                unpaid_leave_x2,
                missing_checkin_x2,
                proposed_absence_x2,
                proposed_overtime_minutes,
                unused_leave_x2,
                leave_payout_per_day,
                active_loan_id: active_loan.map(|loan| loan.id),
                loan_outstanding: active_loan.map_or(Money::ZERO, |loan| loan.outstanding),
                suggested_severance,
                requires_confirmation,
                anomalies,
            });
        }
        let blocking = lines
            .iter()
            .filter(|line| line.requires_confirmation)
            .count();
        let reviews = self.review_issues_for_kind(kind, period)?;
        let review_ready = reviews.is_empty();
        Ok(PayrollPreview {
            period,
            kind,
            lines,
            incomplete,
            blocking,
            requires_confirmation: blocking > 0,
            thr_policy,
            thr_policy_confirmed,
            thr_pph21_withhold,
            thr_pph21_confirmed,
            review_ready,
            reviews,
        })
    }

    fn preview_drafts_key(kind: PayrollKind, period: BusinessDate) -> String {
        let period = match kind {
            PayrollKind::Monthly | PayrollKind::Thr | PayrollKind::Adjustment => {
                period.start_of_month()
            }
            PayrollKind::Final => period,
        };
        format!(
            "payroll_preview_drafts:{}:{period}",
            format!("{kind:?}").to_lowercase()
        )
    }

    /// Server-persisted preview decision drafts for one (kind, period):
    /// closing the preview dialog or locking the app no longer loses
    /// hundreds of per-employee decisions. Drafts are advisory state
    /// only — compute always re-derives and re-validates from a fresh
    /// preview, and a successful compute clears them.
    pub fn payroll_preview_drafts(
        &self,
        kind: PayrollKind,
        period: BusinessDate,
    ) -> AppResult<serde_json::Value> {
        self.require_read()?;
        Ok(self
            .store
            .setting(&Self::preview_drafts_key(kind, period))?
            .unwrap_or_else(|| serde_json::json!({})))
    }

    pub fn save_payroll_preview_drafts(
        &mut self,
        kind: PayrollKind,
        period: BusinessDate,
        drafts: serde_json::Value,
    ) -> AppResult<()> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        self.require_active()?;
        if !drafts.is_object() {
            return Err(AppError::Domain(DomainError::validation(
                "E_PREVIEW_DRAFTS",
                "preview drafts must be a JSON object keyed by employee id",
            )));
        }
        if serde_json::to_string(&drafts)
            .map_err(|error| {
                AppError::Domain(DomainError::validation(
                    "E_PREVIEW_DRAFTS",
                    error.to_string(),
                ))
            })?
            .len()
            > 1_000_000
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_PREVIEW_DRAFTS",
                "preview drafts exceed the 1 MB limit",
            )));
        }
        let now = UtcInstant::now();
        let key = Self::preview_drafts_key(kind, period);
        let count = drafts.as_object().map(|d| d.len()).unwrap_or(0);
        let kind_label = format!("{kind:?}").to_lowercase();
        self.transact_audit(
            "payroll.preview_drafts_saved",
            "payroll_period",
            &period.to_string(),
            serde_json::json!({"kind": kind_label, "drafts": count}),
            now,
            |tx| {
                tx.set_setting(&key, &drafts, now)?;
                Ok(())
            },
        )
    }

    pub fn compute_payroll(
        &mut self,
        kind: PayrollKind,
        period: BusinessDate,
        inputs: Vec<PayrollInput>,
    ) -> AppResult<PayrollView> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        for input in &inputs {
            // PayrollInput carries no loan_id, so a loan deduction on this
            // path could never post a repayment to the loan ledger: the
            // approval loop only posts operator_inputs, which stay empty
            // here. Refuse it and direct the operator to the preview path,
            // which selects the loan, caps the deduction, and posts at
            // sign-off.
            if !input.loan_deduction.is_zero() {
                return Err(AppError::Domain(DomainError::validation(
                    "E_LOAN_REQUIRED",
                    format!(
                        "{}: record loan deductions through the payroll preview so the repayment posts to the loan ledger",
                        input.employee_name
                    ),
                )));
            }
            // Parity with compute_payroll_from_preview: kind-restricted
            // inputs are rejected here instead of being silently dropped.
            if kind != PayrollKind::Final
                && (!input.severance_pay.is_zero()
                    || input.unused_leave_days_x2 != 0
                    || !input.leave_payout_per_day.is_zero())
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_KIND_INPUT",
                    format!(
                        "{}: severance and leave payout are only allowed on a final settlement",
                        input.employee_name
                    ),
                )));
            }
            if kind == PayrollKind::Thr
                && (!input.bonus.is_zero() || !input.additional_allowance.is_zero())
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_KIND_INPUT",
                    format!(
                        "{}: bonus and additional allowance are not part of a THR run",
                        input.employee_name
                    ),
                )));
            }
            for (label, amount) in [
                ("bonus", input.bonus),
                ("additional allowance", input.additional_allowance),
                ("other deductions", input.other_deductions),
                ("severance", input.severance_pay),
                ("leave payout day rate", input.leave_payout_per_day),
            ] {
                if amount < Money::ZERO {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_PAYROLL_NEGATIVE_INPUT",
                        format!("{}: {label} cannot be negative", input.employee_name),
                    )));
                }
            }
        }
        let mut inputs = inputs;
        if kind == PayrollKind::Thr {
            // Parity with the preview path: the confirmed THR policy wins.
            // The review gate binds the confirmed state, so per-input flags
            // are aligned here instead of letting divergent flags through.
            // THR is calendar-month scoped; see the normalization below.
            let (policy, confirmed) = self.thr_policy_state()?;
            if !confirmed {
                return Err(AppError::Domain(DomainError::validation(
                    "E_THR_POLICY_REQUIRED",
                    "confirm whether absence prorates THR before running a THR payroll",
                )));
            }
            let (withhold, withhold_confirmed) = self.thr_pph21_state()?;
            if !withhold_confirmed {
                return Err(AppError::Domain(DomainError::validation(
                    "E_THR_PPH21_POLICY_REQUIRED",
                    "confirm whether THR withholds PPh 21 before running a THR payroll",
                )));
            }
            let prorate = policy == "prorate_by_absence";
            for input in &mut inputs {
                input.thr_absence_proration = prorate;
                input.thr_pph21_withhold = withhold;
            }
        }
        self.compute_payroll_with_confirmations(
            kind,
            period,
            PayrollRunRequest {
                inputs,
                operator_inputs: Vec::new(),
                confirmations: &[],
                thr_policy: None,
                thr_pph21_withhold: None,
            },
        )
    }

    /// An approved run that would double-pay `kind`/`period` for these
    /// employees. Monthly/THR compare by exact normalized period;
    /// Adjustment coexists with its Monthly baseline only; Final
    /// prices a full monthly wage plus severance, so it conflicts
    /// CROSS-KIND with any approved Monthly/Adjustment/Final line for
    /// the same employee in the same calendar month — whatever the
    /// exact period day stored on the run.
    fn approved_duplicate_conflict(
        &self,
        kind: PayrollKind,
        period: BusinessDate,
        employee_ids: &[EmployeeId],
        exclude_run: Option<PayrollRunId>,
    ) -> AppResult<Option<PayrollRun>> {
        // Only the target month's approved runs can conflict — hydrate
        // those, never a decade of payroll lines.
        let runs = self
            .store
            .approved_payroll_runs_in_range(period.start_of_month(), period.end_of_month())?;
        // A chained adjustment baselines on the current chain tip for each
        // employee; that predecessor is the one approved Adjustment that
        // must NOT count as a duplicate (it is being corrected, not paid
        // twice). Any other overlapping approved Adjustment still refuses.
        let chain_tips: std::collections::HashMap<EmployeeId, PayrollRunId> = employee_ids
            .iter()
            .filter_map(|employee_id| {
                Self::chain_tip_in_runs(&runs, *employee_id).map(|tip| (*employee_id, tip))
            })
            .collect();
        Ok(runs.into_iter().find(|other| {
            if other.status != hragents_core::payroll::RunStatus::Approved
                || Some(other.id) == exclude_run
            {
                return false;
            }
            let same_month = other.period.start_of_month() == period.start_of_month();
            let overlaps = other
                .lines
                .iter()
                .any(|line| employee_ids.contains(&line.employee_id));
            match kind {
                // An approved Adjustment COEXISTS with its Monthly
                // baseline by design (it corrects it); only a second
                // Monthly for the exact period conflicts — plus any
                // Final settlement for the same employee-month, whose
                // wage component would pay the month a second time.
                PayrollKind::Monthly => {
                    (other.kind == PayrollKind::Monthly && other.period == period)
                        || (other.kind == PayrollKind::Final && same_month && overlaps)
                }
                PayrollKind::Thr => other.kind == PayrollKind::Thr && other.period == period,
                // One Adjustment lineage per employee per month: a second
                // delta for the same employee would silently re-baseline —
                // unless it chains onto the current tip (see chain_tips),
                // which is a correction of that delta, not a re-pay. A
                // Final settlement for the same employee-month also
                // conflicts (its wage component already settled).
                PayrollKind::Adjustment => {
                    let is_chain_tip = other.kind == PayrollKind::Adjustment
                        && employee_ids
                            .iter()
                            .filter(|employee_id| {
                                other
                                    .lines
                                    .iter()
                                    .any(|line| line.employee_id == **employee_id)
                            })
                            .all(|employee_id| chain_tips.get(employee_id) == Some(&other.id));
                    ((other.kind == PayrollKind::Adjustment && !is_chain_tip)
                        || other.kind == PayrollKind::Final)
                        && same_month
                        && overlaps
                }
                PayrollKind::Final => {
                    (other.kind == PayrollKind::Final
                        || other.kind == PayrollKind::Monthly
                        || other.kind == PayrollKind::Adjustment)
                        && same_month
                        && overlaps
                }
            }
        }))
    }

    /// The approved Monthly run an Adjustment for `period` corrects
    /// (month-scoped), if one exists.
    fn adjustment_baseline_run(
        &self,
        period: BusinessDate,
    ) -> AppResult<Option<hragents_core::payroll::PayrollRun>> {
        let runs = self
            .store
            .approved_payroll_runs_in_range(period.start_of_month(), period.end_of_month())?;
        Ok(runs
            .into_iter()
            .find(|run| run.kind == PayrollKind::Monthly))
    }

    /// Chain tip for `employee_id` within an already-fetched approved-run
    /// list: the approved Monthly root, then the unique approved
    /// Adjustment successor (baseline == current tip) that carries the
    /// employee, repeatedly. Branching or a cycle yields None (fail
    /// closed: no exemption, and resolution errors at compute time).
    fn chain_tip_in_runs(runs: &[PayrollRun], employee_id: EmployeeId) -> Option<PayrollRunId> {
        use hragents_core::payroll::RunStatus;
        let mut current = runs
            .iter()
            .find(|run| run.kind == PayrollKind::Monthly && run.status == RunStatus::Approved)?
            .id;
        let mut visited = std::collections::HashSet::new();
        visited.insert(current);
        loop {
            let mut successors = runs.iter().filter(|run| {
                run.kind == PayrollKind::Adjustment
                    && run.status == RunStatus::Approved
                    && run.baseline_run_id == Some(current)
                    && run.lines.iter().any(|line| line.employee_id == employee_id)
            });
            let Some(next) = successors.next() else {
                return Some(current);
            };
            if successors.next().is_some() {
                return None;
            }
            if !visited.insert(next.id) {
                return None;
            }
            current = next.id;
        }
    }

    /// The approved predecessor chain for one employee in `period`:
    /// Monthly root first, then each approved Adjustment link whose
    /// baseline is the previous link and which carries the employee.
    /// Empty when no approved Monthly exists for the period.
    fn adjustment_chain_for_employee(
        &self,
        period: BusinessDate,
        employee_id: EmployeeId,
    ) -> AppResult<Vec<PayrollRun>> {
        use hragents_core::payroll::RunStatus;
        let runs = self
            .store
            .approved_payroll_runs_in_range(period.start_of_month(), period.end_of_month())?;
        let Some(root) = runs
            .iter()
            .find(|run| run.kind == PayrollKind::Monthly && run.status == RunStatus::Approved)
            .cloned()
        else {
            return Ok(Vec::new());
        };
        let mut chain = vec![root.clone()];
        let mut visited = std::collections::HashSet::new();
        visited.insert(root.id);
        let mut current = root.id;
        loop {
            let mut successors = runs.iter().filter(|run| {
                run.kind == PayrollKind::Adjustment
                    && run.status == RunStatus::Approved
                    && run.baseline_run_id == Some(current)
                    && run.lines.iter().any(|line| line.employee_id == employee_id)
            });
            let Some(next) = successors.next() else {
                break;
            };
            if successors.next().is_some() {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_BRANCH",
                    "more than one approved adjustment chains onto the same predecessor for this employee; supersede the competing adjustment first",
                )));
            }
            if !visited.insert(next.id) {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_CYCLE",
                    "the approved adjustment chain contains a cycle",
                )));
            }
            chain.push(next.clone());
            current = next.id;
        }
        Ok(chain)
    }

    /// Effective (already-paid) baseline line for one employee: the
    /// Monthly line plus every approved chained delta, loan-adjusted by
    /// the core. Returns the line and the chain tip run id to stamp as
    /// `baseline_run_id`. None when there is no approved Monthly, or the
    /// employee has no line in it (the caller then falls back to the
    /// core blocking-anomaly path, preserving prior behaviour).
    fn effective_adjustment_baseline(
        &self,
        period: BusinessDate,
        employee_id: EmployeeId,
    ) -> AppResult<Option<(PayrollLine, PayrollRunId)>> {
        let chain = self.adjustment_chain_for_employee(period, employee_id)?;
        let Some(root) = chain.first() else {
            return Ok(None);
        };
        let Some(monthly_line) = root
            .lines
            .iter()
            .find(|line| line.employee_id == employee_id)
        else {
            return Ok(None);
        };
        let links: Vec<AdjustmentChainLink> = chain.iter().map(AdjustmentChainLink::from).collect();
        validate_adjustment_chain(&links, employee_id)?;
        let mut delta_refs: Vec<&PayrollLine> = Vec::new();
        for link_run in &chain[1..] {
            match link_run
                .lines
                .iter()
                .find(|line| line.employee_id == employee_id)
            {
                Some(line) => delta_refs.push(line),
                None => {
                    return Err(AppError::Domain(DomainError::conflict(
                        "E_ADJUSTMENT_CHAIN_EMPLOYEE_MISSING",
                        format!(
                            "employee is missing from approved adjustment {} in the chain",
                            link_run.id
                        ),
                    )));
                }
            }
        }
        let effective = effective_baseline_line(monthly_line, &delta_refs)?;
        let tip = chain.last().map(|run| run.id).ok_or_else(|| {
            AppError::Domain(DomainError::conflict(
                "E_ADJUSTMENT_CHAIN_EMPTY",
                "the adjustment chain is empty",
            ))
        })?;
        Ok(Some((effective, tip)))
    }

    /// Sign-off guard: the run's stamped baseline must still resolve to
    /// an approved chain (Monthly root, then approved Adjustment links
    /// back to that baseline) covering every employee in the run.
    fn adjustment_baseline_chain_ok(
        &self,
        baseline_id: PayrollRunId,
        employee_ids: &[EmployeeId],
    ) -> AppResult<bool> {
        use hragents_core::payroll::RunStatus;
        let mut reversed: Vec<PayrollRun> = Vec::new();
        let mut visited = std::collections::HashSet::new();
        let mut current = baseline_id;
        loop {
            if !visited.insert(current) {
                return Ok(false);
            }
            let run = self.store.payroll_run(current)?;
            if run.status != RunStatus::Approved {
                return Ok(false);
            }
            let (kind, baseline) = (run.kind, run.baseline_run_id);
            reversed.push(run);
            match (kind, baseline) {
                (PayrollKind::Monthly, None) => break,
                (PayrollKind::Adjustment, Some(prev)) => current = prev,
                _ => return Ok(false),
            }
        }
        reversed.reverse();
        let links: Vec<AdjustmentChainLink> =
            reversed.iter().map(AdjustmentChainLink::from).collect();
        for employee_id in employee_ids {
            if validate_adjustment_chain(&links, *employee_id).is_err() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn compute_payroll_with_confirmations(
        &mut self,
        kind: PayrollKind,
        period: BusinessDate,
        request: PayrollRunRequest<'_>,
    ) -> AppResult<PayrollView> {
        let PayrollRunRequest {
            inputs,
            operator_inputs,
            confirmations,
            thr_policy,
            thr_pph21_withhold,
        } = request;
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        let now = UtcInstant::now();
        self.require_active()?;
        // Monthly and THR runs are calendar-month scoped. Normalize to the
        // first of the month so two runs in the same month cannot both be
        // approved: the duplicate guard and the partial unique index compare
        // exact days, and a mid-month period would bypass both and pay twice.
        let period = match kind {
            PayrollKind::Monthly | PayrollKind::Thr | PayrollKind::Adjustment => {
                period.start_of_month()
            }
            PayrollKind::Final => period,
        };
        let candidate_ids: Vec<EmployeeId> = inputs.iter().map(|input| input.employee_id).collect();
        if let Some(existing) =
            self.approved_duplicate_conflict(kind, period, &candidate_ids, None)?
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_PAYROLL_ALREADY_APPROVED",
                format!(
                    "a {:?} payroll run for {} is already approved ({}); refusing to pay twice — supersede the approved run before recomputing",
                    existing.kind, existing.period, existing.id
                ),
            )));
        }
        self.require_reviews_for_compute(kind, period)?;
        let actor = self.actor()?;
        let tables = self.store.rate_tables(period)?;
        let mut employees = BTreeMap::new();
        for employee in self.store.list_employees()? {
            employees.insert(employee.id, employee);
        }
        // Adjustment runs price corrected-minus-baseline deltas against
        // the approved chain for the month (loans excluded — a delta
        // repayment would need negative ledger postings). Adj1 baselines
        // on the approved Monthly; Adj2 baselines on the EFFECTIVE line
        // (Monthly + Adj1) and stamps Adj1 as its predecessor, so
        // Monthly + Adj1 + Adj2 always equals the latest corrected line.
        // One run carries one baseline stamp, so every input employee
        // must resolve to the same chain tip.
        let mut effective_baselines: BTreeMap<EmployeeId, PayrollLine> = BTreeMap::new();
        let mut baseline_run_id: Option<PayrollRunId> = None;
        if kind == PayrollKind::Adjustment {
            let Some(monthly_root) = self.adjustment_baseline_run(period)? else {
                return Err(AppError::Domain(DomainError::validation(
                    "E_ADJUSTMENT_NO_BASELINE",
                    "no approved monthly run exists for this period to adjust; approve the monthly run first",
                )));
            };
            for input in &inputs {
                let Some((effective, tip)) =
                    self.effective_adjustment_baseline(period, input.employee_id)?
                else {
                    // No baseline line for this employee: the core flags
                    // a blocking anomaly instead of pricing a full line.
                    continue;
                };
                match baseline_run_id {
                    Some(existing) if existing == tip => {}
                    Some(existing) => {
                        return Err(AppError::Domain(DomainError::conflict(
                            "E_ADJUSTMENT_CHAIN_DIVERGENT",
                            format!(
                                "employees in one adjustment run must share the same approved predecessor ({} vs {}); split the run by predecessor",
                                existing, tip
                            ),
                        )));
                    }
                    None => baseline_run_id = Some(tip),
                }
                effective_baselines.insert(input.employee_id, effective);
            }
            if baseline_run_id.is_none() {
                // Every input lacked a baseline line (blocked by anomaly);
                // provenance still names the approved Monthly root.
                baseline_run_id = Some(monthly_root.id);
            }
        }
        let baseline_lines: BTreeMap<EmployeeId, &PayrollLine> = effective_baselines
            .iter()
            .map(|(employee_id, line)| (*employee_id, line))
            .collect();
        let mut run = hragents_core::payroll::compute_run_with_baseline(
            kind,
            period,
            &inputs,
            &employees,
            &tables,
            &baseline_lines,
            baseline_run_id,
            now,
        )?;
        run.operator_inputs = operator_inputs;
        // Maker–checker provenance: who computed this run. Approval refuses
        // the same operator when a second active operator exists.
        run.computed_by = Some(actor.actor_id.parse().map_err(|_| {
            AppError::Domain(DomainError::conflict(
                "E_ACTOR",
                "the signed-in operator could not be resolved",
            ))
        })?);
        let blocking = run.blocking_count();
        let subject_id = run.id.to_string();
        let title = format!("Sign off {:?} {}", kind, period).to_lowercase();
        let summary = format!("{} line(s), net {}", run.lines.len(), run.totals.net);
        let confirmation_payload = confirmations
            .iter()
            .map(|decision| {
                serde_json::json!({
                    "employee_id": decision.employee_id.to_string(),
                    "deduct_missing_checkin_x2": decision.deduct_missing_checkin_x2,
                    "approved_overtime_minutes": decision.approved_overtime_minutes,
                    "bonus_sen": decision.bonus,
                    "additional_allowance_sen": decision.additional_allowance,
                    "other_deductions_sen": decision.other_deductions,
                    "loan_deduction_sen": decision.loan_deduction,
                    "loan_id": decision.loan_id.map(|id| id.to_string()),
                    "severance_sen": decision.severance_pay,
                    "unused_leave_x2": decision.unused_leave_days_x2,
                    "leave_payout_per_day_sen": decision.leave_payout_per_day,
                    "note": decision.note,
                })
            })
            .collect::<Vec<_>>();
        let drafts_key = Self::preview_drafts_key(kind, period);
        self.store.transact(|tx| {
            // Consumed: preview drafts for this (kind, period) served
            // their purpose — a stale draft must never resurrect into
            // the next preview of a recomputed run.
            tx.delete_setting(&drafts_key)?;
            tx.save_payroll_run(&run)?;
            tx.append_audit(
                &actor,
                "payroll.computed",
                "payroll_run",
                &subject_id,
                serde_json::json!({
                    "kind": kind,
                    "period": period.to_string(),
                    "employees": run.lines.len(),
                    "gross_sen": run.totals.gross.sen(),
                    "net_sen": run.totals.net.sen(),
                    "blocking": blocking,
                    "thr_policy": thr_policy,
                    "thr_pph21_withhold": thr_pph21_withhold,
                    "confirmations": confirmation_payload,
                }),
                now,
            )?;
            open_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::PayrollSignOff,
                    subject_type: "payroll_run",
                    subject_id: &subject_id,
                },
                title,
                summary,
                hragents_core::approvals::Priority::High,
                now,
            )?;
            Ok(())
        })?;
        Ok(PayrollView { run, blocking })
    }

    /// Resolve one blocking payroll anomaly with a named, re-authenticated
    /// exception. This is not a silent override: the note is mandatory and the
    /// audit row records the code, employee, and reason. The line remains as
    /// computed; the human owns the treatment.
    /// Resolve blocking payroll anomalies for one code, optionally scoped to a
    /// single employee. A code that blocks several employees must be resolved
    /// per employee: clearing it run-wide would sign off employees whose
    /// treatment was never reviewed. The note is mandatory and the audit row
    /// records the code, the employee scope, and the reason.
    pub fn resolve_payroll_anomaly(
        &mut self,
        run_id: PayrollRunId,
        code: &str,
        employee_id: Option<EmployeeId>,
        note: &str,
    ) -> AppResult<PayrollRun> {
        self.resolve_payroll_anomaly_inner(run_id, code, employee_id, note, false)
    }

    /// Bulk variant: resolve EVERY error anomaly with this code in one
    /// transaction under one shared reason (month-end timeclock outages
    /// flag hundreds of employees with the same code; per-employee
    /// modals do not scale). Same gates as the scoped resolver; the
    /// audit receipt lists every affected employee id.
    pub fn resolve_payroll_anomaly_bulk(
        &mut self,
        run_id: PayrollRunId,
        code: &str,
        note: &str,
    ) -> AppResult<PayrollRun> {
        self.resolve_payroll_anomaly_inner(run_id, code, None, note, true)
    }

    fn resolve_payroll_anomaly_inner(
        &mut self,
        run_id: PayrollRunId,
        code: &str,
        employee_id: Option<EmployeeId>,
        note: &str,
        allow_all: bool,
    ) -> AppResult<PayrollRun> {
        let now = UtcInstant::now();
        let session = self.require_reauth()?;
        let operator_id = session.operator_id;
        // Checker lane only: preparer/auditor seats may not wave away
        // blocking anomalies on a run — resolution removes the error
        // from the run the approver sees, so the maker must not be the
        // resolver (mirrors the approve maker–checker rule).
        if !matches!(
            session.role,
            Role::HrOperator | Role::HrAdmin | Role::PayrollApprover
        ) {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        if note.trim().len() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_ANOMALY_NOTE",
                "resolving a blocking anomaly needs a reason of at least 10 characters",
            )));
        }
        // Adjustment runs price a full monthly line and would double-pay;
        // their blocking anomaly can never be resolved away by note.
        if code == "adjustment_unmodelled" {
            return Err(AppError::Domain(DomainError::conflict(
                "E_ANOMALY_NOT_RESOLVABLE",
                "adjustment runs are not modelled as a delta and cannot be approved; supersede this run and use a monthly run for the corrected period",
            )));
        }
        let mut run = self.store.payroll_run(run_id)?;
        // Maker–checker: while a second approver-capable operator
        // exists, the operator who computed the run cannot resolve its
        // anomalies.
        if run.computed_by == Some(operator_id) && self.another_checker_exists(operator_id)? {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_APPROVAL",
                "the operator who computed this run cannot resolve its blocking anomalies while another approver-capable operator exists",
            )));
        }
        if run.approved_at.is_some() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RUN_APPROVED",
                "an approved run cannot be changed; supersede it instead",
            )));
        }
        let affected: Vec<Option<EmployeeId>> = run
            .anomalies
            .iter()
            .filter(|anomaly| {
                anomaly.code == code && anomaly.severity == hragents_core::payroll::Severity::Error
            })
            .map(|anomaly| anomaly.employee_id)
            .collect();
        if affected.is_empty() {
            return Err(AppError::Domain(DomainError::NotFound {
                entity: "payroll_anomaly",
                id: code.to_owned(),
            }));
        }
        let mut distinct = affected.clone();
        distinct.sort();
        distinct.dedup();
        if !allow_all && distinct.len() > 1 && employee_id.is_none() {
            return Err(AppError::Domain(DomainError::validation(
                "E_ANOMALY_AMBIGUOUS",
                format!(
                    "{code} blocks {} employees; resolve it per employee so every treatment is reviewed",
                    distinct.len()
                ),
            )));
        }
        let before = run.anomalies.len();
        run.anomalies.retain(|anomaly| {
            if anomaly.code != code || anomaly.severity != hragents_core::payroll::Severity::Error {
                return true;
            }
            match (employee_id, anomaly.employee_id) {
                (Some(scope), Some(owner)) => owner != scope,
                (Some(_), None) => true,
                (None, _) => false,
            }
        });
        if run.anomalies.len() == before {
            return Err(AppError::Domain(DomainError::NotFound {
                entity: "payroll_anomaly",
                id: code.to_owned(),
            }));
        }
        let actor = self.actor()?;
        let subject_id = run.id.to_string();
        let run_id = run.id;
        let anomalies = run.anomalies.clone();
        self.store.transact(|tx| {
            // Targeted anomalies-column update: resolving one employee's
            // anomaly must not rewrite every line of the run.
            tx.update_payroll_run_anomalies(run_id, &anomalies)?;
            tx.append_audit(
                &actor,
                "payroll.anomaly_resolved",
                "payroll_run",
                &subject_id,
                serde_json::json!({
                    "code": code,
                    "employee_id": employee_id.map(|id| id.to_string()),
                    "affected": affected.len(),
                    "bulk": allow_all,
                    "affected_employee_ids": distinct.iter().map(|id| id.map(|e| e.to_string())).collect::<Vec<_>>(),
                    "note": note,
                    "operator": operator_id.to_string(),
                    "reauth": true,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(run)
    }

    /// Whether another ACTIVE operator holds an approver-capable role
    /// (the payroll checker lane). Maker–checker binds only against a
    /// checker who could actually sign off — a read-only auditor or a
    /// preparer seat must not deadlock month-end approval.
    fn another_checker_exists(&self, operator_id: OperatorId) -> AppResult<bool> {
        Ok(self.store.list_operators()?.iter().any(|operator| {
            operator.active
                && operator.id != operator_id
                && matches!(
                    operator.role,
                    Role::HrOperator | Role::HrAdmin | Role::PayrollApprover
                )
        }))
    }

    /// Whether another ACTIVE operator holds a full HR seat (operator/
    /// admin). HR-lane maker–checker binds only against someone who could
    /// actually decide HR actions — auditors and payroll-only seats must
    /// not deadlock leave/offer/erasure/FPPK approvals.
    pub(crate) fn another_hr_operator_exists(&self, operator_id: OperatorId) -> AppResult<bool> {
        Ok(self.store.list_operators()?.iter().any(|operator| {
            operator.active
                && operator.id != operator_id
                && matches!(operator.role, Role::HrOperator | Role::HrAdmin)
        }))
    }

    pub fn approve_payroll(&mut self, run_id: PayrollRunId) -> AppResult<PayrollRun> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        let now = UtcInstant::now();
        let operator_id = self.require_reauth()?.operator_id;
        let actor = self.actor()?;
        let mut run = self.store.payroll_run(run_id)?;
        let run_employee_ids: Vec<EmployeeId> =
            run.lines.iter().map(|line| line.employee_id).collect();
        if let Some(existing) =
            self.approved_duplicate_conflict(run.kind, run.period, &run_employee_ids, Some(run.id))?
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_PAYROLL_ALREADY_APPROVED",
                format!(
                    "a {:?} payroll run for {} is already approved ({}); refusing to approve a second one — supersede the approved run before recomputing",
                    existing.kind, existing.period, existing.id
                ),
            )));
        }
        // An Adjustment prices corrected-minus-baseline: its stamped
        // predecessor must STILL resolve to an approved chain (Monthly
        // root through approved Adjustment links) at sign-off. A link
        // may have been superseded after this adjustment was computed
        // (legacy/imported state, or a supersede that raced the guard);
        // approving the stale delta would pay it twice.
        if run.kind == hragents_core::payroll::PayrollKind::Adjustment {
            let run_employee_ids: Vec<EmployeeId> =
                run.lines.iter().map(|line| line.employee_id).collect();
            let baseline_ok = match run.baseline_run_id {
                Some(baseline_id) => {
                    self.adjustment_baseline_chain_ok(baseline_id, &run_employee_ids)?
                }
                None => false,
            };
            if !baseline_ok {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_ADJUSTMENT_BASELINE_NOT_APPROVED",
                    "this adjustment's monthly baseline is no longer approved; supersede the adjustment and recompute it against the current approved monthly run",
                )));
            }
            // Loans are excluded from adjustments: a stored operator
            // loan on an adjustment would post a repayment with no
            // matching payslip deduction (debt forgiven in the ledger).
            if run
                .operator_inputs
                .iter()
                .any(|input| !input.loan_deduction.is_zero())
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_PAYROLL_KIND_INPUT",
                    "this adjustment run carries a loan repayment; loan repayments are excluded from adjustment runs — supersede it and recompute without the loan",
                )));
            }
        }
        // Maker–checker separation of duties: the operator who computed a
        // run cannot also sign it off while a second APPROVER-CAPABLE
        // active operator exists. Counting any active account (a
        // read-only auditor, a preparer) bound makers forever on
        // installs whose second seat could never check. Single-checker
        // installs stay usable; self-sign-off is flagged in the audit.
        let mut self_sign_off_single_operator = false;
        // Legacy runs have no recorded maker (`computed_by = None`): they
        // must not slip past maker–checker either. With a second
        // approver-capable operator present they need a recompute
        // (which stamps provenance) or sign-off by another checker.
        if run.computed_by.is_none() || run.computed_by == Some(operator_id) {
            let another_checker = self.another_checker_exists(operator_id)?;
            if another_checker {
                let message = if run.computed_by.is_none() {
                    "this legacy payroll run has no recorded maker; recompute it so provenance is stamped, then another approver-capable operator can sign it off"
                } else {
                    "the operator who computed this payroll run cannot also sign it off while another approver-capable operator exists; sign in as a second approver to approve"
                };
                return Err(AppError::Domain(DomainError::conflict(
                    "E_SELF_APPROVAL",
                    message,
                )));
            }
            self_sign_off_single_operator = true;
        }
        let review_issues = self.review_issues_for_run(&run)?;
        if !review_issues.is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_STATUTORY_REVIEW_REQUIRED",
                format!(
                    "payroll sign-off is blocked by pending statutory reviews: {}",
                    review_issues
                        .iter()
                        .map(|issue| issue.label.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )));
        }
        run.approve(operator_id, now)?;
        let subject_id = run.id.to_string();
        self.store.transact(|tx| {
            tx.save_payroll_run(&run)?;
            for input in &run.operator_inputs {
                if let (Some(loan_id), Some(employee_id)) = (input.loan_id, input.employee_id)
                    && !input.loan_deduction.is_zero()
                {
                    let mut loan = tx.loan(loan_id)?;
                    if loan.employee_id != employee_id {
                        return Err(StoreError::Corrupt(
                            "payroll loan deduction references another employee".into(),
                        ));
                    }
                    loan.repay(input.loan_deduction, now)?;
                    tx.save_loan(&loan)?;
                    tx.append_audit(
                        &actor,
                        "loan.repayment_posted",
                        "loan",
                        &loan_id.to_string(),
                        serde_json::json!({
                            "employee_id": employee_id.to_string(),
                            "payroll_run_id": run.id.to_string(),
                            "amount_sen": input.loan_deduction.sen(),
                            "outstanding_sen": loan.outstanding.sen(),
                        }),
                        now,
                    )?;
                }
            }
            tx.append_audit(
                &actor,
                "payroll.approved",
                "payroll_run",
                &subject_id,
                serde_json::json!({
                    "period": run.period.to_string(),
                    "employees": run.lines.len(),
                    "net_sen": run.totals.net.sen(),
                    "reauth": true,
                    "computed_by": run.computed_by.map(|id| id.to_string()),
                    "self_sign_off_single_operator": self_sign_off_single_operator,
                }),
                now,
            )?;
            close_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::PayrollSignOff,
                    subject_type: "payroll_run",
                    subject_id: &subject_id,
                },
                ApprovalDecision {
                    approve: true,
                    note: "payroll signed off",
                    operator_id,
                },
                now,
            )?;
            Ok(())
        })?;
        Ok(run)
    }

    /// Supersede a payroll run. This is the only correction path for an
    /// approved (or computed) run: it frees the period for a corrected
    /// recompute, keeps the original run readable for audit, and reverses
    /// any loan repayments the approved run already posted. Requires fresh
    /// re-auth and a reason; never touches money movement (the app prepares
    /// and exports payroll only).
    pub fn supersede_payroll(
        &mut self,
        run_id: PayrollRunId,
        reason: &str,
    ) -> AppResult<PayrollRun> {
        // Superseding reverses posted loan repayments of an approved
        // run: a checker act, never the preparer who computed it.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        let now = UtcInstant::now();
        let operator_id = self.require_reauth()?.operator_id;
        let actor = self.actor()?;
        let mut run = self.store.payroll_run(run_id)?;
        // Any live Adjustment that corrects this run references it as
        // its baseline: superseding the baseline would orphan the delta
        // (its corrected totals would silently re-base onto nothing).
        // Computed adjustments count too — they can still be approved,
        // which would pay the delta against a superseded baseline.
        // Cancelled/superseded adjustments are abandoned and don't block.
        {
            let dependents = self.store.payroll_runs_with_baseline(run_id)?;
            if dependents.iter().any(|other| {
                other.status != hragents_core::payroll::RunStatus::Cancelled
                    && other.status != hragents_core::payroll::RunStatus::Superseded
            }) {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_BASELINE_IN_USE",
                    "an adjustment run corrects this run; supersede the adjustment first",
                )));
            }
        }
        if run.status == hragents_core::payroll::RunStatus::Superseded {
            return Err(AppError::Domain(DomainError::conflict(
                "E_ALREADY_SUPERSEDED",
                "this run has already been superseded",
            )));
        }
        let was_approved = run.status == hragents_core::payroll::RunStatus::Approved;
        run.supersede(reason)?;
        let subject_id = run.id.to_string();
        let run_for_tx = run.clone();
        self.store.transact(|tx| {
            // Reverse loan repayments posted by this run at approval, so a
            // corrected run re-posts them exactly once.
            if was_approved {
                for input in &run_for_tx.operator_inputs {
                    if let (Some(loan_id), Some(_employee_id)) = (input.loan_id, input.employee_id)
                        && !input.loan_deduction.is_zero()
                    {
                        let mut loan = tx.loan(loan_id)?;
                        let reopened =
                            loan.reverse_repayment(input.loan_deduction, now)
                                .map_err(|_| {
                                    StoreError::Corrupt(
                                        "loan reversal overflowed the outstanding balance".into(),
                                    )
                                })?;
                        tx.save_loan(&loan)?;
                        tx.append_audit(
                            &actor,
                            "loan.repayment_reversed",
                            "loan",
                            &loan_id.to_string(),
                            serde_json::json!({
                                "payroll_run_id": run_for_tx.id.to_string(),
                                "amount_sen": input.loan_deduction.sen(),
                                "outstanding_sen": loan.outstanding.sen(),
                                "loan_reopened": reopened,
                                "reason": reason,
                            }),
                            now,
                        )?;
                    }
                }
            }
            tx.save_payroll_run(&run_for_tx)?;
            // Close the sign-off queue item in the same transaction: a
            // superseded run must never remain decidable from Today.
            close_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::PayrollSignOff,
                    subject_type: "payroll_run",
                    subject_id: &subject_id,
                },
                ApprovalDecision {
                    approve: false,
                    note: &format!("run superseded: {}", reason.trim()),
                    operator_id,
                },
                now,
            )?;
            tx.append_audit(
                &actor,
                "payroll.superseded",
                "payroll_run",
                &subject_id,
                serde_json::json!({
                    "period": run_for_tx.period.to_string(),
                    "kind": format!("{:?}", run_for_tx.kind),
                    "was_approved": was_approved,
                    "reason": reason.trim(),
                    "reauth": true,
                    "superseded_by": operator_id.to_string(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(run)
    }

    pub fn create_loan(&mut self, input: CreateLoanInput) -> AppResult<EmployeeLoan> {
        let now = UtcInstant::now();
        // Loans are payroll-preparation inputs; the approver seat must
        // not create the deductions it later signs off.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        self.require_active()?;
        self.require_not_exited(input.employee_id)?;
        let loan = EmployeeLoan::new(
            input.employee_id,
            Money::from_sen(input.principal_sen),
            Money::from_sen(input.monthly_installment_sen),
            input.start_date,
            input.note,
            now,
        )?;
        let actor = self.actor()?;
        let subject_id = loan.id.to_string();
        self.store.transact(|tx| {
            tx.save_loan(&loan)?;
            tx.append_audit(
                &actor,
                "loan.created",
                "loan",
                &subject_id,
                serde_json::json!({
                    "employee_id": input.employee_id.to_string(),
                    "principal_sen": loan.principal.sen(),
                    "monthly_installment_sen": loan.monthly_installment.sen(),
                    "start_date": input.start_date.to_string(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(loan)
    }

    pub fn loans(&self, employee_id: Option<EmployeeId>) -> AppResult<Vec<EmployeeLoan>> {
        self.require_read()?;
        Ok(self.store.loans(employee_id)?)
    }

    pub fn close_loan(&mut self, id: LoanId, reason: &str) -> AppResult<EmployeeLoan> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        let now = UtcInstant::now();
        let operator_name = self.require_reauth()?.operator_name.clone();
        if reason.trim().len() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_LOAN_CLOSE_REASON",
                "closing a loan needs a reason of at least 10 characters",
            )));
        }
        let mut loan = self.store.loan(id)?;
        loan.close(now)?;
        let actor = self.actor()?;
        let subject_id = loan.id.to_string();
        self.store.transact(|tx| {
            tx.save_loan(&loan)?;
            tx.append_audit(
                &actor,
                "loan.closed",
                "loan",
                &subject_id,
                serde_json::json!({
                    "operator": operator_name,
                    "reason": reason.trim(),
                    "outstanding_sen": loan.outstanding.sen(),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(loan)
    }

    /// Annual 1721-A1 review over approved monthly and THR runs. This is a
    /// reconciliation report, never an automatic refund or payment.
    pub fn annual_tax_reconciliation(&mut self, year: i32) -> AppResult<AnnualTaxReconciliation> {
        self.require_read()?;
        if !(2000..=2100).contains(&year) {
            return Err(AppError::Domain(DomainError::validation(
                "E_TAX_YEAR",
                "the tax year is outside the supported range",
            )));
        }
        let mut lines = Vec::new();
        // Only the requested year's approved runs — never hydrate a
        // decade of payroll lines to reconcile one tax year.
        let year_runs = self.store.approved_payroll_runs_in_range(
            BusinessDate::parse(&format!("{year}-01-01")).map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_TAX_YEAR",
                    "the tax year is not a valid date",
                ))
            })?,
            BusinessDate::parse(&format!("{year}-12-31")).map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_TAX_YEAR",
                    "the tax year is not a valid date",
                ))
            })?,
        )?;
        for run in year_runs {
            // Adjustment deltas are corrected-minus-baseline components:
            // Monthly + Adjustment sums to the corrected tax year. Final
            // settlement contributes its regular-wage component and
            // withholding; severance/leave payout follow final-tax treatment.
            if run.kind == PayrollKind::Final {
                for mut line in run.lines {
                    let regular_gross = line
                        .gross
                        .checked_sub(line.severance_pay)?
                        .checked_sub(line.leave_payout)?;
                    line.gross = regular_gross;
                    line.severance_pay = hragents_core::money::Money::ZERO;
                    line.leave_payout = hragents_core::money::Money::ZERO;
                    lines.push(line);
                }
                continue;
            }
            if !matches!(
                run.kind,
                PayrollKind::Monthly | PayrollKind::Thr | PayrollKind::Adjustment
            ) {
                continue;
            }
            lines.extend(run.lines);
        }
        let as_of = BusinessDate::parse(&format!("{year}-12-31")).map_err(|_| {
            AppError::Domain(DomainError::validation(
                "E_TAX_YEAR",
                "the tax year is not a valid date",
            ))
        })?;
        let tables = self.store.rate_tables(as_of)?;
        let employees = self
            .store
            .list_employees()?
            .into_iter()
            .map(|employee| (employee.id, employee))
            .collect();
        let reconciliation = hragents_core::payroll::reconcile_annual_pph21(
            year, &lines, &employees, &tables, as_of,
        )?;
        self.append_audit(
            "payroll.annual_reconciliation_viewed",
            "tax_year",
            &year.to_string(),
            serde_json::json!({
                "employees": reconciliation.lines.len(),
                "gross_sen": reconciliation.gross.sen(),
                "withheld_sen": reconciliation.withheld.sen(),
                "tax_due_sen": reconciliation.tax_due.sen(),
            }),
            UtcInstant::now(),
        )?;
        Ok(reconciliation)
    }

    pub fn export_annual_reconciliation(
        &mut self,
        year: i32,
        path: impl AsRef<Path>,
    ) -> AppResult<AnnualReportExport> {
        let now = UtcInstant::now();
        self.require_active()?;
        let report = self.annual_tax_reconciliation(year)?;
        let report_hash = report.content_hash();
        let review = self.store.statutory_review_for(
            ReviewSubjectKind::AnnualReport,
            &year.to_string(),
            &report_hash,
        )?;
        let Some(review) = review else {
            return Err(AppError::Domain(DomainError::validation(
                "E_STATUTORY_REVIEW_REQUIRED",
                "the annual 1721-A1 report needs a current named accountant review before export",
            )));
        };
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let title = Format::new().set_bold().set_font_size(14);
        let bold = Format::new().set_bold();
        let money = Format::new().set_num_format("#,##0.00");
        let mut workbook = Workbook::new();
        let sheet = workbook.add_worksheet();
        sheet
            .set_name("1721-A1 review")
            .map_err(|error| AppError::Export(error.to_string()))?;
        sheet
            .write_string_with_format(0, 0, "HRAgents annual PPh 21 / 1721-A1 review", &title)
            .map_err(|error| AppError::Export(error.to_string()))?;
        let rows = [
            ("Tax year", year.to_string()),
            ("Report hash", report_hash.clone()),
            ("Reviewer", review.reviewer_name.clone()),
            ("Reference", review.reviewer_reference.clone()),
            ("Reviewed on", review.reviewed_on.to_string()),
            ("Gross (IDR)", report.gross.to_decimal_string()),
            ("Withheld (IDR)", report.withheld.to_decimal_string()),
            ("Tax due (IDR)", report.tax_due.to_decimal_string()),
            (
                "Over withheld (IDR)",
                report.over_withheld.to_decimal_string(),
            ),
            (
                "Scope",
                "regular monthly + THR + adjustment-delta income; final-settlement treatment excluded".into(),
            ),
        ];
        for (index, (label, value)) in rows.iter().enumerate() {
            let row = (index + 2) as u32;
            sheet
                .write_string_with_format(row, 0, *label, &bold)
                .map_err(|error| AppError::Export(error.to_string()))?;
            sheet
                .write_string(row, 1, value)
                .map_err(|error| AppError::Export(error.to_string()))?;
        }
        let header_row = rows.len() as u32 + 3;
        let headers = [
            "Employee",
            "Gross",
            "JHT + JP",
            "Occupational allowance",
            "PTKP",
            "Taxable",
            "Tax due",
            "Withheld",
            "Over withheld",
        ];
        for (column, header) in headers.iter().enumerate() {
            sheet
                .write_string_with_format(header_row, column as u16, *header, &bold)
                .map_err(|error| AppError::Export(error.to_string()))?;
        }
        for (index, line) in report.lines.iter().enumerate() {
            let row = header_row + index as u32 + 1;
            sheet
                .write_string(row, 0, &line.employee_name)
                .map_err(|error| AppError::Export(error.to_string()))?;
            let amounts = [
                line.gross,
                line.employee_jht.checked_add(line.employee_jp)?,
                line.occupational_allowance,
                line.ptkp,
                line.taxable,
                line.tax_due,
                line.withheld,
                line.over_withheld,
            ];
            for (column, amount) in amounts.into_iter().enumerate() {
                sheet
                    .write_number_with_format(
                        row,
                        column as u16 + 1,
                        amount.sen() as f64 / 100.0,
                        &money,
                    )
                    .map_err(|error| AppError::Export(error.to_string()))?;
            }
        }
        workbook
            .save(path)
            .map_err(|error| AppError::Export(error.to_string()))?;
        let bytes = std::fs::metadata(path)
            .map(|metadata| metadata.len())
            .map_err(|error| AppError::Export(error.to_string()))?;
        self.append_audit_pub(
            "payroll.annual_reconciliation_exported",
            "tax_year",
            &year.to_string(),
            serde_json::json!({
                "report_hash": report_hash,
                "reviewer": review.reviewer_name,
                "reference": review.reviewer_reference,
                "path": path.display().to_string(),
            }),
            now,
        )?;
        Ok(AnnualReportExport {
            path: path.display().to_string(),
            report_hash,
            bytes,
        })
    }

    pub fn rate_tables(&self) -> AppResult<Vec<RateTable>> {
        self.require_read()?;
        Ok(self.store.all_rate_tables()?)
    }

    pub fn statutory_reviews(&self) -> AppResult<Vec<StatutoryReview>> {
        self.require_read()?;
        Ok(self.store.list_statutory_reviews()?)
    }

    pub fn thr_policy_review_status(&self) -> AppResult<StatutoryReviewStatus> {
        self.require_read()?;
        let content_hash = self.thr_policy_content_hash()?;
        let review = self.store.statutory_review_for(
            ReviewSubjectKind::Policy,
            "thr_pph21",
            &content_hash,
        )?;
        Ok(StatutoryReviewStatus {
            subject_kind: ReviewSubjectKind::Policy,
            subject_id: "thr_pph21".into(),
            label: "THR PPh 21 policy".into(),
            content_hash,
            verified: Some(true),
            reviewed: review.is_some(),
            reviewer_name: review.as_ref().map(|item| item.reviewer_name.clone()),
            reviewed_on: review.as_ref().map(|item| item.reviewed_on),
            detail: Some(if review.is_some() {
                "accountant review current".into()
            } else {
                "accountant review pending".into()
            }),
        })
    }

    pub fn rate_table_review_status(&self) -> AppResult<Vec<StatutoryReviewStatus>> {
        self.require_read()?;
        let mut statuses = Vec::new();
        for table in self.store.all_rate_tables()? {
            let content_hash = table.content_hash();
            let review = self.store.statutory_review_for(
                ReviewSubjectKind::RateTable,
                &table.id.to_string(),
                &content_hash,
            )?;
            statuses.push(StatutoryReviewStatus {
                subject_kind: ReviewSubjectKind::RateTable,
                subject_id: table.id.to_string(),
                label: table.kind.as_str().to_owned(),
                content_hash,
                verified: Some(table.verified),
                reviewed: review.is_some(),
                reviewer_name: review.as_ref().map(|item| item.reviewer_name.clone()),
                reviewed_on: review.as_ref().map(|item| item.reviewed_on),
                detail: review.as_ref().map(|item| item.reviewer_reference.clone()),
            });
        }
        Ok(statuses)
    }

    fn thr_policy_content_hash(&self) -> AppResult<String> {
        let (policy, policy_confirmed) = self.thr_policy_state()?;
        let (withhold, withhold_confirmed) = self.thr_pph21_state()?;
        Ok(hragents_core::statutory::canonical_json_hash(
            &serde_json::json!({
                "subject": "thr_pph21",
                "absence_policy": policy,
                "absence_policy_confirmed": policy_confirmed,
                "pph21_withhold": withhold,
                "pph21_policy_confirmed": withhold_confirmed,
            }),
        ))
    }

    fn review_content_hash(
        &mut self,
        subject_kind: ReviewSubjectKind,
        subject_id: &str,
    ) -> AppResult<String> {
        match subject_kind {
            ReviewSubjectKind::RateTable => {
                let table = self
                    .store
                    .all_rate_tables()?
                    .into_iter()
                    .find(|table| table.id.to_string() == subject_id)
                    .ok_or_else(|| {
                        AppError::Domain(DomainError::NotFound {
                            entity: "rate_table",
                            id: subject_id.to_owned(),
                        })
                    })?;
                Ok(table.content_hash())
            }
            ReviewSubjectKind::Policy => {
                if subject_id != "thr_pph21" {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_REVIEW_POLICY",
                        "the only supported policy review is thr_pph21",
                    )));
                }
                self.thr_policy_content_hash()
            }
            ReviewSubjectKind::PayrollRun => {
                let id: PayrollRunId = subject_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_REVIEW_RUN_ID",
                        "a payroll-run review needs a valid run id",
                    ))
                })?;
                let run = self.store.payroll_run(id)?;
                if run.status != hragents_core::payroll::RunStatus::Computed {
                    return Err(AppError::Domain(DomainError::conflict(
                        "E_REVIEW_RUN_NOT_COMPUTED",
                        "only a computed final payroll run can be reviewed",
                    )));
                }
                if run.kind != PayrollKind::Final {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_REVIEW_RUN_KIND",
                        "run-scoped reviews are only for final-settlement payroll",
                    )));
                }
                Ok(run.content_hash())
            }
            ReviewSubjectKind::AnnualReport => {
                let year: i32 = subject_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_REVIEW_YEAR",
                        "an annual-report review subject is the tax year",
                    ))
                })?;
                Ok(self.annual_tax_reconciliation(year)?.content_hash())
            }
        }
    }

    pub(crate) fn review_issues_for_kind(
        &self,
        kind: PayrollKind,
        period: BusinessDate,
    ) -> AppResult<Vec<StatutoryReviewStatus>> {
        let tables = self.store.rate_tables(period)?;
        let mut kinds = match kind {
            PayrollKind::Monthly | PayrollKind::Adjustment => {
                RateTableKind::REQUIRED_MONTHLY.to_vec()
            }
            PayrollKind::Thr => {
                let mut kinds = vec![RateTableKind::ThrFormula];
                if self.thr_pph21_state()?.0 {
                    kinds.push(RateTableKind::Pph21Ter);
                }
                kinds
            }
            PayrollKind::Final => {
                let mut kinds = RateTableKind::REQUIRED_MONTHLY.to_vec();
                if tables.get(RateTableKind::SeveranceFormula).is_some() {
                    kinds.push(RateTableKind::SeveranceFormula);
                }
                kinds
            }
        };
        kinds.sort_by_key(|kind| kind.as_str());
        kinds.dedup();
        let mut issues = Vec::new();
        for table_kind in kinds {
            let Some(table) = tables.get(table_kind) else {
                issues.push(StatutoryReviewStatus {
                    subject_kind: ReviewSubjectKind::RateTable,
                    subject_id: table_kind.as_str().to_owned(),
                    label: table_kind.as_str().to_owned(),
                    content_hash: String::new(),
                    verified: Some(false),
                    reviewed: false,
                    reviewer_name: None,
                    reviewed_on: None,
                    detail: Some("table is missing or not effective for this period".into()),
                });
                continue;
            };
            let content_hash = table.content_hash();
            let review = self.store.statutory_review_for(
                ReviewSubjectKind::RateTable,
                &table.id.to_string(),
                &content_hash,
            )?;
            if !table.verified || review.is_none() {
                issues.push(StatutoryReviewStatus {
                    subject_kind: ReviewSubjectKind::RateTable,
                    subject_id: table.id.to_string(),
                    label: table.kind.as_str().to_owned(),
                    content_hash,
                    verified: Some(table.verified),
                    reviewed: review.is_some(),
                    reviewer_name: review.as_ref().map(|item| item.reviewer_name.clone()),
                    reviewed_on: review.map(|item| item.reviewed_on),
                    detail: Some(if table.verified {
                        "accountant review pending".into()
                    } else {
                        "operator verification pending".into()
                    }),
                });
            }
        }
        if kind == PayrollKind::Thr {
            let content_hash = self.thr_policy_content_hash()?;
            let review = self.store.statutory_review_for(
                ReviewSubjectKind::Policy,
                "thr_pph21",
                &content_hash,
            )?;
            if review.is_none() {
                issues.push(StatutoryReviewStatus {
                    subject_kind: ReviewSubjectKind::Policy,
                    subject_id: "thr_pph21".into(),
                    label: "THR PPh 21 policy".into(),
                    content_hash,
                    verified: Some(true),
                    reviewed: false,
                    reviewer_name: None,
                    reviewed_on: None,
                    detail: Some("accountant review pending".into()),
                });
            }
        }
        Ok(issues)
    }

    pub(crate) fn review_issues_for_run(
        &self,
        run: &PayrollRun,
    ) -> AppResult<Vec<StatutoryReviewStatus>> {
        let mut issues = self.review_issues_for_kind(run.kind, run.period)?;
        if run.kind == PayrollKind::Final {
            let content_hash = run.content_hash();
            let review = self.store.statutory_review_for(
                ReviewSubjectKind::PayrollRun,
                &run.id.to_string(),
                &content_hash,
            )?;
            if review.is_none() {
                issues.push(StatutoryReviewStatus {
                    subject_kind: ReviewSubjectKind::PayrollRun,
                    subject_id: run.id.to_string(),
                    label: "Final-settlement run".into(),
                    content_hash,
                    verified: Some(true),
                    reviewed: false,
                    reviewer_name: None,
                    reviewed_on: None,
                    detail: Some("named final-settlement review pending".into()),
                });
            }
        }
        Ok(issues)
    }

    fn require_reviews_for_compute(
        &self,
        kind: PayrollKind,
        period: BusinessDate,
    ) -> AppResult<()> {
        let issues = self.review_issues_for_kind(kind, period)?;
        if issues.is_empty() {
            return Ok(());
        }
        Err(AppError::Domain(DomainError::validation(
            "E_STATUTORY_REVIEW_REQUIRED",
            format!(
                "payroll cannot compute until the following statutory reviews are current: {}",
                issues
                    .iter()
                    .map(|issue| issue.label.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )))
    }

    pub fn record_statutory_review(
        &mut self,
        input: RecordStatutoryReviewInput,
    ) -> AppResult<StatutoryReview> {
        // Recording the accountant's review is a checker act: the
        // preparer seat must not self-record reviews for rates it entered.
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        let now = UtcInstant::now();
        let operator_id = self.require_reauth()?.operator_id;
        let actor = self.actor()?;
        let reviewer_name = input.reviewer_name.trim().to_owned();
        let reviewer_reference = input.reviewer_reference.trim().to_owned();
        if reviewer_name.len() < 2 {
            return Err(AppError::Domain(DomainError::validation(
                "E_REVIEWER_NAME",
                "record the accountant's name",
            )));
        }
        if reviewer_reference.len() < 3 {
            return Err(AppError::Domain(DomainError::validation(
                "E_REVIEWER_REFERENCE",
                "record the accountant's engagement, licence, or correspondence reference",
            )));
        }
        if input.reviewed_on > BusinessDate::today() {
            return Err(AppError::Domain(DomainError::validation(
                "E_REVIEW_DATE",
                "a review date cannot be in the future",
            )));
        }
        let expected_scope = match input.subject_kind {
            ReviewSubjectKind::RateTable => ReviewScope::RateTable,
            ReviewSubjectKind::Policy => ReviewScope::ThrPolicy,
            ReviewSubjectKind::PayrollRun => ReviewScope::FinalSettlement,
            ReviewSubjectKind::AnnualReport => ReviewScope::AnnualPph21,
        };
        if input.scope != expected_scope {
            return Err(AppError::Domain(DomainError::validation(
                "E_REVIEW_SCOPE",
                "the review scope does not match the subject",
            )));
        }
        let content_hash = self.review_content_hash(input.subject_kind, &input.subject_id)?;
        let review = StatutoryReview {
            id: format!("SR-{}", uuid::Uuid::new_v4().simple()),
            subject_kind: input.subject_kind,
            subject_id: input.subject_id.trim().to_owned(),
            content_hash,
            reviewer_name,
            reviewer_firm: input
                .reviewer_firm
                .map(|firm| firm.trim().to_owned())
                .filter(|firm| !firm.is_empty()),
            reviewer_reference,
            reviewed_on: input.reviewed_on,
            scope: input.scope,
            note: input
                .note
                .map(|note| note.trim().to_owned())
                .filter(|note| !note.is_empty()),
            created_at: now,
            operator_id,
        };
        let subject_id = review.subject_id.clone();
        let hash = review.content_hash.clone();
        let reviewer = review.reviewer_name.clone();
        let reference = review.reviewer_reference.clone();
        self.store.transact(|tx| {
            tx.save_statutory_review(&review)?;
            tx.append_audit(
                &actor,
                "statutory.review_recorded",
                review.subject_kind.as_str(),
                &subject_id,
                serde_json::json!({
                    "content_hash": hash,
                    "reviewer": reviewer,
                    "reference": reference,
                    "scope": review.scope.as_str(),
                    "reviewed_on": review.reviewed_on.to_string(),
                    "attestation": true,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(review)
    }

    pub fn export_statutory_review_packet(
        &mut self,
        path: impl AsRef<Path>,
    ) -> AppResult<StatutoryPacketExport> {
        let now = UtcInstant::now();
        self.require_active()?;
        let path = path.as_ref();
        let xlsx_path = if path.extension().and_then(|value| value.to_str()) == Some("json") {
            path.with_extension("xlsx")
        } else {
            path.to_path_buf()
        };
        let json_path = xlsx_path.with_extension("json");
        if let Some(parent) = xlsx_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let tables = self.store.all_rate_tables()?;
        let reviews = self.store.list_statutory_reviews()?;
        let mut table_payloads = Vec::new();
        for table in &tables {
            let hash = table.content_hash();
            let review = reviews
                .iter()
                .find(|review| {
                    review.subject_kind == ReviewSubjectKind::RateTable
                        && review.subject_id == table.id.to_string()
                        && review.content_hash == hash
                })
                .cloned();
            table_payloads.push(serde_json::json!({
                "table": table,
                "content_hash": hash,
                "review": review,
            }));
        }
        let payload = serde_json::json!({
            "format": "hragents.statutory-review-packet.v1",
            "company": self.store.company_name()?.unwrap_or_else(|| "Company".to_owned()),
            "generated_at": now,
            "demo_warning": "Demo figures are not legal advice. A named accountant must review the current table content, effective dates, formulas, and tax policy before payroll is computed.",
            "signature_block": {
                "reviewer_name": "",
                "firm": "",
                "reference": "",
                "reviewed_on": "",
                "signature": "",
            },
            "tables": table_payloads,
            "reviews": reviews,
        });
        let packet_hash = hragents_core::statutory::canonical_json_hash(&payload);
        let mut packet = payload;
        packet["packet_hash"] = serde_json::json!(packet_hash);
        let json_bytes = serde_json::to_vec_pretty(&packet)
            .map_err(|error| AppError::Export(error.to_string()))?;
        // The JSON sibling is derived from the approved XLSX path, so it
        // was never itself dialog-approved: refuse to overwrite an
        // existing file there instead of silently replacing it.
        if json_path.exists() {
            return Err(AppError::Export(format!(
                "packet JSON destination already exists: {}; choose a fresh packet file name",
                json_path.display()
            )));
        }
        let json_temporary = json_path.with_extension("json.tmp");
        std::fs::write(&json_temporary, &json_bytes)
            .map_err(|error| AppError::Export(error.to_string()))?;
        std::fs::rename(&json_temporary, &json_path)
            .map_err(|error| AppError::Export(error.to_string()))?;

        let title = Format::new().set_bold().set_font_size(14);
        let bold = Format::new().set_bold();
        let mut workbook = Workbook::new();
        {
            let sheet = workbook.add_worksheet();
            sheet
                .set_name("Cover")
                .map_err(|error| AppError::Export(error.to_string()))?;
            sheet
                .write_string_with_format(0, 0, "HRAgents statutory review packet", &title)
                .map_err(|error| AppError::Export(error.to_string()))?;
            let cover = [
                (
                    "Company",
                    self.store
                        .company_name()?
                        .unwrap_or_else(|| "Company".to_owned()),
                ),
                ("Generated", now.to_string()),
                ("Packet hash", packet_hash.clone()),
                (
                    "Warning",
                    "Demo figures are not legal advice. Named accountant review is required."
                        .to_owned(),
                ),
                ("Reviewer name", String::new()),
                ("Firm", String::new()),
                ("Reference", String::new()),
                ("Reviewed on", String::new()),
                ("Signature", String::new()),
            ];
            for (index, (label, value)) in cover.iter().enumerate() {
                let row = (index + 2) as u32;
                sheet
                    .write_string_with_format(row, 0, *label, &bold)
                    .map_err(|error| AppError::Export(error.to_string()))?;
                sheet
                    .write_string(row, 1, value)
                    .map_err(|error| AppError::Export(error.to_string()))?;
            }
        }
        for (index, table) in tables.iter().enumerate() {
            let sheet = workbook.add_worksheet();
            let name = format!("Table {:02} {}", index + 1, table.kind.as_str());
            sheet
                .set_name(&name[..name.len().min(31)])
                .map_err(|error| AppError::Export(error.to_string()))?;
            let hash = table.content_hash();
            let review = reviews.iter().find(|review| {
                review.subject_kind == ReviewSubjectKind::RateTable
                    && review.subject_id == table.id.to_string()
                    && review.content_hash == hash
            });
            let metadata = [
                ("Kind", table.kind.as_str().to_owned()),
                ("Effective from", table.effective_from.to_string()),
                (
                    "Effective to",
                    table
                        .effective_to
                        .map_or_else(|| "open".to_owned(), |date| date.to_string()),
                ),
                ("Content hash", hash),
                ("Verified", table.verified.to_string()),
                ("Verified by", table.verified_by.clone().unwrap_or_default()),
                ("Source note", table.source_note.clone().unwrap_or_default()),
                (
                    "Accountant review",
                    review.map_or_else(|| "pending".to_owned(), |item| item.reviewer_name.clone()),
                ),
                (
                    "Review reference",
                    review.map_or_else(String::new, |item| item.reviewer_reference.clone()),
                ),
            ];
            for (row, (label, value)) in metadata.iter().enumerate() {
                let row = row as u32;
                sheet
                    .write_string_with_format(row, 0, *label, &bold)
                    .map_err(|error| AppError::Export(error.to_string()))?;
                sheet
                    .write_string(row, 1, value)
                    .map_err(|error| AppError::Export(error.to_string()))?;
            }
            let header = metadata.len() as u32 + 1;
            for (column, value) in [
                "key",
                "employee_share_bp",
                "employer_share_bp",
                "wage_cap",
                "flat_amount",
                "multiplier_bp",
                "lower_bound",
                "upper_bound",
                "hours_per_month",
                "note",
            ]
            .iter()
            .enumerate()
            {
                sheet
                    .write_string_with_format(header, column as u16, *value, &bold)
                    .map_err(|error| AppError::Export(error.to_string()))?;
            }
            for (index, entry) in table.entries.iter().enumerate() {
                let row = header + index as u32 + 1;
                let values = [
                    entry.key.clone().unwrap_or_default(),
                    entry.employee_share_bp.to_string(),
                    entry.employer_share_bp.to_string(),
                    entry
                        .wage_cap
                        .map_or_else(String::new, |value| value.to_decimal_string()),
                    entry
                        .flat_amount
                        .map_or_else(String::new, |value| value.to_decimal_string()),
                    entry
                        .multiplier_bp
                        .map_or_else(String::new, |value| value.to_string()),
                    entry
                        .lower_bound
                        .map_or_else(String::new, |value| value.to_decimal_string()),
                    entry
                        .upper_bound
                        .map_or_else(String::new, |value| value.to_decimal_string()),
                    entry
                        .hours_per_month
                        .map_or_else(String::new, |value| value.to_string()),
                    entry.note.clone().unwrap_or_default(),
                ];
                for (column, value) in values.iter().enumerate() {
                    sheet
                        .write_string(row, column as u16, value)
                        .map_err(|error| AppError::Export(error.to_string()))?;
                }
            }
        }
        workbook
            .save(&xlsx_path)
            .map_err(|error| AppError::Export(error.to_string()))?;
        let xlsx_bytes = std::fs::metadata(&xlsx_path)
            .map(|metadata| metadata.len())
            .map_err(|error| AppError::Export(error.to_string()))?;
        // Unaudited exports must not survive: if the receipt cannot be
        // written, remove both packet files and fail.
        if let Err(error) = self.append_audit_pub(
            "statutory.packet_exported",
            "system",
            "statutory-review",
            serde_json::json!({
                "packet_hash": packet_hash,
                "tables": tables.len(),
                "xlsx_path": xlsx_path.display().to_string(),
                "json_path": json_path.display().to_string(),
            }),
            now,
        ) {
            let _ = std::fs::remove_file(&xlsx_path);
            let _ = std::fs::remove_file(&json_path);
            return Err(error);
        }
        Ok(StatutoryPacketExport {
            xlsx_path: xlsx_path.display().to_string(),
            json_path: json_path.display().to_string(),
            packet_hash,
            xlsx_bytes,
            json_bytes: json_bytes.len() as u64,
        })
    }

    pub fn payroll_runs(&self) -> AppResult<Vec<PayrollRun>> {
        self.require_read()?;
        Ok(self.store.list_payroll_runs()?)
    }

    /// List projection without per-employee line hydration; the UI fetches
    /// `payroll_run` for the selected row only.
    pub fn payroll_run_summaries(&self) -> AppResult<Vec<PayrollRunSummary>> {
        self.require_read()?;
        Ok(self.store.list_payroll_run_summaries()?)
    }

    pub fn payroll_run_summaries_page(
        &self,
        limit: usize,
        offset: usize,
    ) -> AppResult<Page<PayrollRunSummary>> {
        self.require_read()?;
        let limit = limit.clamp(1, 500);
        let (items, total) = self.store.list_payroll_run_summaries_paged(limit, offset)?;
        Ok(Page {
            items,
            total,
            limit,
            offset,
        })
    }

    pub fn payroll_run(&mut self, id: PayrollRunId) -> AppResult<PayrollRun> {
        self.require_read()?;
        let run = self.store.payroll_run(id)?;
        // Full-line reads are sensitive bulk reads: leave the same kind
        // of receipt as payslip views (run identity only, no amounts).
        self.append_audit(
            "payroll.run_viewed",
            "payroll_run",
            &run.id.to_string(),
            serde_json::json!({"period": run.period.to_string(), "kind": format!("{:?}", run.kind)}),
            UtcInstant::now(),
        )?;
        Ok(run)
    }

    /// Read-only payslip for one employee on one run. Reconciled through
    /// `PayrollLine::check_invariants`; viewing is audited without amounts.
    pub fn payslip(
        &mut self,
        run_id: PayrollRunId,
        employee_id: EmployeeId,
    ) -> AppResult<PayslipView> {
        self.require_read()?;
        let run = self.store.payroll_run(run_id)?;
        // A cancelled run has no payslips: circulating them would put
        // void amounts in employees' hands.
        if run.status == hragents_core::payroll::RunStatus::Cancelled {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RUN_CANCELLED",
                "a cancelled payroll run has no payslips",
            )));
        }
        let line = run
            .lines
            .iter()
            .find(|line| line.employee_id == employee_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::validation(
                    "E_PAYSLIP_NOT_FOUND",
                    "that employee has no line in this payroll run",
                ))
            })?;
        let company = self.store.company_name()?;
        let view = self.payslip_view_for(&run, line, &company)?;
        // Audited read: `require_read` above is the gate; the receipt
        // append is allowlisted so auditor seats can view payslips
        // without being able to mutate anything.
        self.append_audit(
            "payslip.viewed",
            "payroll_run",
            &run.id.to_string(),
            serde_json::json!({"employee_id": employee_id.to_string()}),
            UtcInstant::now(),
        )?;
        Ok(view)
    }

    /// Every payslip view of a run from ONE run hydration and ONE audit
    /// receipt. The per-employee command re-parses the whole run and
    /// commits an audit transaction per slip — quadratic at 10k payslips.
    pub fn payslips_bulk(&mut self, run_id: PayrollRunId) -> AppResult<Vec<PayslipView>> {
        self.require_read()?;
        let run = self.store.payroll_run(run_id)?;
        if run.status == hragents_core::payroll::RunStatus::Cancelled {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RUN_CANCELLED",
                "a cancelled payroll run has no payslips",
            )));
        }
        let company = self.store.company_name()?;
        let mut views = Vec::with_capacity(run.lines.len());
        for line in &run.lines {
            views.push(self.payslip_view_for(&run, line, &company)?);
        }
        self.append_audit(
            "payslip.bulk_viewed",
            "payroll_run",
            &run.id.to_string(),
            serde_json::json!({"count": views.len()}),
            UtcInstant::now(),
        )?;
        Ok(views)
    }

    /// Streamed bulk payslip HTML export to a dialog-approved path:
    /// the file is written incrementally (never assembled as one
    /// giant renderer string) and the run hydrates once. Approved
    /// runs only — a file that circulates to employees must be the
    /// signed-off packet. Labels come from the UI locale (display
    /// strings only; amounts are server-computed). The audit receipt
    /// gates the file's survival, mirroring `export_audit`.
    pub fn export_payslips_html(
        &mut self,
        run_id: PayrollRunId,
        path: impl AsRef<Path>,
        labels: &PayslipLabelsInput,
    ) -> AppResult<u64> {
        use std::io::Write;
        self.require_read()?;
        labels.validate()?;
        let path = path.as_ref();
        let run = self.store.payroll_run(run_id)?;
        if run.status != hragents_core::payroll::RunStatus::Approved {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RUN_NOT_APPROVED",
                "only an approved payroll run can be exported as payslips; sign off the run first",
            )));
        }
        let company = self.store.company_name()?;
        let mut views = Vec::with_capacity(run.lines.len());
        for line in &run.lines {
            views.push(self.payslip_view_for(&run, line, &company)?);
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let write_error =
            |error: std::io::Error| AppError::Export(format!("write payslips: {error}"));
        let mut file = std::io::BufWriter::new(
            std::fs::File::create(path)
                .map_err(|error| AppError::Export(format!("write payslips: {error}")))?,
        );
        file.write_all(
            format!(
                "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title>",
                escape_html(&labels.title)
            )
            .as_bytes(),
        )
        .map_err(write_error)?;
        file.write_all(b"<style>@page{margin:12mm}body{font-family:Arial,sans-serif;color:black;margin:32px}h1{font-size:20px}h3{font-size:13px;text-transform:uppercase;color:dimgray;margin:18px 0 6px}table{width:100%;border-collapse:collapse}td{padding:3px 0;font-size:13px}.num{text-align:right;font-variant-numeric:tabular-nums}.total{border-top:1px solid gray;font-weight:bold}hr{border:none;border-top:1px solid silver}</style></head><body>")
            .map_err(write_error)?;
        let section = |file: &mut std::io::BufWriter<std::fs::File>,
                       title: &str,
                       items: &[PayslipItem]|
         -> AppResult<()> {
            file.write_all(format!("<h3>{}</h3><table>", escape_html(title)).as_bytes())
                .map_err(write_error)?;
            for item in items {
                file.write_all(
                    format!(
                        "<tr><td>{}</td><td class=\"num\">{}</td></tr>",
                        escape_html(&item.label),
                        format_idr_sen(item.amount.sen())
                    )
                    .as_bytes(),
                )
                .map_err(write_error)?;
            }
            file.write_all(b"</table>").map_err(write_error)?;
            Ok(())
        };
        let total_row = |file: &mut std::io::BufWriter<std::fs::File>,
                         label: &str,
                         amount: Money|
         -> AppResult<()> {
            file.write_all(
                format!(
                    "<table><tr class=\"total\"><td>{}</td><td class=\"num\">{}</td></tr></table>",
                    escape_html(label),
                    format_idr_sen(amount.sen())
                )
                .as_bytes(),
            )
            .map_err(write_error)
        };
        for view in &views {
            file.write_all(b"<div style=\"page-break-after:always\">")
                .map_err(write_error)?;
            file.write_all(
                format!(
                    "<div>{}</div>",
                    escape_html(view.company.as_deref().unwrap_or_default())
                )
                .as_bytes(),
            )
            .map_err(write_error)?;
            file.write_all(format!("<h1>{}</h1>", escape_html(&view.employee_name)).as_bytes())
                .map_err(write_error)?;
            let period_text = view.period.to_string();
            let kind_text = match view.kind {
                hragents_core::payroll::PayrollKind::Monthly => "monthly",
                hragents_core::payroll::PayrollKind::Thr => "thr",
                hragents_core::payroll::PayrollKind::Final => "final",
                hragents_core::payroll::PayrollKind::Adjustment => "adjustment",
            };
            let status_text = match view.status {
                hragents_core::payroll::RunStatus::Draft => "draft",
                hragents_core::payroll::RunStatus::Computed => "computed",
                hragents_core::payroll::RunStatus::Approved => "approved",
                hragents_core::payroll::RunStatus::Superseded => "superseded",
                hragents_core::payroll::RunStatus::Cancelled => "cancelled",
            };
            let meta = [
                view.employee_no.as_deref(),
                view.job_title.as_deref(),
                Some(kind_text),
                Some(period_text.as_str()),
                Some(status_text),
            ];
            let meta_line = meta
                .iter()
                .filter_map(|part| *part)
                .collect::<Vec<_>>()
                .join(" · ");
            file.write_all(format!("<div>{}</div>", escape_html(&meta_line)).as_bytes())
                .map_err(write_error)?;
            section(&mut file, &labels.earnings, &view.earnings)?;
            total_row(&mut file, &labels.gross, view.gross)?;
            section(&mut file, &labels.deductions, &view.deductions)?;
            total_row(&mut file, &labels.total_deductions, view.total_deductions)?;
            section(
                &mut file,
                &labels.employer_contributions,
                &view.employer_contributions,
            )?;
            total_row(&mut file, &labels.employer_cost, view.employer_cost)?;
            file.write_all(b"<hr>").map_err(write_error)?;
            total_row(&mut file, &labels.take_home, view.net)?;
            if !view.notes.is_empty() {
                let notes = view
                    .notes
                    .iter()
                    .map(|note| format!("<div>· {}</div>", escape_html(note)))
                    .collect::<String>();
                file.write_all(format!("<div>{notes}</div>").as_bytes())
                    .map_err(write_error)?;
            }
            file.write_all(b"</div>").map_err(write_error)?;
        }
        file.write_all(b"</body></html>").map_err(write_error)?;
        file.flush().map_err(write_error)?;
        drop(file);
        hragents_store::security::protect_path(path).map_err(AppError::Export)?;
        let size = std::fs::metadata(path)
            .map_err(|error| AppError::Export(error.to_string()))?
            .len();
        let subject_id = run.id.to_string();
        if let Err(error) = self.append_audit(
            "payslip.bulk_exported",
            "payroll_run",
            &subject_id,
            serde_json::json!({"count": views.len(), "size_bytes": size}),
            UtcInstant::now(),
        ) {
            let _ = std::fs::remove_file(path);
            return Err(error);
        }
        Ok(size)
    }

    fn payslip_view_for(
        &self,
        run: &hragents_core::payroll::PayrollRun,
        line: &hragents_core::payroll::PayrollLine,
        company: &Option<String>,
    ) -> AppResult<PayslipView> {
        let employee_id = line.employee_id;
        // Adjustment delta lines may legitimately net negative
        // (clawback of an overpayment already made).
        if run.kind == hragents_core::payroll::PayrollKind::Adjustment {
            line.check_delta_invariants()?;
        } else {
            line.check_invariants()?;
        }
        let employee = match self.store.employee(employee_id) {
            Ok(employee) => Some(employee),
            Err(StoreError::NotFound { .. }) => None,
            Err(error) => return Err(error.into()),
        };
        let item = |label: &str, amount: Money| PayslipItem {
            label: label.to_owned(),
            amount,
        };
        let mut earnings = vec![
            item("Base salary", line.base_salary),
            item("Allowances", line.allowances),
            item("Overtime", line.overtime_pay),
            item("Bonus", line.bonus),
            item("Additional allowance", line.additional_allowance),
            item("Severance", line.severance_pay),
            item("Leave payout", line.leave_payout),
        ];
        earnings.retain(|item| !item.amount.is_zero());
        let mut deductions = vec![
            item("BPJS Kesehatan", line.bpjs_kesehatan_employee),
            item("BPJS JHT", line.bpjs_jht_employee),
            item("BPJS JP", line.bpjs_jp_employee),
            item("PPh 21", line.pph21),
            item("Other deductions", line.other_deductions),
            item("Loan repayment", line.loan_deduction),
        ];
        deductions.retain(|item| !item.amount.is_zero());
        let mut employer_contributions = vec![
            item("BPJS Kesehatan", line.bpjs_kesehatan_employer),
            item("BPJS JHT", line.bpjs_jht_employer),
            item("BPJS JP", line.bpjs_jp_employer),
            item("BPJS JKK", line.bpjs_jkk_employer),
            item("BPJS JKM", line.bpjs_jkm_employer),
        ];
        employer_contributions.retain(|item| !item.amount.is_zero());
        Ok(PayslipView {
            run_id: run.id,
            kind: run.kind,
            period: run.period,
            status: run.status,
            company: company.clone(),
            employee_name: line.employee_name.clone(),
            employee_no: employee
                .as_ref()
                .map(|employee| employee.employee_no.clone()),
            job_title: employee.as_ref().map(|employee| employee.job_title.clone()),
            earnings,
            deductions,
            employer_contributions,
            gross: line.gross,
            total_deductions: line.total_deductions,
            net: line.net,
            employer_cost: line.employer_cost,
            notes: {
                let mut notes = line.notes.clone();
                if run.kind == hragents_core::payroll::PayrollKind::Adjustment
                    && let Some(baseline_id) = run.baseline_run_id
                {
                    // Label the delta so a standalone adjustment slip is
                    // never mistaken for a full month's pay.
                    match self.store.payroll_run(baseline_id) {
                        Ok(baseline) => {
                            let baseline_net = baseline
                                .lines
                                .iter()
                                .find(|base| base.employee_id == employee_id)
                                .map(|base| base.net);
                            match baseline_net {
                                Some(base_net) => notes.push(format!(
                                    "Adjustment (delta only) correcting approved Monthly run {baseline_id}: combined net {}",
                                    base_net
                                        .checked_add(line.net)
                                        .map(|combined| combined.to_string())
                                        .unwrap_or_default()
                                )),
                                None => notes.push(format!(
                                    "Adjustment (delta only) correcting approved Monthly run {baseline_id}"
                                )),
                            }
                        }
                        Err(_) => notes.push(format!(
                            "Adjustment (delta only) correcting approved Monthly run {baseline_id}"
                        )),
                    }
                }
                notes
            },
        })
    }

    /// Write the review packet an HR operator hands to payroll/finance. This is
    /// an export, never a payment instruction: no bank file, no transfer, no
    /// gateway. Amounts are written as numeric rupiah with two decimals so a
    /// reviewer can reconcile them, and the audit record includes the run and
    /// the destination path.
    pub fn export_payroll_xlsx(
        &mut self,
        run_id: PayrollRunId,
        path: impl AsRef<Path>,
    ) -> AppResult<u64> {
        self.export_payroll_xlsx_with_progress(run_id, path, |_, _| {}, || false)
    }

    /// Export with a per-line progress callback and a cooperative cancel check.
    /// Cancellation is checked before each line is written; no partial workbook
    /// is installed because the workbook is saved only after the loop.
    pub fn export_payroll_xlsx_with_progress<F, G>(
        &mut self,
        run_id: PayrollRunId,
        path: impl AsRef<Path>,
        mut progress: F,
        cancelled: G,
    ) -> AppResult<u64>
    where
        F: FnMut(usize, usize),
        G: Fn() -> bool,
    {
        let now = UtcInstant::now();
        self.require_active()?;
        let run = self.store.payroll_run(run_id)?;
        // The XLSX packet is the finance-facing artifact: only an
        // APPROVED run may leave the building as a payslip packet.
        if run.status != hragents_core::payroll::RunStatus::Approved {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RUN_NOT_APPROVED",
                "only an approved payroll run can be exported; sign off the run first",
            )));
        }
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let title = Format::new().set_bold().set_font_size(14);
        let bold = Format::new().set_bold();
        let money = Format::new().set_num_format("#,##0.00");
        let mut workbook = Workbook::new();
        {
            let sheet = workbook.add_worksheet();
            sheet
                .set_name("Summary")
                .map_err(|error| AppError::Export(error.to_string()))?;
            sheet.set_column_width(0, 28).ok();
            sheet.set_column_width(1, 38).ok();
            sheet
                .write_string_with_format(0, 0, "HRAgents payroll review packet", &title)
                .map_err(|error| AppError::Export(error.to_string()))?;
            let company = self
                .store
                .company_name()?
                .unwrap_or_else(|| "Company".to_owned());
            let rows = [
                ("Company", company),
                ("Period", run.period.to_string()),
                ("Kind", format!("{:?}", run.kind).to_lowercase()),
                ("Status", format!("{:?}", run.status).to_lowercase()),
                ("Employees", run.totals.employees.to_string()),
                ("Gross (IDR)", run.totals.gross.to_decimal_string()),
                (
                    "Employee deductions (IDR)",
                    run.totals.employee_deductions.to_decimal_string(),
                ),
                ("Net pay (IDR)", run.totals.net.to_decimal_string()),
                (
                    "Employer cost (IDR)",
                    run.totals.employer_cost.to_decimal_string(),
                ),
                ("PPh 21 (IDR)", run.totals.pph21.to_decimal_string()),
                ("Payment execution", "none — export only".to_owned()),
            ];
            // Adjustment packets are deltas: name the baseline so a
            // finance reader never double-counts monthly + delta.
            // (Appended after the numeric rows so their indexes hold.)
            let mut rows: Vec<(&str, String)> = rows.into_iter().collect();
            if run.kind == PayrollKind::Adjustment {
                rows.push((
                    "Baseline run",
                    run.baseline_run_id
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                ));
                rows.push((
                    "Scope",
                    "delta only — add to the baseline monthly packet, do not double-count"
                        .to_owned(),
                ));
            }
            for (index, (label, value)) in rows.iter().enumerate() {
                let row = (index + 2) as u32;
                sheet
                    .write_string_with_format(row, 0, *label, &bold)
                    .map_err(|error| AppError::Export(error.to_string()))?;
                sheet
                    .write_string(row, 1, value)
                    .map_err(|error| AppError::Export(error.to_string()))?;
            }
            // Money totals as real numbers (not text) so the accountant
            // can sum/check them in Excel without retyping.
            let numeric_rows: [(u32, f64, Option<&rust_xlsxwriter::Format>); 6] = [
                (
                    6,
                    run.totals.employees as f64,
                    Some(&rust_xlsxwriter::Format::new().set_num_format("0")),
                ),
                (7, run.totals.gross.sen() as f64 / 100.0, Some(&money)),
                (
                    8,
                    run.totals.employee_deductions.sen() as f64 / 100.0,
                    Some(&money),
                ),
                (9, run.totals.net.sen() as f64 / 100.0, Some(&money)),
                (
                    10,
                    run.totals.employer_cost.sen() as f64 / 100.0,
                    Some(&money),
                ),
                (11, run.totals.pph21.sen() as f64 / 100.0, Some(&money)),
            ];
            for (row, value, format) in numeric_rows {
                match format {
                    Some(format) => {
                        sheet
                            .write_number_with_format(row, 1, value, format)
                            .map_err(|error| AppError::Export(error.to_string()))?;
                    }
                    None => {
                        sheet
                            .write_number(row, 1, value)
                            .map_err(|error| AppError::Export(error.to_string()))?;
                    }
                }
            }
            let mut row = rows.len() as u32 + 3;
            sheet
                .write_string_with_format(row, 0, "Anomalies", &bold)
                .map_err(|error| AppError::Export(error.to_string()))?;
            row += 1;
            if run.anomalies.is_empty() {
                sheet
                    .write_string(row, 0, "none")
                    .map_err(|error| AppError::Export(error.to_string()))?;
            } else {
                for anomaly in &run.anomalies {
                    sheet
                        .write_string(row, 0, format!("{:?}", anomaly.severity))
                        .map_err(|error| AppError::Export(error.to_string()))?;
                    sheet
                        .write_string(row, 1, format!("{} — {}", anomaly.code, anomaly.detail))
                        .map_err(|error| AppError::Export(error.to_string()))?;
                    row += 1;
                }
            }
        }
        {
            let sheet = workbook.add_worksheet();
            sheet
                .set_name("Lines")
                .map_err(|error| AppError::Export(error.to_string()))?;
            // Keyed by employee number (names collide at scale) and with
            // every component the gross is built from — severance and
            // leave payout included — so a reviewer can re-sum each line
            // and tie employer BPJS to billing without other systems.
            let headers = [
                "Employee No",
                "Employee",
                "Base",
                "Allowances",
                "Overtime",
                "Bonus",
                "Additional allowance",
                "Severance",
                "Leave payout",
                "Gross",
                "BPJS Kesehatan",
                "BPJS JHT",
                "BPJS JP",
                "PPh 21",
                "Other deductions",
                "Loan deduction",
                "Total deductions",
                "Net",
                "BPJS Kesehatan (employer)",
                "BPJS JHT (employer)",
                "BPJS JP (employer)",
                "BPJS JKK (employer)",
                "BPJS JKM (employer)",
                "Employer cost",
            ];
            for (column, header) in headers.iter().enumerate() {
                sheet
                    .write_string_with_format(0, column as u16, *header, &bold)
                    .map_err(|error| AppError::Export(error.to_string()))?;
            }
            sheet.set_column_width(0, 14).ok();
            sheet.set_column_width(1, 28).ok();
            for column in 2..headers.len() as u16 {
                sheet.set_column_width(column, 16).ok();
            }
            sheet.set_freeze_panes(1, 0).ok();
            if !run.lines.is_empty() {
                sheet
                    .autofilter(0, 0, run.lines.len() as u32, (headers.len() - 1) as u16)
                    .ok();
            }
            let employee_nos: std::collections::HashMap<_, String> = run
                .lines
                .iter()
                .filter_map(|line| {
                    self.store
                        .employee(line.employee_id)
                        .ok()
                        .map(|employee| (line.employee_id, employee.employee_no))
                })
                .collect();
            progress(0, run.lines.len());
            for (index, line) in run.lines.iter().enumerate() {
                if cancelled() {
                    return Err(AppError::Export("payroll export cancelled".into()));
                }
                let row = (index + 1) as u32;
                sheet
                    .write_string(
                        row,
                        0,
                        employee_nos
                            .get(&line.employee_id)
                            .map(String::as_str)
                            .unwrap_or_default(),
                    )
                    .map_err(|error| AppError::Export(error.to_string()))?;
                sheet
                    .write_string(row, 1, &line.employee_name)
                    .map_err(|error| AppError::Export(error.to_string()))?;
                let amounts = [
                    line.base_salary,
                    line.allowances,
                    line.overtime_pay,
                    line.bonus,
                    line.additional_allowance,
                    line.severance_pay,
                    line.leave_payout,
                    line.gross,
                    line.bpjs_kesehatan_employee,
                    line.bpjs_jht_employee,
                    line.bpjs_jp_employee,
                    line.pph21,
                    line.other_deductions,
                    line.loan_deduction,
                    line.total_deductions,
                    line.net,
                    line.bpjs_kesehatan_employer,
                    line.bpjs_jht_employer,
                    line.bpjs_jp_employer,
                    line.bpjs_jkk_employer,
                    line.bpjs_jkm_employer,
                    line.employer_cost,
                ];
                for (offset, amount) in amounts.iter().enumerate() {
                    sheet
                        .write_number_with_format(
                            row,
                            (offset + 2) as u16,
                            amount.sen() as f64 / 100.0,
                            &money,
                        )
                        .map_err(|error| AppError::Export(error.to_string()))?;
                }
                progress(index + 1, run.lines.len());
            }
        }
        workbook
            .save(path)
            .map_err(|error| AppError::Export(error.to_string()))?;
        hragents_store::security::protect_path(path).map_err(AppError::Export)?;
        let size = std::fs::metadata(path)
            .map_err(|error| AppError::Export(error.to_string()))?
            .len();
        // No unaudited salary file: if the receipt cannot be written,
        // the workbook does not stay on disk.
        if let Err(error) = self.append_audit(
            "payroll.exported",
            "payroll_run",
            &run.id.to_string(),
            serde_json::json!({
                "period": run.period.to_string(),
                "employees": run.lines.len(),
                "path": path.display().to_string(),
                "size_bytes": size,
            }),
            now,
        ) {
            let _ = std::fs::remove_file(path);
            return Err(error);
        }
        Ok(size)
    }

    // ------------------------------------------------------------------
    // Today, approvals, compliance, audit
    // ------------------------------------------------------------------

    pub fn today(&self) -> AppResult<TodayView> {
        self.require_read()?;
        let approvals = self.store.list_approvals(true)?;
        // Name/status projection only: Today never needs full employee
        // rows (bank/NPWP/BPJS columns) at 10k-headcount scale.
        let employees = self.store.list_employee_names()?;
        let mut latest_plans = HashMap::new();
        for plan in self.store.list_onboarding_plans_filtered(Some(
            hragents_core::people::OnboardingStatus::InProgress,
        ))? {
            latest_plans.entry(plan.employee_id).or_insert(plan);
        }
        let mut open_onboarding = Vec::new();
        for (employee_id, full_name, _status) in &employees {
            if let Some(plan) = latest_plans.get(employee_id)
                && plan.status == hragents_core::people::OnboardingStatus::InProgress
            {
                let (done, total) = plan.progress();
                open_onboarding.push(format!(
                    "{} — {} ({done}/{total})",
                    full_name, plan.template_name
                ));
            }
        }
        let recent_audit = self.store.audit_recent(8)?;
        let expiring_documents = self
            .store
            .expiring_documents(BusinessDate::today().add_days(30))?
            .into_iter()
            .map(|(doc, _)| doc)
            .take(10)
            .collect();
        Ok(TodayView {
            approvals,
            open_onboarding,
            expiring_documents,
            recent_audit,
            headcount: employees
                .iter()
                .filter(|(_id, _name, status)| {
                    !matches!(status, hragents_core::people::EmploymentStatus::Exited)
                })
                .count(),
        })
    }

    pub fn reminders(&self) -> AppResult<Vec<hragents_core::reminders::Reminder>> {
        self.require_read()?;
        let today = BusinessDate::today();
        let approvals = self.store.list_approvals(true)?;
        // Name projection only (see today()): reminders map ids to names
        // for many subjects but never need full employee rows.
        let employees = self.store.list_employee_names()?;
        let employee_names: HashMap<String, String> = employees
            .iter()
            .map(|(id, name, _status)| (id.to_string(), name.clone()))
            .collect();
        let mut latest_plans = HashMap::new();
        for plan in self.store.list_onboarding_plans_filtered(Some(
            hragents_core::people::OnboardingStatus::InProgress,
        ))? {
            latest_plans.entry(plan.employee_id).or_insert(plan);
        }
        let onboarding = employees
            .iter()
            .filter_map(|(employee_id, full_name, _status)| {
                latest_plans
                    .get(employee_id)
                    .map(|plan| (full_name.clone(), plan.clone()))
            })
            .collect::<Vec<_>>();
        let contracts = self
            .store
            .contracts_expiring_between(today, today.add_days(30))?;
        let documents = self
            .store
            .expiring_documents(today.add_days(30))?
            .into_iter()
            .map(|(document, _owner_id)| {
                let owner = employee_names
                    .get(&document.owner_id)
                    .cloned()
                    .unwrap_or_else(|| document.owner_id.clone());
                (
                    owner,
                    document.filename,
                    document.expires_on.unwrap_or(today),
                )
            })
            .collect::<Vec<_>>();
        let offers = self.store.sent_expired_offers(today)?;
        let mut leave_requests = Vec::new();
        for request in self
            .store
            .list_leave_requests(Some(hragents_core::leave::LeaveStatus::Pending))?
        {
            let name = employee_names
                .get(&request.employee_id.to_string())
                .cloned()
                .unwrap_or_default();
            leave_requests.push((request, name));
        }
        Ok(hragents_core::reminders::collect(
            today,
            UtcInstant::now(),
            &approvals,
            &onboarding,
            &contracts,
            &documents,
            &offers,
            &leave_requests,
        ))
    }

    /// Persist the current deterministic reminders, deduplicated by subject and
    /// due date, so the operator can see what is new without toast spam.
    /// Sign-in housekeeping: prune ephemeral derived rows (dismissed
    /// notifications and completed effects older than 90 days; dead
    /// letters keep the newest 100). These rows are recomputed or done —
    /// retaining them forever only grows the file and slows scans.
    pub fn purge_ephemeral_data(&mut self) -> AppResult<u64> {
        self.require_mutation_role()?;
        self.require_read()?;
        let cutoff = UtcInstant::now().millis() - 90 * 24 * 60 * 60 * 1_000;
        Ok(self.store.purge_ephemeral_before(cutoff)?)
    }

    pub fn sync_notifications(&mut self) -> AppResult<usize> {
        // Sync writes notification rows, so it is a mutation even though
        // the scheduler drives it: auditor seats must fail closed here
        // rather than slipping through the read gate.
        self.require_mutation_role()?;
        self.require_read()?;
        let now = UtcInstant::now();
        let items = self
            .reminders()?
            .iter()
            .map(|reminder| Notification::from_reminder(reminder, now))
            .collect::<Vec<_>>();
        let keys = items
            .iter()
            .map(|item| item.dedupe_key.clone())
            .collect::<Vec<_>>();
        let inserted = self.store.sync_notifications(&items)?;
        self.store.dismiss_notifications_except(&keys, now)?;
        Ok(inserted)
    }

    pub fn notifications(&mut self, include_dismissed: bool) -> AppResult<Vec<Notification>> {
        // Read-only: syncing (insert/dismiss writes) happens in the
        // scheduler's reminder job, never as a side effect of a read.
        // The session gate matters: notification bodies name subjects and
        // due dates, so an expired-but-unlocked session must not read them.
        self.require_read()?;
        Ok(self.store.list_notifications(include_dismissed)?)
    }

    pub fn unread_notifications(&self) -> AppResult<i64> {
        self.require_read()?;
        Ok(self.store.unread_notification_count()?)
    }

    pub fn mark_notification_read(&mut self, id: &str) -> AppResult<bool> {
        self.require_active_pub()?;
        let now = UtcInstant::now();
        let actor = self.require_active_pub()?.actor();
        let id_owned = id.to_owned();
        let changed = self.store_mut().transact(|tx| {
            let changed = tx.mark_notification_read(&id_owned, now)?;
            if changed {
                tx.append_audit(
                    &actor,
                    "notification.read",
                    "notification",
                    &id_owned,
                    serde_json::json!({}),
                    now,
                )?;
            }
            Ok(changed)
        })?;
        Ok(changed)
    }

    pub fn dismiss_notification(&mut self, id: &str) -> AppResult<bool> {
        self.require_active_pub()?;
        let now = UtcInstant::now();
        let actor = self.require_active_pub()?.actor();
        let id_owned = id.to_owned();
        let changed = self.store_mut().transact(|tx| {
            let changed = tx.dismiss_notification(&id_owned, now)?;
            if changed {
                tx.append_audit(
                    &actor,
                    "notification.dismissed",
                    "notification",
                    &id_owned,
                    serde_json::json!({}),
                    now,
                )?;
            }
            Ok(changed)
        })?;
        Ok(changed)
    }

    /// Messages queued but not yet sent: no transport is configured in this
    /// edition, so the sweep reports what waits for manual send instead of
    /// silently dropping it. A future transport will dispatch from this list.
    pub fn outbox_pending(&self) -> AppResult<Vec<hragents_core::hiring_comms::CandidateMessage>> {
        self.require_read()?;
        // Targeted queued-outbound query (oldest first), not a filter
        // over the newest 200 messages — queued mail must never age out
        // of the outbox view at scale.
        Ok(self.store.outbox_messages(10_000)?)
    }

    /// Inbound reply polling. Returns how many replies were recorded, or a
    /// clear error when IMAP is not configured. Polling needs operator mail
    /// credentials; until then replies are recorded manually.
    pub fn poll_replies(&mut self) -> AppResult<usize> {
        self.require_active()?;
        let configured: bool = self
            .store
            .setting("imap.configured")?
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if !configured {
            return Err(AppError::Domain(DomainError::validation(
                "E_IMAP_NOT_CONFIGURED",
                "inbound mail polling is not configured; record replies manually",
            )));
        }
        Ok(0)
    }

    pub fn list_approvals(&self, open_only: bool) -> AppResult<Vec<ApprovalRequest>> {
        self.require_read()?;
        Ok(self.store.list_approvals(open_only)?)
    }

    pub fn create_approval(&mut self, approval: ApprovalRequest) -> AppResult<ApprovalRequest> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        // Never trust caller-supplied lifecycle fields: a fresh approval is
        // always open, requested by the signed-in operator, with a due date.
        let mut approval = approval;
        if approval.status != hragents_core::approvals::ApprovalStatus::Open
            || approval.decided_by.is_some()
            || approval.decided_at.is_some()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_APPROVAL_STATE",
                "new approvals must be open and undecided",
            )));
        }
        approval.requested_by = Some(self.require_active()?.operator_id);
        if approval.due_on.is_none() {
            approval.due_on = Some(now.business_date().add_days(7));
        }
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_approval(&approval)?;
            tx.append_audit(
                &actor,
                "approval.created",
                "approval",
                &approval.id,
                serde_json::json!({"kind": approval.kind, "title": approval.title}),
                now,
            )?;
            Ok(())
        })?;
        Ok(approval)
    }

    /// Expire every open approval past its due date (default created + 7
    /// days). Expired items leave the Today queue and can no longer be
    /// decided — the underlying action must be re-requested fresh, so a
    /// stale sign-off never resurrects an old payroll run or rejection.
    pub fn sweep_expired_approvals(&mut self, today: BusinessDate) -> AppResult<usize> {
        let actor = self.actor()?;
        self.sweep_expired_approvals_with_actor(today, &actor)
    }

    /// Sweep with an explicit audit actor (scheduler housekeeping passes a
    /// system actor so the receipt names the job). Gates are unchanged.
    pub fn sweep_expired_approvals_with_actor(
        &mut self,
        today: BusinessDate,
        actor: &AuditActor,
    ) -> AppResult<usize> {
        self.require_active()?;
        let now = UtcInstant::now();
        let mut expired = 0_usize;
        for mut approval in self.store.list_approvals(false)? {
            if approval.expire_if_due(today) {
                let subject_id = approval.id.clone();
                let due_on = approval.due_on.map(|due| due.to_string());
                self.store.transact(|tx| {
                    tx.save_approval(&approval)?;
                    tx.append_audit(
                        actor,
                        "approval.expired",
                        "approval",
                        &subject_id,
                        serde_json::json!({"due_on": due_on}),
                        now,
                    )?;
                    Ok(())
                })?;
                expired += 1;
            }
        }
        Ok(expired)
    }

    pub fn decide_approval(
        &mut self,
        approval_id: &str,
        approve: bool,
        note: &str,
    ) -> AppResult<ApprovalRequest> {
        let now = UtcInstant::now();
        let operator_id = self.require_reauth()?.operator_id;
        let mut approval = self
            .store
            .list_approvals(false)?
            .into_iter()
            .find(|approval| approval.id == approval_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "approval",
                    id: approval_id.to_owned(),
                })
            })?;
        // Lane gate by kind: payroll sign-offs belong to the checker lane;
        // every other approval (leave, erasure, rejection override, user
        // interview, documents, FPPK) is an HR-seat decision.
        if approval.kind == hragents_core::approvals::ApprovalKind::PayrollSignOff {
            self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollApprover])?;
        } else {
            self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        }
        // An approval past its due date is dead: expire it on touch so a
        // stale queue item can never be decided (the scheduler sweep does
        // the bulk version; this keeps the direct-decide path honest).
        if approval.expire_if_due(now.business_date()) {
            let actor = self.actor()?;
            let subject_id = approval.id.clone();
            self.store.transact(|tx| {
                tx.save_approval(&approval)?;
                tx.append_audit(
                    &actor,
                    "approval.expired",
                    "approval",
                    &subject_id,
                    serde_json::json!({"due_on": approval.due_on.map(|due| due.to_string())}),
                    now,
                )?;
                Ok(())
            })?;
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPROVAL_EXPIRED",
                "this approval passed its due date and has expired; request it again instead of deciding the stale item",
            )));
        }
        // FPPK approval must execute its domain side effect (publish/close
        // the draft job) atomically with the approval record; route it
        // through the dedicated decider instead of flipping only the row.
        if approval.kind == hragents_core::approvals::ApprovalKind::JobRequisition
            && approval.subject_type == "job"
        {
            if approval.status != hragents_core::approvals::ApprovalStatus::Open {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_APPROVAL_CLOSED",
                    "this request has already been decided",
                )));
            }
            let job_id: hragents_core::ids::JobId = approval.subject_id.parse().map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_APPROVAL_STATE",
                    "the requisition approval has an invalid job id",
                ))
            })?;
            self.decide_job_requisition(job_id, approve, note)?;
            return self
                .store
                .list_approvals(false)?
                .into_iter()
                .find(|item| item.id == approval_id)
                .ok_or_else(|| {
                    AppError::Domain(DomainError::NotFound {
                        entity: "approval",
                        id: approval_id.to_owned(),
                    })
                });
        }
        // Separation of duties: when a second approver-capable operator
        // exists, the requester may not sign off their own request.
        // Read-only auditors and payroll-only seats cannot approve, so
        // they must not deadlock the gate.
        let mut self_sign_off = false;
        if approve && approval.requested_by == Some(operator_id) {
            let another_decider =
                if approval.kind == hragents_core::approvals::ApprovalKind::PayrollSignOff {
                    self.another_checker_exists(operator_id)?
                } else {
                    self.another_hr_operator_exists(operator_id)?
                };
            if another_decider {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_SELF_APPROVAL",
                    "the requester cannot sign off their own request while another operator who can decide it exists; sign in as a second operator to approve",
                )));
            }
            self_sign_off = true;
        }
        if approve {
            approval.approve(operator_id, note, now)?;
        } else {
            approval.reject(operator_id, note, now)?;
        }
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.save_approval(&approval)?;
            tx.append_audit(
                &actor,
                if approve {
                    "approval.approved"
                } else {
                    "approval.rejected"
                },
                "approval",
                &approval.id,
                serde_json::json!({"note": note, "reauth": true, "self_sign_off_single_operator": self_sign_off}),
                now,
            )?;
            Ok(())
        })?;
        Ok(approval)
    }

    pub fn consent_for(
        &self,
        subject: SubjectType,
        subject_id: &str,
    ) -> AppResult<Option<ConsentRecord>> {
        self.require_read()?;
        Ok(self.store.consent_for(subject, subject_id)?)
    }

    /// Purpose-specific consent read (for gates that must never confuse
    /// recruitment consent with, e.g., AI-processing consent).
    pub fn consent_for_purpose_pub(
        &self,
        subject: SubjectType,
        subject_id: &str,
        purpose: ConsentPurpose,
    ) -> AppResult<Option<ConsentRecord>> {
        self.require_read()?;
        Ok(self
            .store
            .consent_for_purpose(subject, subject_id, purpose)?)
    }

    pub fn grant_consent(
        &mut self,
        subject: SubjectType,
        subject_id: &str,
        purpose: ConsentPurpose,
        source: &str,
    ) -> AppResult<ConsentRecord> {
        let now = UtcInstant::now();
        // Granting processing consent is an HR/full-access act; payroll
        // seats must not switch a candidate's processing on (or off).
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let mut consent = ConsentRecord::new(subject, subject_id, purpose, source, now);
        consent.grant(now)?;
        // Only recruitment consent flips the candidate-level processing
        // switch. Other purposes (e.g. AI interview processing) are
        // recorded but must not silently enable general processing.
        let mut candidate =
            if subject == SubjectType::Candidate && purpose == ConsentPurpose::Recruitment {
                subject_id
                    .parse::<CandidateId>()
                    .ok()
                    .and_then(|id| self.store.candidate(id).ok())
            } else {
                None
            };
        let actor = self.actor()?;
        let subject_id_owned = subject_id.to_owned();
        let purpose_label = format!("{purpose:?}");
        self.store.transact(|tx| {
            tx.save_consent(&consent)?;
            if let Some(candidate) = candidate.as_mut() {
                candidate.consent = ConsentStatus::Granted;
                tx.save_candidate(candidate)?;
            }
            tx.append_audit(
                &actor,
                "consent.granted",
                "consent",
                &consent.id.to_string(),
                serde_json::json!({"subject_id": subject_id_owned, "purpose": purpose_label}),
                now,
            )?;
            Ok(())
        })?;
        Ok(consent)
    }

    /// Withdraw consent. When `purpose` is given, only that purpose's
    /// latest record is withdrawn (withdrawing AI-interview consent must
    /// not erase recruitment consent, and vice versa). Recruitment
    /// withdrawal also flips the candidate-level processing switch off.
    pub fn withdraw_consent(
        &mut self,
        subject: SubjectType,
        subject_id: &str,
        reason: &str,
        purpose: Option<ConsentPurpose>,
    ) -> AppResult<ConsentRecord> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let mut consent = match purpose {
            Some(purpose) => self
                .store
                .consent_for_purpose(subject, subject_id, purpose)?,
            None => {
                // The generic "withdraw consent" action must always stop
                // recruitment processing even when a later AI-purpose
                // consent row is more recent.
                let recruitment = self.store.consent_for_purpose(
                    subject,
                    subject_id,
                    ConsentPurpose::Recruitment,
                )?;
                match recruitment {
                    Some(record) => Some(record),
                    None => self.store.consent_for(subject, subject_id)?,
                }
            }
        }
        .ok_or_else(|| {
            AppError::Domain(DomainError::NotFound {
                entity: "consent",
                id: subject_id.to_owned(),
            })
        })?;
        consent.withdraw(reason, now)?;
        let mut candidate = if subject == SubjectType::Candidate
            && consent.purpose == ConsentPurpose::Recruitment
        {
            subject_id
                .parse::<CandidateId>()
                .ok()
                .and_then(|id| self.store.candidate(id).ok())
        } else {
            None
        };
        let actor = self.actor()?;
        let subject_id_owned = subject_id.to_owned();
        self.store.transact(|tx| {
            tx.save_consent(&consent)?;
            if let Some(candidate) = candidate.as_mut() {
                candidate.consent = ConsentStatus::Withdrawn;
                tx.save_candidate(candidate)?;
            }
            tx.append_audit(
                &actor,
                "consent.withdrawn",
                "consent",
                &consent.id.to_string(),
                serde_json::json!({"subject_id": subject_id_owned, "reason": reason}),
                now,
            )?;
            Ok(())
        })?;
        Ok(consent)
    }

    pub fn audit_verify(&self) -> AppResult<hragents_core::audit::AuditVerification> {
        self.require_read()?;
        Ok(self.store.verify_audit()?)
    }

    /// Routine-path verification: MAC-valid anchor prefix trusted,
    /// tail segment recomputed (see `Store::verify_audit_incremental`).
    /// Returns `(verification, verified_through_anchor_seq)`.
    pub fn audit_verify_fast(
        &self,
    ) -> AppResult<(hragents_core::audit::AuditVerification, Option<i64>)> {
        self.require_read()?;
        Ok(self.store.verify_audit_incremental()?)
    }

    pub fn audit_anchor_status(
        &self,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        self.require_read()?;
        self.audit_anchor_status_inner()
    }

    fn audit_anchor_status_inner(
        &self,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        let (Some(data_dir), Some(key)) = (&self.data_dir, &self.database_key) else {
            return Ok(hragents_store::audit_anchor::AuditAnchorStatus {
                state: hragents_store::audit_anchor::AuditAnchorState::Missing,
                anchor_seq: None,
                live_seq: self.store.audit_tail()?.0,
                detail: "this database is not encrypted, so no external anchor is kept".into(),
                file: hragents_store::audit_anchor::AnchorSlotStatus {
                    state: hragents_store::audit_anchor::AnchorSlotState::Absent,
                    detail: "plaintext installation".into(),
                },
                keychain: hragents_store::audit_anchor::AnchorSlotStatus {
                    state: hragents_store::audit_anchor::AnchorSlotState::Unsupported,
                    detail: "plaintext installation".into(),
                },
                repairable: false,
            });
        };
        let (live_seq, live_head) = self.store.audit_tail()?;
        Ok(hragents_store::audit_anchor::verify(
            data_dir,
            key,
            live_seq,
            live_head.as_deref(),
            |seq| self.store.audit_hash_at(seq).ok().flatten(),
        ))
    }

    /// Refresh the sidecar after a successful audited command. A failure is
    /// logged, never allowed to roll back the business transaction.
    pub fn refresh_audit_anchor(&mut self) -> AppResult<()> {
        let (Some(data_dir), Some(key)) = (&self.data_dir, &self.database_key) else {
            return Ok(());
        };
        let (seq, head) = self.store.audit_tail()?;
        let Some(head) = head else {
            return Ok(());
        };
        // Throttle: anchoring writes two sidecar slots (Windows Credential
        // Manager + file) with read-back verification. Doing that after
        // EVERY command makes busy screens crawl at scale, so only refresh
        // when the chain moved by >=100 entries or >=60s elapsed since the
        // last refresh. `force_refresh_audit_anchor` bypasses the throttle
        // for login, shutdown-adjacent writes, and explicit repair flows.
        let now_ms = UtcInstant::now().millis();
        let due = match self.last_anchor_refresh {
            None => true,
            Some((last_seq, last_ms)) => seq - last_seq >= 100 || now_ms - last_ms >= 60_000,
        };
        if !due {
            return Ok(());
        }
        hragents_store::audit_anchor::write(data_dir, key, seq, &head, now_ms)
            .map_err(AppError::Export)?;
        self.last_anchor_refresh = Some((seq, now_ms));
        Ok(())
    }

    /// Unthrottled anchor refresh for login/repair/shutdown paths.
    pub fn force_refresh_audit_anchor(&mut self) -> AppResult<()> {
        let (Some(data_dir), Some(key)) = (&self.data_dir, &self.database_key) else {
            return Ok(());
        };
        let (seq, head) = self.store.audit_tail()?;
        let Some(head) = head else {
            return Ok(());
        };
        let now_ms = UtcInstant::now().millis();
        hragents_store::audit_anchor::write(data_dir, key, seq, &head, now_ms)
            .map_err(AppError::Export)?;
        self.last_anchor_refresh = Some((seq, now_ms));
        Ok(())
    }

    /// Called after the vault authenticates the operator and before a session
    /// is exposed. A truncated or diverged chain is a hard stop; a missing
    /// anchor is normal on first run and is created here.
    pub fn ensure_audit_anchor(&mut self) -> AppResult<()> {
        use hragents_store::audit_anchor::AuditAnchorState;
        if self.database_key.is_none() {
            return Ok(());
        }
        let status = self.audit_anchor_status_inner()?;
        match status.state {
            AuditAnchorState::Missing if status.live_seq == 0 => self.force_refresh_audit_anchor(),
            AuditAnchorState::Ok => Ok(()),
            other => {
                hragents_core::logging::error(
                    "audit",
                    &format!("anchor verification failed at login: {other:?}"),
                );
                Err(AppError::Domain(DomainError::conflict(
                    "E_AUDIT_ANCHOR",
                    status.detail,
                )))
            }
        }
    }

    /// Open a short-lived authenticated session for anchor repair before the
    /// normal login gate can expose the application. This is only called by
    /// the two audited repair methods below.
    fn open_anchor_repair_session(
        &mut self,
        username: &str,
        password: &str,
        require_admin: bool,
    ) -> AppResult<()> {
        let operator = self
            .store
            .operator_by_username(&username.trim().to_lowercase())?
            .ok_or(AppError::Unauthenticated)?;
        let now = UtcInstant::now();
        let outcome = self.auth.login(&operator, password, now)?;
        // Rewriting the truncation anchor is tamper-evidence surgery:
        // full-access administrators only. A narrow seat proving its
        // password must not re-anchor a chain it may have interfered
        // with. (Inspection stays open to any authenticated operator.)
        if require_admin && !outcome.session.role.is_full_access() {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        self.session = Some(outcome.session);
        self.operator = Some(operator);
        Ok(())
    }

    pub fn inspect_audit_anchor(
        &mut self,
        username: &str,
        password: &str,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        let saved = (self.session.clone(), self.operator.clone());
        let result = self.inspect_audit_anchor_inner(username, password);
        // Repair flows authenticate a (possibly different) operator;
        // never let that silently replace the live session.
        self.session = saved.0;
        self.operator = saved.1;
        result
    }

    fn inspect_audit_anchor_inner(
        &mut self,
        username: &str,
        password: &str,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        self.open_anchor_repair_session(username, password, false)?;
        self.audit_anchor_status_inner()
    }

    pub fn repair_audit_anchor(
        &mut self,
        username: &str,
        password: &str,
        reason: &str,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        let saved = (self.session.clone(), self.operator.clone());
        let result = self.repair_audit_anchor_inner(username, password, reason);
        self.session = saved.0;
        self.operator = saved.1;
        result
    }

    fn repair_audit_anchor_inner(
        &mut self,
        username: &str,
        password: &str,
        reason: &str,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        if reason.trim().len() < 5 {
            return Err(AppError::Domain(DomainError::validation(
                "E_ANCHOR_REPAIR_REASON",
                "anchor repair needs a reason of at least five characters",
            )));
        }
        self.open_anchor_repair_session(username, password, true)?;
        let status = self.audit_anchor_status_inner()?;
        if !status.repairable {
            return Err(AppError::Domain(DomainError::conflict(
                "E_AUDIT_ANCHOR_REPAIR",
                "only a partial anchor can be repaired; a mismatch requires restore or explicit re-anchor",
            )));
        }
        let data_dir = self.data_dir.clone().ok_or(AppError::Setup {
            code: "E_NOT_ENCRYPTED",
            message: "this database is not encrypted".into(),
        })?;
        // Audit the intent before rewriting any slot: a crash mid-repair
        // must leave a receipt explaining why the anchor moved.
        self.append_audit(
            "audit.anchor_repaired",
            "system",
            "audit-anchor",
            serde_json::json!({
                "previous_state": format!("{:?}", status.state).to_lowercase(),
                "reason": reason.trim(),
                "reauth": true,
            }),
            UtcInstant::now(),
        )?;
        hragents_store::audit_anchor::repair(&data_dir).map_err(AppError::Export)?;
        self.force_refresh_audit_anchor()?;
        self.audit_anchor_status_inner()
    }

    pub fn reanchor_audit_chain(
        &mut self,
        username: &str,
        password: &str,
        reason: &str,
        confirmation: &str,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        let saved = (self.session.clone(), self.operator.clone());
        let result = self.reanchor_audit_chain_inner(username, password, reason, confirmation);
        self.session = saved.0;
        self.operator = saved.1;
        result
    }

    fn reanchor_audit_chain_inner(
        &mut self,
        username: &str,
        password: &str,
        reason: &str,
        confirmation: &str,
    ) -> AppResult<hragents_store::audit_anchor::AuditAnchorStatus> {
        if confirmation != "REANCHOR" {
            return Err(AppError::Domain(DomainError::validation(
                "E_ANCHOR_CONFIRMATION",
                "type REANCHOR to confirm that the current database head is authoritative",
            )));
        }
        if reason.trim().len() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_ANCHOR_REANCHOR_REASON",
                "re-anchoring needs a reason of at least ten characters",
            )));
        }
        self.open_anchor_repair_session(username, password, true)?;
        let status = self.audit_anchor_status_inner()?;
        // `Unavailable` (one slot unreadable) is re-anchorable only when
        // the keychain slot is present and verified as a readable slot —
        // the admin ceremony (reauth + REANCHOR + reason) is the authority.
        let unavailable_with_keychain = status.state
            == hragents_store::audit_anchor::AuditAnchorState::Unavailable
            && status.keychain.state == hragents_store::audit_anchor::AnchorSlotState::Present;
        if !unavailable_with_keychain
            && !matches!(
                status.state,
                hragents_store::audit_anchor::AuditAnchorState::Missing
                    | hragents_store::audit_anchor::AuditAnchorState::Mismatch
                    | hragents_store::audit_anchor::AuditAnchorState::InvalidMac
            )
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_AUDIT_ANCHOR_REANCHOR",
                "re-anchor is only for missing, mismatched, or invalid-MAC slots; truncation/divergence requires restore",
            )));
        }
        self.append_audit(
            "audit.anchor_reanchored",
            "system",
            "audit-anchor",
            serde_json::json!({
                "previous_state": format!("{:?}", status.state).to_lowercase(),
                "previous_detail": status.detail,
                "reason": reason.trim(),
                "confirmation": confirmation,
                "reauth": true,
            }),
            UtcInstant::now(),
        )?;
        self.force_refresh_audit_anchor()?;
        self.audit_anchor_status_inner()
    }

    /// PII-free diagnostic bundle for the support channel (pilot entry E6).
    ///
    /// Only versions, row counts, the audit head hash, and integrity status cross
    /// the support boundary — never names, emails, payloads, documents, or keys.
    /// Takes `&Store` directly so the CLI can build it without a login session.
    pub fn diagnostic_bundle(store: &Store) -> AppResult<serde_json::Value> {
        let (verification, verified_through) = store.verify_audit_incremental()?;
        let mut tables = serde_json::Map::new();
        for table in [
            "employees",
            "candidates",
            "applications",
            "documents",
            "onboarding_plans",
            "leave_requests",
            "payroll_runs",
            "audit_log",
            "approvals",
            "rate_tables",
            "consents",
            "jobs",
            "employee_loans",
            "notifications",
        ] {
            tables.insert(
                table.to_owned(),
                serde_json::json!(store.query_count(table)?),
            );
        }
        Ok(serde_json::json!({
            "app": format!("hragents {}", env!("CARGO_PKG_VERSION")),
            "schema_version": store.schema_version()?,
            "encrypted": store.is_encrypted(),
            "integrity": store.integrity_check()?,
            "audit": {
                "entries": verification.entries,
                "head": verification.head_hash,
                "verified_through_seq": verified_through,
                "incremental": verified_through.is_some(),
            },
            "tables": tables,
        }))
    }

    pub fn audit_recent(&self, limit: usize) -> AppResult<Vec<AuditEntry>> {
        self.require_read()?;
        // Renderer-supplied bound: clamp so a hostile/buggy caller cannot
        // ask the store for the entire chain in one rowset.
        Ok(self.store.audit_recent(limit.clamp(1, 1_000))?)
    }

    /// Filtered, paged audit viewer query (newest first + filtered
    /// total) — filtering happens in SQL, not over a 200-row window.
    pub fn audit_recent_filtered(
        &self,
        filter: &str,
        limit: usize,
        offset: usize,
    ) -> AppResult<AuditPageView> {
        self.require_read()?;
        let limit = limit.clamp(1, 200);
        let (entries, total) = self.store.audit_entries_filtered(filter, limit, offset)?;
        Ok(AuditPageView {
            entries,
            total,
            limit,
            offset,
        })
    }

    /// Export the audit chain as JSON: every entry with its actor, payload hash,
    /// and chain links, plus a verification summary. The export itself is
    /// audited. Verification of the file after restore is the compliance proof.
    pub fn export_audit(&mut self, path: impl AsRef<Path>, limit: Option<usize>) -> AppResult<u64> {
        let now = UtcInstant::now();
        // The audit-review seat exists to export this log: audited read,
        // not a mutation. The receipt (`audit.exported`) is allowlisted.
        self.require_read()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let verification = self.store.verify_audit()?;
        // Streamed export: entries are paged from the store and written
        // incrementally, so a multi-year chain never materialises in
        // memory (or as one giant String). `limit` keeps the NEWEST N.
        let write_error =
            |error: std::io::Error| AppError::Export(format!("write audit export: {error}"));
        let mut file = std::io::BufWriter::new(
            std::fs::File::create(path)
                .map_err(|error| AppError::Export(format!("write audit export: {error}")))?,
        );
        use std::io::Write;
        let header = format!(
            "{{\"exported_at\": {}, \"verification\": {}, \"chain\": [",
            serde_json::to_string(&now.to_string())
                .map_err(|error| AppError::Export(error.to_string()))?,
            serde_json::to_string(&verification)
                .map_err(|error| AppError::Export(error.to_string()))?,
        );
        file.write_all(header.as_bytes()).map_err(write_error)?;
        let mut written: usize = 0;
        let mut write_entry = |file: &mut std::io::BufWriter<std::fs::File>,
                               entry: &hragents_core::audit::AuditEntry|
         -> Result<(), AppError> {
            if written > 0 {
                file.write_all(b",").map_err(write_error)?;
            }
            file.write_all(
                serde_json::to_string(entry)
                    .map_err(|error| AppError::Export(error.to_string()))?
                    .as_bytes(),
            )
            .map_err(write_error)?;
            written += 1;
            Ok(())
        };
        match limit {
            Some(limit) => {
                let keep = limit.clamp(1, 1_000_000);
                for entry in &self.store.audit_recent(keep)? {
                    write_entry(&mut file, entry)?;
                }
            }
            None => {
                let mut offset = 0usize;
                loop {
                    let page = self.store.audit_entries_page(offset, 500)?;
                    if page.is_empty() {
                        break;
                    }
                    offset += page.len();
                    for entry in &page {
                        write_entry(&mut file, entry)?;
                    }
                    if page.len() < 500 {
                        break;
                    }
                }
            }
        }
        file.write_all(format!("], \"entries\": {written}}}").as_bytes())
            .map_err(write_error)?;
        file.flush().map_err(write_error)?;
        drop(file);
        // The audit export is the most PII-dense file the app writes. Lock it
        // down like the backup archives: the diagnostics path already does.
        hragents_store::security::protect_path(path).map_err(AppError::Export)?;
        let size = std::fs::metadata(path)
            .map_err(|error| AppError::Export(error.to_string()))?
            .len();
        let entries_len = written;
        // Same pattern as `backup_set`: an export without its receipt is
        // removed, never left behind unaudited.
        if let Err(error) = self.append_audit(
            "audit.exported",
            "system",
            &path.display().to_string(),
            serde_json::json!({"entries": entries_len, "size_bytes": size}),
            now,
        ) {
            let _ = std::fs::remove_file(path);
            return Err(error);
        }
        Ok(size)
    }

    /// Receipt leg of a phased audit export (the verify + streaming
    /// write runs unlocked on the read-only connection in the desktop
    /// shell): an export without its receipt is removed, never left
    /// behind unaudited — same rule as `export_audit`.
    pub fn finalize_audit_export(
        &mut self,
        path: impl AsRef<Path>,
        entries: usize,
        size: u64,
    ) -> AppResult<()> {
        self.require_read()?;
        let path = path.as_ref();
        if let Err(error) = self.append_audit(
            "audit.exported",
            "system",
            &path.display().to_string(),
            serde_json::json!({"entries": entries, "size_bytes": size}),
            UtcInstant::now(),
        ) {
            let _ = std::fs::remove_file(path);
            return Err(error);
        }
        Ok(())
    }

    pub fn search(&self, query: &str) -> AppResult<SearchView> {
        self.require_read()?;
        search_store(self.store(), query)
    }

    pub fn database_key(&self) -> Option<&str> {
        self.database_key.as_deref()
    }

    pub fn backup(&mut self, path: impl AsRef<Path>) -> AppResult<u64> {
        let now = UtcInstant::now();
        // A backup set (or any full-database copy) leaves the building:
        // administrator lane only.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let size = self.store.backup_to(&path)?;
        // No unaudited database copy may stay on disk (mirror of the
        // backup-set path): if the receipt cannot be written, the
        // copy does not stay.
        if let Err(error) = self.append_audit(
            "backup.created",
            "system",
            &path.as_ref().display().to_string(),
            serde_json::json!({"size_bytes": size}),
            now,
        ) {
            let _ = std::fs::remove_file(path.as_ref());
            return Err(error);
        }
        Ok(size)
    }

    /// Complete backup set: encrypted database, encrypted documents, and the
    /// password-bound key vault. The raw install key is omitted. Restore
    /// verifies every hash before opening.
    pub fn backup_set(&mut self, path: impl AsRef<Path>) -> AppResult<u64> {
        // The set archives the database, every document, and the key
        // vault: a manual export is administrator lane only.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.backup_set_system(path)
    }

    /// Automatic backups (login/scheduler safety net). Same audited set,
    /// but not gated on the signed-in seat: the job runs as the system
    /// under whatever session happens to be open, and must not silently
    /// stop working because a preparer is signed in. Manual exports go
    /// through `backup_set` above.
    fn backup_intent_key(path: &Path) -> String {
        format!(
            "backup_pending:{}",
            hragents_core::audit::hex_sha256(path.display().to_string().as_bytes())
        )
    }

    fn backup_data_dir(&self) -> &Path {
        self.documents_dir
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    }

    /// Phase A of a phased backup (briefly locked): checkpoint, take a
    /// consistent database snapshot beside the destination, copy the
    /// custody files, and persist the pending intent. The expensive
    /// part — hashing + zipping every document — then runs UNLOCKED in
    /// `backup_set::create` over the snapshot (documents are read from
    /// the live dir; their writes are atomic renames, so a concurrent
    /// upload yields the old or the new complete file, never a torn
    /// one). Returns (staging_dir, database_key) for phase B.
    pub fn backup_prepare(
        &mut self,
        path: impl AsRef<Path>,
    ) -> AppResult<(std::path::PathBuf, Option<String>)> {
        let now = UtcInstant::now();
        self.require_active()?;
        self.store.checkpoint()?;
        let path = path.as_ref();
        let data_dir = self.backup_data_dir().to_path_buf();
        let staging_dir = path.with_extension("snapshot-tmp");
        if staging_dir.exists() {
            std::fs::remove_dir_all(&staging_dir)
                .map_err(|error| AppError::Export(error.to_string()))?;
        }
        std::fs::create_dir_all(&staging_dir)
            .map_err(|error| AppError::Export(error.to_string()))?;
        hragents_store::security::protect_dir(&staging_dir).map_err(AppError::Export)?;
        // Consistent snapshot via the SQLite backup API (live DB stays
        // the source for later phases; this copy is the archive input).
        self.store.backup_to(staging_dir.join("hragents.db"))?;
        for name in [hragents_store::keyfile::KEY_FILE_NAME, "hragents.keys.json"] {
            let source = data_dir.join(name);
            if source.is_file() {
                let bytes =
                    std::fs::read(&source).map_err(|error| AppError::Export(error.to_string()))?;
                hragents_store::security::write_blob_durably(&staging_dir.join(name), &bytes)
                    .map_err(AppError::Export)?;
            }
        }
        // Pending-record BEFORE create() installs the archive (its
        // internal rename is the commit point): a crash between the
        // rename and the audit append would otherwise leave a complete
        // archive with no audit row, silently. Startup reports
        // un-cleared intents; finalize clears after the audit appends.
        let intent_key = Self::backup_intent_key(path);
        self.store.set_setting(
            &intent_key,
            &serde_json::json!({
                "path": path.display().to_string(),
                "started_at_ms": now.millis(),
            }),
            now,
        )?;
        Ok((staging_dir, self.database_key.clone()))
    }

    /// Phase C of a phased backup (briefly locked): the audit receipt.
    /// On audit failure the archive file is removed (no unaudited
    /// backup may stay behind) and the intent cleared.
    pub fn backup_finalize(&mut self, path: impl AsRef<Path>, size: u64) -> AppResult<()> {
        let path = path.as_ref();
        let intent_key = Self::backup_intent_key(path);
        if let Err(error) = self.append_audit(
            "backup.set_created",
            "system",
            &path.display().to_string(),
            serde_json::json!({
                "size_bytes": size,
                "includes": ["database", "documents", "key_vault"],
                "key_included": false,
            }),
            UtcInstant::now(),
        ) {
            let _ = std::fs::remove_file(path);
            let _ = self.store.delete_setting(&intent_key);
            return Err(error);
        }
        if let Err(error) = self.store.delete_setting(&intent_key) {
            hragents_core::logging::warn(
                "backup",
                &format!("clearing backup intent failed (startup will re-report it): {error}"),
            );
        }
        Ok(())
    }

    /// Abort a phased backup whose create phase failed cleanly: clear
    /// the pending intent (no archive was installed).
    pub fn backup_abort(&mut self, path: impl AsRef<Path>) -> AppResult<()> {
        self.require_active()?;
        self.store
            .delete_setting(&Self::backup_intent_key(path.as_ref()))?;
        Ok(())
    }

    pub fn backup_set_system(&mut self, path: impl AsRef<Path>) -> AppResult<u64> {
        let path = path.as_ref();
        let (staging_dir, db_key) = self.backup_prepare(path)?;
        let result = backup_set::create(
            path,
            &staging_dir.join("hragents.db"),
            &self.documents_dir,
            Some(&staging_dir.join(hragents_store::keyfile::KEY_FILE_NAME)),
            Some(&staging_dir.join("hragents.keys.json")),
            db_key.as_deref(),
        );
        let _ = std::fs::remove_dir_all(&staging_dir);
        let size = match result {
            Ok(size) => size,
            Err(error) => {
                let _ = self.backup_abort(path);
                return Err(error);
            }
        };
        self.backup_finalize(path, size)?;
        Ok(size)
    }

    /// Seed demo/verification fixture rate tables. They are deliberately saved
    /// **unverified** so they cannot satisfy the payroll gate; the operator must
    /// enter/confirm the source and verify each table before a real run.
    pub fn seed_demo_rate_tables(&mut self, effective_from: BusinessDate) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin, Role::PayrollPreparer])?;
        self.require_active()?;
        let tables = demo_rate_tables(effective_from, now);
        // Idempotent and overlap-safe: never stack a demo copy of a kind
        // that already has ANY table overlapping the seed range —
        // a real operator table, or an already-verified demo table whose
        // source note was rewritten at verification, both count.
        let existing = self.store.all_rate_tables()?;
        let pending: Vec<RateTable> = tables
            .into_iter()
            .filter(|table| {
                !existing.iter().any(|current| {
                    current.kind == table.kind
                        && ranges_overlap(
                            table.effective_from,
                            table.effective_to,
                            current.effective_from,
                            current.effective_to,
                        )
                })
            })
            .collect();
        // Seed through the same validations the upsert path enforces, so a
        // demo fixture can never smuggle in a table the operator path
        // would reject.
        for table in &pending {
            for entry in &table.entries {
                entry.validate()?;
            }
            if table
                .effective_to
                .is_some_and(|end| end < table.effective_from)
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_RANGE",
                    "effective_to must not be before effective_from",
                )));
            }
            validate_rate_table_shape(table)?;
        }
        let actor = self.actor()?;
        self.store.transact(|tx| {
            for table in &pending {
                tx.save_rate_table(table)?;
            }
            tx.append_audit(
                &actor,
                "rate_tables.seeded_demo",
                "system",
                "demo",
                serde_json::json!({"effective_from": effective_from.to_string(), "tables_inserted": pending.len()}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }
}

fn ranges_overlap(
    start: BusinessDate,
    end: Option<BusinessDate>,
    other_start: BusinessDate,
    other_end: Option<BusinessDate>,
) -> bool {
    let start_before_other_end = other_end.is_none_or(|other_end| start <= other_end);
    let other_start_before_end = end.is_none_or(|end| other_start <= end);
    start_before_other_end && other_start_before_end
}

fn validate_rate_table_shape(table: &RateTable) -> AppResult<()> {
    let bracket_kinds = [RateTableKind::Pph21Ter, RateTableKind::Pph21Annual];
    if bracket_kinds.contains(&table.kind) {
        let mut groups: BTreeMap<String, Vec<&RateEntry>> = BTreeMap::new();
        for entry in &table.entries {
            let occupational = table.kind == RateTableKind::Pph21Annual
                && entry.key.as_deref() == Some("occupational");
            if entry.lower_bound.is_none() {
                if occupational {
                    continue;
                }
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_BRACKET",
                    "every income-tax bracket row needs a lower bound",
                )));
            }
            groups
                .entry(entry.key.clone().unwrap_or_default())
                .or_default()
                .push(entry);
        }
        if table.kind == RateTableKind::Pph21Ter
            && groups
                .keys()
                .any(|key| !matches!(key.as_str(), "A" | "B" | "C"))
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_RATE_TER_KEY",
                "the TER table must use the A, B, and C category keys",
            )));
        }
        for (key, mut entries) in groups {
            entries.sort_by_key(|entry| entry.lower_bound.map(|value| value.sen()).unwrap_or(0));
            if entries[0].lower_bound != Some(Money::ZERO) {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_BRACKET",
                    format!("{key} brackets must start at zero"),
                )));
            }
            for pair in entries.windows(2) {
                if pair[0].upper_bound != pair[1].lower_bound {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_RATE_BRACKET",
                        format!("{key} brackets must be contiguous and non-overlapping"),
                    )));
                }
            }
            // The top bracket carries the marginal rate on the highest
            // incomes; a zero there taxes top earners at nothing. (TER
            // prices from employee_share_bp; annual from multiplier_bp
            // falling back to the share — mirror compute.)
            let effective_rate = |entry: &RateEntry| {
                if table.kind == RateTableKind::Pph21Annual {
                    entry.multiplier_bp.unwrap_or(entry.employee_share_bp)
                } else {
                    entry.employee_share_bp
                }
            };
            if entries
                .last()
                .is_some_and(|entry| effective_rate(entry) <= 0)
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_BRACKET",
                    format!("{key} top bracket needs a positive rate"),
                )));
            }
        }
    }
    // BPJS contribution tables must carry the entries payroll prices
    // from; a missing entry would otherwise price at zero silently
    // (compute now also flags it, but verification is the first gate).
    let required_bpjs_keys: &[(&str, Option<&str>)] = match table.kind {
        RateTableKind::BpjsKesehatan => &[("bpjs_kesehatan", None)],
        RateTableKind::BpjsKetenagakerjaanJht => &[("bpjs_ketenagakerjaan_jht", Some("normal"))],
        RateTableKind::BpjsKetenagakerjaanJp => &[("bpjs_ketenagakerjaan_jp", None)],
        RateTableKind::BpjsJkm => &[("bpjs_jkm", None)],
        // JKK is keyed by the five statutory risk classes; every class an
        // employee can carry (1–5) needs a row or their premium prices at 0.
        RateTableKind::BpjsJkk => &[
            ("bpjs_jkk", Some("class_1")),
            ("bpjs_jkk", Some("class_2")),
            ("bpjs_jkk", Some("class_3")),
            ("bpjs_jkk", Some("class_4")),
            ("bpjs_jkk", Some("class_5")),
        ],
        _ => &[],
    };
    if table.kind == RateTableKind::BpjsJkk
        && table.entries.iter().any(|entry| {
            !matches!(
                entry.key.as_deref(),
                Some("class_1" | "class_2" | "class_3" | "class_4" | "class_5")
            )
        })
    {
        return Err(AppError::Domain(DomainError::validation(
            "E_RATE_JKK_KEY",
            "the bpjs_jkk table must use class_1 through class_5 keys",
        )));
    }
    if matches!(table.kind, RateTableKind::BpjsJkk | RateTableKind::BpjsJkm)
        && table
            .entries
            .iter()
            .any(|entry| entry.employer_share_bp <= 0)
    {
        return Err(AppError::Domain(DomainError::validation(
            "E_RATE_SHARE",
            "bpjs_jkk/bpjs_jkm employer shares must be positive; a zero share prices the premium at zero",
        )));
    }
    // Employee-share BPJS tables price from BOTH shares; a (0, 0) entry
    // would verify cleanly and then contribute nothing per employee.
    if matches!(
        table.kind,
        RateTableKind::BpjsKesehatan
            | RateTableKind::BpjsKetenagakerjaanJht
            | RateTableKind::BpjsKetenagakerjaanJp
    ) && table
        .entries
        .iter()
        .any(|entry| entry.employee_share_bp + entry.employer_share_bp <= 0)
    {
        return Err(AppError::Domain(DomainError::validation(
            "E_RATE_SHARE",
            "bpjs kesehatan/jht/jp entries need a positive employee or employer share; zero shares price contributions at zero",
        )));
    }
    if table.kind == RateTableKind::Pph21Ptkp {
        for key in ["personal", "dependent"] {
            let present = table
                .entry(Some(key))
                .and_then(|entry| entry.flat_amount)
                .is_some();
            if !present {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_ENTRY_MISSING",
                    format!("the pph21_ptkp table is missing its '{key}' amount row"),
                )));
            }
        }
        if table
            .entries
            .iter()
            .any(|entry| !matches!(entry.key.as_deref(), Some("personal" | "dependent")))
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_RATE_PTKP_KEY",
                "the pph21_ptkp table must use only the 'personal' and 'dependent' keys",
            )));
        }
    }
    if table.kind == RateTableKind::Pph21Annual {
        let occupational = table.entry(Some("occupational"));
        let complete = occupational
            .is_some_and(|entry| entry.multiplier_bp.is_some() && entry.flat_amount.is_some());
        if !complete {
            return Err(AppError::Domain(DomainError::validation(
                "E_RATE_OCCUPATIONAL",
                "the pph21_annual table needs an 'occupational' row with both a multiplier and a cap amount",
            )));
        }
    }
    for (label, key) in required_bpjs_keys {
        let present = match key {
            Some(key) => table.entry(Some(key)).is_some(),
            None => table.entry(None).is_some(),
        };
        if !present {
            return Err(AppError::Domain(DomainError::validation(
                "E_RATE_ENTRY_MISSING",
                format!(
                    "{label} table is missing its required entry{}",
                    key.map(|k| format!(" ('{k}')")).unwrap_or_default()
                ),
            )));
        }
    }
    if table.kind == RateTableKind::OvertimePremium {
        let hours = table
            .entry(Some("hours_per_month"))
            .and_then(|entry| entry.hours_per_month);
        match hours {
            Some(hours) if (1..=744).contains(&hours) => {}
            _ => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_OVERTIME_HOURS",
                    "the overtime_premium table needs hours_per_month between 1 and 744",
                )));
            }
        }
        for tier in ["first_tier", "rest_tier"] {
            let multiplier = table
                .entry(Some(tier))
                .and_then(|entry| entry.multiplier_bp);
            match multiplier {
                Some(value) if (0..=100_000).contains(&value) => {}
                _ => {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_RATE_OVERTIME_TIER",
                        format!(
                            "the overtime_premium table needs a {tier} multiplier between 0 and 100000 bp"
                        ),
                    )));
                }
            }
        }
    }
    if matches!(
        table.kind,
        RateTableKind::ThrFormula | RateTableKind::SeveranceFormula
    ) {
        let mut keys = std::collections::BTreeSet::new();
        for entry in &table.entries {
            if entry.key.is_none() || entry.multiplier_bp.is_none() {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_FORMULA",
                    "each service-band row needs a key and a multiplier",
                )));
            }
            if !keys.insert(entry.key.as_deref().unwrap_or_default()) {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RATE_DUPLICATE_KEY",
                    "service-band keys must be unique",
                )));
            }
        }
    }
    Ok(())
}

fn default_rubric() -> Rubric {
    Rubric {
        id: "default-v1".into(),
        name: "General".into(),
        dimensions: vec![hragents_core::hiring::Dimension {
            key: "general".into(),
            label: "General".into(),
            weight_bp: 10_000,
        }],
        merit_floor_bp: 6_000,
        sigma_limit_bp: 500,
    }
}

/// Quote-aware CSV line split on an explicit delimiter (Indonesian
/// Excel/timeclock exports are semicolon-delimited).
pub(crate) fn parse_csv_line_delim(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if quoted {
            if character == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    quoted = false;
                }
            } else {
                current.push(character);
            }
        } else if character == '"' {
            quoted = true;
        } else if character == delimiter {
            fields.push(current.trim().to_owned());
            current.clear();
        } else {
            current.push(character);
        }
    }
    fields.push(current.trim().to_owned());
    fields
}

/// Sniff the delimiter from a header line: whichever of `,` / `;`
/// appears more often outside quotes wins (comma is the default).
pub(crate) fn detect_csv_delimiter(header: &str) -> char {
    let (mut commas, mut semicolons, mut quoted) = (0usize, 0usize, false);
    for character in header.chars() {
        match character {
            '"' => quoted = !quoted,
            ',' if !quoted => commas += 1,
            ';' if !quoted => semicolons += 1,
            _ => {}
        }
    }
    if semicolons > commas { ';' } else { ',' }
}

/// Import-date parser: ISO `YYYY-MM-DD` first, then the day-first
/// forms Indonesian timeclock/bank exports use (`DD/MM/YYYY`,
/// `DD-MM-YYYY`). Anything else is rejected, never guessed.
pub(crate) fn parse_import_date(value: &str) -> Option<BusinessDate> {
    let value = value.trim();
    if let Ok(date) = BusinessDate::parse(value) {
        return Some(date);
    }
    let parts: Vec<&str> = value.split(['/', '-']).collect();
    if parts.len() != 3 {
        return None;
    }
    let numbers: Vec<i64> = parts
        .iter()
        .map(|part| part.trim().parse::<i64>().ok())
        .collect::<Option<Vec<i64>>>()?;
    let [first, second, third] = numbers.as_slice() else {
        return None;
    };
    let (year, month, day) = if parts[0].trim().len() == 4 {
        (*first, *second, *third)
    } else {
        (*third, *second, *first)
    };
    BusinessDate::parse(&format!("{year:04}-{month:02}-{day:02}")).ok()
}

fn default_onboarding_steps(template: &str) -> Vec<OnboardingStep> {
    match template {
        "Remote" => vec![
            OnboardingStep::new("contract", "Sign employment contract", "documents"),
            OnboardingStep::new("identity", "Collect KTP and NPWP", "documents"),
            OnboardingStep::new("laptop", "Ship laptop and equipment", "assets"),
            OnboardingStep::new("accounts", "Create accounts and access", "access"),
            OnboardingStep::new("buddy", "Assign onboarding buddy", "people"),
        ],
        _ => vec![
            OnboardingStep::new("contract", "Sign employment contract", "documents"),
            OnboardingStep::new(
                "identity",
                "Collect KTP, NPWP, and BPJS details",
                "documents",
            ),
            OnboardingStep::new("payroll", "Complete payroll and bank profile", "payroll"),
            OnboardingStep::new("laptop", "Issue laptop and equipment", "assets"),
            OnboardingStep::new("accounts", "Create accounts and access", "access"),
            OnboardingStep::new("intro", "Schedule first-week intro", "people"),
        ],
    }
}

fn demo_rate_tables(effective_from: BusinessDate, _now: UtcInstant) -> Vec<RateTable> {
    let mut tables = Vec::new();
    let mut table = |kind, entries| {
        let table = RateTable {
            id: RateTableId::new(),
            kind,
            effective_from,
            effective_to: None,
            verified: false,
            verified_by: None,
            verified_at: None,
            source_note: Some(
                "demo fixture — verify against the current regulation before production use".into(),
            ),
            entries,
        };
        tables.push(table);
    };

    table(
        RateTableKind::BpjsKesehatan,
        vec![RateEntry::shares(None, 100, 400)],
    );
    table(
        RateTableKind::BpjsKetenagakerjaanJht,
        vec![RateEntry::shares(Some("normal"), 200, 370)],
    );
    table(
        RateTableKind::BpjsKetenagakerjaanJp,
        vec![RateEntry::shares(None, 100, 200)],
    );
    table(
        RateTableKind::BpjsJkk,
        vec![
            RateEntry::shares(Some("class_1"), 0, 24),
            RateEntry::shares(Some("class_2"), 0, 54),
            RateEntry::shares(Some("class_3"), 0, 89),
            RateEntry::shares(Some("class_4"), 0, 127),
            RateEntry::shares(Some("class_5"), 0, 174),
        ],
    );
    table(RateTableKind::BpjsJkm, vec![RateEntry::shares(None, 0, 30)]);
    table(
        RateTableKind::Pph21Ptkp,
        vec![
            RateEntry::flat(Some("personal"), Money::from_rupiah(54_000_000).unwrap()),
            RateEntry::flat(Some("dependent"), Money::from_rupiah(4_500_000).unwrap()),
        ],
    );
    // The official TER lookup is keyed A/B/C. The rates below are demo shapes,
    // not statutory values; the operator must verify the real table.
    let mut ter_entries = Vec::new();
    for (category, rate_1, rate_2, rate_3) in [
        ("A", 50_i64, 100_i64, 150_i64),
        ("B", 75, 125, 175),
        ("C", 100, 150, 200),
    ] {
        for (lower, upper, rate) in [
            (0_i64, 6_500_000_i64, rate_1),
            (6_500_000, 10_000_000, rate_2),
            (10_000_000, 1_000_000_000, rate_3),
        ] {
            ter_entries.push(RateEntry {
                key: Some(category.into()),
                employee_share_bp: rate,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: None,
                lower_bound: Some(Money::from_rupiah(lower).unwrap()),
                upper_bound: Some(Money::from_rupiah(upper).unwrap()),
                hours_per_month: None,
                note: None,
            });
        }
    }
    table(RateTableKind::Pph21Ter, ter_entries);
    table(
        RateTableKind::OvertimePremium,
        vec![
            RateEntry {
                key: Some("hours_per_month".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: None,
                lower_bound: None,
                upper_bound: None,
                hours_per_month: Some(173),
                note: None,
            },
            RateEntry {
                key: Some("first_tier".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: Some(15_000),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
            RateEntry {
                key: Some("rest_tier".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: Some(20_000),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
        ],
    );
    table(
        RateTableKind::ThrFormula,
        vec![
            RateEntry {
                key: Some("under_1y".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: Some(10_000),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
            RateEntry {
                key: Some("1y".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: Some(20_000),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
            RateEntry {
                key: Some("2y".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: Some(30_000),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
            RateEntry {
                key: Some("8y_plus".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: None,
                multiplier_bp: Some(90_000),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
        ],
    );
    let mut annual_entries = vec![RateEntry {
        key: Some("occupational".into()),
        employee_share_bp: 0,
        employer_share_bp: 0,
        wage_cap: None,
        flat_amount: Some(Money::from_rupiah(6_000_000).unwrap()),
        multiplier_bp: Some(500),
        lower_bound: None,
        upper_bound: None,
        hours_per_month: None,
        note: None,
    }];
    for (lower, upper, rate) in [
        (0_i64, Some(60_000_000_i64), 500_i64),
        (60_000_000, Some(250_000_000), 1_500),
        (250_000_000, Some(500_000_000), 2_500),
        (500_000_000, Some(5_000_000_000), 3_000),
        (5_000_000_000, None, 3_500),
    ] {
        annual_entries.push(RateEntry {
            key: Some("bracket".into()),
            employee_share_bp: 0,
            employer_share_bp: 0,
            wage_cap: None,
            flat_amount: None,
            multiplier_bp: Some(rate),
            lower_bound: Some(Money::from_rupiah(lower).unwrap()),
            upper_bound: upper.map(|value| Money::from_rupiah(value).unwrap()),
            hours_per_month: None,
            note: None,
        });
    }
    table(RateTableKind::Pph21Annual, annual_entries);
    let mut severance_entries = Vec::new();
    for (index, key) in ["0y", "1y", "2y", "3y", "4y", "5y", "6y", "7y"]
        .into_iter()
        .enumerate()
    {
        severance_entries.push(RateEntry {
            key: Some(key.into()),
            employee_share_bp: 0,
            employer_share_bp: 0,
            wage_cap: None,
            flat_amount: None,
            multiplier_bp: Some((index as i64 + 1) * 10_000),
            lower_bound: None,
            upper_bound: None,
            hours_per_month: None,
            note: None,
        });
    }
    severance_entries.push(RateEntry {
        key: Some("8y_plus".into()),
        employee_share_bp: 0,
        employer_share_bp: 0,
        wage_cap: None,
        flat_amount: None,
        multiplier_bp: Some(90_000),
        lower_bound: None,
        upper_bound: None,
        hours_per_month: None,
        note: None,
    });
    table(RateTableKind::SeveranceFormula, severance_entries);
    table(
        RateTableKind::MinimumWage,
        vec![RateEntry::flat(
            None,
            Money::from_rupiah(5_396_761).unwrap(),
        )],
    );
    tables
}

#[cfg(test)]
mod tests {
    use super::*;
    use hragents_core::hiring::Dimension;

    fn service() -> AppService {
        let mut service = AppService::open_in_memory().unwrap();
        service
            .setup_first_run(SetupInput {
                company_name: "Nusantara Labs".into(),
                operator_name: "Rina".into(),
                username: "rina".into(),
                password: "correct horse battery staple".into(),
            })
            .unwrap();
        service
    }

    fn confirm_zero(preview: &PayrollPreview) -> Vec<PayrollDecision> {
        preview
            .lines
            .iter()
            .map(|line| PayrollDecision {
                employee_id: line.input.employee_id,
                deduct_missing_checkin_x2: 0,
                approved_overtime_minutes: 0,
                note: String::new(),
                ..PayrollDecision::default()
            })
            .collect()
    }

    fn record_fixture_reviews(service: &mut AppService) {
        service.reauth("correct horse battery staple").unwrap();
        for table in service.rate_tables().unwrap() {
            service
                .record_statutory_review(RecordStatutoryReviewInput {
                    subject_kind: ReviewSubjectKind::RateTable,
                    subject_id: table.id.to_string(),
                    scope: ReviewScope::RateTable,
                    reviewer_name: "Test fixture — not a real attestation".into(),
                    reviewer_firm: Some("HRAgents test suite".into()),
                    reviewer_reference: "FIXTURE-STATUTORY".into(),
                    reviewed_on: BusinessDate::today(),
                    note: Some("Automated test fixture; never a production approval.".into()),
                })
                .unwrap();
        }
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::Policy,
                subject_id: "thr_pph21".into(),
                scope: ReviewScope::ThrPolicy,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-THR-POLICY".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
    }

    fn verify_all_rates(service: &mut AppService) {
        for table in service.rate_tables().unwrap() {
            service
                .verify_rate_table(table.id, "test source: statutory regulation fixture")
                .unwrap();
        }
        record_fixture_reviews(service);
    }

    fn review_final_run(service: &mut AppService, run_id: PayrollRunId) {
        service.reauth("correct horse battery staple").unwrap();
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::PayrollRun,
                subject_id: run_id.to_string(),
                scope: ReviewScope::FinalSettlement,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-FINAL-SETTLEMENT".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
    }

    fn payroll_fixture() -> (AppService, Employee) {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: 10_000_000 * 100,
                fixed_allowances: 2_000_000 * 100,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        (service, employee)
    }

    fn mark_exited(service: &mut AppService, employee: &Employee, end_date: BusinessDate) {
        // Test-only shortcut through the store: production exits go through
        // the gated offboarding flow, and update_employee refuses them.
        let mut stored = service.store.employee(employee.id).unwrap();
        stored.status = hragents_core::people::EmploymentStatus::Exited;
        stored.end_date = Some(end_date);
        // save_employee advances the row only when the version moves.
        stored.version += 1;
        service.store.save_employee(&stored).unwrap();
    }

    fn due_employee_policy(service: &mut AppService) {
        service.seed_retention_policies().unwrap();
        let mut policy = service
            .list_retention_policies()
            .unwrap()
            .into_iter()
            .find(|policy| policy.record_type == "employee_contact")
            .unwrap();
        policy.retention_months = 0;
        service.store_mut().save_retention_policy(&policy).unwrap();
    }

    fn employee_input() -> CreateEmployeeInput {
        CreateEmployeeInput {
            employee_no: "E-001".into(),
            full_name: "Ayu Lestari".into(),
            job_title: "Engineer".into(),
            org_unit: "Product".into(),
            hire_date: BusinessDate::parse("2025-02-01").unwrap(),
            email: Some("ayu@example.com".into()),
            phone: None,
            ptkp_status: Some("TK/1".into()),
            dependents: 1,
            jkk_risk_class: Some(1),
            bank_name: Some("BCA".into()),
            bank_account: Some("1234567890".into()),
        }
    }

    #[test]
    fn first_run_login_and_lock() {
        let mut service = service();
        assert!(!service.setup_required().unwrap());
        let session = service.current_session().unwrap();
        assert_eq!(session.display_name, "Rina");
        service.lock().unwrap();
        assert!(service.current_session().is_ok());
        assert!(service.create_employee(employee_input()).is_err());
        // A fresh login replaces the locked session.
        service
            .login("rina", "correct horse battery staple")
            .unwrap();
        service.create_employee(employee_input()).unwrap();
        assert_eq!(service.audit_verify().unwrap().entries, 4);
    }

    #[test]
    fn employee_and_onboarding_vertical_slice() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let plan = service.start_onboarding(employee.id, None).unwrap();
        assert_eq!(plan.steps.len(), 6);
        let plan = service
            .complete_onboarding_step(employee.id, "contract")
            .unwrap();
        assert_eq!(plan.progress().0, 1);
        let verification = service.audit_verify().unwrap();
        assert!(verification.entries >= 5);
        assert!(
            service
                .audit_recent(10)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "onboarding.step_completed")
        );
    }

    #[test]
    fn candidate_import_evaluate_and_gated_rejection() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Budi Santoso".into(),
                email: Some("budi@example.com".into()),
                phone: None,
                source: "LinkedIn".into(),
                headline: Some("Backend engineer".into()),
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        let run = RunScores {
            dimension_scores: BTreeMap::from([("skills".into(), 8_500), ("impact".into(), 7_500)]),
        };
        let view = service
            .evaluate_candidate(EvaluateInput {
                application_id: application.id,
                rubric,
                runs: vec![run],
                evidence: vec![],
            })
            .unwrap();
        assert_eq!(view.evaluation.overall_bp, 8_100);
        assert!(matches!(view.policy, PolicyOutcome::GatedRejection { .. }));
        assert!(service.reject_candidate(application.id, "short").is_err());
        assert!(matches!(
            service.reject_candidate(application.id, "lacks the required on-call experience"),
            Err(AppError::Domain(DomainError::Conflict { .. }))
        ));
        let approval = service
            .request_rejection_override(application.id, "lacks the required on-call experience")
            .unwrap()
            .expect("above-floor rejection needs an approval");
        service
            .decide_approval(
                &approval.id,
                true,
                "reviewed the evidence with the hiring manager",
            )
            .unwrap();
        // Re-auth is fresh from setup/login in this fixture.
        service
            .reject_candidate(application.id, "lacks the required on-call experience")
            .unwrap();
        assert!(
            service
                .audit_recent(10)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "candidate.rejected")
        );
        let _ = candidate;
    }

    #[test]
    fn requester_cannot_self_approve_when_second_operator_exists() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (_candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Budi Santoso".into(),
                email: Some("budi@example.com".into()),
                phone: None,
                source: "LinkedIn".into(),
                headline: Some("Backend engineer".into()),
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        let run = RunScores {
            dimension_scores: BTreeMap::from([("skills".into(), 8_500), ("impact".into(), 7_500)]),
        };
        service
            .evaluate_candidate(EvaluateInput {
                application_id: application.id,
                rubric,
                runs: vec![run],
                evidence: vec![],
            })
            .unwrap();
        let approval = service
            .request_rejection_override(application.id, "lacks the required on-call experience")
            .unwrap()
            .expect("above-floor rejection needs an approval");
        // With a second active operator, the requester cannot self-approve.
        let second = service
            .create_operator(
                "Second Operator",
                "second",
                "another correct horse",
                Role::HrOperator,
            )
            .unwrap();
        let refused = service.decide_approval(&approval.id, true, "self approval attempt");
        assert!(
            matches!(
                refused,
                Err(AppError::Domain(DomainError::Conflict { code, .. })) if code == "E_SELF_APPROVAL"
            ),
            "expected E_SELF_APPROVAL, got {refused:?}"
        );
        // Back to a single active operator: flagged self-sign-off proceeds.
        service
            .set_operator_active(second.id.parse().unwrap(), false)
            .unwrap();
        service
            .decide_approval(&approval.id, true, "single operator sign-off")
            .unwrap();
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "approval.approved"
                    && entry.payload["self_sign_off_single_operator"] == true),
            "single-operator self-sign-off must be flagged in the audit payload"
        );
    }

    #[test]
    fn extraction_from_text_scores_with_evidence_and_audit() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (_candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Sari Wulandari".into(),
                email: Some("sari@example.com".into()),
                phone: None,
                source: "Referral".into(),
                headline: Some("Platform engineer".into()),
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Technical skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact and ownership".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        let view = service
            .evaluate_from_text(
                application.id,
                "Built a Rust ingestion pipeline handling 2M events per day.                  Reduced p99 latency from 900ms to 180ms and led the migration.",
                rubric,
            )
            .unwrap();
        assert!(view.evaluation.overall_bp > 5_000);
        // Offline extractor is deterministic: exactly one honest run.
        assert_eq!(view.evaluation.runs, 1);
        assert_eq!(view.evaluation.sigma_bp, 0);
        assert!(!view.evaluation.evidence.is_empty());
        let actions: Vec<String> = service
            .audit_recent(20)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"candidate.extracted".to_owned()));
        assert!(actions.contains(&"candidate.evaluated".to_owned()));
    }

    #[test]
    fn leave_balance_and_decision() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let leave_type = service.create_leave_type("Annual leave", 12).unwrap();
        service
            .set_leave_entitlement(employee.id, leave_type.id, 2026, 12)
            .unwrap();
        let view = service
            .record_leave(RecordLeaveInput {
                employee_id: employee.id,
                leave_type_id: leave_type.id,
                start_date: BusinessDate::parse("2026-11-09").unwrap(),
                end_date: BusinessDate::parse("2026-11-10").unwrap(),
                days_x2: 4,
                reason: "family event".into(),
                half_day_start: false,
                half_day_end: false,
            })
            .unwrap();
        assert_eq!(view.balance.available_x2(), 20);
        assert!(
            service
                .list_approvals(true)
                .unwrap()
                .iter()
                .any(|approval| approval.subject_id == view.request.id.to_string()),
            "recording leave must open a Today approval"
        );
        let decided = service.decide_leave(view.request.id, true, "").unwrap();
        assert_eq!(decided.balance.used_x2, 4);
        assert_eq!(decided.balance.pending_x2, 0);
        let calendar = service.leave_calendar(2026, 11).unwrap();
        let day = calendar
            .days
            .iter()
            .find(|day| day.date == BusinessDate::parse("2026-11-09").unwrap())
            .unwrap();
        assert_eq!(day.approved.len(), 1);
        assert_eq!(day.approved[0].employee_name, employee.full_name);
        assert_eq!(calendar.approved_days_x2, 4);
        assert!(
            service
                .list_approvals(true)
                .unwrap()
                .iter()
                .all(|approval| approval.subject_id != view.request.id.to_string()),
            "deciding leave must close its Today approval"
        );
        assert_eq!(
            service
                .leave_workdays(
                    BusinessDate::parse("2026-11-13").unwrap(),
                    BusinessDate::parse("2026-11-16").unwrap(),
                    false,
                    false,
                )
                .unwrap(),
            4,
            "Friday through Monday is two working days, not four"
        );
        assert_eq!(
            service
                .record_leave(RecordLeaveInput {
                    employee_id: employee.id,
                    leave_type_id: leave_type.id,
                    start_date: BusinessDate::parse("2026-11-09").unwrap(),
                    end_date: BusinessDate::parse("2026-11-10").unwrap(),
                    days_x2: 4,
                    reason: "overlapping request".into(),
                    half_day_start: false,
                    half_day_end: false,
                })
                .unwrap_err()
                .code(),
            "E_LEAVE_OVERLAP"
        );
    }

    #[test]
    fn notifications_dedupe_and_remember_read_state() {
        use hragents_core::approvals::{ApprovalKind, ApprovalRequest};
        let mut service = service();
        let mut approval = ApprovalRequest::new(
            ApprovalKind::Document,
            "Verify KTP",
            "stale",
            "document",
            "d1",
            UtcInstant::now(),
        );
        approval.due_on = Some(BusinessDate::parse("2026-10-01").unwrap());
        service.create_approval(approval).unwrap();
        // Sync is scheduler-owned now (reads never write); simulate its tick.
        service.sync_notifications().unwrap();
        let first = service.notifications(false).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].code, "approval_overdue");
        assert_eq!(
            first[0].params.get("title").map(String::as_str),
            Some("Verify KTP")
        );
        let again = service.notifications(false).unwrap();
        assert_eq!(again.len(), 1, "a reminder is persisted once");
        assert!(service.unread_notifications().unwrap() >= 1);
        assert!(service.mark_notification_read(&first[0].id).unwrap());
        assert!(service.notifications(false).unwrap()[0].read_at.is_some());
        assert!(service.dismiss_notification(&first[0].id).unwrap());
        assert!(service.notifications(false).unwrap().is_empty());
    }

    #[test]
    fn rate_table_rejects_overlapping_effective_ranges() {
        let mut service = service();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let existing = service
            .rate_tables()
            .unwrap()
            .into_iter()
            .find(|table| table.kind == RateTableKind::BpjsJkm)
            .unwrap();
        let mut overlapping = existing.clone();
        overlapping.id = RateTableId::new();
        overlapping.effective_from = BusinessDate::parse("2026-06-01").unwrap();
        let error = service.upsert_rate_table(overlapping).unwrap_err();
        assert_eq!(error.code(), "E_RATE_TABLE_OVERLAP");
    }

    #[test]
    fn recovery_enrollment_creates_and_signs_in_a_new_operator() {
        let mut service = service();
        service
            .enroll_operator_after_recovery(
                "dimas",
                "Dimas Pratama",
                "another correct horse battery",
            )
            .unwrap();
        assert_eq!(
            service.session_username(),
            Some("dimas"),
            "the new operator is signed in"
        );
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "operator.enrolled_recovery")
        );
    }

    #[test]
    fn retention_purge_executes_due_candidates_after_reauth() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, _application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Old Candidate".into(),
                email: Some("old@example.com".into()),
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let old_ms = UtcInstant::now()
            .plus_seconds(-3 * 365 * 24 * 60 * 60)
            .millis();
        service
            .store_mut()
            .execute_batch(&format!(
                "UPDATE candidates SET created_at = {old_ms} WHERE id = '{}'",
                candidate.id
            ))
            .unwrap();
        service.seed_retention_policies().unwrap();
        let due = service.retention_sweep(BusinessDate::today()).unwrap();
        assert!(
            due.iter()
                .any(|item| item.subject_id == candidate.id.to_string() && !item.blocked_by_hold)
        );
        service.reauth("correct horse battery staple").unwrap();
        let purged = service.purge_retention_due(BusinessDate::today()).unwrap();
        assert!(purged.iter().any(|name| name == "Old Candidate"));
        assert!(service.candidate(candidate.id).is_err());
        assert!(
            service
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "retention.purged")
        );
    }

    #[test]
    fn bulk_retention_purge_refuses_self_approval_with_second_operator() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, _application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Old Candidate".into(),
                email: Some("old@example.com".into()),
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let old_ms = UtcInstant::now()
            .plus_seconds(-3 * 365 * 24 * 60 * 60)
            .millis();
        service
            .store_mut()
            .execute_batch(&format!(
                "UPDATE candidates SET created_at = {old_ms} WHERE id = '{}'",
                candidate.id
            ))
            .unwrap();
        service.seed_retention_policies().unwrap();
        service
            .create_operator(
                "Second Operator",
                "second",
                "second password phrase",
                Role::HrOperator,
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        let error = service
            .purge_retention_due(BusinessDate::today())
            .unwrap_err();
        assert_eq!(error.code(), "E_SELF_APPROVAL", "{error}");
        assert!(service.candidate(candidate.id).is_ok());
    }

    #[test]
    fn security_settings_require_reauth_validate_ranges_and_audit() {
        let mut service = service();
        // Vault-verified login deliberately carries no fresh reauth
        // (the desktop shell's login path): setters must refuse.
        service.logout().unwrap();
        service.login_verified("rina").unwrap();
        assert_eq!(
            service.set_idle_lock_minutes(30).unwrap_err().code(),
            "E_REAUTH_REQUIRED"
        );
        assert_eq!(
            service.set_ask_retention_days(90).unwrap_err().code(),
            "E_REAUTH_REQUIRED"
        );
        assert_eq!(
            service.set_workweek_mask(31).unwrap_err().code(),
            "E_REAUTH_REQUIRED"
        );
        service.reauth("correct horse battery staple").unwrap();
        // Range validation (after reauth, before any write).
        assert_eq!(
            service.set_idle_lock_minutes(0).unwrap_err().code(),
            "E_IDLE_LOCK"
        );
        assert_eq!(
            service.set_idle_lock_minutes(121).unwrap_err().code(),
            "E_IDLE_LOCK"
        );
        assert_eq!(
            service.set_ask_retention_days(0).unwrap_err().code(),
            "E_RETENTION_DAYS"
        );
        assert_eq!(
            service.set_ask_retention_days(3_651).unwrap_err().code(),
            "E_RETENTION_DAYS"
        );
        assert_eq!(
            service.set_workweek_mask(0).unwrap_err().code(),
            "E_WORKWEEK_MASK"
        );
        assert_eq!(
            service.set_workweek_mask(128).unwrap_err().code(),
            "E_WORKWEEK_MASK"
        );
        // Success writes the setting and its audit receipt together.
        service.set_idle_lock_minutes(45).unwrap();
        service.set_ask_retention_days(180).unwrap();
        service.set_workweek_mask(62).unwrap();
        assert_eq!(
            service
                .store()
                .setting("security.idle_lock_minutes")
                .unwrap(),
            Some(serde_json::json!(45))
        );
        assert_eq!(
            service.store().setting("ask.retention_days").unwrap(),
            Some(serde_json::json!(180))
        );
        assert_eq!(
            service.store().setting("payroll.workweek_mask").unwrap(),
            Some(serde_json::json!(62))
        );
        let actions: Vec<String> = service
            .audit_recent(50)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        for expected in [
            "security.idle_lock_changed",
            "ask.retention_changed",
            "payroll.workweek_changed",
        ] {
            assert!(actions.contains(&expected.to_owned()), "{actions:?}");
        }
    }

    #[test]
    fn operator_ceiling_and_self_disable_guards() {
        let mut service = service();
        service.reauth("correct horse battery staple").unwrap();
        let second = service
            .create_operator(
                "Second Operator",
                "second",
                "second password phrase",
                Role::HrOperator,
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service
            .create_operator(
                "Third Operator",
                "third",
                "third password phrase",
                Role::HrOperator,
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        // Fourth active operator exceeds the installation ceiling.
        assert_eq!(
            service
                .create_operator(
                    "Fourth Operator",
                    "fourth",
                    "fourth password phrase",
                    Role::HrOperator,
                )
                .unwrap_err()
                .code(),
            "E_OPERATOR_LIMIT"
        );
        // Disabling yourself is refused outright.
        let me = service
            .store()
            .list_operators()
            .unwrap()
            .into_iter()
            .find(|operator| operator.username == "rina")
            .unwrap();
        assert_eq!(
            service
                .set_operator_active(me.id, false)
                .unwrap_err()
                .code(),
            "E_SELF_DISABLE"
        );
        // Disabling another operator frees a seat; re-enabling respects
        // the ceiling again.
        let second_id: OperatorId = second.id.parse().unwrap();
        service.set_operator_active(second_id, false).unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service
            .create_operator(
                "Fourth Operator",
                "fourth",
                "fourth password phrase",
                Role::HrOperator,
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        assert_eq!(
            service
                .set_operator_active(second_id, true)
                .unwrap_err()
                .code(),
            "E_OPERATOR_LIMIT"
        );
    }

    #[test]
    fn operator_add_and_disable_keep_a_named_last_operator() {
        let mut service = service();
        let budi = service
            .create_operator("Budi", "budi", "another correct horse", Role::HrOperator)
            .unwrap();
        assert_eq!(service.list_operators().unwrap().len(), 2);
        let disabled = service
            .set_operator_active(budi.id.parse().unwrap(), false)
            .unwrap();
        assert!(!disabled.active);
        let me = service.current_session().unwrap();
        let me_id: hragents_core::ids::OperatorId = me.operator_id.parse().unwrap();
        assert!(service.set_operator_active(me_id, false).is_err());
    }

    #[test]
    fn employee_update_bumps_version_and_rejects_stale_writes() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let updated = service
            .update_employee(
                employee.id,
                UpdateEmployeeInput {
                    version: employee.version,
                    employee_no: employee.employee_no.clone(),
                    full_name: "Ayu Lestari Putri".into(),
                    preferred_name: Some("Ayu".into()),
                    email: Some("ayu.putri@example.com".into()),
                    phone: Some("+62 812 0000 0000".into()),
                    job_title: "Senior Engineer".into(),
                    org_unit: "Product".into(),
                    manager_id: None,
                    shift_id: None,
                    status: "active".into(),
                    hire_date: employee.hire_date,
                    end_date: None,
                    birth_date: None,
                    ptkp_status: Some("TK/1".into()),
                    dependents: 1,
                    jkk_risk_class: Some(2),
                    npwp: Some("01.234.567.8-901.000".into()),
                    bank_name: Some("BCA".into()),
                    bank_account: Some("1234567890".into()),
                    bpjs_kesehatan_no: Some("0001234567890".into()),
                    bpjs_ketenagakerjaan_no: Some("0009876543210".into()),
                },
            )
            .unwrap();
        assert_eq!(updated.full_name, "Ayu Lestari Putri");
        assert_eq!(updated.version, employee.version + 1);
        assert!(
            service
                .update_employee(
                    employee.id,
                    UpdateEmployeeInput {
                        version: employee.version,
                        employee_no: employee.employee_no,
                        full_name: "Stale".into(),
                        preferred_name: None,
                        email: None,
                        phone: None,
                        job_title: employee.job_title,
                        org_unit: employee.org_unit,
                        manager_id: None,
                        shift_id: None,
                        status: "active".into(),
                        hire_date: employee.hire_date,
                        end_date: None,
                        birth_date: None,
                        ptkp_status: None,
                        dependents: 0,
                        jkk_risk_class: None,
                        npwp: None,
                        bank_name: None,
                        bank_account: None,
                        bpjs_kesehatan_no: None,
                        bpjs_ketenagakerjaan_no: None,
                    },
                )
                .is_err()
        );
    }

    #[test]
    fn employee_edit_cannot_mark_exited_bypassing_offboarding() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let refused = service.update_employee(
            employee.id,
            UpdateEmployeeInput {
                version: employee.version,
                employee_no: employee.employee_no.clone(),
                full_name: employee.full_name.clone(),
                preferred_name: employee.preferred_name.clone(),
                email: employee.email.clone(),
                phone: employee.phone.clone(),
                job_title: employee.job_title.clone(),
                org_unit: employee.org_unit.clone(),
                manager_id: None,
                shift_id: None,
                status: "exited".into(),
                hire_date: employee.hire_date,
                end_date: Some(BusinessDate::parse("2026-12-01").unwrap()),
                birth_date: employee.birth_date,
                ptkp_status: employee.ptkp_status.clone(),
                dependents: employee.dependents,
                jkk_risk_class: employee.jkk_risk_class,
                npwp: employee.npwp.clone(),
                bank_name: employee.bank_name.clone(),
                bank_account: employee.bank_account.clone(),
                bpjs_kesehatan_no: employee.bpjs_kesehatan_no.clone(),
                bpjs_ketenagakerjaan_no: employee.bpjs_ketenagakerjaan_no.clone(),
            },
        );
        assert!(
            matches!(
                refused,
                Err(AppError::Domain(DomainError::Conflict { code, .. })) if code == "E_EXIT_VIA_OFFBOARDING"
            ),
            "expected E_EXIT_VIA_OFFBOARDING, got {refused:?}"
        );
        // The record is untouched.
        let stored = service.store.employee(employee.id).unwrap();
        assert_ne!(
            stored.status,
            hragents_core::people::EmploymentStatus::Exited
        );
    }

    #[test]
    fn company_payroll_uses_effective_compensation_and_fails_closed() {
        let mut service = service();
        let ayu = service.create_employee(employee_input()).unwrap();
        let mut second = employee_input();
        second.employee_no = "E-002".into();
        second.full_name = "Budi Santoso".into();
        second.email = Some("budi@example.com".into());
        let budi = service.create_employee(second).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let ayu_id = ayu.id;
        // Preview succeeds and lists both employees as incomplete
        // (never guesses a salary); compute refuses until complete.
        let incomplete_preview = service.payroll_preview(period).unwrap();
        assert_eq!(incomplete_preview.incomplete.len(), 2);
        assert!(
            incomplete_preview
                .incomplete
                .iter()
                .all(|item| item.reasons.iter().any(|r| r == "missing_compensation"))
        );
        let refused =
            service.compute_payroll_from_preview(PayrollKind::Monthly, period, Vec::new());
        assert_eq!(
            refused.map_err(|error| error.code()).unwrap_err(),
            "E_PAYROLL_INCOMPLETE"
        );
        for (employee, base) in [(ayu, 10_000_000_i64), (budi, 8_000_000_i64)] {
            service
                .set_compensation(SetCompensationInput {
                    employee_id: employee.id,
                    effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                    base_salary: base * 100,
                    fixed_allowances: 2_000_000 * 100,
                    variable_allowances: 0,
                })
                .unwrap();
        }
        let preview = service.payroll_preview(period).unwrap();
        let view = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        assert_eq!(view.run.lines.len(), 2);
        assert_eq!(
            service
                .compensation_for(ayu_id, period)
                .unwrap()
                .unwrap()
                .base_salary,
            Money::from_rupiah(10_000_000).unwrap()
        );
    }

    #[test]
    fn employee_csv_import_is_all_or_nothing() {
        let mut service = service();
        let csv = "employee_no,full_name,job_title,org_unit,hire_date,email,ptkp_status,dependents\n\
                   E-101,Ayu Lestari,Engineer,Product,2026-01-05,ayu@example.com,TK/0,0\n\
                   E-102,Budi Santoso,Designer,Design,2026-01-06,budi@example.com,K/1,1\n";
        let outcome = service.import_employees_csv(csv).unwrap();
        assert_eq!(outcome.imported, 2);
        assert!(outcome.errors.is_empty());
        assert_eq!(service.list_employees().unwrap().len(), 2);

        let bad = "employee_no,full_name,job_title,org_unit,hire_date\n\
                   E-103,Good Row,Engineer,Product,2026-02-01\n\
                   E-104,Bad Date,Engineer,Product,not-a-date\n";
        let outcome = service.import_employees_csv(bad).unwrap();
        assert_eq!(outcome.imported, 0);
        assert!(!outcome.errors.is_empty());
        assert_eq!(service.list_employees().unwrap().len(), 2);
    }

    #[test]
    fn employee_csv_import_can_land_payroll_ready() {
        let mut service = service();
        let leave_type = service
            .create_leave_type_full("Annual leave", 12, true)
            .unwrap();
        let csv = format!(
            "employee_no,full_name,job_title,org_unit,hire_date,base_salary_sen,allowance_sen,contract_kind,contract_end_date,leave_type,entitlement_days\n\
             E-201,Ready Person,Engineer,Product,2026-01-05,800000000,100000000,fixed_term,2027-01-04,{},12\n",
            leave_type.name
        );
        let outcome = service.import_employees_csv(&csv).unwrap();
        assert_eq!(outcome.imported, 1, "{:?}", outcome.errors);
        let employee = service.list_employees().unwrap()[0].clone();
        let comp = service
            .compensation_for(employee.id, BusinessDate::parse("2026-01-05").unwrap())
            .unwrap()
            .expect("compensation imported");
        assert_eq!(comp.base_salary, Money::from_sen(800_000_000));
        assert_eq!(comp.fixed_allowances, Money::from_sen(100_000_000));
        let contracts = service.list_contracts(Some(employee.id)).unwrap();
        assert_eq!(contracts.len(), 1);
        assert_eq!(format!("{:?}", contracts[0].kind), "FixedTerm");
        let balance = service
            .store()
            .leave_balance(employee.id, leave_type.id, 2026)
            .unwrap()
            .expect("entitlement imported");
        assert_eq!(balance.entitled_x2, 24);
        // Payroll-ready: the preview prices this employee instead of
        // listing them as incomplete.
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-02-01").unwrap())
            .unwrap();
        assert!(
            preview.incomplete.is_empty(),
            "imported employee must be payroll-ready: {:?}",
            preview.incomplete
        );
        // Invalid money is a hard per-line error (all-or-nothing).
        let bad = "employee_no,full_name,job_title,org_unit,hire_date,base_salary_sen\n\
                   E-202,Negative Money,Engineer,Product,2026-01-05,-500\n";
        let outcome = service.import_employees_csv(bad).unwrap();
        assert_eq!(outcome.imported, 0);
        assert!(outcome.errors.iter().any(|e| e.contains("base_salary_sen")));
        assert_eq!(service.list_employees().unwrap().len(), 1);
    }

    #[test]
    fn attendance_file_import_streams_skips_identical_and_is_idempotent() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        // Pre-existing identical check-in for 2026-01-05 (manual path).
        let existing = hragents_core::attendance::Checkin::record(
            employee.id,
            BusinessDate::parse("2026-01-05").unwrap(),
            480,
            1020,
            hragents_core::attendance::CheckinSource::Manual,
            None,
            UtcInstant::now(),
        )
        .unwrap();
        service.store_mut().save_checkin(&existing).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attendance.csv");
        // Semicolon-delimited, day-first dates (id-ID timeclock dialect).
        std::fs::write(
            &path,
            "employee_no;date;in;out\n\
             E-001;05/01/2026;08:00;17:00\n\
             E-001;06/01/2026;08:00;17:00\n\
             E-001;07/01/2026;08:00;17:00\n",
        )
        .unwrap();
        let outcome = service.import_attendance_csv_file(&path).unwrap();
        assert_eq!(outcome.imported, 2, "{:?}", outcome.errors);
        assert_eq!(outcome.skipped, 1);
        assert!(outcome.errors.is_empty());
        // Re-running the same file is a no-op (all identical).
        let again = service.import_attendance_csv_file(&path).unwrap();
        assert_eq!((again.imported, again.skipped), (0, 3));
        // A conflicting row refuses the whole file before any write.
        std::fs::write(
            &path,
            "employee_no,date,in,out\nE-001,2026-01-06,09:00,17:00\n",
        )
        .unwrap();
        let refused = service.import_attendance_csv_file(&path).unwrap();
        assert_eq!(refused.imported, 0);
        assert!(refused.errors.iter().any(|e| e.contains("already exists")));
    }

    #[test]
    fn import_date_accepts_iso_and_day_first_forms_only() {
        let iso = BusinessDate::parse("2026-01-05").unwrap();
        assert_eq!(parse_import_date("2026-01-05"), Some(iso));
        assert_eq!(parse_import_date("05/01/2026"), Some(iso));
        assert_eq!(parse_import_date("05-01-2026"), Some(iso));
        assert_eq!(parse_import_date("2026/01/05"), Some(iso));
        assert_eq!(parse_import_date("01/13/2026"), None);
        assert_eq!(parse_import_date("32/01/2026"), None);
        assert_eq!(parse_import_date("Jan 5 2026"), None);
        assert_eq!(parse_import_date(""), None);
    }

    #[test]
    fn csv_delimiter_sniffs_semicolon_exports() {
        assert_eq!(detect_csv_delimiter("a,b,c"), ',');
        assert_eq!(detect_csv_delimiter("a;b;c"), ';');
        assert_eq!(detect_csv_delimiter("employee_no;date;in;out"), ';');
        // Semicolon inside quotes does not count.
        assert_eq!(detect_csv_delimiter("\"a;b\",c,d"), ',');
        assert_eq!(
            parse_csv_line_delim("E-1;\"PT; Nusantara\";x", ';'),
            vec!["E-1".to_owned(), "PT; Nusantara".to_owned(), "x".to_owned()]
        );
    }

    #[test]
    fn document_input_bytes_accept_base64_or_array() {
        let base64_form: DocumentInput = serde_json::from_value(serde_json::json!({
            "filename": "cv.pdf", "mime_type": "application/pdf",
            "bytes": "aGVsbG8=", "expires_on": null, "tags": ["cv"]
        }))
        .unwrap();
        assert_eq!(base64_form.bytes, b"hello");
        let array_form: DocumentInput = serde_json::from_value(serde_json::json!({
            "filename": "cv.pdf", "mime_type": "application/pdf",
            "bytes": [104, 105], "expires_on": null, "tags": []
        }))
        .unwrap();
        assert_eq!(array_form.bytes, b"hi");
    }

    #[test]
    fn delete_document_requires_reason_and_removes_row() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, _application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Delete Me".into(),
                email: None,
                phone: None,
                source: "Manual".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let document = service
            .upload_document_with_expiry(
                DocumentOwnerType::Candidate,
                &candidate.id.to_string(),
                "cv-old.pdf",
                "application/pdf",
                b"cv-bytes".to_vec(),
                None,
            )
            .unwrap();
        // Short reason refused; document survives.
        let refused = service.delete_document(document.id, "bad");
        assert_eq!(
            refused.map_err(|error| error.code()).unwrap_err(),
            "E_DOCUMENT_DELETE_REASON"
        );
        assert!(service.store().document(document.id).is_ok());
        // Proper delete removes the row (blob via post-commit effect).
        service
            .delete_document(document.id, "wrong file uploaded")
            .unwrap();
        assert!(service.store().document(document.id).is_err());
        // Second delete is a clean NotFound, not a panic.
        assert!(
            service
                .delete_document(document.id, "wrong file uploaded")
                .is_err()
        );
    }

    #[test]
    fn retention_sweep_dedupes_candidate_policies_and_crud_is_guarded() {
        let mut service = service();
        service.seed_retention_policies().unwrap();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, _) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Old Candidate".into(),
                email: None,
                phone: None,
                source: "LinkedIn".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Pending,
                document: None,
            })
            .unwrap();
        // Force the candidate policy due immediately via update (CRUD).
        let candidate_policy = service
            .list_retention_policies()
            .unwrap()
            .into_iter()
            .find(|policy| policy.record_type == "candidate")
            .unwrap();
        service
            .update_retention_policy(
                &candidate_policy.id,
                RetentionPolicyInput {
                    record_type: "candidate".into(),
                    retention_months: 0,
                    action: "purge".into(),
                    legal_basis: "consent + legitimate interest".into(),
                    active: true,
                },
            )
            .unwrap();
        // A second ACTIVE candidate policy is refused.
        let duplicate = service.create_retention_policy(RetentionPolicyInput {
            record_type: "candidate".into(),
            retention_months: 6,
            action: "purge".into(),
            legal_basis: "consent + legitimate interest".into(),
            active: true,
        });
        assert_eq!(
            duplicate.map_err(|error| error.code()).unwrap_err(),
            "E_RETENTION_DUPLICATE"
        );
        // Three active candidate-governing policies (candidate /
        // application / communication) still yield ONE due item.
        let due = service.retention_sweep(BusinessDate::today()).unwrap();
        let mine: Vec<_> = due
            .iter()
            .filter(|item| item.subject_id == candidate.id.to_string())
            .collect();
        assert_eq!(mine.len(), 1, "candidate must appear once: {mine:?}");
        // Deactivating the due policy clears the item.
        service
            .update_retention_policy(
                &candidate_policy.id,
                RetentionPolicyInput {
                    record_type: "candidate".into(),
                    retention_months: 0,
                    action: "purge".into(),
                    legal_basis: "consent + legitimate interest".into(),
                    active: false,
                },
            )
            .unwrap();
        let due = service.retention_sweep(BusinessDate::today()).unwrap();
        assert!(
            due.iter()
                .all(|item| item.subject_id != candidate.id.to_string()),
            "inactive policy must produce no due items"
        );
    }

    #[test]
    fn company_profile_is_editable_and_audited() {
        let mut service = service();
        let before = service.company_profile().unwrap();
        assert_eq!(before.legal_name, "Nusantara Labs");
        let updated = service
            .update_company(
                "Nusantara Labs PT",
                Some("01.234.567.8-901.000"),
                Some("Jl. Sudirman 1, Jakarta"),
            )
            .unwrap();
        assert_eq!(updated.legal_name, "Nusantara Labs PT");
        assert_eq!(updated.npwp.as_deref(), Some("01.234.567.8-901.000"));
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "company.updated")
        );
    }

    #[test]
    fn withdrawn_consent_blocks_offers_and_messages() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Dimas Pratama".into(),
                email: Some("dimas@example.com".into()),
                phone: None,
                source: "LinkedIn".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        for stage in ["screening", "review", "interview", "offer"] {
            service.advance_application(application.id, stage).unwrap();
        }
        service.reauth("correct horse battery staple").unwrap();
        service
            .record_final_review(FinalReviewInput {
                application_id: application.id,
                documents_verified: true,
                evaluation_reviewed: true,
                user_approved: true,
                note: Some("final review lengkap untuk tawaran".into()),
            })
            .unwrap();
        let offer = service
            .create_offer(application.id, "Backend Engineer", None, None, None)
            .unwrap();
        service
            .withdraw_consent(
                hragents_core::compliance::SubjectType::Candidate,
                &candidate.id.to_string(),
                "candidate asked to stop",
                None,
            )
            .unwrap();
        let offer_error = service.send_offer(offer.id).unwrap_err();
        assert_eq!(offer_error.code(), "E_CONSENT_REQUIRED");
        let message_error = service
            .draft_message(
                candidate.id,
                Some(application.id),
                hragents_core::hiring_comms::MessageKind::Interview,
                hragents_core::hiring_comms::MessageChannel::Email,
                Some("Interview".into()),
                "Come in tomorrow.",
            )
            .unwrap_err();
        assert_eq!(message_error.code(), "E_CONSENT_REQUIRED");
    }

    #[test]
    fn a_second_approved_run_for_the_same_period_is_refused() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: 10_000_000 * 100,
                fixed_allowances: 2_000_000 * 100,
                variable_allowances: 0,
            })
            .unwrap();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let first = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(first.run.id).unwrap();

        let preview = service.payroll_preview(period).unwrap();
        let error = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_ALREADY_APPROVED");
    }

    #[test]
    fn mid_month_periods_cannot_pay_twice_in_one_month() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let input = || {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        // A mid-month period is stored as the first of the month.
        let computed = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-15").unwrap(),
                vec![input()],
            )
            .unwrap();
        assert_eq!(
            computed.run.period,
            BusinessDate::parse("2026-11-01").unwrap()
        );
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(computed.run.id).unwrap();
        // Any other day in the same month now maps to the approved run.
        for day in ["2026-11-01", "2026-11-20"] {
            let error = service
                .compute_payroll(
                    PayrollKind::Monthly,
                    BusinessDate::parse(day).unwrap(),
                    vec![input()],
                )
                .unwrap_err();
            assert_eq!(error.code(), "E_PAYROLL_ALREADY_APPROVED");
        }
    }

    #[test]
    fn a_second_computed_run_cannot_approve_after_the_first() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let input = || {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        // Both computed while nothing is approved yet.
        let first = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-05").unwrap(),
                vec![input()],
            )
            .unwrap();
        let second = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-25").unwrap(),
                vec![input()],
            )
            .unwrap();
        assert_eq!(first.run.period, second.run.period);
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(first.run.id).unwrap();
        service.reauth("correct horse battery staple").unwrap();
        let error = service.approve_payroll(second.run.id).unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_ALREADY_APPROVED");
    }

    #[test]
    fn direct_compute_rejects_off_ledger_and_misplaced_inputs() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let base = || {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.service_months = 30;
            input
        };
        // A loan deduction without a loan_id could never post a repayment.
        let mut loaned = base();
        loaned.loan_deduction = Money::from_rupiah(500_000).unwrap();
        let error = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![loaned],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_LOAN_REQUIRED");
        // Severance does not belong on a monthly run.
        let mut severed = base();
        severed.severance_pay = Money::from_rupiah(1_000_000).unwrap();
        let error = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![severed],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_KIND_INPUT");
        // A negative bonus is rejected, not subtracted silently.
        let mut negative = base();
        negative.bonus = Money::from_sen(-1);
        let error = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![negative],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_NEGATIVE_INPUT");
    }

    #[test]
    fn direct_thr_compute_requires_a_confirmed_policy() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        // No confirmations yet: the direct path refuses before any review check.
        let input = || {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        let error = service
            .compute_payroll(
                PayrollKind::Thr,
                BusinessDate::parse("2026-03-01").unwrap(),
                vec![input()],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_THR_POLICY_REQUIRED");
        // Confirming the policy unblocks the direct path; the fixture review
        // must bind the confirmed state, so confirmation comes first.
        service.reauth("correct horse battery staple").unwrap();
        service.set_thr_policy("no_absence_proration").unwrap();
        service.set_thr_pph21_policy(true).unwrap();
        verify_all_rates(&mut service);
        let view = service
            .compute_payroll(
                PayrollKind::Thr,
                BusinessDate::parse("2026-03-01").unwrap(),
                vec![input()],
            )
            .unwrap();
        assert_eq!(view.blocking, 0);
        service.reauth("correct horse battery staple").unwrap();
        assert!(service.approve_payroll(view.run.id).is_ok());
    }

    #[test]
    fn resolve_anomaly_is_scoped_per_employee() {
        let mut service = service();
        let mut first_input = employee_input();
        let mut second_input = employee_input();
        second_input.employee_no = "E-002".into();
        second_input.email = Some("budi@example.com".into());
        second_input.full_name = "Budi Santoso".into();
        // No recorded JKK risk class on either employee: the keyed JKK table
        // raises the same blocking code for both.
        first_input.jkk_risk_class = None;
        second_input.jkk_risk_class = None;
        let first_employee = service.create_employee(first_input).unwrap();
        let second_employee = service.create_employee(second_input).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let line_input = |employee: &Employee| {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![line_input(&first_employee), line_input(&second_employee)],
            )
            .unwrap();
        let code = "jkk_risk_class_unrecorded";
        assert_eq!(
            view.run
                .anomalies
                .iter()
                .filter(|anomaly| anomaly.code == code)
                .count(),
            2
        );
        // Clearing run-wide would sign off an unreviewed employee.
        service.reauth("correct horse battery staple").unwrap();
        let error = service
            .resolve_payroll_anomaly(
                view.run.id,
                code,
                None,
                "shared code needs per-employee review",
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_ANOMALY_AMBIGUOUS");
        // Scoped resolution clears one employee and keeps blocking on other.
        service.reauth("correct horse battery staple").unwrap();
        let scoped = service
            .resolve_payroll_anomaly(
                view.run.id,
                code,
                Some(first_employee.id),
                "first employee showed the JKK card; recorded here",
            )
            .unwrap();
        assert_eq!(
            scoped
                .anomalies
                .iter()
                .filter(|anomaly| anomaly.code == code)
                .count(),
            1
        );
        assert!(service.approve_payroll(view.run.id).is_err());
        service.reauth("correct horse battery staple").unwrap();
        // Bulk resolution clears the remainder under one shared reason.
        let cleared = service
            .resolve_payroll_anomaly_bulk(
                view.run.id,
                code,
                "remaining employee showed the JKK card; recorded here",
            )
            .unwrap();
        assert!(cleared.anomalies.iter().all(|anomaly| anomaly.code != code));
        service.reauth("correct horse battery staple").unwrap();
        assert!(service.approve_payroll(view.run.id).is_ok());
    }

    #[test]
    fn demo_rates_are_unverified_and_client_verified_is_rejected() {
        let mut service = service();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        let tables = service.rate_tables().unwrap();
        assert!(!tables.is_empty());
        assert!(tables.iter().all(|table| !table.verified));

        let mut table = tables
            .into_iter()
            .find(|table| table.kind == RateTableKind::BpjsKesehatan)
            .unwrap();
        table.verified = true;
        table.verified_by = Some("attacker".into());
        let saved = service.upsert_rate_table(table).unwrap();
        assert!(!saved.verified);
        assert!(saved.verified_by.is_none());

        let verified = service
            .verify_rate_table(saved.id, "Permenaker test source")
            .unwrap();
        assert!(verified.verified);
        assert_eq!(verified.verified_by.as_deref(), Some("Rina"));
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "rate_table.verified")
        );
    }

    #[test]
    fn thr_is_capped_and_signed_off_without_a_fake_block() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        // The direct path enforces the same confirmation gate as the preview
        // path; the fixture flags below match these confirmed values.
        service.reauth("correct horse battery staple").unwrap();
        service.set_thr_policy("no_absence_proration").unwrap();
        service.set_thr_pph21_policy(false).unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;
        input.working_days = 22;
        let view = service
            .compute_payroll(
                PayrollKind::Thr,
                BusinessDate::parse("2026-03-01").unwrap(),
                vec![input],
            )
            .unwrap();
        assert_eq!(view.blocking, 0);
        assert_eq!(
            view.run.totals.gross,
            Money::from_rupiah(12_000_000).unwrap()
        );
        assert!(
            view.run
                .anomalies
                .iter()
                .any(|anomaly| anomaly.code == "thr_capped_to_statutory")
        );
        service.reauth("correct horse battery staple").unwrap();
        assert!(service.approve_payroll(view.run.id).is_ok());
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "payroll.approved")
        );
    }

    #[test]
    fn loan_deduction_posts_on_approval_and_annual_reconciliation_sees_the_run() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: 10_000_000 * 100,
                fixed_allowances: 2_000_000 * 100,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let loan = service
            .create_loan(CreateLoanInput {
                employee_id: employee.id,
                principal_sen: 3_000_000 * 100,
                monthly_installment_sen: 1_000_000 * 100,
                start_date: BusinessDate::parse("2026-11-01").unwrap(),
                note: Some("education advance".into()),
            })
            .unwrap();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        assert_eq!(preview.lines[0].active_loan_id, Some(loan.id));
        assert_eq!(preview.lines[0].loan_outstanding, loan.outstanding);
        let view = service
            .compute_payroll_from_preview(
                PayrollKind::Monthly,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    loan_id: Some(loan.id),
                    loan_deduction: 1_000_000 * 100,
                    note: "November installment per the loan agreement".into(),
                    ..PayrollDecision::default()
                }],
            )
            .unwrap();
        assert_eq!(view.run.operator_inputs.len(), 1);
        assert_eq!(
            view.run.lines[0].loan_deduction,
            Money::from_rupiah(1_000_000).unwrap()
        );
        assert_eq!(
            service.loans(Some(employee.id)).unwrap()[0].outstanding,
            Money::from_rupiah(3_000_000).unwrap(),
            "the balance only moves on sign-off"
        );
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(view.run.id).unwrap();
        let remaining = service.loans(Some(employee.id)).unwrap();
        assert_eq!(
            remaining[0].outstanding,
            Money::from_rupiah(2_000_000).unwrap()
        );
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "loan.repayment_posted")
        );
        let annual = service.annual_tax_reconciliation(2026).unwrap();
        assert_eq!(annual.lines.len(), 1);
        assert_eq!(annual.lines[0].withheld, view.run.lines[0].pph21);
    }

    #[test]
    fn manual_final_pay_inputs_are_capped_and_need_a_reason() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: 10_000_000 * 100,
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let error = service
            .compute_payroll_from_preview(
                PayrollKind::Final,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    severance_pay: 12_000_000 * 100,
                    unused_leave_days_x2: preview.lines[0].unused_leave_x2 + 2,
                    note: "final settlement".into(),
                    ..PayrollDecision::default()
                }],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_LEAVE_PAYOUT");
        let error = service
            .compute_payroll_from_preview(
                PayrollKind::Final,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    severance_pay: 12_000_000 * 100,
                    ..PayrollDecision::default()
                }],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_NOTE");
    }

    #[test]
    fn payslip_reconciles_line_and_rejects_unknown_employee() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input],
            )
            .unwrap();
        let payslip = service.payslip(view.run.id, employee.id).unwrap();
        assert_eq!(payslip.company.as_deref(), Some("Nusantara Labs"));
        assert_eq!(payslip.employee_no.as_deref(), Some("E-001"));
        assert_eq!(payslip.job_title.as_deref(), Some("Engineer"));
        assert_eq!(payslip.net, view.run.lines[0].net);
        assert_eq!(
            Money::sum(payslip.earnings.iter().map(|item| item.amount)).unwrap(),
            payslip.gross
        );
        assert_eq!(
            Money::sum(payslip.deductions.iter().map(|item| item.amount)).unwrap(),
            payslip.total_deductions
        );
        assert_eq!(
            Money::sum(
                payslip
                    .employer_contributions
                    .iter()
                    .map(|item| item.amount)
            )
            .unwrap(),
            payslip.employer_cost
        );
        assert_eq!(
            payslip.gross.checked_sub(payslip.total_deductions).unwrap(),
            payslip.net
        );
        assert!(
            service
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "payslip.viewed")
        );
        assert!(service.payslip(view.run.id, EmployeeId::new()).is_err());
    }

    #[test]
    fn compute_payroll_rolls_back_when_the_audit_receipt_fails() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_payroll_compute BEFORE INSERT ON audit_log
                 BEGIN
                   SELECT RAISE(ABORT, 'audit unavailable');
                 END;",
            )
            .unwrap();
        let result = service.compute_payroll(
            PayrollKind::Monthly,
            BusinessDate::parse("2026-11-01").unwrap(),
            vec![input.clone()],
        );
        assert!(result.is_err());
        assert!(
            service.payroll_runs().unwrap().is_empty(),
            "a payroll run must not survive a failed receipt"
        );
        assert!(
            service.list_approvals(false).unwrap().is_empty(),
            "the sign-off approval must roll back with the run"
        );
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_payroll_compute;")
            .unwrap();

        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input],
            )
            .unwrap();
        assert_eq!(service.payroll_runs().unwrap().len(), 1);
        assert_eq!(service.list_approvals(false).unwrap().len(), 1);
        assert_eq!(view.run.status, hragents_core::payroll::RunStatus::Computed);
    }

    #[test]
    fn payroll_approval_rolls_back_when_the_audit_receipt_fails() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input],
            )
            .unwrap();
        let run_id = view.run.id;

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_payroll_approve BEFORE INSERT ON audit_log
                 BEGIN
                   SELECT RAISE(ABORT, 'audit unavailable');
                 END;",
            )
            .unwrap();
        assert!(service.approve_payroll(run_id).is_err());
        // Drop the sabotage trigger before verifying: the verification
        // read itself leaves an audit receipt, which the trigger would abort.
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_payroll_approve;")
            .unwrap();
        let reloaded = service.payroll_run(run_id).unwrap();
        assert_eq!(
            reloaded.status,
            hragents_core::payroll::RunStatus::Computed,
            "the run must remain unapproved"
        );
        assert!(reloaded.approved_at.is_none());
        assert!(reloaded.approved_by.is_none());
        let approval = service
            .list_approvals(false)
            .unwrap()
            .into_iter()
            .find(|approval| approval.subject_id == run_id.to_string())
            .unwrap();
        assert_eq!(
            approval.status,
            hragents_core::approvals::ApprovalStatus::Open,
            "the sign-off approval must remain open"
        );

        let approved = service.approve_payroll(run_id).unwrap();
        assert_eq!(approved.status, hragents_core::payroll::RunStatus::Approved);
        let approval = service
            .list_approvals(false)
            .unwrap()
            .into_iter()
            .find(|approval| approval.subject_id == run_id.to_string())
            .unwrap();
        assert_eq!(
            approval.status,
            hragents_core::approvals::ApprovalStatus::Approved
        );
    }

    /// Corporate two-operator leave flow: operator A records, A cannot
    /// approve their own recording while B exists, B approves, and the
    /// approved paid leave is excluded from payroll absence.
    #[test]
    fn leave_recorded_by_one_operator_needs_a_different_approver() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        let leave_type = service.create_leave_type("Annual", 12).unwrap();
        service
            .set_leave_entitlement(employee.id, leave_type.id, 2026, 12)
            .unwrap();

        // Second operator (approver seat).
        service.reauth("correct horse battery staple").unwrap();
        service
            .create_operator(
                "Approver",
                "approver",
                "second operator password",
                Role::HrOperator,
            )
            .unwrap();

        // Rina records the leave.
        let request = service
            .record_leave(RecordLeaveInput {
                employee_id: employee.id,
                leave_type_id: leave_type.id,
                start_date: BusinessDate::parse("2026-11-25").unwrap(),
                end_date: BusinessDate::parse("2026-11-25").unwrap(),
                days_x2: 2,
                reason: "Family appointment".into(),
                half_day_start: false,
                half_day_end: false,
            })
            .unwrap();

        // Self-approval is refused while a second operator exists.
        let err = service
            .decide_leave(request.request.id, true, "self approval")
            .unwrap_err();
        assert_eq!(err.code(), "E_SELF_APPROVAL");

        // The second operator approves.
        service.logout().ok();
        service
            .login("approver", "second operator password")
            .unwrap();
        let decided = service
            .decide_leave(request.request.id, true, "approved by second operator")
            .unwrap();
        assert_eq!(format!("{:?}", decided.request.status), "Approved");

        // Payroll preview keeps the approved paid day out of absence.
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        assert_eq!(line.paid_leave_x2, 2);
        assert_eq!(line.input.absence_days, 0);

        // Audit shows both the recorded and the second-operator approval.
        let actions: Vec<String> = service
            .audit_recent(50)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"leave.recorded".to_owned()));
        assert!(actions.contains(&"leave.approved".to_owned()));
    }

    #[test]
    fn manager_chain_rejects_self_and_cycles() {
        let mut service = service();
        let a = service.create_employee(employee_input()).unwrap();
        let mut input_b = employee_input();
        input_b.employee_no = "E-002".into();
        input_b.full_name = "Budi Santoso".into();
        let b = service.create_employee(input_b).unwrap();

        let base = UpdateEmployeeInput {
            employee_no: a.employee_no.clone(),
            full_name: a.full_name.clone(),
            preferred_name: a.preferred_name.clone(),
            email: a.email.clone(),
            phone: a.phone.clone(),
            job_title: a.job_title.clone(),
            org_unit: a.org_unit.clone(),
            manager_id: Some(a.id.to_string()),
            shift_id: None,
            status: "active".into(),
            hire_date: a.hire_date,
            end_date: a.end_date,
            birth_date: a.birth_date,
            ptkp_status: a.ptkp_status.clone(),
            dependents: a.dependents,
            jkk_risk_class: a.jkk_risk_class,
            npwp: a.npwp.clone(),
            bank_name: a.bank_name.clone(),
            bank_account: a.bank_account.clone(),
            bpjs_kesehatan_no: a.bpjs_kesehatan_no.clone(),
            bpjs_ketenagakerjaan_no: a.bpjs_ketenagakerjaan_no.clone(),
            version: a.version,
        };
        // Self-manager refused.
        let err = service.update_employee(a.id, base.clone()).unwrap_err();
        assert_eq!(err.code(), "E_MANAGER_SELF");

        // Unknown manager refused.
        let mut unknown = base.clone();
        unknown.manager_id = Some(hragents_core::ids::EmployeeId::new().to_string());
        unknown.version = a.version;
        let err = service.update_employee(a.id, unknown).unwrap_err();
        assert_eq!(err.code(), "E_MANAGER_NOT_FOUND");

        // b reports to a, then a -> b would cycle.
        let b_current = service.employee(b.id).unwrap();
        let mut b_input = UpdateEmployeeInput {
            employee_no: b_current.employee_no.clone(),
            full_name: b_current.full_name.clone(),
            preferred_name: b_current.preferred_name.clone(),
            email: b_current.email.clone(),
            phone: b_current.phone.clone(),
            job_title: b_current.job_title.clone(),
            org_unit: b_current.org_unit.clone(),
            manager_id: Some(a.id.to_string()),
            shift_id: None,
            status: "active".into(),
            hire_date: b_current.hire_date,
            end_date: b_current.end_date,
            birth_date: b_current.birth_date,
            ptkp_status: b_current.ptkp_status.clone(),
            dependents: b_current.dependents,
            jkk_risk_class: b_current.jkk_risk_class,
            npwp: b_current.npwp.clone(),
            bank_name: b_current.bank_name.clone(),
            bank_account: b_current.bank_account.clone(),
            bpjs_kesehatan_no: b_current.bpjs_kesehatan_no.clone(),
            bpjs_ketenagakerjaan_no: b_current.bpjs_ketenagakerjaan_no.clone(),
            version: b_current.version,
        };
        service.update_employee(b.id, b_input.clone()).unwrap();
        b_input.version += 1;
        let mut cycle = base.clone();
        cycle.manager_id = Some(b.id.to_string());
        cycle.version = a.version;
        let err = service.update_employee(a.id, cycle).unwrap_err();
        assert_eq!(err.code(), "E_MANAGER_CYCLE");
    }

    #[test]
    fn payroll_preview_prorates_a_mid_month_hire() {
        let mut service = service();
        let mut input = employee_input();
        input.employee_no = "E-002".into();
        input.hire_date = BusinessDate::parse("2026-11-20").unwrap();
        let employee = service.create_employee(input).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-11-01").unwrap(),
                base_salary: Money::from_rupiah(22_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        assert_eq!(line.working_days, 21);
        assert_eq!(line.eligible_workdays, 7);
        assert_eq!(line.non_employed_workdays, 14);
        assert_eq!(line.input.absence_days, 14);
        assert_eq!(line.input.absence_half_days, 0);
        assert!(
            line.requires_confirmation,
            "missing check-ins must be confirmed"
        );
        assert_eq!(line.input.overtime_minutes, 0);
    }

    #[test]
    fn payroll_preview_cache_invalidates_on_data_change() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-11-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        let first = service.payroll_preview(period).unwrap();
        let second = service.payroll_preview(period).unwrap();
        assert_eq!(
            first.lines[0].input.base_salary,
            second.lines[0].input.base_salary
        );
        // Compensation change must invalidate (no stale display).
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-11-01").unwrap(),
                base_salary: Money::from_rupiah(20_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        let third = service.payroll_preview(period).unwrap();
        assert_eq!(
            third.lines[0].input.base_salary,
            Money::from_rupiah(20_000_000).unwrap()
        );
        // Attendance change must also invalidate.
        let present_before = third.lines[0].present_days;
        service
            .record_checkin(
                employee.id,
                BusinessDate::parse("2026-11-03").unwrap(),
                480,
                1020,
                hragents_core::attendance::CheckinSource::Manual,
                None,
            )
            .unwrap();
        let fourth = service.payroll_preview(period).unwrap();
        assert!(fourth.lines[0].present_days > present_before);
    }

    #[test]
    fn preview_uses_assigned_shift_workweek_and_rejects_dangling_shift() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        // Monday-Saturday shift (bit0=Mon .. bit5=Sat).
        let shift = service
            .create_shift("Six day", 480, 1020, 10, 0b0011_1111)
            .unwrap();
        let mut stored = service.store.employee(employee.id).unwrap();
        stored.shift_id = Some(shift.id);
        stored.version += 1;
        service.store_mut().save_employee(&stored).unwrap();

        // November 2026: 21 Mon-Fri workdays, 25 Mon-Sat workdays.
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        assert_eq!(line.working_days, 25);
        assert_eq!(line.input.working_days, 25);
        assert_eq!(line.eligible_workdays, 25);

        // A dangling shift reference lands the employee in the preview's
        // incomplete list (never a silent fallthrough to another shift's
        // calendar — and compute refuses while it is unresolved).
        // (Seeded with FK checks off: the production save path rightly
        // refuses this state, so it can only arise from legacy rows.)
        let dangling = hragents_core::ids::ShiftId::new();
        service
            .store()
            .execute_batch(&format!(
                "PRAGMA foreign_keys = OFF;\n                 UPDATE employees SET shift_id = '{dangling}' WHERE id = '{}';\n                 PRAGMA foreign_keys = ON;",
                employee.id
            ))
            .unwrap();
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        assert!(preview.lines.is_empty());
        assert_eq!(preview.incomplete.len(), 1);
        assert_eq!(
            preview.incomplete[0].reasons,
            vec!["missing_shift".to_owned()]
        );
        let refused = service.compute_payroll_from_preview(
            PayrollKind::Monthly,
            BusinessDate::parse("2026-11-01").unwrap(),
            Vec::new(),
        );
        assert_eq!(
            refused.map_err(|error| error.code()).unwrap_err(),
            "E_PAYROLL_INCOMPLETE"
        );
    }

    #[test]
    fn preview_service_months_stop_at_exit_and_mid_period_comp_needs_confirmation() {
        let mut service = service();
        let mut input = employee_input();
        input.hire_date = BusinessDate::parse("2025-01-20").unwrap();
        let employee = service.create_employee(input).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        // A second compensation row effective mid-period (Nov 5, before
        // the Nov 10 exit so it falls inside the eligible window).
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-11-05").unwrap(),
                base_salary: Money::from_rupiah(11_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        mark_exited(
            &mut service,
            &employee,
            BusinessDate::parse("2026-11-10").unwrap(),
        );
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        // Jan 20 2025 -> Nov 10 2026 is 21 full months (22 to month-end).
        assert_eq!(line.input.service_months, 21);
        assert!(
            line.anomalies
                .iter()
                .any(|a| a.contains("compensation changes")),
            "{:?}",
            line.anomalies
        );
        assert!(line.requires_confirmation);
    }

    #[test]
    fn thr_proration_counts_only_unpaid_absence_over_eligible_days() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        mark_exited(
            &mut service,
            &employee,
            BusinessDate::parse("2026-11-20").unwrap(),
        );
        service.reauth("correct horse battery staple").unwrap();
        service.set_thr_policy("prorate_by_absence").unwrap();
        service.set_thr_pph21_policy(false).unwrap();
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::Policy,
                subject_id: "thr_pph21".into(),
                scope: ReviewScope::ThrPolicy,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-THR-POLICY-M4B".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let view = service
            .compute_payroll_from_preview(PayrollKind::Thr, period, confirm_zero(&preview))
            .unwrap();
        // Exit on Nov 20 must not cut THR by the post-exit days: with no
        // unpaid leave the entitlement is the full capped month (service
        // exceeds 12 months, cap = one month's wage).
        assert_eq!(
            view.run.lines[0].gross,
            Money::from_rupiah(10_000_000).unwrap()
        );
    }

    #[test]
    fn final_second_run_same_month_same_employee_is_refused_at_compute() {
        let (mut service, employee) = payroll_fixture();
        let input = || {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        let first = service
            .compute_payroll(
                PayrollKind::Final,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input()],
            )
            .unwrap();
        review_final_run(&mut service, first.run.id);
        service.approve_payroll(first.run.id).unwrap();
        let error = service
            .compute_payroll(
                PayrollKind::Final,
                BusinessDate::parse("2026-11-20").unwrap(),
                vec![input()],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_ALREADY_APPROVED");
    }

    #[test]
    fn adjustment_cannot_double_pay_or_be_resolved_away() {
        let (mut service, employee) = payroll_fixture();
        let input = || {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        let monthly_period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(monthly_period).unwrap();
        let monthly = service
            .compute_payroll_from_preview(
                PayrollKind::Monthly,
                monthly_period,
                confirm_zero(&preview),
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(monthly.run.id).unwrap();

        // Delta model: an Adjustment in the baseline's month COEXISTS
        // with the approved Monthly and prices corrected-minus-baseline.
        let mut corrected = input();
        corrected.bonus = Money::from_rupiah(1_500_000).unwrap();
        let adjustment = service
            .compute_payroll(
                PayrollKind::Adjustment,
                BusinessDate::parse("2026-11-15").unwrap(),
                vec![corrected],
            )
            .unwrap();
        assert_eq!(adjustment.run.baseline_run_id, Some(monthly.run.id));
        let delta = &adjustment.run.lines[0];
        assert_eq!(delta.bonus, Money::from_rupiah(1_500_000).unwrap());
        assert_eq!(delta.base_salary, Money::ZERO);
        assert_eq!(delta.gross, Money::from_rupiah(1_500_000).unwrap());
        assert!(!adjustment.run.has_blocking_anomalies());
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(adjustment.run.id).unwrap();

        // A second Adjustment for the same employee/month chains onto the
        // approved first adjustment and prices the difference to the new
        // corrected line (here: removing the bonus again), instead of
        // refusing as a duplicate — §6aa.
        let second = service
            .compute_payroll(
                PayrollKind::Adjustment,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input()],
            )
            .unwrap();
        assert_eq!(second.run.baseline_run_id, Some(adjustment.run.id));
        assert_eq!(second.run.lines[0].bonus.sen(), -150_000_000);
        assert_eq!(second.run.lines[0].base_salary, Money::ZERO);
        assert!(!second.run.has_blocking_anomalies());

        // No approved Monthly baseline in a free month: refused at compute.
        let error = service
            .compute_payroll(
                PayrollKind::Adjustment,
                BusinessDate::parse("2027-01-01").unwrap(),
                vec![input()],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_NO_BASELINE");
    }

    #[test]
    fn monthly_and_final_cannot_both_pay_the_same_employee_month() {
        let input = |employee: &hragents_core::people::Employee| {
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(10_000_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
            input.service_months = 30;
            input
        };
        // Approved Monthly first: a Final for the same employee-month
        // must be refused (its wage component would pay twice).
        let (mut service, employee) = payroll_fixture();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let monthly = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(monthly.run.id).unwrap();
        let error = service
            .compute_payroll(
                PayrollKind::Final,
                BusinessDate::parse("2026-11-20").unwrap(),
                vec![input(&employee)],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_ALREADY_APPROVED");

        // Approved Final first: a Monthly for the same employee-month
        // must be refused in the other direction too.
        let (mut service, employee) = payroll_fixture();
        let fin = service
            .compute_payroll(
                PayrollKind::Final,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input(&employee)],
            )
            .unwrap();
        review_final_run(&mut service, fin.run.id);
        service.approve_payroll(fin.run.id).unwrap();
        let error = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-15").unwrap(),
                vec![input(&employee)],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_ALREADY_APPROVED");
    }

    #[test]
    fn computed_adjustment_blocks_baseline_supersede_and_stale_approval() {
        let (mut service, employee) = payroll_fixture();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let monthly = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(monthly.run.id).unwrap();

        let mut corrected = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        corrected.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        corrected.bonus = Money::from_rupiah(1_500_000).unwrap();
        corrected.service_months = 30;
        let adjustment = service
            .compute_payroll(PayrollKind::Adjustment, period, vec![corrected])
            .unwrap();
        assert_eq!(adjustment.run.baseline_run_id, Some(monthly.run.id));

        // A merely COMPUTED adjustment already pins its baseline.
        service.reauth("correct horse battery staple").unwrap();
        let error = service
            .supersede_payroll(monthly.run.id, "correction: recomputing November")
            .unwrap_err();
        assert_eq!(error.code(), "E_BASELINE_IN_USE");

        // Defense in depth: even if the baseline ends up superseded
        // (legacy/imported state), the stale delta cannot approve.
        let mut baseline = service.store.payroll_run(monthly.run.id).unwrap();
        baseline
            .supersede("test tamper: baseline superseded externally")
            .unwrap();
        service.store_mut().save_payroll_run(&baseline).unwrap();
        service.reauth("correct horse battery staple").unwrap();
        let error = service.approve_payroll(adjustment.run.id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_BASELINE_NOT_APPROVED");
    }

    #[test]
    fn adjustment_excludes_loans_on_both_sides() {
        let (mut service, employee) = payroll_fixture();
        let loan = service
            .create_loan(CreateLoanInput {
                employee_id: employee.id,
                principal_sen: 3_000_000 * 100,
                monthly_installment_sen: 500_000 * 100,
                start_date: BusinessDate::parse("2026-11-01").unwrap(),
                note: Some("advance for adjustment test".into()),
            })
            .unwrap();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let _preview = service.payroll_preview(period).unwrap();
        let monthly = service
            .compute_payroll_from_preview(
                PayrollKind::Monthly,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    loan_id: Some(loan.id),
                    loan_deduction: 500_000 * 100,
                    note: "November installment per the loan agreement".into(),
                    ..PayrollDecision::default()
                }],
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(monthly.run.id).unwrap();

        // The preview path refuses a loan repayment inside an
        // Adjustment (it would post to the ledger with no deduction).
        service.payroll_preview(period).unwrap();
        let error = service
            .compute_payroll_from_preview(
                PayrollKind::Adjustment,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    loan_id: Some(loan.id),
                    loan_deduction: 500_000 * 100,
                    note: "trying to repay through an adjustment".into(),
                    ..PayrollDecision::default()
                }],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_KIND_INPUT");

        // And a loan-free corrected input reconciles against the
        // loan-collecting baseline instead of aborting.
        let mut corrected = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        corrected.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        corrected.bonus = Money::from_rupiah(1_500_000).unwrap();
        corrected.service_months = 30;
        let adjustment = service
            .compute_payroll(PayrollKind::Adjustment, period, vec![corrected])
            .unwrap();
        let delta = &adjustment.run.lines[0];
        assert_eq!(delta.loan_deduction, Money::ZERO);
        assert_eq!(delta.bonus, Money::from_rupiah(1_500_000).unwrap());
        assert_eq!(
            delta.net,
            delta.gross.checked_sub(delta.total_deductions).unwrap()
        );
    }

    #[test]
    fn legacy_run_without_maker_cannot_self_approve_with_second_operator() {
        let (mut service, employee) = payroll_fixture();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let computed = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        // Simulate a legacy row: maker provenance is lost.
        let mut legacy = service.store.payroll_run(computed.run.id).unwrap();
        legacy.computed_by = None;
        service.store_mut().save_payroll_run(&legacy).unwrap();

        service.reauth("correct horse battery staple").unwrap();
        service
            .create_operator(
                "approver",
                "Approver",
                "second operator password",
                Role::HrOperator,
            )
            .unwrap();
        let error = service.approve_payroll(computed.run.id).unwrap_err();
        assert_eq!(error.code(), "E_SELF_APPROVAL");

        service.logout().ok();
        service
            .login("approver", "second operator password")
            .unwrap();
        service
            .approve_payroll(computed.run.id)
            .expect("second operator may sign off a legacy run");
        let _ = employee;
    }

    #[test]
    fn rate_table_shapes_cover_jkk_ptkp_and_occupational() {
        let (mut service, _) = payroll_fixture();
        let tables = service.rate_tables().unwrap();
        let mut jkk = tables
            .iter()
            .find(|t| t.kind == RateTableKind::BpjsJkk)
            .unwrap()
            .clone();
        jkk.entries.retain(|e| e.key.as_deref() != Some("class_5"));
        service.reauth("correct horse battery staple").unwrap();
        let error = service.upsert_rate_table(jkk).unwrap_err();
        assert_eq!(error.code(), "E_RATE_ENTRY_MISSING");

        let mut ptkp = tables
            .iter()
            .find(|t| t.kind == RateTableKind::Pph21Ptkp)
            .unwrap()
            .clone();
        ptkp.entries
            .retain(|e| e.key.as_deref() != Some("dependent"));
        service.reauth("correct horse battery staple").unwrap();
        let error = service.upsert_rate_table(ptkp).unwrap_err();
        assert_eq!(error.code(), "E_RATE_ENTRY_MISSING");

        let mut annual = tables
            .iter()
            .find(|t| t.kind == RateTableKind::Pph21Annual)
            .unwrap()
            .clone();
        for entry in &mut annual.entries {
            if entry.key.as_deref() == Some("occupational") {
                entry.multiplier_bp = None;
            }
        }
        service.reauth("correct horse battery staple").unwrap();
        let error = service.upsert_rate_table(annual).unwrap_err();
        assert_eq!(error.code(), "E_RATE_OCCUPATIONAL");
    }

    #[test]
    fn demo_seed_never_stacks_or_overlaps_existing_tables() {
        let (mut service, _) = payroll_fixture();
        let before = service.rate_tables().unwrap().len();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        assert_eq!(service.rate_tables().unwrap().len(), before);
    }

    #[test]
    fn loan_starting_after_period_is_not_proposed() {
        let (mut service, employee) = payroll_fixture();
        service
            .create_loan(CreateLoanInput {
                employee_id: employee.id,
                principal_sen: 3_000_000 * 100,
                monthly_installment_sen: 1_000_000 * 100,
                start_date: BusinessDate::parse("2026-12-01").unwrap(),
                note: Some("future advance".into()),
            })
            .unwrap();
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        assert_eq!(preview.lines[0].active_loan_id, None);
    }

    #[test]
    fn malformed_effect_dead_letters_after_the_attempt_cap() {
        let mut service = service();
        service
            .store_mut()
            .transact(|tx| {
                tx.enqueue_effect(
                    hragents_store::EFFECT_DELETE_DOCUMENTS,
                    &serde_json::json!({"no_paths_here": true}),
                    UtcInstant::now(),
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(service.effect_status().unwrap().pending, 1);
        for _ in 0..compliance_services::MAX_EFFECT_ATTEMPTS {
            assert_eq!(service.drain_pending_effects(UtcInstant::now()).unwrap(), 0);
        }
        let status = service.effect_status().unwrap();
        assert_eq!(status.pending, 0);
        assert_eq!(status.dead.len(), 1);
        assert_eq!(status.dead[0].kind, hragents_store::EFFECT_DELETE_DOCUMENTS);
        assert!(
            status.dead[0]
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("malformed"))
        );
        // Dead-lettered effects stay out of the retry queue.
        assert_eq!(service.drain_pending_effects(UtcInstant::now()).unwrap(), 0);
        assert_eq!(service.effect_status().unwrap().dead.len(), 1);
    }

    #[test]
    fn payroll_preview_keeps_approved_paid_leave_out_of_absence() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        let leave_type = service.create_leave_type("Annual", 12).unwrap();
        service
            .set_leave_entitlement(employee.id, leave_type.id, 2026, 12)
            .unwrap();
        let request = service
            .record_leave(RecordLeaveInput {
                employee_id: employee.id,
                leave_type_id: leave_type.id,
                start_date: BusinessDate::parse("2026-11-25").unwrap(),
                end_date: BusinessDate::parse("2026-11-25").unwrap(),
                days_x2: 2,
                reason: "Family appointment".into(),
                half_day_start: false,
                half_day_end: false,
            })
            .unwrap();
        service
            .decide_leave(request.request.id, true, "approved")
            .unwrap();
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        assert_eq!(line.paid_leave_x2, 2);
        assert_eq!(line.unpaid_leave_x2, 0);
        assert_eq!(line.input.absence_days, 0);
        assert_eq!(line.input.absence_half_days, 0);
    }

    #[test]
    fn payroll_preview_counts_a_half_day_unpaid_leave_precisely() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        let unpaid = LeaveType::unpaid("Unpaid leave");
        service.store_mut().save_leave_type(&unpaid).unwrap();
        service
            .set_leave_entitlement(employee.id, unpaid.id, 2026, 1)
            .unwrap();
        let request = service
            .record_leave(RecordLeaveInput {
                employee_id: employee.id,
                leave_type_id: unpaid.id,
                start_date: BusinessDate::parse("2026-11-25").unwrap(),
                end_date: BusinessDate::parse("2026-11-25").unwrap(),
                days_x2: 1,
                reason: "Personal errand".into(),
                half_day_start: true,
                half_day_end: false,
            })
            .unwrap();
        service
            .decide_leave(request.request.id, true, "approved")
            .unwrap();
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        assert_eq!(line.unpaid_leave_x2, 1);
        assert_eq!(line.input.absence_days, 0);
        assert_eq!(line.input.absence_half_days, 1);

        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let view = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        let expected = Money::from_rupiah(10_000_000)
            .unwrap()
            .mul_ratio(41, 42)
            .unwrap();
        assert_eq!(view.run.lines[0].base_salary, expected);
    }

    #[test]
    fn batch_intake_imports_valid_files_and_reports_failures() {
        use base64::Engine;
        let mut service = service();
        let job = service.create_job("Engineer", "Product").unwrap();
        let pdf = b"%PDF-1.4 fake cv".to_vec();
        let bad = b"not a pdf".to_vec();
        let outcome = service
            .import_candidates_batch(
                job.id,
                vec![
                    BatchFileInput {
                        filename: "ayu-pratama.pdf".into(),
                        mime_type: "application/pdf".into(),
                        base64: base64::engine::general_purpose::STANDARD.encode(&pdf),
                        tags: vec![],
                    },
                    BatchFileInput {
                        filename: "broken.pdf".into(),
                        mime_type: "application/pdf".into(),
                        base64: base64::engine::general_purpose::STANDARD.encode(&bad),
                        tags: vec![],
                    },
                    BatchFileInput {
                        filename: "empty.txt".into(),
                        mime_type: "text/plain".into(),
                        base64: base64::engine::general_purpose::STANDARD.encode(b""),
                        tags: vec![],
                    },
                ],
            )
            .unwrap();
        assert_eq!(outcome.imported, 1);
        assert_eq!(outcome.failed, 2);
        assert_eq!(outcome.items.len(), 3);
        assert_eq!(outcome.items[0].status, "imported");
        // Dedupe: importing the same bytes again is reported, not duplicated.
        let again = service
            .import_candidates_batch(
                job.id,
                vec![BatchFileInput {
                    filename: "ayu-pratama.pdf".into(),
                    mime_type: "application/pdf".into(),
                    base64: base64::engine::general_purpose::STANDARD.encode(&pdf),
                    tags: vec![],
                }],
            )
            .unwrap();
        assert_eq!(again.imported, 0);
        assert_eq!(again.duplicates, 1);
    }

    #[test]
    fn contract_onboarding_job_policy_and_approval_roll_back_when_the_receipt_fails() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let start = BusinessDate::parse("2026-01-01").unwrap();
        let now = UtcInstant::now();

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_contract BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .create_contract(CreateContractInput {
                    employee_id: employee.id,
                    kind: "permanent".into(),
                    start_date: start,
                    end_date: None,
                })
                .is_err()
        );
        assert!(
            service
                .list_contracts(Some(employee.id))
                .unwrap()
                .is_empty()
        );
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_contract;")
            .unwrap();

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_onboarding BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(service.start_onboarding(employee.id, None).is_err());
        assert!(service.onboarding_for(employee.id).unwrap().is_none());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_onboarding;")
            .unwrap();

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_job BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(service.create_job("Engineer", "Product").is_err());
        assert!(service.list_jobs().unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_job;")
            .unwrap();

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_policy BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .save_policy_document(hragents_core::policy::PolicyDocument {
                    slug: "rollback-policy".into(),
                    title: "Rollback policy".into(),
                    body: "This document must not survive a failed receipt.".into(),
                    effective_from: None,
                    owner: Some("HR".into()),
                })
                .is_err()
        );
        assert!(service.list_policy_documents().unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_policy;")
            .unwrap();

        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_approval BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .create_approval(hragents_core::approvals::ApprovalRequest::new(
                    hragents_core::approvals::ApprovalKind::PayrollSignOff,
                    "Sign off",
                    "Rollback test",
                    "payroll_run",
                    "rollback-test",
                    now,
                ))
                .is_err()
        );
        assert!(service.list_approvals(false).unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_approval;")
            .unwrap();
    }

    #[test]
    fn evaluate_from_text_rolls_back_document_and_evaluation_on_audit_failure() {
        let mut service = service();
        let job = service.create_job("Engineer", "Product").unwrap();
        let (_candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Budi Santoso".into(),
                email: Some("budi@example.com".into()),
                phone: None,
                source: "LinkedIn".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_pasted_eval BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .evaluate_from_text(
                    application.id,
                    "Built Rust services and improved p99 latency.",
                    default_rubric(),
                )
                .is_err()
        );
        assert!(service.evaluation_for(application.id).unwrap().is_none());
        assert_eq!(service.store().query_count("documents").unwrap(), 0);
    }

    #[test]
    fn candidate_import_leave_and_rate_writes_roll_back_when_the_receipt_fails() {
        let mut service = service();
        let job = service.create_job("Engineer", "Product").unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_import_candidate BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .import_candidate(ImportCandidateInput {
                    full_name: "Budi Santoso".into(),
                    email: Some("budi@example.com".into()),
                    phone: None,
                    source: "LinkedIn".into(),
                    headline: None,
                    job_id: job.id,
                    consent: ConsentStatus::Granted,
                    document: Some(DocumentInput {
                        filename: "budi.txt".into(),
                        mime_type: "text/plain".into(),
                        bytes: b"candidate text".to_vec(),
                        expires_on: None,
                        tags: vec![],
                    }),
                })
                .is_err()
        );
        assert_eq!(service.store().query_count("candidates").unwrap(), 0);
        assert_eq!(service.store().query_count("documents").unwrap(), 0);
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_import_candidate;")
            .unwrap();

        let employee = service.create_employee(employee_input()).unwrap();
        let leave_type = LeaveType::unpaid("Unpaid leave");
        service.store_mut().save_leave_type(&leave_type).unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_leave_entitlement BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .set_leave_entitlement(employee.id, leave_type.id, 2026, 5)
                .is_err()
        );
        assert!(service.leave_balances(2026).unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_leave_entitlement;")
            .unwrap();

        let table = demo_rate_tables(
            BusinessDate::parse("2026-01-01").unwrap(),
            UtcInstant::now(),
        )
        .into_iter()
        .next()
        .unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_rate_table BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(service.upsert_rate_table(table).is_err());
        assert!(service.rate_tables().unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_rate_table;")
            .unwrap();
    }

    #[test]
    fn employee_and_compensation_writes_roll_back_when_the_receipt_fails() {
        let mut service = service();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_employee BEFORE INSERT ON audit_log
                 BEGIN
                   SELECT RAISE(ABORT, 'audit unavailable');
                 END;",
            )
            .unwrap();
        assert!(service.create_employee(employee_input()).is_err());
        assert_eq!(service.store().query_count("employees").unwrap(), 0);
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_employee;")
            .unwrap();

        let employee = service.create_employee(employee_input()).unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_compensation BEFORE INSERT ON audit_log
                 BEGIN
                   SELECT RAISE(ABORT, 'audit unavailable');
                 END;",
            )
            .unwrap();
        assert!(
            service
                .set_compensation(SetCompensationInput {
                    employee_id: employee.id,
                    effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                    base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                    fixed_allowances: 0,
                    variable_allowances: 0,
                })
                .is_err()
        );
        // Drop the sabotage trigger before verifying: the verification
        // read itself leaves an audit receipt, which the trigger would abort.
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_compensation;")
            .unwrap();
        assert!(service.list_compensations(employee.id).unwrap().is_empty());
    }

    #[test]
    fn chunked_batch_resumes_stores_sha256_and_commits() {
        use base64::Engine;
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let pdf = b"%PDF-1.4 fake cv";
        let txt = b"plain text cv";
        let batch_id = service
            .begin_import_batch(
                job.id,
                vec![
                    BatchFileMeta {
                        filename: "ayu.pdf".into(),
                        mime_type: "application/pdf".into(),
                        size_bytes: pdf.len() as i64,
                    },
                    BatchFileMeta {
                        filename: "budi.txt".into(),
                        mime_type: "text/plain".into(),
                        size_bytes: txt.len() as i64,
                    },
                ],
            )
            .unwrap();

        let split = 6;
        service
            .stage_import_batch_chunk(
                &batch_id,
                0,
                0,
                &base64::engine::general_purpose::STANDARD.encode(&pdf[..split]),
                false,
            )
            .unwrap();
        service
            .stage_import_batch_chunk(
                &batch_id,
                0,
                split as i64,
                &base64::engine::general_purpose::STANDARD.encode(&pdf[split..]),
                true,
            )
            .unwrap();
        let pending = service.list_import_batches().unwrap();
        let staging = pending.iter().find(|batch| batch.id == batch_id).unwrap();
        assert_eq!(staging.status, "staging");
        assert_eq!(staging.items[0].status, "staged");

        // This is the resume point: the second file arrives after the first.
        service
            .stage_import_batch_chunk(
                &batch_id,
                1,
                0,
                &base64::engine::general_purpose::STANDARD.encode(txt),
                true,
            )
            .unwrap();
        let outcome = service.commit_import_batch(&batch_id).unwrap();
        assert_eq!(outcome.imported, 2);
        assert_eq!(outcome.failed, 0);

        let completed = service.list_import_batches().unwrap();
        let batch = completed.iter().find(|batch| batch.id == batch_id).unwrap();
        assert_eq!(batch.status, "completed");
        assert!(batch.items.iter().all(|item| item.status == "imported"));
        assert!(batch.items.iter().all(|item| item.sha256.is_some()));
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "candidates.batch_imported")
        );
    }

    #[test]
    fn chunked_batch_reports_one_bad_file_without_aborting_the_rest() {
        use base64::Engine;
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let good = b"%PDF-1.4 good cv";
        let bad = b"this is not a pdf";
        let batch_id = service
            .begin_import_batch(
                job.id,
                vec![
                    BatchFileMeta {
                        filename: "good.pdf".into(),
                        mime_type: "application/pdf".into(),
                        size_bytes: good.len() as i64,
                    },
                    BatchFileMeta {
                        filename: "bad.pdf".into(),
                        mime_type: "application/pdf".into(),
                        size_bytes: bad.len() as i64,
                    },
                ],
            )
            .unwrap();
        service
            .stage_import_batch_chunk(
                &batch_id,
                0,
                0,
                &base64::engine::general_purpose::STANDARD.encode(good),
                true,
            )
            .unwrap();
        service
            .stage_import_batch_chunk(
                &batch_id,
                1,
                0,
                &base64::engine::general_purpose::STANDARD.encode(bad),
                true,
            )
            .unwrap();
        let outcome = service.commit_import_batch(&batch_id).unwrap();
        assert_eq!(outcome.imported, 1);
        assert_eq!(outcome.failed, 1);
        let failed = outcome
            .items
            .iter()
            .find(|item| item.filename == "bad.pdf")
            .unwrap();
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.error_code.as_deref(), Some("E_DOCUMENT_TYPE"));
    }

    #[test]
    fn cancel_import_batch_refuses_traversal_and_unknown_batches() {
        let mut service = service();
        // Renderer-supplied traversal must never reach `remove_dir_all`.
        let traversal = service.cancel_import_batch("../../documents").unwrap_err();
        assert_eq!(traversal.code(), "E_BATCH_ID");
        let absolute = service
            .cancel_import_batch("IB-../../documents")
            .unwrap_err();
        assert_eq!(absolute.code(), "E_BATCH_ID");
        // A well-formed but unknown id fails on existence, not silently OK.
        assert!(
            service
                .cancel_import_batch(&format!("IB-{}", "0".repeat(32)))
                .is_err()
        );

        // A real batch still cancels through the validated path.
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let batch_id = service
            .begin_import_batch(
                job.id,
                vec![BatchFileMeta {
                    filename: "ayu.pdf".into(),
                    mime_type: "application/pdf".into(),
                    size_bytes: 10,
                }],
            )
            .unwrap();
        service.cancel_import_batch(&batch_id).unwrap();
        let batches = service.list_import_batches().unwrap();
        assert_eq!(
            batches.iter().find(|b| b.id == batch_id).unwrap().status,
            "cancelled"
        );
    }

    #[test]
    fn provider_config_is_validated_and_audited() {
        use crate::agent_helpers::SetProviderRequest;
        let mut service = service();
        let bad = SetProviderRequest {
            provider: "unknown".into(),
            base_url: None,
            model: "x".into(),
            api_key: Some("k".into()),
            consent: true,
        };
        assert!(service.set_provider_config(Some(bad)).is_err());
        // Consent is the explicit gate that replaced the password field.
        let no_consent = SetProviderRequest {
            provider: "openai".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            api_key: Some("k".into()),
            consent: false,
        };
        assert_eq!(
            service
                .set_provider_config(Some(no_consent))
                .unwrap_err()
                .code(),
            "E_PROVIDER_CONSENT"
        );
        let spoofed = SetProviderRequest {
            provider: "openai_compatible".into(),
            base_url: Some("http://127.0.0.1.evil.example/v1".into()),
            model: "test-model".into(),
            api_key: Some("k".into()),
            consent: true,
        };
        assert!(service.set_provider_config(Some(spoofed)).is_err());
        let good = SetProviderRequest {
            provider: "openai_compatible".into(),
            base_url: Some("https://api.example.com/v1".into()),
            model: "test-model".into(),
            api_key: Some("test-key".into()),
            consent: true,
        };
        let view = service.set_provider_config(Some(good)).unwrap().unwrap();
        assert_eq!(view.provider, "openai_compatible");
        assert!(view.has_key);
        assert!(service.provider_config().unwrap().is_some());
        assert!(
            service
                .audit_recent(10)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "provider.configured")
        );
        assert!(service.set_provider_config(None).unwrap().is_none());
        assert!(service.provider_config().unwrap().is_none());
        assert!(
            service
                .audit_recent(10)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "provider.cleared")
        );
        assert_eq!(
            service.test_provider_connection().unwrap_err().code(),
            "E_PROVIDER_NOT_CONFIGURED"
        );
    }

    #[test]
    fn provider_presets_are_modular_and_live_list_validates_offline() {
        let mut service = service();
        let presets = service.provider_presets().unwrap();
        assert!(presets.len() >= 4);
        for preset in &presets {
            let probe = hragents_agents::provider::ProviderConfig {
                provider: preset.provider.clone(),
                base_url: preset.base_url.clone(),
                model: preset.default_model.clone(),
                api_key_env: "HRAGENTS_PROVIDER_KEY".into(),
            };
            assert!(probe.validate().is_ok(), "preset {}", preset.id);
        }
        // No network in this test: empty key and unknown provider fail before dialing.
        assert_eq!(
            service
                .list_provider_models("openai", "", None)
                .unwrap_err()
                .code(),
            "E_PROVIDER_KEY"
        );
        assert_eq!(
            service
                .list_provider_models("telepathy", "k", None)
                .unwrap_err()
                .code(),
            "E_PROVIDER_CONFIG"
        );
    }

    #[test]
    fn provider_extraction_requires_server_config_and_writes_no_inline_document() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (_candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Budi Santoso".into(),
                email: Some("budi@example.com".into()),
                phone: None,
                source: "LinkedIn".into(),
                headline: Some("Backend engineer".into()),
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        let documents_before = service.store().query_count("documents").unwrap();
        let error = service
            .extract_with_provider(application.id, "This is a candidate CV.", rubric)
            .unwrap_err();
        assert_eq!(error.code(), "E_PROVIDER_NOT_CONFIGURED");
        assert_eq!(
            service.store().query_count("documents").unwrap(),
            documents_before,
            "a provider call must not create an inline document"
        );
        assert!(service.evaluation_for(application.id).unwrap().is_none());
    }

    #[test]
    fn ask_requires_a_provider_then_persists_and_clears() {
        use crate::agent_helpers::SetProviderRequest;
        let mut service = service();
        // Pure live LLM now: without Settings → Provider it fails cleanly.
        assert_eq!(
            service
                .ask_assistant("How many days of annual leave?")
                .unwrap_err()
                .code(),
            "E_PROVIDER_NOT_CONFIGURED"
        );
        service
            .set_provider_config(Some(SetProviderRequest {
                provider: "openai".into(),
                base_url: None,
                model: "gpt-4o-mini".into(),
                api_key: Some("test-key".into()),
                consent: true,
            }))
            .unwrap();
        let handler: crate::agent_helpers::AgentHandler =
            std::sync::Arc::new(|_system, _user| Ok("Twelve days.".to_owned()));
        let answer = service
            .ask_assistant_with_handler("How many days of annual leave?", handler)
            .unwrap();
        assert!(answer.matched);
        assert!(answer.provider_used);
        let history = service.ask_history().unwrap();
        assert_eq!(history.len(), 1);
        assert!(history[0].question.contains("annual leave"));
        assert_eq!(service.ask_clear().unwrap(), 1);
        assert!(service.ask_history().unwrap().is_empty());
    }

    #[test]
    fn ask_retention_purges_old_turns_and_audits_it() {
        use crate::agent_helpers::SetProviderRequest;
        let mut service = service();
        service
            .set_provider_config(Some(SetProviderRequest {
                provider: "openai".into(),
                base_url: None,
                model: "gpt-4o-mini".into(),
                api_key: Some("test-key".into()),
                consent: true,
            }))
            .unwrap();
        let handler: crate::agent_helpers::AgentHandler =
            std::sync::Arc::new(|_system, _user| Ok("Twelve days.".to_owned()));
        service
            .ask_assistant_with_handler("How many days of annual leave?", handler)
            .unwrap();
        assert_eq!(service.ask_history().unwrap().len(), 1);
        // Age both the operator question and the assistant answer.
        service
            .store()
            .execute_batch("UPDATE chat_messages SET created_at = 0;")
            .unwrap();
        assert_eq!(service.purge_ask_history().unwrap(), 2);
        assert!(service.ask_history().unwrap().is_empty());
        assert!(
            service
                .audit_recent(10)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "ask.retention_purged")
        );
    }

    #[test]
    fn payroll_preview_excludes_public_holidays_and_does_not_price_overtime() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .store_mut()
            .save_public_holiday(
                &hragents_core::calendar::PublicHoliday {
                    date: BusinessDate::parse("2026-11-26").unwrap(),
                    name: "Company holiday".into(),
                },
                UtcInstant::now(),
            )
            .unwrap();
        let shift = service
            .create_shift("Pagi", 480, 1020, 10, 0b0001_1111)
            .unwrap();
        service
            .record_checkin(
                employee.id,
                BusinessDate::parse("2026-11-25").unwrap(),
                480,
                1200,
                hragents_core::attendance::CheckinSource::Manual,
                None,
            )
            .unwrap();
        let preview = service
            .payroll_preview(BusinessDate::parse("2026-11-01").unwrap())
            .unwrap();
        let line = &preview.lines[0];
        assert_eq!(line.working_days, 20);
        assert!(line.proposed_overtime_minutes > 0);
        assert_eq!(line.input.overtime_minutes, 0);
        assert!(line.requires_confirmation);
        assert!(
            line.anomalies
                .iter()
                .any(|anomaly| anomaly.contains("overtime"))
        );
        let _ = shift;

        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let view = service
            .compute_payroll_from_preview(
                PayrollKind::Monthly,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    deduct_missing_checkin_x2: 0,
                    approved_overtime_minutes: line.proposed_overtime_minutes,
                    note: "manager approved the recorded overtime".into(),
                    ..PayrollDecision::default()
                }],
            )
            .unwrap();
        assert!(
            view.run.lines[0].overtime_pay.sen() > 0,
            "confirmed overtime must be priced"
        );
        let receipt = service.audit_recent(20).unwrap();
        assert!(receipt.iter().any(|entry| {
            entry.action == "payroll.computed"
                && entry
                    .payload
                    .to_string()
                    .contains("approved_overtime_minutes")
        }));
    }

    #[test]
    fn attendance_reports_exclude_public_holidays() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let shift = service
            .create_shift("Pagi", 480, 1020, 10, 0b0001_1111)
            .unwrap();
        service
            .store_mut()
            .save_public_holiday(
                &hragents_core::calendar::PublicHoliday {
                    date: BusinessDate::parse("2026-11-26").unwrap(),
                    name: "Company holiday".into(),
                },
                UtcInstant::now(),
            )
            .unwrap();

        let summary = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert_eq!(summary.workdays, 20);
        assert_eq!(summary.absent_days, 20);

        let findings = service
            .attendance_findings(employee.id, None, 2026, 11)
            .unwrap();
        assert!(findings.iter().any(|finding| {
            finding.kind == "absent" && finding.detail.contains("20 of 20 workdays")
        }));
        assert!(!findings.iter().any(|finding| {
            finding.kind == "absent" && finding.detail.contains("21 of 21 workdays")
        }));
    }

    #[test]
    fn attendance_summary_treats_approved_leave_as_excused() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let shift = service
            .create_shift("Pagi", 480, 1020, 10, 0b0001_1111)
            .unwrap();
        let leave_type = service.create_leave_type("Annual leave", 12).unwrap();
        service
            .set_leave_entitlement(employee.id, leave_type.id, 2026, 12)
            .unwrap();
        let request = service
            .record_leave(RecordLeaveInput {
                employee_id: employee.id,
                leave_type_id: leave_type.id,
                start_date: BusinessDate::parse("2026-11-02").unwrap(),
                end_date: BusinessDate::parse("2026-11-02").unwrap(),
                days_x2: 2,
                reason: "family event".into(),
                half_day_start: false,
                half_day_end: false,
            })
            .unwrap();
        service.decide_leave(request.request.id, true, "").unwrap();
        let summary = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert_eq!(summary.workdays, 21);
        assert_eq!(summary.absent_days, 20);
    }

    #[test]
    fn checkin_correction_and_deletion_are_audited_and_rescope_the_summary() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let shift = service
            .create_shift("Pagi", 480, 1020, 10, 0b0001_1111)
            .unwrap();
        let csv = "employee_no,date,in,out\nE-001,2026-11-02,09:30,17:30\n";
        service.import_attendance_csv(csv).unwrap();
        // A fat-fingered import is correctable; 08:00 removes the lateness.
        let before = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert!(before.late_minutes > 0);
        let checkin = service.list_checkins(employee.id, 2026, 11).unwrap()[0].clone();
        service
            .update_checkin(checkin.id, 480, 1020, Some("corrected entry".into()))
            .unwrap();
        let after = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert_eq!(after.late_minutes, 0);
        assert_eq!(after.overtime_minutes, 0);
        let recent = service.audit_recent(10).unwrap();
        assert!(
            recent
                .iter()
                .any(|entry| entry.action == "attendance.checkin_corrected")
        );
        service.delete_checkin(checkin.id).unwrap();
        assert!(
            service
                .list_checkins(employee.id, 2026, 11)
                .unwrap()
                .is_empty()
        );
        let recent = service.audit_recent(10).unwrap();
        assert!(
            recent
                .iter()
                .any(|entry| entry.action == "attendance.checkin_deleted")
        );
        let emptied = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert_eq!(emptied.present_days, 0);
    }

    #[test]
    fn attendance_csv_import_is_all_or_nothing() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let shift = service
            .create_shift("Pagi", 480, 1020, 10, 0b0001_1111)
            .unwrap();
        let csv =
            "employee_no,date,in,out\nE-001,2026-11-02,08:00,17:00\nE-001,2026-11-03,08:10,17:30\n";
        let outcome = service.import_attendance_csv(csv).unwrap();
        assert_eq!(outcome.imported, 2);
        let summary = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert_eq!(summary.present_days, 2);
        let bad = "employee_no,date,in,out\nE-001,2026-11-04,not-a-time,17:00\n";
        let outcome = service.import_attendance_csv(bad).unwrap();
        assert_eq!(outcome.imported, 0);
        assert!(!outcome.errors.is_empty());
        let summary = service
            .attendance_summary(employee.id, Some(shift.id), 2026, 11)
            .unwrap();
        assert_eq!(summary.present_days, 2);
    }

    #[test]
    fn payroll_command_requires_a_decision_for_attendance_advisories() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        assert!(preview.requires_confirmation);

        let error = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, vec![])
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_CONFIRMATION_REQUIRED");

        let view = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        assert_eq!(view.run.lines.len(), 1);

        let error = service
            .compute_payroll_from_preview(
                PayrollKind::Monthly,
                period,
                vec![PayrollDecision {
                    employee_id: employee.id,
                    deduct_missing_checkin_x2: preview.lines[0].missing_checkin_x2 + 1,
                    approved_overtime_minutes: 0,
                    note: "too many half-days".into(),
                    ..PayrollDecision::default()
                }],
            )
            .unwrap_err();
        assert_eq!(error.code(), "E_PAYROLL_DEDUCTION");
    }

    #[test]
    fn thr_requires_a_confirmed_policy_and_records_it() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: Money::from_rupiah(10_000_000).unwrap().sen(),
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        assert_eq!(preview.thr_policy, "no_absence_proration");
        assert!(!preview.thr_policy_confirmed);
        let decisions = confirm_zero(&preview);

        let error = service
            .compute_payroll_from_preview(PayrollKind::Thr, period, decisions.clone())
            .unwrap_err();
        assert_eq!(error.code(), "E_THR_POLICY_REQUIRED");

        service.reauth("correct horse battery staple").unwrap();
        service.set_thr_policy("prorate_by_absence").unwrap();
        service.set_thr_pph21_policy(true).unwrap();
        let preview = service.payroll_preview(period).unwrap();
        assert!(preview.thr_policy_confirmed);
        assert_eq!(preview.thr_policy, "prorate_by_absence");
        let review_error = service
            .compute_payroll_from_preview(PayrollKind::Thr, period, decisions.clone())
            .unwrap_err();
        assert_eq!(review_error.code(), "E_STATUTORY_REVIEW_REQUIRED");
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::Policy,
                subject_id: "thr_pph21".into(),
                scope: ReviewScope::ThrPolicy,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-THR-POLICY-CHANGED".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
        let view = service
            .compute_payroll_from_preview(PayrollKind::Thr, period, decisions)
            .unwrap();
        assert_eq!(view.run.kind, PayrollKind::Thr);
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "payroll.thr_policy_set")
        );
    }

    #[test]
    fn payroll_computes_blocks_on_missing_tables_and_approves_with_reauth() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input],
            )
            .unwrap();
        assert_eq!(view.blocking, 0);
        // Demo TER category A: 1.5% of 12,000,000 = 180,000 withheld.
        assert_eq!(view.run.totals.net, Money::from_rupiah(11_340_000).unwrap());
        service.reauth("correct horse battery staple").unwrap();
        let approved = service.approve_payroll(view.run.id).unwrap();
        assert_eq!(approved.status, hragents_core::payroll::RunStatus::Approved);
    }

    #[test]
    #[ignore = "release benchmark; run explicitly with --release --ignored"]
    fn payroll_1000_lines_under_two_seconds() {
        let mut service = service();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut inputs = Vec::with_capacity(1_000);
        for index in 0..1_000 {
            let mut employee = Employee::new(
                format!("E-{index:04}"),
                format!("Employee {index}"),
                "Engineer",
                "Product",
                BusinessDate::parse("2024-01-01").unwrap(),
                UtcInstant::now(),
            );
            employee.jkk_risk_class = Some(((index % 5) + 1) as u8);
            employee.dependents = (index % 4) as u8;
            service.store_mut().save_employee(&employee).unwrap();
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(8_000_000 + (index as i64 % 20) * 250_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(1_500_000).unwrap();
            input.service_months = 12 + (index % 60) as u32;
            input.working_days = 22;
            input.absence_days = (index % 3) as u32;
            inputs.push(input);
        }
        let started = std::time::Instant::now();
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                inputs,
            )
            .unwrap();
        let elapsed = started.elapsed();
        println!(
            "payroll_1000: {} lines, net {}, elapsed {:?}",
            view.run.lines.len(),
            view.run.totals.net,
            elapsed
        );
        assert_eq!(view.run.lines.len(), 1_000);
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "payroll 1,000 took {elapsed:?}, budget is 2s"
        );
    }

    /// Corporate-scale smoke (debug-friendly size): 2,000 employees must
    /// paginate, preview, and search without hydrating unbounded lists.
    /// The ignored 10k release benchmark below covers the full scale;
    /// this smaller always-on test guards regressions in CI time.
    #[test]
    fn directory_pagination_and_preview_scale_to_thousands() {
        let mut service = service();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let period = BusinessDate::parse("2026-11-01").unwrap();
        for index in 0..2_000_usize {
            let mut employee = Employee::new(
                format!("E-{index:05}"),
                format!("Employee {index:05}"),
                "Engineer",
                "Product",
                BusinessDate::parse("2024-01-01").unwrap(),
                UtcInstant::now(),
            );
            employee.jkk_risk_class = Some(((index % 5) + 1) as u8);
            employee.dependents = (index % 4) as u8;
            employee.ptkp_status = Some("TK/1".into());
            service.store_mut().save_employee(&employee).unwrap();
            service
                .store_mut()
                .save_compensation(
                    &hragents_core::compensation::Compensation::new(
                        employee.id,
                        BusinessDate::parse("2026-01-01").unwrap(),
                        Money::from_rupiah(8_000_000).unwrap(),
                        Money::from_rupiah(1_500_000).unwrap(),
                        Money::ZERO,
                        "scale-test".to_owned(),
                        UtcInstant::now(),
                    )
                    .unwrap(),
                )
                .unwrap();
        }

        // Paged directory: bounded pages tile the whole set exactly once.
        let mut seen = std::collections::BTreeSet::new();
        let mut offset = 0usize;
        loop {
            let page = service.list_employees_page(500, offset).unwrap();
            assert_eq!(page.limit, 500);
            for employee in &page.items {
                assert!(seen.insert(employee.id), "duplicate employee across pages");
            }
            offset += page.items.len();
            if page.items.is_empty() || offset >= page.total {
                assert_eq!(page.total, 2_000);
                break;
            }
        }
        assert_eq!(seen.len(), 2_000);

        // FTS search stays bounded.
        let hits = service.search_employees("Employee", 10).unwrap();
        assert_eq!(hits.len(), 10);

        // Preview over the full directory completes and prices everyone.
        let preview = service.payroll_preview(period).unwrap();
        assert_eq!(preview.lines.len(), 2_000);
    }

    #[test]
    #[ignore = "release benchmark; run explicitly with --release --ignored"]
    fn payroll_10000_lines_under_ten_seconds() {
        let mut service = service();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut inputs = Vec::with_capacity(10_000);
        for index in 0..10_000_usize {
            let mut employee = Employee::new(
                format!("E-{index:05}"),
                format!("Employee {index:05}"),
                "Engineer",
                "Product",
                BusinessDate::parse("2024-01-01").unwrap(),
                UtcInstant::now(),
            );
            employee.jkk_risk_class = Some(((index % 5) + 1) as u8);
            employee.dependents = (index % 4) as u8;
            service.store_mut().save_employee(&employee).unwrap();
            let mut input = PayrollInput::new(
                employee.id,
                employee.full_name.clone(),
                Money::from_rupiah(8_000_000 + (index as i64 % 20) * 250_000).unwrap(),
            );
            input.fixed_allowances = Money::from_rupiah(1_500_000).unwrap();
            input.service_months = 12 + (index % 60) as u32;
            input.working_days = 22;
            inputs.push(input);
        }
        let started = std::time::Instant::now();
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                inputs,
            )
            .unwrap();
        let elapsed = started.elapsed();
        println!(
            "payroll_10000: {} lines, net {}, elapsed {:?}",
            view.run.lines.len(),
            view.run.totals.net,
            elapsed
        );
        assert_eq!(view.run.lines.len(), 10_000);
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "payroll 10,000 took {elapsed:?}, budget is 10s"
        );
        // Paged summaries must not hydrate all 10k lines.
        let page = service.payroll_run_summaries_page(10, 0).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items.len(), 1);
    }

    #[test]
    fn payroll_export_can_be_cancelled_before_installing_a_file() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input],
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(view.run.id).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cancelled.xlsx");
        let error = service
            .export_payroll_xlsx_with_progress(view.run.id, &path, |_, _| {}, || true)
            .unwrap_err();
        assert_eq!(error.code(), "E_EXPORT");
        assert!(!path.exists());
    }

    #[test]
    fn statutory_review_gate_blocks_compute_but_preview_stays_available() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: BusinessDate::parse("2026-01-01").unwrap(),
                base_salary: 10_000_000 * 100,
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        for table in service.rate_tables().unwrap() {
            service
                .verify_rate_table(table.id, "test source: statutory regulation fixture")
                .unwrap();
        }
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        assert!(!preview.review_ready);
        assert!(preview.reviews.len() >= 7);
        let error = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap_err();
        assert_eq!(error.code(), "E_STATUTORY_REVIEW_REQUIRED");

        record_fixture_reviews(&mut service);
        let preview = service.payroll_preview(period).unwrap();
        assert!(preview.review_ready);
        assert!(preview.reviews.is_empty());
        assert!(
            service
                .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
                .is_ok()
        );
    }

    #[test]
    fn editing_a_reviewed_rate_table_invalidates_the_review() {
        let (mut service, _) = payroll_fixture();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let mut table = service
            .rate_tables()
            .unwrap()
            .into_iter()
            .find(|table| table.kind == RateTableKind::BpjsKesehatan)
            .unwrap();
        table.entries[0].employee_share_bp += 1;
        let saved = service.upsert_rate_table(table).unwrap();
        service
            .verify_rate_table(saved.id, "test source: edited table")
            .unwrap();
        let preview = service.payroll_preview(period).unwrap();
        assert!(!preview.review_ready);
        assert!(preview.reviews.iter().any(|issue| {
            issue.subject_id == saved.id.to_string()
                && issue.verified == Some(true)
                && !issue.reviewed
        }));
    }

    #[test]
    fn final_run_review_is_bound_to_the_computed_run_hash() {
        let (mut service, employee) = payroll_fixture();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let decisions = confirm_zero(&preview);
        let first = service
            .compute_payroll_from_preview(PayrollKind::Final, period, decisions.clone())
            .unwrap();
        let error = service.approve_payroll(first.run.id).unwrap_err();
        assert_eq!(error.code(), "E_STATUTORY_REVIEW_REQUIRED");
        review_final_run(&mut service, first.run.id);

        let mut changed = decisions;
        changed[0].bonus = 100_000 * 100;
        changed[0].note = "review-binding fixture".into();
        let second = service
            .compute_payroll_from_preview(PayrollKind::Final, period, changed)
            .unwrap();
        assert_ne!(first.run.content_hash(), second.run.content_hash());
        let error = service.approve_payroll(second.run.id).unwrap_err();
        assert_eq!(error.code(), "E_STATUTORY_REVIEW_REQUIRED");
        assert_eq!(service.employee(employee.id).unwrap().id, employee.id);
        service.approve_payroll(first.run.id).unwrap();
    }

    #[test]
    fn annual_report_export_requires_a_current_named_review() {
        let (mut service, _) = payroll_fixture();
        let period = BusinessDate::parse("2026-11-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let run = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(run.run.id).unwrap();
        let annual = service.annual_tax_reconciliation(2026).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1721-a1.xlsx");
        let error = service
            .export_annual_reconciliation(2026, &path)
            .unwrap_err();
        assert_eq!(error.code(), "E_STATUTORY_REVIEW_REQUIRED");
        assert!(!path.exists());

        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::AnnualReport,
                subject_id: "2026".into(),
                scope: ReviewScope::AnnualPph21,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-1721-A1".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
        let exported = service.export_annual_reconciliation(2026, &path).unwrap();
        assert_eq!(exported.report_hash, annual.content_hash());
        assert!(exported.bytes > 1_000);
        assert!(path.exists());
    }

    #[test]
    fn statutory_packet_exports_hash_and_signature_block() {
        let (mut service, _) = payroll_fixture();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("statutory-review.xlsx");
        let exported = service.export_statutory_review_packet(&path).unwrap();
        assert_eq!(exported.packet_hash.len(), 64);
        assert!(exported.xlsx_bytes > 1_000);
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&exported.json_path).unwrap()).unwrap();
        assert_eq!(json["packet_hash"], serde_json::json!(exported.packet_hash));
        assert_eq!(json["signature_block"]["reviewer_name"], "");
        assert!(json["tables"].as_array().unwrap().len() >= 7);
        assert!(path.exists());
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "statutory.packet_exported")
        );
        // The derived JSON sibling is not dialog-approved, so a second
        // export to the same packet name refuses instead of overwriting.
        assert!(service.export_statutory_review_packet(&path).is_err());
        let intact: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&exported.json_path).unwrap()).unwrap();
        assert_eq!(
            intact["packet_hash"],
            serde_json::json!(exported.packet_hash)
        );
    }

    #[test]
    fn payroll_export_writes_an_xlsx_packet() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.service_months = 30;
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-11-01").unwrap(),
                vec![input],
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(view.run.id).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("payroll-2026-11.xlsx");
        let size = service.export_payroll_xlsx(view.run.id, &path).unwrap();
        assert!(
            size > 1_000,
            "xlsx should have real content, got {size} bytes"
        );
        assert!(path.exists());
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "payroll.exported")
        );
    }

    #[test]
    fn compliance_retention_erasure_breach() {
        use hragents_core::compliance::{BreachSeverity, SubjectType};
        let mut service = service();
        let policies = service.seed_retention_policies().unwrap();
        assert!(policies.len() >= 5);

        // A candidate created today is not yet due.
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, _application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Eko Saputra".into(),
                email: None,
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let sweep = service.retention_sweep(BusinessDate::today()).unwrap();
        assert!(
            sweep
                .iter()
                .all(|item| item.subject_id != candidate.id.to_string()),
            "a fresh candidate must not be due"
        );

        // Erasure: request -> approve (reauth) -> execute purges the candidate.
        let request = service
            .create_erasure_request(
                SubjectType::Candidate,
                &candidate.id.to_string(),
                "candidate exercised their right to erasure",
            )
            .unwrap();
        assert!(service.execute_erasure(request.id).is_err());
        service.reauth("correct horse battery staple").unwrap();
        let approved = service.approve_erasure(request.id).unwrap();
        assert_eq!(format!("{:?}", approved.status), "Approved");
        service.reauth("correct horse battery staple").unwrap();
        let completed = service.execute_erasure(request.id).unwrap();
        assert_eq!(format!("{:?}", completed.status), "Completed");
        assert!(completed.decided_by.is_some(), "the approver must survive");
        assert!(
            completed.executed_by.is_some(),
            "the executor must be recorded"
        );
        assert!(service.candidate(candidate.id).is_err());

        // A hold blocks execution.
        let (candidate2, _application2) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Fitri Dewi".into(),
                email: None,
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        service
            .create_retention_hold(
                SubjectType::Candidate,
                &candidate2.id.to_string(),
                "tax audit",
                None,
            )
            .unwrap();
        let request2 = service
            .create_erasure_request(
                SubjectType::Candidate,
                &candidate2.id.to_string(),
                "candidate exercised their right to erasure",
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_erasure(request2.id).unwrap();
        service.reauth("correct horse battery staple").unwrap();
        assert!(service.execute_erasure(request2.id).is_err());
        assert_eq!(
            service
                .erasure_blockers(&candidate2.id.to_string())
                .unwrap()
                .len(),
            1
        );

        // Breach: report -> contain -> notify -> close.
        let breach = service
            .report_breach(
                "Lost laptop",
                "HR laptop left in a taxi; disk is encrypted",
                BreachSeverity::Medium,
            )
            .unwrap();
        let contained = service
            .contain_breach(&breach.id, "Remotely locked the device and rotated keys")
            .unwrap();
        assert_eq!(format!("{:?}", contained.status), "Contained");
        let notified = service.mark_breach_notified(&breach.id).unwrap();
        assert_eq!(format!("{:?}", notified.status), "Notified");
        let closed = service.close_breach(&breach.id).unwrap();
        assert_eq!(format!("{:?}", closed.status), "Closed");
        assert_eq!(service.list_breaches().unwrap().len(), 1);
    }

    #[test]
    fn employee_retention_blocks_holds_and_unresolved_payroll() {
        let (mut service, employee) = payroll_fixture();
        due_employee_policy(&mut service);
        let period = BusinessDate::parse("2026-01-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let run = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        mark_exited(
            &mut service,
            &employee,
            BusinessDate::parse("2026-01-31").unwrap(),
        );
        service
            .create_retention_hold(
                hragents_core::compliance::SubjectType::Employee,
                &employee.id.to_string(),
                "tax audit hold",
                None,
            )
            .unwrap();
        let preview = service.employee_retention_preview(employee.id).unwrap();
        assert!(!preview.eligible);
        assert!(
            preview
                .block_reasons
                .iter()
                .any(|reason| reason.contains("hold"))
        );
        assert!(
            preview
                .block_reasons
                .iter()
                .any(|reason| reason.contains("payroll"))
        );
        service.reauth("correct horse battery staple").unwrap();
        let error = service
            .anonymize_employee(AnonymizeEmployeeInput {
                employee_id: employee.id,
                confirmation: employee.employee_no.clone(),
                reason: "retention test".into(),
            })
            .unwrap_err();
        assert_eq!(error.code(), "E_EMPLOYEE_RETENTION_BLOCKED");

        let mut cancelled = service.store().payroll_run(run.run.id).unwrap();
        cancelled.status = hragents_core::payroll::RunStatus::Cancelled;
        service.store_mut().save_payroll_run(&cancelled).unwrap();
        let hold = service.list_retention_holds().unwrap().remove(0);
        service.release_retention_hold(&hold.id).unwrap();
        assert!(
            service
                .employee_retention_preview(employee.id)
                .unwrap()
                .eligible
        );
        service.reauth("correct horse battery staple").unwrap();
        let result = service
            .anonymize_employee(AnonymizeEmployeeInput {
                employee_id: employee.id,
                confirmation: employee.employee_no.clone(),
                reason: "retention test".into(),
            })
            .unwrap();
        assert!(
            result
                .employee
                .full_name
                .starts_with("Anonymized employee ")
        );
        assert!(result.employee.email.is_none());
        assert!(result.employee.bank_account.is_none());
        assert!(result.archive.is_none());
    }

    #[test]
    fn archive_and_anonymize_preserves_payroll_audit_and_encrypted_evidence() {
        let (mut service, employee) = payroll_fixture();
        due_employee_policy(&mut service);
        let period = BusinessDate::parse("2026-01-01").unwrap();
        let preview = service.payroll_preview(period).unwrap();
        let run = service
            .compute_payroll_from_preview(PayrollKind::Monthly, period, confirm_zero(&preview))
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_payroll(run.run.id).unwrap();
        let document = service
            .upload_document(
                DocumentOwnerType::Employee,
                &employee.id.to_string(),
                "identity.txt",
                "text/plain",
                b"Ayu Lestari identity evidence".to_vec(),
            )
            .unwrap();
        let document_path = service.store().document_path(document.id).unwrap();
        let audit_before = service.audit_verify().unwrap().entries;
        mark_exited(
            &mut service,
            &employee,
            BusinessDate::parse("2026-01-31").unwrap(),
        );
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("ayu.hrarchive");
        service.reauth("correct horse battery staple").unwrap();
        let result = service
            .archive_and_anonymize_employee(ArchiveEmployeeInput {
                employee_id: employee.id,
                path: archive_path.display().to_string(),
                passphrase: "correct horse battery staple".into(),
                passphrase_confirmation: "correct horse battery staple".into(),
                confirmation: employee.employee_no.clone(),
                reason: "statutory retention archive".into(),
            })
            .unwrap();
        assert!(archive_path.is_file());
        assert!(
            result
                .employee
                .full_name
                .starts_with("Anonymized employee ")
        );
        assert!(result.employee.email.is_none());
        assert!(result.employee.bank_name.is_none());
        assert_eq!(result.documents_queued, 1);
        assert!(!std::path::Path::new(&document_path).exists());
        assert!(
            service
                .store()
                .list_documents(DocumentOwnerType::Employee, &employee.id.to_string())
                .unwrap()
                .is_empty()
        );
        let payroll = service.store().payroll_run(run.run.id).unwrap();
        assert_eq!(payroll.lines[0].employee_name, "Ayu Lestari");
        assert!(service.audit_verify().unwrap().entries > audit_before);
        let archives = service.employee_archives(employee.id).unwrap();
        assert_eq!(archives.len(), 1);
        assert_eq!(
            archives[0].archive_sha256,
            result.archive.as_ref().unwrap().archive_sha256
        );
        let verification = service
            .verify_employee_archive(&archive_path, "correct horse battery staple")
            .unwrap();
        assert_eq!(verification.documents, 1);
        assert_eq!(verification.payroll_runs, 1);
        assert!(verification.audit_entries > 0);
        assert!(
            service
                .verify_employee_archive(&archive_path, "wrong passphrase")
                .is_err()
        );
    }

    #[test]
    fn retention_sweep_lists_exited_employees_after_the_policy_window() {
        let mut service = service();
        service.seed_retention_policies().unwrap();
        let employee = service.create_employee(employee_input()).unwrap();
        mark_exited(
            &mut service,
            &employee,
            BusinessDate::parse("2026-01-31").unwrap(),
        );
        let due = service
            .retention_sweep(BusinessDate::parse("2040-01-01").unwrap())
            .unwrap();
        assert!(due.iter().any(|item| {
            item.subject_type == "employee"
                && item.subject_id == employee.id.to_string()
                && item.action == "anonymize"
        }));
    }

    #[test]
    fn offboarding_and_policy_seed_roll_back_when_the_receipt_fails() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_retention BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .start_offboarding(employee.id, BusinessDate::parse("2026-12-31").unwrap())
                .is_err()
        );
        assert!(service.offboarding_for(employee.id).unwrap().is_none());
        assert!(service.seed_retention_policies().is_err());
        assert!(service.list_retention_policies().unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_retention;")
            .unwrap();
    }

    #[test]
    fn offer_decline_and_expiry_sweep_are_atomic() {
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (_, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Dimas Pratama".into(),
                email: Some("dimas@example.com".into()),
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        for stage in ["screening", "review", "interview", "offer"] {
            service.advance_application(application.id, stage).unwrap();
        }
        service.reauth("correct horse battery staple").unwrap();
        service
            .record_final_review(FinalReviewInput {
                application_id: application.id,
                documents_verified: true,
                evaluation_reviewed: true,
                user_approved: true,
                note: Some("final review lengkap untuk tawaran".into()),
            })
            .unwrap();
        let offer = service
            .create_offer(
                application.id,
                "Backend Engineer",
                Some(12_000_000 * 100),
                Some(BusinessDate::parse("2026-11-01").unwrap()),
                Some(BusinessDate::parse("2026-12-31").unwrap()),
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.approve_offer(offer.id).unwrap();
        service.send_offer(offer.id).unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_offer BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .decline_offer(offer.id, "declined after audit failure")
                .is_err()
        );
        assert_eq!(
            format!(
                "{:?}",
                service
                    .list_offers(Some(application.id))
                    .unwrap()
                    .into_iter()
                    .find(|item| item.id == offer.id)
                    .unwrap()
                    .status
            ),
            "Sent"
        );
        assert!(
            service
                .sweep_expired_offers(BusinessDate::parse("2027-01-01").unwrap())
                .is_err()
        );
        assert_eq!(
            format!(
                "{:?}",
                service
                    .list_offers(Some(application.id))
                    .unwrap()
                    .into_iter()
                    .find(|item| item.id == offer.id)
                    .unwrap()
                    .status
            ),
            "Sent"
        );
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_offer;")
            .unwrap();
    }

    #[test]
    fn retention_purge_rolls_back_rows_and_queues_blob_deletion_after_commit() {
        let mut service = service();
        service.seed_retention_policies().unwrap();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, _) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Eko Saputra".into(),
                email: None,
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: Some(DocumentInput {
                    filename: "eko.txt".into(),
                    mime_type: "text/plain".into(),
                    bytes: b"candidate evidence".to_vec(),
                    expires_on: None,
                    tags: Vec::new(),
                }),
            })
            .unwrap();
        let document = service
            .store()
            .list_documents(DocumentOwnerType::Candidate, &candidate.id.to_string())
            .unwrap()
            .remove(0);
        let document_path = service.store().document_path(document.id).unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service
            .store()
            .execute_batch(
                "CREATE TRIGGER audit_abort_purge BEFORE INSERT ON audit_log
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .unwrap();
        assert!(
            service
                .purge_retention_due(BusinessDate::parse("2040-01-01").unwrap())
                .is_err()
        );
        assert!(service.candidate(candidate.id).is_ok());
        assert!(std::path::Path::new(&document_path).exists());
        assert!(service.store().pending_effects().unwrap().is_empty());
        service
            .store()
            .execute_batch("DROP TRIGGER audit_abort_purge;")
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service
            .purge_retention_due(BusinessDate::parse("2040-01-01").unwrap())
            .unwrap();
        assert!(service.candidate(candidate.id).is_err());
        assert!(!std::path::Path::new(&document_path).exists());
        assert!(service.store().pending_effects().unwrap().is_empty());
    }

    #[test]
    fn hiring_comms_scheduling_offers_messages_feedback() {
        use hragents_core::hiring_comms::{MessageChannel, MessageKind};
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Dimas Pratama".into(),
                email: Some("dimas@example.com".into()),
                phone: None,
                source: "LinkedIn".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let slot = hragents_core::hiring_comms::InterviewSlot {
            starts_at: UtcInstant::now().plus_seconds(86_400),
            duration_minutes: 60,
            mode: hragents_core::hiring_comms::SlotMode::Remote,
            location: None,
        };
        let proposal = service
            .propose_schedule(application.id, vec![slot])
            .unwrap();
        let confirmed = service.confirm_schedule(proposal.id, 0).unwrap();
        assert_eq!(format!("{:?}", confirmed.status), "Confirmed");
        let ics = service.interview_ics(proposal.id).unwrap();
        assert!(ics.contains("BEGIN:VCALENDAR\r\n"));

        assert!(ics.contains("DTSTART:") && ics.contains("DTEND:"));
        assert!(
            !ics.contains("DURATION:PT30M"),
            "calendar uses explicit DTEND"
        );

        for stage in ["screening", "review", "interview", "offer"] {
            service.advance_application(application.id, stage).unwrap();
        }
        service.reauth("correct horse battery staple").unwrap();
        service
            .record_final_review(FinalReviewInput {
                application_id: application.id,
                documents_verified: true,
                evaluation_reviewed: true,
                user_approved: true,
                note: Some("final review lengkap untuk tawaran".into()),
            })
            .unwrap();
        let offer = service
            .create_offer(
                application.id,
                "Backend Engineer",
                Some(12_000_000 * 100),
                Some(BusinessDate::parse("2026-12-01").unwrap()),
                None,
            )
            .unwrap();
        assert_eq!(format!("{:?}", offer.status), "Draft");
        // Approval needs a fresh re-auth; the fixture session logged in recently.
        service.reauth("correct horse battery staple").unwrap();
        let offer = service.approve_offer(offer.id).unwrap();
        service.generate_offer_letter(offer.id).unwrap();
        let offer = service.send_offer(offer.id).unwrap();
        assert_eq!(format!("{:?}", offer.status), "Sent");
        let accepted = service
            .sign_and_accept_offer(offer.id, "Dimas Pratama", true)
            .unwrap();
        assert_eq!(format!("{:?}", accepted.status), "Accepted");
        let hired = service.onboard_accepted_offer(offer.id).unwrap();
        assert_eq!(hired.full_name, "Dimas Pratama");
        assert_eq!(hired.job_title, "Backend Engineer");
        assert_eq!(
            service
                .compensation_for(hired.id, BusinessDate::parse("2026-12-01").unwrap())
                .unwrap()
                .expect("offer salary becomes compensation")
                .base_salary,
            Money::from_rupiah(12_000_000).unwrap()
        );
        assert_eq!(service.list_contracts(Some(hired.id)).unwrap().len(), 1);
        let again = service.onboard_accepted_offer(offer.id).unwrap();
        assert_eq!(
            again.id, hired.id,
            "onboarding an accepted offer is idempotent"
        );
        assert!(
            service.onboarding_for(hired.id).unwrap().is_some(),
            "the hire gets an onboarding plan"
        );

        let message = service
            .draft_message(
                candidate.id,
                Some(application.id),
                MessageKind::Interview,
                MessageChannel::Email,
                Some("Interview invitation".into()),
                "We would like to invite you to interview next week.",
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        let queued = service.queue_message(message.id).unwrap();
        assert_eq!(format!("{:?}", queued.status), "Queued");
        let sent = service.mark_message_sent(message.id).unwrap();
        assert_eq!(format!("{:?}", sent.status), "Sent");
        let inbound = service
            .record_inbound_reply(candidate.id, Some(application.id), "Thursday works for me.")
            .unwrap();
        assert_eq!(format!("{:?}", inbound.direction), "Inbound");

        // Feedback needs an evaluation with evidence: evaluate from text.
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        service
            .evaluate_from_text(
                application.id,
                "Built a Rust ingestion pipeline handling 2M events per day. Reduced p99 latency.",
                rubric,
            )
            .unwrap();
        let report = service.generate_feedback(application.id).unwrap();
        assert!(!report.summary.is_empty());
        assert!(service.feedback_for(application.id).unwrap().is_some());

        let stored = service.list_offers(Some(application.id)).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(
            service.list_messages(Some(application.id)).unwrap().len(),
            2
        );
        assert_eq!(
            service
                .list_schedule_proposals(Some(application.id))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn extract_from_uploaded_document_scores_with_parser_label() {
        use hragents_core::people::DocumentOwnerType;
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Tono Pradana".into(),
                email: None,
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let document = service
            .upload_document(
                DocumentOwnerType::Candidate,
                &candidate.id.to_string(),
                "cv.txt",
                "text/plain",
                b"Built a Rust ingestion pipeline handling 2M events per day. Reduced p99 latency."
                    .to_vec(),
            )
            .unwrap();
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        let view = service
            .extract_and_evaluate(application.id, document.id, rubric)
            .unwrap();
        assert!(view.evaluation.overall_bp > 0);
        // One evidence sentence per dimension here: sentence 1 evidences
        // skills, sentence 2 evidences impact. (Generic verbs no longer
        // manufacture cross-dimension evidence for every dimension.)
        assert_eq!(view.evaluation.evidence.len(), 2);
        let actions: Vec<String> = service
            .audit_recent(20)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"candidate.extracted".to_owned()));
    }

    #[test]
    fn extract_rejects_document_of_another_candidate() {
        use hragents_core::people::DocumentOwnerType;
        let mut service = service();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (_candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Udin Saleh".into(),
                email: None,
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        let stranger = service.create_employee(employee_input()).unwrap();
        let document = service
            .upload_document(
                DocumentOwnerType::Employee,
                &stranger.id.to_string(),
                "note.txt",
                "text/plain",
                b"not the candidate's file".to_vec(),
            )
            .unwrap();
        let rubric = Rubric {
            id: "backend-v1".into(),
            name: "Backend".into(),
            dimensions: vec![Dimension {
                key: "skills".into(),
                label: "Skills".into(),
                weight_bp: 10_000,
            }],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        assert!(
            service
                .extract_and_evaluate(application.id, document.id, rubric)
                .is_err()
        );
    }

    #[test]
    fn document_upload_preview_and_verify() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let document = service
            .upload_document(
                DocumentOwnerType::Employee,
                &employee.id.to_string(),
                "ktp.txt",
                "text/plain",
                b"KTP number 1234".to_vec(),
            )
            .unwrap();
        assert_eq!(document.size_bytes, 15);
        assert_eq!(document.status, DocumentStatus::Pending);
        let documents = service
            .list_documents(DocumentOwnerType::Employee, &employee.id.to_string())
            .unwrap();
        assert_eq!(documents.len(), 1);
        let (viewed, bytes) = service.read_document(document.id).unwrap();
        assert_eq!(viewed.filename, "ktp.txt");
        assert_eq!(bytes, b"KTP number 1234");
        let verified = service.verify_document(document.id).unwrap();
        assert_eq!(verified.status, DocumentStatus::Verified);
        let actions: Vec<String> = service
            .audit_recent(20)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"document.uploaded".to_owned()));
        assert!(actions.contains(&"document.viewed".to_owned()));
        assert!(actions.contains(&"document.verified".to_owned()));
    }

    #[test]
    fn growth_cycle_assignments_and_goals() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let cycle = service
            .create_review_cycle(
                "2026 H2",
                BusinessDate::parse("2026-07-01").unwrap(),
                BusinessDate::parse("2026-12-31").unwrap(),
            )
            .unwrap();
        let cycle = service.set_review_cycle_status(cycle.id, true).unwrap();
        assert_eq!(format!("{:?}", cycle.status), "Active");
        let assignment = service
            .create_review_assignment(cycle.id, employee.id, "Ayu", None)
            .unwrap();
        service.send_review_assignment(assignment.id).unwrap();
        let answers = BTreeMap::from([
            (
                "outcomes".to_owned(),
                hragents_core::growth::ReviewAnswer {
                    text: Some("Shipped the desktop migration".into()),
                    ..Default::default()
                },
            ),
            (
                "collaboration".to_owned(),
                hragents_core::growth::ReviewAnswer {
                    rating: Some(4),
                    ..Default::default()
                },
            ),
        ]);
        service
            .submit_review_response(assignment.id, answers)
            .unwrap();
        let summarized = service.summarize_review(assignment.id).unwrap();
        assert_eq!(format!("{:?}", summarized.status), "Summarized");
        assert_eq!(
            service
                .list_review_assignments(Some(cycle.id))
                .unwrap()
                .len(),
            1
        );

        let goal = service
            .create_goal(employee.id, "Ship the desktop beta")
            .unwrap();
        let goal = service.update_goal_progress(goal.id, 4_000).unwrap();
        assert_eq!(goal.progress_bp, 4_000);
        assert_eq!(service.list_goals(Some(employee.id)).unwrap().len(), 1);
    }

    #[test]
    fn payroll_maker_cannot_self_approve_and_supersede_frees_period() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(8_000_000).unwrap(),
        );
        input.working_days = 22;
        input.service_months = 12;
        let view = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-03-01").unwrap(),
                vec![input],
            )
            .unwrap();
        let run_id = view.run.id;
        // computed_by is stamped with the computing operator.
        assert!(view.run.computed_by.is_some());

        // Add a second active operator: maker–checker now binds.
        service.reauth("correct horse battery staple").unwrap();
        service
            .create_operator(
                "Second HR",
                "second",
                "second operator password",
                Role::HrOperator,
            )
            .unwrap();
        service.logout().ok();
        service
            .login("rina", "correct horse battery staple")
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        let err = service.approve_payroll(run_id).unwrap_err();
        assert_eq!(err.code(), "E_SELF_APPROVAL");

        // The second operator can approve.
        service.logout().ok();
        service.login("second", "second operator password").unwrap();
        service.reauth("second operator password").unwrap();
        let approved = service.approve_payroll(run_id).unwrap();
        assert_eq!(format!("{:?}", approved.status), "Approved");

        // Supersede (reauth + reason) frees the period for a corrected run.
        service.reauth("second operator password").unwrap();
        let superseded = service
            .supersede_payroll(run_id, "correction: wrong overtime basis")
            .unwrap();
        assert_eq!(format!("{:?}", superseded.status), "Superseded");
        let stored = service.store.payroll_run(run_id).unwrap();
        assert_eq!(format!("{:?}", stored.status), "Superseded");

        // A fresh compute for the same period is no longer blocked.
        let mut input2 = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(8_500_000).unwrap(),
        );
        input2.working_days = 22;
        input2.service_months = 12;
        let recomputed = service
            .compute_payroll(
                PayrollKind::Monthly,
                BusinessDate::parse("2026-03-01").unwrap(),
                vec![input2],
            )
            .unwrap();
        assert_ne!(recomputed.run.id, run_id);
    }

    #[test]
    fn payroll_input_rejects_negative_leave_and_huge_overtime() {
        let mut input = PayrollInput::new(
            hragents_core::ids::EmployeeId::new(),
            "X".to_owned(),
            Money::from_rupiah(1_000_000).unwrap(),
        );
        input.working_days = 22;
        input.unused_leave_days_x2 = -4;
        assert!(input.validate().is_err());
        input.unused_leave_days_x2 = 0;
        input.overtime_minutes = 999_999;
        assert!(input.validate().is_err());
    }

    #[test]
    fn offboarding_requires_all_steps_and_final_pay() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let plan = service
            .start_offboarding(employee.id, BusinessDate::parse("2026-12-31").unwrap())
            .unwrap();
        assert_eq!(plan.steps.len(), 5);
        for key in ["handover", "assets", "access", "exit", "final_pay"] {
            service.complete_offboarding_step(employee.id, key).unwrap();
        }
        assert!(service.finish_offboarding(employee.id).is_err());
        service
            .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
            .unwrap();
        verify_all_rates(&mut service);
        let mut input = PayrollInput::new(
            employee.id,
            employee.full_name.clone(),
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.working_days = 22;
        input.service_months = 18;
        let view = service
            .compute_payroll(
                PayrollKind::Final,
                BusinessDate::parse("2026-12-01").unwrap(),
                vec![input],
            )
            .unwrap();
        review_final_run(&mut service, view.run.id);
        service.approve_payroll(view.run.id).unwrap();
        service
            .record_offboarding_final_pay(employee.id, view.run.id)
            .unwrap();
        let finished = service.finish_offboarding(employee.id).unwrap();
        assert_eq!(format!("{:?}", finished.status), "Completed");
        // Regression: finishing offboarding must exit the employee, or
        // payroll preview keeps paying a leaver forever.
        let exited = service.store.employee(employee.id).unwrap();
        assert_eq!(format!("{:?}", exited.status), "Exited");
        assert_eq!(
            exited.end_date,
            Some(BusinessDate::parse("2026-12-31").unwrap())
        );
    }

    #[test]
    fn document_request_lifecycle() {
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let request = service
            .create_document_request(
                employee.id,
                "KTP",
                Some(BusinessDate::parse("2026-11-10").unwrap()),
            )
            .unwrap();
        let document = Document {
            id: DocumentId::new(),
            owner_type: DocumentOwnerType::Employee,
            owner_id: employee.id.to_string(),
            filename: "ktp.pdf".into(),
            mime_type: "application/pdf".into(),
            sha256: "a".repeat(64),
            size_bytes: 1024,
            status: DocumentStatus::Pending,
            expires_on: None,
            uploaded_at: UtcInstant::now(),
            verified_at: None,
            verified_by: None,
            rejection_reason: None,
            tags: vec![],
        };
        service
            .store_mut()
            .save_document(&document, "documents/ktp.pdf")
            .unwrap();
        let request = service
            .attach_document_request(request.id, document.id)
            .unwrap();
        assert_eq!(format!("{:?}", request.status), "Uploaded");
        let request = service.verify_document_request(request.id).unwrap();
        assert_eq!(format!("{:?}", request.status), "Verified");
        assert_eq!(
            service
                .list_document_requests(Some(employee.id))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn reminders_surface_overdue_and_outbox_lists_queued() {
        use hragents_core::approvals::{ApprovalKind, ApprovalRequest};
        let mut service = service();
        let employee = service.create_employee(employee_input()).unwrap();
        let mut approval = ApprovalRequest::new(
            ApprovalKind::Document,
            "Verify KTP",
            "stale",
            "document",
            "d1",
            UtcInstant::now(),
        );
        approval.due_on = Some(BusinessDate::parse("2026-10-01").unwrap());
        service.create_approval(approval).unwrap();
        let reminders = service.reminders().unwrap();
        assert!(reminders.iter().any(|item| item.kind == "approval_overdue"));

        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "Wulan Sari".into(),
                email: None,
                phone: None,
                source: "Referral".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        assert!(service.outbox_pending().unwrap().is_empty());
        let message = service
            .draft_message(
                candidate.id,
                Some(application.id),
                hragents_core::hiring_comms::MessageKind::Interview,
                hragents_core::hiring_comms::MessageChannel::Email,
                Some("Interview".into()),
                "We would like to invite you to interview next week.",
            )
            .unwrap();
        service.reauth("correct horse battery staple").unwrap();
        service.queue_message(message.id).unwrap();
        let pending = service.outbox_pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, message.id);
        let _ = employee;
    }

    #[test]
    fn poll_replies_is_explicit_when_unconfigured() {
        let mut service = service();
        assert!(matches!(
            service.poll_replies(),
            Err(AppError::Domain(DomainError::Validation {
                code: "E_IMAP_NOT_CONFIGURED",
                ..
            }))
        ));
    }

    #[test]
    fn backup_and_search() {
        let mut service = service();
        service.create_employee(employee_input()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.db");
        assert!(service.backup(&path).unwrap() > 0);
        let hits = service.search("Ayu").unwrap();
        assert_eq!(hits.hits.len(), 1);
        assert!(!hits.truncated);
        assert_eq!(hits.hits[0].kind, "employee");
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn import_employees_dry_run_then_commit_is_idempotent() {
        use crate::import;
        use std::io::Write;

        let fixture = include_str!("../tests/fixtures/import_demo.json");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("export.json");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(fixture.as_bytes())
            .unwrap();

        // Dry-run validates and reports without touching the database.
        let probe = AppService::open_in_memory().unwrap();
        let outcome = import::dry_run(probe.store(), &file).unwrap();
        assert!(!outcome.committed);
        for table in &outcome.tables {
            assert!(
                table.errors.is_empty(),
                "{}: {:?}",
                table.table,
                table.errors
            );
        }
        let employees = outcome
            .tables
            .iter()
            .find(|table| table.table == "employees")
            .unwrap();
        assert_eq!(employees.rows, 3);
        let policies = outcome
            .tables
            .iter()
            .find(|table| table.table == "leave_policies")
            .unwrap();
        assert_eq!(policies.rows, 2);
        let requests = outcome
            .tables
            .iter()
            .find(|table| table.table == "leave_requests")
            .unwrap();
        assert_eq!(requests.rows, 2);
        let payroll = outcome
            .tables
            .iter()
            .find(|table| table.table == "payroll_runs")
            .unwrap();
        assert_eq!(payroll.rows, 4);
        assert_eq!(outcome.non_final_skipped, 1);
        let audit_table = outcome
            .tables
            .iter()
            .find(|table| table.table == "audit_log")
            .unwrap();
        assert_eq!(audit_table.rows, 3);
        assert!(
            outcome
                .skipped_tables
                .iter()
                .any(|table| table.table == "approvals")
        );

        // Commit into a fresh encrypted database.
        let db = dir.path().join("hragents.db");
        let key = hragents_store::keyfile::generate_key().unwrap();
        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        let outcome = import::commit(
            service.store_mut(),
            &file,
            "test-fixture",
            &hragents_core::audit::AuditActor::system("test-fixture"),
        )
        .unwrap();
        assert!(outcome.committed);
        assert_eq!(outcome.managers_linked, 2);
        assert_eq!(outcome.managers_unresolved, 0);
        assert!(!outcome.already_imported);

        let list = service.store().list_employees().unwrap();
        assert_eq!(list.len(), 3);
        let by_no: std::collections::BTreeMap<_, _> = list
            .iter()
            .map(|employee| (employee.employee_no.as_str(), employee))
            .collect();
        assert_eq!(by_no["E-001"].full_name, "Rina Kartika");
        assert_eq!(by_no["E-001"].org_unit, "Product");
        assert_eq!(by_no["E-002"].org_unit, "Product");
        assert_eq!(by_no["E-003"].org_unit, "Design");
        assert!(by_no["E-001"].manager_id.is_none());
        assert_eq!(by_no["E-002"].manager_id, Some(by_no["E-001"].id));
        assert_eq!(by_no["E-003"].manager_id, Some(by_no["E-001"].id));
        assert_eq!(outcome.drafts_skipped, 0);
        let stored_types = service.store().list_leave_types().unwrap();
        assert_eq!(stored_types.len(), 2);
        let annual = stored_types
            .iter()
            .find(|leave_type| leave_type.name == "Annual leave")
            .unwrap();
        assert_eq!(annual.annual_quota_x2, 24);
        assert_eq!(annual.carry_over_max_x2, 12);
        assert!(!annual.requires_attachment);
        let sick = stored_types
            .iter()
            .find(|leave_type| leave_type.name == "Sick leave")
            .unwrap();
        assert_eq!(sick.annual_quota_x2, 0);
        assert!(sick.requires_attachment);
        let stored_requests = service.store().list_leave_requests(None).unwrap();
        assert_eq!(stored_requests.len(), 2);
        let approved = stored_requests
            .iter()
            .find(|request| request.status == hragents_core::leave::LeaveStatus::Approved)
            .unwrap();
        assert_eq!(approved.days_x2, 4);
        assert_eq!(approved.leave_type_id, annual.id);
        assert_eq!(approved.employee_id, by_no["E-002"].id);
        assert!(
            service
                .store()
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "leave.imported")
        );
        let stored_runs = service.store().list_payroll_runs().unwrap();
        assert_eq!(stored_runs.len(), 1);
        assert_eq!(
            stored_runs[0].status,
            hragents_core::payroll::RunStatus::Approved
        );
        assert_eq!(stored_runs[0].lines.len(), 2);
        assert_eq!(
            stored_runs[0].totals.net,
            hragents_core::money::Money::from_rupiah(8260000 + 11520000).unwrap()
        );
        let names: Vec<&str> = stored_runs[0]
            .lines
            .iter()
            .map(|line| line.employee_name.as_str())
            .collect();
        assert!(names.contains(&"Dimas Pratama"));
        assert!(names.contains(&"Sari Wulandari"));
        assert!(
            service
                .store()
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "payroll.imported")
        );
        let entries = service.store().audit_entries().unwrap();
        let imported: Vec<_> = entries
            .iter()
            .filter(|entry| {
                entry.action != "audit.imported"
                    && entry.action != "payroll.imported"
                    && entry.action != "leave.imported"
                    && entry.action != "employees.imported"
            })
            .collect();
        assert_eq!(imported.len(), 3);
        // Re-chained history verifies natively and keeps every original fact.
        assert!(service.store().verify_audit().is_ok());
        assert_eq!(imported[0].action, "employee.created");
        assert_eq!(imported[0].subject_type, "employee");
        assert_eq!(
            imported[0].actor.display_name.as_deref(),
            Some("Rina Kartika")
        );
        assert_eq!(
            imported[0].created_at.to_string(),
            "2025-07-01T09:00:00.000Z"
        );
        let original = &imported[0].payload["audit_import"];
        assert_eq!(
            original["original_action"],
            serde_json::Value::String("employee.created".into())
        );
        assert_eq!(
            original["original_entry_hash"],
            serde_json::Value::String(
                "12249772cebb63142aecdb2c3299a637a7209c3fe1bf216164e293b2a4d2cdc4".into()
            )
        );
        assert_eq!(original["original_prev_hash"], serde_json::Value::Null);
        assert!(
            service
                .store()
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "audit.imported")
        );
        assert!(
            service
                .store()
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "employees.imported")
        );

        // Re-running the same file is a no-op.
        let again = import::commit(
            service.store_mut(),
            &file,
            "test-fixture",
            &hragents_core::audit::AuditActor::system("test-fixture"),
        )
        .unwrap();
        assert!(again.already_imported);
        assert!(!again.committed);
        assert_eq!(service.store().list_employees().unwrap().len(), 3);
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn import_rejects_tampered_totals_and_dangling_lines() {
        use crate::import;
        use std::io::Write;

        let fixture = include_str!("../tests/fixtures/import_demo.json");
        // Tamper with a line amount so the stored total no longer reconciles.
        let mut document: serde_json::Value = serde_json::from_str(fixture).unwrap();
        let lines = document
            .get_mut("data")
            .unwrap()
            .get_mut("payroll_lines")
            .unwrap()
            .get_mut("rows")
            .unwrap()
            .as_array_mut()
            .unwrap();
        lines[0]["gross"] = serde_json::Value::String("99999999".into());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tampered.json");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(serde_json::to_string(&document).unwrap().as_bytes())
            .unwrap();
        let probe = AppService::open_in_memory().unwrap();
        let outcome = import::dry_run(probe.store(), &file).unwrap();
        assert!(!outcome.committed);
        let table = outcome
            .tables
            .iter()
            .find(|table| table.table == "payroll_runs")
            .unwrap();
        assert_eq!(table.errors.len(), 1);
        assert!(table.errors[0].contains("fails reconciliation"));

        // Lines pointing at a run that is not in the export.
        let mut document: serde_json::Value = serde_json::from_str(fixture).unwrap();
        let lines = document
            .get_mut("data")
            .unwrap()
            .get_mut("payroll_lines")
            .unwrap()
            .get_mut("rows")
            .unwrap()
            .as_array_mut()
            .unwrap();
        lines[0]["run_id"] =
            serde_json::Value::String("00000000-0000-4000-8000-000000000099".into());
        let file = dir.path().join("dangling.json");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(serde_json::to_string(&document).unwrap().as_bytes())
            .unwrap();
        let outcome = import::dry_run(probe.store(), &file).unwrap();
        let table = outcome
            .tables
            .iter()
            .find(|table| table.table == "payroll_runs")
            .unwrap();
        assert_eq!(table.errors.len(), 1);
        assert!(table.errors[0].contains("unknown run"));

        let db = dir.path().join("hragents.db");
        let key = hragents_store::keyfile::generate_key().unwrap();
        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        for name in ["tampered.json", "dangling.json"] {
            let refused = import::commit(
                service.store_mut(),
                &dir.path().join(name),
                "bad",
                &hragents_core::audit::AuditActor::system("test-fixture"),
            )
            .unwrap();
            assert!(!refused.committed);
        }
        assert_eq!(service.store().query_count("payroll_runs").unwrap(), 0);
        assert_eq!(service.store().query_count("employees").unwrap(), 0);
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn import_rejects_audit_rows_with_bad_actor_or_timestamp() {
        use crate::import;
        use std::io::Write;

        let fixture = include_str!("../tests/fixtures/import_demo.json");
        let mut document: serde_json::Value = serde_json::from_str(fixture).unwrap();
        let rows = document
            .get_mut("data")
            .unwrap()
            .get_mut("audit_log")
            .unwrap()
            .get_mut("rows")
            .unwrap()
            .as_array_mut()
            .unwrap();
        rows[0]["actor"] = serde_json::Value::String("not-an-actor".into());
        rows[1]["created_at"] = serde_json::Value::String("yesterday".into());
        rows[2]["entry_id"] = serde_json::Value::String("not-a-uuid".into());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bad-audit.json");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(serde_json::to_string(&document).unwrap().as_bytes())
            .unwrap();

        let probe = AppService::open_in_memory().unwrap();
        let outcome = import::dry_run(probe.store(), &file).unwrap();
        assert!(!outcome.committed);
        let table = outcome
            .tables
            .iter()
            .find(|table| table.table == "audit_log")
            .unwrap();
        assert_eq!(table.errors.len(), 3);

        let db = dir.path().join("hragents.db");
        let key = hragents_store::keyfile::generate_key().unwrap();
        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        let refused = import::commit(
            service.store_mut(),
            &file,
            "bad-audit",
            &hragents_core::audit::AuditActor::system("test-fixture"),
        )
        .unwrap();
        assert!(!refused.committed);
        assert_eq!(service.store().query_count("audit_log").unwrap(), 0);
    }

    #[test]
    fn diagnostic_bundle_carries_no_pii() {
        let mut service = service();
        service.create_employee(employee_input()).unwrap();
        let bundle = AppService::diagnostic_bundle(service.store()).unwrap();
        let text = serde_json::to_string(&bundle).unwrap();
        // The fixture data above contains real-looking PII; none of it may
        // cross the support boundary.
        for secret in [
            "Ayu Lestari",
            "ayu@example.com",
            "1234567890",
            "Rina",
            "Nusantara Labs",
        ] {
            assert!(!text.contains(secret), "bundle leaks {secret:?}");
        }
        assert_eq!(bundle["tables"]["employees"], serde_json::Value::from(1));
        assert_eq!(
            bundle["schema_version"],
            serde_json::Value::from(hragents_store::SCHEMA_VERSION)
        );
        assert_eq!(bundle["integrity"], serde_json::Value::from("ok"));
        assert!(bundle["audit"]["entries"].as_u64().unwrap() >= 2);
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn import_rejects_employee_with_dangling_org_unit() {
        use crate::import;
        use std::io::Write;

        let document = serde_json::json!({
            "manifest": {"format": "hragents-export/1"},
            "data": {
                "org_units": {
                    "count": 1,
                    "rows": [{"id": "11111111-1111-4111-8111-111111111111", "name": "Product"}],
                },
                "employees": {
                    "count": 1,
                    "rows": [{
                        "id": "22222222-2222-4222-8222-222222222222",
                        "employee_number": "E-900",
                        "full_name": "No Org Nora",
                        "job_title": "Analyst",
                        "org_unit_id": "00000000-0000-4000-8000-000000000099",
                        "status": "active",
                        "hire_date": "2024-05-01",
                    }],
                },
            },
        });
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("no-org.json");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(serde_json::to_string(&document).unwrap().as_bytes())
            .unwrap();

        let probe = AppService::open_in_memory().unwrap();
        let outcome = import::dry_run(probe.store(), &file).unwrap();
        let table = outcome
            .tables
            .iter()
            .find(|table| table.table == "employees")
            .unwrap();
        assert_eq!(table.errors.len(), 1);
        assert!(
            table.errors[0].contains("org unit"),
            "unexpected error: {}",
            table.errors[0]
        );
        let db = dir.path().join("hragents.db");
        let key = hragents_store::keyfile::generate_key().unwrap();
        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        let refused = import::commit(
            service.store_mut(),
            &file,
            "no-org",
            &hragents_core::audit::AuditActor::system("test-fixture"),
        )
        .unwrap();
        assert!(!refused.committed);
        assert_eq!(service.store().query_count("employees").unwrap(), 0);
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn import_rejects_bad_rows_without_writing() {
        use crate::import;
        use std::io::Write;

        let fixture = include_str!("../tests/fixtures/import_demo.json");
        let mut document: serde_json::Value = serde_json::from_str(fixture).unwrap();
        let employees = document
            .get_mut("data")
            .unwrap()
            .get_mut("employees")
            .unwrap()
            .get_mut("rows")
            .unwrap()
            .as_array_mut()
            .unwrap();
        employees[0]["status"] = serde_json::Value::String("superstar".into());
        employees[2].as_object_mut().unwrap().remove("hire_date");
        let requests = document
            .get_mut("data")
            .unwrap()
            .get_mut("leave_requests")
            .unwrap()
            .get_mut("rows")
            .unwrap()
            .as_array_mut()
            .unwrap();
        requests[0]["status"] = serde_json::Value::String("eventually".into());

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bad-export.json");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(serde_json::to_string(&document).unwrap().as_bytes())
            .unwrap();

        let probe = AppService::open_in_memory().unwrap();
        let outcome = import::dry_run(probe.store(), &file).unwrap();
        assert!(!outcome.committed);
        let table = outcome
            .tables
            .iter()
            .find(|table| table.table == "employees")
            .unwrap();
        assert_eq!(table.errors.len(), 2);
        let leave_table = outcome
            .tables
            .iter()
            .find(|table| table.table == "leave_requests")
            .unwrap();
        assert_eq!(leave_table.errors.len(), 2);
        eprintln!(
            "leave errors: {leave_table_errors:?}",
            leave_table_errors = leave_table.errors
        );
        assert!(
            leave_table
                .errors
                .iter()
                .any(|error| error.contains("unknown status")),
            "bogus status must be reported"
        );
        assert!(
            leave_table
                .errors
                .iter()
                .any(|error| error.contains("neither the database nor this import")),
            "dangling employee reference must be reported"
        );

        let db = dir.path().join("hragents.db");
        let key = hragents_store::keyfile::generate_key().unwrap();
        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        let before = service.store().query_count("employees").unwrap();
        let refused = import::commit(
            service.store_mut(),
            &file,
            "bad-fixture",
            &hragents_core::audit::AuditActor::system("test-fixture"),
        )
        .unwrap();
        assert!(!refused.committed);
        assert!(!refused.tables.is_empty());
        assert_eq!(service.store().query_count("employees").unwrap(), before);
    }

    #[cfg(all(feature = "sqlcipher", windows))]
    #[test]
    fn audit_anchor_partial_and_mismatch_require_explicit_repair() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let key = hragents_store::keyvault::generate_key().unwrap();
        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        service
            .setup_first_run(SetupInput {
                company_name: "Nusantara Labs".into(),
                operator_name: "Rina".into(),
                username: "rina".into(),
                password: "correct horse battery staple".into(),
            })
            .unwrap();
        assert_eq!(
            service.audit_anchor_status().unwrap().state,
            hragents_store::audit_anchor::AuditAnchorState::Ok
        );

        std::fs::remove_file(hragents_store::audit_anchor::anchor_path(dir.path())).unwrap();
        let partial = service.audit_anchor_status().unwrap();
        assert_eq!(
            partial.state,
            hragents_store::audit_anchor::AuditAnchorState::KeychainOnly
        );
        assert!(partial.repairable);
        let error = service.ensure_audit_anchor().unwrap_err();
        assert_eq!(error.code(), "E_AUDIT_ANCHOR");
        let repaired = service
            .repair_audit_anchor(
                "rina",
                "correct horse battery staple",
                "sidecar file was missing",
            )
            .unwrap();
        assert_eq!(
            repaired.state,
            hragents_store::audit_anchor::AuditAnchorState::Ok
        );

        let path = hragents_store::audit_anchor::anchor_path(dir.path());
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        value["mac"] = serde_json::json!("00");
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(
            service.audit_anchor_status().unwrap().state,
            hragents_store::audit_anchor::AuditAnchorState::Mismatch
        );
        assert!(
            service
                .repair_audit_anchor("rina", "correct horse battery staple", "mismatch")
                .is_err()
        );
        let reanchored = service
            .reanchor_audit_chain(
                "rina",
                "correct horse battery staple",
                "verified backup and current head",
                "REANCHOR",
            )
            .unwrap();
        assert_eq!(
            reanchored.state,
            hragents_store::audit_anchor::AuditAnchorState::Ok
        );
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "audit.anchor_reanchored")
        );

        hragents_store::audit_anchor::delete(dir.path()).unwrap();
        assert_eq!(
            service.audit_anchor_status().unwrap().state,
            hragents_store::audit_anchor::AuditAnchorState::Missing
        );
        assert_eq!(
            service.ensure_audit_anchor().unwrap_err().code(),
            "E_AUDIT_ANCHOR"
        );
        hragents_store::audit_anchor::delete(dir.path()).unwrap();
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn key_rotation_rekeys_database_and_documents() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let document_id = {
            let mut plain = AppService::open(&db).unwrap();
            plain
                .setup_first_run(SetupInput {
                    company_name: "Nusantara Labs".into(),
                    operator_name: "Rina".into(),
                    username: "rina".into(),
                    password: "correct horse battery staple".into(),
                })
                .unwrap();
            plain
                .upload_document(
                    DocumentOwnerType::Company,
                    "company",
                    "secret.txt",
                    "text/plain",
                    b"rotation secret".to_vec(),
                )
                .unwrap()
                .id
        };
        let old_key = unlock_encrypted_database(dir.path(), &db).unwrap();
        let mut service = AppService::open_encrypted(&db, &old_key).unwrap();
        service
            .login("rina", "correct horse battery staple")
            .unwrap();
        assert!(service.rotate_database_key("wrong password").is_err());
        let new_key = service
            .rotate_database_key("correct horse battery staple")
            .unwrap();
        // Two-phase: journal survives until custody confirms (the desktop
        // command rewraps the vault, then finishes the rotation).
        assert!(hragents_store::rotation::journal_path(dir.path()).exists());
        service.finish_key_rotation().unwrap();
        assert_ne!(new_key, old_key);
        assert!(!hragents_store::rotation::journal_path(dir.path()).exists());
        assert!(!dir.path().join("hragents.db.pre-rotate").exists());
        assert!(AppService::open_encrypted(&db, &old_key).is_err());

        drop(service);
        let mut reopened = AppService::open_encrypted(&db, &new_key).unwrap();
        reopened
            .login("rina", "correct horse battery staple")
            .unwrap();
        let (_, bytes) = reopened.read_document(document_id).unwrap();
        assert_eq!(bytes, b"rotation secret");
        assert!(
            reopened
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "security.key_rotated")
        );
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn encrypted_app_database_migrates_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let document_id = {
            let mut plain = AppService::open(&db).unwrap();
            plain
                .setup_first_run(SetupInput {
                    company_name: "Nusantara Labs".into(),
                    operator_name: "Rina".into(),
                    username: "rina".into(),
                    password: "correct horse battery staple".into(),
                })
                .unwrap();
            plain
                .upload_document(
                    DocumentOwnerType::Company,
                    "company",
                    "note.txt",
                    "text/plain",
                    b"top secret legacy document".to_vec(),
                )
                .unwrap()
                .id
        };
        assert!(hragents_store::keyfile::is_plaintext_sqlite(&db).unwrap());

        let key = unlock_encrypted_database(dir.path(), &db).unwrap();
        assert!(!hragents_store::keyfile::is_plaintext_sqlite(&db).unwrap());
        assert_eq!(
            unlock_encrypted_database(dir.path(), &db).unwrap(),
            key,
            "the same key file must be reused"
        );

        let mut service = AppService::open_encrypted(&db, &key).unwrap();
        service
            .login("rina", "correct horse battery staple")
            .unwrap();
        assert_eq!(
            service.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert_eq!(
            service.store().schema_version().unwrap(),
            hragents_store::SCHEMA_VERSION
        );
        assert!(AppService::open_encrypted(&db, "wrong key").is_err());

        assert!(service.recovery_key("wrong password").is_err());
        let exported = service
            .recovery_key("correct horse battery staple")
            .unwrap();
        assert_eq!(exported, key);
        assert!(
            service
                .audit_recent(50)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "security.recovery_key_exported")
        );

        let document_path = service.store().document_path(document_id).unwrap();
        let raw = std::fs::read(&document_path).unwrap();
        assert!(
            !raw.windows(b"top secret".len())
                .any(|window| window == b"top secret"),
            "legacy document was left in plaintext"
        );
        let (_, bytes) = service.read_document(document_id).unwrap();
        assert_eq!(bytes, b"top secret legacy document");

        let operator = service
            .store()
            .operator_by_username("rina")
            .unwrap()
            .unwrap();
        hragents_store::keyvault::KeyVault::create(
            dir.path(),
            Some("Nusantara Labs"),
            hragents_store::keyvault::VaultOperator {
                operator_id: operator.id.to_string(),
                username: operator.username,
                display_name: operator.display_name,
            },
            "correct horse battery staple",
            Some(&key),
            hragents_store::keyvault::KdfParams::test(),
        )
        .unwrap();
        let set = dir.path().join("full.hrbackup");
        let set_size = service.backup_set(&set).unwrap();
        assert!(set_size > 0);
        let restored_dir = dir.path().join("restored-set");
        let manifest = crate::backup_set::restore(&set, &restored_dir, Some(&key)).unwrap();
        assert_eq!(manifest.documents, 1);
        assert!(!manifest.key_included);
        assert!(manifest.keys_included);
        assert_eq!(manifest.key_protection, "omitted");
        let mut restored =
            AppService::open_encrypted(restored_dir.join("hragents.db"), &key).unwrap();
        restored
            .login("rina", "correct horse battery staple")
            .unwrap();
        let (_, restored_bytes) = restored.read_document(document_id).unwrap();
        assert_eq!(restored_bytes, b"top secret legacy document");
        assert!(
            crate::backup_set::restore(
                &set,
                &dir.path().join("wrong-key-set"),
                Some("0000000000000000000000000000000000000000000000000000000000000000"),
            )
            .is_err()
        );

        let mut tampered = raw;
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        std::fs::write(&document_path, tampered).unwrap();
        assert!(
            service.read_document(document_id).is_err(),
            "tampered ciphertext must not decrypt"
        );

        let backup = dir.path().join("hragents-backup.db");
        let size = service.backup(&backup).unwrap();
        assert!(size > 0);
        assert!(!hragents_store::keyfile::is_plaintext_sqlite(&backup).unwrap());
        let restored = AppService::open_encrypted(&backup, &key).unwrap();
        assert_eq!(
            restored.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
    }

    #[test]
    fn audit_export_writes_verifiable_json() {
        let mut service = service();
        service.create_employee(employee_input()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.json");
        let size = service.export_audit(&path, None).unwrap();
        assert!(
            size > 100,
            "export should have real content, got {size} bytes"
        );
        let raw = std::fs::read_to_string(&path).unwrap();
        let document: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(document.get("chain").is_some());
        assert_eq!(
            document["entries"].as_u64().unwrap(),
            document["chain"].as_array().unwrap().len() as u64
        );
        assert!(
            service
                .audit_recent(20)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "audit.exported")
        );
    }

    #[test]
    fn job_rubric_saved_audited_and_rejected_when_invalid() {
        let mut service = service();
        let job = service.create_job("Finance Staff", "Finance").unwrap();
        assert!(service.job_rubric(job.id).unwrap().is_none());
        let rubric = Rubric {
            id: "finance-v1".into(),
            name: "Finance Staff".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Accounting".into(),
                    weight_bp: 5_000,
                },
                Dimension {
                    key: "experience".into(),
                    label: "Experience".into(),
                    weight_bp: 5_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        let saved = service.save_job_rubric(job.id, rubric).unwrap();
        assert_eq!(saved.id, "finance-v1");
        assert!(service.job_rubric(job.id).unwrap().is_some());
        assert!(
            service
                .save_job_rubric(JobId::new(), saved.clone())
                .is_err()
        );
        let bad = Rubric {
            id: "bad".into(),
            name: "Bad".into(),
            dimensions: vec![Dimension {
                key: "a".into(),
                label: "A".into(),
                weight_bp: 5_000,
            }],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        };
        assert!(service.save_job_rubric(job.id, bad).is_err());
        assert!(
            service
                .audit_recent(10)
                .unwrap()
                .iter()
                .any(|e| e.action == "job.rubric_saved")
        );
    }

    #[test]
    fn agent_act_requires_provider_then_replays_reply_and_proposal() {
        use crate::agent_helpers::SetProviderRequest;
        use crate::agent_loop::AgentResult;
        let mut service = service();
        assert_eq!(
            service.agent_act("hi").unwrap_err().code(),
            "E_PROVIDER_NOT_CONFIGURED"
        );
        service
            .set_provider_config(Some(SetProviderRequest {
                provider: "openai".into(),
                base_url: None,
                model: "gpt-4o-mini".into(),
                api_key: Some("test-key".into()),
                consent: true,
            }))
            .unwrap();
        let reply_handler: crate::agent_helpers::AgentHandler =
            std::sync::Arc::new(|_system, _user| Ok("Two active employees.".to_owned()));
        match service
            .agent_act_with_handler("headcount?", reply_handler)
            .unwrap()
        {
            AgentResult::Reply { body, .. } => assert!(body.contains("Two")),
            _ => panic!("expected reply"),
        }
        let proposal_handler: crate::agent_helpers::AgentHandler = std::sync::Arc::new(
            |_system, _user| {
                Ok("{\"proposal\":{\"kind\":\"create_job\",\"title\":\"Backend\",\"summary\":\"Open role.\",\"payload\":{\"title\":\"Backend\",\"org_unit\":\"Product\"}}}".to_owned())
            },
        );
        match service
            .agent_act_with_handler("open a backend role", proposal_handler)
            .unwrap()
        {
            AgentResult::Proposal { proposal } => {
                assert_eq!(proposal.kind, "create_job");
                assert!(proposal.missing.is_empty());
            }
            _ => panic!("expected proposal"),
        }
        assert_eq!(service.ask_history().unwrap().len(), 2);
    }

    #[test]
    fn policy_documents_crud_and_ask_uses_them() {
        use crate::agent_helpers::SetProviderRequest;
        let mut service = service();
        assert!(service.list_policy_documents().unwrap().is_empty());
        let doc = PolicyDocument {
            slug: "cuti-tahunan".into(),
            title: "Cuti tahunan".into(),
            body: "Karyawan mendapat 12 hari cuti tahunan. HR mencatat cuti.".into(),
            effective_from: None,
            owner: Some("HR".into()),
        };
        service.save_policy_document(doc).unwrap();
        assert_eq!(service.list_policy_documents().unwrap().len(), 1);
        service
            .set_provider_config(Some(SetProviderRequest {
                provider: "openai".into(),
                base_url: None,
                model: "gpt-4o-mini".into(),
                api_key: Some("test-key".into()),
                consent: true,
            }))
            .unwrap();
        let handler: crate::agent_helpers::AgentHandler =
            std::sync::Arc::new(|_system, _user| Ok("12 hari.".to_owned()));
        let answer = service
            .ask_assistant_with_handler("berapa hari cuti tahunan", handler)
            .unwrap();
        assert!(answer.matched);
        assert!(answer.provider_used);
        assert!(!answer.citations.is_empty());
        service.delete_policy_document("cuti-tahunan").unwrap();
        assert!(service.list_policy_documents().unwrap().is_empty());
        assert!(service.delete_policy_document("missing").is_err());
        let bad = PolicyDocument {
            slug: "x".into(),
            title: "".into(),
            body: "short".into(),
            effective_from: None,
            owner: None,
        };
        assert!(service.save_policy_document(bad).is_err());
    }
}
