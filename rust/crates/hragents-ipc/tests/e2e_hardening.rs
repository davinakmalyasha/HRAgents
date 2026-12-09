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
