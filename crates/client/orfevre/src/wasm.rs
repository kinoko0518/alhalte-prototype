//! Coarse-grained `wasm-bindgen` FFI facade exposing `orfevre` & `apporter` engines to Argenterie.
//!
//! Only 10 coarse-grained operations cross the JS <-> WASM boundary:
//! - OverwrapMap timeline batch resolution (`timeline`)
//! - XSS-safe `Generast` AST -> HTML rendering (`cuisinier`)
//! - Scene DAG -> MetroGraph layout (`hotesse`)
//! - CCFOLIA character import (`apporter`)
//! - Standalone HTML & TOML log export (`emporter`)
//! - Default room ZIP build & cross-instance ZIP account inspection/remapping (`emporter`)

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

use apporter::convert_ccfolia_character;
use carte::UserId;
use wasm_bindgen::prelude::*;

use crate::cuisinier::render_nodes_html;
use crate::emporter::{
    ExportMessageTomlInput, ExportSceneTomlInput, StandaloneHtmlExportRequest,
    build_default_room_zip, export_scene_toml, export_standalone_html, inspect_room_zip_accounts,
    remap_room_zip_accounts, serialize_message_toml,
};
use crate::generast::GenerastNode;
use crate::hotesse::{SceneInput, build_metro_graph};
use crate::timeline::{RawCatchupMessage, resolve_overwrap_timeline};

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
