//! Unified error type for `carte`.

use thiserror::Error;

/// Errors produced by `carte` parsing, validation, ID generation, schema operations, or `apporter`.
#[derive(Debug, Error)]
pub enum CarteError {
    /// Failed to parse a fixed-length hex or Base64URL identifier.
    #[error("invalid {kind} identifier: {reason}")]
    InvalidId {
        /// Name of the identifier type.
        kind: &'static str,
        /// Explanation of why parsing failed.
        reason: String,
    },

    /// Permission bits exceeded the allowed bit range.
    #[error("invalid permission bits: 0x{0:x} (expected 0..=0b0111)")]
    InvalidPermBits(u64),

    /// Postmask value exceeded 8-bit unsigned range.
    #[error("invalid postmask value: 0x{0:x} (expected 0..=0xff)")]
    InvalidPostMask(u64),

    /// Manifest TOML failed to parse or violated schema invariants.
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),

    /// Failed to parse `Restaurant.toml`.
    #[error("invalid Restaurant.toml: {0}")]
    InvalidConfig(String),

    /// Operating system CSPRNG failure when generating random IDs.
    #[error("CSPRNG failure: {0}")]
    Rng(String),

    /// TOML deserialization error.
    #[error("TOML parse error: {0}")]
    TomlDe(#[from] toml::de::Error),

    /// TOML serialization error.
    #[error("TOML serialization error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    /// JSON parse or serialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Invalid TOML / Argenterie schema value or leaf key.
    #[error("invalid schema: {0}")]
    InvalidSchema(String),

    /// Malformed external input (e.g. CCFOLIA JSON/ZIP or room directory).
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// Base64 decoding error.
    #[cfg(feature = "apporter")]
    #[error("base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),

    /// ZIP archive error.
    #[cfg(feature = "apporter")]
    #[error("zip archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// Filesystem or stream I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
