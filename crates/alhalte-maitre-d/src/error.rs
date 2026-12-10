//! Error types and HTTP status mapping for `alhalte-maitre-d`.

use alhalte_banquette::BanquetteError;
use alhalte_cellar::CellarError;
use alhalte_core::CoreError;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use thiserror::Error;

/// Errors returned by `alhalte-maitre-d` account, session, room management, and HTTP operations.
#[derive(Debug, Error)]
pub enum MaitreDError {
    /// Required `ALHALTE_PEPPER` secret is missing or empty.
    #[error("ALHALTE_PEPPER must be set and non-empty")]
    MissingPepper,

    /// Authentication is missing, invalid, or expired (`401 Unauthorized`).
    #[error("unauthorized")]
    Unauthorized,

    /// Operation is disallowed by policy, CSRF check, or permissions (`403 Forbidden`).
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// Requested user, room, or resource was not found (`404 Not Found`).
    #[error("not found: {0}")]
    NotFound(String),

    /// Username already exists (`409 Conflict`).
    #[error("conflict: {0}")]
    Conflict(String),

    /// Malformed request parameters, TOML payload, or validation error (`400 Bad Request`).
    #[error("bad request: {0}")]
    BadRequest(String),

    /// Payload or upload exceeds size limits (`413 Payload Too Large`).
    #[error("payload too large: {0}")]
    PayloadTooLarge(String),

    /// Room capacity (`banquette-capacity`) or storage quota exceeded (`507 Insufficient Storage`).
    #[error("insufficient storage: {0}")]
    InsufficientStorage(String),

    /// Active room limit (`banquette-limit`) reached (`503 Service Unavailable`).
    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),

    /// Too many requests (`429 Too Many Requests`).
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

    /// Error propagated from `alhalte-core`.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// Error propagated from `alhalte-cellar`.
    #[error(transparent)]
    Cellar(#[from] CellarError),

    /// Error propagated from `alhalte-banquette`.
    #[error(transparent)]
    Banquette(#[from] BanquetteError),

    /// Unexpected internal error.
    #[error("internal error: {0}")]
    Internal(String),
}

impl MaitreDError {
    /// Converts a [`BanquetteError`] into [`MaitreDError`], optionally treating limit errors on
    /// manifest operations as `400 Bad Request` per `ARCHITECTURE.md`.
    pub(crate) fn from_banquette(err: BanquetteError, is_manifest_op: bool) -> Self {
        match err {
            BanquetteError::Forbidden => Self::Forbidden("insufficient room permissions".into()),
            BanquetteError::NotFound(msg) => Self::NotFound(msg),
            BanquetteError::BadRequest(msg) => Self::BadRequest(msg),
            BanquetteError::LimitExceeded(msg) => {
                if is_manifest_op {
                    Self::BadRequest(msg)
                } else if msg.contains("size") {
                    Self::PayloadTooLarge(msg)
                } else {
                    Self::InsufficientStorage(msg)
                }
            }
            BanquetteError::RateLimited => Self::RateLimited,
            BanquetteError::Closed => {
                Self::ServiceUnavailable("banquette room actor closed".into())
            }
            BanquetteError::Core(e) => Self::BadRequest(e.to_string()),
            other @ (BanquetteError::Db(_) | BanquetteError::Io(_)) => Self::Banquette(other),
        }
    }

    /// Converts a [`CellarError`] into [`MaitreDError`], distinguishing oversized single uploads
    /// (`413`) from cumulative storage/inode quota exhaustion (`507`).
    pub(crate) fn from_cellar_store(
        err: CellarError,
        payload_len: usize,
        limit_bytes: u64,
    ) -> Self {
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
            CellarError::InvalidMeta(msg) => Self::BadRequest(msg),
            other => Self::Cellar(other),
        }
    }

    /// Converts a non-store [`CellarError`] into [`MaitreDError`].
    pub(crate) fn from_cellar(err: CellarError) -> Self {
        match err {
            CellarError::InvalidMeta(msg) => Self::BadRequest(msg),
            other => Self::Cellar(other),
        }
    }

    /// Maps this error to an HTTP [`StatusCode`].
    #[must_use]
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::BadRequest(_) | Self::Core(_) => StatusCode::BAD_REQUEST,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::InsufficientStorage(_) => StatusCode::INSUFFICIENT_STORAGE,
            Self::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::Cellar(CellarError::NotFound) => StatusCode::NOT_FOUND,
            Self::Cellar(CellarError::QuotaExceeded { .. }) => StatusCode::INSUFFICIENT_STORAGE,
            Self::Cellar(CellarError::InvalidMeta(_)) => StatusCode::BAD_REQUEST,
            Self::Cellar(CellarError::Core(_)) => StatusCode::BAD_REQUEST,
            Self::Banquette(BanquetteError::Forbidden) => StatusCode::FORBIDDEN,
            Self::Banquette(BanquetteError::NotFound(_)) => StatusCode::NOT_FOUND,
            Self::Banquette(BanquetteError::BadRequest(_)) => StatusCode::BAD_REQUEST,
            Self::Banquette(BanquetteError::LimitExceeded(_)) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Banquette(BanquetteError::RateLimited) => StatusCode::TOO_MANY_REQUESTS,
            Self::Banquette(BanquetteError::Closed) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Banquette(BanquetteError::Core(_)) => StatusCode::BAD_REQUEST,
            Self::MissingPepper
            | Self::PasswordHash(_)
            | Self::Db(_)
            | Self::Io(_)
            | Self::Cellar(_)
            | Self::Banquette(_)
            | Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for MaitreDError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        (status, self.to_string()).into_response()
    }
}
