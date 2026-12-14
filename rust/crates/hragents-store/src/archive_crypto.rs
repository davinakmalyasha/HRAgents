//! Passphrase-protected employee archives. The archive key is independent of
//! the database key so key rotation cannot strand a retained employee record.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::StoreError;

const MAGIC: &[u8; 4] = b"HRA1";
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
    salt: String,
    nonce: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex<const N: usize>(value: &str) -> Result<[u8; N], StoreError> {
    if value.len() != N * 2 || !value.is_ascii() || value.chars().any(|ch| !ch.is_ascii_hexdigit())
    {
        return Err(StoreError::Key(
            "archive header contains invalid hex".into(),
        ));
    }
    let mut out = [0_u8; N];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .map_err(|_| StoreError::Key("archive header contains invalid hex".into()))?;
    }
    Ok(out)
}

fn derive(passphrase: &str, header: &Header) -> Result<Zeroizing<[u8; KEY_LEN]>, StoreError> {
    if !(1024..=1_048_576).contains(&header.m_cost)
        || !(1..=16).contains(&header.t_cost)
        || !(1..=16).contains(&header.p_cost)
    {
        return Err(StoreError::Key(
            "archive KDF parameters are outside safe bounds".into(),
        ));
    }
    let params = Params::new(header.m_cost, header.t_cost, header.p_cost, Some(KEY_LEN))
        .map_err(|error| StoreError::Key(format!("invalid archive KDF parameters: {error}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let salt = unhex::<SALT_LEN>(&header.salt)?;
    let mut key = Zeroizing::new([0_u8; KEY_LEN]);
    argon2
        .hash_password_into(passphrase.as_bytes(), &salt, key.as_mut())
        .map_err(|_| StoreError::Key("archive key derivation failed".into()))?;
    Ok(key)
}

pub fn seal(passphrase: &str, plaintext: &[u8]) -> Result<Vec<u8>, StoreError> {
    if passphrase.chars().count() < 12 {
        return Err(StoreError::Key(
            "archive passphrase must be at least 12 characters".into(),
        ));
    }
    let mut salt = [0_u8; SALT_LEN];
    let mut nonce = [0_u8; NONCE_LEN];
    getrandom::fill(&mut salt)
        .map_err(|error| StoreError::Key(format!("archive salt: {error}")))?;
    getrandom::fill(&mut nonce)
        .map_err(|error| StoreError::Key(format!("archive nonce: {error}")))?;
    let header = Header {
        version: 1,
        m_cost: 64 * 1024,
        t_cost: 3,
        p_cost: 1,
        salt: hex(&salt),
        nonce: hex(&nonce),
    };
    let key = derive(passphrase, &header)?;
    let cipher =
        ChaCha20Poly1305::new(&Key::try_from(key.as_ref()).expect("derived key is 32 bytes"));
    let ciphertext = cipher
        .encrypt(
            &Nonce::try_from(nonce.as_ref()).expect("nonce is 12 bytes"),
            plaintext,
        )
        .map_err(|_| StoreError::Key("archive encryption failed".into()))?;
    let header_bytes = serde_json::to_vec(&header)
        .map_err(|error| StoreError::Key(format!("archive header: {error}")))?;
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + header_bytes.len() + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&header_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub fn open(passphrase: &str, stored: &[u8]) -> Result<Vec<u8>, StoreError> {
    if stored.len() < MAGIC.len() + 4 {
        return Err(StoreError::Key("archive is truncated".into()));
    }
    if &stored[..MAGIC.len()] != MAGIC {
        return Err(StoreError::Key("not an HRAgents employee archive".into()));
    }
    let header_len = u32::from_le_bytes(stored[4..8].try_into().unwrap()) as usize;
    if header_len == 0 || header_len > 16_384 || stored.len() < 8 + header_len + 16 {
        return Err(StoreError::Key("archive header length is invalid".into()));
    }
    let header: Header = serde_json::from_slice(&stored[8..8 + header_len])
        .map_err(|_| StoreError::Key("archive header is invalid".into()))?;
    if header.version != 1 {
        return Err(StoreError::Key("unsupported archive version".into()));
    }
    let key = derive(passphrase, &header)?;
    let nonce = unhex::<NONCE_LEN>(&header.nonce)?;
    let cipher =
        ChaCha20Poly1305::new(&Key::try_from(key.as_ref()).expect("derived key is 32 bytes"));
    cipher
        .decrypt(
            &Nonce::try_from(nonce.as_ref()).expect("nonce is 12 bytes"),
            &stored[8 + header_len..],
        )
        .map_err(|_| {
            StoreError::Key("archive decryption failed: wrong passphrase or tampered file".into())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "correct horse battery staple";

    #[test]
    fn archive_round_trip_and_tamper_rejection() {
        let sealed = seal(PASSPHRASE, b"employee evidence").unwrap();
        assert!(sealed.starts_with(MAGIC));
        assert_eq!(open(PASSPHRASE, &sealed).unwrap(), b"employee evidence");
        assert!(open("wrong passphrase", &sealed).is_err());
        let mut tampered = sealed;
        *tampered.last_mut().unwrap() ^= 1;
        assert!(open(PASSPHRASE, &tampered).is_err());
    }

    #[test]
    fn archive_rejects_short_passphrase() {
        assert!(seal("short", b"evidence").is_err());
    }
}
