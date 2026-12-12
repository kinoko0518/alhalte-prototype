//! Error types for `apporter`.

use thiserror::Error;

/// Unified error type returned by `apporter` operations.
#[derive(Debug, Error)]
pub enum ApporterError {
    /// Core ID or manifest validation error.
    #[error("core error: {0}")]
    Core(#[from] alhalte_core::CoreError),

    /// JSON serialization or deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// TOML deserialization failure.
    #[error("TOML parse error: {0}")]
    TomlParse(#[from] toml::de::Error),

    /// TOML serialization failure.
    #[error("TOML serialize error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    /// ZIP archive reading or writing error.
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// Base64 decoding failure for embedded data URL assets.
    #[error("base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),

    /// Filesystem or stream I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Invalid or malformed input supplied to a converter or packer.
    #[error("invalid input: {0}")]
    InvalidInput(String),
}
