//! Growth, offboarding, and document-request application services.
//!
//! Kept in a separate module so the core employee/hiring/payroll service file
//! stays navigable. The methods use the same session, audit, and store rules.

use super::{AppError, AppResult, AppService, ApprovalDecision, ApprovalTarget};
use hragents_core::documents::DocumentRequest;
use hragents_core::error::DomainError;
use hragents_core::growth::{Goal, ReviewAnswer, ReviewAssignment, ReviewCycle, ReviewForm};
use hragents_core::ids::{
    DocumentId, DocumentRequestId, EmployeeId, GoalId, PayrollRunId, ReviewAssignmentId,
    ReviewCycleId,
};
use hragents_core::offboarding::{OffboardingPlan, OffboardingStep};
use hragents_core::time::{BusinessDate, UtcInstant};
use std::collections::BTreeMap;

impl AppService {
    // ------------------------------------------------------------------
    // Growth
    // ------------------------------------------------------------------

    pub fn create_review_cycle(
        &mut self,
        name: &str,
        starts_on: BusinessDate,
        ends_on: BusinessDate,
    ) -> AppResult<ReviewCycle> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let cycle = ReviewCycle::new(name, starts_on, ends_on, now)?;
        let subject = cycle.id.to_string();
        self.transact_audit(
            "growth.cycle_created",
            "review_cycle",
            &subject,
            serde_json::json!({"name": cycle.name, "starts_on": starts_on.to_string()}),
            now,
            |tx| {
                tx.save_review_cycle(&cycle)?;
                Ok(cycle.clone())
            },
        )
    }

    pub fn list_review_cycles(&self) -> AppResult<Vec<ReviewCycle>> {
        self.require_session_pub()?;
        Ok(self.store().list_review_cycles()?)
    }

    pub fn set_review_cycle_status(
        &mut self,
        cycle_id: ReviewCycleId,
        activate: bool,
    ) -> AppResult<ReviewCycle> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut cycle = self
            .store()
            .list_review_cycles()?
            .into_iter()
            .find(|cycle| cycle.id == cycle_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "review_cycle",
                    id: cycle_id.to_string(),
                })
            })?;
        if activate {
            cycle.activate()?;
        } else {
            cycle.close()?;
        }
        let subject = cycle.id.to_string();
        let action = if activate {
            "growth.cycle_activated"
        } else {
            "growth.cycle_closed"
        };
        self.transact_audit(
            action,
            "review_cycle",
            &subject,
            serde_json::json!({"name": cycle.name}),
            now,
            |tx| {
                tx.save_review_cycle(&cycle)?;
                Ok(cycle.clone())
            },
        )
    }

    pub fn create_review_assignment(
        &mut self,
        cycle_id: ReviewCycleId,
        employee_id: EmployeeId,
        reviewer_name: &str,
        form: Option<ReviewForm>,
    ) -> AppResult<ReviewAssignment> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let employee = self.require_not_exited(employee_id)?;
        let assignment = ReviewAssignment::new(
            cycle_id,
            employee.id,
            reviewer_name,
            form.unwrap_or_else(ReviewForm::standard),
            now,
        )?;
        let subject = assignment.id.to_string();
        self.transact_audit(
            "growth.assignment_created",
            "review_assignment",
            &subject,
            serde_json::json!({"employee": employee.full_name, "reviewer": reviewer_name}),
            now,
            |tx| {
                tx.save_review_assignment(&assignment)?;
                Ok(assignment.clone())
            },
        )
    }

    fn review_assignment(&self, id: ReviewAssignmentId) -> AppResult<ReviewAssignment> {
        self.store()
            .list_review_assignments(None)?
            .into_iter()
            .find(|assignment| assignment.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "review_assignment",
                    id: id.to_string(),
                })
            })
    }

    pub fn send_review_assignment(
        &mut self,
        id: ReviewAssignmentId,
    ) -> AppResult<ReviewAssignment> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut assignment = self.review_assignment(id)?;
        assignment.send(now)?;
        let subject = assignment.id.to_string();
        self.transact_audit(
            "growth.assignment_sent",
            "review_assignment",
            &subject,
            serde_json::json!({"reviewer": assignment.reviewer_name}),
            now,
            |tx| {
                tx.save_review_assignment(&assignment)?;
                Ok(assignment.clone())
            },
        )
    }

    pub fn submit_review_response(
        &mut self,
        id: ReviewAssignmentId,
        answers: BTreeMap<String, ReviewAnswer>,
    ) -> AppResult<ReviewAssignment> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut assignment = self.review_assignment(id)?;
        assignment.submit(answers, now)?;
        let subject = assignment.id.to_string();
        self.transact_audit(
            "growth.response_imported",
            "review_assignment",
            &subject,
            serde_json::json!({
                "reviewer": assignment.reviewer_name,
                "answers": assignment.response.as_ref().map(|answers| answers.len()),
            }),
            now,
            |tx| {
                tx.save_review_assignment(&assignment)?;
                Ok(assignment.clone())
            },
        )
    }

    pub fn summarize_review(&mut self, id: ReviewAssignmentId) -> AppResult<ReviewAssignment> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut assignment = self.review_assignment(id)?;
        assignment.summarize()?;
        let subject = assignment.id.to_string();
        self.transact_audit(
            "growth.review_summarized",
            "review_assignment",
            &subject,
            serde_json::json!({"reviewer": assignment.reviewer_name}),
            now,
            |tx| {
                tx.save_review_assignment(&assignment)?;
                Ok(assignment.clone())
            },
        )
    }

    pub fn list_review_assignments(
        &self,
        cycle_id: Option<ReviewCycleId>,
    ) -> AppResult<Vec<ReviewAssignment>> {
        self.require_session_pub()?;
        Ok(self.store().list_review_assignments(cycle_id)?)
    }

    pub fn create_goal(&mut self, employee_id: EmployeeId, title: &str) -> AppResult<Goal> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        self.require_not_exited(employee_id)?;
        let mut goal = Goal::new(employee_id, title, now)?;
        goal.activate()?;
        let subject = goal.id.to_string();
        self.transact_audit(
            "goal.created",
            "goal",
            &subject,
            serde_json::json!({"title": goal.title}),
            now,
            |tx| {
                tx.save_goal(&goal)?;
                Ok(goal.clone())
            },
        )
    }

    pub fn update_goal_progress(&mut self, goal_id: GoalId, progress_bp: i64) -> AppResult<Goal> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut goal = self
            .store()
            .list_goals(None)?
            .into_iter()
            .find(|goal| goal.id == goal_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "goal",
                    id: goal_id.to_string(),
                })
            })?;
        goal.set_progress(progress_bp)?;
        let subject = goal.id.to_string();
        self.transact_audit(
            "goal.progress_updated",
            "goal",
            &subject,
            serde_json::json!({"progress_bp": progress_bp, "status": format!("{:?}", goal.status)}),
            now,
            |tx| {
                tx.save_goal(&goal)?;
                Ok(goal.clone())
            },
        )
    }

    pub fn list_goals(&self, employee_id: Option<EmployeeId>) -> AppResult<Vec<Goal>> {
        self.require_session_pub()?;
        Ok(self.store().list_goals(employee_id)?)
    }

    // ------------------------------------------------------------------
    // Offboarding
    // ------------------------------------------------------------------

    fn default_offboarding_steps() -> Vec<OffboardingStep> {
        vec![
            OffboardingStep::new("handover", "Hand over projects and documents", "Manager"),
            OffboardingStep::new("assets", "Return laptop, badges, and equipment", "IT"),
            OffboardingStep::new("access", "Revoke accounts and access", "IT"),
            OffboardingStep::new("exit", "Run the exit interview", "HR"),
            OffboardingStep::new("final_pay", "Prepare the final payroll run", "HR"),
        ]
    }

    pub fn start_offboarding(
        &mut self,
        employee_id: EmployeeId,
        last_day: BusinessDate,
    ) -> AppResult<OffboardingPlan> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let employee = self.store().employee(employee_id)?;
        let plan = OffboardingPlan::start(
            employee.id,
            last_day,
            Self::default_offboarding_steps(),
            now,
        )?;
        let subject_id = plan.id.to_string();
        let employee_label = employee.full_name.clone();
        self.transact_audit(
            "offboarding.started",
            "offboarding_plan",
            &subject_id,
            serde_json::json!({"employee": employee_label, "last_day": last_day.to_string()}),
            now,
            |tx| {
                tx.save_offboarding_plan(&plan)?;
                Ok(plan.clone())
            },
        )
    }

    pub fn offboarding_for(&self, employee_id: EmployeeId) -> AppResult<Option<OffboardingPlan>> {
        self.require_session_pub()?;
        Ok(self.store().offboarding_plan_for(employee_id)?)
    }

    pub fn complete_offboarding_step(
        &mut self,
        employee_id: EmployeeId,
        step_key: &str,
    ) -> AppResult<OffboardingPlan> {
        let now = UtcInstant::now();
        let actor_name = self.require_active_pub()?.operator_name.clone();
        let mut plan = self
            .store()
            .offboarding_plan_for(employee_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "offboarding_plan",
                    id: employee_id.to_string(),
                })
            })?;
        plan.complete_step(step_key, actor_name, now)?;
        let subject_id = plan.id.to_string();
        self.transact_audit(
            "offboarding.step_completed",
            "offboarding_plan",
            &subject_id,
            serde_json::json!({"employee_id": employee_id.to_string(), "step": step_key}),
            now,
            |tx| {
                tx.save_offboarding_plan(&plan)?;
                Ok(plan.clone())
            },
        )
    }

    /// Skip one offboarding step with a mandatory reason (e.g. no company
    /// laptop was ever issued). Skipped required steps satisfy `finish`
    /// exactly like completed ones; the reason is the audit trail.
    pub fn skip_offboarding_step(
        &mut self,
        employee_id: EmployeeId,
        step_key: &str,
        reason: &str,
    ) -> AppResult<OffboardingPlan> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut plan = self
            .store()
            .offboarding_plan_for(employee_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "offboarding_plan",
                    id: employee_id.to_string(),
                })
            })?;
        plan.skip_step(step_key, reason)?;
        let subject_id = plan.id.to_string();
        self.transact_audit(
            "offboarding.step_skipped",
            "offboarding_plan",
            &subject_id,
            serde_json::json!({
                "employee_id": employee_id.to_string(),
                "step": step_key,
                "reason": reason.trim(),
            }),
            now,
            |tx| {
                tx.save_offboarding_plan(&plan)?;
                Ok(plan.clone())
            },
        )
    }

    pub fn record_offboarding_final_pay(
        &mut self,
        employee_id: EmployeeId,
        run_id: PayrollRunId,
    ) -> AppResult<OffboardingPlan> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let run = self.store().payroll_run(run_id)?;
        if run.kind != hragents_core::payroll::PayrollKind::Final {
            return Err(AppError::Domain(DomainError::validation(
                "E_FINAL_PAY_KIND",
                "offboarding must link an approved FINAL payroll run",
            )));
        }
        if run.status != hragents_core::payroll::RunStatus::Approved {
            return Err(AppError::Domain(DomainError::conflict(
                "E_FINAL_PAY_UNAPPROVED",
                "the linked FINAL payroll run must be signed off first",
            )));
        }
        if !run.lines.iter().any(|line| line.employee_id == employee_id) {
            return Err(AppError::Domain(DomainError::validation(
                "E_FINAL_PAY_EMPLOYEE",
                "that FINAL payroll run does not include this employee",
            )));
        }
        let mut plan = self
            .store()
            .offboarding_plan_for(employee_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "offboarding_plan",
                    id: employee_id.to_string(),
                })
            })?;
        plan.record_final_pay(run_id);
        let subject_id = plan.id.to_string();
        self.transact_audit(
            "offboarding.final_pay_recorded",
            "offboarding_plan",
            &subject_id,
            serde_json::json!({"payroll_run_id": run_id.to_string()}),
            now,
            |tx| {
                tx.save_offboarding_plan(&plan)?;
                Ok(plan.clone())
            },
        )
    }

    /// Named-human gate: finishing offboarding requires a fresh re-auth, every
    /// required step done or skipped, and a recorded final payroll run.
    pub fn finish_offboarding(&mut self, employee_id: EmployeeId) -> AppResult<OffboardingPlan> {
        let now = UtcInstant::now();
        self.require_reauth_pub()?;
        let mut plan = self
            .store()
            .offboarding_plan_for(employee_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "offboarding_plan",
                    id: employee_id.to_string(),
                })
            })?;
        plan.finish(now)?;
        // Finishing offboarding must actually exit the employee in the same
        // transaction. Previously the plan completed but the employee stayed
        // Active, so payroll preview kept including a leaver indefinitely.
        let mut employee = self.store().employee(employee_id)?;
        employee.exit(plan.last_day, now)?;
        let subject_id = plan.id.to_string();
        let employee_id_for_tx = employee.id;
        let actor = self.require_active_pub()?.actor();
        let plan_for_tx = plan.clone();
        self.store_mut().transact(|tx| {
            tx.save_offboarding_plan(&plan_for_tx)?;
            tx.save_employee(&employee)?;
            tx.append_audit(
                &actor,
                "offboarding.completed",
                "offboarding_plan",
                &subject_id,
                serde_json::json!({
                    "employee_id": employee_id_for_tx.to_string(),
                    "last_day": plan.last_day.to_string(),
                    "reauth": true,
                }),
                now,
            )?;
            tx.append_audit(
                &actor,
                "employee.exited",
                "employee",
                &employee_id_for_tx.to_string(),
                serde_json::json!({
                    "offboarding_plan_id": subject_id,
                    "last_day": plan.last_day.to_string(),
                }),
                now,
            )?;
            Ok(plan_for_tx.clone())
        })?;
        Ok(plan)
    }

    // ------------------------------------------------------------------
    // Document requests
    // ------------------------------------------------------------------

    pub fn create_document_request(
        &mut self,
        employee_id: EmployeeId,
        document_type: &str,
        due_on: Option<BusinessDate>,
    ) -> AppResult<DocumentRequest> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let employee = self.store().employee(employee_id)?;
        let request = DocumentRequest::new(employee.id, document_type, due_on, now)?;
        let subject_id = request.id.to_string();
        let employee_name = employee.full_name.clone();
        let request_for_save = request.clone();
        self.transact_audit(
            "document_request.created",
            "document_request",
            &subject_id,
            serde_json::json!({
                "employee": employee_name,
                "type": request_for_save.document_type,
            }),
            now,
            |tx| {
                tx.save_document_request(&request_for_save)?;
                Ok(())
            },
        )?;
        Ok(request)
    }

    pub fn list_document_requests(
        &self,
        employee_id: Option<EmployeeId>,
    ) -> AppResult<Vec<DocumentRequest>> {
        self.require_session_pub()?;
        Ok(self.store().list_document_requests(employee_id)?)
    }

    fn document_request(&self, id: DocumentRequestId) -> AppResult<DocumentRequest> {
        self.store()
            .list_document_requests(None)?
            .into_iter()
            .find(|request| request.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "document_request",
                    id: id.to_string(),
                })
            })
    }

    pub fn attach_document_request(
        &mut self,
        id: DocumentRequestId,
        document_id: DocumentId,
    ) -> AppResult<DocumentRequest> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let document = self.store().document(document_id)?;
        let mut request = self.document_request(id)?;
        if document.owner_type != hragents_core::people::DocumentOwnerType::Employee
            || document.owner_id != request.employee_id.to_string()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_OWNER",
                "the attached document must belong to the employee on the request",
            )));
        }
        request.attach(document_id)?;
        let subject_id = request.id.to_string();
        let document_type = request.document_type.clone();
        let actor = self.actor()?;
        let request_for_save = request.clone();
        self.store_mut().transact(|tx| {
            tx.save_document_request(&request_for_save)?;
            tx.append_audit(
                &actor,
                "document_request.attached",
                "document_request",
                &subject_id,
                serde_json::json!({"document_id": document_id.to_string()}),
                now,
            )?;
            super::open_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::Document,
                    subject_type: "document_request",
                    subject_id: &subject_id,
                },
                format!("Verify {document_type}"),
                "The employee uploaded a document; verify or reject it.".into(),
                hragents_core::approvals::Priority::Normal,
                now,
            )?;
            Ok(())
        })?;
        Ok(request)
    }

    pub fn verify_document_request(&mut self, id: DocumentRequestId) -> AppResult<DocumentRequest> {
        let now = UtcInstant::now();
        let operator_id = self.require_active_pub()?.operator_id;
        let actor_name = self.require_active_pub()?.operator_name.clone();
        let mut request = self.document_request(id)?;
        request.verify(actor_name)?;
        let subject_id = request.id.to_string();
        let actor = self.require_active_pub()?.actor();
        self.store_mut().transact(|tx| {
            tx.save_document_request(&request)?;
            tx.append_audit(
                &actor,
                "document_request.verified",
                "document_request",
                &subject_id,
                serde_json::json!({}),
                now,
            )?;
            super::close_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::Document,
                    subject_type: "document_request",
                    subject_id: &subject_id,
                },
                ApprovalDecision {
                    approve: true,
                    note: "document verified",
                    operator_id,
                },
                now,
            )?;
            Ok(())
        })?;
        Ok(request)
    }

    pub fn reject_document_request(
        &mut self,
        id: DocumentRequestId,
        reason: &str,
    ) -> AppResult<DocumentRequest> {
        let now = UtcInstant::now();
        let operator_id = self.require_active_pub()?.operator_id;
        let actor = self.require_active_pub()?.actor();
        let mut request = self.document_request(id)?;
        request.reject(reason)?;
        let subject_id = request.id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_document_request(&request)?;
            tx.append_audit(
                &actor,
                "document_request.rejected",
                "document_request",
                &subject_id,
                serde_json::json!({"reason": reason}),
                now,
            )?;
            super::close_approval_in(
                tx,
                &actor,
                ApprovalTarget {
                    kind: hragents_core::approvals::ApprovalKind::Document,
                    subject_type: "document_request",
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
        Ok(request)
    }
}
