//! Client-side channel and state cache synchronization (`garcon`).

use std::collections::{BTreeMap, HashSet};

use alhalte_core::{Address64, Entropy, Head96, TinId, UserId};
use serde::{Deserialize, Serialize};

use crate::OrfevreError;

/// Overwrap resolution map keyed by original message [`Head96`].
///
/// - Absent key: original message is unchanged.
/// - `Some(msg)`: original message was replaced by an `Edit` operation.
/// - `None`: original message was removed by a `Delete` operation.
pub type OverwrapMap = BTreeMap<Head96, Option<ResolvedMessage>>;

/// Raw channel message received from `banquette` `channel/catchup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawChannelMessage {
    /// 96-bit `(manifest_id, channel_id, seq)` message identifier.
    pub head: Head96,
    /// Server-assigned UNIX timestamp in seconds.
    pub timestamp: i64,
    /// Server-assigned 128-bit cryptographic entropy.
    pub entropy: Entropy,
    /// Sender account identifier.
    pub user_id: UserId,
    /// Raw UTF-8 TOML payload bytes submitted by the sender.
    pub payload: Vec<u8>,
}

/// Resolved channel message after lock injection and OverwrapMap evaluation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedMessage {
    /// Message [`Head96`] (preserved from original message when edited).
    pub head: Head96,
    /// Original message UNIX timestamp in seconds.
    pub timestamp: i64,
    /// Message entropy (updated on edit to match the active payload).
    pub entropy: Entropy,
    /// Original author's [`UserId`].
    pub user_id: UserId,
    /// Resolved state lock snapshots keyed by 64-bit state [`Address64`].
    pub locks: BTreeMap<Address64, BTreeMap<String, String>>,
    /// Combined TOML representation of this message including metadata and `[message.lock.<16hex>]`.
    pub combined_toml: String,
}

/// Outcome returned by [`ChannelCache::reconcile_server_head`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconcileAction {
    /// Local head is behind or equal to server head; catchup from `fetch_after`.
    Catchup {
        /// Sequence number to pass to `catchup?after={fetch_after}`.
        fetch_after: u32,
    },
    /// Local head exceeded server head (e.g. server reset/rollback); archived conflict and rewound.
    ConflictRewound {
        /// Archive key under `.conflict-<8hex>`.
        archive_key: String,
        /// Sequence number to catch up from (`0`).
        fetch_after: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MessageOp {
    Normal,
    Edit(Head96),
    Delete(Head96),
    Insert(Head96),
}

/// Client-side cache for an append-only `banquette` channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelCache {
    local_head_seq: u32,
    raw_messages: BTreeMap<u32, RawChannelMessage>,
    locks_cache: BTreeMap<(Address64, u64), BTreeMap<String, String>>,
    conflicts: BTreeMap<String, String>,
    overwrap: OverwrapMap,
    resolved_messages: Vec<ResolvedMessage>,
    resolved_cache: String,
}

impl ChannelCache {
    /// Creates an empty [`ChannelCache`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the highest sequence number ingested into this cache (`0` if empty).
    #[must_use]
    pub const fn local_head_seq(&self) -> u32 {
        self.local_head_seq
    }

    /// Returns archived conflict snapshots keyed by `.conflict-<8hex>`.
    #[must_use]
    pub const fn conflicts(&self) -> &BTreeMap<String, String> {
        &self.conflicts
    }

    /// Returns the latest [`OverwrapMap`] built during ingestion.
    #[must_use]
    pub const fn overwrap(&self) -> &OverwrapMap {
        &self.overwrap
    }

    /// Returns the currently resolved visible messages in display order.
    #[must_use]
    pub fn resolved_messages(&self) -> &[ResolvedMessage] {
        &self.resolved_messages
    }

    /// Returns the combined `\n\n`-separated TOML cache string.
    #[must_use]
    pub fn resolved_cache(&self) -> &str {
        &self.resolved_cache
    }

    /// Reconciles local head sequence against the server's reported `server_head_seq`.
    ///
    /// If `local_head_seq > server_head_seq`, archives the existing resolved cache under
    /// `.conflict-<8hex>` (deterministic BLAKE3 prefix of the archived content), clears active
    /// state, and rewinds `local_head_seq` to `0`.
    pub fn reconcile_server_head(&mut self, server_head_seq: u32) -> ReconcileAction {
        if self.local_head_seq > server_head_seq {
            let archived = std::mem::take(&mut self.resolved_cache);
            let hash_hex = TinId::hash_bytes(archived.as_bytes()).to_hex();
            let archive_key = format!(".conflict-{}", &hash_hex[..8]);
            self.conflicts.insert(archive_key.clone(), archived);
            self.raw_messages.clear();
            self.locks_cache.clear();
            self.overwrap.clear();
            self.resolved_messages.clear();
            self.local_head_seq = 0;
            ReconcileAction::ConflictRewound {
                archive_key,
                fetch_after: 0,
            }
        } else {
            ReconcileAction::Catchup {
                fetch_after: self.local_head_seq,
            }
        }
    }

    /// Ingests raw messages and resolved lock snapshots, applying `OverwrapMap` rules and
    /// formatting the combined `\n\n`-separated TOML cache.
    pub fn ingest_messages(
        &mut self,
        messages: &[RawChannelMessage],
        resolved_locks: &BTreeMap<(Address64, u64), BTreeMap<String, String>>,
        channel_owners: &HashSet<UserId>,
    ) -> Result<Vec<ResolvedMessage>, OrfevreError> {
        for msg in messages {
            self.raw_messages.insert(msg.head.seq, msg.clone());
        }
        for (k, v) in resolved_locks {
            self.locks_cache.insert(*k, v.clone());
        }
        self.local_head_seq = self.raw_messages.keys().next_back().copied().unwrap_or(0);

        let mut timeline: Vec<Head96> = Vec::new();
        let mut base_messages: BTreeMap<Head96, ResolvedMessage> = BTreeMap::new();
        let mut overwrap: OverwrapMap = BTreeMap::new();

        for raw_msg in self.raw_messages.values() {
            let payload_str = std::str::from_utf8(&raw_msg.payload).map_err(|e| {
                OrfevreError::InvalidMessage(format!(
                    "message {} payload is not valid UTF-8: {e}",
                    raw_msg.head
                ))
            })?;
            let root_val: toml::Value = toml::from_str(payload_str).map_err(|e| {
                OrfevreError::InvalidMessage(format!(
                    "message {} payload TOML parse error: {e}",
                    raw_msg.head
                ))
            })?;
            let mut root_table = match root_val {
                toml::Value::Table(t) => t,
                _ => {
                    return Err(OrfevreError::InvalidMessage(format!(
                        "message {} payload root must be a TOML table",
                        raw_msg.head
                    )));
                }
            };

            let op = parse_message_op(raw_msg.head, &root_table)?;
            let locks = extract_resolved_locks(&root_table, &self.locks_cache)?;

            match op {
                MessageOp::Normal => {
                    let combined_toml = build_combined_toml(
                        raw_msg.head,
                        raw_msg.timestamp,
                        raw_msg.entropy,
                        raw_msg.user_id,
                        &mut root_table,
                        &locks,
                    )?;
                    let resolved = ResolvedMessage {
                        head: raw_msg.head,
                        timestamp: raw_msg.timestamp,
                        entropy: raw_msg.entropy,
                        user_id: raw_msg.user_id,
                        locks,
                        combined_toml,
                    };
                    base_messages.insert(raw_msg.head, resolved);
                    timeline.push(raw_msg.head);
                }
                MessageOp::Insert(target) => {
                    if !is_valid_earlier_target(raw_msg.head, target, &base_messages) {
                        continue;
                    }
                    let combined_toml = build_combined_toml(
                        raw_msg.head,
                        raw_msg.timestamp,
                        raw_msg.entropy,
                        raw_msg.user_id,
                        &mut root_table,
                        &locks,
                    )?;
                    let resolved = ResolvedMessage {
                        head: raw_msg.head,
                        timestamp: raw_msg.timestamp,
                        entropy: raw_msg.entropy,
                        user_id: raw_msg.user_id,
                        locks,
                        combined_toml,
                    };
                    base_messages.insert(raw_msg.head, resolved);
                    if let Some(pos) = timeline.iter().position(|h| *h == target) {
                        // Latest insert targeting `target` takes the slot directly above `target`.
                        timeline.insert(pos, raw_msg.head);
                    }
                }
                MessageOp::Edit(target) => {
                    if !is_valid_earlier_target(raw_msg.head, target, &base_messages) {
                        continue;
                    }
                    let Some(orig) = base_messages.get(&target) else {
                        continue;
                    };
                    if raw_msg.user_id != orig.user_id && !channel_owners.contains(&raw_msg.user_id)
                    {
                        continue;
                    }
                    if matches!(overwrap.get(&target), Some(None)) {
                        // Edit on an already-Deleted message keeps it Deleted.
                        continue;
                    }
                    let combined_toml = build_combined_toml(
                        orig.head,
                        orig.timestamp,
                        raw_msg.entropy,
                        orig.user_id,
                        &mut root_table,
                        &locks,
                    )?;
                    let edited = ResolvedMessage {
                        head: orig.head,
                        timestamp: orig.timestamp,
                        entropy: raw_msg.entropy,
                        user_id: orig.user_id,
                        locks,
                        combined_toml,
                    };
                    overwrap.insert(target, Some(edited));
                }
                MessageOp::Delete(target) => {
                    if !is_valid_earlier_target(raw_msg.head, target, &base_messages) {
                        continue;
                    }
                    let Some(orig) = base_messages.get(&target) else {
                        continue;
                    };
                    if raw_msg.user_id != orig.user_id && !channel_owners.contains(&raw_msg.user_id)
                    {
                        continue;
                    }
                    overwrap.insert(target, None);
                }
            }
        }

        let mut output = Vec::with_capacity(timeline.len());
        let mut blocks = Vec::with_capacity(timeline.len());
        for head in timeline {
            match overwrap.get(&head) {
                None => {
                    if let Some(msg) = base_messages.get(&head) {
                        blocks.push(msg.combined_toml.trim_end().to_string());
                        output.push(msg.clone());
                    }
                }
                Some(Some(edited)) => {
                    blocks.push(edited.combined_toml.trim_end().to_string());
                    output.push(edited.clone());
                }
                Some(None) => {}
            }
        }

        self.overwrap = overwrap;
        self.resolved_messages = output.clone();
        self.resolved_cache = if blocks.is_empty() {
            String::new()
        } else {
            let mut joined = blocks.join("\n\n");
            joined.push_str("\n\n");
            joined
        };

        Ok(output)
    }
}

fn is_valid_earlier_target(
    op_head: Head96,
    target: Head96,
    base_messages: &BTreeMap<Head96, ResolvedMessage>,
) -> bool {
    target.channel_address() == op_head.channel_address()
        && target.seq < op_head.seq
        && base_messages.contains_key(&target)
}

fn parse_message_op(
    head: Head96,
    root_table: &toml::map::Map<String, toml::Value>,
) -> Result<MessageOp, OrfevreError> {
    let Some(msg_val) = root_table.get("message") else {
        return Ok(MessageOp::Normal);
    };
    let msg_tbl = msg_val.as_table().ok_or_else(|| {
        OrfevreError::InvalidMessage(format!("message {head} [message] must be a table"))
    })?;

    if let Some(op_str) = msg_tbl.get("op").and_then(toml::Value::as_str) {
        let target_str = msg_tbl
            .get("target")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| {
                OrfevreError::InvalidMessage(format!(
                    "message {head} with op '{op_str}' missing string target"
                ))
            })?;
        let target: Head96 = target_str.parse()?;
        return match op_str {
            "edit" => Ok(MessageOp::Edit(target)),
            "delete" => Ok(MessageOp::Delete(target)),
            "insert" => Ok(MessageOp::Insert(target)),
            other => Err(OrfevreError::InvalidMessage(format!(
                "message {head} unknown op '{other}'"
            ))),
        };
    }

    if let Some(target_str) = msg_tbl.get("edit").and_then(toml::Value::as_str) {
        return Ok(MessageOp::Edit(target_str.parse()?));
    }
    if let Some(target_str) = msg_tbl.get("delete").and_then(toml::Value::as_str) {
        return Ok(MessageOp::Delete(target_str.parse()?));
    }
    if let Some(target_str) = msg_tbl.get("insert").and_then(toml::Value::as_str) {
        return Ok(MessageOp::Insert(target_str.parse()?));
    }

    Ok(MessageOp::Normal)
}

fn extract_resolved_locks(
    root_table: &toml::map::Map<String, toml::Value>,
    locks_cache: &BTreeMap<(Address64, u64), BTreeMap<String, String>>,
) -> Result<BTreeMap<Address64, BTreeMap<String, String>>, OrfevreError> {
    let mut out = BTreeMap::new();
    let Some(msg_tbl) = root_table.get("message").and_then(toml::Value::as_table) else {
        return Ok(out);
    };
    let Some(lock_tbl) = msg_tbl.get("lock").and_then(toml::Value::as_table) else {
        return Ok(out);
    };
    let Some(snap_tbl) = lock_tbl.get("snap").and_then(toml::Value::as_table) else {
        return Ok(out);
    };

    for (addr_hex, snap_val) in snap_tbl {
        let addr: Address64 = addr_hex.parse()?;
        let snap_i64 = snap_val.as_integer().ok_or_else(|| {
            OrfevreError::InvalidMessage(format!(
                "lock snap for address {addr_hex} must be an integer"
            ))
        })?;
        let snap_id = u64::try_from(snap_i64).map_err(|_| {
            OrfevreError::InvalidMessage(format!(
                "lock snap for address {addr_hex} cannot be negative: {snap_i64}"
            ))
        })?;
        if let Some(entries) = locks_cache.get(&(addr, snap_id)) {
            out.insert(addr, entries.clone());
        }
    }

    Ok(out)
}

fn build_combined_toml(
    head: Head96,
    timestamp: i64,
    entropy: Entropy,
    user_id: UserId,
    root_table: &mut toml::map::Map<String, toml::Value>,
    locks: &BTreeMap<Address64, BTreeMap<String, String>>,
) -> Result<String, OrfevreError> {
    let msg_entry = root_table
        .entry("message".to_string())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let msg_tbl = msg_entry.as_table_mut().ok_or_else(|| {
        OrfevreError::InvalidMessage(format!("message {head} [message] must be a table"))
    })?;

    msg_tbl.remove("op");
    msg_tbl.remove("target");
    msg_tbl.remove("edit");
    msg_tbl.remove("delete");
    msg_tbl.remove("insert");

    msg_tbl.insert("head".into(), toml::Value::String(head.to_hex()));
    msg_tbl.insert("timestamp".into(), toml::Value::Integer(timestamp));
    msg_tbl.insert("entropy".into(), toml::Value::String(entropy.to_hex()));
    msg_tbl.insert("user_id".into(), toml::Value::String(user_id.to_hex()));

    if let Some(toml::Value::Table(lock_tbl)) = msg_tbl.get_mut("lock") {
        lock_tbl.remove("snap");
        if lock_tbl.is_empty() && locks.is_empty() {
            msg_tbl.remove("lock");
        }
    }

    if !locks.is_empty() {
        let lock_entry = msg_tbl
            .entry("lock".to_string())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
        let lock_tbl = lock_entry.as_table_mut().ok_or_else(|| {
            OrfevreError::InvalidMessage(format!("message {head} [message.lock] must be a table"))
        })?;
        for (addr, kv) in locks {
            let mut snap_entries = toml::map::Map::new();
            for (k, raw_val) in kv {
                let parsed_val = toml::from_str::<toml::Table>(&format!("_v = {raw_val}"))
                    .ok()
                    .and_then(|mut t| t.remove("_v"))
                    .unwrap_or_else(|| toml::Value::String(raw_val.clone()));
                snap_entries.insert(k.clone(), parsed_val);
            }
            lock_tbl.insert(addr.to_hex(), toml::Value::Table(snap_entries));
        }
    }

    Ok(toml::to_string(root_table)?)
}

/// Buffered `state_delta` event awaiting completion of a full `state/read`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingDelta {
    /// Server state incarnation identifier.
    pub incrn: u64,
    /// Monotonic state sequence number for this mutation.
    pub seq: u64,
    /// Keys set or overwritten by this delta.
    pub set: BTreeMap<String, Vec<u8>>,
    /// Keys deleted by this delta.
    pub delete: Vec<String>,
}

/// Outcome returned by [`StateCache::apply_delta`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StateDeltaOutcome {
    /// Delta matched `incrn` and `self.seq + 1` and was applied immediately.
    Applied,
    /// Cache is already awaiting `state/read`; delta was buffered.
    Buffered,
    /// Incarnation mismatch or sequence gap detected; cache was cleared and `read` is required.
    NeedsRead,
}

/// Client-side state KV cache with `incrn`/`seq` validation and per-key LWW resolution.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateCache {
    incrn: Option<u64>,
    seq: u64,
    entries: BTreeMap<String, (Vec<u8>, u64)>,
    awaiting_read: bool,
    pending_deltas: Vec<PendingDelta>,
}

impl StateCache {
    /// Creates an empty [`StateCache`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently synchronized state incarnation (`None` until first read).
    #[must_use]
    pub const fn incrn(&self) -> Option<u64> {
        self.incrn
    }

    /// Returns the currently synchronized state sequence number.
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// Returns `true` if a full `state/read` is required before applying deltas directly.
    #[must_use]
    pub const fn awaiting_read(&self) -> bool {
        self.awaiting_read
    }

    /// Returns buffered deltas waiting to be replayed after `state/read`.
    #[must_use]
    pub fn pending_deltas(&self) -> &[PendingDelta] {
        &self.pending_deltas
    }

    /// Returns the current value bytes for `key`, if present.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&[u8]> {
        self.entries.get(key).map(|(v, _)| v.as_slice())
    }

    /// Returns all `(value, last_seq)` entries in the cache.
    #[must_use]
    pub const fn entries(&self) -> &BTreeMap<String, (Vec<u8>, u64)> {
        &self.entries
    }

    /// Returns a plain `BTreeMap<String, Vec<u8>>` snapshot of current key values.
    #[must_use]
    pub fn to_value_map(&self) -> BTreeMap<String, Vec<u8>> {
        self.entries
            .iter()
            .map(|(k, (v, _))| (k.clone(), v.clone()))
            .collect()
    }

    /// Applies or buffers an incoming `state_delta` event.
    pub fn apply_delta(
        &mut self,
        incrn: u64,
        seq: u64,
        set: BTreeMap<String, Vec<u8>>,
        delete: Vec<String>,
    ) -> StateDeltaOutcome {
        if self.awaiting_read {
            self.pending_deltas.push(PendingDelta {
                incrn,
                seq,
                set,
                delete,
            });
            return StateDeltaOutcome::Buffered;
        }

        if self.incrn != Some(incrn) || seq != self.seq + 1 {
            self.entries.clear();
            self.incrn = None;
            self.seq = 0;
            self.awaiting_read = true;
            self.pending_deltas.push(PendingDelta {
                incrn,
                seq,
                set,
                delete,
            });
            return StateDeltaOutcome::NeedsRead;
        }

        for (k, v) in set {
            let should_write = self
                .entries
                .get(&k)
                .is_none_or(|(_, last_seq)| seq >= *last_seq);
            if should_write {
                self.entries.insert(k, (v, seq));
            }
        }
        for k in delete {
            let should_delete = self
                .entries
                .get(&k)
                .is_none_or(|(_, last_seq)| seq >= *last_seq);
            if should_delete {
                self.entries.remove(&k);
            }
        }
        self.seq = seq;
        StateDeltaOutcome::Applied
    }

    /// Resets cache state from a full `state/read` response and replays buffered deltas with
    /// matching `incrn` and `delta.seq > read_seq` in ascending `seq` order.
    pub fn apply_read(&mut self, incrn: u64, read_seq: u64, entries: BTreeMap<String, Vec<u8>>) {
        self.entries.clear();
        for (k, v) in entries {
            self.entries.insert(k, (v, read_seq));
        }
        self.incrn = Some(incrn);
        self.seq = read_seq;
        self.awaiting_read = false;

        let mut replay: Vec<PendingDelta> = self
            .pending_deltas
            .drain(..)
            .filter(|d| d.incrn == incrn && d.seq > read_seq)
            .collect();
        replay.sort_by_key(|d| d.seq);

        let mut deleted_at: BTreeMap<String, u64> = BTreeMap::new();
        for delta in replay {
            for (k, v) in delta.set {
                let last_set = self.entries.get(&k).map_or(0, |(_, s)| *s);
                let last_del = deleted_at.get(&k).copied().unwrap_or(0);
                if delta.seq >= last_set.max(last_del) {
                    self.entries.insert(k, (v, delta.seq));
                }
            }
            for k in delta.delete {
                let last_set = self.entries.get(&k).map_or(0, |(_, s)| *s);
                let last_del = deleted_at.get(&k).copied().unwrap_or(0);
                if delta.seq >= last_set.max(last_del) {
                    self.entries.remove(&k);
                    deleted_at.insert(k, delta.seq);
                }
            }
            if delta.seq > self.seq {
                self.seq = delta.seq;
            }
        }
    }
}
