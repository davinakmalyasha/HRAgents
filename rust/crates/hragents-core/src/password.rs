use argon2::password_hash::phc::PasswordHash;
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use rand_core::Rng;

#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    #[error("password hashing failed")]
    Hash,
    #[error("stored password hash is invalid")]
    InvalidHash,
    #[error("password must be at least 12 characters")]
    TooShort,
    #[error("password must be at most 256 characters")]
    TooLong,
}

/// True when `hash` was produced with weaker Argon2 parameters than the
/// current defaults and should be transparently upgraded on next login.
pub fn needs_rehash(hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    let Ok(params) = argon2::Params::try_from(&parsed) else {
        return false;
    };
    params.m_cost() < argon2::Params::DEFAULT_M_COST
        || params.t_cost() < argon2::Params::DEFAULT_T_COST
        || params.p_cost() < argon2::Params::DEFAULT_P_COST
}

/// Argon2id with the parameters fixed by ADR-0012. Parameters are encoded in
/// the PHC string, so raising them later still verifies old hashes and rehashes
/// on the next successful login.
pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    let chars = password.chars().count();
    if chars < 12 {
        return Err(PasswordError::TooShort);
    }
    // Cap length: Argon2 cost scales with input handling, and an unbounded
    // IPC string must not become a CPU-DoS vector against the login path.
    if chars > 256 {
        return Err(PasswordError::TooLong);
    }
    let mut salt = [0_u8; 16];
    rand::rng().fill_bytes(&mut salt);
    Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| PasswordError::Hash)
}

/// Employee attendance-portal PIN: 4-8 digits, hashed with the same
/// Argon2id scheme as operator passwords (the operator 12-char policy
/// does not apply to numeric employee PINs). Verify with
/// [`verify_password`].
pub fn hash_pin(pin: &str) -> Result<String, PasswordError> {
    let trimmed = pin.trim();
    if !(4..=8).contains(&trimmed.chars().count()) || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err(PasswordError::TooShort);
    }
    let mut salt = [0_u8; 16];
    rand::rng().fill_bytes(&mut salt);
    Argon2::default()
        .hash_password_with_salt(trimmed.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| PasswordError::Hash)
}

pub fn verify_password(hash: &str, password: &str) -> Result<bool, PasswordError> {
    let parsed = PasswordHash::new(hash).map_err(|_| PasswordError::InvalidHash)?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password(&hash, "correct horse battery staple").unwrap());
        assert!(!verify_password(&hash, "wrong password").unwrap());
        assert!(hash.starts_with("$argon2id$"));
    }

    #[test]
    fn pins_hash_and_verify_independently_of_operator_policy() {
        let hash = hash_pin("123456").unwrap();
        assert!(verify_password(&hash, "123456").unwrap());
        assert!(!verify_password(&hash, "654321").unwrap());
        assert!(hash_pin("123").is_err());
        assert!(hash_pin("123456789").is_err());
        assert!(hash_pin("12ab56").is_err());
    }

    #[test]
    fn rejects_short_passwords() {
        assert!(matches!(
            hash_password("short"),
            Err(PasswordError::TooShort)
        ));
    }
}
