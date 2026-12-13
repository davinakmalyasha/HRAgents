//! Post-payroll lifecycle composition: paid leave → performance → final
//! settlement → offboarding → retention hold/release → archive/anonymize →
//! candidate erasure, all against the real service APIs in one journey.
//!
//! This file deliberately starts from a mid-month hire whose compensation
//! is effective on the hire date (exactly what offer onboarding writes).
//! Payroll preview must therefore resolve compensation at the eligible
//! start, not blindly at month start.

use hragents_core::compliance::SubjectType;
use hragents_core::growth::ReviewAnswer;
use hragents_core::payroll::PayrollKind;
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    AppService, ArchiveEmployeeInput, CreateEmployeeInput, ImportCandidateInput, PayrollDecision,
    RecordLeaveInput, RecordStatutoryReviewInput, SetCompensationInput, SetupInput,
};
use std::collections::BTreeMap;

const PASSWORD: &str = "correct horse battery staple";

fn service() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    service
}

fn date(value: &str) -> BusinessDate {
    BusinessDate::parse(value).unwrap()
}

fn zero_decisions(preview: &hragents_ipc::PayrollPreview) -> Vec<PayrollDecision> {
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

fn verify_all_rates(service: &mut AppService) {
    service.reauth(PASSWORD).unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .verify_rate_table(table.id, "test source: statutory regulation fixture")
            .unwrap();
    }
    service.reauth(PASSWORD).unwrap();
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

fn review_final_run(service: &mut AppService, run_id: hragents_core::ids::PayrollRunId) {
    service.reauth(PASSWORD).unwrap();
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

#[test]
fn lifecycle_tail_payroll_leave_review_offboarding_retention_erasure() {
    let mut service = service();
    let hire_date = date("2025-11-20");
    let employee = service
        .create_employee(CreateEmployeeInput {
            employee_no: "E-100".into(),
            full_name: "Lifecycle Employee".into(),
            job_title: "Engineer".into(),
            org_unit: "Product".into(),
            hire_date,
            email: Some("lifecycle@example.com".into()),
            phone: None,
            ptkp_status: Some("TK/1".into()),
            dependents: 0,
            jkk_risk_class: Some(1),
            bank_name: Some("BCA".into()),
            bank_account: Some("1234567890".into()),
        })
        .unwrap();

    // Exactly what offer onboarding writes: compensation starts on hire day.
    service
        .set_compensation(SetCompensationInput {
            employee_id: employee.id,
            effective_from: hire_date,
            base_salary: 22_000_000 * 100,
            fixed_allowances: 0,
            variable_allowances: 0,
        })
        .unwrap();

    // Candidate that will later be erased through the compliance lifecycle.
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Erasure Candidate".into(),
            email: Some("erase-me@example.com".into()),
            phone: None,
            source: "Referral".into(),
            headline: None,
            job_id: job.id,
            consent: hragents_core::hiring::ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    assert!(
        service
            .advance_application(application.id, "screening")
            .is_ok()
    );

    service.seed_demo_rate_tables(date("2025-01-01")).unwrap();
    verify_all_rates(&mut service);

    // Leave must be recorded against working days, not calendar days.
    let leave_type = service.create_leave_type("Annual", 12).unwrap();
    service
        .set_leave_entitlement(employee.id, leave_type.id, 2025, 12)
        .unwrap();
    assert_eq!(
        service
            .leave_workdays(date("2025-12-01"), date("2025-12-02"), false, false)
            .unwrap(),
        4
    );
    let leave = service
        .record_leave(RecordLeaveInput {
            employee_id: employee.id,
            leave_type_id: leave_type.id,
            start_date: date("2025-12-01"),
            end_date: date("2025-12-02"),
            days_x2: 4,
            reason: "Family appointment".into(),
            half_day_start: false,
            half_day_end: false,
        })
        .unwrap();
    service
        .decide_leave(leave.request.id, true, "approved")
        .unwrap();

    // First payroll: compensation starts Nov 20, so previewing November
    // must succeed and prorate. This is the regression this test guards.
    let november = date("2025-11-01");
    let preview = service.payroll_preview(november).unwrap();
    assert_eq!(preview.lines.len(), 1);
    assert_eq!(preview.lines[0].eligible_workdays, 7);
    let monthly = service
        .compute_payroll_from_preview(PayrollKind::Monthly, november, zero_decisions(&preview))
        .unwrap();
    service.reauth(PASSWORD).unwrap();
    let approved_monthly = service.approve_payroll(monthly.run.id).unwrap();
    assert_eq!(format!("{:?}", approved_monthly.status), "Approved");
    let payslip = service.payslip(monthly.run.id, employee.id).unwrap();
    assert_eq!(payslip.employee_name, "Lifecycle Employee");
    assert!(payslip.net.sen() > 0);
    let export_dir = tempfile::tempdir().unwrap();
    let export_path = export_dir.path().join("payroll.xlsx");
    let exported = service
        .export_payroll_xlsx(monthly.run.id, &export_path)
        .unwrap();
    assert!(exported > 0 && export_path.is_file());

    // Performance cycle and goal completion through direct services.
    let cycle = service
        .create_review_cycle("2025 annual review", date("2025-01-01"), date("2025-12-31"))
        .unwrap();
    service.set_review_cycle_status(cycle.id, true).unwrap();
    let assignment = service
        .create_review_assignment(cycle.id, employee.id, "Direct Manager", None)
        .unwrap();
    service.send_review_assignment(assignment.id).unwrap();
    let mut answers: BTreeMap<String, ReviewAnswer> = BTreeMap::new();
    answers.insert(
        "outcomes".into(),
        ReviewAnswer {
            rating: None,
            text: Some("Delivered the migration safely".into()),
            yes_no: None,
        },
    );
    answers.insert(
        "collaboration".into(),
        ReviewAnswer {
            rating: Some(5),
            text: None,
            yes_no: None,
        },
    );
    answers.insert(
        "would_rehire".into(),
        ReviewAnswer {
            rating: None,
            text: None,
            yes_no: Some(true),
        },
    );
    service
        .submit_review_response(assignment.id, answers)
        .unwrap();
    let summarized = service.summarize_review(assignment.id).unwrap();
    assert_eq!(format!("{:?}", summarized.status), "Summarized");
    let goal = service
        .create_goal(employee.id, "Ship onboarding automation")
        .unwrap();
    let completed = service.update_goal_progress(goal.id, 10_000).unwrap();
    assert_eq!(completed.progress_bp, 10_000);

    // Final settlement: finish must refuse until the approved FINAL run is linked.
    let last_day = date("2025-12-31");
    let plan = service.start_offboarding(employee.id, last_day).unwrap();
    assert_eq!(plan.steps.len(), 5);
    for step in &plan.steps {
        service
            .complete_offboarding_step(employee.id, &step.key.clone())
            .unwrap();
    }
    service.reauth(PASSWORD).unwrap();
    assert!(service.finish_offboarding(employee.id).is_err());

    let final_preview = service.payroll_preview(date("2025-12-01")).unwrap();
    let final_view = service
        .compute_payroll_from_preview(
            PayrollKind::Final,
            date("2025-12-01"),
            zero_decisions(&final_preview),
        )
        .unwrap();
    review_final_run(&mut service, final_view.run.id);
    service.reauth(PASSWORD).unwrap();
    service.approve_payroll(final_view.run.id).unwrap();
    service
        .record_offboarding_final_pay(employee.id, final_view.run.id)
        .unwrap();
    service.reauth(PASSWORD).unwrap();
    let finished = service.finish_offboarding(employee.id).unwrap();
    assert_eq!(format!("{:?}", finished.status), "Completed");
    let exited = service.employee(employee.id).unwrap();
    assert_eq!(format!("{:?}", exited.status), "Exited");
    assert_eq!(exited.end_date, Some(last_day));

    // Retention: seed defaults, force employee_contact due, hold blocks, release unblocks.
    service.seed_retention_policies().unwrap();
    let mut policy = service
        .list_retention_policies()
        .unwrap()
        .into_iter()
        .find(|policy| policy.record_type == "employee_contact")
        .unwrap();
    policy.retention_months = 0;
    service.store_mut().save_retention_policy(&policy).unwrap();

    let hold = service
        .create_retention_hold(
            SubjectType::Employee,
            &employee.id.to_string(),
            "litigation hold for lifecycle test",
            None,
        )
        .unwrap();
    let preview = service.employee_retention_preview(employee.id).unwrap();
    assert!(!preview.eligible);
    assert!(
        preview
            .block_reasons
            .iter()
            .any(|reason| reason.contains("retention hold")),
        "expected a retention-hold blocker, got {:?}",
        preview.block_reasons
    );
    service.release_retention_hold(&hold.id).unwrap();
    let preview = service.employee_retention_preview(employee.id).unwrap();
    assert!(
        preview.eligible,
        "unexpected blockers: {:?}",
        preview.block_reasons
    );

    // Archive + anonymize. The live profile loses identity, while the
    // encrypted archive verifies and historical payroll remains intact.
    let archive_dir = tempfile::tempdir().unwrap();
    let archive_path = archive_dir.path().join("lifecycle-employee.hrarchive");
    service.reauth(PASSWORD).unwrap();
    let archived = service
        .archive_and_anonymize_employee(ArchiveEmployeeInput {
            employee_id: employee.id,
            path: archive_path.display().to_string(),
            passphrase: "archive passphrase for lifecycle test".into(),
            passphrase_confirmation: "archive passphrase for lifecycle test".into(),
            confirmation: employee.employee_no.clone(),
            reason: "Retention period elapsed after offboarding".into(),
        })
        .unwrap();
    assert!(archive_path.is_file());
    assert!(
        archived
            .employee
            .full_name
            .starts_with("Anonymized employee ")
    );
    assert!(archived.employee.email.is_none());
    let verification = service
        .verify_employee_archive(&archive_path, "archive passphrase for lifecycle test")
        .unwrap();
    assert_eq!(verification.employee_name, "Lifecycle Employee");
    assert_eq!(verification.payroll_runs, 2);
    let retained_run = service.store().payroll_run(monthly.run.id).unwrap();
    assert_eq!(retained_run.lines[0].employee_name, "Lifecycle Employee");

    // Candidate erasure lifecycle: request → approve → execute removes the
    // candidate/application created earlier in this same journey.
    let request = service
        .create_erasure_request(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "candidate exercised their right to erasure",
        )
        .unwrap();
    service.reauth(PASSWORD).unwrap();
    service.approve_erasure(request.id).unwrap();
    service.reauth(PASSWORD).unwrap();
    service.execute_erasure(request.id).unwrap();
    assert!(service.candidate(candidate.id).is_err());
    assert!(service.store().application(application.id).is_err());

    let verification = service.audit_verify().unwrap();
    assert!(verification.entries > 20);
}

#[test]
fn interrupted_archive_resumes_from_intent_without_rewriting() {
    let mut service = service();
    let employee = service
        .create_employee(CreateEmployeeInput {
            employee_no: "E-RESUME-1".into(),
            full_name: "Resume Candidate".into(),
            job_title: "Engineer".into(),
            org_unit: "Product".into(),
            hire_date: date("2026-01-05"),
            email: None,
            phone: None,
            ptkp_status: Some("TK/0".into()),
            dependents: 0,
            jkk_risk_class: None,
            bank_name: None,
            bank_account: None,
        })
        .unwrap();
    // Retention eligibility fixtures: exited with a past end date and a
    // zero-month employee_contact policy (same forcing as the lifecycle
    // journey above).
    service.seed_retention_policies().unwrap();
    let mut policy = service
        .list_retention_policies()
        .unwrap()
        .into_iter()
        .find(|policy| policy.record_type == "employee_contact")
        .unwrap();
    policy.retention_months = 0;
    service.store_mut().save_retention_policy(&policy).unwrap();
    let mut exited = service.employee(employee.id).unwrap();
    exited.status = hragents_core::people::EmploymentStatus::Exited;
    exited.end_date = Some(date("2026-06-01"));
    exited.version += 1;
    service.store_mut().save_employee(&exited).unwrap();

    // Simulate a crash after the sealed file landed and the intent was
    // persisted, but before the anonymizing transaction committed.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("resume.hrarchive");
    let sealed = hragents_store::archive_crypto::seal(
        "archive passphrase resume test",
        b"{\"prior\":\"seal\"}",
    )
    .unwrap();
    std::fs::write(&path, &sealed).unwrap();
    let hash = hragents_core::audit::hex_sha256(&sealed);
    let intent_key = format!("archive_pending:{}", employee.id);
    service
        .store_mut()
        .set_setting(
            &intent_key,
            &serde_json::json!({
                "path": path.display().to_string(),
                "archive_sha256": hash,
            }),
            hragents_core::time::UtcInstant::now(),
        )
        .unwrap();

    service.reauth(PASSWORD).unwrap();
    let result = service
        .archive_and_anonymize_employee(ArchiveEmployeeInput {
            employee_id: employee.id,
            path: path.display().to_string(),
            passphrase: "archive passphrase resume test".into(),
            passphrase_confirmation: "archive passphrase resume test".into(),
            confirmation: employee.employee_no.clone(),
            reason: "Retention period elapsed after offboarding".into(),
        })
        .unwrap();
    // The pre-existing sealed file was reused byte-for-byte, recorded
    // as the archive, and the intent consumed.
    assert_eq!(
        hragents_core::audit::hex_sha256(&std::fs::read(&path).unwrap()),
        hash
    );
    assert_eq!(result.archive.unwrap().archive_sha256, hash);
    assert!(service.store().setting(&intent_key).unwrap().is_none());
    assert!(
        result
            .employee
            .full_name
            .starts_with("Anonymized employee ")
    );
}
