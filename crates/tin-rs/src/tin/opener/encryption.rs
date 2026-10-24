//! Encryption and cryptographic primitives for `tin`.

use std::borrow::Borrow;
use std::ops::{Deref, DerefMut};

use aes_gcm_siv::{
    Aes256GcmSiv, Key, Nonce,
    aead::{Aead, KeyInit},
};
use serde::{Deserialize, Serialize};

use crate::{TinId, error::TinError};

/// Zero nonce (`[0u8; 12]`) used for convergent encryption (`0001`).
pub const ZERO_NONCE: [u8; 12] = [0u8; 12];

/// 256-bit convergent encryption key derived from the second half of BLAKE3 XOF 512.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ConvergentKey(pub [u8; 32]);

impl ConvergentKey {
    /// Creates a new `ConvergentKey` from a 32-byte array.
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

    /// Returns a byte slice of the 32-byte key.
    pub const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl From<[u8; 32]> for ConvergentKey {
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl From<ConvergentKey> for [u8; 32] {
    fn from(key: ConvergentKey) -> Self {
        key.0
    }
}

impl TryFrom<&[u8]> for ConvergentKey {
    type Error = std::array::TryFromSliceError;

    fn try_from(slice: &[u8]) -> Result<Self, Self::Error> {
        <[u8; 32]>::try_from(slice).map(Self)
    }
}

impl TryFrom<Vec<u8>> for ConvergentKey {
    type Error = Vec<u8>;

    fn try_from(vec: Vec<u8>) -> Result<Self, Self::Error> {
        <[u8; 32]>::try_from(vec).map(Self)
    }
}

impl AsRef<[u8]> for ConvergentKey {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8; 32]> for ConvergentKey {
    fn as_ref(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Borrow<[u8; 32]> for ConvergentKey {
    fn borrow(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Borrow<[u8]> for ConvergentKey {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

impl Deref for ConvergentKey {
    type Target = [u8; 32];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ConvergentKey {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl PartialEq<[u8; 32]> for ConvergentKey {
    fn eq(&self, other: &[u8; 32]) -> bool {
        &self.0 == other
    }
}

impl PartialEq<ConvergentKey> for [u8; 32] {
    fn eq(&self, other: &ConvergentKey) -> bool {
        self == &other.0
    }
}

/// 256-bit room encryption key (`0010`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct RoomKey(pub [u8; 32]);

impl RoomKey {
    /// Creates a new `RoomKey` from a 32-byte array.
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

    /// Returns a byte slice of the 32-byte key.
    pub const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl From<[u8; 32]> for RoomKey {
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl From<RoomKey> for [u8; 32] {
    fn from(key: RoomKey) -> Self {
        key.0
    }
}

impl TryFrom<&[u8]> for RoomKey {
    type Error = std::array::TryFromSliceError;

    fn try_from(slice: &[u8]) -> Result<Self, Self::Error> {
        <[u8; 32]>::try_from(slice).map(Self)
    }
}

impl TryFrom<Vec<u8>> for RoomKey {
    type Error = Vec<u8>;

    fn try_from(vec: Vec<u8>) -> Result<Self, Self::Error> {
        <[u8; 32]>::try_from(vec).map(Self)
    }
}

impl AsRef<[u8]> for RoomKey {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8; 32]> for RoomKey {
    fn as_ref(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Borrow<[u8; 32]> for RoomKey {
    fn borrow(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Borrow<[u8]> for RoomKey {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

impl Deref for RoomKey {
    type Target = [u8; 32];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for RoomKey {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl PartialEq<[u8; 32]> for RoomKey {
    fn eq(&self, other: &[u8; 32]) -> bool {
        &self.0 == other
    }
}

impl PartialEq<RoomKey> for [u8; 32] {
    fn eq(&self, other: &RoomKey) -> bool {
        self == &other.0
    }
}

/// Derives the 256-bit `TinId` and 256-bit AES-256-GCM-SIV convergent encryption key
/// from the BLAKE3 XOF 512-bit hash of `plaintext`.
///
/// The first 256 bits (32 bytes) form the `TinId`, and the remaining 256 bits (32 bytes)
/// form the AES-256-GCM-SIV encryption key.
pub fn derive_convergent_id_and_key(plaintext: &[u8]) -> (TinId, ConvergentKey) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(plaintext);
    let mut xof = hasher.finalize_xof();
    let mut xof_out = [0u8; 64];
    xof.fill(&mut xof_out);

    let mut tin_id = [0u8; 32];
    let mut key = [0u8; 32];
    tin_id.copy_from_slice(&xof_out[0..32]);
    key.copy_from_slice(&xof_out[32..64]);

    (TinId(tin_id), ConvergentKey(key))
}

/// Verifies whether the convergent key (and optionally `TinId`) derived from `plaintext`
/// matches the provided `key` (and `tin_id`).
pub fn verify_convergent(
    plaintext: &[u8],
    key: &[u8; 32],
    tin_id: Option<&TinId>,
) -> Result<(), TinError> {
    let (derived_tin_id, derived_key) = derive_convergent_id_and_key(plaintext);
    if derived_key.as_bytes() != key {
        return Err(TinError::KeyMismatch);
    }
    if let Some(expected_id) = tin_id
        && &derived_tin_id != expected_id
    {
        return Err(TinError::TinIdMismatch);
    }
    Ok(())
}

/// Encrypts `plaintext` using AES-256-GCM-SIV with the given 256-bit key and 96-bit nonce.
pub fn encrypt_aes_256_gcm_siv(
    key: &[u8; 32],
    nonce: &[u8; 12],
    plaintext: &[u8],
) -> Result<Vec<u8>, TinError> {
    let cipher = Aes256GcmSiv::new(Key::<Aes256GcmSiv>::from_slice(key));
    let nonce_ref = Nonce::from_slice(nonce);
    cipher
        .encrypt(nonce_ref, plaintext)
        .map_err(|e| TinError::EncryptionFailed(e.to_string()))
}

/// Decrypts `ciphertext` using AES-256-GCM-SIV with the given 256-bit key and 96-bit nonce.
pub fn decrypt_aes_256_gcm_siv(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ciphertext: &[u8],
) -> Result<Vec<u8>, TinError> {
    let cipher = Aes256GcmSiv::new(Key::<Aes256GcmSiv>::from_slice(key));
    let nonce_ref = Nonce::from_slice(nonce);
    cipher
        .decrypt(nonce_ref, ciphertext)
        .map_err(|e| TinError::DecryptionFailed(e.to_string()))
}
