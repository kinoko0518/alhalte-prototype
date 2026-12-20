//! Error types for `orfevre`.

use thiserror::Error;

/// Unified error type returned by `orfevre` operations.
#[derive(Debug, Error)]
pub enum OrfevreError {
    /// Shared `carte` ID, permission, manifest, or schema error.
    #[error("carte error: {0}")]
    Carte(#[from] carte::CarteError),

    /// External VTT `apporter` conversion error.
    #[error("apporter error: {0}")]
    Apporter(#[from] apporter::ApporterError),

    /// TOML deserialization failure.
    #[error("TOML parse error: {0}")]
    TomlParse(#[from] toml::de::Error),

    /// TOML serialization failure.
    #[error("TOML serialize error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Structural or semantic TOML validation error.
    #[error("invalid TOML structure: {0}")]
    InvalidToml(String),

    /// Channel message payload or metadata validation error.
    #[error("invalid channel message: {0}")]
    InvalidMessage(String),

    /// Invalid input supplied to converter or exporter.
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// ZIP archive reading or writing error.
    #[cfg(feature = "emporter")]
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// I/O error when reading or writing archive entries.
    #[cfg(feature = "emporter")]
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
