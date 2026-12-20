//! Error type for `apporter`.

use thiserror::Error;

/// Errors produced by `apporter` external VTT conversion, asset extraction, and room ZIP packing.
#[derive(Debug, Error)]
pub enum ApporterError {
    /// Shared `carte` identifier, manifest, or schema error.
    #[error("carte error: {0}")]
    Carte(#[from] carte::CarteError),

    /// Malformed external input (e.g. CCFOLIA JSON/ZIP or room directory).
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// JSON parse or serialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// TOML deserialization error.
    #[error("TOML parse error: {0}")]
    TomlDe(#[from] toml::de::Error),

    /// TOML serialization error.
    #[error("TOML serialization error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    /// Base64 decoding error.
    #[error("base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),

    /// ZIP archive error.
    #[error("zip archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// Filesystem or stream I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
