//! Manifest TOML parser, validator, and default root manifest generator.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::auth::{AuthTable, PermBits, PostMask, RoomAuth, UserTable};
use crate::schema::{json_to_toml_value, normalize_manifest_id_hex, toml_to_json_value};
use crate::{Address64, CarteError, ManifestId, UserId};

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

// ============================================================================
// Client/UI Manifest View & Canonical Round-Trip Serialization
// ============================================================================

/// Serializable permission or postmask map (`default` + lowercase `user_id -> bits`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthMapView {
    /// Default bits for unauthenticated or unlisted users.
    pub default: u8,
    /// Per-user overrides keyed by lowercase 32-hex `UserId`.
    #[serde(default)]
    pub users: BTreeMap<String, u8>,
}

/// Serializable manifest resource entry (`[[state]]`, `[[channel]]`, or `[[ephemeral]]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestResourceView {
    /// Logical binding name.
    pub binding: String,
    /// 32-bit local pointer within the manifest.
    pub ptr: u32,
    /// Content permissions (`c-auth`).
    pub auth: AuthMapView,
    /// Combined 64-bit address (`16` lowercase hex).
    #[serde(default, rename = "addrHex")]
    pub addr_hex: String,
}

/// Structured client-facing representation of a manifest TOML document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParsedManifestView {
    /// 8-hex manifest ID.
    #[serde(rename = "manifestId")]
    pub manifest_id: String,
    /// Numeric 32-bit manifest ID.
    #[serde(rename = "manifestNum")]
    pub manifest_num: u32,
    /// Last updated UNIX timestamp.
    pub timestamp: i64,
    /// Raw TOML body string.
    #[serde(rename = "rawBody")]
    pub raw_body: String,
    /// Optional `[meta].scheme`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    /// Normalized 8-hex `[meta].parents` list.
    pub parents: Vec<String>,
    /// Optional `[meta.auth]`.
    #[serde(rename = "metaAuth", skip_serializing_if = "Option::is_none")]
    pub meta_auth: Option<AuthMapView>,
    /// Optional `[room.auth]` (manifest 0).
    #[serde(rename = "roomAuth", skip_serializing_if = "Option::is_none")]
    pub room_auth: Option<AuthMapView>,
    /// Optional `[room.postmask]` (manifest 0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postmask: Option<AuthMapView>,
    /// Declared `[[state]]` entries.
    pub states: Vec<ManifestResourceView>,
    /// Declared `[[channel]]` entries.
    pub channels: Vec<ManifestResourceView>,
    /// Declared `[[ephemeral]]` entries.
    pub ephemerals: Vec<ManifestResourceView>,
    /// Additional unmodeled `[meta]` keys preserved across round-trips.
    #[serde(rename = "extraMeta")]
    pub extra_meta: BTreeMap<String, serde_json::Value>,
}

/// `[meta]` serialization input for [`serialize_manifest_view`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ManifestMetaSerializeInput {
    /// Scheme string (e.g. `"argenterie.scene"`).
    pub scheme: String,
    /// `[meta.auth]` map.
    pub auth: AuthMapView,
    /// Optional `[meta].parents` list.
    #[serde(default)]
    pub parents: Vec<String>,
    /// Optional extra `[meta]` keys.
    #[serde(default)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Resource entry serialization input for [`serialize_manifest_view`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestResourceSerializeInput {
    /// Logical binding name.
    pub binding: String,
    /// 32-bit local pointer.
    pub ptr: u32,
    /// Content permissions (`c-auth`).
    pub auth: AuthMapView,
}

/// Input document for [`serialize_manifest_view`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ManifestSerializeInput {
    /// Optional `[room.auth]`.
    #[serde(default, rename = "roomAuth")]
    pub room_auth: Option<AuthMapView>,
    /// Optional `[room.postmask]`.
    #[serde(default)]
    pub postmask: Option<AuthMapView>,
    /// Optional `[meta]` section.
    #[serde(default)]
    pub meta: Option<ManifestMetaSerializeInput>,
    /// Optional `[[state]]` entries.
    #[serde(default)]
    pub states: Vec<ManifestResourceSerializeInput>,
    /// Optional `[[channel]]` entries.
    #[serde(default)]
    pub channels: Vec<ManifestResourceSerializeInput>,
    /// Optional `[[ephemeral]]` entries.
    #[serde(default)]
    pub ephemerals: Vec<ManifestResourceSerializeInput>,
}

fn parse_auth_map_view_lenient(val: &toml::Value, fallback_default: u8) -> AuthMapView {
    let mut default = fallback_default;
    let mut users = BTreeMap::new();
    if let Some(tbl) = val.as_table() {
        for (k, v) in tbl {
            let Some(raw) = v.as_integer().and_then(|n| u8::try_from(n).ok()) else {
                continue;
            };
            if k == "default" {
                default = raw;
            } else {
                users.insert(k.to_ascii_lowercase(), raw);
            }
        }
    }
    AuthMapView { default, users }
}

fn parse_resource_views_lenient(
    manifest_id: ManifestId,
    val: Option<&toml::Value>,
) -> Vec<ManifestResourceView> {
    let Some(arr) = val.and_then(toml::Value::as_array) else {
        return Vec::new();
    };
    let mut list = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(tbl) = item.as_table() else {
            continue;
        };
        let binding = tbl
            .get("binding")
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let ptr = tbl
            .get("ptr")
            .and_then(toml::Value::as_integer)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let auth = tbl
            .get("auth")
            .map(|v| parse_auth_map_view_lenient(v, 0b0110))
            .unwrap_or(AuthMapView {
                default: 0b0110,
                users: BTreeMap::new(),
            });
        let addr_hex = Address64::new(manifest_id, ptr).to_hex();
        list.push(ManifestResourceView {
            binding,
            ptr,
            auth,
            addr_hex,
        });
    }
    list
}

/// Parses a manifest TOML body into a client-facing [`ParsedManifestView`].
///
/// Uses `carte::manifest` as the single source of truth for manifest parsing across
/// server and client WASM, preserving `[meta].parents` and any extra `[meta]` keys.
#[must_use]
pub fn parse_manifest_view(
    manifest_id_raw: &str,
    body: &str,
    timestamp: i64,
) -> ParsedManifestView {
    let manifest_hex = normalize_manifest_id_hex(manifest_id_raw);
    let manifest_id = manifest_hex
        .parse::<ManifestId>()
        .unwrap_or(ManifestId::ROOT);

    let root = toml::from_str::<toml::Value>(body)
        .ok()
        .and_then(|v| v.as_table().cloned())
        .unwrap_or_default();

    let room_tbl = root.get("room").and_then(toml::Value::as_table);
    let room_auth = room_tbl
        .and_then(|r| r.get("auth"))
        .map(|v| parse_auth_map_view_lenient(v, 0b0110));
    let postmask = room_tbl
        .and_then(|r| r.get("postmask"))
        .map(|v| parse_auth_map_view_lenient(v, 0b0000_1111));

    let meta_tbl = root.get("meta").and_then(toml::Value::as_table);
    let scheme = meta_tbl
        .and_then(|m| m.get("scheme"))
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    let parents = meta_tbl
        .and_then(|m| m.get("parents"))
        .and_then(toml::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| match v {
                    toml::Value::String(s) => Some(normalize_manifest_id_hex(s)),
                    toml::Value::Integer(n) => {
                        u32::try_from(*n).ok().map(|id| ManifestId(id).to_hex())
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let meta_auth = meta_tbl
        .and_then(|m| m.get("auth"))
        .map(|v| parse_auth_map_view_lenient(v, 0b0100));

    let mut extra_meta = BTreeMap::new();
    if let Some(mt) = meta_tbl {
        for (k, v) in mt {
            if k != "scheme" && k != "auth" && k != "parents" {
                extra_meta.insert(k.clone(), toml_to_json_value(v));
            }
        }
    }

    ParsedManifestView {
        manifest_id: manifest_id.to_hex(),
        manifest_num: manifest_id.0,
        timestamp,
        raw_body: body.to_string(),
        scheme,
        parents,
        meta_auth,
        room_auth,
        postmask,
        states: parse_resource_views_lenient(manifest_id, root.get("state")),
        channels: parse_resource_views_lenient(manifest_id, root.get("channel")),
        ephemerals: parse_resource_views_lenient(manifest_id, root.get("ephemeral")),
        extra_meta,
    }
}

fn auth_map_to_toml_table(map: &AuthMapView) -> toml::map::Map<String, toml::Value> {
    let mut tbl = toml::map::Map::new();
    tbl.insert(
        "default".to_string(),
        toml::Value::Integer(i64::from(map.default)),
    );
    for (uid, bits) in &map.users {
        tbl.insert(
            uid.to_ascii_lowercase(),
            toml::Value::Integer(i64::from(*bits)),
        );
    }
    tbl
}

fn resources_to_toml_array(list: &[ManifestResourceSerializeInput]) -> toml::Value {
    let arr = list
        .iter()
        .map(|entry| {
            let mut tbl = toml::map::Map::new();
            tbl.insert(
                "binding".to_string(),
                toml::Value::String(entry.binding.clone()),
            );
            tbl.insert(
                "ptr".to_string(),
                toml::Value::Integer(i64::from(entry.ptr)),
            );
            tbl.insert(
                "auth".to_string(),
                toml::Value::Table(auth_map_to_toml_table(&entry.auth)),
            );
            toml::Value::Table(tbl)
        })
        .collect();
    toml::Value::Array(arr)
}

/// Serializes a [`ManifestSerializeInput`] into canonical TOML compatible with [`ManifestDoc::parse`].
pub fn serialize_manifest_view(doc: &ManifestSerializeInput) -> Result<String, CarteError> {
    let mut root = toml::map::Map::new();

    if doc.room_auth.is_some() || doc.postmask.is_some() {
        let mut room_tbl = toml::map::Map::new();
        let r_auth = doc.room_auth.as_ref().cloned().unwrap_or(AuthMapView {
            default: 0b0110,
            users: BTreeMap::new(),
        });
        let pm = doc.postmask.as_ref().cloned().unwrap_or(AuthMapView {
            default: 0b0000_1111,
            users: BTreeMap::new(),
        });
        room_tbl.insert(
            "auth".to_string(),
            toml::Value::Table(auth_map_to_toml_table(&r_auth)),
        );
        room_tbl.insert(
            "postmask".to_string(),
            toml::Value::Table(auth_map_to_toml_table(&pm)),
        );
        root.insert("room".to_string(), toml::Value::Table(room_tbl));
    }

    if let Some(meta) = &doc.meta {
        let mut meta_tbl = toml::map::Map::new();
        meta_tbl.insert(
            "scheme".to_string(),
            toml::Value::String(meta.scheme.clone()),
        );
        if !meta.parents.is_empty() {
            let parents_arr = meta
                .parents
                .iter()
                .map(|p| toml::Value::String(normalize_manifest_id_hex(p)))
                .collect();
            meta_tbl.insert("parents".to_string(), toml::Value::Array(parents_arr));
        }
        for (k, v) in &meta.extra {
            if k != "scheme" && k != "auth" && k != "parents" {
                meta_tbl.insert(k.clone(), json_to_toml_value(v)?);
            }
        }
        meta_tbl.insert(
            "auth".to_string(),
            toml::Value::Table(auth_map_to_toml_table(&meta.auth)),
        );
        root.insert("meta".to_string(), toml::Value::Table(meta_tbl));
    }

    if !doc.states.is_empty() {
        root.insert("state".to_string(), resources_to_toml_array(&doc.states));
    }
    if !doc.channels.is_empty() {
        root.insert(
            "channel".to_string(),
            resources_to_toml_array(&doc.channels),
        );
    }
    if !doc.ephemerals.is_empty() {
        root.insert(
            "ephemeral".to_string(),
            resources_to_toml_array(&doc.ephemerals),
        );
    }

    toml::to_string(&toml::Value::Table(root))
        .map_err(|e| CarteError::InvalidManifest(e.to_string()))
}
