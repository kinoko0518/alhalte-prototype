//! External VTT format converters for CCFOLIA character JSON, room ZIP archives, and log JSON.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::ApporterError;

/// Converted Argenterie character payloads produced from a CCFOLIA character JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaCharacterOutput {
    /// Character display name.
    pub name: String,
    /// Whether status parameters should be hidden from non-owners.
    pub hide_status: bool,
    /// TOML payload for `argenterie.character.profile` (`[argenterie.character]`,
    /// `[argenterie.profile]`, `[argenterie.chat-palette]`).
    pub profile_toml: String,
    /// TOML payload for `argenterie.character.status` (`[argenterie.status]`,
    /// `[argenterie.parameter]`).
    pub status_toml: String,
}

/// Converted Argenterie scene template extracted from a CCFOLIA room ZIP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaSceneTemplate {
    /// Scene display name.
    pub name: String,
    /// TOML payload for `argenterie.scene.tabletop`.
    pub tabletop_toml: String,
}

/// Converted Argenterie room templates extracted from a CCFOLIA room ZIP archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaRoomTemplate {
    /// Room name.
    pub room_name: String,
    /// TOML payload for `argenterie.lobby.roomdata`.
    pub roomdata_toml: String,
    /// Extracted scene templates.
    pub scenes: Vec<CcfoliaSceneTemplate>,
    /// Extracted screen panel / item definitions as TOML.
    pub panels_toml: String,
    /// Extracted characters converted to Argenterie character schemas.
    pub characters: Vec<CcfoliaCharacterOutput>,
}

/// Single die face outcome inside a CCFOLIA `extend.roll.dices` array.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaDiceResult {
    /// Rolled face value.
    #[serde(default)]
    pub value: i64,
    /// Die kind (e.g. `"normal"`).
    #[serde(default)]
    pub kind: String,
    /// Number of faces on the die.
    #[serde(default)]
    pub faces: i64,
}

/// Dice roll metadata attached to a CCFOLIA log message (`extend.roll`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaRollExtend {
    /// Formatted roll outcome string (e.g. `"(1D100<=50) ＞ 46 ＞ 成功"`).
    #[serde(default)]
    pub result: String,
    /// Individual die results.
    #[serde(default)]
    pub dices: Vec<CcfoliaDiceResult>,
    /// Whether this roll was a secret roll.
    #[serde(default)]
    pub secret: bool,
    /// Whether the roll succeeded.
    #[serde(default)]
    pub success: bool,
    /// Whether the roll failed.
    #[serde(default)]
    pub failure: bool,
    /// Whether the roll was a critical success.
    #[serde(default)]
    pub critical: bool,
    /// Whether the roll was a fumble.
    #[serde(default)]
    pub fumble: bool,
}

impl CcfoliaRollExtend {
    /// Returns the canonical outcome kind label for `frozen_roll` Jargon formatting.
    #[must_use]
    pub fn kind_label(&self) -> &'static str {
        if self.critical {
            "critical"
        } else if self.fumble {
            "fumble"
        } else if self.success {
            "success"
        } else if self.failure {
            "failure"
        } else {
            "normal"
        }
    }
}

/// Extension object attached to a CCFOLIA log message (`extend`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaExtend {
    /// Optional dice roll outcome.
    #[serde(default)]
    pub roll: Option<CcfoliaRollExtend>,
}

/// Single chat log message exported from CCFOLIA JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaLogMessage {
    /// Speaker display name.
    #[serde(default)]
    pub name: String,
    /// Speaker hex color string (e.g. `"#c61f00"`).
    #[serde(default)]
    pub color: String,
    /// Message text body (or dice command).
    #[serde(default)]
    pub text: String,
    /// Message type (e.g. `"text"`).
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Optional extension data such as dice roll outcomes.
    #[serde(default)]
    pub extend: CcfoliaExtend,
    /// Whether this message was edited.
    #[serde(default)]
    pub edited: bool,
    /// CCFOLIA channel identifier.
    #[serde(default)]
    pub channel: String,
    /// Human-readable CCFOLIA channel name.
    #[serde(rename = "channelName", default)]
    pub channel_name: String,
    /// Creation timestamp in UNIX milliseconds.
    #[serde(rename = "createdAt", default)]
    pub created_at: i64,
    /// Last update timestamp in UNIX milliseconds.
    #[serde(rename = "updatedAt", default)]
    pub updated_at: i64,
    /// Optional hash referencing an entry in `images`.
    #[serde(rename = "iconImage", default)]
    pub icon_image: Option<String>,
}

/// Root document of a CCFOLIA exported log JSON file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaLogFile {
    /// Ordered list of log messages.
    #[serde(default)]
    pub messages: Vec<CcfoliaLogMessage>,
    /// Embedded image assets keyed by original CCFOLIA hash (`"data:image/...;base64,..."`).
    #[serde(default)]
    pub images: BTreeMap<String, String>,
}

/// Removes trailing commas before `]` or `}` outside JSON string literals so
/// hand-sliced CCFOLIA log files parse cleanly.
fn strip_json_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if b == b'"' {
            in_string = true;
            out.push(b);
            i += 1;
            continue;
        }

        if b == b',' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b']' || bytes[j] == b'}') {
                i += 1;
                continue;
            }
        }

        out.push(b);
        i += 1;
    }

    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

/// Parses a CCFOLIA log JSON string into a [`CcfoliaLogFile`].
///
/// Tolerates trailing commas produced when manually slicing exported JSON files.
pub fn parse_ccfolia_log_json(raw: &str) -> Result<CcfoliaLogFile, ApporterError> {
    match serde_json::from_str(raw) {
        Ok(parsed) => Ok(parsed),
        Err(_) => {
            let cleaned = strip_json_trailing_commas(raw);
            Ok(serde_json::from_str(&cleaned)?)
        }
    }
}

/// Escapes a field value for the `{{roll|<cmd>|<result>|<flags>}}` frozen-roll Jargon syntax.
#[must_use]
pub fn escape_frozen_roll_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '|' => out.push_str(r"\|"),
            '}' => out.push_str(r"\}"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            other => out.push(other),
        }
    }
    out
}

/// Formats a historical dice roll into the official `frozen_roll` Jargon marker:
/// `{{roll|<escaped_cmd>|<escaped_result>|<kind>[,secret]}}`.
#[must_use]
pub fn format_frozen_roll(cmd: &str, result: &str, kind: &str, secret: bool) -> String {
    let escaped_cmd = escape_frozen_roll_field(cmd.trim());
    let escaped_res = escape_frozen_roll_field(result.trim());
    let flags = if secret {
        format!("{kind},secret")
    } else {
        kind.to_string()
    };
    format!("{{{{roll|{escaped_cmd}|{escaped_res}|{flags}}}}}")
}

/// Renders a [`CcfoliaLogMessage`] body for Alhalte storage, wrapping `extend.roll`
/// into `{{roll|...}}` syntax when `freeze_rolls` is `true`.
#[must_use]
pub fn format_log_message_content(msg: &CcfoliaLogMessage, freeze_rolls: bool) -> String {
    if freeze_rolls && let Some(ref roll) = msg.extend.roll {
        return format_frozen_roll(&msg.text, &roll.result, roll.kind_label(), roll.secret);
    }
    msg.text.clone()
}

fn json_str(obj: &serde_json::Map<String, JsonValue>, key: &str) -> Option<String> {
    obj.get(key).and_then(JsonValue::as_str).map(str::to_string)
}

fn json_bool(obj: &serde_json::Map<String, JsonValue>, key: &str, default: bool) -> bool {
    obj.get(key).and_then(JsonValue::as_bool).unwrap_or(default)
}

fn json_f64(obj: &serde_json::Map<String, JsonValue>, key: &str, default: f64) -> f64 {
    obj.get(key)
        .and_then(JsonValue::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn json_i64(obj: &serde_json::Map<String, JsonValue>, key: &str, default: i64) -> i64 {
    obj.get(key)
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().map(|f| f as i64))
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        })
        .unwrap_or(default)
}

fn json_to_toml_scalar(val: &JsonValue) -> Option<toml::Value> {
    match val {
        JsonValue::Null => None,
        JsonValue::Bool(b) => Some(toml::Value::Boolean(*b)),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(toml::Value::Integer(i))
            } else {
                n.as_f64().filter(|f| f.is_finite()).map(toml::Value::Float)
            }
        }
        JsonValue::String(s) => Some(toml::Value::String(s.clone())),
        _ => None,
    }
}

fn convert_character_obj(
    data: &serde_json::Map<String, JsonValue>,
) -> Result<CcfoliaCharacterOutput, ApporterError> {
    let name = json_str(data, "name")
        .ok_or_else(|| ApporterError::InvalidInput("character JSON missing 'name'".into()))?;
    let hide_status = json_bool(data, "hideStatus", false);
    let memo = json_str(data, "memo").unwrap_or_default();
    let external_url = json_str(data, "externalUrl").unwrap_or_default();
    let icon_url = json_str(data, "iconUrl").unwrap_or_default();
    let color = json_str(data, "color").unwrap_or_else(|| "#888888".to_string());
    let commands = json_str(data, "commands").unwrap_or_default();
    let initiative = json_i64(data, "initiative", 0);

    let mut char_tbl = toml::map::Map::new();
    char_tbl.insert("name".into(), toml::Value::String(name.clone()));
    char_tbl.insert("color".into(), toml::Value::String(color));
    char_tbl.insert("icon_url".into(), toml::Value::String(icon_url.clone()));
    char_tbl.insert(
        "external_url".into(),
        toml::Value::String(external_url.clone()),
    );
    char_tbl.insert("hide_status".into(), toml::Value::Boolean(hide_status));
    char_tbl.insert("x".into(), toml::Value::Float(json_f64(data, "x", 0.0)));
    char_tbl.insert("y".into(), toml::Value::Float(json_f64(data, "y", 0.0)));
    char_tbl.insert(
        "width".into(),
        toml::Value::Float(json_f64(data, "width", 4.0)),
    );
    char_tbl.insert(
        "height".into(),
        toml::Value::Float(json_f64(data, "height", 4.0)),
    );
    char_tbl.insert(
        "angle".into(),
        toml::Value::Float(json_f64(data, "angle", 0.0)),
    );
    char_tbl.insert(
        "active".into(),
        toml::Value::Boolean(json_bool(data, "active", true)),
    );
    char_tbl.insert(
        "secret".into(),
        toml::Value::Boolean(json_bool(data, "secret", false)),
    );
    char_tbl.insert(
        "invisible".into(),
        toml::Value::Boolean(json_bool(data, "invisible", false)),
    );

    let mut profile_tbl = toml::map::Map::new();
    profile_tbl.insert("memo".into(), toml::Value::String(memo));
    profile_tbl.insert("icon_url".into(), toml::Value::String(icon_url));
    profile_tbl.insert("external_url".into(), toml::Value::String(external_url));

    let mut faces_arr = Vec::new();
    if let Some(JsonValue::Array(faces)) = data.get("faces") {
        for face in faces {
            if let Some(face_obj) = face.as_object() {
                let mut f_tbl = toml::map::Map::new();
                if let Some(label) = json_str(face_obj, "label") {
                    f_tbl.insert("label".into(), toml::Value::String(label));
                }
                if let Some(url) = json_str(face_obj, "iconUrl") {
                    f_tbl.insert("icon_url".into(), toml::Value::String(url));
                }
                if !f_tbl.is_empty() {
                    faces_arr.push(toml::Value::Table(f_tbl));
                }
            }
        }
    }
    profile_tbl.insert("faces".into(), toml::Value::Array(faces_arr));

    let palette_lines: Vec<toml::Value> = commands
        .lines()
        .map(|l| toml::Value::String(l.to_string()))
        .collect();
    let mut palette_tbl = toml::map::Map::new();
    palette_tbl.insert("commands".into(), toml::Value::String(commands));
    palette_tbl.insert("lines".into(), toml::Value::Array(palette_lines));

    let mut arg_profile_ns = toml::map::Map::new();
    arg_profile_ns.insert("character".into(), toml::Value::Table(char_tbl));
    arg_profile_ns.insert("profile".into(), toml::Value::Table(profile_tbl));
    arg_profile_ns.insert("chat-palette".into(), toml::Value::Table(palette_tbl));

    let mut profile_root = toml::map::Map::new();
    profile_root.insert("argenterie".into(), toml::Value::Table(arg_profile_ns));
    let profile_toml = toml::to_string(&toml::Value::Table(profile_root))?;

    // Build status_toml: [argenterie.status] and [argenterie.parameter]
    let mut status_tbl = toml::map::Map::new();
    status_tbl.insert("initiative".into(), toml::Value::Integer(initiative));
    if let Some(JsonValue::Array(statuses)) = data.get("status") {
        for item in statuses {
            let Some(item_obj) = item.as_object() else {
                continue;
            };
            let Some(label) = json_str(item_obj, "label") else {
                continue;
            };
            if label.is_empty() {
                continue;
            }
            let mut entry = toml::map::Map::new();
            let val = item_obj
                .get("value")
                .and_then(json_to_toml_scalar)
                .unwrap_or(toml::Value::Integer(0));
            entry.insert("value".into(), val);
            if let Some(max_val) = item_obj.get("max").and_then(json_to_toml_scalar) {
                entry.insert("max".into(), max_val);
            }
            status_tbl.insert(label, toml::Value::Table(entry));
        }
    }

    let mut param_tbl = toml::map::Map::new();
    if let Some(JsonValue::Array(params)) = data.get("params") {
        for item in params {
            let Some(item_obj) = item.as_object() else {
                continue;
            };
            let Some(label) = json_str(item_obj, "label") else {
                continue;
            };
            if label.is_empty() {
                continue;
            }
            let val = item_obj
                .get("value")
                .and_then(json_to_toml_scalar)
                .unwrap_or_else(|| toml::Value::String(String::new()));
            param_tbl.insert(label, val);
        }
    }

    let mut arg_status_ns = toml::map::Map::new();
    arg_status_ns.insert("status".into(), toml::Value::Table(status_tbl));
    arg_status_ns.insert("parameter".into(), toml::Value::Table(param_tbl));

    let mut status_root = toml::map::Map::new();
    status_root.insert("argenterie".into(), toml::Value::Table(arg_status_ns));
    let status_toml = toml::to_string(&toml::Value::Table(status_root))?;

    Ok(CcfoliaCharacterOutput {
        name,
        hide_status,
        profile_toml,
        status_toml,
    })
}

/// Converts a CCFOLIA clipboard character JSON string into Argenterie character TOML schemas.
///
/// Accepts either `{ "kind": "character", "data": { ... } }` or a direct character data object.
/// Emits `[argenterie.character]`, `[argenterie.profile]`, `[argenterie.chat-palette]` in
/// `profile_toml` and `[argenterie.status]`, `[argenterie.parameter]` in `status_toml`.
pub fn convert_ccfolia_character(json_str: &str) -> Result<CcfoliaCharacterOutput, ApporterError> {
    let val: JsonValue = serde_json::from_str(json_str)?;
    let root_obj = val.as_object().ok_or_else(|| {
        ApporterError::InvalidInput("ccfolia character JSON must be an object".into())
    })?;

    if let Some(kind) = root_obj.get("kind").and_then(JsonValue::as_str)
        && kind != "character"
    {
        return Err(ApporterError::InvalidInput(format!(
            "expected ccfolia kind 'character', got '{kind}'"
        )));
    }

    let data_obj = match root_obj.get("data") {
        Some(JsonValue::Object(inner)) => inner,
        Some(_) => {
            return Err(ApporterError::InvalidInput(
                "ccfolia 'data' field must be an object".into(),
            ));
        }
        None => root_obj,
    };

    convert_character_obj(data_obj)
}

fn collect_objects_sorted(
    val: Option<&JsonValue>,
) -> Vec<(String, &serde_json::Map<String, JsonValue>)> {
    match val {
        Some(JsonValue::Object(map)) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            keys.into_iter()
                .filter_map(|k| {
                    map.get(k)
                        .and_then(JsonValue::as_object)
                        .map(|o| (k.clone(), o))
                })
                .collect()
        }
        Some(JsonValue::Array(arr)) => arr
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.as_object().map(|o| (i.to_string(), o)))
            .collect(),
        _ => Vec::new(),
    }
}

fn read_room_data_json(zip_bytes: &[u8]) -> Result<JsonValue, ApporterError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))?;
    let mut primary_idx = None;
    let mut fallback_idx = None;

    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name();
        if name == "__data.json" || name.ends_with("/__data.json") {
            primary_idx = Some(i);
            break;
        }
        if (name == "data.json" || name.ends_with("/data.json")) && fallback_idx.is_none() {
            fallback_idx = Some(i);
        }
    }

    let idx = primary_idx.or(fallback_idx).ok_or_else(|| {
        ApporterError::InvalidInput("ccfolia room zip missing __data.json or data.json".into())
    })?;

    let mut file = archive.by_index(idx)?;
    let mut buf = String::new();
    file.read_to_string(&mut buf)?;
    Ok(serde_json::from_str(&buf)?)
}

fn build_scene_tabletop_toml(
    name: &str,
    obj: &serde_json::Map<String, JsonValue>,
) -> Result<String, ApporterError> {
    let mut tabletop = toml::map::Map::new();
    tabletop.insert("name".into(), toml::Value::String(name.to_string()));
    if let Some(bg) = obj.get("background").and_then(JsonValue::as_object) {
        if let Some(url) = json_str(bg, "url") {
            tabletop.insert("background_url".into(), toml::Value::String(url));
        }
        if bg.contains_key("width") {
            tabletop.insert(
                "background_width".into(),
                toml::Value::Float(json_f64(bg, "width", 0.0)),
            );
        }
        if bg.contains_key("height") {
            tabletop.insert(
                "background_height".into(),
                toml::Value::Float(json_f64(bg, "height", 0.0)),
            );
        }
    } else if let Some(url) = json_str(obj, "backgroundUrl") {
        tabletop.insert("background_url".into(), toml::Value::String(url));
    }
    if let Some(fg) = obj.get("foreground").and_then(JsonValue::as_object)
        && let Some(url) = json_str(fg, "url")
    {
        tabletop.insert("foreground_url".into(), toml::Value::String(url));
    } else if let Some(url) = json_str(obj, "foregroundUrl") {
        tabletop.insert("foreground_url".into(), toml::Value::String(url));
    }

    let mut scene_ns = toml::map::Map::new();
    scene_ns.insert("tabletop".into(), toml::Value::Table(tabletop));
    let mut arg_ns = toml::map::Map::new();
    arg_ns.insert("scene".into(), toml::Value::Table(scene_ns));
    let mut root = toml::map::Map::new();
    root.insert("argenterie".into(), toml::Value::Table(arg_ns));
    Ok(toml::to_string(&toml::Value::Table(root))?)
}

/// Reads `__data.json` (or `data.json`) from a CCFOLIA room ZIP archive and extracts
/// room, scene, panel, and character templates into Alhalte TOML strings.
pub fn convert_ccfolia_room_zip(zip_bytes: &[u8]) -> Result<CcfoliaRoomTemplate, ApporterError> {
    let root_val = read_room_data_json(zip_bytes)?;
    let root_obj = root_val
        .as_object()
        .ok_or_else(|| ApporterError::InvalidInput("room JSON must be an object".into()))?;

    let entities = root_obj
        .get("entities")
        .and_then(JsonValue::as_object)
        .unwrap_or(root_obj);

    // Room extraction
    let room_objs = collect_objects_sorted(entities.get("room"));
    let room_obj_opt = room_objs
        .first()
        .map(|(_, o)| *o)
        .or_else(|| entities.get("room").and_then(JsonValue::as_object));

    let room_name = room_obj_opt
        .and_then(|o| json_str(o, "name"))
        .or_else(|| json_str(root_obj, "name"))
        .unwrap_or_else(|| "Imported Room".to_string());

    let mut roomdata_tbl = toml::map::Map::new();
    roomdata_tbl.insert("name".into(), toml::Value::String(room_name.clone()));
    if let Some(room_obj) = room_obj_opt {
        if let Some(bg) = room_obj.get("background").and_then(JsonValue::as_object)
            && let Some(url) = json_str(bg, "url")
        {
            roomdata_tbl.insert("background_url".into(), toml::Value::String(url));
        }
        if let Some(fg) = room_obj.get("foreground").and_then(JsonValue::as_object)
            && let Some(url) = json_str(fg, "url")
        {
            roomdata_tbl.insert("foreground_url".into(), toml::Value::String(url));
        }
        if let Some(dice) = json_str(room_obj, "dice") {
            roomdata_tbl.insert("dice".into(), toml::Value::String(dice));
        }
    }
    let mut lobby_ns = toml::map::Map::new();
    lobby_ns.insert("roomdata".into(), toml::Value::Table(roomdata_tbl));
    let mut arg_ns = toml::map::Map::new();
    arg_ns.insert("lobby".into(), toml::Value::Table(lobby_ns));
    let mut rd_root = toml::map::Map::new();
    rd_root.insert("argenterie".into(), toml::Value::Table(arg_ns));
    let roomdata_toml = toml::to_string(&toml::Value::Table(rd_root))?;

    // Scenes extraction
    let scene_objs = collect_objects_sorted(entities.get("scenes"));
    let mut scenes = Vec::new();
    if scene_objs.is_empty() {
        if let Some(room_obj) = room_obj_opt {
            scenes.push(CcfoliaSceneTemplate {
                name: room_name.clone(),
                tabletop_toml: build_scene_tabletop_toml(&room_name, room_obj)?,
            });
        }
    } else {
        for (id, scene_obj) in scene_objs {
            let sname = json_str(scene_obj, "name").unwrap_or_else(|| format!("Scene {id}"));
            let tabletop_toml = build_scene_tabletop_toml(&sname, scene_obj)?;
            scenes.push(CcfoliaSceneTemplate {
                name: sname,
                tabletop_toml,
            });
        }
    }

    // Panels / screen items extraction
    let item_objs =
        collect_objects_sorted(entities.get("items").or_else(|| entities.get("panels")));
    let mut panels_arr = Vec::with_capacity(item_objs.len());
    for (id, item_obj) in item_objs {
        let mut p_tbl = toml::map::Map::new();
        p_tbl.insert("id".into(), toml::Value::String(id));
        if let Some(kind) = json_str(item_obj, "type").or_else(|| json_str(item_obj, "kind")) {
            p_tbl.insert("kind".into(), toml::Value::String(kind));
        }
        if let Some(text) = json_str(item_obj, "text") {
            p_tbl.insert("text".into(), toml::Value::String(text));
        }
        if let Some(url) = json_str(item_obj, "imageUrl").or_else(|| json_str(item_obj, "url")) {
            p_tbl.insert("image_url".into(), toml::Value::String(url));
        }
        p_tbl.insert("x".into(), toml::Value::Float(json_f64(item_obj, "x", 0.0)));
        p_tbl.insert("y".into(), toml::Value::Float(json_f64(item_obj, "y", 0.0)));
        p_tbl.insert(
            "width".into(),
            toml::Value::Float(json_f64(item_obj, "width", 4.0)),
        );
        p_tbl.insert(
            "height".into(),
            toml::Value::Float(json_f64(item_obj, "height", 4.0)),
        );
        p_tbl.insert(
            "angle".into(),
            toml::Value::Float(json_f64(item_obj, "angle", 0.0)),
        );
        if let Some(color) = json_str(item_obj, "color") {
            p_tbl.insert("color".into(), toml::Value::String(color));
        }
        p_tbl.insert(
            "locked".into(),
            toml::Value::Boolean(json_bool(item_obj, "locked", false)),
        );
        panels_arr.push(toml::Value::Table(p_tbl));
    }
    let mut panels_root = toml::map::Map::new();
    panels_root.insert("panels".into(), toml::Value::Array(panels_arr));
    let panels_toml = toml::to_string(&toml::Value::Table(panels_root))?;

    // Characters extraction
    let char_objs = collect_objects_sorted(entities.get("characters"));
    let mut characters = Vec::with_capacity(char_objs.len());
    for (_, char_obj) in char_objs {
        let inner = char_obj
            .get("data")
            .and_then(JsonValue::as_object)
            .unwrap_or(char_obj);
        characters.push(convert_character_obj(inner)?);
    }

    Ok(CcfoliaRoomTemplate {
        room_name,
        roomdata_toml,
        scenes,
        panels_toml,
        characters,
    })
}
