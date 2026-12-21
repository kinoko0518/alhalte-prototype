//! `Generast` rich-text AST types shared between Jargon and `orfevre` (`cuisinier` / `emporter`).

use serde::{Deserialize, Serialize};

/// AST node for formatted Jargon / Argenterie rich-text output.
///
/// Serialized with an internal `"type"` tag matching `jargon/lib/generast.luau`:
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
