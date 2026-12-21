//! Room ZIP creation and cross-instance account migration (`emporter`).

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write as IoWrite};

use carte::{
    BINDING_LOBBY_LOG_PREFIX, BINDING_LOBBY_ROOMDATA, BINDING_SCENE_EPHEMERAL,
    BINDING_SCENE_LOG_PREFIX, BINDING_SCENE_TABLETOP, RESOURCE_SECTIONS, UserId,
};
use serde::Serialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::OrfevreError;
pub use crate::emporter_html::{
    ExportMessageTomlInput, ExportSceneTomlInput, ExportSceneTomlTab, ExportedHtmlMessage,
    ExportedHtmlScene, ExportedHtmlTab, StandaloneHtmlExportRequest, export_scene_toml,
    export_standalone_html, serialize_message_toml,
};

const MAX_ROOM_ZIP_ENTRY_BYTES: usize = 64 * 1024 * 1024;
const MAX_ROOM_ZIP_TOTAL_BYTES: usize = 256 * 1024 * 1024;

#[derive(Serialize)]
struct DefaultStateZipToml {
    address: &'static str,
    entries: BTreeMap<String, String>,
}

/// Builds an uncompressed (`Stored`) default room ZIP ready for `POST /maitre-d/import-room`.
///
/// Includes `manifests/00000000.toml` (with `owner` granted `0b0111` / `0b11111111`,
/// `argenterie.lobby.roomdata`, `argenterie.scene.tabletop`, `argenterie.scene.log.シーン`,
/// `argenterie.lobby.log.雑談`, `argenterie.lobby.log.情報`, and `argenterie.scene.ephemeral`),
/// `states/0000000000000001.toml` (initial `roomdata` with canonical `extensions` `TinId` array),
/// and `states/0000000000000002.toml` (initial empty lobby tabletop).
pub fn build_default_room_zip(
    owner: UserId,
    room_name: &str,
    extensions: &[String],
) -> Result<Vec<u8>, OrfevreError> {
    let owner_hex = owner.to_hex();
    let manifest0 = format!(
        r#"[room.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[room.postmask]
default = 0b00001111
"{owner_hex}" = 0b11111111

[[state]]
binding = "{BINDING_LOBBY_ROOMDATA}"
ptr = 1

[state.auth]
default = 0b0100
"{owner_hex}" = 0b0111

[[state]]
binding = "{BINDING_SCENE_TABLETOP}"
ptr = 2

[state.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[[channel]]
binding = "{BINDING_SCENE_LOG_PREFIX}シーン"
ptr = 1

[channel.auth]
default = 0b0110

[[channel]]
binding = "{BINDING_LOBBY_LOG_PREFIX}雑談"
ptr = 2

[channel.auth]
default = 0b0110

[[channel]]
binding = "{BINDING_LOBBY_LOG_PREFIX}情報"
ptr = 3

[channel.auth]
default = 0b0110

[[ephemeral]]
binding = "{BINDING_SCENE_EPHEMERAL}"
ptr = 1

[ephemeral.auth]
default = 0b0110
"#
    );

    let mut roomdata_entries = BTreeMap::new();
    if !room_name.trim().is_empty() {
        roomdata_entries.insert(
            "name".to_string(),
            toml::Value::String(room_name.to_string()).to_string(),
        );
    }
    let ext_array = toml::Value::Array(
        extensions
            .iter()
            .map(|e| toml::Value::String(e.clone()))
            .collect(),
    );
    roomdata_entries.insert("extensions".to_string(), ext_array.to_string());
    let roomdata_toml = toml::to_string(&DefaultStateZipToml {
        address: "0000000000000001",
        entries: roomdata_entries,
    })?;

    let mut tabletop_entries = BTreeMap::new();
    tabletop_entries.insert(
        format!("argenterie.meta.users.{owner_hex}"),
        "true".to_string(),
    );
    let tabletop_toml = toml::to_string(&DefaultStateZipToml {
        address: "0000000000000002",
        entries: tabletop_entries,
    })?;

    let mut cursor = Cursor::new(Vec::new());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    {
        let mut zw = ZipWriter::new(&mut cursor);

        zw.start_file("manifests/00000000.toml", options)?;
        zw.write_all(manifest0.as_bytes())?;

        zw.start_file("states/0000000000000001.toml", options)?;
        zw.write_all(roomdata_toml.as_bytes())?;

        zw.start_file("states/0000000000000002.toml", options)?;
        zw.write_all(tabletop_toml.as_bytes())?;

        zw.finish()?;
    }

    Ok(cursor.into_inner())
}

fn decode_zip_utf8(bytes: Vec<u8>, name: &str) -> Result<String, OrfevreError> {
    String::from_utf8(bytes).map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))
}

fn read_zip_bytes_capped<R: Read>(
    mut file: R,
    declared_size: u64,
    total_read: &mut usize,
    name: &str,
) -> Result<Vec<u8>, OrfevreError> {
    if declared_size > MAX_ROOM_ZIP_ENTRY_BYTES as u64 {
        return Err(OrfevreError::InvalidInput(format!(
            "ZIP entry '{name}' exceeds size limit"
        )));
    }
    let mut buf = Vec::new();
    file.by_ref()
        .take((MAX_ROOM_ZIP_ENTRY_BYTES + 1) as u64)
        .read_to_end(&mut buf)?;
    if buf.len() > MAX_ROOM_ZIP_ENTRY_BYTES {
        return Err(OrfevreError::InvalidInput(format!(
            "ZIP entry '{name}' exceeds size limit"
        )));
    }
    *total_read = total_read
        .checked_add(buf.len())
        .ok_or_else(|| OrfevreError::InvalidInput("ZIP archive total size overflow".into()))?;
    if *total_read > MAX_ROOM_ZIP_TOTAL_BYTES {
        return Err(OrfevreError::InvalidInput(
            "ZIP archive exceeds total size limit".into(),
        ));
    }
    Ok(buf)
}

fn collect_auth_table_user_ids(tbl: &toml::map::Map<String, toml::Value>, out: &mut Vec<UserId>) {
    for key in tbl.keys() {
        if key != "default"
            && let Ok(uid) = key.parse::<UserId>()
        {
            out.push(uid);
        }
    }
}

fn collect_manifest_user_ids(val: &toml::Value) -> Vec<UserId> {
    let mut out = Vec::new();
    let Some(root) = val.as_table() else {
        return out;
    };
    if let Some(room) = root.get("room").and_then(toml::Value::as_table) {
        if let Some(auth) = room.get("auth").and_then(toml::Value::as_table) {
            collect_auth_table_user_ids(auth, &mut out);
        }
        if let Some(postmask) = room.get("postmask").and_then(toml::Value::as_table) {
            collect_auth_table_user_ids(postmask, &mut out);
        }
    }
    if let Some(meta) = root.get("meta").and_then(toml::Value::as_table)
        && let Some(auth) = meta.get("auth").and_then(toml::Value::as_table)
    {
        collect_auth_table_user_ids(auth, &mut out);
    }
    for section in RESOURCE_SECTIONS {
        if let Some(arr) = root.get(section).and_then(toml::Value::as_array) {
            for item in arr {
                if let Some(auth) = item
                    .as_table()
                    .and_then(|t| t.get("auth"))
                    .and_then(toml::Value::as_table)
                {
                    collect_auth_table_user_ids(auth, &mut out);
                }
            }
        }
    }
    out
}

/// Inspects a room/backup ZIP archive and returns `old_user_id_hex -> dispname` from
/// `account.toml`, supplemented by any 32-hex `UserId` keys present in `manifests/*.toml`
/// (and `channels/*.toml` `account_id` fields) not listed in `account.toml`.
pub fn inspect_room_zip_accounts(
    zip_bytes: &[u8],
) -> Result<BTreeMap<String, String>, OrfevreError> {
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))?;
    let mut accounts = BTreeMap::new();
    let mut discovered_ids = Vec::new();
    let mut total_read = 0usize;

    for idx in 0..archive.len() {
        let file = archive.by_index(idx)?;
        let name = file.name().to_string();
        if file.is_dir() || name.ends_with('/') {
            continue;
        }
        let declared_size = file.size();

        if name == "account.toml" {
            let bytes = read_zip_bytes_capped(file, declared_size, &mut total_read, &name)?;
            let text = String::from_utf8(bytes)
                .map_err(|e| OrfevreError::InvalidToml(format!("account.toml UTF-8: {e}")))?;
            let parsed: BTreeMap<String, String> = toml::from_str(&text)?;
            for (k, v) in parsed {
                if let Ok(uid) = k.parse::<UserId>() {
                    accounts.insert(uid.to_hex(), v);
                } else {
                    accounts.insert(k, v);
                }
            }
        } else if name.starts_with("manifests/") && name.ends_with(".toml") {
            let bytes = read_zip_bytes_capped(file, declared_size, &mut total_read, &name)?;
            let text = String::from_utf8(bytes)
                .map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))?;
            let val: toml::Value = toml::from_str(&text)?;
            discovered_ids.extend(collect_manifest_user_ids(&val));
        } else if name.starts_with("channels/") && name.ends_with(".toml") {
            let bytes = read_zip_bytes_capped(file, declared_size, &mut total_read, &name)?;
            let text = String::from_utf8(bytes)
                .map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))?;
            let val: toml::Value = toml::from_str(&text)?;
            if let Some(msgs) = val.get("messages").and_then(toml::Value::as_array) {
                for msg in msgs {
                    if let Some(raw_id) = msg
                        .as_table()
                        .and_then(|t| t.get("account_id"))
                        .and_then(toml::Value::as_str)
                        && let Ok(uid) = raw_id.parse::<UserId>()
                    {
                        discovered_ids.push(uid);
                    }
                }
            }
        }
    }

    for uid in discovered_ids {
        let hex = uid.to_hex();
        accounts.entry(hex.clone()).or_insert(hex);
    }

    Ok(accounts)
}

#[derive(Clone)]
enum RemapAction {
    Remove,
    Replace(String),
}

fn rewrite_perm_table(
    tbl: &mut toml::map::Map<String, toml::Value>,
    mapping: &BTreeMap<String, RemapAction>,
    is_postmask: bool,
) {
    let old_entries: Vec<(String, toml::Value)> = std::mem::take(tbl).into_iter().collect();
    for (k, v) in old_entries {
        if k == "default" {
            tbl.insert(k, v);
            continue;
        }
        let Some(uid) = k.parse::<UserId>().ok() else {
            tbl.insert(k, v);
            continue;
        };
        let old_hex = uid.to_hex();
        let target_key = match mapping.get(&old_hex) {
            Some(RemapAction::Remove) => continue,
            Some(RemapAction::Replace(new_hex)) => new_hex.clone(),
            None => old_hex,
        };
        match (
            tbl.get(&target_key).and_then(toml::Value::as_integer),
            v.as_integer(),
        ) {
            (Some(existing), Some(incoming)) => {
                let merged = if is_postmask {
                    (existing | incoming) & 0xff
                } else {
                    (existing | incoming) & 0b0111
                };
                tbl.insert(target_key, toml::Value::Integer(merged));
            }
            _ => {
                tbl.insert(target_key, v);
            }
        }
    }
}

fn rewrite_manifest_toml(
    raw: &str,
    mapping: &BTreeMap<String, RemapAction>,
    ensure_owner: Option<UserId>,
    is_root_manifest: bool,
) -> Result<String, OrfevreError> {
    let mut val: toml::Value = toml::from_str(raw)?;
    let root = val
        .as_table_mut()
        .ok_or_else(|| OrfevreError::InvalidToml("manifest root must be a table".into()))?;

    if let Some(room) = root.get_mut("room").and_then(toml::Value::as_table_mut) {
        if let Some(auth) = room.get_mut("auth").and_then(toml::Value::as_table_mut) {
            rewrite_perm_table(auth, mapping, false);
            if is_root_manifest && let Some(uid) = ensure_owner {
                auth.insert(uid.to_hex(), toml::Value::Integer(0b0111));
            }
        }
        if let Some(postmask) = room.get_mut("postmask").and_then(toml::Value::as_table_mut) {
            rewrite_perm_table(postmask, mapping, true);
            if is_root_manifest && let Some(uid) = ensure_owner {
                postmask.insert(uid.to_hex(), toml::Value::Integer(0b1111_1111));
            }
        }
    }

    if let Some(meta) = root.get_mut("meta").and_then(toml::Value::as_table_mut)
        && let Some(auth) = meta.get_mut("auth").and_then(toml::Value::as_table_mut)
    {
        rewrite_perm_table(auth, mapping, false);
    }

    for section in RESOURCE_SECTIONS {
        if let Some(arr) = root.get_mut(section).and_then(toml::Value::as_array_mut) {
            for item in arr {
                if let Some(auth) = item
                    .as_table_mut()
                    .and_then(|t| t.get_mut("auth"))
                    .and_then(toml::Value::as_table_mut)
                {
                    rewrite_perm_table(auth, mapping, false);
                }
            }
        }
    }

    Ok(toml::to_string(&val)?)
}

fn rewrite_channel_toml(
    raw: &str,
    mapping: &BTreeMap<String, RemapAction>,
) -> Result<String, OrfevreError> {
    let mut val: toml::Value = toml::from_str(raw)?;
    if let Some(msgs) = val.get_mut("messages").and_then(toml::Value::as_array_mut) {
        for msg in msgs {
            let Some(msg_tbl) = msg.as_table_mut() else {
                continue;
            };
            let Some(raw_id) = msg_tbl.get("account_id").and_then(toml::Value::as_str) else {
                continue;
            };
            let Ok(uid) = raw_id.parse::<UserId>() else {
                continue;
            };
            match mapping.get(&uid.to_hex()) {
                Some(RemapAction::Remove) => {
                    msg_tbl.remove("account_id");
                }
                Some(RemapAction::Replace(new_hex)) => {
                    msg_tbl.insert(
                        "account_id".to_string(),
                        toml::Value::String(new_hex.clone()),
                    );
                }
                None => {}
            }
        }
    }
    Ok(toml::to_string(&val)?)
}

fn rewrite_state_toml(
    raw: &str,
    mapping: &BTreeMap<String, RemapAction>,
) -> Result<String, OrfevreError> {
    let mut val: toml::Value = toml::from_str(raw)?;
    if let Some(entries) = val.get_mut("entries").and_then(toml::Value::as_table_mut) {
        let old_entries: Vec<(String, toml::Value)> = std::mem::take(entries).into_iter().collect();
        for (k, v) in old_entries {
            if let Some(raw_uid) = k.strip_prefix("argenterie.meta.users.")
                && let Ok(uid) = raw_uid.parse::<UserId>()
            {
                let old_hex = uid.to_hex();
                match mapping.get(&old_hex) {
                    Some(RemapAction::Remove) => continue,
                    Some(RemapAction::Replace(new_hex)) => {
                        entries.insert(format!("argenterie.meta.users.{new_hex}"), v);
                        continue;
                    }
                    None => {}
                }
            }
            entries.insert(k, v);
        }
    }
    Ok(toml::to_string(&val)?)
}

fn rewrite_account_toml(
    raw: &str,
    mapping: &BTreeMap<String, RemapAction>,
) -> Result<String, OrfevreError> {
    let parsed: BTreeMap<String, String> = toml::from_str(raw)?;
    let mut out = BTreeMap::new();
    for (k, dispname) in parsed {
        if let Ok(uid) = k.parse::<UserId>() {
            let old_hex = uid.to_hex();
            match mapping.get(&old_hex) {
                Some(RemapAction::Remove) => continue,
                Some(RemapAction::Replace(new_hex)) => {
                    out.entry(new_hex.clone()).or_insert(dispname);
                }
                None => {
                    out.entry(old_hex).or_insert(dispname);
                }
            }
        } else {
            out.entry(k).or_insert(dispname);
        }
    }
    Ok(toml::to_string(&out)?)
}

/// Rewrites `manifests/*.toml` (keys in `[room.auth]`, `[room.postmask]`, `[meta.auth]`,
/// `[state.auth]`, `[channel.auth]`), `channels/*.toml` (`account_id` fields), and
/// `account.toml` in a room ZIP archive according to `mapping` (`old_user_id_hex -> new_user_id_hex`,
/// or `""` to remove a user's key).
///
/// When `ensure_owner` is `Some(uid)`, guarantees `manifests/00000000.toml` grants
/// `uid = 0b0111` in `[room.auth]` and `uid = 0b11111111` in `[room.postmask]`.
/// Outputs an uncompressed (`Stored`) ZIP archive.
pub fn remap_room_zip_accounts(
    zip_bytes: &[u8],
    mapping: &BTreeMap<String, String>,
    ensure_owner: Option<UserId>,
) -> Result<Vec<u8>, OrfevreError> {
    let mut normalized_mapping = BTreeMap::new();
    for (old_raw, new_raw) in mapping {
        let old_uid: UserId = old_raw.trim().parse()?;
        let new_trimmed = new_raw.trim();
        let action = if new_trimmed.is_empty() {
            RemapAction::Remove
        } else {
            let new_uid: UserId = new_trimmed.parse()?;
            RemapAction::Replace(new_uid.to_hex())
        };
        normalized_mapping.insert(old_uid.to_hex(), action);
    }

    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))?;
    let mut cursor = Cursor::new(Vec::new());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut total_read = 0usize;
    let mut saw_root_manifest = false;

    {
        let mut zw = ZipWriter::new(&mut cursor);

        for idx in 0..archive.len() {
            let file = archive.by_index(idx)?;
            let name = file.name().to_string();
            if file.is_dir() || name.ends_with('/') {
                continue;
            }
            let declared_size = file.size();
            let raw_bytes = read_zip_bytes_capped(file, declared_size, &mut total_read, &name)?;
            let out_bytes: Vec<u8> = if name.starts_with("manifests/") && name.ends_with(".toml") {
                let raw_str = decode_zip_utf8(raw_bytes, &name)?;
                let is_root = name == "manifests/00000000.toml";
                if is_root {
                    saw_root_manifest = true;
                }
                rewrite_manifest_toml(&raw_str, &normalized_mapping, ensure_owner, is_root)?
                    .into_bytes()
            } else if name.starts_with("channels/") && name.ends_with(".toml") {
                let raw_str = decode_zip_utf8(raw_bytes, &name)?;
                rewrite_channel_toml(&raw_str, &normalized_mapping)?.into_bytes()
            } else if name.starts_with("states/") && name.ends_with(".toml") {
                let raw_str = decode_zip_utf8(raw_bytes, &name)?;
                rewrite_state_toml(&raw_str, &normalized_mapping)?.into_bytes()
            } else if name == "account.toml" {
                let raw_str = decode_zip_utf8(raw_bytes, &name)?;
                rewrite_account_toml(&raw_str, &normalized_mapping)?.into_bytes()
            } else {
                raw_bytes
            };
            zw.start_file(&name, options)?;
            zw.write_all(&out_bytes)?;
        }

        if ensure_owner.is_some() && !saw_root_manifest {
            return Err(OrfevreError::InvalidInput(
                "missing manifests/00000000.toml".into(),
            ));
        }

        zw.finish()?;
    }

    Ok(cursor.into_inner())
}
