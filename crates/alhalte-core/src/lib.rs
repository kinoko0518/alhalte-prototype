//! Shared core types, IDs, authorization model, manifest schema, and configuration for Alhalte v2.

#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod error;
pub mod id;
pub mod manifest;

pub use auth::{AuthTable, PermBits, PostMask, PostMaskTable, RoomAuth, UserTable};
pub use config::RestaurantConfig;
pub use error::CoreError;
pub use id::{
    Address64, Entropy, Head96, ManifestId, RoomId, SessionId, TinId, UserId, is_fixed_lower_hex,
};
pub use manifest::{
    ManifestDoc, ManifestMeta, ResourceEntry, RoomSection, default_root_manifest_toml,
};
