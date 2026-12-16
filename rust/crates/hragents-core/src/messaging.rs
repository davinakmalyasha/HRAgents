//! WhatsApp / SMS messaging gateway core (pure, deterministic).
//!
//! This module owns everything that must be reproducible without a network:
//! MSISDN normalisation to E.164, provider request construction (Twilio SMS
//! and WhatsApp, Meta WhatsApp Cloud), `{placeholder}` template rendering,
//! Twilio webhook HMAC-SHA1 signature verification, provider status mapping,
//! and consent / opt-out gates. It performs **no** network calls and no
//! persistence: the IPC layer supplies a transport closure to
//! [`MessagingProvider::send_sms`] / [`MessagingProvider::send_whatsapp_text`]
//! (or to the `prepare_*` builders directly) and stores the resulting outbox
//! rows, mirroring how the email outbox works. Secrets travel only inside
//! [`RedactedSecret`], whose `Debug`/`Display` never reveal the value.

use crate::compliance::ConsentState;
use crate::error::{DomainError, DomainResult};
use crate::hiring::ConsentStatus;
use crate::hiring_comms::MessageTemplate;
use crate::ids::{ApplicationId, CandidateId, ComplaintId, EmployeeId, MessageId, MessagingId};
use crate::time::UtcInstant;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Longest WhatsApp text body Meta accepts (characters).
pub const MAX_WHATSAPP_TEXT_CHARS: usize = 4096;
/// Hard cap for a single Twilio SMS body (characters); segment count is a
/// warning, not an error, between the single-segment limits and this cap.
pub const MAX_SMS_BODY_CHARS: usize = 1600;
pub const SMS_GSM_SINGLE_SEGMENT_CHARS: usize = 160;
pub const SMS_GSM_CONCAT_SEGMENT_CHARS: usize = 153;
pub const SMS_UCS2_SINGLE_SEGMENT_CHARS: usize = 70;
pub const SMS_UCS2_CONCAT_SEGMENT_CHARS: usize = 67;
/// Meta Graph API version used in the Cloud request URL.
pub const META_GRAPH_VERSION: &str = "v21.0";

fn validation(code: &'static str, message: impl Into<String>) -> DomainError {
    DomainError::validation(code, message.into())
}

// ---------------------------------------------------------------------------
// MSISDN handling
// ---------------------------------------------------------------------------

/// Normalise a phone number to E.164 (`+` followed by 7-15 digits, first
/// digit non-zero).
///
/// Documented choices:
/// - Common separators (spaces, `-`, `.`, `(`, `)`, tabs) are stripped
///   before validation, so `+62 812-3456-7890` is accepted. Any other
///   non-digit character (letters, `*`, `#`, `/`, ...) is rejected.
/// - A leading `+` is kept; a leading `00` international prefix becomes `+`.
/// - Indonesian local mobile numbers `08...` become `+628...`, and bare
///   `62...` becomes `+62...`. Other local numbers without a country code
///   are rejected rather than guessed.
/// - Landline-looking results are rejected by a simple rule: an Indonesian
///   number (`62...`) whose subscriber part does not start with `8` is a
///   landline (area codes such as `21` for Jakarta) and cannot receive SMS
///   or WhatsApp messages. Non-Indonesian landlines cannot be distinguished
///   generically from the digits alone and are left to the provider.
pub fn normalize_msisdn(input: &str) -> DomainResult<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(validation("E_MSISDN", "a phone number is required"));
    }
    if raw.chars().any(|c| c.is_alphabetic()) {
        return Err(validation(
            "E_MSISDN",
            "a phone number cannot contain letters",
        ));
    }
    // Strip common separators; everything else must be a digit or a single
    // leading '+'.
    let stripped: String = raw
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '.' | '(' | ')' | '\t'))
        .collect();
    if stripped.is_empty() {
        return Err(validation("E_MSISDN", "a phone number is required"));
    }
    for (index, c) in stripped.chars().enumerate() {
        let ok = c.is_ascii_digit() || (c == '+' && index == 0);
        if !ok {
            return Err(validation(
                "E_MSISDN",
                "a phone number may only contain digits, an optional leading +, and common separators (space, dash, dot, parentheses)",
            ));
        }
    }
    let digits: String = if let Some(rest) = stripped.strip_prefix('+') {
        rest.to_owned()
    } else if let Some(rest) = stripped.strip_prefix("00") {
        rest.to_owned()
    } else if stripped.starts_with("08") {
        format!("62{}", &stripped[1..])
    } else if stripped.starts_with('0') {
        return Err(validation(
            "E_MSISDN",
            "a local number must be an Indonesian mobile starting with 08, or include a country code; landline-looking local numbers cannot receive SMS or WhatsApp messages",
        ));
    } else if stripped.starts_with("62") {
        stripped.clone()
    } else {
        return Err(validation(
            "E_MSISDN",
            "a phone number needs a country code (leading + or 00), or be an Indonesian mobile starting with 08 or 62",
        ));
    };
    let length = digits.chars().count();
    if !(7..=15).contains(&length) {
        return Err(validation(
            "E_MSISDN",
            "an E.164 phone number must have 7 to 15 digits",
        ));
    }
    if digits.starts_with('0') {
        return Err(validation(
            "E_MSISDN",
            "an E.164 country code cannot start with 0",
        ));
    }
    if let Some(subscriber) = digits.strip_prefix("62")
        && !subscriber.starts_with('8')
    {
        return Err(validation(
            "E_MSISDN",
            "an Indonesian number whose subscriber part does not start with 8 looks like a landline and cannot receive SMS or WhatsApp messages",
        ));
    }
    Ok(format!("+{digits}"))
}

/// A validated E.164 phone number. Constructed only via
/// [`Msisdn::new`], which applies [`normalize_msisdn`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Msisdn(String);

impl Msisdn {
    pub fn new(input: &str) -> DomainResult<Self> {
        Ok(Self(normalize_msisdn(input)?))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Digits only, without the leading `+` (the form Meta expects).
    pub fn digits(&self) -> &str {
        self.0.strip_prefix('+').unwrap_or(&self.0)
    }
}

impl fmt::Display for Msisdn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::str::FromStr for Msisdn {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

// ---------------------------------------------------------------------------
// Redacted secrets
// ---------------------------------------------------------------------------

/// A secret value (auth token / access token) that never prints itself.
/// `Debug` and `Display` render `***`; the raw value is reachable only via
/// [`RedactedSecret::expose_value`] for building a request header.
#[derive(Clone, PartialEq, Eq)]
pub struct RedactedSecret(String);

impl RedactedSecret {
    pub fn new(value: impl Into<String>) -> DomainResult<Self> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(validation("E_MESSAGING_SECRET", "a secret is required"));
        }
        if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(validation(
                "E_MESSAGING_SECRET",
                "a secret cannot contain whitespace or control characters",
            ));
        }
        Ok(Self(value))
    }

    /// The raw secret. For building `Authorization` headers only; never log
    /// or persist the returned value.
    pub fn expose_value(&self) -> &str {
        &self.0
    }

    /// Internal header values assembled from an already-validated secret
    /// (e.g. `Bearer <token>`, `Basic <base64>`) may contain the single
    /// scheme separator space that [`RedactedSecret::new`] rejects.
    pub(crate) fn from_validated_unchecked(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

impl fmt::Debug for RedactedSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RedactedSecret(***)")
    }
}

impl fmt::Display for RedactedSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

// ---------------------------------------------------------------------------
// Prepared requests and provider responses (no network here)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessagingChannel {
    Sms,
    Whatsapp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessagingProviderKind {
    Twilio,
    MetaWhatsapp,
}

/// One prepared HTTP header. The value is a [`RedactedSecret`] so a
/// `Debug` print of a request can never leak a credential.
#[derive(Clone, PartialEq, Eq)]
pub struct PreparedHeader {
    name: String,
    value: RedactedSecret,
}

impl PreparedHeader {
    pub fn new(name: impl Into<String>, value: RedactedSecret) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Raw header value, for the transport only; never log it.
    pub fn expose_value(&self) -> &str {
        self.value.expose_value()
    }
}

impl fmt::Debug for PreparedHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({:?}, ***)", self.name)
    }
}

/// A fully built provider HTTP request, ready for a transport closure.
/// `Debug` redacts header values, the message body form field, and any
/// JSON body.
#[derive(Clone, PartialEq, Eq)]
pub struct PreparedRequest {
    pub provider: MessagingProviderKind,
    pub channel: MessagingChannel,
    pub method: String,
    pub url: String,
    pub headers: Vec<PreparedHeader>,
    /// Twilio form fields (`To`, `From`, `Body`, optional `StatusCallback`).
    pub form_fields: Vec<(String, String)>,
    /// Meta JSON payload, already serialised.
    pub json_body: Option<String>,
}

impl PreparedRequest {
    pub fn header(&self, name: &str) -> Option<&PreparedHeader> {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
    }

    /// Raw header value, for the transport only; never log it.
    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.header(name).map(PreparedHeader::expose_value)
    }

    pub fn content_type(&self) -> Option<&str> {
        self.header_value("Content-Type")
    }

    /// URL-encoded form body (Twilio) or the JSON payload (Meta).
    pub fn body_bytes(&self) -> Vec<u8> {
        if let Some(json) = &self.json_body {
            return json.as_bytes().to_vec();
        }
        self.form_fields
            .iter()
            .map(|(k, v)| format!("{}={}", url_encode_component(k), url_encode_component(v)))
            .collect::<Vec<_>>()
            .join("&")
            .into_bytes()
    }
}

impl fmt::Debug for PreparedRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|h| (h.name.as_str(), "***"))
            .collect();
        let form_fields: Vec<(&str, &str)> = self
            .form_fields
            .iter()
            .map(|(k, v)| {
                let shown = if k == "Body" { "***" } else { v.as_str() };
                (k.as_str(), shown)
            })
            .collect();
        f.debug_struct("PreparedRequest")
            .field("provider", &self.provider)
            .field("channel", &self.channel)
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("form_fields", &form_fields)
            .field("json_body", &self.json_body.as_ref().map(|_| "***"))
            .finish()
    }
}

/// What a transport returns: the HTTP status and the raw provider body.
/// Callers decide success via [`ProviderResponse::is_success`] /
/// [`ProviderResponse::ensure_success`]; `send_*` itself only fails on
/// validation or a transport error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderResponse {
    pub http_status: u16,
    pub body: String,
}

impl ProviderResponse {
    pub fn new(http_status: u16, body: impl Into<String>) -> Self {
        Self {
            http_status,
            body: body.into(),
        }
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.http_status)
    }

    /// Twilio `sid`, Meta `messages[0].id`, or a top-level `id`, parsed
    /// from a JSON body. `None` for non-JSON bodies.
    pub fn provider_message_id(&self) -> Option<String> {
        let value: serde_json::Value = serde_json::from_str(&self.body).ok()?;
        if let Some(sid) = value.get("sid").and_then(serde_json::Value::as_str) {
            return Some(sid.to_owned());
        }
        if let Some(first) = value
            .get("messages")
            .and_then(serde_json::Value::as_array)
            .and_then(|messages| messages.first())
            && let Some(id) = first.get("id").and_then(serde_json::Value::as_str)
        {
            return Some(id.to_owned());
        }
        value
            .get("id")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
    }

    pub fn ensure_success(&self) -> DomainResult<()> {
        if self.is_success() {
            return Ok(());
        }
        Err(validation(
            "E_MESSAGING_PROVIDER",
            format!(
                "the messaging provider returned HTTP {}: {}",
                self.http_status,
                truncate_chars(self.body.trim(), 300)
            ),
        ))
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn scrub_secrets(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            out = out.replace(secret.as_str(), "***");
        }
    }
    out
}

fn url_encode_component(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0F) as usize] as char);
            }
        }
    }
    out
}

/// Standard-alphabet base64 with padding (std-only; used for the Twilio
/// Basic credential and the webhook signature).
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(triple >> 6) as usize & 63] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[triple as usize & 63] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Validate and trim an outbound message body for a channel. SMS bodies
/// over [`MAX_SMS_BODY_CHARS`] and WhatsApp bodies over
/// [`MAX_WHATSAPP_TEXT_CHARS`] are errors; SMS *segment* count beyond one
/// segment is only a warning (see [`sms_segment_warning`]).
pub fn validate_message_body(body: &str, channel: MessagingChannel) -> DomainResult<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(validation("E_MESSAGE_BODY", "a message body is required"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(validation(
            "E_MESSAGE_BODY",
            "a message body contains unsupported control characters",
        ));
    }
    let count = trimmed.chars().count();
    match channel {
        MessagingChannel::Sms if count > MAX_SMS_BODY_CHARS => {
            return Err(validation(
                "E_MESSAGE_TOO_LONG",
                format!("an SMS body must be at most {MAX_SMS_BODY_CHARS} characters"),
            ));
        }
        MessagingChannel::Whatsapp if count > MAX_WHATSAPP_TEXT_CHARS => {
            return Err(validation(
                "E_MESSAGE_TOO_LONG",
                format!(
                    "a WhatsApp text body must be at most {MAX_WHATSAPP_TEXT_CHARS} characters"
                ),
            ));
        }
        _ => {}
    }
    Ok(trimmed.to_owned())
}

/// A provider. `prepare_*` builds a [`PreparedRequest`] deterministically;
/// the default `send_*` runs it through the caller-supplied transport
/// closure, so the IPC layer can plug in real HTTP and tests plug in fakes.
/// No implementation in this module performs network I/O.
pub trait MessagingProvider {
    fn provider_kind(&self) -> MessagingProviderKind;

    fn prepare_sms(&self, to: &str, body: &str) -> DomainResult<PreparedRequest>;

    fn prepare_whatsapp_text(&self, to: &str, body: &str) -> DomainResult<PreparedRequest>;

    /// Extra values that must never appear in a surfaced transport error
    /// (raw tokens and the encoded `Authorization` header values).
    fn redaction_secrets(&self) -> Vec<String> {
        Vec::new()
    }

    fn send_sms(
        &self,
        to: &str,
        body: &str,
        transport: &dyn Fn(&PreparedRequest) -> Result<ProviderResponse, String>,
    ) -> DomainResult<ProviderResponse> {
        let request = self.prepare_sms(to, body)?;
        self.dispatch(&request, transport)
    }

    fn send_whatsapp_text(
        &self,
        to: &str,
        body: &str,
        transport: &dyn Fn(&PreparedRequest) -> Result<ProviderResponse, String>,
    ) -> DomainResult<ProviderResponse> {
        let request = self.prepare_whatsapp_text(to, body)?;
        self.dispatch(&request, transport)
    }

    fn dispatch(
        &self,
        request: &PreparedRequest,
        transport: &dyn Fn(&PreparedRequest) -> Result<ProviderResponse, String>,
    ) -> DomainResult<ProviderResponse> {
        let mut secrets = self.redaction_secrets();
        secrets.extend(request.headers.iter().map(|h| h.expose_value().to_owned()));
        match transport(request) {
            Ok(response) => Ok(response),
            Err(error) => Err(validation(
                "E_MESSAGING_TRANSPORT",
                format!(
                    "the messaging transport failed: {}",
                    truncate_chars(&scrub_secrets(&error, &secrets), 500)
                ),
            )),
        }
    }
}

fn validate_provider_identifier(value: &str, label: &str) -> DomainResult<()> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(validation(
            "E_MESSAGING_CONFIG",
            format!("{label} must be a non-empty identifier of letters, digits, '_' or '-'"),
        ));
    }
    Ok(())
}

fn validate_callback_url(value: &str) -> DomainResult<()> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || !(trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(validation(
            "E_MESSAGING_CONFIG",
            "a status callback URL must be an http(s) URL without whitespace",
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Twilio (SMS + WhatsApp over the same Messages API)
// ---------------------------------------------------------------------------

/// Non-secret Twilio configuration (settings key of the caller's choosing).
/// The auth token is sealed separately as a [`RedactedSecret`] and never
/// stored here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TwilioProviderConfig {
    pub account_sid: String,
    pub sms_from: String,
    pub whatsapp_from: String,
    pub status_callback_url: Option<String>,
}

impl TwilioProviderConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_provider_identifier(&self.account_sid, "a Twilio account SID")?;
        normalize_msisdn(&self.sms_from)?;
        normalize_msisdn(&self.whatsapp_from)?;
        if let Some(url) = &self.status_callback_url {
            validate_callback_url(url)?;
        }
        Ok(())
    }
}

pub struct TwilioProvider {
    account_sid: String,
    auth_token: RedactedSecret,
    sms_from: String,
    whatsapp_from: String,
    status_callback_url: Option<String>,
}

impl TwilioProvider {
    pub fn new(
        account_sid: impl Into<String>,
        auth_token: RedactedSecret,
        sms_from: &str,
        whatsapp_from: &str,
    ) -> DomainResult<Self> {
        let account_sid = account_sid.into();
        validate_provider_identifier(&account_sid, "a Twilio account SID")?;
        Ok(Self {
            account_sid: account_sid.trim().to_owned(),
            auth_token,
            sms_from: normalize_msisdn(sms_from)?,
            whatsapp_from: normalize_msisdn(whatsapp_from)?,
            status_callback_url: None,
        })
    }

    pub fn from_config(
        config: &TwilioProviderConfig,
        auth_token: RedactedSecret,
    ) -> DomainResult<Self> {
        config.validate()?;
        Ok(Self {
            account_sid: config.account_sid.trim().to_owned(),
            auth_token,
            sms_from: normalize_msisdn(&config.sms_from)?,
            whatsapp_from: normalize_msisdn(&config.whatsapp_from)?,
            status_callback_url: config
                .status_callback_url
                .as_ref()
                .map(|url| url.trim().to_owned()),
        })
    }

    pub fn with_status_callback_url(mut self, url: &str) -> DomainResult<Self> {
        validate_callback_url(url)?;
        self.status_callback_url = Some(url.trim().to_owned());
        Ok(self)
    }

    pub fn account_sid(&self) -> &str {
        &self.account_sid
    }

    pub fn sms_from(&self) -> &str {
        &self.sms_from
    }

    pub fn whatsapp_from(&self) -> &str {
        &self.whatsapp_from
    }

    pub fn status_callback_url(&self) -> Option<&str> {
        self.status_callback_url.as_deref()
    }

    fn authorization_value(&self) -> String {
        let credential = format!("{}:{}", self.account_sid, self.auth_token.expose_value());
        format!("Basic {}", base64_encode(credential.as_bytes()))
    }

    fn build_request(
        &self,
        channel: MessagingChannel,
        to_field: String,
        from_field: String,
        body: String,
    ) -> PreparedRequest {
        let mut form_fields = vec![
            ("To".to_owned(), to_field),
            ("From".to_owned(), from_field),
            ("Body".to_owned(), body),
        ];
        if let Some(url) = &self.status_callback_url {
            form_fields.push(("StatusCallback".to_owned(), url.clone()));
        }
        PreparedRequest {
            provider: MessagingProviderKind::Twilio,
            channel,
            method: "POST".to_owned(),
            url: format!(
                "https://api.twilio.com/2010-04-01/Accounts/{}/Messages.json",
                self.account_sid
            ),
            headers: vec![
                PreparedHeader::new(
                    "Authorization",
                    RedactedSecret::from_validated_unchecked(self.authorization_value()),
                ),
                PreparedHeader::new(
                    "Content-Type",
                    RedactedSecret::from_validated_unchecked("application/x-www-form-urlencoded"),
                ),
            ],
            form_fields,
            json_body: None,
        }
    }
}

impl MessagingProvider for TwilioProvider {
    fn provider_kind(&self) -> MessagingProviderKind {
        MessagingProviderKind::Twilio
    }

    fn prepare_sms(&self, to: &str, body: &str) -> DomainResult<PreparedRequest> {
        let to = normalize_msisdn(to)?;
        let body = validate_message_body(body, MessagingChannel::Sms)?;
        Ok(self.build_request(MessagingChannel::Sms, to, self.sms_from.clone(), body))
    }

    fn prepare_whatsapp_text(&self, to: &str, body: &str) -> DomainResult<PreparedRequest> {
        let to = normalize_msisdn(to)?;
        let body = validate_message_body(body, MessagingChannel::Whatsapp)?;
        Ok(self.build_request(
            MessagingChannel::Whatsapp,
            format!("whatsapp:{to}"),
            format!("whatsapp:{}", self.whatsapp_from),
            body,
        ))
    }

    fn redaction_secrets(&self) -> Vec<String> {
        vec![
            self.auth_token.expose_value().to_owned(),
            self.authorization_value(),
        ]
    }
}

// ---------------------------------------------------------------------------
// Meta WhatsApp Cloud API
// ---------------------------------------------------------------------------

/// Non-secret Meta configuration. The access token is sealed separately.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MetaWhatsAppConfig {
    /// The WhatsApp business phone-number ID (not the MSISDN itself).
    pub phone_number_id: String,
}

impl MetaWhatsAppConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_provider_identifier(&self.phone_number_id, "a Meta phone number ID")
    }
}

pub struct MetaWhatsAppProvider {
    access_token: RedactedSecret,
    phone_number_id: String,
}

impl MetaWhatsAppProvider {
    pub fn new(
        access_token: RedactedSecret,
        phone_number_id: impl Into<String>,
    ) -> DomainResult<Self> {
        let phone_number_id = phone_number_id.into();
        validate_provider_identifier(&phone_number_id, "a Meta phone number ID")?;
        Ok(Self {
            access_token,
            phone_number_id: phone_number_id.trim().to_owned(),
        })
    }

    pub fn from_config(
        config: &MetaWhatsAppConfig,
        access_token: RedactedSecret,
    ) -> DomainResult<Self> {
        Self::new(access_token, config.phone_number_id.clone())
    }

    pub fn phone_number_id(&self) -> &str {
        &self.phone_number_id
    }
}

impl MessagingProvider for MetaWhatsAppProvider {
    fn provider_kind(&self) -> MessagingProviderKind {
        MessagingProviderKind::MetaWhatsapp
    }

    fn prepare_sms(&self, _to: &str, _body: &str) -> DomainResult<PreparedRequest> {
        Err(validation(
            "E_PROVIDER_UNSUPPORTED",
            "Meta WhatsApp Cloud cannot send SMS; use a Twilio provider for SMS",
        ))
    }

    fn prepare_whatsapp_text(&self, to: &str, body: &str) -> DomainResult<PreparedRequest> {
        let to = Msisdn::new(to)?;
        let body = validate_message_body(body, MessagingChannel::Whatsapp)?;
        let payload = serde_json::json!({
            "messaging_product": "whatsapp",
            "to": to.digits(),
            "type": "text",
            "text": { "body": body },
        });
        let json_body = serde_json::to_string(&payload).map_err(|error| {
            DomainError::invariant(format!("serialising a Meta payload: {error}"))
        })?;
        Ok(PreparedRequest {
            provider: MessagingProviderKind::MetaWhatsapp,
            channel: MessagingChannel::Whatsapp,
            method: "POST".to_owned(),
            url: format!(
                "https://graph.facebook.com/{}/{}/messages",
                META_GRAPH_VERSION, self.phone_number_id
            ),
            headers: vec![
                PreparedHeader::new(
                    "Authorization",
                    RedactedSecret::from_validated_unchecked(format!(
                        "Bearer {}",
                        self.access_token.expose_value()
                    )),
                ),
                PreparedHeader::new(
                    "Content-Type",
                    RedactedSecret::from_validated_unchecked("application/json"),
                ),
            ],
            form_fields: Vec::new(),
            json_body: Some(json_body),
        })
    }

    fn redaction_secrets(&self) -> Vec<String> {
        vec![self.access_token.expose_value().to_owned()]
    }
}

// ---------------------------------------------------------------------------
// Template rendering ({name} placeholders, as hiring_comms templates use)
// ---------------------------------------------------------------------------

enum TemplateSegment {
    Literal(String),
    Variable(String),
}

fn is_valid_placeholder(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        _ => false,
    }
}

fn parse_template(template: &str) -> DomainResult<Vec<TemplateSegment>> {
    let mut segments = Vec::new();
    let mut literal_start = 0usize;
    let mut chars = template.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '{' => {
                if literal_start < index {
                    segments.push(TemplateSegment::Literal(
                        template[literal_start..index].to_owned(),
                    ));
                }
                let mut name = String::new();
                let mut closing_index = None;
                for (inner_index, inner) in chars.by_ref() {
                    match inner {
                        '}' => {
                            closing_index = Some(inner_index);
                            break;
                        }
                        '{' => {
                            return Err(validation(
                                "E_TEMPLATE_SYNTAX",
                                "a template placeholder cannot contain a nested '{'",
                            ));
                        }
                        _ => name.push(inner),
                    }
                }
                let Some(closing) = closing_index else {
                    return Err(validation(
                        "E_TEMPLATE_SYNTAX",
                        "a template has an unmatched '{'",
                    ));
                };
                if !is_valid_placeholder(&name) {
                    return Err(validation(
                        "E_TEMPLATE_SYNTAX",
                        format!(
                            "template placeholder {{{name}}} is invalid; use letters, digits and '_' starting with a letter or '_'"
                        ),
                    ));
                }
                segments.push(TemplateSegment::Variable(name));
                literal_start = closing + 1;
            }
            '}' => {
                return Err(validation(
                    "E_TEMPLATE_SYNTAX",
                    "a template has an unmatched '}'",
                ));
            }
            _ => {}
        }
    }
    if literal_start < template.len() {
        segments.push(TemplateSegment::Literal(
            template[literal_start..].to_owned(),
        ));
    }
    Ok(segments)
}

/// Placeholder names used by a template, sorted and de-duplicated.
pub fn template_variables(template: &str) -> DomainResult<Vec<String>> {
    let mut names = BTreeSet::new();
    for segment in parse_template(template)? {
        if let TemplateSegment::Variable(name) = segment {
            names.insert(name);
        }
    }
    Ok(names.into_iter().collect())
}

/// Render a `{name}`-style template. Every placeholder must have a value
/// and every supplied value must be used (so a typo on either side is an
/// error, never a silent mismatch); values are trimmed, an empty value is
/// an error, and unbalanced braces are a syntax error. There is no escape
/// mechanism: literal braces are not supported.
pub fn render_message_template(template: &str, variables: &[(&str, &str)]) -> DomainResult<String> {
    if template.trim().is_empty() {
        return Err(validation(
            "E_TEMPLATE_SYNTAX",
            "a message template cannot be empty",
        ));
    }
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in variables {
        let name = (*name).to_owned();
        if name.is_empty() {
            return Err(validation(
                "E_TEMPLATE_VARIABLE",
                "a template variable name cannot be empty",
            ));
        }
        let trimmed = value.trim().to_owned();
        if trimmed.is_empty() {
            return Err(validation(
                "E_TEMPLATE_VARIABLE",
                format!("template variable {name} has an empty value"),
            ));
        }
        if values.insert(name.clone(), trimmed).is_some() {
            return Err(validation(
                "E_TEMPLATE_VARIABLE",
                format!("template variable {name} was supplied twice"),
            ));
        }
    }
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut out = String::new();
    for segment in parse_template(template)? {
        match segment {
            TemplateSegment::Literal(text) => out.push_str(&text),
            TemplateSegment::Variable(name) => {
                let Some(value) = values.get(&name) else {
                    return Err(validation(
                        "E_TEMPLATE_VARIABLE",
                        format!("template variable {name} has no value"),
                    ));
                };
                used.insert(name);
                out.push_str(value);
            }
        }
    }
    if let Some(unused) = values.keys().find(|name| !used.contains(*name)) {
        return Err(validation(
            "E_TEMPLATE_VARIABLE",
            format!("template variable {unused} is not used by the template"),
        ));
    }
    Ok(out)
}

/// Render a [`MessageTemplate`] body (the `hiring_comms` template shape)
/// with the same strict rules as [`render_message_template`].
pub fn render_hiring_message_template(
    template: &MessageTemplate,
    variables: &[(&str, &str)],
) -> DomainResult<String> {
    render_message_template(&template.body, variables)
}

const GSM_BASIC: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
const GSM_EXTENDED: &str = "^{}\\[~]|€\u{c}";

fn gsm_units(text: &str) -> Option<usize> {
    let mut units = 0usize;
    for ch in text.chars() {
        if GSM_BASIC.contains(ch) {
            units += 1;
        } else if GSM_EXTENDED.contains(ch) {
            units += 2;
        } else {
            return None;
        }
    }
    Some(units)
}

/// Estimated SMS segment count: GSM-7 limits (160 / 153) when the text fits
/// the GSM repertoire, otherwise UCS-2 limits (70 / 67) on UTF-16 units.
/// This is a warning aid, never an error.
pub fn sms_segment_count(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    if let Some(units) = gsm_units(text) {
        if units <= SMS_GSM_SINGLE_SEGMENT_CHARS {
            1
        } else {
            units.div_ceil(SMS_GSM_CONCAT_SEGMENT_CHARS)
        }
    } else {
        let units = text.encode_utf16().count();
        if units <= SMS_UCS2_SINGLE_SEGMENT_CHARS {
            1
        } else {
            units.div_ceil(SMS_UCS2_CONCAT_SEGMENT_CHARS)
        }
    }
}

/// `Some(warning)` when an SMS would be sent as more than one segment.
pub fn sms_segment_warning(text: &str) -> Option<String> {
    let segments = sms_segment_count(text);
    if segments > 1 {
        Some(format!(
            "this SMS will be sent as {segments} segments and may cost more"
        ))
    } else {
        None
    }
}

/// A rendered message plus its channel length assessment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RenderedMessage {
    pub text: String,
    pub channel: MessagingChannel,
    /// SMS segment estimate; `None` for WhatsApp.
    pub segment_count: Option<usize>,
    /// SMS multi-segment warning; never an error. `None` otherwise.
    pub warning: Option<String>,
}

/// Render a template for a channel, applying the channel length rules:
/// WhatsApp over [`MAX_WHATSAPP_TEXT_CHARS`] is an error; an SMS over one
/// segment only adds a warning (over [`MAX_SMS_BODY_CHARS`] is an error).
pub fn render_message_for_channel(
    template: &str,
    variables: &[(&str, &str)],
    channel: MessagingChannel,
) -> DomainResult<RenderedMessage> {
    let rendered = render_message_template(template, variables)?;
    let text = validate_message_body(&rendered, channel)?;
    let (segment_count, warning) = match channel {
        MessagingChannel::Sms => (Some(sms_segment_count(&text)), sms_segment_warning(&text)),
        MessagingChannel::Whatsapp => (None, None),
    };
    Ok(RenderedMessage {
        text,
        channel,
        segment_count,
        warning,
    })
}

// ---------------------------------------------------------------------------
// SHA-1 + HMAC-SHA1 (std-only, for Twilio webhook verification)
// ---------------------------------------------------------------------------

/// SHA-1 digest of `data` (FIPS 180-1), implemented in-module because the
/// core crate carries no SHA-1 dependency.
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut words = [0u32; 80];
        for i in 0..16 {
            words[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            words[i] = (words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) =
            (state[0], state[1], state[2], state[3], state[4]);
        for (i, &w) in words.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(w);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
    }

    let mut digest = [0u8; 20];
    for (i, value) in state.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    digest
}

/// HMAC-SHA1 (RFC 2104) digest of `data` under `key`.
pub fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha1_digest(key);
        key_block[..20].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + data.len());
    inner.extend(key_block.iter().map(|byte| byte ^ 0x36));
    inner.extend_from_slice(data);
    let inner_digest = sha1_digest(&inner);

    let mut outer = Vec::with_capacity(64 + 20);
    outer.extend(key_block.iter().map(|byte| byte ^ 0x5C));
    outer.extend_from_slice(&inner_digest);
    sha1_digest(&outer)
}

/// Constant-time byte equality (no early exit on the first difference).
pub fn constant_time_equal(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    let max = a.len().max(b.len());
    for i in 0..max {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

/// Twilio request signature: base64 HMAC-SHA1, under the auth token, of
/// `url + concatenated sorted params` (each param as `key` immediately
/// followed by `value`, params sorted by key, no separators).
pub fn twilio_signature<P: AsRef<str>, V: AsRef<str>>(
    auth_token: &RedactedSecret,
    url: &str,
    params: &[(P, V)],
) -> String {
    let mut sorted: Vec<(&P, &V)> = params.iter().map(|(k, v)| (k, v)).collect();
    sorted.sort_by(|a, b| a.0.as_ref().cmp(b.0.as_ref()));
    let mut assembled = String::from(url);
    for (key, value) in sorted {
        assembled.push_str(key.as_ref());
        assembled.push_str(value.as_ref());
    }
    base64_encode(&hmac_sha1(
        auth_token.expose_value().as_bytes(),
        assembled.as_bytes(),
    ))
}

/// Verify a Twilio `X-Twilio-Signature` header in constant time.
pub fn verify_twilio_signature<P: AsRef<str>, V: AsRef<str>>(
    auth_token: &RedactedSecret,
    url: &str,
    params: &[(P, V)],
    signature: &str,
) -> bool {
    let expected = twilio_signature(auth_token, url, params);
    constant_time_equal(expected.as_bytes(), signature.trim().as_bytes())
}

// ---------------------------------------------------------------------------
// Delivery status mapping and webhook parsing
// ---------------------------------------------------------------------------

/// One internal delivery status for both providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageDeliveryStatus {
    Queued,
    Sending,
    Sent,
    Delivered,
    Read,
    Undelivered,
    Failed,
    Canceled,
}

impl MessageDeliveryStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Read => "read",
            Self::Undelivered => "undelivered",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }

    /// Monotone progress rank for ignoring out-of-order callbacks
    /// (`Read` is the successful end state; failures rank highest so they
    /// are never overwritten by a late progress callback).
    pub const fn progress_rank(self) -> u8 {
        match self {
            Self::Queued => 0,
            Self::Sending => 1,
            Self::Sent => 2,
            Self::Delivered => 3,
            Self::Read => 4,
            Self::Undelivered | Self::Failed | Self::Canceled => 5,
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Read | Self::Undelivered | Self::Failed | Self::Canceled
        )
    }

    pub const fn is_failed(self) -> bool {
        matches!(self, Self::Undelivered | Self::Failed | Self::Canceled)
    }
}

/// Map a Twilio `MessageStatus` value. Unknown values are an error.
pub fn parse_twilio_status(value: &str) -> DomainResult<MessageDeliveryStatus> {
    match value.trim().to_ascii_lowercase().as_str() {
        "queued" => Ok(MessageDeliveryStatus::Queued),
        "sending" => Ok(MessageDeliveryStatus::Sending),
        "sent" => Ok(MessageDeliveryStatus::Sent),
        "delivered" => Ok(MessageDeliveryStatus::Delivered),
        "undelivered" => Ok(MessageDeliveryStatus::Undelivered),
        "failed" => Ok(MessageDeliveryStatus::Failed),
        "canceled" | "cancelled" => Ok(MessageDeliveryStatus::Canceled),
        other => Err(validation(
            "E_MESSAGE_STATUS",
            format!("unknown Twilio message status '{other}'"),
        )),
    }
}

/// Map a Meta WhatsApp webhook status value. Unknown values are an error.
pub fn parse_meta_status(value: &str) -> DomainResult<MessageDeliveryStatus> {
    match value.trim().to_ascii_lowercase().as_str() {
        "sent" => Ok(MessageDeliveryStatus::Sent),
        "delivered" => Ok(MessageDeliveryStatus::Delivered),
        "read" => Ok(MessageDeliveryStatus::Read),
        "failed" => Ok(MessageDeliveryStatus::Failed),
        other => Err(validation(
            "E_MESSAGE_STATUS",
            format!("unknown Meta WhatsApp message status '{other}'"),
        )),
    }
}

fn param_value<'a, P: AsRef<str>, V: AsRef<str>>(
    params: &'a [(P, V)],
    key: &str,
) -> Option<&'a str> {
    params
        .iter()
        .find(|(name, _)| name.as_ref() == key)
        .map(|(_, value)| value.as_ref())
}

/// Parsed Twilio status callback (`MessageSid`, `MessageStatus`,
/// optional `ErrorCode`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TwilioStatusCallback {
    pub provider_message_id: String,
    pub status: MessageDeliveryStatus,
    pub error_code: Option<String>,
}

pub fn parse_twilio_status_callback<P: AsRef<str>, V: AsRef<str>>(
    params: &[(P, V)],
) -> DomainResult<TwilioStatusCallback> {
    let provider_message_id = param_value(params, "MessageSid")
        .map(str::trim)
        .filter(|sid| !sid.is_empty())
        .ok_or_else(|| {
            validation(
                "E_MESSAGE_STATUS",
                "a Twilio status callback needs a MessageSid",
            )
        })?
        .to_owned();
    let status_raw = param_value(params, "MessageStatus").ok_or_else(|| {
        validation(
            "E_MESSAGE_STATUS",
            "a Twilio status callback needs a MessageStatus",
        )
    })?;
    let error_code = param_value(params, "ErrorCode")
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(ToOwned::to_owned);
    Ok(TwilioStatusCallback {
        provider_message_id,
        status: parse_twilio_status(status_raw)?,
        error_code,
    })
}

/// One entry of a Meta WhatsApp `statuses` webhook array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MetaStatusUpdate {
    pub provider_message_id: String,
    pub status: MessageDeliveryStatus,
    pub timestamp: Option<String>,
    pub error_code: Option<String>,
}

fn json_simple_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Parse every status update in a Meta webhook payload
/// (`entry[].changes[].value.statuses[]`). Unknown statuses are an error.
pub fn parse_meta_status_updates(
    payload: &serde_json::Value,
) -> DomainResult<Vec<MetaStatusUpdate>> {
    let mut updates = Vec::new();
    let entries = payload
        .get("entry")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            validation(
                "E_MESSAGE_STATUS",
                "a Meta webhook payload has no entry array",
            )
        })?;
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
                let provider_message_id = item
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| {
                        validation("E_MESSAGE_STATUS", "a Meta status update needs an id")
                    })?
                    .to_owned();
                let status_raw = item
                    .get("status")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        validation("E_MESSAGE_STATUS", "a Meta status update needs a status")
                    })?;
                let error_code = item
                    .get("errors")
                    .and_then(serde_json::Value::as_array)
                    .and_then(|errors| errors.first())
                    .and_then(|error| error.get("code"))
                    .and_then(json_simple_string);
                updates.push(MetaStatusUpdate {
                    provider_message_id,
                    status: parse_meta_status(status_raw)?,
                    timestamp: item.get("timestamp").and_then(json_simple_string),
                    error_code,
                });
            }
        }
    }
    if updates.is_empty() {
        return Err(validation(
            "E_MESSAGE_STATUS",
            "a Meta webhook payload has no statuses",
        ));
    }
    Ok(updates)
}

// ---------------------------------------------------------------------------
// Consent / opt-out gates
// ---------------------------------------------------------------------------

/// Consent state scoped to one messaging purpose. Mirrors the candidate /
/// compliance consent lifecycle: a withdrawn consent is never silently
/// re-granted, and `OptedOut` records a channel-level STOP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessagingConsentStatus {
    Granted,
    Pending,
    Withdrawn,
    Expired,
    OptedOut,
}

impl MessagingConsentStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Granted => "granted",
            Self::Pending => "pending",
            Self::Withdrawn => "withdrawn",
            Self::Expired => "expired",
            Self::OptedOut => "opted_out",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "granted" => Some(Self::Granted),
            "pending" => Some(Self::Pending),
            "withdrawn" => Some(Self::Withdrawn),
            "expired" => Some(Self::Expired),
            "opted_out" => Some(Self::OptedOut),
            _ => None,
        }
    }
}

impl From<ConsentStatus> for MessagingConsentStatus {
    fn from(status: ConsentStatus) -> Self {
        match status {
            ConsentStatus::Granted => Self::Granted,
            ConsentStatus::Pending => Self::Pending,
            ConsentStatus::Withdrawn => Self::Withdrawn,
            ConsentStatus::Expired => Self::Expired,
        }
    }
}

impl From<ConsentState> for MessagingConsentStatus {
    fn from(state: ConsentState) -> Self {
        match state {
            ConsentState::Granted => Self::Granted,
            ConsentState::Pending => Self::Pending,
            ConsentState::Withdrawn => Self::Withdrawn,
            ConsentState::Expired => Self::Expired,
        }
    }
}

/// Why a message is being sent. The consent status handed to
/// [`may_message`] must be the record for this purpose: `Marketing`
/// requires a granted *marketing* record, not a recruitment one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessagePurpose {
    Recruitment,
    Employment,
    Transactional,
    Marketing,
}

/// Pure consent gate. Withdrawn, expired, pending, or opted-out consent
/// (or a channel-level opt-out) blocks every purpose; only `Granted`
/// permits sending, and then only when `opted_out` is false.
pub fn may_message(
    consent: MessagingConsentStatus,
    _purpose: MessagePurpose,
    opted_out: bool,
) -> bool {
    if opted_out || consent == MessagingConsentStatus::OptedOut {
        return false;
    }
    consent == MessagingConsentStatus::Granted
}

/// [`may_message`] as a fallible check, with a stable error code for the
/// outbox / UI to surface.
pub fn ensure_may_message(
    consent: MessagingConsentStatus,
    purpose: MessagePurpose,
    opted_out: bool,
) -> DomainResult<()> {
    if may_message(consent, purpose, opted_out) {
        return Ok(());
    }
    if opted_out || consent == MessagingConsentStatus::OptedOut {
        return Err(DomainError::conflict(
            "E_MESSAGING_OPTED_OUT",
            "the recipient has opted out of messages on this channel",
        ));
    }
    if consent == MessagingConsentStatus::Withdrawn {
        return Err(DomainError::conflict(
            "E_CONSENT_WITHDRAWN",
            "consent was withdrawn; no message may be sent",
        ));
    }
    Err(validation(
        "E_CONSENT_REQUIRED",
        "consent must be granted for this purpose before messaging",
    ))
}

/// An opt-in / opt-out keyword received on the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboundOptKeyword {
    Stop,
    Start,
}

/// Recognise an exact `STOP` / `START` keyword (case-insensitive, trimmed).
/// Longer sentences containing the word are not keywords.
pub fn parse_inbound_opt_keyword(body: &str) -> Option<InboundOptKeyword> {
    match body.trim().to_ascii_lowercase().as_str() {
        "stop" => Some(InboundOptKeyword::Stop),
        "start" => Some(InboundOptKeyword::Start),
        _ => None,
    }
}

pub fn is_opt_out_keyword(body: &str) -> bool {
    parse_inbound_opt_keyword(body) == Some(InboundOptKeyword::Stop)
}

pub fn is_opt_in_keyword(body: &str) -> bool {
    parse_inbound_opt_keyword(body) == Some(InboundOptKeyword::Start)
}

/// Apply an inbound keyword to a consent status. `STOP` moves any status
/// except `Withdrawn` to `OptedOut` (withdrawn stays withdrawn — it is the
/// stronger signal). `START` lifts `OptedOut` back to `Granted` but never
/// resurrects `Withdrawn`/`Expired`/`Pending`: those need a new consent
/// record, exactly as in `compliance::ConsentRecord`.
pub fn apply_inbound_opt_keyword(
    current: MessagingConsentStatus,
    body: &str,
) -> MessagingConsentStatus {
    match parse_inbound_opt_keyword(body) {
        Some(InboundOptKeyword::Stop) => {
            if current == MessagingConsentStatus::Withdrawn {
                MessagingConsentStatus::Withdrawn
            } else {
                MessagingConsentStatus::OptedOut
            }
        }
        Some(InboundOptKeyword::Start) => {
            if current == MessagingConsentStatus::OptedOut {
                MessagingConsentStatus::Granted
            } else {
                current
            }
        }
        None => current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::UtcInstant;

    fn secret(value: &str) -> RedactedSecret {
        RedactedSecret::new(value).unwrap()
    }

    fn twilio() -> TwilioProvider {
        TwilioProvider::new(
            "ACtest123",
            secret("token123"),
            "+6281200000001",
            "+6281200000002",
        )
        .unwrap()
    }

    fn meta() -> MetaWhatsAppProvider {
        MetaWhatsAppProvider::new(secret("meta-token-secret"), "1234567890").unwrap()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn msisdn_e164_table_accepts() {
        let cases = [
            ("081234567890", "+6281234567890"),
            ("+62 812-3456-7890", "+6281234567890"),
            ("+62 (812) 3456.7890", "+6281234567890"),
            ("6281234567890", "+6281234567890"),
            ("006281234567890", "+6281234567890"),
            ("+1 415 555 0132", "+14155550132"),
            ("  +44 20 7946 0958 ", "+442079460958"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_msisdn(input).unwrap(), expected, "input: {input}");
        }
        assert_eq!(
            Msisdn::new("081234567890").unwrap().digits(),
            "6281234567890"
        );
        assert_eq!(
            Msisdn::new("081234567890").unwrap().to_string(),
            "+6281234567890"
        );
    }

    #[test]
    fn msisdn_rejects() {
        for input in [
            "",
            "   ",
            "0812abc67890",      // letters
            "+62abc812345",      // letters
            "12345",             // missing country code / too short
            "+62215550100",      // Indonesian landline look (+62 21 ...)
            "0215550100",        // Jakarta local landline
            "+0123456789",       // country code starting with 0
            "+6281234567890123", // 17 digits, over E.164 max
            "812345678",         // bare subscriber number, no country code
            "+62+812345678",     // '+' not leading
            "0812/345678",       // unsupported separator
        ] {
            assert!(normalize_msisdn(input).is_err(), "should reject: {input}");
        }
        assert_eq!(normalize_msisdn("nope").unwrap_err().code(), "E_MSISDN");
    }

    #[test]
    fn redacted_debug_never_contains_secret() {
        let token = secret("super-secret-token-42");
        assert!(!format!("{token:?}").contains("super-secret-token-42"));
        assert_eq!(format!("{token}"), "***");
        assert!(RedactedSecret::new("").is_err());
        assert!(RedactedSecret::new("has space").is_err());

        let twilio_req = twilio()
            .prepare_whatsapp_text("+628123456789", "Hello there, candidate.")
            .unwrap();
        let debug = format!("{twilio_req:?}");
        assert!(!debug.contains("token123"), "debug leaked token: {debug}");
        assert!(
            !debug.contains("QUN0ZXN0MTIzOnRva2VuMTIz"),
            "debug: {debug}"
        );
        assert!(!debug.contains("Hello there"), "debug leaked body: {debug}");

        let meta_req = meta()
            .prepare_whatsapp_text("+628123456789", "Hello there, candidate.")
            .unwrap();
        let debug = format!("{meta_req:?}");
        assert!(!debug.contains("meta-token-secret"), "debug: {debug}");
        assert!(!debug.contains("Hello there"), "debug leaked body: {debug}");
    }

    #[test]
    fn twilio_sms_and_whatsapp_request_shape() {
        let provider = twilio()
            .with_status_callback_url("https://example.com/hook")
            .unwrap();
        let sms = provider
            .prepare_sms("081234567890", "Your interview is confirmed.")
            .unwrap();
        assert_eq!(sms.provider, MessagingProviderKind::Twilio);
        assert_eq!(sms.channel, MessagingChannel::Sms);
        assert_eq!(sms.method, "POST");
        assert_eq!(
            sms.url,
            "https://api.twilio.com/2010-04-01/Accounts/ACtest123/Messages.json"
        );
        assert_eq!(
            sms.form_fields,
            vec![
                ("To".to_owned(), "+6281234567890".to_owned()),
                ("From".to_owned(), "+6281200000001".to_owned()),
                ("Body".to_owned(), "Your interview is confirmed.".to_owned()),
                (
                    "StatusCallback".to_owned(),
                    "https://example.com/hook".to_owned()
                ),
            ]
        );
        assert!(!sms.form_fields.iter().any(|(k, _)| k == "MediaUrl"));
        // Basic base64("ACtest123:token123"), computed independently.
        assert_eq!(
            sms.header_value("Authorization"),
            Some("Basic QUN0ZXN0MTIzOnRva2VuMTIz")
        );
        assert_eq!(
            sms.content_type(),
            Some("application/x-www-form-urlencoded")
        );
        assert!(sms.json_body.is_none());
        let body = String::from_utf8(sms.body_bytes()).unwrap();
        assert!(body.contains("To=%2B6281234567890"), "body: {body}");
        assert!(
            body.contains("Body=Your+interview+is+confirmed."),
            "body: {body}"
        );

        let wa = provider
            .prepare_whatsapp_text("081234567890", "Your interview is confirmed.")
            .unwrap();
        assert_eq!(wa.channel, MessagingChannel::Whatsapp);
        assert_eq!(
            wa.form_fields[0],
            ("To".to_owned(), "whatsapp:+6281234567890".to_owned())
        );
        assert_eq!(
            wa.form_fields[1],
            ("From".to_owned(), "whatsapp:+6281200000002".to_owned())
        );

        assert!(provider.prepare_sms("not-a-number", "hi").is_err());
        assert!(provider.prepare_sms("+628123456789", "   ").is_err());
        assert_eq!(provider.provider_kind(), MessagingProviderKind::Twilio);
    }

    #[test]
    fn meta_whatsapp_request_shape_and_no_sms() {
        let provider = meta();
        let req = provider
            .prepare_whatsapp_text("0812 3456 7890", "Hello, candidate.")
            .unwrap();
        assert_eq!(req.provider, MessagingProviderKind::MetaWhatsapp);
        assert_eq!(req.channel, MessagingChannel::Whatsapp);
        assert_eq!(
            req.url,
            "https://graph.facebook.com/v21.0/1234567890/messages"
        );
        assert_eq!(
            req.header_value("Authorization"),
            Some("Bearer meta-token-secret")
        );
        assert_eq!(req.content_type(), Some("application/json"));
        assert!(req.form_fields.is_empty());
        let payload: serde_json::Value =
            serde_json::from_str(req.json_body.as_ref().unwrap()).unwrap();
        assert_eq!(payload["messaging_product"], "whatsapp");
        assert_eq!(payload["to"], "6281234567890");
        assert_eq!(payload["type"], "text");
        assert_eq!(payload["text"]["body"], "Hello, candidate.");

        let err = provider.prepare_sms("+628123456789", "hi").unwrap_err();
        assert_eq!(err.code(), "E_PROVIDER_UNSUPPORTED");
        assert_eq!(
            provider.provider_kind(),
            MessagingProviderKind::MetaWhatsapp
        );
    }

    #[test]
    fn send_via_fake_transport_and_error_scrubbing() {
        let provider = twilio();
        let response = provider
            .send_sms("+628123456789", "Hello.", &|request: &PreparedRequest| {
                assert_eq!(request.channel, MessagingChannel::Sms);
                Ok(ProviderResponse::new(
                    201,
                    "{\"sid\":\"SM123\",\"status\":\"queued\"}",
                ))
            })
            .unwrap();
        assert!(response.is_success());
        assert_eq!(response.provider_message_id().as_deref(), Some("SM123"));
        response.ensure_success().unwrap();

        let failure = ProviderResponse::new(400, "{\"message\":\"bad\"}");
        assert!(!failure.is_success());
        assert_eq!(
            failure.ensure_success().unwrap_err().code(),
            "E_MESSAGING_PROVIDER"
        );

        // A transport error echoing the raw token or the Authorization value
        // must be scrubbed before it surfaces.
        let err = provider
            .send_whatsapp_text("+628123456789", "Hello.", &|_| {
                Err("dial failed for token123 with Basic QUN0ZXN0MTIzOnRva2VuMTIz".to_owned())
            })
            .unwrap_err();
        let text = err.to_string();
        assert_eq!(err.code(), "E_MESSAGING_TRANSPORT");
        assert!(!text.contains("token123"), "leaked: {text}");
        assert!(!text.contains("QUN0ZXN0MTIzOnRva2VuMTIz"), "leaked: {text}");

        // Meta: unsupported SMS must not reach the transport.
        let err = meta()
            .send_sms("+628123456789", "Hello.", &|_| {
                panic!("transport must not be called for unsupported SMS")
            })
            .unwrap_err();
        assert_eq!(err.code(), "E_PROVIDER_UNSUPPORTED");
    }

    #[test]
    fn template_rendering_strictness() {
        let rendered = render_message_template(
            "Hello {name}, your {role} interview is on {date}.",
            &[
                ("date", "  Monday "),
                ("name", "  Dimas  "),
                ("role", "Backend Engineer"),
            ],
        )
        .unwrap();
        assert_eq!(
            rendered,
            "Hello Dimas, your Backend Engineer interview is on Monday."
        );
        assert_eq!(
            template_variables("Hi {name}, re {role} ({name})").unwrap(),
            vec!["name".to_owned(), "role".to_owned()]
        );

        // Missing value for a placeholder.
        assert!(render_message_template("Hi {name}", &[]).is_err());
        assert_eq!(
            render_message_template("Hi {name}", &[])
                .unwrap_err()
                .code(),
            "E_TEMPLATE_VARIABLE"
        );
        // Supplied variable the template does not use (typo guard).
        assert!(
            render_message_template("Hi {name}", &[("name", "Dimas"), ("nme", "typo")]).is_err()
        );
        // Duplicate and empty values.
        assert!(render_message_template("Hi {name}", &[("name", "A"), ("name", "B")]).is_err());
        assert!(render_message_template("Hi {name}", &[("name", "   ")]).is_err());
        // Syntax problems.
        for bad in [
            "Hi {name",
            "Hi name}",
            "Hi {}",
            "Hi {full name}",
            "Hi {{name}}",
        ] {
            assert!(
                render_message_template(bad, &[("name", "Dimas")]).is_err(),
                "should reject: {bad}"
            );
        }
    }

    #[test]
    fn template_wraps_hiring_comms_template() {
        let now = UtcInstant::from_millis(1_760_000_000_000).unwrap();
        let template = MessageTemplate::create(
            "Interview invite",
            crate::hiring_comms::MessageKind::Interview,
            crate::hiring_comms::MessageChannel::Whatsapp,
            None,
            "Hello {name}, please join the interview for {role}.",
            now,
        )
        .unwrap();
        let rendered =
            render_hiring_message_template(&template, &[("name", "Sari"), ("role", "QA Engineer")])
                .unwrap();
        assert_eq!(
            rendered,
            "Hello Sari, please join the interview for QA Engineer."
        );
    }

    #[test]
    fn template_channel_length_rules() {
        // SMS over one segment: warning, not an error.
        let long_sms = "x".repeat(161);
        let rendered = render_message_for_channel(
            "Code: {code}",
            &[("code", &long_sms)],
            MessagingChannel::Sms,
        )
        .unwrap();
        assert_eq!(rendered.segment_count, Some(2));
        assert!(rendered.warning.is_some());

        let short = render_message_for_channel(
            "Code: {code}",
            &[("code", "123456")],
            MessagingChannel::Sms,
        )
        .unwrap();
        assert_eq!(short.segment_count, Some(1));
        assert_eq!(short.warning, None);

        // UCS-2 text segments at 70 chars.
        assert_eq!(sms_segment_count(&"漢".repeat(71)), 2);
        // 'é' is in the GSM-7 basic repertoire, so it segments at 160.
        assert_eq!(sms_segment_count(&"é".repeat(71)), 1);
        assert_eq!(sms_segment_count(""), 0);

        // WhatsApp over the cap is an error; the same text is fine for SMS
        // only up to the SMS hard cap.
        let huge = "y".repeat(MAX_WHATSAPP_TEXT_CHARS + 1);
        assert!(
            render_message_for_channel("{body}", &[("body", &huge)], MessagingChannel::Whatsapp)
                .is_err()
        );
        let too_long_sms = "y".repeat(MAX_SMS_BODY_CHARS + 1);
        assert!(validate_message_body(&too_long_sms, MessagingChannel::Sms).is_err());
        assert!(validate_message_body(&too_long_sms, MessagingChannel::Whatsapp).is_ok());

        let wa = render_message_for_channel(
            "Hi {name}",
            &[("name", "Dimas")],
            MessagingChannel::Whatsapp,
        )
        .unwrap();
        assert_eq!(wa.segment_count, None);
        assert_eq!(wa.warning, None);
    }

    #[test]
    fn sha1_and_hmac_rfc2202_vectors() {
        assert_eq!(
            hex(&sha1_digest(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&sha1_digest(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        // RFC 2202 HMAC-SHA1 cases 1, 2, 3, 6 (oversized key) and 7.
        assert_eq!(
            hex(&hmac_sha1(&[0x0b; 20], b"Hi There")),
            "b617318655057264e28bc0b6fb378c8ef146be00"
        );
        assert_eq!(
            hex(&hmac_sha1(b"Jefe", b"what do ya want for nothing?")),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
        assert_eq!(
            hex(&hmac_sha1(&[0xaa; 20], &[0xdd; 50])),
            "125d7342b9ac11cd91a39af48aa17b4f63f175d3"
        );
        assert_eq!(
            hex(&hmac_sha1(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
        assert_eq!(
            hex(&hmac_sha1(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key and Larger Than One Block-Size Data"
            )),
            "e8e99d0f45237d786d6bbaa7965c7808bbff1a91"
        );
        // Base64 sanity.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert!(constant_time_equal(b"abc", b"abc"));
        assert!(!constant_time_equal(b"abc", b"abd"));
        assert!(!constant_time_equal(b"abc", b"abcd"));
    }

    #[test]
    fn twilio_signature_verification() {
        let token = secret("test_auth_token_123");
        let url = "https://example.com/hooks/twilio/status";
        // Deliberately unsorted: the signature covers sorted params.
        let params = [
            ("To", "+628123456789"),
            ("MessageStatus", "delivered"),
            ("MessageSid", "SM123"),
        ];
        // Expected value computed independently (HMAC-SHA1 of
        // url + "MessageSidSM123MessageStatusdeliveredTo+628123456789").
        assert_eq!(
            twilio_signature(&token, url, &params),
            "Dz2oETGN/vtwxvc6zuHn1jEGn4E="
        );
        assert!(verify_twilio_signature(
            &token,
            url,
            &params,
            "Dz2oETGN/vtwxvc6zuHn1jEGn4E="
        ));
        // Tampered signature, tampered param, wrong URL, wrong token.
        assert!(!verify_twilio_signature(
            &token,
            url,
            &params,
            "Dz2oETGN/vtwxvc6zuHn1jEGn4D="
        ));
        let tampered = [
            ("To", "+628123456789"),
            ("MessageStatus", "failed"),
            ("MessageSid", "SM123"),
        ];
        assert!(!verify_twilio_signature(
            &token,
            url,
            &tampered,
            "Dz2oETGN/vtwxvc6zuHn1jEGn4E="
        ));
        assert!(!verify_twilio_signature(
            &token,
            "https://example.com/other",
            &params,
            "Dz2oETGN/vtwxvc6zuHn1jEGn4E="
        ));
        assert!(!verify_twilio_signature(
            &secret("wrong-token"),
            url,
            &params,
            "Dz2oETGN/vtwxvc6zuHn1jEGn4E="
        ));
    }

    #[test]
    fn status_mapping_twilio_and_meta() {
        let twilio_cases = [
            ("queued", MessageDeliveryStatus::Queued),
            ("sending", MessageDeliveryStatus::Sending),
            ("sent", MessageDeliveryStatus::Sent),
            ("delivered", MessageDeliveryStatus::Delivered),
            ("undelivered", MessageDeliveryStatus::Undelivered),
            ("failed", MessageDeliveryStatus::Failed),
            ("canceled", MessageDeliveryStatus::Canceled),
            (" DELIVERED ", MessageDeliveryStatus::Delivered),
        ];
        for (raw, expected) in twilio_cases {
            assert_eq!(parse_twilio_status(raw).unwrap(), expected, "raw: {raw}");
        }
        assert!(parse_twilio_status("read").is_err());
        assert!(parse_twilio_status("bogus").is_err());
        assert_eq!(
            parse_twilio_status("bogus").unwrap_err().code(),
            "E_MESSAGE_STATUS"
        );

        let meta_cases = [
            ("sent", MessageDeliveryStatus::Sent),
            ("delivered", MessageDeliveryStatus::Delivered),
            ("read", MessageDeliveryStatus::Read),
            ("failed", MessageDeliveryStatus::Failed),
        ];
        for (raw, expected) in meta_cases {
            assert_eq!(parse_meta_status(raw).unwrap(), expected, "raw: {raw}");
        }
        assert!(parse_meta_status("queued").is_err());
        assert!(parse_meta_status("canceled").is_err());
        assert!(parse_meta_status("").is_err());

        assert!(MessageDeliveryStatus::Read.is_terminal());
        assert!(MessageDeliveryStatus::Failed.is_terminal());
        assert!(MessageDeliveryStatus::Failed.is_failed());
        assert!(!MessageDeliveryStatus::Delivered.is_terminal());
        assert_eq!(MessageDeliveryStatus::Canceled.as_str(), "canceled");
    }

    #[test]
    fn status_callback_parsing() {
        let params = [
            ("MessageSid", "SM123"),
            ("MessageStatus", "delivered"),
            ("ErrorCode", "30007"),
        ];
        let parsed = parse_twilio_status_callback(&params).unwrap();
        assert_eq!(parsed.provider_message_id, "SM123");
        assert_eq!(parsed.status, MessageDeliveryStatus::Delivered);
        assert_eq!(parsed.error_code.as_deref(), Some("30007"));
        assert!(parse_twilio_status_callback(&[("MessageStatus", "sent")]).is_err());
        assert!(
            parse_twilio_status_callback(&[("MessageSid", "SM1"), ("MessageStatus", "nope")])
                .is_err()
        );

        let payload = serde_json::json!({
            "entry": [{
                "id": "1234567890",
                "changes": [{
                    "field": "messages",
                    "value": {
                        "messaging_product": "whatsapp",
                        "statuses": [
                            {"id": "wamid.1", "status": "read", "timestamp": "1730000000"},
                            {"id": "wamid.2", "status": "failed", "timestamp": 1730000001,
                             "errors": [{"code": 131047, "title": "re-engagement"}]}
                        ]
                    }
                }]
            }]
        });
        let updates = parse_meta_status_updates(&payload).unwrap();
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].provider_message_id, "wamid.1");
        assert_eq!(updates[0].status, MessageDeliveryStatus::Read);
        assert_eq!(updates[0].timestamp.as_deref(), Some("1730000000"));
        assert_eq!(updates[1].status, MessageDeliveryStatus::Failed);
        assert_eq!(updates[1].error_code.as_deref(), Some("131047"));

        let bad = serde_json::json!({
            "entry": [{"changes": [{"value": {"statuses": [{"id": "wamid.9", "status": "queued"}]}}]}]
        });
        assert!(parse_meta_status_updates(&bad).is_err());
        assert!(parse_meta_status_updates(&serde_json::json!({})).is_err());
    }

    #[test]
    fn opt_keyword_recognition_and_application() {
        assert_eq!(
            parse_inbound_opt_keyword(" STOP "),
            Some(InboundOptKeyword::Stop)
        );
        assert_eq!(
            parse_inbound_opt_keyword("start"),
            Some(InboundOptKeyword::Start)
        );
        assert_eq!(
            parse_inbound_opt_keyword("StArT"),
            Some(InboundOptKeyword::Start)
        );
        assert_eq!(parse_inbound_opt_keyword("stop please"), None);
        assert_eq!(parse_inbound_opt_keyword("please start"), None);
        assert_eq!(parse_inbound_opt_keyword("hello"), None);
        assert!(is_opt_out_keyword("stop"));
        assert!(!is_opt_out_keyword("start"));
        assert!(is_opt_in_keyword(" START"));

        use MessagingConsentStatus as C;
        assert_eq!(apply_inbound_opt_keyword(C::Granted, "stop"), C::OptedOut);
        assert_eq!(apply_inbound_opt_keyword(C::Granted, "STOP"), C::OptedOut);
        assert_eq!(apply_inbound_opt_keyword(C::OptedOut, "start"), C::Granted);
        // START never resurrects withdrawn/expired/pending consent.
        assert_eq!(
            apply_inbound_opt_keyword(C::Withdrawn, "start"),
            C::Withdrawn
        );
        assert_eq!(apply_inbound_opt_keyword(C::Expired, "start"), C::Expired);
        assert_eq!(apply_inbound_opt_keyword(C::Pending, "start"), C::Pending);
        // Withdrawn stays withdrawn even on STOP.
        assert_eq!(
            apply_inbound_opt_keyword(C::Withdrawn, "stop"),
            C::Withdrawn
        );
        assert_eq!(
            apply_inbound_opt_keyword(C::Granted, "see you Monday"),
            C::Granted
        );
    }

    #[test]
    fn consent_gate_blocks_withdrawn_and_opted_out() {
        use MessagingConsentStatus as C;
        for purpose in [
            MessagePurpose::Recruitment,
            MessagePurpose::Employment,
            MessagePurpose::Transactional,
            MessagePurpose::Marketing,
        ] {
            assert!(may_message(C::Granted, purpose, false), "{purpose:?}");
            assert!(!may_message(C::Withdrawn, purpose, false), "{purpose:?}");
            assert!(!may_message(C::Pending, purpose, false), "{purpose:?}");
            assert!(!may_message(C::Expired, purpose, false), "{purpose:?}");
            assert!(!may_message(C::OptedOut, purpose, false), "{purpose:?}");
            assert!(!may_message(C::Granted, purpose, true), "{purpose:?}");
        }
        assert_eq!(
            ensure_may_message(C::Withdrawn, MessagePurpose::Marketing, false)
                .unwrap_err()
                .code(),
            "E_CONSENT_WITHDRAWN"
        );
        assert_eq!(
            ensure_may_message(C::Granted, MessagePurpose::Recruitment, true)
                .unwrap_err()
                .code(),
            "E_MESSAGING_OPTED_OUT"
        );
        assert_eq!(
            ensure_may_message(C::Pending, MessagePurpose::Transactional, false)
                .unwrap_err()
                .code(),
            "E_CONSENT_REQUIRED"
        );
        ensure_may_message(C::Granted, MessagePurpose::Marketing, false).unwrap();

        // Bridges from the existing consent enums.
        assert_eq!(
            MessagingConsentStatus::from(ConsentStatus::Withdrawn),
            C::Withdrawn
        );
        assert_eq!(
            MessagingConsentStatus::from(ConsentState::Granted),
            C::Granted
        );
        assert_eq!(C::parse("OPTED_OUT"), Some(C::OptedOut));
        assert_eq!(C::Granted.as_str(), "granted");
    }

    #[test]
    fn provider_config_validation() {
        let ok = TwilioProviderConfig {
            account_sid: "ACtest123".to_owned(),
            sms_from: "081200000001".to_owned(),
            whatsapp_from: "+628120000002".to_owned(),
            status_callback_url: Some("https://example.com/hook".to_owned()),
        };
        ok.validate().unwrap();
        let provider = TwilioProvider::from_config(&ok, secret("token123")).unwrap();
        assert_eq!(provider.sms_from(), "+6281200000001");
        assert_eq!(
            provider.status_callback_url(),
            Some("https://example.com/hook")
        );

        let bad = TwilioProviderConfig {
            sms_from: "+62215550100".to_owned(),
            ..ok.clone()
        };
        assert!(bad.validate().is_err());
        let bad_callback = TwilioProviderConfig {
            status_callback_url: Some("ftp://example.com/hook".to_owned()),
            ..ok
        };
        assert!(bad_callback.validate().is_err());

        assert!(
            MetaWhatsAppConfig {
                phone_number_id: "1234567890".to_owned()
            }
            .validate()
            .is_ok()
        );
        assert!(MetaWhatsAppConfig::default().validate().is_err());
    }
}

// ---------------------------------------------------------------------------
// Outbox entry (persisted by the store layer; mirrors EmailOutboxEntry)
// ---------------------------------------------------------------------------

impl MessageDeliveryStatus {
    /// Parse a stored status label (inverse of `as_str`).
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "queued" => Self::Queued,
            "sending" => Self::Sending,
            "sent" => Self::Sent,
            "delivered" => Self::Delivered,
            "read" => Self::Read,
            "undelivered" => Self::Undelivered,
            "failed" => Self::Failed,
            "canceled" => Self::Canceled,
            _ => return None,
        })
    }
}

/// One queued WhatsApp/SMS row. Bodies and MSISDNs are PII: erasure flows
/// delete these rows by candidate/employee link, and list views mask the
/// recipient for non-HR seats (enforced in the IPC layer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessagingOutboxEntry {
    pub id: MessagingId,
    pub provider: String,
    pub channel: String,
    pub recipient_msisdn: String,
    pub sender_msisdn: Option<String>,
    pub purpose: String,
    pub template_id: Option<String>,
    pub body: String,
    pub status: MessageDeliveryStatus,
    pub provider_message_id: Option<String>,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub attempts: u32,
    pub candidate_id: Option<CandidateId>,
    pub application_id: Option<ApplicationId>,
    pub employee_id: Option<EmployeeId>,
    pub complaint_id: Option<ComplaintId>,
    pub message_id: Option<MessageId>,
    pub created_by: String,
    pub created_at: UtcInstant,
    pub sent_at: Option<UtcInstant>,
    pub updated_at: UtcInstant,
}

impl MessagingOutboxEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        provider: impl Into<String>,
        channel: impl Into<String>,
        recipient_msisdn: impl Into<String>,
        purpose: impl Into<String>,
        body: impl Into<String>,
        created_by: impl Into<String>,
        now: UtcInstant,
    ) -> Self {
        Self {
            id: MessagingId::new(),
            provider: provider.into(),
            channel: channel.into(),
            recipient_msisdn: recipient_msisdn.into(),
            sender_msisdn: None,
            purpose: purpose.into(),
            template_id: None,
            body: body.into(),
            status: MessageDeliveryStatus::Queued,
            provider_message_id: None,
            error: None,
            error_code: None,
            attempts: 0,
            candidate_id: None,
            application_id: None,
            employee_id: None,
            complaint_id: None,
            message_id: None,
            created_by: created_by.into(),
            created_at: now,
            sent_at: None,
            updated_at: now,
        }
    }
}
