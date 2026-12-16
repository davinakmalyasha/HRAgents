//! Chained payroll adjustments (Adj2 on Adj1) at the service layer:
//! Adj2 prices against the EFFECTIVE line (approved Monthly + Adj1),
//! stamps Adj1 as its baseline, and Monthly + Adj1 + Adj2 always equals
//! the latest corrected full monthly line. Divergent chain tips in one
//! run, competing second adjustments, and superseding a live baseline
//! are all refused.

use hragents_core::money::Money;
use hragents_core::payroll::{PayrollInput, PayrollKind};
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    AppService, CreateEmployeeInput, RecordStatutoryReviewInput, SetCompensationInput, SetupInput,
};

const PW: &str = "correct horse battery staple";
const PERIOD: &str = "2026-03-01";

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

fn add_employee(
    service: &mut AppService,
    employee_no: &str,
    name: &str,
) -> hragents_core::ids::EmployeeId {
    let employee = service
        .create_employee(CreateEmployeeInput {
            employee_no: employee_no.into(),
            full_name: name.into(),
            job_title: "Engineer".into(),
            org_unit: "Product".into(),
            hire_date: date("2025-02-01"),
            email: Some(format!("{employee_no}@example.com")),
            phone: None,
            ptkp_status: Some("TK/0".into()),
            dependents: 0,
            jkk_risk_class: Some(1),
            bank_name: Some("BCA".into()),
            bank_account: Some("1234567890".into()),
        })
        .unwrap();
    service
        .set_compensation(SetCompensationInput {
            employee_id: employee.id,
            effective_from: date("2025-02-01"),
            base_salary: 10_000_000 * 100,
            fixed_allowances: 2_000_000 * 100,
            variable_allowances: 0,
        })
        .unwrap();
    employee.id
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

fn input(employee_id: hragents_core::ids::EmployeeId, bonus_rupiah: i64) -> PayrollInput {
    let mut input = PayrollInput::new(
        employee_id,
        format!("Emp {employee_id}"),
        Money::from_rupiah(12_000_000).unwrap(),
    );
    input.fixed_allowances = Money::ZERO;
    input.bonus = Money::from_rupiah(bonus_rupiah).unwrap();
    input.working_days = 22;
    input.service_months = 12;
    input
}

fn compute_and_approve(
    service: &mut AppService,
    kind: PayrollKind,
    period: &str,
    inputs: Vec<PayrollInput>,
) -> hragents_core::payroll::PayrollRun {
    let view = service.compute_payroll(kind, date(period), inputs).unwrap();
    service.reauth(PW).unwrap();
    service.approve_payroll(view.run.id).unwrap()
}

#[test]
fn chained_second_adjustment_prices_against_effective_baseline() {
    let mut service = service();
    let employee = add_employee(&mut service, "E-001", "Ayu Lestari");
    verify_all_rates(&mut service);

    let monthly = compute_and_approve(
        &mut service,
        PayrollKind::Monthly,
        PERIOD,
        vec![input(employee, 0)],
    );
    let monthly_line = &monthly.lines[0];

    // Adj1: corrected bonus Rp1.5m against the approved Monthly.
    let adj1 = compute_and_approve(
        &mut service,
        PayrollKind::Adjustment,
        PERIOD,
        vec![input(employee, 1_500_000)],
    );
    assert_eq!(adj1.baseline_run_id, Some(monthly.id));
    assert_eq!(adj1.lines[0].bonus, Money::from_rupiah(1_500_000).unwrap());

    // Adj2: corrected total bonus Rp2.5m against the EFFECTIVE baseline
    // (Monthly + Adj1), so its delta is only the step from 1.5m to 2.5m.
    let adj2 = compute_and_approve(
        &mut service,
        PayrollKind::Adjustment,
        PERIOD,
        vec![input(employee, 2_500_000)],
    );
    assert_eq!(adj2.baseline_run_id, Some(adj1.id));
    assert_eq!(adj2.lines[0].bonus, Money::from_rupiah(1_000_000).unwrap());

    // Monthly + Adj1 + Adj2 pays exactly the corrected2 full line — proven
    // against an independently computed April Monthly with the same inputs.
    let april = service
        .compute_payroll(
            PayrollKind::Monthly,
            date("2026-04-01"),
            vec![input(employee, 2_500_000)],
        )
        .unwrap();
    let chain_net = monthly_line
        .net
        .checked_add(adj1.lines[0].net)
        .unwrap()
        .checked_add(adj2.lines[0].net)
        .unwrap();
    assert_eq!(chain_net, april.run.lines[0].net);
    let chain_gross = monthly_line
        .gross
        .checked_add(adj1.lines[0].gross)
        .unwrap()
        .checked_add(adj2.lines[0].gross)
        .unwrap();
    assert_eq!(chain_gross, Money::from_rupiah(14_500_000).unwrap());
}

#[test]
fn divergent_tips_competing_adjustments_and_live_baseline_are_refused() {
    let mut service = service();
    let a = add_employee(&mut service, "E-001", "Ayu Lestari");
    let b = add_employee(&mut service, "E-002", "Bima Prasetyo");
    verify_all_rates(&mut service);

    let monthly = compute_and_approve(
        &mut service,
        PayrollKind::Monthly,
        PERIOD,
        vec![input(a, 0), input(b, 0)],
    );

    // Adj1 exists for A only; B's tip is still the Monthly root.
    let adj1 = compute_and_approve(
        &mut service,
        PayrollKind::Adjustment,
        PERIOD,
        vec![input(a, 1_500_000)],
    );

    // One run cannot stamp two different predecessors.
    let divergent = service
        .compute_payroll(
            PayrollKind::Adjustment,
            date(PERIOD),
            vec![input(a, 2_500_000), input(b, 500_000)],
        )
        .unwrap_err();
    assert_eq!(divergent.code(), "E_ADJUSTMENT_CHAIN_DIVERGENT");

    // Two competing Adj2s both compute against Adj1; only the first
    // approval lands — the second would re-baseline the same step.
    let adj2a = service
        .compute_payroll(
            PayrollKind::Adjustment,
            date(PERIOD),
            vec![input(a, 2_500_000)],
        )
        .unwrap()
        .run;
    let adj2b = service
        .compute_payroll(
            PayrollKind::Adjustment,
            date(PERIOD),
            vec![input(a, 3_000_000)],
        )
        .unwrap()
        .run;
    assert_eq!(adj2a.baseline_run_id, Some(adj1.id));
    assert_eq!(adj2b.baseline_run_id, Some(adj1.id));
    service.reauth(PW).unwrap();
    service.approve_payroll(adj2a.id).unwrap();
    service.reauth(PW).unwrap();
    assert_eq!(
        service.approve_payroll(adj2b.id).unwrap_err().code(),
        "E_PAYROLL_ALREADY_APPROVED"
    );

    // The Monthly root cannot be superseded while live adjustments chain
    // onto it (Adj1 depends on it directly).
    service.reauth(PW).unwrap();
    assert_eq!(
        service
            .supersede_payroll(monthly.id, "monthly baseline was wrong")
            .unwrap_err()
            .code(),
        "E_BASELINE_IN_USE"
    );
}
