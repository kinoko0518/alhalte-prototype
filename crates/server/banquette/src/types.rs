//! Public data transfer and event types for `alhalte-banquette`.

use std::collections::BTreeMap;

use carte::{Address64, Entropy, Head96, ManifestId, UserId};
use serde::{Deserialize, Serialize};

/// Stored manifest entry returned by `manifest_list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestRecord {
    /// 32-bit manifest identifier (`0` is `/`).
    pub manifest_id: ManifestId,
    /// UNIX timestamp (seconds) when this manifest was created or last updated.
    pub timestamp: i64,
    /// Raw TOML body of the manifest.
    pub body: String,
}

/// Result returned by `channel_append`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppendResult {
    /// 96-bit head `(manifest_id, channel_id, seq)` of the appended message.
    pub head: Head96,
    /// Assigned monotonic sequence number within the channel (starts at 1).
    pub seq: u32,
    /// Server-assigned UNIX timestamp (seconds).
    pub timestamp: i64,
    /// Server-generated 128-bit cryptographic entropy.
    pub entropy: Entropy,
}

/// Persisted message record returned by `channel_catchup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelMessage {
    /// 96-bit message head.
    pub head: Head96,
    /// Monotonic sequence number within the channel.
    pub seq: u32,
    /// Server-assigned UNIX timestamp (seconds).
    pub timestamp: i64,
    /// Server-generated 128-bit entropy.
    pub entropy: Entropy,
    /// Authenticated author `UserId`, or `None` for unauthenticated posts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<UserId>,
    /// UTF-8 message payload string.
    pub payload: String,
}

/// Result returned by `state_read`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StateReadResult {
    /// Random incarnation number fixed for the lifetime of this room actor task.
    pub incrn: u64,
    /// Current in-memory sequence number for this state (starts at 0).
    pub seq: u64,
    /// Effective key-value entries (SQLite merged with uncommitted dirty buffer).
    pub entries: BTreeMap<String, String>,
}

/// Result returned by `state_mutate`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StateMutateResult {
    /// Random incarnation number fixed for the lifetime of this room actor task.
    pub incrn: u64,
    /// Updated in-memory sequence number after applying this mutation.
    pub seq: u64,
}

/// Snapshot record returned by `state_snapshot_get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRecord {
    /// 1-based snapshot sequence number for the state.
    pub snap: u64,
    /// Captured key-value entries at the time the snapshot was taken.
    pub entries: BTreeMap<String, String>,
}

/// Result returned by `ephemeral_send`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EphemeralSendResult {
    /// Server-assigned UNIX timestamp (seconds).
    pub timestamp: i64,
}

/// Real-time SSE notification event broadcast by a room actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NotifyEvent {
    /// A new message was committed to a channel.
    ChannelHead {
        /// 64-bit address of the channel.
        channel: Address64,
        /// New 96-bit head of the channel.
        head: Head96,
    },
    /// A state key-value delta was applied.
    StateDelta {
        /// 64-bit address of the state.
        state: Address64,
        /// Actor incarnation number.
        incrn: u64,
        /// Updated state sequence number.
        seq: u64,
        /// Keys set or overwritten in this mutation.
        set: BTreeMap<String, String>,
        /// Keys deleted in this mutation.
        delete: Vec<String>,
    },
    /// An ephemeral TOML payload was broadcast on an `[[ephemeral]]` resource (not persisted).
    Ephemeral {
        /// 64-bit address of the ephemeral resource.
        ephemeral: Address64,
        /// Authenticated sender `UserId`, or `None` for unauthenticated sends.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<UserId>,
        /// Server-assigned UNIX timestamp (seconds).
        timestamp: i64,
        /// Validated UTF-8 TOML payload.
        payload: String,
    },
    /// A new manifest was created.
    ManifestNew {
        /// Assigned manifest ID.
        manifest_id: ManifestId,
        /// Creation UNIX timestamp (seconds).
        timestamp: i64,
    },
    /// An existing manifest was updated.
    ManifestSet {
        /// Updated manifest ID.
        manifest_id: ManifestId,
        /// Update UNIX timestamp (seconds).
        timestamp: i64,
    },
    /// An authenticated room member connected to or disconnected from SSE `/notify`.
    MemberPresence {
        /// Authenticated account identifier.
        user_id: UserId,
        /// `true` when the user became active (0 -> 1 SSE connections), `false` when offline (1 -> 0).
        active: bool,
    },
}

impl NotifyEvent {
    /// Returns the SSE event name (`"channel_head"`, `"state_delta"`, `"ephemeral"`, `"manifest_new"`, `"manifest_set"`, or `"member_presence"`).
    #[must_use]
    pub const fn event_name(&self) -> &'static str {
        match self {
            Self::ChannelHead { .. } => "channel_head",
            Self::StateDelta { .. } => "state_delta",
            Self::Ephemeral { .. } => "ephemeral",
            Self::ManifestNew { .. } => "manifest_new",
            Self::ManifestSet { .. } => "manifest_set",
            Self::MemberPresence { .. } => "member_presence",
        }
    }
}

/// Summary report returned by [`crate::gc_room_db`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RoomGcReport {
    /// Number of orphaned rows deleted from `messages`.
    pub deleted_messages: usize,
    /// Number of orphaned rows deleted from `states`.
    pub deleted_states: usize,
    /// Number of orphaned rows deleted from `snapshot`.
    pub deleted_snapshots: usize,
}

/// Member entry returned by `GET /banquette/{room}/members`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomMember {
    /// Authenticated account identifier that has accessed this room.
    pub user_id: UserId,
    /// Whether the account currently holds at least one live SSE `/notify` connection.
    pub active: bool,
}

/// Summary report returned by [`crate::import_room_zip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ImportRoomReport {
    /// Number of manifests imported into `manifests`.
    pub manifests: usize,
    /// Number of state files (`states/<16hex>.toml`) imported into `states`.
    pub states: usize,
    /// Number of channel messages imported into `messages`.
    pub messages: usize,
    /// Number of snapshots imported into `snapshot`.
    pub snapshots: usize,
}
