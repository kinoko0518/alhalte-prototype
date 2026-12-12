//! Low-level CCFOLIA log inspection and Alhalte `channels/<16hex>.toml` builder.

use std::collections::{BTreeMap, BTreeSet};

use alhalte_core::{Address64, Entropy, Head96, ManifestId, UserId};
use serde::{Deserialize, Serialize};

use crate::ApporterError;
use crate::ccfolia::{CcfoliaLogFile, CcfoliaLogMessage, format_log_message_content};

/// Persisted message record matching `alhalte-banquette`'s `channels/<16hex>.toml` schema.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelMessageRecord {
    /// 96-bit message head `(manifest_id, channel_id, seq)`.
    pub head: Head96,
    /// Monotonic 1-based sequence number within the channel.
    pub seq: u32,
    /// UNIX timestamp in seconds.
    pub timestamp: i64,
    /// Deterministic 128-bit entropy.
    pub entropy: Entropy,
    /// Optional author `UserId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<UserId>,
    /// Raw UTF-8 TOML message payload bytes.
    pub payload: Vec<u8>,
}

/// Serializable `channels/<16hex>.toml` document accepted by `alhalte-banquette::import_room_zip`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelBackupDoc {
    /// Fixed 16-character lowercase hex channel address.
    pub address: String,
    /// Ordered channel messages.
    pub messages: Vec<ChannelMessageRecord>,
}

impl ChannelBackupDoc {
    /// Serializes this channel document into `channels/<16hex>.toml` format.
    pub fn to_toml(&self) -> Result<String, ApporterError> {
        Ok(toml::to_string(self)?)
    }
}

/// Options controlling CCFOLIA-to-Alhalte channel conversion.
#[derive(Clone, Debug)]
pub struct ChannelBuildOptions {
    /// Target Alhalte 64-bit channel address.
    pub address: Address64,
    /// Optional list of CCFOLIA `channelName` or `channel` IDs to include.
    /// Empty means include all messages from the input files.
    pub include_channels: Vec<String>,
    /// Optional list of CCFOLIA `channelName` or `channel` IDs to exclude.
    pub exclude_channels: Vec<String>,
    /// Optional author account ID assigned to generated messages.
    pub account_id: Option<UserId>,
    /// Optional mapping from speaker display name to Alhalte character `ManifestId`.
    pub speaker_map: BTreeMap<String, ManifestId>,
    /// When `true`, wraps messages with `extend.roll` into `{{roll|...}}` frozen-roll markers.
    pub freeze_rolls: bool,
}

impl ChannelBuildOptions {
    /// Creates default options for a target channel `address` with frozen-roll formatting enabled.
    #[must_use]
    pub fn new(address: Address64) -> Self {
        Self {
            address,
            include_channels: Vec::new(),
            exclude_channels: Vec::new(),
            account_id: None,
            speaker_map: BTreeMap::new(),
            freeze_rolls: true,
        }
    }
}

fn channel_matches(msg: &CcfoliaLogMessage, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|p| p == &msg.channel_name || p == &msg.channel)
}

fn deterministic_entropy(
    address: Address64,
    seq: u32,
    created_at_ms: i64,
    payload: &[u8],
) -> Entropy {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"apporter:ccfolia-channel:v1:");
    hasher.update(&address.0.to_be_bytes());
    hasher.update(&seq.to_be_bytes());
    hasher.update(&created_at_ms.to_be_bytes());
    hasher.update(payload);
    let digest = hasher.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest.as_bytes()[..16]);
    Entropy(out)
}

fn build_message_payload_toml(
    msg: &CcfoliaLogMessage,
    opts: &ChannelBuildOptions,
) -> Result<Vec<u8>, ApporterError> {
    let content = format_log_message_content(msg, opts.freeze_rolls);
    let mut msg_tbl = toml::map::Map::new();
    let speaker = msg.name.trim();
    if !speaker.is_empty() {
        msg_tbl.insert("speaker".into(), toml::Value::String(speaker.to_string()));
        if let Some(char_id) = opts.speaker_map.get(speaker) {
            msg_tbl.insert("character_id".into(), toml::Value::String(char_id.to_hex()));
        }
    }
    msg_tbl.insert("content".into(), toml::Value::String(content));

    let mut root = toml::map::Map::new();
    root.insert("message".into(), toml::Value::Table(msg_tbl));
    let serialized = toml::to_string(&toml::Value::Table(root))?;
    Ok(serialized.into_bytes())
}

/// Filters, chronologically sorts (`createdAt` ascending, stable tie-break), and converts
/// CCFOLIA log messages into an Alhalte [`ChannelBackupDoc`].
pub fn build_ccfolia_channel(
    logs: &[CcfoliaLogFile],
    opts: &ChannelBuildOptions,
) -> Result<ChannelBackupDoc, ApporterError> {
    let mut selected: Vec<(usize, &CcfoliaLogMessage)> = Vec::new();
    let mut order_idx = 0usize;

    for log in logs {
        for msg in &log.messages {
            let included =
                opts.include_channels.is_empty() || channel_matches(msg, &opts.include_channels);
            let excluded =
                !opts.exclude_channels.is_empty() && channel_matches(msg, &opts.exclude_channels);
            if included && !excluded {
                selected.push((order_idx, msg));
            }
            order_idx += 1;
        }
    }

    selected.sort_by_key(|(idx, msg)| (msg.created_at, *idx));

    let mut messages = Vec::with_capacity(selected.len());
    for (i, (_, msg)) in selected.into_iter().enumerate() {
        let seq = u32::try_from(i + 1).map_err(|_| {
            ApporterError::InvalidInput("channel message count exceeds u32::MAX".into())
        })?;
        let payload = build_message_payload_toml(msg, opts)?;
        let entropy = deterministic_entropy(opts.address, seq, msg.created_at, &payload);
        let timestamp = msg.created_at.div_euclid(1000);
        messages.push(ChannelMessageRecord {
            head: Head96::new(opts.address.manifest_id(), opts.address.local_id(), seq),
            seq,
            timestamp,
            entropy,
            account_id: opts.account_id,
            payload,
        });
    }

    Ok(ChannelBackupDoc {
        address: opts.address.to_hex(),
        messages,
    })
}

/// Summary of a single CCFOLIA log file produced by [`inspect_ccfolia_logs`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInspectSummary {
    /// Input filename or label.
    pub file: String,
    /// Total message count in this file.
    pub message_count: usize,
    /// Number of embedded base64 images in this file.
    pub embedded_image_count: usize,
    /// Earliest message `createdAt` (ms), if any.
    pub min_created_at_ms: Option<i64>,
    /// Latest message `createdAt` (ms), if any.
    pub max_created_at_ms: Option<i64>,
    /// Message counts grouped by `channelName`.
    pub channels: BTreeMap<String, usize>,
}

/// Aggregated speaker profile discovered across CCFOLIA log files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakerInspectSummary {
    /// Speaker display name.
    pub name: String,
    /// Total message count across all inspected files.
    pub message_count: usize,
    /// Distinct hex colors observed for this speaker.
    pub colors: Vec<String>,
    /// Distinct `iconImage` hashes observed for this speaker.
    pub icon_hashes: Vec<String>,
}

/// Complete inspection report across one or more CCFOLIA log files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectReport {
    /// Per-file summaries.
    pub files: Vec<FileInspectSummary>,
    /// Global message counts grouped by `channelName`.
    pub channels: BTreeMap<String, usize>,
    /// Aggregated speakers sorted by display name.
    pub speakers: Vec<SpeakerInspectSummary>,
    /// Total embedded image hashes found across all files.
    pub embedded_image_hashes: Vec<String>,
    /// `iconImage` hashes referenced by messages that were not embedded in any inspected file.
    pub missing_image_hashes: Vec<String>,
}

/// Inspects one or more `(label, CcfoliaLogFile)` pairs and produces a structured summary.
#[must_use]
pub fn inspect_ccfolia_logs(inputs: &[(String, CcfoliaLogFile)]) -> InspectReport {
    let mut files = Vec::with_capacity(inputs.len());
    let mut global_channels: BTreeMap<String, usize> = BTreeMap::new();
    let mut speaker_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut speaker_colors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut speaker_icons: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut embedded_hashes: BTreeSet<String> = BTreeSet::new();
    let mut referenced_hashes: BTreeSet<String> = BTreeSet::new();

    for (label, log) in inputs {
        for h in log.images.keys() {
            embedded_hashes.insert(h.clone());
        }
        let mut file_channels: BTreeMap<String, usize> = BTreeMap::new();
        let mut min_ts: Option<i64> = None;
        let mut max_ts: Option<i64> = None;

        for msg in &log.messages {
            let chan = if msg.channel_name.is_empty() {
                msg.channel.clone()
            } else {
                msg.channel_name.clone()
            };
            *file_channels.entry(chan.clone()).or_insert(0) += 1;
            *global_channels.entry(chan).or_insert(0) += 1;

            if msg.created_at > 0 {
                min_ts = Some(min_ts.map_or(msg.created_at, |cur| cur.min(msg.created_at)));
                max_ts = Some(max_ts.map_or(msg.created_at, |cur| cur.max(msg.created_at)));
            }

            let speaker = msg.name.trim().to_string();
            *speaker_counts.entry(speaker.clone()).or_insert(0) += 1;
            if !msg.color.trim().is_empty() {
                speaker_colors
                    .entry(speaker.clone())
                    .or_default()
                    .insert(msg.color.trim().to_string());
            }
            if let Some(ref icon) = msg.icon_image
                && !icon.trim().is_empty()
            {
                let hash = icon.trim().to_string();
                referenced_hashes.insert(hash.clone());
                speaker_icons.entry(speaker).or_default().insert(hash);
            }
        }

        files.push(FileInspectSummary {
            file: label.clone(),
            message_count: log.messages.len(),
            embedded_image_count: log.images.len(),
            min_created_at_ms: min_ts,
            max_created_at_ms: max_ts,
            channels: file_channels,
        });
    }

    let speakers = speaker_counts
        .into_iter()
        .map(|(name, message_count)| SpeakerInspectSummary {
            colors: speaker_colors
                .remove(&name)
                .map(|s| s.into_iter().collect())
                .unwrap_or_default(),
            icon_hashes: speaker_icons
                .remove(&name)
                .map(|s| s.into_iter().collect())
                .unwrap_or_default(),
            name,
            message_count,
        })
        .collect();

    let missing_image_hashes = referenced_hashes
        .difference(&embedded_hashes)
        .cloned()
        .collect();

    InspectReport {
        files,
        channels: global_channels,
        speakers,
        embedded_image_hashes: embedded_hashes.into_iter().collect(),
        missing_image_hashes,
    }
}
