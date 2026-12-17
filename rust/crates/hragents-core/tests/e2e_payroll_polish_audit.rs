//! Payroll-core hardening audit (Agent C): invalid verified tables,
//! bracket gaps/overlaps, adjustment-baseline misuse, sign-off integrity,
//! chained-baseline tampering, final-settlement intermediate net, and
//! 1721-A1 threshold edges. Fixtures are illustrative operator-verified
//! tables; no statutory value here is a production default.

use hragents_core::ids::{EmployeeId, OperatorId, PayrollRunId, RateTableId};
use hragents_core::money::Money;
use hragents_core::payroll::{
    AdjustmentChainLink, PayrollAnomaly, PayrollInput, PayrollKind, PayrollRun, PayrollTotals,
    RateEntry, RateTable, RateTableKind, RateTableSet, RunStatus, Severity,
    compute_adjustment_line, compute_final_line, compute_monthly_line, compute_pph21, compute_run,
    compute_run_with_baseline, compute_thr_line, effective_baseline_line, reconcile_annual_pph21,
    validate_adjustment_chain,
};
use hragents_core::people::Employee;
use hragents_core::time::{BusinessDate, UtcInstant};
use std::collections::BTreeMap;

fn day() -> BusinessDate {
    BusinessDate::parse("2026-11-01").unwrap()
}

fn now() -> UtcInstant {
    UtcInstant::from_millis(1_760_000_000_000).unwrap()
}

fn rp(value: i64) -> Money {
    Money::from_rupiah(value).unwrap()
}

fn table(kind: RateTableKind, entries: Vec<RateEntry>) -> RateTable {
    RateTable {
        id: RateTableId::new(),
        kind,
        effective_from: BusinessDate::parse("2026-01-01").unwrap(),
        effective_to: None,
        verified: true,
        verified_by: Some("audit fixture".into()),
        verified_at: Some(now()),
        source_note: Some("operator-verified fixture".into()),
        entries,
    }
}

fn bracket(key: Option<&str>, lower_rp: i64, upper_rp: Option<i64>, employee_bp: i64) -> RateEntry {
    RateEntry {
        key: key.map(str::to_owned),
        employee_share_bp: employee_bp,
        employer_share_bp: 0,
        wage_cap: None,
        flat_amount: None,
        multiplier_bp: None,
        lower_bound: Some(rp(lower_rp)),
        upper_bound: upper_rp.map(rp),
        hours_per_month: None,
        note: None,
    }
}

fn annual_bracket(lower_rp: i64, upper_rp: Option<i64>, rate_bp: i64) -> RateEntry {
    RateEntry {
        key: Some("bracket".into()),
        employee_share_bp: 0,
        employer_share_bp: 0,
        wage_cap: None,
        flat_amount: None,
        multiplier_bp: Some(rate_bp),
        lower_bound: Some(rp(lower_rp)),
        upper_bound: upper_rp.map(rp),
        hours_per_month: None,
        note: None,
    }
}

fn entries(kind: RateTableKind) -> Vec<RateEntry> {
    match kind {
        RateTableKind::BpjsKesehatan => vec![RateEntry::shares(None, 100, 400)],
        RateTableKind::BpjsKetenagakerjaanJht => {
            vec![RateEntry::shares(Some("normal"), 200, 370)]
        }
        RateTableKind::BpjsKetenagakerjaanJp => vec![RateEntry::shares(None, 100, 200)],
        RateTableKind::BpjsJkk => vec![RateEntry::shares(Some("class_1"), 0, 24)],
        RateTableKind::BpjsJkm => vec![RateEntry::shares(None, 0, 30)],
        RateTableKind::Pph21Ter => vec![
            bracket(None, 0, Some(10_000_000), 50),
            bracket(None, 10_000_000, Some(100_000_000), 100),
        ],
        RateTableKind::Pph21Ptkp => vec![
            RateEntry::flat(Some("personal"), rp(54_000_000)),
            RateEntry::flat(Some("dependent"), rp(4_500_000)),
        ],
        RateTableKind::OvertimePremium => vec![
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
        RateTableKind::ThrFormula => vec![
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
                key: Some("2y".into()),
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
        RateTableKind::Pph21Annual => vec![
            RateEntry {
                key: Some("occupational".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: Some(rp(6_000_000)),
                multiplier_bp: Some(500),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
            annual_bracket(0, Some(60_000_000), 500),
            annual_bracket(60_000_000, Some(250_000_000), 1_500),
            annual_bracket(250_000_000, Some(500_000_000), 2_500),
            annual_bracket(500_000_000, Some(5_000_000_000), 3_000),
            annual_bracket(5_000_000_000, None, 3_500),
        ],
        RateTableKind::SeveranceFormula => ["0y", "1y", "2y", "3y", "4y", "5y", "6y", "7y"]
            .into_iter()
            .enumerate()
            .map(|(index, key)| RateEntry {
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
            })
            .chain(std::iter::once(RateEntry {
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
            }))
            .collect(),
        RateTableKind::MinimumWage => vec![RateEntry::flat(None, rp(5_000_000))],
    }
}

fn tables() -> RateTableSet {
    let mut set = RateTableSet::default();
    for kind in [
        RateTableKind::BpjsKesehatan,
        RateTableKind::BpjsKetenagakerjaanJht,
        RateTableKind::BpjsKetenagakerjaanJp,
        RateTableKind::BpjsJkk,
        RateTableKind::BpjsJkm,
        RateTableKind::Pph21Ter,
        RateTableKind::Pph21Ptkp,
        RateTableKind::OvertimePremium,
        RateTableKind::ThrFormula,
        RateTableKind::Pph21Annual,
        RateTableKind::SeveranceFormula,
        RateTableKind::MinimumWage,
    ] {
        set.insert(table(kind, entries(kind)));
    }
    set
}

fn employee(id: EmployeeId) -> Employee {
    let mut employee = Employee::new(
        "E-001",
        "Ayu Lestari",
        "Engineer",
        "Product",
        BusinessDate::parse("2024-01-15").unwrap(),
        now(),
    );
    employee.id = id;
    employee.ptkp_status = Some("TK/0".into());
    employee.dependents = 0;
    employee.jkk_risk_class = Some(1);
    employee
}

fn input(id: EmployeeId, base_rp: i64) -> PayrollInput {
    let mut input = PayrollInput::new(id, "Ayu Lestari", rp(base_rp));
    input.working_days = 22;
    input.service_months = 30;
    input
}

#[test]
fn verified_table_with_out_of_range_entries_is_unusable() {
    let cases = [
        (
            "kes employee share 200%",
            table(
                RateTableKind::BpjsKesehatan,
                vec![RateEntry::shares(None, 20_000, 400)],
            ),
            "bpjs_kesehatan_employee",
        ),
        (
            "jp negative wage cap",
            table(
                RateTableKind::BpjsKetenagakerjaanJp,
                vec![{
                    let mut entry = RateEntry::shares(None, 100, 200);
                    entry.wage_cap = Some(Money::from_sen(-100));
                    entry
                }],
            ),
            "bpjs_jp_employee",
        ),
    ];
    for (label, replacement, field) in cases {
        let kind = replacement.kind;
        let mut set = tables();
        set.insert(replacement);
        assert!(
            !set.get(kind).unwrap().is_usable(day()),
            "{label}: a verified flag must not make out-of-range entries usable"
        );
        let inp = input(EmployeeId::new(), 10_000_000);
        let emp = employee(inp.employee_id);
        match compute_monthly_line(&inp, Some(&emp), &set, day()) {
            Ok((line, _)) => panic!(
                "{label}: expected Err(E_RATE_TABLE_UNVERIFIED), got Ok line where {field}={} net={}",
                match field {
                    "bpjs_kesehatan_employee" => line.bpjs_kesehatan_employee,
                    _ => line.bpjs_jp_employee,
                },
                line.net
            ),
            Err(error) => assert_eq!(error.code(), "E_RATE_TABLE_UNVERIFIED", "{label}"),
        }
    }
}

#[test]
fn progressive_brackets_with_gap_overlap_or_nonzero_start_are_refused() {
    let cases: [(&str, Vec<RateEntry>, i64); 3] = [
        (
            "gap 10m..20m untaxed",
            vec![
                bracket(None, 0, Some(10_000_000), 50),
                bracket(None, 20_000_000, None, 100),
            ],
            25_000_000,
        ),
        (
            "overlap double-counts 10m..20m",
            vec![
                bracket(None, 0, Some(20_000_000), 50),
                bracket(None, 10_000_000, Some(30_000_000), 100),
            ],
            25_000_000,
        ),
        (
            "first bracket does not start at zero",
            vec![bracket(None, 5_000_000, Some(10_000_000), 50)],
            10_000_000,
        ),
    ];
    for (label, rows, gross_rp) in cases {
        let table = table(RateTableKind::Pph21Ter, rows);
        match compute_pph21(&table, rp(gross_rp), Money::ZERO) {
            Ok(tax) => panic!(
                "{label}: expected Err(E_RATE_TABLE_UNVERIFIED), got Ok tax {tax} on gross {}",
                rp(gross_rp)
            ),
            Err(error) => assert_eq!(error.code(), "E_RATE_TABLE_UNVERIFIED", "{label}"),
        }
    }
}

#[test]
fn annual_brackets_with_a_gap_are_refused() {
    let inp = input(EmployeeId::new(), 10_000_000);
    let emp = employee(inp.employee_id);
    let mut line = compute_monthly_line(&inp, Some(&emp), &tables(), day())
        .unwrap()
        .0;
    line.gross = rp(600_000_000);
    line.bpjs_jht_employee = rp(12_000_000);
    line.bpjs_jp_employee = rp(6_000_000);
    line.pph21 = rp(90_000_000);
    let mut set = tables();
    set.insert(table(
        RateTableKind::Pph21Annual,
        vec![
            RateEntry {
                key: Some("occupational".into()),
                employee_share_bp: 0,
                employer_share_bp: 0,
                wage_cap: None,
                flat_amount: Some(rp(6_000_000)),
                multiplier_bp: Some(500),
                lower_bound: None,
                upper_bound: None,
                hours_per_month: None,
                note: None,
            },
            annual_bracket(0, Some(60_000_000), 500),
            annual_bracket(70_000_000, Some(250_000_000), 1_500),
            annual_bracket(250_000_000, Some(500_000_000), 2_500),
            annual_bracket(500_000_000, Some(5_000_000_000), 3_000),
            annual_bracket(5_000_000_000, None, 3_500),
        ],
    ));
    let employees = BTreeMap::from([(emp.id, emp)]);
    match reconcile_annual_pph21(2026, &[line], &employees, &set, day()) {
        Ok(report) => panic!(
            "annual gap 60m..70m: expected Err, got Ok tax_due {} (gap slab silently untaxed)",
            report.tax_due
        ),
        Err(error) => assert_eq!(error.code(), "E_RATE_TABLE_UNVERIFIED"),
    }
}

#[test]
fn keyed_ter_overlapping_brackets_are_refused() {
    let mut set = tables();
    set.insert(table(
        RateTableKind::Pph21Ter,
        vec![
            bracket(Some("A"), 0, Some(10_000_000), 100),
            bracket(Some("A"), 5_000_000, Some(20_000_000), 200),
        ],
    ));
    let inp = input(EmployeeId::new(), 7_000_000);
    let emp = employee(inp.employee_id);
    match compute_monthly_line(&inp, Some(&emp), &set, day()) {
        Ok((line, _)) => panic!(
            "overlapping TER brackets: expected Err, got Ok pph21={} gross={} (first bracket wins silently)",
            line.pph21, line.gross
        ),
        Err(error) => assert_eq!(error.code(), "E_RATE_TABLE_UNVERIFIED"),
    }
}

#[test]
fn adjustment_with_wrong_employee_or_thr_baseline_is_refused() {
    let set = tables();
    let inp_a = input(EmployeeId::new(), 12_000_000);
    let emp_a = employee(inp_a.employee_id);
    let monthly_a = compute_monthly_line(&inp_a, Some(&emp_a), &set, day())
        .unwrap()
        .0;
    let inp_b = input(EmployeeId::new(), 10_000_000);
    let emp_b = employee(inp_b.employee_id);
    let monthly_b = compute_monthly_line(&inp_b, Some(&emp_b), &set, day())
        .unwrap()
        .0;
    match compute_adjustment_line(&inp_a, Some(&emp_a), &set, day(), Some(&monthly_b)) {
        Ok((delta, _)) => panic!(
            "wrong-employee baseline: expected Err(E_ADJUSTMENT_EMPLOYEE_MISMATCH), got Ok delta gross={} net={}",
            delta.gross, delta.net
        ),
        Err(error) => assert_eq!(error.code(), "E_ADJUSTMENT_EMPLOYEE_MISMATCH"),
    }

    let thr_line = compute_thr_line(&inp_a, Some(&emp_a), &set, day())
        .unwrap()
        .0;
    assert!(thr_line.thr_months_bp.is_some());
    match compute_adjustment_line(&inp_a, Some(&emp_a), &set, day(), Some(&thr_line)) {
        Ok((delta, _)) => panic!(
            "THR baseline: expected Err(E_ADJUSTMENT_BASELINE_KIND), got Ok delta gross={} net={}; \
             monthly_a={} for reference",
            delta.gross, delta.net, monthly_a.gross
        ),
        Err(error) => assert_eq!(error.code(), "E_ADJUSTMENT_BASELINE_KIND"),
    }
}

#[test]
fn run_compute_refuses_mid_month_period_and_baseline_stamp_on_monthly() {
    let set = tables();
    let inp = input(EmployeeId::new(), 10_000_000);
    let emp = employee(inp.employee_id);
    let employees = BTreeMap::from([(emp.id, emp.clone())]);
    let mid_month = BusinessDate::parse("2026-11-15").unwrap();
    match compute_run(
        PayrollKind::Monthly,
        mid_month,
        std::slice::from_ref(&inp),
        &employees,
        &set,
        now(),
    ) {
        Ok(run) => panic!(
            "mid-month Monthly period: expected Err(E_PAYROLL_PERIOD), got Ok run period={} net={}",
            run.period, run.totals.net
        ),
        Err(error) => assert_eq!(error.code(), "E_PAYROLL_PERIOD"),
    }
    match compute_run_with_baseline(
        PayrollKind::Monthly,
        day(),
        std::slice::from_ref(&inp),
        &employees,
        &set,
        &BTreeMap::new(),
        Some(PayrollRunId::new()),
        now(),
    ) {
        Ok(run) => panic!(
            "Monthly stamped with baseline: expected Err(E_ADJUSTMENT_BASELINE_KIND), got Ok baseline={:?}",
            run.baseline_run_id
        ),
        Err(error) => assert_eq!(error.code(), "E_ADJUSTMENT_BASELINE_KIND"),
    }
    // Control: Final periods are pay dates, not month starts.
    let fin = compute_run(
        PayrollKind::Final,
        mid_month,
        std::slice::from_ref(&inp),
        &employees,
        &set,
        now(),
    )
    .unwrap();
    assert_eq!(fin.period, mid_month);
    assert_eq!(fin.status, RunStatus::Computed);
}

fn run_with(
    kind: PayrollKind,
    lines: Vec<hragents_core::payroll::PayrollLine>,
    baseline: Option<PayrollRunId>,
    totals: Option<PayrollTotals>,
) -> PayrollRun {
    let mut run = PayrollRun::new(kind, day(), now());
    run.status = RunStatus::Computed;
    run.totals = totals.unwrap_or_else(|| PayrollTotals::from_lines(&lines).unwrap());
    run.lines = lines;
    run.baseline_run_id = baseline;
    run
}

#[test]
fn approve_refuses_empty_duplicate_inconsistent_and_unbased_runs() {
    let set = tables();
    let inp = input(EmployeeId::new(), 12_000_000);
    let emp = employee(inp.employee_id);
    let valid = compute_monthly_line(&inp, Some(&emp), &set, day())
        .unwrap()
        .0;

    let mut inconsistent = valid.clone();
    inconsistent.base_salary = inconsistent
        .base_salary
        .checked_add(Money::from_sen(100))
        .unwrap();

    let cases: Vec<(&str, PayrollRun, &str)> = vec![
        (
            "empty monthly",
            run_with(PayrollKind::Monthly, vec![], None, None),
            "E_RUN_EMPTY",
        ),
        (
            "duplicate employee lines",
            run_with(
                PayrollKind::Monthly,
                vec![valid.clone(), valid.clone()],
                None,
                None,
            ),
            "E_RUN_DUPLICATE_EMPLOYEE",
        ),
        (
            "line does not reconcile",
            run_with(PayrollKind::Monthly, vec![inconsistent], None, None),
            "E_INVARIANT",
        ),
        (
            "totals do not match lines",
            run_with(
                PayrollKind::Monthly,
                vec![valid.clone()],
                None,
                Some(PayrollTotals::default()),
            ),
            "E_RUN_TOTALS",
        ),
        (
            "adjustment without baseline stamp",
            run_with(PayrollKind::Adjustment, vec![valid.clone()], None, None),
            "E_ADJUSTMENT_NO_BASELINE",
        ),
        (
            "monthly with baseline stamp",
            run_with(
                PayrollKind::Monthly,
                vec![valid.clone()],
                Some(PayrollRunId::new()),
                None,
            ),
            "E_ADJUSTMENT_BASELINE_KIND",
        ),
    ];
    let mut failures: Vec<String> = Vec::new();
    for (label, mut run, expected_code) in cases {
        match run.approve(OperatorId::new(), now()) {
            Ok(()) => failures.push(format!(
                "{label}: expected Err({expected_code}), got Ok (status={:?}, lines={})",
                run.status,
                run.lines.len()
            )),
            Err(error) if error.code() == expected_code => {}
            Err(error) => failures.push(format!(
                "{label}: expected Err({expected_code}), got Err({})",
                error.code()
            )),
        }
    }
    // Self-baselined adjustment.
    let mut self_based = run_with(
        PayrollKind::Adjustment,
        vec![valid.clone()],
        Some(PayrollRunId::new()),
        None,
    );
    self_based.baseline_run_id = Some(self_based.id);
    match self_based.approve(OperatorId::new(), now()) {
        Ok(()) => failures.push(
            "self-baselined adjustment: expected Err(E_ADJUSTMENT_CHAIN_CYCLE), got Ok".into(),
        ),
        Err(error) if error.code() == "E_ADJUSTMENT_CHAIN_CYCLE" => {}
        Err(error) => failures.push(format!(
            "self-baselined adjustment: expected E_ADJUSTMENT_CHAIN_CYCLE, got {}",
            error.code()
        )),
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    // Controls still approve.
    let mut monthly = run_with(PayrollKind::Monthly, vec![valid.clone()], None, None);
    monthly.approve(OperatorId::new(), now()).unwrap();
    assert_eq!(monthly.status, RunStatus::Approved);
    let mut adjustment = run_with(
        PayrollKind::Adjustment,
        vec![valid],
        Some(PayrollRunId::new()),
        None,
    );
    adjustment.approve(OperatorId::new(), now()).unwrap();
    assert_eq!(adjustment.status, RunStatus::Approved);
}

fn chain_link(
    run_id: PayrollRunId,
    kind: PayrollKind,
    status: RunStatus,
    baseline_run_id: Option<PayrollRunId>,
    employee_id: EmployeeId,
) -> AdjustmentChainLink {
    AdjustmentChainLink {
        run_id,
        kind,
        period: day(),
        status,
        baseline_run_id,
        employee_ids: vec![employee_id],
    }
}

#[test]
fn chain_divergent_predecessor_is_coded_divergent() {
    let employee_id = EmployeeId::new();
    let monthly = PayrollRunId::new();
    let adj1 = PayrollRunId::new();
    let adj2a = PayrollRunId::new();
    let adj2b = PayrollRunId::new();
    let links = vec![
        chain_link(
            monthly,
            PayrollKind::Monthly,
            RunStatus::Approved,
            None,
            employee_id,
        ),
        chain_link(
            adj1,
            PayrollKind::Adjustment,
            RunStatus::Approved,
            Some(monthly),
            employee_id,
        ),
        chain_link(
            adj2a,
            PayrollKind::Adjustment,
            RunStatus::Approved,
            Some(adj1),
            employee_id,
        ),
        chain_link(
            adj2b,
            PayrollKind::Adjustment,
            RunStatus::Approved,
            Some(adj1),
            employee_id,
        ),
    ];
    let error = validate_adjustment_chain(&links, employee_id).unwrap_err();
    assert_eq!(
        error.code(),
        "E_ADJUSTMENT_CHAIN_DIVERGENT",
        "two adjustments onto adj1 must be divergent, not merely mis-ordered: {error}"
    );
}

#[test]
fn effective_baseline_rejects_compensating_inconsistent_deltas() {
    let set = tables();
    let base = input(EmployeeId::new(), 12_000_000);
    let emp = employee(base.employee_id);
    let monthly = compute_monthly_line(&base, Some(&emp), &set, day())
        .unwrap()
        .0;

    let mut corrected1 = base.clone();
    corrected1.bonus = rp(1_500_000);
    let adj1 = compute_adjustment_line(&corrected1, Some(&emp), &set, day(), Some(&monthly))
        .unwrap()
        .0;
    let effective1 = effective_baseline_line(&monthly, &[&adj1]).unwrap();

    let mut corrected2 = corrected1.clone();
    corrected2.additional_allowance = rp(700_000);
    let adj2 = compute_adjustment_line(&corrected2, Some(&emp), &set, day(), Some(&effective1))
        .unwrap()
        .0;

    // Control: untampered chain telescopes to corrected2.
    let summed = effective_baseline_line(&monthly, &[&adj1, &adj2]).unwrap();
    let expected = compute_monthly_line(&corrected2, Some(&emp), &set, day())
        .unwrap()
        .0;
    assert_eq!(summed, expected);

    // Tamper gross on each delta by cancelling amounts: the sum still
    // reconciles, but neither delta does.
    let mut adj1_bad = adj1.clone();
    adj1_bad.gross = adj1_bad.gross.checked_add(Money::from_sen(100)).unwrap();
    let mut adj2_bad = adj2.clone();
    adj2_bad.gross = adj2_bad.gross.checked_sub(Money::from_sen(100)).unwrap();
    match effective_baseline_line(&monthly, &[&adj1_bad, &adj2_bad]) {
        Ok(line) => panic!(
            "compensating inconsistent deltas: expected Err, got Ok effective gross={} net={} \
             (tampered deltas cancel in the sum but fail individually)",
            line.gross, line.net
        ),
        Err(error) => assert_eq!(error.code(), "E_INVARIANT"),
    }
}

#[test]
fn final_settlement_allows_negative_intermediate_monthly_net() {
    let set = tables();
    let mut inp = input(EmployeeId::new(), 5_000_000);
    inp.other_deductions = rp(6_000_000);
    inp.severance_pay = rp(10_000_000);
    let emp = employee(inp.employee_id);
    // Control: the same figures as a plain monthly line cannot pay.
    assert!(compute_monthly_line(&inp, Some(&emp), &set, day()).is_err());
    match compute_final_line(&inp, Some(&emp), &set, day()) {
        Ok((line, anomalies)) => {
            assert_eq!(line.severance_pay, rp(10_000_000));
            assert_eq!(line.gross, rp(15_000_000));
            // BPJS employee 200,000 + TER legacy 2,500 + other 6,000,000.
            assert_eq!(line.total_deductions, rp(6_202_500));
            assert_eq!(line.net, rp(8_797_500));
            line.check_invariants().unwrap();
            assert!(
                anomalies.iter().all(|a| a.code != "negative_net"),
                "final net is positive; intermediate negative_net must not block: {anomalies:?}"
            );
        }
        Err(error) => panic!(
            "final settlement with severance covering a negative monthly subtotal: \
             expected Ok(net=8797500 rupiah), got Err({}): {error}",
            error.code()
        ),
    }
}

#[test]
fn content_hash_ignores_anomaly_order_for_same_code_and_employee() {
    let employee_id = EmployeeId::new();
    let make = |details: [&str; 2]| {
        let mut run = PayrollRun::new(PayrollKind::Monthly, day(), now());
        run.anomalies = details
            .into_iter()
            .map(|detail| PayrollAnomaly::error("x", Some(employee_id), detail))
            .collect();
        run
    };
    let first = make(["b detail", "a detail"]);
    let second = make(["a detail", "b detail"]);
    assert_eq!(
        first.content_hash(),
        second.content_hash(),
        "same anomaly set in different order must hash identically"
    );
}

#[test]
fn recompute_is_idempotent_and_input_order_does_not_change_hash() {
    let set = tables();
    let inp_a = input(EmployeeId::new(), 10_000_000);
    let inp_b = input(EmployeeId::new(), 8_000_000);
    let employees = BTreeMap::from([
        (inp_a.employee_id, employee(inp_a.employee_id)),
        (inp_b.employee_id, employee(inp_b.employee_id)),
    ]);
    let first = compute_run(
        PayrollKind::Monthly,
        day(),
        &[inp_a.clone(), inp_b.clone()],
        &employees,
        &set,
        now(),
    )
    .unwrap();
    let second = compute_run(
        PayrollKind::Monthly,
        day(),
        &[inp_a.clone(), inp_b.clone()],
        &employees,
        &set,
        now(),
    )
    .unwrap();
    assert_eq!(first.lines, second.lines);
    assert_eq!(first.totals, second.totals);
    assert_eq!(first.content_hash(), second.content_hash());

    let reversed = compute_run(
        PayrollKind::Monthly,
        day(),
        &[inp_b, inp_a],
        &employees,
        &set,
        now(),
    )
    .unwrap();
    assert_eq!(reversed.totals, first.totals);
    assert_eq!(reversed.content_hash(), first.content_hash());
}

#[test]
fn duplicate_inputs_are_refused() {
    let set = tables();
    let inp = input(EmployeeId::new(), 10_000_000);
    let employees = BTreeMap::from([(inp.employee_id, employee(inp.employee_id))]);
    let error = compute_run(
        PayrollKind::Monthly,
        day(),
        &[inp.clone(), inp],
        &employees,
        &set,
        now(),
    )
    .unwrap_err();
    assert_eq!(error.code(), "E_PAYROLL_DUPLICATE");
}

#[test]
fn huge_inputs_overflow_as_coded_errors_not_panics() {
    let set = tables();
    let mut wage_overflow = input(EmployeeId::new(), 5_000_000);
    wage_overflow.base_salary = Money::from_sen(i64::MAX);
    wage_overflow.fixed_allowances = Money::from_sen(1);
    let emp = employee(wage_overflow.employee_id);
    let error = compute_monthly_line(&wage_overflow, Some(&emp), &set, day()).unwrap_err();
    assert_eq!(error.code(), "E_MONEY");

    let mut gross_overflow = input(EmployeeId::new(), 10_000_000);
    gross_overflow.bonus = Money::from_sen(i64::MAX);
    let emp = employee(gross_overflow.employee_id);
    let error = compute_monthly_line(&gross_overflow, Some(&emp), &set, day()).unwrap_err();
    assert_eq!(error.code(), "E_MONEY");
}

#[test]
fn annual_at_bracket_threshold_and_single_month_year_edge() {
    let set = tables();
    let inp = input(EmployeeId::new(), 10_000_000);
    let emp = employee(inp.employee_id);
    let employees = BTreeMap::from([(emp.id, emp.clone())]);
    let base_line = compute_monthly_line(&inp, Some(&emp), &set, day())
        .unwrap()
        .0;

    // Taxable exactly at the 60m first-bracket top:
    // gross 120m - occupational 6m (capped) - PTKP 54m = 60m.
    let mut threshold = base_line.clone();
    threshold.gross = rp(120_000_000);
    threshold.bpjs_jht_employee = Money::ZERO;
    threshold.bpjs_jp_employee = Money::ZERO;
    threshold.pph21 = Money::ZERO;
    let report = reconcile_annual_pph21(2026, &[threshold], &employees, &set, day()).unwrap();
    let row = &report.lines[0];
    assert_eq!(row.taxable, rp(60_000_000));
    assert_eq!(
        row.tax_due,
        rp(3_000_000),
        "5% of the first 60m bracket only"
    );

    // One monthly line in the year (mid-year joiner): full annual PTKP
    // still applies as an annual exemption; no tax is due on 10m gross.
    let mut single = base_line;
    single.gross = rp(10_000_000);
    single.bpjs_jht_employee = rp(200_000);
    single.bpjs_jp_employee = rp(100_000);
    single.pph21 = rp(150_000);
    let report = reconcile_annual_pph21(2026, &[single], &employees, &set, day()).unwrap();
    let row = &report.lines[0];
    assert_eq!(row.ptkp, rp(54_000_000));
    assert_eq!(row.taxable, Money::ZERO);
    assert_eq!(row.tax_due, Money::ZERO);
    assert_eq!(row.over_withheld, rp(150_000));
}

#[test]
fn thr_with_zero_service_months_pays_zero() {
    let set = tables();
    let mut inp = input(EmployeeId::new(), 10_000_000);
    inp.service_months = 0;
    let emp = employee(inp.employee_id);
    let (line, _anomalies) = compute_thr_line(&inp, Some(&emp), &set, day()).unwrap();
    assert_eq!(line.gross, Money::ZERO);
    assert_eq!(line.net, Money::ZERO);
    line.check_invariants().unwrap();
}

#[test]
fn anomaly_severity_ordering_is_stable_for_hash_inputs() {
    // Guard for the content_hash tie-break fields used in payroll.rs.
    assert!(Severity::Info < Severity::Warning);
    assert!(Severity::Warning < Severity::Error);
    let _ = PayrollAnomaly::warning("x", None, "detail");
}
