//! `wasm-bindgen` FFI bindings exposing `carte` and `orfevre` modules to JavaScript/TypeScript.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

use apporter::convert_ccfolia_character;
use carte::{
    GenerastNode, ManifestSerializeInput, PermBits, PostMask, RawCatchupMessage, RoomMeta,
    SpeakerLockTarget, UserId, build_tabletop_replace_diff, build_world_from_locks,
    decode_toml_leaf_to_json, encode_toml_leaf_from_json, flatten_toml_leaves,
    parse_character_profile, parse_character_status, parse_manifest_view, parse_room_meta,
    parse_tabletop, resolve_character_status_snapshot_keys, resolve_overwrap_timeline,
    serialize_manifest_view, serialize_room_meta, unflatten_toml_leaves,
};
use wasm_bindgen::prelude::*;

use crate::cuisinier::{from_json, render_html, render_nodes_html};
use crate::emporter::{
    ExportMessageTomlInput, ExportSceneTomlInput, StandaloneHtmlExportRequest,
    build_default_room_zip, export_scene_toml, export_standalone_html, inspect_room_zip_accounts,
    remap_room_zip_accounts, serialize_message_toml,
};
use crate::hotesse::{SceneInput, build_metro_graph};

fn to_js_err(err: impl Display) -> JsValue {
    JsValue::from_str(&err.to_string())
}

fn to_js_val<T: serde::Serialize>(value: &T) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    value.serialize(&serializer).map_err(to_js_err)
}

fn from_js_val<T: serde::de::DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(to_js_err)
}

/// Evaluates effective `c-auth` permission bits against an 8-bit `postmask` (pure primitive FFI).
#[wasm_bindgen]
pub fn eval_c_auth_bits(c_bits: u8, postmask: u8) -> u8 {
    let c = PermBits::from_raw(c_bits & 0b0111);
    let pm = PostMask::from_raw(postmask);
    pm.apply(c).bits()
}

/// Parses a manifest TOML body into a structured client-facing `ParsedManifestView` via `carte::manifest`.
#[wasm_bindgen]
pub fn parse_manifest_val(
    manifest_id_raw: &str,
    body: &str,
    timestamp: f64,
) -> Result<JsValue, JsValue> {
    let ts = if timestamp.is_finite() {
        timestamp as i64
    } else {
        0
    };
    to_js_val(&parse_manifest_view(manifest_id_raw, body, ts))
}

/// Serializes a client-facing manifest object into canonical TOML via `carte::manifest`.
#[wasm_bindgen]
pub fn serialize_manifest_val(manifest_val: JsValue) -> Result<String, JsValue> {
    let input: ManifestSerializeInput = from_js_val(manifest_val)?;
    serialize_manifest_view(&input).map_err(to_js_err)
}

/// Encodes a JS value into a canonical TOML leaf literal string.
#[wasm_bindgen]
pub fn encode_toml_leaf(val: JsValue) -> Result<String, JsValue> {
    let json_val: serde_json::Value = from_js_val(val)?;
    encode_toml_leaf_from_json(&json_val).map_err(to_js_err)
}

/// Decodes a canonical TOML leaf literal string into a JS value.
#[wasm_bindgen]
pub fn decode_toml_leaf(raw: &str) -> Result<JsValue, JsValue> {
    let json_val = decode_toml_leaf_to_json(raw).map_err(to_js_err)?;
    to_js_val(&json_val)
}

/// Parses canonical `room_meta` TOML into `{ name, thumbnail? }`.
#[wasm_bindgen]
pub fn parse_room_meta_val(raw: &str) -> Result<JsValue, JsValue> {
    let meta = parse_room_meta(raw).map_err(to_js_err)?;
    to_js_val(&meta)
}

/// Serializes `{ name, thumbnail? }` into canonical `room_meta` TOML.
#[wasm_bindgen]
pub fn serialize_room_meta_val(meta_val: JsValue) -> Result<String, JsValue> {
    let meta: RoomMeta = from_js_val(meta_val)?;
    serialize_room_meta(&meta).map_err(to_js_err)
}

/// Parses canonical `argenterie.scene.tabletop` KV entries into a structured tabletop object.
#[wasm_bindgen]
pub fn parse_tabletop_val(entries_val: JsValue) -> Result<JsValue, JsValue> {
    let entries: BTreeMap<String, String> = from_js_val(entries_val)?;
    to_js_val(&parse_tabletop(&entries))
}

/// Computes minimal `{ set, deleteKeys }` diff for replacing tabletop data entries.
#[wasm_bindgen]
pub fn build_tabletop_replace_diff_val(
    current_val: JsValue,
    source_val: JsValue,
) -> Result<JsValue, JsValue> {
    let current: BTreeMap<String, String> = from_js_val(current_val)?;
    let source: BTreeMap<String, String> = from_js_val(source_val)?;
    to_js_val(&build_tabletop_replace_diff(&current, &source))
}

/// Parses canonical `argenterie.character.profile` KV entries.
#[wasm_bindgen]
pub fn parse_character_profile_val(
    entries_val: JsValue,
    fallback_name: &str,
) -> Result<JsValue, JsValue> {
    let entries: BTreeMap<String, String> = from_js_val(entries_val)?;
    to_js_val(&parse_character_profile(&entries, fallback_name))
}

/// Parses canonical `argenterie.character.status` KV entries.
#[wasm_bindgen]
pub fn parse_character_status_val(entries_val: JsValue) -> Result<JsValue, JsValue> {
    let entries: BTreeMap<String, String> = from_js_val(entries_val)?;
    to_js_val(&parse_character_status(&entries))
}

/// Resolves OverwrapMap (`Normal`/`Insert`/`Edit`/`Delete`) on raw catchup messages.
#[wasm_bindgen]
pub fn resolve_overwrap_timeline_val(
    raw_items_val: JsValue,
    channel_owner_ids_val: JsValue,
    is_room_owner: bool,
) -> Result<JsValue, JsValue> {
    let raw_items: Vec<RawCatchupMessage> = from_js_val(raw_items_val)?;
    let owners: BTreeSet<String> = from_js_val(channel_owner_ids_val)?;
    to_js_val(&resolve_overwrap_timeline(
        &raw_items,
        &owners,
        is_room_owner,
    ))
}

/// Maps Jargon-declared status/parameter keys to canonical state leaf keys.
#[wasm_bindgen]
pub fn resolve_character_status_snapshot_keys_val(
    declared_keys_val: JsValue,
    char_manifest_id: &str,
    all_status_keys_val: JsValue,
) -> Result<JsValue, JsValue> {
    let declared: Vec<String> = from_js_val(declared_keys_val)?;
    let all_keys: Vec<String> = from_js_val(all_status_keys_val)?;
    to_js_val(&resolve_character_status_snapshot_keys(
        &declared,
        char_manifest_id,
        &all_keys,
    ))
}

/// Projects locked state snapshots into a Jargon `world` map and denial lists.
#[wasm_bindgen]
pub fn build_world_from_locks_val(
    locks_val: JsValue,
    speaker_val: JsValue,
    denied_addrs_val: JsValue,
) -> Result<JsValue, JsValue> {
    let locks: BTreeMap<String, BTreeMap<String, String>> = from_js_val(locks_val)?;
    let speaker: Option<SpeakerLockTarget> = if speaker_val.is_null() || speaker_val.is_undefined()
    {
        None
    } else {
        Some(from_js_val(speaker_val)?)
    };
    let denied: BTreeSet<String> = if denied_addrs_val.is_null() || denied_addrs_val.is_undefined()
    {
        BTreeSet::new()
    } else {
        from_js_val(denied_addrs_val)?
    };
    to_js_val(&build_world_from_locks(&locks, speaker.as_ref(), &denied))
}

/// Renders a `Generast` AST JSON string (single node or array of nodes) into safe HTML.
#[wasm_bindgen]
pub fn render_generast_html(ast_json: &str) -> Result<String, JsValue> {
    if ast_json.trim_start().starts_with('[') {
        let nodes: Vec<GenerastNode> = serde_json::from_str(ast_json).map_err(to_js_err)?;
        Ok(render_nodes_html(&nodes))
    } else {
        let node = from_json(ast_json).map_err(to_js_err)?;
        Ok(render_html(&node))
    }
}

/// Renders a `Generast` AST JS value (array of nodes) directly into safe HTML.
#[wasm_bindgen]
pub fn render_generast_nodes_val(nodes_val: JsValue) -> Result<String, JsValue> {
    let nodes: Vec<GenerastNode> = from_js_val(nodes_val)?;
    Ok(render_nodes_html(&nodes))
}

/// Computes a `MetroGraph` from a JSON array of [`SceneInput`]s and returns it as JSON.
#[wasm_bindgen]
pub fn build_metro_graph_json(scenes_json: &str) -> Result<String, JsValue> {
    let scenes: Vec<SceneInput> = serde_json::from_str(scenes_json).map_err(to_js_err)?;
    serde_json::to_string(&build_metro_graph(&scenes)).map_err(to_js_err)
}

/// Converts a CCFOLIA character JSON string into a JSON-serialized [`CcfoliaCharacterOutput`].
#[wasm_bindgen]
pub fn convert_ccfolia_character_json(ccfolia_json: &str) -> Result<String, JsValue> {
    let out = convert_ccfolia_character(ccfolia_json).map_err(to_js_err)?;
    serde_json::to_string(&out).map_err(to_js_err)
}

/// Renders a standalone Argenterie-styled HTML log document.
#[wasm_bindgen]
pub fn export_standalone_html_val(req_val: JsValue) -> Result<String, JsValue> {
    let req: StandaloneHtmlExportRequest = from_js_val(req_val)?;
    Ok(export_standalone_html(&req))
}

/// Serializes a single resolved message into a canonical `[message]` TOML block.
#[wasm_bindgen]
pub fn serialize_message_toml_val(msg_val: JsValue) -> Result<String, JsValue> {
    let msg: ExportMessageTomlInput = from_js_val(msg_val)?;
    serialize_message_toml(&msg).map_err(to_js_err)
}

/// Serializes a single scene's resolved messages into a canonical `[scene]` TOML document.
#[wasm_bindgen]
pub fn export_scene_toml_val(scene_val: JsValue) -> Result<String, JsValue> {
    let scene: ExportSceneTomlInput = from_js_val(scene_val)?;
    export_scene_toml(&scene).map_err(to_js_err)
}

/// Builds an uncompressed (`Stored`) default room ZIP ready for `POST /maitre-d/import-room`.
#[wasm_bindgen]
pub fn build_default_room_zip_bytes(
    owner_hex: &str,
    room_name: &str,
    extensions_val: JsValue,
) -> Result<Vec<u8>, JsValue> {
    let owner: UserId = owner_hex.trim().parse().map_err(to_js_err)?;
    let extensions: Vec<String> = if extensions_val.is_null() || extensions_val.is_undefined() {
        Vec::new()
    } else {
        from_js_val(extensions_val)?
    };
    build_default_room_zip(owner, room_name, &extensions).map_err(to_js_err)
}

/// Inspects a room/backup ZIP archive and returns a JSON map `old_user_id_hex -> dispname`.
#[wasm_bindgen]
pub fn inspect_room_zip_accounts_json(zip_bytes: &[u8]) -> Result<String, JsValue> {
    let accounts = inspect_room_zip_accounts(zip_bytes).map_err(to_js_err)?;
    serde_json::to_string(&accounts).map_err(to_js_err)
}

/// Remaps user IDs across `manifests/*.toml`, `channels/*.toml`, and `account.toml` in a room
/// ZIP archive (`mapping_json` maps `old_user_id_hex -> new_user_id_hex` or `""` to remove),
/// optionally ensuring `ensure_owner_hex` holds room ownership in manifest 0.
#[wasm_bindgen]
pub fn remap_room_zip_accounts_bytes(
    zip_bytes: &[u8],
    mapping_json: &str,
    ensure_owner_hex: Option<String>,
) -> Result<Vec<u8>, JsValue> {
    let mapping: BTreeMap<String, String> =
        serde_json::from_str(mapping_json).map_err(to_js_err)?;
    let ensure_owner = ensure_owner_hex
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse::<UserId>)
        .transpose()
        .map_err(to_js_err)?;
    remap_room_zip_accounts(zip_bytes, &mapping, ensure_owner).map_err(to_js_err)
}

/// Flattens a TOML string into a JSON object mapping dotted leaf keys to TOML value strings.
#[wasm_bindgen]
pub fn flatten_toml_json(toml_str: &str) -> Result<String, JsValue> {
    let leaves = flatten_toml_leaves(toml_str).map_err(to_js_err)?;
    serde_json::to_string(&leaves).map_err(to_js_err)
}

/// Reconstructs a TOML document from a JSON object mapping dotted leaf keys to TOML value strings.
#[wasm_bindgen]
pub fn unflatten_toml_json(entries_json: &str) -> Result<String, JsValue> {
    let entries: BTreeMap<String, String> =
        serde_json::from_str(entries_json).map_err(to_js_err)?;
    unflatten_toml_leaves(&entries).map_err(to_js_err)
}
