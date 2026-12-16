//! Employee complaints (pengaduan) raised from the attendance portal and
//! answered by HR. Complaints are connected to the employee record and
//! can be filed anonymously (HR sees "Anonim" and never the identity);
//! each thread message and status change is audited.

use crate::error::{DomainError, DomainResult};
use crate::ids::{ComplaintId, ComplaintMessageId, EmployeeId, OperatorId};
use crate::time::UtcInstant;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ComplaintCategory {
    Attendance,
    Payroll,
    Workplace,
    Management,
    Other,
}

impl ComplaintCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Attendance => "attendance",
            Self::Payroll => "payroll",
            Self::Workplace => "workplace",
            Self::Management => "management",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "attendance" => Some(Self::Attendance),
            "payroll" => Some(Self::Payroll),
            "workplace" => Some(Self::Workplace),
            "management" => Some(Self::Management),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ComplaintStatus {
    Open,
    InReview,
    Resolved,
    Rejected,
}

impl ComplaintStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::InReview => "in_review",
            Self::Resolved => "resolved",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "open" => Some(Self::Open),
            "in_review" => Some(Self::InReview),
            "resolved" => Some(Self::Resolved),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }

    pub fn is_closed(self) -> bool {
        matches!(self, Self::Resolved | Self::Rejected)
    }
}

pub fn validate_complaint_title(title: &str) -> DomainResult<String> {
    let trimmed = title.trim();
    let length = trimmed.chars().count();
    if !(3..=120).contains(&length) {
        return Err(DomainError::validation(
            "E_COMPLAINT",
            "a complaint title must be 3-120 characters",
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(DomainError::validation(
            "E_COMPLAINT",
            "a complaint title cannot contain control characters or line breaks",
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_complaint_body(body: &str) -> DomainResult<String> {
    let trimmed = body.trim();
    let length = trimmed.chars().count();
    if !(10..=4000).contains(&length) {
        return Err(DomainError::validation(
            "E_COMPLAINT",
            "a complaint message must be 10-4000 characters",
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return Err(DomainError::validation(
            "E_COMPLAINT",
            "a complaint message contains unsupported control characters",
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_complaint_message(body: &str) -> DomainResult<String> {
    let trimmed = body.trim();
    let length = trimmed.chars().count();
    if !(1..=2000).contains(&length) {
        return Err(DomainError::validation(
            "E_COMPLAINT",
            "a complaint reply must be 1-2000 characters",
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return Err(DomainError::validation(
            "E_COMPLAINT",
            "a complaint reply contains unsupported control characters",
        ));
    }
    Ok(trimmed.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Complaint {
    pub id: ComplaintId,
    pub employee_id: EmployeeId,
    /// Anonymous complaints hide the employee identity from the HR views;
    /// the row still links the employee so the portal can show "my
    /// complaints" and HR can never see who filed it in the UI payloads.
    pub anonymous: bool,
    pub category: ComplaintCategory,
    pub title: String,
    pub body: String,
    pub status: ComplaintStatus,
    pub created_at: UtcInstant,
    pub updated_at: UtcInstant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ComplaintAuthor {
    Employee,
    Hr,
}

impl ComplaintAuthor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Employee => "employee",
            Self::Hr => "hr",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "employee" => Some(Self::Employee),
            "hr" => Some(Self::Hr),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ComplaintMessage {
    pub id: ComplaintMessageId,
    pub complaint_id: ComplaintId,
    pub author: ComplaintAuthor,
    pub operator_id: Option<OperatorId>,
    pub body: String,
    pub created_at: UtcInstant,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complaint_parsers_and_validators_are_strict() {
        assert_eq!(
            ComplaintCategory::parse(" ATTENDANCE "),
            Some(ComplaintCategory::Attendance)
        );
        assert_eq!(ComplaintCategory::parse("nope"), None);
        assert_eq!(
            ComplaintStatus::parse("in_review"),
            Some(ComplaintStatus::InReview)
        );
        assert!(ComplaintStatus::Resolved.is_closed());
        assert!(!ComplaintStatus::Open.is_closed());
        assert_eq!(ComplaintAuthor::parse("hr"), Some(ComplaintAuthor::Hr));
        assert!(validate_complaint_title("ab").is_err());
        assert!(validate_complaint_title("  Gaji tidak sesuai  ").unwrap() == "Gaji tidak sesuai");
        assert!(validate_complaint_body("short").is_err());
        assert!(validate_complaint_body("Gaji bulan ini tidak sesuai kesepakatan.").is_ok());
        assert!(validate_complaint_message("ok").is_ok());
        assert!(validate_complaint_message("   ").is_err());
    }
}
