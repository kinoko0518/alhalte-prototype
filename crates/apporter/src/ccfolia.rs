//! External VTT format converters for CCFOLIA character JSON, room ZIP archives, and log JSON.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::ApporterError;

/// Character facial-expression entry extracted from a CCFOLIA character JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaFace {
    /// Expression label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Expression icon URL.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon_url: String,
}

/// Character status bar entry extracted from a CCFOLIA character JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaStatus {
    /// Status label (e.g. `"HP"`).
    pub label: String,
    /// Current value as string.
    pub value: String,
    /// Optional maximum value as string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<String>,
}

/// Character parameter entry extracted from a CCFOLIA character JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaParam {
    /// Parameter label (e.g. `"STR"`).
    pub label: String,
    /// Parameter value as string.
    pub value: String,
}

/// Converted Argenterie character payloads produced from a CCFOLIA character JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcfoliaCharacterOutput {
    /// Character display name.
    pub name: String,
    /// Whether status parameters should be hidden from non-owners.
    pub hide_status: bool,
    /// Character icon URL (if present).
    #[serde(default)]
    pub icon_url: String,
    /// Character memo text.
    #[serde(default)]
    pub memo: String,
    /// Character external reference URL.
    #[serde(default)]
    pub external_url: String,
    /// Non-empty chat palette lines.
    #[serde(default)]
    pub chat_palette: Vec<String>,
    /// Extracted facial expression entries.
    #[serde(default)]
    pub faces: Vec<CcfoliaFace>,
    /// Character initiative score.
    #[serde(default)]
    pub initiative: i64,
    /// Extracted status entries.
    #[serde(default)]
    pub statuses: Vec<CcfoliaStatus>,
    /// Extracted parameter entries.
    #[serde(default)]
    pub params: Vec<CcfoliaParam>,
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
        JsonValue::Number(n) => n
            .as_i64()
            .map(toml::Value::Integer)
            .or_else(|| n.as_f64().filter(|f| f.is_finite()).map(toml::Value::Float)),
        JsonValue::String(s) => Some(toml::Value::String(s.clone())),
        _ => None,
    }
}

fn toml_scalar_to_string(val: &toml::Value) -> String {
    match val {
        toml::Value::String(s) => s.clone(),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        other => other.to_string(),
    }
}

#[derive(Serialize)]
struct ArgenterieWrap<T> {
    argenterie: T,
}

#[derive(Serialize)]
struct CharacterProfileToml<'a> {
    character: CharacterTableToml<'a>,
    profile: ProfileTableToml<'a>,
    #[serde(rename = "chat-palette")]
    chat_palette: ChatPaletteToml<'a>,
}

#[derive(Serialize)]
struct CharacterTableToml<'a> {
    name: &'a str,
    color: &'a str,
    icon_url: &'a str,
    external_url: &'a str,
    hide_status: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    angle: f64,
    active: bool,
    secret: bool,
    invisible: bool,
}

#[derive(Serialize)]
struct ProfileTableToml<'a> {
    memo: &'a str,
    icon_url: &'a str,
    external_url: &'a str,
    faces: &'a [CcfoliaFace],
}

#[derive(Serialize)]
struct ChatPaletteToml<'a> {
    commands: &'a str,
    lines: Vec<&'a str>,
}

#[derive(Serialize)]
struct CharacterStatusToml {
    status: toml::map::Map<String, toml::Value>,
    parameter: toml::map::Map<String, toml::Value>,
}

#[derive(Serialize)]
struct SceneWrapToml<'a> {
    scene: TabletopWrapToml<'a>,
}

#[derive(Serialize)]
struct TabletopWrapToml<'a> {
    tabletop: SceneTabletopToml<'a>,
}

#[derive(Serialize)]
struct SceneTabletopToml<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    background_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background_height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    foreground_url: Option<String>,
}

#[derive(Serialize)]
struct LobbyWrapToml<'a> {
    lobby: RoomDataWrapToml<'a>,
}

#[derive(Serialize)]
struct RoomDataWrapToml<'a> {
    roomdata: RoomDataToml<'a>,
}

#[derive(Serialize)]
struct RoomDataToml<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    background_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    foreground_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dice: Option<String>,
}

#[derive(Serialize)]
struct PanelItemToml {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image_url: Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    angle: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    locked: bool,
}

#[derive(Serialize)]
struct PanelsDocToml {
    panels: Vec<PanelItemToml>,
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

    let faces: Vec<CcfoliaFace> = data
        .get("faces")
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(JsonValue::as_object)
        .filter_map(|face_obj| {
            let label = json_str(face_obj, "label").unwrap_or_default();
            let face_icon = json_str(face_obj, "iconUrl").unwrap_or_default();
            if label.is_empty() && face_icon.is_empty() {
                None
            } else {
                Some(CcfoliaFace {
                    label,
                    icon_url: face_icon,
                })
            }
        })
        .collect();

    let lines: Vec<&str> = commands.lines().collect();
    let chat_palette: Vec<String> = lines
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| (*l).to_string())
        .collect();

    let profile_toml = toml::to_string(&ArgenterieWrap {
        argenterie: CharacterProfileToml {
            character: CharacterTableToml {
                name: &name,
                color: &color,
                icon_url: &icon_url,
                external_url: &external_url,
                hide_status,
                x: json_f64(data, "x", 0.0),
                y: json_f64(data, "y", 0.0),
                width: json_f64(data, "width", 4.0),
                height: json_f64(data, "height", 4.0),
                angle: json_f64(data, "angle", 0.0),
                active: json_bool(data, "active", true),
                secret: json_bool(data, "secret", false),
                invisible: json_bool(data, "invisible", false),
            },
            profile: ProfileTableToml {
                memo: &memo,
                icon_url: &icon_url,
                external_url: &external_url,
                faces: &faces,
            },
            chat_palette: ChatPaletteToml {
                commands: &commands,
                lines,
            },
        },
    })?;

    let mut status_tbl = toml::map::Map::new();
    status_tbl.insert("initiative".into(), toml::Value::Integer(initiative));
    let mut statuses = Vec::new();
    if let Some(JsonValue::Array(raw_statuses)) = data.get("status") {
        for item_obj in raw_statuses.iter().filter_map(JsonValue::as_object) {
            let Some(label) = json_str(item_obj, "label").filter(|l| !l.is_empty()) else {
                continue;
            };
            let val = item_obj
                .get("value")
                .and_then(json_to_toml_scalar)
                .unwrap_or(toml::Value::Integer(0));
            let max_val = item_obj.get("max").and_then(json_to_toml_scalar);
            statuses.push(CcfoliaStatus {
                label: label.clone(),
                value: toml_scalar_to_string(&val),
                max: max_val.as_ref().map(toml_scalar_to_string),
            });
            let mut entry = toml::map::Map::new();
            entry.insert("value".into(), val);
            if let Some(m) = max_val {
                entry.insert("max".into(), m);
            }
            status_tbl.insert(label, toml::Value::Table(entry));
        }
    }

    let mut param_tbl = toml::map::Map::new();
    let mut params = Vec::new();
    if let Some(JsonValue::Array(raw_params)) = data.get("params") {
        for item_obj in raw_params.iter().filter_map(JsonValue::as_object) {
            let Some(label) = json_str(item_obj, "label").filter(|l| !l.is_empty()) else {
                continue;
            };
            let val = item_obj
                .get("value")
                .and_then(json_to_toml_scalar)
                .unwrap_or_else(|| toml::Value::String(String::new()));
            params.push(CcfoliaParam {
                label: label.clone(),
                value: toml_scalar_to_string(&val),
            });
            param_tbl.insert(label, val);
        }
    }

    let status_toml = toml::to_string(&ArgenterieWrap {
        argenterie: CharacterStatusToml {
            status: status_tbl,
            parameter: param_tbl,
        },
    })?;

    Ok(CcfoliaCharacterOutput {
        name,
        hide_status,
        icon_url,
        memo,
        external_url,
        chat_palette,
        faces,
        initiative,
        statuses,
        params,
        profile_toml,
        status_toml,
    })
}

/// Converts a CCFOLIA clipboard character JSON string into Argenterie character TOML schemas
/// and structured fields.
///
/// Accepts either `{ "kind": "character", "data": { ... } }` or a direct character data object.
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
    let bg = obj.get("background").and_then(JsonValue::as_object);
    let fg = obj.get("foreground").and_then(JsonValue::as_object);
    let doc = ArgenterieWrap {
        argenterie: SceneWrapToml {
            scene: TabletopWrapToml {
                tabletop: SceneTabletopToml {
                    name,
                    background_url: bg
                        .and_then(|b| json_str(b, "url"))
                        .or_else(|| json_str(obj, "backgroundUrl")),
                    background_width: bg
                        .filter(|b| b.contains_key("width"))
                        .map(|b| json_f64(b, "width", 0.0)),
                    background_height: bg
                        .filter(|b| b.contains_key("height"))
                        .map(|b| json_f64(b, "height", 0.0)),
                    foreground_url: fg
                        .and_then(|f| json_str(f, "url"))
                        .or_else(|| json_str(obj, "foregroundUrl")),
                },
            },
        },
    };
    Ok(toml::to_string(&doc)?)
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

    let room_objs = collect_objects_sorted(entities.get("room"));
    let room_obj_opt = room_objs
        .first()
        .map(|(_, o)| *o)
        .or_else(|| entities.get("room").and_then(JsonValue::as_object));

    let room_name = room_obj_opt
        .and_then(|o| json_str(o, "name"))
        .or_else(|| json_str(root_obj, "name"))
        .unwrap_or_else(|| "Imported Room".to_string());

    let roomdata_toml = toml::to_string(&ArgenterieWrap {
        argenterie: LobbyWrapToml {
            lobby: RoomDataWrapToml {
                roomdata: RoomDataToml {
                    name: &room_name,
                    background_url: room_obj_opt
                        .and_then(|r| r.get("background"))
                        .and_then(JsonValue::as_object)
                        .and_then(|b| json_str(b, "url")),
                    foreground_url: room_obj_opt
                        .and_then(|r| r.get("foreground"))
                        .and_then(JsonValue::as_object)
                        .and_then(|f| json_str(f, "url")),
                    dice: room_obj_opt.and_then(|r| json_str(r, "dice")),
                },
            },
        },
    })?;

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

    let item_objs =
        collect_objects_sorted(entities.get("items").or_else(|| entities.get("panels")));
    let panels = item_objs
        .into_iter()
        .map(|(id, item_obj)| PanelItemToml {
            id,
            kind: json_str(item_obj, "type").or_else(|| json_str(item_obj, "kind")),
            text: json_str(item_obj, "text"),
            image_url: json_str(item_obj, "imageUrl").or_else(|| json_str(item_obj, "url")),
            x: json_f64(item_obj, "x", 0.0),
            y: json_f64(item_obj, "y", 0.0),
            width: json_f64(item_obj, "width", 4.0),
            height: json_f64(item_obj, "height", 4.0),
            angle: json_f64(item_obj, "angle", 0.0),
            color: json_str(item_obj, "color"),
            locked: json_bool(item_obj, "locked", false),
        })
        .collect();
    let panels_toml = toml::to_string(&PanelsDocToml { panels })?;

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
