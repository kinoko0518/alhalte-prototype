//! `carte` — Shared protocol types, authorization model, manifest & Argenterie schemas,
//! OverwrapMap timeline resolution, `Generast` AST, MIME utilities, and configuration
//! for Alhalte v2.

#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod error;
pub mod generast;
pub mod id;
pub mod manifest;
pub mod mime;
pub mod schema;
pub mod timeline;

pub use auth::{AuthTable, PermBits, PostMask, PostMaskTable, RoomAuth, UserTable};
pub use config::RestaurantConfig;
pub use error::CarteError;
pub use generast::GenerastNode;
pub use id::{
    Address64, Entropy, Head96, ManifestId, RoomId, SessionId, TinId, UserId, is_fixed_lower_hex,
};
pub use manifest::{
    AuthMapView, ManifestDoc, ManifestMeta, ManifestMetaSerializeInput,
    ManifestResourceSerializeInput, ManifestResourceView, ManifestSerializeInput,
    ParsedManifestView, RESOURCE_SECTIONS, ResourceEntry, RoomSection, default_root_manifest_toml,
    parse_manifest_view, serialize_manifest_view,
};
pub use schema::{
    BINDING_CHARACTER_PROFILE, BINDING_CHARACTER_SECRET, BINDING_CHARACTER_STATUS,
    BINDING_LOBBY_LOG_PREFIX, BINDING_LOBBY_ROOMDATA, BINDING_LOG_EPHEMERAL_PREFIX,
    BINDING_SCENE_EPHEMERAL, BINDING_SCENE_LOG_PREFIX, BINDING_SCENE_TABLETOP, BackdropImage,
    BackgroundImage, BgmTrack, CharacterEmotionEntry, CharacterParameterEntry,
    CharacterStatusEntry, FieldPanelItem, FieldPieceItem, MessageAttachment,
    ParsedCharacterProfile, ParsedCharacterStatus, ParsedTabletop, RoomMeta, SCHEME_CHARACTER,
    SCHEME_SCENE, SCHEME_TEMPLATE, SCHEME_TOMBSTONE, StateReplaceDiff, Vec2, Vec3,
    build_tabletop_replace_diff, decode_toml_leaf_to_json, encode_toml_leaf_from_json,
    extract_tabletop_data_entries, flatten_toml_leaves, format_toml_key_segment,
    is_tabletop_data_key, json_to_toml_value, normalize_manifest_id_hex, parse_character_profile,
    parse_character_status, parse_room_meta, parse_tabletop, parse_toml_leaf, serialize_room_meta,
    toml_to_json_value, unflatten_toml_leaves, unquote_toml_segment,
};
pub use timeline::{
    JargonWorldProjection, RawCatchupMessage, ResolvedOverwrapMessage, SpeakerLockTarget,
    build_world_from_locks, resolve_character_status_snapshot_keys, resolve_overwrap_timeline,
};
