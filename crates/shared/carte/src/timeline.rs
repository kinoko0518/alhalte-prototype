//! Channel message OverwrapMap resolution and Jargon state-lock world projection.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Address64;
use crate::schema::{
    MessageAttachment, normalize_manifest_id_hex, parse_toml_leaf, toml_to_json_value,
};

/// Raw catchup message item from `GET /banquette/{room}/channel/{hex}/catchup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCatchupMessage {
    /// 24-hex message head (`Head96`).
    pub head: String,
    /// Monotonic sequence number inside the channel.
    pub seq: u64,
    /// UNIX timestamp in seconds.
    pub timestamp: i64,
    /// 32-hex server-assigned entropy.
    pub entropy: String,
    /// Optional 32-hex posting account ID.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Raw TOML payload string.
    pub payload: String,
}

/// Resolved message entry after applying OverwrapMap (`Normal`/`Insert`/`Edit`/`Delete`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedOverwrapMessage {
    /// 24-hex message head.
    pub head: String,
    /// Original sequence number.
    pub seq: u64,
    /// Original UNIX timestamp.
    pub timestamp: i64,
    /// Effective 32-hex entropy (preserved from the original message on Edit).
    pub entropy: String,
    /// Original author 32-hex user ID (lowercase, empty if anonymous).
    #[serde(rename = "userId")]
    pub user_id: String,
    /// Optional speaker character manifest ID (8 lowercase hex).
    #[serde(rename = "characterId", skip_serializing_if = "Option::is_none")]
    pub character_id: Option<String>,
    /// Optional explicit speaker display name locked at send time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Optional locked icon `TinId`/URL captured at send time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Optional locked standing picture `TinId`/URL captured at send time (for NovelLayer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Optional emotion label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emotion: Option<String>,
    /// Raw message content text.
    pub content: String,
    /// Optional staging attribute override (e.g. `"shaking"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staging: Option<String>,
    /// Optional reply target head.
    #[serde(rename = "replyTo", skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Structured message attachments (`[[message.attachments]]`).
    pub attachments: Vec<MessageAttachment>,
    /// Referenced state snapshot locks (`addr_hex -> snap_id`).
    #[serde(rename = "snapRefs")]
    pub snap_refs: BTreeMap<String, u64>,
    /// Optional Jargon extension `TinId` pipeline locked at send time (`[message.lock].extensions`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
    /// Whether this message was edited.
    pub edited: bool,
    /// Whether this message was deleted.
    pub deleted: bool,
}

#[derive(Default)]
struct ParsedPayload {
    op: PayloadOp,
    target: Option<String>,
    character_id: Option<String>,
    speaker: Option<String>,
    icon: Option<String>,
    picture: Option<String>,
    emotion: Option<String>,
    content: Option<String>,
    staging: Option<String>,
    reply_to: Option<String>,
    attachments: Option<Vec<MessageAttachment>>,
    snap_refs: BTreeMap<String, u64>,
    extensions: Option<Vec<String>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PayloadOp {
    #[default]
    Normal,
    Edit,
    Delete,
    Insert,
}

fn parse_message_payload(raw: &str) -> ParsedPayload {
    let Ok(toml::Value::Table(root)) = toml::from_str::<toml::Value>(raw) else {
        return ParsedPayload::default();
    };
    let Some(toml::Value::Table(msg)) = root.get("message") else {
        return ParsedPayload::default();
    };

    let mut out = ParsedPayload::default();
    if let (Some(op_str), Some(target_str)) = (
        msg.get("op").and_then(toml::Value::as_str),
        msg.get("target").and_then(toml::Value::as_str),
    ) {
        out.op = match op_str {
            "edit" => PayloadOp::Edit,
            "delete" => PayloadOp::Delete,
            "insert" => PayloadOp::Insert,
            _ => PayloadOp::Normal,
        };
        if out.op != PayloadOp::Normal {
            out.target = Some(target_str.to_ascii_lowercase());
        }
    }

    out.character_id = msg
        .get("character_id")
        .and_then(toml::Value::as_str)
        .map(normalize_manifest_id_hex);
    out.speaker = msg
        .get("speaker")
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    out.icon = msg
        .get("icon")
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    out.picture = msg
        .get("picture")
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    out.emotion = msg
        .get("emotion")
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    out.content = msg
        .get("content")
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    out.staging = msg
        .get("staging")
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    out.reply_to = msg
        .get("reply_to")
        .and_then(toml::Value::as_str)
        .map(str::to_string);

    if let Some(toml::Value::Array(arr)) = msg.get("attachments") {
        let mut parsed_atts = Vec::with_capacity(arr.len());
        for item in arr {
            if let toml::Value::Table(tbl) = item
                && let Some(tin) = tbl.get("tin").and_then(toml::Value::as_str)
                && !tin.is_empty()
            {
                parsed_atts.push(MessageAttachment {
                    tin: tin.to_string(),
                    name: tbl
                        .get("name")
                        .and_then(toml::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    mime: tbl
                        .get("mime")
                        .and_then(toml::Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                });
            }
        }
        out.attachments = Some(parsed_atts);
    }

    if let Some(toml::Value::Table(lock)) = msg.get("lock") {
        if let Some(toml::Value::Table(snap)) = lock.get("snap") {
            for (addr_hex, snap_val) in snap {
                if let Some(n) = snap_val.as_integer().and_then(|v| u64::try_from(v).ok())
                    && n > 0
                {
                    out.snap_refs.insert(addr_hex.to_ascii_lowercase(), n);
                }
            }
        }
        if let Some(toml::Value::Array(exts)) = lock.get("extensions") {
            out.extensions = Some(
                exts.iter()
                    .filter_map(toml::Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            );
        }
    }

    out
}

/// Applies OverwrapMap (`Normal` / `Insert` / `Edit` / `Delete`) and author/ownership rules
/// to raw catchup messages ordered by `seq`.
#[must_use]
pub fn resolve_overwrap_timeline(
    raw_items: &[RawCatchupMessage],
    channel_owner_ids: &BTreeSet<String>,
    is_room_owner: bool,
) -> Vec<ResolvedOverwrapMessage> {
    let mut sorted: Vec<&RawCatchupMessage> = raw_items.iter().collect();
    sorted.sort_by_key(|m| m.seq);

    let mut timeline: Vec<String> = Vec::with_capacity(sorted.len());
    let mut by_head: BTreeMap<String, ResolvedOverwrapMessage> = BTreeMap::new();

    for raw in sorted {
        let parsed = parse_message_payload(&raw.payload);
        let head = raw.head.to_ascii_lowercase();
        let author = raw.account_id.as_deref().unwrap_or("").to_ascii_lowercase();

        match parsed.op {
            PayloadOp::Normal => {
                by_head.insert(
                    head.clone(),
                    ResolvedOverwrapMessage {
                        head: head.clone(),
                        seq: raw.seq,
                        timestamp: raw.timestamp,
                        entropy: raw.entropy.clone(),
                        user_id: author,
                        character_id: parsed.character_id,
                        speaker: parsed.speaker,
                        icon: parsed.icon,
                        picture: parsed.picture,
                        emotion: parsed.emotion,
                        content: parsed.content.unwrap_or_default(),
                        staging: parsed.staging,
                        reply_to: parsed.reply_to,
                        attachments: parsed.attachments.unwrap_or_default(),
                        snap_refs: parsed.snap_refs,
                        extensions: parsed.extensions,
                        edited: false,
                        deleted: false,
                    },
                );
                timeline.push(head);
            }
            PayloadOp::Insert => {
                let Some(target) = parsed.target.as_deref() else {
                    continue;
                };
                let valid = by_head
                    .get(target)
                    .is_some_and(|target_entry| target_entry.seq < raw.seq);
                if !valid {
                    continue;
                }
                by_head.insert(
                    head.clone(),
                    ResolvedOverwrapMessage {
                        head: head.clone(),
                        seq: raw.seq,
                        timestamp: raw.timestamp,
                        entropy: raw.entropy.clone(),
                        user_id: author,
                        character_id: parsed.character_id,
                        speaker: parsed.speaker,
                        icon: parsed.icon,
                        picture: parsed.picture,
                        emotion: parsed.emotion,
                        content: parsed.content.unwrap_or_default(),
                        staging: parsed.staging,
                        reply_to: parsed.reply_to,
                        attachments: parsed.attachments.unwrap_or_default(),
                        snap_refs: parsed.snap_refs,
                        extensions: parsed.extensions,
                        edited: false,
                        deleted: false,
                    },
                );
                if let Some(pos) = timeline.iter().position(|h| h == target) {
                    timeline.insert(pos, head);
                }
            }
            PayloadOp::Edit => {
                let Some(target) = parsed.target.as_deref() else {
                    continue;
                };
                let Some(orig) = by_head.get_mut(target) else {
                    continue;
                };
                if orig.seq >= raw.seq || orig.deleted {
                    continue;
                }
                let can_mod = (!author.is_empty() && author == orig.user_id)
                    || channel_owner_ids.contains(&author)
                    || is_room_owner;
                if !can_mod {
                    continue;
                }
                // Preserve original entropy, snap_refs, and locked extensions on edit
                // so editing cannot reroll dice or alter locked state references.
                if let Some(c) = parsed.content {
                    orig.content = c;
                }
                if let Some(s) = parsed.speaker {
                    orig.speaker = Some(s);
                }
                if let Some(c) = parsed.character_id {
                    orig.character_id = Some(c);
                }
                if let Some(i) = parsed.icon {
                    orig.icon = Some(i);
                }
                if let Some(p) = parsed.picture {
                    orig.picture = Some(p);
                }
                if let Some(e) = parsed.emotion {
                    orig.emotion = Some(e);
                }
                if let Some(st) = parsed.staging {
                    orig.staging = Some(st);
                }
                if let Some(r) = parsed.reply_to {
                    orig.reply_to = Some(r);
                }
                if let Some(a) = parsed.attachments {
                    orig.attachments = a;
                }
                orig.edited = true;
            }
            PayloadOp::Delete => {
                let Some(target) = parsed.target.as_deref() else {
                    continue;
                };
                let Some(orig) = by_head.get_mut(target) else {
                    continue;
                };
                if orig.seq >= raw.seq {
                    continue;
                }
                let can_mod = (!author.is_empty() && author == orig.user_id)
                    || channel_owner_ids.contains(&author)
                    || is_room_owner;
                if !can_mod {
                    continue;
                }
                orig.deleted = true;
            }
        }
    }

    timeline
        .into_iter()
        .filter_map(|h| by_head.remove(&h))
        .collect()
}

/// Maps Jargon-declared status/parameter keys (e.g. `me.status.HP.value`,
/// `me.status.HP.max`, `<charId>.parameter.SAN`, `me.status.*`) to canonical state leaf keys
/// stored in `argenterie.character.status`.
#[must_use]
pub fn resolve_character_status_snapshot_keys(
    declared_keys: &[String],
    char_manifest_id: &str,
    all_status_keys: &[String],
) -> Vec<String> {
    let norm_char = normalize_manifest_id_hex(char_manifest_id);
    let prefix_char = format!("{norm_char}.");
    let mut out = BTreeSet::new();

    for raw in declared_keys {
        let key = if let Some(rest) = raw.strip_prefix("me.") {
            rest
        } else if let Some(rest) = raw.strip_prefix(&prefix_char) {
            rest
        } else {
            raw.as_str()
        };

        if key == "status.*" || key == "*" {
            for k in all_status_keys {
                if key == "*" || k.starts_with("argenterie.status.") {
                    out.insert(k.clone());
                }
            }
            continue;
        }
        if key == "parameter.*" {
            for k in all_status_keys {
                if k.starts_with("argenterie.parameter.") {
                    out.insert(k.clone());
                }
            }
            continue;
        }
        if let Some(rest) = key.strip_prefix("status.") {
            out.insert(format!("argenterie.status.{rest}"));
            continue;
        }
        if let Some(label) = key.strip_prefix("parameter.") {
            out.insert(format!("argenterie.parameter.{label}"));
            continue;
        }
        out.insert(key.to_string());
    }

    out.into_iter().collect()
}

/// Speaker character state-address metadata required for [`build_world_from_locks`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakerLockTarget {
    /// Character manifest ID (8 lowercase hex).
    #[serde(rename = "manifestId")]
    pub manifest_id: String,
    /// Status state 16-hex address.
    #[serde(rename = "statusStateAddr")]
    pub status_state_addr: String,
    /// Secret state 16-hex address.
    #[serde(rename = "secretStateAddr")]
    pub secret_state_addr: String,
    /// Whether the current viewer has read permission on the character's status state.
    #[serde(rename = "canReadStatus")]
    pub can_read_status: bool,
}

/// Projected Jargon VM `world` map plus access-denial lists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JargonWorldProjection {
    /// Desugared world key-value map.
    pub world: BTreeMap<String, serde_json::Value>,
    /// Explicit denied keys.
    #[serde(rename = "deniedKeys")]
    pub denied_keys: Vec<String>,
    /// Denied key prefixes.
    #[serde(rename = "deniedPrefixes")]
    pub denied_prefixes: Vec<String>,
}

/// Projects locked state snapshots into a Jargon `world` map and `deniedKeys` / `deniedPrefixes`.
#[must_use]
pub fn build_world_from_locks(
    locks: &BTreeMap<String, BTreeMap<String, String>>,
    speaker: Option<&SpeakerLockTarget>,
    denied_state_addrs: &BTreeSet<String>,
) -> JargonWorldProjection {
    let mut out = JargonWorldProjection::default();

    for (addr_hex, kv) in locks {
        let norm_addr = addr_hex.to_ascii_lowercase();
        let manifest_hex = norm_addr
            .parse::<Address64>()
            .map(|a| a.manifest_id().to_hex())
            .unwrap_or_else(|_| norm_addr.chars().take(8).collect());
        let is_char_status =
            speaker.is_some_and(|s| norm_addr == s.status_state_addr.to_ascii_lowercase());
        let is_char_secret =
            speaker.is_some_and(|s| norm_addr == s.secret_state_addr.to_ascii_lowercase());

        for (k, raw_val) in kv {
            let parsed_val = parse_toml_leaf(raw_val)
                .map(|v| toml_to_json_value(&v))
                .unwrap_or_else(|_| serde_json::Value::String(raw_val.clone()));

            out.world
                .insert(format!("{norm_addr}.{k}"), parsed_val.clone());

            if is_char_status {
                if let Some(rest) = k.strip_prefix("argenterie.status.") {
                    out.world
                        .insert(format!("{manifest_hex}.status.{rest}"), parsed_val);
                } else if let Some(label) = k.strip_prefix("argenterie.parameter.") {
                    out.world
                        .insert(format!("{manifest_hex}.parameter.{label}"), parsed_val);
                } else {
                    out.world
                        .insert(format!("{manifest_hex}.status.{k}"), parsed_val);
                }
            } else if is_char_secret {
                let clean = k.strip_prefix("secret.").unwrap_or(k);
                out.world
                    .insert(format!("{manifest_hex}.secret.{clean}"), parsed_val);
            } else {
                out.world.insert(format!("{manifest_hex}.{k}"), parsed_val);
            }
        }
    }

    if let Some(sp) = speaker {
        let status_addr = sp.status_state_addr.to_ascii_lowercase();
        let secret_addr = sp.secret_state_addr.to_ascii_lowercase();
        if !locks.keys().any(|a| a.eq_ignore_ascii_case(&secret_addr)) {
            out.denied_prefixes
                .push(format!("{}.secret.", sp.manifest_id));
            out.denied_keys
                .push(format!("{}.secret.pepper", sp.manifest_id));
        }
        let has_status_lock = locks.keys().any(|a| a.eq_ignore_ascii_case(&status_addr));
        let status_denied =
            denied_state_addrs.contains(&status_addr) || (!sp.can_read_status && !has_status_lock);
        if status_denied {
            out.denied_prefixes
                .push(format!("{}.status.", sp.manifest_id));
            out.denied_prefixes
                .push(format!("{}.parameter.", sp.manifest_id));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overwrap_applies_insert_edit_delete_with_author_and_structured_attachments() {
        let alice = "1".repeat(32);
        let bob = "2".repeat(32);
        let raw = vec![
            RawCatchupMessage {
                head: "000000000000000100000001".into(),
                seq: 1,
                timestamp: 100,
                entropy: "a".repeat(32),
                account_id: Some(alice.clone()),
                payload: "[message]\nspeaker = \"Alice\"\nicon = \"11\"\npicture = \"22\"\ncontent = \"hello\"\n[[message.attachments]]\ntin = \"00\"\nname = \"a|b.png\"\nmime = \"image/png\"\n[message.lock]\nextensions = [\"aaaa\"]\n[message.lock.snap]\n0000000200000002 = 7\n".into(),
            },
            RawCatchupMessage {
                head: "000000000000000100000002".into(),
                seq: 2,
                timestamp: 101,
                entropy: "b".repeat(32),
                account_id: Some(bob.clone()),
                payload: "[message]\nop = \"edit\"\ntarget = \"000000000000000100000001\"\ncontent = \"hijack\"\n".into(),
            },
            RawCatchupMessage {
                head: "000000000000000100000003".into(),
                seq: 3,
                timestamp: 102,
                entropy: "c".repeat(32),
                account_id: Some(alice.clone()),
                payload: "[message]\nop = \"edit\"\ntarget = \"000000000000000100000001\"\ncontent = \"edited\"\n".into(),
            },
        ];

        let resolved = resolve_overwrap_timeline(&raw, &BTreeSet::new(), false);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].content, "edited");
        assert!(resolved[0].edited);
        assert_eq!(resolved[0].entropy, "a".repeat(32));
        assert_eq!(resolved[0].snap_refs.get("0000000200000002"), Some(&7));
        assert_eq!(resolved[0].extensions, Some(vec!["aaaa".to_string()]));
        assert_eq!(resolved[0].picture.as_deref(), Some("22"));
        assert_eq!(resolved[0].attachments.len(), 1);
        assert_eq!(resolved[0].attachments[0].name, "a|b.png");
    }
}
