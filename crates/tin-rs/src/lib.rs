//! # tin
//!
//! `tin` is a library crate for handling self-typed binary containers in the Alhalte ecosystem.
//!
//! A tin consists of:
//! - A 1-byte **opener** encoding encryption (upper 4 bits) and compression (lower 4 bits).
//! - An optional 12-byte **nonce** (if encryption is `0010` / RoomKey).
//! - An encrypted, compressed **body** wrapping the plaintext (`TinContent`).
//!
//! The plaintext format is:
//! ```text
//! plaintext = label(8B, u64 LE) || payload
//! ```
//! where `label` is the XXH64 hash of a format identifier string (seed 0).
//!
//! # Example
//!
//! ```
//! use tin::{Compression, Encryption, Tin, TinContent};
//!
//! let original = TinContent::from("Hello, Alhalte!");
//! let (wire_bytes, tin_id) = original.encode_plaintext(Compression::Zstd).unwrap();
//!
//! let (decoded, opener, decoded_id) = TinContent::decode(&wire_bytes, None).unwrap();
//! let text: String = decoded.try_into().unwrap();
//! assert_eq!(text, "Hello, Alhalte!");
//! assert_eq!(opener.encryption, Encryption::Plaintext);
//! assert_eq!(opener.compression, Compression::Zstd);
//! assert_eq!(tin_id, decoded_id);
//! ```

#![forbid(unsafe_code)]

use std::borrow::Borrow;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Serialize};

pub mod codec;
pub mod error;
pub mod tin;

pub use codec::{
    EncodedRaw, EncryptionParam, decode, decode_raw_plaintext_bytes, encode_raw_convergent,
    encode_raw_plaintext, encode_raw_plaintext_bytes, encode_raw_room_key,
};
pub use error::TinError;
pub use tin::label;
pub use tin::label::*;
pub use tin::opener::{
    CompressedTinContent, Compression, ConvergentKey, Encryption, Opener, RoomKey, ZERO_NONCE,
    compress, decompress, decrypt_aes_256_gcm_siv, derive_convergent_id_and_key,
    encrypt_aes_256_gcm_siv, verify_convergent,
};
pub use tin::{Encrypter, Tin, TinContent, Tinnable};

/// 256-bit identifier uniquely identifying a tin.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct TinId(pub [u8; 32]);

impl TinId {
    /// Creates a new `TinId` from a 32-byte array.
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Returns the inner 32-byte array.
    pub const fn into_bytes(self) -> [u8; 32] {
        self.0
    }

    /// Returns a reference to the inner 32-byte array.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Returns a byte slice of the 32-byte identifier.
    pub const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl From<[u8; 32]> for TinId {
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl From<TinId> for [u8; 32] {
    fn from(id: TinId) -> Self {
        id.0
    }
}

impl TryFrom<&[u8]> for TinId {
    type Error = std::array::TryFromSliceError;

    fn try_from(slice: &[u8]) -> Result<Self, Self::Error> {
        <[u8; 32]>::try_from(slice).map(Self)
    }
}

impl TryFrom<Vec<u8>> for TinId {
    type Error = Vec<u8>;

    fn try_from(vec: Vec<u8>) -> Result<Self, Self::Error> {
        <[u8; 32]>::try_from(vec).map(Self)
    }
}

impl AsRef<[u8]> for TinId {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8; 32]> for TinId {
    fn as_ref(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Borrow<[u8; 32]> for TinId {
    fn borrow(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Borrow<[u8]> for TinId {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

impl Deref for TinId {
    type Target = [u8; 32];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for TinId {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl PartialEq<[u8; 32]> for TinId {
    fn eq(&self, other: &[u8; 32]) -> bool {
        &self.0 == other
    }
}

impl PartialEq<TinId> for [u8; 32] {
    fn eq(&self, other: &TinId) -> bool {
        self == &other.0
    }
}
