//! Argenterie Scheme constants, `Generast` AST types, and leaf-key TOML conversion.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::OrfevreError;

/// Binding for a scene's tabletop state (`argenterie.scene.tabletop`).
pub const BINDING_SCENE_TABLETOP: &str = "argenterie.scene.tabletop";

/// Binding prefix for scene log channels (`argenterie.scene.log.<tab>`).
pub const BINDING_SCENE_LOG_PREFIX: &str = "argenterie.scene.log.";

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

/// Manifest scheme identifier for deleted (tombstone) manifests (`argenterie.tombstone`).
pub const SCHEME_TOMBSTONE: &str = "argenterie.tombstone";

/// AST node for formatted Jargon / Argenterie rich-text output.
///
/// Serialized with an internal `"type"` tag so `jargon/lib/generast.luau` produces identical JSON:
/// - `Text`: `{"type":"Text","text":"..."}`
/// - `Bold`: `{"type":"Bold","children":[...]}`
/// - `Italic`: `{"type":"Italic","children":[...]}`
/// - `Size`: `{"type":"Size","scale":1.5,"children":[...]}`
/// - `TextColor`: `{"type":"TextColor","rgba":4278190335,"children":[...]}`
/// - `Ruby`: `{"type":"Ruby","ruby":"...","children":[...]}`
/// - `Boten`: `{"type":"Boten","children":[...]}`
/// - `Bosen`: `{"type":"Bosen","children":[...]}`
/// - `Indent`: `{"type":"Indent","count":2,"children":[...]}`
/// - `LowFlying`: `{"type":"LowFlying","count":1,"children":[...]}`
/// - `Wrap`: `{"type":"Wrap","count":20,"children":[...]}`
/// - `Pill`: `{"type":"Pill","rgba":4278190335,"children":[...]}`
/// - `Freeze`: `{"type":"Freeze","children":[...]}`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum GenerastNode {
    /// Plain escaped text leaf.
    Text {
        /// Text content.
        text: String,
    },
    /// Bold (`<strong>`) span.
    Bold {
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Italic (`<em>`) span.
    Italic {
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Relative font scale (`em`) wrapper.
    Size {
        /// Font size multiplier in `em`.
        scale: f32,
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Foreground color wrapper (`0xRRGGBBAA`).
    TextColor {
        /// Packed 32-bit RGBA color (`0xRRGGBBAA`).
        rgba: u32,
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Ruby annotation (`<ruby>...<rt>...</rt></ruby>`).
    Ruby {
        /// Ruby annotation text.
        ruby: String,
        /// Annotated base nodes.
        children: Vec<GenerastNode>,
    },
    /// Emphasis dots (傍点, `alht-boten`).
    Boten {
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Emphasis underline/sideline (傍線, `alht-bosen`).
    Bosen {
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Leading indentation block (`padding-inline-start`).
    Indent {
        /// Indentation depth in `em`.
        count: u32,
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Trailing spacing / low-flying block (`padding-inline-end`).
    LowFlying {
        /// Trailing space count in `em`.
        count: u32,
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Line-wrap column constraint (`max-inline-size`).
    Wrap {
        /// Maximum inline column count in `em`.
        count: u32,
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Highlight pill badge (`background-color`).
    Pill {
        /// Packed 32-bit RGBA background color (`0xRRGGBBAA`).
        rgba: u32,
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
    /// Transparent grouping / freeze boundary.
    Freeze {
        /// Child AST nodes.
        children: Vec<GenerastNode>,
    },
}

impl GenerastNode {
    /// Creates a [`GenerastNode::Text`] leaf.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// Creates a [`GenerastNode::Bold`] node.
    #[must_use]
    pub fn bold(children: Vec<Self>) -> Self {
        Self::Bold { children }
    }

    /// Creates a [`GenerastNode::Italic`] node.
    #[must_use]
    pub fn italic(children: Vec<Self>) -> Self {
        Self::Italic { children }
    }

    /// Creates a [`GenerastNode::Size`] node.
    #[must_use]
    pub fn size(scale: f32, children: Vec<Self>) -> Self {
        Self::Size { scale, children }
    }

    /// Creates a [`GenerastNode::TextColor`] node.
    #[must_use]
    pub fn text_color(rgba: u32, children: Vec<Self>) -> Self {
        Self::TextColor { rgba, children }
    }

    /// Creates a [`GenerastNode::Ruby`] node.
    #[must_use]
    pub fn ruby(ruby: impl Into<String>, children: Vec<Self>) -> Self {
        Self::Ruby {
            ruby: ruby.into(),
            children,
        }
    }

    /// Creates a [`GenerastNode::Boten`] node.
    #[must_use]
    pub fn boten(children: Vec<Self>) -> Self {
        Self::Boten { children }
    }

    /// Creates a [`GenerastNode::Bosen`] node.
    #[must_use]
    pub fn bosen(children: Vec<Self>) -> Self {
        Self::Bosen { children }
    }

    /// Creates a [`GenerastNode::Indent`] node.
    #[must_use]
    pub fn indent(count: u32, children: Vec<Self>) -> Self {
        Self::Indent { count, children }
    }

    /// Creates a [`GenerastNode::LowFlying`] node.
    #[must_use]
    pub fn low_flying(count: u32, children: Vec<Self>) -> Self {
        Self::LowFlying { count, children }
    }

    /// Creates a [`GenerastNode::Wrap`] node.
    #[must_use]
    pub fn wrap(count: u32, children: Vec<Self>) -> Self {
        Self::Wrap { count, children }
    }

    /// Creates a [`GenerastNode::Pill`] node.
    #[must_use]
    pub fn pill(rgba: u32, children: Vec<Self>) -> Self {
        Self::Pill { rgba, children }
    }

    /// Creates a [`GenerastNode::Freeze`] node.
    #[must_use]
    pub fn freeze(children: Vec<Self>) -> Self {
        Self::Freeze { children }
    }
}

fn is_bare_toml_key(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn format_key_segment(segment: &str) -> String {
    if is_bare_toml_key(segment) {
        segment.to_string()
    } else {
        toml::Value::String(segment.to_string()).to_string()
    }
}

fn collect_leaves(
    prefix: &str,
    table: &toml::map::Map<String, toml::Value>,
    out: &mut BTreeMap<String, Vec<u8>>,
) {
    if table.is_empty() && !prefix.is_empty() {
        out.insert(prefix.to_string(), b"{}".to_vec());
        return;
    }

    for (key, value) in table {
        let seg = format_key_segment(key);
        let full_key = if prefix.is_empty() {
            seg
        } else {
            format!("{prefix}.{seg}")
        };
        match value {
            toml::Value::Table(sub) => collect_leaves(&full_key, sub, out),
            other => {
                out.insert(full_key, other.to_string().into_bytes());
            }
        }
    }
}

/// Flattens a TOML document into dotted leaf keys mapping to serialized TOML value bytes.
///
/// Nested tables become dotted keys (e.g. `argenterie.character.name`), with non-bare key
/// segments quoted as TOML strings. Each scalar or array leaf is serialized as valid TOML
/// value syntax UTF-8 bytes so it can be stored in `banquette` state KV entries and
/// reconstructed later with [`unflatten_toml_leaves`].
pub fn flatten_toml_leaves(toml_str: &str) -> Result<BTreeMap<String, Vec<u8>>, OrfevreError> {
    let val: toml::Value = toml::from_str(toml_str)?;
    let table = val
        .as_table()
        .ok_or_else(|| OrfevreError::InvalidToml("TOML root must be a table".into()))?;
    let mut out = BTreeMap::new();
    collect_leaves("", table, &mut out);
    Ok(out)
}

fn merge_toml_tables(
    dst: &mut toml::map::Map<String, toml::Value>,
    src: toml::map::Map<String, toml::Value>,
    path: &str,
) -> Result<(), OrfevreError> {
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
                    return Err(OrfevreError::InvalidToml(format!(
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
///
/// Each entry value must be valid UTF-8 representing a TOML value expression (as produced
/// by [`flatten_toml_leaves`]).
pub fn unflatten_toml_leaves(entries: &BTreeMap<String, Vec<u8>>) -> Result<String, OrfevreError> {
    let mut root = toml::map::Map::new();

    for (key, raw_bytes) in entries {
        if key.trim().is_empty() {
            return Err(OrfevreError::InvalidToml("leaf key cannot be empty".into()));
        }
        let val_str = std::str::from_utf8(raw_bytes).map_err(|e| {
            OrfevreError::InvalidToml(format!("leaf '{key}' value is not valid UTF-8: {e}"))
        })?;
        let line = format!("{key} = {val_str}");
        let parsed: toml::map::Map<String, toml::Value> = toml::from_str(&line)
            .map_err(|e| OrfevreError::InvalidToml(format!("invalid leaf entry '{key}': {e}")))?;
        merge_toml_tables(&mut root, parsed, "")?;
    }

    Ok(toml::to_string(&toml::Value::Table(root))?)
}
