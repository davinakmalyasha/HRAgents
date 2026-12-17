//! Outbound email through Resend: configuration (API key sealed via
//! DPAPI like the provider key), explicit sends (candidate messages,
//! test email), outbox dispatch/retry, and automated lifecycle emails.
//!
//! Automated emails are inserted as `queued` outbox rows inside the
//! business action (no network I/O under the service lock); a background
//! worker or `dispatch_queued_emails` delivers them later with a stable
//! Resend `Idempotency-Key`, then records sent/failed plus audit.
//!
//! The HTTP base URL defaults to `https://api.resend.com`; tests point
//! `HRAGENTS_RESEND_BASE_URL` at a loopback stub server (release builds
//! only honor loopback overrides so a sealed API key can never be
//! redirected to an arbitrary host).

use super::{AppError, AppResult, AppService};
use hragents_core::Role;
use hragents_core::audit::AuditActor;
use hragents_core::email::{EmailOutboxEntry, EmailStatus, EmailTransportConfig, is_valid_email};
use hragents_core::error::DomainError;
use hragents_core::hiring_comms::{
    CandidateMessage, MessageChannel, MessageDirection, MessageKind, MessageStatus,
};
use hragents_core::ids::{EmailId, MessageId};
use hragents_core::time::UtcInstant;
use serde::{Deserialize, Serialize};

pub const EMAIL_CONFIG_KEY: &str = "email.resend.config";
const RESEND_KEY_FILE: &str = "resend.key";
const MAX_EMAIL_ATTEMPTS: u32 = 5;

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

#[derive(Clone, Serialize, Deserialize)]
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

impl std::fmt::Debug for EmailConfigInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmailConfigInput")
            .field("from_name", &self.from_name)
            .field("from_email", &self.from_email)
            .field("reply_to", &self.reply_to)
            .field("enabled", &self.enabled)
            .field("automation_enabled", &self.automation_enabled)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("clear_key", &self.clear_key)
            .finish()
    }
}

/// One queued outbox row plus the transport snapshot needed to deliver
/// it without holding the service mutex during network I/O.
#[derive(Clone)]
pub struct EmailDispatchJob {
    pub entry: EmailOutboxEntry,
    pub config: EmailTransportConfig,
    pub api_key: Option<String>,
}

impl std::fmt::Debug for EmailDispatchJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmailDispatchJob")
            .field("entry", &self.entry)
            .field("config", &self.config)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

fn is_loopback_http(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
}

fn resend_base_url() -> String {
    let default = "https://api.resend.com".to_owned();
    let Ok(raw) = std::env::var("HRAGENTS_RESEND_BASE_URL") else {
        return default;
    };
    let trimmed = raw.trim().trim_end_matches('/').to_owned();
    if trimmed.is_empty() {
        return default;
    }
    // Debug builds honor any override; release builds only loopback HTTP
    // (local stub servers) so environment pollution cannot exfiltrate the
    // sealed key to a remote host.
    if cfg!(debug_assertions) || is_loopback_http(&trimmed) {
        trimmed
    } else {
        default
    }
}

fn send_via_resend(
    config: &EmailTransportConfig,
    api_key: &str,
    to: &str,
    subject: &str,
    body: &str,
    idempotency_key: &str,
) -> Result<String, String> {
    let url = format!("{}/emails", resend_base_url());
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
        .header("Idempotency-Key", idempotency_key)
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
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| "Resend response contained no email id".to_owned())?;
    Ok(id)
}

/// Deliver one prepared job (pure network call; no service lock held).
pub fn deliver_email_job(job: &EmailDispatchJob) -> Result<String, String> {
    match &job.api_key {
        Some(key) => send_via_resend(
            &job.config,
            key,
            &job.entry.to_address,
            &job.entry.subject,
            &job.entry.body,
            &job.entry.id.to_string(),
        ),
        None => Err("Resend API key belum diatur".to_owned()),
    }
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

    fn clear_resend_key(&mut self) -> AppResult<()> {
        self.resend_key_memory = None;
        if let Some(dir) = self.data_dir.clone() {
            match std::fs::remove_file(dir.join(RESEND_KEY_FILE)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(validation(
                        "E_EMAIL_KEY",
                        format!("could not remove the sealed API key: {error}"),
                    ));
                }
            }
        }
        Ok(())
    }

    fn require_email_reauth(&mut self) -> AppResult<()> {
        let session = self.require_reauth_pub()?;
        if matches!(session.role, Role::HrOperator | Role::HrAdmin) {
            Ok(())
        } else {
            Err(AppError::Domain(DomainError::Forbidden))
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
    /// audit payloads. All validation/key-precondition checks run before
    /// any key material changes so a failed save cannot strand the key.
    pub fn save_email_config(&mut self, input: EmailConfigInput) -> AppResult<EmailConfigView> {
        let now = UtcInstant::now();
        self.require_email_reauth()?;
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
        let new_key = input
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned);
        let clear_key = input.clear_key;
        let key_will_exist = new_key.is_some() || (!clear_key && self.resend_api_key().is_some());
        if config.enabled && !key_will_exist {
            return Err(validation(
                "E_EMAIL_KEY",
                "atur API key Resend sebelum mengaktifkan email",
            ));
        }
        let key_changed = clear_key || new_key.is_some();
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
        if clear_key {
            self.clear_resend_key()?;
        }
        if let Some(key) = new_key {
            self.persist_resend_key(&key)?;
        }
        let configured = self.resend_api_key().is_some();
        Ok(EmailConfigView { config, configured })
    }

    fn validate_send_config(&self) -> AppResult<(EmailTransportConfig, String)> {
        let config = self.email_transport_config()?;
        if !config.enabled {
            return Err(validation(
                "E_EMAIL_DISABLED",
                "email Resend belum diaktifkan",
            ));
        }
        config.validate()?;
        let key = self
            .resend_api_key()
            .ok_or_else(|| validation("E_EMAIL_KEY", "Resend API key belum diatur"))?;
        Ok((config, key))
    }

    /// Validate the recipient policy for an outbox row: linked candidate
    /// messages must be email outbound, not terminal, and the candidate
    /// must still consent; other candidate-targeted events (and rows whose
    /// linked message is gone) check consent by recipient address.
    fn validate_email_target(
        &self,
        entry: &EmailOutboxEntry,
    ) -> AppResult<Option<CandidateMessage>> {
        let linked = match entry.message_id {
            Some(message_id) => self
                .store()
                .list_messages(None)?
                .into_iter()
                .find(|item| item.id == message_id),
            None => None,
        };
        // A missing linked message does not abort the resend: finalize
        // already records `linked_message_missing` and proceeds unlinked
        // once the provider accepts. Consent is then re-checked by
        // recipient address below, fail-closed.
        if let Some(message) = linked {
            if message.channel != MessageChannel::Email
                || message.direction != MessageDirection::Outbound
            {
                return Err(validation(
                    "E_MESSAGE_CHANNEL",
                    "hanya pesan email keluar yang dapat dikirim lewat Resend",
                ));
            }
            match message.status {
                MessageStatus::Sent => {
                    return Err(conflict(
                        "E_MESSAGE_SENT",
                        "pesan ini sudah ditandai terkirim",
                    ));
                }
                MessageStatus::Cancelled => {
                    return Err(conflict(
                        "E_MESSAGE_CANCELLED",
                        "pesan ini sudah dibatalkan",
                    ));
                }
                _ => {}
            }
            let candidate = self.store().candidate(message.candidate_id)?;
            if !candidate.consent.permits_processing() {
                return Err(validation(
                    "E_CONSENT_REQUIRED",
                    "consent is not granted; messaging is blocked",
                ));
            }
            return Ok(Some(message));
        }
        if entry.event != "test"
            && let Some(candidate) = self
                .store()
                .list_candidates()?
                .into_iter()
                .find(|candidate| {
                    candidate
                        .email
                        .as_deref()
                        .map(str::trim)
                        .is_some_and(|email| email.eq_ignore_ascii_case(entry.to_address.trim()))
                })
            && !candidate.consent.permits_processing()
        {
            return Err(validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; messaging is blocked",
            ));
        }
        Ok(None)
    }

    fn finalize_email_attempt(
        &mut self,
        mut entry: EmailOutboxEntry,
        outcome: Result<String, String>,
        actor: AuditActor,
        now: UtcInstant,
    ) -> AppResult<EmailOutboxEntry> {
        entry.attempts += 1;
        let sent = outcome.is_ok();
        let provider_id = match outcome {
            Ok(provider_id) => {
                entry.status = EmailStatus::Sent;
                entry.provider_id = Some(provider_id.clone());
                entry.error = None;
                entry.sent_at = Some(now);
                Some(provider_id)
            }
            Err(error) => {
                entry.status = EmailStatus::Failed;
                entry.error = Some(error);
                None
            }
        };
        let saved = entry.clone();
        let mut linked_message = None;
        let mut linked_message_missing = false;
        if sent && let Some(message_id) = saved.message_id {
            // The email is already delivered at this point: a missing
            // linked message must not abort finalization (the row would
            // stay Queued and resend). Record it and proceed unlinked.
            let found = self
                .store()
                .list_messages(None)?
                .into_iter()
                .find(|item| item.id == message_id);
            match found {
                Some(mut message) => {
                    if message.status == MessageStatus::Draft {
                        message.queue()?;
                    }
                    if message.status == MessageStatus::Queued {
                        message.mark_sent(now)?;
                    }
                    linked_message = Some(message);
                }
                None => linked_message_missing = true,
            }
        }
        let audit_payload = serde_json::json!({
            "linked_message_missing": linked_message_missing,
            "event": saved.event,
            "status": saved.status.as_str(),
            "attempts": saved.attempts,
            "provider_id": saved.provider_id,
            "error": saved.error,
        });
        self.store_mut().transact(|tx| {
            tx.save_email_outbox_entry(&saved)?;
            if let Some(message) = &linked_message {
                tx.save_message(message)?;
                tx.append_audit(
                    &actor,
                    "message.sent_email",
                    "message",
                    &message.id.to_string(),
                    serde_json::json!({
                        "candidate_id": message.candidate_id.to_string(),
                        "provider": "resend",
                        "provider_id": provider_id,
                        "outbox_id": saved.id.to_string(),
                    }),
                    now,
                )?;
            }
            tx.append_audit(
                &actor,
                if sent { "email.sent" } else { "email.failed" },
                "email_outbox",
                &saved.id.to_string(),
                audit_payload,
                now,
            )?;
            Ok(())
        })?;
        Ok(saved)
    }

    fn attempt_queued_entry(
        &mut self,
        entry: EmailOutboxEntry,
        config: &EmailTransportConfig,
        key: &str,
        actor: AuditActor,
    ) -> AppResult<EmailOutboxEntry> {
        if entry.status == EmailStatus::Sent {
            return Err(conflict("E_EMAIL_SENT", "email ini sudah terkirim"));
        }
        let _ = self.validate_email_target(&entry)?;
        let now = UtcInstant::now();
        let outcome = send_via_resend(
            config,
            key,
            &entry.to_address,
            &entry.subject,
            &entry.body,
            &entry.id.to_string(),
        );
        self.finalize_email_attempt(entry, outcome, actor, now)
    }

    /// Automated lifecycle email: no-op unless email is enabled AND
    /// automation is on. Inserts a queued outbox row (no network I/O under
    /// the service lock); background dispatch delivers it with the row id
    /// as a stable idempotency key. Best effort (never fails the business
    /// action).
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
        let entry = EmailOutboxEntry {
            id: EmailId::new(),
            message_id: None,
            event: event.to_owned(),
            to_address: to,
            subject: subject.to_owned(),
            body: body.to_owned(),
            status: EmailStatus::Queued,
            provider: "resend".to_owned(),
            provider_id: None,
            error: None,
            attempts: 0,
            created_at: UtcInstant::now(),
            sent_at: None,
        };
        let _ = self.store_mut().save_email_outbox_entry(&entry);
    }

    pub fn send_test_email(&mut self, to: &str) -> AppResult<EmailOutboxEntry> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let to = to.trim();
        if !is_valid_email(to) {
            return Err(validation("E_EMAIL_TO", "alamat email tujuan tidak valid"));
        }
        let (config, key) = self.validate_send_config()?;
        let entry = EmailOutboxEntry {
            id: EmailId::new(),
            message_id: None,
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
        self.store_mut().save_email_outbox_entry(&entry)?;
        let actor = self.actor()?;
        let saved = self.attempt_queued_entry(entry, &config, &key, actor)?;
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

    /// Send a drafted/queued email-channel candidate message through
    /// Resend and mark the message sent in the same transaction as the
    /// outbox receipt. Requires fresh re-auth and an email outbound message.
    pub fn send_candidate_message_email(
        &mut self,
        message_id: MessageId,
    ) -> AppResult<EmailOutboxEntry> {
        let now = UtcInstant::now();
        self.require_email_reauth()?;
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
        if message.direction != MessageDirection::Outbound {
            return Err(validation(
                "E_MESSAGE_CHANNEL",
                "hanya pesan keluar yang dapat dikirim",
            ));
        }
        if message.channel != MessageChannel::Email {
            return Err(validation(
                "E_MESSAGE_CHANNEL",
                "hanya pesan kanal email yang dapat dikirim lewat Resend",
            ));
        }
        match message.status {
            MessageStatus::Sent => {
                return Err(conflict(
                    "E_MESSAGE_SENT",
                    "pesan ini sudah ditandai terkirim",
                ));
            }
            MessageStatus::Cancelled => {
                return Err(conflict(
                    "E_MESSAGE_CANCELLED",
                    "pesan ini sudah dibatalkan",
                ));
            }
            _ => {}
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
        let (config, key) = self.validate_send_config()?;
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
            message_id: Some(message.id),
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
        self.store_mut().save_email_outbox_entry(&entry)?;
        let actor = self.actor()?;
        let saved = self.attempt_queued_entry(entry, &config, &key, actor)?;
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

    pub fn list_email_outbox(&self, limit: Option<u32>) -> AppResult<Vec<EmailOutboxEntry>> {
        self.require_session_pub()?;
        Ok(self
            .store()
            .list_email_outbox(limit.unwrap_or(100).clamp(1, 500) as usize)?)
    }

    /// Snapshot queued automated/test emails for delivery without holding
    /// the service lock during the HTTP call.
    pub fn prepare_email_dispatch(&self, limit: usize) -> AppResult<Vec<EmailDispatchJob>> {
        let session = self.require_read()?;
        if !session.role.can_mutate() {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        let config = self.email_transport_config()?;
        if !config.enabled || config.validate().is_err() {
            return Ok(Vec::new());
        }
        let Some(key) = self.resend_api_key() else {
            return Ok(Vec::new());
        };
        let mut entries: Vec<EmailOutboxEntry> = self
            .store()
            .list_email_outbox(500)?
            .into_iter()
            .filter(|entry| entry.status == EmailStatus::Queued && entry.attempts == 0)
            .collect();
        // Consent may have been withdrawn after queueing; re-validate the
        // recipient policy at dispatch time (fail-closed on any error).
        entries.retain(|entry| self.validate_email_target(entry).is_ok());
        entries.reverse();
        entries.truncate(limit.max(1));
        Ok(entries
            .into_iter()
            .map(|entry| EmailDispatchJob {
                entry,
                config: config.clone(),
                api_key: Some(key.clone()),
            })
            .collect())
    }

    /// Apply a delivery outcome (sent/failed) for a prepared job.
    pub fn apply_email_dispatch(
        &mut self,
        job: &EmailDispatchJob,
        outcome: Result<String, String>,
    ) -> AppResult<EmailOutboxEntry> {
        let session = self.require_read()?;
        if !session.role.can_mutate() {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        let entry = self.store().email_outbox_entry(job.entry.id)?;
        if entry.status == EmailStatus::Sent {
            return Ok(entry);
        }
        let actor = AuditActor::system("email_automation");
        self.finalize_email_attempt(entry, outcome, actor, UtcInstant::now())
    }

    /// Drain queued automated/test emails synchronously (tests, manual
    /// "send queued" action). Returns how many were delivered.
    pub fn dispatch_queued_emails(&mut self, limit: usize) -> AppResult<usize> {
        // Fail (never send) queued rows whose candidate consent was
        // withdrawn after queueing; prepare filters them regardless, this
        // sweep just records the outcome durably instead of leaving them
        // queued forever.
        let queued: Vec<EmailOutboxEntry> = self
            .store()
            .list_email_outbox(500)?
            .into_iter()
            .filter(|entry| entry.status == EmailStatus::Queued && entry.attempts == 0)
            .collect();
        for entry in queued {
            if let Err(AppError::Domain(DomainError::Validation {
                code: "E_CONSENT_REQUIRED",
                ..
            })) = self.validate_email_target(&entry)
            {
                let actor = AuditActor::system("email_automation");
                self.finalize_email_attempt(
                    entry,
                    Err("consent withdrawn before dispatch".to_owned()),
                    actor,
                    UtcInstant::now(),
                )?;
            }
        }
        let jobs = self.prepare_email_dispatch(limit)?;
        let mut delivered = 0;
        for job in jobs {
            let outcome = deliver_email_job(&job);
            let saved = self.apply_email_dispatch(&job, outcome.clone())?;
            if outcome.is_ok() && saved.status == EmailStatus::Sent {
                delivered += 1;
            }
        }
        Ok(delivered)
    }

    pub fn retry_email_outbox(&mut self, id: EmailId) -> AppResult<EmailOutboxEntry> {
        self.require_hr_active_pub()?;
        let entry = self.store().email_outbox_entry(id)?;
        if entry.status == EmailStatus::Sent {
            return Err(conflict("E_EMAIL_SENT", "email ini sudah terkirim"));
        }
        if entry.attempts >= MAX_EMAIL_ATTEMPTS {
            return Err(conflict(
                "E_EMAIL_SEND",
                "batas percobaan kirim ulang tercapai; periksa konfigurasi lalu buat pesan baru",
            ));
        }
        let (config, key) = self.validate_send_config()?;
        let actor = self.actor()?;
        let saved = self.attempt_queued_entry(entry, &config, &key, actor)?;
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
