//! `Generast` AST rendering to safe HTML and JSON serialization (`cuisinier`).

use std::fmt::Write;

use crate::OrfevreError;
use crate::generast::GenerastNode;

fn format_rgba(rgba: u32) -> String {
    let r = (rgba >> 24) & 0xff;
    let g = (rgba >> 16) & 0xff;
    let b = (rgba >> 8) & 0xff;
    match rgba & 0xff {
        0 => format!("rgba({r}, {g}, {b}, 0)"),
        0xff => format!("rgba({r}, {g}, {b}, 1)"),
        a => {
            let formatted = format!("{:.3}", f64::from(a) / 255.0);
            let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
            format!("rgba({r}, {g}, {b}, {trimmed})")
        }
    }
}

fn format_scale(scale: f32) -> String {
    let safe = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let s = format!("{safe:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() {
        "1".to_string()
    } else {
        trimmed.to_string()
    }
}

fn render_children(children: &[GenerastNode], out: &mut String) {
    for child in children {
        render_into(child, out);
    }
}

fn render_wrapped(open: &str, close: &str, children: &[GenerastNode], out: &mut String) {
    out.push_str(open);
    render_children(children, out);
    out.push_str(close);
}

fn render_styled(
    tag: &str,
    class: Option<&str>,
    style_val: &str,
    children: &[GenerastNode],
    out: &mut String,
) {
    let escaped = html_escape::encode_double_quoted_attribute(style_val);
    match class {
        Some(cls) => {
            let _ = write!(out, "<{tag} class=\"{cls}\" style=\"{escaped}\">");
        }
        None => {
            let _ = write!(out, "<{tag} style=\"{escaped}\">");
        }
    }
    render_children(children, out);
    let _ = write!(out, "</{tag}>");
}

fn render_into(node: &GenerastNode, out: &mut String) {
    match node {
        GenerastNode::Text { text } => out.push_str(&html_escape::encode_text(text)),
        GenerastNode::Bold { children } => render_wrapped("<strong>", "</strong>", children, out),
        GenerastNode::Italic { children } => render_wrapped("<em>", "</em>", children, out),
        GenerastNode::Size { scale, children } => render_styled(
            "span",
            None,
            &format!("font-size:{}em", format_scale(*scale)),
            children,
            out,
        ),
        GenerastNode::TextColor { rgba, children } => render_styled(
            "span",
            None,
            &format!("color:{}", format_rgba(*rgba)),
            children,
            out,
        ),
        GenerastNode::Ruby { ruby, children } => {
            out.push_str("<ruby>");
            render_children(children, out);
            out.push_str("<rt>");
            out.push_str(&html_escape::encode_text(ruby));
            out.push_str("</rt></ruby>");
        }
        GenerastNode::Boten { children } => {
            render_wrapped("<span class=\"alht-boten\">", "</span>", children, out);
        }
        GenerastNode::Bosen { children } => {
            render_wrapped("<span class=\"alht-bosen\">", "</span>", children, out);
        }
        GenerastNode::Indent { count, children } => render_styled(
            "div",
            Some("alht-indent"),
            &format!("padding-inline-start:{count}em"),
            children,
            out,
        ),
        GenerastNode::LowFlying { count, children } => render_styled(
            "div",
            Some("alht-low-flying"),
            &format!("padding-inline-end:{count}em"),
            children,
            out,
        ),
        GenerastNode::Wrap { count, children } => render_styled(
            "div",
            Some("alht-wrap"),
            &format!("max-inline-size:{count}em"),
            children,
            out,
        ),
        GenerastNode::Pill { rgba, children } => render_styled(
            "span",
            Some("alht-pill"),
            &format!("background-color:{}", format_rgba(*rgba)),
            children,
            out,
        ),
        GenerastNode::Freeze { children } => render_children(children, out),
    }
}

/// Renders a [`GenerastNode`] AST into HTML with full XSS and CSS-injection protection.
#[must_use]
pub fn render_html(node: &GenerastNode) -> String {
    let mut out = String::new();
    render_into(node, &mut out);
    out
}

/// Renders a slice of [`GenerastNode`]s sequentially into HTML.
#[must_use]
pub fn render_nodes_html(nodes: &[GenerastNode]) -> String {
    let mut out = String::new();
    render_children(nodes, &mut out);
    out
}

/// Serializes a [`GenerastNode`] into JSON.
pub fn to_json(node: &GenerastNode) -> Result<String, OrfevreError> {
    Ok(serde_json::to_string(node)?)
}

/// Deserializes a [`GenerastNode`] from JSON.
pub fn from_json(json: &str) -> Result<GenerastNode, OrfevreError> {
    Ok(serde_json::from_str(json)?)
}
