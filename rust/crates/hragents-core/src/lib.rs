//! HRAgents desktop domain core.
//!
//! This crate is deliberately free of Tauri, SQLite, network, and UI
//! dependencies. Every rule that must be reproducible is here, synchronous and
//! testable in milliseconds. Infrastructure crates depend on this one, never the
//! other way round.

pub mod approvals;
pub mod attendance;
pub mod audit;
pub mod auth;
pub mod calendar;
pub mod compensation;
pub mod compliance;
pub mod documents;
pub mod error;
pub mod growth;
pub mod hiring;
pub mod hiring_comms;
pub mod ids;
pub mod interview;
pub mod leave;
pub mod loans;
pub mod logging;
pub mod money;
pub mod notifications;
pub mod offboarding;
pub mod password;
pub mod payroll;
pub mod people;
pub mod policy;
pub mod reminders;
pub mod reports;
pub mod statutory;
pub mod time;

pub use error::{DomainError, DomainResult};
pub use money::Money;
pub use time::{BusinessDate, UtcInstant};

/// Operator roles for the desktop edition. `HrOperator` is the legacy
/// full-access role every pre-v19 install carries; new installs can issue
/// narrower roles so payroll preparation, approval, and audit review can
/// be separated between people (maker–checker at the account level, on
/// top of the per-run separation of duties).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Full HR operator (legacy default). Can do everything.
    HrOperator,
    /// HR administrator: operators, company, compliance, erasure.
    HrAdmin,
    /// Prepares payroll runs and rates; cannot sign off or verify rates.
    PayrollPreparer,
    /// Signs off computed payroll; cannot prepare runs or edit inputs.
    PayrollApprover,
    /// Reads everything, mutates nothing (audit/evidence review seat).
    ReadOnlyAuditor,
}

impl Role {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HrOperator => "hr_operator",
            Self::HrAdmin => "hr_admin",
            Self::PayrollPreparer => "payroll_preparer",
            Self::PayrollApprover => "payroll_approver",
            Self::ReadOnlyAuditor => "read_only_auditor",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "hr_operator" => Self::HrOperator,
            "hr_admin" => Self::HrAdmin,
            "payroll_preparer" => Self::PayrollPreparer,
            "payroll_approver" => Self::PayrollApprover,
            "read_only_auditor" => Self::ReadOnlyAuditor,
            _ => return None,
        })
    }

    /// Full-access roles (legacy installs: everyone is `hr_operator`).
    pub fn is_full_access(self) -> bool {
        matches!(self, Self::HrOperator | Self::HrAdmin)
    }

    pub fn can_mutate(self) -> bool {
        !matches!(self, Self::ReadOnlyAuditor)
    }

    pub fn can_prepare_payroll(self) -> bool {
        matches!(
            self,
            Self::HrOperator | Self::HrAdmin | Self::PayrollPreparer
        )
    }

    pub fn can_approve_payroll(self) -> bool {
        matches!(
            self,
            Self::HrOperator | Self::HrAdmin | Self::PayrollApprover
        )
    }

    pub fn can_administer(self) -> bool {
        matches!(self, Self::HrOperator | Self::HrAdmin)
    }

    /// Compliance mutations (holds, erasure lifecycle, breach response):
    /// full-access roles only. Auditors read compliance records but
    /// never mutate them.
    pub fn can_compliance(self) -> bool {
        matches!(self, Self::HrOperator | Self::HrAdmin)
    }
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
