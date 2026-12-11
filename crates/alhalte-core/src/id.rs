//! Fixed-width cryptographic and numeric identifiers for Alhalte v2.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::CoreError;

fn parse_fixed_hex<const N: usize>(kind: &'static str, s: &str) -> Result<[u8; N], CoreError> {
    if s.len() != N * 2 {
        return Err(CoreError::InvalidId {
            kind,
            reason: format!("expected {} hex chars, got {}", N * 2, s.len()),
        });
    }
    let mut out = [0u8; N];
    hex::decode_to_slice(s, &mut out).map_err(|e| CoreError::InvalidId {
        kind,
        reason: e.to_string(),
    })?;
    Ok(out)
}

#[cfg(feature = "rand")]
fn fill_random<const N: usize>() -> Result<[u8; N], CoreError> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|e| CoreError::Rng(e.to_string()))?;
    Ok(out)
}

macro_rules! define_byte_id {
    ($(#[$meta:meta])* $name:ident, $len:expr, $kind:literal) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; $len]);

        impl $name {
            /// Byte length of this identifier.
            pub const LEN: usize = $len;

            /// Constructs an identifier from raw bytes.
            #[must_use]
            pub const fn from_raw(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }

            /// Returns the underlying raw bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }

            /// Constructs an identifier from a byte slice, checking exact length.
            pub fn from_slice(slice: &[u8]) -> Result<Self, CoreError> {
                let arr: [u8; $len] = slice.try_into().map_err(|_| CoreError::InvalidId {
                    kind: $kind,
                    reason: format!("expected {} bytes, got {}", $len, slice.len()),
                })?;
                Ok(Self(arr))
            }

            /// Encodes the identifier as a lowercase hex string.
            #[must_use]
            pub fn to_hex(&self) -> String {
                hex::encode(self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&hex::encode(self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), hex::encode(self.0))
            }
        }

        impl FromStr for $name {
            type Err = CoreError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                parse_fixed_hex::<$len>($kind, s).map(Self)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_hex())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let s = String::deserialize(deserializer)?;
                s.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

define_byte_id!(
    /// 256-bit BLAKE3 content hash identifying a tin in `cellar`.
    TinId,
    32,
    "tin_id"
);

impl TinId {
    /// Computes the BLAKE3-256 `TinId` of raw bytes.
    #[must_use]
    pub fn hash_bytes(data: &[u8]) -> Self {
        Self(*blake3::hash(data).as_bytes())
    }

    /// Returns the first-byte shard directory name (2 lowercase hex characters).
    #[must_use]
    pub fn shard_prefix(&self) -> String {
        hex::encode(&self.0[..1])
    }
}

const BASE64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

const fn decode_base64url_sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

/// 64-bit room identifier (upper 10 bits zero-padded, 54-bit entropy,
/// encoded as 9-character unpadded URL-safe Base64 `[A-Za-z0-9_-]{9}`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoomId(pub [u8; 8]);

impl RoomId {
    /// Byte length of this identifier.
    pub const LEN: usize = 8;

    /// Character length of the unpadded URL-safe Base64 representation.
    pub const CHAR_LEN: usize = 9;

    /// Constructs a `RoomId` from raw 8 bytes, zeroing the upper 10 bits so
    /// the 54-bit invariant always holds.
    #[must_use]
    pub const fn from_raw(mut bytes: [u8; 8]) -> Self {
        bytes[0] = 0;
        bytes[1] &= 0x3f;
        Self(bytes)
    }

    /// Constructs a `RoomId` from a big-endian `u64`, rejecting values whose
    /// upper 10 bits are non-zero (`value >= (1 << 54)`).
    pub fn from_u64(value: u64) -> Result<Self, CoreError> {
        if (value >> 54) != 0 {
            return Err(CoreError::InvalidId {
                kind: "room_id",
                reason: "upper 10 bits must be zero (54-bit limit)".to_string(),
            });
        }
        Ok(Self(value.to_be_bytes()))
    }

    /// Returns the underlying raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 8] {
        &self.0
    }

    /// Returns the big-endian `u64` value.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        u64::from_be_bytes(self.0)
    }

    /// Constructs a `RoomId` from a byte slice, checking exact 8-byte length
    /// and that the upper 10 bits are zero.
    pub fn from_slice(slice: &[u8]) -> Result<Self, CoreError> {
        let arr: [u8; 8] = slice.try_into().map_err(|_| CoreError::InvalidId {
            kind: "room_id",
            reason: format!("expected 8 bytes, got {}", slice.len()),
        })?;
        Self::from_u64(u64::from_be_bytes(arr))
    }

    /// Encodes the 54-bit room identifier as a 9-character unpadded URL-safe Base64 string.
    #[must_use]
    pub fn to_base64url(&self) -> String {
        let v = u64::from_be_bytes(self.0);
        let mut out = String::with_capacity(Self::CHAR_LEN);
        for i in 0..Self::CHAR_LEN {
            let idx = ((v >> (48 - i * 6)) & 0x3f) as usize;
            out.push(char::from(BASE64URL_ALPHABET[idx]));
        }
        out
    }

    /// Encodes the identifier as a 16-character lowercase hex string.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_base64url())
    }
}

impl fmt::Debug for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RoomId({})", self.to_base64url())
    }
}

impl FromStr for RoomId {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = s.as_bytes();
        if bytes.len() != Self::CHAR_LEN {
            return Err(CoreError::InvalidId {
                kind: "room_id",
                reason: format!(
                    "expected {} base64url chars, got {}",
                    Self::CHAR_LEN,
                    bytes.len()
                ),
            });
        }
        let mut v = 0u64;
        for &b in bytes {
            let Some(sextet) = decode_base64url_sextet(b) else {
                return Err(CoreError::InvalidId {
                    kind: "room_id",
                    reason: format!("invalid base64url byte 0x{b:02x}"),
                });
            };
            v = (v << 6) | u64::from(sextet);
        }
        Ok(Self(v.to_be_bytes()))
    }
}

impl Serialize for RoomId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_base64url())
    }
}

impl<'de> Deserialize<'de> for RoomId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

define_byte_id!(
    /// 128-bit user account identifier.
    UserId,
    16,
    "user_id"
);

define_byte_id!(
    /// 128-bit authentication session identifier.
    SessionId,
    16,
    "session_id"
);

define_byte_id!(
    /// 128-bit server-generated message entropy.
    Entropy,
    16,
    "entropy"
);

#[cfg(feature = "rand")]
impl RoomId {
    /// Generates a cryptographically random 54-bit `RoomId` (upper 10 bits zeroed).
    pub fn random() -> Result<Self, CoreError> {
        let mut bytes = fill_random::<8>()?;
        bytes[0] = 0;
        bytes[1] &= 0x3f;
        Ok(Self(bytes))
    }
}

#[cfg(feature = "rand")]
impl UserId {
    /// Generates a cryptographically random `UserId`.
    pub fn random() -> Result<Self, CoreError> {
        fill_random::<16>().map(Self)
    }
}

#[cfg(feature = "rand")]
impl SessionId {
    /// Generates a cryptographically random `SessionId`.
    pub fn random() -> Result<Self, CoreError> {
        fill_random::<16>().map(Self)
    }
}

#[cfg(feature = "rand")]
impl Entropy {
    /// Generates cryptographically random 128-bit message entropy.
    pub fn random() -> Result<Self, CoreError> {
        fill_random::<16>().map(Self)
    }
}

/// 32-bit manifest identifier within a room (`0` is the special `/` root scene).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ManifestId(pub u32);

impl ManifestId {
    /// Special root manifest `/` (`manifest_id = 0`).
    pub const ROOT: Self = Self(0);

    /// Returns `true` if this is the special root manifest (`0`).
    #[must_use]
    pub const fn is_root(self) -> bool {
        self.0 == 0
    }

    /// Formats as fixed 8-character lowercase hex string.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("{:08x}", self.0)
    }
}

impl fmt::Display for ManifestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:08x}", self.0)
    }
}

impl fmt::Debug for ManifestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ManifestId({:08x})", self.0)
    }
}

impl FromStr for ManifestId {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s
            .strip_prefix("0x")
            .or_else(|| s.strip_prefix("0X"))
            .unwrap_or(s);
        if trimmed.is_empty() || trimmed.len() > 8 {
            return Err(CoreError::InvalidId {
                kind: "manifest_id",
                reason: format!("expected 1..=8 hex chars, got {}", trimmed.len()),
            });
        }
        u32::from_str_radix(trimmed, 16)
            .map(Self)
            .map_err(|e| CoreError::InvalidId {
                kind: "manifest_id",
                reason: e.to_string(),
            })
    }
}

impl Serialize for ManifestId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for ManifestId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// 64-bit address uniquely identifying a channel or state inside a room:
/// `(manifest_id << 32) | local_id`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address64(pub u64);

impl Address64 {
    /// Combines a 32-bit manifest ID and a 32-bit local channel/state ID.
    #[must_use]
    pub const fn new(manifest_id: ManifestId, local_id: u32) -> Self {
        Self(((manifest_id.0 as u64) << 32) | (local_id as u64))
    }

    /// Extracts the upper 32-bit `ManifestId`.
    #[must_use]
    pub const fn manifest_id(self) -> ManifestId {
        ManifestId((self.0 >> 32) as u32)
    }

    /// Extracts the lower 32-bit local channel or state ID.
    #[must_use]
    pub const fn local_id(self) -> u32 {
        (self.0 & 0xffff_ffff) as u32
    }

    /// Formats as fixed 16-character lowercase hex string.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("{:016x}", self.0)
    }
}

impl fmt::Display for Address64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl fmt::Debug for Address64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Address64({:016x})", self.0)
    }
}

impl FromStr for Address64 {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() != 16 {
            return Err(CoreError::InvalidId {
                kind: "address64",
                reason: format!("expected 16 hex chars, got {}", s.len()),
            });
        }
        u64::from_str_radix(s, 16)
            .map(Self)
            .map_err(|e| CoreError::InvalidId {
                kind: "address64",
                reason: e.to_string(),
            })
    }
}

impl Serialize for Address64 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Address64 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// 96-bit channel message head: `(manifest_id: u32, channel_id: u32, seq: u32)`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Head96 {
    /// Owning manifest ID.
    pub manifest_id: ManifestId,
    /// Local channel ID within the manifest.
    pub channel_id: u32,
    /// Monotonically increasing sequence number within the channel.
    pub seq: u32,
}

impl Head96 {
    /// Creates a new `Head96`.
    #[must_use]
    pub const fn new(manifest_id: ManifestId, channel_id: u32, seq: u32) -> Self {
        Self {
            manifest_id,
            channel_id,
            seq,
        }
    }

    /// Returns the 64-bit channel address for this head.
    #[must_use]
    pub const fn channel_address(self) -> Address64 {
        Address64::new(self.manifest_id, self.channel_id)
    }

    /// Serializes into 12 big-endian bytes.
    #[must_use]
    pub fn to_bytes(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[0..4].copy_from_slice(&self.manifest_id.0.to_be_bytes());
        out[4..8].copy_from_slice(&self.channel_id.to_be_bytes());
        out[8..12].copy_from_slice(&self.seq.to_be_bytes());
        out
    }

    /// Parses from 12 big-endian bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 12]) -> Self {
        let manifest_id = ManifestId(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        let channel_id = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let seq = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        Self {
            manifest_id,
            channel_id,
            seq,
        }
    }

    /// Formats as fixed 24-character lowercase hex string.
    #[must_use]
    pub fn to_hex(self) -> String {
        hex::encode(self.to_bytes())
    }
}

impl fmt::Display for Head96 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Head96 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Head96({})", self.to_hex())
    }
}

impl FromStr for Head96 {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = parse_fixed_hex::<12>("head96", s)?;
        Ok(Self::from_bytes(bytes))
    }
}

impl Serialize for Head96 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Head96 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}
