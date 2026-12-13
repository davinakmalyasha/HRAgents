//! Compliance services: retention sweep, erasure lifecycle, breach response.
//!
//! Same pattern as growth/hiring services: session/audit/store rules shared
//! with the core AppService.

use super::{AppError, AppResult, AppService};
use hragents_core::Role;
use hragents_core::compliance::{
    BreachIncident, BreachSeverity, ErasureRequest, RetentionHold, RetentionPolicy, SubjectType,
};
use hragents_core::error::DomainError;
use hragents_core::ids::OperatorId;
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_store::EFFECT_DELETE_DOCUMENTS;

/// Drain attempts before an effect is dead-lettered for operator review.
pub const MAX_EFFECT_ATTEMPTS: i64 = 10;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeadLetterEffectView {
    pub id: String,
    pub kind: String,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub created_at: UtcInstant,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EffectStatusView {
    pub pending: usize,
    pub dead: Vec<DeadLetterEffectView>,
}

/// Write shape for retention-policy create/update (desktop + agent).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RetentionPolicyInput {
    /// Record types the sweep understands; anything else is refused
    /// (an inert custom policy that silently never fires is worse
    /// than no policy).
    pub record_type: String,
    pub retention_months: u32,
    /// `purge` | `anonymize` | `archive` (lowercase).
    pub action: String,
    pub legal_basis: String,
    #[serde(default = "default_true")]
    pub active: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RetentionDueItem {
    pub record_type: String,
    pub subject_type: String,
    pub subject_id: String,
    pub subject_name: String,
    pub record_created: String,
    pub due_on: String,
    pub action: String,
    pub blocked_by_hold: bool,
}

impl AppService {
    // ------------------------------------------------------------------
    // Retention
    // ------------------------------------------------------------------

    pub fn seed_retention_policies(&mut self) -> AppResult<Vec<RetentionPolicy>> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        // payroll_run/audit_log seed INACTIVE: the sweep has no
        // executable action for them today (archiving runs/audit rows
        // is not implemented), and presenting them as governing
        // retention while silently doing nothing is worse than an
        // honest informational row the operator can activate later.
        let defaults = vec![
            (
                "candidate",
                24,
                "purge",
                "consent + legitimate interest",
                true,
            ),
            (
                "application",
                24,
                "purge",
                "consent + legitimate interest",
                true,
            ),
            (
                "communication",
                24,
                "purge",
                "consent + legitimate interest",
                true,
            ),
            (
                "employee_contact",
                84,
                "anonymize",
                "statutory payroll retention",
                true,
            ),
            (
                "payroll_run",
                120,
                "archive",
                "statutory payroll retention",
                false,
            ),
            (
                "audit_log",
                120,
                "archive",
                "tamper-evident evidence, never erased",
                false,
            ),
        ];
        let existing_ids: std::collections::BTreeSet<String> = self
            .store()
            .list_retention_policies()?
            .into_iter()
            .map(|policy| policy.id)
            .collect();
        let mut policies = Vec::new();
        for (record_type, months, action, basis, active) in defaults {
            let id = format!("retention-{record_type}");
            if existing_ids.contains(&id) {
                continue;
            }
            policies.push(RetentionPolicy {
                id,
                record_type: record_type.into(),
                retention_months: months,
                action: match action {
                    "anonymize" => hragents_core::compliance::RetentionAction::Anonymize,
                    "archive" => hragents_core::compliance::RetentionAction::Archive,
                    _ => hragents_core::compliance::RetentionAction::Purge,
                },
                legal_basis: basis.into(),
                active,
            });
        }
        let count = policies.len();
        self.transact_audit(
            "retention.policies_seeded",
            "system",
            "retention",
            serde_json::json!({"policies": count}),
            now,
            |tx| {
                for policy in &policies {
                    tx.save_retention_policy(policy)?;
                }
                Ok(policies.clone())
            },
        )
    }

    pub fn list_retention_policies(&self) -> AppResult<Vec<RetentionPolicy>> {
        self.require_session_pub()?;
        Ok(self.store().list_retention_policies()?)
    }

    fn retention_policy_from_input(
        &self,
        id: String,
        input: &RetentionPolicyInput,
    ) -> AppResult<RetentionPolicy> {
        const KNOWN_TYPES: &[&str] = &[
            "candidate",
            "application",
            "communication",
            "employee_contact",
            "payroll_run",
            "audit_log",
        ];
        let record_type = input.record_type.trim().to_lowercase();
        if !KNOWN_TYPES.contains(&record_type.as_str()) {
            return Err(AppError::Domain(DomainError::validation(
                "E_RETENTION_TYPE",
                format!(
                    "unknown retention record type {record_type}; expected one of {}",
                    KNOWN_TYPES.join(", ")
                ),
            )));
        }
        if input.retention_months > 1200 {
            return Err(AppError::Domain(DomainError::validation(
                "E_RETENTION_MONTHS",
                "retention months must be between 0 and 1200",
            )));
        }
        let action = match input.action.trim().to_lowercase().as_str() {
            "purge" => hragents_core::compliance::RetentionAction::Purge,
            "anonymize" => hragents_core::compliance::RetentionAction::Anonymize,
            "archive" => hragents_core::compliance::RetentionAction::Archive,
            _ => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_RETENTION_ACTION",
                    "retention action must be purge, anonymize, or archive",
                )));
            }
        };
        if input.legal_basis.trim().chars().count() < 3 {
            return Err(AppError::Domain(DomainError::validation(
                "E_RETENTION_BASIS",
                "a retention policy needs a legal basis of at least 3 characters",
            )));
        }
        Ok(RetentionPolicy {
            id,
            record_type,
            retention_months: input.retention_months,
            action,
            legal_basis: input.legal_basis.trim().to_owned(),
            active: input.active,
        })
    }

    pub fn create_retention_policy(
        &mut self,
        input: RetentionPolicyInput,
    ) -> AppResult<RetentionPolicy> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        let mut policy = self.retention_policy_from_input(String::new(), &input)?;
        // One active governor per record type keeps due computation
        // unambiguous; reactivation goes through update.
        if policy.active
            && self
                .store()
                .list_retention_policies()?
                .iter()
                .any(|existing| existing.active && existing.record_type == policy.record_type)
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RETENTION_DUPLICATE",
                format!(
                    "an active retention policy already governs {}; edit or deactivate it first",
                    policy.record_type
                ),
            )));
        }
        policy.id = format!(
            "retention-{}-{}",
            policy.record_type,
            uuid::Uuid::new_v4().simple()
        );
        let subject_id = policy.id.clone();
        let record_type = policy.record_type.clone();
        let months = policy.retention_months;
        self.transact_audit(
            "retention.policy_created",
            "retention_policy",
            &subject_id,
            serde_json::json!({"record_type": record_type, "months": months}),
            now,
            |tx| {
                tx.save_retention_policy(&policy)?;
                Ok(policy)
            },
        )
    }

    pub fn update_retention_policy(
        &mut self,
        policy_id: &str,
        input: RetentionPolicyInput,
    ) -> AppResult<RetentionPolicy> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        let existing = self
            .store()
            .list_retention_policies()?
            .into_iter()
            .find(|policy| policy.id == policy_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "retention_policy",
                    id: policy_id.to_owned(),
                })
            })?;
        let policy = self.retention_policy_from_input(existing.id.clone(), &input)?;
        if policy.record_type != existing.record_type {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RETENTION_TYPE",
                "a policy's record type cannot change; create a new policy instead",
            )));
        }
        if policy.active
            && self.store().list_retention_policies()?.iter().any(|other| {
                other.id != policy.id && other.active && other.record_type == policy.record_type
            })
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_RETENTION_DUPLICATE",
                format!(
                    "another active policy already governs {}; deactivate it first",
                    policy.record_type
                ),
            )));
        }
        let subject_id = policy.id.clone();
        self.transact_audit(
            "retention.policy_updated",
            "retention_policy",
            &subject_id,
            serde_json::json!({
                "record_type": policy.record_type,
                "months": policy.retention_months,
                "active": policy.active,
            }),
            now,
            |tx| {
                tx.save_retention_policy(&policy)?;
                Ok(policy)
            },
        )
    }

    pub fn create_retention_hold(
        &mut self,
        subject_type: SubjectType,
        subject_id: &str,
        reason: &str,
        until: Option<BusinessDate>,
    ) -> AppResult<RetentionHold> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let now = UtcInstant::now();
        let operator = self.require_active_pub()?;
        let operator_id = operator.operator_id;
        if reason.trim().len() < 5 {
            return Err(AppError::Domain(DomainError::validation(
                "E_HOLD_REASON",
                "a retention hold needs a reason",
            )));
        }
        let hold = RetentionHold {
            id: format!("hold-{}", uuid::Uuid::new_v4()),
            subject_type,
            subject_id: subject_id.to_owned(),
            reason: reason.trim().to_owned(),
            until,
            created_by: operator_id,
            created_at: now,
        };
        let subject_label = subject_id.to_owned();
        let reason_label = hold.reason.clone();
        let id = hold.id.clone();
        self.transact_audit(
            "retention.hold_created",
            "retention_hold",
            &id,
            serde_json::json!({"subject_id": subject_label, "reason": reason_label}),
            now,
            |tx| {
                tx.save_retention_hold(&hold)?;
                Ok(hold.clone())
            },
        )
    }

    pub fn release_retention_hold(&mut self, hold_id: &str) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        self.transact_audit(
            "retention.hold_released",
            "retention_hold",
            hold_id,
            serde_json::json!({}),
            now,
            |tx| {
                tx.delete_retention_hold(hold_id)?;
                Ok(())
            },
        )
    }

    pub fn list_retention_holds(&self) -> AppResult<Vec<RetentionHold>> {
        self.require_session_pub()?;
        Ok(self.store().list_retention_holds()?)
    }

    /// Compute what is due under the active policies. Candidates whose records
    /// predate the policy window are listed for purge; employees are listed for
    /// anonymization review but never auto-purged (payroll is statutory).
    /// Holds block the item.
    pub fn retention_sweep(&self, today: BusinessDate) -> AppResult<Vec<RetentionDueItem>> {
        self.require_session_pub()?;
        let policies = self.store().list_retention_policies()?;
        let holds = self.store().list_retention_holds()?;
        let mut due = Vec::new();
        // candidate/application/communication policies all govern the
        // same candidate rows: emit ONE due item per candidate (the
        // earliest due_on wins), or every count downstream — purge
        // preview, badge, scheduler report — inflates ×3.
        let mut candidate_due: std::collections::BTreeMap<String, RetentionDueItem> =
            std::collections::BTreeMap::new();
        for policy in policies.iter().filter(|policy| policy.active) {
            match policy.record_type.as_str() {
                "candidate" | "application" | "communication" => {
                    for candidate in self.store().list_candidates()? {
                        let created = candidate.created_at.business_date();
                        let due_on = policy.due_on(created);
                        if due_on <= today {
                            let blocked = holds.iter().any(|hold| {
                                hold.subject_id == candidate.id.to_string() && hold.blocks(today)
                            });
                            let item = RetentionDueItem {
                                record_type: policy.record_type.clone(),
                                subject_type: "candidate".into(),
                                subject_id: candidate.id.to_string(),
                                subject_name: candidate.full_name.clone(),
                                record_created: created.to_string(),
                                due_on: due_on.to_string(),
                                action: format!("{:?}", policy.action).to_lowercase(),
                                blocked_by_hold: blocked,
                            };
                            match candidate_due.get(&item.subject_id) {
                                Some(existing) if existing.due_on <= item.due_on => {}
                                _ => {
                                    candidate_due.insert(item.subject_id.clone(), item);
                                }
                            }
                        }
                    }
                }
                "employee_contact" => {
                    for employee in self.store().list_employees()? {
                        if employee.status != hragents_core::people::EmploymentStatus::Exited
                            || employee.full_name.starts_with("Anonymized employee ")
                        {
                            continue;
                        }
                        let Some(end_date) = employee.end_date else {
                            continue;
                        };
                        let due_on = policy.due_on(end_date);
                        if due_on <= today {
                            let blocked = holds.iter().any(|hold| {
                                hold.subject_id == employee.id.to_string() && hold.blocks(today)
                            });
                            due.push(RetentionDueItem {
                                record_type: policy.record_type.clone(),
                                subject_type: "employee".into(),
                                subject_id: employee.id.to_string(),
                                subject_name: employee.full_name.clone(),
                                record_created: end_date.to_string(),
                                due_on: due_on.to_string(),
                                action: format!("{:?}", policy.action).to_lowercase(),
                                blocked_by_hold: blocked,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        due.extend(candidate_due.into_values());
        due.sort_by(|a, b| a.due_on.cmp(&b.due_on));
        Ok(due)
    }

    /// Execute the due candidate purge after a fresh reauth. Each subject is
    /// purged through the same erasure lifecycle (request → approve → execute)
    /// and audited individually; holds already block the sweep item.
    pub fn purge_retention_due(&mut self, today: BusinessDate) -> AppResult<Vec<String>> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let now = UtcInstant::now();
        let operator_id = self.require_reauth_pub()?.operator_id;
        let actor = self.actor()?;
        // Bulk erasure is the most destructive operation in the product:
        // the operator executing it must not be able to self-approve the
        // whole sweep. With a second active operator present, refuse and
        // point at the per-subject erasure lifecycle (request → approve →
        // execute by a different named human). This matches the
        // separation-of-duties rule on leave/payroll approvals.
        let self_approved_sweep = self
            .store()
            .list_operators()?
            .iter()
            .any(|operator| operator.active && operator.id != operator_id);
        if self_approved_sweep {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_APPROVAL",
                "bulk retention purge cannot self-approve while a second operator exists; purge each subject through its own erasure request approved by another operator",
            )));
        }
        let due = self.retention_sweep(today)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut purged = Vec::new();
        for item in due {
            if item.subject_type != "candidate"
                || item.action != "purge"
                || item.blocked_by_hold
                || !seen.insert(item.subject_id.clone())
            {
                continue;
            }
            let mut request = ErasureRequest::new(
                SubjectType::Candidate,
                &item.subject_id,
                &format!("retention policy due on {}", item.due_on),
                now,
            )?;
            request.approve(operator_id, now)?;
            let paths: Vec<String> = self
                .store()
                .list_documents(
                    hragents_core::people::DocumentOwnerType::Candidate,
                    &item.subject_id,
                )?
                .into_iter()
                .filter_map(|document| self.store().document_path(document.id).ok())
                .collect();
            let request_id = request.id.to_string();
            let document_count = paths.len();
            let plan = self.store_mut().transact(|tx| {
                let plan = tx.execute_erasure(&mut request, operator_id, None)?;
                // Same ask-proposal sweep as the per-subject erasure path:
                // a bulk purge must not leave proposal payloads behind.
                tx.delete_ask_proposals_containing(&item.subject_id)?;
                if item.subject_name.trim().len() >= 3 {
                    tx.delete_ask_proposals_containing(&item.subject_name)?;
                }
                if !paths.is_empty() {
                    tx.enqueue_effect(
                        EFFECT_DELETE_DOCUMENTS,
                        &serde_json::json!({
                            "paths": paths,
                            "request_id": request_id,
                        }),
                        now,
                    )?;
                }
                tx.append_audit(
                    &actor,
                    "retention.purged",
                    "candidate",
                    &item.subject_id,
                    serde_json::json!({
                        "name": item.subject_name,
                        "due_on": item.due_on,
                        "record_type": item.record_type,
                        "documents_queued": document_count,
                        "purged": plan.purge,
                        "retained": plan.retained,
                        "reauth": true,
                    }),
                    now,
                )?;
                Ok(plan)
            })?;
            let _ = plan;
            purged.push(item.subject_name);
        }
        // No inline VACUUM: at corporate scale it rewrites the whole
        // file and blocks the UI thread for minutes. Freed pages are
        // reused by later writes; operators can VACUUM from Settings
        // maintenance when idle.
        if !purged.is_empty()
            && let Err(error) = self.drain_pending_effects(now)
        {
            hragents_core::logging::warn(
                "retention",
                &format!("post-commit blob deletion deferred (will retry): {error:?}"),
            );
        }
        Ok(purged)
    }

    // ------------------------------------------------------------------
    // Erasure
    // ------------------------------------------------------------------

    /// True when an operator other than `current` is active — the
    /// condition under which separation-of-duties checks bind (mirrors
    /// payroll maker–checker and leave approval).
    fn another_active_operator(&self, current: hragents_core::ids::OperatorId) -> AppResult<bool> {
        Ok(self
            .store()
            .list_operators()?
            .iter()
            .any(|operator| operator.active && operator.id != current))
    }

    pub fn create_erasure_request(
        &mut self,
        subject_type: SubjectType,
        subject_id: &str,
        reason: &str,
    ) -> AppResult<ErasureRequest> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let operator_id = self.require_active_pub()?.operator_id;
        let mut request = ErasureRequest::new(subject_type, subject_id, reason, now)?;
        request.requested_by = Some(operator_id);
        let subject_label = subject_id.to_owned();
        let reason_label = request.reason.clone();
        let id = request.id.to_string();
        self.transact_audit(
            "erasure.requested",
            "erasure_request",
            &id,
            serde_json::json!({"subject_id": subject_label, "reason": reason_label}),
            now,
            |tx| {
                tx.save_erasure_request(&request)?;
                Ok(request.clone())
            },
        )
    }

    fn erasure_request(
        &self,
        id: hragents_core::ids::ErasureRequestId,
    ) -> AppResult<ErasureRequest> {
        self.store()
            .list_erasure_requests()?
            .into_iter()
            .find(|request| request.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "erasure_request",
                    id: id.to_string(),
                })
            })
    }

    /// Approve an erasure. Named-human gate: fresh re-auth required.
    pub fn approve_erasure(
        &mut self,
        id: hragents_core::ids::ErasureRequestId,
    ) -> AppResult<ErasureRequest> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let now = UtcInstant::now();
        let (operator_id, actor) = {
            let session = self.require_reauth_pub()?;
            (session.operator_id, session.actor())
        };
        let mut request = self.erasure_request(id)?;
        // Separation of duties: the requester cannot also approve their
        // own erasure while another active operator exists. Historical
        // rows without a requester are flagged, not blocked.
        let mut single_operator_self_approval = false;
        if request.requested_by == Some(operator_id) {
            if self.another_active_operator(operator_id)? {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_SELF_APPROVAL",
                    "the operator who requested this erasure cannot also approve it while another operator account exists; sign in as a second operator to approve",
                )));
            }
            single_operator_self_approval = true;
        }
        let requester_unknown = request.requested_by.is_none();
        request.approve(operator_id, now)?;
        let subject_id = request.id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_erasure_request(&request)?;
            tx.append_audit(
                &actor,
                "erasure.approved",
                "erasure_request",
                &subject_id,
                serde_json::json!({
                    "reauth": true,
                    "single_operator_self_approval": single_operator_self_approval,
                    "requester_unknown": requester_unknown,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(request)
    }

    pub fn reject_erasure(
        &mut self,
        id: hragents_core::ids::ErasureRequestId,
        reason: &str,
    ) -> AppResult<ErasureRequest> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let now = UtcInstant::now();
        let (operator_id, actor) = {
            let session = self.require_active_pub()?;
            (session.operator_id, session.actor())
        };
        let mut request = self.erasure_request(id)?;
        request.reject(operator_id, reason, now)?;
        let subject_id = request.id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_erasure_request(&request)?;
            tx.append_audit(
                &actor,
                "erasure.rejected",
                "erasure_request",
                &subject_id,
                serde_json::json!({"reason": reason}),
                now,
            )?;
            Ok(())
        })?;
        Ok(request)
    }

    /// Execute an approved erasure. Named-human gate: fresh re-auth, holds
    /// block, audit rows and payroll records survive. Purges candidate PII or
    /// clears employee contact fields.
    pub fn execute_erasure(
        &mut self,
        id: hragents_core::ids::ErasureRequestId,
    ) -> AppResult<ErasureRequest> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let now = UtcInstant::now();
        let (operator_id, actor) = {
            let session = self.require_reauth_pub()?;
            (session.operator_id, session.actor())
        };
        let mut request = self.erasure_request(id)?;
        // Separation of duties at execution: the requester never executes
        // their own erasure while another active operator exists (the
        // approver may execute in a two-operator install, flagged below).
        let mut single_operator_self_execution = false;
        if request.requested_by == Some(operator_id) {
            if self.another_active_operator(operator_id)? {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_SELF_APPROVAL",
                    "the operator who requested this erasure cannot also execute it while another operator account exists; sign in as a second operator to execute",
                )));
            }
            single_operator_self_execution = true;
        }
        let executor_equals_approver = request.decided_by == Some(operator_id);
        let requester_unknown = request.requested_by.is_none();
        let today = BusinessDate::today();
        let hold = self
            .store()
            .list_retention_holds()?
            .into_iter()
            .find(|hold| hold.subject_id == request.subject_id && hold.blocks(today));
        // Collect document paths before the rows are deleted. The paths are
        // queued in the same transaction as the purge; the drain deletes the
        // encrypted blobs after commit and retries on the next unlock.
        if request.subject_type == hragents_core::compliance::SubjectType::Employee {
            let employee_id: hragents_core::ids::EmployeeId = request
                .subject_id
                .parse()
                .map_err(|_| DomainError::validation("E_EMPLOYEE_ID", "invalid employee id"))?;
            let employee = self.store().employee(employee_id)?;
            let blockers = self.employee_retention_blockers(&employee)?;
            if !blockers.is_empty() {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_EMPLOYEE_RETENTION_BLOCKED",
                    blockers.join("; "),
                )));
            }
            // Lane parity with anonymization: the employee-contact
            // retention policy (statutory retention) gates this lane too,
            // so erasure cannot quietly bypass the schedule the preview
            // enforces. (Candidate erasure is deliberately NOT policy-
            // gated: a subject's erasure right overrides the proactive
            // purge schedule, which exists to purge without a request.)
            if let Some(policy_blocker) = self.employee_retention_policy_blocker(&employee)? {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_EMPLOYEE_RETENTION_BLOCKED",
                    policy_blocker,
                )));
            }
        }
        let owner_type = match request.subject_type {
            hragents_core::compliance::SubjectType::Candidate => {
                hragents_core::people::DocumentOwnerType::Candidate
            }
            hragents_core::compliance::SubjectType::Employee => {
                hragents_core::people::DocumentOwnerType::Employee
            }
        };
        let document_paths: Vec<String> = self
            .store()
            .list_documents(owner_type, &request.subject_id)?
            .into_iter()
            .filter_map(|document| self.store().document_path(document.id).ok())
            .collect();
        let document_count = document_paths.len();
        let subject_id = request.subject_id.clone();
        let request_id = request.id.to_string();
        // Persisted Ask proposal payloads embed subject names/ids; sweep
        // them in the same transaction as the purge itself.
        let subject_name = match request.subject_type {
            hragents_core::compliance::SubjectType::Candidate => subject_id
                .parse::<hragents_core::ids::CandidateId>()
                .ok()
                .and_then(|id| self.store().candidate(id).ok())
                .map(|candidate| candidate.full_name),
            hragents_core::compliance::SubjectType::Employee => subject_id
                .parse::<hragents_core::ids::EmployeeId>()
                .ok()
                .and_then(|id| self.store().employee(id).ok())
                .map(|employee| employee.full_name),
        };
        let mut proposal_needles = vec![subject_id.clone()];
        if let Some(name) = subject_name.filter(|name| name.trim().len() >= 3) {
            proposal_needles.push(name);
        }
        let mut proposals_purged = 0u64;
        let plan = self.store_mut().transact(|tx| {
            let plan = tx.execute_erasure(&mut request, operator_id, hold.as_ref())?;
            for needle in &proposal_needles {
                proposals_purged += tx.delete_ask_proposals_containing(needle)?;
            }
            if !document_paths.is_empty() {
                tx.enqueue_effect(
                    EFFECT_DELETE_DOCUMENTS,
                    &serde_json::json!({
                        "paths": document_paths,
                        "request_id": request_id,
                    }),
                    now,
                )?;
            }
            tx.append_audit(
                &actor,
                "erasure.executed",
                "erasure_request",
                &request_id,
                serde_json::json!({
                    "subject_id": subject_id,
                    "purged": plan.purge,
                    "retained": plan.retained,
                    "documents_queued": document_count,
                    "ask_proposals_purged": proposals_purged,
                    "reauth": true,
                    "single_operator_self_execution": single_operator_self_execution,
                    "executor_equals_approver": executor_equals_approver,
                    "requester_unknown": requester_unknown,
                }),
                now,
            )?;
            Ok(plan)
        })?;
        let _ = plan;
        if let Err(error) = self.store().vacuum() {
            hragents_core::logging::warn(
                "retention",
                &format!("post-purge VACUUM failed (freed pages retained until next): {error:?}"),
            );
        }
        if let Err(error) = self.drain_pending_effects(now) {
            hragents_core::logging::warn(
                "retention",
                &format!("post-purge blob deletion deferred (will retry): {error:?}"),
            );
        }
        Ok(request)
    }

    /// Complete queued post-commit effects. Returns how many effects finished.
    /// Blob paths are checked against the documents directory so a corrupted
    /// outbox row cannot delete an arbitrary file. A malformed payload is a
    /// failure (never a silent success: the blobs would otherwise leak
    /// forever behind a completed marker), and effects that exhaust
    /// [`MAX_EFFECT_ATTEMPTS`] are dead-lettered for operator visibility.
    pub fn drain_pending_effects(&mut self, now: UtcInstant) -> AppResult<usize> {
        let effects = self.store().pending_effects()?;
        let root = self
            .documents_dir
            .canonicalize()
            .unwrap_or_else(|_| self.documents_dir.clone());
        let mut completed = 0_usize;
        for effect in effects {
            let mut errors = Vec::new();
            if effect.kind != EFFECT_DELETE_DOCUMENTS {
                errors.push(format!("unknown effect kind {:?}", effect.kind));
            } else if let Some(paths) = effect
                .payload
                .get("paths")
                .and_then(|value| value.as_array())
            {
                if paths.iter().any(|value| !value.is_string()) {
                    errors.push("malformed payload: paths entries must be strings".into());
                }
                for path in paths.iter().filter_map(|value| value.as_str()) {
                    let candidate = std::path::Path::new(path);
                    let canonical = candidate
                        .canonicalize()
                        .unwrap_or_else(|_| candidate.to_path_buf());
                    if !canonical.starts_with(&root) {
                        errors.push(format!("{path}: outside the documents directory"));
                        continue;
                    }
                    match std::fs::remove_file(candidate) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => errors.push(format!("{path}: {error}")),
                    }
                }
            } else {
                errors.push("malformed payload: missing paths array".into());
            }
            if errors.is_empty() {
                self.store_mut().complete_effect(&effect.id, now)?;
                completed += 1;
            } else if effect.attempts + 1 >= MAX_EFFECT_ATTEMPTS {
                // Record the final error, then dead-letter: the row leaves
                // the retry queue but stays visible in Settings.
                self.store_mut()
                    .fail_effect(&effect.id, &errors.join("; "))?;
                self.store_mut().dead_letter_effect(&effect.id, now)?;
                hragents_core::logging::error(
                    "retention",
                    &format!(
                        "effect {} dead-lettered after {} attempts: {}",
                        effect.id,
                        effect.attempts + 1,
                        errors.join("; ")
                    ),
                );
            } else {
                self.store_mut()
                    .fail_effect(&effect.id, &errors.join("; "))?;
            }
        }
        Ok(completed)
    }

    /// Pending/dead-lettered effect counts for Settings. Payloads (which
    /// contain document paths) never leave through this view.
    pub fn effect_status(&self) -> AppResult<EffectStatusView> {
        self.require_session_pub()?;
        let pending = self.store().pending_effects()?.len();
        let dead = self
            .store()
            .failed_effects()?
            .into_iter()
            .map(|effect| DeadLetterEffectView {
                id: effect.id,
                kind: effect.kind,
                attempts: effect.attempts,
                last_error: effect.last_error,
                created_at: effect.created_at,
            })
            .collect();
        Ok(EffectStatusView { pending, dead })
    }

    /// Requeue one dead-lettered effect and drain immediately. Without
    /// this action a transient failure (disk full at month-end) would
    /// leak the blocked blobs forever behind a Settings view.
    pub fn retry_dead_letter_effect(&mut self, id: &str) -> AppResult<usize> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        self.store_mut().retry_effect(id)?;
        self.append_audit(
            "effect.dead_letter_retried",
            "pending_effect",
            id,
            serde_json::json!({}),
            now,
        )?;
        self.drain_pending_effects(now)
    }

    pub fn list_erasure_requests(&self) -> AppResult<Vec<ErasureRequest>> {
        self.require_session_pub()?;
        Ok(self.store().list_erasure_requests()?)
    }

    // ------------------------------------------------------------------
    // Breach
    // ------------------------------------------------------------------

    pub fn report_breach(
        &mut self,
        title: &str,
        description: &str,
        severity: BreachSeverity,
    ) -> AppResult<BreachIncident> {
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        let now = UtcInstant::now();
        let operator_id = self.require_active_pub()?.operator_id;
        if title.trim().len() < 5 {
            return Err(AppError::Domain(DomainError::validation(
                "E_BREACH_TITLE",
                "a breach report needs a title",
            )));
        }
        if description.trim().len() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_BREACH_DESCRIPTION",
                "a breach report needs a description of what happened",
            )));
        }
        let incident = BreachIncident {
            id: format!("breach-{}", &uuid::Uuid::new_v4().to_string()[..8]),
            title: title.trim().to_owned(),
            description: description.trim().to_owned(),
            severity,
            status: hragents_core::compliance::BreachStatus::Open,
            discovered_at: now,
            contained_at: None,
            notified_at: None,
            steps: Vec::new(),
            owner: operator_id,
        };
        let id = incident.id.clone();
        let title_label = incident.title.clone();
        self.transact_audit(
            "breach.reported",
            "breach",
            &id,
            serde_json::json!({"title": title_label, "severity": format!("{severity:?}")}),
            now,
            |tx| {
                tx.save_breach(&incident)?;
                Ok(incident.clone())
            },
        )
    }

    fn breach(&self, id: &str) -> AppResult<BreachIncident> {
        self.store()
            .list_breaches()?
            .into_iter()
            .find(|incident| incident.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "breach",
                    id: id.to_owned(),
                })
            })
    }

    pub fn contain_breach(&mut self, id: &str, step: &str) -> AppResult<BreachIncident> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        let mut incident = self.breach(id)?;
        incident.contain(now, step)?;
        let id = incident.id.clone();
        self.transact_audit(
            "breach.contained",
            "breach",
            &id,
            serde_json::json!({"step": step}),
            now,
            |tx| {
                tx.save_breach(&incident)?;
                Ok(incident.clone())
            },
        )
    }

    /// Mark the notifications sent (authority + affected people, outside the
    /// app). Notified is a status, not a transport: the app never sends it.
    pub fn mark_breach_notified(&mut self, id: &str) -> AppResult<BreachIncident> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        let mut incident = self.breach(id)?;
        if !matches!(
            incident.status,
            hragents_core::compliance::BreachStatus::Contained
        ) {
            return Err(AppError::Domain(DomainError::conflict(
                "E_BREACH_STATE",
                "only a contained incident can move to notified",
            )));
        }
        incident.status = hragents_core::compliance::BreachStatus::Notified;
        incident.notified_at = Some(now);
        let id = incident.id.clone();
        self.transact_audit(
            "breach.notified",
            "breach",
            &id,
            serde_json::json!({}),
            now,
            |tx| {
                tx.save_breach(&incident)?;
                Ok(incident.clone())
            },
        )
    }

    pub fn close_breach(&mut self, id: &str) -> AppResult<BreachIncident> {
        let now = UtcInstant::now();
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        let mut incident = self.breach(id)?;
        if !matches!(
            incident.status,
            hragents_core::compliance::BreachStatus::Notified
                | hragents_core::compliance::BreachStatus::Contained
        ) {
            return Err(AppError::Domain(DomainError::conflict(
                "E_BREACH_STATE",
                "only a contained or notified incident can close",
            )));
        }
        incident.status = hragents_core::compliance::BreachStatus::Closed;
        let id = incident.id.clone();
        self.transact_audit(
            "breach.closed",
            "breach",
            &id,
            serde_json::json!({}),
            now,
            |tx| {
                tx.save_breach(&incident)?;
                Ok(incident.clone())
            },
        )
    }

    pub fn list_breaches(&self) -> AppResult<Vec<BreachIncident>> {
        self.require_session_pub()?;
        Ok(self.store().list_breaches()?)
    }

    /// Convenience for tests and the UI: who can still be purged right now.
    pub fn erasure_blockers(&self, subject_id: &str) -> AppResult<Vec<RetentionHold>> {
        self.require_session_pub()?;
        let today = BusinessDate::today();
        Ok(self
            .store()
            .list_retention_holds()?
            .into_iter()
            .filter(|hold| hold.subject_id == subject_id && hold.blocks(today))
            .collect())
    }

    #[allow(dead_code)]
    fn _operator_marker(&self) -> Option<OperatorId> {
        None
    }
}
