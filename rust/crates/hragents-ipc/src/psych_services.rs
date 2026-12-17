//! Certified psych-test provider configuration (HR cutoffs + sealed HMAC
//! secret) and the signed result webhook application. Provider results
//! are evidence only: the import derives pass/fail from HR cutoffs in
//! code, and the existing final-review / HR-override gates still decide.

use super::{AppError, AppResult, AppService};
use hragents_core::error::DomainError;
use hragents_core::hiring::Assessment;
use hragents_core::time::UtcInstant;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PSYCH_PROVIDER_CONFIG_KEY: &str = "psych_provider.config";
const PSYCH_PROVIDER_SECRET_FILE: &str = "psych_provider.key";
const PSYCH_SECRET_MEMORY_KEY: &str = "psych_provider_secret";
const MAX_CUTOFF_SCALES: usize = 24;

fn validation(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::validation(code, message))
}

fn valid_provider_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_scale_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 40
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PsychProviderConfig {
    pub provider_id: String,
    pub min_aptitude_bp: Option<i64>,
    pub required_scale_minimums: BTreeMap<String, f64>,
}

impl PsychProviderConfig {
    pub fn validate(&self) -> AppResult<()> {
        if !self.provider_id.trim().is_empty() && !valid_provider_id(self.provider_id.trim()) {
            return Err(validation(
                "E_PSYCH_PROVIDER_ID",
                "provider id must be 1-64 chars of letters, digits, dot, underscore, or dash",
            ));
        }
        if let Some(minimum) = self.min_aptitude_bp
            && !(0..=10_000).contains(&minimum)
        {
            return Err(validation(
                "E_PSYCH_PROVIDER_CUTOFF",
                "minimum aptitude must be within 0..=10000 bp",
            ));
        }
        if self.required_scale_minimums.len() > MAX_CUTOFF_SCALES {
            return Err(validation(
                "E_PSYCH_PROVIDER_CUTOFF",
                "at most 24 scale minimums may be configured",
            ));
        }
        for (key, value) in &self.required_scale_minimums {
            if !valid_scale_key(key) {
                return Err(validation(
                    "E_PSYCH_PROVIDER_SCALES",
                    format!("scale cutoff key '{key}' is not allowed"),
                ));
            }
            if !value.is_finite() || !(0.0..=100.0).contains(value) {
                return Err(validation(
                    "E_PSYCH_PROVIDER_CUTOFF",
                    format!("scale cutoff '{key}' must be within 0..=100"),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PsychProviderConfigView {
    pub config: PsychProviderConfig,
    pub secret_configured: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PsychProviderConfigInput {
    pub provider_id: String,
    #[serde(default)]
    pub min_aptitude_bp: Option<i64>,
    #[serde(default)]
    pub required_scale_minimums: BTreeMap<String, f64>,
    /// New HMAC secret; empty/None keeps the sealed one.
    #[serde(default)]
    pub provider_secret: Option<String>,
    #[serde(default)]
    pub clear_secret: bool,
}

impl std::fmt::Debug for PsychProviderConfigInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PsychProviderConfigInput")
            .field("provider_id", &self.provider_id)
            .field("min_aptitude_bp", &self.min_aptitude_bp)
            .field("required_scale_minimums", &self.required_scale_minimums)
            .field(
                "provider_secret",
                &self.provider_secret.as_ref().map(|_| "<redacted>"),
            )
            .field("clear_secret", &self.clear_secret)
            .finish()
    }
}

impl AppService {
    fn psych_provider_config_inner(&self) -> AppResult<PsychProviderConfig> {
        let config = self
            .store()
            .setting(PSYCH_PROVIDER_CONFIG_KEY)?
            .and_then(|value| serde_json::from_value::<PsychProviderConfig>(value).ok())
            .unwrap_or_default();
        Ok(config)
    }

    fn psych_provider_secret_inner(&self) -> Option<String> {
        if let Some(memory) = self.messaging_keys_memory.get(PSYCH_SECRET_MEMORY_KEY)
            && !memory.trim().is_empty()
        {
            return Some(memory.clone());
        }
        let dir = self.data_dir.as_ref()?;
        let bytes =
            hragents_store::keyfile::open_sealed_file(&dir.join(PSYCH_PROVIDER_SECRET_FILE))
                .ok()
                .flatten()?;
        String::from_utf8(bytes)
            .ok()
            .filter(|secret| !secret.trim().is_empty())
    }

    fn persist_psych_secret(&mut self, secret: &str) -> AppResult<()> {
        let trimmed = secret.trim();
        if trimmed.is_empty() || trimmed.len() > 1024 {
            return Err(validation(
                "E_PSYCH_PROVIDER_SECRET",
                "the provider secret must be 1-1024 bytes",
            ));
        }
        if let Some(dir) = self.data_dir.clone() {
            hragents_store::keyfile::seal_file(
                &dir.join(PSYCH_PROVIDER_SECRET_FILE),
                trimmed.as_bytes(),
            )
            .map_err(|error| {
                validation(
                    "E_PSYCH_PROVIDER_SECRET",
                    format!("could not seal the provider secret: {error}"),
                )
            })?;
        }
        self.messaging_keys_memory
            .insert(PSYCH_SECRET_MEMORY_KEY.to_owned(), trimmed.to_owned());
        Ok(())
    }

    fn clear_psych_secret(&mut self) -> AppResult<()> {
        self.messaging_keys_memory.remove(PSYCH_SECRET_MEMORY_KEY);
        if let Some(dir) = self.data_dir.clone() {
            match std::fs::remove_file(dir.join(PSYCH_PROVIDER_SECRET_FILE)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(validation(
                        "E_PSYCH_PROVIDER_SECRET",
                        format!("could not remove the sealed provider secret: {error}"),
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn psych_provider_config(&self) -> AppResult<PsychProviderConfigView> {
        self.require_session_pub()?;
        let config = self.psych_provider_config_inner()?;
        Ok(PsychProviderConfigView {
            config,
            secret_configured: self.psych_provider_secret_inner().is_some(),
        })
    }

    /// Save provider cutoffs + sealed HMAC secret (HR seat + fresh
    /// re-auth). Validation and secret preconditions run before any write
    /// so a failed save cannot strand the config.
    pub fn save_psych_provider_config(
        &mut self,
        input: PsychProviderConfigInput,
    ) -> AppResult<PsychProviderConfigView> {
        let now = UtcInstant::now();
        self.require_hr_reauth_pub()?;
        self.require_active()?;
        let config = PsychProviderConfig {
            provider_id: input.provider_id.trim().to_owned(),
            min_aptitude_bp: input.min_aptitude_bp,
            required_scale_minimums: input.required_scale_minimums,
        };
        config.validate()?;
        let new_secret = input
            .provider_secret
            .as_deref()
            .map(str::trim)
            .filter(|secret| !secret.is_empty());
        if new_secret.is_some_and(|secret| secret.len() > 1024) {
            return Err(validation(
                "E_PSYCH_PROVIDER_SECRET",
                "the provider secret must be 1-1024 bytes",
            ));
        }
        let secret_will_exist = new_secret.is_some()
            || (!input.clear_secret && self.psych_provider_secret_inner().is_some());
        if !config.provider_id.is_empty() && !secret_will_exist {
            return Err(validation(
                "E_PSYCH_PROVIDER_SECRET",
                "atur secret HMAC provider sebelum menyimpan konfigurasi",
            ));
        }
        let value =
            serde_json::to_value(&config).map_err(|error| AppError::Export(error.to_string()))?;
        let actor = self.actor()?;
        let secret_changed = input.clear_secret || new_secret.is_some();
        self.store_mut().transact(|tx| {
            tx.set_setting(PSYCH_PROVIDER_CONFIG_KEY, &value, now)?;
            tx.append_audit(
                &actor,
                "psych_provider.config_saved",
                "psych_provider_config",
                &config.provider_id,
                serde_json::json!({
                    "provider_id": config.provider_id,
                    "min_aptitude_bp": config.min_aptitude_bp,
                    "scale_cutoffs": config.required_scale_minimums.len(),
                    "secret_changed": secret_changed,
                }),
                now,
            )?;
            Ok(())
        })?;
        if input.clear_secret {
            self.clear_psych_secret()?;
        }
        if let Some(secret) = new_secret {
            self.persist_psych_secret(secret)?;
        }
        Ok(PsychProviderConfigView {
            config: self.psych_provider_config_inner()?,
            secret_configured: self.psych_provider_secret_inner().is_some(),
        })
    }

    /// Apply a provider result webhook: signature verified against the
    /// sealed secret over the canonical payload (cutoffs excluded); the
    /// HR cutoffs and provider id come from configuration, never from the
    /// body. No HR session write-role is needed beyond the unlocked
    /// service — the HMAC secret is the authentication, mirroring the
    /// attendance portal punch path.
    pub fn apply_psych_provider_webhook(
        &mut self,
        payload_json: &str,
        signature_hex: &str,
    ) -> AppResult<Assessment> {
        let config = self.psych_provider_config_inner()?;
        if config.provider_id.trim().is_empty() {
            return Err(validation(
                "E_PSYCH_PROVIDER_ID",
                "no psych-test provider is configured",
            ));
        }
        let secret = self.psych_provider_secret_inner().ok_or_else(|| {
            validation(
                "E_PSYCH_PROVIDER_SECRET",
                "the provider secret is not configured",
            )
        })?;
        let mut input: crate::PsychProviderResultInput = serde_json::from_str(payload_json)
            .map_err(|error| {
                validation(
                    "E_PSYCH_PROVIDER_ID",
                    format!("provider payload is invalid: {error}"),
                )
            })?;
        if input.provider_id.trim() != config.provider_id.trim() {
            return Err(validation(
                "E_PSYCH_PROVIDER_ID",
                "provider payload names a different provider than configured",
            ));
        }
        input.provider_id = config.provider_id.clone();
        input.min_aptitude_bp = config.min_aptitude_bp;
        input.required_scale_minimums = config.required_scale_minimums.clone();
        let now = UtcInstant::now();
        self.import_psych_provider_result(input, signature_hex, &secret, now)
    }
}
