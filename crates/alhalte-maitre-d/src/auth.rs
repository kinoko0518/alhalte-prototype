//! Authentication, password hashing (Argon2id + pepper), session cookies, and CSRF checks.

use alhalte_core::{CoreError, SessionId};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::http::{HeaderMap, Method};

use crate::error::MaitreDError;

/// Session cookie name used by `maitre-d`.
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

/// Hashes `password` with Argon2id (`Version::V0x13`), a 16-byte CSPRNG salt, and `pepper`.
///
/// Returns the PHC-formatted hash string encoded as UTF-8 bytes for storage in `accounts.pwdhash`.
pub(crate) fn hash_password(password: &str, pepper: &[u8]) -> Result<Vec<u8>, MaitreDError> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).map_err(|e| CoreError::Rng(e.to_string()))?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    let argon2 = Argon2::new_with_secret(
        pepper,
        Algorithm::Argon2id,
        Version::V0x13,
        Params::default(),
    )
    .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    let phc = argon2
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

    let argon2 = Argon2::new_with_secret(
        pepper,
        Algorithm::Argon2id,
        Version::V0x13,
        Params::default(),
    )
    .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    match argon2.verify_password(password.as_bytes(), &parsed) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::Password) => Ok(false),
        Err(e) => Err(MaitreDError::PasswordHash(e.to_string())),
    }
}

/// Extracts a `SessionId` from `Cookie: alhalte_session=<32hex>` or
/// `Authorization: Bearer <32hex>` headers.
#[must_use]
pub(crate) fn extract_session_id(headers: &HeaderMap) -> Option<SessionId> {
    parse_cookie_session(headers).or_else(|| parse_bearer_session(headers))
}

fn parse_cookie_session(headers: &HeaderMap) -> Option<SessionId> {
    for value in headers.get_all(http::header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let Some((name, val)) = pair.trim().split_once('=') else {
                continue;
            };
            if name.trim() == SESSION_COOKIE_NAME
                && let Ok(sid) = val.trim().parse::<SessionId>()
            {
                return Some(sid);
            }
        }
    }
    None
}

fn parse_bearer_session(headers: &HeaderMap) -> Option<SessionId> {
    let auth = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = auth.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    token.trim().parse::<SessionId>().ok()
}

/// Formats the `Set-Cookie` header value for a newly issued session.
#[must_use]
pub(crate) fn build_session_cookie(session_id: SessionId, secure: bool) -> String {
    if secure {
        format!(
            "{SESSION_COOKIE_NAME}={}; HttpOnly; SameSite=Lax; Path=/; Secure",
            session_id.to_hex()
        )
    } else {
        format!(
            "{SESSION_COOKIE_NAME}={}; HttpOnly; SameSite=Lax; Path=/",
            session_id.to_hex()
        )
    }
}

/// Formats the `Set-Cookie` header value to clear the session cookie on logout.
#[must_use]
pub(crate) fn build_clear_session_cookie(secure: bool) -> String {
    if secure {
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure")
    } else {
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
    }
}

/// Verifies CSRF protections on state-mutating `POST` / `PUT` / `DELETE` requests.
///
/// Requires either a `Content-Type` starting with `application/toml`, `application/octet-stream`,
/// or `application/zip`, or the `X-Alhalte-CSRF: 1` header.
#[must_use]
pub(crate) fn check_csrf(method: &Method, headers: &HeaderMap) -> bool {
    if !matches!(*method, Method::POST | Method::PUT | Method::DELETE) {
        return true;
    }

    if let Some(csrf_val) = headers.get("x-alhalte-csrf")
        && csrf_val.to_str().is_ok_and(|s| s.trim() == "1")
    {
        return true;
    }

    if let Some(ct_val) = headers.get(http::header::CONTENT_TYPE)
        && let Ok(ct_str) = ct_val.to_str()
    {
        let normalized = ct_str.trim().to_ascii_lowercase();
        if normalized.starts_with("application/toml")
            || normalized.starts_with("application/octet-stream")
            || normalized.starts_with("application/zip")
        {
            return true;
        }
    }

    false
}
