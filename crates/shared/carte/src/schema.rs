//! Argenterie Scheme constants, strict TOML leaf encoding/decoding,
//! and canonical parsers/serializers for rooms, tabletops, characters, and messages.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{CarteError, ManifestId};

/// Binding for a scene's tabletop state (`argenterie.scene.tabletop`).
pub const BINDING_SCENE_TABLETOP: &str = "argenterie.scene.tabletop";

/// Binding prefix for scene log channels (`argenterie.scene.log.<tab>`).
pub const BINDING_SCENE_LOG_PREFIX: &str = "argenterie.scene.log.";

/// Binding for a scene's ephemeral broadcast channel (`argenterie.scene.ephemeral`).
pub const BINDING_SCENE_EPHEMERAL: &str = "argenterie.scene.ephemeral";

/// Binding prefix for tab-scoped ephemeral broadcasts (`argenterie.log.ephemeral.<channel_ptr>`).
pub const BINDING_LOG_EPHEMERAL_PREFIX: &str = "argenterie.log.ephemeral.";

/// Binding for the lobby room metadata state (`argenterie.lobby.roomdata`).
pub const BINDING_LOBBY_ROOMDATA: &str = "argenterie.lobby.roomdata";

/// Binding prefix for lobby global log channels (`argenterie.lobby.log.<tab>`).
pub const BINDING_LOBBY_LOG_PREFIX: &str = "argenterie.lobby.log.";

/// Binding for a character's public profile state (`argenterie.character.profile`).
pub const BINDING_CHARACTER_PROFILE: &str = "argenterie.character.profile";

/// Binding for a character's mutable status state (`argenterie.character.status`).
pub const BINDING_CHARACTER_STATUS: &str = "argenterie.character.status";

/// Binding for a character's secret state (`argenterie.character.secret`).
pub const BINDING_CHARACTER_SECRET: &str = "argenterie.character.secret";

/// Manifest scheme identifier for scenes (`argenterie.scene`).
pub const SCHEME_SCENE: &str = "argenterie.scene";

/// Manifest scheme identifier for characters (`argenterie.character`).
pub const SCHEME_CHARACTER: &str = "argenterie.character";

/// Manifest scheme identifier for tabletop templates (`argenterie.template`).
pub const SCHEME_TEMPLATE: &str = "argenterie.template";

/// Manifest scheme identifier for deleted (tombstone) manifests (`argenterie.tombstone`).
pub const SCHEME_TOMBSTONE: &str = "argenterie.tombstone";

// ============================================================================
// TOML Leaf Key / Value Canonical Representation
// ============================================================================

fn is_bare_toml_key(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Formats a single dotted TOML key segment, quoting it when not a bare key.
#[must_use]
pub fn format_toml_key_segment(segment: &str) -> String {
    if is_bare_toml_key(segment) {
        segment.to_string()
    } else {
        toml::Value::String(segment.to_string()).to_string()
    }
}

/// Unquotes a single TOML key segment if quoted, returning the raw segment otherwise.
#[must_use]
pub fn unquote_toml_segment(segment: &str) -> String {
    let trimmed = segment.trim();
    if ((trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
        && let Ok(toml::Value::String(s)) = parse_toml_leaf(trimmed)
    {
        return s;
    }
    trimmed.to_string()
}

/// Strictly parses a canonical TOML value literal stored in a `banquette` state leaf.
pub fn parse_toml_leaf(raw: &str) -> Result<toml::Value, CarteError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CarteError::InvalidSchema("empty TOML leaf value".into()));
    }
    let wrapped = format!("_v = {trimmed}");
    let mut table: toml::map::Map<String, toml::Value> = toml::from_str(&wrapped)
        .map_err(|e| CarteError::InvalidSchema(format!("invalid TOML leaf '{trimmed}': {e}")))?;
    table
        .remove("_v")
        .ok_or_else(|| CarteError::InvalidSchema("missing parsed TOML leaf value".into()))
}

/// Converts a `serde_json::Value` into a [`toml::Value`], rejecting `null` and non-finite numbers.
pub fn json_to_toml_value(val: &serde_json::Value) -> Result<toml::Value, CarteError> {
    match val {
        serde_json::Value::Null => Err(CarteError::InvalidSchema(
            "TOML leaf value cannot be null".into(),
        )),
        serde_json::Value::Bool(b) => Ok(toml::Value::Boolean(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(toml::Value::Integer(i))
            } else if let Some(u) = n.as_u64() {
                if let Ok(i) = i64::try_from(u) {
                    Ok(toml::Value::Integer(i))
                } else {
                    Ok(toml::Value::Float(u as f64))
                }
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    Ok(toml::Value::Float(f))
                } else {
                    Err(CarteError::InvalidSchema(
                        "TOML float must be finite".into(),
                    ))
                }
            } else {
                Err(CarteError::InvalidSchema("unsupported JSON number".into()))
            }
        }
        serde_json::Value::String(s) => Ok(toml::Value::String(s.clone())),
        serde_json::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(json_to_toml_value(item)?);
            }
            Ok(toml::Value::Array(out))
        }
        serde_json::Value::Object(map) => {
            let mut out = toml::map::Map::new();
            for (k, v) in map {
                if !v.is_null() {
                    out.insert(k.clone(), json_to_toml_value(v)?);
                }
            }
            Ok(toml::Value::Table(out))
        }
    }
}

/// Converts a [`toml::Value`] into a [`serde_json::Value`].
#[must_use]
pub fn toml_to_json_value(val: &toml::Value) -> serde_json::Value {
    match val {
        toml::Value::String(s) => serde_json::Value::String(s.clone()),
        toml::Value::Integer(i) => serde_json::Value::Number((*i).into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        toml::Value::Boolean(b) => serde_json::Value::Bool(*b),
        toml::Value::Datetime(dt) => serde_json::Value::String(dt.to_string()),
        toml::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(toml_to_json_value).collect())
        }
        toml::Value::Table(tbl) => {
            let mut map = serde_json::Map::new();
            for (k, v) in tbl {
                map.insert(k.clone(), toml_to_json_value(v));
            }
            serde_json::Value::Object(map)
        }
    }
}

/// Encodes a JSON value into a canonical TOML leaf value literal string.
pub fn encode_toml_leaf_from_json(val: &serde_json::Value) -> Result<String, CarteError> {
    Ok(json_to_toml_value(val)?.to_string())
}

/// Decodes a canonical TOML leaf value literal string into a `serde_json::Value`.
pub fn decode_toml_leaf_to_json(raw: &str) -> Result<serde_json::Value, CarteError> {
    Ok(toml_to_json_value(&parse_toml_leaf(raw)?))
}

fn collect_leaves(
    prefix: &str,
    table: &toml::map::Map<String, toml::Value>,
    out: &mut BTreeMap<String, String>,
) {
    if table.is_empty() && !prefix.is_empty() {
        out.insert(prefix.to_string(), "{}".to_string());
        return;
    }

    for (key, value) in table {
        let seg = format_toml_key_segment(key);
        let full_key = if prefix.is_empty() {
            seg
        } else {
            format!("{prefix}.{seg}")
        };
        match value {
            toml::Value::Table(sub) => collect_leaves(&full_key, sub, out),
            other => {
                out.insert(full_key, other.to_string());
            }
        }
    }
}

/// Flattens a TOML document into dotted leaf keys mapping to serialized TOML value literals.
pub fn flatten_toml_leaves(toml_str: &str) -> Result<BTreeMap<String, String>, CarteError> {
    let val: toml::Value = toml::from_str(toml_str)?;
    let table = val
        .as_table()
        .ok_or_else(|| CarteError::InvalidSchema("TOML root must be a table".into()))?;
    let mut out = BTreeMap::new();
    collect_leaves("", table, &mut out);
    Ok(out)
}

fn merge_toml_tables(
    dst: &mut toml::map::Map<String, toml::Value>,
    src: toml::map::Map<String, toml::Value>,
    path: &str,
) -> Result<(), CarteError> {
    for (k, v) in src {
        let next_path = if path.is_empty() {
            k.clone()
        } else {
            format!("{path}.{k}")
        };
        match dst.get_mut(&k) {
            Some(existing) => match (existing, v) {
                (toml::Value::Table(dst_sub), toml::Value::Table(src_sub)) => {
                    merge_toml_tables(dst_sub, src_sub, &next_path)?;
                }
                _ => {
                    return Err(CarteError::InvalidSchema(format!(
                        "conflicting leaf key at '{next_path}'"
                    )));
                }
            },
            None => {
                dst.insert(k, v);
            }
        }
    }
    Ok(())
}

/// Reconstructs a valid TOML document string from dotted leaf key-value entries.
pub fn unflatten_toml_leaves(entries: &BTreeMap<String, String>) -> Result<String, CarteError> {
    let mut root = toml::map::Map::new();

    for (key, val_str) in entries {
        if key.trim().is_empty() {
            return Err(CarteError::InvalidSchema("leaf key cannot be empty".into()));
        }
        let line = format!("{key} = {val_str}");
        let parsed: toml::map::Map<String, toml::Value> = toml::from_str(&line)
            .map_err(|e| CarteError::InvalidSchema(format!("invalid leaf entry '{key}': {e}")))?;
        merge_toml_tables(&mut root, parsed, "")?;
    }

    Ok(toml::to_string(&toml::Value::Table(root))?)
}

fn leaf_str(entries: &BTreeMap<String, String>, key: &str) -> Option<String> {
    let raw = entries.get(key)?;
    match parse_toml_leaf(raw).ok()? {
        toml::Value::String(s) => Some(s),
        _ => None,
    }
}

fn leaf_f64(entries: &BTreeMap<String, String>, key: &str) -> Option<f64> {
    let raw = entries.get(key)?;
    match parse_toml_leaf(raw).ok()? {
        toml::Value::Integer(i) => Some(i as f64),
        toml::Value::Float(f) if f.is_finite() => Some(f),
        _ => None,
    }
}

fn leaf_bool(entries: &BTreeMap<String, String>, key: &str) -> Option<bool> {
    let raw = entries.get(key)?;
    match parse_toml_leaf(raw).ok()? {
        toml::Value::Boolean(b) => Some(b),
        _ => None,
    }
}

// ============================================================================
// Room Metadata (`maitre-d` room_meta) & Structured Message Attachments
// ============================================================================

/// Canonical TOML room metadata stored in `maitre-d` (`room.room_meta`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomMeta {
    /// Human-readable room name.
    #[serde(default)]
    pub name: String,
    /// Optional thumbnail `TinId` or asset URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
}

/// Parses canonical TOML `room_meta`. An empty string yields an empty [`RoomMeta`].
pub fn parse_room_meta(raw: &str) -> Result<RoomMeta, CarteError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(RoomMeta::default());
    }
    let mut meta: RoomMeta = toml::from_str(trimmed)?;
    meta.name = meta.name.trim().to_string();
    meta.thumbnail = meta
        .thumbnail
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    Ok(meta)
}

/// Serializes [`RoomMeta`] into canonical TOML.
pub fn serialize_room_meta(meta: &RoomMeta) -> Result<String, CarteError> {
    let normalized = RoomMeta {
        name: meta.name.trim().to_string(),
        thumbnail: meta
            .thumbnail
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    };
    Ok(toml::to_string(&normalized)?)
}

/// Structured attachment entry stored under `[[message.attachments]]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageAttachment {
    /// Cellar `TinId` (64 lowercase hex) or direct asset URL.
    pub tin: String,
    /// Display / download filename.
    #[serde(default)]
    pub name: String,
    /// Optional MIME type (e.g. `"image/png"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
}

// ============================================================================
// Tabletop State Schema (`argenterie.scene.tabletop`)
// ============================================================================

/// 2D size / coordinate vector.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    /// Horizontal component.
    pub x: f64,
    /// Vertical component.
    pub y: f64,
}

/// 3D position / z-index vector.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate.
    pub y: f64,
    /// Layer / stacking order.
    pub z: f64,
}

/// Screen/board image panel placed on a scene tabletop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldPanelItem {
    /// Panel identifier.
    pub id: String,
    /// Asset MIME type.
    pub mimetype: String,
    /// Cellar `TinId` or asset URL.
    pub tin: String,
    /// Whether dragging/editing is locked.
    pub locked: bool,
    /// Display size in board units.
    pub size: Vec2,
    /// Board position and z-order.
    pub pos: Vec3,
}

/// Character token piece placed on a scene tabletop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldPieceItem {
    /// Piece identifier.
    pub id: String,
    /// Linked character `ManifestId` (8 lowercase hex).
    #[serde(rename = "linkedTo")]
    pub linked_to: String,
    /// Whether dragging/editing is locked.
    pub locked: bool,
    /// Display size in board units.
    pub size: Vec2,
    /// Board position and z-order.
    pub pos: Vec3,
}

/// BGM track entry attached to a scene tabletop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BgmTrack {
    /// Track identifier.
    pub id: String,
    /// Audio MIME type.
    pub mimetype: String,
    /// Cellar `TinId` or audio URL.
    pub tin: String,
    /// Optional track display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Foreground tabletop image (`bgi`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackgroundImage {
    /// Image MIME type.
    pub mimetype: String,
    /// Cellar `TinId` or image URL.
    pub tin: String,
    /// Board dimensions.
    pub size: Vec2,
}

/// Viewport backdrop image (`bg`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackdropImage {
    /// Image MIME type.
    pub mimetype: String,
    /// Cellar `TinId` or image URL.
    pub tin: String,
}

/// Parsed `argenterie.scene.tabletop` state contents.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParsedTabletop {
    /// Scene / template name (`name` leaf).
    pub name: String,
    /// Placed image panels.
    pub panels: Vec<FieldPanelItem>,
    /// Placed character pieces.
    pub pieces: Vec<FieldPieceItem>,
    /// Scene BGM tracks.
    pub bgms: Vec<BgmTrack>,
    /// Optional foreground board image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bgi: Option<BackgroundImage>,
    /// Optional viewport backdrop image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<BackdropImage>,
    /// Users assigned to this scene (`argenterie.meta.users.<uid> = true`).
    #[serde(rename = "userIds")]
    pub user_ids: Vec<String>,
}

fn extract_second_segment(key: &str, prefix: &str) -> Option<String> {
    let rest = key.strip_prefix(prefix)?;
    let (seg, _tail) = split_first_toml_key_segment(rest)?;
    Some(unquote_toml_segment(seg))
}

fn split_first_toml_key_segment(s: &str) -> Option<(&str, &str)> {
    if s.starts_with('"') {
        let mut escaped = false;
        for (idx, ch) in s.char_indices().skip(1) {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                let after = &s[idx + 1..];
                let tail = after.strip_prefix('.')?;
                return Some((&s[..=idx], tail));
            }
        }
        None
    } else {
        s.split_once('.')
    }
}

/// Parses canonical `argenterie.scene.tabletop` state KV entries.
#[must_use]
pub fn parse_tabletop(entries: &BTreeMap<String, String>) -> ParsedTabletop {
    let mut panel_ids = BTreeSet::new();
    let mut piece_ids = BTreeSet::new();
    let mut bgm_ids = BTreeSet::new();
    let mut user_ids = BTreeSet::new();

    for (key, raw_val) in entries {
        if let Some(id) = extract_second_segment(key, "panels.") {
            panel_ids.insert(id);
        } else if let Some(id) = extract_second_segment(key, "pieces.") {
            piece_ids.insert(id);
        } else if let Some(id) = extract_second_segment(key, "bgms.") {
            bgm_ids.insert(id);
        } else if let Some(raw_uid) = key.strip_prefix("argenterie.meta.users.")
            && let Ok(toml::Value::Boolean(true)) = parse_toml_leaf(raw_val)
        {
            let uid = unquote_toml_segment(raw_uid).trim().to_ascii_lowercase();
            if !uid.is_empty() {
                user_ids.insert(uid);
            }
        }
    }

    let panels = panel_ids
        .into_iter()
        .map(|id| {
            let seg = format_toml_key_segment(&id);
            FieldPanelItem {
                mimetype: leaf_str(entries, &format!("panels.{seg}.mimetype"))
                    .unwrap_or_else(|| "image/png".to_string()),
                tin: leaf_str(entries, &format!("panels.{seg}.tin")).unwrap_or_default(),
                locked: leaf_bool(entries, &format!("panels.{seg}.locked")).unwrap_or(false),
                size: Vec2 {
                    x: leaf_f64(entries, &format!("panels.{seg}.size.x")).unwrap_or(256.0),
                    y: leaf_f64(entries, &format!("panels.{seg}.size.y")).unwrap_or(256.0),
                },
                pos: Vec3 {
                    x: leaf_f64(entries, &format!("panels.{seg}.pos.x")).unwrap_or(0.0),
                    y: leaf_f64(entries, &format!("panels.{seg}.pos.y")).unwrap_or(0.0),
                    z: leaf_f64(entries, &format!("panels.{seg}.pos.z")).unwrap_or(0.0),
                },
                id,
            }
        })
        .collect();

    let pieces = piece_ids
        .into_iter()
        .map(|id| {
            let seg = format_toml_key_segment(&id);
            FieldPieceItem {
                linked_to: leaf_str(entries, &format!("pieces.{seg}.linkedTo")).unwrap_or_default(),
                locked: leaf_bool(entries, &format!("pieces.{seg}.locked")).unwrap_or(false),
                size: Vec2 {
                    x: leaf_f64(entries, &format!("pieces.{seg}.size.x")).unwrap_or(128.0),
                    y: leaf_f64(entries, &format!("pieces.{seg}.size.y")).unwrap_or(128.0),
                },
                pos: Vec3 {
                    x: leaf_f64(entries, &format!("pieces.{seg}.pos.x")).unwrap_or(0.0),
                    y: leaf_f64(entries, &format!("pieces.{seg}.pos.y")).unwrap_or(0.0),
                    z: leaf_f64(entries, &format!("pieces.{seg}.pos.z")).unwrap_or(10.0),
                },
                id,
            }
        })
        .collect();

    let bgms = bgm_ids
        .into_iter()
        .filter_map(|id| {
            let seg = format_toml_key_segment(&id);
            let tin = leaf_str(entries, &format!("bgms.{seg}.tin")).unwrap_or_default();
            if tin.is_empty() {
                return None;
            }
            Some(BgmTrack {
                mimetype: leaf_str(entries, &format!("bgms.{seg}.mimetype"))
                    .unwrap_or_else(|| "audio/mpeg".to_string()),
                tin,
                name: leaf_str(entries, &format!("bgms.{seg}.name")),
                id,
            })
        })
        .collect();

    let bgi = leaf_str(entries, "bgi.tin")
        .filter(|t| !t.is_empty())
        .map(|tin| BackgroundImage {
            mimetype: leaf_str(entries, "bgi.mimetype").unwrap_or_else(|| "image/png".to_string()),
            tin,
            size: Vec2 {
                x: leaf_f64(entries, "bgi.size.x").unwrap_or(1920.0),
                y: leaf_f64(entries, "bgi.size.y").unwrap_or(1080.0),
            },
        });

    let bg = leaf_str(entries, "bg.tin")
        .filter(|t| !t.is_empty())
        .map(|tin| BackdropImage {
            mimetype: leaf_str(entries, "bg.mimetype").unwrap_or_else(|| "image/webp".to_string()),
            tin,
        });

    ParsedTabletop {
        name: leaf_str(entries, "name").unwrap_or_default(),
        panels,
        pieces,
        bgms,
        bgi,
        bg,
        user_ids: user_ids.into_iter().collect(),
    }
}

/// Returns `true` when `key` belongs to transferable tabletop board data
/// (excluding scene `name` and `argenterie.meta.*`).
#[must_use]
pub fn is_tabletop_data_key(key: &str) -> bool {
    key != "name" && !key.starts_with("argenterie.meta.")
}

/// Extracts only transferable tabletop data entries from a tabletop state KV map.
#[must_use]
pub fn extract_tabletop_data_entries(
    entries: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    entries
        .iter()
        .filter(|(k, _)| is_tabletop_data_key(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Result of [`build_tabletop_replace_diff`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateReplaceDiff {
    /// Leaf entries to set (canonical TOML value literals).
    pub set: BTreeMap<String, String>,
    /// Leaf keys to delete.
    #[serde(rename = "deleteKeys")]
    pub delete_keys: Vec<String>,
}

/// Computes the minimal `{ set, deleteKeys }` mutation needed to replace transferable
/// tabletop data in `current` with `source` while preserving `name` and `argenterie.meta.*`.
#[must_use]
pub fn build_tabletop_replace_diff(
    current: &BTreeMap<String, String>,
    source: &BTreeMap<String, String>,
) -> StateReplaceDiff {
    let next_data = extract_tabletop_data_entries(source);
    let mut set = BTreeMap::new();
    for (k, v) in &next_data {
        if current.get(k) != Some(v) {
            set.insert(k.clone(), v.clone());
        }
    }
    let delete_keys = current
        .keys()
        .filter(|k| is_tabletop_data_key(k) && !next_data.contains_key(*k))
        .cloned()
        .collect();
    StateReplaceDiff { set, delete_keys }
}

// ============================================================================
// Character Profile & Status Schema
// ============================================================================

/// Character facial/emotion expression entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterEmotionEntry {
    /// Emotion label (e.g. `"笑顔"`).
    pub label: String,
    /// Optional icon/standing-picture asset `TinId` or URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Parsed canonical `argenterie.character.profile` state fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedCharacterProfile {
    /// Character name.
    pub name: String,
    /// Optional standing picture `TinId` or URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Optional avatar icon `TinId` or URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Character memo text.
    pub memo: String,
    /// External reference URL.
    #[serde(rename = "refUrl")]
    pub ref_url: String,
    /// Chat palette command lines.
    #[serde(rename = "chatPalette")]
    pub chat_palette: Vec<String>,
    /// Emotion/face variations.
    pub emotions: Vec<CharacterEmotionEntry>,
}

/// Parses canonical `argenterie.character.profile` state KV entries.
#[must_use]
pub fn parse_character_profile(
    entries: &BTreeMap<String, String>,
    fallback_name: &str,
) -> ParsedCharacterProfile {
    let name = leaf_str(entries, "name").unwrap_or_else(|| fallback_name.to_string());
    let picture = leaf_str(entries, "picture").filter(|s| !s.is_empty());
    let icon = leaf_str(entries, "icon").filter(|s| !s.is_empty());
    let memo = leaf_str(entries, "memo").unwrap_or_default();
    let ref_url = leaf_str(entries, "externalUrl").unwrap_or_default();

    let chat_palette = entries
        .get("chatPalette")
        .and_then(|raw| parse_toml_leaf(raw).ok())
        .map(|val| match val {
            toml::Value::Array(arr) => arr
                .into_iter()
                .filter_map(|v| match v {
                    toml::Value::String(s) if !s.is_empty() => Some(s),
                    _ => None,
                })
                .collect(),
            toml::Value::String(s) if !s.is_empty() => s
                .lines()
                .map(str::to_string)
                .filter(|l| !l.is_empty())
                .collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default();

    let emotions = entries
        .get("faces")
        .and_then(|raw| parse_toml_leaf(raw).ok())
        .and_then(|val| match val {
            toml::Value::Array(arr) => Some(
                arr.into_iter()
                    .filter_map(|item| {
                        let tbl = item.as_table()?;
                        let label = tbl.get("label")?.as_str()?.to_string();
                        if label.is_empty() {
                            return None;
                        }
                        let icon = tbl
                            .get("icon")
                            .and_then(toml::Value::as_str)
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                tbl.get("picture")
                                    .and_then(toml::Value::as_str)
                                    .filter(|s| !s.is_empty())
                            })
                            .map(str::to_string);
                        Some(CharacterEmotionEntry { label, icon })
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default();

    ParsedCharacterProfile {
        name,
        picture,
        icon,
        memo,
        ref_url,
        chat_palette,
        emotions,
    }
}

/// Numeric character status bar (e.g. HP, MP, SAN).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharacterStatusEntry {
    /// Status label.
    pub label: String,
    /// Current numeric value.
    pub value: f64,
    /// Optional maximum value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// Character parameter entry (string, number, or boolean).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharacterParameterEntry {
    /// Parameter label.
    pub label: String,
    /// Parameter value.
    pub value: serde_json::Value,
}

/// Parsed canonical `argenterie.character.status` state fields.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParsedCharacterStatus {
    /// Optional initiative score.
    pub initiative: Option<f64>,
    /// Numeric statuses.
    pub statuses: Vec<CharacterStatusEntry>,
    /// Named parameters.
    pub parameters: Vec<CharacterParameterEntry>,
}

/// Parses canonical `argenterie.character.status` state KV entries.
#[must_use]
pub fn parse_character_status(entries: &BTreeMap<String, String>) -> ParsedCharacterStatus {
    let initiative = leaf_f64(entries, "argenterie.status.initiative");
    let mut status_map: BTreeMap<String, (Option<f64>, Option<f64>)> = BTreeMap::new();
    let mut parameters = Vec::new();

    for (key, raw_val) in entries {
        if key == "argenterie.status.initiative" {
            continue;
        }
        if let Some(rest) = key.strip_prefix("argenterie.status.") {
            if let Some(raw_label) = rest.strip_suffix(".value") {
                if let Some(num) = leaf_f64(entries, key) {
                    let label = unquote_toml_segment(raw_label);
                    if !label.is_empty() {
                        status_map.entry(label).or_default().0 = Some(num);
                    }
                }
            } else if let Some(raw_label) = rest.strip_suffix(".max")
                && let Some(num) = leaf_f64(entries, key)
            {
                let label = unquote_toml_segment(raw_label);
                if !label.is_empty() {
                    status_map.entry(label).or_default().1 = Some(num);
                }
            }
            continue;
        }
        if let Some(raw_label) = key.strip_prefix("argenterie.parameter.") {
            let label = unquote_toml_segment(raw_label);
            if let Ok(val) = parse_toml_leaf(raw_val) {
                parameters.push(CharacterParameterEntry {
                    label,
                    value: toml_to_json_value(&val),
                });
            }
        }
    }

    let statuses = status_map
        .into_iter()
        .map(|(label, (val, max))| CharacterStatusEntry {
            label,
            value: val.unwrap_or(0.0),
            max,
        })
        .collect();

    ParsedCharacterStatus {
        initiative,
        statuses,
        parameters,
    }
}

/// Formats a normalized 8-char lowercase hex `ManifestId` from raw decimal or hex input.
#[must_use]
pub fn normalize_manifest_id_hex(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Ok(id) = trimmed.parse::<ManifestId>() {
        return id.to_hex();
    }
    if let Ok(n) = u32::from_str_radix(&trimmed, 16) {
        return ManifestId(n).to_hex();
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_leaf_roundtrip_is_strict_and_unambiguous() {
        // Strings resembling bools, numbers, or arrays remain strings!
        let enc_bool_str = encode_toml_leaf_from_json(&serde_json::json!("true")).unwrap();
        assert_eq!(enc_bool_str, "\"true\"");
        assert_eq!(
            decode_toml_leaf_to_json(&enc_bool_str).unwrap(),
            serde_json::json!("true")
        );

        let enc_bracket_str = encode_toml_leaf_from_json(&serde_json::json!("[NPC]")).unwrap();
        assert_eq!(
            decode_toml_leaf_to_json(&enc_bracket_str).unwrap(),
            serde_json::json!("[NPC]")
        );

        let enc_arr = encode_toml_leaf_from_json(&serde_json::json!(["coc6", "aozora"])).unwrap();
        assert_eq!(
            decode_toml_leaf_to_json(&enc_arr).unwrap(),
            serde_json::json!(["coc6", "aozora"])
        );
    }

    #[test]
    fn room_meta_roundtrip() {
        let meta = RoomMeta {
            name: "狂気山脈".into(),
            thumbnail: Some("a".repeat(64)),
        };
        let toml_str = serialize_room_meta(&meta).unwrap();
        assert_eq!(parse_room_meta(&toml_str).unwrap(), meta);
    }

    #[test]
    fn parse_tabletop_and_character_profile_canonical() {
        let mut tt = BTreeMap::new();
        tt.insert("name".into(), "\"ロビー\"".into());
        tt.insert("pieces.p1.linkedTo".into(), "\"00000001\"".into());
        tt.insert("pieces.p1.pos.x".into(), "120".into());
        tt.insert(
            "argenterie.meta.users.11111111111111111111111111111111".into(),
            "true".into(),
        );
        let parsed = parse_tabletop(&tt);
        assert_eq!(parsed.name, "ロビー");
        assert_eq!(parsed.pieces.len(), 1);
        assert_eq!(parsed.pieces[0].linked_to, "00000001");
        assert_eq!(parsed.user_ids, vec!["11111111111111111111111111111111"]);

        let mut prof = BTreeMap::new();
        prof.insert("name".into(), "\"true\"".into());
        prof.insert("chatPalette".into(), "[\"CCB<=75 【目星】\"]".into());
        prof.insert(
            "faces".into(),
            "[{ label = \"笑顔\", icon = \"abc\" }]".into(),
        );
        let cp = parse_character_profile(&prof, "fallback");
        assert_eq!(cp.name, "true");
        assert_eq!(cp.chat_palette, vec!["CCB<=75 【目星】"]);
        assert_eq!(cp.emotions.len(), 1);
        assert_eq!(cp.emotions[0].label, "笑顔");
    }
}
