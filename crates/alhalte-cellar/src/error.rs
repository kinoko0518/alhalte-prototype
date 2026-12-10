//! Error types for `alhalte-cellar`.

use alhalte_core::CoreError;
use thiserror::Error;

/// Errors returned by `alhalte-cellar` storage and garbage-collection operations.
#[derive(Debug, Error)]
pub enum CellarError {
    /// Filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// SQLite database error.
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    /// Requested tin has no active ownership binding in the database.
    #[error("tin not found")]
    NotFound,

    /// Account storage byte or inode quota would be exceeded.
    #[error("quota exceeded: {reason}")]
    QuotaExceeded {
        /// Explanation of which quota was exceeded and current/limit values.
        reason: String,
    },

    /// Ownership metadata exceeds size limit or is not a valid TOML table.
    #[error("invalid metadata: {0}")]
    InvalidMeta(String),

    /// Core identifier or CSPRNG failure.
    #[error("core error: {0}")]
    Core(#[from] CoreError),
}
