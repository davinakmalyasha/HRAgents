//! Regression coverage for the enterprise hardening batch: role lanes,
//! separation of duties, audited auditor reads, rubric freeze, offer
//! expiry/collision, duplicate check-ins, and leave cancellation.

use hragents_core::Role;
use hragents_core::compliance::SubjectType;
use hragents_core::hiring::{ConsentStatus, Dimension, Rubric};
use hragents_core::payroll::{PayrollInput, PayrollKind};
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    AnonymizeEmployeeInput, AppService, CreateEmployeeInput, CreateLoanInput, ImportCandidateInput,
    RecordLeaveInput, RecordStatutoryReviewInput, SetCompensationInput, SetupInput,
};

const PW: &str = "correct horse battery staple";
const PW2: &str = "second operator password";

fn service() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn date(value: &str) -> BusinessDate {
    BusinessDate::parse(value).unwrap()
}

fn add_operator(service: &mut AppService, username: &str, role: Role) {
    service.reauth(PW).unwrap();
    service
        .create_operator(username, username, PW2, role)
        .unwrap();
}

fn employee_input(employee_no: &str, name: &str) -> CreateEmployeeInput {
    CreateEmployeeInput {
        employee_no: employee_no.into(),
        full_name: name.into(),
        job_title: "Engineer".into(),
        org_unit: "Product".into(),
        hire_date: date("2025-02-01"),
        email: Some("ayu@example.com".into()),
        phone: None,
        ptkp_status: Some("TK/0".into()),
        dependents: 0,
        jkk_risk_class: Some(1),
        bank_name: Some("BCA".into()),
        bank_account: Some("1234567890".into()),
    }
}

fn seed_compensation(service: &mut AppService, employee_id: hragents_core::ids::EmployeeId) {
    service
        .set_compensation(SetCompensationInput {
            employee_id,
            effective_from: date("2025-02-01"),
            base_salary: 10_000_000 * 100,
            fixed_allowances: 2_000_000 * 100,
            variable_allowances: 0,
        })
        .unwrap();
}

fn verify_all_rates(service: &mut AppService) {
    service.seed_demo_rate_tables(date("2025-01-01")).unwrap();
    service.reauth(PW).unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .verify_rate_table(table.id, "test source: statutory regulation fixture")
            .unwrap();
    }
    service.reauth(PW).unwrap();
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

fn import_candidate(
    service: &mut AppService,
    job_id: hragents_core::ids::JobId,
    name: &str,
) -> (
    hragents_core::ids::CandidateId,
    hragents_core::ids::ApplicationId,
) {
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: name.into(),
            email: Some("candidate@example.com".into()),
            phone: None,
            source: "Referral".into(),
            headline: None,
            job_id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    (candidate.id, application.id)
}

#[test]
fn preparer_cannot_verify_rates_or_record_statutory_reviews() {
    let mut service = service();
    service.seed_demo_rate_tables(date("2025-01-01")).unwrap();
    let table = service.rate_tables().unwrap().into_iter().next().unwrap();
    add_operator(&mut service, "prep", Role::PayrollPreparer);

    service.logout().ok();
    service.login("prep", PW2).unwrap();
    service.reauth(PW2).unwrap();
    assert_eq!(
        service
            .verify_rate_table(table.id, "self-verified")
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
    assert_eq!(
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::RateTable,
                subject_id: table.id.to_string(),
                scope: ReviewScope::RateTable,
                reviewer_name: "Self Review".into(),
                reviewer_firm: None,
                reviewer_reference: "SELF-1".into(),
                reviewed_on: BusinessDate::today(),
                note: None,
            })
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
}

#[test]
fn approver_cannot_import_employees_or_create_loans() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    add_operator(&mut service, "appr", Role::PayrollApprover);

    service.logout().ok();
    service.login("appr", PW2).unwrap();
    let csv = "employee_no,full_name,job_title,org_unit,hire_date\nE-999,Imported Person,Engineer,Product,2025-03-01\n";
    assert_eq!(
        service.import_employees_csv(csv).unwrap_err().code(),
        "E_FORBIDDEN"
    );
    assert_eq!(
        service
            .create_loan(CreateLoanInput {
                employee_id: employee.id,
                principal_sen: 1_000_000 * 100,
                monthly_installment_sen: 100_000 * 100,
                start_date: date("2026-03-01"),
                note: None,
            })
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
}

#[test]
fn erasure_requester_cannot_approve_or_execute_with_second_operator() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate_id, _application_id) = import_candidate(&mut service, job.id, "Erasure Person");
    add_operator(&mut service, "second", Role::HrOperator);

    // Rina (setup operator) requests the erasure.
    let request = service
        .create_erasure_request(
            SubjectType::Candidate,
            &candidate_id.to_string(),
            "candidate exercised their right to erasure",
        )
        .unwrap();
    assert!(request.requested_by.is_some());

    // Rina cannot approve her own request while a second operator exists.
    service.reauth(PW).unwrap();
    assert_eq!(
        service.approve_erasure(request.id).unwrap_err().code(),
        "E_SELF_APPROVAL"
    );

    // The second operator approves and executes.
    service.logout().ok();
    service.login("second", PW2).unwrap();
    service.reauth(PW2).unwrap();
    service.approve_erasure(request.id).unwrap();
    service.reauth(PW2).unwrap();
    service.execute_erasure(request.id).unwrap();
    assert!(service.candidate(candidate_id).is_err());
}

#[test]
fn erasure_requester_cannot_execute_even_after_second_operator_approves() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate_id, _application_id) = import_candidate(&mut service, job.id, "Erasure Person");
    add_operator(&mut service, "second", Role::HrOperator);

    let request = service
        .create_erasure_request(
            SubjectType::Candidate,
            &candidate_id.to_string(),
            "candidate exercised their right to erasure",
        )
        .unwrap();
    // Second operator approves.
    service.logout().ok();
    service.login("second", PW2).unwrap();
    service.reauth(PW2).unwrap();
    service.approve_erasure(request.id).unwrap();
    // The requester (Rina) still may not execute her own request.
    service.logout().ok();
    service.login("rina", PW).unwrap();
    service.reauth(PW).unwrap();
    assert_eq!(
        service.execute_erasure(request.id).unwrap_err().code(),
        "E_SELF_APPROVAL"
    );
    assert!(service.candidate(candidate_id).is_ok());
    // The approver executes.
    service.logout().ok();
    service.login("second", PW2).unwrap();
    service.reauth(PW2).unwrap();
    service.execute_erasure(request.id).unwrap();
    assert!(service.candidate(candidate_id).is_err());
}

#[test]
fn anonymize_requires_full_access_role() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    add_operator(&mut service, "prep", Role::PayrollPreparer);

    service.logout().ok();
    service.login("prep", PW2).unwrap();
    service.reauth(PW2).unwrap();
    assert_eq!(
        service
            .anonymize_employee(AnonymizeEmployeeInput {
                employee_id: employee.id,
                confirmation: employee.employee_no.clone(),
                reason: "retention period elapsed".into(),
            })
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
}

#[test]
fn auditor_can_make_audited_sensitive_reads_but_cannot_ask() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    seed_compensation(&mut service, employee.id);
    verify_all_rates(&mut service);
    let mut input = PayrollInput::new(
        employee.id,
        employee.full_name.clone(),
        hragents_core::money::Money::from_rupiah(12_000_000).unwrap(),
    );
    input.fixed_allowances = hragents_core::money::Money::ZERO;
    input.working_days = 22;
    input.service_months = 12;
    let view = service
        .compute_payroll(PayrollKind::Monthly, date("2026-03-01"), vec![input])
        .unwrap();
    service.reauth(PW).unwrap();
    service.approve_payroll(view.run.id).unwrap();
    add_operator(&mut service, "auditor", Role::ReadOnlyAuditor);

    service.logout().ok();
    service.login("auditor", PW2).unwrap();
    // Sensitive single + bulk reads are allowed (and leave receipts).
    assert!(
        service
            .compensation_for(employee.id, date("2026-03-01"))
            .unwrap()
            .is_some()
    );
    assert_eq!(service.list_compensations(employee.id).unwrap().len(), 1);
    assert!(service.payroll_run(view.run.id).is_ok());
    assert!(service.payslip(view.run.id, employee.id).is_ok());
    // Ask persists history and spends provider calls: forbidden.
    let handler: hragents_ipc::agent_helpers::AgentHandler =
        std::sync::Arc::new(|_, _| Ok("answer".to_string()));
    assert_eq!(
        service
            .ask_assistant_with_handler("headcount?", handler)
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
    assert!(service.ask_history().unwrap().is_empty());
}

#[test]
fn duplicate_checkin_is_idempotent_or_conflicts() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let day = date("2026-03-02");
    let first = service
        .record_checkin(
            employee.id,
            day,
            480,
            1020,
            hragents_core::attendance::CheckinSource::Manual,
            None,
        )
        .unwrap();
    let again = service
        .record_checkin(
            employee.id,
            day,
            480,
            1020,
            hragents_core::attendance::CheckinSource::Manual,
            None,
        )
        .unwrap();
    assert_eq!(again.id, first.id, "identical retry returns the stored row");
    let err = service
        .record_checkin(
            employee.id,
            day,
            480,
            1080,
            hragents_core::attendance::CheckinSource::Manual,
            None,
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_CHECKIN_EXISTS");
}

#[test]
fn cancel_approved_leave_restores_balance() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let leave_type = service.create_leave_type("Annual", 12).unwrap();
    service
        .set_leave_entitlement(employee.id, leave_type.id, 2026, 12)
        .unwrap();
    let recorded = service
        .record_leave(RecordLeaveInput {
            employee_id: employee.id,
            leave_type_id: leave_type.id,
            start_date: date("2026-03-02"),
            end_date: date("2026-03-03"),
            days_x2: 4,
            reason: "Family appointment".into(),
            half_day_start: false,
            half_day_end: false,
        })
        .unwrap();
    let approved = service
        .decide_leave(recorded.request.id, true, "approved")
        .unwrap();
    assert_eq!(approved.balance.used_x2, 4);

    let cancelled = service
        .cancel_leave(recorded.request.id, "employee withdrew the request")
        .unwrap();
    assert_eq!(format!("{:?}", cancelled.request.status), "Cancelled");
    assert_eq!(cancelled.balance.used_x2, 0);

    let err = service
        .cancel_leave(recorded.request.id, "employee withdrew the request")
        .unwrap_err();
    assert_eq!(err.code(), "E_LEAVE_NOT_APPROVED");
}

fn rubric(id: &str, dimensions: Vec<Dimension>, floor: i64) -> Rubric {
    Rubric {
        id: id.into(),
        name: id.into(),
        dimensions,
        merit_floor_bp: floor,
        sigma_limit_bp: 500,
    }
}

#[test]
fn evaluation_rubric_is_frozen_to_the_saved_job_rubric() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let saved = rubric(
        "backend-v1",
        vec![
            Dimension {
                key: "skills".into(),
                label: "Technical skills".into(),
                weight_bp: 6_000,
            },
            Dimension {
                key: "impact".into(),
                label: "Impact".into(),
                weight_bp: 4_000,
            },
        ],
        6_000,
    );
    service.save_job_rubric(job.id, saved).unwrap();
    let (_candidate, application_id) = import_candidate(&mut service, job.id, "Scored Person");

    let crafted = rubric(
        "zzz-v1",
        vec![Dimension {
            key: "zzz".into(),
            label: "Unknown".into(),
            weight_bp: 10_000,
        }],
        6_000,
    );
    let err = service
        .evaluate_from_text(
            application_id,
            "Strong CV: Rust, payroll systems, delivered migrations.",
            crafted,
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_RUBRIC_MISMATCH");
}

#[test]
fn expired_offer_cannot_be_sent() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (_candidate, application_id) = import_candidate(&mut service, job.id, "Offer Person");
    for stage in ["screening", "review", "interview", "offer"] {
        service.advance_application(application_id, stage).unwrap();
    }
    let expired = BusinessDate::today().add_days(-1);
    service.reauth(PW).unwrap();
    service
        .record_final_review(hragents_ipc::FinalReviewInput {
            application_id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: Some("final review lengkap untuk tawaran".into()),
        })
        .unwrap();
    let offer = service
        .create_offer(
            application_id,
            "Backend Engineer",
            Some(12_000_000 * 100),
            Some(date("2026-04-01")),
            Some(expired),
        )
        .unwrap();
    service.reauth(PW).unwrap();
    service.approve_offer(offer.id).unwrap();
    assert_eq!(
        service.send_offer(offer.id).unwrap_err().code(),
        "E_OFFER_EXPIRED"
    );
}

#[test]
fn offer_drafter_cannot_self_approve_with_second_operator() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (_candidate, application_id) = import_candidate(&mut service, job.id, "Offer Person");
    for stage in ["screening", "review", "interview", "offer"] {
        service.advance_application(application_id, stage).unwrap();
    }
    service.reauth(PW).unwrap();
    service
        .record_final_review(hragents_ipc::FinalReviewInput {
            application_id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: Some("final review lengkap untuk tawaran".into()),
        })
        .unwrap();
    let offer = service
        .create_offer(
            application_id,
            "Backend Engineer",
            Some(12_000_000 * 100),
            Some(date("2026-04-01")),
            Some(date("2026-12-31")),
        )
        .unwrap();
    // A second active operator now exists: the drafter cannot self-approve.
    service
        .create_operator(
            "Second Operator",
            "second",
            "second password phrase",
            hragents_core::Role::HrOperator,
        )
        .unwrap();
    service.reauth(PW).unwrap();
    assert_eq!(
        service.approve_offer(offer.id).unwrap_err().code(),
        "E_SELF_APPROVAL"
    );
    // The second operator can.
    service.logout().unwrap();
    service.login("second", "second password phrase").unwrap();
    service.reauth("second password phrase").unwrap();
    service.approve_offer(offer.id).unwrap();
}

#[test]
fn exited_employee_refuses_new_hr_actions() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    // Flip to exited directly in the store (the offboarding service path
    // is covered by the lifecycle journey; here we only need the guard).
    let mut exited = service.employee(employee.id).unwrap();
    exited
        .exit(date("2026-01-31"), hragents_core::time::UtcInstant::now())
        .unwrap();
    service.store_mut().save_employee(&exited).unwrap();

    assert_eq!(
        service
            .record_checkin(
                employee.id,
                date("2026-02-02"),
                480,
                1020,
                hragents_core::attendance::CheckinSource::Manual,
                None,
            )
            .unwrap_err()
            .code(),
        "E_EMPLOYEE_EXITED"
    );
    assert_eq!(
        service
            .create_loan(CreateLoanInput {
                employee_id: employee.id,
                principal_sen: 1_000_000 * 100,
                monthly_installment_sen: 100_000 * 100,
                start_date: date("2026-02-01"),
                note: None,
            })
            .unwrap_err()
            .code(),
        "E_EMPLOYEE_EXITED"
    );
    assert_eq!(
        service
            .set_compensation(SetCompensationInput {
                employee_id: employee.id,
                effective_from: date("2026-03-01"),
                base_salary: 11_000_000 * 100,
                fixed_allowances: 0,
                variable_allowances: 0,
            })
            .unwrap_err()
            .code(),
        "E_EMPLOYEE_EXITED"
    );
}

#[test]
fn onboarding_refuses_a_colliding_employee_number() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (_candidate, application_id) = import_candidate(&mut service, job.id, "Real Candidate");
    for stage in ["screening", "review", "interview", "offer"] {
        service.advance_application(application_id, stage).unwrap();
    }
    // Pre-create a stranger under the number onboarding would derive.
    let derived_no = format!(
        "E-{}",
        application_id
            .to_string()
            .replace('-', "")
            .chars()
            .take(12)
            .collect::<String>()
            .to_uppercase()
    );
    let mut stranger = employee_input(&derived_no, "Different Person");
    stranger.email = Some("stranger@example.com".into());
    service.create_employee(stranger).unwrap();

    service.reauth(PW).unwrap();
    service
        .record_final_review(hragents_ipc::FinalReviewInput {
            application_id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: Some("final review lengkap untuk tawaran".into()),
        })
        .unwrap();
    let offer = service
        .create_offer(
            application_id,
            "Backend Engineer",
            Some(12_000_000 * 100),
            Some(date("2026-04-01")),
            None,
        )
        .unwrap();
    service.reauth(PW).unwrap();
    service.approve_offer(offer.id).unwrap();
    service.generate_offer_letter(offer.id).unwrap();
    service.send_offer(offer.id).unwrap();
    service
        .sign_and_accept_offer(offer.id, "Real Candidate", true)
        .unwrap();
    assert_eq!(
        service.onboard_accepted_offer(offer.id).unwrap_err().code(),
        "E_EMPLOYEE_NO_COLLISION"
    );
}

#[test]
fn duplicate_employee_number_has_a_named_error() {
    let mut service = service();
    service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let err = service
        .create_employee(employee_input("E-001", "Second Person"))
        .unwrap_err();
    assert_eq!(err.code(), "E_EMPLOYEE_NO_EXISTS");
}

fn backdate_approval(service: &mut AppService, approval_id: &str) {
    let mut approvals = service.list_approvals(false).unwrap();
    let approval = approvals
        .iter_mut()
        .find(|item| item.id == approval_id)
        .unwrap();
    approval.due_on = Some(BusinessDate::today().add_days(-1));
    service.store_mut().save_approval(approval).unwrap();
}

#[test]
fn expired_approval_cannot_be_decided_and_sweep_expires_it() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let leave_type = service.create_leave_type("Annual", 12).unwrap();
    service
        .set_leave_entitlement(employee.id, leave_type.id, 2026, 12)
        .unwrap();
    let recorded = service
        .record_leave(RecordLeaveInput {
            employee_id: employee.id,
            leave_type_id: leave_type.id,
            start_date: date("2026-03-02"),
            end_date: date("2026-03-03"),
            days_x2: 4,
            reason: "Family appointment".into(),
            half_day_start: false,
            half_day_end: false,
        })
        .unwrap();
    let approval = service
        .list_approvals(true)
        .unwrap()
        .into_iter()
        .find(|item| item.subject_id == recorded.request.id.to_string())
        .unwrap();
    backdate_approval(&mut service, &approval.id);

    service.reauth(PW).unwrap();
    let err = service
        .decide_approval(&approval.id, true, "late approval")
        .unwrap_err();
    assert_eq!(err.code(), "E_APPROVAL_EXPIRED");
    let after = service
        .list_approvals(false)
        .unwrap()
        .into_iter()
        .find(|item| item.id == approval.id)
        .unwrap();
    assert_eq!(format!("{:?}", after.status), "Expired");

    // The sweep expires a second stale item in bulk.
    let second = service
        .record_leave(RecordLeaveInput {
            employee_id: employee.id,
            leave_type_id: leave_type.id,
            start_date: date("2026-03-09"),
            end_date: date("2026-03-10"),
            days_x2: 4,
            reason: "Second appointment".into(),
            half_day_start: false,
            half_day_end: false,
        })
        .unwrap();
    let second_approval = service
        .list_approvals(true)
        .unwrap()
        .into_iter()
        .find(|item| item.subject_id == second.request.id.to_string())
        .unwrap();
    backdate_approval(&mut service, &second_approval.id);
    let swept = service
        .sweep_expired_approvals(BusinessDate::today())
        .unwrap();
    assert_eq!(swept, 1);
}

#[test]
fn supersede_closes_the_signoff_approval() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    seed_compensation(&mut service, employee.id);
    verify_all_rates(&mut service);
    let mut input = PayrollInput::new(
        employee.id,
        employee.full_name.clone(),
        hragents_core::money::Money::from_rupiah(12_000_000).unwrap(),
    );
    input.fixed_allowances = hragents_core::money::Money::ZERO;
    input.working_days = 22;
    input.service_months = 12;
    let view = service
        .compute_payroll(PayrollKind::Monthly, date("2026-03-01"), vec![input])
        .unwrap();
    let open_before = service
        .list_approvals(true)
        .unwrap()
        .into_iter()
        .any(|item| {
            item.subject_id == view.run.id.to_string() && format!("{:?}", item.status) == "Open"
        });
    assert!(open_before, "compute should open a sign-off approval");

    service.reauth(PW).unwrap();
    service
        .supersede_payroll(view.run.id, "correcting the period inputs")
        .unwrap();
    let still_open = service
        .list_approvals(true)
        .unwrap()
        .into_iter()
        .any(|item| {
            item.subject_id == view.run.id.to_string() && format!("{:?}", item.status) == "Open"
        });
    assert!(!still_open, "superseded run must not remain decidable");
}

#[test]
fn skip_onboarding_and_offboarding_steps_require_reason_and_open_step() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let plan = service.start_onboarding(employee.id, None).unwrap();
    let first_key = plan.steps[0].key.clone();
    let skipped = service
        .skip_onboarding_step(employee.id, &first_key, "no equipment issued")
        .unwrap();
    assert_eq!(
        skipped
            .steps
            .iter()
            .find(|s| s.key == first_key)
            .unwrap()
            .status,
        hragents_core::people::StepStatus::Skipped
    );

    // Complete the next step, then prove it cannot be skipped retroactively.
    let second_key = plan.steps[1].key.clone();
    service
        .complete_onboarding_step(employee.id, &second_key)
        .unwrap();
    let err = service
        .skip_onboarding_step(employee.id, &second_key, "changed my mind")
        .unwrap_err();
    assert_eq!(err.code(), "E_STEP_DONE");
    // Short reasons are refused by the core gate.
    let third_key = plan.steps[2].key.clone();
    let err = service
        .skip_onboarding_step(employee.id, &third_key, "no")
        .unwrap_err();
    assert_eq!(err.code(), "E_SKIP_REASON");

    let offboarding = service
        .start_offboarding(employee.id, date("2026-12-31"))
        .unwrap();
    let off_key = offboarding.steps[0].key.clone();
    let skipped_off = service
        .skip_offboarding_step(employee.id, &off_key, "no company laptop")
        .unwrap();
    assert_eq!(
        skipped_off
            .steps
            .iter()
            .find(|s| s.key == off_key)
            .unwrap()
            .status,
        hragents_core::offboarding::OffboardingStepStatus::Skipped
    );
}

#[test]
fn employee_shift_assignment_validates_and_persists() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let shift = service
        .create_shift("Day", 8 * 60, 17 * 60, 10, 31)
        .unwrap();

    let mut input = update_input(&employee);
    input.shift_id = Some(shift.id.to_string());
    let updated = service.update_employee(employee.id, input).unwrap();
    assert_eq!(updated.shift_id, Some(shift.id));

    let mut bogus = update_input(&updated);
    bogus.shift_id = Some(hragents_core::ids::ShiftId::new().to_string());
    let err = service.update_employee(employee.id, bogus).unwrap_err();
    assert_eq!(err.code(), "E_SHIFT_NOT_FOUND");
}

fn update_input(employee: &hragents_core::people::Employee) -> hragents_ipc::UpdateEmployeeInput {
    hragents_ipc::UpdateEmployeeInput {
        version: employee.version,
        employee_no: employee.employee_no.clone(),
        full_name: employee.full_name.clone(),
        preferred_name: employee.preferred_name.clone(),
        email: employee.email.clone(),
        phone: employee.phone.clone(),
        job_title: employee.job_title.clone(),
        org_unit: employee.org_unit.clone(),
        manager_id: employee.manager_id.map(|id| id.to_string()),
        shift_id: employee.shift_id.map(|id| id.to_string()),
        status: employee.status.as_str().into(),
        hire_date: employee.hire_date,
        end_date: employee.end_date,
        birth_date: employee.birth_date,
        ptkp_status: employee.ptkp_status.clone(),
        dependents: employee.dependents,
        jkk_risk_class: employee.jkk_risk_class,
        npwp: employee.npwp.clone(),
        bank_name: employee.bank_name.clone(),
        bank_account: employee.bank_account.clone(),
        bpjs_kesehatan_no: employee.bpjs_kesehatan_no.clone(),
        bpjs_ketenagakerjaan_no: employee.bpjs_ketenagakerjaan_no.clone(),
    }
}

#[test]
fn exited_employee_cannot_receive_goals_or_review_assignments() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let mut exited = service.employee(employee.id).unwrap();
    exited
        .exit(date("2026-01-31"), hragents_core::time::UtcInstant::now())
        .unwrap();
    service.store_mut().save_employee(&exited).unwrap();

    assert_eq!(
        service
            .create_goal(employee.id, "New goal")
            .unwrap_err()
            .code(),
        "E_EMPLOYEE_EXITED"
    );
    let cycle = service
        .create_review_cycle("2026 review", date("2026-01-01"), date("2026-12-31"))
        .unwrap();
    assert_eq!(
        service
            .create_review_assignment(cycle.id, employee.id, "Manager", None)
            .unwrap_err()
            .code(),
        "E_EMPLOYEE_EXITED"
    );
}

#[test]
fn payroll_preparer_cannot_export_master_key_or_backup_set() {
    let mut service = service();
    add_operator(&mut service, "prep", Role::PayrollPreparer);

    service.logout().ok();
    service.login("prep", PW2).unwrap();
    service.reauth(PW2).unwrap();
    // The 64-hex recovery value IS the database key; a preparer seat
    // must never be able to export or rotate it.
    assert_eq!(service.recovery_key(PW2).unwrap_err().code(), "E_FORBIDDEN");
    let archive = std::env::temp_dir().join("hragents-preparer-backup.hrbackup");
    assert_eq!(
        service.backup_set(&archive).unwrap_err().code(),
        "E_FORBIDDEN"
    );
}

#[test]
fn payroll_approver_cannot_prepare_payroll_from_preview() {
    let mut service = service();
    add_operator(&mut service, "appr", Role::PayrollApprover);

    service.logout().ok();
    service.login("appr", PW2).unwrap();
    // The UI's compute path is the preview path; the approver seat is
    // checker-only and must be refused before any preview is built.
    assert_eq!(
        service
            .compute_payroll_from_preview(PayrollKind::Monthly, date("2026-03-01"), Vec::new())
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
}

#[test]
fn auditor_can_read_documents_and_export_the_audit_log() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let document = service
        .upload_document(
            hragents_core::people::DocumentOwnerType::Employee,
            &employee.id.to_string(),
            "contract-note.txt",
            "text/plain",
            b"Signed contract scan placeholder bytes.".to_vec(),
        )
        .unwrap();
    add_operator(&mut service, "audit", Role::ReadOnlyAuditor);

    service.logout().ok();
    service.login("audit", PW2).unwrap();
    // Audited reads are the auditor's job: viewing evidence and
    // exporting the chain must work (each leaves a receipt).
    let (read_back, bytes) = service.read_document(document.id).unwrap();
    assert_eq!(read_back.id, document.id);
    assert!(!bytes.is_empty());
    let export = std::env::temp_dir().join("hragents-auditor-export.json");
    service.export_audit(&export, None).unwrap();
    let _ = std::fs::remove_file(&export);
}

#[test]
fn consent_withdrawal_blocks_offer_approval_letter_and_onboarding() {
    use hragents_core::compliance::ConsentPurpose;

    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application_id) = import_candidate(&mut service, job.id, "Consent Person");
    for stage in ["screening", "review", "interview", "offer"] {
        service.advance_application(application_id, stage).unwrap();
    }
    service.reauth(PW).unwrap();
    service
        .record_final_review(hragents_ipc::FinalReviewInput {
            application_id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: Some("final review lengkap untuk tawaran".into()),
        })
        .unwrap();
    let offer = service
        .create_offer(
            application_id,
            "Backend Engineer",
            Some(12_000_000 * 100),
            Some(date("2026-04-01")),
            None,
        )
        .unwrap();

    // Withdrawn after drafting: approval must refuse, not just sending.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.to_string(),
            "candidate asked to withdraw",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    service.reauth(PW).unwrap();
    assert_eq!(
        service.approve_offer(offer.id).unwrap_err().code(),
        "E_CONSENT_REQUIRED"
    );

    // Re-grant restores the flow; withdrawal after acceptance blocks
    // both the letter and onboarding until consent is resolved.
    service
        .grant_consent(
            SubjectType::Candidate,
            &candidate.to_string(),
            ConsentPurpose::Recruitment,
            "candidate re-granted in writing",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    service.approve_offer(offer.id).unwrap();
    service.generate_offer_letter(offer.id).unwrap();
    service.send_offer(offer.id).unwrap();
    // Withdrawal before acceptance also blocks a fresh letter render.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.to_string(),
            "candidate paused before signing",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    assert_eq!(
        service.generate_offer_letter(offer.id).unwrap_err().code(),
        "E_CONSENT_REQUIRED"
    );
    // Re-grant, accept, then withdraw again: onboarding must refuse.
    service
        .grant_consent(
            SubjectType::Candidate,
            &candidate.to_string(),
            ConsentPurpose::Recruitment,
            "candidate re-granted in writing",
        )
        .unwrap();
    service
        .sign_and_accept_offer(offer.id, "Consent Person", true)
        .unwrap();
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.to_string(),
            "candidate withdrew before onboarding",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    assert_eq!(
        service.onboard_accepted_offer(offer.id).unwrap_err().code(),
        "E_CONSENT_REQUIRED"
    );
}

#[test]
fn anchor_repair_requires_full_access_and_preserves_the_live_session() {
    let mut service = service();
    add_operator(&mut service, "prep", Role::PayrollPreparer);
    // Still signed in as the first operator (rina) after add_operator.
    let before = service.current_session().unwrap().display_name.clone();

    // A narrow seat that proves its password must not repair or
    // re-anchor the tamper-evidence chain.
    assert_eq!(
        service
            .repair_audit_anchor("prep", PW2, "periodic anchor healing check")
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
    assert_eq!(
        service
            .reanchor_audit_chain("prep", PW2, "anchor slots diverged badly", "REANCHOR")
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
    // The repair attempt authenticates a different operator internally;
    // that must never silently replace the live session.
    assert_eq!(service.current_session().unwrap().display_name, before);
}
