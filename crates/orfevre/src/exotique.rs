//! External VTT format converters re-exported from [`apporter::ccfolia`] (`exotique`).

pub use apporter::ccfolia::{CcfoliaCharacterOutput, CcfoliaRoomTemplate, CcfoliaSceneTemplate};

use crate::OrfevreError;

/// Converts a CCFOLIA clipboard character JSON string into Argenterie character TOML schemas.
///
/// Re-exports [`apporter::ccfolia::convert_ccfolia_character`] mapped to [`OrfevreError`].
pub fn convert_ccfolia_character(json_str: &str) -> Result<CcfoliaCharacterOutput, OrfevreError> {
    Ok(apporter::ccfolia::convert_ccfolia_character(json_str)?)
}

/// Reads `__data.json` (or `data.json`) from a CCFOLIA room ZIP archive and extracts
/// room, scene, panel, and character templates into Alhalte TOML strings.
///
/// Re-exports [`apporter::ccfolia::convert_ccfolia_room_zip`] mapped to [`OrfevreError`].
pub fn convert_ccfolia_room_zip(zip_bytes: &[u8]) -> Result<CcfoliaRoomTemplate, OrfevreError> {
    Ok(apporter::ccfolia::convert_ccfolia_room_zip(zip_bytes)?)
}
