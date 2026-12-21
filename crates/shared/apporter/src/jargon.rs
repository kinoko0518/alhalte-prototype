//! Official Jargon metadata for frozen imported dice rolls (`{{roll|...|...|...}}`).

use carte::TinId;

/// Official Jargon preset identifier registered in `jargon/official/frozen_roll.luau`.
pub const FROZEN_ROLL_JARGON_ID: &str = "frozen_roll";

/// Source text of the official `frozen_roll` Luau Jargon script.
pub const FROZEN_ROLL_JARGON_LUAU: &str =
    include_str!("../../../../jargon/official/frozen_roll.luau");

/// Canonical BLAKE3 [`TinId`] of [`FROZEN_ROLL_JARGON_LUAU`].
#[must_use]
pub fn frozen_roll_jargon_tin_id() -> TinId {
    TinId::hash_bytes(FROZEN_ROLL_JARGON_LUAU.as_bytes())
}
