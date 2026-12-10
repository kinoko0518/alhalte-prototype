//! `Generast` AST rendering to safe HTML and JSON serialization (`cuisinier`).

use std::fmt::Write;

use crate::OrfevreError;
use crate::carte::GenerastNode;

fn format_rgba(rgba: u32) -> String {
    let r = (rgba >> 24) & 0xff;
    let g = (rgba >> 16) & 0xff;
    let b = (rgba >> 8) & 0xff;
    let alpha_byte = rgba & 0xff;
    match alpha_byte {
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

fn render_into(node: &GenerastNode, out: &mut String) {
    match node {
        GenerastNode::Text { text } => {
            out.push_str(&html_escape::encode_text(text));
        }
        GenerastNode::Bold { children } => {
            out.push_str("<strong>");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</strong>");
        }
        GenerastNode::Italic { children } => {
            out.push_str("<em>");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</em>");
        }
        GenerastNode::Size { scale, children } => {
            let style_val = format!("font-size:{}em", format_scale(*scale));
            let escaped_attr = html_escape::encode_double_quoted_attribute(&style_val);
            let _ = write!(out, "<span style=\"{escaped_attr}\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</span>");
        }
        GenerastNode::TextColor { rgba, children } => {
            let style_val = format!("color:{}", format_rgba(*rgba));
            let escaped_attr = html_escape::encode_double_quoted_attribute(&style_val);
            let _ = write!(out, "<span style=\"{escaped_attr}\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</span>");
        }
        GenerastNode::Ruby { ruby, children } => {
            out.push_str("<ruby>");
            for child in children {
                render_into(child, out);
            }
            out.push_str("<rt>");
            out.push_str(&html_escape::encode_text(ruby));
            out.push_str("</rt></ruby>");
        }
        GenerastNode::Boten { children } => {
            out.push_str("<span class=\"alht-boten\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</span>");
        }
        GenerastNode::Bosen { children } => {
            out.push_str("<span class=\"alht-bosen\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</span>");
        }
        GenerastNode::Indent { count, children } => {
            let style_val = format!("padding-inline-start:{count}em");
            let escaped_attr = html_escape::encode_double_quoted_attribute(&style_val);
            let _ = write!(out, "<div class=\"alht-indent\" style=\"{escaped_attr}\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</div>");
        }
        GenerastNode::LowFlying { count, children } => {
            let style_val = format!("padding-inline-end:{count}em");
            let escaped_attr = html_escape::encode_double_quoted_attribute(&style_val);
            let _ = write!(
                out,
                "<div class=\"alht-low-flying\" style=\"{escaped_attr}\">"
            );
            for child in children {
                render_into(child, out);
            }
            out.push_str("</div>");
        }
        GenerastNode::Wrap { count, children } => {
            let style_val = format!("max-inline-size:{count}em");
            let escaped_attr = html_escape::encode_double_quoted_attribute(&style_val);
            let _ = write!(out, "<div class=\"alht-wrap\" style=\"{escaped_attr}\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</div>");
        }
        GenerastNode::Pill { rgba, children } => {
            let style_val = format!("background-color:{}", format_rgba(*rgba));
            let escaped_attr = html_escape::encode_double_quoted_attribute(&style_val);
            let _ = write!(out, "<span class=\"alht-pill\" style=\"{escaped_attr}\">");
            for child in children {
                render_into(child, out);
            }
            out.push_str("</span>");
        }
        GenerastNode::Freeze { children } => {
            for child in children {
                render_into(child, out);
            }
        }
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
    for node in nodes {
        render_into(node, &mut out);
    }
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
