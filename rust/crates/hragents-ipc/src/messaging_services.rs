//! WhatsApp / SMS outbound messaging: configuration (provider tokens
//! sealed via DPAPI key files next to the Resend key), queued outbox,
//! explicit candidate sends, dispatch/retry, provider status webhooks and
//! inbound STOP/START opt-out, all on top of the pure `hragents-core`
//! `messaging` module.
//!
//! Automated sends insert `queued` rows inside the business action (no
//! network under the service lock); a background drain or the manual
//! `dispatch_queued_messaging` delivers them. Consent for the purpose and
//! the channel-level opt-out table are re-checked at dispatch time, so a
//! consent withdrawal or STOP after queueing still blocks delivery.
//!
//! Provider base URLs default to Twilio / Meta; tests point
//! `HRAGENTS_MESSAGING_BASE_URL` at a loopback stub (debug builds honor
//! any value, release builds only loopback HTTP, like the Resend override).

use super::{AppError, AppResult, AppService};
use hragents_core::Role;
use hragents_core::audit::AuditActor;
use hragents_core::error::DomainError;
use hragents_core::hiring_comms::{MessageChannel, MessageDirection, MessageStatus};
use hragents_core::ids::{CandidateId, MessageId, MessagingId};
use hragents_core::messaging::{
    MessageDeliveryStatus, MessagePurpose, MessagingChannel, MessagingConsentStatus,
    MessagingOutboxEntry, MessagingProvider, MessagingProviderKind, MetaWhatsAppConfig,
    MetaWhatsAppProvider, PreparedRequest, RedactedSecret, TwilioProvider, TwilioProviderConfig,
    apply_inbound_opt_keyword, ensure_may_message, normalize_msisdn, parse_meta_status,
    parse_twilio_status_callback, validate_message_body, verify_twilio_signature,
};
use hragents_core::time::UtcInstant;
use serde::{Deserialize, Serialize};

pub const MESSAGING_CONFIG_KEY: &str = "messaging.config";
const TWILIO_TOKEN_FILE: &str = "twilio_auth_token.key";
const META_TOKEN_FILE: &str = "meta_access_token.key";
const MAX_MESSAGING_ATTEMPTS: u32 = 5;
/// How long a `sending` claim may live before a later prepare reclaims the
/// row (the worker that claimed it is gone; delivery itself is bounded by
/// the 15 s HTTP timeout, so this only bounds crash recovery).
pub const CLAIM_LEASE_SECS: i64 = 600;

fn validation(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::validation(code, message))
}

fn conflict(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::conflict(code, message))
}

fn is_loopback_http(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
}

fn provider_base_override() -> Option<String> {
    let raw = std::env::var("HRAGENTS_MESSAGING_BASE_URL").ok()?;
    let trimmed = raw.trim().trim_end_matches('/').to_owned();
    if trimmed.is_empty() {
        return None;
    }
    if cfg!(debug_assertions) || is_loopback_http(&trimmed) {
        Some(trimmed)
    } else {
        None
    }
}

/// Non-secret provider settings (stored as JSON in `settings`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessagingTransportConfig {
    /// `twilio` (SMS + WhatsApp) or `meta` (WhatsApp Cloud).
    pub provider: String,
    pub enabled: bool,
    pub twilio_account_sid: String,
    pub twilio_sms_from: String,
    pub twilio_whatsapp_from: String,
    pub twilio_status_callback_url: Option<String>,
    pub meta_phone_number_id: String,
}

impl MessagingTransportConfig {
    pub fn validate(&self) -> AppResult<()> {
        match self.provider.trim() {
            "twilio" => TwilioProviderConfig {
                account_sid: self.twilio_account_sid.trim().to_owned(),
                sms_from: self.twilio_sms_from.trim().to_owned(),
                whatsapp_from: self.twilio_whatsapp_from.trim().to_owned(),
                status_callback_url: self
                    .twilio_status_callback_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
            }
            .validate()
            .map_err(AppError::Domain),
            "meta" => MetaWhatsAppConfig {
                phone_number_id: self.meta_phone_number_id.trim().to_owned(),
            }
            .validate()
            .map_err(AppError::Domain),
            other => Err(validation(
                "E_MESSAGING_CONFIG",
                format!("provider must be twilio or meta (got '{other}')"),
            )),
        }
    }

    fn provider_kind(&self) -> MessagingProviderKind {
        match self.provider.trim() {
            "meta" => MessagingProviderKind::MetaWhatsapp,
            _ => MessagingProviderKind::Twilio,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessagingConfigView {
    pub config: MessagingTransportConfig,
    pub twilio_configured: bool,
    pub meta_configured: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MessagingConfigInput {
    pub provider: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub twilio_account_sid: String,
    #[serde(default)]
    pub twilio_sms_from: String,
    #[serde(default)]
    pub twilio_whatsapp_from: String,
    #[serde(default)]
    pub twilio_status_callback_url: Option<String>,
    #[serde(default)]
    pub meta_phone_number_id: String,
    /// New Twilio auth token; empty/None keeps the sealed one.
    #[serde(default)]
    pub twilio_auth_token: Option<String>,
    /// New Meta access token; empty/None keeps the sealed one.
    #[serde(default)]
    pub meta_access_token: Option<String>,
    #[serde(default)]
    pub clear_twilio_token: bool,
    #[serde(default)]
    pub clear_meta_token: bool,
}

impl std::fmt::Debug for MessagingConfigInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessagingConfigInput")
            .field("provider", &self.provider)
            .field("enabled", &self.enabled)
            .field("twilio_account_sid", &self.twilio_account_sid)
            .field("twilio_sms_from", &self.twilio_sms_from)
            .field("twilio_whatsapp_from", &self.twilio_whatsapp_from)
            .field(
                "twilio_status_callback_url",
                &self.twilio_status_callback_url,
            )
            .field("meta_phone_number_id", &self.meta_phone_number_id)
            .field(
                "twilio_auth_token",
                &self.twilio_auth_token.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "meta_access_token",
                &self.meta_access_token.as_ref().map(|_| "<redacted>"),
            )
            .field("clear_twilio_token", &self.clear_twilio_token)
            .field("clear_meta_token", &self.clear_meta_token)
            .finish()
    }
}

/// One queued row plus the transport snapshot needed to deliver it
/// without holding the service lock. `secret` is the provider token for
/// the configured provider.
#[derive(Clone)]
pub struct MessagingDispatchJob {
    pub entry: MessagingOutboxEntry,
    pub config: MessagingTransportConfig,
    pub twilio_token: Option<String>,
    pub meta_token: Option<String>,
}

impl std::fmt::Debug for MessagingDispatchJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessagingDispatchJob")
            .field("entry", &self.entry)
            .field("config", &self.config)
            .field(
                "twilio_token",
                &self.twilio_token.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "meta_token",
                &self.meta_token.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

fn build_provider(
    config: &MessagingTransportConfig,
    twilio_token: Option<&str>,
    meta_token: Option<&str>,
) -> Result<Box<dyn MessagingProvider>, String> {
    match config.provider_kind() {
        MessagingProviderKind::Twilio => {
            let token = twilio_token
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| "Twilio auth token belum diatur".to_owned())?;
            let provider_config = TwilioProviderConfig {
                account_sid: config.twilio_account_sid.trim().to_owned(),
                sms_from: config.twilio_sms_from.trim().to_owned(),
                whatsapp_from: config.twilio_whatsapp_from.trim().to_owned(),
                status_callback_url: config
                    .twilio_status_callback_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
            };
            let provider = TwilioProvider::from_config(
                &provider_config,
                RedactedSecret::new(token.trim()).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            Ok(Box::new(provider))
        }
        MessagingProviderKind::MetaWhatsapp => {
            let token = meta_token
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| "Meta access token belum diatur".to_owned())?;
            let provider = MetaWhatsAppProvider::from_config(
                &MetaWhatsAppConfig {
                    phone_number_id: config.meta_phone_number_id.trim().to_owned(),
                },
                RedactedSecret::new(token.trim()).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            Ok(Box::new(provider))
        }
    }
}

fn execute_request(
    request: &PreparedRequest,
) -> Result<hragents_core::messaging::ProviderResponse, String> {
    let url = match provider_base_override() {
        Some(base) => {
            // Rewrite only the origin for the loopback stub; tests point
            // at one server that serves all paths.
            let path_and_query = request
                .url
                .split_once("://")
                .and_then(|(_, rest)| rest.find('/').map(|index| &rest[index..]))
                .unwrap_or("/");
            format!("{base}{path_and_query}")
        }
        None => request.url.clone(),
    };
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|error| format!("http client: {error}"))?;
    let mut builder = client.request(
        reqwest::Method::from_bytes(request.method.as_bytes()).map_err(|e| e.to_string())?,
        &url,
    );
    for header in &request.headers {
        builder = builder.header(header.name(), header.expose_value());
    }
    let response = if request.json_body.is_some() {
        builder
            .header("Content-Type", "application/json")
            .body(request.body_bytes())
            .send()
    } else {
        builder
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(request.body_bytes())
            .send()
    }
    .map_err(|error| format!("request failed: {error}"))?;
    let status = response.status();
    let body = response.text().unwrap_or_default();
    Ok(hragents_core::messaging::ProviderResponse::new(
        status.as_u16(),
        body,
    ))
}

fn prepare_for_entry(
    provider: &dyn MessagingProvider,
    channel: &str,
    recipient_msisdn: &str,
    body: &str,
) -> Result<PreparedRequest, String> {
    match channel {
        "sms" => provider
            .prepare_sms(recipient_msisdn, body)
            .map_err(|error| error.to_string()),
        "whatsapp" => provider
            .prepare_whatsapp_text(recipient_msisdn, body)
            .map_err(|error| error.to_string()),
        other => Err(format!("unknown messaging channel '{other}'")),
    }
}

/// Deliver one prepared job (pure network call; no service lock held).
pub fn deliver_messaging_job(job: &MessagingDispatchJob) -> Result<String, String> {
    let provider = build_provider(
        &job.config,
        job.twilio_token.as_deref(),
        job.meta_token.as_deref(),
    )?;
    let request = prepare_for_entry(
        provider.as_ref(),
        &job.entry.channel,
        &job.entry.recipient_msisdn,
        &job.entry.body,
    )?;
    let response = execute_request(&request)?;
    response
        .ensure_success()
        .map_err(|error| error.to_string())?;
    response
        .provider_message_id()
        .ok_or_else(|| "provider response contained no message id".to_owned())
}

impl AppService {
    fn messaging_transport_config(&self) -> AppResult<MessagingTransportConfig> {
        let config = self
            .store()
            .setting(MESSAGING_CONFIG_KEY)?
            .and_then(|value| serde_json::from_value::<MessagingTransportConfig>(value).ok())
            .unwrap_or_default();
        Ok(config)
    }

    fn sealed_provider_token(&self, name: &str, file_name: &str) -> Option<String> {
        if let Some(memory) = self.messaging_keys_memory.get(name)
            && !memory.trim().is_empty()
        {
            return Some(memory.clone());
        }
        let dir = self.data_dir.as_ref()?;
        let bytes = hragents_store::keyfile::open_sealed_file(&dir.join(file_name))
            .ok()
            .flatten()?;
        String::from_utf8(bytes)
            .ok()
            .filter(|token| !token.trim().is_empty())
    }

    fn twilio_auth_token(&self) -> Option<String> {
        self.sealed_provider_token("twilio_auth_token", TWILIO_TOKEN_FILE)
    }

    fn meta_access_token(&self) -> Option<String> {
        self.sealed_provider_token("meta_access_token", META_TOKEN_FILE)
    }

    fn persist_provider_token(
        &mut self,
        name: &str,
        file_name: &str,
        token: &str,
    ) -> AppResult<()> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(validation("E_MESSAGING_KEY", "provider token is empty"));
        }
        if let Some(dir) = self.data_dir.clone() {
            hragents_store::keyfile::seal_file(&dir.join(file_name), trimmed.as_bytes()).map_err(
                |error| {
                    validation(
                        "E_MESSAGING_KEY",
                        format!("could not seal the provider token: {error}"),
                    )
                },
            )?;
        }
        self.messaging_keys_memory
            .insert(name.to_owned(), trimmed.to_owned());
        Ok(())
    }

    fn clear_provider_token(&mut self, name: &str, file_name: &str) -> AppResult<()> {
        self.messaging_keys_memory.remove(name);
        if let Some(dir) = self.data_dir.clone() {
            match std::fs::remove_file(dir.join(file_name)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(validation(
                        "E_MESSAGING_KEY",
                        format!("could not remove the sealed provider token: {error}"),
                    ));
                }
            }
        }
        Ok(())
    }

    fn require_messaging_reauth(&mut self) -> AppResult<()> {
        let session = self.require_reauth_pub()?;
        if matches!(session.role, Role::HrOperator | Role::HrAdmin) {
            Ok(())
        } else {
            Err(AppError::Domain(DomainError::Forbidden))
        }
    }

    pub fn messaging_config(&self) -> AppResult<MessagingConfigView> {
        self.require_session_pub()?;
        let config = self.messaging_transport_config()?;
        Ok(MessagingConfigView {
            config,
            twilio_configured: self.twilio_auth_token().is_some(),
            meta_configured: self.meta_access_token().is_some(),
        })
    }

    /// Save messaging provider settings (HR seat + fresh re-auth). Tokens
    /// are sealed and never written to settings or audit payloads; all
    /// validation runs before any token changes so a failed save cannot
    /// strand the config.
    pub fn save_messaging_config(
        &mut self,
        input: MessagingConfigInput,
    ) -> AppResult<MessagingConfigView> {
        let now = UtcInstant::now();
        self.require_messaging_reauth()?;
        self.require_active()?;
        let config = MessagingTransportConfig {
            provider: input.provider.trim().to_ascii_lowercase(),
            enabled: input.enabled,
            twilio_account_sid: input.twilio_account_sid.trim().to_owned(),
            twilio_sms_from: input.twilio_sms_from.trim().to_owned(),
            twilio_whatsapp_from: input.twilio_whatsapp_from.trim().to_owned(),
            twilio_status_callback_url: input
                .twilio_status_callback_url
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            meta_phone_number_id: input.meta_phone_number_id.trim().to_owned(),
        };
        config.validate()?;
        let twilio_new = input
            .twilio_auth_token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty());
        let meta_new = input
            .meta_access_token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty());
        let twilio_will_exist = twilio_new.is_some()
            || (!input.clear_twilio_token && self.twilio_auth_token().is_some());
        let meta_will_exist =
            meta_new.is_some() || (!input.clear_meta_token && self.meta_access_token().is_some());
        if config.enabled {
            match config.provider_kind() {
                MessagingProviderKind::Twilio if !twilio_will_exist => {
                    return Err(validation(
                        "E_MESSAGING_KEY",
                        "atur Twilio auth token sebelum mengaktifkan WhatsApp/SMS",
                    ));
                }
                MessagingProviderKind::MetaWhatsapp if !meta_will_exist => {
                    return Err(validation(
                        "E_MESSAGING_KEY",
                        "atur Meta access token sebelum mengaktifkan WhatsApp",
                    ));
                }
                _ => {}
            }
        }
        let value =
            serde_json::to_value(&config).map_err(|error| AppError::Export(error.to_string()))?;
        let actor = self.actor()?;
        let twilio_changed = input.clear_twilio_token || twilio_new.is_some();
        let meta_changed = input.clear_meta_token || meta_new.is_some();
        self.store_mut().transact(|tx| {
            tx.set_setting(MESSAGING_CONFIG_KEY, &value, now)?;
            tx.append_audit(
                &actor,
                "messaging.config_saved",
                "messaging_config",
                &config.provider,
                serde_json::json!({
                    "provider": config.provider,
                    "enabled": config.enabled,
                    "twilio_token_changed": twilio_changed,
                    "meta_token_changed": meta_changed,
                }),
                now,
            )?;
            Ok(())
        })?;
        if input.clear_twilio_token {
            self.clear_provider_token("twilio_auth_token", TWILIO_TOKEN_FILE)?;
        }
        if let Some(token) = twilio_new {
            self.persist_provider_token("twilio_auth_token", TWILIO_TOKEN_FILE, token)?;
        }
        if input.clear_meta_token {
            self.clear_provider_token("meta_access_token", META_TOKEN_FILE)?;
        }
        if let Some(token) = meta_new {
            self.persist_provider_token("meta_access_token", META_TOKEN_FILE, token)?;
        }
        let config = self.messaging_transport_config()?;
        Ok(MessagingConfigView {
            config,
            twilio_configured: self.twilio_auth_token().is_some(),
            meta_configured: self.meta_access_token().is_some(),
        })
    }

    fn validate_messaging_send_config(&self) -> AppResult<MessagingTransportConfig> {
        let config = self.messaging_transport_config()?;
        if !config.enabled {
            return Err(validation(
                "E_MESSAGING_DISABLED",
                "WhatsApp/SMS belum diaktifkan",
            ));
        }
        config.validate()?;
        match config.provider_kind() {
            MessagingProviderKind::Twilio if self.twilio_auth_token().is_none() => Err(validation(
                "E_MESSAGING_KEY",
                "Twilio auth token belum diatur",
            )),
            MessagingProviderKind::MetaWhatsapp if self.meta_access_token().is_none() => Err(
                validation("E_MESSAGING_KEY", "Meta access token belum diatur"),
            ),
            _ => Ok(config),
        }
    }

    /// Re-validate consent, opt-out and terminal state for an outbox row
    /// at delivery time (consent may have been withdrawn or the recipient
    /// may have sent STOP after the row was queued).
    fn validate_messaging_target(
        &self,
        entry: &MessagingOutboxEntry,
    ) -> AppResult<Option<hragents_core::hiring_comms::CandidateMessage>> {
        let normalized = normalize_msisdn(&entry.recipient_msisdn).map_err(AppError::Domain)?;
        if self
            .store()
            .messaging_opted_out(&entry.channel, &normalized)?
        {
            return Err(conflict(
                "E_MESSAGING_OPTED_OUT",
                "the recipient has opted out of messages on this channel",
            ));
        }
        if let Some(message_id) = entry.message_id {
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
            let expected = match entry.channel.as_str() {
                "sms" | "whatsapp" => MessageChannel::Whatsapp,
                _ => MessageChannel::Note,
            };
            if entry.channel == "whatsapp" && message.channel != expected {
                return Err(validation(
                    "E_MESSAGE_CHANNEL",
                    "hanya pesan kanal WhatsApp yang dapat dikirim lewat gateway WhatsApp",
                ));
            }
            if entry.channel == "sms" && message.channel == MessageChannel::Email {
                return Err(validation(
                    "E_MESSAGE_CHANNEL",
                    "pesan kanal email tidak dikirim lewat gateway SMS",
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
            ensure_may_message(
                MessagingConsentStatus::from(candidate.consent),
                MessagePurpose::Recruitment,
                false,
            )
            .map_err(AppError::Domain)?;
            return Ok(Some(message));
        }
        // The row's candidate link is authoritative: a phone-number lookup
        // alone misses rows whose candidate has no (or a differently
        // formatted) phone on file, which let consent-blocked mail send.
        if let Some(candidate_id) = entry.candidate_id {
            let candidate = self.store().candidate(candidate_id)?;
            if !candidate.consent.permits_processing() {
                return Err(validation(
                    "E_CONSENT_REQUIRED",
                    "consent is not granted; messaging is blocked",
                ));
            }
            return Ok(None);
        }
        if let Some(candidate) = self
            .store()
            .list_candidates()?
            .into_iter()
            .find(|candidate| {
                candidate
                    .phone
                    .as_deref()
                    .and_then(|phone| normalize_msisdn(phone).ok())
                    .is_some_and(|phone| phone == normalized)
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

    fn finalize_messaging_attempt(
        &mut self,
        mut entry: MessagingOutboxEntry,
        outcome: Result<String, String>,
        actor: AuditActor,
        now: UtcInstant,
    ) -> AppResult<MessagingOutboxEntry> {
        entry.attempts += 1;
        let sent = outcome.is_ok();
        let provider_message_id = match outcome {
            Ok(provider_id) => {
                entry.status = MessageDeliveryStatus::Sent;
                entry.provider_message_id = Some(provider_id.clone());
                entry.error = None;
                entry.error_code = None;
                entry.sent_at = Some(now);
                entry.updated_at = now;
                Some(provider_id)
            }
            Err(error) => {
                entry.status = MessageDeliveryStatus::Failed;
                entry.error = Some(error);
                entry.updated_at = now;
                None
            }
        };
        let saved = entry.clone();
        let mut linked_message = None;
        if sent && let Some(message_id) = saved.message_id {
            let mut message = self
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
            if message.status == MessageStatus::Draft {
                message.queue()?;
            }
            if message.status == MessageStatus::Queued {
                message.mark_sent(now)?;
            }
            linked_message = Some(message);
        }
        let audit_payload = serde_json::json!({
            "provider": saved.provider,
            "channel": saved.channel,
            "status": saved.status.as_str(),
            "attempts": saved.attempts,
            "provider_message_id": saved.provider_message_id,
            "error": saved.error,
        });
        self.store_mut().transact(|tx| {
            tx.save_messaging_outbox_entry(&saved)?;
            if let Some(message) = &linked_message {
                tx.save_message(message)?;
                tx.append_audit(
                    &actor,
                    "message.sent_messaging",
                    "message",
                    &message.id.to_string(),
                    serde_json::json!({
                        "candidate_id": message.candidate_id.to_string(),
                        "channel": saved.channel,
                        "provider": saved.provider,
                        "provider_message_id": provider_message_id,
                        "outbox_id": saved.id.to_string(),
                    }),
                    now,
                )?;
            }
            tx.append_audit(
                &actor,
                if sent {
                    "messaging.sent"
                } else {
                    "messaging.failed"
                },
                "messaging_outbox",
                &saved.id.to_string(),
                audit_payload,
                now,
            )?;
            Ok(())
        })?;
        Ok(saved)
    }

    fn attempt_queued_messaging(
        &mut self,
        entry: MessagingOutboxEntry,
        config: &MessagingTransportConfig,
        actor: AuditActor,
    ) -> AppResult<MessagingOutboxEntry> {
        if matches!(
            entry.status,
            MessageDeliveryStatus::Sent
                | MessageDeliveryStatus::Delivered
                | MessageDeliveryStatus::Read
        ) {
            return Err(conflict("E_MESSAGING_SENT", "pesan ini sudah terkirim"));
        }
        if let Err(error) = self.validate_messaging_target(&entry) {
            // A target that may no longer be messaged is not retried.
            self.block_messaging_entry(&entry, &error, actor)?;
            return Err(error);
        }
        let now = UtcInstant::now();
        let job = MessagingDispatchJob {
            entry: entry.clone(),
            config: config.clone(),
            twilio_token: self.twilio_auth_token(),
            meta_token: self.meta_access_token(),
        };
        let outcome = deliver_messaging_job(&job);
        self.finalize_messaging_attempt(entry, outcome, actor, now)
    }

    /// Record an outbox row as permanently failed because its target may
    /// no longer be messaged (consent withdrawn, STOP received, message
    /// already sent/cancelled). Never retried.
    fn block_messaging_entry(
        &mut self,
        entry: &MessagingOutboxEntry,
        error: &AppError,
        actor: AuditActor,
    ) -> AppResult<MessagingOutboxEntry> {
        let now = UtcInstant::now();
        let mut blocked = entry.clone();
        blocked.status = MessageDeliveryStatus::Failed;
        blocked.error = Some(error.to_string());
        blocked.error_code = Some(error.code().to_owned());
        blocked.attempts += 1;
        blocked.updated_at = now;
        let saved = blocked.clone();
        self.store_mut().transact(|tx| {
            tx.save_messaging_outbox_entry(&saved)?;
            tx.append_audit(
                &actor,
                "messaging.blocked",
                "messaging_outbox",
                &saved.id.to_string(),
                serde_json::json!({
                    "channel": saved.channel,
                    "error_code": saved.error_code,
                    "attempts": saved.attempts,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(blocked)
    }

    pub fn list_messaging_outbox(
        &self,
        limit: Option<u32>,
    ) -> AppResult<Vec<MessagingOutboxEntry>> {
        self.require_session_pub()?;
        let entries = self
            .store()
            .list_messaging_outbox(limit.unwrap_or(100).clamp(1, 500) as usize)?;
        Ok(entries)
    }

    /// Queue a candidate WhatsApp/SMS message for explicit delivery. The
    /// call sends synchronously and records the provider receipt; the
    /// linked candidate message is only marked sent when the provider
    /// accepts the request. Requires fresh re-auth and the HR seat.
    pub fn send_candidate_message_messaging(
        &mut self,
        message_id: MessageId,
        channel: &str,
    ) -> AppResult<MessagingOutboxEntry> {
        self.require_messaging_reauth()?;
        self.require_active()?;
        let channel = match channel.trim() {
            "sms" => "sms",
            "whatsapp" => "whatsapp",
            other => {
                return Err(validation(
                    "E_MESSAGING_CHANNEL",
                    format!("channel must be sms or whatsapp (got '{other}')"),
                ));
            }
        };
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
        if channel == "whatsapp" && message.channel != MessageChannel::Whatsapp {
            return Err(validation(
                "E_MESSAGE_CHANNEL",
                "hanya pesan kanal WhatsApp yang dapat dikirim lewat gateway WhatsApp",
            ));
        }
        if channel == "sms" && message.channel == MessageChannel::Email {
            return Err(validation(
                "E_MESSAGE_CHANNEL",
                "pesan kanal email tidak dikirim lewat gateway SMS",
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
        ensure_may_message(
            MessagingConsentStatus::from(candidate.consent),
            MessagePurpose::Recruitment,
            false,
        )
        .map_err(AppError::Domain)?;
        let raw_phone = candidate
            .phone
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                validation(
                    "E_CANDIDATE_PHONE",
                    "kandidat belum memiliki nomor telepon yang valid",
                )
            })?;
        let recipient = normalize_msisdn(raw_phone).map_err(AppError::Domain)?;
        if self.store().messaging_opted_out(channel, &recipient)? {
            return Err(conflict(
                "E_MESSAGING_OPTED_OUT",
                "the recipient has opted out of messages on this channel",
            ));
        }
        let body = validate_message_body(
            &message.body,
            if channel == "sms" {
                MessagingChannel::Sms
            } else {
                MessagingChannel::Whatsapp
            },
        )
        .map_err(AppError::Domain)?;
        let config = self.validate_messaging_send_config()?;
        if channel == "sms" && config.provider_kind() == MessagingProviderKind::MetaWhatsapp {
            return Err(validation(
                "E_PROVIDER_UNSUPPORTED",
                "Meta WhatsApp Cloud cannot send SMS; use a Twilio provider for SMS",
            ));
        }
        let now = UtcInstant::now();
        let mut entry = MessagingOutboxEntry::new(
            config.provider.clone(),
            channel,
            recipient,
            "recruitment",
            body,
            self.actor()?.actor_id,
            now,
        );
        entry.message_id = Some(message.id);
        entry.candidate_id = Some(candidate.id);
        entry.application_id = message.application_id;
        self.store_mut().save_messaging_outbox_entry(&entry)?;
        let actor = self.actor()?;
        let saved = self.attempt_queued_messaging(entry, &config, actor)?;
        if !matches!(
            saved.status,
            MessageDeliveryStatus::Sent | MessageDeliveryStatus::Delivered
        ) {
            return Err(validation(
                "E_MESSAGING_SEND",
                saved
                    .error
                    .unwrap_or_else(|| "pesan gagal dikirim".to_owned()),
            ));
        }
        Ok(saved)
    }

    /// Automated gateway message: no-op unless a provider is enabled and
    /// configured. Inserts a `queued` outbox row (no network I/O under
    /// the service lock); the dispatch drain delivers it. Best effort.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_automated_messaging(
        &mut self,
        channel: &str,
        phone: Option<&str>,
        body: &str,
        candidate_id: Option<CandidateId>,
        application_id: Option<hragents_core::ids::ApplicationId>,
        message_id: Option<MessageId>,
    ) {
        let Ok(config) = self.messaging_transport_config() else {
            return;
        };
        if !config.enabled || config.validate().is_err() {
            return;
        }
        let Some(phone) = phone.map(str::trim).filter(|value| !value.is_empty()) else {
            return;
        };
        let Ok(recipient) = normalize_msisdn(phone) else {
            return;
        };
        if self
            .store()
            .messaging_opted_out(channel, &recipient)
            .unwrap_or(true)
        {
            return;
        }
        let channel_kind = if channel == "sms" {
            MessagingChannel::Sms
        } else {
            MessagingChannel::Whatsapp
        };
        let Ok(body) = validate_message_body(body, channel_kind) else {
            return;
        };
        let now = UtcInstant::now();
        let mut entry = MessagingOutboxEntry::new(
            config.provider.clone(),
            channel,
            recipient,
            "recruitment",
            body,
            "automation",
            now,
        );
        entry.candidate_id = candidate_id;
        entry.application_id = application_id;
        entry.message_id = message_id;
        let _ = self.store_mut().save_messaging_outbox_entry(&entry);
    }

    /// Claim queued messages for delivery without holding the service lock
    /// during the HTTP call. Claiming persists `sending` (the row's claim)
    /// so a second prepare — concurrent drain or manual dispatch racing
    /// the background thread — never re-sends the same row; consent and
    /// opt-out are re-validated here fail-closed, and claims stranded by a
    /// crash are reclaimed after [`CLAIM_LEASE_SECS`].
    pub fn prepare_messaging_dispatch(
        &mut self,
        limit: usize,
    ) -> AppResult<Vec<MessagingDispatchJob>> {
        let session = self.require_read()?;
        if !session.role.can_mutate() {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        let config = self.messaging_transport_config()?;
        if !config.enabled || config.validate().is_err() {
            return Ok(Vec::new());
        }
        let twilio_token = self.twilio_auth_token();
        let meta_token = self.meta_access_token();
        let now = UtcInstant::now();
        // Reclaim claims whose worker died between prepare and apply.
        let lease_before = now.plus_seconds(-CLAIM_LEASE_SECS);
        let mut stale: Vec<MessagingOutboxEntry> = self
            .store()
            .list_messaging_outbox(500)?
            .into_iter()
            .filter(|entry| {
                entry.status == MessageDeliveryStatus::Sending && entry.updated_at < lease_before
            })
            .collect();
        for entry in &mut stale {
            entry.status = MessageDeliveryStatus::Queued;
            entry.updated_at = now;
            self.store_mut().save_messaging_outbox_entry(entry)?;
        }
        let entries = self.store().queued_messaging_outbox(limit.max(1))?;
        let mut jobs = Vec::new();
        for mut entry in entries {
            // Consent may have been withdrawn after queueing; never claim
            // (and therefore never send) a row that fails validation here.
            // The synchronous dispatch drain records these as Failed.
            if self.validate_messaging_target(&entry).is_err() {
                continue;
            }
            entry.status = MessageDeliveryStatus::Sending;
            entry.updated_at = now;
            self.store_mut().save_messaging_outbox_entry(&entry)?;
            jobs.push(MessagingDispatchJob {
                entry,
                config: config.clone(),
                twilio_token: twilio_token.clone(),
                meta_token: meta_token.clone(),
            });
        }
        Ok(jobs)
    }

    /// Apply a delivery outcome (sent/failed) for a prepared job.
    pub fn apply_messaging_dispatch(
        &mut self,
        job: &MessagingDispatchJob,
        outcome: Result<String, String>,
    ) -> AppResult<MessagingOutboxEntry> {
        let session = self.require_read()?;
        if !session.role.can_mutate() {
            return Err(AppError::Domain(DomainError::Forbidden));
        }
        let entry = self.store().messaging_outbox_entry(job.entry.id)?;
        if matches!(
            entry.status,
            MessageDeliveryStatus::Sent | MessageDeliveryStatus::Delivered
        ) {
            return Ok(entry);
        }
        let actor = AuditActor::system("messaging_automation");
        // Consent/opt-out may have changed between prepare and apply (the
        // drain thread prepares, sends, then reapplies under the lock):
        // re-validate fail-closed so a blocked row never records Sent.
        if let Err(error) = self.validate_messaging_target(&entry) {
            return self.block_messaging_entry(&entry, &error, actor);
        }
        self.finalize_messaging_attempt(entry, outcome, actor, UtcInstant::now())
    }

    /// Drain queued automated chat messages synchronously. Returns how
    /// many were accepted by the provider.
    pub fn dispatch_queued_messaging(&mut self, limit: usize) -> AppResult<usize> {
        // Fail (never send) queued rows whose consent was withdrawn or who
        // opted out after queueing; prepare filters them regardless, this
        // sweep just records the outcome durably instead of leaving them
        // queued forever. Mirrors the email dispatch sweep.
        let queued = self.store().queued_messaging_outbox(500)?;
        // Claims stranded by a crashed worker are reclaimable by prepare
        // on age alone; validation here only covers still-queued rows.
        for entry in &queued {
            if let Err(error) = self.validate_messaging_target(entry) {
                let actor = AuditActor::system("messaging_automation");
                self.block_messaging_entry(entry, &error, actor)?;
            }
        }
        let jobs = self.prepare_messaging_dispatch(limit)?;
        let mut delivered = 0;
        for job in jobs {
            if let Err(error) = self.validate_messaging_target(&job.entry) {
                let actor = AuditActor::system("messaging_automation");
                self.block_messaging_entry(&job.entry, &error, actor)?;
                continue;
            }
            let outcome = deliver_messaging_job(&job);
            let saved = self.apply_messaging_dispatch(&job, outcome.clone())?;
            if outcome.is_ok()
                && matches!(
                    saved.status,
                    MessageDeliveryStatus::Sent | MessageDeliveryStatus::Delivered
                )
            {
                delivered += 1;
            }
        }
        Ok(delivered)
    }

    pub fn retry_messaging_outbox(&mut self, id: MessagingId) -> AppResult<MessagingOutboxEntry> {
        self.require_hr_active_pub()?;
        self.require_active()?;
        let entry = self.store().messaging_outbox_entry(id)?;
        if matches!(
            entry.status,
            MessageDeliveryStatus::Sent | MessageDeliveryStatus::Delivered
        ) {
            return Err(conflict("E_MESSAGING_SENT", "pesan ini sudah terkirim"));
        }
        if entry.attempts >= MAX_MESSAGING_ATTEMPTS {
            return Err(conflict(
                "E_MESSAGING_SEND",
                "batas percobaan kirim ulang tercapai; periksa konfigurasi lalu buat pesan baru",
            ));
        }
        let config = self.validate_messaging_send_config()?;
        let actor = self.actor()?;
        let saved = self.attempt_queued_messaging(entry, &config, actor)?;
        if !matches!(
            saved.status,
            MessageDeliveryStatus::Sent | MessageDeliveryStatus::Delivered
        ) {
            return Err(validation(
                "E_MESSAGING_SEND",
                saved
                    .error
                    .unwrap_or_else(|| "pesan gagal dikirim".to_owned()),
            ));
        }
        Ok(saved)
    }

    /// Apply a delivery-status transition from a provider webhook. Only
    /// forward progress (or a failure that outranks the current status)
    /// is recorded; stale/out-of-order callbacks are ignored. Returns the
    /// updated entry, or None when no outbox row matches the provider id.
    fn apply_delivery_status(
        &mut self,
        provider_message_id: &str,
        status: MessageDeliveryStatus,
        error_code: Option<&str>,
        source: &str,
    ) -> AppResult<Option<MessagingOutboxEntry>> {
        let Some(mut entry) = self
            .store()
            .messaging_outbox_by_provider_id(provider_message_id)?
        else {
            return Ok(None);
        };
        if status.progress_rank() <= entry.status.progress_rank() {
            return Ok(Some(entry));
        }
        let previous = entry.status;
        entry.status = status;
        if let Some(code) = error_code {
            entry.error_code = Some(code.to_owned());
            if status.is_failed() {
                entry.error = Some(format!("provider reported {code}"));
            }
        }
        let now = UtcInstant::now();
        entry.updated_at = now;
        if status == MessageDeliveryStatus::Delivered || status == MessageDeliveryStatus::Read {
            entry.sent_at.get_or_insert(now);
        }
        let saved_actor = AuditActor::system(source);
        let saved = entry.clone();
        self.store_mut().transact(|tx| {
            tx.save_messaging_outbox_entry(&saved)?;
            tx.append_audit(
                &saved_actor,
                "messaging.status_updated",
                "messaging_outbox",
                &saved.id.to_string(),
                serde_json::json!({
                    "provider_message_id": provider_message_id,
                    "from": previous.as_str(),
                    "to": saved.status.as_str(),
                    "error_code": saved.error_code,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(Some(entry))
    }

    /// Twilio webhook entry point used by the portal HTTPS boundary.
    /// `host` is the request Host header for callback-URL reconstruction
    /// when no explicit `twilio_status_callback_url` is configured.
    /// Accepts either a status callback (MessageSid/MessageStatus) or an
    /// inbound message (Body/From) carrying a STOP/START keyword.
    pub fn handle_twilio_webhook(
        &mut self,
        host: Option<&str>,
        params: &[(String, String)],
        signature: &str,
    ) -> AppResult<serde_json::Value> {
        let config = self.messaging_transport_config()?;
        let exact_url = config
            .twilio_status_callback_url
            .clone()
            .unwrap_or_else(|| {
                format!(
                    "https://{}{}",
                    host.unwrap_or("localhost"),
                    "/api/webhooks/twilio"
                )
            });
        let token = self
            .twilio_auth_token()
            .ok_or_else(|| validation("E_MESSAGING_KEY", "Twilio auth token belum diatur"))?;
        let secret = RedactedSecret::new(token.trim()).map_err(AppError::Domain)?;
        if !verify_twilio_signature(&secret, &exact_url, params, signature) {
            return Err(AppError::Domain(DomainError::validation(
                "E_WEBHOOK_SIGNATURE",
                "webhook signature verification failed",
            )));
        }
        let param = |name: &str| {
            params
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        if let (Some(body), Some(from)) = (param("Body"), param("From")) {
            let (channel, number) = match from.strip_prefix("whatsapp:") {
                Some(rest) => ("whatsapp", rest),
                None => ("sms", from),
            };
            let opted_out = self.apply_inbound_messaging_keyword(channel, number, body)?;
            return Ok(serde_json::json!({ "ok": true, "kind": "inbound", "opt_out": opted_out }));
        }
        let callback = parse_twilio_status_callback(params).map_err(AppError::Domain)?;
        let updated = self.apply_delivery_status(
            &callback.provider_message_id,
            callback.status,
            callback.error_code.as_deref(),
            "twilio_webhook",
        )?;
        Ok(
            serde_json::json!({ "ok": true, "kind": "status", "matched": updated.is_some(), "status": callback.status.as_str() }),
        )
    }

    /// Twilio status callback webhook: signature is verified against the
    /// configured auth token and the exact callback URL before anything
    /// is recorded. Fails closed when no Twilio token is configured.
    pub fn apply_twilio_webhook(
        &mut self,
        exact_url: &str,
        params: &[(String, String)],
        signature: &str,
    ) -> AppResult<Option<MessagingOutboxEntry>> {
        let token = self
            .twilio_auth_token()
            .ok_or_else(|| validation("E_MESSAGING_KEY", "Twilio auth token belum diatur"))?;
        let secret = RedactedSecret::new(token.trim()).map_err(AppError::Domain)?;
        if !verify_twilio_signature(&secret, exact_url, params, signature) {
            return Err(AppError::Domain(DomainError::validation(
                "E_WEBHOOK_SIGNATURE",
                "webhook signature verification failed",
            )));
        }
        let callback = parse_twilio_status_callback(params).map_err(AppError::Domain)?;
        self.apply_delivery_status(
            &callback.provider_message_id,
            callback.status,
            callback.error_code.as_deref(),
            "twilio_webhook",
        )
    }

    /// Meta WhatsApp status webhook payload. Meta signs with an
    /// `X-Hub-Signature-256` HMAC-SHA256 if the app secret is configured;
    /// this standard edition validates the payload shape only when no
    /// app secret is on file (documented integration requirement).
    pub fn apply_meta_webhook(
        &mut self,
        payload: &serde_json::Value,
    ) -> AppResult<Vec<MessagingOutboxEntry>> {
        Ok(self.apply_meta_webhook_counted(payload)?.0)
    }

    /// Tolerant Meta webhook application: the top-level shape stays strict
    /// (an `entry` array must exist and carry at least one status item),
    /// but one malformed status item (missing id/status, unknown status
    /// value such as a future provider state) is skipped and reported
    /// instead of erroring the whole webhook and dropping the valid
    /// updates behind it. Returns (applied entries, skipped items).
    pub fn apply_meta_webhook_counted(
        &mut self,
        payload: &serde_json::Value,
    ) -> AppResult<(Vec<MessagingOutboxEntry>, usize)> {
        let entries = payload
            .get("entry")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| {
                validation(
                    "E_MESSAGE_STATUS",
                    "a Meta webhook payload has no entry array",
                )
            })?;
        let mut updated = Vec::new();
        let mut seen_items = 0usize;
        let mut skipped = 0usize;
        for entry in entries {
            let Some(changes) = entry.get("changes").and_then(serde_json::Value::as_array) else {
                continue;
            };
            for change in changes {
                let Some(statuses) = change
                    .get("value")
                    .and_then(|value| value.get("statuses"))
                    .and_then(serde_json::Value::as_array)
                else {
                    continue;
                };
                for item in statuses {
                    seen_items += 1;
                    let provider_message_id = item
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|id| !id.is_empty());
                    let status_raw = item.get("status").and_then(serde_json::Value::as_str);
                    let (Some(provider_message_id), Some(status_raw)) =
                        (provider_message_id, status_raw)
                    else {
                        skipped += 1;
                        continue;
                    };
                    let Ok(status) = parse_meta_status(status_raw) else {
                        skipped += 1;
                        continue;
                    };
                    let error_code = item
                        .get("errors")
                        .and_then(serde_json::Value::as_array)
                        .and_then(|errors| errors.first())
                        .and_then(|error| error.get("code"))
                        .and_then(|code| match code {
                            serde_json::Value::String(text) => Some(text.clone()),
                            serde_json::Value::Number(number) => Some(number.to_string()),
                            _ => None,
                        });
                    if let Some(entry) = self.apply_delivery_status(
                        provider_message_id,
                        status,
                        error_code.as_deref(),
                        "meta_webhook",
                    )? {
                        updated.push(entry);
                    }
                }
            }
        }
        if seen_items == 0 {
            return Err(validation(
                "E_MESSAGE_STATUS",
                "a Meta webhook payload has no statuses",
            ));
        }
        Ok((updated, skipped))
    }

    /// Inbound STOP / START keyword from a provider webhook. Persists the
    /// channel-level opt-out (or lifts it) and leaves withdrawn consent
    /// untouched: START never resurrects a withdrawn record.
    pub fn apply_inbound_messaging_keyword(
        &mut self,
        channel: &str,
        from_msisdn: &str,
        body: &str,
    ) -> AppResult<Option<bool>> {
        let channel = match channel.trim() {
            "sms" => "sms",
            "whatsapp" => "whatsapp",
            other => {
                return Err(validation(
                    "E_MESSAGING_CHANNEL",
                    format!("channel must be sms or whatsapp (got '{other}')"),
                ));
            }
        };
        let recipient = normalize_msisdn(from_msisdn).map_err(AppError::Domain)?;
        let current = if self.store().messaging_opted_out(channel, &recipient)? {
            MessagingConsentStatus::OptedOut
        } else {
            MessagingConsentStatus::Granted
        };
        let next = apply_inbound_opt_keyword(current, body);
        if next == current {
            return Ok(None);
        }
        let opted_out = next == MessagingConsentStatus::OptedOut;
        let now = UtcInstant::now();
        let actor = AuditActor::system("messaging_webhook");
        // Mask the recipient in the audit payload (PII minimisation).
        let masked = mask_msisdn(&recipient);
        self.store_mut().transact(|tx| {
            tx.set_messaging_opted_out(channel, &recipient, opted_out, "inbound_keyword", now)?;
            tx.append_audit(
                &actor,
                if opted_out {
                    "messaging.opt_out"
                } else {
                    "messaging.opt_in"
                },
                "messaging_opt_out",
                &masked,
                serde_json::json!({ "channel": channel, "recipient": masked }),
                now,
            )?;
            Ok(())
        })?;
        Ok(Some(opted_out))
    }
}

/// Mask an E.164 number for display/audit: keep the country prefix and
/// last two digits (`+62812*****89`).
fn mask_msisdn(msisdn: &str) -> String {
    let digits: Vec<char> = msisdn.chars().collect();
    if digits.len() <= 5 {
        return "***".to_owned();
    }
    let head: String = digits[..4].iter().collect();
    let tail: String = digits[digits.len() - 2..].iter().collect();
    format!("{head}*****{tail}")
}
