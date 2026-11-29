use crate::audit::hex_sha256;
use crate::ids::OperatorId;
use crate::time::{BusinessDate, UtcInstant};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSubjectKind {
    RateTable,
    Policy,
    PayrollRun,
    AnnualReport,
}

impl ReviewSubjectKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RateTable => "rate_table",
            Self::Policy => "policy",
            Self::PayrollRun => "payroll_run",
            Self::AnnualReport => "annual_report",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewScope {
    RateTable,
    ThrPolicy,
    FinalSettlement,
    AnnualPph21,
}

impl ReviewScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RateTable => "rate_table",
            Self::ThrPolicy => "thr_policy",
            Self::FinalSettlement => "final_settlement",
            Self::AnnualPph21 => "annual_pph21",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StatutoryReview {
    pub id: String,
    pub subject_kind: ReviewSubjectKind,
    pub subject_id: String,
    pub content_hash: String,
    pub reviewer_name: String,
    pub reviewer_firm: Option<String>,
    pub reviewer_reference: String,
    pub reviewed_on: BusinessDate,
    pub scope: ReviewScope,
    pub note: Option<String>,
    pub created_at: UtcInstant,
    pub operator_id: OperatorId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StatutoryReviewStatus {
    pub subject_kind: ReviewSubjectKind,
    pub subject_id: String,
    pub label: String,
    pub content_hash: String,
    pub verified: Option<bool>,
    pub reviewed: bool,
    pub reviewer_name: Option<String>,
    pub reviewed_on: Option<BusinessDate>,
    pub detail: Option<String>,
}

pub fn canonical_json_hash(value: &impl Serialize) -> String {
    hex_sha256(&serde_json::to_vec(value).expect("review payload must serialize"))
}
