//! Three-bit `rwo` permission model and room-wide `postmask` evaluation.

use std::collections::BTreeMap;

use crate::{CoreError, UserId};

/// 3-bit `rwo` (read / write / ownership) permission set.
///
/// Bit layout:
/// - bit 2 (`0b100`): read
/// - bit 1 (`0b010`): write
/// - bit 0 (`0b001`): ownership
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PermBits(u8);

impl PermBits {
    /// No permissions (`0b000`).
    pub const NONE: Self = Self(0b000);
    /// Read permission bit (`0b100`).
    pub const READ: Self = Self(0b100);
    /// Write permission bit (`0b010`).
    pub const WRITE: Self = Self(0b010);
    /// Ownership permission bit (`0b001`).
    pub const OWNERSHIP: Self = Self(0b001);
    /// Read + Write (`0b110`).
    pub const READ_WRITE: Self = Self(0b110);
    /// Read + Write + Ownership (`0b111`).
    pub const ALL: Self = Self(0b111);

    /// Creates `PermBits` from an integer, validating it fits within `0..=0b0111`.
    pub fn from_u64(v: u64) -> Result<Self, CoreError> {
        if v > 0b0111 {
            return Err(CoreError::InvalidPermBits(v));
        }
        Ok(Self(v as u8))
    }

    /// Returns the raw 3-bit integer value (`0..=7`).
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0 & 0b111
    }

    /// Returns `true` if the `read` bit is set.
    #[must_use]
    pub const fn can_read(self) -> bool {
        (self.0 & Self::READ.0) != 0
    }

    /// Returns `true` if the `write` bit is set.
    #[must_use]
    pub const fn can_write(self) -> bool {
        (self.0 & Self::WRITE.0) != 0
    }

    /// Returns `true` if the `ownership` bit is set.
    #[must_use]
    pub const fn can_own(self) -> bool {
        (self.0 & Self::OWNERSHIP.0) != 0
    }
}

/// 8-bit room postmask applied last to all `c-auth` checks.
///
/// Layout: `(pad:1 | OR:3) << 4 | (pad:1 | AND:3)`.
/// Applied as `((c_auth | or_bits) & and_bits) & 0b111`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PostMask(u8);

impl PostMask {
    /// Pass-through mask: OR=`0b000`, AND=`0b111` (`0b0000_1111`).
    pub const PASSTHROUGH: Self = Self(0b0000_1111);
    /// Full allow mask: OR=`0b111`, AND=`0b111` (`0b1111_1111`).
    pub const ALLOW_ALL: Self = Self(0b1111_1111);
    /// Spectator mask: OR=`0b000`, AND=`0b100` (`0b0000_0100`).
    pub const SPECTATOR: Self = Self(0b0000_0100);
    /// Omniscient spectator mask: OR=`0b100`, AND=`0b100` (`0b0100_0100`).
    pub const OMNISCIENT_SPECTATOR: Self = Self(0b0100_0100);

    /// Creates a `PostMask` from an integer, validating it fits in `0..=0xff`.
    pub fn from_u64(v: u64) -> Result<Self, CoreError> {
        if v > 0xff {
            return Err(CoreError::InvalidPostMask(v));
        }
        Ok(Self(v as u8))
    }

    /// Returns the raw 8-bit mask byte.
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns the 3-bit OR mask (upper nibble's lower 3 bits).
    #[must_use]
    pub const fn or_bits(self) -> u8 {
        (self.0 >> 4) & 0b111
    }

    /// Returns the 3-bit AND mask (lower nibble's lower 3 bits).
    #[must_use]
    pub const fn and_bits(self) -> u8 {
        self.0 & 0b111
    }

    /// Applies this postmask to a `c-auth` permission set: `(c_auth | OR) & AND`.
    #[must_use]
    pub const fn apply(self, c_auth: PermBits) -> PermBits {
        PermBits(((c_auth.bits() | self.or_bits()) & self.and_bits()) & 0b111)
    }
}

impl Default for PostMask {
    fn default() -> Self {
        Self::PASSTHROUGH
    }
}

/// Per-user permission lookup table with a fallback `default`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthTable {
    /// Fallback permissions for unauthenticated or unlisted users.
    pub default: PermBits,
    /// Per-user overrides keyed by `UserId`.
    pub users: BTreeMap<UserId, PermBits>,
}

impl AuthTable {
    /// Creates an `AuthTable` with a given default and no user overrides.
    #[must_use]
    pub fn new(default: PermBits) -> Self {
        Self {
            default,
            users: BTreeMap::new(),
        }
    }

    /// Resolves the permission bits for `user` (`None` uses `default`).
    #[must_use]
    pub fn resolve(&self, user: Option<UserId>) -> PermBits {
        match user {
            Some(uid) => self.users.get(&uid).copied().unwrap_or(self.default),
            None => self.default,
        }
    }
}

/// Per-user room postmask lookup table with a fallback `default`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostMaskTable {
    /// Fallback postmask for unauthenticated or unlisted users.
    pub default: PostMask,
    /// Per-user overrides keyed by `UserId`.
    pub users: BTreeMap<UserId, PostMask>,
}

impl PostMaskTable {
    /// Creates a `PostMaskTable` with a given default and no user overrides.
    #[must_use]
    pub fn new(default: PostMask) -> Self {
        Self {
            default,
            users: BTreeMap::new(),
        }
    }

    /// Resolves the postmask for `user` (`None` uses `default`).
    #[must_use]
    pub fn resolve(&self, user: Option<UserId>) -> PostMask {
        match user {
            Some(uid) => self.users.get(&uid).copied().unwrap_or(self.default),
            None => self.default,
        }
    }
}

/// Room-level authorization state derived from manifest 0 (`/`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomAuth {
    /// Room-level `r-auth` table (`[room.auth]`).
    pub r_auth: AuthTable,
    /// Room-wide `c-auth` postmask table (`[room.postmask]`).
    pub postmask: PostMaskTable,
}

impl RoomAuth {
    /// Evaluates room-level `r-auth` (uncorrelated with `postmask`).
    #[must_use]
    pub fn eval_r_auth(&self, user: Option<UserId>) -> PermBits {
        self.r_auth.resolve(user)
    }

    /// Evaluates content-level `c-auth` against `table` followed by `postmask`.
    #[must_use]
    pub fn eval_c_auth(&self, table: &AuthTable, user: Option<UserId>) -> PermBits {
        let base = table.resolve(user);
        let mask = self.postmask.resolve(user);
        mask.apply(base)
    }

    /// Returns `true` if at least one explicit user or `default` holds room ownership.
    #[must_use]
    pub fn has_any_owner(&self) -> bool {
        self.r_auth.default.can_own() || self.r_auth.users.values().any(|p| p.can_own())
    }
}
