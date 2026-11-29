use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::path::{Path, PathBuf};

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditAnchor {
    pub seq: i64,
    pub head_hash: String,
    pub mac: String,
    pub updated_at_millis: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAnchorState {
    Ok,
    Missing,
    InvalidMac,
    Truncated,
    Diverged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditAnchorStatus {
    pub state: AuditAnchorState,
    pub anchor_seq: Option<i64>,
    pub live_seq: i64,
    pub detail: String,
}

pub fn anchor_path(data_dir: &Path) -> PathBuf {
    data_dir.join("audit.anchor.json")
}

/// Write the current chain head to a protected sidecar. The MAC is keyed by the
/// database key, so an attacker who can edit the database but not read the key
/// cannot move the anchor forward.
pub fn write(
    data_dir: &Path,
    key: &str,
    seq: i64,
    head_hash: &str,
    now_millis: i64,
) -> Result<(), String> {
    let mac = sign(key, seq, head_hash);
    let anchor = AuditAnchor {
        seq,
        head_hash: head_hash.to_owned(),
        mac,
        updated_at_millis: now_millis,
    };
    let path = anchor_path(data_dir);
    let temporary = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(&anchor).map_err(|error| error.to_string())?;
    std::fs::write(&temporary, bytes).map_err(|error| error.to_string())?;
    let _ = crate::security::protect_path(&temporary);
    std::fs::rename(&temporary, &path).map_err(|error| error.to_string())?;
    let _ = crate::security::protect_path(&path);
    Ok(())
}

pub fn read(data_dir: &Path) -> Option<AuditAnchor> {
    let bytes = std::fs::read(anchor_path(data_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn verify(
    data_dir: &Path,
    key: &str,
    live_seq: i64,
    live_head: Option<&str>,
    hash_at: impl Fn(i64) -> Option<String>,
) -> AuditAnchorStatus {
    let Some(anchor) = read(data_dir) else {
        return AuditAnchorStatus {
            state: AuditAnchorState::Missing,
            anchor_seq: None,
            live_seq,
            detail: "no audit anchor exists yet".into(),
        };
    };
    if anchor.mac != sign(key, anchor.seq, &anchor.head_hash) {
        return AuditAnchorStatus {
            state: AuditAnchorState::InvalidMac,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "the audit anchor MAC does not match; the anchor was edited or belongs to \
                     another key generation"
                .into(),
        };
    }
    if anchor.seq > live_seq {
        return AuditAnchorStatus {
            state: AuditAnchorState::Truncated,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: format!(
                "the anchor records {} entries but the database has only {live_seq}; the audit \\
                 tail was truncated",
                anchor.seq
            ),
        };
    }
    let Some(hash) = hash_at(anchor.seq) else {
        return AuditAnchorStatus {
            state: AuditAnchorState::Diverged,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "the anchored audit entry is missing".into(),
        };
    };
    if hash != anchor.head_hash {
        return AuditAnchorStatus {
            state: AuditAnchorState::Diverged,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "the anchored audit hash does not match the database".into(),
        };
    }
    if live_head != Some(anchor.head_hash.as_str()) {
        return AuditAnchorStatus {
            state: AuditAnchorState::Ok,
            anchor_seq: Some(anchor.seq),
            live_seq,
            detail: "anchored prefix verified; later entries are not yet anchored".into(),
        };
    }
    AuditAnchorStatus {
        state: AuditAnchorState::Ok,
        anchor_seq: Some(anchor.seq),
        live_seq,
        detail: "audit head matches the anchor".into(),
    }
}

fn sign(key: &str, seq: i64, head_hash: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts any key");
    mac.update(b"hragents-audit-anchor-v1");
    mac.update(&seq.to_be_bytes());
    mac.update(head_hash.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
