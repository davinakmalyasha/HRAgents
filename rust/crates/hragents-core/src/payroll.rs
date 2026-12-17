use crate::error::{DomainError, DomainResult};
use crate::ids::{EmployeeId, LoanId, OperatorId, PayrollRunId, RateTableId};
use crate::money::Money;
use crate::people::Employee;
use crate::statutory::canonical_json_hash;
use crate::time::{BusinessDate, UtcInstant};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RateTableKind {
    BpjsKesehatan,
    BpjsKetenagakerjaanJht,
    BpjsKetenagakerjaanJp,
    BpjsJkk,
    BpjsJkm,
    Pph21Ter,
    Pph21Ptkp,
    Pph21Annual,
    OvertimePremium,
    ThrFormula,
    SeveranceFormula,
    MinimumWage,
}

impl RateTableKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BpjsKesehatan => "bpjs_kesehatan",
            Self::BpjsKetenagakerjaanJht => "bpjs_ketenagakerjaan_jht",
            Self::BpjsKetenagakerjaanJp => "bpjs_ketenagakerjaan_jp",
            Self::BpjsJkk => "bpjs_jkk",
            Self::BpjsJkm => "bpjs_jkm",
            Self::Pph21Ter => "pph21_ter",
            Self::Pph21Ptkp => "pph21_ptkp",
            Self::Pph21Annual => "pph21_annual",
            Self::OvertimePremium => "overtime_premium",
            Self::ThrFormula => "thr_formula",
            Self::SeveranceFormula => "severance_formula",
            Self::MinimumWage => "minimum_wage",
        }
    }

    /// Statutory tables that every monthly run must have, verified, before it
    /// can compute. A missing table blocks; there is no fallback constant.
    pub const REQUIRED_MONTHLY: [Self; 7] = [
        Self::BpjsKesehatan,
        Self::BpjsKetenagakerjaanJht,
        Self::BpjsKetenagakerjaanJp,
        Self::BpjsJkk,
        Self::BpjsJkm,
        Self::Pph21Ter,
        Self::Pph21Ptkp,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RateEntry {
    pub key: Option<String>,
    pub employee_share_bp: i64,
    pub employer_share_bp: i64,
    pub wage_cap: Option<Money>,
    pub flat_amount: Option<Money>,
    pub multiplier_bp: Option<i64>,
    pub lower_bound: Option<Money>,
    pub upper_bound: Option<Money>,
    pub hours_per_month: Option<i64>,
    pub note: Option<String>,
}

impl RateEntry {
    pub fn flat(key: Option<&str>, amount: Money) -> Self {
        Self {
            key: key.map(str::to_owned),
            employee_share_bp: 0,
            employer_share_bp: 0,
            wage_cap: None,
            flat_amount: Some(amount),
            multiplier_bp: None,
            lower_bound: None,
            upper_bound: None,
            hours_per_month: None,
            note: None,
        }
    }

    pub fn shares(key: Option<&str>, employee_bp: i64, employer_bp: i64) -> Self {
        Self {
            key: key.map(str::to_owned),
            employee_share_bp: employee_bp,
            employer_share_bp: employer_bp,
            wage_cap: None,
            flat_amount: None,
            multiplier_bp: None,
            lower_bound: None,
            upper_bound: None,
            hours_per_month: None,
            note: None,
        }
    }

    pub fn validate(&self) -> DomainResult<()> {
        for share in [self.employee_share_bp, self.employer_share_bp] {
            if !(0..=10_000).contains(&share) {
                return Err(DomainError::validation(
                    "E_RATE_SHARE",
                    "a contribution share is a basis-point value between 0 and 10000",
                ));
            }
        }
        if let Some(cap) = self.wage_cap
            && cap.is_negative()
        {
            return Err(DomainError::validation(
                "E_RATE_CAP",
                "a wage cap cannot be negative",
            ));
        }
        if let Some(flat) = self.flat_amount
            && flat.is_negative()
        {
            return Err(DomainError::validation(
                "E_RATE_FLAT",
                "a flat amount cannot be negative",
            ));
        }
        if let Some(multiplier) = self.multiplier_bp
            && !(0..=100_000).contains(&multiplier)
        {
            return Err(DomainError::validation(
                "E_RATE_MULTIPLIER",
                "a multiplier must be between 0 and 100000 bp",
            ));
        }
        if let Some(hours) = self.hours_per_month
            && !(1..=744).contains(&hours)
        {
            return Err(DomainError::validation(
                "E_RATE_HOURS",
                "hours_per_month must be between 1 and 744",
            ));
        }
        for (name, bound) in [
            ("lower bound", self.lower_bound),
            ("upper bound", self.upper_bound),
        ] {
            if let Some(bound) = bound
                && bound.is_negative()
            {
                return Err(DomainError::validation(
                    "E_RATE_BOUND",
                    format!("a {name} cannot be negative"),
                ));
            }
        }
        if let (Some(lower), Some(upper)) = (self.lower_bound, self.upper_bound)
            && upper < lower
        {
            return Err(DomainError::validation(
                "E_RATE_BOUNDS",
                "an upper bound cannot precede its lower bound",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RateTable {
    pub id: RateTableId,
    pub kind: RateTableKind,
    pub effective_from: BusinessDate,
    pub effective_to: Option<BusinessDate>,
    pub verified: bool,
    pub verified_by: Option<String>,
    pub verified_at: Option<UtcInstant>,
    pub source_note: Option<String>,
    pub entries: Vec<RateEntry>,
}

impl RateTable {
    /// Hash only the semantic table content. IDs and operator verification
    /// metadata are deliberately excluded so re-verification does not
    /// invalidate a review, while editing a rate, key, or effective date does.
    pub fn content_hash(&self) -> String {
        #[derive(Serialize)]
        struct TableContent {
            kind: RateTableKind,
            effective_from: BusinessDate,
            effective_to: Option<BusinessDate>,
            entries: Vec<serde_json::Value>,
        }

        let mut entries: Vec<serde_json::Value> = self
            .entries
            .iter()
            .map(|entry| serde_json::to_value(entry).expect("rate entry must serialize"))
            .collect();
        entries.sort_by_cached_key(|entry| serde_json::to_string(entry).unwrap_or_default());
        canonical_json_hash(&TableContent {
            kind: self.kind,
            effective_from: self.effective_from,
            effective_to: self.effective_to,
            entries,
        })
    }

    pub fn is_effective_on(&self, date: BusinessDate) -> bool {
        self.effective_from <= date && self.effective_to.is_none_or(|end| date <= end)
    }

    pub fn is_usable(&self, date: BusinessDate) -> bool {
        // The verified flag alone must not paper over out-of-range entries
        // (a share above 100%, a negative cap): stored or legacy tables
        // that bypassed `verify` still in the set gate every compute.
        self.verified
            && self.is_effective_on(date)
            && !self.entries.is_empty()
            && self.entries.iter().all(|entry| entry.validate().is_ok())
    }

    pub fn verify(
        &mut self,
        by: impl Into<String>,
        source_note: &str,
        now: UtcInstant,
    ) -> DomainResult<()> {
        if source_note.trim().len() < 5 {
            return Err(DomainError::validation(
                "E_RATE_SOURCE",
                "verifying a statutory table requires a source note",
            ));
        }
        for entry in &self.entries {
            entry.validate()?;
        }
        self.verified = true;
        self.verified_by = Some(by.into());
        self.verified_at = Some(now);
        self.source_note = Some(source_note.trim().to_owned());
        Ok(())
    }

    pub fn entry(&self, key: Option<&str>) -> Option<&RateEntry> {
        match key {
            Some(key) => self
                .entries
                .iter()
                .find(|entry| entry.key.as_deref() == Some(key)),
            None => self.entries.first(),
        }
    }

    pub fn is_keyed(&self) -> bool {
        self.entries.iter().any(|entry| entry.key.is_some())
    }
}

#[derive(Debug, Clone, Default)]
pub struct RateTableSet {
    tables: BTreeMap<RateTableKind, RateTable>,
}

impl RateTableSet {
    pub fn insert(&mut self, table: RateTable) {
        self.tables.insert(table.kind, table);
    }

    pub fn get(&self, kind: RateTableKind) -> Option<&RateTable> {
        self.tables.get(&kind)
    }

    /// Every required table must be present, verified, effective, and non-empty.
    pub fn require_monthly(&self, on: BusinessDate) -> DomainResult<()> {
        let mut missing = Vec::new();
        for kind in RateTableKind::REQUIRED_MONTHLY {
            match self.tables.get(&kind) {
                Some(table) if table.is_usable(on) => {}
                Some(table) if !table.verified => {
                    missing.push(format!("{} (unverified)", kind.as_str()))
                }
                Some(_) => missing.push(format!("{} (not effective on {on})", kind.as_str())),
                None => missing.push(kind.as_str().to_owned()),
            }
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(DomainError::RateTableUnverified {
                message: format!(
                    "payroll cannot compute without verified statutory tables: {}",
                    missing.join(", ")
                ),
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PayrollKind {
    Monthly,
    Thr,
    Final,
    Adjustment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Draft,
    Computed,
    Approved,
    Cancelled,
    Superseded,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PayrollAnomaly {
    pub code: String,
    pub severity: Severity,
    pub employee_id: Option<EmployeeId>,
    pub detail: String,
}

impl PayrollAnomaly {
    pub fn error(
        code: impl Into<String>,
        employee_id: Option<EmployeeId>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            employee_id,
            detail: detail.into(),
        }
    }

    pub fn warning(
        code: impl Into<String>,
        employee_id: Option<EmployeeId>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Warning,
            employee_id,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PayrollInput {
    pub employee_id: EmployeeId,
    pub employee_name: String,
    pub base_salary: Money,
    pub fixed_allowances: Money,
    pub variable_allowances: Money,
    /// One-period variable pay confirmed by the operator. Unlike
    /// `variable_allowances` (a standing compensation term), this is an input
    /// to a single run.
    #[serde(default)]
    pub additional_allowance: Money,
    pub overtime_minutes: i64,
    pub absence_days: u32,
    /// Extra half-day of unpaid absence. `absence_days * 2 + absence_half_days`
    /// is the exact deduction in half-days.
    #[serde(default)]
    pub absence_half_days: u32,
    pub working_days: u32,
    pub bonus: Money,
    pub other_deductions: Money,
    pub loan_deduction: Money,
    pub service_months: u32,
    /// Whether absence prorates THR. Defaults to false: THR is service-month
    /// based, and any absence policy is an explicit operator decision.
    #[serde(default)]
    pub thr_absence_proration: bool,
    pub severance_pay: Money,
    pub unused_leave_days_x2: i32,
    pub leave_payout_per_day: Money,
    /// Divisor used when `leave_payout_per_day` is left to the server. A
    /// monthly-wage / 30 default is common, but the value is recorded per run
    /// so it can be reviewed rather than assumed silently.
    #[serde(default = "default_leave_divisor")]
    pub leave_payout_divisor_days: u32,
    /// Whether this THR run withholds PPh 21 at the TER rate. Deferring is an
    /// explicit policy choice and is reconciled annually.
    #[serde(default)]
    pub thr_pph21_withhold: bool,
    pub note: Option<String>,
}

const fn default_leave_divisor() -> u32 {
    30
}

impl PayrollInput {
    pub fn new(
        employee_id: EmployeeId,
        employee_name: impl Into<String>,
        base_salary: Money,
    ) -> Self {
        Self {
            employee_id,
            employee_name: employee_name.into(),
            base_salary,
            fixed_allowances: Money::ZERO,
            variable_allowances: Money::ZERO,
            additional_allowance: Money::ZERO,
            overtime_minutes: 0,
            absence_days: 0,
            absence_half_days: 0,
            working_days: 22,
            bonus: Money::ZERO,
            other_deductions: Money::ZERO,
            loan_deduction: Money::ZERO,
            service_months: 0,
            thr_absence_proration: false,
            severance_pay: Money::ZERO,
            unused_leave_days_x2: 0,
            leave_payout_per_day: Money::ZERO,
            leave_payout_divisor_days: default_leave_divisor(),
            thr_pph21_withhold: true,
            note: None,
        }
    }

    pub fn validate(&self) -> DomainResult<()> {
        if self.working_days == 0 {
            return Err(DomainError::validation(
                "E_WORKING_DAYS",
                "the period must have at least one working day",
            ));
        }
        if self.absence_days > self.working_days {
            return Err(DomainError::validation(
                "E_ABSENCE_DAYS",
                "absence days cannot exceed the working days in the period",
            ));
        }
        if self.absence_half_days > 1 {
            return Err(DomainError::validation(
                "E_ABSENCE_HALF_DAYS",
                "absence half-days must be zero or one",
            ));
        }
        let absence_x2 = i64::from(self.absence_days) * 2 + i64::from(self.absence_half_days);
        if absence_x2 > i64::from(self.working_days) * 2 {
            return Err(DomainError::validation(
                "E_ABSENCE_DAYS",
                "absence cannot exceed the working days in the period",
            ));
        }
        for (name, amount) in [
            ("base salary", self.base_salary),
            ("fixed allowances", self.fixed_allowances),
            ("variable allowances", self.variable_allowances),
            ("additional allowance", self.additional_allowance),
            ("bonus", self.bonus),
            ("other deductions", self.other_deductions),
            ("loan deduction", self.loan_deduction),
            ("severance", self.severance_pay),
            ("leave payout", self.leave_payout_per_day),
        ] {
            if amount.is_negative() {
                return Err(DomainError::validation(
                    "E_NEGATIVE_INPUT",
                    format!("{name} cannot be negative"),
                ));
            }
        }
        if self.overtime_minutes < 0 {
            return Err(DomainError::validation(
                "E_OVERTIME",
                "overtime minutes cannot be negative",
            ));
        }
        // 31 days × 24h: anything beyond a full month of minutes is a data
        // error, and capping here also keeps the premium multiplication far
        // from i64 overflow (the computation uses i128 regardless).
        if self.overtime_minutes > 44_640 {
            return Err(DomainError::validation(
                "E_OVERTIME",
                "overtime minutes cannot exceed 44,640 (31 days) in one period",
            ));
        }
        if self.unused_leave_days_x2 < 0 {
            return Err(DomainError::validation(
                "E_LEAVE_DAYS",
                "unused leave days cannot be negative; a negative value would silently reduce gross pay",
            ));
        }
        if self.leave_payout_divisor_days == 0 {
            return Err(DomainError::validation(
                "E_LEAVE_DIVISOR",
                "the leave-payout divisor must be at least one day",
            ));
        }
        Ok(())
    }
}

/// The exact one-period figures a named operator entered for a line. This is
/// recorded with the run so the signed result can be reconstructed without
/// trusting a client-side payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PayrollOperatorInput {
    pub employee_id: Option<EmployeeId>,
    #[serde(default)]
    pub bonus: Money,
    #[serde(default)]
    pub additional_allowance: Money,
    #[serde(default)]
    pub other_deductions: Money,
    #[serde(default)]
    pub loan_deduction: Money,
    #[serde(default)]
    pub loan_id: Option<LoanId>,
    #[serde(default)]
    pub severance_pay: Money,
    #[serde(default)]
    pub unused_leave_days_x2: i32,
    #[serde(default)]
    pub leave_payout_per_day: Money,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PayrollLine {
    pub employee_id: EmployeeId,
    pub employee_name: String,
    pub base_salary: Money,
    pub allowances: Money,
    pub overtime_pay: Money,
    pub bonus: Money,
    #[serde(default)]
    pub additional_allowance: Money,
    pub gross: Money,
    pub bpjs_kesehatan_employee: Money,
    pub bpjs_jht_employee: Money,
    pub bpjs_jp_employee: Money,
    pub pph21: Money,
    pub other_deductions: Money,
    #[serde(default)]
    pub loan_deduction: Money,
    pub total_deductions: Money,
    pub net: Money,
    pub bpjs_kesehatan_employer: Money,
    pub bpjs_jht_employer: Money,
    pub bpjs_jp_employer: Money,
    pub bpjs_jkk_employer: Money,
    pub bpjs_jkm_employer: Money,
    pub employer_cost: Money,
    pub thr_months_bp: Option<i64>,
    pub severance_pay: Money,
    pub leave_payout: Money,
    pub notes: Vec<String>,
}

impl PayrollLine {
    /// Fails if the line cannot be reconciled by hand. This is the last line of
    /// defence before a number reaches a bank file or a payslip.
    pub fn check_invariants(&self) -> DomainResult<()> {
        let earnings = Money::sum([
            self.base_salary,
            self.allowances,
            self.overtime_pay,
            self.bonus,
            self.additional_allowance,
            self.severance_pay,
            self.leave_payout,
        ])?;
        if earnings != self.gross {
            return Err(DomainError::invariant(format!(
                "gross {} does not equal the sum of earnings {}",
                self.gross, earnings
            )));
        }
        let deductions = Money::sum([
            self.bpjs_kesehatan_employee,
            self.bpjs_jht_employee,
            self.bpjs_jp_employee,
            self.pph21,
            self.other_deductions,
            self.loan_deduction,
        ])?;
        if deductions != self.total_deductions {
            return Err(DomainError::invariant(format!(
                "total deductions {} do not equal the sum of components {}",
                self.total_deductions, deductions
            )));
        }
        if self.gross.checked_sub(self.total_deductions)? != self.net {
            return Err(DomainError::invariant(
                "net pay does not equal gross minus deductions",
            ));
        }
        if self.net.is_negative() {
            return Err(DomainError::invariant("net pay is negative"));
        }
        let employer = Money::sum([
            self.bpjs_kesehatan_employer,
            self.bpjs_jht_employer,
            self.bpjs_jp_employer,
            self.bpjs_jkk_employer,
            self.bpjs_jkm_employer,
        ])?;
        if employer != self.employer_cost {
            return Err(DomainError::invariant(
                "employer cost does not equal the sum of employer shares",
            ));
        }
        Ok(())
    }

    /// Delta-line invariants for Adjustment runs: identical sum
    /// identities to `check_invariants`, except a negative net is the
    /// legitimate clawback case (corrected pay is LOWER than what was
    /// already paid) and must not fail reconciliation.
    pub fn check_delta_invariants(&self) -> DomainResult<()> {
        let earnings = Money::sum([
            self.base_salary,
            self.allowances,
            self.overtime_pay,
            self.bonus,
            self.additional_allowance,
            self.severance_pay,
            self.leave_payout,
        ])?;
        if earnings != self.gross {
            return Err(DomainError::invariant(format!(
                "delta gross {} does not equal the sum of earnings {}",
                self.gross, earnings
            )));
        }
        let deductions = Money::sum([
            self.bpjs_kesehatan_employee,
            self.bpjs_jht_employee,
            self.bpjs_jp_employee,
            self.pph21,
            self.other_deductions,
            self.loan_deduction,
        ])?;
        if deductions != self.total_deductions {
            return Err(DomainError::invariant(format!(
                "delta total deductions {} do not equal the sum of components {}",
                self.total_deductions, deductions
            )));
        }
        if self.gross.checked_sub(self.total_deductions)? != self.net {
            return Err(DomainError::invariant(
                "delta net pay does not equal gross minus deductions",
            ));
        }
        let employer = Money::sum([
            self.bpjs_kesehatan_employer,
            self.bpjs_jht_employer,
            self.bpjs_jp_employer,
            self.bpjs_jkk_employer,
            self.bpjs_jkm_employer,
        ])?;
        if employer != self.employer_cost {
            return Err(DomainError::invariant(
                "delta employer cost does not equal the sum of employer shares",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PayrollTotals {
    pub employees: usize,
    pub gross: Money,
    pub net: Money,
    pub employee_deductions: Money,
    pub employer_cost: Money,
    pub pph21: Money,
}

impl PayrollTotals {
    pub fn from_lines(lines: &[PayrollLine]) -> DomainResult<Self> {
        Ok(Self {
            employees: lines.len(),
            gross: Money::sum(lines.iter().map(|line| line.gross))?,
            net: Money::sum(lines.iter().map(|line| line.net))?,
            employee_deductions: Money::sum(lines.iter().map(|line| line.total_deductions))?,
            employer_cost: Money::sum(lines.iter().map(|line| line.employer_cost))?,
            pph21: Money::sum(lines.iter().map(|line| line.pph21))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PayrollRun {
    pub id: PayrollRunId,
    pub kind: PayrollKind,
    pub period: BusinessDate,
    pub status: RunStatus,
    pub lines: Vec<PayrollLine>,
    pub anomalies: Vec<PayrollAnomaly>,
    pub totals: PayrollTotals,
    pub rate_table_ids: Vec<RateTableId>,
    #[serde(default)]
    pub operator_inputs: Vec<PayrollOperatorInput>,
    pub created_at: UtcInstant,
    pub computed_at: Option<UtcInstant>,
    pub approved_at: Option<UtcInstant>,
    pub approved_by: Option<OperatorId>,
    /// Named operator who computed the run. Approval enforces maker–checker
    /// separation of duties against this field when a second active
    /// operator exists. `#[serde(default)]` keeps older serialized runs
    /// readable; the store column is nullable for the same reason.
    #[serde(default)]
    pub computed_by: Option<OperatorId>,
    /// Adjustment runs only: the approved Monthly run this delta
    /// corrects. `#[serde(default)]` keeps older serialized runs
    /// readable; the store column is nullable for the same reason.
    #[serde(default)]
    pub baseline_run_id: Option<PayrollRunId>,
    pub supersede_reason: Option<String>,
}

impl PayrollRun {
    pub fn new(kind: PayrollKind, period: BusinessDate, now: UtcInstant) -> Self {
        Self {
            id: PayrollRunId::new(),
            kind,
            period,
            status: RunStatus::Draft,
            lines: Vec::new(),
            anomalies: Vec::new(),
            totals: PayrollTotals::default(),
            rate_table_ids: Vec::new(),
            operator_inputs: Vec::new(),
            created_at: now,
            computed_at: None,
            approved_at: None,
            approved_by: None,
            computed_by: None,
            baseline_run_id: None,
            supersede_reason: None,
        }
    }

    /// Hash the payable content, excluding mutable workflow metadata. A final
    /// run review is bound to this value, so recomputing or editing any line,
    /// input, table reference, or total invalidates the review.
    pub fn content_hash(&self) -> String {
        #[derive(Serialize)]
        struct RunContent {
            kind: PayrollKind,
            period: BusinessDate,
            lines: Vec<PayrollLine>,
            anomalies: Vec<PayrollAnomaly>,
            totals: PayrollTotals,
            rate_table_ids: Vec<RateTableId>,
            operator_inputs: Vec<PayrollOperatorInput>,
            baseline_run_id: Option<PayrollRunId>,
        }

        let mut lines = self.lines.clone();
        lines.sort_by_key(|line| line.employee_id.to_string());
        let mut anomalies = self.anomalies.clone();
        anomalies.sort_by(|left, right| {
            (
                left.code.as_str(),
                left.employee_id.map(|id| id.to_string()),
                left.severity,
                left.detail.as_str(),
            )
                .cmp(&(
                    right.code.as_str(),
                    right.employee_id.map(|id| id.to_string()),
                    right.severity,
                    right.detail.as_str(),
                ))
        });
        let mut table_ids = self.rate_table_ids.clone();
        table_ids.sort_by_key(|id| id.to_string());
        let mut inputs = self.operator_inputs.clone();
        inputs.sort_by_key(|input| input.employee_id.map(|id| id.to_string()));
        canonical_json_hash(&RunContent {
            kind: self.kind,
            period: self.period,
            lines,
            anomalies,
            totals: self.totals.clone(),
            rate_table_ids: table_ids,
            operator_inputs: inputs,
            baseline_run_id: self.baseline_run_id,
        })
    }

    pub fn has_blocking_anomalies(&self) -> bool {
        self.anomalies
            .iter()
            .any(|anomaly| anomaly.severity == Severity::Error)
    }

    pub fn blocking_count(&self) -> usize {
        self.anomalies
            .iter()
            .filter(|anomaly| anomaly.severity == Severity::Error)
            .count()
    }

    /// Sign-off requires a computed run, no blocking anomaly, and a fresh
    /// re-authentication enforced by the command layer before this is called.
    /// The payable content is re-validated here as the last line of defence:
    /// a run whose lines were edited, duplicated, or un-stamped after
    /// compute must not become approved on the strength of its status alone.
    pub fn approve(&mut self, operator_id: OperatorId, now: UtcInstant) -> DomainResult<()> {
        if self.status != RunStatus::Computed {
            return Err(DomainError::conflict(
                "E_RUN_NOT_COMPUTED",
                "only a computed run can be approved",
            ));
        }
        if self.has_blocking_anomalies() {
            return Err(DomainError::conflict(
                "E_RUN_BLOCKING_ANOMALIES",
                format!(
                    "{} blocking anomaly(ies) must be resolved before sign-off",
                    self.blocking_count()
                ),
            ));
        }
        if self.lines.is_empty() {
            return Err(DomainError::conflict(
                "E_RUN_EMPTY",
                "a payroll run with no lines cannot be approved",
            ));
        }
        let mut seen_employees = BTreeSet::new();
        for line in &self.lines {
            if !seen_employees.insert(line.employee_id) {
                return Err(DomainError::conflict(
                    "E_RUN_DUPLICATE_EMPLOYEE",
                    format!(
                        "employee {} appears more than once in this run",
                        line.employee_id
                    ),
                ));
            }
            match self.kind {
                PayrollKind::Adjustment => line.check_delta_invariants()?,
                _ => line.check_invariants()?,
            }
        }
        match (self.kind, self.baseline_run_id) {
            (PayrollKind::Adjustment, None) => {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_NO_BASELINE",
                    "an adjustment run without a stamped baseline predecessor cannot be approved",
                ));
            }
            (PayrollKind::Adjustment, Some(baseline)) if baseline == self.id => {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_CYCLE",
                    "an adjustment run cannot be its own baseline",
                ));
            }
            (PayrollKind::Adjustment, Some(_)) => {}
            (_, Some(_)) => {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_BASELINE_KIND",
                    "only an adjustment run may carry a baseline predecessor stamp",
                ));
            }
            (_, None) => {}
        }
        if PayrollTotals::from_lines(&self.lines)? != self.totals {
            return Err(DomainError::conflict(
                "E_RUN_TOTALS",
                "run totals do not match the sum of its lines; recompute before sign-off",
            ));
        }
        self.status = RunStatus::Approved;
        self.approved_at = Some(now);
        self.approved_by = Some(operator_id);
        Ok(())
    }

    pub fn supersede(&mut self, reason: &str) -> DomainResult<()> {
        if reason.trim().len() < 5 {
            return Err(DomainError::validation(
                "E_SUPERSEDE_REASON",
                "superseding a payroll run needs a reason",
            ));
        }
        if self.status == RunStatus::Superseded {
            return Err(DomainError::conflict(
                "E_ALREADY_SUPERSEDED",
                "this run has already been superseded",
            ));
        }
        self.status = RunStatus::Superseded;
        self.supersede_reason = Some(reason.trim().to_owned());
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnnualTaxLine {
    pub employee_id: EmployeeId,
    pub employee_name: String,
    pub gross: Money,
    pub employee_jht: Money,
    pub employee_jp: Money,
    pub occupational_allowance: Money,
    pub ptkp: Money,
    pub taxable: Money,
    pub tax_due: Money,
    pub withheld: Money,
    /// Positive means more tax was withheld than the annual liability.
    pub over_withheld: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnnualTaxReconciliation {
    pub year: i32,
    pub lines: Vec<AnnualTaxLine>,
    pub gross: Money,
    pub withheld: Money,
    pub tax_due: Money,
    pub over_withheld: Money,
}

impl AnnualTaxReconciliation {
    pub fn content_hash(&self) -> String {
        #[derive(Serialize)]
        struct AnnualContent {
            year: i32,
            lines: Vec<AnnualTaxLine>,
            gross: Money,
            withheld: Money,
            tax_due: Money,
            over_withheld: Money,
        }

        let mut lines = self.lines.clone();
        lines.sort_by_key(|line| line.employee_id.to_string());
        canonical_json_hash(&AnnualContent {
            year: self.year,
            lines,
            gross: self.gross,
            withheld: self.withheld,
            tax_due: self.tax_due,
            over_withheld: self.over_withheld,
        })
    }
}

/// Annual 1721-A1 reconciliation for regular income (monthly + THR +
/// adjustment runs, plus the regular-wage component of final-settlement
/// runs). Severance and leave payout are deliberately excluded: they follow
/// a separate final-tax treatment. All rates come from verified operator
/// tables.
pub fn reconcile_annual_pph21(
    year: i32,
    lines: &[PayrollLine],
    employees: &BTreeMap<EmployeeId, Employee>,
    tables: &RateTableSet,
    on: BusinessDate,
) -> DomainResult<AnnualTaxReconciliation> {
    let annual = tables
        .get(RateTableKind::Pph21Annual)
        .filter(|table| table.is_usable(on))
        .ok_or_else(|| DomainError::RateTableUnverified {
            message: "annual PPh 21 reconciliation needs a verified pph21_annual table".into(),
        })?;
    let ptkp_table = tables
        .get(RateTableKind::Pph21Ptkp)
        .filter(|table| table.is_usable(on))
        .ok_or_else(|| DomainError::RateTableUnverified {
            message: "annual PPh 21 reconciliation needs a verified pph21_ptkp table".into(),
        })?;
    let occupational =
        annual
            .entry(Some("occupational"))
            .ok_or_else(|| DomainError::RateTableUnverified {
                message: "the pph21_annual table has no 'occupational' row".into(),
            })?;
    // Both occupational fields are required: a missing rate or cap would
    // silently price the occupational allowance at zero.
    let occupational_rate_bp =
        occupational
            .multiplier_bp
            .ok_or_else(|| DomainError::RateTableUnverified {
                message: "the pph21_annual 'occupational' row has no multiplier_bp".into(),
            })?;
    let occupational_cap =
        occupational
            .flat_amount
            .ok_or_else(|| DomainError::RateTableUnverified {
                message: "the pph21_annual 'occupational' row has no flat_amount cap".into(),
            })?;
    // PTKP is not optional either: a missing 'personal' row would price
    // the exemption at zero and overstate every employee's annual tax.
    if ptkp_table
        .entry(Some("personal"))
        .and_then(|entry| entry.flat_amount)
        .is_none()
    {
        return Err(DomainError::RateTableUnverified {
            message: "the pph21_ptkp table has no 'personal' amount row".into(),
        });
    }

    #[derive(Default)]
    struct Totals {
        name: String,
        gross: Money,
        jht: Money,
        jp: Money,
        withheld: Money,
    }
    let mut totals: BTreeMap<EmployeeId, Totals> = BTreeMap::new();
    for line in lines {
        let slot = totals.entry(line.employee_id).or_default();
        if slot.name.is_empty() {
            slot.name = line.employee_name.clone();
        }
        slot.gross = slot.gross.checked_add(line.gross)?;
        slot.jht = slot.jht.checked_add(line.bpjs_jht_employee)?;
        slot.jp = slot.jp.checked_add(line.bpjs_jp_employee)?;
        slot.withheld = slot.withheld.checked_add(line.pph21)?;
    }
    let mut result = Vec::with_capacity(totals.len());
    for (employee_id, total) in totals {
        let allowance = total.gross.percent_bp(occupational_rate_bp)?;
        let allowance = if !occupational_cap.is_zero() && allowance > occupational_cap {
            occupational_cap
        } else {
            allowance
        };
        let exemption = ptkp_exemption(employees.get(&employee_id), ptkp_table)?;
        let deductions = Money::sum([allowance, total.jht, total.jp, exemption])?;
        let taxable = total.gross.checked_sub(deductions)?.max(Money::ZERO);
        let tax_due = compute_annual_pph21(annual, taxable)?;
        let over_withheld = total.withheld.checked_sub(tax_due)?;
        result.push(AnnualTaxLine {
            employee_id,
            employee_name: total.name,
            gross: total.gross,
            employee_jht: total.jht,
            employee_jp: total.jp,
            occupational_allowance: allowance,
            ptkp: exemption,
            taxable,
            tax_due,
            withheld: total.withheld,
            over_withheld,
        });
    }
    result.sort_by(|a, b| a.employee_name.cmp(&b.employee_name));
    let gross = Money::sum(result.iter().map(|line| line.gross))?;
    let withheld = Money::sum(result.iter().map(|line| line.withheld))?;
    let tax_due = Money::sum(result.iter().map(|line| line.tax_due))?;
    let over_withheld = withheld.checked_sub(tax_due)?;
    Ok(AnnualTaxReconciliation {
        year,
        lines: result,
        gross,
        withheld,
        tax_due,
        over_withheld,
    })
}

fn compute_annual_pph21(table: &RateTable, taxable: Money) -> DomainResult<Money> {
    if taxable <= Money::ZERO {
        return Ok(Money::ZERO);
    }
    let mut brackets: Vec<&RateEntry> = table
        .entries
        .iter()
        .filter(|entry| entry.lower_bound.is_some())
        .collect();
    brackets.sort_by_key(|entry| entry.lower_bound.map(|value| value.sen()).unwrap_or(0));
    if brackets.is_empty() {
        return Err(DomainError::RateTableUnverified {
            message: "the pph21_annual table has no income brackets".into(),
        });
    }
    validate_bracket_sequence(&brackets)?;
    let mut tax = Money::ZERO;
    for entry in &brackets {
        let lower = entry.lower_bound.unwrap_or(Money::ZERO);
        if taxable <= lower {
            break;
        }
        let slab_top = match entry.upper_bound {
            Some(upper) if upper < taxable => upper,
            _ => taxable,
        };
        if slab_top <= lower {
            continue;
        }
        let slab = slab_top.checked_sub(lower)?;
        let rate_bp = entry.multiplier_bp.unwrap_or(entry.employee_share_bp);
        tax = tax.checked_add(slab.percent_bp(rate_bp)?)?;
        if entry.upper_bound.is_some_and(|upper| taxable <= upper) {
            break;
        }
    }
    if let Some(top) = brackets.last().and_then(|entry| entry.upper_bound)
        && taxable > top
    {
        return Err(DomainError::RateTableUnverified {
            message: format!(
                "the pph21_annual brackets stop at {top} but taxable income is {taxable}; extend \
                 and verify the table before reconciling"
            ),
        });
    }
    Ok(tax)
}

fn usable_on(table: Option<&RateTable>, on: BusinessDate) -> Option<&RateTable> {
    table.filter(|table| table.is_usable(on))
}

fn share(entry: Option<&RateEntry>, employer: bool, wage: Money) -> DomainResult<Money> {
    let Some(entry) = entry else {
        return Ok(Money::ZERO);
    };
    let bp = if employer {
        entry.employer_share_bp
    } else {
        entry.employee_share_bp
    };
    let effective = match entry.wage_cap {
        Some(cap) if wage > cap => cap,
        _ => wage,
    };
    effective.percent_bp(bp).map_err(Into::into)
}

fn ptkp_exemption(employee: Option<&Employee>, table: &RateTable) -> DomainResult<Money> {
    let personal = table
        .entry(Some("personal"))
        .and_then(|entry| entry.flat_amount);
    let Some(personal) = personal else {
        return Ok(Money::ZERO);
    };
    // Recognized dependents come from the PTKP status suffix when a
    // status is set (TK/0 counts none regardless of the raw family-count
    // `dependents` field; K adds the married unit), capped at the
    // statutory three. Without a status, fall back to the dependents
    // field, still capped at three — never beyond.
    let dependents = match employee {
        Some(employee) => match &employee.ptkp_status {
            Some(status) => {
                let normalized = status.replace(' ', "").to_uppercase();
                let (prefix, suffix) = normalized.split_once('/').unwrap_or((&normalized, "0"));
                let recognized: i64 = suffix.trim().parse().unwrap_or(0);
                let married_unit: i64 = i64::from(prefix == "K");
                (married_unit + recognized.min(3)).max(0)
            }
            None => i64::from(employee.dependents.min(3)),
        },
        None => 0,
    };
    let dependent = table
        .entry(Some("dependent"))
        .and_then(|entry| entry.flat_amount)
        .unwrap_or(Money::ZERO);
    // Overflow must surface as an error, never as a silently smaller
    // exemption (the previous unwrap_or dropped the dependent amount).
    Ok(personal.checked_add(dependent.checked_mul_int(dependents)?)?)
}

/// PMK 168/2023 monthly TER categories. Unknown statuses fall back to A, the
/// most common single-person category, and the table itself remains
/// operator-verified.
fn ter_category(employee: Option<&Employee>) -> &'static str {
    let status = employee
        .and_then(|employee| employee.ptkp_status.as_deref())
        .unwrap_or("TK/0")
        .replace(' ', "")
        .to_uppercase();
    match status.as_str() {
        "TK/0" | "TK/1" | "K/0" => "A",
        "TK/2" | "TK/3" | "K/1" | "K/2" => "B",
        "K/3" => "C",
        _ => "A",
    }
}

/// Official monthly TER lookup when the table is keyed A/B/C: the bracket rate
/// applies to gross monthly income, with no monthly PTKP subtraction. Annual
/// reconciliation (1721-A1) remains outside this edition.
fn compute_pph21_ter(
    table: &RateTable,
    gross: Money,
    category: &str,
) -> DomainResult<Option<Money>> {
    let mut brackets: Vec<&RateEntry> = table
        .entries
        .iter()
        .filter(|entry| entry.key.as_deref() == Some(category))
        .filter(|entry| entry.lower_bound.is_some())
        .collect();
    if brackets.is_empty() {
        return Ok(None);
    }
    brackets.sort_by_key(|entry| entry.lower_bound.map(|value| value.sen()).unwrap_or(0));
    validate_bracket_sequence(&brackets)?;
    for entry in brackets {
        let lower = entry.lower_bound.unwrap_or(Money::ZERO);
        let within = gross >= lower && entry.upper_bound.is_none_or(|upper| gross <= upper);
        if within {
            return Ok(Some(gross.percent_bp(entry.employee_share_bp)?));
        }
    }
    Err(DomainError::RateTableUnverified {
        message: format!(
            "the pph21_ter table has no {category} bracket covering gross {}; extend and verify the table",
            gross
        ),
    })
}

pub fn compute_pph21(table: &RateTable, gross: Money, exemption: Money) -> DomainResult<Money> {
    let taxable = gross.checked_sub(exemption)?;
    if !taxable.is_negative() && taxable.is_zero() {
        return Ok(Money::ZERO);
    }
    if taxable.is_negative() {
        return Ok(Money::ZERO);
    }
    let mut brackets: Vec<&RateEntry> = table
        .entries
        .iter()
        .filter(|entry| entry.lower_bound.is_some())
        .collect();
    brackets.sort_by_key(|entry| entry.lower_bound.map(|value| value.sen()).unwrap_or(0));
    if brackets.is_empty() {
        // No brackets at all: silently withholding zero would under-withhold
        // tax with no signal. Fail closed instead.
        return Err(DomainError::RateTableUnverified {
            message: format!(
                "the {} table has no income brackets to price PPh 21 from; complete and verify the rate table before paying",
                table.kind.as_str()
            ),
        });
    }
    validate_bracket_sequence(&brackets)?;
    let mut tax = Money::ZERO;
    for entry in &brackets {
        let lower = entry.lower_bound.unwrap_or(Money::ZERO);
        if taxable <= lower {
            break;
        }
        let slab_top = match entry.upper_bound {
            Some(upper) if upper < taxable => upper,
            _ => taxable,
        };
        if slab_top <= lower {
            continue;
        }
        let slab = slab_top.checked_sub(lower)?;
        if let Some(flat) = entry.flat_amount {
            tax = tax.checked_add(flat)?;
        } else {
            tax = tax.checked_add(slab.percent_bp(entry.employee_share_bp)?)?;
        }
        if entry.upper_bound.is_some_and(|upper| taxable <= upper) {
            break;
        }
    }
    if let Some(top) = brackets.last().and_then(|entry| entry.upper_bound)
        && taxable > top
    {
        return Err(DomainError::RateTableUnverified {
            message: format!(
                "PPh 21 TER brackets cover up to {top} but taxable income is {taxable}; extend and verify the table before paying this period"
            ),
        });
    }
    Ok(tax)
}

fn monthly_hours(table: &RateTable) -> Option<i64> {
    table
        .entry(Some("hours_per_month"))
        .and_then(|entry| entry.hours_per_month)
}

fn overtime_multipliers(table: &RateTable) -> Option<(i64, i64)> {
    let first = table
        .entry(Some("first_tier"))
        .and_then(|entry| entry.multiplier_bp)?;
    let rest = table
        .entry(Some("rest_tier"))
        .and_then(|entry| entry.multiplier_bp)?;
    Some((first, rest))
}

pub fn suggested_severance(
    monthly_wage: Money,
    service_months: u32,
    tables: &RateTableSet,
    on: BusinessDate,
) -> Option<Money> {
    let table = tables
        .get(RateTableKind::SeveranceFormula)
        .filter(|table| table.is_usable(on))?;
    let months_bp = severance_months_bp(service_months, table)?;
    monthly_wage.mul_ratio(months_bp, 10_000).ok()
}

fn severance_months_bp(service_months: u32, table: &RateTable) -> Option<i64> {
    let years = service_months / 12;
    let key = if years >= 8 {
        "8y_plus".to_owned()
    } else {
        format!("{years}y")
    };
    table
        .entry(Some(&key))
        .and_then(|entry| entry.multiplier_bp)
}

fn thr_months_bp(service_months: u32, table: &RateTable) -> Option<i64> {
    let key = if service_months < 12 {
        "under_1y".to_owned()
    } else {
        format!("{}y", service_months / 12)
    };
    let entry = table.entry(Some(&key)).or_else(|| {
        if service_months >= 96 {
            table.entry(Some("8y_plus"))
        } else {
            None
        }
    })?;
    entry.multiplier_bp
}

/// Compute-time guards for PTKP-bearing inputs that write-path validation
/// cannot cover (legacy rows, directly constructed employees, tables
/// stored before shape validation existed): an unrecognized PTKP status
/// or garbage table keys must block the run instead of silently pricing
/// through fallback parsing.
fn ptkp_status_anomalies(
    employee: Option<&Employee>,
    tables: &RateTableSet,
    on: BusinessDate,
    employee_id: crate::ids::EmployeeId,
) -> Vec<PayrollAnomaly> {
    let mut anomalies = Vec::new();
    if let Some(employee) = employee {
        match employee.ptkp_status.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
            None => anomalies.push(PayrollAnomaly::error(
                "ptkp_status_missing",
                Some(employee_id),
                "PTKP status is not set; TER withholding and annual PTKP exemption cannot diverge — set the employee's TK/K status before paying",
            )),
            Some(status) => {
                let normalized = status.replace(' ', "").to_uppercase();
                let recognized = ["TK/0", "TK/1", "TK/2", "TK/3", "K/0", "K/1", "K/2", "K/3"];
                if !recognized.contains(&normalized.as_str()) {
                    anomalies.push(PayrollAnomaly::error(
                        "ptkp_status_invalid",
                        Some(employee_id),
                        format!(
                            "PTKP status {status:?} is not a recognized TK/K status; correct the employee record before paying"
                        ),
                    ));
                }
            }
        }
    }
    if let Some(ptkp) = usable_on(tables.get(RateTableKind::Pph21Ptkp), on)
        && ptkp.entries.iter().any(|entry| {
            entry
                .key
                .as_deref()
                .is_some_and(|k| !matches!(k, "personal" | "dependent"))
        })
    {
        anomalies.push(PayrollAnomaly::error(
            "ptkp_table_keys_invalid",
            Some(employee_id),
            "the pph21_ptkp table contains keys other than 'personal'/'dependent'; complete and verify the table before paying",
        ));
    }
    if let Some(ter) = usable_on(tables.get(RateTableKind::Pph21Ter), on)
        && ter.entries.iter().any(|entry| {
            entry
                .key
                .as_deref()
                .is_some_and(|k| !matches!(k, "A" | "B" | "C"))
        })
    {
        anomalies.push(PayrollAnomaly::error(
            "pph21_ter_keys_invalid",
            Some(employee_id),
            "the pph21_ter table contains category keys other than A/B/C; complete and verify the table before paying",
        ));
    }
    anomalies
}

/// Income-tax brackets (already sorted by lower bound) must start at zero
/// and be contiguous: a gap leaves a slab untaxed and an overlap taxes it
/// twice. The IPC layer enforces this shape when a table is saved; the
/// compute functions re-check it so a stored or legacy table that bypassed
/// that gate still fails closed with `E_RATE_TABLE_UNVERIFIED`.
fn validate_bracket_sequence(brackets: &[&RateEntry]) -> DomainResult<()> {
    let invalid = || DomainError::RateTableUnverified {
        message: "income-tax brackets must start at zero and be contiguous and \
                  non-overlapping; complete and verify the rate table before paying"
            .to_owned(),
    };
    match brackets.first() {
        Some(first) if first.lower_bound == Some(Money::ZERO) => {}
        _ => return Err(invalid()),
    }
    for entry in brackets {
        if let Some(upper) = entry.upper_bound
            && upper <= entry.lower_bound.unwrap_or(Money::ZERO)
        {
            return Err(invalid());
        }
    }
    for pair in brackets.windows(2) {
        if pair[0].upper_bound != pair[1].lower_bound {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Compute one monthly line. This is the port of
/// `src/hr_agents/services/payroll.py::_compute_line`, with the known gaps fixed
/// rather than copied (see `FINAL` below).
pub fn compute_monthly_line(
    input: &PayrollInput,
    employee: Option<&Employee>,
    tables: &RateTableSet,
    on: BusinessDate,
) -> DomainResult<(PayrollLine, Vec<PayrollAnomaly>)> {
    let (line, anomalies) = compute_monthly_line_unchecked(input, employee, tables, on)?;
    line.check_invariants()?;
    Ok((line, anomalies))
}

/// Monthly pricing without the final invariant gate. Final settlement
/// prices the monthly component through this so a negative intermediate
/// monthly net (deductions exceeding the wage component) can be covered
/// by severance/leave payout instead of failing before it is added; the
/// final line is invariant-checked after those components land.
fn compute_monthly_line_unchecked(
    input: &PayrollInput,
    employee: Option<&Employee>,
    tables: &RateTableSet,
    on: BusinessDate,
) -> DomainResult<(PayrollLine, Vec<PayrollAnomaly>)> {
    input.validate()?;
    tables.require_monthly(on)?;
    let mut anomalies = ptkp_status_anomalies(employee, tables, on, input.employee_id);

    let paid_fraction_num = i64::from(input.working_days) * 2
        - i64::from(input.absence_days) * 2
        - i64::from(input.absence_half_days);
    let paid_fraction_den = i64::from(input.working_days) * 2;
    let wage = input.base_salary.checked_add(input.fixed_allowances)?;

    let base_paid = input
        .base_salary
        .mul_ratio(paid_fraction_num, paid_fraction_den)?;
    let fixed_paid = input
        .fixed_allowances
        .mul_ratio(paid_fraction_num, paid_fraction_den)?;
    let variable_paid = input
        .variable_allowances
        .mul_ratio(paid_fraction_num, paid_fraction_den)?;
    let contribution_wage = base_paid.checked_add(fixed_paid)?;

    let overtime_table = tables.get(RateTableKind::OvertimePremium);
    let overtime_pay = match overtime_table {
        Some(table) if table.is_usable(on) => {
            match (monthly_hours(table), overtime_multipliers(table)) {
                (Some(hours), Some((first_bp, rest_bp))) => {
                    // Ceiling of paid half-days: a half day worked earns one
                    // first-tier day; zero paid days earn none (the old
                    // `max(1, ..)` priced a phantom first hour for a fully
                    // absent employee).
                    let days_worked = (paid_fraction_num + 1) / 2;
                    let first_minutes = input.overtime_minutes.min(days_worked * 60);
                    let rest_minutes = input.overtime_minutes - first_minutes;
                    // Round once at the end, like the Python oracle. Quantising
                    // the hourly rate first shifts multi-hour lines by a few sen.
                    // i128: a hostile/huge (but validated) overtime value or
                    // multiplier must never wrap into a smaller payment.
                    let weighted = i128::from(first_bp) * i128::from(first_minutes)
                        + i128::from(rest_bp) * i128::from(rest_minutes);
                    wage.mul_ratio_i128(weighted, i128::from(hours) * 10_000 * 60)?
                }
                _ => {
                    anomalies.push(PayrollAnomaly::error(
                        "overtime_rules_missing",
                        Some(input.employee_id),
                        "the overtime_premium table has no complete hours_per_month, \
                         first_tier, and rest_tier rows, so overtime cannot be priced",
                    ));
                    Money::ZERO
                }
            }
        }
        _ => {
            if input.overtime_minutes > 0 {
                anomalies.push(PayrollAnomaly::error(
                    "overtime_rules_missing",
                    Some(input.employee_id),
                    "overtime was entered but no verified overtime_premium table is effective",
                ));
            }
            Money::ZERO
        }
    };

    if input.overtime_minutes > 60 * 4 {
        // 4 hours/day-equivalent over the period is worth a look, not a block.
        anomalies.push(PayrollAnomaly::warning(
            "overtime_excessive",
            Some(input.employee_id),
            format!(
                "{} overtime hours is unusual; verify with the manager",
                f64::from(i32::try_from(input.overtime_minutes / 60).unwrap_or(i32::MAX))
            ),
        ));
    }

    let gross = Money::sum([
        base_paid,
        fixed_paid,
        variable_paid,
        overtime_pay,
        input.bonus,
        input.additional_allowance,
    ])?;

    match tables.get(RateTableKind::MinimumWage) {
        Some(minimum_table) if minimum_table.is_usable(on) => {
            match minimum_table
                .entry(None)
                .and_then(|entry| entry.flat_amount.or(entry.wage_cap))
            {
                Some(minimum) if wage < minimum => {
                    // Compare the full monthly wage, not the prorated paid
                    // fraction: a mid-month hire or unpaid leave prorates
                    // lawful pay below the monthly minimum without breaching it.
                    anomalies.push(PayrollAnomaly::error(
                        "below_minimum_wage",
                        Some(input.employee_id),
                        format!(
                            "monthly wage {wage} is below the configured minimum {minimum}; paying it is a labour-law breach"
                        ),
                    ));
                }
                Some(_) => {}
                None => {
                    anomalies.push(PayrollAnomaly::error(
                        "minimum_wage_unusable",
                        Some(input.employee_id),
                        "a minimum_wage table is present but has no usable entry for this period; complete and verify it or remove the table before paying",
                    ));
                }
            }
        }
        Some(_) => {
            anomalies.push(PayrollAnomaly::error(
                "minimum_wage_unusable",
                Some(input.employee_id),
                "a minimum_wage table is present but is not verified/effective for this period; verify it or remove the table before paying",
            ));
        }
        None => {
            // No table at all: stay silent-blocking-free but never
            // silent — a missing minimum-wage table means the
            // below-minimum check simply does not run.
            anomalies.push(PayrollAnomaly::warning(
                "minimum_wage_not_configured",
                Some(input.employee_id),
                "no minimum_wage table is configured for this period; the below-minimum-wage check cannot run — configure and verify one",
            ));
        }
    }

    let kes = tables.get(RateTableKind::BpjsKesehatan);
    let jht = tables.get(RateTableKind::BpjsKetenagakerjaanJht);
    let jp = tables.get(RateTableKind::BpjsKetenagakerjaanJp);
    let jkk = tables.get(RateTableKind::BpjsJkk);
    let jkm = tables.get(RateTableKind::BpjsJkm);

    // Missing BPJS entries must never price silently at zero. When a
    // statutory table is usable but the specific entry the employee
    // needs is absent, raise a blocking anomaly (same treatment as the
    // JKK risk-class gap below) instead of withholding nothing.
    let mut missing_bpjs: Vec<&str> = Vec::new();
    if usable_on(kes, on).is_some_and(|table| table.entry(None).is_none()) {
        missing_bpjs.push("bpjs_kesehatan entry");
    }
    if usable_on(jht, on).is_some_and(|table| table.entry(Some("normal")).is_none()) {
        missing_bpjs.push("bpjs jht 'normal' entry");
    }
    if usable_on(jp, on).is_some_and(|table| table.entry(None).is_none()) {
        missing_bpjs.push("bpjs_ketenagakerjaan_jp entry");
    }
    if usable_on(jkm, on).is_some_and(|table| table.entry(None).is_none()) {
        missing_bpjs.push("bpjs_jkm entry");
    }
    if !missing_bpjs.is_empty() {
        anomalies.push(PayrollAnomaly::error(
            "bpjs_entry_missing",
            Some(input.employee_id),
            format!(
                "usable BPJS rate table(s) are missing required entries: {}; contributions would silently price at zero — complete the rate tables before paying",
                missing_bpjs.join(", ")
            ),
        ));
    }

    let kes_employee = share(
        usable_on(kes, on).and_then(|t| t.entry(None)),
        false,
        contribution_wage,
    )?;
    let kes_employer = share(
        usable_on(kes, on).and_then(|t| t.entry(None)),
        true,
        contribution_wage,
    )?;
    let jht_entry = usable_on(jht, on).and_then(|t| t.entry(Some("normal")));
    let jht_employee = share(jht_entry, false, contribution_wage)?;
    let jht_employer = share(jht_entry, true, contribution_wage)?;
    let jp_entry = usable_on(jp, on).and_then(|t| t.entry(None));
    let jp_employee = share(jp_entry, false, contribution_wage)?;
    let jp_employer = share(jp_entry, true, contribution_wage)?;
    let jkm_employer = share(
        usable_on(jkm, on).and_then(|t| t.entry(None)),
        true,
        contribution_wage,
    )?;

    let risk_key = employee
        .and_then(|employee| employee.jkk_risk_class)
        .map(|class| format!("class_{class}"));
    let mut jkk_employer = share(
        usable_on(jkk, on).and_then(|t| t.entry(risk_key.as_deref())),
        true,
        contribution_wage,
    )?;
    if usable_on(jkk, on).is_some_and(|table| table.is_keyed()) && risk_key.is_none() {
        anomalies.push(PayrollAnomaly::error(
            "jkk_risk_class_unrecorded",
            Some(input.employee_id),
            "the JKK table is keyed by risk class but this employee has none; record the \
             BPJS JKK risk class before paying",
        ));
        jkk_employer = Money::ZERO;
    } else if let (Some(table), Some(key)) = (usable_on(jkk, on), risk_key.as_deref())
        && table.entry(Some(key)).is_none()
    {
        // The employee HAS a risk class but the table has no row for it:
        // pricing at zero silently would understate the employer premium.
        anomalies.push(PayrollAnomaly::error(
            "jkk_risk_class_not_in_table",
            Some(input.employee_id),
            format!(
                "the JKK table has no '{key}' row for this employee's risk class; complete and verify the table before paying"
            ),
        ));
        jkk_employer = Money::ZERO;
    }

    let pph_table = tables.get(RateTableKind::Pph21Ter);
    let pph21 = match pph_table {
        Some(table) if table.is_usable(on) => {
            if let Some(tax) = compute_pph21_ter(table, gross, ter_category(employee))? {
                tax
            } else if table
                .entries
                .iter()
                .any(|entry| matches!(entry.key.as_deref(), Some("A" | "B" | "C")))
            {
                // A keyed TER table that lacks THIS employee's category must
                // fail closed (parity with THR): falling back to a
                // progressive computation would silently misprice the tax.
                anomalies.push(PayrollAnomaly::error(
                    "pph21_categories_missing",
                    Some(input.employee_id),
                    format!(
                        "the pph21_ter table has no {} category rows for this employee; complete and verify the keyed TER table before paying",
                        ter_category(employee)
                    ),
                ));
                Money::ZERO
            } else {
                // Legacy unkeyed progressive table: the exemption is the
                // ANNUAL PTKP amount, so scale it to one month first —
                // subtracting a full year of PTKP from one month's gross
                // (the previous behaviour) understated withholding to zero
                // for most monthly salaries.
                let annual_exemption = match tables.get(RateTableKind::Pph21Ptkp) {
                    Some(ptkp) if ptkp.is_usable(on) => ptkp_exemption(employee, ptkp)?,
                    _ => Money::ZERO,
                };
                let exemption = annual_exemption.mul_ratio(1, 12)?;
                let tax = compute_pph21(table, gross, exemption)?;
                anomalies.push(PayrollAnomaly::error(
                    "pph21_simplified_method",
                    Some(input.employee_id),
                    "the pph21_ter table has no A/B/C category rows; the fallback progressive \
                     method is an estimate, not the official monthly TER lookup. Verify with an \
                     accountant",
                ));
                if annual_exemption.is_zero() {
                    anomalies.push(PayrollAnomaly::error(
                        "pph21_ptkp_missing",
                        Some(input.employee_id),
                        format!(
                            "TER withheld {tax} with no personal exemption applied because the \
                             pph21_ptkp table has no usable 'personal' row"
                        ),
                    ));
                }
                tax
            }
        }
        Some(table) => {
            // Table exists but is not usable (unverified or not yet
            // effective): withholding zero silently would under-withhold.
            anomalies.push(PayrollAnomaly::error(
                "pph21_table_unusable",
                Some(input.employee_id),
                "the pph21_ter table is not verified/effective for this period; PPh 21 would price at zero — verify the table before paying"
                    .to_string(),
            ));
            let _ = table;
            Money::ZERO
        }
        _ => Money::ZERO,
    };

    let total_deductions = Money::sum([
        kes_employee,
        jht_employee,
        jp_employee,
        pph21,
        input.other_deductions,
        input.loan_deduction,
    ])?;
    let net = gross.checked_sub(total_deductions)?;
    if net.is_negative() {
        anomalies.push(PayrollAnomaly::error(
            "negative_net",
            Some(input.employee_id),
            format!("computed net pay is negative ({net}); correct the inputs"),
        ));
    }

    let employer_cost = Money::sum([
        kes_employer,
        jht_employer,
        jp_employer,
        jkk_employer,
        jkm_employer,
    ])?;

    let line = PayrollLine {
        employee_id: input.employee_id,
        employee_name: input.employee_name.clone(),
        base_salary: base_paid,
        allowances: fixed_paid.checked_add(variable_paid)?,
        overtime_pay,
        bonus: input.bonus,
        additional_allowance: input.additional_allowance,
        gross,
        bpjs_kesehatan_employee: kes_employee,
        bpjs_jht_employee: jht_employee,
        bpjs_jp_employee: jp_employee,
        pph21,
        other_deductions: input.other_deductions,
        loan_deduction: input.loan_deduction,
        total_deductions,
        net,
        bpjs_kesehatan_employer: kes_employer,
        bpjs_jht_employer: jht_employer,
        bpjs_jp_employer: jp_employer,
        bpjs_jkk_employer: jkk_employer,
        bpjs_jkm_employer: jkm_employer,
        employer_cost,
        thr_months_bp: None,
        severance_pay: Money::ZERO,
        leave_payout: Money::ZERO,
        notes: input.note.iter().cloned().collect(),
    };
    Ok((line, anomalies))
}

/// THR / termination entitlement. Unlike the Python source, a missing
/// entitlement ladder blocks instead of paying zero, and BPJS is explicitly
/// unmodelled rather than silently applying the monthly contribution rules.
pub fn compute_thr_line(
    input: &PayrollInput,
    employee: Option<&Employee>,
    tables: &RateTableSet,
    on: BusinessDate,
) -> DomainResult<(PayrollLine, Vec<PayrollAnomaly>)> {
    input.validate()?;
    let table =
        tables
            .get(RateTableKind::ThrFormula)
            .ok_or_else(|| DomainError::RateTableUnverified {
                message: "no thr_formula table is configured; the entitlement cannot be guessed"
                    .to_owned(),
            })?;
    if !table.is_usable(on) {
        return Err(DomainError::RateTableUnverified {
            message: "the thr_formula table is unverified or not effective for this period"
                .to_owned(),
        });
    }
    let mut anomalies = vec![PayrollAnomaly::warning(
        "thr_bpjs_unmodelled",
        Some(input.employee_id),
        "BPJS contributions are not computed on this THR payout. THR is normally outside the \
         BPJS wage base; confirm the employer's arrangement before sign-off",
    )];
    anomalies.extend(ptkp_status_anomalies(
        employee,
        tables,
        on,
        input.employee_id,
    ));
    let monthly_wage = input.base_salary.checked_add(input.fixed_allowances)?;
    let table_months_bp = thr_months_bp(input.service_months, table).ok_or_else(|| {
        DomainError::RateTableUnverified {
            message: format!(
                "no thr_formula row covers {} months of service; enter and verify the table",
                input.service_months
            ),
        }
    })?;
    // Permenaker 6/2016: one month's wage at twelve months, prorated by
    // months/12 below that. The table supplies the entitlement; this cap is a
    // statutory ceiling, so an over-entered table is capped with a visible
    // warning instead of blocking an otherwise correct payout.
    let statutory_cap_bp = if input.service_months < 12 {
        i64::from(input.service_months) * 10_000 / 12
    } else {
        10_000
    };
    let months_bp = table_months_bp.min(statutory_cap_bp);
    if table_months_bp > statutory_cap_bp {
        anomalies.push(PayrollAnomaly::warning(
            "thr_capped_to_statutory",
            Some(input.employee_id),
            format!(
                "the thr_formula table grants {:.2} month(s) for {} months of service; the \
                 statutory ceiling of {:.2} month(s) was applied",
                table_months_bp as f64 / 10_000.0,
                input.service_months,
                statutory_cap_bp as f64 / 10_000.0
            ),
        ));
    }
    let paid_fraction_num = i64::from(input.working_days) * 2
        - i64::from(input.absence_days) * 2
        - i64::from(input.absence_half_days);
    let paid_fraction_den = i64::from(input.working_days) * 2;
    // When the statutory cap binds, price months/12 directly with a single
    // rounding instead of routing through the truncated cap bp (which
    // understated e.g. 5 months as 41.66% instead of exactly 5/12).
    let entitlement = if table_months_bp > statutory_cap_bp {
        monthly_wage.mul_ratio(i64::from(input.service_months.min(12)), 12)?
    } else {
        monthly_wage.mul_ratio(months_bp, 10_000)?
    };
    let thr_pay = if input.thr_absence_proration {
        entitlement.mul_ratio(paid_fraction_num, paid_fraction_den)?
    } else {
        entitlement
    };
    let pph21 = if input.thr_pph21_withhold {
        match tables.get(RateTableKind::Pph21Ter) {
            Some(table) if table.is_usable(on) => {
                let category = ter_category(employee);
                match compute_pph21_ter(table, thr_pay, category)? {
                    Some(tax) => tax,
                    None => {
                        anomalies.push(PayrollAnomaly::error(
                            "thr_pph21_categories_missing",
                            Some(input.employee_id),
                            "the pph21_ter table has no A/B/C category rows, so THR withholding \
                             cannot be computed. Add the keyed TER table or choose the defer to \
                             annual reconciliation policy",
                        ));
                        Money::ZERO
                    }
                }
            }
            _ => {
                anomalies.push(PayrollAnomaly::error(
                    "thr_pph21_table_missing",
                    Some(input.employee_id),
                    "THR withholding is enabled but no verified pph21_ter table is effective; \
                     enter the table or choose the defer policy",
                ));
                Money::ZERO
            }
        }
    } else {
        anomalies.push(PayrollAnomaly::warning(
            "thr_pph21_deferred",
            Some(input.employee_id),
            "THR PPh 21 is deferred to the annual 1721-A1 reconciliation. Confirm that the \
             annual true-up is paid or withheld before year-end",
        ));
        Money::ZERO
    };
    let total_deductions = Money::sum([pph21, input.other_deductions, input.loan_deduction])?;
    let net = thr_pay.checked_sub(total_deductions)?;
    if net.is_negative() {
        anomalies.push(PayrollAnomaly::error(
            "negative_net",
            Some(input.employee_id),
            "THR deductions exceed the entitlement",
        ));
    }
    let line = PayrollLine {
        employee_id: input.employee_id,
        employee_name: input.employee_name.clone(),
        base_salary: thr_pay,
        allowances: Money::ZERO,
        overtime_pay: Money::ZERO,
        bonus: Money::ZERO,
        additional_allowance: Money::ZERO,
        gross: thr_pay,
        bpjs_kesehatan_employee: Money::ZERO,
        bpjs_jht_employee: Money::ZERO,
        bpjs_jp_employee: Money::ZERO,
        pph21,
        other_deductions: input.other_deductions,
        loan_deduction: input.loan_deduction,
        total_deductions,
        net,
        bpjs_kesehatan_employer: Money::ZERO,
        bpjs_jht_employer: Money::ZERO,
        bpjs_jp_employer: Money::ZERO,
        bpjs_jkk_employer: Money::ZERO,
        bpjs_jkm_employer: Money::ZERO,
        employer_cost: Money::ZERO,
        thr_months_bp: Some(months_bp),
        severance_pay: Money::ZERO,
        leave_payout: Money::ZERO,
        notes: input.note.iter().cloned().collect(),
    };
    line.check_invariants()?;
    Ok((line, anomalies))
}

/// Final settlement, fixed relative to Python.
///
/// Python routed `FINAL` through `_compute_line`, which pays a normal monthly
/// wage and silently omits severance and unused-leave payout. This function
/// computes the wage component with the normal monthly rules, then adds
/// severance and leave payout outside the BPJS base, and flags the tax review
/// that a final settlement always needs. It never guesses a statutory
/// severance multiplier.
pub fn compute_final_line(
    input: &PayrollInput,
    employee: Option<&Employee>,
    tables: &RateTableSet,
    on: BusinessDate,
) -> DomainResult<(PayrollLine, Vec<PayrollAnomaly>)> {
    let (mut line, mut anomalies) = compute_monthly_line_unchecked(input, employee, tables, on)?;
    let monthly_wage = input.base_salary.checked_add(input.fixed_allowances)?;
    let leave_days = i64::from(input.unused_leave_days_x2);
    let per_day = if input.leave_payout_per_day.is_zero() && leave_days > 0 {
        anomalies.push(PayrollAnomaly::warning(
            "leave_payout_day_rate_defaulted",
            Some(input.employee_id),
            format!(
                "unused leave was priced at monthly wage / {} days because no day rate was entered",
                input.leave_payout_divisor_days
            ),
        ));
        monthly_wage.mul_ratio(1, i64::from(input.leave_payout_divisor_days))?
    } else {
        input.leave_payout_per_day
    };
    let leave_payout = per_day.mul_ratio(leave_days, 2)?;
    let severance = if input.severance_pay.is_zero() {
        match tables
            .get(RateTableKind::SeveranceFormula)
            .filter(|table| table.is_usable(on))
            .and_then(|table| severance_months_bp(input.service_months, table))
        {
            Some(months_bp) => {
                let amount = monthly_wage.mul_ratio(months_bp, 10_000)?;
                anomalies.push(PayrollAnomaly::warning(
                    "severance_auto_calculated",
                    Some(input.employee_id),
                    format!(
                        "severance of {amount} was calculated from the verified severance table \
                         for {} months of service; review it with the named sign-off",
                        input.service_months
                    ),
                ));
                amount
            }
            None => {
                anomalies.push(PayrollAnomaly::warning(
                    "severance_not_entered",
                    Some(input.employee_id),
                    "no severance was entered and no verified severance_formula table covers this \
                     service length; confirm this is intentional",
                ));
                Money::ZERO
            }
        }
    } else {
        anomalies.push(PayrollAnomaly::warning(
            "severance_manual_override",
            Some(input.employee_id),
            "a manual severance amount was entered instead of the table calculation; the signed \
             run records the override",
        ));
        input.severance_pay
    };
    line.severance_pay = severance;
    line.leave_payout = leave_payout;
    line.gross = line
        .gross
        .checked_add(severance)?
        .checked_add(leave_payout)?;
    line.net = line.gross.checked_sub(line.total_deductions)?;
    // The monthly component alone may be underwater (deductions past the
    // wage) yet payable once severance/leave land; only a negative FINAL
    // net blocks, via the invariant check below.
    if !line.net.is_negative() {
        anomalies.retain(|anomaly| anomaly.code != "negative_net");
    }
    line.check_invariants()?;
    anomalies.push(PayrollAnomaly::warning(
        "final_tax_review_required",
        Some(input.employee_id),
        "final-settlement tax treatment (severance and leave payout) must be reviewed by a \
         named human before the run is signed off",
    ));
    anomalies.push(PayrollAnomaly::warning(
        "final_bpjs_exclusion",
        Some(input.employee_id),
        "BPJS contributions were not computed on the severance/leave-payout components of \
         this final settlement; confirm the BPJS wage-base treatment before sign-off",
    ));
    Ok((line, anomalies))
}

/// Compute a whole run. The caller supplies the effective rate tables and the
/// period's working days; the function is pure and deterministic.
/// Adjustment (delta) line: price the CORRECTED monthly line in full,
/// then subtract the approved baseline line component-wise. Statutory
/// deltas are differences of recomputed totals — never rates applied
/// to a delta — so BPJS wage caps and TER brackets stay exact.
/// Loans are excluded from adjustments (a delta repayment would need
/// negative postings through the approval ledger): the corrected
/// input's loan deduction is zeroed and the baseline's ignored.
/// Without a baseline line the corrected line is returned flagged
/// with a blocking `adjustment_baseline_missing` anomaly.
pub fn compute_adjustment_line(
    input: &PayrollInput,
    employee: Option<&Employee>,
    tables: &RateTableSet,
    period: BusinessDate,
    baseline: Option<&PayrollLine>,
) -> DomainResult<(PayrollLine, Vec<PayrollAnomaly>)> {
    let mut corrected_input = input.clone();
    corrected_input.loan_deduction = Money::ZERO;
    let (corrected, mut anomalies) =
        compute_monthly_line(&corrected_input, employee, tables, period)?;
    let Some(baseline) = baseline else {
        anomalies.push(PayrollAnomaly::error(
            "adjustment_baseline_missing",
            Some(input.employee_id),
            "no approved monthly baseline line exists for this employee in this period; an adjustment run corrects an approved monthly run",
        ));
        return Ok((corrected, anomalies));
    };
    if baseline.employee_id != input.employee_id {
        return Err(DomainError::validation(
            "E_ADJUSTMENT_EMPLOYEE_MISMATCH",
            format!(
                "adjustment baseline line for employee {} cannot correct employee {}",
                baseline.employee_id, input.employee_id
            ),
        ));
    }
    if baseline.thr_months_bp.is_some()
        || !baseline.severance_pay.is_zero()
        || !baseline.leave_payout.is_zero()
    {
        return Err(DomainError::conflict(
            "E_ADJUSTMENT_BASELINE_KIND",
            "an adjustment baseline must be an approved monthly line, not a THR or \
             final-settlement line",
        ));
    }
    let sub = |a: Money, b: Money| a.checked_sub(b);
    let delta = PayrollLine {
        employee_id: corrected.employee_id,
        employee_name: corrected.employee_name.clone(),
        base_salary: sub(corrected.base_salary, baseline.base_salary)?,
        allowances: sub(corrected.allowances, baseline.allowances)?,
        overtime_pay: sub(corrected.overtime_pay, baseline.overtime_pay)?,
        bonus: sub(corrected.bonus, baseline.bonus)?,
        additional_allowance: sub(
            corrected.additional_allowance,
            baseline.additional_allowance,
        )?,
        gross: sub(corrected.gross, baseline.gross)?,
        bpjs_kesehatan_employee: sub(
            corrected.bpjs_kesehatan_employee,
            baseline.bpjs_kesehatan_employee,
        )?,
        bpjs_jht_employee: sub(corrected.bpjs_jht_employee, baseline.bpjs_jht_employee)?,
        bpjs_jp_employee: sub(corrected.bpjs_jp_employee, baseline.bpjs_jp_employee)?,
        pph21: sub(corrected.pph21, baseline.pph21)?,
        other_deductions: sub(corrected.other_deductions, baseline.other_deductions)?,
        loan_deduction: Money::ZERO,
        // Loans are excluded from BOTH sides: the baseline's comparable
        // totals add its loan deduction back (its total drops it, its
        // net regains it), so a baseline that collected a loan still
        // reconciles against a loan-free corrected line.
        total_deductions: sub(
            corrected.total_deductions,
            baseline
                .total_deductions
                .checked_sub(baseline.loan_deduction)?,
        )?,
        net: sub(
            corrected.net,
            baseline.net.checked_add(baseline.loan_deduction)?,
        )?,
        bpjs_kesehatan_employer: sub(
            corrected.bpjs_kesehatan_employer,
            baseline.bpjs_kesehatan_employer,
        )?,
        bpjs_jht_employer: sub(corrected.bpjs_jht_employer, baseline.bpjs_jht_employer)?,
        bpjs_jp_employer: sub(corrected.bpjs_jp_employer, baseline.bpjs_jp_employer)?,
        bpjs_jkk_employer: sub(corrected.bpjs_jkk_employer, baseline.bpjs_jkk_employer)?,
        bpjs_jkm_employer: sub(corrected.bpjs_jkm_employer, baseline.bpjs_jkm_employer)?,
        employer_cost: sub(corrected.employer_cost, baseline.employer_cost)?,
        thr_months_bp: None,
        severance_pay: Money::ZERO,
        leave_payout: Money::ZERO,
        notes: corrected.notes.clone(),
    };
    delta.check_delta_invariants()?;
    Ok((delta, anomalies))
}

/// Effective baseline for the next adjustment in a chain: the approved
/// Monthly line plus every already-approved adjustment delta, summed
/// component-wise. Loans stay excluded on both sides (see
/// `compute_adjustment_line`): the Monthly line's loan deduction is
/// removed from its comparable totals and the result's loan deduction is
/// zero. THR, severance, and leave payout stay zero, as in adjustment
/// deltas. Every addition is checked; overflow is an error, never a wrap.
pub fn effective_baseline_line(
    monthly: &PayrollLine,
    approved_deltas: &[&PayrollLine],
) -> DomainResult<PayrollLine> {
    let mut effective = monthly.clone();
    effective.total_deductions = monthly
        .total_deductions
        .checked_sub(monthly.loan_deduction)?;
    effective.net = monthly.net.checked_add(monthly.loan_deduction)?;
    effective.loan_deduction = Money::ZERO;
    effective.thr_months_bp = None;
    effective.severance_pay = Money::ZERO;
    effective.leave_payout = Money::ZERO;
    for delta in approved_deltas {
        if delta.employee_id != monthly.employee_id {
            return Err(DomainError::validation(
                "E_ADJUSTMENT_EMPLOYEE_MISMATCH",
                format!(
                    "adjustment delta for employee {} cannot be applied to the baseline \
                     for employee {}",
                    delta.employee_id, monthly.employee_id
                ),
            ));
        }
        effective.base_salary = effective.base_salary.checked_add(delta.base_salary)?;
        effective.allowances = effective.allowances.checked_add(delta.allowances)?;
        effective.overtime_pay = effective.overtime_pay.checked_add(delta.overtime_pay)?;
        effective.bonus = effective.bonus.checked_add(delta.bonus)?;
        effective.additional_allowance = effective
            .additional_allowance
            .checked_add(delta.additional_allowance)?;
        effective.gross = effective.gross.checked_add(delta.gross)?;
        effective.bpjs_kesehatan_employee = effective
            .bpjs_kesehatan_employee
            .checked_add(delta.bpjs_kesehatan_employee)?;
        effective.bpjs_jht_employee = effective
            .bpjs_jht_employee
            .checked_add(delta.bpjs_jht_employee)?;
        effective.bpjs_jp_employee = effective
            .bpjs_jp_employee
            .checked_add(delta.bpjs_jp_employee)?;
        effective.pph21 = effective.pph21.checked_add(delta.pph21)?;
        effective.other_deductions = effective
            .other_deductions
            .checked_add(delta.other_deductions)?;
        effective.total_deductions = effective
            .total_deductions
            .checked_add(delta.total_deductions)?;
        effective.net = effective.net.checked_add(delta.net)?;
        effective.bpjs_kesehatan_employer = effective
            .bpjs_kesehatan_employer
            .checked_add(delta.bpjs_kesehatan_employer)?;
        effective.bpjs_jht_employer = effective
            .bpjs_jht_employer
            .checked_add(delta.bpjs_jht_employer)?;
        effective.bpjs_jp_employer = effective
            .bpjs_jp_employer
            .checked_add(delta.bpjs_jp_employer)?;
        effective.bpjs_jkk_employer = effective
            .bpjs_jkk_employer
            .checked_add(delta.bpjs_jkk_employer)?;
        effective.bpjs_jkm_employer = effective
            .bpjs_jkm_employer
            .checked_add(delta.bpjs_jkm_employer)?;
        effective.employer_cost = effective.employer_cost.checked_add(delta.employer_cost)?;
        // Each delta must reconcile on its own: compensating tampering on
        // two deltas cancels in the sum but must not pass as a chain. The
        // check runs after the checked additions above so an overflowing
        // delta still surfaces E_MONEY rather than E_INVARIANT.
        delta.check_delta_invariants()?;
    }
    effective.check_delta_invariants()?;
    Ok(effective)
}

/// One approved run in an adjustment chain, as the store/ipc layer resolves
/// it. `employee_ids` are the employees present on the run's lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AdjustmentChainLink {
    pub run_id: PayrollRunId,
    pub kind: PayrollKind,
    pub period: BusinessDate,
    pub status: RunStatus,
    pub baseline_run_id: Option<PayrollRunId>,
    pub employee_ids: Vec<EmployeeId>,
}

impl From<&PayrollRun> for AdjustmentChainLink {
    fn from(run: &PayrollRun) -> Self {
        Self {
            run_id: run.id,
            kind: run.kind,
            period: run.period,
            status: run.status,
            baseline_run_id: run.baseline_run_id,
            employee_ids: run.lines.iter().map(|line| line.employee_id).collect(),
        }
    }
}

/// Validate a resolved adjustment chain in root-to-newest order: the root
/// is an approved Monthly run, every later link is an approved Adjustment
/// whose `baseline_run_id` points at the previous link, all links share
/// the root period, no run repeats, and `employee_id` is present in every
/// link. The chain holds approved predecessors only; a newly computed
/// adjustment is stamped with the newest link as its baseline and joins
/// the chain once approved.
pub fn validate_adjustment_chain(
    chain: &[AdjustmentChainLink],
    employee_id: EmployeeId,
) -> DomainResult<()> {
    let Some(root) = chain.first() else {
        return Err(DomainError::conflict(
            "E_ADJUSTMENT_CHAIN_EMPTY",
            "an adjustment chain needs an approved monthly root run",
        ));
    };
    let mut visited: BTreeSet<PayrollRunId> = BTreeSet::new();
    for (index, link) in chain.iter().enumerate() {
        if !visited.insert(link.run_id) {
            return Err(DomainError::conflict(
                "E_ADJUSTMENT_CHAIN_CYCLE",
                format!(
                    "payroll run {} appears more than once in the adjustment chain",
                    link.run_id
                ),
            ));
        }
        if link.baseline_run_id == Some(link.run_id) {
            return Err(DomainError::conflict(
                "E_ADJUSTMENT_CHAIN_CYCLE",
                format!("payroll run {} is its own adjustment baseline", link.run_id),
            ));
        }
        if index == 0 {
            if link.kind != PayrollKind::Monthly {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_ROOT",
                    format!(
                        "adjustment chain root {} must be a monthly run, not {:?}",
                        link.run_id, link.kind
                    ),
                ));
            }
            if link.status != RunStatus::Approved {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_UNAPPROVED",
                    format!(
                        "adjustment chain root {} must be approved, not {:?}",
                        link.run_id, link.status
                    ),
                ));
            }
            if link.baseline_run_id.is_some() {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_ROOT",
                    format!("monthly root {} must not have a baseline run", link.run_id),
                ));
            }
        } else {
            if link.kind != PayrollKind::Adjustment {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_KIND",
                    format!(
                        "adjustment chain link {} must be an adjustment run, not {:?}",
                        link.run_id, link.kind
                    ),
                ));
            }
            if link.status != RunStatus::Approved {
                return Err(DomainError::conflict(
                    "E_ADJUSTMENT_CHAIN_UNAPPROVED",
                    format!(
                        "adjustment chain link {} must be approved, not {:?}",
                        link.run_id, link.status
                    ),
                ));
            }
            let previous = &chain[index - 1];
            if link.baseline_run_id != Some(previous.run_id) {
                // Pointing at an earlier link that already has a successor
                // in this chain is a divergent branch (two adjustments
                // built on the same predecessor), not a missing link.
                let divergent = link.baseline_run_id.is_some_and(|baseline| {
                    chain[..index - 1]
                        .iter()
                        .any(|earlier| earlier.run_id == baseline)
                });
                return Err(DomainError::conflict(
                    if divergent {
                        "E_ADJUSTMENT_CHAIN_DIVERGENT"
                    } else {
                        "E_ADJUSTMENT_CHAIN_MISSING_PREDECESSOR"
                    },
                    format!(
                        "adjustment {} baseline {:?} does not point at the previous \
                         chain link {}",
                        link.run_id, link.baseline_run_id, previous.run_id
                    ),
                ));
            }
        }
        if link.period != root.period {
            return Err(DomainError::conflict(
                "E_ADJUSTMENT_CHAIN_PERIOD",
                format!(
                    "adjustment chain link {} period {} does not match the root \
                     period {}",
                    link.run_id, link.period, root.period
                ),
            ));
        }
        if !link.employee_ids.contains(&employee_id) {
            return Err(DomainError::conflict(
                "E_ADJUSTMENT_CHAIN_EMPLOYEE_MISSING",
                format!(
                    "employee {employee_id} is missing from adjustment chain link \
                     {} ({:?})",
                    link.run_id, link.kind
                ),
            ));
        }
    }
    Ok(())
}

pub fn compute_run(
    kind: PayrollKind,
    period: BusinessDate,
    inputs: &[PayrollInput],
    employees: &BTreeMap<EmployeeId, Employee>,
    tables: &RateTableSet,
    now: UtcInstant,
) -> DomainResult<PayrollRun> {
    compute_run_with_baseline(
        kind,
        period,
        inputs,
        employees,
        tables,
        &BTreeMap::new(),
        None,
        now,
    )
}

/// Baseline-aware compute: Adjustment lines are corrected-minus-baseline
/// deltas (see `compute_adjustment_line`); `baseline_run_id` stamps the
/// approved Monthly run being corrected for provenance/review binding.
#[allow(clippy::too_many_arguments)]
pub fn compute_run_with_baseline(
    kind: PayrollKind,
    period: BusinessDate,
    inputs: &[PayrollInput],
    employees: &BTreeMap<EmployeeId, Employee>,
    tables: &RateTableSet,
    baseline: &BTreeMap<EmployeeId, &PayrollLine>,
    baseline_run_id: Option<PayrollRunId>,
    now: UtcInstant,
) -> DomainResult<PayrollRun> {
    let mut run = PayrollRun::new(kind, period, now);
    if kind == PayrollKind::Monthly && period.day() != 1 {
        return Err(DomainError::validation(
            "E_PAYROLL_PERIOD",
            format!("a monthly payroll period must be the first of the month, not {period}"),
        ));
    }
    if kind != PayrollKind::Adjustment && baseline_run_id.is_some() {
        return Err(DomainError::conflict(
            "E_ADJUSTMENT_BASELINE_KIND",
            "only an adjustment run may carry a baseline predecessor stamp",
        ));
    }
    if inputs.is_empty() {
        return Err(DomainError::validation(
            "E_PAYROLL_EMPTY",
            "a payroll run needs at least one employee input",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for input in inputs {
        if !seen.insert(input.employee_id) {
            return Err(DomainError::validation(
                "E_PAYROLL_DUPLICATE",
                format!(
                    "employee {} appears twice in the same run",
                    input.employee_id
                ),
            ));
        }
        let employee = employees.get(&input.employee_id);
        let (line, mut anomalies) = match kind {
            PayrollKind::Monthly => compute_monthly_line(input, employee, tables, period)?,
            PayrollKind::Adjustment => compute_adjustment_line(
                input,
                employee,
                tables,
                period,
                baseline.get(&input.employee_id).copied(),
            )?,
            PayrollKind::Thr => compute_thr_line(input, employee, tables, period)?,
            PayrollKind::Final => compute_final_line(input, employee, tables, period)?,
        };
        run.lines.push(line);
        run.anomalies.append(&mut anomalies);
    }
    run.baseline_run_id = baseline_run_id;
    run.totals = PayrollTotals::from_lines(&run.lines)?;
    // Provenance: record every table this run kind actually consulted
    // (present in the set, usable or not — an unusable consulted table is
    // exactly what the anomalies are about), not a fixed monthly list.
    let consulted: &[RateTableKind] = match kind {
        PayrollKind::Monthly | PayrollKind::Adjustment => &[
            RateTableKind::BpjsKesehatan,
            RateTableKind::BpjsKetenagakerjaanJht,
            RateTableKind::BpjsKetenagakerjaanJp,
            RateTableKind::BpjsJkk,
            RateTableKind::BpjsJkm,
            RateTableKind::Pph21Ter,
            RateTableKind::Pph21Ptkp,
            RateTableKind::OvertimePremium,
            RateTableKind::MinimumWage,
        ],
        PayrollKind::Thr => &[RateTableKind::ThrFormula, RateTableKind::Pph21Ter],
        PayrollKind::Final => &[
            RateTableKind::BpjsKesehatan,
            RateTableKind::BpjsKetenagakerjaanJht,
            RateTableKind::BpjsKetenagakerjaanJp,
            RateTableKind::BpjsJkk,
            RateTableKind::BpjsJkm,
            RateTableKind::Pph21Ter,
            RateTableKind::Pph21Ptkp,
            RateTableKind::OvertimePremium,
            RateTableKind::MinimumWage,
            RateTableKind::SeveranceFormula,
        ],
    };
    for table_kind in consulted {
        if let Some(table) = tables.get(*table_kind) {
            run.rate_table_ids.push(table.id);
        }
    }
    run.status = RunStatus::Computed;
    run.computed_at = Some(now);
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::EmployeeId;

    fn day() -> BusinessDate {
        BusinessDate::parse("2026-11-01").unwrap()
    }

    fn now() -> UtcInstant {
        UtcInstant::from_millis(1_760_000_000_000).unwrap()
    }

    fn table(kind: RateTableKind, entries: Vec<RateEntry>) -> RateTable {
        RateTable {
            id: RateTableId::new(),
            kind,
            effective_from: BusinessDate::parse("2026-01-01").unwrap(),
            effective_to: None,
            verified: true,
            verified_by: Some("Rina".into()),
            verified_at: Some(now()),
            source_note: Some("operator-verified fixture".into()),
            entries,
        }
    }

    #[test]
    fn rate_table_hash_tracks_content_not_verification_metadata() {
        let mut table = table(
            RateTableKind::BpjsKesehatan,
            vec![RateEntry::shares(None, 100, 400)],
        );
        let original = table.content_hash();
        table.verified_by = Some("Another operator".into());
        table.source_note = Some("new source note".into());
        assert_eq!(table.content_hash(), original);
        table.entries[0].employee_share_bp = 101;
        assert_ne!(table.content_hash(), original);
    }

    #[test]
    fn payroll_run_hash_tracks_lines_but_not_workflow_status() {
        let mut run = PayrollRun::new(PayrollKind::Final, day(), now());
        run.status = RunStatus::Computed;
        run.lines.push(PayrollLine {
            employee_id: EmployeeId::new(),
            employee_name: "Ayu".into(),
            base_salary: Money::from_rupiah(1_000_000).unwrap(),
            allowances: Money::ZERO,
            overtime_pay: Money::ZERO,
            bonus: Money::ZERO,
            additional_allowance: Money::ZERO,
            gross: Money::from_rupiah(1_000_000).unwrap(),
            bpjs_kesehatan_employee: Money::ZERO,
            bpjs_jht_employee: Money::ZERO,
            bpjs_jp_employee: Money::ZERO,
            pph21: Money::ZERO,
            other_deductions: Money::ZERO,
            loan_deduction: Money::ZERO,
            total_deductions: Money::ZERO,
            net: Money::from_rupiah(1_000_000).unwrap(),
            bpjs_kesehatan_employer: Money::ZERO,
            bpjs_jht_employer: Money::ZERO,
            bpjs_jp_employer: Money::ZERO,
            bpjs_jkk_employer: Money::ZERO,
            bpjs_jkm_employer: Money::ZERO,
            employer_cost: Money::from_rupiah(1_000_000).unwrap(),
            thr_months_bp: None,
            severance_pay: Money::ZERO,
            leave_payout: Money::ZERO,
            notes: Vec::new(),
        });
        run.totals = PayrollTotals::from_lines(&run.lines).unwrap();
        let original = run.content_hash();
        run.status = RunStatus::Approved;
        run.approved_at = Some(now());
        assert_eq!(run.content_hash(), original);
        run.lines[0].net = Money::from_rupiah(999_000).unwrap();
        assert_ne!(run.content_hash(), original);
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
                RateEntry {
                    key: None,
                    employee_share_bp: 50,
                    employer_share_bp: 0,
                    wage_cap: None,
                    flat_amount: None,
                    multiplier_bp: None,
                    lower_bound: Some(Money::from_rupiah(0).unwrap()),
                    upper_bound: Some(Money::from_rupiah(10_000_000).unwrap()),
                    hours_per_month: None,
                    note: None,
                },
                RateEntry {
                    key: None,
                    employee_share_bp: 100,
                    employer_share_bp: 0,
                    wage_cap: None,
                    flat_amount: None,
                    multiplier_bp: None,
                    lower_bound: Some(Money::from_rupiah(10_000_000).unwrap()),
                    upper_bound: Some(Money::from_rupiah(100_000_000).unwrap()),
                    hours_per_month: None,
                    note: None,
                },
            ],
            RateTableKind::Pph21Ptkp => vec![
                RateEntry::flat(Some("personal"), Money::from_rupiah(54_000_000).unwrap()),
                RateEntry::flat(Some("dependent"), Money::from_rupiah(4_500_000).unwrap()),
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
            RateTableKind::Pph21Annual => {
                let bracket = |lower: i64, upper: Option<i64>, rate: i64| RateEntry {
                    key: Some("bracket".into()),
                    employee_share_bp: 0,
                    employer_share_bp: 0,
                    wage_cap: None,
                    flat_amount: None,
                    multiplier_bp: Some(rate),
                    lower_bound: Some(Money::from_rupiah(lower).unwrap()),
                    upper_bound: upper.map(|value| Money::from_rupiah(value).unwrap()),
                    hours_per_month: None,
                    note: None,
                };
                vec![
                    RateEntry {
                        key: Some("occupational".into()),
                        employee_share_bp: 0,
                        employer_share_bp: 0,
                        wage_cap: None,
                        flat_amount: Some(Money::from_rupiah(6_000_000).unwrap()),
                        multiplier_bp: Some(500),
                        lower_bound: None,
                        upper_bound: None,
                        hours_per_month: None,
                        note: None,
                    },
                    bracket(0, Some(60_000_000), 500),
                    bracket(60_000_000, Some(250_000_000), 1_500),
                    bracket(250_000_000, Some(500_000_000), 2_500),
                    bracket(500_000_000, Some(5_000_000_000), 3_000),
                    bracket(5_000_000_000, None, 3_500),
                ]
            }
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
            RateTableKind::MinimumWage => {
                vec![RateEntry::flat(
                    None,
                    Money::from_rupiah(5_000_000).unwrap(),
                )]
            }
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
            RateTableKind::Pph21Annual,
            RateTableKind::OvertimePremium,
            RateTableKind::ThrFormula,
            RateTableKind::SeveranceFormula,
            RateTableKind::MinimumWage,
        ] {
            set.insert(table(kind, entries(kind)));
        }
        set
    }

    fn input() -> PayrollInput {
        let mut input = PayrollInput::new(
            EmployeeId::new(),
            "Ayu Lestari",
            Money::from_rupiah(10_000_000).unwrap(),
        );
        input.fixed_allowances = Money::from_rupiah(2_000_000).unwrap();
        input.working_days = 22;
        input.service_months = 30;
        input
    }

    fn employee(input: &PayrollInput) -> Employee {
        let mut employee = Employee::new(
            "E-001",
            "Ayu Lestari",
            "Engineer",
            "Product",
            BusinessDate::parse("2024-01-15").unwrap(),
            now(),
        );
        employee.id = input.employee_id;
        employee.dependents = 1;
        employee.jkk_risk_class = Some(1);
        employee
    }

    fn monthly_line(input: &PayrollInput) -> PayrollLine {
        compute_monthly_line(input, Some(&employee(input)), &tables(), day())
            .unwrap()
            .0
    }

    fn corrected_line(input: &PayrollInput) -> PayrollLine {
        let mut loan_free = input.clone();
        loan_free.loan_deduction = Money::ZERO;
        monthly_line(&loan_free)
    }

    fn adjustment_delta(input: &PayrollInput, baseline: &PayrollLine) -> PayrollLine {
        compute_adjustment_line(
            input,
            Some(&employee(input)),
            &tables(),
            day(),
            Some(baseline),
        )
        .unwrap()
        .0
    }

    fn chain_link(
        run_id: PayrollRunId,
        kind: PayrollKind,
        period: BusinessDate,
        status: RunStatus,
        baseline_run_id: Option<PayrollRunId>,
        employee_ids: Vec<EmployeeId>,
    ) -> AdjustmentChainLink {
        AdjustmentChainLink {
            run_id,
            kind,
            period,
            status,
            baseline_run_id,
            employee_ids,
        }
    }

    fn valid_adjustment_chain(employee_id: EmployeeId) -> Vec<AdjustmentChainLink> {
        let monthly_id = PayrollRunId::new();
        let adj1_id = PayrollRunId::new();
        let adj2_id = PayrollRunId::new();
        vec![
            chain_link(
                monthly_id,
                PayrollKind::Monthly,
                day(),
                RunStatus::Approved,
                None,
                vec![employee_id],
            ),
            chain_link(
                adj1_id,
                PayrollKind::Adjustment,
                day(),
                RunStatus::Approved,
                Some(monthly_id),
                vec![employee_id],
            ),
            chain_link(
                adj2_id,
                PayrollKind::Adjustment,
                day(),
                RunStatus::Approved,
                Some(adj1_id),
                vec![employee_id],
            ),
        ]
    }

    #[test]
    fn monthly_line_reconciles_to_the_sen() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        let line = &run.lines[0];
        line.check_invariants().unwrap();
        assert_eq!(line.gross, Money::from_rupiah(12_000_000).unwrap());
        // 1% + 2% + 1% employee BPJS = 480,000. The fixture TER table is
        // unkeyed (legacy progressive), so PPh 21 prices on gross less the
        // MONTHLY PTKP exemption (58.5m annual / 12 = 4.875m): 0.5% of
        // 7.125m taxable = 35,625. (Subtracting the full annual PTKP from
        // one month — the old behaviour — silently zeroed this tax.)
        assert_eq!(
            line.bpjs_kesehatan_employee,
            Money::from_rupiah(120_000).unwrap()
        );
        assert_eq!(line.pph21, Money::from_rupiah(35_625).unwrap());
        assert_eq!(line.total_deductions, Money::from_rupiah(515_625).unwrap());
        assert_eq!(line.net, Money::from_rupiah(11_484_375).unwrap());
        assert_eq!(line.employer_cost, Money::from_rupiah(1_228_800).unwrap());
        assert_eq!(run.totals.net, Money::from_rupiah(11_484_375).unwrap());
    }

    #[test]
    fn absence_prorates_wages_but_not_overtime() {
        let mut input = input();
        input.absence_days = 2;
        input.overtime_minutes = 120;
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        let line = &run.lines[0];
        assert_eq!(line.base_salary, Money::from_sen(909_090_909));
        assert_eq!(line.allowances, Money::from_sen(181_818_182));
        assert!(line.overtime_pay > Money::ZERO);
        line.check_invariants().unwrap();
    }

    #[test]
    fn ptkp_exemption_respects_status_suffix_and_caps_dependents() {
        let set = tables();
        let table = set.get(RateTableKind::Pph21Ptkp).unwrap();
        let mut employee = employee(&input());
        // TK/0 counts no dependents even when the raw family count says 3.
        employee.ptkp_status = Some("TK/0".into());
        employee.dependents = 3;
        assert_eq!(
            ptkp_exemption(Some(&employee), table).unwrap(),
            Money::from_rupiah(54_000_000).unwrap()
        );
        // K/3 = married unit + 3 recognized dependents, whatever the raw count.
        employee.ptkp_status = Some("K/3".into());
        employee.dependents = 9;
        assert_eq!(
            ptkp_exemption(Some(&employee), table).unwrap(),
            Money::from_rupiah(72_000_000).unwrap()
        );
        // No status: fall back to the dependents field, capped at three.
        employee.ptkp_status = None;
        employee.dependents = 10;
        assert_eq!(
            ptkp_exemption(Some(&employee), table).unwrap(),
            Money::from_rupiah(67_500_000).unwrap()
        );
    }

    #[test]
    fn minimum_wage_compares_full_monthly_wage_not_prorated_pay() {
        // Wage exactly at the 5m minimum, half the month unpaid: the
        // prorated paid wage is below the minimum but the monthly wage
        // is not — no blocking anomaly.
        let mut input = input();
        input.base_salary = Money::from_rupiah(5_000_000).unwrap();
        input.fixed_allowances = Money::ZERO;
        input.absence_days = 11;
        let emp1 = employee(&input);
        let (_line, anomalies) =
            compute_monthly_line(&input, Some(&emp1), &tables(), day()).unwrap();
        assert!(
            anomalies.iter().all(|a| a.code != "below_minimum_wage"),
            "prorated pay must not trip the minimum-wage gate: {anomalies:?}"
        );
        // Control: a full-month wage below the minimum still blocks.
        let mut low = input.clone();
        low.base_salary = Money::from_rupiah(4_000_000).unwrap();
        low.absence_days = 0;
        let emp2 = employee(&low);
        let (_line, anomalies) = compute_monthly_line(&low, Some(&emp2), &tables(), day()).unwrap();
        assert!(anomalies.iter().any(|a| a.code == "below_minimum_wage"));
    }

    #[test]
    fn missing_verified_table_blocks_the_run() {
        let mut set = tables();
        set.tables.remove(&RateTableKind::BpjsJkk);
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        assert!(matches!(
            compute_run(
                PayrollKind::Monthly,
                day(),
                std::slice::from_ref(&input),
                &employees,
                &set,
                now()
            ),
            Err(DomainError::RateTableUnverified { .. })
        ));
    }

    #[test]
    fn pph21_is_progressive_not_flat() {
        let table = table(RateTableKind::Pph21Ter, entries(RateTableKind::Pph21Ter));
        let tax =
            compute_pph21(&table, Money::from_rupiah(20_000_000).unwrap(), Money::ZERO).unwrap();
        // 0.5% of 10m + 1% of 10m = 150,000; a flat first-bracket bug would give 200,000.
        assert_eq!(tax, Money::from_rupiah(150_000).unwrap());
    }

    #[test]
    fn thr_caps_an_overgenerous_table_and_flags_bpjs() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Thr,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        let line = &run.lines[0];
        assert_eq!(line.thr_months_bp, Some(10_000));
        assert_eq!(line.gross, Money::from_rupiah(12_000_000).unwrap());
        assert!(
            run.anomalies
                .iter()
                .any(|a| { a.code == "thr_bpjs_unmodelled" && a.severity == Severity::Warning })
        );
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "thr_capped_to_statutory"),
            "the two-month table must be capped, not paid"
        );
        // The fixture TER is unkeyed, so withholding is blocked until the
        // operator supplies the official A/B/C table.
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "thr_pph21_categories_missing")
        );
    }

    #[test]
    fn thr_prorates_below_twelve_months() {
        let mut input = input();
        input.service_months = 5;
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Thr,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        let line = &run.lines[0];
        // Display bp stays the truncated cap, but the amount is priced as
        // exactly 5/12 of the 12m wage with a single rounding.
        assert_eq!(line.thr_months_bp, Some(4_166));
        assert_eq!(line.gross, Money::from_rupiah(5_000_000).unwrap());
    }

    #[test]
    fn jkk_unmatched_risk_class_blocks_instead_of_pricing_zero() {
        let input = input();
        let mut employee = employee(&input);
        employee.jkk_risk_class = Some(5); // fixture table only has class_1
        let employees = BTreeMap::from([(input.employee_id, employee)]);
        let run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        assert!(run.has_blocking_anomalies());
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "jkk_risk_class_not_in_table"),
            "{:?}",
            run.anomalies
        );
        assert_eq!(run.lines[0].bpjs_jkk_employer, Money::ZERO);
    }

    #[test]
    fn ter_keyed_table_missing_employee_category_blocks() {
        let input = input();
        let mut employee = employee(&input);
        employee.ptkp_status = Some("TK/2".into()); // category B
        let employees = BTreeMap::from([(input.employee_id, employee)]);
        let mut set = tables();
        let mut rows = entries(RateTableKind::Pph21Ter);
        for row in &mut rows {
            row.key = Some("A".into()); // keyed, but only category A exists
        }
        set.insert(table(RateTableKind::Pph21Ter, rows));
        let run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &set,
            now(),
        )
        .unwrap();
        assert!(run.has_blocking_anomalies());
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "pph21_categories_missing"),
            "{:?}",
            run.anomalies
        );
        assert_eq!(run.lines[0].pph21, Money::ZERO);
    }

    #[test]
    fn overtime_has_no_phantom_first_tier_for_a_fully_absent_employee() {
        let mut input = input();
        input.absence_days = 22;
        input.overtime_minutes = 120;
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        // Zero paid days: no first-tier minutes exist, so all 120 minutes
        // price at the rest tier (the old max(1, ..) priced the first hour
        // at 1.5x for an employee who worked no days at all).
        assert_eq!(run.lines[0].overtime_pay, Money::from_sen(27_745_665));
    }

    #[test]
    fn present_but_unusable_minimum_wage_table_blocks() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        for replacement in [
            table(
                RateTableKind::MinimumWage,
                vec![RateEntry::shares(None, 0, 0)],
            ),
            {
                let mut unverified = table(
                    RateTableKind::MinimumWage,
                    entries(RateTableKind::MinimumWage),
                );
                unverified.verified = false;
                unverified
            },
        ] {
            let mut set = tables();
            set.insert(replacement);
            let run = compute_run(
                PayrollKind::Monthly,
                day(),
                std::slice::from_ref(&input),
                &employees,
                &set,
                now(),
            )
            .unwrap();
            assert!(
                run.anomalies
                    .iter()
                    .any(|a| a.code == "minimum_wage_unusable"),
                "{:?}",
                run.anomalies
            );
        }
    }

    #[test]
    fn garbage_ptkp_status_blocks_and_ptkp_overflow_errors() {
        let input = input();
        let mut bad_employee = employee(&input);
        bad_employee.ptkp_status = Some("K/9".into());
        let employees = BTreeMap::from([(input.employee_id, bad_employee)]);
        let run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "ptkp_status_invalid"),
            "{:?}",
            run.anomalies
        );

        let set = tables();
        let mut ptkp = set.get(RateTableKind::Pph21Ptkp).unwrap().clone();
        ptkp.entries[1].flat_amount = Some(Money::from_sen(i64::MAX / 2));
        let mut married = employee(&input);
        married.ptkp_status = Some("K/3".into());
        assert!(ptkp_exemption(Some(&married), &ptkp).is_err());
    }

    #[test]
    fn provenance_records_tables_each_kind_consults() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let set = tables();
        let monthly = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &set,
            now(),
        )
        .unwrap();
        for kind in [RateTableKind::OvertimePremium, RateTableKind::MinimumWage] {
            assert!(
                monthly.rate_table_ids.contains(&set.get(kind).unwrap().id),
                "monthly provenance missing {kind:?}"
            );
        }
        let thr = compute_run(
            PayrollKind::Thr,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &set,
            now(),
        )
        .unwrap();
        assert!(
            thr.rate_table_ids
                .contains(&set.get(RateTableKind::ThrFormula).unwrap().id)
        );
        assert!(
            !thr.rate_table_ids
                .contains(&set.get(RateTableKind::BpjsKesehatan).unwrap().id)
        );
    }

    #[test]
    fn final_line_names_the_bpjs_exclusion() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Final,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "final_bpjs_exclusion" && a.detail.contains("BPJS")),
            "{:?}",
            run.anomalies
        );
    }

    #[test]
    fn annual_reconciliation_uses_verified_brackets_and_reports_the_delta() {
        let employee_id = EmployeeId::new();
        let line = PayrollLine {
            employee_id,
            employee_name: "Ayu Lestari".into(),
            base_salary: Money::from_rupiah(10_000_000).unwrap(),
            allowances: Money::ZERO,
            overtime_pay: Money::ZERO,
            bonus: Money::ZERO,
            additional_allowance: Money::ZERO,
            gross: Money::from_rupiah(10_000_000).unwrap(),
            bpjs_kesehatan_employee: Money::ZERO,
            bpjs_jht_employee: Money::from_rupiah(200_000).unwrap(),
            bpjs_jp_employee: Money::from_rupiah(100_000).unwrap(),
            pph21: Money::from_rupiah(150_000).unwrap(),
            other_deductions: Money::ZERO,
            loan_deduction: Money::ZERO,
            total_deductions: Money::from_rupiah(450_000).unwrap(),
            net: Money::from_rupiah(9_550_000).unwrap(),
            bpjs_kesehatan_employer: Money::ZERO,
            bpjs_jht_employer: Money::ZERO,
            bpjs_jp_employer: Money::ZERO,
            bpjs_jkk_employer: Money::ZERO,
            bpjs_jkm_employer: Money::ZERO,
            employer_cost: Money::ZERO,
            thr_months_bp: None,
            severance_pay: Money::ZERO,
            leave_payout: Money::ZERO,
            notes: Vec::new(),
        };
        let mut employee = Employee::new(
            "E-001",
            "Ayu Lestari",
            "Engineer",
            "Product",
            BusinessDate::parse("2024-01-15").unwrap(),
            now(),
        );
        employee.id = employee_id;
        employee.dependents = 1;
        let employees = BTreeMap::from([(employee_id, employee)]);
        let reconciliation = reconcile_annual_pph21(
            2026,
            std::slice::from_ref(&line),
            &employees,
            &tables(),
            day(),
        )
        .unwrap();
        let row = &reconciliation.lines[0];
        assert_eq!(
            row.occupational_allowance,
            Money::from_rupiah(500_000).unwrap()
        );
        assert_eq!(row.ptkp, Money::from_rupiah(58_500_000).unwrap());
        assert_eq!(row.taxable, Money::ZERO);
        assert_eq!(row.tax_due, Money::ZERO);
        assert_eq!(row.over_withheld, Money::from_rupiah(150_000).unwrap());

        let mut high = line.clone();
        high.gross = Money::from_rupiah(600_000_000).unwrap();
        high.bpjs_jht_employee = Money::from_rupiah(12_000_000).unwrap();
        high.bpjs_jp_employee = Money::from_rupiah(6_000_000).unwrap();
        high.pph21 = Money::from_rupiah(90_000_000).unwrap();
        let reconciliation =
            reconcile_annual_pph21(2026, &[high], &employees, &tables(), day()).unwrap();
        let row = &reconciliation.lines[0];
        assert_eq!(
            row.occupational_allowance,
            Money::from_rupiah(6_000_000).unwrap()
        );
        assert_eq!(row.taxable, Money::from_rupiah(517_500_000).unwrap());
        assert_eq!(row.tax_due, Money::from_rupiah(99_250_000).unwrap());
        assert_eq!(row.over_withheld, Money::from_rupiah(-9_250_000).unwrap());
    }

    #[test]
    fn ter_category_table_uses_the_gross_bracket_not_annual_ptkp() {
        let table = RateTable {
            id: RateTableId::new(),
            kind: RateTableKind::Pph21Ter,
            effective_from: BusinessDate::parse("2026-01-01").unwrap(),
            effective_to: None,
            verified: true,
            verified_by: Some("Rina".into()),
            verified_at: Some(now()),
            source_note: Some("synthetic TER fixture".into()),
            entries: vec![
                RateEntry {
                    key: Some("A".into()),
                    employee_share_bp: 100,
                    employer_share_bp: 0,
                    wage_cap: None,
                    flat_amount: None,
                    multiplier_bp: None,
                    lower_bound: Some(Money::from_rupiah(0).unwrap()),
                    upper_bound: Some(Money::from_rupiah(10_000_000).unwrap()),
                    hours_per_month: None,
                    note: None,
                },
                RateEntry {
                    key: Some("A".into()),
                    employee_share_bp: 200,
                    employer_share_bp: 0,
                    wage_cap: None,
                    flat_amount: None,
                    multiplier_bp: None,
                    lower_bound: Some(Money::from_rupiah(10_000_000).unwrap()),
                    upper_bound: Some(Money::from_rupiah(20_000_000).unwrap()),
                    hours_per_month: None,
                    note: None,
                },
            ],
        };
        assert_eq!(
            compute_pph21_ter(&table, Money::from_rupiah(12_000_000).unwrap(), "A").unwrap(),
            Some(Money::from_rupiah(240_000).unwrap())
        );
        assert_eq!(
            compute_pph21_ter(&table, Money::from_rupiah(12_000_000).unwrap(), "C").unwrap(),
            None
        );
    }

    #[test]
    fn adjustment_runs_price_corrected_minus_approved_baseline() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        // Without a baseline the run is blocked, never silently full-price.
        let unbased = compute_run(
            PayrollKind::Adjustment,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        assert!(
            unbased
                .anomalies
                .iter()
                .any(|anomaly| anomaly.code == "adjustment_baseline_missing")
        );
        assert!(unbased.has_blocking_anomalies());

        // Approved monthly baseline, then a corrected input with a bonus.
        let monthly = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        let baseline_line = &monthly.lines[0];
        let mut corrected = input.clone();
        corrected.bonus = Money::from_rupiah(1_500_000).unwrap();
        let baseline = BTreeMap::from([(input.employee_id, baseline_line)]);
        let run = compute_run_with_baseline(
            PayrollKind::Adjustment,
            day(),
            std::slice::from_ref(&corrected),
            &employees,
            &tables(),
            &baseline,
            Some(monthly.id),
            now(),
        )
        .unwrap();
        assert_eq!(run.baseline_run_id, Some(monthly.id));
        let delta = &run.lines[0];
        assert_eq!(delta.bonus, corrected.bonus);
        assert_eq!(delta.base_salary, Money::ZERO);
        assert_eq!(delta.gross, corrected.bonus);
        assert_eq!(
            delta.net,
            delta.gross.checked_sub(delta.total_deductions).unwrap()
        );
        assert!(
            run.anomalies
                .iter()
                .all(|anomaly| anomaly.code != "adjustment_baseline_missing")
        );
    }

    #[test]
    fn adjustment_reconciles_when_baseline_collected_a_loan() {
        // Loans are excluded from adjustments on BOTH sides: a baseline
        // that collected a loan deduction must still reconcile against
        // the loan-free corrected line (delta totals zero out the loan
        // instead of aborting on the delta invariant).
        let mut baseline_input = input();
        baseline_input.loan_deduction = Money::from_rupiah(500_000).unwrap();
        let employees = BTreeMap::from([(baseline_input.employee_id, employee(&baseline_input))]);
        let monthly = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&baseline_input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        assert_eq!(
            monthly.lines[0].loan_deduction,
            Money::from_rupiah(500_000).unwrap()
        );
        let baseline = BTreeMap::from([(baseline_input.employee_id, &monthly.lines[0])]);
        let run = compute_run_with_baseline(
            PayrollKind::Adjustment,
            day(),
            std::slice::from_ref(&baseline_input),
            &employees,
            &tables(),
            &baseline,
            Some(monthly.id),
            now(),
        )
        .unwrap();
        let delta = &run.lines[0];
        assert_eq!(delta.loan_deduction, Money::ZERO);
        assert_eq!(delta.gross, Money::ZERO);
        assert_eq!(delta.total_deductions, Money::ZERO);
        assert_eq!(delta.net, Money::ZERO);
    }

    #[test]
    fn adjustment_chain_rejects_empty_and_missing_predecessor() {
        let employee_id = EmployeeId::new();
        let error = validate_adjustment_chain(&[], employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_EMPTY");

        let mut chain = valid_adjustment_chain(employee_id);
        chain[1].baseline_run_id = Some(PayrollRunId::new());
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_MISSING_PREDECESSOR");

        let mut chain = valid_adjustment_chain(employee_id);
        chain[1].baseline_run_id = None;
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_MISSING_PREDECESSOR");

        let mut chain = valid_adjustment_chain(employee_id);
        chain[0].kind = PayrollKind::Adjustment;
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_ROOT");
    }

    #[test]
    fn adjustment_chain_rejects_unapproved_links() {
        let employee_id = EmployeeId::new();

        let mut chain = valid_adjustment_chain(employee_id);
        chain[0].status = RunStatus::Computed;
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_UNAPPROVED");

        let mut chain = valid_adjustment_chain(employee_id);
        let adj1_id = chain[1].run_id;
        chain[1].status = RunStatus::Computed;
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_UNAPPROVED");
        assert!(error.to_string().contains(&adj1_id.to_string()), "{error}");
    }

    #[test]
    fn adjustment_chain_rejects_wrong_period() {
        let employee_id = EmployeeId::new();
        let mut chain = valid_adjustment_chain(employee_id);
        chain[2].period = BusinessDate::parse("2026-10-01").unwrap();
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_PERIOD");
    }

    #[test]
    fn adjustment_chain_rejects_cycles() {
        let employee_id = EmployeeId::new();

        let mut chain = valid_adjustment_chain(employee_id);
        chain[1].baseline_run_id = Some(chain[1].run_id);
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_CYCLE");

        let mut chain = valid_adjustment_chain(employee_id);
        chain[2].run_id = chain[1].run_id;
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_CYCLE");
    }

    #[test]
    fn adjustment_chain_rejects_employee_missing_from_a_link() {
        let employee_id = EmployeeId::new();

        let mut chain = valid_adjustment_chain(employee_id);
        let adj1_id = chain[1].run_id;
        chain[1].employee_ids.clear();
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_EMPLOYEE_MISSING");
        assert!(error.to_string().contains(&adj1_id.to_string()), "{error}");

        let mut chain = valid_adjustment_chain(employee_id);
        let root_id = chain[0].run_id;
        chain[0].employee_ids = vec![EmployeeId::new()];
        let error = validate_adjustment_chain(&chain, employee_id).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_CHAIN_EMPLOYEE_MISSING");
        assert!(error.to_string().contains(&root_id.to_string()), "{error}");
    }

    #[test]
    fn effective_baseline_line_rejects_overflow_and_employee_mismatch() {
        let monthly = monthly_line(&input());

        let mut huge_monthly = monthly.clone();
        huge_monthly.gross = Money::from_sen(i64::MAX);
        let mut delta = monthly.clone();
        delta.gross = Money::from_sen(1);
        let error = effective_baseline_line(&huge_monthly, &[&delta]).unwrap_err();
        assert_eq!(error.code(), "E_MONEY");
        assert!(matches!(error, DomainError::Money(_)));

        let mut other_employee = monthly.clone();
        other_employee.employee_id = EmployeeId::new();
        let error = effective_baseline_line(&monthly, &[&other_employee]).unwrap_err();
        assert_eq!(error.code(), "E_ADJUSTMENT_EMPLOYEE_MISMATCH");
    }

    #[test]
    fn adjustment_chain_accepts_valid_root_to_newest_chain() {
        let employee_id = EmployeeId::new();
        let chain = valid_adjustment_chain(employee_id);
        validate_adjustment_chain(&chain, employee_id).unwrap();
        validate_adjustment_chain(&chain[..1], employee_id).unwrap();

        let base = input();
        let mut run = PayrollRun::new(PayrollKind::Monthly, day(), now());
        run.status = RunStatus::Approved;
        run.lines.push(monthly_line(&base));
        let link = AdjustmentChainLink::from(&run);
        assert_eq!(link.run_id, run.id);
        assert_eq!(link.employee_ids, vec![base.employee_id]);
        validate_adjustment_chain(std::slice::from_ref(&link), base.employee_id).unwrap();
    }

    #[test]
    fn chained_adjustment_two_step_equals_one_step_correction() {
        let base = input();
        let monthly = monthly_line(&base);

        let mut corrected1 = base.clone();
        corrected1.bonus = Money::from_rupiah(1_500_000).unwrap();
        let adj1 = adjustment_delta(&corrected1, &monthly);

        let effective_after_adj1 = effective_baseline_line(&monthly, &[&adj1]).unwrap();
        assert_eq!(effective_after_adj1, corrected_line(&corrected1));
        effective_after_adj1.check_delta_invariants().unwrap();
        effective_after_adj1.check_invariants().unwrap();

        let mut corrected2 = corrected1.clone();
        corrected2.additional_allowance = Money::from_rupiah(700_000).unwrap();
        let adj2 = adjustment_delta(&corrected2, &effective_after_adj1);
        adj2.check_delta_invariants().unwrap();

        let summed = effective_baseline_line(&monthly, &[&adj1, &adj2]).unwrap();
        let expected = corrected_line(&corrected2);
        assert_eq!(summed, expected);

        let adj_total = adjustment_delta(&corrected2, &monthly);
        let one_step = effective_baseline_line(&monthly, &[&adj_total]).unwrap();
        assert_eq!(one_step, expected);
        assert_eq!(summed, one_step);
    }

    #[test]
    fn chained_adjustment_three_links_cumulative_equivalence() {
        let base = input();
        let monthly = monthly_line(&base);

        let mut corrected1 = base.clone();
        corrected1.bonus = Money::from_rupiah(1_500_000).unwrap();
        let adj1 = adjustment_delta(&corrected1, &monthly);
        let effective1 = effective_baseline_line(&monthly, &[&adj1]).unwrap();

        let mut corrected2 = corrected1.clone();
        corrected2.additional_allowance = Money::from_rupiah(700_000).unwrap();
        let adj2 = adjustment_delta(&corrected2, &effective1);
        let effective2 = effective_baseline_line(&monthly, &[&adj1, &adj2]).unwrap();
        assert_eq!(effective2, corrected_line(&corrected2));

        let mut corrected3 = corrected2.clone();
        corrected3.other_deductions = Money::from_rupiah(250_000).unwrap();
        let adj3 = adjustment_delta(&corrected3, &effective2);

        let summed = effective_baseline_line(&monthly, &[&adj1, &adj2, &adj3]).unwrap();
        assert_eq!(summed, corrected_line(&corrected3));
        summed.check_delta_invariants().unwrap();

        let adj_total = adjustment_delta(&corrected3, &monthly);
        assert_eq!(
            effective_baseline_line(&monthly, &[&adj_total]).unwrap(),
            summed
        );
    }

    #[test]
    fn chained_adjustment_reconciles_when_monthly_baseline_collected_a_loan() {
        let mut base = input();
        base.loan_deduction = Money::from_rupiah(500_000).unwrap();
        let monthly = monthly_line(&base);
        assert_eq!(monthly.loan_deduction, Money::from_rupiah(500_000).unwrap());
        assert_eq!(
            effective_baseline_line(&monthly, &[]).unwrap(),
            corrected_line(&base)
        );

        let mut corrected1 = base.clone();
        corrected1.bonus = Money::from_rupiah(1_500_000).unwrap();
        let adj1 = adjustment_delta(&corrected1, &monthly);
        assert_eq!(adj1.loan_deduction, Money::ZERO);

        let effective1 = effective_baseline_line(&monthly, &[&adj1]).unwrap();
        assert_eq!(effective1.loan_deduction, Money::ZERO);
        assert_eq!(effective1, corrected_line(&corrected1));

        let mut corrected2 = corrected1.clone();
        corrected2.additional_allowance = Money::from_rupiah(700_000).unwrap();
        let adj2 = adjustment_delta(&corrected2, &effective1);

        let summed = effective_baseline_line(&monthly, &[&adj1, &adj2]).unwrap();
        assert_eq!(summed.loan_deduction, Money::ZERO);
        assert_eq!(summed, corrected_line(&corrected2));
        summed.check_invariants().unwrap();
    }

    #[test]
    fn final_settlement_includes_severance_and_leave() {
        let mut input = input();
        input.severance_pay = Money::from_rupiah(5_000_000).unwrap();
        input.unused_leave_days_x2 = 5;
        input.leave_payout_per_day = Money::from_rupiah(500_000).unwrap();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let run = compute_run(
            PayrollKind::Final,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        let line = &run.lines[0];
        assert_eq!(line.severance_pay, Money::from_rupiah(5_000_000).unwrap());
        assert_eq!(line.leave_payout, Money::from_rupiah(1_250_000).unwrap());
        line.check_invariants().unwrap();
        assert!(
            run.anomalies
                .iter()
                .any(|a| a.code == "final_tax_review_required")
        );
    }

    #[test]
    fn sign_off_refuses_blocking_anomalies() {
        let input = input();
        let employees = BTreeMap::from([(input.employee_id, employee(&input))]);
        let mut run = compute_run(
            PayrollKind::Monthly,
            day(),
            std::slice::from_ref(&input),
            &employees,
            &tables(),
            now(),
        )
        .unwrap();
        run.anomalies
            .push(PayrollAnomaly::error("x", None, "something is wrong"));
        assert!(run.approve(OperatorId::new(), now()).is_err());
        run.anomalies.clear();
        run.approve(OperatorId::new(), now()).unwrap();
        assert_eq!(run.status, RunStatus::Approved);
    }
}
