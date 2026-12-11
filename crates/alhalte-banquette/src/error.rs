//! Error types for `alhalte-banquette`.

use alhalte_core::CoreError;
use thiserror::Error;

/// Errors returned by `alhalte-banquette` room operations and GC.
#[derive(Debug, Error)]
pub enum BanquetteError {
    /// Caller lacks required `r-auth` or `c-auth` permission for this operation.
    #[error("forbidden")]
    Forbidden,

    /// Requested manifest, channel, state, or snapshot does not exist.
    #[error("not found: {0}")]
    NotFound(String),

    /// Malformed input, invalid manifest mutation, or nonexistent target manifest on `set`.
    #[error("bad request: {0}")]
    BadRequest(String),

    /// Request or resource would exceed configured size or count limits.
    #[error("limit exceeded: {0}")]
    LimitExceeded(String),

    /// Backup endpoint rate limit (`backup-request-per-hour`) exceeded.
    #[error("rate limited")]
    RateLimited,

    /// Room actor task has shut down or its command channel closed.
    #[error("banquette room actor closed")]
    Closed,

    /// SQLite database error.
    #[error("sqlite error: {0}")]
    Db(#[from] rusqlite::Error),

    /// Filesystem or archive I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Error propagated from `alhalte-core`.
    #[error(transparent)]
    Core(#[from] CoreError),
}
