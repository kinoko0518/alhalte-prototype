//! Scene and room exporters to TOML bundles and standalone HTML (`emporter`).

use std::collections::BTreeMap;
use std::fmt::Write;
use std::io::{Cursor, Read, Write as IoWrite};

use alhalte_core::{Head96, ManifestId, RoomId, UserId};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::OrfevreError;
use crate::carte::{
    BINDING_LOBBY_LOG_PREFIX, BINDING_LOBBY_ROOMDATA, BINDING_SCENE_LOG_PREFIX,
    BINDING_SCENE_TABLETOP, GenerastNode,
};
use crate::cuisinier::render_nodes_html;
use crate::hotesse::{MetroGraph, SceneInput, build_metro_graph};

/// Single message input for scene/room export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportMessage {
    /// 96-bit message identifier.
    pub head: Head96,
    /// UNIX timestamp in seconds.
    pub timestamp: i64,
    /// Author account ID.
    pub user_id: UserId,
    /// Resolved speaker display name.
    pub speaker: String,
    /// Optional character or user icon URL.
    pub icon_url: Option<String>,
    /// Parsed `Generast` AST nodes for HTML rendering.
    pub content_ast: Vec<GenerastNode>,
    /// Optional pre-resolved TOML representation of this message.
    #[serde(default)]
    pub raw_toml: String,
}

/// A single log tab (`argenterie.scene.log.<tab>`) within a scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogTabExport {
    /// Tab name (e.g. `"main"`, `"ooc"`, `"secret"`).
    pub name: String,
    /// Ordered messages belonging to this tab.
    pub messages: Vec<ExportMessage>,
}

/// Complete export input for a single scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneExportInput {
    /// Scene manifest ID.
    pub manifest_id: ManifestId,
    /// Scene display name.
    pub name: String,
    /// Parent scene manifest IDs.
    #[serde(default)]
    pub parents: Vec<ManifestId>,
    /// UNIX timestamp (seconds) of the first message in this scene.
    pub first_message_timestamp: i64,
    /// Raw manifest TOML (optional; synthesized if empty).
    #[serde(default)]
    pub manifest_toml: String,
    /// Raw tabletop state TOML (optional; synthesized if empty).
    #[serde(default)]
    pub tabletop_toml: String,
    /// Log tabs contained in this scene.
    #[serde(default)]
    pub tabs: Vec<LogTabExport>,
}

/// Export metadata for a character (used for roster icons and TOML bundle).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterExport {
    /// Character manifest ID.
    pub manifest_id: ManifestId,
    /// Character display name.
    pub name: String,
    /// Optional avatar icon URL.
    pub icon_url: Option<String>,
    /// Character profile TOML (`argenterie.character.profile`).
    #[serde(default)]
    pub profile_toml: String,
    /// Character status TOML (`argenterie.character.status`).
    #[serde(default)]
    pub status_toml: String,
}

/// Complete export input for an entire room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomExportInput {
    /// Room identifier.
    pub room_id: RoomId,
    /// Room title.
    pub name: String,
    /// Raw `argenterie.lobby.roomdata` TOML (optional; synthesized if empty).
    #[serde(default)]
    pub roomdata_toml: String,
    /// All scenes in the room.
    #[serde(default)]
    pub scenes: Vec<SceneExportInput>,
    /// All characters in the room.
    #[serde(default)]
    pub characters: Vec<CharacterExport>,
}

/// Exported TOML file map for a single scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneTomlBundle {
    /// Scene manifest ID.
    pub manifest_id: ManifestId,
    /// Relative file paths (`manifest.toml`, `tabletop.toml`, `log/<tab>.toml`) to TOML contents.
    pub files: BTreeMap<String, String>,
}

/// Exported TOML file map for an entire room, including `metrograph.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomTomlBundle {
    /// Room identifier.
    pub room_id: RoomId,
    /// Computed scene metro graph included as `metrograph.toml`.
    pub metrograph: MetroGraph,
    /// Relative file paths to TOML contents.
    pub files: BTreeMap<String, String>,
}

fn sanitize_tab_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "tab".to_string()
    } else {
        cleaned
    }
}

fn format_utc_timestamp(ts_secs: i64) -> String {
    match jiff::Timestamp::from_second(ts_secs) {
        Ok(ts) => ts
            .to_zoned(jiff::tz::TimeZone::UTC)
            .strftime("%Y-%m-%d %H:%M:%S UTC")
            .to_string(),
        Err(_) => format!("{ts_secs}s"),
    }
}

fn is_safe_image_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("data:image/png;")
        || lower.starts_with("data:image/jpeg;")
        || lower.starts_with("data:image/webp;")
        || lower.starts_with("data:image/gif;")
        || (lower.starts_with('/') && !lower.starts_with("//"))
}

fn serialize_message_toml(msg: &ExportMessage) -> Result<String, OrfevreError> {
    if !msg.raw_toml.trim().is_empty() {
        return Ok(msg.raw_toml.trim_end().to_string());
    }
    let mut msg_tbl = toml::map::Map::new();
    msg_tbl.insert("head".into(), toml::Value::String(msg.head.to_hex()));
    msg_tbl.insert("timestamp".into(), toml::Value::Integer(msg.timestamp));
    msg_tbl.insert("user_id".into(), toml::Value::String(msg.user_id.to_hex()));
    msg_tbl.insert("speaker".into(), toml::Value::String(msg.speaker.clone()));
    if let Some(url) = &msg.icon_url {
        msg_tbl.insert("icon_url".into(), toml::Value::String(url.clone()));
    }
    msg_tbl.insert(
        "rendered_html".into(),
        toml::Value::String(render_nodes_html(&msg.content_ast)),
    );

    let mut root = toml::map::Map::new();
    root.insert("message".into(), toml::Value::Table(msg_tbl));
    Ok(toml::to_string(&toml::Value::Table(root))?
        .trim_end()
        .to_string())
}

/// Exports a single scene's manifest, tabletop, and log tabs as a TOML file bundle.
pub fn export_scene_toml(scene: &SceneExportInput) -> Result<SceneTomlBundle, OrfevreError> {
    let mut files = BTreeMap::new();

    let manifest_toml = if scene.manifest_toml.trim().is_empty() {
        let mut meta = toml::map::Map::new();
        meta.insert(
            "scheme".into(),
            toml::Value::String("argenterie.scene".into()),
        );
        meta.insert("name".into(), toml::Value::String(scene.name.clone()));
        let parents_arr: Vec<toml::Value> = scene
            .parents
            .iter()
            .map(|p| toml::Value::String(p.to_hex()))
            .collect();
        meta.insert("parents".into(), toml::Value::Array(parents_arr));
        let mut root = toml::map::Map::new();
        root.insert("meta".into(), toml::Value::Table(meta));
        toml::to_string(&toml::Value::Table(root))?
    } else {
        scene.manifest_toml.clone()
    };
    files.insert("manifest.toml".to_string(), manifest_toml);

    let tabletop_toml = if scene.tabletop_toml.trim().is_empty() {
        let mut tt = toml::map::Map::new();
        tt.insert("name".into(), toml::Value::String(scene.name.clone()));
        let mut scene_ns = toml::map::Map::new();
        scene_ns.insert("tabletop".into(), toml::Value::Table(tt));
        let mut arg_ns = toml::map::Map::new();
        arg_ns.insert("scene".into(), toml::Value::Table(scene_ns));
        let mut root = toml::map::Map::new();
        root.insert("argenterie".into(), toml::Value::Table(arg_ns));
        toml::to_string(&toml::Value::Table(root))?
    } else {
        scene.tabletop_toml.clone()
    };
    files.insert("tabletop.toml".to_string(), tabletop_toml);

    for tab in &scene.tabs {
        let mut blocks = Vec::with_capacity(tab.messages.len());
        for msg in &tab.messages {
            blocks.push(serialize_message_toml(msg)?);
        }
        let content = if blocks.is_empty() {
            String::new()
        } else {
            let mut joined = blocks.join("\n\n");
            joined.push_str("\n\n");
            joined
        };
        let path = format!("log/{}.toml", sanitize_tab_filename(&tab.name));
        files.insert(path, content);
    }

    Ok(SceneTomlBundle {
        manifest_id: scene.manifest_id,
        files,
    })
}

/// Exports an entire room as a TOML file bundle including `metrograph.toml` generated via `hotesse`.
pub fn export_room_toml(room: &RoomExportInput) -> Result<RoomTomlBundle, OrfevreError> {
    let mut files = BTreeMap::new();

    let roomdata_toml = if room.roomdata_toml.trim().is_empty() {
        let mut rd = toml::map::Map::new();
        rd.insert("name".into(), toml::Value::String(room.name.clone()));
        rd.insert(
            "room_id".into(),
            toml::Value::String(room.room_id.to_string()),
        );
        let mut lobby_ns = toml::map::Map::new();
        lobby_ns.insert("roomdata".into(), toml::Value::Table(rd));
        let mut arg_ns = toml::map::Map::new();
        arg_ns.insert("lobby".into(), toml::Value::Table(lobby_ns));
        let mut root = toml::map::Map::new();
        root.insert("argenterie".into(), toml::Value::Table(arg_ns));
        toml::to_string(&toml::Value::Table(root))?
    } else {
        room.roomdata_toml.clone()
    };
    files.insert("roomdata.toml".to_string(), roomdata_toml);

    let scene_inputs: Vec<SceneInput> = room
        .scenes
        .iter()
        .map(|s| SceneInput {
            manifest_id: s.manifest_id,
            name: s.name.clone(),
            parents: s.parents.clone(),
            first_message_timestamp: s.first_message_timestamp,
        })
        .collect();
    let metrograph = build_metro_graph(&scene_inputs);
    files.insert("metrograph.toml".to_string(), metrograph.to_toml());

    for scene in &room.scenes {
        let bundle = export_scene_toml(scene)?;
        let prefix = format!("scenes/{}", scene.manifest_id.to_hex());
        for (rel, body) in bundle.files {
            files.insert(format!("{prefix}/{rel}"), body);
        }
    }

    for ch in &room.characters {
        let prefix = format!("characters/{}", ch.manifest_id.to_hex());
        if !ch.profile_toml.trim().is_empty() {
            files.insert(format!("{prefix}/profile.toml"), ch.profile_toml.clone());
        }
        if !ch.status_toml.trim().is_empty() {
            files.insert(format!("{prefix}/status.toml"), ch.status_toml.clone());
        }
    }

    Ok(RoomTomlBundle {
        room_id: room.room_id,
        metrograph,
        files,
    })
}

const STANDALONE_CSS: &str = r#"
:root {
  color-scheme: light dark;
  --bg: #141218;
  --surface: #1d1b20;
  --surface-2: #2b2930;
  --fg: #e6e0e9;
  --muted: #cac4d0;
  --accent: #d0bcff;
  --border: #49454f;
}
@media (prefers-color-scheme: light) {
  :root {
    --bg: #fef7ff;
    --surface: #f3edf7;
    --surface-2: #e6e0e9;
    --fg: #1d1b20;
    --muted: #49454f;
    --accent: #6750a4;
    --border: #cac4d0;
  }
}
* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  background: var(--bg);
  color: var(--fg);
  line-height: 1.6;
}
.alht-container { max-width: 960px; margin: 0 auto; padding: 1.5rem 1rem 3rem; }
.alht-header { margin-bottom: 1.25rem; border-bottom: 1px solid var(--border); padding-bottom: 0.75rem; }
.alht-header h1 { margin: 0 0 0.25rem; font-size: 1.5rem; }
.alht-roster { display: flex; flex-wrap: wrap; gap: 0.5rem; margin: 0.75rem 0 1.25rem; }
.alht-char-chip {
  display: inline-flex; align-items: center; gap: 0.45rem;
  padding: 0.25rem 0.65rem; border-radius: 999px;
  background: var(--surface); border: 1px solid var(--border); font-size: 0.875rem;
}
.alht-avatar {
  width: 28px; height: 28px; border-radius: 50%; object-fit: cover; flex-shrink: 0;
  background: var(--surface-2); display: inline-flex; align-items: center; justify-content: center;
  font-weight: 600; font-size: 0.8rem;
}
.alht-char-chip .alht-avatar { width: 22px; height: 22px; font-size: 0.7rem; }
.alht-metro {
  background: var(--surface); border: 1px solid var(--border); border-radius: 12px;
  padding: 0.75rem 1rem; margin-bottom: 1.25rem; overflow-x: auto;
}
.alht-scene-selector { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-top: 0.5rem; }
.alht-scene-btn, .alht-tab-btn {
  cursor: pointer; border: 1px solid var(--border); background: var(--surface);
  color: var(--fg); padding: 0.35rem 0.85rem; border-radius: 999px; font-size: 0.875rem;
}
.alht-scene-btn.active, .alht-tab-btn.active {
  background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600;
}
.alht-tabs { display: flex; flex-wrap: wrap; gap: 0.45rem; margin: 0.75rem 0 1rem; }
.alht-hidden { display: none; }
.alht-msg {
  display: flex; gap: 0.75rem; padding: 0.75rem 0.9rem; margin-bottom: 0.6rem;
  background: var(--surface); border-radius: 12px; border: 1px solid var(--border);
}
.alht-msg-content { flex: 1; min-width: 0; }
.alht-msg-meta { display: flex; align-items: baseline; gap: 0.6rem; margin-bottom: 0.2rem; }
.alht-msg-speaker { font-weight: 600; }
.alht-msg-time { font-size: 0.75rem; color: var(--muted); font-variant-numeric: tabular-nums; }
.alht-msg-body { word-break: break-word; }
.alht-boten { text-emphasis: filled dot; text-emphasis-position: over right; }
.alht-bosen { text-decoration: underline; text-underline-offset: 0.2em; }
.alht-pill { display: inline-block; padding: 0.08em 0.55em; border-radius: 999px; }
.alht-metro-node { cursor: pointer; }
"#;

const STANDALONE_JS: &str = r#"
(function() {
  function initTabs(root) {
    var buttons = root.querySelectorAll('[data-tab-target]');
    var panels = root.querySelectorAll('[data-tab-panel]');
    buttons.forEach(function(btn) {
      btn.addEventListener('click', function() {
        var target = btn.getAttribute('data-tab-target');
        buttons.forEach(function(b) {
          b.classList.toggle('active', b.getAttribute('data-tab-target') === target);
        });
        panels.forEach(function(p) {
          p.classList.toggle('alht-hidden', p.getAttribute('data-tab-panel') !== target);
        });
      });
    });
  }
  document.querySelectorAll('[data-scene-panel]').forEach(initTabs);
  var sceneTriggers = document.querySelectorAll('[data-scene-target]');
  var scenePanels = document.querySelectorAll('[data-scene-panel]');
  if (sceneTriggers.length > 0 && scenePanels.length > 0) {
    sceneTriggers.forEach(function(el) {
      el.addEventListener('click', function() {
        var target = el.getAttribute('data-scene-target');
        scenePanels.forEach(function(p) {
          p.classList.toggle('alht-hidden', p.getAttribute('data-scene-panel') !== target);
        });
        document.querySelectorAll('.alht-scene-btn').forEach(function(b) {
          b.classList.toggle('active', b.getAttribute('data-scene-target') === target);
        });
      });
    });
  }
})();
"#;

fn render_avatar(speaker: &str, icon_url: Option<&str>) -> String {
    if let Some(url) = icon_url
        && is_safe_image_url(url)
    {
        let src = html_escape::encode_double_quoted_attribute(url.trim());
        let alt = html_escape::encode_double_quoted_attribute(speaker);
        return format!("<img class=\"alht-avatar\" src=\"{src}\" alt=\"{alt}\">");
    }
    let initial = speaker.chars().next().unwrap_or('?').to_string();
    format!(
        "<span class=\"alht-avatar\" aria-hidden=\"true\">{}</span>",
        html_escape::encode_text(&initial)
    )
}

fn render_roster(characters: &[CharacterExport], out: &mut String) {
    if characters.is_empty() {
        return;
    }
    out.push_str("<section class=\"alht-roster\" aria-label=\"Characters\">\n");
    for ch in characters {
        let avatar = render_avatar(&ch.name, ch.icon_url.as_deref());
        let name = html_escape::encode_text(&ch.name);
        let _ = writeln!(
            out,
            "<span class=\"alht-char-chip\">{avatar}<span>{name}</span></span>"
        );
    }
    out.push_str("</section>\n");
}

fn render_scene_body(
    scene: &SceneExportInput,
    char_icons: &BTreeMap<String, String>,
    scene_dom_id: &str,
    hidden: bool,
    out: &mut String,
) {
    let hidden_cls = if hidden { " alht-hidden" } else { "" };
    let escaped_scene_id = html_escape::encode_double_quoted_attribute(scene_dom_id);
    let _ = writeln!(
        out,
        "<section class=\"alht-scene{hidden_cls}\" data-scene-panel=\"{escaped_scene_id}\">"
    );
    let _ = writeln!(out, "<h2>{}</h2>", html_escape::encode_text(&scene.name));

    if scene.tabs.is_empty() {
        out.push_str("<p class=\"alht-empty\">No logs in this scene.</p>\n</section>\n");
        return;
    }

    out.push_str("<div class=\"alht-tabs\" role=\"tablist\">\n");
    for (idx, tab) in scene.tabs.iter().enumerate() {
        let tab_id = format!("{scene_dom_id}-tab-{idx}");
        let escaped_tab_id = html_escape::encode_double_quoted_attribute(&tab_id);
        let active_cls = if idx == 0 { " active" } else { "" };
        let _ = writeln!(
            out,
            "<button type=\"button\" class=\"alht-tab-btn{active_cls}\" role=\"tab\" data-tab-target=\"{escaped_tab_id}\">{}</button>",
            html_escape::encode_text(&tab.name)
        );
    }
    out.push_str("</div>\n");

    for (idx, tab) in scene.tabs.iter().enumerate() {
        let tab_id = format!("{scene_dom_id}-tab-{idx}");
        let escaped_tab_id = html_escape::encode_double_quoted_attribute(&tab_id);
        let panel_hidden = if idx == 0 { "" } else { " alht-hidden" };
        let _ = writeln!(
            out,
            "<div class=\"alht-tab-panel{panel_hidden}\" role=\"tabpanel\" data-tab-panel=\"{escaped_tab_id}\">"
        );
        for msg in &tab.messages {
            let icon = msg
                .icon_url
                .as_deref()
                .or_else(|| char_icons.get(&msg.speaker).map(String::as_str));
            let avatar = render_avatar(&msg.speaker, icon);
            let speaker_esc = html_escape::encode_text(&msg.speaker);
            let utc_str = format_utc_timestamp(msg.timestamp);
            let utc_esc = html_escape::encode_text(&utc_str);
            let body_html = render_nodes_html(&msg.content_ast);
            let _ = writeln!(
                out,
                "<article class=\"alht-msg\">{avatar}<div class=\"alht-msg-content\"><div class=\"alht-msg-meta\"><span class=\"alht-msg-speaker\">{speaker_esc}</span><time class=\"alht-msg-time\">{utc_esc}</time></div><div class=\"alht-msg-body\">{body_html}</div></div></article>"
            );
        }
        out.push_str("</div>\n");
    }

    out.push_str("</section>\n");
}

fn render_metro_svg(graph: &MetroGraph, out: &mut String) {
    const LANE_COLORS: [&str; 6] = [
        "#6750a4", "#006a6a", "#b3261e", "#7d5260", "#386a20", "#984061",
    ];
    let lane_gap = 24usize;
    let row_gap = 32usize;
    let pad_x = 20usize;
    let pad_y = 20usize;
    let lane_span = graph.lane_count.max(1) * lane_gap;
    let width = pad_x * 2 + lane_span + 260;
    let height = pad_y * 2 + graph.nodes.len().max(1) * row_gap;

    let mut pos_by_id: BTreeMap<ManifestId, (usize, usize)> = BTreeMap::new();
    for node in &graph.nodes {
        let x = pad_x + node.lane * lane_gap;
        let y = pad_y + node.row * row_gap;
        pos_by_id.insert(node.manifest_id, (x, y));
    }

    out.push_str("<div class=\"alht-metro\">\n");
    let _ = writeln!(
        out,
        "<svg class=\"alht-metro-svg\" viewBox=\"0 0 {width} {height}\" width=\"100%\" height=\"{height}\" role=\"img\" aria-label=\"Scene Metro Graph\">"
    );

    for edge in &graph.edges {
        if let (Some(&(x1, y1)), Some(&(x2, y2))) =
            (pos_by_id.get(&edge.from), pos_by_id.get(&edge.to))
        {
            let mid_y = (y1 + y2) / 2;
            let color = LANE_COLORS[edge.to_lane % LANE_COLORS.len()];
            let _ = writeln!(
                out,
                "<path d=\"M {x1} {y1} C {x1} {mid_y}, {x2} {mid_y}, {x2} {y2}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2.5\"/>"
            );
        }
    }

    for node in &graph.nodes {
        let x = pad_x + node.lane * lane_gap;
        let y = pad_y + node.row * row_gap;
        let color = LANE_COLORS[node.lane % LANE_COLORS.len()];
        let target = format!("scene-{}", node.manifest_id.to_hex());
        let escaped_target = html_escape::encode_double_quoted_attribute(&target);
        let label_x = pad_x + lane_span + 8;
        let label_y = y + 4;
        let name_esc = html_escape::encode_text(&node.name);
        let _ = writeln!(
            out,
            "<g class=\"alht-metro-node\" data-scene-target=\"{escaped_target}\"><circle cx=\"{x}\" cy=\"{y}\" r=\"6\" fill=\"{color}\" stroke=\"currentColor\" stroke-width=\"1.5\"/><text x=\"{label_x}\" y=\"{label_y}\" fill=\"currentColor\" font-size=\"13\">{name_esc}</text></g>"
        );
    }

    out.push_str("</svg>\n");
    out.push_str("<div class=\"alht-scene-selector\">\n");
    for (idx, node) in graph.nodes.iter().enumerate() {
        let target = format!("scene-{}", node.manifest_id.to_hex());
        let escaped_target = html_escape::encode_double_quoted_attribute(&target);
        let active_cls = if idx == 0 { " active" } else { "" };
        let _ = writeln!(
            out,
            "<button type=\"button\" class=\"alht-scene-btn{active_cls}\" data-scene-target=\"{escaped_target}\">{}</button>",
            html_escape::encode_text(&node.name)
        );
    }
    out.push_str("</div>\n</div>\n");
}

/// Exports a single scene as a standalone HTML document with embedded CSS, tab switcher
/// script, character icons, and UTC timestamps.
pub fn export_scene_html(
    scene: &SceneExportInput,
    characters: &[CharacterExport],
) -> Result<String, OrfevreError> {
    let mut char_icons = BTreeMap::new();
    for ch in characters {
        if let Some(url) = &ch.icon_url {
            char_icons.insert(ch.name.clone(), url.clone());
        }
    }

    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = writeln!(
        out,
        "<title>{}</title>",
        html_escape::encode_text(&scene.name)
    );
    let _ = writeln!(out, "<style>{STANDALONE_CSS}</style>");
    out.push_str("</head>\n<body>\n<main class=\"alht-container\">\n");
    let _ = writeln!(
        out,
        "<header class=\"alht-header\"><h1>{}</h1></header>",
        html_escape::encode_text(&scene.name)
    );
    render_roster(characters, &mut out);
    let scene_dom_id = format!("scene-{}", scene.manifest_id.to_hex());
    render_scene_body(scene, &char_icons, &scene_dom_id, false, &mut out);
    out.push_str("</main>\n");
    let _ = writeln!(out, "<script>{STANDALONE_JS}</script>");
    out.push_str("</body>\n</html>\n");
    Ok(out)
}

/// Exports an entire room as a standalone HTML document with embedded CSS, tab switcher
/// script, character icons, UTC timestamps, and an interactive scene metro SVG selector.
pub fn export_room_html(room: &RoomExportInput) -> Result<String, OrfevreError> {
    let mut char_icons = BTreeMap::new();
    for ch in &room.characters {
        if let Some(url) = &ch.icon_url {
            char_icons.insert(ch.name.clone(), url.clone());
        }
    }

    let scene_inputs: Vec<SceneInput> = room
        .scenes
        .iter()
        .map(|s| SceneInput {
            manifest_id: s.manifest_id,
            name: s.name.clone(),
            parents: s.parents.clone(),
            first_message_timestamp: s.first_message_timestamp,
        })
        .collect();
    let graph = build_metro_graph(&scene_inputs);

    let mut scene_by_id: BTreeMap<ManifestId, &SceneExportInput> = BTreeMap::new();
    for scene in &room.scenes {
        scene_by_id.insert(scene.manifest_id, scene);
    }

    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = writeln!(
        out,
        "<title>{}</title>",
        html_escape::encode_text(&room.name)
    );
    let _ = writeln!(out, "<style>{STANDALONE_CSS}</style>");
    out.push_str("</head>\n<body>\n<main class=\"alht-container\">\n");
    let _ = writeln!(
        out,
        "<header class=\"alht-header\"><h1>{}</h1></header>",
        html_escape::encode_text(&room.name)
    );
    render_roster(&room.characters, &mut out);
    render_metro_svg(&graph, &mut out);

    for (idx, node) in graph.nodes.iter().enumerate() {
        if let Some(scene) = scene_by_id.get(&node.manifest_id) {
            let scene_dom_id = format!("scene-{}", scene.manifest_id.to_hex());
            render_scene_body(scene, &char_icons, &scene_dom_id, idx != 0, &mut out);
        }
    }

    out.push_str("</main>\n");
    let _ = writeln!(out, "<script>{STANDALONE_JS}</script>");
    out.push_str("</body>\n</html>\n");
    Ok(out)
}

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
/// `argenterie.lobby.log.雑談`, and `argenterie.lobby.log.情報`),
/// `states/0000000000000001.toml` (initial `roomdata`), and
/// `states/0000000000000002.toml` (initial empty lobby tabletop).
pub fn build_default_room_zip(owner: UserId, room_name: &str) -> Result<Vec<u8>, OrfevreError> {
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
"#
    );

    let mut roomdata_entries = BTreeMap::new();
    if !room_name.trim().is_empty() {
        roomdata_entries.insert("name".to_string(), room_name.to_string());
    }
    roomdata_entries.insert(
        "jargon.presets".to_string(),
        r#"["coc6", "cccl", "aozora"]"#.to_string(),
    );
    roomdata_entries.insert("jargon.custom_tins".to_string(), "[]".to_string());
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
    for section in ["state", "channel"] {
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

    for section in ["state", "channel"] {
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

            if name.starts_with("manifests/") && name.ends_with(".toml") {
                let raw_str = String::from_utf8(raw_bytes)
                    .map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))?;
                let is_root = name == "manifests/00000000.toml";
                if is_root {
                    saw_root_manifest = true;
                }
                let rewritten =
                    rewrite_manifest_toml(&raw_str, &normalized_mapping, ensure_owner, is_root)?;
                zw.start_file(&name, options)?;
                zw.write_all(rewritten.as_bytes())?;
            } else if name.starts_with("channels/") && name.ends_with(".toml") {
                let raw_str = String::from_utf8(raw_bytes)
                    .map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))?;
                let rewritten = rewrite_channel_toml(&raw_str, &normalized_mapping)?;
                zw.start_file(&name, options)?;
                zw.write_all(rewritten.as_bytes())?;
            } else if name.starts_with("states/") && name.ends_with(".toml") {
                let raw_str = String::from_utf8(raw_bytes)
                    .map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))?;
                let rewritten = rewrite_state_toml(&raw_str, &normalized_mapping)?;
                zw.start_file(&name, options)?;
                zw.write_all(rewritten.as_bytes())?;
            } else if name == "account.toml" {
                let raw_str = String::from_utf8(raw_bytes)
                    .map_err(|e| OrfevreError::InvalidToml(format!("{name} UTF-8: {e}")))?;
                let rewritten = rewrite_account_toml(&raw_str, &normalized_mapping)?;
                zw.start_file(&name, options)?;
                zw.write_all(rewritten.as_bytes())?;
            } else {
                zw.start_file(&name, options)?;
                zw.write_all(&raw_bytes)?;
            }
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
