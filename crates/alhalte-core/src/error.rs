//! Error types for `alhalte-core`.

use thiserror::Error;

/// Errors produced by `alhalte-core` parsing, validation, or ID generation.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Failed to parse a fixed-length hex identifier.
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
}
