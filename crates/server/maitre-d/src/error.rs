//! Error types for `maitre-d` (HTTP-agnostic).

use banquette::BanquetteError;
use carte::CarteError;
use cellar::CellarError;
use thiserror::Error;

/// Errors returned by `maitre-d` account, session, and room lifecycle operations.
#[derive(Debug, Error)]
pub enum MaitreDError {
    /// Required `ALHALTE_PEPPER` secret is missing or empty.
    #[error("ALHALTE_PEPPER must be set and non-empty")]
    MissingPepper,

    /// Authentication is missing, invalid, or expired.
    #[error("unauthorized")]
    Unauthorized,

    /// Operation is disallowed by policy, CSRF check, or permissions.
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// Requested user, room, or resource was not found.
    #[error("not found: {0}")]
    NotFound(String),

    /// Username already exists.
    #[error("conflict: {0}")]
    Conflict(String),

    /// Malformed request parameters, TOML payload, or validation error.
    #[error("bad request: {0}")]
    BadRequest(String),

    /// Payload or upload exceeds size limits.
    #[error("payload too large: {0}")]
    PayloadTooLarge(String),

    /// Room capacity (`banquette-capacity`) or storage quota exceeded.
    #[error("insufficient storage: {0}")]
    InsufficientStorage(String),

    /// Active room limit (`banquette-limit`) reached.
    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),

    /// Too many requests.
    #[error("rate limited")]
    RateLimited,

    /// Password hashing or verification failure.
    #[error("password hash error: {0}")]
    PasswordHash(String),

    /// SQLite database error.
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    /// Filesystem I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Error propagated from `carte`.
    #[error(transparent)]
    Core(#[from] CarteError),

    /// Error propagated from `cellar`.
    #[error(transparent)]
    Cellar(#[from] CellarError),

    /// Error propagated from `banquette`.
    #[error(transparent)]
    Banquette(#[from] BanquetteError),

    /// Unexpected internal error.
    #[error("internal error: {0}")]
    Internal(String),
}

impl MaitreDError {
    /// Converts a [`BanquetteError`] into [`MaitreDError`], optionally treating limit errors on
    /// manifest operations as `BadRequest` per `ARCHITECTURE.md`.
    #[must_use]
    pub fn from_banquette(err: BanquetteError, is_manifest_op: bool) -> Self {
        match err {
            BanquetteError::LimitExceeded(msg) if is_manifest_op => Self::BadRequest(msg),
            BanquetteError::LimitExceeded(msg) if msg.contains("size") => {
                Self::PayloadTooLarge(msg)
            }
            BanquetteError::LimitExceeded(msg) => Self::InsufficientStorage(msg),
            other => Self::Banquette(other),
        }
    }

    /// Converts a [`CellarError`] into [`MaitreDError`], distinguishing oversized single uploads
    /// from cumulative storage/inode quota exhaustion.
    #[must_use]
    pub fn from_cellar_store(err: CellarError, payload_len: usize, limit_bytes: u64) -> Self {
        match err {
            CellarError::QuotaExceeded { reason } => {
                if (payload_len as u64) > limit_bytes
                    || reason.contains("exceeds maximum representable")
                {
                    Self::PayloadTooLarge(reason)
                } else {
                    Self::InsufficientStorage(reason)
                }
            }
            other => Self::Cellar(other),
        }
    }
}
