//! Outbound email through Resend: configuration (API key sealed via
//! DPAPI like the provider key), explicit sends (candidate messages,
//! test email), retrying the outbox, and best-effort automated lifecycle
//! emails when automation is enabled.
//!
//! The HTTP base URL defaults to `https://api.resend.com`; tests point
//! `HRAGENTS_RESEND_BASE_URL` at a local stub server.

use super::{AppError, AppResult, AppService};
use hragents_core::Role;
use hragents_core::email::{EmailOutboxEntry, EmailStatus, EmailTransportConfig, is_valid_email};
use hragents_core::error::DomainError;
use hragents_core::hiring_comms::{CandidateMessage, MessageKind, MessageStatus};
use hragents_core::ids::{EmailId, MessageId};
use hragents_core::time::UtcInstant;
use serde::{Deserialize, Serialize};

pub const EMAIL_CONFIG_KEY: &str = "email.resend.config";
const RESEND_KEY_FILE: &str = "resend.key";

fn validation(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::validation(code, message))
}

fn conflict(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::conflict(code, message))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailConfigView {
    pub config: EmailTransportConfig,
    pub configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailConfigInput {
    pub from_name: String,
    pub from_email: String,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub automation_enabled: bool,
    /// New Resend API key; empty/None keeps the currently sealed key.
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_key: bool,
}

fn resend_base_url() -> String {
    std::env::var("HRAGENTS_RESEND_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://api.resend.com".to_owned())
}

impl AppService {
    fn email_transport_config(&self) -> AppResult<EmailTransportConfig> {
        let config = self
            .store()
            .setting(EMAIL_CONFIG_KEY)?
            .and_then(|value| serde_json::from_value::<EmailTransportConfig>(value).ok())
            .unwrap_or_default();
        Ok(config)
    }

    fn resend_api_key(&self) -> Option<String> {
        if let Some(memory) = &self.resend_key_memory
            && !memory.trim().is_empty()
        {
            return Some(memory.clone());
        }
        let dir = self.data_dir.as_ref()?;
        let bytes = hragents_store::keyfile::open_sealed_file(&dir.join(RESEND_KEY_FILE))
            .ok()
            .flatten()?;
        String::from_utf8(bytes)
            .ok()
            .filter(|key| !key.trim().is_empty())
    }

    fn persist_resend_key(&mut self, api_key: &str) -> AppResult<()> {
        let trimmed = api_key.trim();
        if trimmed.is_empty() {
            return Err(validation("E_EMAIL_KEY", "API key Resend kosong"));
        }
        if let Some(dir) = self.data_dir.clone() {
            hragents_store::keyfile::seal_file(&dir.join(RESEND_KEY_FILE), trimmed.as_bytes())
                .map_err(|error| {
                    validation(
                        "E_EMAIL_KEY",
                        format!("could not seal the API key: {error}"),
                    )
                })?;
        }
        self.resend_key_memory = Some(trimmed.to_owned());
        Ok(())
    }

    fn clear_resend_key(&mut self) {
        self.resend_key_memory = None;
        if let Some(dir) = self.data_dir.clone() {
            let _ = std::fs::remove_file(dir.join(RESEND_KEY_FILE));
        }
    }

    pub fn email_config(&self) -> AppResult<EmailConfigView> {
        self.require_session_pub()?;
        let config = self.email_transport_config()?;
        let configured = self.resend_api_key().is_some();
        Ok(EmailConfigView { config, configured })
    }

    /// Save the Resend configuration: admin/operator seat with fresh
    /// re-auth; the API key is sealed and never written to settings or
    /// audit payloads.
    pub fn save_email_config(&mut self, input: EmailConfigInput) -> AppResult<EmailConfigView> {
        let now = UtcInstant::now();
        let session = self.require_reauth_pub()?;
        if !matches!(session.role, Role::HrOperator | Role::HrAdmin) {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        let config = EmailTransportConfig {
            from_name: input.from_name.trim().to_owned(),
            from_email: input.from_email.trim().to_owned(),
            reply_to: input
                .reply_to
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            enabled: input.enabled,
            automation_enabled: input.automation_enabled,
        };
        config.validate()?;
        let mut key_changed = false;
        if input.clear_key {
            self.clear_resend_key();
            key_changed = true;
        }
        if let Some(key) = input
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            self.persist_resend_key(key)?;
            key_changed = true;
        }
        if config.enabled && self.resend_api_key().is_none() {
            return Err(validation(
                "E_EMAIL_KEY",
                "atur API key Resend sebelum mengaktifkan email",
            ));
        }
        let value =
            serde_json::to_value(&config).map_err(|error| AppError::Export(error.to_string()))?;
        self.transact_audit(
            "email.config_saved",
            "email_config",
            "resend",
            serde_json::json!({
                "from_email": config.from_email,
                "enabled": config.enabled,
                "automation_enabled": config.automation_enabled,
                "key_changed": key_changed,
            }),
            now,
            |tx| {
                tx.set_setting(EMAIL_CONFIG_KEY, &value, now)?;
                Ok(())
            },
        )?;
        let configured = self.resend_api_key().is_some();
        Ok(EmailConfigView { config, configured })
    }

    fn send_via_resend(
        config: &EmailTransportConfig,
        api_key: &str,
        to: &str,
        subject: &str,
        body: &str,
    ) -> Result<String, String> {
        let url = format!("{}/emails", resend_base_url().trim_end_matches('/'));
        let mut payload = serde_json::json!({
            "from": config.formatted_from(),
            "to": [to],
            "subject": subject,
            "text": body,
        });
        if let Some(reply_to) = &config.reply_to
            && !reply_to.trim().is_empty()
        {
            payload["reply_to"] = serde_json::json!(reply_to.trim());
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|error| format!("http client: {error}"))?;
        let response = client
            .post(&url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .json(&payload)
            .send()
            .map_err(|error| format!("request failed: {error}"))?;
        let status = response.status();
        let text = response.text().unwrap_or_default();
        if !status.is_success() {
            let snippet: String = text.chars().take(300).collect();
            return Err(format!("Resend HTTP {}: {}", status.as_u16(), snippet));
        }
        let id = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("id")
                    .and_then(|id| id.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        Ok(id)
    }

    /// Persist the outbox row for an attempt and return whether the send
    /// succeeded; the row is always saved (sent or failed).
    fn record_email_attempt(
        &mut self,
        actor: hragents_core::audit::AuditActor,
        mut entry: EmailOutboxEntry,
        config: &EmailTransportConfig,
        api_key: Option<String>,
    ) -> EmailOutboxEntry {
        let now = UtcInstant::now();
        entry.attempts += 1;
        let outcome = match api_key {
            Some(key) => {
                Self::send_via_resend(config, &key, &entry.to_address, &entry.subject, &entry.body)
            }
            None => Err("Resend API key belum diatur".to_owned()),
        };
        match outcome {
            Ok(provider_id) => {
                entry.status = EmailStatus::Sent;
                entry.provider_id = Some(provider_id);
                entry.error = None;
                entry.sent_at = Some(now);
            }
            Err(error) => {
                entry.status = EmailStatus::Failed;
                entry.error = Some(error);
            }
        }
        let saved = entry.clone();
        let audit_payload = serde_json::json!({
            "event": saved.event,
            "to": saved.to_address,
            "status": saved.status.as_str(),
            "attempts": saved.attempts,
            "provider_id": saved.provider_id,
            "error": saved.error,
        });
        let _ = self.store_mut().transact(|tx| {
            tx.save_email_outbox_entry(&saved)?;
            tx.append_audit(
                &actor,
                if saved.status == EmailStatus::Sent {
                    "email.sent"
                } else {
                    "email.failed"
                },
                "email_outbox",
                &saved.id.to_string(),
                audit_payload,
                now,
            )?;
            Ok(())
        });
        saved
    }

    /// Automated lifecycle email: no-op unless email is enabled AND
    /// automation is on. Best effort (never fails the business action).
    pub(crate) fn queue_automated_email(
        &mut self,
        event: &str,
        to: Option<String>,
        subject: &str,
        body: &str,
    ) {
        let Ok(config) = self.email_transport_config() else {
            return;
        };
        if !(config.enabled && config.automation_enabled) {
            return;
        }
        let Some(to) = to.map(|value| value.trim().to_owned()) else {
            return;
        };
        if !is_valid_email(&to) {
            return;
        }
        let now = UtcInstant::now();
        let entry = EmailOutboxEntry {
            id: EmailId::new(),
            event: event.to_owned(),
            to_address: to,
            subject: subject.to_owned(),
            body: body.to_owned(),
            status: EmailStatus::Queued,
            provider: "resend".to_owned(),
            provider_id: None,
            error: None,
            attempts: 0,
            created_at: now,
            sent_at: None,
        };
        let key = self.resend_api_key();
        let actor = hragents_core::audit::AuditActor::system("email_automation");
        let _ = self.record_email_attempt(actor, entry, &config, key);
    }

    pub fn send_test_email(&mut self, to: &str) -> AppResult<EmailOutboxEntry> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let to = to.trim();
        if !is_valid_email(to) {
            return Err(validation("E_EMAIL_TO", "alamat email tujuan tidak valid"));
        }
        let config = self.email_transport_config()?;
        if !config.enabled {
            return Err(validation(
                "E_EMAIL_DISABLED",
                "email Resend belum diaktifkan",
            ));
        }
        let key = self
            .resend_api_key()
            .ok_or_else(|| validation("E_EMAIL_KEY", "Resend API key belum diatur"))?;
        let entry = EmailOutboxEntry {
            id: EmailId::new(),
            event: "test".to_owned(),
            to_address: to.to_owned(),
            subject: "Tes email HRAgents".to_owned(),
            body: "Ini adalah email uji dari HRAgents. Konfigurasi Resend Anda berfungsi."
                .to_owned(),
            status: EmailStatus::Queued,
            provider: "resend".to_owned(),
            provider_id: None,
            error: None,
            attempts: 0,
            created_at: now,
            sent_at: None,
        };
        let actor = self.actor()?;
        let saved = self.record_email_attempt(actor, entry, &config, Some(key));
        if saved.status != EmailStatus::Sent {
            return Err(validation(
                "E_EMAIL_SEND",
                saved
                    .error
                    .unwrap_or_else(|| "email gagal dikirim".to_owned()),
            ));
        }
        Ok(saved)
    }

    /// Send a drafted candidate message through Resend email and mark the
    /// message sent (same gate as the manual mark-sent act, plus the
    /// candidate's email address and consent).
    pub fn send_candidate_message_email(
        &mut self,
        message_id: MessageId,
    ) -> AppResult<EmailOutboxEntry> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let message = self
            .store()
            .list_messages(None)?
            .into_iter()
            .find(|item| item.id == message_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "message",
                    id: message_id.to_string(),
                })
            })?;
        if message.status == MessageStatus::Sent {
            return Err(conflict(
                "E_MESSAGE_SENT",
                "pesan ini sudah ditandai terkirim",
            ));
        }
        if message.status == MessageStatus::Cancelled {
            return Err(conflict(
                "E_MESSAGE_CANCELLED",
                "pesan ini sudah dibatalkan",
            ));
        }
        let candidate = self.store().candidate(message.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; messaging is blocked",
            ));
        }
        let to = candidate
            .email
            .as_deref()
            .map(str::trim)
            .filter(|value| is_valid_email(value))
            .map(str::to_owned)
            .ok_or_else(|| {
                validation(
                    "E_CANDIDATE_EMAIL",
                    "kandidat belum memiliki alamat email yang valid",
                )
            })?;
        let config = self.email_transport_config()?;
        if !config.enabled {
            return Err(validation(
                "E_EMAIL_DISABLED",
                "email Resend belum diaktifkan",
            ));
        }
        let key = self
            .resend_api_key()
            .ok_or_else(|| validation("E_EMAIL_KEY", "Resend API key belum diatur"))?;
        let subject = message
            .subject
            .clone()
            .unwrap_or_else(|| match message.kind {
                MessageKind::Rejection => "Hasil lamaran Anda".to_owned(),
                MessageKind::Offer => "Tawaran kerja".to_owned(),
                MessageKind::Interview => "Undangan wawancara".to_owned(),
                MessageKind::Update => "Informasi lamaran".to_owned(),
            });
        let entry = EmailOutboxEntry {
            id: EmailId::new(),
            event: "candidate.message".to_owned(),
            to_address: to,
            subject,
            body: message.body.clone(),
            status: EmailStatus::Queued,
            provider: "resend".to_owned(),
            provider_id: None,
            error: None,
            attempts: 0,
            created_at: now,
            sent_at: None,
        };
        let actor = self.actor()?;
        let saved = self.record_email_attempt(actor, entry, &config, Some(key));
        if saved.status != EmailStatus::Sent {
            return Err(validation(
                "E_EMAIL_SEND",
                saved
                    .error
                    .unwrap_or_else(|| "email gagal dikirim".to_owned()),
            ));
        }
        let mut sent_message: CandidateMessage = message;
        if sent_message.status == MessageStatus::Draft {
            sent_message.queue()?;
        }
        sent_message.mark_sent(now)?;
        let subject_id = sent_message.id.to_string();
        let outbox_id = saved.id.to_string();
        self.transact_audit(
            "message.sent_email",
            "message",
            &subject_id,
            serde_json::json!({
                "candidate_id": sent_message.candidate_id.to_string(),
                "provider": "resend",
                "provider_id": saved.provider_id,
                "outbox_id": outbox_id,
            }),
            now,
            |tx| {
                tx.save_message(&sent_message)?;
                Ok(())
            },
        )?;
        Ok(saved)
    }

    pub fn list_email_outbox(&self, limit: Option<u32>) -> AppResult<Vec<EmailOutboxEntry>> {
        self.require_session_pub()?;
        Ok(self
            .store()
            .list_email_outbox(limit.unwrap_or(100).clamp(1, 500) as usize)?)
    }

    pub fn retry_email_outbox(&mut self, id: EmailId) -> AppResult<EmailOutboxEntry> {
        self.require_active_pub()?;
        let entry = self.store().email_outbox_entry(id)?;
        if entry.status == EmailStatus::Sent {
            return Err(conflict("E_EMAIL_SENT", "email ini sudah terkirim"));
        }
        let config = self.email_transport_config()?;
        let key = self.resend_api_key();
        let actor = self.actor()?;
        let saved = self.record_email_attempt(actor, entry, &config, key);
        if saved.status != EmailStatus::Sent {
            return Err(validation(
                "E_EMAIL_SEND",
                saved
                    .error
                    .unwrap_or_else(|| "email gagal dikirim".to_owned()),
            ));
        }
        Ok(saved)
    }
}
