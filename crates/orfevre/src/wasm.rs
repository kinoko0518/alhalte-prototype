//! `wasm-bindgen` FFI bindings exposing `orfevre` modules to JavaScript/TypeScript.

use std::collections::{BTreeMap, HashSet};

use alhalte_core::{Address64, UserId};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::OrfevreError;
use crate::carte::{GenerastNode, flatten_toml_leaves, unflatten_toml_leaves};
use crate::cuisinier::{from_json, render_html, render_nodes_html};
use crate::emporter::{
    CharacterExport, RoomExportInput, SceneExportInput, build_default_room_zip, export_room_html,
    export_scene_html, inspect_room_zip_accounts, remap_room_zip_accounts,
};
use crate::exotique::convert_ccfolia_character;
use crate::garcon::{ChannelCache, RawChannelMessage, ResolvedMessage};
use crate::hotesse::{SceneInput, build_metro_graph};

fn to_js_err(err: OrfevreError) -> JsValue {
    JsValue::from_str(&err.to_string())
}

/// Renders a `Generast` AST JSON string (single node or array of nodes) into safe HTML.
#[wasm_bindgen]
pub fn render_generast_html(ast_json: &str) -> Result<String, JsValue> {
    let trimmed = ast_json.trim_start();
    if trimmed.starts_with('[') {
        let nodes: Vec<GenerastNode> = serde_json::from_str(ast_json)
            .map_err(OrfevreError::from)
            .map_err(to_js_err)?;
        Ok(render_nodes_html(&nodes))
    } else {
        let node = from_json(ast_json).map_err(to_js_err)?;
        Ok(render_html(&node))
    }
}

/// Computes a `MetroGraph` from a JSON array of [`SceneInput`]s and returns it as JSON.
#[wasm_bindgen]
pub fn build_metro_graph_json(scenes_json: &str) -> Result<String, JsValue> {
    let scenes: Vec<SceneInput> = serde_json::from_str(scenes_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    let graph = build_metro_graph(&scenes);
    serde_json::to_string(&graph)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)
}

/// Converts a CCFOLIA character JSON string into a JSON-serialized [`CcfoliaCharacterOutput`].
#[wasm_bindgen]
pub fn convert_ccfolia_character_json(ccfolia_json: &str) -> Result<String, JsValue> {
    let out = convert_ccfolia_character(ccfolia_json).map_err(to_js_err)?;
    serde_json::to_string(&out)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)
}

/// Builds an uncompressed (`Stored`) default room ZIP ready for `POST /maitre-d/import-room`.
#[wasm_bindgen]
pub fn build_default_room_zip_bytes(owner_hex: &str, room_name: &str) -> Result<Vec<u8>, JsValue> {
    let owner: UserId = owner_hex
        .trim()
        .parse()
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    build_default_room_zip(owner, room_name).map_err(to_js_err)
}

/// Inspects a room/backup ZIP archive and returns a JSON map `old_user_id_hex -> dispname`.
#[wasm_bindgen]
pub fn inspect_room_zip_accounts_json(zip_bytes: &[u8]) -> Result<String, JsValue> {
    let accounts = inspect_room_zip_accounts(zip_bytes).map_err(to_js_err)?;
    serde_json::to_string(&accounts)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)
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
    let mapping: BTreeMap<String, String> = serde_json::from_str(mapping_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    let ensure_owner = match ensure_owner_hex
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(
            raw.parse::<UserId>()
                .map_err(OrfevreError::from)
                .map_err(to_js_err)?,
        ),
        None => None,
    };
    remap_room_zip_accounts(zip_bytes, &mapping, ensure_owner).map_err(to_js_err)
}

/// Flattens a TOML string into a JSON object mapping dotted leaf keys to TOML value strings.
#[wasm_bindgen]
pub fn flatten_toml_json(toml_str: &str) -> Result<String, JsValue> {
    let leaves = flatten_toml_leaves(toml_str).map_err(to_js_err)?;
    let mut as_strings = BTreeMap::new();
    for (k, bytes) in leaves {
        let s = String::from_utf8(bytes).map_err(|e| {
            to_js_err(OrfevreError::InvalidToml(format!(
                "leaf '{k}' is not valid UTF-8: {e}"
            )))
        })?;
        as_strings.insert(k, s);
    }
    serde_json::to_string(&as_strings)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TomlLeafValueInput {
    Str(String),
    Bytes(Vec<u8>),
}

/// Reconstructs a TOML document from a JSON object mapping dotted leaf keys to TOML value
/// strings or byte arrays.
#[wasm_bindgen]
pub fn unflatten_toml_json(entries_json: &str) -> Result<String, JsValue> {
    let raw: BTreeMap<String, TomlLeafValueInput> = serde_json::from_str(entries_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    let entries: BTreeMap<String, Vec<u8>> = raw
        .into_iter()
        .map(|(k, v)| match v {
            TomlLeafValueInput::Str(s) => (k, s.into_bytes()),
            TomlLeafValueInput::Bytes(b) => (k, b),
        })
        .collect();
    unflatten_toml_leaves(&entries).map_err(to_js_err)
}

/// Exports a single scene JSON + character roster JSON to standalone HTML.
#[wasm_bindgen]
pub fn export_scene_html_json(scene_json: &str, characters_json: &str) -> Result<String, JsValue> {
    let scene: SceneExportInput = serde_json::from_str(scene_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    let characters: Vec<CharacterExport> = serde_json::from_str(characters_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    export_scene_html(&scene, &characters).map_err(to_js_err)
}

/// Exports an entire room JSON to standalone HTML with scene metro SVG and tab switcher.
#[wasm_bindgen]
pub fn export_room_html_json(room_json: &str) -> Result<String, JsValue> {
    let room: RoomExportInput = serde_json::from_str(room_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    export_room_html(&room).map_err(to_js_err)
}

#[derive(Deserialize)]
struct LockSnapshotEntry {
    address: Address64,
    snap: u64,
    entries: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LocksInput {
    List(Vec<LockSnapshotEntry>),
    Map(BTreeMap<String, BTreeMap<String, String>>),
}

#[derive(Serialize)]
struct ReconcileOutput {
    local_head_seq: u32,
    resolved_cache: String,
    messages: Vec<ResolvedMessage>,
}

/// Resolves raw channel messages, lock snapshots, and channel owner IDs into an
/// `OverwrapMap`-resolved JSON payload and combined TOML cache.
#[wasm_bindgen]
pub fn reconcile_channel_messages_json(
    messages_json: &str,
    locks_json: &str,
    owners_json: &str,
) -> Result<String, JsValue> {
    let messages: Vec<RawChannelMessage> = serde_json::from_str(messages_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    let locks_input: LocksInput = serde_json::from_str(locks_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;
    let owners: HashSet<UserId> = serde_json::from_str(owners_json)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)?;

    let mut resolved_locks = BTreeMap::new();
    match locks_input {
        LocksInput::List(items) => {
            for item in items {
                resolved_locks.insert((item.address, item.snap), item.entries);
            }
        }
        LocksInput::Map(map) => {
            for (composite_key, entries) in map {
                let Some((addr_str, snap_str)) = composite_key.split_once(':') else {
                    return Err(to_js_err(OrfevreError::InvalidInput(format!(
                        "lock key '{composite_key}' must be '<16hex>:<snap_u64>'"
                    ))));
                };
                let addr: Address64 = addr_str
                    .parse()
                    .map_err(OrfevreError::from)
                    .map_err(to_js_err)?;
                let snap: u64 = snap_str.parse().map_err(|_| {
                    to_js_err(OrfevreError::InvalidInput(format!(
                        "invalid snap id '{snap_str}'"
                    )))
                })?;
                resolved_locks.insert((addr, snap), entries);
            }
        }
    }

    let mut cache = ChannelCache::new();
    let resolved = cache
        .ingest_messages(&messages, &resolved_locks, &owners)
        .map_err(to_js_err)?;

    let out = ReconcileOutput {
        local_head_seq: cache.local_head_seq(),
        resolved_cache: cache.resolved_cache().to_string(),
        messages: resolved,
    };
    serde_json::to_string(&out)
        .map_err(OrfevreError::from)
        .map_err(to_js_err)
}
