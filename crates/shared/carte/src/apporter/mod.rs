//! External VTT format importer, CCFOLIA log utilities, BLAKE3 asset extractor,
//! and Alhalte room ZIP packer (`apporter`).

pub mod assets;
pub mod ccfolia;
pub mod channel;
pub mod jargon;
pub mod pack;

pub use assets::{
    AssetManifest, AssetManifestEntry, ExtractedAsset, decode_data_url, extract_ccfolia_assets,
    write_extracted_assets,
};
pub use ccfolia::{
    CcfoliaCharacterOutput, CcfoliaDiceResult, CcfoliaExtend, CcfoliaFace, CcfoliaLogFile,
    CcfoliaLogMessage, CcfoliaParam, CcfoliaRollExtend, CcfoliaRoomTemplate, CcfoliaSceneTemplate,
    CcfoliaStatus, convert_ccfolia_character, convert_ccfolia_room_zip, escape_frozen_roll_field,
    format_frozen_roll, format_log_message_content, parse_ccfolia_log_json,
};
pub use channel::{
    ChannelBackupDoc, ChannelBuildOptions, ChannelMessageRecord, FileInspectSummary, InspectReport,
    SpeakerInspectSummary, build_ccfolia_channel, inspect_ccfolia_logs,
};
pub use jargon::{FROZEN_ROLL_JARGON_ID, FROZEN_ROLL_JARGON_LUAU};
pub use pack::pack_room_dir;
