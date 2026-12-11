//! TOML wire request and response types for `alhalte-maitre-d` HTTP endpoints.

use std::collections::BTreeMap;

use alhalte_core::{Entropy, Head96, ManifestId, RoomId, SessionId, TinId, UserId};
use serde::{Deserialize, Serialize};

/// Response returned by `GET /maitre-d/requirement`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementResponse {
    /// Registration field requirements.
    pub register: RegisterRequirement,
    /// Login field requirements.
    pub login: LoginRequirement,
}

/// Registration field specification under `[register]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequirement {
    /// Username validation rule (`"required:[a-z0-9_]{3,32}"`).
    pub username: String,
    /// Password rule (`"required"`).
    pub password: String,
    /// Display name rule (`"required"`).
    pub dispname: String,
    /// Icon upload rule (`"optional:base64"`).
    pub icon: String,
}

/// Login field specification under `[login]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequirement {
    /// Username rule (`"required:[a-z0-9_]{3,32}"`).
    pub username: String,
    /// Password rule (`"required"`).
    pub password: String,
}

impl Default for RequirementResponse {
    fn default() -> Self {
        Self {
            register: RegisterRequirement {
                username: "lower+snake".to_string(),
                password: "password".to_string(),
                dispname: "string".to_string(),
                icon: "image/webp;base64".to_string(),
            },
            login: LoginRequirement {
                username: "lower+snake".to_string(),
                password: "password".to_string(),
            },
        }
    }
}

/// Request payload for `POST /maitre-d/register`.
#[derive(Clone, Debug, Deserialize)]
pub struct RegisterRequest {
    /// Unique lowercase alphanumeric/underscore username (`[a-z0-9_]{3,32}`).
    pub username: String,
    /// Plaintext password to be hashed with Argon2id + pepper.
    pub password: String,
    /// Public display name.
    pub dispname: String,
    /// Optional base64-encoded icon (raw base64 or `data:<mime>;base64,...`), auto-stored in `cellar`.
    pub icon: Option<String>,
}

/// Response payload for `POST /maitre-d/register`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterResponse {
    /// Newly assigned 128-bit `UserId`.
    pub user_id: UserId,
    /// Registered username.
    pub username: String,
    /// Registered display name.
    pub dispname: String,
    /// Optional `TinId` of the stored icon in `cellar`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<TinId>,
}

/// Request payload for `POST /maitre-d/auth`.
#[derive(Clone, Debug, Deserialize)]
pub struct AuthRequest {
    /// Account username.
    pub username: String,
    /// Plaintext password.
    pub password: String,
}

/// Response payload for `POST /maitre-d/auth`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthResponse {
    /// Issued 128-bit `SessionId` (also set via `Set-Cookie` for browser clients).
    pub session_id: SessionId,
    /// Authenticated `UserId`.
    pub user_id: UserId,
    /// Account username.
    pub username: String,
    /// Account display name.
    pub dispname: String,
    /// Optional `TinId` of the account icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<TinId>,
    /// Session expiration UNIX timestamp (seconds).
    pub expired_at: i64,
}

/// Response payload for `GET /maitre-d/current`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentResponse {
    /// Authenticated `UserId`.
    pub user_id: UserId,
    /// Account username.
    pub username: String,
    /// Account display name.
    pub dispname: String,
    /// Optional `TinId` of the account icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<TinId>,
    /// Session expiration UNIX timestamp (seconds).
    pub expired_at: i64,
}

/// Request payload for `PUT /maitre-d/account`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UpdateAccountRequest {
    /// Updated public display name (when omitted, keeps existing).
    pub dispname: Option<String>,
    /// Updated icon (`""` clears existing icon; base64 or `data:<mime>;base64,...` replaces it; omitted keeps existing).
    pub icon: Option<String>,
}

/// Request payload for `POST /maitre-d/new-room`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewRoomRequest {
    /// Optional room metadata text stored in the `room` table.
    pub room_meta: String,
}

/// Request payload for `PUT /maitre-d/room/{room}/meta`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UpdateRoomMetaRequest {
    /// Updated room metadata text stored in the `room` table.
    pub room_meta: String,
}

/// Response payload for `POST /maitre-d/new-room`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRoomResponse {
    /// Newly created 64-bit `RoomId` (54-bit entropy, 9-char Base64URL).
    pub room_id: RoomId,
}

/// Single room summary entry returned by `GET /maitre-d/list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSummary {
    /// 64-bit `RoomId` (54-bit entropy, 9-char Base64URL).
    pub room_id: RoomId,
    /// Stored room metadata text.
    pub room_meta: String,
}

/// Response payload for `GET /maitre-d/list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomListResponse {
    /// Rooms owned by the authenticated caller.
    pub rooms: Vec<RoomSummary>,
}

/// Public user profile returned by `GET /maitre-d/user/{username}` and `POST /maitre-d/users`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserProfile {
    /// 128-bit `UserId`.
    pub user_id: UserId,
    /// Account username.
    pub username: String,
    /// Account display name.
    pub dispname: String,
    /// Optional `TinId` of the account icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<TinId>,
}

/// Request payload for `POST /maitre-d/users`.
#[derive(Clone, Debug, Deserialize)]
pub struct UsersBatchRequest {
    /// List of `UserId`s to resolve (maximum 128).
    pub user_ids: Vec<UserId>,
}

/// Response payload for `POST /maitre-d/users`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsersBatchResponse {
    /// Resolved public user profiles.
    pub users: Vec<UserProfile>,
}

/// Response payload for `POST /cellar/store`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellarStoreResponse {
    /// BLAKE3-256 `TinId` of the stored blob.
    pub tin_id: TinId,
    /// Byte length of the stored blob.
    pub size: u64,
}

/// Owned tin record in `GET /cellar/list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellarTinItem {
    /// BLAKE3-256 `TinId`.
    pub tin_id: TinId,
    /// UNIX timestamp (seconds) when ownership was recorded.
    pub timestamp: i64,
    /// Byte length of the blob.
    pub size: u64,
    /// Per-owner TOML metadata string.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub meta: String,
}

/// Response payload for `GET /cellar/list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellarListResponse {
    /// All tins owned by the authenticated caller.
    pub tins: Vec<CellarTinItem>,
}

/// Manifest record in `GET /banquette/{room}/manifest/list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestListItem {
    /// 32-bit `ManifestId`.
    pub manifest_id: ManifestId,
    /// UNIX timestamp (seconds) of creation or last update.
    pub timestamp: i64,
    /// Raw TOML body of the manifest.
    pub body: String,
}

/// Response payload for `GET /banquette/{room}/manifest/list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestListResponse {
    /// Manifests readable by the caller.
    pub manifests: Vec<ManifestListItem>,
}

/// Response payload for `POST /banquette/{room}/manifest/new`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestNewResponse {
    /// Assigned 32-bit `ManifestId`.
    pub manifest_id: ManifestId,
}

/// Response payload for `POST /banquette/{room}/channel/{hex}/append`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelAppendResponse {
    /// 96-bit message head.
    pub head: Head96,
    /// Monotonic sequence number assigned to the message.
    pub seq: u32,
    /// Server-assigned UNIX timestamp (seconds).
    pub timestamp: i64,
    /// Server-generated 128-bit cryptographic entropy.
    pub entropy: Entropy,
}

/// Single channel message item in `GET /banquette/{room}/channel/{hex}/catchup`.
///
/// If `payload` bytes are valid UTF-8, `payload` contains the UTF-8 string; in all cases,
/// `payload_b64` contains the standard base64 encoding of the raw payload bytes so arbitrary
/// binary payloads are lossless over TOML.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchupMessageItem {
    /// 96-bit message head.
    pub head: Head96,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Server-assigned UNIX timestamp (seconds).
    pub timestamp: i64,
    /// Server-generated 128-bit entropy.
    pub entropy: Entropy,
    /// Authenticated author `UserId`, omitted for unauthenticated posts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<UserId>,
    /// UTF-8 message payload when valid UTF-8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
    /// Base64-encoded raw payload bytes.
    pub payload_b64: String,
}

/// Response payload for `GET /banquette/{room}/channel/{hex}/catchup`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCatchupResponse {
    /// Messages with `seq > after`.
    pub messages: Vec<CatchupMessageItem>,
}

/// Query parameters for `GET /banquette/{room}/channel/{hex}/catchup`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CatchupQuery {
    /// Return messages with `seq > after` (defaults to `0`).
    pub after: u32,
}

/// Response payload for `GET /banquette/{room}/state/{hex}/read`.
///
/// `incrn` is encoded as a 16-character lowercase hex string (`{:016x}`) because TOML 1.0 integers
/// are signed 64-bit (`i64`) and random `u64` incarnation numbers may exceed `i64::MAX`.
/// Valid UTF-8 entry values are returned in `entries`; any non-UTF-8 binary entries are
/// base64-encoded in `entries_b64`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateReadResponse {
    /// 64-bit actor incarnation number encoded as 16 lowercase hex chars.
    pub incrn: String,
    /// Current in-memory sequence number for this state.
    pub seq: u64,
    /// UTF-8 state key-value entries.
    pub entries: BTreeMap<String, String>,
    /// Base64-encoded binary state entries (omitted when all entries are valid UTF-8).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries_b64: BTreeMap<String, String>,
}

/// Request payload for `POST /banquette/{room}/state/{hex}/mutate`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StateMutateRequest {
    /// Keys to set or overwrite (scalar TOML values are converted to UTF-8 bytes).
    pub set: BTreeMap<String, toml::Value>,
    /// Optional base64-encoded binary values to set or overwrite.
    pub set_b64: BTreeMap<String, String>,
    /// Keys to delete.
    pub delete: Vec<String>,
}

/// Response payload for `POST /banquette/{room}/state/{hex}/mutate`.
///
/// `incrn` is encoded as a 16-character lowercase hex string (`{:016x}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateMutateResponse {
    /// 64-bit actor incarnation number encoded as 16 lowercase hex chars.
    pub incrn: String,
    /// Updated in-memory sequence number after applying this mutation.
    pub seq: u64,
}

/// Request payload for `POST /banquette/{room}/state/{hex}/snapshot/take`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SnapshotTakeRequest {
    /// State keys to capture in the snapshot.
    pub keys: Vec<String>,
}

/// Response payload for `POST /banquette/{room}/state/{hex}/snapshot/take`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotTakeResponse {
    /// Assigned or deduplicated 1-based snapshot sequence number.
    pub snap: u64,
}

/// Request payload for `POST /banquette/{room}/state/{hex}/snapshot/get`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SnapshotGetRequest {
    /// Snapshot sequence numbers to retrieve.
    pub snaps: Vec<u64>,
}

/// Single snapshot entry in `POST /banquette/{room}/state/{hex}/snapshot/get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotItem {
    /// 1-based snapshot sequence number.
    pub snap: u64,
    /// UTF-8 snapshot key-value entries.
    pub entries: BTreeMap<String, String>,
    /// Base64-encoded binary snapshot entries (omitted when all entries are valid UTF-8).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries_b64: BTreeMap<String, String>,
}

/// Response payload for `POST /banquette/{room}/state/{hex}/snapshot/get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotGetResponse {
    /// Retrieved snapshots.
    pub snapshots: Vec<SnapshotItem>,
}
