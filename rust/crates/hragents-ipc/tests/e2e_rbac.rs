//! RBAC e2e: narrow roles fail closed on mutations outside their seat,
//! read-only auditors can read but never write, and admins manage roles.

use hragents_core::Role;
use hragents_core::time::BusinessDate;
use hragents_ipc::{AppService, CreateEmployeeInput, SetupInput};

const PW: &str = "correct horse battery staple";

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

fn seed_compensation(service: &mut AppService, employee_id: hragents_core::ids::EmployeeId) {
    service
        .set_compensation(hragents_ipc::SetCompensationInput {
            employee_id,
            effective_from: BusinessDate::parse("2026-01-01").unwrap(),
            base_salary: 10_000_000 * 100,
            fixed_allowances: 2_000_000 * 100,
            variable_allowances: 0,
        })
        .unwrap();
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
        ptkp_status: Some("TK/0".into()),
        dependents: 0,
        jkk_risk_class: Some(1),
        bank_name: Some("BCA".into()),
        bank_account: Some("1234567890".into()),
    }
}

fn add_operator(service: &mut AppService, username: &str, role: Role) {
    service.reauth(PW).unwrap();
    service
        .create_operator(username, username, "second operator password", role)
        .unwrap();
}

#[test]
fn read_only_auditor_reads_but_never_mutates() {
    let mut service = service();
    service.create_employee(employee_input()).unwrap();
    add_operator(&mut service, "auditor", Role::ReadOnlyAuditor);

    service.logout().ok();
    service
        .login("auditor", "second operator password")
        .unwrap();

    // Reads work.
    assert_eq!(service.list_employees().unwrap().len(), 1);
    assert!(service.audit_recent(5).is_ok());

    // Every mutation fails closed at the chokepoint.
    let err = service
        .create_employee(CreateEmployeeInput {
            employee_no: "E-002".into(),
            ..employee_input()
        })
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");

    // Notification state is also a write: syncing, marking read, and
    // dismissing must not slip through `require_read` as an auditor.
    assert_eq!(
        service.sync_notifications().unwrap_err().code(),
        "E_FORBIDDEN"
    );
    assert_eq!(
        service
            .mark_notification_read("missing")
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
    assert_eq!(
        service.dismiss_notification("missing").unwrap_err().code(),
        "E_FORBIDDEN"
    );
}

#[test]
fn payroll_preparer_cannot_approve_and_approver_cannot_prepare() {
    let mut service = service();
    let employee = service.create_employee(employee_input()).unwrap();
    seed_compensation(&mut service, employee.id);
    service
        .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
        .unwrap();
    // Verify rates + record fixture reviews as the setup operator.
    service.reauth(PW).unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .verify_rate_table(table.id, "test source: statutory regulation fixture")
            .unwrap();
        service
            .record_statutory_review(hragents_ipc::RecordStatutoryReviewInput {
                subject_kind: hragents_core::statutory::ReviewSubjectKind::RateTable,
                subject_id: table.id.to_string(),
                scope: hragents_core::statutory::ReviewScope::RateTable,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-STATUTORY".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
    }
    add_operator(&mut service, "prep", Role::PayrollPreparer);
    add_operator(&mut service, "appr", Role::PayrollApprover);

    // Approver cannot compute.
    service.logout().ok();
    service.login("appr", "second operator password").unwrap();
    let input = hragents_core::payroll::PayrollInput::new(
        employee.id,
        employee.full_name.clone(),
        hragents_core::money::Money::from_rupiah(5_000_000).unwrap(),
    );
    let mut input = input;
    input.working_days = 22;
    input.service_months = 12;
    let preview = service
        .payroll_preview(BusinessDate::parse("2026-03-01").unwrap())
        .unwrap();
    let decisions: Vec<hragents_ipc::PayrollDecision> = preview
        .lines
        .iter()
        .map(|line| hragents_ipc::PayrollDecision {
            employee_id: line.input.employee_id,
            deduct_missing_checkin_x2: 0,
            approved_overtime_minutes: 0,
            note: String::new(),
            ..Default::default()
        })
        .collect();
    let err = service
        .compute_payroll_from_preview(
            hragents_core::payroll::PayrollKind::Monthly,
            BusinessDate::parse("2026-03-01").unwrap(),
            decisions,
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");

    // Preparer computes but cannot approve.
    service.logout().ok();
    service.login("prep", "second operator password").unwrap();
    let period = BusinessDate::parse("2026-03-01").unwrap();
    let preview = service.payroll_preview(period).unwrap();
    let decisions: Vec<hragents_ipc::PayrollDecision> = preview
        .lines
        .iter()
        .map(|line| hragents_ipc::PayrollDecision {
            employee_id: line.input.employee_id,
            deduct_missing_checkin_x2: 0,
            approved_overtime_minutes: 0,
            note: String::new(),
            ..Default::default()
        })
        .collect();
    let view = service
        .compute_payroll_from_preview(
            hragents_core::payroll::PayrollKind::Monthly,
            period,
            decisions,
        )
        .unwrap();
    service.reauth("second operator password").unwrap();
    let err = service.approve_payroll(view.run.id).unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");

    // Approver signs off (different person from the maker, too).
    service.logout().ok();
    service.login("appr", "second operator password").unwrap();
    service.reauth("second operator password").unwrap();
    let approved = service.approve_payroll(view.run.id).unwrap();
    assert_eq!(format!("{:?}", approved.status), "Approved");
}

#[test]
fn role_changes_are_admin_only_audited_and_cannot_narrow_last_admin() {
    let mut service = service();
    let second = service.create_operator(
        "Second",
        "second",
        "second operator password",
        Role::HrOperator,
    );
    // Setup operator (hr_operator) can create; now demote second to auditor.
    let second = second.unwrap();
    let second_id: hragents_core::ids::OperatorId = second.id.parse().unwrap();
    service.reauth(PW).unwrap();
    let view = service
        .set_operator_role(second_id, Role::ReadOnlyAuditor)
        .unwrap();
    assert_eq!(view.role, Role::ReadOnlyAuditor);
    assert!(
        service
            .audit_recent(20)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "operator.role_changed")
    );

    // Self-demotion is refused.
    let me: hragents_core::ids::OperatorId = service
        .list_operators()
        .unwrap()
        .into_iter()
        .find(|op| op.username == "rina")
        .unwrap()
        .id
        .parse()
        .unwrap();
    service.reauth(PW).unwrap();
    let err = service
        .set_operator_role(me, Role::ReadOnlyAuditor)
        .unwrap_err();
    assert_eq!(err.code(), "E_SELF_ROLE");
}

#[test]
fn payroll_seats_cannot_run_hr_or_compliance_mutations() {
    let mut service = service();
    service.create_employee(employee_input()).unwrap();
    add_operator(&mut service, "prep", Role::PayrollPreparer);
    add_operator(&mut service, "appr", Role::PayrollApprover);

    // Preparer seat: HR record writes and compliance writes are refused
    // even though the underlying service methods would otherwise run.
    service.logout().ok();
    service.login("prep", "second operator password").unwrap();
    let err = service
        .create_employee(CreateEmployeeInput {
            employee_no: "E-002".into(),
            ..employee_input()
        })
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");
    let err = service
        .create_retention_hold(
            hragents_core::compliance::SubjectType::Candidate,
            "nobody",
            "audit hold",
            None,
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");

    // Approver seat: same refusals outside its payroll-approval lane.
    service.logout().ok();
    service.login("appr", "second operator password").unwrap();
    let err = service
        .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");
    let err = service
        .create_employee(CreateEmployeeInput {
            employee_no: "E-003".into(),
            ..employee_input()
        })
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");
}

#[test]
fn payroll_preparer_cannot_grant_batch_consent() {
    let mut service = service();
    add_operator(&mut service, "prep", Role::PayrollPreparer);

    service.logout().ok();
    service.login("prep", "second operator password").unwrap();

    // Batch consent flips every imported candidate's processing switch, so it
    // sits in the same HrOperator/HrAdmin lane as single-record grant_consent.
    let err = service
        .grant_batch_consent(&format!("IB-{}", "0".repeat(32)))
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");
}
