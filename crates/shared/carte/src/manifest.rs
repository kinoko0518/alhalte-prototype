//! Manifest TOML parser, validator, and default root manifest generator.

use std::collections::{BTreeMap, HashSet};

use crate::auth::{AuthTable, PermBits, PostMask, RoomAuth, UserTable};
use crate::{CarteError, ManifestId, UserId};

/// All declared resource section names inside a manifest TOML document.
pub const RESOURCE_SECTIONS: [&str; 3] = ["state", "channel", "ephemeral"];

/// Parsed `[meta]` section of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestMeta {
    /// Scheme identifier (e.g. `"argenterie.scene"`, `"argenterie.character"`).
    pub scheme: String,
    /// Content permissions (`c-auth`) for this manifest itself.
    pub auth: AuthTable,
}

/// Parsed `[room]` section (valid exclusively in manifest 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomSection {
    /// Room-level `r-auth` and `postmask`.
    pub auth: RoomAuth,
}

/// A single `[[state]]`, `[[channel]]`, or `[[ephemeral]]` entry inside a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceEntry {
    /// Logical continuity identifier (e.g. `"argenterie.scene.tabletop"`).
    pub binding: String,
    /// 32-bit local state, channel, or ephemeral ID within this manifest.
    pub ptr: u32,
    /// Content permissions (`c-auth`) for this state, channel, or ephemeral resource.
    pub auth: AuthTable,
}

/// In-memory deserialized representation of a room manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestDoc {
    /// `[meta]` section (required on non-root manifests, optional on root).
    pub meta: Option<ManifestMeta>,
    /// `[room]` section (required on root manifest 0, forbidden on others).
    pub room: Option<RoomSection>,
    /// Declared states (`[[state]]`).
    pub states: Vec<ResourceEntry>,
    /// Declared channels (`[[channel]]`).
    pub channels: Vec<ResourceEntry>,
    /// Declared ephemerals (`[[ephemeral]]`).
    pub ephemerals: Vec<ResourceEntry>,
}

impl ManifestDoc {
    /// Parses and validates a manifest TOML string for the given `manifest_id`.
    pub fn parse(manifest_id: ManifestId, toml_str: &str) -> Result<Self, CarteError> {
        let root_val: toml::Value = toml::from_str(toml_str)
            .map_err(|e| CarteError::InvalidManifest(format!("TOML syntax error: {e}")))?;
        let root_table = root_val
            .as_table()
            .ok_or_else(|| CarteError::InvalidManifest("manifest root must be a table".into()))?;

        let room = match root_table.get("room") {
            Some(room_val) => {
                if !manifest_id.is_root() {
                    return Err(CarteError::InvalidManifest(
                        "[room] section is only permitted in manifest 0".into(),
                    ));
                }
                Some(parse_room_section(room_val)?)
            }
            None => {
                if manifest_id.is_root() {
                    return Err(CarteError::InvalidManifest(
                        "manifest 0 must define [room.auth] and [room.postmask]".into(),
                    ));
                }
                None
            }
        };

        let meta = match root_table.get("meta") {
            Some(meta_val) => Some(parse_meta_section(meta_val)?),
            None => {
                if !manifest_id.is_root() {
                    return Err(CarteError::InvalidManifest(
                        "non-root manifest must define [meta]".into(),
                    ));
                }
                None
            }
        };

        let states = match root_table.get("state") {
            Some(v) => parse_resource_list("state", v)?,
            None => Vec::new(),
        };

        let channels = match root_table.get("channel") {
            Some(v) => parse_resource_list("channel", v)?,
            None => Vec::new(),
        };

        let ephemerals = match root_table.get("ephemeral") {
            Some(v) => parse_resource_list("ephemeral", v)?,
            None => Vec::new(),
        };

        Ok(Self {
            meta,
            room,
            states,
            channels,
            ephemerals,
        })
    }

    /// Looks up a declared state entry by its 32-bit local `ptr`.
    #[must_use]
    pub fn find_state(&self, local_id: u32) -> Option<&ResourceEntry> {
        self.states.iter().find(|s| s.ptr == local_id)
    }

    /// Looks up a declared channel entry by its 32-bit local `ptr`.
    #[must_use]
    pub fn find_channel(&self, local_id: u32) -> Option<&ResourceEntry> {
        self.channels.iter().find(|c| c.ptr == local_id)
    }

    /// Looks up a declared ephemeral entry by its 32-bit local `ptr`.
    #[must_use]
    pub fn find_ephemeral(&self, local_id: u32) -> Option<&ResourceEntry> {
        self.ephemerals.iter().find(|e| e.ptr == local_id)
    }

    /// Returns the `[meta.auth]` table if present.
    #[must_use]
    pub fn meta_auth(&self) -> Option<&AuthTable> {
        self.meta.as_ref().map(|m| &m.auth)
    }
}

fn parse_room_section(val: &toml::Value) -> Result<RoomSection, CarteError> {
    let table = val
        .as_table()
        .ok_or_else(|| CarteError::InvalidManifest("[room] must be a table".into()))?;
    let auth_val = table
        .get("auth")
        .ok_or_else(|| CarteError::InvalidManifest("missing [room.auth]".into()))?;
    let postmask_val = table
        .get("postmask")
        .ok_or_else(|| CarteError::InvalidManifest("missing [room.postmask]".into()))?;

    let r_auth = parse_user_table("[room.auth]", "permission", auth_val, PermBits::from_u64)?;
    let postmask = parse_user_table(
        "[room.postmask]",
        "postmask",
        postmask_val,
        PostMask::from_u64,
    )?;
    let room_auth = RoomAuth { r_auth, postmask };

    if !room_auth.has_any_owner() {
        return Err(CarteError::InvalidManifest(
            "[room.auth] must grant ownership to at least one user".into(),
        ));
    }

    Ok(RoomSection { auth: room_auth })
}

fn parse_meta_section(val: &toml::Value) -> Result<ManifestMeta, CarteError> {
    let table = val
        .as_table()
        .ok_or_else(|| CarteError::InvalidManifest("[meta] must be a table".into()))?;
    let scheme = table
        .get("scheme")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| CarteError::InvalidManifest("missing string [meta].scheme".into()))?
        .to_string();
    let auth_val = table
        .get("auth")
        .ok_or_else(|| CarteError::InvalidManifest("missing [meta.auth]".into()))?;
    let auth = parse_user_table("[meta.auth]", "permission", auth_val, PermBits::from_u64)?;
    Ok(ManifestMeta { scheme, auth })
}

fn parse_resource_list(
    section: &'static str,
    val: &toml::Value,
) -> Result<Vec<ResourceEntry>, CarteError> {
    let arr = val
        .as_array()
        .ok_or_else(|| CarteError::InvalidManifest(format!("[[{section}]] must be an array")))?;
    let mut entries = Vec::with_capacity(arr.len());
    let mut seen_ptrs = HashSet::with_capacity(arr.len());

    for (idx, item) in arr.iter().enumerate() {
        let tbl = item.as_table().ok_or_else(|| {
            CarteError::InvalidManifest(format!("[[{section}]][{idx}] must be a table"))
        })?;
        let binding = tbl
            .get("binding")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| {
                CarteError::InvalidManifest(format!("[[{section}]][{idx}] missing string binding"))
            })?
            .to_string();
        let ptr_i64 = tbl
            .get("ptr")
            .and_then(toml::Value::as_integer)
            .ok_or_else(|| {
                CarteError::InvalidManifest(format!("[[{section}]][{idx}] missing integer ptr"))
            })?;
        let ptr = u32::try_from(ptr_i64).map_err(|_| {
            CarteError::InvalidManifest(format!(
                "[[{section}]][{idx}].ptr out of u32 range: {ptr_i64}"
            ))
        })?;
        if !seen_ptrs.insert(ptr) {
            return Err(CarteError::InvalidManifest(format!(
                "duplicate ptr 0x{ptr:08x} in [[{section}]]"
            )));
        }
        let auth_val = tbl.get("auth").ok_or_else(|| {
            CarteError::InvalidManifest(format!("[[{section}]][{idx}] missing [{section}.auth]"))
        })?;
        let auth = parse_user_table(section, "permission", auth_val, PermBits::from_u64)?;
        entries.push(ResourceEntry { binding, ptr, auth });
    }

    Ok(entries)
}

fn parse_user_table<T>(
    ctx: &str,
    kind: &str,
    val: &toml::Value,
    parse_val: impl Fn(u64) -> Result<T, CarteError>,
) -> Result<UserTable<T>, CarteError> {
    let tbl = val
        .as_table()
        .ok_or_else(|| CarteError::InvalidManifest(format!("{ctx} must be a table")))?;
    let mut default = None;
    let mut users = BTreeMap::new();

    for (k, v) in tbl {
        let raw = v.as_integer().ok_or_else(|| {
            CarteError::InvalidManifest(format!("{ctx}.{k} must be an integer {kind}"))
        })?;
        let raw_u64 = u64::try_from(raw)
            .map_err(|_| CarteError::InvalidManifest(format!("{ctx}.{k} cannot be negative")))?;
        let parsed = parse_val(raw_u64)?;
        if k == "default" {
            default = Some(parsed);
        } else {
            let uid: UserId = k.parse()?;
            users.insert(uid, parsed);
        }
    }

    let default = default
        .ok_or_else(|| CarteError::InvalidManifest(format!("{ctx} missing 'default' {kind}")))?;
    Ok(UserTable { default, users })
}

/// Generates the default initial TOML body for manifest 0 (`/`) upon room creation.
#[must_use]
pub fn default_root_manifest_toml(room_master: UserId) -> String {
    let uid = room_master.to_hex();
    format!(
        "[room.auth]\ndefault = 0b0110\n\"{uid}\" = 0b0111\n\n[room.postmask]\ndefault = 0b00001111\n\"{uid}\" = 0b11111111\n"
    )
}
