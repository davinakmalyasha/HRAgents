use crate::reminders::Reminder;
use crate::time::{BusinessDate, UtcInstant};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A persisted, deduplicated reminder. Reminders are recomputed from records,
/// but a notification remembers that the operator already saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Notification {
    pub id: String,
    pub dedupe_key: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    pub due_on: Option<BusinessDate>,
    pub severity: String,
    pub subject_type: String,
    pub subject_id: String,
    pub created_at: UtcInstant,
    pub read_at: Option<UtcInstant>,
    pub dismissed_at: Option<UtcInstant>,
}

impl Notification {
    pub fn from_reminder(reminder: &Reminder, now: UtcInstant) -> Self {
        let due = reminder
            .due_on
            .map_or_else(|| "none".to_owned(), |date| date.to_string());
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            dedupe_key: format!("{}|{}|{}", reminder.kind, reminder.subject_id, due),
            kind: reminder.kind.clone(),
            title: reminder.title.clone(),
            detail: reminder.detail.clone(),
            code: reminder.code.clone(),
            params: reminder.params.clone(),
            due_on: reminder.due_on,
            severity: match reminder.severity {
                crate::reminders::ReminderSeverity::Urgent => "urgent",
                crate::reminders::ReminderSeverity::Warning => "warning",
                crate::reminders::ReminderSeverity::Info => "info",
            }
            .into(),
            subject_type: reminder.subject_type.clone(),
            subject_id: reminder.subject_id.clone(),
            created_at: now,
            read_at: None,
            dismissed_at: None,
        }
    }

    pub fn is_unread(&self) -> bool {
        self.read_at.is_none() && self.dismissed_at.is_none()
    }
}
