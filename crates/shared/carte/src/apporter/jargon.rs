//! Official Jargon metadata for frozen imported dice rolls (`{{roll|...|...|...}}`).

/// Official Jargon preset identifier registered in `jargon/official/frozen_roll.luau`.
pub const FROZEN_ROLL_JARGON_ID: &str = "frozen_roll";

/// Source text of the official `frozen_roll` Luau Jargon script.
pub const FROZEN_ROLL_JARGON_LUAU: &str =
    include_str!("../../../../../jargon/official/frozen_roll.luau");
