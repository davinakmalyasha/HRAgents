//! Employee retention: dry-run inventory, passphrase-protected archive, and
//! anonymization of the live profile while statutory payroll/audit evidence
//! remains intact.

use super::{AppError, AppResult, AppService};
use base64::Engine;
use hragents_core::Role;
use hragents_core::audit::{AuditEntry, hex_sha256};
use hragents_core::compensation::Compensation;
use hragents_core::compliance::EmployeeArchiveRecord;
use hragents_core::error::DomainError;
use hragents_core::ids::{EmployeeId, OperatorId};
use hragents_core::leave::{LeaveBalance, LeaveRequest};
use hragents_core::payroll::{PayrollAnomaly, PayrollLine, PayrollOperatorInput, RunStatus};
use hragents_core::people::{Contract, Document, DocumentOwnerType, Employee, EmploymentStatus};
use hragents_core::statutory::canonical_json_hash;
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_store::{EFFECT_DELETE_DOCUMENTS, archive_crypto};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

const ARCHIVE_FORMAT: &str = "hragents.employee-archive.v1";
/// Upper bound for an archive accepted for verification: the file is read
/// fully into memory (and every embedded document decoded), so an
/// unbounded path is a memory-exhaustion vector.
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmployeeRetentionPreview {
    pub employee_id: String,
    pub employee_no: String,
    pub employee_name: String,
    pub end_date: Option<String>,
    pub eligible: bool,
    pub block_reasons: Vec<String>,
    pub documents: usize,
    pub payroll_runs: usize,
    pub audit_entries: usize,
    pub residual_pii: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnonymizeEmployeeInput {
    pub employee_id: EmployeeId,
    pub confirmation: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEmployeeInput {
    pub employee_id: EmployeeId,
    pub path: String,
    pub passphrase: String,
    pub passphrase_confirmation: String,
    pub confirmation: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmployeeRetentionResult {
    pub employee: Employee,
    pub archive: Option<EmployeeArchiveRecord>,
    pub documents_queued: usize,
    pub residual_pii: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmployeeArchiveVerification {
    pub employee_id: String,
    pub employee_name: String,
    pub created_at: UtcInstant,
    pub documents: usize,
    pub payroll_runs: usize,
    pub audit_entries: usize,
    pub manifest_hash: String,
}

#[derive(Serialize, Deserialize)]
struct ArchivedDocument {
    document: Document,
    content_base64: String,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
struct ArchivedPayrollRun {
    id: String,
    kind: hragents_core::payroll::PayrollKind,
    period: BusinessDate,
    status: RunStatus,
    line: PayrollLine,
    operator_input: Option<PayrollOperatorInput>,
    anomalies: Vec<PayrollAnomaly>,
    approved_at: Option<UtcInstant>,
    approved_by: Option<OperatorId>,
    rate_table_ids: Vec<hragents_core::ids::RateTableId>,
}

#[derive(Serialize, Deserialize)]
struct ArchiveManifest {
    employee_id: String,
    document_hashes: Vec<(String, String)>,
    payroll_run_ids: Vec<String>,
    audit_entries: usize,
    compensations: usize,
    contracts: usize,
    leave_requests: usize,
    leave_balances: usize,
}

#[derive(Serialize, Deserialize)]
struct EmployeeArchivePayload {
    format: String,
    created_at: UtcInstant,
    employee: Employee,
    compensations: Vec<Compensation>,
    contracts: Vec<Contract>,
    leave_requests: Vec<LeaveRequest>,
    leave_balances: Vec<LeaveBalance>,
    payroll_runs: Vec<ArchivedPayrollRun>,
    documents: Vec<ArchivedDocument>,
    audit_entries: Vec<AuditEntry>,
    manifest: ArchiveManifest,
    manifest_hash: String,
}

/// What anonymization deliberately does NOT erase, derived from the
/// tables the anonymize path actually touches. Shown in the preview and
/// result so the operator signs off on the real remainder.
fn residual_pii() -> Vec<String> {
    vec![
        "Signed payroll snapshots retain the employee name and amounts.".into(),
        "The append-only audit chain may retain names in historical payloads (including the anonymization receipts).".into(),
        "Employee number, job, unit, and hire/end dates remain for statutory reconciliation.".into(),
        "Compensation rows, contracts, leave balances/requests (including reasons), and the offboarding plan remain linked to the retained employee number.".into(),
        "Notifications and growth/review records may still mention the employee or their id.".into(),
        "The append-only audit chain retains historical portal login/punch, complaint, email receipt, and WhatsApp/SMS receipt entries (including the employee number/id in their payloads); the live rows are deleted by anonymization but those audit entries remain.".into(),
        "A candidate record for the same person, if one exists, is separate and is governed by candidate erasure, not this anonymization.".into(),
        "Import-batch items may retain the original document filename.".into(),
        "Pre-migration snapshots, auto-backups, and pre-restore snapshot folders retain full copies until they are pruned or rotated; purge backups containing erased subjects.".into(),
    ]
}

impl AppService {
    pub(crate) fn employee_retention_blockers(
        &self,
        employee: &Employee,
    ) -> AppResult<Vec<String>> {
        let today = BusinessDate::today();
        let mut blockers = Vec::new();
        if employee.full_name.starts_with("Anonymized employee ") {
            blockers.push("the live employee profile is already anonymized".into());
        }
        if employee.status != EmploymentStatus::Exited {
            blockers.push("the employee is still active, on probation, or on notice".into());
        }
        match employee.end_date {
            None => blockers.push("the employee has no end date".into()),
            Some(end_date) if end_date > today => {
                blockers.push("the employee end date is still in the future".into())
            }
            Some(_) => {}
        }
        if self
            .store()
            .list_retention_holds()?
            .iter()
            .any(|hold| hold.subject_id == employee.id.to_string() && hold.blocks(today))
        {
            blockers.push("an active retention hold blocks anonymization".into());
        }
        let unresolved = usize::try_from(
            self.store()
                .count_unresolved_payroll_runs_for_employee(employee.id)?,
        )
        .unwrap_or(usize::MAX);
        if unresolved > 0 {
            blockers.push(format!(
                "{unresolved} draft/computed payroll run(s) still include this employee"
            ));
        }
        Ok(blockers)
    }

    pub(crate) fn employee_retention_policy_blocker(
        &self,
        employee: &Employee,
    ) -> AppResult<Option<String>> {
        let today = BusinessDate::today();
        let policy = self
            .store()
            .list_retention_policies()?
            .into_iter()
            .find(|policy| policy.active && policy.record_type == "employee_contact");
        let Some(policy) = policy else {
            return Ok(Some(
                "no active employee-contact retention policy is configured".into(),
            ));
        };
        let Some(end_date) = employee.end_date else {
            return Ok(Some("the employee has no end date".into()));
        };
        if policy.due_on(end_date) > today {
            return Ok(Some(
                "the employee-contact retention period has not elapsed".into(),
            ));
        }
        Ok(None)
    }

    pub fn employee_retention_preview(
        &self,
        employee_id: EmployeeId,
    ) -> AppResult<EmployeeRetentionPreview> {
        self.require_session_pub()?;
        let employee = self.store().employee(employee_id)?;
        let mut block_reasons = self.employee_retention_blockers(&employee)?;
        if let Some(blocker) = self.employee_retention_policy_blocker(&employee)? {
            block_reasons.push(blocker);
        }
        let documents = self
            .store()
            .list_documents(DocumentOwnerType::Employee, &employee_id.to_string())?;
        // Counted in SQL: loading every run/line and the whole audit
        // chain per preview does not scale with company history.
        let payroll_runs =
            usize::try_from(self.store().count_payroll_runs_for_employee(employee_id)?)
                .unwrap_or(usize::MAX);
        let audit_entries = usize::try_from(
            self.store()
                .count_audit_entries_for_subject(&employee_id.to_string())?,
        )
        .unwrap_or(usize::MAX);
        Ok(EmployeeRetentionPreview {
            employee_id: employee_id.to_string(),
            employee_no: employee.employee_no,
            employee_name: employee.full_name,
            end_date: employee.end_date.map(|date| date.to_string()),
            eligible: block_reasons.is_empty(),
            block_reasons,
            documents: documents.len(),
            payroll_runs,
            audit_entries,
            residual_pii: residual_pii(),
        })
    }

    fn validate_retention_action(
        &self,
        employee_id: EmployeeId,
        confirmation: &str,
        reason: &str,
    ) -> AppResult<Employee> {
        let employee = self.store().employee(employee_id)?;
        if confirmation.trim() != employee.employee_no {
            return Err(AppError::Domain(DomainError::validation(
                "E_RETENTION_CONFIRMATION",
                "type the employee number to confirm irreversible anonymization",
            )));
        }
        if reason.trim().len() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_RETENTION_REASON",
                "anonymization needs a reason of at least ten characters",
            )));
        }
        let mut blockers = self.employee_retention_blockers(&employee)?;
        if let Some(blocker) = self.employee_retention_policy_blocker(&employee)? {
            blockers.push(blocker);
        }
        if !blockers.is_empty() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_EMPLOYEE_RETENTION_BLOCKED",
                blockers.join("; "),
            )));
        }
        Ok(employee)
    }

    fn employee_document_paths(&self, employee_id: EmployeeId) -> AppResult<Vec<String>> {
        Ok(self
            .store()
            .list_documents(DocumentOwnerType::Employee, &employee_id.to_string())?
            .into_iter()
            .filter_map(|document| self.store().document_path(document.id).ok())
            .collect())
    }

    fn build_employee_archive(&mut self, employee: &Employee) -> AppResult<EmployeeArchivePayload> {
        let employee_id = employee.id;
        let employee_ref = employee_id.to_string();
        let compensations = self.store().list_compensations(employee_id)?;
        // Per-employee indexed queries only: an archive must never
        // hydrate a decade of contracts/leave/runs to extract one person.
        let contracts: Vec<Contract> = self.store().contracts_for_employee(employee_id)?;
        let leave_requests: Vec<LeaveRequest> =
            self.store()
                .list_leave_requests_filtered(None, Some(employee_id), None)?;
        let mut leave_balances: Vec<LeaveBalance> = Vec::new();
        for year in employee.hire_date.year()..=BusinessDate::today().year() {
            leave_balances.extend(
                self.store()
                    .list_leave_balances_for_employee(employee_id, year)?,
            );
        }
        let payroll_runs: Vec<ArchivedPayrollRun> = self
            .store()
            .payroll_runs_for_employee(employee_id)?
            .into_iter()
            .filter_map(|run| {
                let line = run
                    .lines
                    .iter()
                    .find(|line| line.employee_id == employee_id)?
                    .clone();
                let operator_input = run
                    .operator_inputs
                    .iter()
                    .find(|input| input.employee_id == Some(employee_id))
                    .cloned();
                let anomalies = run
                    .anomalies
                    .iter()
                    .filter(|anomaly| {
                        anomaly.employee_id.is_none() || anomaly.employee_id == Some(employee_id)
                    })
                    .cloned()
                    .collect();
                Some(ArchivedPayrollRun {
                    id: run.id.to_string(),
                    kind: run.kind,
                    period: run.period,
                    status: run.status,
                    line,
                    operator_input,
                    anomalies,
                    approved_at: run.approved_at,
                    approved_by: run.approved_by,
                    rate_table_ids: run.rate_table_ids,
                })
            })
            .collect();
        let mut documents = Vec::new();
        for metadata in self
            .store()
            .list_documents(DocumentOwnerType::Employee, &employee_ref)?
        {
            let (_, bytes) = self.read_document(metadata.id)?;
            let hash = hex_sha256(&bytes);
            if hash != metadata.sha256 {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_ARCHIVE_DOCUMENT_HASH",
                    format!("document {} failed its stored hash", metadata.id),
                )));
            }
            documents.push(ArchivedDocument {
                document: metadata,
                content_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
                sha256: hash,
            });
        }
        let audit_entries: Vec<AuditEntry> = self
            .store()
            .audit_entries()?
            .into_iter()
            .filter(|entry| {
                entry.subject_id == employee_ref
                    || entry.payload.to_string().contains(&employee_ref)
            })
            .collect();
        let manifest = ArchiveManifest {
            employee_id: employee_ref,
            document_hashes: documents
                .iter()
                .map(|document| (document.document.id.to_string(), document.sha256.clone()))
                .collect(),
            payroll_run_ids: payroll_runs.iter().map(|run| run.id.clone()).collect(),
            audit_entries: audit_entries.len(),
            compensations: compensations.len(),
            contracts: contracts.len(),
            leave_requests: leave_requests.len(),
            leave_balances: leave_balances.len(),
        };
        let manifest_hash = canonical_json_hash(&manifest);
        Ok(EmployeeArchivePayload {
            format: ARCHIVE_FORMAT.to_owned(),
            created_at: UtcInstant::now(),
            employee: employee.clone(),
            compensations,
            contracts,
            leave_requests,
            leave_balances,
            payroll_runs,
            documents,
            audit_entries,
            manifest,
            manifest_hash,
        })
    }

    fn write_archive_atomically(path: &Path, bytes: &[u8]) -> AppResult<()> {
        if path.exists() {
            return Err(AppError::Export(format!(
                "archive destination already exists: {}",
                path.display()
            )));
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let temporary = path.with_extension("tmp");
        // Every failure branch removes the .tmp sibling: a leaked temp
        // is a second sealed copy of the same archive.
        let attempt = (|| -> AppResult<()> {
            let mut file = std::fs::File::create(&temporary)
                .map_err(|error| AppError::Export(error.to_string()))?;
            file.write_all(bytes)
                .map_err(|error| AppError::Export(error.to_string()))?;
            file.sync_all()
                .map_err(|error| AppError::Export(error.to_string()))?;
            drop(file);
            let _ = hragents_store::security::protect_path(&temporary);
            std::fs::rename(&temporary, path)
                .map_err(|error| AppError::Export(error.to_string()))?;
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                hragents_store::security::sync_dir(parent).map_err(AppError::Export)?;
            }
            let _ = hragents_store::security::protect_path(path);
            Ok(())
        })();
        if attempt.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        attempt
    }

    /// Settings key holding the pending-archive intent for one employee
    /// (path + sealed hash), persisted before the archive file is
    /// written so a crash between the file landing and the anonymizing
    /// transaction is resumable instead of stranding a sealed PII
    /// archive with no database record.
    fn archive_intent_key(employee_id: EmployeeId) -> String {
        format!("archive_pending:{employee_id}")
    }

    fn load_archive_intent(&self, employee_id: EmployeeId) -> Option<(PathBuf, Option<String>)> {
        let value = self
            .store()
            .setting(&Self::archive_intent_key(employee_id))
            .ok()??;
        let path = value.get("path")?.as_str()?.to_owned();
        let sha256 = value
            .get("archive_sha256")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        Some((PathBuf::from(path), sha256))
    }

    fn apply_employee_anonymization(
        &mut self,
        employee_id: EmployeeId,
        reason: &str,
        archive: Option<EmployeeArchiveRecord>,
        now: UtcInstant,
    ) -> AppResult<EmployeeRetentionResult> {
        self.require_reauth_pub()?;
        let actor = self.actor()?;
        let paths = self.employee_document_paths(employee_id)?;
        let document_count = paths.len();
        let subject_name = self
            .store()
            .employee(employee_id)
            .map(|employee| employee.full_name)
            .unwrap_or_default();
        let subject_id = employee_id.to_string();
        let archive_name = archive.as_ref().map(|item| item.archive_name.clone());
        let archive_hash = archive.as_ref().map(|item| item.archive_sha256.clone());
        self.store_mut().transact(|tx| {
            if let Some(archive) = &archive {
                tx.save_employee_archive(archive)?;
                tx.append_audit(
                    &actor,
                    "employee.archived",
                    "employee",
                    &subject_id,
                    serde_json::json!({
                        "archive_name": archive.archive_name,
                        "archive_sha256": archive.archive_sha256,
                        "format": archive.format_version,
                        "reason": reason.trim(),
                        "reauth": true,
                    }),
                    now,
                )?;
            }
            tx.anonymize_employee(employee_id, now)?;
            // The archive (if any) is now recorded durably in this same
            // transaction: the pending intent has been consumed.
            tx.delete_setting(&Self::archive_intent_key(employee_id))?;
            // Sweep persisted Ask proposal payloads naming this employee,
            // in the same transaction as the anonymization itself.
            tx.delete_ask_proposals_containing(&subject_id)?;
            if subject_name.trim().len() >= 3 {
                tx.delete_ask_proposals_containing(&subject_name)?;
            }
            if !paths.is_empty() {
                tx.enqueue_effect(
                    EFFECT_DELETE_DOCUMENTS,
                    &serde_json::json!({
                        "paths": paths,
                        "employee_id": subject_id,
                        "archive_name": archive_name,
                        "archive_sha256": archive_hash,
                    }),
                    now,
                )?;
            }
            tx.append_audit(
                &actor,
                "employee.anonymized",
                "employee",
                &subject_id,
                serde_json::json!({
                    "reason": reason.trim(),
                    "documents_queued": document_count,
                    "archived": archive.is_some(),
                    "archive_name": archive_name,
                    "archive_sha256": archive_hash,
                    "residual_pii": residual_pii(),
                    "reauth": true,
                }),
                now,
            )?;
            Ok(())
        })?;
        if let Err(error) = self.drain_pending_effects(now) {
            hragents_core::logging::warn(
                "retention",
                &format!("post-anonymize blob deletion deferred (will retry): {error:?}"),
            );
        }
        let employee = self.store().employee(employee_id)?;
        Ok(EmployeeRetentionResult {
            employee,
            archive,
            documents_queued: document_count,
            residual_pii: residual_pii(),
        })
    }

    pub fn anonymize_employee(
        &mut self,
        input: AnonymizeEmployeeInput,
    ) -> AppResult<EmployeeRetentionResult> {
        let now = UtcInstant::now();
        // Irreversible anonymization is a full-access compliance act —
        // payroll seats must not bypass the erasure lane's role gate.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_reauth_pub()?;
        self.validate_retention_action(input.employee_id, &input.confirmation, &input.reason)?;
        self.apply_employee_anonymization(input.employee_id, &input.reason, None, now)
    }

    pub fn archive_and_anonymize_employee(
        &mut self,
        input: ArchiveEmployeeInput,
    ) -> AppResult<EmployeeRetentionResult> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let operator_id = self.require_reauth_pub()?.operator_id;
        let employee =
            self.validate_retention_action(input.employee_id, &input.confirmation, &input.reason)?;
        if input.passphrase.chars().count() < 12 {
            return Err(AppError::Domain(DomainError::validation(
                "E_ARCHIVE_PASSPHRASE",
                "the archive passphrase must be at least 12 characters",
            )));
        }
        if input.passphrase != input.passphrase_confirmation {
            return Err(AppError::Domain(DomainError::validation(
                "E_ARCHIVE_PASSPHRASE_MISMATCH",
                "the archive passphrase confirmation does not match",
            )));
        }
        let mut path = PathBuf::from(input.path.trim());
        if path.as_os_str().is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_ARCHIVE_PATH",
                "choose a destination for the employee archive",
            )));
        }
        if path.extension().is_none() {
            path.set_extension("hrarchive");
        }
        // Resume check: a prior attempt crashed after the sealed file
        // landed but before anonymization committed. If the intent's
        // file is still there with the recorded hash, reuse it —
        // rewriting would collide with the existing destination, and
        // the file (not a fresh seal) is what the intent recorded.
        let intent_key = Self::archive_intent_key(input.employee_id);
        let reusable_hash = match self.load_archive_intent(input.employee_id) {
            Some((intent_path, Some(intent_hash))) if intent_path == path && path.exists() => {
                let on_disk =
                    std::fs::read(&path).map_err(|error| AppError::Export(error.to_string()))?;
                (hex_sha256(&on_disk) == intent_hash).then_some(intent_hash)
            }
            _ => None,
        };
        let archive_hash = match reusable_hash {
            Some(hash) => hash,
            None => {
                let payload = self.build_employee_archive(&employee)?;
                let plaintext = serde_json::to_vec_pretty(&payload)
                    .map_err(|error| AppError::Export(error.to_string()))?;
                let sealed = archive_crypto::seal(&input.passphrase, &plaintext)?;
                let hash = hex_sha256(&sealed);
                // Persist the intent BEFORE the file lands: from here
                // on, any crash is resumable via the check above.
                self.store_mut().set_setting(
                    &intent_key,
                    &serde_json::json!({
                        "path": path.display().to_string(),
                        "archive_sha256": hash,
                        "updated_at_ms": now.millis(),
                    }),
                    now,
                )?;
                Self::write_archive_atomically(&path, &sealed)?;
                hash
            }
        };
        let archive_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("employee.hrarchive")
            .to_owned();
        let archive = EmployeeArchiveRecord {
            id: format!("EA-{}", uuid::Uuid::new_v4().simple()),
            employee_id: input.employee_id.to_string(),
            archive_name,
            archive_sha256: archive_hash,
            format_version: ARCHIVE_FORMAT.to_owned(),
            created_at: now,
            operator_id,
        };
        self.apply_employee_anonymization(input.employee_id, &input.reason, Some(archive), now)
    }

    pub fn verify_employee_archive(
        &mut self,
        path: &Path,
        passphrase: &str,
    ) -> AppResult<EmployeeArchiveVerification> {
        self.require_session_pub()?;
        let size = std::fs::metadata(path)
            .map_err(|error| AppError::Export(error.to_string()))?
            .len();
        if size > MAX_ARCHIVE_BYTES {
            return Err(AppError::Domain(DomainError::validation(
                "E_ARCHIVE_SIZE",
                "the archive file exceeds the 512 MB verification limit",
            )));
        }
        let stored = std::fs::read(path).map_err(|error| AppError::Export(error.to_string()))?;
        let plaintext = archive_crypto::open(passphrase, &stored)?;
        let payload: EmployeeArchivePayload = serde_json::from_slice(&plaintext)
            .map_err(|error| AppError::Export(format!("invalid employee archive: {error}")))?;
        if payload.format != ARCHIVE_FORMAT {
            return Err(AppError::Export(
                "unsupported employee archive format".into(),
            ));
        }
        let manifest_hash = canonical_json_hash(&payload.manifest);
        if manifest_hash != payload.manifest_hash {
            return Err(AppError::Export(
                "employee archive manifest hash mismatch".into(),
            ));
        }
        for document in &payload.documents {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&document.content_base64)
                .map_err(|error| AppError::Export(format!("invalid archived document: {error}")))?;
            if hex_sha256(&bytes) != document.sha256 || document.document.sha256 != document.sha256
            {
                return Err(AppError::Export("archived document hash mismatch".into()));
            }
        }
        Ok(EmployeeArchiveVerification {
            employee_id: payload.employee.id.to_string(),
            employee_name: payload.employee.full_name,
            created_at: payload.created_at,
            documents: payload.documents.len(),
            payroll_runs: payload.payroll_runs.len(),
            audit_entries: payload.audit_entries.len(),
            manifest_hash,
        })
    }

    pub fn employee_archives(
        &self,
        employee_id: EmployeeId,
    ) -> AppResult<Vec<EmployeeArchiveRecord>> {
        self.require_session_pub()?;
        Ok(self
            .store()
            .list_employee_archives(&employee_id.to_string())?)
    }
}
