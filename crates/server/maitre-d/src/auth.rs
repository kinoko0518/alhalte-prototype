//! Password hashing (Argon2id + pepper) and username validation for `maitre-d`.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use carte::CarteError;

use crate::error::MaitreDError;

/// Session cookie name used by Alhalte Restaurant servers.
pub const SESSION_COOKIE_NAME: &str = "alhalte_session";

/// Reads the `ALHALTE_PEPPER` environment variable and rejects missing or empty values.
pub fn pepper_from_env() -> Result<Vec<u8>, MaitreDError> {
    let raw = std::env::var_os("ALHALTE_PEPPER").ok_or(MaitreDError::MissingPepper)?;
    let bytes = raw.into_encoded_bytes();
    if bytes.is_empty() {
        return Err(MaitreDError::MissingPepper);
    }
    Ok(bytes)
}

/// Validates that `username` strictly matches `[a-z0-9_]{3,32}`.
#[must_use]
pub fn validate_username(username: &str) -> bool {
    let bytes = username.as_bytes();
    if bytes.len() < 3 || bytes.len() > 32 {
        return false;
    }
    bytes
        .iter()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

fn argon2_instance(pepper: &[u8]) -> Result<Argon2<'_>, MaitreDError> {
    Argon2::new_with_secret(
        pepper,
        Algorithm::Argon2id,
        Version::V0x13,
        Params::default(),
    )
    .map_err(|e| MaitreDError::PasswordHash(e.to_string()))
}

/// Hashes `password` with Argon2id (`Version::V0x13`), a 16-byte CSPRNG salt, and `pepper`.
pub(crate) fn hash_password(password: &str, pepper: &[u8]) -> Result<Vec<u8>, MaitreDError> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).map_err(|e| CarteError::Rng(e.to_string()))?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    let phc = argon2_instance(pepper)?
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;
    Ok(phc.to_string().into_bytes())
}

/// Verifies `password` against a stored PHC-formatted Argon2id hash using `pepper`.
pub(crate) fn verify_password(
    password: &str,
    pwdhash: &[u8],
    pepper: &[u8],
) -> Result<bool, MaitreDError> {
    let phc_str = std::str::from_utf8(pwdhash)
        .map_err(|e| MaitreDError::PasswordHash(format!("invalid UTF-8 pwdhash: {e}")))?;
    let parsed =
        PasswordHash::new(phc_str).map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    match argon2_instance(pepper)?.verify_password(password.as_bytes(), &parsed) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::Password) => Ok(false),
        Err(e) => Err(MaitreDError::PasswordHash(e.to_string())),
    }
}
