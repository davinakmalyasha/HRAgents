//! Outbound email (Resend transport) records and validation.
//!
//! Automated messages are queued as outbox rows (event, recipient,
//! subject, body) and dispatched through the configured Resend API key.
//! Every send attempt and its provider id or error is stored and audited.

use crate::error::{DomainError, DomainResult};
use crate::ids::EmailId;
use crate::time::UtcInstant;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EmailStatus {
    Queued,
    Sent,
    Failed,
}

impl EmailStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sent => "sent",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "queued" => Some(Self::Queued),
            "sent" => Some(Self::Sent),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EmailOutboxEntry {
    pub id: EmailId,
    /// Candidate message this email belongs to (explicit "send via email"
    /// rows). Retrying such a row reconciles the message to sent in the
    /// same transaction.
    #[serde(default)]
    pub message_id: Option<crate::ids::MessageId>,
    /// Stable event name, e.g. `candidate.rejected`, `offer.sent`,
    /// `attendance.punch_decided`, `complaint.reply`.
    pub event: String,
    pub to_address: String,
    pub subject: String,
    pub body: String,
    pub status: EmailStatus,
    pub provider: String,
    pub provider_id: Option<String>,
    pub error: Option<String>,
    pub attempts: u32,
    pub created_at: UtcInstant,
    pub sent_at: Option<UtcInstant>,
}

/// Non-secret Resend configuration (settings key `email.resend.config`).
/// The API key itself is sealed separately and never stored here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EmailTransportConfig {
    pub from_name: String,
    pub from_email: String,
    pub reply_to: Option<String>,
    /// Master switch: when false, nothing is sent through Resend and the
    /// UI hides/configures it as off.
    pub enabled: bool,
    /// When true, deterministic lifecycle events (offer sent, rejection,
    /// punch decision, complaint reply) queue and dispatch automated
    /// emails; when false only explicit operator sends leave the app.
    pub automation_enabled: bool,
}

/// Pragmatic address check: exactly one `@`, non-empty local part, a
/// dotted domain, no whitespace or control characters.
pub fn is_valid_email(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 254 {
        return false;
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == ',')
    {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.len() < 3 || domain.contains('@') || !domain.contains('.') {
        return false;
    }
    if domain.starts_with('.') || domain.ends_with('.') {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

impl EmailTransportConfig {
    pub fn validate(&self) -> DomainResult<()> {
        let from_name = self.from_name.trim();
        if from_name.chars().count() > 120
            || from_name
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>' | '"'))
        {
            return Err(DomainError::validation(
                "E_EMAIL_CONFIG",
                "the sender name cannot contain control characters, quotes, or angle brackets",
            ));
        }
        if self.enabled {
            if from_name.is_empty() {
                return Err(DomainError::validation(
                    "E_EMAIL_CONFIG",
                    "a sender name is required to enable email",
                ));
            }
            if !is_valid_email(&self.from_email) {
                return Err(DomainError::validation(
                    "E_EMAIL_CONFIG",
                    "a valid sender email address is required to enable email",
                ));
            }
        }
        if let Some(reply_to) = &self.reply_to
            && !reply_to.trim().is_empty()
            && !is_valid_email(reply_to)
        {
            return Err(DomainError::validation(
                "E_EMAIL_CONFIG",
                "the reply-to address is not a valid email",
            ));
        }
        Ok(())
    }

    pub fn formatted_from(&self) -> String {
        if self.from_name.trim().is_empty() {
            self.from_email.trim().to_owned()
        } else {
            format!("{} <{}>", self.from_name.trim(), self.from_email.trim())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_validation_and_status_parsing() {
        assert!(is_valid_email("hr@example.co.id"));
        assert!(!is_valid_email("hr@example"));
        assert!(!is_valid_email("hr example@x.com"));
        assert!(!is_valid_email("a@@b.com"));
        assert!(!is_valid_email(""));
        assert_eq!(EmailStatus::parse("SENT"), Some(EmailStatus::Sent));
        assert_eq!(EmailStatus::parse("nope"), None);
        let config = EmailTransportConfig {
            from_name: "HR".into(),
            from_email: "hr@example.co.id".into(),
            reply_to: Some("bad".into()),
            enabled: true,
            automation_enabled: false,
        };
        assert!(config.validate().is_err());
        let valid = EmailTransportConfig {
            reply_to: None,
            ..config
        };
        assert!(valid.validate().is_ok());
        assert_eq!(valid.formatted_from(), "HR <hr@example.co.id>");
        let disabled = EmailTransportConfig::default();
        assert!(disabled.validate().is_ok());
    }
}
