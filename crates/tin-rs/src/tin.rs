//! The core `TinContent` and `Tin` data structures and conversion helpers.

pub mod convertion;
pub mod float;
pub mod int;
pub mod label;
pub mod opener;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::TinId;
use crate::codec::{
    decode_raw_plaintext_bytes, encode_raw_convergent, encode_raw_plaintext, encode_raw_room_key,
};
use crate::error::TinError;
use crate::tin::opener::{
    CompressedTinContent, Compression, ConvergentKey, Encryption, Opener, RoomKey, compress,
};

use label::{LABEL_ALHALTE_UNIX_TIME, LABEL_NEED_NOT_KNOW, Label, label_hash};

/// Self-typed plaintext binary container in the Alhalte ecosystem.
///
/// A `TinContent` contains a 64-bit format identifier (`label`) and arbitrary binary `payload`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TinContent {
    /// 64-bit XXH64 hash identifier of the data format.
    pub label: Label,
    /// Raw payload bytes.
    pub payload: Vec<u8>,
}

/// Encryption state and key material held by an encoded [`Tin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encrypter {
    /// Plaintext (no encryption, `0000`).
    Plain,
    /// Convergent encryption (`0001`) with derived 256-bit convergent key.
    Convergent {
        /// 256-bit convergent encryption key.
        convergent_key: ConvergentKey,
    },
    /// Room key encryption (`0010`) with 96-bit nonce and 256-bit room key.
    RoomId {
        /// 96-bit nonce included in the wire format.
        nonce: [u8; 12],
        /// 256-bit room key.
        room_key: RoomKey,
    },
}

/// Self-contained wire-level tin container holding `TinId`, serialized wire bytes,
/// compression mode, and encryption metadata (`Opener` state).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tin {
    /// 256-bit unique identifier of this tin.
    pub tin_id: TinId,
    /// Full wire-format bytes (`opener || [nonce] || body`).
    pub content: Vec<u8>,
    /// Compression algorithm applied to the body.
    pub compression: Compression,
    /// Encryption state and associated key/nonce metadata.
    pub encryption: Encrypter,
}

/// Trait for types with a fixed format `LABEL` that can be serialized into a [`TinContent`] via `postcard`.
pub trait Tinnable: Serialize + Sized {
    /// Fixed 64-bit XXH64 label for this type.
    const LABEL: Label;

    /// Serializes `self` using `postcard` with [`Self::LABEL`].
    fn to_tin_content(&self) -> Result<TinContent, TinError> {
        let payload = postcard::to_allocvec(self)?;
        Ok(TinContent::new(Self::LABEL, payload))
    }
}

impl TinContent {
    /// Creates a new `TinContent` with the specified numeric label and payload.
    ///
    /// Payloads must not be encrypted or compressed.
    pub const fn new(label: Label, payload: Vec<u8>) -> Self {
        Self { label, payload }
    }

    /// Creates a new `TinContent` using a format identifier string hashed with XXH64.
    pub fn with_ident(ident: &str, payload: Vec<u8>) -> Self {
        Self::new(label_hash(ident), payload)
    }

    /// Creates a new `TinContent` with the `need not know` label (`0`).
    pub const fn need_not_know(payload: Vec<u8>) -> Self {
        Self::new(LABEL_NEED_NOT_KNOW, payload)
    }

    /// Creates a new `TinContent` containing 64-bit unsigned UNIX time (`alhalte/unix-time`).
    pub fn from_unix_time(secs: u64) -> Self {
        Self::new(LABEL_ALHALTE_UNIX_TIME, secs.to_le_bytes().to_vec())
    }

    /// Decodes the payload as 64-bit unsigned UNIX time (`alhalte/unix-time`).
    pub fn as_unix_time(&self) -> Result<u64, TinError> {
        if self.label != LABEL_ALHALTE_UNIX_TIME {
            return Err(TinError::LabelMismatch {
                expected: LABEL_ALHALTE_UNIX_TIME,
                actual: self.label,
            });
        }
        if self.payload.len() != 8 {
            return Err(TinError::InvalidPayloadLength {
                expected: 8,
                actual: self.payload.len(),
            });
        }
        let mut buf = [0u8; 8];
        buf.copy_from_slice(&self.payload);
        Ok(u64::from_le_bytes(buf))
    }

    /// Creates a new `TinContent` by serializing `val` using `postcard` and setting label to `ident` hash.
    pub fn from_postcard<T: Serialize>(ident: &str, val: &T) -> Result<Self, TinError> {
        Self::from_postcard_label(label_hash(ident), val)
    }

    /// Creates a new `TinContent` by serializing `val` using `postcard` with the given numeric label.
    pub fn from_postcard_label<T: Serialize>(label: Label, val: &T) -> Result<Self, TinError> {
        let payload = postcard::to_allocvec(val)?;
        Ok(Self::new(label, payload))
    }

    /// Deserializes the payload into `T` using `postcard`.
    pub fn to_postcard<T: DeserializeOwned>(&self) -> Result<T, TinError> {
        postcard::from_bytes(&self.payload).map_err(TinError::Postcard)
    }

    /// Converts this `TinContent` into uncompressed plaintext representation: `label(8B, u64 LE) || payload`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.payload.len());
        out.extend_from_slice(&self.label.to_le_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    /// Parses a `TinContent` from uncompressed plaintext bytes: `label(8B, u64 LE) || payload`.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, TinError> {
        if bytes.len() < 8 {
            return Err(TinError::PlaintextTooShort(bytes.len()));
        }
        let mut label_buf = [0u8; 8];
        label_buf.copy_from_slice(&bytes[0..8]);
        let label = u64::from_le_bytes(label_buf);
        let payload = bytes[8..].to_vec();
        Ok(Self { label, payload })
    }

    /// Compresses this `TinContent`'s plaintext bytes (`label || payload`) into a [`CompressedTinContent`].
    pub fn compress(&self, compression: Compression) -> Result<CompressedTinContent, TinError> {
        compress(self.to_bytes(), compression)
    }

    /// Encodes this `TinContent` into a self-contained plaintext [`Tin`] (`0000`).
    pub fn into_plaintext_tin(&self, compression: Compression) -> Result<Tin, TinError> {
        Ok(self.compress(compression)?.into_plaintext_tin())
    }

    /// Encodes this `TinContent` into a self-contained convergently encrypted [`Tin`] (`0001`).
    pub fn into_convergent_tin(&self, compression: Compression) -> Result<Tin, TinError> {
        let plaintext = self.to_bytes();
        let (tin_id, convergent_key) = opener::derive_convergent_id_and_key(&plaintext);
        let compressed = compress(plaintext, compression)?;
        compressed.encrypt_convergently_with_derived(tin_id, convergent_key)
    }

    /// Encodes this `TinContent` into a self-contained room-key encrypted [`Tin`] (`0010`).
    pub fn into_room_key_tin(
        &self,
        compression: Compression,
        room_key: impl Into<RoomKey>,
        nonce: [u8; 12],
    ) -> Result<Tin, TinError> {
        let compressed = self.compress(compression)?;
        compressed.encrypt_with_room_key(room_key, nonce)
    }

    /// Encodes this `TinContent` as an unencrypted wire-format tin (`0000`).
    ///
    /// Returns `(wire_bytes, tin_id)`.
    pub fn encode_plaintext(&self, compression: Compression) -> Result<(Vec<u8>, TinId), TinError> {
        let plaintext = self.to_bytes();
        encode_raw_plaintext(&plaintext, compression)
    }

    /// Encodes this `TinContent` using convergent encryption (`0001`).
    ///
    /// Returns `(wire_bytes, tin_id, convergent_key)`.
    pub fn encode_convergent(
        &self,
        compression: Compression,
    ) -> Result<(Vec<u8>, TinId, ConvergentKey), TinError> {
        let plaintext = self.to_bytes();
        encode_raw_convergent(&plaintext, compression)
    }

    /// Encodes this `TinContent` using room key encryption (`0010`).
    ///
    /// Returns `(wire_bytes, tin_id)`.
    pub fn encode_room_key(
        &self,
        compression: Compression,
        room_key: &[u8; 32],
        nonce: &[u8; 12],
    ) -> Result<(Vec<u8>, TinId), TinError> {
        let plaintext = self.to_bytes();
        encode_raw_room_key(&plaintext, compression, room_key, nonce)
    }

    /// Decodes a `TinContent` from wire format bytes.
    ///
    /// Returns `(content, opener, tin_id)`.
    pub fn decode(
        wire_bytes: &[u8],
        key: Option<&[u8; 32]>,
    ) -> Result<(Self, Opener, TinId), TinError> {
        let (raw, opener, tin_id) = decode_raw_plaintext_bytes(wire_bytes, key)?;
        let content = Self::from_bytes(&raw)?;
        Ok((content, opener, tin_id))
    }
}

impl Tin {
    /// Creates a `Tin` directly from its internal components.
    pub const fn from_parts(
        tin_id: TinId,
        content: Vec<u8>,
        compression: Compression,
        encryption: Encrypter,
    ) -> Self {
        Self {
            tin_id,
            content,
            compression,
            encryption,
        }
    }

    /// Encodes a [`TinContent`] as an unencrypted [`Tin`] (`0000`).
    pub fn encode_plaintext(
        content: &TinContent,
        compression: Compression,
    ) -> Result<Self, TinError> {
        content.into_plaintext_tin(compression)
    }

    /// Encodes a [`TinContent`] using convergent encryption (`0001`).
    pub fn encode_convergent(
        content: &TinContent,
        compression: Compression,
    ) -> Result<Self, TinError> {
        content.into_convergent_tin(compression)
    }

    /// Encodes a [`TinContent`] using room key encryption (`0010`).
    pub fn encode_room_key(
        content: &TinContent,
        compression: Compression,
        room_key: impl Into<RoomKey>,
        nonce: [u8; 12],
    ) -> Result<Self, TinError> {
        content.into_room_key_tin(compression, room_key, nonce)
    }

    /// Returns the 256-bit `TinId` of this container.
    pub const fn tin_id(&self) -> TinId {
        self.tin_id
    }

    /// Returns the `Compression` algorithm used by this container.
    pub const fn compression(&self) -> Compression {
        self.compression
    }

    /// Returns the [`Encryption`] mode (including the 12-byte nonce for `RoomKey`).
    pub const fn encryption_mode(&self) -> Encryption {
        match self.encryption {
            Encrypter::Plain => Encryption::Plaintext,
            Encrypter::Convergent { .. } => Encryption::Convergent,
            Encrypter::RoomId { nonce, .. } => Encryption::RoomKey(nonce),
        }
    }

    /// Returns the [`Opener`] header corresponding to this `Tin`.
    pub const fn opener(&self) -> Opener {
        Opener::new(self.encryption_mode(), self.compression)
    }

    /// Returns the convergent encryption key if this `Tin` uses convergent encryption.
    pub const fn convergent_key(&self) -> Option<&ConvergentKey> {
        match &self.encryption {
            Encrypter::Convergent { convergent_key } => Some(convergent_key),
            _ => None,
        }
    }

    /// Returns the room key and nonce if this `Tin` uses room-key encryption.
    pub const fn room_key_info(&self) -> Option<(&RoomKey, &[u8; 12])> {
        match &self.encryption {
            Encrypter::RoomId { nonce, room_key } => Some((room_key, nonce)),
            _ => None,
        }
    }

    /// Returns a slice of the serialized wire-format bytes (`opener || [nonce] || body`).
    pub fn as_wire_bytes(&self) -> &[u8] {
        &self.content
    }

    /// Returns a clone of the serialized wire-format bytes (`opener || [nonce] || body`).
    pub fn to_wire_bytes(&self) -> Vec<u8> {
        self.content.clone()
    }

    /// Consumes this `Tin` and returns the serialized wire-format bytes.
    pub fn into_wire_bytes(self) -> Vec<u8> {
        self.content
    }

    /// Decrypts and decompresses this `Tin` into its underlying [`TinContent`].
    pub fn open(&self) -> Result<TinContent, TinError> {
        let key: Option<&[u8; 32]> = match &self.encryption {
            Encrypter::Plain => None,
            Encrypter::Convergent { convergent_key } => Some(convergent_key.as_bytes()),
            Encrypter::RoomId { room_key, .. } => Some(room_key.as_bytes()),
        };
        let (raw, _opener, decoded_id) = decode_raw_plaintext_bytes(&self.content, key)?;
        if decoded_id != self.tin_id {
            return Err(TinError::TinIdMismatch);
        }
        TinContent::from_bytes(&raw)
    }

    /// Decodes a wire-format byte slice into a `(TinContent, Opener, TinId)` tuple,
    /// while also verifying the wire format.
    pub fn decode(
        wire_bytes: &[u8],
        key: Option<&[u8; 32]>,
    ) -> Result<(TinContent, Opener, TinId), TinError> {
        TinContent::decode(wire_bytes, key)
    }

    /// Parses wire-format bytes into a self-contained [`Tin`] and decodes its [`TinContent`].
    pub fn from_wire_bytes(
        wire_bytes: &[u8],
        key: Option<&[u8; 32]>,
    ) -> Result<(Self, TinContent), TinError> {
        let (raw, opener, tin_id) = decode_raw_plaintext_bytes(wire_bytes, key)?;
        let content = TinContent::from_bytes(&raw)?;
        let encryption = match opener.encryption {
            Encryption::Plaintext => Encrypter::Plain,
            Encryption::Convergent => {
                let k = key.ok_or(TinError::MissingKey)?;
                Encrypter::Convergent {
                    convergent_key: ConvergentKey(*k),
                }
            }
            Encryption::RoomKey(nonce) => {
                let k = key.ok_or(TinError::MissingKey)?;
                Encrypter::RoomId {
                    nonce,
                    room_key: RoomKey(*k),
                }
            }
        };
        let tin = Self {
            tin_id,
            content: wire_bytes.to_vec(),
            compression: opener.compression,
            encryption,
        };
        Ok((tin, content))
    }
}
