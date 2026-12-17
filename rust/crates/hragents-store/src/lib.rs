//! SQLite persistence for HRAgents Desktop.
//!
//! Each `Store` owns one connection to the database file. Writes are
//! serialized by the caller (a `Mutex<AppService>` in the Tauri app, which
//! also opens a second read-path `Store`), which is the correct concurrency
//! model for a one-machine, one-company HR cockpit. Reads use the same
//! connection; WAL and prepared statements keep them fast without a pool.

use hragents_core::Role;
use hragents_core::approvals::{ApprovalRequest, ApprovalStatus, Priority};
use hragents_core::audit::{AuditActor, AuditEntry, AuditVerification};
use hragents_core::auth::Operator;
use hragents_core::calendar::PublicHoliday;
use hragents_core::compensation::Compensation;
use hragents_core::compliance::{
    ConsentPurpose, ConsentRecord, ConsentState, EmployeeArchiveRecord, SubjectType,
};
use hragents_core::documents::{DocumentLineage, DocumentRequest, DocumentRequestStatus};
use hragents_core::error::DomainError;
use hragents_core::growth::{
    AssignmentStatus, CycleStatus, Goal, GoalStatus, ReviewAnswer, ReviewAssignment, ReviewCycle,
};
use hragents_core::hiring::{
    Application, ApplicationStage, Assessment, AssessmentKind, Candidate, ConsentStatus,
    Evaluation, Job, JobStatus, Rubric,
};
use hragents_core::ids::*;
use hragents_core::leave::{LeaveBalance, LeaveRequest, LeaveStatus, LeaveType};
use hragents_core::loans::{EmployeeLoan, LoanStatus};
use hragents_core::money::Money;
use hragents_core::notifications::Notification;
use hragents_core::offboarding::{
    OffboardingPlan, OffboardingStatus, OffboardingStep, OffboardingStepStatus,
};
use hragents_core::payroll::{
    PayrollKind, PayrollLine, PayrollRun, PayrollTotals, RateEntry, RateTable, RateTableKind,
    RateTableSet, RunStatus,
};
use hragents_core::people::{
    Contract, ContractKind, ContractStatus, Document, DocumentOwnerType, DocumentStatus, Employee,
    EmploymentStatus, OnboardingPlan, OnboardingStatus, OnboardingStep, StepStatus,
};
use hragents_core::policy::PolicyDocument;
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind, StatutoryReview};
use hragents_core::time::{BusinessDate, UtcInstant};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod archive_crypto;
pub mod audit_anchor;
pub mod document_crypto;
pub mod keyfile;
pub mod keyvault;
pub mod remember;
#[cfg(feature = "sqlcipher")]
pub mod rotation;
pub mod security;

const SCHEMA: &str = include_str!("../migrations/0001_init.sql");
const INDEXES: &str = include_str!("../migrations/0002_indexes.sql");
const IMPORT_SLICE: &str = include_str!("../migrations/0004_import_slice.sql");
const ATTENDANCE: &str = include_str!("../migrations/0005_attendance.sql");
const COMPENSATION: &str = include_str!("../migrations/0006_compensation.sql");
const AUDIT_TRIGGERS: &str = include_str!("../migrations/0007_audit_triggers.sql");
const SCHEDULE_CONFIRMATION: &str = include_str!("../migrations/0008_schedule_confirmation.sql");
const OUTBOX: &str = include_str!("../migrations/0009_outbox.sql");
const PAYROLL_CALENDAR: &str = include_str!("../migrations/0010_payroll_calendar.sql");
const IMPORT_CHAT: &str = include_str!("../migrations/0011_import_chat.sql");
pub const SCHEMA_VERSION: i64 = 31;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error("migration failed: {0}")]
    Migration(String),
    #[error("{entity} not found: {id}")]
    NotFound { entity: &'static str, id: String },
    #[error("corrupt row: {0}")]
    Corrupt(String),
    #[error("optimistic concurrency conflict on {entity} {id}")]
    Conflict { entity: &'static str, id: String },
    #[error("backup failed: {0}")]
    Backup(String),
    #[error("key handling failed: {0}")]
    Key(String),
}

impl From<hragents_core::money::MoneyError> for StoreError {
    fn from(value: hragents_core::money::MoneyError) -> Self {
        Self::Domain(DomainError::Money(value))
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

/// Outcome of one transactional `import_employees` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    pub inserted: usize,
    pub skipped: usize,
    pub managers_linked: usize,
    pub managers_unresolved: usize,
    pub already_imported: bool,
}

/// One transactional leave import: types plus requests plus the slice
/// metadata the audit entry needs.
pub struct LeaveImportBatch<'a> {
    pub types: &'a [LeaveType],
    pub requests: &'a [LeaveRequest],
    pub drafts_skipped: usize,
    pub actor: &'a AuditActor,
    pub source: &'a str,
    pub source_hash: &'a str,
    pub source_format: &'a str,
    pub created_at: UtcInstant,
}

/// Outcome of one transactional `import_leave` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaveImportReport {
    pub types_inserted: usize,
    pub types_skipped: usize,
    pub requests_inserted: usize,
    pub requests_skipped: usize,
    pub drafts_skipped: usize,
    pub already_imported: bool,
}

/// One transactional payroll import: approved runs with reconciled lines plus
/// the slice metadata the audit entry needs.
pub struct PayrollImportBatch<'a> {
    pub runs: &'a [(PayrollRun, Vec<PayrollLine>)],
    pub non_final_skipped: usize,
    pub actor: &'a AuditActor,
    pub source: &'a str,
    pub source_hash: &'a str,
    pub source_format: &'a str,
    pub created_at: UtcInstant,
}

/// One audit entry imported from a `hragents-export/1` file. The entry is
/// re-chained onto the live log with a fresh hash while the original hashes
/// travel inside the payload for cross-referencing the source system.
pub struct ImportedAuditEntry {
    pub entry_id: String,
    pub created_at: UtcInstant,
    pub original_created_at: String,
    pub actor: AuditActor,
    pub action: String,
    pub subject_type: String,
    pub subject_id: String,
    pub payload: serde_json::Value,
    pub original_prev_hash: Option<String>,
    pub original_entry_hash: String,
}

/// Outcome of one transactional `import_audit` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditImportReport {
    pub entries_imported: usize,
    pub entries_skipped: usize,
    pub already_imported: bool,
}

/// Outcome of one transactional `import_payroll` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayrollImportReport {
    pub runs_inserted: usize,
    pub runs_skipped: usize,
    pub lines_inserted: usize,
    pub lines_skipped: usize,
    pub non_final_skipped: usize,
    pub already_imported: bool,
}

fn remove_if_exists(path: &Path) -> StoreResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(StoreError::Backup(format!(
            "remove {}: {error}",
            path.display()
        ))),
    }
}

fn is_raw_hex_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn sqlcipher_key_literal(key: &str) -> String {
    if is_raw_hex_key(key) {
        // Raw-key form skips PBKDF2 for the random 256-bit install key.
        format!("\"x'{key}'\"")
    } else {
        format!("'{}'", key.replace('\'', "''"))
    }
}

#[cfg(feature = "sqlcipher")]
fn apply_key(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.execute_batch(&format!("PRAGMA key = {};", sqlcipher_key_literal(key)))
}

fn column_exists(tx: &rusqlite::Transaction<'_>, table: &str, column: &str) -> StoreResult<bool> {
    let mut statement = tx.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(1)? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn table_exists(tx: &rusqlite::Transaction<'_>, table: &str) -> StoreResult<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![table],
        |row| row.get::<_, i64>(0),
    )? != 0)
}

#[derive(Debug)]
pub struct Store {
    conn: Connection,
    path: PathBuf,
    key: Option<String>,
}

/// A write handle scoped to one `IMMEDIATE` transaction.
///
/// The handle exposes only the operations that must participate in the
/// transaction; it deliberately has no `commit` or `rollback`. `Store::transact`
/// owns both, so a caller cannot accidentally commit half an operation.
pub struct StoreTx<'a> {
    conn: &'a Connection,
}

/// One filesystem effect queued by a domain transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingEffect {
    pub id: String,
    pub kind: String,
    pub payload: serde_json::Value,
    pub created_at: UtcInstant,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub completed_at: Option<UtcInstant>,
}

pub const EFFECT_DELETE_DOCUMENTS: &str = "delete_documents";

pub type CompanyDetails = (String, Option<String>, Option<String>);

#[derive(Debug, Clone, PartialEq)]
pub struct ImportBatchItem {
    pub id: String,
    pub batch_id: String,
    pub filename: String,
    pub sha256: Option<String>,
    pub status: String,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
    pub document_id: Option<String>,
    pub candidate_id: Option<String>,
    pub application_id: Option<String>,
    pub position: i64,
    pub staged_path: Option<String>,
    pub bytes: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportBatchSummary {
    pub id: String,
    pub source: String,
    pub status: String,
    pub total_files: i64,
    pub total_bytes: i64,
    pub created_at: i64,
    pub completed_at: Option<i64>,
}

impl StoreTx<'_> {
    pub fn append_audit(
        &mut self,
        actor: &AuditActor,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: serde_json::Value,
        created_at: UtcInstant,
    ) -> StoreResult<AuditEntry> {
        Store::append_audit_in(
            self.conn,
            actor,
            action,
            subject_type,
            subject_id,
            &payload,
            created_at,
        )
    }

    pub fn update_company(
        &mut self,
        legal_name: &str,
        npwp: Option<&str>,
        address: Option<&str>,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE company SET legal_name = ?1, npwp = ?2, address = ?3
              WHERE id = (SELECT id FROM company ORDER BY created_at LIMIT 1)",
            params![legal_name, npwp, address],
        )?;
        if changed == 0 {
            let id = CompanyId::new().to_string();
            self.conn.execute(
                "INSERT INTO company (id, legal_name, npwp, address, timezone, currency, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'Asia/Jakarta', 'IDR', ?5)",
                params![id, legal_name, npwp, address, UtcInstant::now().millis()],
            )?;
        }
        Ok(())
    }

    pub fn save_approval(&mut self, approval: &ApprovalRequest) -> StoreResult<()> {
        save_approval_on(self.conn, approval)
    }

    /// Delete one document row (blob removal is the caller's post-commit
    /// effect, mirroring the erasure purge path).
    pub fn delete_document(&mut self, id: DocumentId) -> StoreResult<()> {
        self.conn.execute(
            "DELETE FROM documents WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    /// Record replace lineage inside the caller's transaction: the old
    /// row gets `replaced_by_document_id = new_id` and the just-inserted
    /// new row gets `replaces_document_id = old_id`. Both rows and both
    /// blobs are retained. Refuses (conflict) when the old row is
    /// already replaced, so a second replace can never silently
    /// re-point lineage — the surrounding transaction rolls back.
    pub fn mark_document_replaced(
        &mut self,
        old_id: DocumentId,
        new_id: DocumentId,
    ) -> StoreResult<()> {
        let replaced = self.conn.execute(
            "UPDATE documents SET replaced_by_document_id = ?1
              WHERE id = ?2 AND replaced_by_document_id IS NULL",
            params![new_id.to_string(), old_id.to_string()],
        )?;
        if replaced != 1 {
            return Err(StoreError::Domain(DomainError::conflict(
                "E_DOCUMENT_ALREADY_REPLACED",
                "this document has already been replaced; replacing it again is refused",
            )));
        }
        let recorded = self.conn.execute(
            "UPDATE documents SET replaces_document_id = ?1
              WHERE id = ?2 AND replaces_document_id IS NULL",
            params![old_id.to_string(), new_id.to_string()],
        )?;
        if recorded != 1 {
            return Err(StoreError::Domain(DomainError::conflict(
                "E_DOCUMENT_ALREADY_REPLACED",
                "the replacement document already records a predecessor",
            )));
        }
        Ok(())
    }

    pub fn save_schedule_proposal(
        &mut self,
        proposal: &hragents_core::hiring_comms::ScheduleProposal,
    ) -> StoreResult<()> {
        use hragents_core::hiring_comms::ProposalStatus;
        let status = match proposal.status {
            ProposalStatus::Proposed => "proposed",
            ProposalStatus::Confirmed => "confirmed",
            ProposalStatus::Declined => "declined",
            ProposalStatus::Expired => "expired",
        };
        self.conn.execute(
            "INSERT INTO schedule_proposals
             (id, application_id, slots_json, status, created_at, confirmed_index, decided_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET slots_json=excluded.slots_json,
                status=excluded.status, confirmed_index=excluded.confirmed_index,
                decided_at=excluded.decided_at",
            params![
                proposal.id.to_string(),
                proposal.application_id.to_string(),
                serde_json::to_string(&proposal.slots)?,
                status,
                proposal.created_at.millis(),
                proposal.confirmed_index.map(|index| index as i64),
                proposal.decided_at.map(|instant| instant.millis()),
            ],
        )?;
        Ok(())
    }

    pub fn save_shift(&mut self, shift: &hragents_core::attendance::Shift) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO attendance_shifts (id, name, start_minute, end_minute, grace_minutes, workdays_mask, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, start_minute=excluded.start_minute,
                end_minute=excluded.end_minute, grace_minutes=excluded.grace_minutes,
                workdays_mask=excluded.workdays_mask",
            params![
                shift.id.to_string(),
                shift.name,
                shift.start_minute,
                shift.end_minute,
                shift.grace_minutes,
                i64::from(shift.workdays_mask),
                shift.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn save_checkin(
        &mut self,
        checkin: &hragents_core::attendance::Checkin,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO attendance_checkins (id, employee_id, date, in_minute, out_minute, source, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(employee_id, date) DO UPDATE SET in_minute=excluded.in_minute,
                out_minute=excluded.out_minute, source=excluded.source, note=excluded.note",
            params![
                checkin.id.to_string(),
                checkin.employee_id.to_string(),
                checkin.date.to_string(),
                checkin.in_minute,
                checkin.out_minute,
                match checkin.source {
                    hragents_core::attendance::CheckinSource::Manual => "manual",
                    hragents_core::attendance::CheckinSource::Import => "import",
                    hragents_core::attendance::CheckinSource::Portal => "portal",
                },
                checkin.note,
                checkin.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn delete_checkin(&mut self, id: hragents_core::ids::CheckinId) -> StoreResult<()> {
        self.conn.execute(
            "DELETE FROM attendance_checkins WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    pub fn save_message_template(
        &mut self,
        template: &hragents_core::hiring_comms::MessageTemplate,
    ) -> StoreResult<()> {
        save_message_template_on(self.conn, template)
    }

    pub fn list_message_templates(
        &self,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::MessageTemplate>> {
        list_message_templates_on(self.conn)
    }

    pub fn delete_message_template(
        &mut self,
        id: hragents_core::ids::MessageTemplateId,
    ) -> StoreResult<bool> {
        delete_message_template_on(self.conn, id)
    }

    pub fn save_message(
        &mut self,
        message: &hragents_core::hiring_comms::CandidateMessage,
    ) -> StoreResult<()> {
        use hragents_core::hiring_comms::{
            MessageChannel, MessageDirection, MessageKind, MessageStatus,
        };
        let channel = match message.channel {
            MessageChannel::Email => "email",
            MessageChannel::Whatsapp => "whatsapp",
            MessageChannel::Phone => "phone",
            MessageChannel::Note => "note",
        };
        let direction = match message.direction {
            MessageDirection::Outbound => "outbound",
            MessageDirection::Inbound => "inbound",
        };
        let status = match message.status {
            MessageStatus::Draft => "draft",
            MessageStatus::Queued => "queued",
            MessageStatus::Sent => "sent",
            MessageStatus::Cancelled => "cancelled",
        };
        let kind = match message.kind {
            MessageKind::Rejection => "rejection",
            MessageKind::Offer => "offer",
            MessageKind::Interview => "interview",
            MessageKind::Update => "update",
        };
        self.conn.execute(
            "INSERT INTO candidate_communications
             (id, candidate_id, application_id, channel, direction, subject, body, status, created_at,
              kind, sent_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET channel=excluded.channel, subject=excluded.subject,
                body=excluded.body, status=excluded.status, kind=excluded.kind,
                sent_at=excluded.sent_at",
            params![
                message.id.to_string(),
                message.candidate_id.to_string(),
                message.application_id.map(|id| id.to_string()),
                channel,
                direction,
                message.subject,
                message.body,
                status,
                message.created_at.millis(),
                kind,
                message.sent_at.map(|instant| instant.millis()),
            ],
        )?;
        Ok(())
    }

    pub fn save_feedback(
        &mut self,
        report: &hragents_core::hiring_comms::FeedbackReport,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO feedback_reports (id, application_id, body, created_at)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            params![
                report.id.to_string(),
                report.application_id.to_string(),
                serde_json::to_string(report)?,
                report.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn save_interview_session(
        &mut self,
        session: &hragents_core::interview::InterviewSession,
    ) -> StoreResult<()> {
        save_interview_session_on(self.conn, session)
    }

    pub fn save_interview_scorecard(
        &mut self,
        scorecard: &hragents_core::interview::InterviewScorecard,
    ) -> StoreResult<()> {
        save_interview_scorecard_on(self.conn, scorecard)
    }

    pub fn list_approvals(&self, open_only: bool) -> StoreResult<Vec<ApprovalRequest>> {
        list_approvals_on(self.conn, open_only)
    }

    pub fn save_payroll_run(&mut self, run: &PayrollRun) -> StoreResult<()> {
        save_payroll_run_on(self.conn, run)
    }

    /// Rewrite ONLY the anomalies column (anomaly resolution must not
    /// delete + re-insert every payroll line of the run per employee).
    pub fn update_payroll_run_anomalies(
        &mut self,
        run_id: PayrollRunId,
        anomalies: &[hragents_core::payroll::PayrollAnomaly],
    ) -> StoreResult<()> {
        update_payroll_run_anomalies_on(self.conn, run_id, anomalies)
    }

    pub fn save_loan(&mut self, loan: &EmployeeLoan) -> StoreResult<()> {
        save_loan_on(self.conn, loan)
    }

    pub fn loan(&self, id: LoanId) -> StoreResult<EmployeeLoan> {
        loan_on(self.conn, id)
    }

    pub fn save_portal_punch(
        &mut self,
        punch: &hragents_core::attendance::PortalPunch,
    ) -> StoreResult<()> {
        save_portal_punch_on(self.conn, punch)
    }

    pub fn save_employee_portal_credential(
        &mut self,
        credential: &hragents_core::attendance::EmployeePortalCredential,
    ) -> StoreResult<()> {
        save_portal_credential_on(self.conn, credential)
    }

    pub fn save_complaint(
        &mut self,
        complaint: &hragents_core::complaints::Complaint,
    ) -> StoreResult<()> {
        save_complaint_on(self.conn, complaint)
    }

    pub fn save_complaint_message(
        &mut self,
        message: &hragents_core::complaints::ComplaintMessage,
    ) -> StoreResult<()> {
        save_complaint_message_on(self.conn, message)
    }

    pub fn save_email_outbox_entry(
        &mut self,
        entry: &hragents_core::email::EmailOutboxEntry,
    ) -> StoreResult<()> {
        save_email_outbox_on(self.conn, entry)
    }

    pub fn save_messaging_outbox_entry(
        &mut self,
        entry: &hragents_core::messaging::MessagingOutboxEntry,
    ) -> StoreResult<()> {
        save_messaging_outbox_on(self.conn, entry)
    }

    pub fn set_messaging_opted_out(
        &mut self,
        channel: &str,
        msisdn: &str,
        opted_out: bool,
        source: &str,
        now: UtcInstant,
    ) -> StoreResult<()> {
        if opted_out {
            self.conn.execute(
                "INSERT INTO messaging_opt_outs (channel, msisdn, opted_out_at, source)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(channel, msisdn) DO UPDATE SET opted_out_at = excluded.opted_out_at,
                    source = excluded.source",
                params![channel, msisdn, now.millis(), source],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM messaging_opt_outs WHERE channel = ?1 AND msisdn = ?2",
                params![channel, msisdn],
            )?;
        }
        Ok(())
    }

    pub fn save_review_cycle(&mut self, cycle: &ReviewCycle) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO growth_cycles (id, name, status, starts_on, ends_on, created_at)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, status=excluded.status,
                starts_on=excluded.starts_on, ends_on=excluded.ends_on",
            params![
                cycle.id.to_string(),
                cycle.name,
                cycle_status(cycle.status),
                cycle.starts_on.to_string(),
                cycle.ends_on.to_string(),
                cycle.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn save_review_assignment(&mut self, assignment: &ReviewAssignment) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO growth_assignments
             (id, cycle_id, employee_id, reviewer_name, reviewer_email, status, form_json,
              response_json, created_at, sent_at, submitted_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET reviewer_name=excluded.reviewer_name,
                reviewer_email=excluded.reviewer_email, status=excluded.status,
                form_json=excluded.form_json, response_json=excluded.response_json,
                sent_at=excluded.sent_at, submitted_at=excluded.submitted_at",
            params![
                assignment.id.to_string(),
                assignment.cycle_id.to_string(),
                assignment.employee_id.to_string(),
                assignment.reviewer_name,
                assignment.reviewer_email,
                assignment_status(assignment.status),
                serde_json::to_string(&assignment.form)?,
                assignment
                    .response
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                assignment.created_at.millis(),
                assignment.sent_at.map(|instant| instant.millis()),
                assignment.submitted_at.map(|instant| instant.millis()),
            ],
        )?;
        Ok(())
    }

    pub fn save_goal(&mut self, goal: &Goal) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO goals (id, employee_id, title, status, due_on, progress_bp, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET title=excluded.title, status=excluded.status,
                due_on=excluded.due_on, progress_bp=excluded.progress_bp",
            params![
                goal.id.to_string(),
                goal.employee_id.to_string(),
                goal.title,
                goal_status(goal.status),
                goal.due_on.map(|date| date.to_string()),
                goal.progress_bp,
                goal.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn save_retention_hold(
        &mut self,
        hold: &hragents_core::compliance::RetentionHold,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO retention_holds (id, subject_type, subject_id, reason, until, created_by, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET reason=excluded.reason, until=excluded.until",
            params![
                hold.id,
                subject_type(hold.subject_type),
                hold.subject_id,
                hold.reason,
                hold.until.map(|date| date.to_string()),
                hold.created_by.to_string(),
                hold.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn delete_retention_hold(&mut self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM retention_holds WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn save_breach(
        &mut self,
        incident: &hragents_core::compliance::BreachIncident,
    ) -> StoreResult<()> {
        use hragents_core::compliance::{BreachSeverity, BreachStatus};
        let severity = match incident.severity {
            BreachSeverity::Low => "low",
            BreachSeverity::Medium => "medium",
            BreachSeverity::High => "high",
            BreachSeverity::Critical => "critical",
        };
        let status = match incident.status {
            BreachStatus::Open => "open",
            BreachStatus::Contained => "contained",
            BreachStatus::Notified => "notified",
            BreachStatus::Closed => "closed",
        };
        self.conn.execute(
            "INSERT INTO breach_incidents
             (id, title, description, severity, status, discovered_at,
              contained_at, notified_at, steps_json, owner)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(id) DO UPDATE SET status=excluded.status,
                contained_at=excluded.contained_at, notified_at=excluded.notified_at,
                steps_json=excluded.steps_json",
            params![
                incident.id,
                incident.title,
                incident.description,
                severity,
                status,
                incident.discovered_at.millis(),
                incident.contained_at.map(|instant| instant.millis()),
                incident.notified_at.map(|instant| instant.millis()),
                serde_json::to_string(&incident.steps)?,
                incident.owner.to_string(),
            ],
        )?;
        Ok(())
    }

    pub fn save_rate_table(&mut self, table: &RateTable) -> StoreResult<()> {
        save_rate_table_on(self.conn, table)
    }

    pub fn save_statutory_review(&mut self, review: &StatutoryReview) -> StoreResult<()> {
        save_statutory_review_on(self.conn, review)
    }

    pub fn save_offboarding_plan(&mut self, plan: &OffboardingPlan) -> StoreResult<()> {
        save_offboarding_plan_on(self.conn, plan)
    }

    pub fn save_retention_policy(
        &mut self,
        policy: &hragents_core::compliance::RetentionPolicy,
    ) -> StoreResult<()> {
        save_retention_policy_on(self.conn, policy)
    }

    pub fn save_employee_archive(&mut self, archive: &EmployeeArchiveRecord) -> StoreResult<()> {
        save_employee_archive_on(self.conn, archive)
    }

    pub fn anonymize_employee(
        &mut self,
        employee_id: EmployeeId,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let email: Option<String> = self
            .conn
            .query_row(
                "SELECT email FROM employees WHERE id = ?1",
                params![employee_id.to_string()],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        anonymize_employee_on(self.conn, employee_id, email.as_deref(), now)
    }

    pub fn set_setting(
        &mut self,
        key: &str,
        value: &serde_json::Value,
        now: UtcInstant,
    ) -> StoreResult<()> {
        set_setting_on(self.conn, key, value, now)
    }

    pub fn delete_setting(&mut self, key: &str) -> StoreResult<()> {
        delete_setting_on(self.conn, key)
    }

    pub fn save_application(&mut self, application: &Application) -> StoreResult<()> {
        save_application_on(self.conn, application)
    }

    pub fn save_employee(&mut self, employee: &Employee) -> StoreResult<()> {
        save_employee_on(self.conn, employee)
    }

    pub fn insert_operator(&mut self, operator: &Operator) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO operator (id, username, display_name, password_hash, role, active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                operator.id.to_string(),
                operator.username,
                operator.display_name,
                operator.password_hash,
                operator.role.as_str(),
                i64::from(operator.active),
                operator.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn save_operator(&mut self, operator: &Operator) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO operator (id, username, display_name, password_hash, role, active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                username=excluded.username, display_name=excluded.display_name,
                password_hash=excluded.password_hash, role=excluded.role,
                active=excluded.active",
            params![
                operator.id.to_string(),
                operator.username,
                operator.display_name,
                operator.password_hash,
                operator.role.as_str(),
                i64::from(operator.active),
                operator.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn save_compensation(&mut self, compensation: &Compensation) -> StoreResult<()> {
        save_compensation_on(self.conn, compensation)
    }

    pub fn save_contract(&mut self, contract: &Contract) -> StoreResult<()> {
        save_contract_on(self.conn, contract)
    }

    pub fn save_job(&mut self, job: &Job) -> StoreResult<()> {
        save_job_on(self.conn, job)
    }

    pub fn save_job_rubric(&mut self, job_id: JobId, rubric: &Rubric) -> StoreResult<()> {
        save_job_rubric_on(self.conn, job_id, rubric)
    }

    pub fn save_policy_document(&mut self, doc: &PolicyDocument) -> StoreResult<()> {
        save_policy_document_on(self.conn, doc)
    }

    pub fn delete_policy_document(&mut self, slug: &str) -> StoreResult<()> {
        delete_policy_document_on(self.conn, slug)
    }

    pub fn save_candidate(&mut self, candidate: &Candidate) -> StoreResult<()> {
        save_candidate_on(self.conn, candidate)
    }

    pub fn save_evaluation(&mut self, evaluation: &Evaluation) -> StoreResult<()> {
        save_evaluation_on(self.conn, evaluation)
    }

    pub fn save_assessment(&mut self, assessment: &Assessment) -> StoreResult<()> {
        save_assessment_on(self.conn, assessment)
    }

    pub fn save_onboarding_plan(&mut self, plan: &OnboardingPlan) -> StoreResult<()> {
        save_onboarding_plan_on(self.conn, plan)
    }

    pub fn save_consent(&mut self, consent: &ConsentRecord) -> StoreResult<()> {
        save_consent_on(self.conn, consent)
    }

    pub fn save_document(&mut self, document: &Document, storage_path: &str) -> StoreResult<()> {
        save_document_on(self.conn, document, storage_path)
    }

    pub fn save_document_request(&mut self, request: &DocumentRequest) -> StoreResult<()> {
        save_document_request_on(self.conn, request)
    }

    pub fn save_offer(&mut self, offer: &hragents_core::hiring_comms::Offer) -> StoreResult<()> {
        save_offer_on(self.conn, offer)
    }

    pub fn save_erasure_request(
        &mut self,
        request: &hragents_core::compliance::ErasureRequest,
    ) -> StoreResult<()> {
        save_erasure_request_on(self.conn, request)
    }

    pub fn create_conversation(
        &mut self,
        title: &str,
        scope: &str,
        operator_id: &str,
        now: UtcInstant,
    ) -> StoreResult<String> {
        create_conversation_on(self.conn, title, scope, operator_id, now)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_chat_message(
        &mut self,
        conversation_id: &str,
        role: &str,
        body: &str,
        citations: &serde_json::Value,
        provider_used: Option<&str>,
        model_used: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<String> {
        save_chat_message_on(
            self.conn,
            conversation_id,
            role,
            body,
            citations,
            provider_used,
            model_used,
            now,
        )
    }

    pub fn set_conversation_summary(
        &mut self,
        conversation_id: &str,
        summary_text: &str,
        through_id: &str,
    ) -> StoreResult<()> {
        set_conversation_summary_on(self.conn, conversation_id, summary_text, through_id)
    }

    pub fn clear_conversations(&mut self, operator_id: &str) -> StoreResult<u64> {
        clear_conversations_on(self.conn, operator_id)
    }

    pub fn purge_chat_before(&mut self, cutoff_ms: i64) -> StoreResult<u64> {
        purge_chat_before_on(self.conn, cutoff_ms)
    }

    pub fn mark_notification_read(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        let changed = self.conn.execute(
            "UPDATE notifications SET read_at = ?2 WHERE id = ?1 AND read_at IS NULL",
            params![id, now.millis()],
        )?;
        Ok(changed > 0)
    }

    pub fn dismiss_notification(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        let changed = self.conn.execute(
            "UPDATE notifications SET dismissed_at = ?2 WHERE id = ?1 AND dismissed_at IS NULL",
            params![id, now.millis()],
        )?;
        Ok(changed > 0)
    }

    pub fn save_ask_proposal(
        &mut self,
        conversation_id: &str,
        message_id: &str,
        proposal_json: &str,
        now: UtcInstant,
    ) -> StoreResult<String> {
        save_ask_proposal_on(self.conn, conversation_id, message_id, proposal_json, now)
    }

    pub fn set_ask_proposal_status(
        &mut self,
        id: &str,
        status: &str,
        resolution: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<()> {
        set_ask_proposal_status_on(self.conn, id, status, resolution, now)
    }

    /// Delete persisted proposals whose stored JSON mentions `needle`
    /// (a candidate/employee id or full name) — the erasure sweep for
    /// proposal payloads that embedded the subject's identity.
    pub fn delete_ask_proposals_containing(&mut self, needle: &str) -> StoreResult<u64> {
        delete_ask_proposals_containing_on(self.conn, needle)
    }

    /// Claim a pending proposal for execution (`pending -> executing`).
    /// Returns false when the record is not pending (already executed,
    /// cancelled, or claimed) — the atomic guard against replay.
    pub fn claim_ask_proposal(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        claim_ask_proposal_on(self.conn, id, now)
    }

    /// Release executing claims older than the lease (`executing ->
    /// pending`): a process that died between claim and resolution
    /// would otherwise strand the proposal forever. Fresh claims are
    /// untouched. Returns how many claims were released.
    pub fn release_stale_ask_proposal_claims(&mut self, before: UtcInstant) -> StoreResult<usize> {
        release_stale_ask_proposal_claims_on(self.conn, before)
    }

    pub fn set_ask_proposal_status_from(
        &mut self,
        id: &str,
        from: &str,
        status: &str,
        resolution: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<bool> {
        set_ask_proposal_status_from_on(self.conn, id, from, status, resolution, now)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_import_batch_item_outcome(
        &mut self,
        batch_id: &str,
        position: i64,
        sha256: Option<&str>,
        status: &str,
        error_code: Option<&str>,
        error_detail: Option<&str>,
        document_id: Option<&str>,
        candidate_id: Option<&str>,
        application_id: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE import_batch_items
             SET sha256 = ?3, status = ?4, error_code = ?5, error_detail = ?6,
                 document_id = ?7, candidate_id = ?8, application_id = ?9, updated_at = ?10
             WHERE batch_id = ?1 AND position = ?2",
            params![
                batch_id,
                position,
                sha256,
                status,
                error_code,
                error_detail,
                document_id,
                candidate_id,
                application_id,
                now.millis(),
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "import_batch_item",
                id: format!("{batch_id}:{position}"),
            });
        }
        Ok(())
    }

    pub fn complete_import_batch(
        &mut self,
        batch_id: &str,
        status: &str,
        summary: &serde_json::Value,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE import_batches
             SET status = ?2, completed_at = ?3, summary_json = ?4, updated_at = ?3
             WHERE id = ?1",
            params![
                batch_id,
                status,
                now.millis(),
                serde_json::to_string(summary)?,
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "import_batch",
                id: batch_id.to_owned(),
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_import_batch(
        &mut self,
        id: &str,
        kind: &str,
        source: &str,
        created_by: &str,
        total_files: i64,
        total_bytes: i64,
        now: UtcInstant,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO import_batches
             (id, kind, source, status, created_by, created_at, summary_json,
              total_files, total_bytes, updated_at)
             VALUES (?1, ?2, ?3, 'staging', ?4, ?5, '{}', ?6, ?7, ?5)",
            params![
                id,
                kind,
                source,
                created_by,
                now.millis(),
                total_files,
                total_bytes,
            ],
        )?;
        Ok(())
    }

    pub fn add_staged_import_batch_item(
        &mut self,
        batch_id: &str,
        filename: &str,
        staged_path: &str,
        position: i64,
        now: UtcInstant,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO import_batch_items
             (id, batch_id, filename, sha256, status, error_code, error_detail,
              document_id, candidate_id, application_id, position, staged_path, bytes, updated_at)
             VALUES (?1, ?2, ?3, NULL, 'staged', NULL, NULL, NULL, NULL, NULL, ?4, ?5, 0, ?6)",
            params![
                format!("IBI-{}", uuid::Uuid::new_v4().simple()),
                batch_id,
                filename,
                position,
                staged_path,
                now.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn save_leave_request(&mut self, request: &LeaveRequest) -> StoreResult<()> {
        save_leave_request_on(self.conn, request)
    }

    pub fn save_leave_type(&mut self, leave_type: &LeaveType) -> StoreResult<()> {
        save_leave_type_on(self.conn, leave_type)
    }

    pub fn save_public_holiday(
        &mut self,
        holiday: &PublicHoliday,
        now: UtcInstant,
    ) -> StoreResult<()> {
        save_public_holiday_on(self.conn, holiday, now)
    }

    pub fn remove_public_holiday(&mut self, date: BusinessDate) -> StoreResult<bool> {
        Ok(self.conn.execute(
            "DELETE FROM holidays WHERE date = ?1",
            params![date.to_string()],
        )? > 0)
    }

    pub fn save_leave_balance(&mut self, balance: &LeaveBalance) -> StoreResult<()> {
        save_leave_balance_on(self.conn, balance)
    }

    pub fn save_balance_and_request(
        &mut self,
        balance: &LeaveBalance,
        request: &LeaveRequest,
    ) -> StoreResult<()> {
        save_balance_and_request_on(self.conn, balance, request)
    }

    /// Queue a post-commit effect in the same transaction as the domain write
    /// and its audit receipt.
    pub fn enqueue_effect(
        &mut self,
        kind: &str,
        payload: &serde_json::Value,
        now: UtcInstant,
    ) -> StoreResult<String> {
        let id = format!("EF-{}", uuid::Uuid::new_v4().simple());
        self.conn.execute(
            "INSERT INTO pending_effects (id, kind, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, kind, serde_json::to_string(payload)?, now.millis()],
        )?;
        Ok(id)
    }

    pub fn execute_erasure(
        &mut self,
        request: &mut hragents_core::compliance::ErasureRequest,
        executed_by: OperatorId,
        hold: Option<&hragents_core::compliance::RetentionHold>,
    ) -> StoreResult<hragents_core::compliance::ErasurePlan> {
        execute_erasure_on(self.conn, request, executed_by, hold)
    }
}

/// (id, employee_no, full_name, job_title, hire_date, end_date, shift_id, version)
pub type PreviewEmployeeRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    i64,
);
/// (employee_id, effective_from, base, fixed, variable)
pub type PreviewCompensationRow = (String, String, i64, i64, i64);
/// (id, employee_id, start_date, created_at, updated_at, outstanding_sen)
pub type PreviewLoanRow = (String, String, String, i64, i64, i64);
/// (id, employee_id, start, end, half_start, half_end, days_x2, leave_type_id)
pub type PreviewLeaveRequestRow = (
    String,
    String,
    String,
    String,
    Option<i64>,
    Option<i64>,
    i64,
    String,
);

impl Store {
    /// Run `f` inside one immediate transaction. The transaction commits only
    /// when `f` returns `Ok`; every error, including an audit failure, rolls the
    /// whole unit back.
    pub fn transact<T>(
        &mut self,
        f: impl FnOnce(&mut StoreTx<'_>) -> StoreResult<T>,
    ) -> StoreResult<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = {
            let conn: &Connection = &tx;
            let mut handle = StoreTx { conn };
            f(&mut handle)?
        };
        tx.commit()?;
        Ok(value)
    }

    pub fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| StoreError::Migration(format!("create {parent:?}: {error}")))?;
        }
        let conn = Connection::open(&path)?;
        let mut store = Self {
            conn,
            path,
            key: None,
        };
        store.configure()?;
        store.migrate()?;
        Ok(store)
    }

    /// Open a SQLCipher-encrypted database. Only available with the
    /// `sqlcipher` feature; release builds must enable it. A plain build returns
    /// an error rather than pretending the file is encrypted.
    #[cfg(feature = "sqlcipher")]
    pub fn open_encrypted(path: impl AsRef<Path>, key: &str) -> StoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| StoreError::Migration(format!("create {parent:?}: {error}")))?;
        }
        let conn = Connection::open(&path)?;
        apply_key(&conn, key)?;
        // Keep decrypted page copies out of SQLCipher's memory when they are
        // freed; no-op on a plain SQLite connection.
        let _ = conn.execute_batch("PRAGMA cipher_memory_security = ON;");
        let mut store = Self {
            conn,
            path,
            key: Some(key.to_owned()),
        };
        store.configure()?;
        store.migrate()?;
        Ok(store)
    }

    /// Change the SQLCipher key of the open database. SQLCipher performs the
    /// page rewrite; the caller owns the crash-safety journal around it.
    #[cfg(feature = "sqlcipher")]
    pub fn rekey(&mut self, new_key: &str) -> StoreResult<()> {
        self.conn.execute_batch(&format!(
            "PRAGMA rekey = {};",
            sqlcipher_key_literal(new_key)
        ))?;
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        self.key = Some(new_key.to_owned());
        Ok(())
    }

    #[cfg(not(feature = "sqlcipher"))]
    pub fn open_encrypted(_path: impl AsRef<Path>, _key: &str) -> StoreResult<Self> {
        Err(StoreError::Backup(
            "this build does not include SQLCipher; rebuild with --features sqlcipher".into(),
        ))
    }

    /// Open a second, read-only connection for long-running exports. WAL lets
    /// this connection keep serving reads while the writer holds its mutex.
    pub fn open_read_only(path: impl AsRef<Path>) -> StoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let store = Self {
            conn,
            path,
            key: None,
        };
        store.configure_read_only()?;
        Ok(store)
    }

    #[cfg(feature = "sqlcipher")]
    pub fn open_read_only_encrypted(path: impl AsRef<Path>, key: &str) -> StoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        apply_key(&conn, key)?;
        let _ = conn.execute_batch("PRAGMA cipher_memory_security = ON;");
        let store = Self {
            conn,
            path,
            key: Some(key.to_owned()),
        };
        store.configure_read_only()?;
        Ok(store)
    }

    #[cfg(not(feature = "sqlcipher"))]
    pub fn open_read_only_encrypted(_path: impl AsRef<Path>, _key: &str) -> StoreResult<Self> {
        Err(StoreError::Backup(
            "this build does not include SQLCipher; rebuild with --features sqlcipher".into(),
        ))
    }

    pub fn open_in_memory() -> StoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        let mut store = Self {
            conn,
            path: PathBuf::from(":memory:"),
            key: None,
        };
        store.configure()?;
        store.migrate()?;
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_encrypted(&self) -> bool {
        self.key.is_some()
    }

    fn configure_read_only(&self) -> StoreResult<()> {
        self.conn.execute_batch(
            "PRAGMA query_only = ON;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -32000;",
        )?;
        Ok(())
    }

    fn configure(&mut self) -> StoreResult<()> {
        let _: String = self
            .conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        self.conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA synchronous = FULL;
             PRAGMA busy_timeout = 5000;
             PRAGMA secure_delete = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -64000;
             PRAGMA mmap_size = 268435456;",
        )?;
        Ok(())
    }

    pub fn migrate(&mut self) -> StoreResult<()> {
        self.migrate_to(SCHEMA_VERSION)
    }

    /// Apply migrations up to `target`. Production always calls this with
    /// `SCHEMA_VERSION`; tests use it to build a real older database instead
    /// of hand-assembling one and letting it drift from the migration files.
    fn migrate_to(&mut self, target: i64) -> StoreResult<()> {
        let mut version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let from_version = version;
        if version > SCHEMA_VERSION {
            return Err(StoreError::Migration(format!(
                "database schema {version} is newer than this binary ({SCHEMA_VERSION})"
            )));
        }
        if target <= version {
            return Ok(());
        }
        // Pre-migration snapshot: before any destructive step touches an
        // existing database, keep a byte-exact copy beside it so a faulty
        // migration can be rolled back by restoring the file. Fresh
        // installs (version 0) and in-memory stores are exempt.
        if version > 0 && self.path.as_os_str() != ":memory:" {
            // A bare filename has an empty parent; it still gets a snapshot
            // under `./backups` rather than migrating the only copy bare.
            let parent = self
                .path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let backups = parent.join("backups");
            let _ = std::fs::create_dir_all(&backups);
            let snapshot = backups.join(format!(
                "pre-migration-v{version}-{}.db",
                UtcInstant::now().millis()
            ));
            if let Err(error) = self.backup_to(&snapshot) {
                return Err(StoreError::Migration(format!(
                    "pre-migration snapshot failed (refusing to migrate the only copy): {error}"
                )));
            }
        }
        if version == 0 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(SCHEMA)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (1, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 1)?;
            tx.commit()?;
            version = 1;
        }
        if version < 2 && target >= 2 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Version 1 shipped during development with a slightly smaller
            // growth/offboarding schema while still reporting user_version 1.
            // Add the missing columns before indexing them so real databases
            // upgrade in place instead of failing on first launch.
            for (table, column, declaration) in [
                ("growth_assignments", "reviewer_email", "TEXT"),
                (
                    "growth_assignments",
                    "created_at",
                    "INTEGER NOT NULL DEFAULT 0",
                ),
                ("growth_assignments", "sent_at", "INTEGER"),
                ("growth_assignments", "submitted_at", "INTEGER"),
                ("offboarding_plans", "final_pay_run_id", "TEXT"),
            ] {
                if !column_exists(&tx, table, column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
                    ))?;
                }
            }
            let now = UtcInstant::now().millis();
            tx.execute(
                "UPDATE growth_assignments SET created_at = ?1 WHERE created_at = 0",
                params![now],
            )?;
            tx.execute_batch(INDEXES)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (2, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 2)?;
            tx.commit()?;
            version = 2;
        }
        if version < 3 && target >= 3 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // The v1 `import_runs` job table predates the export importer.
            // Evolve it in place; guards keep a re-run (e.g. a test that
            // resets user_version) from failing on existing columns.
            for (column, declaration) in [
                ("source_hash", "TEXT"),
                ("source_format", "TEXT NOT NULL DEFAULT 'hragents-export/1'"),
                ("tables_json", "TEXT NOT NULL DEFAULT '{}'"),
            ] {
                if !column_exists(&tx, "import_runs", column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE import_runs ADD COLUMN {column} {declaration}"
                    ))?;
                }
            }
            tx.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS import_runs_source_hash_idx
                 ON import_runs(source_hash) WHERE source_hash IS NOT NULL;",
            )?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (3, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 3)?;
            tx.commit()?;
            version = 3;
        }
        if version < 4 && target >= 4 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(IMPORT_SLICE)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (4, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 4)?;
            tx.commit()?;
            version = 4;
        }
        if version < 5 && target >= 5 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(ATTENDANCE)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (5, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 5)?;
            tx.commit()?;
            version = 5;
        }
        if version < 6 && target >= 6 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(COMPENSATION)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (6, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 6)?;
            tx.commit()?;
            version = 6;
        }
        if version < 7 && target >= 7 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !column_exists(&tx, "erasure_requests", "executed_by")? {
                tx.execute_batch(AUDIT_TRIGGERS)?;
            } else {
                tx.execute_batch(
                    "CREATE TRIGGER IF NOT EXISTS audit_log_no_update
                     BEFORE UPDATE ON audit_log BEGIN
                       SELECT RAISE(ABORT, 'audit_log is append-only');
                     END;
                     CREATE TRIGGER IF NOT EXISTS audit_log_no_delete
                     BEFORE DELETE ON audit_log BEGIN
                       SELECT RAISE(ABORT, 'audit_log is append-only');
                     END;",
                )?;
            }
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (7, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 7)?;
            tx.commit()?;
            version = 7;
        }
        if version < 8 && target >= 8 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !column_exists(&tx, "schedule_proposals", "confirmed_index")?
                && !column_exists(&tx, "schedule_proposals", "decided_at")?
            {
                tx.execute_batch(SCHEDULE_CONFIRMATION)?;
            } else {
                for column in ["confirmed_index", "decided_at"] {
                    if !column_exists(&tx, "schedule_proposals", column)? {
                        tx.execute_batch(&format!(
                            "ALTER TABLE schedule_proposals ADD COLUMN {column} INTEGER"
                        ))?;
                    }
                }
            }
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (8, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 8)?;
            tx.commit()?;
            version = 8;
        }
        if version < 9 && target >= 9 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(OUTBOX)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (9, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 9)?;
            tx.commit()?;
            version = 9;
        }
        if version < 10 && target >= 10 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !column_exists(&tx, "leave_types", "paid")? {
                tx.execute_batch(
                    "ALTER TABLE leave_types ADD COLUMN paid INTEGER NOT NULL DEFAULT 1
                     CHECK (paid IN (0,1));",
                )?;
            }
            tx.execute_batch(PAYROLL_CALENDAR)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (10, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 10)?;
            tx.commit()?;
            version = 10;
        }
        if version < 11 && target >= 11 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(IMPORT_CHAT)?;
            let now = UtcInstant::now().millis();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (11, ?1)",
                params![now],
            )?;
            tx.pragma_update(None, "user_version", 11)?;
            tx.commit()?;
            version = 11;
        }
        if version < 12 && target >= 12 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // v10 originally created a duplicate `public_holidays` table even
            // though v1 already had `holidays`. Merge any rows written through
            // the duplicate and keep the existing id/is_joint on a date clash;
            // the duplicate was the table the calendar read, so its name wins.
            let mut holidays_migrated = 0usize;
            let mut repaired_columns = false;
            if table_exists(&tx, "public_holidays")? {
                holidays_migrated = tx.execute(
                    "INSERT INTO holidays (id, date, name, is_joint)
                     SELECT 'hol_' || replace(date, '-', ''), date, name, 0
                     FROM public_holidays
                     WHERE 1
                     ON CONFLICT(date) DO UPDATE SET name = excluded.name",
                    [],
                )?;
                tx.execute_batch(
                    "DROP INDEX IF EXISTS public_holidays_year_idx;
                     DROP TABLE public_holidays;",
                )?;
            }
            // Repair columns that a partially applied v11 database may lack.
            // Each guard keeps a clean v10/v11 upgrade and a re-run harmless.
            for (table, column, declaration) in [
                (
                    "chat_conversations",
                    "operator_id",
                    "TEXT NOT NULL DEFAULT ''",
                ),
                ("chat_messages", "provider_used", "TEXT"),
                ("chat_messages", "model_used", "TEXT"),
                (
                    "import_batches",
                    "total_files",
                    "INTEGER NOT NULL DEFAULT 0",
                ),
                (
                    "import_batches",
                    "total_bytes",
                    "INTEGER NOT NULL DEFAULT 0",
                ),
                ("import_batches", "updated_at", "INTEGER NOT NULL DEFAULT 0"),
                ("import_batch_items", "staged_path", "TEXT"),
                ("import_batch_items", "bytes", "INTEGER NOT NULL DEFAULT 0"),
                (
                    "import_batch_items",
                    "updated_at",
                    "INTEGER NOT NULL DEFAULT 0",
                ),
            ] {
                if table_exists(&tx, table)? && !column_exists(&tx, table, column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
                    ))?;
                    repaired_columns = true;
                }
            }
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS chat_messages_conversation_idx
                    ON chat_messages(conversation_id, created_at);
                 CREATE INDEX IF NOT EXISTS chat_conversations_operator_idx
                    ON chat_conversations(operator_id, updated_at);",
            )?;
            let chat_messages: i64 =
                tx.query_row("SELECT COUNT(*) FROM chat_messages", [], |row| row.get(0))?;
            let holidays: i64 =
                tx.query_row("SELECT COUNT(*) FROM holidays", [], |row| row.get(0))?;
            let now = UtcInstant::now();
            // A fresh install has nothing to repair, so it gets no migration
            // receipt. Existing databases get one so the upgrade is auditable.
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.repaired",
                    "schema",
                    "12",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 12,
                        "holidays_migrated": holidays_migrated,
                        "holidays_total": holidays,
                        "chat_messages_total": chat_messages,
                        "columns_repaired": repaired_columns,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (12, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 12)?;
            tx.commit()?;
        }
        if version < 13 && target >= 13 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // A payroll period can have at most one approved run. Older
            // duplicates are retained for the audit trail but marked
            // superseded so they cannot be paid twice or counted twice.
            tx.execute(
                "UPDATE payroll_runs
                    SET status = 'superseded',
                        supersede_reason = 'migration 13: duplicate approved run'
                  WHERE status = 'approved'
                    AND id NOT IN (
                        SELECT id FROM (
                            SELECT id,
                                   ROW_NUMBER() OVER (
                                       PARTITION BY kind, period
                                       ORDER BY COALESCE(approved_at, created_at) DESC,
                                                created_at DESC
                                   ) AS rn
                              FROM payroll_runs
                             WHERE status = 'approved'
                        )
                        WHERE rn = 1
                    )",
                [],
            )?;
            tx.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS payroll_runs_one_approved_period_idx
                     ON payroll_runs(kind, period) WHERE status = 'approved';",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "13",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 13,
                        "payroll_approved_unique": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (13, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 13)?;
            tx.commit()?;
        }
        if version < 14 && target >= 14 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Preserve the human-readable offer terms and the message kind /
            // sent timestamp. The original slim tables silently discarded
            // them on reload.
            for (table, column, declaration) in [
                ("offers", "position_title", "TEXT NOT NULL DEFAULT ''"),
                ("offers", "note", "TEXT"),
                (
                    "candidate_communications",
                    "kind",
                    "TEXT NOT NULL DEFAULT 'update'",
                ),
                ("candidate_communications", "sent_at", "INTEGER"),
            ] {
                if !column_exists(&tx, table, column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
                    ))?;
                }
            }
            tx.execute_batch(
                "UPDATE offers
                    SET position_title = COALESCE(
                        (SELECT j.title
                           FROM applications a
                           JOIN jobs j ON j.id = a.job_id
                          WHERE a.id = offers.application_id),
                        ''
                    )
                  WHERE position_title = '';
                 UPDATE candidate_communications
                    SET sent_at = created_at
                  WHERE status = 'sent' AND sent_at IS NULL;",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "14",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 14,
                        "offer_terms_preserved": true,
                        "message_kind_preserved": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (14, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 14)?;
            tx.commit()?;
        }
        if version < 15 && target >= 15 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // The signed run now retains the exact one-period figures the
            // operator entered, and staff loans have a real ledger so a
            // payroll deduction can reduce a balance instead of being an
            // unverifiable free-text amount.
            if !column_exists(&tx, "payroll_runs", "operator_inputs_json")? {
                tx.execute_batch(
                    "ALTER TABLE payroll_runs ADD COLUMN operator_inputs_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(operator_inputs_json));",
                )?;
            }
            for (table, column, declaration) in [
                ("offers", "letter_document_id", "TEXT"),
                ("offers", "signature_name", "TEXT"),
                ("offers", "signature_hash", "TEXT"),
                ("offers", "signed_at", "INTEGER"),
            ] {
                if !column_exists(&tx, table, column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
                    ))?;
                }
            }
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS employee_loans (
                    id                      TEXT PRIMARY KEY,
                    employee_id             TEXT NOT NULL,
                    principal_sen           INTEGER NOT NULL CHECK (principal_sen > 0),
                    monthly_installment_sen INTEGER NOT NULL CHECK (monthly_installment_sen > 0),
                    outstanding_sen         INTEGER NOT NULL CHECK (outstanding_sen >= 0),
                    start_date              TEXT NOT NULL,
                    status                  TEXT NOT NULL CHECK (status IN ('active','closed')),
                    note                    TEXT,
                    created_at              INTEGER NOT NULL,
                    updated_at              INTEGER NOT NULL
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS employee_loans_employee_idx
                    ON employee_loans(employee_id, status);
                 CREATE TABLE IF NOT EXISTS notifications (
                    id            TEXT PRIMARY KEY,
                    dedupe_key    TEXT NOT NULL UNIQUE,
                    kind          TEXT NOT NULL,
                    title         TEXT NOT NULL,
                    detail        TEXT NOT NULL,
                    due_on        TEXT,
                    severity      TEXT NOT NULL,
                    subject_type  TEXT NOT NULL,
                    subject_id    TEXT NOT NULL,
                    created_at    INTEGER NOT NULL,
                    read_at       INTEGER,
                    dismissed_at  INTEGER
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS notifications_open_idx
                    ON notifications(dismissed_at, created_at DESC);",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "15",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 15,
                        "payroll_operator_inputs": true,
                        "employee_loans": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (15, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 15)?;
            tx.commit()?;
        }
        if version < 16 && target >= 16 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS statutory_reviews (
                    id                  TEXT PRIMARY KEY,
                    subject_kind        TEXT NOT NULL CHECK (subject_kind IN ('rate_table','policy','payroll_run','annual_report')),
                    subject_id          TEXT NOT NULL,
                    content_hash        TEXT NOT NULL,
                    reviewer_name       TEXT NOT NULL,
                    reviewer_firm       TEXT,
                    reviewer_reference  TEXT NOT NULL,
                    reviewed_on         TEXT NOT NULL,
                    scope               TEXT NOT NULL CHECK (scope IN ('rate_table','thr_policy','final_settlement','annual_pph21')),
                    note                TEXT,
                    created_at          INTEGER NOT NULL,
                    operator_id         TEXT NOT NULL
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS statutory_reviews_subject_idx
                    ON statutory_reviews(subject_kind, subject_id, reviewed_on DESC);
                 CREATE TABLE IF NOT EXISTS employee_archives (
                    id              TEXT PRIMARY KEY,
                    employee_id     TEXT NOT NULL,
                    archive_name    TEXT NOT NULL,
                    archive_sha256  TEXT NOT NULL,
                    format_version  TEXT NOT NULL,
                    created_at      INTEGER NOT NULL,
                    operator_id     TEXT NOT NULL
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS employee_archives_employee_idx
                    ON employee_archives(employee_id, created_at DESC);",
            )?;
            for (table, column, declaration) in [
                ("notifications", "code", "TEXT"),
                (
                    "notifications",
                    "params_json",
                    "TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(params_json))",
                ),
            ] {
                if !column_exists(&tx, table, column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
                    ))?;
                }
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "16",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 16,
                        "statutory_reviews": true,
                        "employee_archives": true,
                        "structured_notifications": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (16, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 16)?;
            tx.commit()?;
        }
        if version < 17 && target >= 17 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // AI-assisted interviews: session holds a frozen rubric snapshot
            // plus guide/evidence/summary JSON blobs (same convention as
            // evaluations.evidence_json); scorecards keep one row per
            // operator version so a human amendment never overwrites the
            // original rating. Transcripts live as encrypted candidate
            // documents, so erasure removes them with the candidate.
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS interview_sessions (
                    id                     TEXT PRIMARY KEY,
                    application_id         TEXT NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
                    schedule_proposal_id   TEXT,
                    rubric_json            TEXT NOT NULL CHECK (json_valid(rubric_json)),
                    status                 TEXT NOT NULL CHECK (status IN ('scheduled','in_progress','awaiting_ratings','submitted','debrief_confirmed')),
                    transcript_document_id TEXT,
                    transcript_sha256      TEXT,
                    guide_json             TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(guide_json)),
                    evidence_json          TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(evidence_json)),
                    summary_ai             TEXT,
                    summary_final          TEXT,
                    summary_confirmed_by   TEXT,
                    summary_confirmed_at   INTEGER,
                    created_by             TEXT NOT NULL,
                    created_at             INTEGER NOT NULL
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS interview_sessions_application_idx
                     ON interview_sessions(application_id, created_at DESC);
                 CREATE TABLE IF NOT EXISTS interview_scorecards (
                    id                 TEXT PRIMARY KEY,
                    session_id         TEXT NOT NULL REFERENCES interview_sessions(id) ON DELETE CASCADE,
                    operator_id        TEXT NOT NULL,
                    status             TEXT NOT NULL CHECK (status IN ('draft','submitted','superseded')),
                    ratings_json       TEXT NOT NULL CHECK (json_valid(ratings_json)),
                    version            INTEGER NOT NULL DEFAULT 1,
                    created_at         INTEGER NOT NULL,
                    submitted_at       INTEGER,
                    UNIQUE (session_id, operator_id, version)
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS interview_scorecards_session_idx
                     ON interview_scorecards(session_id, status);",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "17",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 17,
                        "interview_sessions": true,
                        "interview_scorecards": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (17, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 17)?;
            tx.commit()?;
        }
        if version < 18 && target >= 18 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Maker–checker: record who computed each payroll run so the
            // approver cannot be the same person when a second active
            // operator exists. Nullable: runs computed before this version
            // keep NULL and stay approvable (flagged in audit payloads).
            if !column_exists(&tx, "payroll_runs", "computed_by")? {
                tx.execute_batch("ALTER TABLE payroll_runs ADD COLUMN computed_by TEXT;")?;
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "18",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 18,
                        "payroll_computed_by": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (18, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 18)?;
            tx.commit()?;
        }
        if version < 19 && target >= 19 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // RBAC: widen the operator role CHECK so narrower roles can be
            // issued. SQLite cannot alter a CHECK in place, so rebuild the
            // table preserving every row. Existing operators keep
            // 'hr_operator' (full access) — no account loses capability in
            // the upgrade; narrowing is an explicit admin action afterwards.
            tx.execute_batch(
                "PRAGMA foreign_keys = OFF;
                 CREATE TABLE operator_v19 (
                    id            TEXT PRIMARY KEY,
                    username      TEXT NOT NULL UNIQUE,
                    display_name  TEXT NOT NULL,
                    password_hash TEXT NOT NULL,
                    role          TEXT NOT NULL DEFAULT 'hr_operator'
                                  CHECK (role IN ('hr_operator','hr_admin','payroll_preparer','payroll_approver','read_only_auditor')),
                    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
                    created_at    INTEGER NOT NULL
                 ) STRICT;
                 INSERT INTO operator_v19 (id, username, display_name, password_hash, role, active, created_at)
                 SELECT id, username, display_name, password_hash, role, active, created_at FROM operator;
                 DROP TABLE operator;
                 ALTER TABLE operator_v19 RENAME TO operator;
                 PRAGMA foreign_keys = ON;",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "19",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 19,
                        "operator_roles_widened": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (19, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 19)?;
            tx.commit()?;
        }
        if version < 20 && target >= 20 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Track who requested each erasure so approve/execute can
            // enforce separation of duties. Nullable for historical rows.
            if !column_exists(&tx, "erasure_requests", "requested_by")? {
                tx.execute_batch("ALTER TABLE erasure_requests ADD COLUMN requested_by TEXT;")?;
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "20",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 20,
                        "erasure_requested_by": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (20, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 20)?;
            tx.commit()?;
        }
        if version < 21 && target >= 21 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Per-employee shift assignment. Nullable: NULL keeps the
            // company-default first shift, so existing installs and
            // single-shift companies are unchanged.
            if !column_exists(&tx, "employees", "shift_id")? {
                tx.execute_batch(
                    "ALTER TABLE employees ADD COLUMN shift_id TEXT REFERENCES attendance_shifts(id) ON DELETE SET NULL;",
                )?;
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "21",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 21,
                        "employee_shift_id": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (21, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 21)?;
            tx.commit()?;
        }
        if version < 22 && target >= 22 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Persisted Ask proposals: a proposal card must survive a
            // restart so the operator can still confirm (or cancel) it.
            // One row per assistant message that carried a proposal;
            // status moves pending -> executed/cancelled exactly once.
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS ask_proposals (
                    id TEXT PRIMARY KEY,
                    conversation_id TEXT NOT NULL,
                    message_id TEXT NOT NULL,
                    proposal_json TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'pending',
                    resolution TEXT,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS ask_proposals_conversation_idx
                    ON ask_proposals(conversation_id, created_at);",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "22",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 22,
                        "ask_proposals": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (22, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 22)?;
            tx.commit()?;
        }
        if version < 23 && target >= 23 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Rolling Ask conversation summary: the extractive digest of
            // turns older than the recent window lives on the canonical
            // conversation row. Nullable: NULL means no summary yet
            // (short conversations replay raw only).
            if !column_exists(&tx, "chat_conversations", "summary_text")? {
                tx.execute_batch("ALTER TABLE chat_conversations ADD COLUMN summary_text TEXT;")?;
            }
            if !column_exists(&tx, "chat_conversations", "summary_through_id")? {
                tx.execute_batch(
                    "ALTER TABLE chat_conversations ADD COLUMN summary_through_id TEXT;",
                )?;
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "23",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 23,
                        "conversation_summary": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (23, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 23)?;
            tx.commit()?;
        }
        if version < 24 && target >= 24 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Offer drafter tracking (approval separation of duties) plus
            // the scale-audit index batch: sort orders and filtered scans
            // that forced full-table sorts at 10k-employee scale.
            if !column_exists(&tx, "offers", "created_by")? {
                tx.execute_batch("ALTER TABLE offers ADD COLUMN created_by TEXT;")?;
            }
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS employees_name_idx
                     ON employees(full_name);
                 CREATE INDEX IF NOT EXISTS candidates_created_idx
                     ON candidates(created_at DESC);
                 CREATE INDEX IF NOT EXISTS applications_priority_idx
                     ON applications(priority DESC, created_at);
                 CREATE INDEX IF NOT EXISTS documents_sha256_idx
                     ON documents(sha256);
                 CREATE INDEX IF NOT EXISTS documents_uploaded_idx
                     ON documents(uploaded_at DESC);
                 CREATE INDEX IF NOT EXISTS audit_action_created_idx
                     ON audit_log(action, created_at);
                 CREATE INDEX IF NOT EXISTS chat_messages_created_idx
                     ON chat_messages(created_at);
                 CREATE INDEX IF NOT EXISTS ask_proposals_created_idx
                     ON ask_proposals(created_at);
                 CREATE INDEX IF NOT EXISTS approvals_subject_idx
                     ON approvals(status, kind, subject_type, subject_id);
                 CREATE INDEX IF NOT EXISTS approvals_created_idx
                     ON approvals(created_at DESC);
                 CREATE INDEX IF NOT EXISTS contracts_status_end_idx
                     ON contracts(status, end_date);
                 CREATE INDEX IF NOT EXISTS offers_status_expires_idx
                     ON offers(status, expires_on);
                 CREATE INDEX IF NOT EXISTS leave_balances_year_idx
                     ON leave_balances(year, employee_id);
                 CREATE INDEX IF NOT EXISTS candidate_comms_created_idx
                     ON candidate_communications(created_at DESC);
                 CREATE INDEX IF NOT EXISTS candidate_comms_outbox_idx
                     ON candidate_communications(status, direction, created_at);
                 CREATE INDEX IF NOT EXISTS pending_effects_completed_idx
                     ON pending_effects(completed_at DESC)
                     WHERE completed_at IS NOT NULL;",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "24",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 24,
                        "offer_created_by": true,
                        "scale_indexes": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (24, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 24)?;
            tx.commit()?;
        }
        if version < 25 && target >= 25 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Reusable candidate-message templates (operator-authored
            // skeletons with {name}-style placeholders).
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS message_templates (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    channel TEXT NOT NULL,
                    subject TEXT,
                    body TEXT NOT NULL,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 CREATE UNIQUE INDEX IF NOT EXISTS message_templates_name_idx
                     ON message_templates(lower(name));",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "25",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 25,
                        "message_templates": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (25, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 25)?;
            tx.commit()?;
        }
        if version < 26 && target >= 26 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Adjustment (delta) runs record the approved Monthly run
            // they correct; superseding a referenced baseline is refused.
            if !column_exists(&tx, "payroll_runs", "baseline_run_id")? {
                tx.execute_batch("ALTER TABLE payroll_runs ADD COLUMN baseline_run_id TEXT;")?;
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "26",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 26,
                        "payroll_baseline_run_id": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (26, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 26)?;
            tx.commit()?;
        }
        if version < 27 && target >= 27 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Hiring expansion (picture workflow): FPPK requisition +
            // FAD criteria on jobs, structured DCK profile on
            // candidates, talent-pool flag on applications, and the
            // assessments table (psikotes results + final reviews).
            for (table, column, ddl) in [
                ("jobs", "description", "TEXT"),
                ("jobs", "requisition_no", "TEXT"),
                ("jobs", "requested_by", "TEXT"),
                ("jobs", "justification", "TEXT"),
                ("jobs", "approved_by", "TEXT"),
                ("jobs", "approved_at", "INTEGER"),
                ("jobs", "posting_channels_json", "TEXT"),
                ("jobs", "fad_required_majors_json", "TEXT"),
                ("jobs", "fad_min_gpa_centi", "INTEGER"),
                ("jobs", "fad_min_experience_months", "INTEGER"),
                ("jobs", "fad_min_accreditation", "TEXT"),
                ("candidates", "major", "TEXT"),
                ("candidates", "university", "TEXT"),
                ("candidates", "accreditation", "TEXT"),
                ("candidates", "gpa_centi", "INTEGER"),
                ("candidates", "experience_months", "INTEGER"),
                ("candidates", "address", "TEXT"),
                ("applications", "talent_pool", "INTEGER NOT NULL DEFAULT 0"),
            ] {
                if !column_exists(&tx, table, column)? {
                    tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl};"))?;
                }
            }
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS assessments (
                     id TEXT PRIMARY KEY,
                     application_id TEXT NOT NULL,
                     kind TEXT NOT NULL,
                     source TEXT NOT NULL,
                     external_ref TEXT,
                     dominant_bucket TEXT,
                     aptitude_bp INTEGER,
                     passed_standard INTEGER,
                     override_passed INTEGER NOT NULL DEFAULT 0,
                     override_reason TEXT,
                     payload_json TEXT,
                     note TEXT,
                     recorded_by TEXT,
                     created_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS assessments_application_idx
                     ON assessments(application_id, created_at DESC);",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "27",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 27,
                        "hiring_expansion": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (27, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 27)?;
            tx.commit()?;
        }
        if version < 28 && target >= 28 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Attendance portal (geofenced employee punches + PIN
            // credentials), employee complaints, and the Resend email
            // outbox. Rebuild attendance_checkins so the source CHECK
            // accepts 'portal' (approved portal punches materialize a
            // check-in row).
            tx.execute_batch(
                "ALTER TABLE attendance_checkins RENAME TO attendance_checkins_old;
                 CREATE TABLE attendance_checkins (
                     id          TEXT PRIMARY KEY,
                     employee_id TEXT NOT NULL REFERENCES employees(id),
                     date        TEXT NOT NULL,
                     in_minute   INTEGER NOT NULL CHECK (in_minute BETWEEN 0 AND 1440),
                     out_minute  INTEGER NOT NULL CHECK (out_minute BETWEEN 0 AND 1440),
                     source      TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual','import','portal')),
                     note        TEXT,
                     created_at  INTEGER NOT NULL,
                     UNIQUE (employee_id, date)
                 ) STRICT;
                 INSERT INTO attendance_checkins (id, employee_id, date, in_minute, out_minute, source, note, created_at)
                     SELECT id, employee_id, date, in_minute, out_minute, source, note, created_at
                     FROM attendance_checkins_old;
                 DROP TABLE attendance_checkins_old;
                 CREATE INDEX IF NOT EXISTS attendance_checkins_employee_date_idx
                     ON attendance_checkins(employee_id, date);
                 CREATE INDEX IF NOT EXISTS attendance_checkins_date_idx
                     ON attendance_checkins(date);
                 CREATE TABLE IF NOT EXISTS portal_punches (
                     id TEXT PRIMARY KEY,
                     employee_id TEXT NOT NULL,
                     work_date TEXT NOT NULL,
                     kind TEXT NOT NULL,
                     at INTEGER NOT NULL,
                     minute INTEGER NOT NULL,
                     latitude REAL NOT NULL,
                     longitude REAL NOT NULL,
                     accuracy_m REAL,
                     distance_m REAL NOT NULL,
                     location_id TEXT NOT NULL,
                     location_name TEXT NOT NULL,
                     radius_m INTEGER NOT NULL,
                     status TEXT NOT NULL,
                     review_note TEXT,
                     reviewed_by TEXT,
                     reviewed_at INTEGER,
                     created_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS portal_punches_employee_idx
                     ON portal_punches(employee_id, work_date);
                 CREATE INDEX IF NOT EXISTS portal_punches_status_idx
                     ON portal_punches(status, work_date);
                 CREATE TABLE IF NOT EXISTS employee_portal_credentials (
                     employee_id TEXT PRIMARY KEY,
                     pin_hash TEXT NOT NULL,
                     active INTEGER NOT NULL DEFAULT 1,
                     failed_attempts INTEGER NOT NULL DEFAULT 0,
                     locked_until INTEGER,
                     last_login_at INTEGER,
                     created_at INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS complaints (
                     id TEXT PRIMARY KEY,
                     employee_id TEXT NOT NULL,
                     anonymous INTEGER NOT NULL DEFAULT 0,
                     category TEXT NOT NULL,
                     title TEXT NOT NULL,
                     body TEXT NOT NULL,
                     status TEXT NOT NULL,
                     created_at INTEGER NOT NULL,
                     updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS complaints_status_idx
                     ON complaints(status, updated_at);
                 CREATE INDEX IF NOT EXISTS complaints_employee_idx
                     ON complaints(employee_id, created_at);
                 CREATE TABLE IF NOT EXISTS complaint_messages (
                     id TEXT PRIMARY KEY,
                     complaint_id TEXT NOT NULL,
                     author TEXT NOT NULL,
                     operator_id TEXT,
                     body TEXT NOT NULL,
                     created_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS complaint_messages_complaint_idx
                     ON complaint_messages(complaint_id, created_at);
                 CREATE TABLE IF NOT EXISTS email_outbox (
                     id TEXT PRIMARY KEY,
                     event TEXT NOT NULL,
                     to_address TEXT NOT NULL,
                     subject TEXT NOT NULL,
                     body TEXT NOT NULL,
                     status TEXT NOT NULL,
                     provider TEXT NOT NULL,
                     provider_id TEXT,
                     error TEXT,
                     attempts INTEGER NOT NULL DEFAULT 0,
                     created_at INTEGER NOT NULL,
                     sent_at INTEGER
                 );
                 CREATE INDEX IF NOT EXISTS email_outbox_created_idx
                     ON email_outbox(created_at DESC);",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "28",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 28,
                        "attendance_portal_complaints_email": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (28, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 28)?;
            tx.commit()?;
        }
        if version < 29 && target >= 29 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Link explicit candidate-message emails to their message so
            // retries reconcile the message state and consent checks.
            // Guarded: a rewound user_version over a physically-newer
            // schema (backup restore / repair paths) must not re-add it.
            let has_message_id: i64 = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('email_outbox') WHERE name = 'message_id')",
                [],
                |row| row.get(0),
            )?;
            if has_message_id == 0 {
                tx.execute_batch("ALTER TABLE email_outbox ADD COLUMN message_id TEXT;")?;
            }
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "29",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 29,
                        "email_outbox_message_link": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (29, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 29)?;
            tx.commit()?;
        }
        if version < 30 && target >= 30 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Document replace lineage: a replacement row records the
            // document it `replaces_document_id`, and the retired row
            // records `replaced_by_document_id` (blob and row retained
            // for audit; replaced rows drop out of active lists/search).
            // Guarded per column so a rewound user_version over a
            // physically-newer schema (backup restore / repair paths)
            // must not re-add them.
            for column in ["replaces_document_id", "replaced_by_document_id"] {
                if !column_exists(&tx, "documents", column)? {
                    tx.execute_batch(&format!("ALTER TABLE documents ADD COLUMN {column} TEXT;"))?;
                }
            }
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS documents_replaced_by_idx
                     ON documents(replaced_by_document_id);
                 CREATE INDEX IF NOT EXISTS documents_replaces_idx
                     ON documents(replaces_document_id);",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "30",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 30,
                        "document_replacement_lineage": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (30, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 30)?;
            tx.commit()?;
        }
        if version < 31 && target >= 31 {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Chained adjustments + external-gate integrations (Wave 2):
            // 1. Payroll uniqueness. Adj1 and Adj2 are BOTH approved at
            //    once (Adj2 corrects Adj1's effective line), so the v13
            //    one-approved-per-(kind, period) index would forbid the
            //    chain. Monthly/THR/Final keep one approved run per
            //    period; approved Adjustments are unique per
            //    (period, predecessor) instead — competing deltas onto
            //    the same baseline still cannot both land (the service
            //    guard refuses them first with a typed error).
            // 2. jobs.expires_on feeds job-board syndication expiry.
            // 3. messaging_outbox mirrors email_outbox for WhatsApp/SMS.
            // 4. candidate_interview_* persists the async candidate
            //    interviewer sessions (hash-only tokens; answers are
            //    child rows, one per question).
            if !column_exists(&tx, "jobs", "expires_on")? {
                tx.execute_batch("ALTER TABLE jobs ADD COLUMN expires_on TEXT;")?;
            }
            tx.execute_batch(
                "DROP INDEX IF EXISTS payroll_runs_one_approved_period_idx;
                 CREATE UNIQUE INDEX IF NOT EXISTS payroll_runs_one_approved_period_idx
                     ON payroll_runs(kind, period)
                     WHERE status = 'approved' AND kind <> 'adjustment';
                 CREATE UNIQUE INDEX IF NOT EXISTS payroll_runs_one_approved_adjustment_idx
                     ON payroll_runs(period, baseline_run_id)
                     WHERE status = 'approved' AND kind = 'adjustment'
                       AND baseline_run_id IS NOT NULL;
                 CREATE TABLE IF NOT EXISTS messaging_outbox (
                     id TEXT PRIMARY KEY,
                     provider TEXT NOT NULL,
                     channel TEXT NOT NULL,
                     recipient_msisdn TEXT NOT NULL,
                     sender_msisdn TEXT,
                     purpose TEXT NOT NULL DEFAULT 'hiring',
                     template_id TEXT,
                     body TEXT NOT NULL,
                     status TEXT NOT NULL DEFAULT 'queued'
                         CHECK (status IN ('queued','sending','sent','delivered','read','failed','undelivered','canceled')),
                     provider_message_id TEXT,
                     error TEXT,
                     error_code TEXT,
                     attempts INTEGER NOT NULL DEFAULT 0,
                     candidate_id TEXT,
                     application_id TEXT,
                     employee_id TEXT,
                     complaint_id TEXT,
                     message_id TEXT,
                     created_by TEXT NOT NULL,
                     created_at INTEGER NOT NULL,
                     sent_at INTEGER,
                     updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS messaging_outbox_status_idx
                     ON messaging_outbox(status, created_at);
                 CREATE TABLE IF NOT EXISTS candidate_interview_sessions (
                     id TEXT PRIMARY KEY,
                     application_id TEXT NOT NULL,
                     candidate_id TEXT,
                     token_hash_hex TEXT NOT NULL UNIQUE,
                     questions_json TEXT NOT NULL,
                     state TEXT NOT NULL DEFAULT 'draft'
                         CHECK (state IN ('draft','sent','opened','in_progress','submitted','reviewed')),
                     consent_notice_version TEXT NOT NULL DEFAULT '',
                     approved_by TEXT,
                     reviewed_by TEXT,
                     sent_at INTEGER,
                     opened_at INTEGER,
                     expires_at INTEGER NOT NULL,
                     submitted_at INTEGER,
                     reviewed_at INTEGER,
                     created_by TEXT NOT NULL,
                     created_at INTEGER NOT NULL,
                     updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS candidate_interview_app_idx
                     ON candidate_interview_sessions(application_id);
                 CREATE INDEX IF NOT EXISTS candidate_interview_token_idx
                     ON candidate_interview_sessions(token_hash_hex);
                 CREATE TABLE IF NOT EXISTS messaging_opt_outs (
                     channel TEXT NOT NULL,
                     msisdn TEXT NOT NULL,
                     opted_out_at INTEGER NOT NULL,
                     source TEXT NOT NULL,
                     PRIMARY KEY (channel, msisdn)
                 );
                 CREATE TABLE IF NOT EXISTS candidate_interview_answers (
                     session_id TEXT NOT NULL,
                     question_id TEXT NOT NULL,
                     answer_text TEXT NOT NULL,
                     created_at INTEGER NOT NULL,
                     updated_at INTEGER NOT NULL,
                     PRIMARY KEY (session_id, question_id)
                 );",
            )?;
            let now = UtcInstant::now();
            if from_version > 0 {
                Store::append_audit_in(
                    &tx,
                    &AuditActor::system("migration"),
                    "schema.migrated",
                    "schema",
                    "31",
                    &serde_json::json!({
                        "from_version": from_version,
                        "to_version": 31,
                        "payroll_chained_adjustment_unique": true,
                        "job_expiry": true,
                        "messaging_outbox": true,
                        "candidate_interviews": true,
                    }),
                    now,
                )?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (31, ?1)",
                params![now.millis()],
            )?;
            tx.pragma_update(None, "user_version", 31)?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> StoreResult<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    // ------------------------------------------------------------------
    // Company, operators, settings
    // ------------------------------------------------------------------

    pub fn set_company(
        &mut self,
        legal_name: &str,
        npwp: Option<&str>,
        address: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<String> {
        let id = CompanyId::new().to_string();
        self.conn.execute(
            "INSERT INTO company (id, legal_name, npwp, address, timezone, currency, created_at)
             VALUES (?1, ?2, ?3, ?4, 'Asia/Jakarta', 'IDR', ?5)
             ON CONFLICT(id) DO UPDATE SET legal_name=excluded.legal_name,
                npwp=excluded.npwp, address=excluded.address",
            params![id, legal_name, npwp, address, now.millis()],
        )?;
        Ok(id)
    }

    pub fn company_name(&self) -> StoreResult<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT legal_name FROM company LIMIT 1", [], |row| {
                row.get(0)
            })
            .optional()?)
    }

    pub fn company_details(&self) -> StoreResult<Option<CompanyDetails>> {
        Ok(self
            .conn
            .query_row(
                "SELECT legal_name, npwp, address FROM company LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?)
    }

    pub fn update_company(
        &mut self,
        legal_name: &str,
        npwp: Option<&str>,
        address: Option<&str>,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE company SET legal_name = ?1, npwp = ?2, address = ?3
              WHERE id = (SELECT id FROM company ORDER BY created_at LIMIT 1)",
            params![legal_name, npwp, address],
        )?;
        if changed == 0 {
            self.set_company(legal_name, npwp, address, UtcInstant::now())?;
        }
        Ok(())
    }

    pub fn insert_operator(&mut self, operator: &Operator) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO operator (id, username, display_name, password_hash, role, active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                operator.id.to_string(),
                operator.username,
                operator.display_name,
                operator.password_hash,
                operator.role.as_str(),
                i64::from(operator.active),
                operator.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn save_operator(&mut self, operator: &Operator) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO operator (id, username, display_name, password_hash, role, active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                username=excluded.username, display_name=excluded.display_name,
                password_hash=excluded.password_hash, role=excluded.role,
                active=excluded.active",
            params![
                operator.id.to_string(),
                operator.username,
                operator.display_name,
                operator.password_hash,
                operator.role.as_str(),
                i64::from(operator.active),
                operator.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn operator_by_username(&self, username: &str) -> StoreResult<Option<Operator>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, username, display_name, password_hash, role, active, created_at
                 FROM operator WHERE username = ?1",
                params![username],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()?;
        row.map(|row| {
            Ok(Operator {
                id: parse_id(&row.0, "operator")?,
                username: row.1,
                display_name: row.2,
                password_hash: row.3,
                role: Role::parse(&row.4).unwrap_or(Role::HrOperator),
                active: row.5 != 0,
                created_at: instant(row.6)?,
            })
        })
        .transpose()
    }

    pub fn list_operators(&self) -> StoreResult<Vec<Operator>> {
        let mut statement = self.conn.prepare(
            "SELECT id, username, display_name, password_hash, role, active, created_at
             FROM operator ORDER BY created_at",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?;
        let mut operators = Vec::new();
        for row in rows {
            let row = row?;
            operators.push(Operator {
                id: parse_id(&row.0, "operator")?,
                username: row.1,
                display_name: row.2,
                password_hash: row.3,
                role: Role::parse(&row.4).unwrap_or(Role::HrOperator),
                active: row.5 != 0,
                created_at: instant(row.6)?,
            });
        }
        Ok(operators)
    }

    pub fn operator_count(&self) -> StoreResult<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM operator", [], |row| row.get(0))?)
    }

    /// Import employees from a `hragents-export/1` file in one transaction.
    /// Rows are idempotent on the natural key `employee_no`: re-importing the
    /// same file inserts nothing. Managers resolve by natural key because the
    /// Python UUIDs are preserved as row IDs. Fails closed on the first
    /// invalid row with nothing written.
    pub fn import_employees(
        &mut self,
        rows: &[Employee],
        actor: &AuditActor,
        source: &str,
        source_hash: &str,
        source_format: &str,
        created_at: UtcInstant,
    ) -> StoreResult<ImportReport> {
        for employee in rows {
            employee.validate()?;
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let already: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM import_runs WHERE source_hash = ?1)",
            params![source_hash],
            |row| row.get(0),
        )?;
        if already {
            return Ok(ImportReport {
                inserted: 0,
                skipped: rows.len(),
                managers_linked: 0,
                managers_unresolved: 0,
                already_imported: true,
            });
        }
        let mut inserted = 0usize;
        let mut skipped = 0usize;
        for employee in rows {
            let changed = tx.execute(
                "INSERT INTO employees
                 (id, employee_no, full_name, preferred_name, email, phone, job_title, org_unit,
                  manager_id, status, hire_date, end_date, birth_date, ptkp_status, dependents,
                  jkk_risk_class, npwp, bank_name, bank_account, bpjs_kesehatan_no,
                  bpjs_ketenagakerjaan_no, created_at, updated_at, version, shift_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,1,?24)
                 ON CONFLICT(employee_no) DO NOTHING",
                params![
                    employee.id.to_string(),
                    employee.employee_no,
                    employee.full_name,
                    employee.preferred_name,
                    employee.email,
                    employee.phone,
                    employee.job_title,
                    employee.org_unit,
                    employee.manager_id.map(|id| id.to_string()),
                    employee.status.as_str(),
                    employee.hire_date.to_string(),
                    employee.end_date.map(|date| date.to_string()),
                    employee.birth_date.map(|date| date.to_string()),
                    employee.ptkp_status,
                    i64::from(employee.dependents),
                    employee.jkk_risk_class.map(i64::from),
                    employee.npwp,
                    employee.bank_name,
                    employee.bank_account,
                    employee.bpjs_kesehatan_no,
                    employee.bpjs_ketenagakerjaan_no,
                    employee.created_at.millis(),
                    employee.updated_at.millis(),
                    employee.shift_id.map(|id| id.to_string()),
                ],
            )?;
            if changed == 1 {
                inserted += 1;
            } else {
                skipped += 1;
            }
        }
        let mut managers_linked = 0usize;
        let mut managers_unresolved = 0usize;
        for employee in rows {
            let Some(manager_id) = employee.manager_id else {
                continue;
            };
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM employees WHERE id = ?1)",
                params![manager_id.to_string()],
                |row| row.get(0),
            )?;
            if !exists {
                managers_unresolved += 1;
                continue;
            }
            let changed = tx.execute(
                "UPDATE employees SET manager_id = ?1, updated_at = ?2 WHERE employee_no = ?3",
                params![
                    manager_id.to_string(),
                    created_at.millis(),
                    employee.employee_no
                ],
            )?;
            managers_linked += changed;
        }
        tx.execute(
            "INSERT INTO import_runs
             (id, source, status, rows_read, rows_written, errors_json, started_at,
              finished_at, source_hash, source_format, tables_json)
             VALUES (?1, ?2, 'completed', ?3, ?4, '[]', ?5, ?5, ?6, ?7, ?8)",
            params![
                uuid::Uuid::new_v4().to_string(),
                source,
                rows.len() as i64,
                inserted as i64,
                created_at.millis(),
                source_hash,
                source_format,
                serde_json::json!({"employees": {"inserted": inserted, "skipped": skipped}})
                    .to_string(),
            ],
        )?;
        Self::append_audit_in(
            &tx,
            actor,
            "employees.imported",
            "employee",
            source_hash,
            &serde_json::json!({
                "source_hash": source_hash,
                "inserted": inserted,
                "skipped": skipped,
                "managers_linked": managers_linked,
            }),
            created_at,
        )?;
        tx.commit()?;
        Ok(ImportReport {
            inserted,
            skipped,
            managers_linked,
            managers_unresolved,
            already_imported: false,
        })
    }

    /// Import leave types and requests from a `hragents-export/1` file in one
    /// transaction. Types are idempotent on their preserved IDs; requests are
    /// idempotent the same way. A request whose employee is absent from both
    /// the database and this import fails the whole import with nothing
    /// written. Drafts never reach this method; the importer counts them as
    /// skipped instead.
    pub fn import_leave(&mut self, batch: LeaveImportBatch<'_>) -> StoreResult<LeaveImportReport> {
        let LeaveImportBatch {
            types,
            requests,
            drafts_skipped,
            actor,
            source,
            source_hash,
            source_format,
            created_at,
        } = batch;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // The same file hash is reused across slices (employees, then leave),
        // so slice identity comes from the recorded per-table outcome.
        let already: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM import_runs WHERE source_hash = ?1 AND source_format = ?2 AND tables_json LIKE '%leave_requests%')",
            params![source_hash, source_format],
            |row| row.get(0),
        )?;
        if already {
            return Ok(LeaveImportReport {
                types_inserted: 0,
                types_skipped: types.len(),
                requests_inserted: 0,
                requests_skipped: requests.len(),
                drafts_skipped,
                already_imported: true,
            });
        }
        let mut types_inserted = 0usize;
        for leave_type in types {
            let changed = tx.execute(
                "INSERT INTO leave_types (id, name, annual_quota_x2, carry_over_max_x2, requires_attachment, active)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1)
                 ON CONFLICT(id) DO NOTHING",
                params![
                    leave_type.id.to_string(),
                    leave_type.name,
                    leave_type.annual_quota_x2,
                    leave_type.carry_over_max_x2,
                    i64::from(leave_type.requires_attachment),
                ],
            )?;
            types_inserted += changed;
        }
        let mut requests_inserted = 0usize;
        for request in requests {
            let employee_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM employees WHERE id = ?1)",
                params![request.employee_id.to_string()],
                |row| row.get(0),
            )?;
            if !employee_exists {
                return Err(StoreError::Corrupt(format!(
                    "leave request {} references unknown employee {}",
                    request.id, request.employee_id
                )));
            }
            let type_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM leave_types WHERE id = ?1)",
                params![request.leave_type_id.to_string()],
                |row| row.get(0),
            )?;
            if !type_exists {
                return Err(StoreError::Corrupt(format!(
                    "leave request {} references unknown leave type {}",
                    request.id, request.leave_type_id
                )));
            }
            let changed = tx.execute(
                "INSERT INTO leave_requests
                 (id, employee_id, leave_type_id, start_date, end_date, days_x2, half_day_start,
                  half_day_end, reason, status, recorded_by, decided_by, decided_at, decision_note,
                  attachment_document_id, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
                 ON CONFLICT(id) DO NOTHING",
                params![
                    request.id.to_string(),
                    request.employee_id.to_string(),
                    request.leave_type_id.to_string(),
                    request.start_date.to_string(),
                    request.end_date.to_string(),
                    request.days_x2,
                    i64::from(request.half_day_start),
                    i64::from(request.half_day_end),
                    request.reason,
                    leave_status(request.status),
                    request.recorded_by.to_string(),
                    request.decided_by.map(|id| id.to_string()),
                    request.decided_at.map(|instant| instant.millis()),
                    request.decision_note,
                    request.attachment_document_id,
                    request.created_at.millis(),
                ],
            )?;
            requests_inserted += changed;
        }
        tx.execute(
            "INSERT INTO import_runs
             (id, source, status, rows_read, rows_written, errors_json, started_at,
              finished_at, source_hash, source_format, tables_json)
             VALUES (?1, ?2, 'completed', ?3, ?4, '[]', ?5, ?5, ?6, ?7, ?8)",
            params![
                uuid::Uuid::new_v4().to_string(),
                source,
                (types.len() + requests.len()) as i64,
                (types_inserted + requests_inserted) as i64,
                created_at.millis(),
                source_hash,
                source_format,
                serde_json::json!({"leave_types": {"inserted": types_inserted}, "leave_requests": {"inserted": requests_inserted}})
                    .to_string(),
            ],
        )?;
        Self::append_audit_in(
            &tx,
            actor,
            "leave.imported",
            "leave_request",
            source_hash,
            &serde_json::json!({
                "source_hash": source_hash,
                "types_inserted": types_inserted,
                "requests_inserted": requests_inserted,
                "drafts_skipped": drafts_skipped,
            }),
            created_at,
        )?;
        tx.commit()?;
        Ok(LeaveImportReport {
            types_inserted,
            types_skipped: types.len() - types_inserted,
            requests_inserted,
            requests_skipped: requests.len() - requests_inserted,
            drafts_skipped,
            already_imported: false,
        })
    }

    /// Import approved payroll runs with their lines in one transaction.
    /// Only immutable final states transfer: Python `approved`/`exported`
    /// become `approved`; `cancelled` stays cancelled; `superseded` stays
    /// superseded. Anything else (drafts, pending sign-off, rejected) is
    /// source-system workflow and is counted as skipped, never silently
    /// converted. Rows are idempotent on their preserved IDs; a missing
    /// employee or a line that fails reconciliation aborts the whole import
    /// with nothing written.
    pub fn import_payroll(
        &mut self,
        batch: PayrollImportBatch<'_>,
    ) -> StoreResult<PayrollImportReport> {
        let PayrollImportBatch {
            runs,
            non_final_skipped,
            actor,
            source,
            source_hash,
            source_format,
            created_at,
        } = batch;
        for (run, lines) in runs {
            for line in lines {
                line.check_invariants().map_err(|error| {
                    StoreError::Corrupt(format!(
                        "imported line for {} fails reconciliation: {error}",
                        line.employee_id
                    ))
                })?;
            }
            let _ = run;
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let already: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM import_runs WHERE source_hash = ?1 AND source_format = ?2 AND tables_json LIKE '%payroll_runs%')",
            params![source_hash, source_format],
            |row| row.get(0),
        )?;
        if already {
            let mut line_count = 0usize;
            for (_, lines) in runs {
                line_count += lines.len();
            }
            return Ok(PayrollImportReport {
                runs_inserted: 0,
                runs_skipped: runs.len(),
                lines_inserted: 0,
                lines_skipped: line_count,
                non_final_skipped,
                already_imported: true,
            });
        }
        let mut runs_inserted = 0usize;
        let mut lines_inserted = 0usize;
        for (run, lines) in runs {
            for line in lines {
                let employee_exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM employees WHERE id = ?1)",
                    params![line.employee_id.to_string()],
                    |row| row.get(0),
                )?;
                if !employee_exists {
                    return Err(StoreError::Corrupt(format!(
                        "payroll run {} references unknown employee {}",
                        run.id, line.employee_id
                    )));
                }
            }
            let changed = tx.execute(
                "INSERT INTO payroll_runs
                 (id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
                  created_at, computed_at, approved_at, approved_by, supersede_reason)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                 ON CONFLICT(id) DO NOTHING",
                params![
                    run.id.to_string(),
                    payroll_kind(run.kind),
                    run.period.to_string(),
                    run_status(run.status),
                    serde_json::to_string(&run.anomalies)?,
                    serde_json::to_string(&run.totals)?,
                    serde_json::to_string(
                        &run.rate_table_ids
                            .iter()
                            .map(|id| id.to_string())
                            .collect::<Vec<_>>()
                    )?,
                    run.created_at.millis(),
                    run.computed_at.map(|instant| instant.millis()),
                    run.approved_at.map(|instant| instant.millis()),
                    run.approved_by.map(|id| id.to_string()),
                    run.supersede_reason,
                ],
            )?;
            runs_inserted += changed;
            for line in lines {
                let changed = tx.execute(
                    "INSERT INTO payroll_lines
                     (run_id, employee_id, employee_name, line_json, position)
                     VALUES (?1,?2,?3,?4,?5)
                     ON CONFLICT(run_id, employee_id) DO NOTHING",
                    params![
                        run.id.to_string(),
                        line.employee_id.to_string(),
                        line.employee_name,
                        serde_json::to_string(&line)?,
                        0,
                    ],
                )?;
                lines_inserted += changed;
            }
        }
        tx.execute(
            "INSERT INTO import_runs
             (id, source, status, rows_read, rows_written, errors_json, started_at,
              finished_at, source_hash, source_format, tables_json)
             VALUES (?1, ?2, 'completed', ?3, ?4, '[]', ?5, ?5, ?6, ?7, ?8)",
            params![
                uuid::Uuid::new_v4().to_string(),
                source,
                (runs.len() + lines_inserted) as i64,
                (runs_inserted + lines_inserted) as i64,
                created_at.millis(),
                source_hash,
                source_format,
                serde_json::json!({"payroll_runs": {"inserted": runs_inserted}, "payroll_lines": {"inserted": lines_inserted}}).to_string(),
            ],
        )?;
        Self::append_audit_in(
            &tx,
            actor,
            "payroll.imported",
            "payroll_run",
            source_hash,
            &serde_json::json!({
                "source_hash": source_hash,
                "runs_inserted": runs_inserted,
                "lines_inserted": lines_inserted,
                "non_final_skipped": non_final_skipped,
            }),
            created_at,
        )?;
        tx.commit()?;
        Ok(PayrollImportReport {
            runs_inserted,
            runs_skipped: runs.len() - runs_inserted,
            lines_inserted,
            lines_skipped: runs.iter().map(|(_, lines)| lines.len()).sum::<usize>()
                - lines_inserted,
            non_final_skipped,
            already_imported: false,
        })
    }

    /// Import audit history by re-chaining it onto the live log. The live
    /// chain must verify with the implementation that owns it, so imported
    /// events get fresh hashes while every original fact — action, subject,
    /// actor, timestamp, payload, and both original hashes — travels inside
    /// the new payload for cross-referencing the export. One transaction;
    /// re-running the same file is a no-op.
    pub fn import_audit(
        &mut self,
        entries: &[ImportedAuditEntry],
        actor: &AuditActor,
        source: &str,
        source_hash: &str,
        source_format: &str,
        created_at: UtcInstant,
    ) -> StoreResult<AuditImportReport> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let already: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM import_runs WHERE source_hash = ?1 AND source_format = ?2 AND tables_json LIKE '%audit_log%')",
            params![source_hash, source_format],
            |row| row.get(0),
        )?;
        if already {
            return Ok(AuditImportReport {
                entries_imported: 0,
                entries_skipped: entries.len(),
                already_imported: true,
            });
        }
        let mut imported = 0usize;
        for entry in entries {
            let entry_id: hragents_core::ids::AuditId = parse_id(&entry.entry_id, "audit_entry")?;
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM audit_log WHERE entry_id = ?1)",
                params![entry_id.to_string()],
                |row| row.get(0),
            )?;
            if exists {
                continue;
            }
            Self::append_audit_in(
                &tx,
                &entry.actor,
                &entry.action,
                &entry.subject_type,
                &entry.subject_id,
                &serde_json::json!({
                    "audit_import": {
                        "original_entry_id": entry.entry_id,
                        "original_entry_hash": entry.original_entry_hash,
                        "original_prev_hash": entry.original_prev_hash,
                        "original_action": entry.action,
                        "original_subject_type": entry.subject_type,
                        "original_subject_id": entry.subject_id,
                        "original_created_at": entry.original_created_at,
                        "original_actor": entry.actor,
                        "original_payload": entry.payload,
                    }
                }),
                entry.created_at,
            )?;
            imported += 1;
        }
        tx.execute(
            "INSERT INTO import_runs
             (id, source, status, rows_read, rows_written, errors_json, started_at,
              finished_at, source_hash, source_format, tables_json)
             VALUES (?1, ?2, 'completed', ?3, ?4, '[]', ?5, ?5, ?6, ?7, ?8)",
            params![
                uuid::Uuid::new_v4().to_string(),
                source,
                entries.len() as i64,
                imported as i64,
                created_at.millis(),
                source_hash,
                source_format,
                serde_json::json!({"audit_log": {"inserted": imported}}).to_string(),
            ],
        )?;
        Self::append_audit_in(
            &tx,
            actor,
            "audit.imported",
            "system",
            source_hash,
            &serde_json::json!({
                "source_hash": source_hash,
                "entries_imported": imported,
            }),
            created_at,
        )?;
        tx.commit()?;
        Ok(AuditImportReport {
            entries_imported: imported,
            entries_skipped: entries.len() - imported,
            already_imported: false,
        })
    }

    pub fn set_setting(
        &mut self,
        key: &str,
        value: &serde_json::Value,
        now: UtcInstant,
    ) -> StoreResult<()> {
        set_setting_on(&self.conn, key, value, now)
    }

    pub fn delete_setting(&mut self, key: &str) -> StoreResult<()> {
        delete_setting_on(&self.conn, key)
    }

    /// Keys of settings whose key starts with `prefix` (exact prefix,
    /// no LIKE wildcards), for startup reconciliation scans.
    pub fn settings_with_prefix(&self, prefix: &str) -> StoreResult<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT key FROM settings WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key",
        )?;
        let rows = statement.query_map(params![prefix], |row| row.get::<_, String>(0))?;
        let mut keys = Vec::new();
        for row in rows {
            keys.push(row?);
        }
        Ok(keys)
    }

    pub fn setting(&self, key: &str) -> StoreResult<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|raw| serde_json::from_str(&raw).map_err(StoreError::from))
            .transpose()
    }

    // ------------------------------------------------------------------
    // Audit chain
    // ------------------------------------------------------------------

    /// Append one audit entry on an existing connection or transaction. The
    /// caller owns commit/rollback; `Store::transact` and import slices use this
    /// to keep a domain write and its receipt in one unit.
    pub fn append_audit_in(
        conn: &Connection,
        actor: &AuditActor,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: &serde_json::Value,
        created_at: UtcInstant,
    ) -> StoreResult<AuditEntry> {
        // Instants persist at millisecond precision. Normalise before hashing,
        // otherwise the in-memory hash covers microseconds the stored row cannot
        // reproduce and every verification after restart fails.
        let created_at = UtcInstant::from_millis(created_at.millis())
            .map_err(|error| StoreError::Corrupt(error.to_string()))?;
        let head: Option<(i64, String)> = conn
            .query_row(
                "SELECT seq, entry_hash FROM audit_log ORDER BY seq DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let seq = head.as_ref().map(|(seq, _)| seq + 1).unwrap_or(0);
        let prev_hash = head.map(|(_, hash)| hash);
        let entry_hash = AuditEntry::compute_hash(
            prev_hash.as_deref(),
            actor,
            action,
            subject_type,
            subject_id,
            payload,
            created_at,
        )?;
        let entry = AuditEntry {
            seq,
            entry_id: AuditId::new(),
            created_at,
            actor: actor.clone(),
            action: action.to_owned(),
            subject_type: subject_type.to_owned(),
            subject_id: subject_id.to_owned(),
            payload: payload.clone(),
            prev_hash: prev_hash.clone(),
            entry_hash: entry_hash.clone(),
        };
        conn.execute(
            "INSERT INTO audit_log
             (seq, entry_id, created_at, actor_json, action, subject_type, subject_id,
              payload_json, prev_hash, entry_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                seq,
                entry.entry_id.to_string(),
                created_at.millis(),
                serde_json::to_string(actor)?,
                action,
                subject_type,
                subject_id,
                serde_json::to_string(&payload)?,
                prev_hash,
                entry_hash
            ],
        )?;
        Ok(entry)
    }

    pub fn append_audit(
        &mut self,
        actor: &AuditActor,
        action: &str,
        subject_type: &str,
        subject_id: &str,
        payload: serde_json::Value,
        created_at: UtcInstant,
    ) -> StoreResult<AuditEntry> {
        self.transact(|tx| {
            tx.append_audit(actor, action, subject_type, subject_id, payload, created_at)
        })
    }

    pub fn audit_entries(&self) -> StoreResult<Vec<AuditEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT seq, entry_id, created_at, actor_json, action, subject_type, subject_id,
                    payload_json, prev_hash, entry_hash
             FROM audit_log ORDER BY seq",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?;
        let mut entries = Vec::new();
        for row in rows {
            let row = row?;
            entries.push(AuditEntry {
                seq: row.0,
                entry_id: parse_id(&row.1, "audit_entry")?,
                created_at: instant(row.2)?,
                actor: serde_json::from_str(&row.3).map_err(json_err)?,
                action: row.4,
                subject_type: row.5,
                subject_id: row.6,
                payload: serde_json::from_str(&row.7).map_err(json_err)?,
                prev_hash: row.8,
                entry_hash: row.9,
            });
        }
        Ok(entries)
    }

    /// The newest `limit` audit entries, returned oldest-first. Today's
    /// receipt list must not load the whole chain as the log grows.
    pub fn audit_recent(&self, limit: usize) -> StoreResult<Vec<AuditEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT seq, entry_id, created_at, actor_json, action, subject_type, subject_id,
                    payload_json, prev_hash, entry_hash
             FROM audit_log ORDER BY seq DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![sql_limit(limit)], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?;
        let mut entries = Vec::new();
        for row in rows {
            let row = row?;
            entries.push(AuditEntry {
                seq: row.0,
                entry_id: parse_id(&row.1, "audit_entry")?,
                created_at: instant(row.2)?,
                actor: serde_json::from_str(&row.3).map_err(json_err)?,
                action: row.4,
                subject_type: row.5,
                subject_id: row.6,
                payload: serde_json::from_str(&row.7).map_err(json_err)?,
                prev_hash: row.8,
                entry_hash: row.9,
            });
        }
        entries.reverse();
        Ok(entries)
    }

    /// Server-side filtered page of recent audit entries (newest
    /// first) plus the filtered total. The Settings viewer previously
    /// fetched the newest 200 and filtered client-side — at
    /// month-end volumes (220k attendance receipts/month) payroll
    /// events aged out of the window within hours. Matching is a
    /// plain substring (`instr`, no LIKE wildcards) over action,
    /// subject, and the actor JSON.
    pub fn audit_entries_filtered(
        &self,
        filter: &str,
        limit: usize,
        offset: usize,
    ) -> StoreResult<(Vec<AuditEntry>, usize)> {
        const WHERE: &str = "WHERE instr(action, ?1) > 0 OR instr(subject_type, ?1) > 0 \
             OR instr(subject_id, ?1) > 0 OR instr(actor_json, ?1) > 0";
        let total: usize = self
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM audit_log {WHERE}"),
                params![filter],
                |row| row.get::<_, i64>(0),
            )?
            .max(0) as usize;
        let mut statement = self.conn.prepare(&format!(
            "SELECT seq, entry_id, created_at, actor_json, action, subject_type, subject_id,
                    payload_json, prev_hash, entry_hash
             FROM audit_log {WHERE} ORDER BY seq DESC LIMIT ?2 OFFSET ?3"
        ))?;
        let rows = statement.query_map(
            params![filter, sql_limit(limit), sql_limit(offset)],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, String>(9)?,
                ))
            },
        )?;
        let mut entries = Vec::new();
        for row in rows {
            let row = row?;
            entries.push(AuditEntry {
                seq: row.0,
                entry_id: parse_id(&row.1, "audit_entry")?,
                created_at: instant(row.2)?,
                actor: serde_json::from_str(&row.3).map_err(json_err)?,
                action: row.4,
                subject_type: row.5,
                subject_id: row.6,
                payload: serde_json::from_str(&row.7).map_err(json_err)?,
                prev_hash: row.8,
                entry_hash: row.9,
            });
        }
        Ok((entries, total))
    }

    /// Page through the audit chain oldest-first (for streaming export
    /// without materialising the whole log).
    pub fn audit_entries_page(&self, offset: usize, limit: usize) -> StoreResult<Vec<AuditEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT seq, entry_id, created_at, actor_json, action, subject_type, subject_id,
                    payload_json, prev_hash, entry_hash
             FROM audit_log ORDER BY seq LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement.query_map(params![sql_limit(limit), sql_limit(offset)], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?;
        let mut entries = Vec::new();
        for row in rows {
            let row = row?;
            entries.push(AuditEntry {
                seq: row.0,
                entry_id: parse_id(&row.1, "audit_entry")?,
                created_at: instant(row.2)?,
                actor: serde_json::from_str(&row.3).map_err(json_err)?,
                action: row.4,
                subject_type: row.5,
                subject_id: row.6,
                payload: serde_json::from_str(&row.7).map_err(json_err)?,
                prev_hash: row.8,
                entry_hash: row.9,
            });
        }
        Ok(entries)
    }

    pub fn audit_count(&self) -> StoreResult<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))?)
    }

    /// Audit entries naming this subject (subject_id match or payload
    /// mention) — counted in SQL, not by loading the whole chain.
    pub fn count_audit_entries_for_subject(&self, subject_id: &str) -> StoreResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM audit_log
             WHERE subject_id = ?1 OR payload_json LIKE '%' || ?1 || '%'",
            params![subject_id],
            |row| row.get(0),
        )?)
    }

    /// Distinct payroll runs containing a line for this employee.
    /// Provider token usage (input, output) recorded in `ask.provider_used`
    /// audit receipts since `since_ms` — the basis for daily spend ceilings.
    pub fn sum_provider_tokens_since(&self, since_ms: i64) -> StoreResult<(i64, i64)> {
        let row = self.conn.query_row(
            "SELECT COALESCE(SUM(json_extract(payload_json, '$.input_tokens')), 0),
                    COALESCE(SUM(json_extract(payload_json, '$.output_tokens')), 0)
             FROM audit_log
             WHERE action IN ('ask.provider_used', 'provider.used') AND created_at >= ?1",
            params![since_ms],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?;
        Ok(row)
    }

    /// Draft/computed runs still containing this employee (retention
    /// blocker count), computed in SQL without hydrating every run/line.
    pub fn count_unresolved_payroll_runs_for_employee(
        &self,
        employee_id: EmployeeId,
    ) -> StoreResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(DISTINCT l.run_id) FROM payroll_lines l
             JOIN payroll_runs r ON r.id = l.run_id
             WHERE l.employee_id = ?1 AND r.status IN ('draft', 'computed')",
            params![employee_id.to_string()],
            |row| row.get(0),
        )?)
    }

    pub fn count_payroll_runs_for_employee(&self, employee_id: EmployeeId) -> StoreResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(DISTINCT run_id) FROM payroll_lines WHERE employee_id = ?1",
            params![employee_id.to_string()],
            |row| row.get(0),
        )?)
    }

    pub fn verify_audit(&self) -> StoreResult<AuditVerification> {
        // Streaming verification: walk the chain one row at a time so a
        // multi-year audit log never has to fit in memory at once.
        let mut statement = self.conn.prepare(
            "SELECT seq, entry_id, created_at, actor_json, action, subject_type,
                    subject_id, payload_json, prev_hash, entry_hash
             FROM audit_log ORDER BY seq",
        )?;
        let mut previous: Option<AuditEntry> = None;
        let mut entries: usize = 0;
        let mut head_hash: Option<String> = None;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let entry = audit_entry_from_row(row)?;
            if entry.seq != entries as i64 {
                return Err(StoreError::Corrupt(format!(
                    "audit sequence gap at {} (expected {})",
                    entry.seq, entries
                )));
            }
            entry
                .verify(previous.as_ref())
                .map_err(|error| StoreError::Corrupt(error.to_string()))?;
            head_hash = Some(entry.entry_hash.clone());
            previous = Some(entry);
            entries += 1;
        }
        Ok(AuditVerification { entries, head_hash })
    }

    /// One audit entry by sequence number.
    pub fn audit_entry_at(&self, seq: i64) -> StoreResult<Option<AuditEntry>> {
        Ok(self
            .conn
            .query_row(
                "SELECT seq, entry_id, created_at, actor_json, action, subject_type,
                        subject_id, payload_json, prev_hash, entry_hash
                 FROM audit_log WHERE seq = ?1",
                params![seq],
                audit_entry_from_row,
            )
            .optional()?)
    }

    /// Verify only the segment AFTER `anchor_seq`, trusting the prefix
    /// through the MAC-valid anchor: the anchor entry itself is
    /// recomputed (against its stored predecessor) and must equal
    /// `anchor_head`, then every later entry is hash- and link-checked
    /// with sequence contiguity. Returns the full-chain entry count.
    /// Trust model (documented): entries below the anchor are trusted
    /// via the anchor HMAC (keyed by the database key) — the same root
    /// the anchor gate already uses. Explicit full verification
    /// (`verify_audit`) remains available and is what restore does.
    pub fn verify_audit_from(
        &self,
        anchor_seq: i64,
        anchor_head: &str,
    ) -> StoreResult<AuditVerification> {
        let anchor_entry = self.audit_entry_at(anchor_seq)?.ok_or_else(|| {
            StoreError::Corrupt(format!("audit anchor entry {anchor_seq} missing"))
        })?;
        if anchor_entry.entry_hash != anchor_head {
            return Err(StoreError::Corrupt(
                "audit anchor head does not match the entry at the anchor sequence".into(),
            ));
        }
        // Verify the anchor entry itself (recomputed against its stored
        // predecessor), then chain the tail from the anchor entry — not
        // from its predecessor.
        if anchor_seq > 0 {
            let prev = self.audit_entry_at(anchor_seq - 1)?.ok_or_else(|| {
                StoreError::Corrupt(format!(
                    "audit entry {} before the anchor is missing",
                    anchor_seq - 1
                ))
            })?;
            anchor_entry
                .verify(Some(&prev))
                .map_err(|error| StoreError::Corrupt(error.to_string()))?;
        } else {
            anchor_entry
                .verify(None)
                .map_err(|error| StoreError::Corrupt(error.to_string()))?;
        }
        let mut previous = anchor_entry.clone();
        let mut entries = (anchor_seq + 1) as usize;
        let mut head_hash = Some(anchor_entry.entry_hash.clone());
        let mut statement = self.conn.prepare(
            "SELECT seq, entry_id, created_at, actor_json, action, subject_type,
                    subject_id, payload_json, prev_hash, entry_hash
             FROM audit_log WHERE seq > ?1 ORDER BY seq",
        )?;
        let mut rows = statement.query(params![anchor_seq])?;
        while let Some(row) = rows.next()? {
            let entry = audit_entry_from_row(row)?;
            if entry.seq != entries as i64 {
                return Err(StoreError::Corrupt(format!(
                    "audit sequence gap at {} (expected {})",
                    entry.seq, entries
                )));
            }
            entry
                .verify(Some(&previous))
                .map_err(|error| StoreError::Corrupt(error.to_string()))?;
            head_hash = Some(entry.entry_hash.clone());
            previous = entry;
            entries += 1;
        }
        Ok(AuditVerification { entries, head_hash })
    }

    /// Incremental verification for routine paths (backup creation,
    /// diagnostics, the scheduler's daily check): verify only the tail
    /// after the MAC-valid anchor when one exists, else fall back to a
    /// full verification. Returns `(verification, verified_through)`
    /// where the second element is the anchor sequence trusted when
    /// the incremental path was taken (`None` after a full pass).
    /// A tail failure falls through to a full verification so the
    /// reported error comes from the authoritative check.
    pub fn verify_audit_incremental(&self) -> StoreResult<(AuditVerification, Option<i64>)> {
        let Some(key) = self.key.as_deref() else {
            return Ok((self.verify_audit()?, None));
        };
        let data_dir = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let (live_seq, live_head) = self.audit_tail()?;
        let status =
            crate::audit_anchor::verify(data_dir, key, live_seq, live_head.as_deref(), |seq| {
                self.audit_hash_at(seq).ok().flatten()
            });
        use crate::audit_anchor::AuditAnchorState;
        if matches!(
            status.state,
            AuditAnchorState::Ok | AuditAnchorState::FileOnly | AuditAnchorState::KeychainOnly
        ) && let Some(anchor_seq) = status.anchor_seq
            && anchor_seq >= 1
            && let Ok(Some(anchor_head)) = self.audit_hash_at(anchor_seq)
        {
            match self.verify_audit_from(anchor_seq, &anchor_head) {
                Ok(verification) => return Ok((verification, Some(anchor_seq))),
                Err(_) => return Ok((self.verify_audit()?, None)),
            }
        }
        Ok((self.verify_audit()?, None))
    }

    pub fn audit_head(&self) -> StoreResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT entry_hash FROM audit_log ORDER BY seq DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Sequence number and hash of the current tail. Sequence numbering starts
    /// at one, so an empty chain reports `(0, None)`.
    /// Payload of the newest audit row with `action`, if any.
    pub fn latest_audit_payload_for_action(&self, action: &str) -> StoreResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT payload_json FROM audit_log WHERE action = ?1 ORDER BY seq DESC LIMIT 1",
                params![action],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn audit_tail(&self) -> StoreResult<(i64, Option<String>)> {
        Ok(self
            .conn
            .query_row(
                "SELECT seq, entry_hash FROM audit_log ORDER BY seq DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, Some(row.get(1)?))),
            )
            .optional()?
            .unwrap_or((0, None)))
    }

    pub fn audit_hash_at(&self, seq: i64) -> StoreResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT entry_hash FROM audit_log WHERE seq = ?1",
                params![seq],
                |row| row.get(0),
            )
            .optional()?)
    }

    // ------------------------------------------------------------------
    // Employees and contracts
    // ------------------------------------------------------------------

    pub fn save_employee(&mut self, employee: &Employee) -> StoreResult<()> {
        save_employee_on(&self.conn, employee)
    }

    pub fn employee(&self, id: EmployeeId) -> StoreResult<Employee> {
        let row = self
            .conn
            .query_row(
                "SELECT id, employee_no, full_name, preferred_name, email, phone, job_title,
                        org_unit, manager_id, status, hire_date, end_date, birth_date, ptkp_status,
                        dependents, jkk_risk_class, npwp, bank_name, bank_account,
                        bpjs_kesehatan_no, bpjs_ketenagakerjaan_no, created_at, updated_at, version, shift_id
                 FROM employees WHERE id = ?1",
                params![id.to_string()],
                employee_row,
            )
            .optional()?;
        row.ok_or_else(|| StoreError::NotFound {
            entity: "employee",
            id: id.to_string(),
        })
    }

    pub fn employee_by_no(&self, employee_no: &str) -> StoreResult<Option<Employee>> {
        self.conn
            .query_row(
                "SELECT id, employee_no, full_name, preferred_name, email, phone, job_title,
                        org_unit, manager_id, status, hire_date, end_date, birth_date, ptkp_status,
                        dependents, jkk_risk_class, npwp, bank_name, bank_account,
                        bpjs_kesehatan_no, bpjs_ketenagakerjaan_no, created_at, updated_at, version, shift_id
                 FROM employees WHERE employee_no = ?1",
                params![employee_no],
                employee_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_employees(&self) -> StoreResult<Vec<Employee>> {
        Ok(self.list_employees_paged(usize::MAX, 0)?.0)
    }

    /// Lightweight `(id, full_name, status)` projection in name order, for
    /// hot paths (Today, reminders) that need names and headcount but must
    /// not parse full employee rows (bank/NPWP/BPJS columns included).
    pub fn list_employee_names(&self) -> StoreResult<Vec<(EmployeeId, String, EmploymentStatus)>> {
        let mut statement = self
            .conn
            .prepare("SELECT id, full_name, status FROM employees ORDER BY full_name")?;
        let rows = statement.query_map([], |row| {
            Ok((
                parse_id::<EmployeeId>(&row.get::<_, String>(0)?, "employee")?,
                row.get::<_, String>(1)?,
                parse_employment_status(&row.get::<_, String>(2)?)?,
            ))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Bounded page of employees (name order, matching `list_employees`).
    /// `total` is the full matching count so callers can render pagination
    /// without hydrating a 10k-headcount directory in one response.
    pub fn list_employees_paged(
        &self,
        limit: usize,
        offset: usize,
    ) -> StoreResult<(Vec<Employee>, usize)> {
        let total: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM employees", [], |row| {
                row.get::<_, i64>(0)
            })?
            .max(0) as usize;
        let mut statement = self.conn.prepare(
            "SELECT id, employee_no, full_name, preferred_name, email, phone, job_title, org_unit, manager_id, status, hire_date, end_date, birth_date, ptkp_status, dependents, jkk_risk_class, npwp, bank_name, bank_account, bpjs_kesehatan_no, bpjs_ketenagakerjaan_no, created_at, updated_at, version, shift_id FROM employees ORDER BY full_name LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement.query_map(
            params![
                limit.min(i64::MAX as usize) as i64,
                offset.min(i64::MAX as usize) as i64
            ],
            employee_row,
        )?;
        Ok((rows.collect::<Result<Vec<_>, _>>()?, total))
    }

    pub fn search_employees(&self, query: &str, limit: usize) -> StoreResult<Vec<Employee>> {
        let fts = fts_query(query);
        if fts.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT e.id, e.employee_no, e.full_name, e.preferred_name, e.email, e.phone,
                    e.job_title, e.org_unit, e.manager_id, e.status, e.hire_date, e.end_date,
                    e.birth_date, e.ptkp_status, e.dependents, e.jkk_risk_class, e.npwp,
                    e.bank_name, e.bank_account, e.bpjs_kesehatan_no, e.bpjs_ketenagakerjaan_no,
                    e.created_at, e.updated_at, e.version, e.shift_id
             FROM employees_fts f JOIN employees e ON e.rowid = f.rowid
             WHERE employees_fts MATCH ?1
             ORDER BY bm25(employees_fts) LIMIT ?2",
        )?;
        let rows = statement.query_map(params![fts, sql_limit(limit)], employee_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_compensation(&mut self, compensation: &Compensation) -> StoreResult<()> {
        save_compensation_on(&self.conn, compensation)
    }

    pub fn compensation_for(
        &self,
        employee_id: EmployeeId,
        on: BusinessDate,
    ) -> StoreResult<Option<Compensation>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, employee_id, effective_from, base_salary_sen,
                        fixed_allowances_sen, variable_allowances_sen, currency,
                        created_at, created_by
                 FROM compensation
                 WHERE employee_id = ?1 AND effective_from <= ?2
                 ORDER BY effective_from DESC LIMIT 1",
                params![employee_id.to_string(), on.to_string()],
                compensation_row,
            )
            .optional()?)
    }

    pub fn list_compensations(&self, employee_id: EmployeeId) -> StoreResult<Vec<Compensation>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, effective_from, base_salary_sen,
                    fixed_allowances_sen, variable_allowances_sen, currency,
                    created_at, created_by
             FROM compensation WHERE employee_id = ?1
             ORDER BY effective_from DESC",
        )?;
        let rows = statement.query_map(params![employee_id.to_string()], compensation_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Every compensation row effective on/before `date`, grouped-ready
    /// (ordered by employee, then effective descending). Payroll
    /// preview preloads once instead of one query per employee.
    pub fn compensations_effective_on_or_before(
        &self,
        date: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<Compensation>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, effective_from, base_salary_sen,
                    fixed_allowances_sen, variable_allowances_sen, currency,
                    created_at, created_by
             FROM compensation WHERE effective_from <= ?1
             ORDER BY employee_id, effective_from DESC",
        )?;
        let rows = statement.query_map(params![date.to_string()], compensation_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_contract(&mut self, contract: &Contract) -> StoreResult<()> {
        save_contract_on(&self.conn, contract)
    }

    // ------------------------------------------------------------------
    // Payroll preview fingerprint projections (cache soundness: every
    // field that can influence PayrollPreview output, nothing else —
    // see the inventory in the ipc preview cache).
    // ------------------------------------------------------------------

    /// Eligible-employee projection for the preview fingerprint:
    /// (id, employee_no, full_name, job_title, hire_date, end_date,
    /// shift_id, version) in preview loop order (full_name, id).
    pub fn preview_employee_rows(
        &self,
        month_start: hragents_core::time::BusinessDate,
        month_end: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<PreviewEmployeeRow>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_no, full_name, job_title, hire_date, end_date, shift_id, version
             FROM employees
             WHERE hire_date <= ?1 AND (end_date IS NULL OR end_date >= ?2)
             ORDER BY full_name, id",
        )?;
        let rows = statement.query_map(
            params![month_end.to_string(), month_start.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, i64>(7)?,
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// (employee_id, effective_from, base, fixed, variable) for rows
    /// effective on/before `month_end`, preview order per employee.
    pub fn preview_compensation_rows(
        &self,
        month_end: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<PreviewCompensationRow>> {
        let mut statement = self.conn.prepare(
            "SELECT employee_id, effective_from, base_salary_sen,
                    fixed_allowances_sen, variable_allowances_sen
             FROM compensation WHERE effective_from <= ?1
             ORDER BY employee_id, effective_from DESC",
        )?;
        let rows = statement.query_map(params![month_end.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// (employee_id, date, out_minute) check-ins in the period window.
    /// `in_minute` is deliberately excluded: preview never reads it.
    pub fn preview_checkin_rows(
        &self,
        month_start: hragents_core::time::BusinessDate,
        month_end: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<(String, String, i64)>> {
        let mut statement = self.conn.prepare(
            "SELECT employee_id, date, out_minute FROM attendance_checkins
             WHERE date >= ?1 AND date <= ?2 ORDER BY employee_id, date, id",
        )?;
        let rows = statement.query_map(
            params![month_start.to_string(), month_end.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Approved leave requests overlapping the window: (id, employee,
    /// start, end, half_start, half_end, days_x2, leave_type_id).
    pub fn preview_leave_request_rows(
        &self,
        month_start: hragents_core::time::BusinessDate,
        month_end: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<PreviewLeaveRequestRow>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, start_date, end_date, half_day_start, half_day_end,
                    days_x2, leave_type_id
             FROM leave_requests
             WHERE status = 'approved' AND start_date <= ?1 AND end_date >= ?2
             ORDER BY employee_id, start_date, id",
        )?;
        let rows = statement.query_map(
            params![month_end.to_string(), month_start.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Per-employee available paid-leave sum for `year` (paid+active
    /// types only, mirroring the preview aggregation exactly).
    pub fn preview_leave_balance_rows(&self, year: i32) -> StoreResult<Vec<(String, i64)>> {
        let mut statement = self.conn.prepare(
            "SELECT b.employee_id,
                    SUM(b.entitled_x2 + b.adjustment_x2 - b.used_x2 - b.pending_x2)
             FROM leave_balances b
             JOIN leave_types t ON t.id = b.leave_type_id AND t.active = 1 AND t.paid = 1
             WHERE b.year = ?1 GROUP BY b.employee_id ORDER BY b.employee_id",
        )?;
        let rows = statement.query_map(params![year], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Active loans started on/before `month_end` in preview order:
    /// (id, employee_id, start_date, created_at, updated_at, outstanding).
    pub fn preview_loan_rows(
        &self,
        month_end: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<PreviewLoanRow>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, start_date, created_at, updated_at, outstanding_sen
             FROM employee_loans
             WHERE status = 'active' AND start_date <= ?1
             ORDER BY employee_id, start_date DESC, created_at DESC, id",
        )?;
        let rows = statement.query_map(params![month_end.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------------
    // Onboarding
    // ------------------------------------------------------------------

    pub fn save_onboarding_plan(&mut self, plan: &OnboardingPlan) -> StoreResult<()> {
        save_onboarding_plan_on(&self.conn, plan)
    }

    pub fn onboarding_plan_for(
        &self,
        employee_id: EmployeeId,
    ) -> StoreResult<Option<OnboardingPlan>> {
        let plan = self
            .conn
            .query_row(
                "SELECT id, employee_id, template_name, status, created_at, completed_at
                 FROM onboarding_plans WHERE employee_id = ?1 ORDER BY created_at DESC LIMIT 1",
                params![employee_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, Option<i64>>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, employee_id, template_name, status, created_at, completed_at)) = plan else {
            return Ok(None);
        };
        let mut statement = self.conn.prepare(
            "SELECT step_key, title, category, required, status, due_date, completed_at,
                    completed_by, document_request_id, notes
             FROM onboarding_steps WHERE plan_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })?;
        let mut steps = Vec::new();
        for row in rows {
            let row = row?;
            steps.push(OnboardingStep {
                key: row.0,
                title: row.1,
                category: row.2,
                required: row.3 != 0,
                status: parse_step_status(&row.4)?,
                due_date: row.5.as_deref().map(parse_date).transpose()?,
                completed_at: row.6.map(instant).transpose()?,
                completed_by: row.7,
                document_request_id: row.8,
                notes: row.9,
            });
        }
        Ok(Some(OnboardingPlan {
            id: parse_id(&id, "onboarding_plan")?,
            employee_id: parse_id(&employee_id, "employee")?,
            template_name,
            status: parse_onboarding_status(&status)?,
            steps,
            created_at: instant(created_at)?,
            completed_at: completed_at.map(instant).transpose()?,
        }))
    }

    /// Every plan with its steps, in two queries. Screens that need plan status
    /// for all employees (Today, reminders) must not query once per employee.
    pub fn list_onboarding_plans(&self) -> StoreResult<Vec<OnboardingPlan>> {
        self.list_onboarding_plans_filtered(None)
    }

    /// Plans filtered by status in SQL, with steps loaded only for the
    /// selected plans (Today/reminders need in-progress plans only —
    /// never a decade of completed plans and their steps).
    pub fn list_onboarding_plans_filtered(
        &self,
        status: Option<OnboardingStatus>,
    ) -> StoreResult<Vec<OnboardingPlan>> {
        let (where_clause, plan_values): (&str, Vec<rusqlite::types::Value>) = match status {
            Some(status) => (
                "WHERE status = ?1",
                vec![rusqlite::types::Value::Text(
                    onboarding_status(status).to_owned(),
                )],
            ),
            None => ("", Vec::new()),
        };
        let plans_sql = format!(
            "SELECT id, employee_id, template_name, status, created_at, completed_at
             FROM onboarding_plans {where_clause} ORDER BY created_at DESC"
        );
        let mut plans_statement = self.conn.prepare(&plans_sql)?;
        let plan_rows =
            plans_statement.query_map(rusqlite::params_from_iter(plan_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                ))
            })?;
        let mut plans = Vec::new();
        for row in plan_rows {
            let (id, employee_id, template_name, status, created_at, completed_at) = row?;
            plans.push(OnboardingPlan {
                id: parse_id(&id, "onboarding_plan")?,
                employee_id: parse_id(&employee_id, "employee")?,
                template_name,
                status: parse_onboarding_status(&status)?,
                steps: Vec::new(),
                created_at: instant(created_at)?,
                completed_at: completed_at.map(instant).transpose()?,
            });
        }
        if plans.is_empty() {
            return Ok(plans);
        }

        let placeholders = plans
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let step_values: Vec<rusqlite::types::Value> = plans
            .iter()
            .map(|plan| rusqlite::types::Value::Text(plan.id.to_string()))
            .collect();
        let steps_sql = format!(
            "SELECT plan_id, step_key, title, category, required, status, due_date,
                    completed_at, completed_by, document_request_id, notes
             FROM onboarding_steps WHERE plan_id IN ({placeholders})
             ORDER BY plan_id, position"
        );
        let mut steps_statement = self.conn.prepare(&steps_sql)?;
        let step_rows =
            steps_statement.query_map(rusqlite::params_from_iter(step_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            })?;
        let mut by_plan: HashMap<String, Vec<OnboardingStep>> = HashMap::new();
        for row in step_rows {
            let (
                plan_id,
                key,
                title,
                category,
                required,
                status,
                due_date,
                completed_at,
                completed_by,
                document_request_id,
                notes,
            ) = row?;
            by_plan.entry(plan_id).or_default().push(OnboardingStep {
                key,
                title,
                category,
                required: required != 0,
                status: parse_step_status(&status)?,
                due_date: due_date.as_deref().map(parse_date).transpose()?,
                completed_at: completed_at.map(instant).transpose()?,
                completed_by,
                document_request_id,
                notes,
            });
        }
        for plan in &mut plans {
            plan.steps = by_plan.remove(&plan.id.to_string()).unwrap_or_default();
        }
        Ok(plans)
    }

    // ------------------------------------------------------------------
    // Documents
    // ------------------------------------------------------------------

    pub fn save_document(&mut self, document: &Document, storage_path: &str) -> StoreResult<()> {
        save_document_on(&self.conn, document, storage_path)
    }

    /// Basenames of every stored document blob, for the startup orphan
    /// sweep. Paths are rebased on restore, so basenames are the stable
    /// identity; the stored names are `{document_id}{extension}`.
    pub fn document_storage_names(&self) -> StoreResult<std::collections::BTreeSet<String>> {
        let mut statement = self.conn.prepare("SELECT storage_path FROM documents")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut names = std::collections::BTreeSet::new();
        for row in rows {
            let stored = row?;
            if let Some(name) = std::path::Path::new(&stored)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            {
                names.insert(name);
            }
        }
        Ok(names)
    }

    pub fn document(&self, id: DocumentId) -> StoreResult<Document> {
        let mut document = self
            .conn
            .query_row(
                "SELECT id, owner_type, owner_id, filename, mime_type, sha256, size_bytes, status,
                        expires_on, uploaded_at, verified_at, verified_by, rejection_reason, tags_json
                 FROM documents WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    Ok(Document {
                        id: parse_id(&row.get::<_, String>(0)?, "document")?,
                        owner_type: parse_owner_type(&row.get::<_, String>(1)?)?,
                        owner_id: row.get(2)?,
                        filename: row.get(3)?,
                        mime_type: row.get(4)?,
                        sha256: row.get(5)?,
                        size_bytes: row.get(6)?,
                        status: parse_document_status(&row.get::<_, String>(7)?)?,
                        expires_on: row.get::<_, Option<String>>(8)?.as_deref().map(parse_date).transpose()?,
                        uploaded_at: instant(row.get(9)?)?,
                        verified_at: row.get::<_, Option<i64>>(10)?.map(instant).transpose()?,
                        verified_by: row.get(11)?,
                        rejection_reason: row.get(12)?,
                        tags: serde_json::from_str(&row.get::<_, String>(13)?).map_err(json_err)?,
                    })
                },
            )
            .optional()?;
        document.take().ok_or_else(|| StoreError::NotFound {
            entity: "document",
            id: id.to_string(),
        })
    }

    /// Replace lineage for one document (retired rows stay readable by
    /// id for audit; only active lists/search exclude them).
    pub fn document_lineage(&self, id: DocumentId) -> StoreResult<DocumentLineage> {
        self.conn
            .query_row(
                "SELECT replaces_document_id, replaced_by_document_id
                 FROM documents WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    Ok(DocumentLineage {
                        replaces_document_id: row
                            .get::<_, Option<String>>(0)?
                            .as_deref()
                            .map(|raw| parse_id::<DocumentId>(raw, "document"))
                            .transpose()?,
                        replaced_by_document_id: row
                            .get::<_, Option<String>>(1)?
                            .as_deref()
                            .map(|raw| parse_id::<DocumentId>(raw, "document"))
                            .transpose()?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "document",
                id: id.to_string(),
            })
    }

    /// True when an offer of any status references this document as its
    /// rendered letter (`offers.letter_document_id`).
    pub fn document_is_offer_letter(&self, id: DocumentId) -> StoreResult<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM offers WHERE letter_document_id = ?1 LIMIT 1",
                params![id.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some())
    }

    pub fn list_documents(
        &self,
        kind: DocumentOwnerType,
        owner_id: &str,
    ) -> StoreResult<Vec<Document>> {
        self.list_documents_filtered(kind, owner_id, false)
    }

    /// Owner document list with an explicit include-replaced option.
    /// Replaced (retired) documents are excluded by default so the
    /// active vault never shows two versions of the same record.
    pub fn list_documents_filtered(
        &self,
        kind: DocumentOwnerType,
        owner_id: &str,
        include_replaced: bool,
    ) -> StoreResult<Vec<Document>> {
        let replaced_filter = if include_replaced {
            ""
        } else {
            "AND replaced_by_document_id IS NULL "
        };
        let sql = format!(
            "SELECT id, owner_type, owner_id, filename, mime_type, sha256, size_bytes, status,
                    expires_on, uploaded_at, verified_at, verified_by, rejection_reason, tags_json
             FROM documents WHERE owner_type = ?1 AND owner_id = ?2 {replaced_filter}ORDER BY uploaded_at DESC"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params![owner_type(kind), owner_id], document_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Rewrite absolute document storage paths after a restore to a new data
    /// directory. The stored basename is preserved; the directory is replaced.
    pub fn rebase_document_paths(&mut self, documents_dir: &Path) -> StoreResult<usize> {
        let mut rows: Vec<(String, String)> = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare("SELECT id, storage_path FROM documents")?;
            let mapped = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            for row in mapped {
                rows.push(row?);
            }
        }
        let mut changed = 0_usize;
        for (id, old) in rows {
            let Some(name) = Path::new(&old).file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let next = documents_dir.join(name);
            self.conn.execute(
                "UPDATE documents SET storage_path = ?1 WHERE id = ?2",
                params![next.display().to_string(), id],
            )?;
            changed += 1;
        }
        Ok(changed)
    }

    pub fn document_path(&self, id: DocumentId) -> StoreResult<String> {
        self.conn
            .query_row(
                "SELECT storage_path FROM documents WHERE id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "document",
                id: id.to_string(),
            })
    }

    pub fn document_exists_by_sha256(&self, sha256: &str) -> StoreResult<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM documents WHERE sha256 = ?1 LIMIT 1",
                params![sha256],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some())
    }

    // ------------------------------------------------------------------
    // Import batches
    // ------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub fn create_import_batch(
        &mut self,
        kind: &str,
        source: &str,
        created_by: &str,
        total_files: i64,
        total_bytes: i64,
        now: UtcInstant,
    ) -> StoreResult<String> {
        let id = format!("IB-{}", uuid::Uuid::new_v4().simple());
        self.conn.execute(
            "INSERT INTO import_batches
             (id, kind, source, status, created_by, created_at, summary_json,
              total_files, total_bytes, updated_at)
             VALUES (?1, ?2, ?3, 'staging', ?4, ?5, '{}', ?6, ?7, ?5)",
            params![
                id,
                kind,
                source,
                created_by,
                now.millis(),
                total_files,
                total_bytes,
            ],
        )?;
        Ok(id)
    }

    pub fn add_staged_import_batch_item(
        &mut self,
        batch_id: &str,
        filename: &str,
        staged_path: &str,
        position: i64,
        now: UtcInstant,
    ) -> StoreResult<String> {
        let id = format!("IBI-{}", uuid::Uuid::new_v4().simple());
        self.conn.execute(
            "INSERT INTO import_batch_items
             (id, batch_id, filename, sha256, status, error_code, error_detail,
              document_id, candidate_id, application_id, position, staged_path, bytes, updated_at)
             VALUES (?1, ?2, ?3, NULL, 'staged', NULL, NULL, NULL, NULL, NULL, ?4, ?5, 0, ?6)",
            params![id, batch_id, filename, position, staged_path, now.millis()],
        )?;
        Ok(id)
    }

    pub fn update_import_batch_item_staged(
        &mut self,
        batch_id: &str,
        position: i64,
        bytes: i64,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE import_batch_items
             SET bytes = ?3, status = 'staged', updated_at = ?4
             WHERE batch_id = ?1 AND position = ?2",
            params![batch_id, position, bytes, now.millis()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "import_batch_item",
                id: format!("{batch_id}:{position}"),
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_import_batch_item_outcome(
        &mut self,
        batch_id: &str,
        position: i64,
        sha256: Option<&str>,
        status: &str,
        error_code: Option<&str>,
        error_detail: Option<&str>,
        document_id: Option<&str>,
        candidate_id: Option<&str>,
        application_id: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE import_batch_items
             SET sha256 = ?3, status = ?4, error_code = ?5, error_detail = ?6,
                 document_id = ?7, candidate_id = ?8, application_id = ?9, updated_at = ?10
             WHERE batch_id = ?1 AND position = ?2",
            params![
                batch_id,
                position,
                sha256,
                status,
                error_code,
                error_detail,
                document_id,
                candidate_id,
                application_id,
                now.millis(),
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "import_batch_item",
                id: format!("{batch_id}:{position}"),
            });
        }
        Ok(())
    }

    pub fn list_import_batch_items(&self, batch_id: &str) -> StoreResult<Vec<ImportBatchItem>> {
        let mut statement = self.conn.prepare(
            "SELECT id, batch_id, filename, sha256, status, error_code, error_detail,
                    document_id, candidate_id, application_id, position, staged_path, bytes
             FROM import_batch_items WHERE batch_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![batch_id], |row| {
            Ok(ImportBatchItem {
                id: row.get(0)?,
                batch_id: row.get(1)?,
                filename: row.get(2)?,
                sha256: row.get(3)?,
                status: row.get(4)?,
                error_code: row.get(5)?,
                error_detail: row.get(6)?,
                document_id: row.get(7)?,
                candidate_id: row.get(8)?,
                application_id: row.get(9)?,
                position: row.get(10)?,
                staged_path: row.get(11)?,
                bytes: row.get(12)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn import_batch_source(&self, batch_id: &str) -> StoreResult<String> {
        self.conn
            .query_row(
                "SELECT source FROM import_batches WHERE id = ?1",
                params![batch_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "import_batch",
                id: batch_id.to_owned(),
            })
    }

    pub fn import_batch_status(&self, batch_id: &str) -> StoreResult<String> {
        self.conn
            .query_row(
                "SELECT status FROM import_batches WHERE id = ?1",
                params![batch_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "import_batch",
                id: batch_id.to_owned(),
            })
    }

    pub fn set_import_batch_status(
        &mut self,
        batch_id: &str,
        status: &str,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE import_batches SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![batch_id, status, now.millis()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "import_batch",
                id: batch_id.to_owned(),
            });
        }
        Ok(())
    }

    pub fn list_import_batches(&self) -> StoreResult<Vec<ImportBatchSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT id, source, status, total_files, total_bytes, created_at, completed_at
             FROM import_batches ORDER BY created_at DESC LIMIT 50",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ImportBatchSummary {
                id: row.get(0)?,
                source: row.get(1)?,
                status: row.get(2)?,
                total_files: row.get(3)?,
                total_bytes: row.get(4)?,
                created_at: row.get(5)?,
                completed_at: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn complete_import_batch(
        &mut self,
        batch_id: &str,
        status: &str,
        summary: &serde_json::Value,
        now: UtcInstant,
    ) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE import_batches
             SET status = ?2, completed_at = ?3, summary_json = ?4, updated_at = ?3
             WHERE id = ?1",
            params![
                batch_id,
                status,
                now.millis(),
                serde_json::to_string(summary)?,
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "import_batch",
                id: batch_id.to_owned(),
            });
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Chat history
    // ------------------------------------------------------------------

    pub fn create_conversation(
        &mut self,
        title: &str,
        scope: &str,
        operator_id: &str,
        now: UtcInstant,
    ) -> StoreResult<String> {
        create_conversation_on(&self.conn, title, scope, operator_id, now)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_chat_message(
        &mut self,
        conversation_id: &str,
        role: &str,
        body: &str,
        citations: &serde_json::Value,
        provider_used: Option<&str>,
        model_used: Option<&str>,
        now: UtcInstant,
    ) -> StoreResult<String> {
        save_chat_message_on(
            &self.conn,
            conversation_id,
            role,
            body,
            citations,
            provider_used,
            model_used,
            now,
        )
    }

    pub fn list_conversations(
        &self,
        operator_id: &str,
    ) -> StoreResult<Vec<(String, String, String, i64)>> {
        let mut statement = self.conn.prepare(
            "SELECT id, title, scope, updated_at FROM chat_conversations
             WHERE operator_id = ?1 ORDER BY updated_at DESC LIMIT 50",
        )?;
        let rows = statement.query_map(params![operator_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// The operator's canonical Ask conversation: the OLDEST one (rowid
    /// tie-break). Legacy installs may hold several conversations for one
    /// operator; persist/history/summary all key off this one row so the
    /// thread never forks depending on which was updated last. Other
    /// conversations stay listed/readable; nothing is merged or deleted.
    pub fn canonical_conversation_id(&self, operator_id: &str) -> StoreResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM chat_conversations WHERE operator_id = ?1
                 ORDER BY created_at ASC, rowid ASC LIMIT 1",
                params![operator_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// `(summary_text, summary_through_id)` for a conversation; outer
    /// `None` when the conversation does not exist.
    pub fn conversation_summary(
        &self,
        conversation_id: &str,
    ) -> StoreResult<Option<(Option<String>, Option<String>)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT summary_text, summary_through_id FROM chat_conversations WHERE id = ?1",
                params![conversation_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn set_conversation_summary(
        &mut self,
        conversation_id: &str,
        summary_text: &str,
        through_id: &str,
    ) -> StoreResult<()> {
        set_conversation_summary_on(&self.conn, conversation_id, summary_text, through_id)
    }

    pub fn list_chat_messages(
        &self,
        conversation_id: &str,
        limit: usize,
    ) -> StoreResult<Vec<ChatMessageRow>> {
        // Bounded fetch: newest `limit` messages, returned oldest-first.
        // Callers (Ask history/context) never need the entire transcript;
        // an unbounded load grew with every question ever asked.
        // Tuple: (id, role, body, citations_json, created_at_millis).
        let limit = i64::try_from(limit.clamp(1, 10_000)).unwrap_or(200);
        let mut statement = self.conn.prepare(
            "SELECT id, role, body, citations_json, created_at FROM chat_messages
             WHERE conversation_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![conversation_id, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?.to_string(),
            ))
        })?;
        let mut messages: Vec<_> = rows.collect::<Result<Vec<_>, _>>()?;
        messages.reverse();
        Ok(messages)
    }

    pub fn list_ask_proposals(&self, conversation_id: &str) -> StoreResult<Vec<AskProposalRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id, conversation_id, message_id, proposal_json, status, resolution, created_at, updated_at
             FROM ask_proposals WHERE conversation_id = ?1 ORDER BY created_at, rowid",
        )?;
        let rows = statement.query_map(params![conversation_id], |row| {
            Ok(AskProposalRecord {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                message_id: row.get(2)?,
                proposal_json: row.get(3)?,
                status: row.get(4)?,
                resolution: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn ask_proposal(&self, id: &str) -> StoreResult<Option<AskProposalRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id, conversation_id, message_id, proposal_json, status, resolution, created_at, updated_at
             FROM ask_proposals WHERE id = ?1",
        )?;
        let rows = statement.query_map(params![id], |row| {
            Ok(AskProposalRecord {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                message_id: row.get(2)?,
                proposal_json: row.get(3)?,
                status: row.get(4)?,
                resolution: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?.pop())
    }

    /// Atomically claim a pending proposal (`pending -> executing`) for
    /// claim-bound execution. Returns false when not pending.
    pub fn claim_ask_proposal(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        claim_ask_proposal_on(&self.conn, id, now)
    }

    /// Release a claim back to pending (`executing -> pending`) when the
    /// claimed execution did not commit, so the card stays confirmable.
    pub fn release_ask_proposal_claim(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        set_ask_proposal_status_from_on(&self.conn, id, "executing", "pending", None, now)
    }

    /// Release executing claims older than the lease back to pending
    /// (see the StoreTx twin). Returns how many were released.
    pub fn release_stale_ask_proposal_claims(&mut self, before: UtcInstant) -> StoreResult<usize> {
        release_stale_ask_proposal_claims_on(&self.conn, before)
    }

    pub fn clear_conversations(&mut self, operator_id: &str) -> StoreResult<u64> {
        clear_conversations_on(&self.conn, operator_id)
    }

    pub fn purge_chat_before(&mut self, cutoff_ms: i64) -> StoreResult<u64> {
        self.transact(|tx| tx.purge_chat_before(cutoff_ms))
    }

    // ------------------------------------------------------------------
    // Hiring
    // ------------------------------------------------------------------

    pub fn save_job(&mut self, job: &Job) -> StoreResult<()> {
        save_job_on(&self.conn, job)
    }

    pub fn save_job_rubric(&mut self, job_id: JobId, rubric: &Rubric) -> StoreResult<()> {
        save_job_rubric_on(&self.conn, job_id, rubric)
    }

    pub fn job_rubric(&self, job_id: JobId) -> StoreResult<Option<Rubric>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT rubric_json FROM jobs WHERE id = ?1",
                params![job_id.to_string()],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let Some(raw) = raw else {
            return Ok(None);
        };
        // New shape is a full Rubric JSON object. Legacy rows hold either NULL
        // or a JSON-encoded id string; those carry no dimensions.
        if let Ok(rubric) = serde_json::from_str::<Rubric>(&raw) {
            return Ok(Some(rubric));
        }
        Ok(None)
    }

    pub fn list_policy_documents(&self) -> StoreResult<Vec<PolicyDocument>> {
        let mut statement = self.conn.prepare(
            "SELECT slug, title, body, effective_from, owner FROM policy_documents ORDER BY slug",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let row = row?;
            out.push(PolicyDocument {
                slug: row.0,
                title: row.1,
                body: row.2,
                effective_from: row
                    .3
                    .map(|s| {
                        s.parse::<BusinessDate>().map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                3,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })
                    })
                    .transpose()?,
                owner: row.4,
            });
        }
        Ok(out)
    }

    pub fn save_policy_document(&mut self, doc: &PolicyDocument) -> StoreResult<()> {
        save_policy_document_on(&self.conn, doc)
    }

    pub fn delete_policy_document(&mut self, slug: &str) -> StoreResult<()> {
        delete_policy_document_on(&self.conn, slug)
    }

    pub fn job(&self, id: JobId) -> StoreResult<Job> {
        self.conn
            .query_row(
                "SELECT id, title, org_unit, location, employment_type, status, openings, rubric_json, created_at,
                    description, requisition_no, requested_by, justification, approved_by, approved_at,
                    posting_channels_json, fad_required_majors_json, fad_min_gpa_centi,
                    fad_min_experience_months, fad_min_accreditation, expires_on
                 FROM jobs WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    job_row(row)
                },
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound { entity: "job", id: id.to_string() })
    }

    pub fn list_jobs(&self) -> StoreResult<Vec<Job>> {
        let mut statement = self.conn.prepare(
            "SELECT id, title, org_unit, location, employment_type, status, openings, rubric_json, created_at,
                    description, requisition_no, requested_by, justification, approved_by, approved_at,
                    posting_channels_json, fad_required_majors_json, fad_min_gpa_centi,
                    fad_min_experience_months, fad_min_accreditation, expires_on
             FROM jobs ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map([], job_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Bounded substring search over jobs (global search keystrokes must
    /// not hydrate the whole table per query).
    pub fn search_jobs(&self, query: &str, limit: usize) -> StoreResult<Vec<Job>> {
        let pattern = like_pattern(query);
        let mut statement = self.conn.prepare(
            "SELECT id, title, org_unit, location, employment_type, status, openings, rubric_json, created_at,
                    description, requisition_no, requested_by, justification, approved_by, approved_at,
                    posting_channels_json, fad_required_majors_json, fad_min_gpa_centi,
                    fad_min_experience_months, fad_min_accreditation, expires_on
             FROM jobs
             WHERE lower(title) LIKE ?1 ESCAPE '\\' OR lower(org_unit) LIKE ?1 ESCAPE '\\'
             ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![pattern, sql_limit(limit)], job_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Bounded substring search over policy documents (title or body).
    pub fn search_policy_documents(
        &self,
        query: &str,
        limit: usize,
    ) -> StoreResult<Vec<PolicyDocument>> {
        let pattern = like_pattern(query);
        let mut statement = self.conn.prepare(
            "SELECT slug, title, body, effective_from, owner FROM policy_documents
             WHERE lower(title) LIKE ?1 ESCAPE '\\' OR lower(body) LIKE ?1 ESCAPE '\\'
             ORDER BY slug LIMIT ?2",
        )?;
        let rows = statement.query_map(params![pattern, sql_limit(limit)], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let row = row?;
            out.push(PolicyDocument {
                slug: row.0,
                title: row.1,
                body: row.2,
                effective_from: row
                    .3
                    .map(|s| {
                        s.parse::<BusinessDate>().map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                3,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })
                    })
                    .transpose()?,
                owner: row.4,
            });
        }
        Ok(out)
    }

    pub fn save_candidate(&mut self, candidate: &Candidate) -> StoreResult<()> {
        save_candidate_on(&self.conn, candidate)
    }

    pub fn candidate(&self, id: CandidateId) -> StoreResult<Candidate> {
        let row = self
            .conn
            .query_row(
                "SELECT id, full_name, email, phone, source, headline, location, consent, created_at,
                    major, university, accreditation, gpa_centi, experience_months, address
                 FROM candidates WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, Option<String>>(9)?,
                        row.get::<_, Option<String>>(10)?,
                        row.get::<_, Option<String>>(11)?,
                        row.get::<_, Option<i64>>(12)?,
                        row.get::<_, Option<i64>>(13)?,
                        row.get::<_, Option<String>>(14)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound { entity: "candidate", id: id.to_string() })?;
        let mut document_statement = self.conn.prepare(
            "SELECT document_id FROM candidate_documents WHERE candidate_id = ?1 ORDER BY document_id",
        )?;
        let raw_documents = document_statement
            .query_map(params![id.to_string()], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let document_ids = raw_documents
            .into_iter()
            .map(|raw| parse_id(&raw, "document"))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Candidate {
            id: parse_id(&row.0, "candidate")?,
            full_name: row.1,
            email: row.2,
            phone: row.3,
            source: row.4,
            headline: row.5,
            location: row.6,
            consent: parse_consent(&row.7)?,
            major: row.9,
            university: row.10,
            accreditation: row.11,
            gpa_centi: row.12,
            experience_months: row.13,
            address: row.14,
            document_ids,
            created_at: instant(row.8)?,
        })
    }

    pub fn list_candidates(&self) -> StoreResult<Vec<Candidate>> {
        Ok(self.list_candidates_paged(usize::MAX, 0)?.0)
    }

    /// Bounded page of candidates (newest first) with the full count.
    pub fn list_candidates_paged(
        &self,
        limit: usize,
        offset: usize,
    ) -> StoreResult<(Vec<Candidate>, usize)> {
        let total: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM candidates", [], |row| {
                row.get::<_, i64>(0)
            })?
            .max(0) as usize;
        let mut statement = self.conn.prepare(
            "SELECT id, full_name, email, phone, source, headline, location, consent, created_at,
                    major, university, accreditation, gpa_centi, experience_months, address
             FROM candidates ORDER BY created_at DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement.query_map(
            params![
                limit.min(i64::MAX as usize) as i64,
                offset.min(i64::MAX as usize) as i64
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<i64>>(12)?,
                    row.get::<_, Option<i64>>(13)?,
                    row.get::<_, Option<String>>(14)?,
                ))
            },
        )?;
        let mut candidates = Vec::new();
        for row in rows {
            let row = row?;
            candidates.push(Candidate {
                id: parse_id(&row.0, "candidate")?,
                full_name: row.1,
                email: row.2,
                phone: row.3,
                source: row.4,
                headline: row.5,
                location: row.6,
                consent: parse_consent(&row.7)?,
                major: row.9,
                university: row.10,
                accreditation: row.11,
                gpa_centi: row.12,
                experience_months: row.13,
                address: row.14,
                document_ids: Vec::new(),
                created_at: instant(row.8)?,
            });
        }
        Ok((candidates, total))
    }

    pub fn search_documents(
        &self,
        query: &str,
        limit: usize,
    ) -> StoreResult<Vec<(String, String, String, String)>> {
        let fts = fts_query(query);
        if fts.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT d.id, d.owner_type, d.owner_id, d.filename
             FROM documents_fts f JOIN documents d ON d.rowid = f.rowid
             WHERE documents_fts MATCH ?1 AND d.replaced_by_document_id IS NULL
             ORDER BY bm25(documents_fts) LIMIT ?2",
        )?;
        let rows = statement.query_map(params![fts, sql_limit(limit)], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// `(id, consent)` for every candidate — the agent consent gate's
    /// directory, without hydrating full candidate rows per tool call.
    pub fn candidate_consent_map(
        &self,
    ) -> StoreResult<Vec<(CandidateId, hragents_core::hiring::ConsentStatus)>> {
        let mut statement = self.conn.prepare("SELECT id, consent FROM candidates")?;
        let rows = statement.query_map([], |row| {
            Ok((
                parse_id::<CandidateId>(&row.get::<_, String>(0)?, "candidate")?,
                parse_consent(&row.get::<_, String>(1)?)?,
            ))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn search_candidates(&self, query: &str, limit: usize) -> StoreResult<Vec<Candidate>> {
        let fts = fts_query(query);
        if fts.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT c.id, c.full_name, c.email, c.phone, c.source, c.headline, c.location, c.consent, c.created_at,
                    c.major, c.university, c.accreditation, c.gpa_centi, c.experience_months, c.address
             FROM candidates_fts f JOIN candidates c ON c.rowid = f.rowid
             WHERE candidates_fts MATCH ?1 ORDER BY bm25(candidates_fts) LIMIT ?2",
        )?;
        let rows = statement.query_map(params![fts, sql_limit(limit)], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<String>>(11)?,
                row.get::<_, Option<i64>>(12)?,
                row.get::<_, Option<i64>>(13)?,
                row.get::<_, Option<String>>(14)?,
            ))
        })?;
        let mut candidates = Vec::new();
        for row in rows {
            let row = row?;
            candidates.push(Candidate {
                id: parse_id(&row.0, "candidate")?,
                full_name: row.1,
                email: row.2,
                phone: row.3,
                source: row.4,
                headline: row.5,
                location: row.6,
                consent: parse_consent(&row.7)?,
                major: row.9,
                university: row.10,
                accreditation: row.11,
                gpa_centi: row.12,
                experience_months: row.13,
                address: row.14,
                document_ids: Vec::new(),
                created_at: instant(row.8)?,
            });
        }
        Ok(candidates)
    }

    pub fn save_application(&mut self, application: &Application) -> StoreResult<()> {
        save_application_on(&self.conn, application)
    }

    pub fn application(&self, id: ApplicationId) -> StoreResult<Application> {
        self.conn
            .query_row(
                "SELECT id, candidate_id, job_id, stage, priority, created_at, updated_at, rejection_reason, rejected_by, talent_pool
                 FROM applications WHERE id = ?1",
                params![id.to_string()],
                application_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound { entity: "application", id: id.to_string() })
    }

    pub fn list_applications(&self, job_id: Option<JobId>) -> StoreResult<Vec<Application>> {
        Ok(self
            .list_applications_paged(job_id, None, None, "priority", usize::MAX, 0)?
            .0)
    }

    /// Applications for one candidate (deep-link focus resolution),
    /// newest first.
    pub fn applications_for_candidate(
        &self,
        candidate_id: CandidateId,
    ) -> StoreResult<Vec<Application>> {
        let mut statement = self.conn.prepare(
            "SELECT id, candidate_id, job_id, stage, priority, created_at, updated_at, rejection_reason, rejected_by, talent_pool
             FROM applications WHERE candidate_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map(params![candidate_id.to_string()], application_row)?;
        let mut applications = Vec::new();
        for row in rows {
            applications.push(row?);
        }
        Ok(applications)
    }

    /// Bounded, filtered page of applications with candidate names joined
    /// in. Filters (job, stage, candidate text) and ordering are applied
    /// in SQL before LIMIT/OFFSET; `total` is the filtered count.
    /// `sort` is one of newest|oldest|name|stage|priority (anything else
    /// falls back to newest).
    pub fn list_applications_paged(
        &self,
        job_id: Option<JobId>,
        stage: Option<&str>,
        query: Option<&str>,
        sort: &str,
        limit: usize,
        offset: usize,
    ) -> StoreResult<(Vec<Application>, usize)> {
        let mut conditions: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        let mut push = |condition: &str, value: rusqlite::types::Value| {
            values.push(value);
            conditions.push(condition.replace("?", &format!("?{}", values.len())));
        };
        if let Some(job_id) = job_id {
            push(
                "a.job_id = ?",
                rusqlite::types::Value::Text(job_id.to_string()),
            );
        }
        if let Some(stage) = stage.filter(|stage| !stage.is_empty()) {
            push(
                "a.stage = ?",
                rusqlite::types::Value::Text(stage.to_owned()),
            );
        }
        if let Some(query) = query.map(str::trim).filter(|query| !query.is_empty()) {
            let needle = format!(
                "%{}%",
                query
                    .to_lowercase()
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            );
            for _ in 0..3 {
                values.push(rusqlite::types::Value::Text(needle.clone()));
            }
            let n = values.len();
            conditions.push(format!(
                "(lower(c.full_name) LIKE ?{} ESCAPE '\\' OR lower(c.email) LIKE ?{} ESCAPE '\\' OR lower(c.headline) LIKE ?{} ESCAPE '\\')",
                n - 2,
                n - 1,
                n
            ));
        }
        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {} ", conditions.join(" AND "))
        };
        let order = match sort {
            "oldest" => "a.created_at ASC",
            "name" => "c.full_name ASC, a.created_at DESC",
            "stage" => {
                "CASE a.stage WHEN 'imported' THEN 0 WHEN 'screening' THEN 1 WHEN 'review' THEN 2 WHEN 'interview' THEN 3 WHEN 'offer' THEN 4 WHEN 'hired' THEN 5 WHEN 'rejected' THEN 6 ELSE 7 END, a.created_at DESC"
            }
            "priority" => "a.priority DESC, a.created_at ASC",
            _ => "a.created_at DESC",
        };
        let count_sql = format!(
            "SELECT COUNT(*) FROM applications a JOIN candidates c ON c.id = a.candidate_id {where_clause}"
        );
        let total: usize = self
            .conn
            .query_row(
                &count_sql,
                rusqlite::params_from_iter(values.clone()),
                |row| row.get::<_, i64>(0),
            )?
            .max(0) as usize;
        values.push(rusqlite::types::Value::Integer(
            limit.min(i64::MAX as usize) as i64,
        ));
        let limit_slot = values.len();
        values.push(rusqlite::types::Value::Integer(
            offset.min(i64::MAX as usize) as i64,
        ));
        let offset_slot = values.len();
        let sql = format!(
            "SELECT a.id, a.candidate_id, a.job_id, a.stage, a.priority, a.created_at, a.updated_at,
                    a.rejection_reason, a.rejected_by, c.full_name, a.talent_pool
             FROM applications a JOIN candidates c ON c.id = a.candidate_id
             {where_clause}ORDER BY {order} LIMIT ?{limit_slot} OFFSET ?{offset_slot}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), |row| {
            let mut application = application_row(row)?;
            application.candidate_name = row.get::<_, Option<String>>(9)?;
            application.talent_pool = row.get::<_, i64>(10)? != 0;
            Ok(application)
        })?;
        let mut applications = Vec::new();
        for row in rows {
            applications.push(row?);
        }
        Ok((applications, total))
    }

    pub fn save_evaluation(&mut self, evaluation: &Evaluation) -> StoreResult<()> {
        save_evaluation_on(&self.conn, evaluation)
    }

    pub fn evaluation_for(&self, application_id: ApplicationId) -> StoreResult<Option<Evaluation>> {
        self.conn
            .query_row(
                "SELECT id, application_id, rubric_id, dimension_scores_json, overall_bp, sigma_bp,
                        runs, evidence_json, flags_json, created_at
                 FROM evaluations WHERE application_id = ?1 ORDER BY created_at DESC LIMIT 1",
                params![application_id.to_string()],
                |row| {
                    Ok(Evaluation {
                        id: parse_id(&row.get::<_, String>(0)?, "evaluation")?,
                        application_id: parse_id(&row.get::<_, String>(1)?, "application")?,
                        rubric_id: row.get(2)?,
                        dimension_scores: serde_json::from_str(&row.get::<_, String>(3)?)
                            .map_err(json_err)?,
                        overall_bp: row.get(4)?,
                        sigma_bp: row.get(5)?,
                        runs: row.get::<_, i64>(6)? as usize,
                        evidence: serde_json::from_str(&row.get::<_, String>(7)?)
                            .map_err(json_err)?,
                        flags: serde_json::from_str(&row.get::<_, String>(8)?).map_err(json_err)?,
                        created_at: instant(row.get(9)?)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn save_assessment(&mut self, assessment: &Assessment) -> StoreResult<()> {
        save_assessment_on(&self.conn, assessment)
    }

    pub fn assessments_for_application(
        &self,
        application_id: ApplicationId,
    ) -> StoreResult<Vec<Assessment>> {
        let mut statement = self.conn.prepare(
            "SELECT id, application_id, kind, source, external_ref, dominant_bucket,
                    aptitude_bp, passed_standard, override_passed, override_reason,
                    payload_json, note, recorded_by, created_at
             FROM assessments WHERE application_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map(params![application_id.to_string()], assessment_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // ---- Attendance portal punches / credentials ----------------------

    pub fn save_portal_punch(
        &mut self,
        punch: &hragents_core::attendance::PortalPunch,
    ) -> StoreResult<()> {
        save_portal_punch_on(&self.conn, punch)
    }

    pub fn portal_punch(&self, id: PunchId) -> StoreResult<hragents_core::attendance::PortalPunch> {
        self.conn
            .query_row(
                "SELECT id, employee_id, work_date, kind, at, minute, latitude, longitude,
                        accuracy_m, distance_m, location_id, location_name, radius_m, status,
                        review_note, reviewed_by, reviewed_at, created_at
                 FROM portal_punches WHERE id = ?1",
                params![id.to_string()],
                portal_punch_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "portal_punch",
                id: id.to_string(),
            })
    }

    pub fn portal_punches_for_employee(
        &self,
        employee_id: EmployeeId,
        from: BusinessDate,
        to: BusinessDate,
    ) -> StoreResult<Vec<hragents_core::attendance::PortalPunch>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, work_date, kind, at, minute, latitude, longitude,
                    accuracy_m, distance_m, location_id, location_name, radius_m, status,
                    review_note, reviewed_by, reviewed_at, created_at
             FROM portal_punches
             WHERE employee_id = ?1 AND work_date >= ?2 AND work_date <= ?3
             ORDER BY at DESC",
        )?;
        let rows = statement.query_map(
            params![employee_id.to_string(), from.to_string(), to.to_string()],
            portal_punch_row,
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_portal_punches(
        &self,
        status: Option<hragents_core::attendance::PunchStatus>,
        work_date: Option<BusinessDate>,
        limit: usize,
    ) -> StoreResult<Vec<hragents_core::attendance::PortalPunch>> {
        let status_raw = status.map(|value| value.as_str().to_owned());
        let date_raw = work_date.map(|value| value.to_string());
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, work_date, kind, at, minute, latitude, longitude,
                    accuracy_m, distance_m, location_id, location_name, radius_m, status,
                    review_note, reviewed_by, reviewed_at, created_at
             FROM portal_punches
             WHERE (?1 IS NULL OR status = ?1) AND (?2 IS NULL OR work_date = ?2)
             ORDER BY at DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(
            params![status_raw, date_raw, sql_limit(limit)],
            portal_punch_row,
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_employee_portal_credential(
        &mut self,
        credential: &hragents_core::attendance::EmployeePortalCredential,
    ) -> StoreResult<()> {
        save_portal_credential_on(&self.conn, credential)
    }

    pub fn portal_credential(
        &self,
        employee_id: EmployeeId,
    ) -> StoreResult<Option<hragents_core::attendance::EmployeePortalCredential>> {
        self.conn
            .query_row(
                "SELECT employee_id, pin_hash, active, failed_attempts, locked_until,
                        last_login_at, created_at
                 FROM employee_portal_credentials WHERE employee_id = ?1",
                params![employee_id.to_string()],
                portal_credential_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_portal_credentials(
        &self,
    ) -> StoreResult<Vec<hragents_core::attendance::EmployeePortalCredential>> {
        let mut statement = self.conn.prepare(
            "SELECT employee_id, pin_hash, active, failed_attempts, locked_until,
                    last_login_at, created_at
             FROM employee_portal_credentials ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map([], portal_credential_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // ---- Complaints -----------------------------------------------------

    pub fn save_complaint(
        &mut self,
        complaint: &hragents_core::complaints::Complaint,
    ) -> StoreResult<()> {
        save_complaint_on(&self.conn, complaint)
    }

    pub fn complaint(&self, id: ComplaintId) -> StoreResult<hragents_core::complaints::Complaint> {
        self.conn
            .query_row(
                "SELECT id, employee_id, anonymous, category, title, body, status, created_at, updated_at
                 FROM complaints WHERE id = ?1",
                params![id.to_string()],
                complaint_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "complaint",
                id: id.to_string(),
            })
    }

    pub fn list_complaints(
        &self,
        status: Option<hragents_core::complaints::ComplaintStatus>,
        employee_id: Option<EmployeeId>,
        limit: usize,
    ) -> StoreResult<Vec<hragents_core::complaints::Complaint>> {
        let status_raw = status.map(|value| value.as_str().to_owned());
        let employee_raw = employee_id.map(|value| value.to_string());
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, anonymous, category, title, body, status, created_at, updated_at
             FROM complaints
             WHERE (?1 IS NULL OR status = ?1) AND (?2 IS NULL OR employee_id = ?2)
             ORDER BY updated_at DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(
            params![status_raw, employee_raw, sql_limit(limit)],
            complaint_row,
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_complaint_message(
        &mut self,
        message: &hragents_core::complaints::ComplaintMessage,
    ) -> StoreResult<()> {
        save_complaint_message_on(&self.conn, message)
    }

    /// (employee_no, full_name) for the given ids in chunked IN queries —
    /// one round-trip per 500 ids instead of one query per row (HR lists).
    pub fn employee_no_names_for_ids(
        &self,
        ids: &[EmployeeId],
    ) -> StoreResult<HashMap<EmployeeId, (String, String)>> {
        let mut unique: Vec<EmployeeId> = Vec::new();
        for id in ids {
            if !unique.contains(id) {
                unique.push(*id);
            }
        }
        let mut out = HashMap::new();
        for chunk in unique.chunks(500) {
            if chunk.is_empty() {
                continue;
            }
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(index, _)| format!("?{}", index + 1))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT id, employee_no, full_name FROM employees WHERE id IN ({placeholders})"
            );
            let mut statement = self.conn.prepare(&sql)?;
            let params: Vec<rusqlite::types::Value> = chunk
                .iter()
                .map(|id| rusqlite::types::Value::Text(id.to_string()))
                .collect();
            let rows = statement.query_map(rusqlite::params_from_iter(params.iter()), |row| {
                Ok((
                    parse_id::<EmployeeId>(&row.get::<_, String>(0)?, "employee")?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (id, employee_no, full_name) = row?;
                out.insert(id, (employee_no, full_name));
            }
        }
        Ok(out)
    }

    /// Message counts for all complaints in one grouped query.
    pub fn complaint_message_counts(
        &self,
    ) -> StoreResult<HashMap<hragents_core::ids::ComplaintId, usize>> {
        let mut statement = self.conn.prepare(
            "SELECT complaint_id, COUNT(*) FROM complaint_messages GROUP BY complaint_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                parse_id::<hragents_core::ids::ComplaintId>(
                    &row.get::<_, String>(0)?,
                    "complaint",
                )?,
                row.get::<_, i64>(1)?,
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, count) = row?;
            out.insert(id, usize::try_from(count).unwrap_or(0));
        }
        Ok(out)
    }

    pub fn list_complaint_messages(
        &self,
        complaint_id: ComplaintId,
    ) -> StoreResult<Vec<hragents_core::complaints::ComplaintMessage>> {
        let mut statement = self.conn.prepare(
            "SELECT id, complaint_id, author, operator_id, body, created_at
             FROM complaint_messages WHERE complaint_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = statement.query_map(params![complaint_id.to_string()], complaint_message_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // ---- Email outbox ----------------------------------------------------

    pub fn save_email_outbox_entry(
        &mut self,
        entry: &hragents_core::email::EmailOutboxEntry,
    ) -> StoreResult<()> {
        save_email_outbox_on(&self.conn, entry)
    }

    pub fn email_outbox_entry(
        &self,
        id: EmailId,
    ) -> StoreResult<hragents_core::email::EmailOutboxEntry> {
        self.conn
            .query_row(
                "SELECT id, event, to_address, subject, body, status, provider, provider_id,
                        error, attempts, created_at, sent_at, message_id
                 FROM email_outbox WHERE id = ?1",
                params![id.to_string()],
                email_outbox_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "email_outbox",
                id: id.to_string(),
            })
    }

    pub fn save_messaging_outbox_entry(
        &mut self,
        entry: &hragents_core::messaging::MessagingOutboxEntry,
    ) -> StoreResult<()> {
        save_messaging_outbox_on(&self.conn, entry)
    }

    pub fn messaging_outbox_entry(
        &self,
        id: hragents_core::ids::MessagingId,
    ) -> StoreResult<hragents_core::messaging::MessagingOutboxEntry> {
        self.conn
            .query_row(
                "SELECT id, provider, channel, recipient_msisdn, sender_msisdn, purpose,
                        template_id, body, status, provider_message_id, error, error_code,
                        attempts, candidate_id, application_id, employee_id, complaint_id,
                        message_id, created_by, created_at, sent_at, updated_at
                 FROM messaging_outbox WHERE id = ?1",
                params![id.to_string()],
                messaging_outbox_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "messaging_outbox",
                id: id.to_string(),
            })
    }

    pub fn list_messaging_outbox(
        &self,
        limit: usize,
    ) -> StoreResult<Vec<hragents_core::messaging::MessagingOutboxEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT id, provider, channel, recipient_msisdn, sender_msisdn, purpose,
                    template_id, body, status, provider_message_id, error, error_code,
                    attempts, candidate_id, application_id, employee_id, complaint_id,
                    message_id, created_by, created_at, sent_at, updated_at
             FROM messaging_outbox ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![sql_limit(limit)], messaging_outbox_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Queued rows oldest-first, for dispatch preparation.
    pub fn queued_messaging_outbox(
        &self,
        limit: usize,
    ) -> StoreResult<Vec<hragents_core::messaging::MessagingOutboxEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT id, provider, channel, recipient_msisdn, sender_msisdn, purpose,
                    template_id, body, status, provider_message_id, error, error_code,
                    attempts, candidate_id, application_id, employee_id, complaint_id,
                    message_id, created_by, created_at, sent_at, updated_at
             FROM messaging_outbox WHERE status = 'queued'
             ORDER BY created_at ASC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![sql_limit(limit)], messaging_outbox_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn messaging_opted_out(&self, channel: &str, msisdn: &str) -> StoreResult<bool> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM messaging_opt_outs WHERE channel = ?1 AND msisdn = ?2",
                params![channel, msisdn],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn set_messaging_opted_out(
        &mut self,
        channel: &str,
        msisdn: &str,
        opted_out: bool,
        source: &str,
        now: UtcInstant,
    ) -> StoreResult<()> {
        if opted_out {
            self.conn.execute(
                "INSERT INTO messaging_opt_outs (channel, msisdn, opted_out_at, source)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(channel, msisdn) DO UPDATE SET opted_out_at = excluded.opted_out_at,
                    source = excluded.source",
                params![channel, msisdn, now.millis(), source],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM messaging_opt_outs WHERE channel = ?1 AND msisdn = ?2",
                params![channel, msisdn],
            )?;
        }
        Ok(())
    }

    /// Lookup by provider-assigned message id (webhook status updates).
    pub fn messaging_outbox_by_provider_id(
        &self,
        provider_message_id: &str,
    ) -> StoreResult<Option<hragents_core::messaging::MessagingOutboxEntry>> {
        let found = self
            .conn
            .query_row(
                "SELECT id, provider, channel, recipient_msisdn, sender_msisdn, purpose,
                        template_id, body, status, provider_message_id, error, error_code,
                        attempts, candidate_id, application_id, employee_id, complaint_id,
                        message_id, created_by, created_at, sent_at, updated_at
                 FROM messaging_outbox WHERE provider_message_id = ?1
                 ORDER BY created_at DESC LIMIT 1",
                params![provider_message_id],
                messaging_outbox_row,
            )
            .optional()?;
        Ok(found)
    }

    pub fn list_email_outbox(
        &self,
        limit: usize,
    ) -> StoreResult<Vec<hragents_core::email::EmailOutboxEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT id, event, to_address, subject, body, status, provider, provider_id,
                    error, attempts, created_at, sent_at, message_id
             FROM email_outbox ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![sql_limit(limit)], email_outbox_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn assessment(&self, id: AssessmentId) -> StoreResult<Assessment> {
        self.conn
            .query_row(
                "SELECT id, application_id, kind, source, external_ref, dominant_bucket,
                        aptitude_bp, passed_standard, override_passed, override_reason,
                        payload_json, note, recorded_by, created_at
                 FROM assessments WHERE id = ?1",
                params![id.to_string()],
                assessment_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "assessment",
                id: id.to_string(),
            })
    }

    // ------------------------------------------------------------------
    // Leave
    // ------------------------------------------------------------------

    pub fn list_public_holidays(&self) -> StoreResult<Vec<PublicHoliday>> {
        let mut statement = self
            .conn
            .prepare("SELECT date, name FROM holidays ORDER BY date")?;
        let rows = statement.query_map([], |row| {
            Ok(PublicHoliday {
                date: parse_date(&row.get::<_, String>(0)?)?,
                name: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_public_holiday(
        &mut self,
        holiday: &PublicHoliday,
        now: UtcInstant,
    ) -> StoreResult<()> {
        save_public_holiday_on(&self.conn, holiday, now)
    }

    pub fn remove_public_holiday(&mut self, date: BusinessDate) -> StoreResult<bool> {
        Ok(self.conn.execute(
            "DELETE FROM holidays WHERE date = ?1",
            params![date.to_string()],
        )? > 0)
    }

    pub fn save_leave_type(&mut self, leave_type: &LeaveType) -> StoreResult<()> {
        save_leave_type_on(&self.conn, leave_type)
    }

    pub fn list_leave_types(&self) -> StoreResult<Vec<LeaveType>> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, annual_quota_x2, carry_over_max_x2, requires_attachment, active, paid
             FROM leave_types WHERE active = 1 ORDER BY name",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(LeaveType {
                id: parse_id(&row.get::<_, String>(0)?, "leave_type")?,
                name: row.get(1)?,
                annual_quota_x2: row.get(2)?,
                carry_over_max_x2: row.get(3)?,
                requires_attachment: row.get::<_, i64>(4)? != 0,
                active: row.get::<_, i64>(5)? != 0,
                paid: row.get::<_, i64>(6)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_leave_balance(&mut self, balance: &LeaveBalance) -> StoreResult<()> {
        save_leave_balance_on(&self.conn, balance)
    }

    pub fn leave_balance(
        &self,
        employee_id: EmployeeId,
        leave_type_id: LeaveTypeId,
        year: i32,
    ) -> StoreResult<Option<LeaveBalance>> {
        self.conn
            .query_row(
                "SELECT employee_id, leave_type_id, year, entitled_x2, adjustment_x2, used_x2, pending_x2
                 FROM leave_balances WHERE employee_id=?1 AND leave_type_id=?2 AND year=?3",
                params![employee_id.to_string(), leave_type_id.to_string(), year],
                |row| {
                    Ok(LeaveBalance {
                        employee_id: parse_id(&row.get::<_, String>(0)?, "employee")?,
                        leave_type_id: parse_id(&row.get::<_, String>(1)?, "leave_type")?,
                        year: row.get(2)?,
                        entitled_x2: row.get(3)?,
                        adjustment_x2: row.get(4)?,
                        used_x2: row.get(5)?,
                        pending_x2: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_leave_balances(&self, year: i32) -> StoreResult<Vec<LeaveBalance>> {
        let mut statement = self.conn.prepare(
            "SELECT employee_id, leave_type_id, year, entitled_x2, adjustment_x2, used_x2, pending_x2
             FROM leave_balances WHERE year = ?1 ORDER BY employee_id",
        )?;
        let rows = statement.query_map(params![year], |row| {
            Ok(LeaveBalance {
                employee_id: parse_id(&row.get::<_, String>(0)?, "employee")?,
                leave_type_id: parse_id(&row.get::<_, String>(1)?, "leave_type")?,
                year: row.get(2)?,
                entitled_x2: row.get(3)?,
                adjustment_x2: row.get(4)?,
                used_x2: row.get(5)?,
                pending_x2: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// One employee's balances for a year (PK lookup, no year scan).
    pub fn list_leave_balances_for_employee(
        &self,
        employee_id: EmployeeId,
        year: i32,
    ) -> StoreResult<Vec<LeaveBalance>> {
        let mut statement = self.conn.prepare(
            "SELECT employee_id, leave_type_id, year, entitled_x2, adjustment_x2, used_x2, pending_x2
             FROM leave_balances WHERE employee_id = ?1 AND year = ?2 ORDER BY leave_type_id",
        )?;
        let rows = statement.query_map(params![employee_id.to_string(), year], |row| {
            Ok(LeaveBalance {
                employee_id: parse_id(&row.get::<_, String>(0)?, "employee")?,
                leave_type_id: parse_id(&row.get::<_, String>(1)?, "leave_type")?,
                year: row.get(2)?,
                entitled_x2: row.get(3)?,
                adjustment_x2: row.get(4)?,
                used_x2: row.get(5)?,
                pending_x2: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_leave_request(&mut self, request: &LeaveRequest) -> StoreResult<()> {
        save_leave_request_on(&self.conn, request)
    }

    /// Balance and request move together: a crash between the two writes would
    /// leave days reserved without a request, or a request without its hold.
    pub fn save_balance_and_request(
        &mut self,
        balance: &LeaveBalance,
        request: &LeaveRequest,
    ) -> StoreResult<()> {
        save_balance_and_request_on(&self.conn, balance, request)
    }

    pub fn leave_request(&self, id: LeaveRequestId) -> StoreResult<LeaveRequest> {
        self.conn
            .query_row(
                "SELECT id, employee_id, leave_type_id, start_date, end_date, days_x2,
                        half_day_start, half_day_end, reason, status, recorded_by, decided_by,
                        decided_at, decision_note, attachment_document_id, created_at
                 FROM leave_requests WHERE id = ?1",
                params![id.to_string()],
                leave_request_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "leave_request",
                id: id.to_string(),
            })
    }

    pub fn list_leave_requests(
        &self,
        status: Option<LeaveStatus>,
    ) -> StoreResult<Vec<LeaveRequest>> {
        self.list_leave_requests_filtered(status, None, None)
    }

    /// Leave requests with optional status and per-employee filters,
    /// applied in SQL. Ordering preserves the historical shape: status
    /// queries ascend by start date, unfiltered queries descend.
    pub fn list_leave_requests_filtered(
        &self,
        status: Option<LeaveStatus>,
        employee_id: Option<EmployeeId>,
        range: Option<(BusinessDate, BusinessDate)>,
    ) -> StoreResult<Vec<LeaveRequest>> {
        let mut conditions: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(status) = status {
            values.push(rusqlite::types::Value::Text(
                leave_status(status).to_owned(),
            ));
            conditions.push(format!("status = ?{}", values.len()));
        }
        if let Some(employee_id) = employee_id {
            values.push(rusqlite::types::Value::Text(employee_id.to_string()));
            conditions.push(format!("employee_id = ?{}", values.len()));
        }
        if let Some((from, to)) = range {
            // Overlap window (ISO dates compare lexicographically).
            values.push(rusqlite::types::Value::Text(to.to_string()));
            conditions.push(format!("start_date <= ?{}", values.len()));
            values.push(rusqlite::types::Value::Text(from.to_string()));
            conditions.push(format!("end_date >= ?{}", values.len()));
        }
        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {} ", conditions.join(" AND "))
        };
        let direction = if status.is_some() { "ASC" } else { "DESC" };
        let sql = format!(
            "SELECT id, employee_id, leave_type_id, start_date, end_date, days_x2,
                    half_day_start, half_day_end, reason, status, recorded_by, decided_by,
                    decided_at, decision_note, attachment_document_id, created_at
             FROM leave_requests {where_clause}ORDER BY start_date {direction}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), leave_request_row)?;
        let mut requests = Vec::new();
        for row in rows {
            requests.push(row?);
        }
        Ok(requests)
    }

    // ------------------------------------------------------------------
    // Payroll and rate tables
    // ------------------------------------------------------------------

    pub fn save_rate_table(&mut self, table: &RateTable) -> StoreResult<()> {
        save_rate_table_on(&self.conn, table)
    }

    pub fn rate_tables(&self, on: BusinessDate) -> StoreResult<RateTableSet> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, effective_from, effective_to, verified, verified_by, verified_at, source_note
             FROM rate_tables
             WHERE effective_from <= ?1 AND (effective_to IS NULL OR effective_to >= ?1)
             ORDER BY effective_from DESC",
        )?;
        let rows = statement.query_map(params![on.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?;
        let mut set = RateTableSet::default();
        let mut seen = std::collections::BTreeSet::new();
        for row in rows {
            let row = row?;
            let kind = parse_rate_kind(&row.1)?;
            if !seen.insert(kind) {
                continue;
            }
            let entries = self.rate_entries(&row.0)?;
            set.insert(RateTable {
                id: parse_id(&row.0, "rate_table")?,
                kind,
                effective_from: parse_date(&row.2)?,
                effective_to: row.3.as_deref().map(parse_date).transpose()?,
                verified: row.4 != 0,
                verified_by: row.5,
                verified_at: row.6.map(instant).transpose()?,
                source_note: row.7,
                entries,
            });
        }
        Ok(set)
    }

    pub fn save_statutory_review(&mut self, review: &StatutoryReview) -> StoreResult<()> {
        save_statutory_review_on(&self.conn, review)
    }

    pub fn list_statutory_reviews(&self) -> StoreResult<Vec<StatutoryReview>> {
        let mut statement = self.conn.prepare(
            "SELECT id, subject_kind, subject_id, content_hash, reviewer_name, reviewer_firm,
                    reviewer_reference, reviewed_on, scope, note, created_at, operator_id
               FROM statutory_reviews
              ORDER BY reviewed_on DESC, created_at DESC, id",
        )?;
        let rows = statement.query_map([], statutory_review_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn statutory_review_for(
        &self,
        subject_kind: ReviewSubjectKind,
        subject_id: &str,
        content_hash: &str,
    ) -> StoreResult<Option<StatutoryReview>> {
        let mut statement = self.conn.prepare(
            "SELECT id, subject_kind, subject_id, content_hash, reviewer_name, reviewer_firm,
                    reviewer_reference, reviewed_on, scope, note, created_at, operator_id
               FROM statutory_reviews
              WHERE subject_kind = ?1 AND subject_id = ?2 AND content_hash = ?3
              ORDER BY reviewed_on DESC, created_at DESC, id
              LIMIT 1",
        )?;
        let row = statement
            .query_row(
                params![subject_kind.as_str(), subject_id, content_hash],
                statutory_review_from_row,
            )
            .optional()?;
        Ok(row)
    }

    pub fn all_rate_tables(&self) -> StoreResult<Vec<RateTable>> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, effective_from, effective_to, verified, verified_by, verified_at, source_note
             FROM rate_tables ORDER BY kind, effective_from DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?;
        let mut tables = Vec::new();
        for row in rows {
            let row = row?;
            tables.push(RateTable {
                id: parse_id(&row.0, "rate_table")?,
                kind: parse_rate_kind(&row.1)?,
                effective_from: parse_date(&row.2)?,
                effective_to: row.3.as_deref().map(parse_date).transpose()?,
                verified: row.4 != 0,
                verified_by: row.5,
                verified_at: row.6.map(instant).transpose()?,
                source_note: row.7,
                entries: self.rate_entries(&row.0)?,
            });
        }
        Ok(tables)
    }

    fn rate_entries(&self, table_id: &str) -> StoreResult<Vec<RateEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT entry_key, employee_share_bp, employer_share_bp, wage_cap_sen, flat_amount_sen,
                    multiplier_bp, lower_bound_sen, upper_bound_sen, hours_per_month, note
             FROM rate_entries WHERE table_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![table_id], |row| {
            Ok(RateEntry {
                key: row.get(0)?,
                employee_share_bp: row.get(1)?,
                employer_share_bp: row.get(2)?,
                wage_cap: row.get::<_, Option<i64>>(3)?.map(Money::from_sen),
                flat_amount: row.get::<_, Option<i64>>(4)?.map(Money::from_sen),
                multiplier_bp: row.get(5)?,
                lower_bound: row.get::<_, Option<i64>>(6)?.map(Money::from_sen),
                upper_bound: row.get::<_, Option<i64>>(7)?.map(Money::from_sen),
                hours_per_month: row.get(8)?,
                note: row.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_payroll_run(&mut self, run: &PayrollRun) -> StoreResult<()> {
        self.transact(|tx| tx.save_payroll_run(run))
    }

    pub fn update_payroll_run_anomalies(
        &mut self,
        run_id: PayrollRunId,
        anomalies: &[hragents_core::payroll::PayrollAnomaly],
    ) -> StoreResult<()> {
        self.transact(|tx| tx.update_payroll_run_anomalies(run_id, anomalies))
    }

    pub fn save_loan(&mut self, loan: &EmployeeLoan) -> StoreResult<()> {
        self.transact(|tx| tx.save_loan(loan))
    }

    pub fn loan(&self, id: LoanId) -> StoreResult<EmployeeLoan> {
        loan_on(&self.conn, id)
    }

    pub fn loans(&self, employee_id: Option<EmployeeId>) -> StoreResult<Vec<EmployeeLoan>> {
        loans_on(&self.conn, employee_id)
    }

    /// Active loans started on/before `date` — payroll preview preload
    /// (the all-loans-ever scan grew unboundedly with company age).
    pub fn active_loans_started_on_or_before(
        &self,
        date: hragents_core::time::BusinessDate,
    ) -> StoreResult<Vec<EmployeeLoan>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, principal_sen, monthly_installment_sen, outstanding_sen,
                    start_date, status, note, created_at, updated_at
             FROM employee_loans
             WHERE status = 'active' AND start_date <= ?1
             ORDER BY start_date DESC, created_at DESC",
        )?;
        let rows = statement.query_map(params![date.to_string()], loan_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn sync_notifications(&mut self, items: &[Notification]) -> StoreResult<usize> {
        let mut inserted = 0;
        for item in items {
            inserted += self.conn.execute(
                "INSERT INTO notifications
                 (id, dedupe_key, kind, title, detail, due_on, severity, subject_type,
                  subject_id, created_at, read_at, dismissed_at, code, params_json)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL,NULL,?11,?12)
                 ON CONFLICT(dedupe_key) DO UPDATE SET
                    title=excluded.title, detail=excluded.detail,
                    due_on=excluded.due_on, severity=excluded.severity,
                    code=excluded.code, params_json=excluded.params_json",
                params![
                    item.id,
                    item.dedupe_key,
                    item.kind,
                    item.title,
                    item.detail,
                    item.due_on.map(|date| date.to_string()),
                    item.severity,
                    item.subject_type,
                    item.subject_id,
                    item.created_at.millis(),
                    item.code,
                    serde_json::to_string(&item.params)?,
                ],
            )?;
        }
        Ok(inserted)
    }

    pub fn list_notifications(&self, include_dismissed: bool) -> StoreResult<Vec<Notification>> {
        let sql = if include_dismissed {
            "SELECT id, dedupe_key, kind, title, detail, due_on, severity, subject_type,
                    subject_id, created_at, read_at, dismissed_at, code, params_json
             FROM notifications ORDER BY dismissed_at IS NOT NULL, created_at DESC"
        } else {
            "SELECT id, dedupe_key, kind, title, detail, due_on, severity, subject_type,
                    subject_id, created_at, read_at, dismissed_at, code, params_json
             FROM notifications WHERE dismissed_at IS NULL ORDER BY created_at DESC"
        };
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement.query_map([], notification_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn mark_notification_read(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        let changed = self.conn.execute(
            "UPDATE notifications SET read_at = ?2 WHERE id = ?1 AND read_at IS NULL",
            params![id, now.millis()],
        )?;
        Ok(changed > 0)
    }

    pub fn dismiss_notification(&mut self, id: &str, now: UtcInstant) -> StoreResult<bool> {
        let changed = self.conn.execute(
            "UPDATE notifications SET dismissed_at = ?2, read_at = COALESCE(read_at, ?2)
              WHERE id = ?1 AND dismissed_at IS NULL",
            params![id, now.millis()],
        )?;
        Ok(changed > 0)
    }

    pub fn unread_notification_count(&self) -> StoreResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM notifications WHERE read_at IS NULL AND dismissed_at IS NULL",
            [],
            |row| row.get(0),
        )?)
    }

    /// A reminder that no longer exists is no longer a live deadline. Dismiss
    /// open rows whose dedupe key is absent from the freshly computed set.
    pub fn dismiss_notifications_except(
        &mut self,
        keys: &[String],
        now: UtcInstant,
    ) -> StoreResult<usize> {
        let changed = if keys.is_empty() {
            self.conn.execute(
                "UPDATE notifications SET dismissed_at = ?1, read_at = COALESCE(read_at, ?1)
                  WHERE dismissed_at IS NULL",
                params![now.millis()],
            )?
        } else {
            let placeholders = (0..keys.len())
                .map(|index| format!("?{}", index + 2))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "UPDATE notifications SET dismissed_at = ?1, read_at = COALESCE(read_at, ?1)
                  WHERE dismissed_at IS NULL AND dedupe_key NOT IN ({placeholders})"
            );
            let mut values: Vec<rusqlite::types::Value> = Vec::with_capacity(keys.len() + 1);
            values.push(rusqlite::types::Value::Integer(now.millis()));
            values.extend(keys.iter().cloned().map(rusqlite::types::Value::Text));
            self.conn
                .execute(&sql, rusqlite::params_from_iter(values))?
        };
        Ok(changed)
    }

    pub fn payroll_run(&self, id: PayrollRunId) -> StoreResult<PayrollRun> {
        let row = self
            .conn
            .query_row(
                "SELECT id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
                        created_at, computed_at, approved_at, approved_by, supersede_reason,
                        operator_inputs_json, computed_by, baseline_run_id
                 FROM payroll_runs WHERE id = ?1",
                params![id.to_string()],
                payroll_run_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound {
                entity: "payroll_run",
                id: id.to_string(),
            })?;
        self.hydrate_run(row)
    }

    pub fn list_payroll_runs(&self) -> StoreResult<Vec<PayrollRun>> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
                    created_at, computed_at, approved_at, approved_by, supersede_reason,
                    operator_inputs_json, computed_by, baseline_run_id
             FROM payroll_runs ORDER BY period DESC, created_at DESC",
        )?;
        let rows = statement.query_map([], payroll_run_row)?;
        let mut runs = Vec::new();
        for row in rows {
            runs.push(self.hydrate_run(row?)?);
        }
        Ok(runs)
    }

    /// APPROVED runs whose period falls in `[start, end]`, hydrated.
    /// Duplicate-detection on compute/approve asks only about the target
    /// month — never hydrate a decade of runs to answer it.
    pub fn approved_payroll_runs_in_range(
        &self,
        start: BusinessDate,
        end: BusinessDate,
    ) -> StoreResult<Vec<PayrollRun>> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
                    created_at, computed_at, approved_at, approved_by, supersede_reason,
                    operator_inputs_json, computed_by, baseline_run_id
             FROM payroll_runs WHERE status = 'approved' AND period >= ?1 AND period <= ?2
             ORDER BY period DESC, created_at DESC",
        )?;
        let rows =
            statement.query_map(params![start.to_string(), end.to_string()], payroll_run_row)?;
        let mut runs = Vec::new();
        for row in rows {
            runs.push(self.hydrate_run(row?)?);
        }
        Ok(runs)
    }

    /// Every run that corrects `baseline_id` (any status), hydrated.
    /// The supersede guard must see Computed adjustments too — an
    /// approved-only lookup lets a baseline be superseded out from
    /// under a computed delta that can still be approved.
    pub fn payroll_runs_with_baseline(
        &self,
        baseline_id: PayrollRunId,
    ) -> StoreResult<Vec<PayrollRun>> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
                    created_at, computed_at, approved_at, approved_by, supersede_reason,
                    operator_inputs_json, computed_by, baseline_run_id
             FROM payroll_runs WHERE baseline_run_id = ?1
             ORDER BY period DESC, created_at DESC",
        )?;
        let rows = statement.query_map(params![baseline_id.to_string()], payroll_run_row)?;
        let mut runs = Vec::new();
        for row in rows {
            runs.push(self.hydrate_run(row?)?);
        }
        Ok(runs)
    }

    /// Runs containing one employee's line (payroll_lines employee index),
    /// hydrated — archive/anonymize paths must not hydrate every run ever.
    pub fn payroll_runs_for_employee(
        &self,
        employee_id: EmployeeId,
    ) -> StoreResult<Vec<PayrollRun>> {
        let mut statement = self.conn.prepare(
            "SELECT r.id, r.kind, r.period, r.status, r.anomalies_json, r.totals_json, r.rate_table_ids_json,
                    r.created_at, r.computed_at, r.approved_at, r.approved_by, r.supersede_reason,
                    r.operator_inputs_json, r.computed_by, r.baseline_run_id
             FROM payroll_runs r
             JOIN payroll_lines l ON l.run_id = r.id
             WHERE l.employee_id = ?1
             GROUP BY r.id
             ORDER BY r.period DESC, r.created_at DESC",
        )?;
        let rows = statement.query_map(params![employee_id.to_string()], payroll_run_row)?;
        let mut runs = Vec::new();
        for row in rows {
            runs.push(self.hydrate_run(row?)?);
        }
        Ok(runs)
    }

    /// Headers only (no line hydration) for list screens. A company with
    /// years of runs × hundreds of employees should never need every line to
    /// render a picker; the detail is fetched for the selected run alone.
    pub fn list_payroll_run_summaries(&self) -> StoreResult<Vec<PayrollRunSummary>> {
        Ok(self.list_payroll_run_summaries_paged(usize::MAX, 0)?.0)
    }

    /// Approved/pending leave-request counts per employee in ONE
    /// grouped query (the company report previously scanned every
    /// request per employee, capped at the first 200 employees).
    pub fn leave_recap_counts(
        &self,
        range: Option<(
            hragents_core::time::BusinessDate,
            hragents_core::time::BusinessDate,
        )>,
    ) -> StoreResult<Vec<(hragents_core::ids::EmployeeId, u32, u32)>> {
        let (sql, bound) = match &range {
            Some((start, end)) => (
                "SELECT employee_id,
                        SUM(CASE WHEN status = 'approved' THEN 1 ELSE 0 END),
                        SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END)
                 FROM leave_requests
                 WHERE start_date <= ?1 AND end_date >= ?2 GROUP BY employee_id",
                Some((end.to_string(), start.to_string())),
            ),
            None => (
                "SELECT employee_id,
                        SUM(CASE WHEN status = 'approved' THEN 1 ELSE 0 END),
                        SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END)
                 FROM leave_requests GROUP BY employee_id",
                None,
            ),
        };
        let mut statement = self.conn.prepare(sql)?;
        let mut counts = Vec::new();
        match &bound {
            Some((end, start)) => {
                let rows = statement.query_map(params![end, start], |row| {
                    Ok((
                        parse_id(&row.get::<_, String>(0)?, "employee")?,
                        row.get::<_, i64>(1)?.max(0) as u32,
                        row.get::<_, i64>(2)?.max(0) as u32,
                    ))
                })?;
                for row in rows {
                    counts.push(row?);
                }
            }
            None => {
                let rows = statement.query_map([], |row| {
                    Ok((
                        parse_id(&row.get::<_, String>(0)?, "employee")?,
                        row.get::<_, i64>(1)?.max(0) as u32,
                        row.get::<_, i64>(2)?.max(0) as u32,
                    ))
                })?;
                for row in rows {
                    counts.push(row?);
                }
            }
        }
        Ok(counts)
    }

    /// Bounded page of run summaries (newest period first) with count.
    pub fn list_payroll_run_summaries_paged(
        &self,
        limit: usize,
        offset: usize,
    ) -> StoreResult<(Vec<PayrollRunSummary>, usize)> {
        let total: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM payroll_runs", [], |row| {
                row.get::<_, i64>(0)
            })?
            .max(0) as usize;
        let mut statement = self.conn.prepare(
            "SELECT id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
                    created_at, computed_at, approved_at, approved_by, supersede_reason,
                    operator_inputs_json, computed_by, baseline_run_id
             FROM payroll_runs ORDER BY period DESC, created_at DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement.query_map(
            params![
                limit.min(i64::MAX as usize) as i64,
                offset.min(i64::MAX as usize) as i64
            ],
            payroll_run_row,
        )?;
        let mut runs = Vec::new();
        for row in rows {
            let header = row?;
            runs.push(PayrollRunSummary {
                id: header.id,
                kind: header.kind,
                period: header.period,
                status: header.status,
                anomalies: header.anomalies,
                totals: header.totals,
                created_at: header.created_at,
                computed_at: header.computed_at,
                approved_at: header.approved_at,
                approved_by: header.approved_by,
                computed_by: header.computed_by,
                supersede_reason: header.supersede_reason,
            });
        }
        Ok((runs, total))
    }

    fn hydrate_run(&self, header: RunHeader) -> StoreResult<PayrollRun> {
        let mut statement = self
            .conn
            .prepare("SELECT line_json FROM payroll_lines WHERE run_id = ?1 ORDER BY position")?;
        let lines = statement
            .query_map(params![header.id.to_string()], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|raw| serde_json::from_str::<PayrollLine>(&raw).map_err(StoreError::from))
            .collect::<StoreResult<Vec<_>>>()?;
        Ok(PayrollRun {
            id: header.id,
            kind: header.kind,
            period: header.period,
            status: header.status,
            lines,
            anomalies: header.anomalies,
            totals: header.totals,
            rate_table_ids: header.rate_table_ids,
            operator_inputs: header.operator_inputs,
            created_at: header.created_at,
            computed_at: header.computed_at,
            approved_at: header.approved_at,
            approved_by: header.approved_by,
            computed_by: header.computed_by,
            baseline_run_id: header.baseline_run_id,
            supersede_reason: header.supersede_reason,
        })
    }

    // ------------------------------------------------------------------
    // Approvals, consent
    // ------------------------------------------------------------------

    pub fn save_approval(&mut self, approval: &ApprovalRequest) -> StoreResult<()> {
        save_approval_on(&self.conn, approval)
    }

    pub fn list_approvals(&self, open_only: bool) -> StoreResult<Vec<ApprovalRequest>> {
        list_approvals_on(&self.conn, open_only)
    }

    pub fn save_consent(&mut self, consent: &ConsentRecord) -> StoreResult<()> {
        save_consent_on(&self.conn, consent)
    }

    /// Latest consent record for one purpose. Purpose matters: recruitment
    /// consent must never be read as consent to AI interview processing.
    pub fn consent_for_purpose(
        &self,
        subject_kind: SubjectType,
        subject_id: &str,
        purpose: ConsentPurpose,
    ) -> StoreResult<Option<ConsentRecord>> {
        self.conn
            .query_row(
                "SELECT id, subject_type, subject_id, purpose, state, source, granted_at,
                        withdrawn_at, expires_on, note
                 FROM consents WHERE subject_type=?1 AND subject_id=?2 AND purpose=?3
                 ORDER BY COALESCE(granted_at, 0) DESC LIMIT 1",
                params![
                    subject_type(subject_kind),
                    subject_id,
                    consent_purpose(purpose)
                ],
                consent_record_from_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn consent_for(
        &self,
        subject_kind: SubjectType,
        subject_id: &str,
    ) -> StoreResult<Option<ConsentRecord>> {
        self.conn
            .query_row(
                "SELECT id, subject_type, subject_id, purpose, state, source, granted_at,
                        withdrawn_at, expires_on, note
                 FROM consents WHERE subject_type=?1 AND subject_id=?2
                 ORDER BY COALESCE(granted_at, 0) DESC LIMIT 1",
                params![subject_type(subject_kind), subject_id],
                consent_record_from_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    // ------------------------------------------------------------------
    // Growth
    // ------------------------------------------------------------------

    pub fn save_review_cycle(&mut self, cycle: &ReviewCycle) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO growth_cycles (id, name, status, starts_on, ends_on, created_at)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, status=excluded.status,
                starts_on=excluded.starts_on, ends_on=excluded.ends_on",
            params![
                cycle.id.to_string(),
                cycle.name,
                cycle_status(cycle.status),
                cycle.starts_on.to_string(),
                cycle.ends_on.to_string(),
                cycle.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn list_review_cycles(&self) -> StoreResult<Vec<ReviewCycle>> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, status, starts_on, ends_on, created_at
             FROM growth_cycles ORDER BY starts_on DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ReviewCycle {
                id: parse_id(&row.get::<_, String>(0)?, "review_cycle")?,
                name: row.get(1)?,
                status: parse_cycle_status(&row.get::<_, String>(2)?)?,
                starts_on: parse_date(&row.get::<_, String>(3)?)?,
                ends_on: parse_date(&row.get::<_, String>(4)?)?,
                created_at: instant(row.get(5)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_review_assignment(&mut self, assignment: &ReviewAssignment) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO growth_assignments
             (id, cycle_id, employee_id, reviewer_name, reviewer_email, status, form_json,
              response_json, created_at, sent_at, submitted_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET reviewer_name=excluded.reviewer_name,
                reviewer_email=excluded.reviewer_email, status=excluded.status,
                form_json=excluded.form_json, response_json=excluded.response_json,
                sent_at=excluded.sent_at, submitted_at=excluded.submitted_at",
            params![
                assignment.id.to_string(),
                assignment.cycle_id.to_string(),
                assignment.employee_id.to_string(),
                assignment.reviewer_name,
                assignment.reviewer_email,
                assignment_status(assignment.status),
                serde_json::to_string(&assignment.form)?,
                assignment
                    .response
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                assignment.created_at.millis(),
                assignment.sent_at.map(|instant| instant.millis()),
                assignment.submitted_at.map(|instant| instant.millis()),
            ],
        )?;
        Ok(())
    }

    pub fn list_review_assignments(
        &self,
        cycle_id: Option<ReviewCycleId>,
    ) -> StoreResult<Vec<ReviewAssignment>> {
        let mut assignments = Vec::new();
        let mut push = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ReviewAssignment> {
            Ok(ReviewAssignment {
                id: parse_id(&row.get::<_, String>(0)?, "review_assignment")?,
                cycle_id: parse_id(&row.get::<_, String>(1)?, "review_cycle")?,
                employee_id: parse_id(&row.get::<_, String>(2)?, "employee")?,
                reviewer_name: row.get(3)?,
                reviewer_email: row.get(4)?,
                status: parse_assignment_status(&row.get::<_, String>(5)?)?,
                form: serde_json::from_str(&row.get::<_, String>(6)?).map_err(json_err)?,
                response: row
                    .get::<_, Option<String>>(7)?
                    .map(|raw| {
                        serde_json::from_str::<std::collections::BTreeMap<String, ReviewAnswer>>(
                            &raw,
                        )
                    })
                    .transpose()
                    .map_err(json_err)?,
                created_at: instant(row.get(8)?)?,
                sent_at: row.get::<_, Option<i64>>(9)?.map(instant).transpose()?,
                submitted_at: row.get::<_, Option<i64>>(10)?.map(instant).transpose()?,
            })
        };
        match cycle_id {
            Some(cycle_id) => {
                let mut statement = self.conn.prepare(
                    "SELECT id, cycle_id, employee_id, reviewer_name, reviewer_email, status,
                            form_json, response_json, created_at, sent_at, submitted_at
                     FROM growth_assignments WHERE cycle_id = ?1 ORDER BY created_at",
                )?;
                for row in statement.query_map(params![cycle_id.to_string()], &mut push)? {
                    assignments.push(row?);
                }
            }
            None => {
                let mut statement = self.conn.prepare(
                    "SELECT id, cycle_id, employee_id, reviewer_name, reviewer_email, status,
                            form_json, response_json, created_at, sent_at, submitted_at
                     FROM growth_assignments ORDER BY created_at",
                )?;
                for row in statement.query_map([], &mut push)? {
                    assignments.push(row?);
                }
            }
        }
        Ok(assignments)
    }

    pub fn save_goal(&mut self, goal: &Goal) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO goals (id, employee_id, title, status, due_on, progress_bp, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET title=excluded.title, status=excluded.status,
                due_on=excluded.due_on, progress_bp=excluded.progress_bp",
            params![
                goal.id.to_string(),
                goal.employee_id.to_string(),
                goal.title,
                goal_status(goal.status),
                goal.due_on.map(|date| date.to_string()),
                goal.progress_bp,
                goal.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn list_goals(&self, employee_id: Option<EmployeeId>) -> StoreResult<Vec<Goal>> {
        let mut goals = Vec::new();
        let mut push = |row: &rusqlite::Row<'_>| -> rusqlite::Result<Goal> {
            Ok(Goal {
                id: parse_id(&row.get::<_, String>(0)?, "goal")?,
                employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                title: row.get(2)?,
                status: parse_goal_status(&row.get::<_, String>(3)?)?,
                due_on: row
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                progress_bp: row.get(5)?,
                created_at: instant(row.get(6)?)?,
            })
        };
        match employee_id {
            Some(employee_id) => {
                let mut statement = self.conn.prepare(
                    "SELECT id, employee_id, title, status, due_on, progress_bp, created_at
                     FROM goals WHERE employee_id = ?1 ORDER BY created_at DESC",
                )?;
                for row in statement.query_map(params![employee_id.to_string()], &mut push)? {
                    goals.push(row?);
                }
            }
            None => {
                let mut statement = self.conn.prepare(
                    "SELECT id, employee_id, title, status, due_on, progress_bp, created_at
                     FROM goals ORDER BY created_at DESC",
                )?;
                for row in statement.query_map([], &mut push)? {
                    goals.push(row?);
                }
            }
        }
        Ok(goals)
    }

    // ------------------------------------------------------------------
    // Offboarding
    // ------------------------------------------------------------------

    pub fn save_offboarding_plan(&mut self, plan: &OffboardingPlan) -> StoreResult<()> {
        save_offboarding_plan_on(&self.conn, plan)
    }

    pub fn offboarding_plan_for(
        &self,
        employee_id: EmployeeId,
    ) -> StoreResult<Option<OffboardingPlan>> {
        let plan = self
            .conn
            .query_row(
                "SELECT id, employee_id, status, last_day, final_pay_run_id, created_at, completed_at
                 FROM offboarding_plans WHERE employee_id = ?1 ORDER BY created_at DESC LIMIT 1",
                params![employee_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, employee_id, status, last_day, final_pay_run_id, created_at, completed_at)) =
            plan
        else {
            return Ok(None);
        };
        let mut statement = self.conn.prepare(
            "SELECT step_key, title, owner, status, completed_at, notes
             FROM offboarding_steps WHERE plan_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut steps = Vec::new();
        for row in rows {
            let row = row?;
            steps.push(OffboardingStep {
                key: row.0,
                title: row.1,
                owner: row.2,
                required: true,
                status: parse_offboarding_step_status(&row.3)?,
                completed_at: row.4.map(instant).transpose()?,
                completed_by: None,
                notes: row.5,
            });
        }
        Ok(Some(OffboardingPlan {
            id: parse_id(&id, "offboarding_plan")?,
            employee_id: parse_id(&employee_id, "employee")?,
            last_day: parse_date(&last_day)?,
            status: parse_offboarding_status(&status)?,
            steps,
            final_pay_run_id: final_pay_run_id
                .as_deref()
                .map(|raw| parse_id::<PayrollRunId>(raw, "payroll_run"))
                .transpose()?,
            created_at: instant(created_at)?,
            completed_at: completed_at.map(instant).transpose()?,
        }))
    }

    // ------------------------------------------------------------------
    // Document requests
    // ------------------------------------------------------------------

    pub fn save_document_request(&mut self, request: &DocumentRequest) -> StoreResult<()> {
        save_document_request_on(&self.conn, request)
    }

    pub fn list_document_requests(
        &self,
        employee_id: Option<EmployeeId>,
    ) -> StoreResult<Vec<DocumentRequest>> {
        let mut requests = Vec::new();
        let mut push = |row: &rusqlite::Row<'_>| -> rusqlite::Result<DocumentRequest> {
            Ok(DocumentRequest {
                id: parse_id(&row.get::<_, String>(0)?, "document_request")?,
                employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                document_type: row.get(2)?,
                status: parse_document_request_status(&row.get::<_, String>(3)?)?,
                requested_at: instant(row.get(4)?)?,
                due_on: row
                    .get::<_, Option<String>>(5)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                document_id: row
                    .get::<_, Option<String>>(6)?
                    .as_deref()
                    .map(|raw| parse_id::<DocumentId>(raw, "document"))
                    .transpose()?,
                note: row.get(7)?,
            })
        };
        match employee_id {
            Some(employee_id) => {
                let mut statement = self.conn.prepare(
                    "SELECT id, employee_id, document_type, status, requested_at, due_on, document_id, note
                     FROM document_requests WHERE employee_id = ?1 ORDER BY requested_at DESC",
                )?;
                for row in statement.query_map(params![employee_id.to_string()], &mut push)? {
                    requests.push(row?);
                }
            }
            None => {
                let mut statement = self.conn.prepare(
                    "SELECT id, employee_id, document_type, status, requested_at, due_on, document_id, note
                     FROM document_requests ORDER BY requested_at DESC",
                )?;
                for row in statement.query_map([], &mut push)? {
                    requests.push(row?);
                }
            }
        }
        Ok(requests)
    }

    // ------------------------------------------------------------------
    // Hiring communications: scheduling, offers, messages, feedback
    // ------------------------------------------------------------------

    pub fn save_schedule_proposal(
        &mut self,
        proposal: &hragents_core::hiring_comms::ScheduleProposal,
    ) -> StoreResult<()> {
        use hragents_core::hiring_comms::ProposalStatus;
        let status = match proposal.status {
            ProposalStatus::Proposed => "proposed",
            ProposalStatus::Confirmed => "confirmed",
            ProposalStatus::Declined => "declined",
            ProposalStatus::Expired => "expired",
        };
        self.conn.execute(
            "INSERT INTO schedule_proposals
             (id, application_id, slots_json, status, created_at, confirmed_index, decided_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET slots_json=excluded.slots_json,
                status=excluded.status, confirmed_index=excluded.confirmed_index,
                decided_at=excluded.decided_at",
            params![
                proposal.id.to_string(),
                proposal.application_id.to_string(),
                serde_json::to_string(&proposal.slots)?,
                status,
                proposal.created_at.millis(),
                proposal.confirmed_index.map(|index| index as i64),
                proposal.decided_at.map(|instant| instant.millis()),
            ],
        )?;
        Ok(())
    }

    pub fn list_schedule_proposals(
        &self,
        application_id: Option<ApplicationId>,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::ScheduleProposal>> {
        use hragents_core::hiring_comms::{InterviewSlot, ProposalStatus, ScheduleProposal};
        let mut proposals = Vec::new();
        let mut push = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ScheduleProposal> {
            let status = match row.get::<_, String>(3)?.as_str() {
                "confirmed" => ProposalStatus::Confirmed,
                "declined" => ProposalStatus::Declined,
                "expired" => ProposalStatus::Expired,
                _ => ProposalStatus::Proposed,
            };
            Ok(ScheduleProposal {
                id: parse_id(&row.get::<_, String>(0)?, "schedule")?,
                application_id: parse_id(&row.get::<_, String>(1)?, "application")?,
                slots: serde_json::from_str::<Vec<InterviewSlot>>(&row.get::<_, String>(2)?)
                    .map_err(json_err)?,
                status,
                confirmed_index: row
                    .get::<_, Option<i64>>(5)?
                    .and_then(|index| usize::try_from(index).ok()),
                created_at: instant(row.get(4)?)?,
                decided_at: row.get::<_, Option<i64>>(6)?.map(instant).transpose()?,
            })
        };
        match application_id {
            Some(application_id) => {
                let mut statement = self.conn.prepare(
                    "SELECT id, application_id, slots_json, status, created_at,
                            confirmed_index, decided_at
                     FROM schedule_proposals WHERE application_id = ?1 ORDER BY created_at DESC",
                )?;
                for row in statement.query_map(params![application_id.to_string()], &mut push)? {
                    proposals.push(row?);
                }
            }
            None => {
                let mut statement = self.conn.prepare(
                    "SELECT id, application_id, slots_json, status, created_at,
                            confirmed_index, decided_at
                     FROM schedule_proposals ORDER BY created_at DESC",
                )?;
                for row in statement.query_map([], &mut push)? {
                    proposals.push(row?);
                }
            }
        }
        Ok(proposals)
    }

    pub fn save_interview_session(
        &mut self,
        session: &hragents_core::interview::InterviewSession,
    ) -> StoreResult<()> {
        save_interview_session_on(&self.conn, session)
    }

    pub fn interview_session(
        &self,
        id: hragents_core::ids::InterviewSessionId,
    ) -> StoreResult<Option<hragents_core::interview::InterviewSession>> {
        interview_session_on(&self.conn, id)
    }

    pub fn list_interview_sessions(
        &self,
        application_id: ApplicationId,
    ) -> StoreResult<Vec<hragents_core::interview::InterviewSession>> {
        list_interview_sessions_on(&self.conn, application_id)
    }

    pub fn save_interview_scorecard(
        &mut self,
        scorecard: &hragents_core::interview::InterviewScorecard,
    ) -> StoreResult<()> {
        save_interview_scorecard_on(&self.conn, scorecard)
    }

    pub fn list_interview_scorecards(
        &self,
        session_id: hragents_core::ids::InterviewSessionId,
    ) -> StoreResult<Vec<hragents_core::interview::InterviewScorecard>> {
        list_interview_scorecards_on(&self.conn, session_id)
    }

    pub fn save_offer(&mut self, offer: &hragents_core::hiring_comms::Offer) -> StoreResult<()> {
        save_offer_on(&self.conn, offer)
    }

    pub fn list_offers(
        &self,
        application_id: Option<ApplicationId>,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::Offer>> {
        match application_id {
            Some(application_id) => self.query_offers(
                "WHERE application_id = ?1",
                vec![rusqlite::types::Value::Text(application_id.to_string())],
            ),
            None => self.query_offers("", Vec::new()),
        }
    }

    /// Sent offers past their expiry (the reminders/sweep population),
    /// oldest expiry first — a targeted query instead of loading every
    /// offer ever written.
    pub fn sent_expired_offers(
        &self,
        before: BusinessDate,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::Offer>> {
        self.query_offers(
            "WHERE status = 'sent' AND expires_on IS NOT NULL AND expires_on < ?1",
            vec![rusqlite::types::Value::Text(before.to_string())],
        )
    }

    fn query_offers(
        &self,
        where_clause: &str,
        values: Vec<rusqlite::types::Value>,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::Offer>> {
        use hragents_core::hiring_comms::{Offer, OfferStatus};
        let sql = format!(
            "SELECT id, application_id, status, salary_sen, start_date, expires_on,
                    created_at, decided_at, position_title, note, letter_document_id,
                    signature_name, signature_hash, signed_at, created_by
             FROM offers {where_clause} ORDER BY created_at DESC"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), |row| {
            let status = match row.get::<_, String>(2)?.as_str() {
                "approved" => OfferStatus::Approved,
                "sent" => OfferStatus::Sent,
                "accepted" => OfferStatus::Accepted,
                "declined" => OfferStatus::Declined,
                "expired" => OfferStatus::Expired,
                _ => OfferStatus::Draft,
            };
            Ok(Offer {
                id: parse_id(&row.get::<_, String>(0)?, "offer")?,
                application_id: parse_id(&row.get::<_, String>(1)?, "application")?,
                position_title: row.get::<_, String>(8)?,
                salary_sen: row.get::<_, Option<i64>>(3)?.map(Money::from_sen),
                start_date: row
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                expires_on: row
                    .get::<_, Option<String>>(5)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                status,
                note: row.get::<_, Option<String>>(9)?,
                letter_document_id: row
                    .get::<_, Option<String>>(10)?
                    .as_deref()
                    .map(|id| parse_id(id, "document"))
                    .transpose()?,
                signature_name: row.get(11)?,
                signature_hash: row.get(12)?,
                signed_at: row.get::<_, Option<i64>>(13)?.map(instant).transpose()?,
                created_by: optional_id::<OperatorId>(
                    row.get::<_, Option<String>>(14)?.as_deref(),
                    "operator",
                )?,
                created_at: instant(row.get(6)?)?,
                decided_at: row.get::<_, Option<i64>>(7)?.map(instant).transpose()?,
            })
        })?;
        let mut offers = Vec::new();
        for row in rows {
            offers.push(row?);
        }
        Ok(offers)
    }

    pub fn save_message_template(
        &mut self,
        template: &hragents_core::hiring_comms::MessageTemplate,
    ) -> StoreResult<()> {
        save_message_template_on(&self.conn, template)
    }

    pub fn list_message_templates(
        &self,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::MessageTemplate>> {
        list_message_templates_on(&self.conn)
    }

    pub fn delete_message_template(
        &mut self,
        id: hragents_core::ids::MessageTemplateId,
    ) -> StoreResult<bool> {
        delete_message_template_on(&self.conn, id)
    }

    pub fn save_message(
        &mut self,
        message: &hragents_core::hiring_comms::CandidateMessage,
    ) -> StoreResult<()> {
        use hragents_core::hiring_comms::{
            MessageChannel, MessageDirection, MessageKind, MessageStatus,
        };
        let channel = match message.channel {
            MessageChannel::Email => "email",
            MessageChannel::Whatsapp => "whatsapp",
            MessageChannel::Phone => "phone",
            MessageChannel::Note => "note",
        };
        let direction = match message.direction {
            MessageDirection::Outbound => "outbound",
            MessageDirection::Inbound => "inbound",
        };
        let status = match message.status {
            MessageStatus::Draft => "draft",
            MessageStatus::Queued => "queued",
            MessageStatus::Sent => "sent",
            MessageStatus::Cancelled => "cancelled",
        };
        let kind = match message.kind {
            MessageKind::Rejection => "rejection",
            MessageKind::Offer => "offer",
            MessageKind::Interview => "interview",
            MessageKind::Update => "update",
        };
        self.conn.execute(
            "INSERT INTO candidate_communications
             (id, candidate_id, application_id, channel, direction, subject, body, status, created_at,
              kind, sent_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET channel=excluded.channel, subject=excluded.subject,
                body=excluded.body, status=excluded.status, kind=excluded.kind,
                sent_at=excluded.sent_at",
            params![
                message.id.to_string(),
                message.candidate_id.to_string(),
                message.application_id.map(|id| id.to_string()),
                channel,
                direction,
                message.subject,
                message.body,
                status,
                message.created_at.millis(),
                kind,
                message.sent_at.map(|instant| instant.millis()),
            ],
        )?;
        Ok(())
    }

    pub fn list_messages(
        &self,
        application_id: Option<ApplicationId>,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::CandidateMessage>> {
        match application_id {
            Some(application_id) => self.query_messages(
                "WHERE application_id = ?1",
                vec![rusqlite::types::Value::Text(application_id.to_string())],
                "ORDER BY created_at",
            ),
            None => self.query_messages("", Vec::new(), "ORDER BY created_at DESC LIMIT 200"),
        }
    }

    /// Queued outbound messages awaiting manual send, oldest first. This
    /// is a targeted query, NOT a filter over the newest 200 messages:
    /// at scale, queued messages older than the newest 200 would
    /// otherwise silently vanish from the outbox.
    pub fn outbox_messages(
        &self,
        limit: usize,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::CandidateMessage>> {
        let limit = sql_limit(limit.min(10_000));
        self.query_messages(
            "WHERE status = 'queued' AND direction = 'outbound'",
            Vec::new(),
            &format!("ORDER BY created_at ASC LIMIT {limit}"),
        )
    }

    fn query_messages(
        &self,
        where_clause: &str,
        values: Vec<rusqlite::types::Value>,
        order_limit: &str,
    ) -> StoreResult<Vec<hragents_core::hiring_comms::CandidateMessage>> {
        use hragents_core::hiring_comms::{
            CandidateMessage, MessageChannel, MessageDirection, MessageKind, MessageStatus,
        };
        let sql = format!(
            "SELECT id, candidate_id, application_id, channel, direction, subject, body,
                    status, created_at, kind, sent_at
             FROM candidate_communications {where_clause} {order_limit}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), |row| {
            let channel = match row.get::<_, String>(3)?.as_str() {
                "whatsapp" => MessageChannel::Whatsapp,
                "phone" => MessageChannel::Phone,
                "note" => MessageChannel::Note,
                _ => MessageChannel::Email,
            };
            let direction = match row.get::<_, String>(4)?.as_str() {
                "inbound" => MessageDirection::Inbound,
                _ => MessageDirection::Outbound,
            };
            let status = match row.get::<_, String>(7)?.as_str() {
                "queued" => MessageStatus::Queued,
                "sent" => MessageStatus::Sent,
                "cancelled" => MessageStatus::Cancelled,
                _ => MessageStatus::Draft,
            };
            Ok(CandidateMessage {
                id: parse_id(&row.get::<_, String>(0)?, "message")?,
                candidate_id: parse_id(&row.get::<_, String>(1)?, "candidate")?,
                application_id: row
                    .get::<_, Option<String>>(2)?
                    .as_deref()
                    .map(|raw| parse_id::<ApplicationId>(raw, "application"))
                    .transpose()?,
                kind: match row.get::<_, String>(9)?.as_str() {
                    "rejection" => MessageKind::Rejection,
                    "offer" => MessageKind::Offer,
                    "interview" => MessageKind::Interview,
                    _ => MessageKind::Update,
                },
                channel,
                subject: row.get(5)?,
                body: row.get(6)?,
                status,
                direction,
                created_at: instant(row.get(8)?)?,
                sent_at: row.get::<_, Option<i64>>(10)?.map(instant).transpose()?,
            })
        })?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row?);
        }
        Ok(messages)
    }

    pub fn save_feedback(
        &mut self,
        report: &hragents_core::hiring_comms::FeedbackReport,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO feedback_reports (id, application_id, body, created_at)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            params![
                report.id.to_string(),
                report.application_id.to_string(),
                serde_json::to_string(report)?,
                report.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn feedback_for(
        &self,
        application_id: ApplicationId,
    ) -> StoreResult<Option<hragents_core::hiring_comms::FeedbackReport>> {
        use hragents_core::hiring_comms::FeedbackReport;
        let row = self
            .conn
            .query_row(
                "SELECT id, application_id, body, created_at
                 FROM feedback_reports WHERE application_id = ?1 ORDER BY created_at DESC LIMIT 1",
                params![application_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, application_id, body, created_at)) = row else {
            return Ok(None);
        };
        let mut report: FeedbackReport = serde_json::from_str(&body).map_err(json_err)?;
        // Backfill identity columns for rows written before they existed.
        if report.id.to_string() != id {
            report.id = parse_id(&id, "feedback")?;
        }
        if report.application_id.to_string() != application_id {
            report.application_id = parse_id(&application_id, "application")?;
        }
        if report.created_at.millis() != created_at {
            report.created_at = instant(created_at)?;
        }
        Ok(Some(report))
    }

    // ------------------------------------------------------------------
    // Compliance: retention, erasure, breach
    // ------------------------------------------------------------------

    pub fn save_retention_policy(
        &mut self,
        policy: &hragents_core::compliance::RetentionPolicy,
    ) -> StoreResult<()> {
        save_retention_policy_on(&self.conn, policy)
    }

    pub fn save_employee_archive(&mut self, archive: &EmployeeArchiveRecord) -> StoreResult<()> {
        save_employee_archive_on(&self.conn, archive)
    }

    pub fn list_employee_archives(
        &self,
        employee_id: &str,
    ) -> StoreResult<Vec<EmployeeArchiveRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, archive_name, archive_sha256, format_version, created_at, operator_id
               FROM employee_archives WHERE employee_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map(params![employee_id], |row| {
            let operator_id = row.get::<_, String>(6)?;
            let operator_id = operator_id.parse::<OperatorId>().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(StoreError::Corrupt(error.to_string())),
                )
            })?;
            Ok(EmployeeArchiveRecord {
                id: row.get(0)?,
                employee_id: row.get(1)?,
                archive_name: row.get(2)?,
                archive_sha256: row.get(3)?,
                format_version: row.get(4)?,
                created_at: instant(row.get(5)?)?,
                operator_id,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_retention_policies(
        &self,
    ) -> StoreResult<Vec<hragents_core::compliance::RetentionPolicy>> {
        use hragents_core::compliance::{RetentionAction, RetentionPolicy};
        let mut statement = self.conn.prepare(
            "SELECT id, record_type, retention_months, action, legal_basis, active
             FROM retention_policies ORDER BY record_type",
        )?;
        let rows = statement.query_map([], |row| {
            let action = match row.get::<_, String>(3)?.as_str() {
                "anonymize" => RetentionAction::Anonymize,
                "archive" => RetentionAction::Archive,
                _ => RetentionAction::Purge,
            };
            Ok(RetentionPolicy {
                id: row.get(0)?,
                record_type: row.get(1)?,
                retention_months: row.get(2)?,
                action,
                legal_basis: row.get(4)?,
                active: row.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_retention_hold(
        &mut self,
        hold: &hragents_core::compliance::RetentionHold,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO retention_holds (id, subject_type, subject_id, reason, until, created_by, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET reason=excluded.reason, until=excluded.until",
            params![
                hold.id,
                subject_type(hold.subject_type),
                hold.subject_id,
                hold.reason,
                hold.until.map(|date| date.to_string()),
                hold.created_by.to_string(),
                hold.created_at.millis(),
            ],
        )?;
        Ok(())
    }

    pub fn list_retention_holds(
        &self,
    ) -> StoreResult<Vec<hragents_core::compliance::RetentionHold>> {
        let mut statement = self.conn.prepare(
            "SELECT id, subject_type, subject_id, reason, until, created_by, created_at
             FROM retention_holds ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(hragents_core::compliance::RetentionHold {
                id: row.get(0)?,
                subject_type: parse_subject_type(&row.get::<_, String>(1)?)?,
                subject_id: row.get(2)?,
                reason: row.get(3)?,
                until: row
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                created_by: parse_id(&row.get::<_, String>(5)?, "operator")?,
                created_at: instant(row.get(6)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_retention_hold(&mut self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM retention_holds WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn save_erasure_request(
        &mut self,
        request: &hragents_core::compliance::ErasureRequest,
    ) -> StoreResult<()> {
        save_erasure_request_on(&self.conn, request)
    }

    pub fn list_erasure_requests(
        &self,
    ) -> StoreResult<Vec<hragents_core::compliance::ErasureRequest>> {
        use hragents_core::compliance::{ErasureRequest, ErasureStatus};
        let mut statement = self.conn.prepare(
            "SELECT id, subject_type, subject_id, reason, status, requested_at,
                    decided_by, decided_at, executed_by, executed_at, retained_json,
                    requested_by
             FROM erasure_requests ORDER BY requested_at DESC",
        )?;
        let rows = statement.query_map([], |row| {
            let status = match row.get::<_, String>(4)?.as_str() {
                "approved" => ErasureStatus::Approved,
                "rejected" => ErasureStatus::Rejected,
                "completed" => ErasureStatus::Completed,
                "cancelled" => ErasureStatus::Cancelled,
                _ => ErasureStatus::Pending,
            };
            Ok(ErasureRequest {
                id: parse_id(&row.get::<_, String>(0)?, "erasure_request")?,
                subject_type: parse_subject_type(&row.get::<_, String>(1)?)?,
                subject_id: row.get(2)?,
                reason: row.get(3)?,
                status,
                requested_at: instant(row.get(5)?)?,
                decided_by: row
                    .get::<_, Option<String>>(6)?
                    .as_deref()
                    .map(|raw| parse_id::<OperatorId>(raw, "operator"))
                    .transpose()?,
                decided_at: row.get::<_, Option<i64>>(7)?.map(instant).transpose()?,
                executed_by: row
                    .get::<_, Option<String>>(8)?
                    .as_deref()
                    .map(|raw| parse_id::<OperatorId>(raw, "operator"))
                    .transpose()?,
                executed_at: row.get::<_, Option<i64>>(9)?.map(instant).transpose()?,
                retained: serde_json::from_str(&row.get::<_, String>(10)?).map_err(json_err)?,
                requested_by: row
                    .get::<_, Option<String>>(11)?
                    .as_deref()
                    .map(|raw| parse_id::<OperatorId>(raw, "operator"))
                    .transpose()?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Execute an approved erasure: delete/purge the subject's personal data.
    /// Audit rows and payroll records survive by design. Returns the plan of
    /// what was purged vs retained.
    pub fn execute_erasure(
        &mut self,
        request: &mut hragents_core::compliance::ErasureRequest,
        executed_by: OperatorId,
        hold: Option<&hragents_core::compliance::RetentionHold>,
    ) -> StoreResult<hragents_core::compliance::ErasurePlan> {
        self.transact(|tx| tx.execute_erasure(request, executed_by, hold))
    }

    pub fn save_breach(
        &mut self,
        incident: &hragents_core::compliance::BreachIncident,
    ) -> StoreResult<()> {
        use hragents_core::compliance::{BreachSeverity, BreachStatus};
        let severity = match incident.severity {
            BreachSeverity::Low => "low",
            BreachSeverity::Medium => "medium",
            BreachSeverity::High => "high",
            BreachSeverity::Critical => "critical",
        };
        let status = match incident.status {
            BreachStatus::Open => "open",
            BreachStatus::Contained => "contained",
            BreachStatus::Notified => "notified",
            BreachStatus::Closed => "closed",
        };
        self.conn.execute(
            "INSERT INTO breach_incidents
             (id, title, description, severity, status, discovered_at,
              contained_at, notified_at, steps_json, owner)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(id) DO UPDATE SET status=excluded.status,
                contained_at=excluded.contained_at, notified_at=excluded.notified_at,
                steps_json=excluded.steps_json",
            params![
                incident.id,
                incident.title,
                incident.description,
                severity,
                status,
                incident.discovered_at.millis(),
                incident.contained_at.map(|instant| instant.millis()),
                incident.notified_at.map(|instant| instant.millis()),
                serde_json::to_string(&incident.steps)?,
                incident.owner.to_string(),
            ],
        )?;
        Ok(())
    }

    pub fn list_breaches(&self) -> StoreResult<Vec<hragents_core::compliance::BreachIncident>> {
        use hragents_core::compliance::{BreachIncident, BreachSeverity, BreachStatus};
        let mut statement = self.conn.prepare(
            "SELECT id, title, description, severity, status, discovered_at,
                    contained_at, notified_at, steps_json, owner
             FROM breach_incidents ORDER BY discovered_at DESC",
        )?;
        let rows = statement.query_map([], |row| {
            let severity = match row.get::<_, String>(3)?.as_str() {
                "medium" => BreachSeverity::Medium,
                "high" => BreachSeverity::High,
                "critical" => BreachSeverity::Critical,
                _ => BreachSeverity::Low,
            };
            let status = match row.get::<_, String>(4)?.as_str() {
                "contained" => BreachStatus::Contained,
                "notified" => BreachStatus::Notified,
                "closed" => BreachStatus::Closed,
                _ => BreachStatus::Open,
            };
            Ok(BreachIncident {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get(2)?,
                severity,
                status,
                discovered_at: instant(row.get(5)?)?,
                contained_at: row.get::<_, Option<i64>>(6)?.map(instant).transpose()?,
                notified_at: row.get::<_, Option<i64>>(7)?.map(instant).transpose()?,
                steps: serde_json::from_str(&row.get::<_, String>(8)?).map_err(json_err)?,
                owner: parse_id(&row.get::<_, String>(9)?, "operator")?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_contracts(&self) -> StoreResult<Vec<Contract>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, kind, start_date, end_date, status, document_id, created_at
             FROM contracts ORDER BY end_date IS NULL, end_date",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Contract {
                id: parse_id(&row.get::<_, String>(0)?, "contract")?,
                employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                kind: parse_contract_kind(&row.get::<_, String>(2)?)?,
                start_date: parse_date(&row.get::<_, String>(3)?)?,
                end_date: row
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                status: parse_contract_status(&row.get::<_, String>(5)?)?,
                document_id: row
                    .get::<_, Option<String>>(6)?
                    .as_deref()
                    .map(|raw| parse_id::<DocumentId>(raw, "document"))
                    .transpose()?,
                created_at: instant(row.get(7)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// One employee's contracts (employee index), for archive/detail views
    /// that must not load every contract ever written.
    pub fn contracts_for_employee(&self, employee_id: EmployeeId) -> StoreResult<Vec<Contract>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, kind, start_date, end_date, status, document_id, created_at
             FROM contracts WHERE employee_id = ?1 ORDER BY end_date IS NULL, end_date",
        )?;
        let rows = statement.query_map(params![employee_id.to_string()], |row| {
            Ok(Contract {
                id: parse_id(&row.get::<_, String>(0)?, "contract")?,
                employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                kind: parse_contract_kind(&row.get::<_, String>(2)?)?,
                start_date: parse_date(&row.get::<_, String>(3)?)?,
                end_date: row
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                status: parse_contract_status(&row.get::<_, String>(5)?)?,
                document_id: row
                    .get::<_, Option<String>>(6)?
                    .as_deref()
                    .map(|raw| parse_id::<DocumentId>(raw, "document"))
                    .transpose()?,
                created_at: instant(row.get(7)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Contracts ending inside `[from, to]` (the reminders population),
    /// instead of every contract ever written.
    pub fn contracts_expiring_between(
        &self,
        from: BusinessDate,
        to: BusinessDate,
    ) -> StoreResult<Vec<Contract>> {
        let mut statement = self.conn.prepare(
            "SELECT id, employee_id, kind, start_date, end_date, status, document_id, created_at
             FROM contracts
             WHERE end_date IS NOT NULL AND end_date >= ?1 AND end_date <= ?2
             ORDER BY end_date",
        )?;
        let rows = statement.query_map(params![from.to_string(), to.to_string()], |row| {
            Ok(Contract {
                id: parse_id(&row.get::<_, String>(0)?, "contract")?,
                employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                kind: parse_contract_kind(&row.get::<_, String>(2)?)?,
                start_date: parse_date(&row.get::<_, String>(3)?)?,
                end_date: row
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .map(parse_date)
                    .transpose()?,
                status: parse_contract_status(&row.get::<_, String>(5)?)?,
                document_id: row
                    .get::<_, Option<String>>(6)?
                    .as_deref()
                    .map(|raw| parse_id::<DocumentId>(raw, "document"))
                    .transpose()?,
                created_at: instant(row.get(7)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Documents with an expiry on or before `limit` (pending or verified).
    /// Used by the retention sweep and expiry reminders.
    pub fn expiring_documents(&self, limit: BusinessDate) -> StoreResult<Vec<(Document, String)>> {
        let mut statement = self.conn.prepare(
            "SELECT id, owner_type, owner_id, filename, mime_type, sha256, size_bytes, status,
                    expires_on, uploaded_at, verified_at, verified_by, rejection_reason, tags_json
             FROM documents
             WHERE expires_on IS NOT NULL AND expires_on >= ?1 AND expires_on <= ?2
               AND replaced_by_document_id IS NULL
             ORDER BY expires_on",
        )?;
        let rows = statement.query_map(
            params![BusinessDate::today().to_string(), limit.to_string()],
            |row| {
                Ok((
                    Document {
                        id: parse_id(&row.get::<_, String>(0)?, "document")?,
                        owner_type: parse_owner_type(&row.get::<_, String>(1)?)?,
                        owner_id: row.get(2)?,
                        filename: row.get(3)?,
                        mime_type: row.get(4)?,
                        sha256: row.get(5)?,
                        size_bytes: row.get(6)?,
                        status: parse_document_status(&row.get::<_, String>(7)?)?,
                        expires_on: row
                            .get::<_, Option<String>>(8)?
                            .as_deref()
                            .map(parse_date)
                            .transpose()?,
                        uploaded_at: instant(row.get(9)?)?,
                        verified_at: row.get::<_, Option<i64>>(10)?.map(instant).transpose()?,
                        verified_by: row.get(11)?,
                        rejection_reason: row.get(12)?,
                        tags: serde_json::from_str(&row.get::<_, String>(13)?).map_err(json_err)?,
                    },
                    row.get::<_, String>(2)?,
                ))
            },
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // ------------------------------------------------------------------
    // Attendance: shifts and daily check-ins
    // ------------------------------------------------------------------

    pub fn save_shift(&mut self, shift: &hragents_core::attendance::Shift) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO attendance_shifts (id, name, start_minute, end_minute, grace_minutes, workdays_mask, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, start_minute=excluded.start_minute,
                end_minute=excluded.end_minute, grace_minutes=excluded.grace_minutes,
                workdays_mask=excluded.workdays_mask",
            params![
                shift.id.to_string(),
                shift.name,
                shift.start_minute,
                shift.end_minute,
                shift.grace_minutes,
                i64::from(shift.workdays_mask),
                shift.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn list_shifts(&self) -> StoreResult<Vec<hragents_core::attendance::Shift>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, start_minute, end_minute, grace_minutes, workdays_mask, created_at
             FROM attendance_shifts ORDER BY name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(hragents_core::attendance::Shift {
                id: parse_id(&row.get::<_, String>(0)?, "shift")?,
                name: row.get(1)?,
                start_minute: row.get(2)?,
                end_minute: row.get(3)?,
                grace_minutes: row.get(4)?,
                workdays_mask: row.get::<_, i64>(5)? as u8,
                created_at: instant(row.get(6)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_checkin(
        &mut self,
        checkin: &hragents_core::attendance::Checkin,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO attendance_checkins (id, employee_id, date, in_minute, out_minute, source, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(employee_id, date) DO UPDATE SET in_minute=excluded.in_minute,
                out_minute=excluded.out_minute, source=excluded.source, note=excluded.note",
            params![
                checkin.id.to_string(),
                checkin.employee_id.to_string(),
                checkin.date.to_string(),
                checkin.in_minute,
                checkin.out_minute,
                match checkin.source {
                    hragents_core::attendance::CheckinSource::Manual => "manual",
                    hragents_core::attendance::CheckinSource::Import => "import",
                    hragents_core::attendance::CheckinSource::Portal => "portal",
                },
                checkin.note,
                checkin.created_at.millis()
            ],
        )?;
        Ok(())
    }

    pub fn list_checkins(
        &self,
        employee_id: &EmployeeId,
        start: BusinessDate,
        end: BusinessDate,
    ) -> StoreResult<Vec<hragents_core::attendance::Checkin>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, employee_id, date, in_minute, out_minute, source, note, created_at
             FROM attendance_checkins WHERE employee_id = ?1 AND date >= ?2 AND date <= ?3 ORDER BY date",
        )?;
        let rows = stmt.query_map(
            params![employee_id.to_string(), start.to_string(), end.to_string()],
            |row| {
                let source = match row.get::<_, String>(5)?.as_str() {
                    "import" => hragents_core::attendance::CheckinSource::Import,
                    "portal" => hragents_core::attendance::CheckinSource::Portal,
                    _ => hragents_core::attendance::CheckinSource::Manual,
                };
                Ok(hragents_core::attendance::Checkin {
                    id: parse_id(&row.get::<_, String>(0)?, "checkin")?,
                    employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                    date: parse_date(&row.get::<_, String>(2)?)?,
                    in_minute: row.get(3)?,
                    out_minute: row.get(4)?,
                    source,
                    note: row.get(6)?,
                    created_at: instant(row.get(7)?)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Every check-in inside a date window, employee-grouped by the caller.
    /// Payroll preview reads a whole month once instead of issuing one
    /// query per employee.
    pub fn list_checkins_in_range(
        &self,
        start: BusinessDate,
        end: BusinessDate,
    ) -> StoreResult<Vec<hragents_core::attendance::Checkin>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, employee_id, date, in_minute, out_minute, source, note, created_at
             FROM attendance_checkins WHERE date >= ?1 AND date <= ?2 ORDER BY employee_id, date",
        )?;
        let rows = stmt.query_map(params![start.to_string(), end.to_string()], |row| {
            let source = match row.get::<_, String>(5)?.as_str() {
                "import" => hragents_core::attendance::CheckinSource::Import,
                "portal" => hragents_core::attendance::CheckinSource::Portal,
                _ => hragents_core::attendance::CheckinSource::Manual,
            };
            Ok(hragents_core::attendance::Checkin {
                id: parse_id(&row.get::<_, String>(0)?, "checkin")?,
                employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                date: parse_date(&row.get::<_, String>(2)?)?,
                in_minute: row.get(3)?,
                out_minute: row.get(4)?,
                source,
                note: row.get(6)?,
                created_at: instant(row.get(7)?)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// One check-in by id, for correction/deletion flows that must show what
    /// they are changing.
    pub fn checkin(
        &self,
        id: hragents_core::ids::CheckinId,
    ) -> StoreResult<hragents_core::attendance::Checkin> {
        let mut stmt = self.conn.prepare(
            "SELECT id, employee_id, date, in_minute, out_minute, source, note, created_at
             FROM attendance_checkins WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![id.to_string()], |row| {
                let source = match row.get::<_, String>(5)?.as_str() {
                    "import" => hragents_core::attendance::CheckinSource::Import,
                    "portal" => hragents_core::attendance::CheckinSource::Portal,
                    _ => hragents_core::attendance::CheckinSource::Manual,
                };
                Ok(hragents_core::attendance::Checkin {
                    id: parse_id(&row.get::<_, String>(0)?, "checkin")?,
                    employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
                    date: parse_date(&row.get::<_, String>(2)?)?,
                    in_minute: row.get(3)?,
                    out_minute: row.get(4)?,
                    source,
                    note: row.get(6)?,
                    created_at: instant(row.get(7)?)?,
                })
            })
            .optional()?;
        row.ok_or_else(|| StoreError::NotFound {
            entity: "checkin",
            id: id.to_string(),
        })
    }

    pub fn delete_checkin(&self, id: hragents_core::ids::CheckinId) -> StoreResult<()> {
        self.conn.execute(
            "DELETE FROM attendance_checkins WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    /// Most recent documents across every owner, newest first. Backs the
    /// global vault when the search box is empty.
    pub fn recent_documents(&self, limit: usize) -> StoreResult<Vec<Document>> {
        let mut statement = self.conn.prepare(
            "SELECT id, owner_type, owner_id, filename, mime_type, sha256, size_bytes, status,
                    expires_on, uploaded_at, verified_at, verified_by, rejection_reason, tags_json
             FROM documents WHERE replaced_by_document_id IS NULL
             ORDER BY uploaded_at DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![sql_limit(limit)], document_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Full-text search across every document (filename and extracted text),
    /// newest first among matches. An empty query degrades to the recent list.
    pub fn search_all_documents(&self, query: &str, limit: usize) -> StoreResult<Vec<Document>> {
        self.search_all_documents_filtered(query, limit, None, None, None)
    }

    /// [`Self::search_all_documents`] with server-side vault filters:
    /// owner type, document status, and an expiry horizon (ISO dates
    /// compare lexicographically). Filters apply BEFORE the limit, so a
    /// filtered vault never hides matches behind the newest 200 rows.
    pub fn search_all_documents_filtered(
        &self,
        query: &str,
        limit: usize,
        owner: Option<DocumentOwnerType>,
        status: Option<&str>,
        expires_before: Option<&str>,
    ) -> StoreResult<Vec<Document>> {
        self.search_all_documents_filtered_including_replaced(
            query,
            limit,
            owner,
            status,
            expires_before,
            false,
        )
    }

    /// [`Self::search_all_documents_filtered`] with an explicit
    /// include-replaced option: retired documents are excluded by
    /// default so the active vault shows only the current version.
    pub fn search_all_documents_filtered_including_replaced(
        &self,
        query: &str,
        limit: usize,
        owner: Option<DocumentOwnerType>,
        status: Option<&str>,
        expires_before: Option<&str>,
        include_replaced: bool,
    ) -> StoreResult<Vec<Document>> {
        let fts = fts_query(query);
        let mut conditions: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        let from = if fts.is_empty() {
            "documents d".to_owned()
        } else {
            values.push(rusqlite::types::Value::Text(fts));
            conditions.push("documents_fts MATCH ?1".to_owned());
            "documents_fts f JOIN documents d ON d.rowid = f.rowid".to_owned()
        };
        if !include_replaced {
            conditions.push("d.replaced_by_document_id IS NULL".to_owned());
        }
        let mut push = |condition: &str, value: rusqlite::types::Value| {
            values.push(value);
            conditions.push(condition.replace("?", &format!("?{}", values.len())));
        };
        if let Some(owner) = owner {
            push(
                "d.owner_type = ?",
                rusqlite::types::Value::Text(owner_type(owner).to_owned()),
            );
        }
        if let Some(status) = status.filter(|status| !status.is_empty()) {
            push(
                "d.status = ?",
                rusqlite::types::Value::Text(status.to_owned()),
            );
        }
        if let Some(expires_before) = expires_before.filter(|date| !date.is_empty()) {
            push(
                "d.expires_on IS NOT NULL AND d.expires_on <= ?",
                rusqlite::types::Value::Text(expires_before.to_owned()),
            );
        }
        values.push(rusqlite::types::Value::Integer(sql_limit(limit)));
        let limit_placeholder = values.len();
        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };
        let sql = format!(
            "SELECT d.id, d.owner_type, d.owner_id, d.filename, d.mime_type, d.sha256,
                    d.size_bytes, d.status, d.expires_on, d.uploaded_at, d.verified_at,
                    d.verified_by, d.rejection_reason, d.tags_json
             FROM {from} {where_clause}
             ORDER BY d.uploaded_at DESC LIMIT ?{limit_placeholder}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), document_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn org_tree(&self) -> StoreResult<Vec<(String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.employee_no, e.full_name, COALESCE(e.org_unit, '') FROM employees e
             WHERE e.id IN (SELECT DISTINCT employee_id FROM contracts WHERE status = 'active')
                OR e.id NOT IN (SELECT employee_id FROM contracts)
             ORDER BY e.org_unit, e.full_name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // ------------------------------------------------------------------
    // Backup and integrity
    // ------------------------------------------------------------------

    pub fn backup_to(&self, path: impl AsRef<Path>) -> StoreResult<u64> {
        self.backup_with_key(path.as_ref(), self.key.as_deref())
    }

    /// Write an encrypted copy even when the source is still plaintext.
    pub fn backup_to_key(&self, path: impl AsRef<Path>, key: &str) -> StoreResult<u64> {
        self.backup_with_key(path.as_ref(), Some(key))
    }

    fn backup_with_key(&self, path: &Path, key: Option<&str>) -> StoreResult<u64> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| StoreError::Backup(error.to_string()))?;
        }
        match key {
            // rusqlite's backup API refuses when a codec is involved. SQLCipher
            // exports through ATTACH, so use that path for every encrypted copy.
            Some(key) => self.export_encrypted(path, key)?,
            None => self.copy_plaintext(path)?,
        }
        Ok(std::fs::metadata(path)
            .map_err(|error| StoreError::Backup(error.to_string()))?
            .len())
    }

    fn copy_plaintext(&self, path: &Path) -> StoreResult<()> {
        let mut destination =
            Connection::open(path).map_err(|error| StoreError::Backup(error.to_string()))?;
        {
            let backup = rusqlite::backup::Backup::new(&self.conn, &mut destination)
                .map_err(|error| StoreError::Backup(error.to_string()))?;
            backup
                .run_to_completion(128, Duration::from_millis(5), None)
                .map_err(|error| StoreError::Backup(error.to_string()))?;
        }
        let check: String = destination
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|error| StoreError::Backup(error.to_string()))?;
        if check != "ok" {
            return Err(StoreError::Backup(format!(
                "integrity check failed: {check}"
            )));
        }
        Ok(())
    }

    fn export_encrypted(&self, path: &Path, key: &str) -> StoreResult<()> {
        remove_if_exists(path)?;
        let escaped_path = path.display().to_string().replace('\'', "''");
        self.conn
            .execute_batch(&format!(
                "ATTACH DATABASE '{escaped_path}' AS hrbackup KEY {};",
                sqlcipher_key_literal(key)
            ))
            .map_err(|error| StoreError::Backup(format!("attach backup: {error}")))?;
        let export = self
            .conn
            .execute_batch("SELECT sqlcipher_export('hrbackup');")
            .and_then(|()| {
                let version: i64 = self
                    .conn
                    .query_row("PRAGMA user_version", [], |row| row.get(0))?;
                self.conn
                    .execute_batch(&format!("PRAGMA hrbackup.user_version = {version};"))
            })
            .and_then(|()| self.conn.execute_batch("DETACH DATABASE hrbackup;"));
        if let Err(error) = export {
            let _ = self.conn.execute_batch("DETACH DATABASE hrbackup;");
            return Err(StoreError::Backup(format!("export backup: {error}")));
        }
        // Verify through the no-migrate read-only open: opening the copy with
        // `open_encrypted` would migrate it (and snapshot again, recursing
        // through `backups/backups/...`), silently turning a pre-migration
        // rollback snapshot into a migrated database.
        let backup = Store::open_read_only_encrypted(path, key)?;
        if backup.integrity_check()? != "ok" {
            return Err(StoreError::Backup(
                "encrypted backup failed its integrity check".into(),
            ));
        }
        Ok(())
    }

    /// Convert a plaintext SQLite database to SQLCipher in place.
    ///
    /// The plaintext file is checkpointed, copied through the backup API into
    /// an encrypted temporary file, verified with the key, and only then
    /// swapped in. A failure leaves the original file untouched. The plaintext
    /// WAL/SHM sidecars are removed after the swap.
    #[cfg(feature = "sqlcipher")]
    pub fn encrypt_plaintext_in_place(path: &Path, key: &str) -> StoreResult<()> {
        let tmp = path.with_extension("encrypting");
        let old = path.with_extension("plaintext-old");
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        // Crash resume: staging the plaintext aside happened, the
        // encrypted install did not. Without this the database file is
        // missing and mode detection invites a fresh install over the
        // hidden real data.
        if !path.exists() && old.exists() {
            let staging_verifies = tmp.exists()
                && Store::open_encrypted(&tmp, key)
                    .is_ok_and(|check| check.integrity_check().is_ok_and(|v| v == "ok"));
            if staging_verifies {
                std::fs::rename(&tmp, path).map_err(|error| {
                    StoreError::Backup(format!("install encrypted db: {error}"))
                })?;
                for suffix in ["-wal", "-shm"] {
                    remove_if_exists(
                        PathBuf::from(format!("{}{suffix}", path.display())).as_path(),
                    )?;
                }
                std::fs::remove_file(&old).map_err(|error| {
                    StoreError::Backup(format!("remove plaintext copy: {error}"))
                })?;
                security::sync_dir(parent).map_err(StoreError::Key)?;
                return Ok(());
            }
            // Staging copy unusable: put the plaintext back and redo
            // the conversion below from the known-good original.
            std::fs::rename(&old, path)
                .map_err(|error| StoreError::Backup(format!("restore plaintext: {error}")))?;
            remove_if_exists(&tmp)?;
        }
        if !keyfile::is_plaintext_sqlite(path)? {
            return Err(StoreError::Key(format!(
                "{} is not a plaintext SQLite database",
                path.display()
            )));
        }
        let source = Store::open(path)?;
        source.checkpoint()?;
        remove_if_exists(&tmp)?;
        source.backup_with_key(&tmp, Some(key))?;
        drop(source);

        let check = Store::open_encrypted(&tmp, key)?;
        if check.integrity_check()? != "ok" {
            remove_if_exists(&tmp)?;
            return Err(StoreError::Backup(
                "encrypted copy failed its integrity check".into(),
            ));
        }
        check.checkpoint()?;
        drop(check);

        remove_if_exists(&old)?;
        std::fs::rename(path, &old)
            .map_err(|error| StoreError::Backup(format!("stage plaintext: {error}")))?;
        if let Err(error) = std::fs::rename(&tmp, path) {
            let _ = std::fs::rename(&old, path);
            return Err(StoreError::Backup(format!("install encrypted db: {error}")));
        }
        security::sync_dir(parent).map_err(StoreError::Key)?;
        // Sidecars first, plaintext copy last: a crash in between
        // leaves the rollback copy behind for the resume branch above
        // (or the stale-copy cleanup in unlock_encrypted_database),
        // never a half-cleaned install.
        for suffix in ["-wal", "-shm"] {
            remove_if_exists(PathBuf::from(format!("{}{suffix}", path.display())).as_path())?;
        }
        std::fs::remove_file(&old)
            .map_err(|error| StoreError::Backup(format!("remove plaintext copy: {error}")))?;
        security::sync_dir(parent).map_err(StoreError::Key)?;
        Ok(())
    }

    pub fn integrity_check(&self) -> StoreResult<String> {
        Ok(self
            .conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))?)
    }

    pub fn vacuum(&self) -> StoreResult<()> {
        self.conn.execute_batch("VACUUM;")?;
        Ok(())
    }

    pub fn checkpoint(&self) -> StoreResult<()> {
        // Surface a busy checkpoint instead of discarding it: callers
        // copy the main DB file right after this (backups, rotation),
        // and a busy result means the WAL tail never landed — the copy
        // would silently lose the newest transactions.
        let busy: i64 = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE);", [], |row| row.get(0))?;
        if busy != 0 {
            return Err(StoreError::Corrupt(
                "WAL checkpoint is busy; close open transactions and retry".into(),
            ));
        }
        Ok(())
    }

    /// Effects whose post-commit work has not completed yet, oldest first.
    pub fn pending_effects(&self) -> StoreResult<Vec<PendingEffect>> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, payload_json, created_at, attempts, last_error, completed_at
             FROM pending_effects
             WHERE completed_at IS NULL
             ORDER BY created_at, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(PendingEffect {
                id: row.get(0)?,
                kind: row.get(1)?,
                payload: serde_json::from_str(&row.get::<_, String>(2)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
                created_at: instant(row.get(3)?)?,
                attempts: row.get(4)?,
                last_error: row.get(5)?,
                completed_at: row.get::<_, Option<i64>>(6)?.map(instant).transpose()?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn complete_effect(&mut self, id: &str, now: UtcInstant) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE pending_effects
             SET completed_at = ?2, last_error = NULL
             WHERE id = ?1 AND completed_at IS NULL",
            params![id, now.millis()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "pending_effect",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Move an exhausted effect to the dead-letter set: completed_at is
    /// stamped (so it leaves the pending queue) while last_error is kept
    /// for operator visibility in Settings.
    pub fn dead_letter_effect(&mut self, id: &str, now: UtcInstant) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE pending_effects
             SET attempts = attempts + 1, completed_at = ?2
             WHERE id = ?1 AND completed_at IS NULL",
            params![id, now.millis()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "pending_effect",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Requeue a dead-lettered effect for another drain cycle (operator
    /// action after fixing the underlying cause, e.g. freeing disk).
    /// The last error is kept until the next attempt replaces it.
    pub fn retry_effect(&mut self, id: &str) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE pending_effects
             SET completed_at = NULL, attempts = 0
             WHERE id = ?1 AND completed_at IS NOT NULL AND last_error IS NOT NULL",
            params![id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "pending_effect",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Dead-lettered effects (completed with an error retained), newest
    /// failure first, for the Settings visibility surface.
    pub fn failed_effects(&self) -> StoreResult<Vec<PendingEffect>> {
        let mut statement = self.conn.prepare(
            "SELECT id, kind, payload_json, created_at, attempts, last_error, completed_at
             FROM pending_effects
             WHERE completed_at IS NOT NULL AND last_error IS NOT NULL
             ORDER BY completed_at DESC, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(PendingEffect {
                id: row.get(0)?,
                kind: row.get(1)?,
                payload: serde_json::from_str(&row.get::<_, String>(2)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
                created_at: instant(row.get(3)?)?,
                attempts: row.get(4)?,
                last_error: row.get(5)?,
                completed_at: row.get::<_, Option<i64>>(6)?.map(instant).transpose()?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Delete dismissed notifications older than `cutoff_ms` and completed
    /// effects older than the cutoff (dead letters keep the newest 100).
    /// Ephemeral derived data: notifications are recomputed by sync and
    /// completed effects have already done their work.
    pub fn purge_ephemeral_before(&mut self, cutoff_ms: i64) -> StoreResult<u64> {
        let notifications = self.conn.execute(
            "DELETE FROM notifications WHERE dismissed_at IS NOT NULL AND dismissed_at < ?1",
            params![cutoff_ms],
        )?;
        let effects = self.conn.execute(
            "DELETE FROM pending_effects
             WHERE completed_at IS NOT NULL AND last_error IS NULL AND completed_at < ?1",
            params![cutoff_ms],
        )?;
        let dead_pruned = self.conn.execute(
            "DELETE FROM pending_effects WHERE rowid IN (
                 SELECT rowid FROM pending_effects
                 WHERE completed_at IS NOT NULL AND last_error IS NOT NULL
                 ORDER BY completed_at DESC, id
                 LIMIT -1 OFFSET 100)",
            [],
        )?;
        Ok((notifications + effects + dead_pruned) as u64)
    }

    pub fn fail_effect(&mut self, id: &str, error: &str) -> StoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE pending_effects
             SET attempts = attempts + 1, last_error = ?2
             WHERE id = ?1 AND completed_at IS NULL",
            params![id, error],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                entity: "pending_effect",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Test/import helper: run arbitrary SQL. Not exposed over IPC.
    pub fn execute_batch(&self, sql: &str) -> StoreResult<()> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    pub fn query_count(&self, table: &str) -> StoreResult<i64> {
        let allowed = [
            "company",
            "operator",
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
        ];
        if !allowed.contains(&table) {
            return Err(StoreError::Corrupt(format!(
                "table {table} is not countable"
            )));
        }
        Ok(self
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })?)
    }
}

// ----------------------------------------------------------------------
// Row helpers and enum mappings
// ----------------------------------------------------------------------

type RunHeader = PayrollRunHeader;

/// List-row projection of a payroll run: everything a picker shows, nothing
/// that requires hydrating per-employee lines.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PayrollRunSummary {
    pub id: PayrollRunId,
    pub kind: PayrollKind,
    pub period: BusinessDate,
    pub status: RunStatus,
    pub anomalies: Vec<hragents_core::payroll::PayrollAnomaly>,
    pub totals: PayrollTotals,
    pub created_at: UtcInstant,
    pub computed_at: Option<UtcInstant>,
    pub approved_at: Option<UtcInstant>,
    pub approved_by: Option<OperatorId>,
    pub computed_by: Option<OperatorId>,
    pub supersede_reason: Option<String>,
}

#[derive(Debug)]
struct PayrollRunHeader {
    id: PayrollRunId,
    kind: PayrollKind,
    period: BusinessDate,
    status: RunStatus,
    anomalies: Vec<hragents_core::payroll::PayrollAnomaly>,
    totals: PayrollTotals,
    rate_table_ids: Vec<RateTableId>,
    created_at: UtcInstant,
    computed_at: Option<UtcInstant>,
    approved_at: Option<UtcInstant>,
    approved_by: Option<OperatorId>,
    computed_by: Option<OperatorId>,
    baseline_run_id: Option<PayrollRunId>,
    supersede_reason: Option<String>,
    operator_inputs: Vec<hragents_core::payroll::PayrollOperatorInput>,
}

fn document_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Document> {
    Ok(Document {
        id: parse_id(&row.get::<_, String>(0)?, "document")?,
        owner_type: parse_owner_type(&row.get::<_, String>(1)?)?,
        owner_id: row.get(2)?,
        filename: row.get(3)?,
        mime_type: row.get(4)?,
        sha256: row.get(5)?,
        size_bytes: row.get(6)?,
        status: parse_document_status(&row.get::<_, String>(7)?)?,
        expires_on: row
            .get::<_, Option<String>>(8)?
            .as_deref()
            .map(parse_date)
            .transpose()?,
        uploaded_at: instant(row.get(9)?)?,
        verified_at: row.get::<_, Option<i64>>(10)?.map(instant).transpose()?,
        verified_by: row.get(11)?,
        rejection_reason: row.get(12)?,
        tags: serde_json::from_str(&row.get::<_, String>(13)?).map_err(json_err)?,
    })
}

fn payroll_run_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunHeader> {
    Ok(PayrollRunHeader {
        id: parse_id(&row.get::<_, String>(0)?, "payroll_run")?,
        kind: parse_payroll_kind(&row.get::<_, String>(1)?)?,
        period: parse_date(&row.get::<_, String>(2)?)?,
        status: parse_run_status(&row.get::<_, String>(3)?)?,
        anomalies: serde_json::from_str(&row.get::<_, String>(4)?).map_err(json_err)?,
        totals: serde_json::from_str(&row.get::<_, String>(5)?).map_err(json_err)?,
        rate_table_ids: {
            let raw: Vec<String> =
                serde_json::from_str(&row.get::<_, String>(6)?).map_err(json_err)?;
            raw.into_iter()
                .map(|id| parse_id(&id, "rate_table"))
                .collect::<Result<Vec<_>, _>>()?
        },
        created_at: instant(row.get(7)?)?,
        computed_at: row.get::<_, Option<i64>>(8)?.map(instant).transpose()?,
        approved_at: row.get::<_, Option<i64>>(9)?.map(instant).transpose()?,
        approved_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(10)?.as_deref(),
            "operator",
        )?,
        supersede_reason: row.get(11)?,
        operator_inputs: serde_json::from_str(&row.get::<_, String>(12)?).map_err(json_err)?,
        computed_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(13)?.as_deref(),
            "operator",
        )?,
        baseline_run_id: optional_id::<PayrollRunId>(
            row.get::<_, Option<String>>(14)?.as_deref(),
            "payroll_run",
        )?,
    })
}

fn compensation_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Compensation> {
    let id: String = row.get(0)?;
    let employee_id: String = row.get(1)?;
    let effective_from: String = row.get(2)?;
    let created_at: i64 = row.get(7)?;
    let parse = |message: String| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                message,
            )),
        )
    };
    Ok(Compensation {
        id: parse_id::<hragents_core::ids::CompensationId>(&id, "compensation")
            .map_err(|error| parse(error.to_string()))?,
        employee_id: parse_id::<EmployeeId>(&employee_id, "employee")
            .map_err(|error| parse(error.to_string()))?,
        effective_from: parse_date(&effective_from).map_err(|error| parse(error.to_string()))?,
        base_salary: Money::from_sen(row.get(3)?),
        fixed_allowances: Money::from_sen(row.get(4)?),
        variable_allowances: Money::from_sen(row.get(5)?),
        currency: row.get(6)?,
        created_at: instant(created_at).map_err(|error| parse(error.to_string()))?,
        created_by: row.get(8)?,
    })
}

fn audit_entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        seq: row.get(0)?,
        entry_id: parse_id(&row.get::<_, String>(1)?, "audit_entry")?,
        created_at: instant(row.get(2)?)?,
        actor: serde_json::from_str(&row.get::<_, String>(3)?).map_err(json_err)?,
        action: row.get(4)?,
        subject_type: row.get(5)?,
        subject_id: row.get(6)?,
        payload: serde_json::from_str(&row.get::<_, String>(7)?).map_err(json_err)?,
        prev_hash: row.get(8)?,
        entry_hash: row.get(9)?,
    })
}

fn employee_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Employee> {
    Ok(Employee {
        id: parse_id(&row.get::<_, String>(0)?, "employee")?,
        employee_no: row.get(1)?,
        full_name: row.get(2)?,
        preferred_name: row.get(3)?,
        email: row.get(4)?,
        phone: row.get(5)?,
        job_title: row.get(6)?,
        org_unit: row.get(7)?,
        manager_id: optional_id::<EmployeeId>(
            row.get::<_, Option<String>>(8)?.as_deref(),
            "operator",
        )?,
        status: parse_employment_status(&row.get::<_, String>(9)?)?,
        hire_date: parse_date(&row.get::<_, String>(10)?)?,
        end_date: row
            .get::<_, Option<String>>(11)?
            .as_deref()
            .map(parse_date)
            .transpose()?,
        birth_date: row
            .get::<_, Option<String>>(12)?
            .as_deref()
            .map(parse_date)
            .transpose()?,
        ptkp_status: row.get(13)?,
        dependents: row.get(14)?,
        jkk_risk_class: row.get::<_, Option<i64>>(15)?.map(|value| value as u8),
        npwp: row.get(16)?,
        bank_name: row.get(17)?,
        bank_account: row.get(18)?,
        bpjs_kesehatan_no: row.get(19)?,
        bpjs_ketenagakerjaan_no: row.get(20)?,
        created_at: instant(row.get(21)?)?,
        updated_at: instant(row.get(22)?)?,
        version: row.get(23)?,
        shift_id: optional_id::<ShiftId>(row.get::<_, Option<String>>(24)?.as_deref(), "shift")?,
    })
}

fn decode_job_rubric_id(raw: Option<String>) -> Option<String> {
    let raw = raw?;
    // New rows store a JSON string ("\"backend-v1\""). Legacy rows may hold
    // a bare id or a full Rubric object; only the id string maps back.
    if let Ok(id) = serde_json::from_str::<String>(&raw) {
        return Some(id);
    }
    if let Ok(rubric) = serde_json::from_str::<Rubric>(&raw) {
        return Some(rubric.id);
    }
    if !raw.trim().is_empty() && !raw.trim().starts_with('{') {
        return Some(raw);
    }
    None
}

fn json_string_vec(raw: Option<String>) -> Vec<String> {
    raw.and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default()
}

fn job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Job> {
    let raw: Option<String> = row.get(7)?;
    Ok(Job {
        id: parse_id(&row.get::<_, String>(0)?, "job")?,
        title: row.get(1)?,
        org_unit: row.get(2)?,
        location: row.get(3)?,
        employment_type: row.get(4)?,
        status: parse_job_status(&row.get::<_, String>(5)?)?,
        openings: row.get::<_, i64>(6)? as u16,
        rubric_id: decode_job_rubric_id(raw),
        created_at: instant(row.get(8)?)?,
        description: row.get(9)?,
        requisition_no: row.get(10)?,
        requested_by: row.get(11)?,
        justification: row.get(12)?,
        approved_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(13)?.as_deref(),
            "operator",
        )?,
        approved_at: row.get::<_, Option<i64>>(14)?.map(instant).transpose()?,
        posting_channels: json_string_vec(row.get(15)?),
        fad_required_majors: json_string_vec(row.get(16)?),
        fad_min_gpa_centi: row.get(17)?,
        fad_min_experience_months: row.get(18)?,
        fad_min_accreditation: row.get(19)?,
        expires_on: row
            .get::<_, Option<String>>(20)?
            .map(|value| {
                BusinessDate::parse(&value).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        20,
                        rusqlite::types::Type::Text,
                        Box::new(StoreError::Corrupt(error.to_string())),
                    )
                })
            })
            .transpose()?,
    })
}

fn application_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Application> {
    Ok(Application {
        id: parse_id(&row.get::<_, String>(0)?, "application")?,
        candidate_id: parse_id(&row.get::<_, String>(1)?, "candidate")?,
        job_id: parse_id(&row.get::<_, String>(2)?, "job")?,
        stage: parse_application_stage(&row.get::<_, String>(3)?)?,
        priority: row.get::<_, i64>(4)? as u8,
        created_at: instant(row.get(5)?)?,
        updated_at: instant(row.get(6)?)?,
        rejection_reason: row.get(7)?,
        rejected_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(8)?.as_deref(),
            "operator",
        )?,
        // Column 9 is talent_pool in the non-paged selects; the paged
        // select puts the candidate name there and talent_pool at 10
        // (patched by its caller after mapping).
        talent_pool: row
            .get::<_, Option<i64>>(9)
            .ok()
            .flatten()
            .map(|value| value != 0)
            .unwrap_or(false),
        candidate_name: None,
    })
}

fn assessment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Assessment> {
    let kind_raw: String = row.get(2)?;
    Ok(Assessment {
        id: parse_id(&row.get::<_, String>(0)?, "assessment")?,
        application_id: parse_id(&row.get::<_, String>(1)?, "application")?,
        kind: match kind_raw.as_str() {
            "final_review" => AssessmentKind::FinalReview,
            _ => AssessmentKind::Psikotes,
        },
        source: row.get(3)?,
        external_ref: row.get(4)?,
        dominant_bucket: row.get(5)?,
        aptitude_bp: row.get(6)?,
        passed_standard: row.get::<_, Option<i64>>(7)?.map(|value| value != 0),
        override_passed: row.get::<_, i64>(8)? != 0,
        override_reason: row.get(9)?,
        payload_json: row.get(10)?,
        note: row.get(11)?,
        recorded_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(12)?.as_deref(),
            "operator",
        )?,
        created_at: instant(row.get(13)?)?,
    })
}

fn save_assessment_on(conn: &Connection, assessment: &Assessment) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO assessments
         (id, application_id, kind, source, external_ref, dominant_bucket, aptitude_bp,
          passed_standard, override_passed, override_reason, payload_json, note,
          recorded_by, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
         ON CONFLICT(id) DO UPDATE SET passed_standard=excluded.passed_standard,
            override_passed=excluded.override_passed, override_reason=excluded.override_reason,
            payload_json=excluded.payload_json, note=excluded.note,
            dominant_bucket=excluded.dominant_bucket, aptitude_bp=excluded.aptitude_bp",
        params![
            assessment.id.to_string(),
            assessment.application_id.to_string(),
            match assessment.kind {
                AssessmentKind::FinalReview => "final_review",
                AssessmentKind::Psikotes => "psikotes",
            },
            assessment.source,
            assessment.external_ref,
            assessment.dominant_bucket,
            assessment.aptitude_bp,
            assessment.passed_standard.map(i64::from),
            i64::from(assessment.override_passed),
            assessment.override_reason,
            assessment.payload_json,
            assessment.note,
            assessment.recorded_by.map(|id| id.to_string()),
            assessment.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn portal_punch_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::attendance::PortalPunch> {
    let kind_raw: String = row.get(3)?;
    let status_raw: String = row.get(13)?;
    Ok(hragents_core::attendance::PortalPunch {
        id: parse_id(&row.get::<_, String>(0)?, "punch")?,
        employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
        work_date: parse_date(&row.get::<_, String>(2)?)?,
        kind: hragents_core::attendance::PunchKind::parse(&kind_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        at: instant(row.get(4)?)?,
        minute: row.get(5)?,
        latitude: row.get(6)?,
        longitude: row.get(7)?,
        accuracy_m: row.get(8)?,
        distance_m: row.get(9)?,
        location_id: row.get(10)?,
        location_name: row.get(11)?,
        radius_m: row.get::<_, i64>(12)? as u32,
        status: hragents_core::attendance::PunchStatus::parse(&status_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        review_note: row.get(14)?,
        reviewed_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(15)?.as_deref(),
            "operator",
        )?,
        reviewed_at: row.get::<_, Option<i64>>(16)?.map(instant).transpose()?,
        created_at: instant(row.get(17)?)?,
    })
}

fn save_portal_punch_on(
    conn: &Connection,
    punch: &hragents_core::attendance::PortalPunch,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO portal_punches
         (id, employee_id, work_date, kind, at, minute, latitude, longitude, accuracy_m,
          distance_m, location_id, location_name, radius_m, status, review_note, reviewed_by,
          reviewed_at, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, review_note=excluded.review_note,
            reviewed_by=excluded.reviewed_by, reviewed_at=excluded.reviewed_at",
        params![
            punch.id.to_string(),
            punch.employee_id.to_string(),
            punch.work_date.to_string(),
            punch.kind.as_str(),
            punch.at.millis(),
            punch.minute,
            punch.latitude,
            punch.longitude,
            punch.accuracy_m,
            punch.distance_m,
            punch.location_id,
            punch.location_name,
            i64::from(punch.radius_m),
            punch.status.as_str(),
            punch.review_note,
            punch.reviewed_by.map(|id| id.to_string()),
            punch.reviewed_at.map(|value| value.millis()),
            punch.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn portal_credential_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::attendance::EmployeePortalCredential> {
    Ok(hragents_core::attendance::EmployeePortalCredential {
        employee_id: parse_id(&row.get::<_, String>(0)?, "employee")?,
        pin_hash: row.get(1)?,
        active: row.get::<_, i64>(2)? != 0,
        failed_attempts: row.get(3)?,
        locked_until: row.get::<_, Option<i64>>(4)?.map(instant).transpose()?,
        last_login_at: row.get::<_, Option<i64>>(5)?.map(instant).transpose()?,
        created_at: instant(row.get(6)?)?,
    })
}

fn save_portal_credential_on(
    conn: &Connection,
    credential: &hragents_core::attendance::EmployeePortalCredential,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO employee_portal_credentials
         (employee_id, pin_hash, active, failed_attempts, locked_until, last_login_at, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(employee_id) DO UPDATE SET pin_hash=excluded.pin_hash,
            active=excluded.active, failed_attempts=excluded.failed_attempts,
            locked_until=excluded.locked_until, last_login_at=excluded.last_login_at",
        params![
            credential.employee_id.to_string(),
            credential.pin_hash,
            i64::from(credential.active),
            credential.failed_attempts,
            credential.locked_until.map(|value| value.millis()),
            credential.last_login_at.map(|value| value.millis()),
            credential.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn complaint_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::complaints::Complaint> {
    let category_raw: String = row.get(3)?;
    let status_raw: String = row.get(6)?;
    Ok(hragents_core::complaints::Complaint {
        id: parse_id(&row.get::<_, String>(0)?, "complaint")?,
        employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
        anonymous: row.get::<_, i64>(2)? != 0,
        category: hragents_core::complaints::ComplaintCategory::parse(&category_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        title: row.get(4)?,
        body: row.get(5)?,
        status: hragents_core::complaints::ComplaintStatus::parse(&status_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        created_at: instant(row.get(7)?)?,
        updated_at: instant(row.get(8)?)?,
    })
}

fn save_complaint_on(
    conn: &Connection,
    complaint: &hragents_core::complaints::Complaint,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO complaints (id, employee_id, anonymous, category, title, body, status, created_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(id) DO UPDATE SET anonymous=excluded.anonymous, category=excluded.category,
            title=excluded.title, body=excluded.body, status=excluded.status,
            updated_at=excluded.updated_at",
        params![
            complaint.id.to_string(),
            complaint.employee_id.to_string(),
            i64::from(complaint.anonymous),
            complaint.category.as_str(),
            complaint.title,
            complaint.body,
            complaint.status.as_str(),
            complaint.created_at.millis(),
            complaint.updated_at.millis(),
        ],
    )?;
    Ok(())
}

fn complaint_message_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::complaints::ComplaintMessage> {
    let author_raw: String = row.get(2)?;
    Ok(hragents_core::complaints::ComplaintMessage {
        id: parse_id(&row.get::<_, String>(0)?, "complaint_message")?,
        complaint_id: parse_id(&row.get::<_, String>(1)?, "complaint")?,
        author: hragents_core::complaints::ComplaintAuthor::parse(&author_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        operator_id: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(3)?.as_deref(),
            "operator",
        )?,
        body: row.get(4)?,
        created_at: instant(row.get(5)?)?,
    })
}

fn save_complaint_message_on(
    conn: &Connection,
    message: &hragents_core::complaints::ComplaintMessage,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO complaint_messages (id, complaint_id, author, operator_id, body, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET body=excluded.body",
        params![
            message.id.to_string(),
            message.complaint_id.to_string(),
            message.author.as_str(),
            message.operator_id.map(|id| id.to_string()),
            message.body,
            message.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn email_outbox_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::email::EmailOutboxEntry> {
    let status_raw: String = row.get(5)?;
    Ok(hragents_core::email::EmailOutboxEntry {
        id: parse_id(&row.get::<_, String>(0)?, "email")?,
        message_id: optional_id::<hragents_core::ids::MessageId>(
            row.get::<_, Option<String>>(12)?.as_deref(),
            "message",
        )?,
        event: row.get(1)?,
        to_address: row.get(2)?,
        subject: row.get(3)?,
        body: row.get(4)?,
        status: hragents_core::email::EmailStatus::parse(&status_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        provider: row.get(6)?,
        provider_id: row.get(7)?,
        error: row.get(8)?,
        attempts: row.get::<_, i64>(9)? as u32,
        created_at: instant(row.get(10)?)?,
        sent_at: row.get::<_, Option<i64>>(11)?.map(instant).transpose()?,
    })
}

fn save_email_outbox_on(
    conn: &Connection,
    entry: &hragents_core::email::EmailOutboxEntry,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO email_outbox
         (id, event, to_address, subject, body, status, provider, provider_id, error, attempts,
          created_at, sent_at, message_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, provider_id=excluded.provider_id,
            error=excluded.error, attempts=excluded.attempts, sent_at=excluded.sent_at,
            message_id=excluded.message_id",
        params![
            entry.id.to_string(),
            entry.event,
            entry.to_address,
            entry.subject,
            entry.body,
            entry.status.as_str(),
            entry.provider,
            entry.provider_id,
            entry.error,
            i64::from(entry.attempts),
            entry.created_at.millis(),
            entry.sent_at.map(|value| value.millis()),
            entry.message_id.map(|id| id.to_string()),
        ],
    )?;
    Ok(())
}

fn messaging_outbox_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::messaging::MessagingOutboxEntry> {
    use hragents_core::messaging::MessageDeliveryStatus;
    let status_raw: String = row.get(8)?;
    Ok(hragents_core::messaging::MessagingOutboxEntry {
        id: parse_id(&row.get::<_, String>(0)?, "messaging")?,
        provider: row.get(1)?,
        channel: row.get(2)?,
        recipient_msisdn: row.get(3)?,
        sender_msisdn: row.get(4)?,
        purpose: row.get(5)?,
        template_id: row.get(6)?,
        body: row.get(7)?,
        status: MessageDeliveryStatus::parse(&status_raw)
            .ok_or_else(|| rusqlite::Error::InvalidQuery)?,
        provider_message_id: row.get(9)?,
        error: row.get(10)?,
        error_code: row.get(11)?,
        attempts: row.get::<_, i64>(12)? as u32,
        candidate_id: optional_id::<hragents_core::ids::CandidateId>(
            row.get::<_, Option<String>>(13)?.as_deref(),
            "candidate",
        )?,
        application_id: optional_id::<hragents_core::ids::ApplicationId>(
            row.get::<_, Option<String>>(14)?.as_deref(),
            "application",
        )?,
        employee_id: optional_id::<hragents_core::ids::EmployeeId>(
            row.get::<_, Option<String>>(15)?.as_deref(),
            "employee",
        )?,
        complaint_id: optional_id::<hragents_core::ids::ComplaintId>(
            row.get::<_, Option<String>>(16)?.as_deref(),
            "complaint",
        )?,
        message_id: optional_id::<hragents_core::ids::MessageId>(
            row.get::<_, Option<String>>(17)?.as_deref(),
            "message",
        )?,
        created_by: row.get(18)?,
        created_at: instant(row.get(19)?)?,
        sent_at: row.get::<_, Option<i64>>(20)?.map(instant).transpose()?,
        updated_at: instant(row.get(21)?)?,
    })
}

fn save_messaging_outbox_on(
    conn: &Connection,
    entry: &hragents_core::messaging::MessagingOutboxEntry,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO messaging_outbox
         (id, provider, channel, recipient_msisdn, sender_msisdn, purpose, template_id, body,
          status, provider_message_id, error, error_code, attempts, candidate_id, application_id,
          employee_id, complaint_id, message_id, created_by, created_at, sent_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status,
            provider_message_id=excluded.provider_message_id, error=excluded.error,
            error_code=excluded.error_code, attempts=excluded.attempts,
            sent_at=excluded.sent_at, updated_at=excluded.updated_at,
            message_id=excluded.message_id",
        params![
            entry.id.to_string(),
            entry.provider,
            entry.channel,
            entry.recipient_msisdn,
            entry.sender_msisdn,
            entry.purpose,
            entry.template_id,
            entry.body,
            entry.status.as_str(),
            entry.provider_message_id,
            entry.error,
            entry.error_code,
            i64::from(entry.attempts),
            entry.candidate_id.map(|id| id.to_string()),
            entry.application_id.map(|id| id.to_string()),
            entry.employee_id.map(|id| id.to_string()),
            entry.complaint_id.map(|id| id.to_string()),
            entry.message_id.map(|id| id.to_string()),
            entry.created_by,
            entry.created_at.millis(),
            entry.sent_at.map(|value| value.millis()),
            entry.updated_at.millis(),
        ],
    )?;
    Ok(())
}

fn leave_request_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LeaveRequest> {
    Ok(LeaveRequest {
        id: parse_id(&row.get::<_, String>(0)?, "leave_request")?,
        employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
        leave_type_id: parse_id(&row.get::<_, String>(2)?, "leave_type")?,
        start_date: parse_date(&row.get::<_, String>(3)?)?,
        end_date: parse_date(&row.get::<_, String>(4)?)?,
        days_x2: row.get(5)?,
        half_day_start: row.get::<_, i64>(6)? != 0,
        half_day_end: row.get::<_, i64>(7)? != 0,
        reason: row.get(8)?,
        status: parse_leave_status(&row.get::<_, String>(9)?)?,
        recorded_by: parse_id(&row.get::<_, String>(10)?, "operator")?,
        decided_by: optional_id::<OperatorId>(
            row.get::<_, Option<String>>(11)?.as_deref(),
            "operator",
        )?,
        decided_at: row.get::<_, Option<i64>>(12)?.map(instant).transpose()?,
        decision_note: row.get(13)?,
        attachment_document_id: row.get(14)?,
        created_at: instant(row.get(15)?)?,
    })
}

/// Case-insensitive LIKE pattern for substring search (wildcards in the
/// operator's query are escaped, then matched literally).
fn like_pattern(query: &str) -> String {
    let escaped = query
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// Bind a caller-supplied limit/offset without wrapping: `usize::MAX as i64`
/// is -1 in SQLite, which means "no limit" — a renderer-supplied limit must
/// never silently unbound a query.
fn sql_limit(limit: usize) -> i64 {
    limit.min(i64::MAX as usize) as i64
}

fn fts_query(input: &str) -> String {
    let terms: Vec<String> = input
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|term| term.len() >= 2)
        .map(|term| format!("\"{}\"", term.replace('"', "")))
        .collect();
    terms.join(" OR ")
}

fn json_err(error: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
}

fn optional_id<T: std::str::FromStr>(
    raw: Option<&str>,
    entity: &'static str,
) -> rusqlite::Result<Option<T>> {
    raw.map(|raw| parse_id(raw, entity)).transpose()
}

fn parse_id<T: std::str::FromStr>(raw: &str, entity: &'static str) -> rusqlite::Result<T> {
    raw.parse().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(StoreError::Corrupt(format!("invalid {entity} id {raw}"))),
        )
    })
}

fn parse_date(raw: &str) -> rusqlite::Result<BusinessDate> {
    BusinessDate::parse(raw).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(StoreError::Corrupt(error.to_string())),
        )
    })
}

fn instant(millis: i64) -> rusqlite::Result<UtcInstant> {
    UtcInstant::from_millis(millis).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Integer,
            Box::new(StoreError::Corrupt(error.to_string())),
        )
    })
}

macro_rules! enum_mapping {
    ($encode:ident, $decode:ident, $ty:ty, $($variant:path => $text:literal),+ $(,)?) => {
        #[allow(dead_code)]
        fn $encode(value: $ty) -> &'static str {
            match value {
                $($variant => $text,)+
            }
        }

        #[allow(dead_code)]
        fn $decode(raw: &str) -> rusqlite::Result<$ty> {
            match raw {
                $($text => Ok($variant),)+
                other => Err(rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(StoreError::Corrupt(format!("unknown enum value {other}"))),
                )),
            }
        }
    };
}

enum_mapping!(contract_kind, parse_contract_kind, ContractKind,
    ContractKind::Permanent => "permanent", ContractKind::FixedTerm => "fixed_term",
    ContractKind::Probation => "probation", ContractKind::Intern => "intern");
enum_mapping!(contract_status, parse_contract_status, ContractStatus,
    ContractStatus::Draft => "draft", ContractStatus::Active => "active",
    ContractStatus::Expired => "expired", ContractStatus::Terminated => "terminated");
enum_mapping!(onboarding_status, parse_onboarding_status, OnboardingStatus,
    OnboardingStatus::Draft => "draft", OnboardingStatus::InProgress => "in_progress",
    OnboardingStatus::Completed => "completed", OnboardingStatus::Cancelled => "cancelled");
enum_mapping!(step_status, parse_step_status, StepStatus,
    StepStatus::Pending => "pending", StepStatus::InProgress => "in_progress",
    StepStatus::Done => "done", StepStatus::Skipped => "skipped");
enum_mapping!(document_status, parse_document_status, DocumentStatus,
    DocumentStatus::Pending => "pending", DocumentStatus::Verified => "verified",
    DocumentStatus::Rejected => "rejected", DocumentStatus::Expired => "expired");
enum_mapping!(owner_type, parse_owner_type, DocumentOwnerType,
    DocumentOwnerType::Employee => "employee", DocumentOwnerType::Candidate => "candidate",
    DocumentOwnerType::Company => "company", DocumentOwnerType::PayrollRun => "payroll_run");
enum_mapping!(job_status, parse_job_status, JobStatus,
    JobStatus::Draft => "draft", JobStatus::Open => "open",
    JobStatus::Paused => "paused", JobStatus::Closed => "closed");
enum_mapping!(consent_status, parse_consent, ConsentStatus,
    ConsentStatus::Pending => "pending", ConsentStatus::Granted => "granted",
    ConsentStatus::Withdrawn => "withdrawn", ConsentStatus::Expired => "expired");
enum_mapping!(application_stage, parse_application_stage, ApplicationStage,
    ApplicationStage::Imported => "imported", ApplicationStage::Screening => "screening",
    ApplicationStage::Review => "review", ApplicationStage::Interview => "interview",
    ApplicationStage::Offer => "offer", ApplicationStage::Hired => "hired",
    ApplicationStage::Rejected => "rejected", ApplicationStage::Withdrawn => "withdrawn");
enum_mapping!(leave_status, parse_leave_status, LeaveStatus,
    LeaveStatus::Pending => "pending", LeaveStatus::Approved => "approved",
    LeaveStatus::Rejected => "rejected", LeaveStatus::Cancelled => "cancelled");
enum_mapping!(payroll_kind, parse_payroll_kind, PayrollKind,
    PayrollKind::Monthly => "monthly", PayrollKind::Thr => "thr",
    PayrollKind::Final => "final", PayrollKind::Adjustment => "adjustment");
enum_mapping!(run_status, parse_run_status, RunStatus,
    RunStatus::Draft => "draft", RunStatus::Computed => "computed",
    RunStatus::Approved => "approved", RunStatus::Cancelled => "cancelled",
    RunStatus::Superseded => "superseded");
enum_mapping!(approval_kind, parse_approval_kind, hragents_core::approvals::ApprovalKind,
    hragents_core::approvals::ApprovalKind::RejectionOverride => "rejection_override",
    hragents_core::approvals::ApprovalKind::PayrollSignOff => "payroll_sign_off",
    hragents_core::approvals::ApprovalKind::OfferApproval => "offer_approval",
    hragents_core::approvals::ApprovalKind::Erasure => "erasure",
    hragents_core::approvals::ApprovalKind::Leave => "leave",
    hragents_core::approvals::ApprovalKind::Document => "document",
    hragents_core::approvals::ApprovalKind::JobRequisition => "job_requisition",
    hragents_core::approvals::ApprovalKind::UserInterview => "user_interview");
enum_mapping!(approval_status, parse_approval_status, ApprovalStatus,
    ApprovalStatus::Open => "open", ApprovalStatus::Approved => "approved",
    ApprovalStatus::Rejected => "rejected", ApprovalStatus::Expired => "expired",
    ApprovalStatus::Cancelled => "cancelled");
enum_mapping!(priority, parse_priority, Priority,
    Priority::Low => "low", Priority::Normal => "normal",
    Priority::High => "high", Priority::Urgent => "urgent");
enum_mapping!(consent_state, parse_consent_state, ConsentState,
    ConsentState::Pending => "pending", ConsentState::Granted => "granted",
    ConsentState::Withdrawn => "withdrawn", ConsentState::Expired => "expired");
enum_mapping!(consent_purpose, parse_consent_purpose, ConsentPurpose,
    ConsentPurpose::Recruitment => "recruitment", ConsentPurpose::Employment => "employment",
    ConsentPurpose::Payroll => "payroll", ConsentPurpose::BackgroundCheck => "background_check",
    ConsentPurpose::Marketing => "marketing",
    ConsentPurpose::InterviewAiProcessing => "interview_ai_processing");
enum_mapping!(subject_type, parse_subject_type, SubjectType,
    SubjectType::Candidate => "candidate", SubjectType::Employee => "employee");
enum_mapping!(employment_status, parse_employment_status, EmploymentStatus,
    EmploymentStatus::Active => "active", EmploymentStatus::Probation => "probation",
    EmploymentStatus::Notice => "notice", EmploymentStatus::Exited => "exited");
enum_mapping!(cycle_status, parse_cycle_status, CycleStatus,
    CycleStatus::Draft => "draft", CycleStatus::Active => "active", CycleStatus::Closed => "closed");
enum_mapping!(assignment_status, parse_assignment_status, AssignmentStatus,
    AssignmentStatus::Pending => "pending", AssignmentStatus::Sent => "sent",
    AssignmentStatus::Submitted => "submitted", AssignmentStatus::Summarized => "summarized");
enum_mapping!(goal_status, parse_goal_status, GoalStatus,
    GoalStatus::Draft => "draft", GoalStatus::Active => "active",
    GoalStatus::Completed => "completed", GoalStatus::Cancelled => "cancelled");
enum_mapping!(offboarding_status, parse_offboarding_status, OffboardingStatus,
    OffboardingStatus::Draft => "draft", OffboardingStatus::InProgress => "in_progress",
    OffboardingStatus::Completed => "completed", OffboardingStatus::Cancelled => "cancelled");
enum_mapping!(offboarding_step_status, parse_offboarding_step_status, OffboardingStepStatus,
    OffboardingStepStatus::Pending => "pending", OffboardingStepStatus::InProgress => "in_progress",
    OffboardingStepStatus::Done => "done", OffboardingStepStatus::Skipped => "skipped");
enum_mapping!(document_request_status, parse_document_request_status, DocumentRequestStatus,
    DocumentRequestStatus::Requested => "requested", DocumentRequestStatus::Uploaded => "uploaded",
    DocumentRequestStatus::Verified => "verified", DocumentRequestStatus::Rejected => "rejected",
    DocumentRequestStatus::Cancelled => "cancelled");

fn parse_rate_kind(raw: &str) -> StoreResult<RateTableKind> {
    Ok(match raw {
        "bpjs_kesehatan" => RateTableKind::BpjsKesehatan,
        "bpjs_ketenagakerjaan_jht" => RateTableKind::BpjsKetenagakerjaanJht,
        "bpjs_ketenagakerjaan_jp" => RateTableKind::BpjsKetenagakerjaanJp,
        "bpjs_jkk" => RateTableKind::BpjsJkk,
        "bpjs_jkm" => RateTableKind::BpjsJkm,
        "pph21_ter" => RateTableKind::Pph21Ter,
        "pph21_ptkp" => RateTableKind::Pph21Ptkp,
        "pph21_annual" => RateTableKind::Pph21Annual,
        "overtime_premium" => RateTableKind::OvertimePremium,
        "thr_formula" => RateTableKind::ThrFormula,
        "severance_formula" => RateTableKind::SeveranceFormula,
        "minimum_wage" => RateTableKind::MinimumWage,
        other => return Err(StoreError::Corrupt(format!("unknown rate kind {other}"))),
    })
}

/// Run the payroll-run write on a connection that is already inside the
/// caller's unit of work. `Transaction` derefs to `Connection`, so this works
/// for both a transaction handle and a plain connection.
fn set_setting_on(
    conn: &Connection,
    key: &str,
    value: &serde_json::Value,
    now: UtcInstant,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![key, serde_json::to_string(value)?, now.millis()],
    )?;
    Ok(())
}

fn delete_setting_on(conn: &Connection, key: &str) -> StoreResult<()> {
    conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
    Ok(())
}

fn save_statutory_review_on(conn: &Connection, review: &StatutoryReview) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO statutory_reviews
         (id, subject_kind, subject_id, content_hash, reviewer_name, reviewer_firm,
          reviewer_reference, reviewed_on, scope, note, created_at, operator_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            review.id,
            review.subject_kind.as_str(),
            review.subject_id,
            review.content_hash,
            review.reviewer_name,
            review.reviewer_firm,
            review.reviewer_reference,
            review.reviewed_on.to_string(),
            review.scope.as_str(),
            review.note,
            review.created_at.millis(),
            review.operator_id.to_string(),
        ],
    )?;
    Ok(())
}

fn statutory_review_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StatutoryReview> {
    let subject_kind = match row.get::<_, String>(1)?.as_str() {
        "rate_table" => ReviewSubjectKind::RateTable,
        "policy" => ReviewSubjectKind::Policy,
        "payroll_run" => ReviewSubjectKind::PayrollRun,
        "annual_report" => ReviewSubjectKind::AnnualReport,
        other => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                1,
                rusqlite::types::Type::Text,
                Box::new(StoreError::Corrupt(format!(
                    "unknown review subject kind: {other}"
                ))),
            ));
        }
    };
    let scope = match row.get::<_, String>(8)?.as_str() {
        "rate_table" => ReviewScope::RateTable,
        "thr_policy" => ReviewScope::ThrPolicy,
        "final_settlement" => ReviewScope::FinalSettlement,
        "annual_pph21" => ReviewScope::AnnualPph21,
        other => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                8,
                rusqlite::types::Type::Text,
                Box::new(StoreError::Corrupt(format!(
                    "unknown review scope: {other}"
                ))),
            ));
        }
    };
    let reviewed_on = row.get::<_, String>(7)?;
    let reviewed_on = BusinessDate::parse(&reviewed_on).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            7,
            rusqlite::types::Type::Text,
            Box::new(StoreError::Corrupt(error.to_string())),
        )
    })?;
    let operator_id = row.get::<_, String>(11)?;
    let operator_id = operator_id.parse::<OperatorId>().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            11,
            rusqlite::types::Type::Text,
            Box::new(StoreError::Corrupt(error.to_string())),
        )
    })?;
    Ok(StatutoryReview {
        id: row.get(0)?,
        subject_kind,
        subject_id: row.get(2)?,
        content_hash: row.get(3)?,
        reviewer_name: row.get(4)?,
        reviewer_firm: row.get(5)?,
        reviewer_reference: row.get(6)?,
        reviewed_on,
        scope,
        note: row.get(9)?,
        created_at: instant(row.get(10)?)?,
        operator_id,
    })
}

fn save_rate_table_on(conn: &Connection, table: &RateTable) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO rate_tables
         (id, kind, effective_from, effective_to, verified, verified_by, verified_at, source_note)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(kind, effective_from) DO UPDATE SET effective_to=excluded.effective_to,
            verified=excluded.verified, verified_by=excluded.verified_by,
            verified_at=excluded.verified_at, source_note=excluded.source_note",
        params![
            table.id.to_string(),
            table.kind.as_str(),
            table.effective_from.to_string(),
            table.effective_to.map(|date| date.to_string()),
            i64::from(table.verified),
            table.verified_by,
            table.verified_at.map(|instant| instant.millis()),
            table.source_note,
        ],
    )?;
    let stored_id: String = conn.query_row(
        "SELECT id FROM rate_tables WHERE kind=?1 AND effective_from=?2",
        params![table.kind.as_str(), table.effective_from.to_string()],
        |row| row.get(0),
    )?;
    conn.execute(
        "DELETE FROM rate_entries WHERE table_id = ?1",
        params![stored_id],
    )?;
    for (position, entry) in table.entries.iter().enumerate() {
        conn.execute(
            "INSERT INTO rate_entries
             (table_id, position, entry_key, employee_share_bp, employer_share_bp, wage_cap_sen,
              flat_amount_sen, multiplier_bp, lower_bound_sen, upper_bound_sen, hours_per_month, note)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                stored_id,
                position as i64,
                entry.key,
                entry.employee_share_bp,
                entry.employer_share_bp,
                entry.wage_cap.map(|money| money.sen()),
                entry.flat_amount.map(|money| money.sen()),
                entry.multiplier_bp,
                entry.lower_bound.map(|money| money.sen()),
                entry.upper_bound.map(|money| money.sen()),
                entry.hours_per_month,
                entry.note,
            ],
        )?;
    }
    Ok(())
}

fn notification_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Notification> {
    Ok(Notification {
        id: row.get(0)?,
        dedupe_key: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        detail: row.get(4)?,
        due_on: row
            .get::<_, Option<String>>(5)?
            .as_deref()
            .map(parse_date)
            .transpose()?,
        severity: row.get(6)?,
        subject_type: row.get(7)?,
        subject_id: row.get(8)?,
        created_at: instant(row.get(9)?)?,
        read_at: row.get::<_, Option<i64>>(10)?.map(instant).transpose()?,
        dismissed_at: row.get::<_, Option<i64>>(11)?.map(instant).transpose()?,
        code: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        params: {
            let raw = row.get::<_, String>(13)?;
            serde_json::from_str(&raw).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    13,
                    rusqlite::types::Type::Text,
                    Box::new(StoreError::Corrupt(error.to_string())),
                )
            })?
        },
    })
}

fn loan_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<EmployeeLoan> {
    Ok(EmployeeLoan {
        id: parse_id(&row.get::<_, String>(0)?, "loan")?,
        employee_id: parse_id(&row.get::<_, String>(1)?, "employee")?,
        principal: Money::from_sen(row.get(2)?),
        monthly_installment: Money::from_sen(row.get(3)?),
        outstanding: Money::from_sen(row.get(4)?),
        start_date: parse_date(&row.get::<_, String>(5)?)?,
        status: match row.get::<_, String>(6)?.as_str() {
            "active" => LoanStatus::Active,
            "closed" => LoanStatus::Closed,
            other => {
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("unknown loan status {other}"),
                    )),
                ));
            }
        },
        note: row.get(7)?,
        created_at: instant(row.get(8)?)?,
        updated_at: instant(row.get(9)?)?,
    })
}

fn save_loan_on(conn: &Connection, loan: &EmployeeLoan) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO employee_loans
         (id, employee_id, principal_sen, monthly_installment_sen, outstanding_sen,
          start_date, status, note, created_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET outstanding_sen=excluded.outstanding_sen,
            status=excluded.status, note=excluded.note, updated_at=excluded.updated_at",
        params![
            loan.id.to_string(),
            loan.employee_id.to_string(),
            loan.principal.sen(),
            loan.monthly_installment.sen(),
            loan.outstanding.sen(),
            loan.start_date.to_string(),
            loan.status.as_str(),
            loan.note,
            loan.created_at.millis(),
            loan.updated_at.millis(),
        ],
    )?;
    Ok(())
}

fn loan_on(conn: &Connection, id: LoanId) -> StoreResult<EmployeeLoan> {
    conn.query_row(
        "SELECT id, employee_id, principal_sen, monthly_installment_sen, outstanding_sen,
                start_date, status, note, created_at, updated_at
         FROM employee_loans WHERE id = ?1",
        params![id.to_string()],
        loan_row,
    )
    .optional()?
    .ok_or_else(|| StoreError::NotFound {
        entity: "loan",
        id: id.to_string(),
    })
}

fn loans_on(conn: &Connection, employee_id: Option<EmployeeId>) -> StoreResult<Vec<EmployeeLoan>> {
    let (sql, parameter) = match employee_id {
        Some(id) => (
            "SELECT id, employee_id, principal_sen, monthly_installment_sen, outstanding_sen,
                    start_date, status, note, created_at, updated_at
             FROM employee_loans WHERE employee_id = ?1 ORDER BY start_date DESC, created_at DESC",
            Some(id.to_string()),
        ),
        None => (
            "SELECT id, employee_id, principal_sen, monthly_installment_sen, outstanding_sen,
                    start_date, status, note, created_at, updated_at
             FROM employee_loans ORDER BY start_date DESC, created_at DESC",
            None,
        ),
    };
    let mut statement = conn.prepare(sql)?;
    let rows = match parameter {
        Some(parameter) => statement.query_map(params![parameter], loan_row)?,
        None => statement.query_map([], loan_row)?,
    };
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn update_payroll_run_anomalies_on(
    conn: &Connection,
    run_id: PayrollRunId,
    anomalies: &[hragents_core::payroll::PayrollAnomaly],
) -> StoreResult<()> {
    let changed = conn.execute(
        "UPDATE payroll_runs SET anomalies_json = ?2 WHERE id = ?1",
        params![run_id.to_string(), serde_json::to_string(anomalies)?],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            entity: "payroll_run",
            id: run_id.to_string(),
        });
    }
    Ok(())
}

fn save_payroll_run_on(conn: &Connection, run: &PayrollRun) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO payroll_runs
         (id, kind, period, status, anomalies_json, totals_json, rate_table_ids_json,
          created_at, computed_at, approved_at, approved_by, supersede_reason,
          operator_inputs_json, computed_by, baseline_run_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, anomalies_json=excluded.anomalies_json,
            totals_json=excluded.totals_json, rate_table_ids_json=excluded.rate_table_ids_json,
            computed_at=excluded.computed_at, approved_at=excluded.approved_at,
            approved_by=excluded.approved_by, supersede_reason=excluded.supersede_reason,
            operator_inputs_json=excluded.operator_inputs_json,
            computed_by=COALESCE(excluded.computed_by, payroll_runs.computed_by),
            baseline_run_id=excluded.baseline_run_id",
        params![
            run.id.to_string(),
            payroll_kind(run.kind),
            run.period.to_string(),
            run_status(run.status),
            serde_json::to_string(&run.anomalies)?,
            serde_json::to_string(&run.totals)?,
            serde_json::to_string(&run.rate_table_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>())?,
            run.created_at.millis(),
            run.computed_at.map(|instant| instant.millis()),
            run.approved_at.map(|instant| instant.millis()),
            run.approved_by.map(|id| id.to_string()),
            run.supersede_reason,
            serde_json::to_string(&run.operator_inputs)?,
            run.computed_by.map(|id| id.to_string()),
            run.baseline_run_id.map(|id| id.to_string()),
        ],
    )?;
    conn.execute(
        "DELETE FROM payroll_lines WHERE run_id = ?1",
        params![run.id.to_string()],
    )?;
    for (position, line) in run.lines.iter().enumerate() {
        conn.execute(
            "INSERT INTO payroll_lines (run_id, employee_id, employee_name, line_json, position)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                run.id.to_string(),
                line.employee_id.to_string(),
                line.employee_name,
                serde_json::to_string(line)?,
                position as i64,
            ],
        )?;
    }
    Ok(())
}

fn save_approval_on(conn: &Connection, approval: &ApprovalRequest) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO approvals
         (id, kind, title, summary, subject_type, subject_id, status, priority, due_on,
          requested_by, created_at, decided_by, decided_at, decision_note)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, priority=excluded.priority,
            due_on=excluded.due_on, decided_by=excluded.decided_by,
            decided_at=excluded.decided_at, decision_note=excluded.decision_note",
        params![
            approval.id,
            approval_kind(approval.kind),
            approval.title,
            approval.summary,
            approval.subject_type,
            approval.subject_id,
            approval_status(approval.status),
            priority(approval.priority),
            approval.due_on.map(|date| date.to_string()),
            approval.requested_by.map(|id| id.to_string()),
            approval.created_at.millis(),
            approval.decided_by.map(|id| id.to_string()),
            approval.decided_at.map(|instant| instant.millis()),
            approval.decision_note,
        ],
    )?;
    Ok(())
}

fn list_approvals_on(conn: &Connection, open_only: bool) -> StoreResult<Vec<ApprovalRequest>> {
    let sql = if open_only {
        "SELECT id, kind, title, summary, subject_type, subject_id, status, priority, due_on,
                requested_by, created_at, decided_by, decided_at, decision_note
         FROM approvals WHERE status = 'open' ORDER BY
         CASE priority WHEN 'urgent' THEN 3 WHEN 'high' THEN 2 WHEN 'normal' THEN 1 ELSE 0 END DESC,
         due_on IS NULL, due_on, created_at"
    } else {
        "SELECT id, kind, title, summary, subject_type, subject_id, status, priority, due_on,
                requested_by, created_at, decided_by, decided_at, decision_note
         FROM approvals ORDER BY created_at DESC"
    };
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map([], |row| {
        Ok(ApprovalRequest {
            id: row.get(0)?,
            kind: parse_approval_kind(&row.get::<_, String>(1)?)?,
            title: row.get(2)?,
            summary: row.get(3)?,
            subject_type: row.get(4)?,
            subject_id: row.get(5)?,
            status: parse_approval_status(&row.get::<_, String>(6)?)?,
            priority: parse_priority(&row.get::<_, String>(7)?)?,
            due_on: row
                .get::<_, Option<String>>(8)?
                .as_deref()
                .map(parse_date)
                .transpose()?,
            requested_by: optional_id::<OperatorId>(
                row.get::<_, Option<String>>(9)?.as_deref(),
                "operator",
            )?,
            created_at: instant(row.get(10)?)?,
            decided_by: optional_id::<OperatorId>(
                row.get::<_, Option<String>>(11)?.as_deref(),
                "operator",
            )?,
            decided_at: row.get::<_, Option<i64>>(12)?.map(instant).transpose()?,
            decision_note: row.get(13)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn consent_record_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConsentRecord> {
    Ok(ConsentRecord {
        id: parse_id(&row.get::<_, String>(0)?, "consent")?,
        subject_type: parse_subject_type(&row.get::<_, String>(1)?)?,
        subject_id: row.get(2)?,
        purpose: parse_consent_purpose(&row.get::<_, String>(3)?)?,
        state: parse_consent_state(&row.get::<_, String>(4)?)?,
        source: row.get(5)?,
        granted_at: row.get::<_, Option<i64>>(6)?.map(instant).transpose()?,
        withdrawn_at: row.get::<_, Option<i64>>(7)?.map(instant).transpose()?,
        expires_on: row
            .get::<_, Option<String>>(8)?
            .as_deref()
            .map(parse_date)
            .transpose()?,
        note: row.get(9)?,
    })
}

fn save_interview_session_on(
    conn: &Connection,
    session: &hragents_core::interview::InterviewSession,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO interview_sessions
         (id, application_id, schedule_proposal_id, rubric_json, status,
          transcript_document_id, transcript_sha256, guide_json, evidence_json,
          summary_ai, summary_final, summary_confirmed_by, summary_confirmed_at,
          created_by, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(id) DO UPDATE SET application_id=excluded.application_id,
            schedule_proposal_id=excluded.schedule_proposal_id,
            rubric_json=excluded.rubric_json, status=excluded.status,
            transcript_document_id=excluded.transcript_document_id,
            transcript_sha256=excluded.transcript_sha256,
            guide_json=excluded.guide_json, evidence_json=excluded.evidence_json,
            summary_ai=excluded.summary_ai, summary_final=excluded.summary_final,
            summary_confirmed_by=excluded.summary_confirmed_by,
            summary_confirmed_at=excluded.summary_confirmed_at",
        params![
            session.id.to_string(),
            session.application_id.to_string(),
            session.schedule_proposal_id.map(|id| id.to_string()),
            session.rubric_json,
            session.status.as_str(),
            session.transcript_document_id.map(|id| id.to_string()),
            session.transcript_sha256,
            session.guide_json,
            session.evidence_json,
            session.summary_ai,
            session.summary_final,
            session.summary_confirmed_by.map(|id| id.to_string()),
            session.summary_confirmed_at.map(|instant| instant.millis()),
            session.created_by.to_string(),
            session.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn interview_session_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::interview::InterviewSession> {
    use hragents_core::interview::{InterviewSession, InterviewStatus};
    let status = match row.get::<_, String>(4)?.as_str() {
        "in_progress" => InterviewStatus::InProgress,
        "awaiting_ratings" => InterviewStatus::AwaitingRatings,
        "submitted" => InterviewStatus::Submitted,
        "debrief_confirmed" => InterviewStatus::DebriefConfirmed,
        _ => InterviewStatus::Scheduled,
    };
    Ok(InterviewSession {
        id: parse_id(&row.get::<_, String>(0)?, "interview_session")?,
        application_id: parse_id(&row.get::<_, String>(1)?, "application")?,
        schedule_proposal_id: row
            .get::<_, Option<String>>(2)?
            .as_deref()
            .map(|id| parse_id(id, "schedule"))
            .transpose()?,
        rubric_json: row.get(3)?,
        status,
        transcript_document_id: row
            .get::<_, Option<String>>(5)?
            .as_deref()
            .map(|id| parse_id(id, "document"))
            .transpose()?,
        transcript_sha256: row.get(6)?,
        guide_json: row.get(7)?,
        evidence_json: row.get(8)?,
        summary_ai: row.get(9)?,
        summary_final: row.get(10)?,
        summary_confirmed_by: row
            .get::<_, Option<String>>(11)?
            .as_deref()
            .map(|id| parse_id(id, "operator"))
            .transpose()?,
        summary_confirmed_at: row.get::<_, Option<i64>>(12)?.map(instant).transpose()?,
        created_by: parse_id(&row.get::<_, String>(13)?, "operator")?,
        created_at: instant(row.get(14)?)?,
    })
}

const INTERVIEW_SESSION_COLUMNS: &str = "id, application_id, schedule_proposal_id, rubric_json,
    status, transcript_document_id, transcript_sha256, guide_json, evidence_json,
    summary_ai, summary_final, summary_confirmed_by, summary_confirmed_at,
    created_by, created_at";

fn interview_session_on(
    conn: &Connection,
    id: hragents_core::ids::InterviewSessionId,
) -> StoreResult<Option<hragents_core::interview::InterviewSession>> {
    Ok(conn
        .query_row(
            &format!("SELECT {INTERVIEW_SESSION_COLUMNS} FROM interview_sessions WHERE id = ?1"),
            params![id.to_string()],
            interview_session_from_row,
        )
        .optional()?)
}

fn list_interview_sessions_on(
    conn: &Connection,
    application_id: ApplicationId,
) -> StoreResult<Vec<hragents_core::interview::InterviewSession>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {INTERVIEW_SESSION_COLUMNS} FROM interview_sessions
         WHERE application_id = ?1 ORDER BY created_at DESC"
    ))?;
    let rows = statement.query_map(
        params![application_id.to_string()],
        interview_session_from_row,
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn save_interview_scorecard_on(
    conn: &Connection,
    scorecard: &hragents_core::interview::InterviewScorecard,
) -> StoreResult<()> {
    use hragents_core::interview::ScorecardStatus;
    // Version is derived deterministically: one more than the highest
    // existing version for this (session, operator). Amendments therefore
    // always append a new row; the caller supersedes the prior submitted
    // row in the same transaction.
    let version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM interview_scorecards
         WHERE session_id = ?1 AND operator_id = ?2",
        params![
            scorecard.session_id.to_string(),
            scorecard.operator_id.to_string()
        ],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO interview_scorecards
         (id, session_id, operator_id, status, ratings_json, version, created_at, submitted_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            scorecard.id.to_string(),
            scorecard.session_id.to_string(),
            scorecard.operator_id.to_string(),
            match scorecard.status {
                ScorecardStatus::Draft => "draft",
                ScorecardStatus::Submitted => "submitted",
                ScorecardStatus::Superseded => "superseded",
            },
            serde_json::to_string(&scorecard.ratings)?,
            version,
            scorecard.created_at.millis(),
            scorecard.submitted_at.map(|instant| instant.millis()),
        ],
    )?;
    Ok(())
}

fn list_interview_scorecards_on(
    conn: &Connection,
    session_id: hragents_core::ids::InterviewSessionId,
) -> StoreResult<Vec<hragents_core::interview::InterviewScorecard>> {
    use hragents_core::interview::{InterviewScorecard, ScorecardStatus};
    let mut statement = conn.prepare(
        "SELECT id, session_id, operator_id, status, ratings_json, created_at, submitted_at
         FROM interview_scorecards WHERE session_id = ?1 ORDER BY created_at DESC",
    )?;
    let rows = statement.query_map(params![session_id.to_string()], |row| {
        let status = match row.get::<_, String>(3)?.as_str() {
            "submitted" => ScorecardStatus::Submitted,
            "superseded" => ScorecardStatus::Superseded,
            _ => ScorecardStatus::Draft,
        };
        Ok(InterviewScorecard {
            id: parse_id(&row.get::<_, String>(0)?, "interview_scorecard")?,
            session_id: parse_id(&row.get::<_, String>(1)?, "interview_session")?,
            operator_id: parse_id(&row.get::<_, String>(2)?, "operator")?,
            status,
            ratings: serde_json::from_str(&row.get::<_, String>(4)?).map_err(json_err)?,
            created_at: instant(row.get(5)?)?,
            submitted_at: row.get::<_, Option<i64>>(6)?.map(instant).transpose()?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn execute_erasure_on(
    conn: &Connection,
    request: &mut hragents_core::compliance::ErasureRequest,
    executed_by: OperatorId,
    hold: Option<&hragents_core::compliance::RetentionHold>,
) -> StoreResult<hragents_core::compliance::ErasurePlan> {
    use hragents_core::compliance::SubjectType;
    let today = BusinessDate::today();
    let now = UtcInstant::now();
    let plan = request
        .execute(executed_by, hold, today, now)
        .map_err(StoreError::Domain)?;
    // Capture identity needles BEFORE the subject row is purged/anonymized:
    // chat bodies, the rolling summary, and approval titles can embed the
    // subject's name/id long after the subject row itself is gone.
    let subject_name: Option<String> = match request.subject_type {
        SubjectType::Candidate => conn
            .query_row(
                "SELECT full_name FROM candidates WHERE id = ?1",
                params![request.subject_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten(),
        SubjectType::Employee => conn
            .query_row(
                "SELECT full_name FROM employees WHERE id = ?1",
                params![request.subject_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten(),
    };
    let subject_email: Option<String> = match request.subject_type {
        SubjectType::Candidate => conn
            .query_row(
                "SELECT email FROM candidates WHERE id = ?1",
                params![request.subject_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten(),
        SubjectType::Employee => conn
            .query_row(
                "SELECT email FROM employees WHERE id = ?1",
                params![request.subject_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten(),
    };
    let subject_phone: Option<String> = match request.subject_type {
        SubjectType::Candidate => conn
            .query_row(
                "SELECT phone FROM candidates WHERE id = ?1",
                params![request.subject_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten(),
        SubjectType::Employee => conn
            .query_row(
                "SELECT phone FROM employees WHERE id = ?1",
                params![request.subject_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten(),
    };
    let subject_applications: Vec<String> = match request.subject_type {
        SubjectType::Candidate => {
            let mut statement =
                conn.prepare("SELECT id FROM applications WHERE candidate_id = ?1")?;
            let rows =
                statement.query_map(params![request.subject_id], |row| row.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row?);
            }
            ids
        }
        SubjectType::Employee => Vec::new(),
    };
    match request.subject_type {
        SubjectType::Candidate => {
            let _: CandidateId = request
                .subject_id
                .parse()
                .map_err(|_| StoreError::Corrupt("invalid candidate id".into()))?;
            // Purge order respects FKs: documents/links, messages, feedback, then candidate.
            // Documents are deleted by link AND by ownership: offer letters
            // and other vault files owned by the candidate but never linked
            // into candidate_documents must not survive as orphan rows
            // (their blobs are queued for deletion by the command layer).
            conn.execute(
                "DELETE FROM documents WHERE id IN
                 (SELECT document_id FROM candidate_documents WHERE candidate_id = ?1)
                 OR (owner_type = 'candidate' AND owner_id = ?1)",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM candidate_documents WHERE candidate_id = ?1",
                params![request.subject_id],
            )?;
            // Batch-intake provenance rows naming this candidate (filename,
            // sha256, ids) go with the candidate.
            conn.execute(
                "DELETE FROM import_batch_items WHERE candidate_id = ?1
                 OR application_id IN (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM candidate_communications WHERE candidate_id = ?1",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM feedback_reports WHERE application_id IN
                 (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            // Interview sessions/scorecards (incl. transcripts' metadata)
            // are deleted explicitly before applications so nothing about
            // the interview survives erasure; the encrypted transcript
            // blob goes with candidate_documents above.
            conn.execute(
                "DELETE FROM interview_scorecards WHERE session_id IN
                 (SELECT id FROM interview_sessions WHERE application_id IN
                  (SELECT id FROM applications WHERE candidate_id = ?1))",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM interview_sessions WHERE application_id IN
                 (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM consents WHERE subject_type = 'candidate' AND subject_id = ?1",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM evaluations WHERE application_id IN
                 (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            // Psychotes/final-review assessments carry candidate notes and
            // payloads keyed by application id (no FK cascade).
            conn.execute(
                "DELETE FROM assessments WHERE application_id IN
                 (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            // Outbox rows hold recipient addresses + full bodies: sweep rows
            // addressed to the candidate and rows linked to their messages
            // (messages are deleted just above).
            conn.execute(
                "DELETE FROM email_outbox WHERE message_id IN
                 (SELECT id FROM candidate_communications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            if let Some(email) = subject_email
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                conn.execute(
                    "DELETE FROM email_outbox WHERE lower(to_address) = lower(?1)",
                    params![email],
                )?;
            }
            // Chat-messaging outbox rows carry phone numbers + bodies:
            // sweep rows linked to the candidate and their applications.
            conn.execute(
                "DELETE FROM messaging_outbox WHERE candidate_id = ?1
                 OR application_id IN (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            if let Some(phone) = subject_phone
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                for candidate_form in phone_variants(phone) {
                    conn.execute(
                        "DELETE FROM messaging_outbox WHERE recipient_msisdn = ?1",
                        params![candidate_form.clone()],
                    )?;
                    conn.execute(
                        "DELETE FROM messaging_opt_outs WHERE msisdn = ?1",
                        params![candidate_form],
                    )?;
                }
            }
            // Async candidate interview sessions + answers.
            conn.execute(
                "DELETE FROM candidate_interview_answers WHERE session_id IN
                 (SELECT id FROM candidate_interview_sessions
                  WHERE candidate_id = ?1
                     OR application_id IN (SELECT id FROM applications WHERE candidate_id = ?1))",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM candidate_interview_sessions
                 WHERE candidate_id = ?1
                    OR application_id IN (SELECT id FROM applications WHERE candidate_id = ?1)",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM applications WHERE candidate_id = ?1",
                params![request.subject_id],
            )?;
            conn.execute(
                "DELETE FROM candidates WHERE id = ?1",
                params![request.subject_id],
            )?;
        }
        SubjectType::Employee => {
            // Employees keep their row (payroll history is statutory), but
            // direct identity and contact details are cleared.
            let employee_id: EmployeeId = request
                .subject_id
                .parse()
                .map_err(|_| StoreError::Corrupt("invalid employee id".into()))?;
            anonymize_employee_on(conn, employee_id, subject_email.as_deref(), now)?;
        }
    }
    // Approvals naming the subject die with it (rejection-override titles
    // embed the candidate's full name; subject_id points at applications
    // that no longer exist).
    for application_id in &subject_applications {
        conn.execute(
            "DELETE FROM approvals WHERE subject_type = 'application' AND subject_id = ?1",
            params![application_id],
        )?;
    }
    if matches!(request.subject_type, SubjectType::Candidate) {
        conn.execute(
            "DELETE FROM approvals WHERE subject_type = 'candidate' AND subject_id = ?1",
            params![request.subject_id],
        )?;
    }
    // Chat history/summary sweep: bodies and summaries mentioning the
    // subject are deleted (messages) or dropped (summary columns) so an
    // erased identity does not linger in Ask memory until retention purge.
    let mut needles: Vec<String> = vec![request.subject_id.clone()];
    if let Some(name) = subject_name.filter(|name| name.trim().len() >= 3) {
        needles.push(name);
    }
    for needle in &needles {
        let escaped = needle
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        conn.execute(
            "DELETE FROM chat_messages WHERE body LIKE ?1 ESCAPE '\\'",
            params![pattern],
        )?;
        conn.execute(
            "UPDATE chat_conversations SET summary_text = NULL, summary_through_id = NULL
             WHERE summary_text LIKE ?1 ESCAPE '\\'",
            params![pattern],
        )?;
    }
    save_erasure_request_on(conn, request)?;
    Ok(plan)
}

fn save_employee_archive_on(conn: &Connection, archive: &EmployeeArchiveRecord) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO employee_archives
         (id, employee_id, archive_name, archive_sha256, format_version, created_at, operator_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            archive.id,
            archive.employee_id,
            archive.archive_name,
            archive.archive_sha256,
            archive.format_version,
            archive.created_at.millis(),
            archive.operator_id.to_string(),
        ],
    )?;
    Ok(())
}

fn save_retention_policy_on(
    conn: &Connection,
    policy: &hragents_core::compliance::RetentionPolicy,
) -> StoreResult<()> {
    use hragents_core::compliance::RetentionAction;
    let action = match policy.action {
        RetentionAction::Purge => "purge",
        RetentionAction::Anonymize => "anonymize",
        RetentionAction::Archive => "archive",
    };
    conn.execute(
        "INSERT INTO retention_policies (id, record_type, retention_months, action, legal_basis, active)
         VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET record_type=excluded.record_type,
            retention_months=excluded.retention_months, action=excluded.action,
            legal_basis=excluded.legal_basis, active=excluded.active",
        params![
            policy.id,
            policy.record_type,
            policy.retention_months,
            action,
            policy.legal_basis,
            i64::from(policy.active),
        ],
    )?;
    Ok(())
}

fn save_offboarding_plan_on(conn: &Connection, plan: &OffboardingPlan) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO offboarding_plans
         (id, employee_id, status, last_day, final_pay_run_id, created_at, completed_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, last_day=excluded.last_day,
            final_pay_run_id=excluded.final_pay_run_id, completed_at=excluded.completed_at",
        params![
            plan.id.to_string(),
            plan.employee_id.to_string(),
            offboarding_status(plan.status),
            plan.last_day.to_string(),
            plan.final_pay_run_id.map(|id| id.to_string()),
            plan.created_at.millis(),
            plan.completed_at.map(|instant| instant.millis()),
        ],
    )?;
    for (position, step) in plan.steps.iter().enumerate() {
        conn.execute(
            "INSERT INTO offboarding_steps
             (plan_id, step_key, title, owner, status, completed_at, notes, position)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(plan_id, step_key) DO UPDATE SET title=excluded.title,
                owner=excluded.owner, status=excluded.status, completed_at=excluded.completed_at,
                notes=excluded.notes, position=excluded.position",
            params![
                plan.id.to_string(),
                step.key,
                step.title,
                step.owner,
                offboarding_step_status(step.status),
                step.completed_at.map(|instant| instant.millis()),
                step.notes,
                position as i64,
            ],
        )?;
    }
    Ok(())
}

fn anonymize_employee_on(
    conn: &Connection,
    employee_id: EmployeeId,
    old_email: Option<&str>,
    now: UtcInstant,
) -> StoreResult<()> {
    let old_phone: Option<String> = conn
        .query_row(
            "SELECT phone FROM employees WHERE id = ?1",
            params![employee_id.to_string()],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let changed = conn.execute(
        "UPDATE employees
            SET full_name = 'Anonymized employee ' || substr(id, 1, 8),
                preferred_name = NULL,
                email = NULL,
                phone = NULL,
                manager_id = NULL,
                birth_date = NULL,
                npwp = NULL,
                bank_name = NULL,
                bank_account = NULL,
                bpjs_kesehatan_no = NULL,
                bpjs_ketenagakerjaan_no = NULL,
                status = 'exited',
                updated_at = ?1,
                version = version + 1
          WHERE id = ?2",
        params![now.millis(), employee_id.to_string()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            entity: "employee",
            id: employee_id.to_string(),
        });
    }
    conn.execute(
        "DELETE FROM documents WHERE owner_type = 'employee' AND owner_id = ?1",
        params![employee_id.to_string()],
    )?;
    // Portal/complaint/email PII linked to the anonymized employee: PIN
    // hashes, geolocation punches, complaint threads (including anonymous
    // ones, still linked by employee_id), and outbound email rows addressed
    // to the old address.
    let employee_raw = employee_id.to_string();
    conn.execute(
        "DELETE FROM employee_portal_credentials WHERE employee_id = ?1",
        params![employee_raw],
    )?;
    conn.execute(
        "DELETE FROM portal_punches WHERE employee_id = ?1",
        params![employee_raw],
    )?;
    conn.execute(
        "DELETE FROM complaint_messages WHERE complaint_id IN
         (SELECT id FROM complaints WHERE employee_id = ?1)",
        params![employee_raw],
    )?;
    conn.execute(
        "DELETE FROM complaints WHERE employee_id = ?1",
        params![employee_raw],
    )?;
    if let Some(email) = old_email.map(str::trim).filter(|value| !value.is_empty()) {
        conn.execute(
            "DELETE FROM email_outbox WHERE lower(to_address) = lower(?1)",
            params![email],
        )?;
    }
    conn.execute(
        "DELETE FROM messaging_outbox WHERE employee_id = ?1",
        params![employee_raw],
    )?;
    if let Some(phone) = old_phone
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        for candidate_form in phone_variants(phone) {
            conn.execute(
                "DELETE FROM messaging_outbox WHERE recipient_msisdn = ?1",
                params![candidate_form.clone()],
            )?;
            conn.execute(
                "DELETE FROM messaging_opt_outs WHERE msisdn = ?1",
                params![candidate_form],
            )?;
        }
    }
    Ok(())
}

/// Raw + E.164-normalized forms of a phone number, so a stored MSISDN
/// matches whether it was persisted raw or normalized (deduplicated).
fn phone_variants(raw: &str) -> Vec<String> {
    let mut forms = vec![raw.trim().to_owned()];
    if let Ok(normalized) = hragents_core::messaging::normalize_msisdn(raw)
        && !forms.contains(&normalized)
    {
        forms.push(normalized);
    }
    forms
}

fn save_employee_on(conn: &Connection, employee: &Employee) -> StoreResult<()> {
    employee.validate()?;
    let changed = conn.execute(
        "INSERT INTO employees
         (id, employee_no, full_name, preferred_name, email, phone, job_title, org_unit,
          manager_id, status, hire_date, end_date, birth_date, ptkp_status, dependents,
          jkk_risk_class, npwp, bank_name, bank_account, bpjs_kesehatan_no,
          bpjs_ketenagakerjaan_no, created_at, updated_at, version, shift_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)
         ON CONFLICT(id) DO UPDATE SET
            employee_no=excluded.employee_no, full_name=excluded.full_name,
            preferred_name=excluded.preferred_name, email=excluded.email, phone=excluded.phone,
            job_title=excluded.job_title, org_unit=excluded.org_unit, manager_id=excluded.manager_id,
            status=excluded.status, hire_date=excluded.hire_date, end_date=excluded.end_date,
            birth_date=excluded.birth_date, ptkp_status=excluded.ptkp_status,
            dependents=excluded.dependents, jkk_risk_class=excluded.jkk_risk_class,
            npwp=excluded.npwp, bank_name=excluded.bank_name, bank_account=excluded.bank_account,
            bpjs_kesehatan_no=excluded.bpjs_kesehatan_no,
            bpjs_ketenagakerjaan_no=excluded.bpjs_ketenagakerjaan_no,
            shift_id=excluded.shift_id,
            updated_at=excluded.updated_at, version=excluded.version
         WHERE employees.version + 1 = excluded.version",
        params![
            employee.id.to_string(),
            employee.employee_no,
            employee.full_name,
            employee.preferred_name,
            employee.email,
            employee.phone,
            employee.job_title,
            employee.org_unit,
            employee.manager_id.map(|id| id.to_string()),
            employee.status.as_str(),
            employee.hire_date.to_string(),
            employee.end_date.map(|date| date.to_string()),
            employee.birth_date.map(|date| date.to_string()),
            employee.ptkp_status,
            employee.dependents,
            employee.jkk_risk_class,
            employee.npwp,
            employee.bank_name,
            employee.bank_account,
            employee.bpjs_kesehatan_no,
            employee.bpjs_ketenagakerjaan_no,
            employee.created_at.millis(),
            employee.updated_at.millis(),
            employee.version,
            employee.shift_id.map(|id| id.to_string()),
        ],
    )?;
    if changed == 0 {
        return Err(StoreError::Conflict {
            entity: "employee",
            id: employee.id.to_string(),
        });
    }
    Ok(())
}

fn save_compensation_on(conn: &Connection, compensation: &Compensation) -> StoreResult<()> {
    compensation.validate()?;
    conn.execute(
        "INSERT INTO compensation
         (id, employee_id, effective_from, base_salary_sen, fixed_allowances_sen,
          variable_allowances_sen, currency, created_at, created_by)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(employee_id, effective_from) DO UPDATE SET
            base_salary_sen=excluded.base_salary_sen,
            fixed_allowances_sen=excluded.fixed_allowances_sen,
            variable_allowances_sen=excluded.variable_allowances_sen,
            currency=excluded.currency, created_at=excluded.created_at,
            created_by=excluded.created_by",
        params![
            compensation.id.to_string(),
            compensation.employee_id.to_string(),
            compensation.effective_from.to_string(),
            compensation.base_salary.sen(),
            compensation.fixed_allowances.sen(),
            compensation.variable_allowances.sen(),
            compensation.currency,
            compensation.created_at.millis(),
            compensation.created_by,
        ],
    )?;
    Ok(())
}

fn save_contract_on(conn: &Connection, contract: &Contract) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO contracts (id, employee_id, kind, start_date, end_date, status, document_id, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, start_date=excluded.start_date,
            end_date=excluded.end_date, status=excluded.status, document_id=excluded.document_id",
        params![
            contract.id.to_string(),
            contract.employee_id.to_string(),
            contract_kind(contract.kind),
            contract.start_date.to_string(),
            contract.end_date.map(|date| date.to_string()),
            contract_status(contract.status),
            contract.document_id.map(|id| id.to_string()),
            contract.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn save_job_on(conn: &Connection, job: &Job) -> StoreResult<()> {
    let rubric_json: Option<String> = job
        .rubric_id
        .as_ref()
        .map(|id| serde_json::to_string(id).map_err(StoreError::from))
        .transpose()?;
    conn.execute(
        "INSERT INTO jobs (id, title, org_unit, location, employment_type, status, openings, rubric_json, created_at,
            description, requisition_no, requested_by, justification, approved_by, approved_at,
            posting_channels_json, fad_required_majors_json, fad_min_gpa_centi,
            fad_min_experience_months, fad_min_accreditation, expires_on)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)
         ON CONFLICT(id) DO UPDATE SET title=excluded.title, org_unit=excluded.org_unit,
            location=excluded.location, employment_type=excluded.employment_type,
            status=excluded.status, openings=excluded.openings, rubric_json=excluded.rubric_json,
            description=excluded.description, requisition_no=excluded.requisition_no,
            requested_by=excluded.requested_by, justification=excluded.justification,
            approved_by=excluded.approved_by, approved_at=excluded.approved_at,
            posting_channels_json=excluded.posting_channels_json,
            fad_required_majors_json=excluded.fad_required_majors_json,
            fad_min_gpa_centi=excluded.fad_min_gpa_centi,
            fad_min_experience_months=excluded.fad_min_experience_months,
            fad_min_accreditation=excluded.fad_min_accreditation,
            expires_on=excluded.expires_on",
        params![
            job.id.to_string(),
            job.title,
            job.org_unit,
            job.location,
            job.employment_type,
            job_status(job.status),
            job.openings,
            rubric_json,
            job.created_at.millis(),
            job.description,
            job.requisition_no,
            job.requested_by,
            job.justification,
            job.approved_by.map(|id| id.to_string()),
            job.approved_at.map(|instant| instant.millis()),
            serde_json::to_string(&job.posting_channels)?,
            serde_json::to_string(&job.fad_required_majors)?,
            job.fad_min_gpa_centi,
            job.fad_min_experience_months,
            job.fad_min_accreditation,
            job.expires_on.map(|date| date.to_string()),
        ],
    )?;
    Ok(())
}

fn save_job_rubric_on(conn: &Connection, job_id: JobId, rubric: &Rubric) -> StoreResult<()> {
    rubric.validate()?;
    let json = serde_json::to_string(rubric)?;
    let changed = conn.execute(
        "UPDATE jobs SET rubric_json = ?1 WHERE id = ?2",
        params![json, job_id.to_string()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            entity: "job",
            id: job_id.to_string(),
        });
    }
    Ok(())
}

fn save_policy_document_on(conn: &Connection, doc: &PolicyDocument) -> StoreResult<()> {
    if doc.slug.trim().len() < 2 {
        return Err(StoreError::Domain(DomainError::validation(
            "E_POLICY_SLUG",
            "policy slug must be at least 2 characters",
        )));
    }
    if doc.title.trim().is_empty() {
        return Err(StoreError::Domain(DomainError::validation(
            "E_POLICY_TITLE",
            "policy title is required",
        )));
    }
    if doc.body.trim().len() < 10 {
        return Err(StoreError::Domain(DomainError::validation(
            "E_POLICY_BODY",
            "policy body needs at least 10 characters",
        )));
    }
    conn.execute(
        "INSERT INTO policy_documents (slug, title, body, effective_from, owner)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(slug) DO UPDATE SET title=excluded.title, body=excluded.body,
            effective_from=excluded.effective_from, owner=excluded.owner",
        params![
            doc.slug.trim().to_lowercase(),
            doc.title.trim(),
            doc.body,
            doc.effective_from.map(|d| d.to_string()),
            doc.owner,
        ],
    )?;
    Ok(())
}

fn delete_policy_document_on(conn: &Connection, slug: &str) -> StoreResult<()> {
    let changed = conn.execute(
        "DELETE FROM policy_documents WHERE slug = ?1",
        params![slug.trim().to_lowercase()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            entity: "policy_document",
            id: slug.to_owned(),
        });
    }
    Ok(())
}

fn save_onboarding_plan_on(conn: &Connection, plan: &OnboardingPlan) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO onboarding_plans (id, employee_id, template_name, status, created_at, completed_at)
         VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET template_name=excluded.template_name,
            status=excluded.status, completed_at=excluded.completed_at",
        params![
            plan.id.to_string(),
            plan.employee_id.to_string(),
            plan.template_name,
            onboarding_status(plan.status),
            plan.created_at.millis(),
            plan.completed_at.map(|instant| instant.millis()),
        ],
    )?;
    for (position, step) in plan.steps.iter().enumerate() {
        conn.execute(
            "INSERT INTO onboarding_steps
             (plan_id, step_key, title, category, required, status, due_date, completed_at,
              completed_by, document_request_id, notes, position)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(plan_id, step_key) DO UPDATE SET title=excluded.title,
                category=excluded.category, required=excluded.required, status=excluded.status,
                due_date=excluded.due_date, completed_at=excluded.completed_at,
                completed_by=excluded.completed_by,
                document_request_id=excluded.document_request_id, notes=excluded.notes,
                position=excluded.position",
            params![
                plan.id.to_string(),
                step.key,
                step.title,
                step.category,
                i64::from(step.required),
                step_status(step.status),
                step.due_date.map(|date| date.to_string()),
                step.completed_at.map(|instant| instant.millis()),
                step.completed_by,
                step.document_request_id,
                step.notes,
                position as i64,
            ],
        )?;
    }
    Ok(())
}

fn save_candidate_on(conn: &Connection, candidate: &Candidate) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO candidates (id, full_name, email, phone, source, headline, location, consent, created_at,
            major, university, accreditation, gpa_centi, experience_months, address)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(id) DO UPDATE SET full_name=excluded.full_name, email=excluded.email,
            phone=excluded.phone, source=excluded.source, headline=excluded.headline,
            location=excluded.location, consent=excluded.consent,
            major=excluded.major, university=excluded.university,
            accreditation=excluded.accreditation, gpa_centi=excluded.gpa_centi,
            experience_months=excluded.experience_months, address=excluded.address",
        params![
            candidate.id.to_string(),
            candidate.full_name,
            candidate.email,
            candidate.phone,
            candidate.source,
            candidate.headline,
            candidate.location,
            consent_status(candidate.consent),
            candidate.created_at.millis(),
            candidate.major,
            candidate.university,
            candidate.accreditation,
            candidate.gpa_centi,
            candidate.experience_months,
            candidate.address,
        ],
    )?;
    conn.execute(
        "DELETE FROM candidate_documents WHERE candidate_id = ?1",
        params![candidate.id.to_string()],
    )?;
    for document_id in &candidate.document_ids {
        conn.execute(
            "INSERT OR IGNORE INTO candidate_documents (candidate_id, document_id) VALUES (?1,?2)",
            params![candidate.id.to_string(), document_id.to_string()],
        )?;
    }
    Ok(())
}

fn save_evaluation_on(conn: &Connection, evaluation: &Evaluation) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO evaluations
         (id, application_id, rubric_id, dimension_scores_json, overall_bp, sigma_bp, runs,
          evidence_json, flags_json, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET dimension_scores_json=excluded.dimension_scores_json,
            overall_bp=excluded.overall_bp, sigma_bp=excluded.sigma_bp, runs=excluded.runs,
            evidence_json=excluded.evidence_json, flags_json=excluded.flags_json",
        params![
            evaluation.id.to_string(),
            evaluation.application_id.to_string(),
            evaluation.rubric_id,
            serde_json::to_string(&evaluation.dimension_scores)?,
            evaluation.overall_bp,
            evaluation.sigma_bp,
            evaluation.runs as i64,
            serde_json::to_string(&evaluation.evidence)?,
            serde_json::to_string(&evaluation.flags)?,
            evaluation.created_at.millis(),
        ],
    )?;
    Ok(())
}

fn save_application_on(conn: &Connection, application: &Application) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO applications (id, candidate_id, job_id, stage, priority, created_at, updated_at, rejection_reason, rejected_by, talent_pool)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET stage=excluded.stage, priority=excluded.priority,
            updated_at=excluded.updated_at, rejection_reason=excluded.rejection_reason,
            rejected_by=excluded.rejected_by, talent_pool=excluded.talent_pool",
        params![
            application.id.to_string(),
            application.candidate_id.to_string(),
            application.job_id.to_string(),
            application.stage.as_str(),
            application.priority,
            application.created_at.millis(),
            application.updated_at.millis(),
            application.rejection_reason,
            application.rejected_by.map(|id| id.to_string()),
            i64::from(application.talent_pool),
        ],
    )?;
    Ok(())
}

fn save_consent_on(conn: &Connection, consent: &ConsentRecord) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO consents
         (id, subject_type, subject_id, purpose, state, source, granted_at, withdrawn_at, expires_on, note)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET state=excluded.state, granted_at=excluded.granted_at,
            withdrawn_at=excluded.withdrawn_at, expires_on=excluded.expires_on, note=excluded.note",
        params![
            consent.id.to_string(),
            subject_type(consent.subject_type),
            consent.subject_id,
            consent_purpose(consent.purpose),
            consent_state(consent.state),
            consent.source,
            consent.granted_at.map(|instant| instant.millis()),
            consent.withdrawn_at.map(|instant| instant.millis()),
            consent.expires_on.map(|date| date.to_string()),
            consent.note,
        ],
    )?;
    Ok(())
}

fn save_document_on(conn: &Connection, document: &Document, storage_path: &str) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO documents
         (id, owner_type, owner_id, filename, mime_type, sha256, size_bytes, storage_path,
          status, expires_on, uploaded_at, verified_at, verified_by, rejection_reason, tags_json)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, expires_on=excluded.expires_on,
            verified_at=excluded.verified_at, verified_by=excluded.verified_by,
            rejection_reason=excluded.rejection_reason, tags_json=excluded.tags_json,
            storage_path=excluded.storage_path",
        params![
            document.id.to_string(),
            owner_type(document.owner_type),
            document.owner_id,
            document.filename,
            document.mime_type,
            document.sha256,
            document.size_bytes,
            storage_path,
            document_status(document.status),
            document.expires_on.map(|date| date.to_string()),
            document.uploaded_at.millis(),
            document.verified_at.map(|instant| instant.millis()),
            document.verified_by,
            document.rejection_reason,
            serde_json::to_string(&document.tags)?,
        ],
    )?;
    Ok(())
}

fn save_document_request_on(conn: &Connection, request: &DocumentRequest) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO document_requests
         (id, employee_id, document_type, status, requested_at, due_on, document_id, note)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, due_on=excluded.due_on,
            document_id=excluded.document_id, note=excluded.note",
        params![
            request.id.to_string(),
            request.employee_id.to_string(),
            request.document_type,
            document_request_status(request.status),
            request.requested_at.millis(),
            request.due_on.map(|date| date.to_string()),
            request.document_id.map(|id| id.to_string()),
            request.note,
        ],
    )?;
    Ok(())
}

fn save_message_template_on(
    conn: &Connection,
    template: &hragents_core::hiring_comms::MessageTemplate,
) -> StoreResult<()> {
    use hragents_core::hiring_comms::{MessageChannel, MessageKind};
    let kind = match template.kind {
        MessageKind::Rejection => "rejection",
        MessageKind::Offer => "offer",
        MessageKind::Interview => "interview",
        MessageKind::Update => "update",
    };
    let channel = match template.channel {
        MessageChannel::Email => "email",
        MessageChannel::Whatsapp => "whatsapp",
        MessageChannel::Phone => "phone",
        MessageChannel::Note => "note",
    };
    conn.execute(
        "INSERT INTO message_templates (id, name, kind, channel, subject, body, created_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, kind=excluded.kind,
            channel=excluded.channel, subject=excluded.subject, body=excluded.body,
            updated_at=excluded.updated_at",
        params![
            template.id.to_string(),
            template.name,
            kind,
            channel,
            template.subject,
            template.body,
            template.created_at.millis(),
            template.updated_at.millis(),
        ],
    )?;
    Ok(())
}

fn message_template_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<hragents_core::hiring_comms::MessageTemplate> {
    use hragents_core::hiring_comms::{MessageChannel, MessageKind};
    Ok(hragents_core::hiring_comms::MessageTemplate {
        id: parse_id(&row.get::<_, String>(0)?, "message_template")?,
        name: row.get(1)?,
        kind: match row.get::<_, String>(2)?.as_str() {
            "rejection" => MessageKind::Rejection,
            "offer" => MessageKind::Offer,
            "interview" => MessageKind::Interview,
            _ => MessageKind::Update,
        },
        channel: match row.get::<_, String>(3)?.as_str() {
            "whatsapp" => MessageChannel::Whatsapp,
            "phone" => MessageChannel::Phone,
            "note" => MessageChannel::Note,
            _ => MessageChannel::Email,
        },
        subject: row.get(4)?,
        body: row.get(5)?,
        created_at: instant(row.get(6)?)?,
        updated_at: instant(row.get(7)?)?,
    })
}

fn list_message_templates_on(
    conn: &Connection,
) -> StoreResult<Vec<hragents_core::hiring_comms::MessageTemplate>> {
    let mut statement = conn.prepare(
        "SELECT id, name, kind, channel, subject, body, created_at, updated_at
         FROM message_templates ORDER BY lower(name)",
    )?;
    let rows = statement.query_map([], message_template_from_row)?;
    let mut templates = Vec::new();
    for row in rows {
        templates.push(row?);
    }
    Ok(templates)
}

fn delete_message_template_on(
    conn: &Connection,
    id: hragents_core::ids::MessageTemplateId,
) -> StoreResult<bool> {
    let changed = conn.execute(
        "DELETE FROM message_templates WHERE id = ?1",
        params![id.to_string()],
    )?;
    Ok(changed > 0)
}

fn save_offer_on(conn: &Connection, offer: &hragents_core::hiring_comms::Offer) -> StoreResult<()> {
    use hragents_core::hiring_comms::OfferStatus;
    let status = match offer.status {
        OfferStatus::Draft => "draft",
        OfferStatus::Approved => "approved",
        OfferStatus::Sent => "sent",
        OfferStatus::Accepted => "accepted",
        OfferStatus::Declined => "declined",
        OfferStatus::Expired => "expired",
    };
    conn.execute(
        "INSERT INTO offers
         (id, application_id, status, salary_sen, start_date, expires_on, created_at, decided_at,
          position_title, note, letter_document_id, signature_name, signature_hash, signed_at,
          created_by)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status,
            salary_sen=excluded.salary_sen, start_date=excluded.start_date,
            expires_on=excluded.expires_on, decided_at=excluded.decided_at,
            position_title=excluded.position_title, note=excluded.note,
            letter_document_id=excluded.letter_document_id,
            signature_name=excluded.signature_name,
            signature_hash=excluded.signature_hash, signed_at=excluded.signed_at",
        params![
            offer.id.to_string(),
            offer.application_id.to_string(),
            status,
            offer.salary_sen.map(|money| money.sen()),
            offer.start_date.map(|date| date.to_string()),
            offer.expires_on.map(|date| date.to_string()),
            offer.created_at.millis(),
            offer.decided_at.map(|instant| instant.millis()),
            offer.position_title,
            offer.note,
            offer.letter_document_id.map(|id| id.to_string()),
            offer.signature_name,
            offer.signature_hash,
            offer.signed_at.map(|instant| instant.millis()),
            offer.created_by.map(|id| id.to_string()),
        ],
    )?;
    Ok(())
}

fn save_erasure_request_on(
    conn: &Connection,
    request: &hragents_core::compliance::ErasureRequest,
) -> StoreResult<()> {
    use hragents_core::compliance::ErasureStatus;
    let status = match request.status {
        ErasureStatus::Pending => "pending",
        ErasureStatus::Approved => "approved",
        ErasureStatus::Rejected => "rejected",
        ErasureStatus::Completed => "completed",
        ErasureStatus::Cancelled => "cancelled",
    };
    conn.execute(
        "INSERT INTO erasure_requests
         (id, subject_type, subject_id, reason, status, requested_at,
          decided_by, decided_at, executed_by, executed_at, retained_json,
          requested_by)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status,
            decided_by=excluded.decided_by, decided_at=excluded.decided_at,
            executed_by=excluded.executed_by, executed_at=excluded.executed_at,
            retained_json=excluded.retained_json,
            requested_by=COALESCE(excluded.requested_by, erasure_requests.requested_by)",
        params![
            request.id.to_string(),
            subject_type(request.subject_type),
            request.subject_id,
            request.reason,
            status,
            request.requested_at.millis(),
            request.decided_by.map(|id| id.to_string()),
            request.decided_at.map(|instant| instant.millis()),
            request.executed_by.map(|id| id.to_string()),
            request.executed_at.map(|instant| instant.millis()),
            serde_json::to_string(&request.retained)?,
            request.requested_by.map(|id| id.to_string()),
        ],
    )?;
    Ok(())
}

fn save_public_holiday_on(
    conn: &Connection,
    holiday: &PublicHoliday,
    _now: UtcInstant,
) -> StoreResult<()> {
    let id = format!("hol_{}", holiday.date.to_string().replace('-', ""));
    conn.execute(
        "INSERT INTO holidays (id, date, name, is_joint)
         VALUES (?1, ?2, ?3, 0)
         ON CONFLICT(date) DO UPDATE SET name=excluded.name",
        params![id, holiday.date.to_string(), holiday.name],
    )?;
    Ok(())
}

/// (id, role, body, citations_json, created_at_millis) for one chat message.
pub type ChatMessageRow = (String, String, String, String, String);

/// One persisted Ask proposal, linked to the assistant chat message
/// that carried it. `proposal_json` is the validated proposal view
/// (kind/title/summary/payload/missing/requires_reauth) so the card can
/// be rehydrated after a restart without re-running the model.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AskProposalRecord {
    pub id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub proposal_json: String,
    pub status: String,
    pub resolution: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

fn save_ask_proposal_on(
    conn: &Connection,
    conversation_id: &str,
    message_id: &str,
    proposal_json: &str,
    now: UtcInstant,
) -> StoreResult<String> {
    let id = format!("AP-{}", uuid::Uuid::new_v4().simple());
    conn.execute(
        "INSERT INTO ask_proposals
         (id, conversation_id, message_id, proposal_json, status, resolution, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'pending', NULL, ?5, ?5)",
        params![id, conversation_id, message_id, proposal_json, now.millis()],
    )?;
    Ok(id)
}

fn set_ask_proposal_status_on(
    conn: &Connection,
    id: &str,
    status: &str,
    resolution: Option<&str>,
    now: UtcInstant,
) -> StoreResult<()> {
    let changed = conn.execute(
        "UPDATE ask_proposals SET status = ?2, resolution = ?3, updated_at = ?4
         WHERE id = ?1 AND status = 'pending'",
        params![id, status, resolution, now.millis()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            entity: "ask_proposal",
            id: id.to_owned(),
        });
    }
    Ok(())
}

fn claim_ask_proposal_on(conn: &Connection, id: &str, now: UtcInstant) -> StoreResult<bool> {
    let changed = conn.execute(
        "UPDATE ask_proposals SET status = 'executing', updated_at = ?2
         WHERE id = ?1 AND status = 'pending'",
        params![id, now.millis()],
    )?;
    Ok(changed > 0)
}

fn release_stale_ask_proposal_claims_on(
    conn: &Connection,
    before: UtcInstant,
) -> StoreResult<usize> {
    let changed = conn.execute(
        "UPDATE ask_proposals SET status = 'pending', updated_at = ?1
         WHERE status = 'executing' AND updated_at < ?1",
        params![before.millis()],
    )?;
    Ok(changed)
}

fn set_ask_proposal_status_from_on(
    conn: &Connection,
    id: &str,
    from: &str,
    status: &str,
    resolution: Option<&str>,
    now: UtcInstant,
) -> StoreResult<bool> {
    let changed = conn.execute(
        "UPDATE ask_proposals SET status = ?3, resolution = ?4, updated_at = ?5
         WHERE id = ?1 AND status = ?2",
        params![id, from, status, resolution, now.millis()],
    )?;
    Ok(changed > 0)
}

fn create_conversation_on(
    conn: &Connection,
    title: &str,
    scope: &str,
    operator_id: &str,
    now: UtcInstant,
) -> StoreResult<String> {
    let id = format!("CH-{}", uuid::Uuid::new_v4().simple());
    conn.execute(
        "INSERT INTO chat_conversations (id, title, scope, operator_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, title, scope, operator_id, now.millis()],
    )?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn save_chat_message_on(
    conn: &Connection,
    conversation_id: &str,
    role: &str,
    body: &str,
    citations: &serde_json::Value,
    provider_used: Option<&str>,
    model_used: Option<&str>,
    now: UtcInstant,
) -> StoreResult<String> {
    let id = format!("CM-{}", uuid::Uuid::new_v4().simple());
    conn.execute(
        "INSERT INTO chat_messages
         (id, conversation_id, role, body, citations_json, provider_used, model_used, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            conversation_id,
            role,
            body,
            serde_json::to_string(citations)?,
            provider_used,
            model_used,
            now.millis(),
        ],
    )?;
    conn.execute(
        "UPDATE chat_conversations SET updated_at = ?2 WHERE id = ?1",
        params![conversation_id, now.millis()],
    )?;
    Ok(id)
}

fn set_conversation_summary_on(
    conn: &Connection,
    conversation_id: &str,
    summary_text: &str,
    through_id: &str,
) -> StoreResult<()> {
    conn.execute(
        "UPDATE chat_conversations SET summary_text = ?2, summary_through_id = ?3 WHERE id = ?1",
        params![conversation_id, summary_text, through_id],
    )?;
    Ok(())
}

fn clear_conversations_on(conn: &Connection, operator_id: &str) -> StoreResult<u64> {
    // Proposals belong to conversations: clear them first or payload rows
    // (with HR names/ids) would survive the clear forever.
    conn.execute(
        "DELETE FROM ask_proposals WHERE conversation_id IN
         (SELECT id FROM chat_conversations WHERE operator_id = ?1)",
        params![operator_id],
    )?;
    let changed = conn.execute(
        "DELETE FROM chat_conversations WHERE operator_id = ?1",
        params![operator_id],
    )?;
    Ok(changed as u64)
}

fn purge_chat_before_on(conn: &Connection, cutoff_ms: i64) -> StoreResult<u64> {
    let removed = conn.execute(
        "DELETE FROM chat_messages WHERE created_at < ?1",
        params![cutoff_ms],
    )?;
    conn.execute(
        "DELETE FROM chat_conversations
         WHERE id NOT IN (SELECT DISTINCT conversation_id FROM chat_messages)",
        [],
    )?;
    // Sweep proposals by age and by orphaned conversation so no proposal
    // payload outlives the chat retention window.
    conn.execute(
        "DELETE FROM ask_proposals
         WHERE created_at < ?1
            OR conversation_id NOT IN (SELECT id FROM chat_conversations)",
        params![cutoff_ms],
    )?;
    Ok(removed as u64)
}

fn delete_ask_proposals_containing_on(conn: &Connection, needle: &str) -> StoreResult<u64> {
    if needle.is_empty() {
        return Ok(0);
    }
    let escaped = needle
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let changed = conn.execute(
        "DELETE FROM ask_proposals WHERE proposal_json LIKE ?1 ESCAPE '\\'",
        params![format!("%{escaped}%")],
    )?;
    Ok(changed as u64)
}

fn save_leave_type_on(conn: &Connection, leave_type: &LeaveType) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO leave_types
         (id, name, annual_quota_x2, carry_over_max_x2, requires_attachment, active, paid)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, annual_quota_x2=excluded.annual_quota_x2,
            carry_over_max_x2=excluded.carry_over_max_x2,
            requires_attachment=excluded.requires_attachment, active=excluded.active,
            paid=excluded.paid",
        params![
            leave_type.id.to_string(),
            leave_type.name,
            leave_type.annual_quota_x2,
            leave_type.carry_over_max_x2,
            i64::from(leave_type.requires_attachment),
            i64::from(leave_type.active),
            i64::from(leave_type.paid),
        ],
    )?;
    Ok(())
}

fn save_leave_balance_on(conn: &Connection, balance: &LeaveBalance) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO leave_balances
         (employee_id, leave_type_id, year, entitled_x2, adjustment_x2, used_x2, pending_x2)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(employee_id, leave_type_id, year) DO UPDATE SET
            entitled_x2=excluded.entitled_x2, adjustment_x2=excluded.adjustment_x2,
            used_x2=excluded.used_x2, pending_x2=excluded.pending_x2",
        params![
            balance.employee_id.to_string(),
            balance.leave_type_id.to_string(),
            balance.year,
            balance.entitled_x2,
            balance.adjustment_x2,
            balance.used_x2,
            balance.pending_x2,
        ],
    )?;
    Ok(())
}

fn save_balance_and_request_on(
    conn: &Connection,
    balance: &LeaveBalance,
    request: &LeaveRequest,
) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO leave_balances
         (employee_id, leave_type_id, year, entitled_x2, adjustment_x2, used_x2, pending_x2)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(employee_id, leave_type_id, year) DO UPDATE SET
            entitled_x2=excluded.entitled_x2, adjustment_x2=excluded.adjustment_x2,
            used_x2=excluded.used_x2, pending_x2=excluded.pending_x2",
        params![
            balance.employee_id.to_string(),
            balance.leave_type_id.to_string(),
            balance.year,
            balance.entitled_x2,
            balance.adjustment_x2,
            balance.used_x2,
            balance.pending_x2,
        ],
    )?;
    save_leave_request_on(conn, request)
}

fn save_leave_request_on(conn: &Connection, request: &LeaveRequest) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO leave_requests
         (id, employee_id, leave_type_id, start_date, end_date, days_x2, half_day_start,
          half_day_end, reason, status, recorded_by, decided_by, decided_at, decision_note,
          attachment_document_id, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
         ON CONFLICT(id) DO UPDATE SET status=excluded.status, decided_by=excluded.decided_by,
            decided_at=excluded.decided_at, decision_note=excluded.decision_note,
            attachment_document_id=excluded.attachment_document_id",
        params![
            request.id.to_string(),
            request.employee_id.to_string(),
            request.leave_type_id.to_string(),
            request.start_date.to_string(),
            request.end_date.to_string(),
            request.days_x2,
            i64::from(request.half_day_start),
            i64::from(request.half_day_end),
            request.reason,
            leave_status(request.status),
            request.recorded_by.to_string(),
            request.decided_by.map(|id| id.to_string()),
            request.decided_at.map(|instant| instant.millis()),
            request.decision_note,
            request.attachment_document_id,
            request.created_at.millis(),
        ],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Candidate async interviews (schema v31)
// ---------------------------------------------------------------------------

/// Persistence row for one candidate interview session plus its answers.
/// The state-machine rules live in the ipc `candidate_interview` module;
/// this store layer only loads/saves the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateInterviewRecord {
    pub id: String,
    pub application_id: String,
    pub candidate_id: Option<String>,
    pub token_hash_hex: String,
    pub questions_json: String,
    pub state: String,
    pub consent_notice_version: String,
    pub approved_by: String,
    pub reviewed_by: String,
    pub sent_at: Option<i64>,
    pub opened_at: Option<i64>,
    pub expires_at: i64,
    pub submitted_at: Option<i64>,
    pub reviewed_at: Option<i64>,
    pub created_by: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// `(question_id, answer_text, created_at, updated_at)`.
    pub answers: Vec<(String, String, i64, i64)>,
}

impl Store {
    pub fn save_candidate_interview_record(
        &mut self,
        record: &CandidateInterviewRecord,
    ) -> StoreResult<()> {
        let answers = record.answers.clone();
        let rec = record.clone();
        self.transact(|tx| {
            tx.conn.execute(
                "INSERT INTO candidate_interview_sessions
                 (id, application_id, candidate_id, token_hash_hex, questions_json, state,
                  consent_notice_version, approved_by, reviewed_by, sent_at, opened_at, expires_at,
                  submitted_at, reviewed_at, created_by, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
                 ON CONFLICT(id) DO UPDATE SET token_hash_hex=excluded.token_hash_hex,
                    questions_json=excluded.questions_json, state=excluded.state,
                    consent_notice_version=excluded.consent_notice_version,
                    approved_by=excluded.approved_by, reviewed_by=excluded.reviewed_by,
                    sent_at=excluded.sent_at, opened_at=excluded.opened_at,
                    expires_at=excluded.expires_at, submitted_at=excluded.submitted_at,
                    reviewed_at=excluded.reviewed_at, updated_at=excluded.updated_at",
                params![
                    rec.id,
                    rec.application_id,
                    rec.candidate_id,
                    rec.token_hash_hex,
                    rec.questions_json,
                    rec.state,
                    rec.consent_notice_version,
                    rec.approved_by,
                    rec.reviewed_by,
                    rec.sent_at,
                    rec.opened_at,
                    rec.expires_at,
                    rec.submitted_at,
                    rec.reviewed_at,
                    rec.created_by,
                    rec.created_at,
                    rec.updated_at,
                ],
            )?;
            tx.conn.execute(
                "DELETE FROM candidate_interview_answers WHERE session_id = ?1",
                params![rec.id],
            )?;
            for (question_id, text, created_at, updated_at) in &answers {
                tx.conn.execute(
                    "INSERT INTO candidate_interview_answers
                     (session_id, question_id, answer_text, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![rec.id, question_id, text, created_at, updated_at],
                )?;
            }
            Ok(())
        })
    }

    pub fn candidate_interview_record(
        &self,
        id: &str,
    ) -> StoreResult<Option<CandidateInterviewRecord>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, application_id, candidate_id, token_hash_hex, questions_json, state,
                        consent_notice_version, approved_by, reviewed_by, sent_at, opened_at,
                        expires_at, submitted_at, reviewed_at, created_by, created_at, updated_at
                 FROM candidate_interview_sessions WHERE id = ?1",
                params![id],
                |row| Ok(row_to_raw_record(row)),
            )
            .optional()?;
        let Some(raw) = row else {
            return Ok(None);
        };
        Ok(Some(self.hydrate_interview_record(raw?)?))
    }

    pub fn candidate_interview_by_token_hash(
        &self,
        token_hash_hex: &str,
    ) -> StoreResult<Option<CandidateInterviewRecord>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, application_id, candidate_id, token_hash_hex, questions_json, state,
                        consent_notice_version, approved_by, reviewed_by, sent_at, opened_at,
                        expires_at, submitted_at, reviewed_at, created_by, created_at, updated_at
                 FROM candidate_interview_sessions WHERE token_hash_hex = ?1",
                params![token_hash_hex],
                |row| Ok(row_to_raw_record(row)),
            )
            .optional()?;
        let Some(raw) = row else {
            return Ok(None);
        };
        Ok(Some(self.hydrate_interview_record(raw?)?))
    }

    pub fn list_candidate_interviews(
        &self,
        application_id: Option<&str>,
    ) -> StoreResult<Vec<CandidateInterviewRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id, application_id, candidate_id, token_hash_hex, questions_json, state,
                    consent_notice_version, approved_by, reviewed_by, sent_at, opened_at,
                    expires_at, submitted_at, reviewed_at, created_by, created_at, updated_at
             FROM candidate_interview_sessions
             WHERE ?1 IS NULL OR application_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows =
            statement.query_map(params![application_id], |row| Ok(row_to_raw_record(row)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(self.hydrate_interview_record(row??)?);
        }
        Ok(out)
    }

    /// Remove sessions + answers for a candidate/application (erasure).
    pub fn delete_candidate_interviews_for(
        &mut self,
        application_ids: &[String],
        candidate_id: Option<&str>,
    ) -> StoreResult<usize> {
        let mut removed = 0;
        let ids: Vec<String> = {
            let mut statement = self.conn.prepare(
                "SELECT id FROM candidate_interview_sessions
                 WHERE candidate_id = ?1 OR application_id IN (SELECT value FROM json_each(?2))",
            )?;
            let mut found: Vec<String> = statement
                .query_map(
                    params![candidate_id, serde_json::to_string(application_ids)?],
                    |row| row.get(0),
                )?
                .collect::<Result<Vec<_>, _>>()?;
            found.sort();
            found.dedup();
            found
        };
        if ids.is_empty() {
            return Ok(0);
        }
        let encoded = serde_json::to_string(&ids)?;
        removed += self.conn.execute(
            "DELETE FROM candidate_interview_answers
             WHERE session_id IN (SELECT value FROM json_each(?1))",
            params![encoded],
        )?;
        removed += self.conn.execute(
            "DELETE FROM candidate_interview_sessions
             WHERE id IN (SELECT value FROM json_each(?1))",
            params![encoded],
        )?;
        Ok(removed)
    }

    fn hydrate_interview_record(
        &self,
        raw: CandidateInterviewRecord,
    ) -> StoreResult<CandidateInterviewRecord> {
        // Reuse the row loader for the answers child table.
        let answers: Vec<(String, String, i64, i64)> = {
            let mut statement = self.conn.prepare(
                "SELECT question_id, answer_text, created_at, updated_at
                 FROM candidate_interview_answers WHERE session_id = ?1 ORDER BY question_id",
            )?;
            let rows = statement.query_map(params![raw.id], |answer| {
                Ok((
                    answer.get::<_, String>(0)?,
                    answer.get::<_, String>(1)?,
                    answer.get::<_, i64>(2)?,
                    answer.get::<_, i64>(3)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        Ok(CandidateInterviewRecord { answers, ..raw })
    }
}

fn row_to_raw_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateInterviewRecord> {
    Ok(CandidateInterviewRecord {
        id: row.get(0)?,
        application_id: row.get(1)?,
        candidate_id: row.get(2)?,
        token_hash_hex: row.get(3)?,
        questions_json: row.get(4)?,
        state: row.get(5)?,
        consent_notice_version: row.get(6)?,
        approved_by: row.get(7)?,
        reviewed_by: row.get(8)?,
        sent_at: row.get(9)?,
        opened_at: row.get(10)?,
        expires_at: row.get(11)?,
        submitted_at: row.get(12)?,
        reviewed_at: row.get(13)?,
        created_by: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
        answers: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hragents_core::audit::AuditActor;
    use hragents_core::auth::Operator;
    use hragents_core::documents::DocumentRequest;
    use hragents_core::growth::{Goal, ReviewAssignment, ReviewCycle, ReviewForm};
    use hragents_core::offboarding::{OffboardingPlan, OffboardingStep};
    use hragents_core::password::hash_password;
    use hragents_core::payroll::Severity;
    use hragents_core::statutory::{ReviewScope, ReviewSubjectKind, StatutoryReview};

    fn now() -> UtcInstant {
        UtcInstant::from_millis(1_760_000_000_000).unwrap()
    }

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    fn store_at_version(version: i64) -> Store {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let mut store = Store {
            conn,
            path: PathBuf::from(":memory:"),
            key: None,
        };
        store.configure().unwrap();
        store.migrate_to(version).unwrap();
        store
    }

    fn employee(store: &Store) -> Employee {
        let employee = Employee::new(
            "E-001",
            "Ayu Lestari",
            "Engineer",
            "Product",
            BusinessDate::parse("2025-02-01").unwrap(),
            now(),
        );
        let _ = store;
        employee
    }

    #[test]
    fn schema_migrates_and_reports_version() {
        let store = store();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(store.integrity_check().unwrap(), "ok");
        assert_eq!(store.query_count("employees").unwrap(), 0);
    }

    #[test]
    fn statutory_reviews_round_trip_and_match_content_hash() {
        let mut store = store();
        let review = StatutoryReview {
            id: "SR-test".into(),
            subject_kind: ReviewSubjectKind::RateTable,
            subject_id: "RT-test".into(),
            content_hash: "hash-current".into(),
            reviewer_name: "Fixture reviewer".into(),
            reviewer_firm: Some("Fixture firm".into()),
            reviewer_reference: "REF-1".into(),
            reviewed_on: BusinessDate::parse("2026-11-01").unwrap(),
            scope: ReviewScope::RateTable,
            note: Some("test only".into()),
            created_at: now(),
            operator_id: OperatorId::new(),
        };
        store.save_statutory_review(&review).unwrap();
        let loaded = store
            .statutory_review_for(ReviewSubjectKind::RateTable, "RT-test", "hash-current")
            .unwrap()
            .unwrap();
        assert_eq!(loaded, review);
        assert!(
            store
                .statutory_review_for(ReviewSubjectKind::RateTable, "RT-test", "hash-old",)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn v15_upgrade_creates_review_and_archive_tables() {
        let mut store = store_at_version(15);
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let table_count: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                  WHERE type = 'table' AND name IN ('statutory_reviews','employee_archives')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(table_count, 2);
    }

    #[test]
    fn v19_operator_rebuild_preserves_populated_rows() {
        let mut store = store_at_version(18);
        let operator = Operator::new(
            "rina",
            "Rina",
            hash_password("correct horse battery staple").unwrap(),
            now(),
        );
        store.insert_operator(&operator).unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();

        store.migrate().unwrap();

        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let loaded = store.operator_by_username("rina").unwrap().unwrap();
        assert_eq!(loaded.id, operator.id);
        assert_eq!(loaded.role, Role::HrOperator);
        assert_eq!(
            store.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
    }

    #[test]
    fn v21_upgrade_preserves_populated_rows_and_creates_ask_proposals() {
        let mut store = store_at_version(21);
        store.save_employee(&employee(&store)).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO holidays (id, date, name, is_joint)
                 VALUES ('hol_seed', '2026-12-25', 'Christmas', 0)",
                [],
            )
            .unwrap();

        store.migrate().unwrap();

        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let employees = store.list_employees().unwrap();
        assert_eq!(employees.len(), 1);
        assert_eq!(employees[0].full_name, "Ayu Lestari");
        assert_eq!(store.list_public_holidays().unwrap().len(), 1);
        let proposals: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM ask_proposals", [], |row| row.get(0))
            .unwrap();
        assert_eq!(proposals, 0);
    }

    #[test]
    fn ask_proposals_cascade_on_clear_purge_and_erasure_sweep() {
        let mut store = store();
        let conversation_id = store
            .create_conversation("Ask", "hr", "op-1", now())
            .unwrap();
        let message_id = store
            .save_chat_message(
                &conversation_id,
                "assistant",
                "proposal",
                &serde_json::json!([]),
                None,
                None,
                now(),
            )
            .unwrap();
        let proposal_id = store
            .transact(|tx| {
                tx.save_ask_proposal(
                    &conversation_id,
                    &message_id,
                    r#"{"kind":"advance_application","payload":{"candidate_name":"Ayu Lestari","candidate_id":"cand-123"}}"#,
                    now(),
                )
            })
            .unwrap();
        assert!(store.ask_proposal(&proposal_id).unwrap().is_some());

        // Erasure sweep by subject id removes only matching payloads.
        let other_id = store
            .transact(|tx| {
                tx.save_ask_proposal(
                    &conversation_id,
                    &message_id,
                    r#"{"kind":"create_job","payload":{"title":"Other"}}"#,
                    now(),
                )
            })
            .unwrap();
        let purged = store
            .transact(|tx| tx.delete_ask_proposals_containing("cand-123"))
            .unwrap();
        assert_eq!(purged, 1);
        assert!(store.ask_proposal(&proposal_id).unwrap().is_none());
        assert!(store.ask_proposal(&other_id).unwrap().is_some());

        // Purge by cutoff removes the rest (proposal created_at < cutoff).
        store
            .purge_chat_before(now().plus_seconds(10).millis())
            .unwrap();
        assert!(store.ask_proposal(&other_id).unwrap().is_none());
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM chat_conversations", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn clear_conversations_removes_their_proposals() {
        let mut store = store();
        let conversation_id = store
            .create_conversation("Ask", "hr", "op-1", now())
            .unwrap();
        let message_id = store
            .save_chat_message(
                &conversation_id,
                "assistant",
                "proposal",
                &serde_json::json!([]),
                None,
                None,
                now(),
            )
            .unwrap();
        let proposal_id = store
            .transact(|tx| {
                tx.save_ask_proposal(
                    &conversation_id,
                    &message_id,
                    r#"{"kind":"create_job","payload":{"title":"X"}}"#,
                    now(),
                )
            })
            .unwrap();
        assert_eq!(store.clear_conversations("op-1").unwrap(), 1);
        assert!(store.ask_proposal(&proposal_id).unwrap().is_none());
    }

    #[test]
    fn stale_executing_claims_are_released_fresh_ones_kept() {
        let mut store = store();
        let conversation_id = store
            .create_conversation("Ask", "hr", "op-1", now())
            .unwrap();
        let message_id = store
            .save_chat_message(
                &conversation_id,
                "assistant",
                "proposal",
                &serde_json::json!([]),
                None,
                None,
                now(),
            )
            .unwrap();
        let mk = |store: &mut Store| {
            store
                .transact(|tx| {
                    tx.save_ask_proposal(
                        &conversation_id,
                        &message_id,
                        r#"{"kind":"create_job","payload":{"title":"X"}}"#,
                        now(),
                    )
                })
                .unwrap()
        };
        let stale_id = mk(&mut store);
        let fresh_id = mk(&mut store);
        let long_ago = now().plus_seconds(-3_600);
        assert!(store.claim_ask_proposal(&stale_id, long_ago).unwrap());
        assert!(store.claim_ask_proposal(&fresh_id, now()).unwrap());
        // Lease reap with a 10-minute horizon releases only the stale claim.
        let released = store
            .release_stale_ask_proposal_claims(now().plus_seconds(-600))
            .unwrap();
        assert_eq!(released, 1);
        assert_eq!(
            store.ask_proposal(&stale_id).unwrap().unwrap().status,
            "pending"
        );
        assert_eq!(
            store.ask_proposal(&fresh_id).unwrap().unwrap().status,
            "executing"
        );
        // The released proposal can be claimed again (crash recovery).
        assert!(store.claim_ask_proposal(&stale_id, now()).unwrap());
    }

    #[test]
    fn v22_to_v23_migration_preserves_conversations_and_adds_summary_columns() {
        let mut store = store_at_version(22);
        let conversation_id = store
            .create_conversation("Ask", "hr", "op-1", now())
            .unwrap();
        store
            .save_chat_message(
                &conversation_id,
                "operator",
                "first question",
                &serde_json::json!([]),
                None,
                None,
                now(),
            )
            .unwrap();
        let assistant_id = store
            .save_chat_message(
                &conversation_id,
                "assistant",
                "first answer",
                &serde_json::json!([]),
                None,
                None,
                now(),
            )
            .unwrap();
        store.migrate_to(23).unwrap();
        assert_eq!(store.schema_version().unwrap(), 23);
        // Populated rows survive; summary starts empty.
        assert_eq!(
            store.canonical_conversation_id("op-1").unwrap().as_deref(),
            Some(conversation_id.as_str())
        );
        assert_eq!(
            store.conversation_summary(&conversation_id).unwrap(),
            Some((None, None))
        );
        let messages = store.list_chat_messages(&conversation_id, 10).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].0, assistant_id);
        // Summary round-trips through both the store and a transaction.
        store
            .set_conversation_summary(&conversation_id, "Q: first question", &assistant_id)
            .unwrap();
        assert_eq!(
            store.conversation_summary(&conversation_id).unwrap(),
            Some((
                Some("Q: first question".to_owned()),
                Some(assistant_id.clone())
            ))
        );
    }

    #[test]
    fn v23_to_v24_migration_adds_offer_creator_and_scale_indexes() {
        let mut store = store_at_version(23);
        store.migrate_to(24).unwrap();
        assert_eq!(store.schema_version().unwrap(), 24);
        let columns: Vec<String> = {
            let mut statement = store.conn.prepare("PRAGMA table_info(offers)").unwrap();
            let rows = statement
                .query_map([], |row| row.get::<_, String>(1))
                .unwrap();
            rows.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert!(
            columns.iter().any(|name| name == "created_by"),
            "{columns:?}"
        );
        for index in [
            "employees_name_idx",
            "documents_sha256_idx",
            "audit_action_created_idx",
            "approvals_subject_idx",
            "candidate_comms_outbox_idx",
        ] {
            let found: i64 = store
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    params![index],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(found, 1, "index {index} must exist after v24");
        }
        // v25 adds the message_templates table; v26 the payroll baseline
        // column; v27 the hiring-expansion columns + assessments table.
        store.migrate_to(SCHEMA_VERSION).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let tables: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'message_templates'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1);
    }

    #[test]
    fn canonical_conversation_is_the_oldest_not_the_latest_updated() {
        let mut store = store();
        let oldest = store
            .create_conversation("Oldest", "hr", "op-1", now())
            .unwrap();
        let newer = store
            .create_conversation("Newer", "hr", "op-1", now().plus_seconds(3_600))
            .unwrap();
        // Touch the newer one last: most-recently-updated ordering would
        // pick it, canonical ordering must still pick the oldest.
        store
            .save_chat_message(
                &newer,
                "operator",
                "ping",
                &serde_json::json!([]),
                None,
                None,
                now().plus_seconds(7_200),
            )
            .unwrap();
        assert_eq!(
            store.canonical_conversation_id("op-1").unwrap().as_deref(),
            Some(oldest.as_str())
        );
        assert_eq!(store.canonical_conversation_id("op-2").unwrap(), None);
    }

    #[test]
    fn document_search_filters_by_owner_status_and_expiry() {
        use hragents_core::people::{Document, DocumentOwnerType, DocumentStatus};
        fn doc(
            owner_type: DocumentOwnerType,
            status: DocumentStatus,
            expires_on: Option<&str>,
            uploaded_ms: i64,
        ) -> Document {
            Document {
                id: hragents_core::ids::DocumentId::new(),
                owner_type,
                owner_id: "owner-1".to_owned(),
                filename: "report.pdf".to_owned(),
                mime_type: "application/pdf".to_owned(),
                sha256: "0".repeat(64),
                size_bytes: 10,
                status,
                expires_on: expires_on.map(|date| BusinessDate::parse(date).unwrap()),
                uploaded_at: UtcInstant::from_millis(uploaded_ms).unwrap(),
                verified_at: None,
                verified_by: None,
                rejection_reason: None,
                tags: Vec::new(),
            }
        }
        let mut store = store();
        let base = 1_760_000_000_000_i64;
        let pending_far = doc(
            DocumentOwnerType::Employee,
            DocumentStatus::Pending,
            Some("2027-01-01"),
            base,
        );
        let verified_near = doc(
            DocumentOwnerType::Employee,
            DocumentStatus::Verified,
            Some("2026-12-20"),
            base + 1_000,
        );
        let verified_candidate = doc(
            DocumentOwnerType::Candidate,
            DocumentStatus::Verified,
            Some("2026-12-25"),
            base + 2_000,
        );
        let verified_no_expiry = doc(
            DocumentOwnerType::Employee,
            DocumentStatus::Verified,
            None,
            base + 3_000,
        );
        for (index, document) in [
            &pending_far,
            &verified_near,
            &verified_candidate,
            &verified_no_expiry,
        ]
        .into_iter()
        .enumerate()
        {
            store
                .save_document(document, &format!("/tmp/doc-{index}.pdf"))
                .unwrap();
        }
        let by_status = store
            .search_all_documents_filtered("", 10, None, Some("verified"), None)
            .unwrap();
        assert_eq!(by_status.len(), 3);
        let by_owner = store
            .search_all_documents_filtered("", 10, Some(DocumentOwnerType::Candidate), None, None)
            .unwrap();
        assert_eq!(by_owner.len(), 1);
        assert_eq!(by_owner[0].id, verified_candidate.id);
        let expiring = store
            .search_all_documents_filtered("", 10, None, None, Some("2026-12-31"))
            .unwrap();
        assert_eq!(
            expiring.len(),
            2,
            "expiry horizon excludes far/no-expiry rows"
        );
        // Filters compose and apply before the limit.
        let composed = store
            .search_all_documents_filtered(
                "",
                10,
                Some(DocumentOwnerType::Employee),
                Some("verified"),
                Some("2026-12-31"),
            )
            .unwrap();
        assert_eq!(composed.len(), 1);
        assert_eq!(composed[0].id, verified_near.id);
    }

    #[test]
    fn v30_migration_adds_document_lineage_and_is_idempotent() {
        use hragents_core::people::{Document, DocumentOwnerType, DocumentStatus};
        let mut store = store_at_version(29);
        assert_eq!(store.schema_version().unwrap(), 29);
        let old = Document {
            id: hragents_core::ids::DocumentId::new(),
            owner_type: DocumentOwnerType::Employee,
            owner_id: "owner-1".to_owned(),
            filename: "ktp-old.pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            sha256: "a".repeat(64),
            size_bytes: 10,
            status: DocumentStatus::Verified,
            expires_on: None,
            uploaded_at: now(),
            verified_at: None,
            verified_by: None,
            rejection_reason: None,
            tags: Vec::new(),
        };
        store.save_document(&old, "/tmp/ktp-old.pdf").unwrap();

        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), 31);
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let columns: Vec<String> = {
            let mut statement = store.conn.prepare("PRAGMA table_info(documents)").unwrap();
            let rows = statement
                .query_map([], |row| row.get::<_, String>(1))
                .unwrap();
            rows.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert!(
            columns.iter().any(|name| name == "replaces_document_id"),
            "{columns:?}"
        );
        assert!(
            columns.iter().any(|name| name == "replaced_by_document_id"),
            "{columns:?}"
        );
        // Pre-migration rows survive with empty lineage.
        assert!(!store.document_lineage(old.id).unwrap().is_replaced());
        assert_eq!(store.document(old.id).unwrap().filename, "ktp-old.pdf");

        // Re-opening at the current version (and a re-run) is a no-op.
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), 31);
    }

    #[test]
    fn replaced_documents_leave_active_lists_but_stay_readable() {
        use hragents_core::people::{Document, DocumentOwnerType, DocumentStatus};
        fn doc(filename: &str, uploaded_ms: i64) -> Document {
            Document {
                id: hragents_core::ids::DocumentId::new(),
                owner_type: DocumentOwnerType::Employee,
                owner_id: "owner-1".to_owned(),
                filename: filename.to_owned(),
                mime_type: "application/pdf".to_owned(),
                sha256: "b".repeat(64),
                size_bytes: 10,
                status: DocumentStatus::Pending,
                expires_on: Some(BusinessDate::parse("2026-12-01").unwrap()),
                uploaded_at: UtcInstant::from_millis(uploaded_ms).unwrap(),
                verified_at: None,
                verified_by: None,
                rejection_reason: None,
                tags: Vec::new(),
            }
        }
        let mut store = store();
        let base = 1_760_000_000_000_i64;
        let old = doc("ktp-replace-me.pdf", base);
        let new = doc("ktp-corrected.pdf", base + 1_000);
        store.save_document(&old, "/tmp/old.pdf").unwrap();
        store.save_document(&new, "/tmp/new.pdf").unwrap();

        // Second mark on the same old row is refused inside its tx.
        let refused = store.transact(|tx| {
            tx.mark_document_replaced(old.id, new.id)?;
            tx.mark_document_replaced(old.id, new.id)?;
            Ok(())
        });
        assert!(refused.is_err(), "double replace must roll back");
        assert!(
            !store.document_lineage(old.id).unwrap().is_replaced(),
            "rolled-back tx leaves the old document active"
        );

        store
            .transact(|tx| {
                tx.mark_document_replaced(old.id, new.id)?;
                Ok(())
            })
            .unwrap();

        let lineage = store.document_lineage(new.id).unwrap();
        assert_eq!(lineage.replaces_document_id, Some(old.id));
        assert!(!lineage.is_replaced());
        let old_lineage = store.document_lineage(old.id).unwrap();
        assert_eq!(old_lineage.replaced_by_document_id, Some(new.id));
        assert!(old_lineage.is_replaced());

        // Default lists/search exclude the retired row; explicit
        // include-replaced surfaces it again. The row itself stays.
        let active = store
            .list_documents(DocumentOwnerType::Employee, "owner-1")
            .unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, new.id);
        let all = store
            .list_documents_filtered(DocumentOwnerType::Employee, "owner-1", true)
            .unwrap();
        assert_eq!(all.len(), 2);
        let hits = store.search_documents("ktp", 10).unwrap();
        assert!(
            hits.iter().all(|hit| hit.0 != old.id.to_string()),
            "replaced document must not surface in global search: {hits:?}"
        );
        let vault = store
            .search_all_documents_filtered("", 10, None, None, None)
            .unwrap();
        assert_eq!(vault.len(), 1);
        let vault_all = store
            .search_all_documents_filtered_including_replaced("", 10, None, None, None, true)
            .unwrap();
        assert_eq!(vault_all.len(), 2);
        assert_eq!(store.recent_documents(10).unwrap().len(), 1);
        assert!(store.document(old.id).is_ok(), "retired row is retained");
    }

    #[test]
    fn v11_migration_preserves_chat_messages() {
        let mut store = store_at_version(10);
        store
            .conn
            .execute(
                "INSERT INTO holidays (id, date, name, is_joint)
                 VALUES ('hol_seed', '2026-12-25', 'Christmas', 0)",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO chat_conversations (id, title, scope, created_at, updated_at)
                 VALUES ('conv-1', 'Leave questions', 'hr', 1, 2)",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO chat_messages
                 (id, conversation_id, role, body, citations_json, created_at)
                 VALUES ('msg-1', 'conv-1', 'operator', 'How many leave days?', '[]', 3)",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO chat_messages
                 (id, conversation_id, role, body, citations_json, created_at)
                 VALUES ('msg-2', 'conv-1', 'assistant', '12 days', ?1, 4)",
                params![r#"[{"slug":"leave-accrual","title":"Annual leave"}]"#],
            )
            .unwrap();

        store.migrate_to(11).unwrap();

        assert_eq!(store.schema_version().unwrap(), 11);
        let messages: Vec<(String, String, String, String)> = store
            .conn
            .prepare(
                "SELECT id, role, body, citations_json FROM chat_messages
                 WHERE conversation_id = 'conv-1' ORDER BY created_at",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(messages.len(), 2, "v11 must not cascade-delete messages");
        assert_eq!(messages[0].1, "operator");
        assert_eq!(messages[1].2, "12 days");
        assert!(messages[1].3.contains("leave-accrual"));
        let operator_id: String = store
            .conn
            .query_row(
                "SELECT operator_id FROM chat_conversations WHERE id = 'conv-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(operator_id, "");

        store.migrate_to(12).unwrap();
        let messages_after_repair: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM chat_messages", [], |row| row.get(0))
            .unwrap();
        assert_eq!(messages_after_repair, 2);
        let holidays = store.list_public_holidays().unwrap();
        assert_eq!(holidays.len(), 1);
        assert_eq!(holidays[0].name, "Christmas");
    }

    #[test]
    fn v12_merges_duplicate_public_holidays_and_repairs_columns() {
        let mut store = store_at_version(11);
        store
            .conn
            .execute(
                "INSERT INTO holidays (id, date, name, is_joint)
                 VALUES ('hol_existing', '2026-01-01', 'New Year', 1)",
                [],
            )
            .unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TABLE public_holidays (
                    date TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    created_at INTEGER NOT NULL
                 ) STRICT;
                 INSERT INTO public_holidays (date, name, created_at)
                 VALUES ('2026-01-01', 'New Year (national)', 1),
                        ('2026-08-17', 'Independence Day', 2);",
            )
            .unwrap();
        // Simulate a v11 database whose chat repair never ran.
        store
            .conn
            .execute_batch(
                "DROP INDEX IF EXISTS chat_conversations_operator_idx;
                 ALTER TABLE chat_conversations DROP COLUMN operator_id;
                 ALTER TABLE chat_messages DROP COLUMN provider_used;
                 ALTER TABLE chat_messages DROP COLUMN model_used;",
            )
            .unwrap();

        store.migrate().unwrap();

        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let public_holidays: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'public_holidays'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(public_holidays, 0);
        let merged: (String, String, i64) = store
            .conn
            .query_row(
                "SELECT id, name, is_joint FROM holidays WHERE date = '2026-01-01'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(merged.0, "hol_existing");
        assert_eq!(merged.1, "New Year (national)");
        assert_eq!(merged.2, 1);
        let inserted: (String, i64) = store
            .conn
            .query_row(
                "SELECT id, is_joint FROM holidays WHERE date = '2026-08-17'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(inserted.0, "hol_20260817");
        assert_eq!(inserted.1, 0);
        assert_eq!(store.list_public_holidays().unwrap().len(), 2);

        for (table, column) in [
            ("chat_conversations", "operator_id"),
            ("chat_messages", "provider_used"),
            ("chat_messages", "model_used"),
            ("import_batches", "total_files"),
            ("import_batch_items", "staged_path"),
        ] {
            let exists = {
                let mut statement = store
                    .conn
                    .prepare(&format!("PRAGMA table_info({table})"))
                    .unwrap();
                statement
                    .query_map([], |row| row.get::<_, String>(1))
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap()
                    .iter()
                    .any(|name| name == column)
            };
            assert!(exists, "{table}.{column} was not repaired");
        }
        assert!(
            store
                .audit_entries()
                .unwrap()
                .iter()
                .any(|entry| entry.action == "schema.repaired")
        );
        assert_eq!(store.verify_audit().unwrap().entries, 20);
        assert_eq!(store.integrity_check().unwrap(), "ok");
    }

    #[test]
    fn audit_incremental_verification_checks_the_tail_segment() {
        let mut store = store();
        let actor = AuditActor::system("test");
        for index in 0..6 {
            store
                .append_audit(
                    &actor,
                    "test.entry",
                    "test",
                    &index.to_string(),
                    serde_json::json!({"index": index}),
                    UtcInstant::now(),
                )
                .unwrap();
        }
        // Anchor at seq 2 (0-based numbering): tail 3..5 must verify.
        let anchor_head = store.audit_hash_at(2).unwrap().unwrap();
        let verification = store.verify_audit_from(2, &anchor_head).unwrap();
        assert_eq!(verification.entries, 6);
        assert_eq!(verification.head_hash, store.audit_head().unwrap());
        // A wrong anchor head is refused before the tail is trusted.
        let bogus_head = "0".repeat(64);
        assert!(store.verify_audit_from(2, &bogus_head).is_err());
        // Tampering inside the tail segment breaks recomputation.
        store
            .conn
            .execute_batch("DROP TRIGGER audit_log_no_update;")
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE audit_log SET payload_json = '{\"index\": 99}' WHERE seq = 4",
                [],
            )
            .unwrap();
        assert!(store.verify_audit_from(2, &anchor_head).is_err());
        // Without an anchor/key the incremental entry point falls back
        // to the authoritative full verification (which also fails here).
        assert!(store.verify_audit_incremental().is_err());
    }

    #[test]
    fn audit_anchor_detects_a_truncated_tail_and_a_tampered_mac() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = store();
        let actor = AuditActor::system("test");
        for index in 0..3 {
            store
                .append_audit(
                    &actor,
                    "test.entry",
                    "test",
                    &index.to_string(),
                    serde_json::json!({"index": index}),
                    UtcInstant::now(),
                )
                .unwrap();
        }
        let (seq, head) = store.audit_tail().unwrap();
        let key = "a".repeat(64);
        audit_anchor::write(dir.path(), &key, seq, head.as_deref().unwrap(), 1).unwrap();
        let status = audit_anchor::verify(dir.path(), &key, seq, head.as_deref(), |seq| {
            store.audit_hash_at(seq).unwrap()
        });
        assert_eq!(status.state, audit_anchor::AuditAnchorState::Ok);
        store
            .conn
            .execute_batch("DROP TRIGGER audit_log_no_delete;")
            .unwrap();
        store
            .conn
            .execute("DELETE FROM audit_log WHERE seq = ?1", params![seq])
            .unwrap();
        let status = audit_anchor::verify(
            dir.path(),
            &key,
            store.audit_tail().unwrap().0,
            store.audit_tail().unwrap().1.as_deref(),
            |seq| store.audit_hash_at(seq).unwrap(),
        );
        assert_eq!(status.state, audit_anchor::AuditAnchorState::Truncated);
        let path = audit_anchor::anchor_path(dir.path());
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        value["mac"] = serde_json::json!("00");
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let status = audit_anchor::verify(
            dir.path(),
            &key,
            store.audit_tail().unwrap().0,
            store.audit_tail().unwrap().1.as_deref(),
            |seq| store.audit_hash_at(seq).unwrap(),
        );
        #[cfg(windows)]
        assert_eq!(status.state, audit_anchor::AuditAnchorState::Mismatch);
        #[cfg(not(windows))]
        assert_eq!(status.state, audit_anchor::AuditAnchorState::InvalidMac);
        audit_anchor::delete(dir.path()).unwrap();
    }

    #[test]
    fn v15_adds_payroll_inputs_loans_notifications_and_offer_terms() {
        let mut store = store_at_version(14);
        assert_eq!(store.schema_version().unwrap(), 14);
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let columns = |table: &str| {
            store
                .conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .unwrap()
                .query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert!(
            columns("payroll_runs")
                .iter()
                .any(|column| column == "operator_inputs_json")
        );
        for column in [
            "letter_document_id",
            "signature_name",
            "signature_hash",
            "signed_at",
        ] {
            assert!(columns("offers").iter().any(|name| name == column));
        }
        for table in ["employee_loans", "notifications"] {
            assert_eq!(
                store
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                        params![table],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap(),
                1
            );
        }
    }

    #[test]
    fn v14_is_idempotent_on_a_fresh_database() {
        let mut store = store();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let repairs = store
            .audit_entries()
            .unwrap()
            .iter()
            .filter(|entry| entry.action == "schema.repaired")
            .count();
        assert_eq!(repairs, 0, "a fresh install has nothing to repair");
        assert_eq!(store.integrity_check().unwrap(), "ok");
    }

    #[test]
    fn hot_path_indexes_exist() {
        let store = store();
        let mut statement = store
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
            .unwrap();
        let names = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        for expected in [
            "onboarding_plans_employee_status_idx",
            "offers_application_idx",
            "candidate_comms_application_idx",
            "offboarding_plans_employee_idx",
            "goals_employee_idx",
            "chat_messages_conversation_idx",
        ] {
            assert!(names.iter().any(|name| name == expected), "{expected}");
        }
    }

    #[test]
    fn foreign_key_lookups_use_indexes() {
        let store = store();
        let plan = |sql: &str| {
            let mut statement = store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            statement
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
                .join(" | ")
        };
        for sql in [
            "SELECT id FROM offers WHERE application_id = 'a'",
            "SELECT id FROM goals WHERE employee_id = 'e'",
            "SELECT id FROM chat_messages WHERE conversation_id = 'c'",
            "SELECT id FROM offboarding_plans WHERE employee_id = 'e'",
        ] {
            let detail = plan(sql);
            assert!(detail.contains("INDEX"), "{sql} -> {detail}");
            assert!(!detail.contains("SCAN"), "{sql} -> {detail}");
        }
    }

    #[test]
    fn legacy_v1_schema_gains_missing_columns_on_upgrade() {
        let mut store = store();
        // Reproduce the v1 shape that shipped during development: it reported
        // user_version 1 without these columns, so the index migration failed.
        store
            .conn
            .execute_batch(
                "DROP INDEX IF EXISTS growth_assignments_cycle_idx;
                 ALTER TABLE growth_assignments DROP COLUMN reviewer_email;
                 ALTER TABLE growth_assignments DROP COLUMN created_at;
                 ALTER TABLE growth_assignments DROP COLUMN sent_at;
                 ALTER TABLE growth_assignments DROP COLUMN submitted_at;
                 ALTER TABLE offboarding_plans DROP COLUMN final_pay_run_id;
                 DELETE FROM schema_migrations WHERE version IN (2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        assert_eq!(store.schema_version().unwrap(), 1);
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let evolved: Vec<String> = store
            .conn
            .prepare("PRAGMA table_info(import_runs)")
            .unwrap()
            .query_map([], |row| row.get(1))
            .unwrap()
            .collect::<Result<Vec<String>, _>>()
            .unwrap();
        for column in ["source_hash", "source_format", "tables_json"] {
            assert!(evolved.iter().any(|name| name == column), "{column}");
        }
        for (table, column) in [
            ("growth_assignments", "reviewer_email"),
            ("growth_assignments", "created_at"),
            ("growth_assignments", "sent_at"),
            ("growth_assignments", "submitted_at"),
            ("offboarding_plans", "final_pay_run_id"),
        ] {
            let exists = {
                let mut statement = store
                    .conn
                    .prepare(&format!("PRAGMA table_info({table})"))
                    .unwrap();
                let mut rows = statement.query([]).unwrap();
                let mut found = false;
                while let Some(row) = rows.next().unwrap() {
                    if row.get::<_, String>(1).unwrap() == column {
                        found = true;
                        break;
                    }
                }
                found
            };
            assert!(exists, "{table}.{column} was not restored");
        }
        assert_eq!(store.integrity_check().unwrap(), "ok");
    }

    #[test]
    fn list_onboarding_plans_matches_single_lookup() {
        let mut store = store();
        let employee = employee(&store);
        store.save_employee(&employee).unwrap();
        let plan = OnboardingPlan::start(
            employee.id,
            "Standard",
            vec![
                OnboardingStep::new("contract", "Sign contract", "documents"),
                OnboardingStep::new("laptop", "Issue laptop", "assets"),
            ],
            now(),
        )
        .unwrap();
        store.save_onboarding_plan(&plan).unwrap();
        let plans = store.list_onboarding_plans().unwrap();
        assert_eq!(plans.len(), 1);
        let single = store.onboarding_plan_for(employee.id).unwrap().unwrap();
        assert_eq!(plans[0].id, single.id);
        assert_eq!(plans[0].steps.len(), single.steps.len());
        assert_eq!(plans[0].progress(), single.progress());
    }

    #[test]
    fn operator_roundtrip() {
        let mut store = store();
        let operator = Operator::new(
            "rina",
            "Rina",
            hash_password("correct horse battery staple").unwrap(),
            now(),
        );
        store.insert_operator(&operator).unwrap();
        let loaded = store.operator_by_username("rina").unwrap().unwrap();
        assert_eq!(loaded.id, operator.id);
        assert_eq!(loaded.role, Role::HrOperator);
        assert_eq!(store.operator_count().unwrap(), 1);
    }

    #[test]
    fn employee_roundtrip_and_optimistic_concurrency() {
        let mut store = store();
        let mut employee = employee(&store);
        store.save_employee(&employee).unwrap();
        let loaded = store.employee(employee.id).unwrap();
        assert_eq!(loaded.full_name, "Ayu Lestari");
        employee.full_name = "Ayu L. Putri".into();
        employee.updated_at = now().plus_seconds(1);
        employee.version = 2;
        store.save_employee(&employee).unwrap();
        assert_eq!(
            store.employee(employee.id).unwrap().full_name,
            "Ayu L. Putri"
        );
        // Replaying version 2 is a conflict, not a lost update.
        employee.version = 2;
        assert!(matches!(
            store.save_employee(&employee),
            Err(StoreError::Conflict { .. })
        ));
    }

    #[test]
    fn employee_search_uses_fts() {
        let mut store = store();
        store.save_employee(&employee(&store)).unwrap();
        let hits = store.search_employees("Ayu", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(
            store
                .search_employees("engineering", 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn onboarding_roundtrip() {
        let mut store = store();
        let employee = employee(&store);
        store.save_employee(&employee).unwrap();
        let mut plan = OnboardingPlan::start(
            employee.id,
            "Standard",
            vec![
                OnboardingStep::new("contract", "Sign contract", "documents"),
                OnboardingStep::new("laptop", "Issue laptop", "assets"),
            ],
            now(),
        )
        .unwrap();
        plan.complete_step("contract", "Rina", now()).unwrap();
        store.save_onboarding_plan(&plan).unwrap();
        let loaded = store.onboarding_plan_for(employee.id).unwrap().unwrap();
        assert_eq!(loaded.steps.len(), 2);
        assert_eq!(loaded.steps[0].status, StepStatus::Done);
        assert_eq!(loaded.status, OnboardingStatus::InProgress);
    }

    fn test_approval() -> ApprovalRequest {
        ApprovalRequest::new(
            hragents_core::approvals::ApprovalKind::PayrollSignOff,
            "Sign off payroll",
            "one line",
            "payroll_run",
            "run-1",
            now(),
        )
    }

    #[test]
    fn transact_commits_domain_write_and_audit_together() {
        let mut store = store();
        let actor = AuditActor::human(OperatorId::new(), "Rina");
        let approval = test_approval();
        store
            .transact(|tx| {
                tx.save_approval(&approval)?;
                tx.append_audit(
                    &actor,
                    "approval.created",
                    "approval",
                    &approval.id,
                    serde_json::json!({"kind": "payroll_sign_off"}),
                    now(),
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(store.list_approvals(false).unwrap().len(), 1);
        assert_eq!(store.audit_entries().unwrap().len(), 1);
        assert_eq!(store.verify_audit().unwrap().entries, 1);
    }

    #[test]
    fn transact_rolls_back_the_domain_write_when_audit_fails() {
        let mut store = store();
        let actor = AuditActor::human(OperatorId::new(), "Rina");
        let approval = test_approval();
        store
            .execute_batch(
                "CREATE TRIGGER audit_abort_test BEFORE INSERT ON audit_log
                 BEGIN
                   SELECT RAISE(ABORT, 'audit unavailable');
                 END;",
            )
            .unwrap();
        let result = store.transact(|tx| {
            tx.save_approval(&approval)?;
            tx.append_audit(
                &actor,
                "approval.created",
                "approval",
                &approval.id,
                serde_json::json!({}),
                now(),
            )?;
            Ok(())
        });
        assert!(result.is_err());
        assert!(
            store.list_approvals(false).unwrap().is_empty(),
            "the approval must not survive a failed receipt"
        );
        assert!(store.audit_entries().unwrap().is_empty());
        store
            .execute_batch("DROP TRIGGER audit_abort_test;")
            .unwrap();
    }

    #[test]
    fn transact_rolls_back_a_closure_error_after_a_write() {
        let mut store = store();
        let approval = test_approval();
        let result: StoreResult<()> = store.transact(|tx| {
            tx.save_approval(&approval)?;
            Err(StoreError::Corrupt("simulated crash".into()))
        });
        assert!(result.is_err());
        assert!(store.list_approvals(false).unwrap().is_empty());
    }

    #[test]
    fn outbox_queues_retries_and_completes_effects() {
        let mut store = store();
        let effect_id = store
            .transact(|tx| {
                tx.enqueue_effect(
                    EFFECT_DELETE_DOCUMENTS,
                    &serde_json::json!({"document_id": "d1"}),
                    now(),
                )
            })
            .unwrap();
        let effects = store.pending_effects().unwrap();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].id, effect_id);
        assert_eq!(effects[0].kind, EFFECT_DELETE_DOCUMENTS);

        store.fail_effect(&effect_id, "file is locked").unwrap();
        let effects = store.pending_effects().unwrap();
        assert_eq!(effects[0].attempts, 1);
        assert_eq!(effects[0].last_error.as_deref(), Some("file is locked"));

        store.complete_effect(&effect_id, now()).unwrap();
        assert!(store.pending_effects().unwrap().is_empty());
    }

    #[test]
    fn audit_chain_persists_and_verifies() {
        let mut store = store();
        let actor = AuditActor::human(OperatorId::new(), "Rina");
        store
            .append_audit(
                &actor,
                "employee.created",
                "employee",
                "e1",
                serde_json::json!({"name": "Ayu"}),
                now(),
            )
            .unwrap();
        store
            .append_audit(
                &actor,
                "employee.updated",
                "employee",
                "e1",
                serde_json::json!({"field": "phone"}),
                now().plus_seconds(1),
            )
            .unwrap();
        let verification = store.verify_audit().unwrap();
        assert_eq!(verification.entries, 2);
        assert_eq!(store.audit_head().unwrap(), verification.head_hash);
        let recent = store.audit_recent(1).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].action, "employee.updated");
        let both = store.audit_recent(10).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].action, "employee.created");
        // Direct tampering is blocked at the database level, not just detected.
        assert!(
            store
                .execute_batch(
                    "UPDATE audit_log SET payload_json = '{\"name\":\"Not Ayu\"}' WHERE seq = 0",
                )
                .is_err()
        );
        assert!(store.verify_audit().is_ok());
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn encrypted_database_reopens_with_the_key_and_rejects_a_wrong_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encrypted.db");
        let mut store = Store::open_encrypted(&path, "correct horse battery staple").unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        assert_eq!(
            store.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        drop(store);
        let reopened = Store::open_encrypted(&path, "correct horse battery staple").unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert!(Store::open_encrypted(&path, "wrong key").is_err());
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn rotation_resumes_after_database_rekey() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let documents = dir.path().join("documents");
        std::fs::create_dir_all(&documents).unwrap();
        let old_key = keyfile::generate_key().unwrap();
        let new_key = keyfile::generate_key().unwrap();
        let mut store = Store::open_encrypted(&db, &old_key).unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        store.checkpoint().unwrap();
        let old_document = document_crypto::derive_key(&old_key);
        std::fs::write(
            documents.join("doc"),
            document_crypto::encrypt(&old_document, b"secret").unwrap(),
        )
        .unwrap();
        keyfile::write_key(dir.path(), &old_key).unwrap();

        rotation::begin(dir.path(), &db, &old_key, &new_key).unwrap();
        store.rekey(&new_key).unwrap();
        drop(store);
        assert_eq!(
            keyfile::read_key(&dir.path().join("hragents.key")).unwrap(),
            old_key,
            "the key file stays old until the journal finishes"
        );

        let active = rotation::resume(dir.path(), &db).unwrap().unwrap();
        assert_eq!(active, new_key);
        // Resume completes the data rekey only: custody transfer and the
        // journal finish are the caller's explicit second phase.
        assert_eq!(
            keyfile::read_key(&dir.path().join("hragents.key")).unwrap(),
            old_key,
            "resume must not rewrite the legacy keyfile"
        );
        assert!(
            rotation::journal_path(dir.path()).exists(),
            "the journal survives resume until custody is transferred"
        );
        assert!(dir.path().join("hragents.db.pre-rotate").exists());
        keyfile::write_key(dir.path(), &new_key).unwrap();
        rotation::finish(dir.path()).unwrap();
        assert_eq!(
            keyfile::read_key(&dir.path().join("hragents.key")).unwrap(),
            new_key
        );
        assert!(!rotation::journal_path(dir.path()).exists());
        assert!(!dir.path().join("hragents.db.pre-rotate").exists());
        assert!(Store::open_encrypted(&db, &old_key).is_err());
        let reopened = Store::open_encrypted(&db, &new_key).unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert!(
            reopened
                .audit_entries()
                .unwrap()
                .iter()
                .any(|entry| entry.action == "security.key_rotation_resumed")
        );
        let stored = std::fs::read(documents.join("doc")).unwrap();
        assert_eq!(
            document_crypto::decrypt(&document_crypto::derive_key(&new_key), &stored).unwrap(),
            b"secret"
        );
        assert!(document_crypto::decrypt(&document_crypto::derive_key(&old_key), &stored).is_err());
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn rotation_restores_the_database_when_rekey_corrupted_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let old_key = keyfile::generate_key().unwrap();
        let new_key = keyfile::generate_key().unwrap();
        let mut store = Store::open_encrypted(&db, &old_key).unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        store.checkpoint().unwrap();
        keyfile::write_key(dir.path(), &old_key).unwrap();
        rotation::begin(dir.path(), &db, &old_key, &new_key).unwrap();
        drop(store);
        std::fs::write(&db, b"corrupted during rekey").unwrap();

        let active = rotation::resume(dir.path(), &db).unwrap().unwrap();
        assert_eq!(active, new_key);
        let reopened = Store::open_encrypted(&db, &new_key).unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert_eq!(reopened.integrity_check().unwrap(), "ok");
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn rotation_resume_restores_backup_when_database_file_is_missing() {
        // Regression: probing with open_encrypted on a missing path used
        // to create+migrate an empty DB that "opened" with the new key,
        // skipping the restore — and finish() then deleted the backup,
        // the only copy of the real data.
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let old_key = keyfile::generate_key().unwrap();
        let new_key = keyfile::generate_key().unwrap();
        let mut store = Store::open_encrypted(&db, &old_key).unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        store.checkpoint().unwrap();
        keyfile::write_key(dir.path(), &old_key).unwrap();
        rotation::begin(dir.path(), &db, &old_key, &new_key).unwrap();
        drop(store);
        std::fs::remove_file(&db).unwrap();
        std::fs::remove_file(dir.path().join("hragents.db-wal")).ok();
        std::fs::remove_file(dir.path().join("hragents.db-shm")).ok();

        let active = rotation::resume(dir.path(), &db).unwrap().unwrap();
        assert_eq!(active, new_key);
        let reopened = Store::open_encrypted(&db, &new_key).unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs"),
            "the pre-rotation backup must be restored, not an empty database"
        );
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn pending_journal_exposes_both_key_generations_and_quarantines() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let old_key = keyfile::generate_key().unwrap();
        let new_key = keyfile::generate_key().unwrap();
        let mut store = Store::open_encrypted(&db, &old_key).unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        store.checkpoint().unwrap();
        drop(store);
        rotation::begin(dir.path(), &db, &old_key, &new_key).unwrap();

        let pending = rotation::pending_journal(dir.path()).unwrap().unwrap();
        assert_eq!(pending.old_key, old_key);
        assert_eq!(pending.new_key, new_key);

        let quarantined = rotation::quarantine_journal(dir.path()).unwrap().unwrap();
        assert!(quarantined.is_file());
        assert!(!rotation::journal_path(dir.path()).exists());
        assert!(rotation::pending_journal(dir.path()).unwrap().is_none());
        // The database itself is untouched by quarantine.
        let reopened = Store::open_encrypted(&db, &old_key).unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn damaged_journal_blocks_resume_until_quarantined() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("hragents.db");
        let old_key = keyfile::generate_key().unwrap();
        let mut store = Store::open_encrypted(&db, &old_key).unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        drop(store);
        // Simulate a torn journal: sealed bytes that are not JSON.
        keyfile::seal_file(&rotation::journal_path(dir.path()), b"not json").unwrap();
        assert!(rotation::resume(dir.path(), &db).is_err());
        assert!(rotation::pending_journal(dir.path()).is_err());

        let quarantined = rotation::quarantine_journal(dir.path()).unwrap().unwrap();
        assert!(quarantined.is_file());
        assert_eq!(rotation::resume(dir.path(), &db).unwrap(), None);
        let reopened = Store::open_encrypted(&db, &old_key).unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn raw_hex_key_opens_without_a_passphrase_kdf() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hex-key.db");
        let key = "0123456789abcdef".repeat(4);
        assert_eq!(key.len(), 64);
        {
            let mut store = Store::open_encrypted(&path, &key).unwrap();
            store
                .set_company("Nusantara Labs", None, None, now())
                .unwrap();
        }
        let reopened = Store::open_encrypted(&path, &key).unwrap();
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert!(Store::open_encrypted(&path, &"f".repeat(64)).is_err());
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn plaintext_database_is_converted_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hragents.db");
        {
            let mut plain = Store::open(&path).unwrap();
            plain
                .set_company("Nusantara Labs", None, None, now())
                .unwrap();
        }
        assert!(keyfile::is_plaintext_sqlite(&path).unwrap());
        Store::encrypt_plaintext_in_place(&path, "installation key").unwrap();
        assert!(!keyfile::is_plaintext_sqlite(&path).unwrap());
        assert!(!path.with_extension("plaintext-old").exists());
        let encrypted = Store::open_encrypted(&path, "installation key").unwrap();
        assert_eq!(
            encrypted.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert!(Store::open_encrypted(&path, "wrong key").is_err());
        assert!(Store::open(&path).is_err());
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn interrupted_conversion_resume_installs_verified_staging_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hragents.db");
        {
            let mut plain = Store::open(&path).unwrap();
            plain
                .set_company("Nusantara Labs", None, None, now())
                .unwrap();
            plain.checkpoint().unwrap();
            // Build the encrypted staging copy exactly as the first
            // conversion attempt would, then simulate the crash between
            // staging the plaintext aside and installing the copy.
            let tmp = path.with_extension("encrypting");
            plain
                .backup_with_key(&tmp, Some("installation key"))
                .unwrap();
        }
        let old = path.with_extension("plaintext-old");
        std::fs::rename(&path, &old).unwrap();
        assert!(!path.exists());
        // Resume: the verified staging copy is installed, plaintext gone.
        Store::encrypt_plaintext_in_place(&path, "installation key").unwrap();
        assert!(path.exists());
        assert!(!old.exists());
        assert!(!path.with_extension("encrypting").exists());
        let encrypted = Store::open_encrypted(&path, "installation key").unwrap();
        assert_eq!(
            encrypted.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn interrupted_conversion_with_bad_staging_restores_plaintext_and_converts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hragents.db");
        {
            let mut plain = Store::open(&path).unwrap();
            plain
                .set_company("Nusantara Labs", None, None, now())
                .unwrap();
        }
        let old = path.with_extension("plaintext-old");
        let tmp = path.with_extension("encrypting");
        std::fs::write(&tmp, b"torn staging copy").unwrap();
        std::fs::rename(&path, &old).unwrap();
        assert!(!path.exists());
        // Resume with an unusable staging copy: plaintext is restored
        // and a fresh conversion completes.
        Store::encrypt_plaintext_in_place(&path, "installation key").unwrap();
        assert!(!old.exists());
        assert!(!tmp.exists());
        let encrypted = Store::open_encrypted(&path, "installation key").unwrap();
        assert_eq!(
            encrypted.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn encrypted_backup_requires_the_same_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hragents.db");
        let backup_path = dir.path().join("hragents-backup.db");
        let mut store = Store::open_encrypted(&path, "installation key").unwrap();
        store
            .set_company("Nusantara Labs", None, None, now())
            .unwrap();
        let size = store.backup_to(&backup_path).unwrap();
        assert!(size > 0);
        assert!(!keyfile::is_plaintext_sqlite(&backup_path).unwrap());
        assert!(Store::open(&backup_path).is_err());
        let restored = Store::open_encrypted(&backup_path, "installation key").unwrap();
        assert_eq!(
            restored.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert!(Store::open_encrypted(&backup_path, "wrong key").is_err());
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn encrypted_v21_database_migrates_to_current_and_snapshot_stays_at_v21() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hragents.db");
        let key = keyfile::generate_key().unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            apply_key(&conn, &key).unwrap();
            let mut store = Store {
                conn,
                path: path.clone(),
                key: Some(key.clone()),
            };
            store.configure().unwrap();
            store.migrate_to(21).unwrap();
            store
                .set_company("Nusantara Labs", None, None, now())
                .unwrap();
            store.save_employee(&employee(&store)).unwrap();
            store.checkpoint().unwrap();
        }

        let reopened = Store::open_encrypted(&path, &key).unwrap();
        assert_eq!(reopened.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(
            reopened.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert_eq!(reopened.list_employees().unwrap().len(), 1);
        drop(reopened);

        let backups = dir.path().join("backups");
        assert!(
            !backups.join("backups").exists(),
            "snapshot verification must not recurse into backups/backups"
        );
        let snapshots: Vec<PathBuf> = std::fs::read_dir(&backups)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .is_some_and(|name| name.starts_with("pre-migration-v21-"))
            })
            .collect();
        assert_eq!(snapshots.len(), 1, "exactly one pre-migration snapshot");
        let snapshot = Store::open_read_only_encrypted(&snapshots[0], &key).unwrap();
        assert_eq!(
            snapshot.schema_version().unwrap(),
            21,
            "the rollback snapshot must remain at v21, not be migrated in place"
        );
        assert_eq!(
            snapshot.company_name().unwrap().as_deref(),
            Some("Nusantara Labs")
        );
        assert_eq!(snapshot.list_employees().unwrap().len(), 1);
    }

    #[test]
    fn growth_offboarding_and_document_requests_roundtrip() {
        let mut store = store();
        let employee = employee(&store);
        store.save_employee(&employee).unwrap();

        let cycle = ReviewCycle::new(
            "2026 H2",
            BusinessDate::parse("2026-07-01").unwrap(),
            BusinessDate::parse("2026-12-31").unwrap(),
            now(),
        )
        .unwrap();
        store.save_review_cycle(&cycle).unwrap();
        assert_eq!(store.list_review_cycles().unwrap().len(), 1);
        let mut assignment =
            ReviewAssignment::new(cycle.id, employee.id, "Ayu", ReviewForm::standard(), now())
                .unwrap();
        assignment.send(now()).unwrap();
        store.save_review_assignment(&assignment).unwrap();
        assert_eq!(
            store.list_review_assignments(Some(cycle.id)).unwrap().len(),
            1
        );

        let mut goal = Goal::new(employee.id, "Ship the desktop beta", now()).unwrap();
        goal.activate().unwrap();
        goal.set_progress(4_000).unwrap();
        store.save_goal(&goal).unwrap();
        assert_eq!(
            store.list_goals(Some(employee.id)).unwrap()[0].progress_bp,
            4_000
        );

        let mut plan = OffboardingPlan::start(
            employee.id,
            BusinessDate::parse("2026-12-31").unwrap(),
            vec![OffboardingStep::new("assets", "Return laptop", "IT")],
            now(),
        )
        .unwrap();
        plan.complete_step("assets", "IT", now()).unwrap();
        store.save_offboarding_plan(&plan).unwrap();
        let loaded = store.offboarding_plan_for(employee.id).unwrap().unwrap();
        assert_eq!(loaded.steps.len(), 1);

        let request = DocumentRequest::new(
            employee.id,
            "KTP",
            Some(BusinessDate::parse("2026-11-10").unwrap()),
            now(),
        )
        .unwrap();
        store.save_document_request(&request).unwrap();
        assert_eq!(
            store
                .list_document_requests(Some(employee.id))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn applications_page_filters_and_paginates_in_sql() {
        let mut store = store();
        let job = Job {
            id: JobId::new(),
            title: "Backend Engineer".into(),
            org_unit: "Product".into(),
            location: "Jakarta".into(),
            employment_type: "full_time".into(),
            status: JobStatus::Open,
            openings: 1,
            rubric_id: None,
            created_at: now(),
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
        store.save_job(&job).unwrap();
        let mut make = |name: &str, stage: ApplicationStage, created_ms: i64| {
            let candidate = Candidate {
                id: CandidateId::new(),
                full_name: name.to_owned(),
                email: None,
                phone: None,
                source: "test".into(),
                headline: None,
                location: None,
                consent: ConsentStatus::Granted,
                major: None,
                university: None,
                accreditation: None,
                gpa_centi: None,
                experience_months: None,
                address: None,
                document_ids: Vec::new(),
                created_at: UtcInstant::from_millis(created_ms).unwrap(),
            };
            store.save_candidate(&candidate).unwrap();
            let application = Application {
                id: ApplicationId::new(),
                candidate_id: candidate.id,
                job_id: job.id,
                stage,
                priority: 0,
                created_at: UtcInstant::from_millis(created_ms).unwrap(),
                updated_at: UtcInstant::from_millis(created_ms).unwrap(),
                rejection_reason: None,
                rejected_by: None,
                talent_pool: false,
                candidate_name: None,
            };
            store.save_application(&application).unwrap();
            application
        };
        let base = 1_760_000_000_000;
        let dimas = make("Dimas Pratama", ApplicationStage::Review, base);
        let sari = make("Sari Wulandari", ApplicationStage::Interview, base + 1_000);
        let budi = make("Budi Santoso", ApplicationStage::Review, base + 2_000);

        // Text filter matches candidate name; candidate_name is joined in.
        let (hits, total) = store
            .list_applications_paged(None, None, Some("dimas"), "newest", 25, 0)
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(hits[0].id, dimas.id);
        assert_eq!(hits[0].candidate_name.as_deref(), Some("Dimas Pratama"));
        // Stage filter.
        let (reviews, total) = store
            .list_applications_paged(None, Some("review"), None, "newest", 25, 0)
            .unwrap();
        assert_eq!(total, 2);
        assert!(
            reviews
                .iter()
                .all(|app| app.stage == ApplicationStage::Review)
        );
        // Paging slices after filtering/ordering.
        let (page, total) = store
            .list_applications_paged(None, None, None, "newest", 2, 0)
            .unwrap();
        assert_eq!(total, 3);
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].id, budi.id);
        let (page2, _) = store
            .list_applications_paged(None, None, None, "newest", 2, 2)
            .unwrap();
        assert_eq!(page2.len(), 1);
        assert_eq!(page2[0].id, dimas.id);
        // Name sort.
        let (by_name, _) = store
            .list_applications_paged(None, None, None, "name", 25, 0)
            .unwrap();
        assert_eq!(by_name[0].candidate_name.as_deref(), Some("Budi Santoso"));
        assert_eq!(by_name[2].id, sari.id);
        // Per-candidate lookup for deep links.
        let for_candidate = store
            .applications_for_candidate(dimas.candidate_id)
            .unwrap();
        assert_eq!(for_candidate.len(), 1);
        assert_eq!(for_candidate[0].id, dimas.id);
    }

    #[test]
    fn hiring_comms_roundtrip() {
        use hragents_core::hiring_comms::{
            CandidateMessage, FeedbackReport, InterviewSlot, MessageChannel, MessageKind, Offer,
            ScheduleProposal, SlotMode,
        };
        use std::collections::BTreeMap;
        let mut store = store();
        let job = Job {
            id: JobId::new(),
            title: "Backend Engineer".into(),
            org_unit: "Product".into(),
            location: "Jakarta".into(),
            employment_type: "full_time".into(),
            status: JobStatus::Open,
            openings: 1,
            rubric_id: None,
            created_at: now(),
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
        store.save_job(&job).unwrap();
        let candidate = Candidate {
            id: CandidateId::new(),
            full_name: "Dimas Pratama".into(),
            email: None,
            phone: None,
            source: "test".into(),
            headline: None,
            location: None,
            consent: ConsentStatus::Granted,
            major: None,
            university: None,
            accreditation: None,
            gpa_centi: None,
            experience_months: None,
            address: None,
            document_ids: Vec::new(),
            created_at: now(),
        };
        store.save_candidate(&candidate).unwrap();
        let application = Application {
            id: ApplicationId::new(),
            candidate_id: candidate.id,
            job_id: job.id,
            stage: ApplicationStage::Review,
            priority: 0,
            created_at: now(),
            updated_at: now(),
            rejection_reason: None,
            rejected_by: None,
            talent_pool: false,
            candidate_name: None,
        };
        store.save_application(&application).unwrap();
        let application_id = application.id;
        let candidate_id = candidate.id;

        let proposal = ScheduleProposal::propose(
            application_id,
            vec![InterviewSlot {
                starts_at: now().plus_seconds(86_400),
                duration_minutes: 60,
                mode: SlotMode::Remote,
                location: None,
            }],
            now(),
        )
        .unwrap();
        store.save_schedule_proposal(&proposal).unwrap();
        let loaded = store.list_schedule_proposals(Some(application_id)).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].slots.len(), 1);

        let mut offer = Offer::draft(
            application_id,
            "Backend Engineer",
            Some(Money::from_rupiah(12_000_000).unwrap()),
            None,
            None,
            Some("Start after the current notice period.".into()),
            now(),
        )
        .unwrap();
        offer.approve().unwrap();
        offer.send().unwrap();
        store.save_offer(&offer).unwrap();
        let loaded = store.list_offers(Some(application_id)).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].position_title, "Backend Engineer");
        assert_eq!(
            loaded[0].note.as_deref(),
            Some("Start after the current notice period.")
        );
        assert_eq!(
            loaded[0].salary_sen,
            Some(Money::from_rupiah(12_000_000).unwrap())
        );

        let mut message = CandidateMessage::draft(
            candidate_id,
            Some(application_id),
            MessageKind::Interview,
            MessageChannel::Email,
            Some("Interview invitation".into()),
            "We would like to invite you to interview next week.",
            now(),
        )
        .unwrap();
        message.queue().unwrap();
        message.mark_sent(now()).unwrap();
        store.save_message(&message).unwrap();
        let messages = store.list_messages(Some(application_id)).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].kind, MessageKind::Interview);
        assert_eq!(messages[0].sent_at, Some(now()));

        let report = FeedbackReport {
            id: FeedbackId::new(),
            application_id,
            candidate_name: "Dimas".into(),
            job_title: "Backend".into(),
            summary: "Strong interview.".into(),
            strengths: vec!["skills".into()],
            growth_areas: vec![],
            created_at: now(),
        };
        let _ = BTreeMap::<String, String>::new();
        store.save_feedback(&report).unwrap();
        let loaded = store.feedback_for(application_id).unwrap().unwrap();
        assert_eq!(loaded.strengths, vec!["skills".to_owned()]);
        assert!(loaded.summary.contains("Strong interview"));
    }

    #[test]
    fn backup_copies_a_verifiable_database() {
        let mut store = store();
        store.save_employee(&employee(&store)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.db");
        let size = store.backup_to(&path).unwrap();
        assert!(size > 0);
        let copy = Store::open(&path).unwrap();
        assert_eq!(copy.query_count("employees").unwrap(), 1);
    }

    #[test]
    fn read_only_connection_reads_committed_rows_and_refuses_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("read-only.db");
        let mut writer = Store::open(&path).unwrap();
        writer
            .set_setting("read.test", &serde_json::json!({"ok": true}), now())
            .unwrap();
        writer.checkpoint().unwrap();
        let mut reader = Store::open_read_only(&path).unwrap();
        assert_eq!(
            reader.setting("read.test").unwrap(),
            Some(serde_json::json!({"ok": true}))
        );
        assert!(
            reader
                .set_setting("read.other", &serde_json::json!(1), now())
                .is_err(),
            "query_only must reject writes"
        );
    }

    #[test]
    fn read_only_connection_reads_while_a_writer_transaction_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concurrent-read.db");
        let mut writer = Store::open(&path).unwrap();
        writer
            .set_setting("committed", &serde_json::json!(1), now())
            .unwrap();
        writer.checkpoint().unwrap();
        let tx = writer
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        tx.execute(
            "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES ('pending', '2', 1)",
            [],
        )
        .unwrap();
        let reader = Store::open_read_only(&path).unwrap();
        assert_eq!(
            reader.setting("committed").unwrap(),
            Some(serde_json::json!(1))
        );
        assert_eq!(reader.setting("pending").unwrap(), None);
        tx.rollback().unwrap();
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn read_only_encrypted_connection_reads_committed_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("read-only-encrypted.db");
        let key = "read-only-test-key";
        let mut writer = Store::open_encrypted(&path, key).unwrap();
        writer
            .set_setting("read.test", &serde_json::json!("encrypted"), now())
            .unwrap();
        writer.checkpoint().unwrap();
        let mut reader = Store::open_read_only_encrypted(&path, key).unwrap();
        assert_eq!(
            reader.setting("read.test").unwrap(),
            Some(serde_json::json!("encrypted"))
        );
        assert!(Store::open_read_only_encrypted(&path, "wrong-key").is_err());
        assert!(
            reader
                .set_setting("read.other", &serde_json::json!(1), now())
                .is_err()
        );
    }

    #[test]
    fn leave_and_payroll_roundtrip() {
        let mut store = store();
        let mut employee = employee(&store);
        employee.version = 1;
        store.save_employee(&employee).unwrap();
        let leave_type = LeaveType::annual("Annual leave", 12);
        store.save_leave_type(&leave_type).unwrap();
        let mut balance = LeaveBalance::new(employee.id, leave_type.id, 2026, 24);
        let mut request = LeaveRequest::record(
            employee.id,
            leave_type.id,
            BusinessDate::parse("2026-11-09").unwrap(),
            BusinessDate::parse("2026-11-10").unwrap(),
            4,
            OperatorId::new(),
            "family event",
            now(),
        )
        .unwrap();
        request.submit(&mut balance).unwrap();
        store.save_leave_balance(&balance).unwrap();
        store.save_leave_request(&request).unwrap();
        assert_eq!(
            store
                .list_leave_requests(Some(LeaveStatus::Pending))
                .unwrap()
                .len(),
            1
        );
        // SQL-side employee filter: the owner's requests only, and an
        // employee with none matches nothing.
        assert_eq!(
            store
                .list_leave_requests_filtered(None, Some(employee.id), None)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list_leave_requests_filtered(
                    Some(LeaveStatus::Pending),
                    Some(hragents_core::ids::EmployeeId::new()),
                    None,
                )
                .unwrap()
                .len(),
            0
        );
        // Overlap window: the request covers 2026-11-09..10.
        assert_eq!(
            store
                .list_leave_requests_filtered(
                    None,
                    None,
                    Some((
                        BusinessDate::parse("2026-11-10").unwrap(),
                        BusinessDate::parse("2026-11-20").unwrap(),
                    )),
                )
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list_leave_requests_filtered(
                    None,
                    None,
                    Some((
                        BusinessDate::parse("2026-12-01").unwrap(),
                        BusinessDate::parse("2026-12-31").unwrap(),
                    )),
                )
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            store
                .leave_balance(employee.id, leave_type.id, 2026)
                .unwrap()
                .unwrap()
                .pending_x2,
            4
        );

        let mut run = PayrollRun::new(
            PayrollKind::Monthly,
            BusinessDate::parse("2026-11-01").unwrap(),
            now(),
        );
        run.status = RunStatus::Computed;
        run.anomalies
            .push(hragents_core::payroll::PayrollAnomaly::error(
                "test",
                Some(employee.id),
                "fixture",
            ));
        run.totals = PayrollTotals::default();
        store.save_payroll_run(&run).unwrap();
        let loaded = store.payroll_run(run.id).unwrap();
        assert_eq!(loaded.status, RunStatus::Computed);
        assert_eq!(loaded.anomalies[0].severity, Severity::Error);
    }

    #[test]
    fn job_rubric_roundtrip_and_validation() {
        use hragents_core::hiring::{Dimension, Rubric};
        let mut store = store();
        let job = Job {
            id: JobId::new(),
            title: "Finance Staff".into(),
            org_unit: "Finance".into(),
            location: "Jakarta".into(),
            employment_type: "full_time".into(),
            status: JobStatus::Open,
            openings: 1,
            rubric_id: None,
            created_at: now(),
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
        store.save_job(&job).unwrap();
        assert!(store.job_rubric(job.id).unwrap().is_none());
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
        store.save_job_rubric(job.id, &rubric).unwrap();
        let loaded = store.job_rubric(job.id).unwrap().unwrap();
        assert_eq!(loaded.id, "finance-v1");
        assert_eq!(
            store.job(job.id).unwrap().rubric_id.as_deref(),
            Some("finance-v1")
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
        assert!(store.save_job_rubric(job.id, &bad).is_err());
        assert!(store.save_job_rubric(JobId::new(), &rubric).is_err());
    }

    #[test]
    fn policy_documents_crud_and_validation() {
        use hragents_core::policy::PolicyDocument;
        let mut store = store();
        assert!(store.list_policy_documents().unwrap().is_empty());
        let doc = PolicyDocument {
            slug: "cuti-tahunan".into(),
            title: "Cuti tahunan".into(),
            body: "Karyawan mendapat 12 hari cuti tahunan setiap tahun.".into(),
            effective_from: None,
            owner: Some("HR".into()),
        };
        store.save_policy_document(&doc).unwrap();
        assert_eq!(store.list_policy_documents().unwrap().len(), 1);
        let short = PolicyDocument {
            slug: "x".into(),
            title: "".into(),
            body: "short".into(),
            effective_from: None,
            owner: None,
        };
        assert!(store.save_policy_document(&short).is_err());
        store.delete_policy_document("cuti-tahunan").unwrap();
        assert!(store.list_policy_documents().unwrap().is_empty());
        assert!(store.delete_policy_document("missing").is_err());
    }
}
