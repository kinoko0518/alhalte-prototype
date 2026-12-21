//! Standalone HTML and resolved-message TOML export builders for `orfevre::emporter`.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use carte::ManifestId;
use serde::{Deserialize, Serialize};

use crate::OrfevreError;
use crate::cuisinier::render_nodes_html;
use crate::generast::GenerastNode;
use crate::hotesse::{MetroGraph, SceneInput, build_metro_graph};
use crate::timeline::MessageAttachment;

const ACCOUNT_TREE_SVG: &str = r#"<svg viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M600-120v-120H440v-400h-80v120H80v-320h280v120h240v-120h280v320H600v-120h-80v320h80v-120h280v320H600ZM160-600h120v-160H160v160Zm520 0h120v-160H680v160Zm0 400h120v-160H680v160Z"/></svg>"#;

const ALHALTE_MARK_SYMBOL: &str = r#"<svg style="display:none" aria-hidden="true"><defs><symbol id="alht-mark" viewBox="0 0 100 100"><path fill="currentColor" d="M50 7L14 91c-1 3 1 5 4 5h22c2 0 3-1 3-3V72c0-7 5-12 11-12s11 5 11 12v21c0 2 1 3 3 3h22c3 0 5-2 4-5L50 7z"/></symbol></defs></svg>"#;

const LANE_COLORS: [&str; 6] = [
    "var(--np-color-primary)",
    "var(--np-color-tertiary)",
    "var(--np-color-secondary)",
    "var(--np-color-error)",
    "var(--np-color-on-primary-container)",
    "var(--np-color-on-tertiary-container)",
];

const STANDALONE_JS: &str = r#"(function(){
var titleEl=document.getElementById('alht-scene-title');
var metroBtn=document.getElementById('alht-metro-toggle');
var metroPop=document.getElementById('alht-metro-popover');
var tabBtns=Array.prototype.slice.call(document.querySelectorAll('[data-tab-target]'));
var tabPanels=Array.prototype.slice.call(document.querySelectorAll('[data-tab-panel]'));
var sceneTabGroups=Array.prototype.slice.call(document.querySelectorAll('[data-scene-tabs]'));
var sceneTriggers=Array.prototype.slice.call(document.querySelectorAll('[data-scene-target]'));

function setMetroOpen(open){
  if(!metroPop||!metroBtn)return;
  metroPop.classList.toggle('alht-hidden',!open);
  metroBtn.setAttribute('aria-expanded',open?'true':'false');
}

function selectTab(tabId){
  tabBtns.forEach(function(b){
    var active=b.getAttribute('data-tab-target')===tabId;
    b.classList.toggle('active',active);
    b.setAttribute('aria-pressed',active?'true':'false');
  });
  tabPanels.forEach(function(p){
    p.classList.toggle('alht-hidden',p.getAttribute('data-tab-panel')!==tabId);
  });
}

function selectScene(sceneId){
  var activeGroup=null;
  sceneTabGroups.forEach(function(g){
    var match=g.getAttribute('data-scene-tabs')===sceneId;
    g.classList.toggle('alht-hidden',!match);
    if(match)activeGroup=g;
  });
  if(titleEl){
    var row=document.querySelector('.alht-metro-row[data-scene-target="'+sceneId+'"]');
    var label=row?row.getAttribute('data-scene-title'):'';
    if(label)titleEl.textContent=label;
  }
  document.querySelectorAll('.alht-metro-row[data-scene-target]').forEach(function(r){
    var active=r.getAttribute('data-scene-target')===sceneId;
    r.classList.toggle('alht-metro-row-active',active);
    r.setAttribute('aria-selected',active?'true':'false');
  });
  document.querySelectorAll('.alht-metro-ring[data-scene-ring]').forEach(function(c){
    c.classList.toggle('alht-hidden',c.getAttribute('data-scene-ring')!==sceneId);
  });
  document.querySelectorAll('.alht-metro-dot[data-scene-dot]').forEach(function(c){
    var active=c.getAttribute('data-scene-dot')===sceneId;
    var color=c.getAttribute('data-lane-color')||'var(--np-color-primary)';
    c.setAttribute('r',active?'7':'5');
    c.setAttribute('fill',active?color:'var(--np-color-surface-container-highest)');
  });
  var firstBtn=activeGroup?activeGroup.querySelector('[data-tab-target]'):null;
  if(!firstBtn)firstBtn=document.querySelector('[data-global-tabs] [data-tab-target]');
  if(firstBtn)selectTab(firstBtn.getAttribute('data-tab-target'));
  setMetroOpen(false);
}

tabBtns.forEach(function(btn){
  btn.addEventListener('click',function(){
    selectTab(btn.getAttribute('data-tab-target'));
  });
});

sceneTriggers.forEach(function(el){
  el.addEventListener('click',function(e){
    e.stopPropagation();
    selectScene(el.getAttribute('data-scene-target'));
  });
});

if(metroBtn&&metroPop){
  metroBtn.addEventListener('click',function(e){
    e.stopPropagation();
    setMetroOpen(metroPop.classList.contains('alht-hidden'));
  });
  document.addEventListener('click',function(e){
    if(!metroPop.classList.contains('alht-hidden')&&!metroPop.contains(e.target)&&e.target!==metroBtn){
      setMetroOpen(false);
    }
  });
  document.addEventListener('keydown',function(e){
    if(e.key==='Escape')setMetroOpen(false);
  });
}
})();"#;

/// Single message payload for standalone HTML export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportedHtmlMessage {
    /// Speaker display name.
    pub speaker: String,
    /// Optional emotion tag.
    #[serde(default)]
    pub emotion: Option<String>,
    /// Pre-formatted timestamp display text (e.g. `"2026/12/20 15:30"`).
    #[serde(default, rename = "timeText")]
    pub time_text: String,
    /// Whether the message was edited.
    #[serde(default)]
    pub edited: bool,
    /// Optional key into [`StandaloneHtmlExportRequest::icons`].
    #[serde(default, rename = "iconId")]
    pub icon_id: Option<String>,
    /// Static `data:image/...` or safe image URL for the speaker avatar (used when `icon_id` is omitted).
    #[serde(default, rename = "iconUrl")]
    pub icon_url: String,
    /// Optional pre-rendered HTML produced by `orfevre::cuisinier`.
    #[serde(default, rename = "bodyHtml")]
    pub body_html: Option<String>,
    /// Optional `GenerastNode` AST used when `body_html` is omitted.
    #[serde(default)]
    pub ast: Option<Vec<GenerastNode>>,
    /// Plain fallback text when neither `body_html` nor `ast` is present.
    #[serde(default)]
    pub content: String,
}

/// Tab entry for standalone HTML export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportedHtmlTab {
    /// Unique tab DOM identifier.
    pub id: String,
    /// Tab display label.
    pub name: String,
    /// Ordered non-deleted messages in this tab.
    pub messages: Vec<ExportedHtmlMessage>,
}

/// Scene entry for standalone HTML export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportedHtmlScene {
    /// 8-hex scene manifest ID.
    #[serde(rename = "manifestId")]
    pub manifest_id: String,
    /// Scene title.
    pub name: String,
    /// Parent scene 8-hex manifest IDs.
    #[serde(default)]
    pub parents: Vec<String>,
    /// First message UNIX timestamp (seconds) for chronological ordering.
    #[serde(default, rename = "firstMessageTimestamp")]
    pub first_message_timestamp: i64,
    /// Scene-local log tabs.
    #[serde(default, rename = "localTabs")]
    pub local_tabs: Vec<ExportedHtmlTab>,
}

/// Input request for [`export_standalone_html`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandaloneHtmlExportRequest {
    /// HTML `<title>` text.
    #[serde(rename = "pageTitle")]
    pub page_title: String,
    /// Initial visible header scene title.
    #[serde(rename = "initialSceneTitle")]
    pub initial_scene_title: String,
    /// Initial active scene 8-hex manifest ID.
    #[serde(rename = "initialSceneId")]
    pub initial_scene_id: String,
    /// Initial active tab DOM ID.
    #[serde(rename = "initialTabId")]
    pub initial_tab_id: String,
    /// Fallback title used for unnamed scenes in the metro popover.
    #[serde(default, rename = "fallbackTitle")]
    pub fallback_title: String,
    /// Whether to embed the interactive scene metro popover.
    #[serde(default, rename = "includeMetro")]
    pub include_metro: bool,
    /// Active Material You CSS custom properties (`--np-color-* -> value`).
    #[serde(default, rename = "themeTokens")]
    pub theme_tokens: BTreeMap<String, String>,
    /// Contents of `log-content.css`.
    #[serde(default, rename = "logContentCss")]
    pub log_content_css: String,
    /// Scenes to include.
    #[serde(default)]
    pub scenes: Vec<ExportedHtmlScene>,
    /// Room-wide global tabs.
    #[serde(default, rename = "globalTabs")]
    pub global_tabs: Vec<ExportedHtmlTab>,
    /// Optional deduplicated icon table (`iconId -> data:image/...` or safe image URL).
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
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
        || lower.starts_with("data:image/avif;")
        || lower.starts_with("data:image/svg+xml;")
        || (lower.starts_with('/') && !lower.starts_with("//"))
}

#[derive(Default)]
struct IconRegistry {
    by_url: HashMap<String, usize>,
    urls: Vec<String>,
}

impl IconRegistry {
    fn register(&mut self, url: &str) -> Option<usize> {
        let trimmed = url.trim();
        if !is_safe_image_url(trimmed) {
            return None;
        }
        if let Some(&idx) = self.by_url.get(trimmed) {
            return Some(idx);
        }
        let idx = self.urls.len();
        self.urls.push(trimmed.to_string());
        self.by_url.insert(trimmed.to_string(), idx);
        Some(idx)
    }

    fn render_css(&self) -> String {
        let mut css = String::new();
        for (idx, url) in self.urls.iter().enumerate() {
            let escaped = escape_css_url_string(url);
            let _ = writeln!(
                css,
                ".alht-ico-{idx} {{ background-image: url(\"{escaped}\"); }}"
            );
        }
        css
    }
}

fn escape_css_url_string(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for ch in url.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\a "),
            '\r' => out.push_str("\\d "),
            '\0' => {}
            '<' => out.push_str("\\3c "),
            _ => out.push(ch),
        }
    }
    out
}

fn render_avatar_html(
    icon_id: Option<&str>,
    icon_url: &str,
    icons: &BTreeMap<String, String>,
    registry: &mut IconRegistry,
) -> String {
    let effective_url = icon_id
        .and_then(|id| icons.get(id))
        .map(String::as_str)
        .unwrap_or(icon_url);
    if let Some(idx) = registry.register(effective_url) {
        format!(
            "<div class=\"message-avatar alht-avatar-img alht-ico-{idx}\" aria-hidden=\"true\"></div>"
        )
    } else {
        "<div class=\"message-avatar\" aria-hidden=\"true\"><svg class=\"alht-avatar-mark\" aria-hidden=\"true\"><use href=\"#alht-mark\"/></svg></div>".to_string()
    }
}

fn render_metro_popover_html(
    graph: &MetroGraph,
    active_scene_id: &str,
    fallback_title: &str,
) -> String {
    const LANE_GAP: usize = 24;
    const ROW_HEIGHT: usize = 40;
    const PAD_X: usize = 16;
    const PAD_Y: usize = 20;

    let lane_count = graph.lane_count.max(1);
    let svg_width = PAD_X * 2 + lane_count.saturating_sub(1) * LANE_GAP;
    let svg_height = (graph.nodes.len() * ROW_HEIGHT).max(ROW_HEIGHT);

    let mut pos_by_id: BTreeMap<ManifestId, (usize, usize)> = BTreeMap::new();
    let mut rows_html = String::new();
    let mut nodes_svg = String::new();

    for node in &graph.nodes {
        let id_hex = node.manifest_id.to_hex();
        let target = format!("scene-{id_hex}");
        let is_active = id_hex.eq_ignore_ascii_case(active_scene_id);
        let trimmed = node.name.trim();
        let display_title = if !trimmed.is_empty() {
            trimmed
        } else if !fallback_title.trim().is_empty() {
            fallback_title.trim()
        } else {
            "ログ"
        };
        let aria_label = if !trimmed.is_empty() {
            trimmed.to_string()
        } else {
            format!("シーン {id_hex}")
        };

        let cx = PAD_X + node.lane * LANE_GAP;
        let cy = PAD_Y + node.row * ROW_HEIGHT;
        pos_by_id.insert(node.manifest_id, (cx, cy));
        let color = LANE_COLORS[node.lane % LANE_COLORS.len()];

        let label_html = if !trimmed.is_empty() {
            format!(
                "<span class=\"alht-metro-row-label\">{}</span>",
                html_escape::encode_text(trimmed)
            )
        } else {
            String::new()
        };

        let _ = write!(
            rows_html,
            "<button type=\"button\" role=\"option\" aria-selected=\"{}\" aria-label=\"{}\" class=\"alht-metro-row{}\" style=\"height:{}px;padding-left:{}px\" data-scene-target=\"{}\" data-scene-title=\"{}\">{}</button>",
            if is_active { "true" } else { "false" },
            html_escape::encode_double_quoted_attribute(&aria_label),
            if is_active {
                " alht-metro-row-active"
            } else {
                ""
            },
            ROW_HEIGHT,
            svg_width + 8,
            html_escape::encode_double_quoted_attribute(&target),
            html_escape::encode_double_quoted_attribute(display_title),
            label_html,
        );

        let ring_cls = if is_active {
            "alht-metro-ring"
        } else {
            "alht-metro-ring alht-hidden"
        };
        let fill = if is_active {
            color
        } else {
            "var(--np-color-surface-container-highest)"
        };
        let dot_r = if is_active { 7 } else { 5 };
        let esc_target = html_escape::encode_double_quoted_attribute(&target);
        let _ = write!(
            nodes_svg,
            "<circle class=\"{ring_cls}\" data-scene-ring=\"{esc_target}\" cx=\"{cx}\" cy=\"{cy}\" r=\"10\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" opacity=\"0.35\" />"
        );
        let _ = write!(
            nodes_svg,
            "<circle class=\"alht-metro-node-hit\" data-scene-target=\"{esc_target}\" cx=\"{cx}\" cy=\"{cy}\" r=\"14\" fill=\"transparent\" />"
        );
        let _ = write!(
            nodes_svg,
            "<circle class=\"alht-metro-dot\" data-scene-dot=\"{esc_target}\" data-lane-color=\"{color}\" cx=\"{cx}\" cy=\"{cy}\" r=\"{dot_r}\" fill=\"{fill}\" stroke=\"{color}\" stroke-width=\"2\" />"
        );
    }

    let mut edges_svg = String::new();
    for edge in &graph.edges {
        let Some(&(x1, y1)) = pos_by_id.get(&edge.from) else {
            continue;
        };
        let Some(&(x2, y2)) = pos_by_id.get(&edge.to) else {
            continue;
        };
        let color = LANE_COLORS[edge.to_lane % LANE_COLORS.len()];
        let path_d = if x1 == x2 {
            format!("M {x1} {y1} L {x2} {y2}")
        } else {
            let mid_y = (y1 as f64 + y2 as f64) / 2.0;
            format!("M {x1} {y1} C {x1} {mid_y}, {x2} {mid_y}, {x2} {y2}")
        };
        let _ = write!(
            edges_svg,
            "<path d=\"{path_d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2.25\" stroke-linecap=\"round\" />"
        );
    }

    format!(
        "<div id=\"alht-metro-popover\" class=\"alht-metro-popover alht-hidden\" role=\"dialog\" aria-label=\"シーンメトロ\"><div class=\"alht-metro-canvas\" style=\"min-height:{svg_height}px\"><div class=\"alht-metro-rows\" role=\"listbox\" aria-label=\"シーン一覧\">{rows_html}</div><svg class=\"alht-metro-svg\" width=\"{svg_width}\" height=\"{svg_height}\" viewBox=\"0 0 {svg_width} {svg_height}\" aria-hidden=\"true\">{edges_svg}{nodes_svg}</svg></div></div>"
    )
}

fn render_tab_panel_html(
    tab: &ExportedHtmlTab,
    hidden: bool,
    icons: &BTreeMap<String, String>,
    registry: &mut IconRegistry,
) -> String {
    let hidden_cls = if hidden { " alht-hidden" } else { "" };
    let mut body = String::new();
    if tab.messages.is_empty() {
        body.push_str("<p class=\"alht-export-empty\">メッセージはありません。</p>");
    } else {
        for m in &tab.messages {
            let emotion_html = match m.emotion.as_deref().filter(|s| !s.is_empty()) {
                Some(e) => format!(
                    "<span class=\"message-emotion\">[{}]</span>",
                    html_escape::encode_text(e)
                ),
                None => String::new(),
            };
            let time_html = if m.time_text.is_empty() {
                String::new()
            } else {
                format!(
                    "<time class=\"message-time\">{}</time>",
                    html_escape::encode_text(&m.time_text)
                )
            };
            let edited_html = if m.edited {
                "<span class=\"message-edited\">(編集済み)</span>"
            } else {
                ""
            };
            let body_html = if let Some(ref pre) = m.body_html {
                if !pre.is_empty() {
                    pre.clone()
                } else if let Some(ref ast) = m.ast {
                    render_nodes_html(ast)
                } else {
                    html_escape::encode_text(&m.content).into_owned()
                }
            } else if let Some(ref ast) = m.ast {
                render_nodes_html(ast)
            } else {
                html_escape::encode_text(&m.content).into_owned()
            };
            let _ = write!(
                body,
                "<article class=\"message-card\"><div class=\"message-row\">{}<div class=\"message-content-col\"><div class=\"message-meta\"><span class=\"message-speaker\">{}</span>{emotion_html}{time_html}{edited_html}</div><div class=\"message-body\">{body_html}</div></div></div></article>",
                render_avatar_html(m.icon_id.as_deref(), &m.icon_url, icons, registry),
                html_escape::encode_text(&m.speaker),
            );
        }
    }
    format!(
        "<div class=\"alht-export-log-surface{hidden_cls}\" data-tab-panel=\"{}\">{body}</div>",
        html_escape::encode_double_quoted_attribute(&tab.id)
    )
}

fn build_tab_bar_html(
    scenes: &[&ExportedHtmlScene],
    active_scene_id: &str,
    global_tabs: &[ExportedHtmlTab],
    active_tab_id: &str,
) -> String {
    let mut local_groups = String::new();
    let mut has_any_local = false;
    for sc in scenes {
        if sc.local_tabs.is_empty() {
            continue;
        }
        has_any_local = true;
        let hidden_cls = if sc.manifest_id.eq_ignore_ascii_case(active_scene_id) {
            ""
        } else {
            " alht-hidden"
        };
        let _ = write!(
            local_groups,
            "<span class=\"alht-export-tab-group{hidden_cls}\" data-scene-tabs=\"scene-{}\">",
            html_escape::encode_double_quoted_attribute(&sc.manifest_id)
        );
        for t in &sc.local_tabs {
            let active = t.id == active_tab_id;
            let _ = write!(
                local_groups,
                "<button type=\"button\" class=\"alht-export-tab-btn{}\" aria-pressed=\"{}\" data-tab-target=\"{}\">{}</button>",
                if active { " active" } else { "" },
                if active { "true" } else { "false" },
                html_escape::encode_double_quoted_attribute(&t.id),
                html_escape::encode_text(&t.name),
            );
        }
        local_groups.push_str("</span>");
    }

    let divider = if has_any_local && !global_tabs.is_empty() {
        "<span class=\"alht-export-tab-divider\" aria-hidden=\"true\"></span>"
    } else {
        ""
    };

    let mut global_group = String::new();
    if !global_tabs.is_empty() {
        global_group.push_str("<span class=\"alht-export-tab-group\" data-global-tabs=\"true\">");
        for t in global_tabs {
            let active = t.id == active_tab_id;
            let _ = write!(
                global_group,
                "<button type=\"button\" class=\"alht-export-tab-btn{}\" aria-pressed=\"{}\" data-tab-target=\"{}\">{}</button>",
                if active { " active" } else { "" },
                if active { "true" } else { "false" },
                html_escape::encode_double_quoted_attribute(&t.id),
                html_escape::encode_text(&t.name),
            );
        }
        global_group.push_str("</span>");
    }

    format!(
        "<nav class=\"alht-export-tab-bar\" role=\"region\" aria-label=\"ログチャンネルタブ\">{local_groups}{divider}{global_group}</nav>"
    )
}

/// Renders a standalone Argenterie-styled HTML log document (with embedded Material You theme
/// tokens, `log-content.css`, optional interactive scene metro DAG popover, tabs, and rich text).
#[must_use]
pub fn export_standalone_html(req: &StandaloneHtmlExportRequest) -> String {
    let (ordered_scenes, metro_popover_html): (Vec<&ExportedHtmlScene>, Option<String>) =
        if req.include_metro && !req.scenes.is_empty() {
            let inputs: Vec<SceneInput> = req
                .scenes
                .iter()
                .filter_map(|s| {
                    let mid = s.manifest_id.parse::<ManifestId>().ok()?;
                    let parents = s
                        .parents
                        .iter()
                        .filter_map(|p| p.parse::<ManifestId>().ok())
                        .collect();
                    Some(SceneInput {
                        manifest_id: mid,
                        name: s.name.clone(),
                        parents,
                        first_message_timestamp: s.first_message_timestamp,
                    })
                })
                .collect();
            let graph = build_metro_graph(&inputs);
            let by_id: BTreeMap<String, &ExportedHtmlScene> = req
                .scenes
                .iter()
                .map(|s| (s.manifest_id.to_ascii_lowercase(), s))
                .collect();
            let ordered: Vec<&ExportedHtmlScene> = graph
                .nodes
                .iter()
                .filter_map(|n| by_id.get(&n.manifest_id.to_hex()).copied())
                .collect();
            let popover =
                render_metro_popover_html(&graph, &req.initial_scene_id, &req.fallback_title);
            (
                if ordered.is_empty() {
                    req.scenes.iter().collect()
                } else {
                    ordered
                },
                Some(popover),
            )
        } else {
            (req.scenes.iter().collect(), None)
        };

    let tab_bar_html = build_tab_bar_html(
        &ordered_scenes,
        &req.initial_scene_id,
        &req.global_tabs,
        &req.initial_tab_id,
    );

    let mut icon_registry = IconRegistry::default();
    let mut panels_html = String::new();
    for sc in &ordered_scenes {
        for t in &sc.local_tabs {
            panels_html.push_str(&render_tab_panel_html(
                t,
                t.id != req.initial_tab_id,
                &req.icons,
                &mut icon_registry,
            ));
        }
    }
    for t in &req.global_tabs {
        panels_html.push_str(&render_tab_panel_html(
            t,
            t.id != req.initial_tab_id,
            &req.icons,
            &mut icon_registry,
        ));
    }
    let icons_css = icon_registry.render_css();

    let mut theme_css = String::from(":root {\n  color-scheme: light dark;\n");
    for (k, v) in &req.theme_tokens {
        let _ = writeln!(theme_css, "  {k}: {v};");
    }
    theme_css.push_str("  --np-shape-corner-medium: 12px;\n  --np-shape-corner-extra-large: 24px;\n  --np-shape-corner-full: 9999px;\n}");

    let metro_control = match metro_popover_html {
        Some(pop) => format!(
            "<div class=\"alht-export-header-actions\"><button type=\"button\" id=\"alht-metro-toggle\" class=\"alht-export-icon-btn\" aria-label=\"シーンメトロ\" aria-expanded=\"false\" aria-controls=\"alht-metro-popover\">{ACCOUNT_TREE_SVG}</button>{pop}</div>"
        ),
        None => String::new(),
    };

    let safe_page_title = html_escape::encode_text(&req.page_title);
    let safe_scene_title = html_escape::encode_text(&req.initial_scene_title);

    format!(
        "<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{safe_page_title}</title>\n<style>\n{theme_css}\n{}\n{icons_css}</style>\n</head>\n<body class=\"alht-export-body\">\n{ALHALTE_MARK_SYMBOL}\n<div class=\"alht-export-container\">\n<div class=\"alht-export-topbar\">\n<header class=\"alht-export-header\"><h1 id=\"alht-scene-title\" class=\"alht-export-header-title\">{safe_scene_title}</h1>{metro_control}</header>\n{tab_bar_html}\n</div>\n<main class=\"alht-export-messages\">\n{panels_html}\n</main>\n</div>\n<script>{STANDALONE_JS}</script>\n</body>\n</html>\n",
        req.log_content_css
    )
}

/// Input payload for [`serialize_message_toml`] and [`export_scene_toml`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMessageTomlInput {
    /// 24-hex message head.
    pub head: String,
    /// UNIX timestamp.
    pub timestamp: i64,
    /// 32-hex entropy.
    pub entropy: String,
    /// 32-hex user ID (defaults to all-zero when empty).
    #[serde(default, rename = "userId")]
    pub user_id: String,
    /// Speaker name.
    pub speaker: String,
    /// Raw message content.
    pub content: String,
    /// Optional locked icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Optional locked standing picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Optional emotion tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emotion: Option<String>,
    /// Optional reply target head.
    #[serde(default, rename = "replyTo", skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Structured attachments (`[[message.attachments]]`).
    #[serde(default)]
    pub attachments: Vec<MessageAttachment>,
    /// Optional staging effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging: Option<String>,
    /// Optional state locks.
    #[serde(default)]
    pub locks: BTreeMap<String, BTreeMap<String, String>>,
    /// Optional locked Jargon extension `TinId`s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
}

/// Tab entry for single-scene TOML export ([`export_scene_toml`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSceneTomlTab {
    /// Tab display label.
    pub name: String,
    /// Ordered non-deleted messages in this tab.
    pub messages: Vec<ExportMessageTomlInput>,
}

/// Scene input payload for [`export_scene_toml`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSceneTomlInput {
    /// 8-hex scene manifest ID.
    #[serde(rename = "manifestId")]
    pub manifest_id: String,
    /// Scene display name.
    pub name: String,
    /// Parent 8-hex scene manifest IDs.
    #[serde(default)]
    pub parents: Vec<String>,
    /// Earliest message timestamp across exported tabs (0 if empty).
    #[serde(default, rename = "firstMessageTimestamp")]
    pub first_message_timestamp: i64,
    /// Exported tabs (local + readable global tabs).
    pub tabs: Vec<ExportSceneTomlTab>,
}

#[derive(Serialize)]
struct SingleMessageTomlDoc<'a> {
    message: SingleMessageTomlBody<'a>,
}

#[derive(Serialize)]
struct SingleMessageTomlBody<'a> {
    head: &'a str,
    timestamp: i64,
    entropy: &'a str,
    user_id: &'a str,
    speaker: &'a str,
    content: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    picture: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    emotion: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: &'a Vec<MessageAttachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    staging: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extensions: Option<&'a Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lock: &'a BTreeMap<String, BTreeMap<String, String>>,
}

fn to_message_toml_body<'a>(msg: &'a ExportMessageTomlInput) -> SingleMessageTomlBody<'a> {
    const ZERO_UID: &str = "00000000000000000000000000000000";
    let uid = if msg.user_id.trim().is_empty() {
        ZERO_UID
    } else {
        msg.user_id.trim()
    };
    SingleMessageTomlBody {
        head: &msg.head,
        timestamp: msg.timestamp,
        entropy: &msg.entropy,
        user_id: uid,
        speaker: &msg.speaker,
        content: &msg.content,
        icon: msg.icon.as_deref(),
        picture: msg.picture.as_deref(),
        emotion: msg.emotion.as_deref().filter(|s| !s.is_empty()),
        reply_to: msg.reply_to.as_deref().filter(|s| !s.is_empty()),
        attachments: &msg.attachments,
        staging: msg.staging.as_deref().filter(|s| !s.is_empty()),
        extensions: msg.extensions.as_ref(),
        lock: &msg.locks,
    }
}

/// Serializes a single resolved message into a canonical `[message]` TOML block.
pub fn serialize_message_toml(msg: &ExportMessageTomlInput) -> Result<String, OrfevreError> {
    let doc = SingleMessageTomlDoc {
        message: to_message_toml_body(msg),
    };
    Ok(toml::to_string(&doc)?)
}

#[derive(Serialize)]
struct SceneTomlDoc<'a> {
    scene: SceneTomlBody<'a>,
}

#[derive(Serialize)]
struct SceneTomlBody<'a> {
    manifest_id: &'a str,
    name: &'a str,
    parents: &'a Vec<String>,
    first_message_timestamp: i64,
    tabs: Vec<SceneTomlTabBody<'a>>,
}

#[derive(Serialize)]
struct SceneTomlTabBody<'a> {
    name: &'a str,
    messages: Vec<SingleMessageTomlBody<'a>>,
}

/// Serializes a single scene's resolved messages into a canonical `[scene]` TOML document.
pub fn export_scene_toml(scene: &ExportSceneTomlInput) -> Result<String, OrfevreError> {
    let doc = SceneTomlDoc {
        scene: SceneTomlBody {
            manifest_id: &scene.manifest_id,
            name: &scene.name,
            parents: &scene.parents,
            first_message_timestamp: scene.first_message_timestamp,
            tabs: scene
                .tabs
                .iter()
                .map(|tab| SceneTomlTabBody {
                    name: &tab.name,
                    messages: tab.messages.iter().map(to_message_toml_body).collect(),
                })
                .collect(),
        },
    };
    Ok(toml::to_string(&doc)?)
}
