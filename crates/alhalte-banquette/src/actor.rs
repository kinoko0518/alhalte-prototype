//! Per-room tokio actor task, handle, in-memory caches, and SSE notification filtering.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, Instant};

use alhalte_core::config::BanquetteConfig;
use alhalte_core::{
    Address64, CoreError, Entropy, Head96, ManifestDoc, ManifestId, PermBits, RoomAuth, RoomId,
    UserId,
};
use rusqlite::Connection;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::backup::build_backup_zip;
use crate::db::{
    DirtyStates, append_message_with_piggyback, catchup_messages, channel_stats,
    collect_channel_account_ids, flush_all_dirty, flush_single_state, get_snapshots,
    init_and_load_manifests, insert_manifest_with_piggyback, insert_member, load_all_members,
    open_room_db, read_all_snapshots, read_committed_state, read_committed_state_keys,
    take_snapshot, update_manifest_with_piggyback,
};
use crate::error::BanquetteError;
use crate::types::{
    AppendResult, ChannelMessage, ManifestRecord, NotifyEvent, RoomMember, SnapshotRecord,
    StateMutateResult, StateReadResult,
};

const COMMAND_CHANNEL_CAPACITY: usize = 256;
const NOTIFY_CHANNEL_CAPACITY: usize = 512;
const BACKUP_WINDOW: Duration = Duration::from_secs(3600);

/// In-memory cache of parsed room manifests shared with [`NotifyReceiver`] for live
/// permission filtering.
#[derive(Debug, Default)]
pub(crate) struct ManifestCache {
    entries: BTreeMap<ManifestId, (ManifestRecord, ManifestDoc)>,
}

impl ManifestCache {
    fn from_loaded(loaded: Vec<(ManifestRecord, ManifestDoc)>) -> Self {
        let mut entries = BTreeMap::new();
        for (rec, doc) in loaded {
            entries.insert(rec.manifest_id, (rec, doc));
        }
        Self { entries }
    }

    fn room_auth(&self) -> Result<&RoomAuth, BanquetteError> {
        let (_, root_doc) = self
            .entries
            .get(&ManifestId::ROOT)
            .ok_or_else(|| BanquetteError::NotFound("root manifest 0 not found".into()))?;
        root_doc
            .room
            .as_ref()
            .map(|r| &r.auth)
            .ok_or_else(|| BanquetteError::NotFound("root manifest 0 missing [room]".into()))
    }

    fn require_r_auth_read(&self, user: Option<UserId>) -> Result<&RoomAuth, BanquetteError> {
        let room_auth = self.room_auth()?;
        if !room_auth.eval_r_auth(user).can_read() {
            return Err(BanquetteError::Forbidden);
        }
        Ok(room_auth)
    }

    fn require_r_auth_write(&self, user: Option<UserId>) -> Result<&RoomAuth, BanquetteError> {
        let room_auth = self.room_auth()?;
        if !room_auth.eval_r_auth(user).can_write() {
            return Err(BanquetteError::Forbidden);
        }
        Ok(room_auth)
    }

    fn can_read_manifest(
        &self,
        room_auth: &RoomAuth,
        user: Option<UserId>,
        id: ManifestId,
    ) -> bool {
        let Some((_, doc)) = self.entries.get(&id) else {
            return false;
        };
        if id.is_root() {
            match doc.meta_auth() {
                Some(meta_auth) => room_auth.eval_c_auth(meta_auth, user).can_read(),
                None => true,
            }
        } else {
            match doc.meta_auth() {
                Some(meta_auth) => room_auth.eval_c_auth(meta_auth, user).can_read(),
                None => false,
            }
        }
    }

    fn can_receive_notify(&self, user: Option<UserId>, event: &NotifyEvent) -> bool {
        let Ok(room_auth) = self.require_r_auth_read(user) else {
            return false;
        };
        match event {
            NotifyEvent::ChannelHead { channel, .. } => {
                let Some((_, doc)) = self.entries.get(&channel.manifest_id()) else {
                    return false;
                };
                let Some(entry) = doc.find_channel(channel.local_id()) else {
                    return false;
                };
                room_auth.eval_c_auth(&entry.auth, user).can_read()
            }
            NotifyEvent::StateDelta { state, .. } => {
                let Some((_, doc)) = self.entries.get(&state.manifest_id()) else {
                    return false;
                };
                let Some(entry) = doc.find_state(state.local_id()) else {
                    return false;
                };
                room_auth.eval_c_auth(&entry.auth, user).can_read()
            }
            NotifyEvent::ManifestNew { manifest_id, .. }
            | NotifyEvent::ManifestSet { manifest_id, .. } => {
                self.can_read_manifest(room_auth, user, *manifest_id)
            }
        }
    }

    fn total_channels(&self) -> usize {
        self.entries
            .values()
            .map(|(_, doc)| doc.channels.len())
            .sum()
    }

    fn next_manifest_id(&self) -> Result<ManifestId, BanquetteError> {
        let max_id = self.entries.keys().next_back().map_or(0, |id| id.0);
        let next = max_id
            .checked_add(1)
            .ok_or_else(|| BanquetteError::LimitExceeded("manifest_id space exhausted".into()))?;
        Ok(ManifestId(next))
    }
}

enum Command {
    ManifestList {
        user: Option<UserId>,
        reply: oneshot::Sender<Result<Vec<ManifestRecord>, BanquetteError>>,
    },
    ManifestNew {
        user: Option<UserId>,
        body: String,
        reply: oneshot::Sender<Result<ManifestId, BanquetteError>>,
    },
    ManifestSet {
        user: Option<UserId>,
        manifest_id: ManifestId,
        body: String,
        reply: oneshot::Sender<Result<(), BanquetteError>>,
    },
    ChannelAppend {
        user: Option<UserId>,
        addr: Address64,
        payload: Vec<u8>,
        reply: oneshot::Sender<Result<AppendResult, BanquetteError>>,
    },
    ChannelCatchup {
        user: Option<UserId>,
        addr: Address64,
        after_seq: u32,
        reply: oneshot::Sender<Result<Vec<ChannelMessage>, BanquetteError>>,
    },
    StateRead {
        user: Option<UserId>,
        addr: Address64,
        reply: oneshot::Sender<Result<StateReadResult, BanquetteError>>,
    },
    StateMutate {
        user: Option<UserId>,
        addr: Address64,
        set: BTreeMap<String, Vec<u8>>,
        delete: Vec<String>,
        reply: oneshot::Sender<Result<StateMutateResult, BanquetteError>>,
    },
    StateSnapshotTake {
        user: Option<UserId>,
        addr: Address64,
        keys: Vec<String>,
        reply: oneshot::Sender<Result<u64, BanquetteError>>,
    },
    StateSnapshotGet {
        user: Option<UserId>,
        addr: Address64,
        snaps: Vec<u64>,
        reply: oneshot::Sender<Result<Vec<SnapshotRecord>, BanquetteError>>,
    },
    ChannelAccountIds {
        user: Option<UserId>,
        reply: oneshot::Sender<Result<Vec<UserId>, BanquetteError>>,
    },
    Backup {
        user: Option<UserId>,
        account_names: BTreeMap<UserId, String>,
        reply: oneshot::Sender<Result<Vec<u8>, BanquetteError>>,
    },
    SubscribeNotify {
        user: Option<UserId>,
        reply: oneshot::Sender<Result<NotifyReceiver, BanquetteError>>,
    },
    MembersList {
        user: Option<UserId>,
        reply: oneshot::Sender<Result<Vec<RoomMember>, BanquetteError>>,
    },
    Shutdown {
        reply: oneshot::Sender<Result<(), BanquetteError>>,
    },
}

/// Cloneable handle for communicating with a room's `banquette` tokio actor task.
#[derive(Clone)]
pub struct BanquetteHandle {
    room_id: RoomId,
    tx: mpsc::Sender<Command>,
    last_activity: Arc<StdMutex<Instant>>,
    incrn: u64,
}

impl std::fmt::Debug for BanquetteHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BanquetteHandle")
            .field("room_id", &self.room_id)
            .field("incrn", &self.incrn)
            .finish()
    }
}

impl BanquetteHandle {
    /// Opens (or creates) the per-room SQLite DB at `db_path`, initializes manifest 0 if empty
    /// and `creator` is `Some`, loads all manifests into memory, and spawns the room actor task.
    pub fn spawn(
        room_id: RoomId,
        db_path: PathBuf,
        config: BanquetteConfig,
        creator: Option<UserId>,
    ) -> Result<Self, BanquetteError> {
        let mut conn = open_room_db(&db_path)?;
        let loaded = init_and_load_manifests(&mut conn, creator)?;
        let members = load_all_members(&conn)?;
        let cache = Arc::new(StdRwLock::new(ManifestCache::from_loaded(loaded)));
        let incrn = random_u64()?;
        let last_activity = Arc::new(StdMutex::new(Instant::now()));
        let active_counts = Arc::new(StdMutex::new(BTreeMap::new()));

        let (tx, rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let (notify_tx, _) = broadcast::channel(NOTIFY_CHANNEL_CAPACITY);

        let actor = BanquetteActor {
            conn,
            config,
            cache,
            members,
            active_counts,
            dirty: DirtyStates::new(),
            state_seqs: BTreeMap::new(),
            incrn,
            notify_tx,
            backup_timestamps: VecDeque::new(),
            last_activity: Arc::clone(&last_activity),
        };

        tokio::spawn(actor.run(rx));

        Ok(Self {
            room_id,
            tx,
            last_activity,
            incrn,
        })
    }

    /// Returns the `RoomId` served by this handle.
    #[must_use]
    pub const fn room_id(&self) -> RoomId {
        self.room_id
    }

    /// Returns the random incarnation number fixed for this room actor's lifetime.
    #[must_use]
    pub const fn incrn(&self) -> u64 {
        self.incrn
    }

    /// Returns the `Instant` of the most recent request dispatched to this room.
    #[must_use]
    pub fn last_activity(&self) -> Instant {
        *self
            .last_activity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn touch_activity(&self) {
        let mut guard = self
            .last_activity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Instant::now();
    }

    async fn call<T>(
        &self,
        make_cmd: impl FnOnce(oneshot::Sender<Result<T, BanquetteError>>) -> Command,
    ) -> Result<T, BanquetteError> {
        self.touch_activity();
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(make_cmd(reply_tx))
            .await
            .map_err(|_| BanquetteError::Closed)?;
        reply_rx.await.map_err(|_| BanquetteError::Closed)?
    }

    /// Lists all manifests readable by `user`.
    ///
    /// Requires `r-auth: read`, plus `c-auth([meta.auth]): read` (optional on manifest 0).
    pub async fn manifest_list(
        &self,
        user: Option<UserId>,
    ) -> Result<Vec<ManifestRecord>, BanquetteError> {
        self.call(|reply| Command::ManifestList { user, reply })
            .await
    }

    /// Creates a new manifest, assigning the next `ManifestId` and ensuring `user` has
    /// `[meta.auth]` ownership (`0b0111`).
    ///
    /// Requires `r-auth: write`.
    pub async fn manifest_new(
        &self,
        user: Option<UserId>,
        body: String,
    ) -> Result<ManifestId, BanquetteError> {
        self.call(|reply| Command::ManifestNew { user, body, reply })
            .await
    }

    /// Replaces an existing manifest's TOML body.
    ///
    /// For manifest `0`, requires `r-auth: ownership`. For other manifests, requires
    /// `r-auth: write` and the target manifest's `c-auth([meta.auth]): ownership`.
    pub async fn manifest_set(
        &self,
        user: Option<UserId>,
        manifest_id: ManifestId,
        body: String,
    ) -> Result<(), BanquetteError> {
        self.call(|reply| Command::ManifestSet {
            user,
            manifest_id,
            body,
            reply,
        })
        .await
    }

    /// Appends a message payload to the channel at `addr`, assigning a monotonic `seq`,
    /// timestamp, and 128-bit `Entropy`, and piggybacks dirty state flushes in the same SQLite
    /// transaction.
    ///
    /// Requires `r-auth: write` and channel `c-auth: write`.
    pub async fn channel_append(
        &self,
        user: Option<UserId>,
        addr: Address64,
        payload: Vec<u8>,
    ) -> Result<AppendResult, BanquetteError> {
        self.call(|reply| Command::ChannelAppend {
            user,
            addr,
            payload,
            reply,
        })
        .await
    }

    /// Reads channel messages at `addr` with `seq > after_seq`.
    ///
    /// Requires `r-auth: read` and channel `c-auth: read`.
    pub async fn channel_catchup(
        &self,
        user: Option<UserId>,
        addr: Address64,
        after_seq: u32,
    ) -> Result<Vec<ChannelMessage>, BanquetteError> {
        self.call(|reply| Command::ChannelCatchup {
            user,
            addr,
            after_seq,
            reply,
        })
        .await
    }

    /// Reads the current state entries at `addr` by merging SQLite rows with the uncommitted
    /// dirty buffer.
    ///
    /// Requires `r-auth: read` and state `c-auth: read`.
    pub async fn state_read(
        &self,
        user: Option<UserId>,
        addr: Address64,
    ) -> Result<StateReadResult, BanquetteError> {
        self.call(|reply| Command::StateRead { user, addr, reply })
            .await
    }

    /// Applies key-value updates (`set`) and removals (`delete`) to the state at `addr`,
    /// incrementing its in-memory `seq` and buffering writes until flush.
    ///
    /// Requires `r-auth: write` and state `c-auth: write`.
    pub async fn state_mutate(
        &self,
        user: Option<UserId>,
        addr: Address64,
        set: BTreeMap<String, Vec<u8>>,
        delete: Vec<String>,
    ) -> Result<StateMutateResult, BanquetteError> {
        self.call(|reply| Command::StateMutate {
            user,
            addr,
            set,
            delete,
            reply,
        })
        .await
    }

    /// Flushes the target state at `addr` and captures a deduplicated snapshot of `keys`.
    ///
    /// Requires `r-auth: write` and state `c-auth: read`.
    pub async fn state_snapshot_take(
        &self,
        user: Option<UserId>,
        addr: Address64,
        keys: Vec<String>,
    ) -> Result<u64, BanquetteError> {
        self.call(|reply| Command::StateSnapshotTake {
            user,
            addr,
            keys,
            reply,
        })
        .await
    }

    /// Retrieves stored snapshots for `addr` matching `snaps`.
    ///
    /// Requires `r-auth: read` and state `c-auth: read`.
    pub async fn state_snapshot_get(
        &self,
        user: Option<UserId>,
        addr: Address64,
        snaps: Vec<u64>,
    ) -> Result<Vec<SnapshotRecord>, BanquetteError> {
        self.call(|reply| Command::StateSnapshotGet {
            user,
            addr,
            snaps,
            reply,
        })
        .await
    }

    /// Collects distinct author `UserId`s from all channels readable by `user`,
    /// so callers (e.g. `maitre-d`) can resolve display names before calling [`Self::backup`].
    ///
    /// Requires `r-auth: read`.
    pub async fn channel_account_ids(
        &self,
        user: Option<UserId>,
    ) -> Result<Vec<UserId>, BanquetteError> {
        self.call(|reply| Command::ChannelAccountIds { user, reply })
            .await
    }

    /// Exports an uncompressed (`Stored`) ZIP backup containing readable manifests, channels,
    /// states, and `account.toml`, subject to `backup_request_per_hour`.
    ///
    /// Requires `r-auth: read`.
    pub async fn backup(
        &self,
        user: Option<UserId>,
        account_names: BTreeMap<UserId, String>,
    ) -> Result<Vec<u8>, BanquetteError> {
        self.call(|reply| Command::Backup {
            user,
            account_names,
            reply,
        })
        .await
    }

    /// Subscribes to real-time room notifications filtered by `user`'s current read permissions.
    ///
    /// Requires `r-auth: read`.
    pub async fn subscribe_notify(
        &self,
        user: Option<UserId>,
    ) -> Result<NotifyReceiver, BanquetteError> {
        self.call(|reply| Command::SubscribeNotify { user, reply })
            .await
    }

    /// Lists all authenticated accounts recorded in `members` along with their live SSE
    /// connection (`active`) status.
    ///
    /// Requires `r-auth: read`.
    pub async fn members(&self, user: Option<UserId>) -> Result<Vec<RoomMember>, BanquetteError> {
        self.call(|reply| Command::MembersList { user, reply })
            .await
    }

    /// Flushes all dirty state buffers to SQLite and cleanly terminates the room actor task.
    pub async fn shutdown(&self) -> Result<(), BanquetteError> {
        self.call(|reply| Command::Shutdown { reply }).await
    }
}

/// Permission-filtering SSE receiver returned by [`BanquetteHandle::subscribe_notify`].
pub struct NotifyReceiver {
    rx: broadcast::Receiver<NotifyEvent>,
    user: Option<UserId>,
    cache: Arc<StdRwLock<ManifestCache>>,
    active_counts: Arc<StdMutex<BTreeMap<UserId, usize>>>,
}

impl Drop for NotifyReceiver {
    fn drop(&mut self) {
        if let Some(uid) = self.user {
            let mut guard = self
                .active_counts
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(count) = guard.get_mut(&uid) {
                if *count <= 1 {
                    guard.remove(&uid);
                } else {
                    *count -= 1;
                }
            }
        }
    }
}

impl std::fmt::Debug for NotifyReceiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifyReceiver")
            .field("user", &self.user)
            .finish()
    }
}

impl NotifyReceiver {
    /// Awaits the next [`NotifyEvent`] that the subscriber is currently permitted to read,
    /// skipping unauthorized events or lagged notifications. Returns `None` when the room
    /// actor shuts down.
    pub async fn recv(&mut self) -> Option<NotifyEvent> {
        loop {
            match self.rx.recv().await {
                Ok(event) => {
                    let allowed = {
                        let guard = self
                            .cache
                            .read()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        guard.can_receive_notify(self.user, &event)
                    };
                    if allowed {
                        return Some(event);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

struct BanquetteActor {
    conn: Connection,
    config: BanquetteConfig,
    cache: Arc<StdRwLock<ManifestCache>>,
    members: BTreeSet<UserId>,
    active_counts: Arc<StdMutex<BTreeMap<UserId, usize>>>,
    dirty: DirtyStates,
    state_seqs: BTreeMap<Address64, u64>,
    incrn: u64,
    notify_tx: broadcast::Sender<NotifyEvent>,
    backup_timestamps: VecDeque<tokio::time::Instant>,
    last_activity: Arc<StdMutex<Instant>>,
}

impl BanquetteActor {
    async fn run(mut self, mut rx: mpsc::Receiver<Command>) {
        let flush_ms = self.config.state.flush_duration.max(1);
        let flush_dur = Duration::from_millis(flush_ms);
        let mut flush_interval =
            tokio::time::interval_at(tokio::time::Instant::now() + flush_dur, flush_dur);
        flush_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    match cmd {
                        Some(Command::Shutdown { reply }) => {
                            let res = flush_all_dirty(&mut self.conn, &mut self.dirty);
                            let _ = reply.send(res);
                            break;
                        }
                        Some(cmd) => {
                            self.touch_activity();
                            self.handle_command(cmd);
                        }
                        None => {
                            let _ = flush_all_dirty(&mut self.conn, &mut self.dirty);
                            break;
                        }
                    }
                }
                _ = flush_interval.tick() => {
                    let _ = flush_all_dirty(&mut self.conn, &mut self.dirty);
                }
            }
        }
    }

    fn touch_activity(&self) {
        let mut guard = self
            .last_activity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Instant::now();
    }

    fn maybe_record_member(&mut self, user: Option<UserId>) {
        let Some(uid) = user else {
            return;
        };
        if self.members.contains(&uid) {
            return;
        }
        let can_read = self
            .read_cache(|cache| {
                Ok::<_, BanquetteError>(cache.require_r_auth_read(Some(uid)).is_ok())
            })
            .unwrap_or(false);
        if can_read && insert_member(&self.conn, uid).is_ok() {
            self.members.insert(uid);
        }
    }

    fn handle_command(&mut self, cmd: Command) {
        let cmd_user = match &cmd {
            Command::ManifestList { user, .. }
            | Command::ManifestNew { user, .. }
            | Command::ManifestSet { user, .. }
            | Command::ChannelAppend { user, .. }
            | Command::ChannelCatchup { user, .. }
            | Command::StateRead { user, .. }
            | Command::StateMutate { user, .. }
            | Command::StateSnapshotTake { user, .. }
            | Command::StateSnapshotGet { user, .. }
            | Command::ChannelAccountIds { user, .. }
            | Command::Backup { user, .. }
            | Command::SubscribeNotify { user, .. }
            | Command::MembersList { user, .. } => *user,
            Command::Shutdown { .. } => None,
        };
        self.maybe_record_member(cmd_user);

        match cmd {
            Command::ManifestList { user, reply } => {
                let _ = reply.send(self.op_manifest_list(user));
            }
            Command::ManifestNew { user, body, reply } => {
                let _ = reply.send(self.op_manifest_new(user, body));
            }
            Command::ManifestSet {
                user,
                manifest_id,
                body,
                reply,
            } => {
                let _ = reply.send(self.op_manifest_set(user, manifest_id, body));
            }
            Command::ChannelAppend {
                user,
                addr,
                payload,
                reply,
            } => {
                let _ = reply.send(self.op_channel_append(user, addr, payload));
            }
            Command::ChannelCatchup {
                user,
                addr,
                after_seq,
                reply,
            } => {
                let _ = reply.send(self.op_channel_catchup(user, addr, after_seq));
            }
            Command::StateRead { user, addr, reply } => {
                let _ = reply.send(self.op_state_read(user, addr));
            }
            Command::StateMutate {
                user,
                addr,
                set,
                delete,
                reply,
            } => {
                let _ = reply.send(self.op_state_mutate(user, addr, set, delete));
            }
            Command::StateSnapshotTake {
                user,
                addr,
                keys,
                reply,
            } => {
                let _ = reply.send(self.op_state_snapshot_take(user, addr, keys));
            }
            Command::StateSnapshotGet {
                user,
                addr,
                snaps,
                reply,
            } => {
                let _ = reply.send(self.op_state_snapshot_get(user, addr, snaps));
            }
            Command::ChannelAccountIds { user, reply } => {
                let _ = reply.send(self.op_channel_account_ids(user));
            }
            Command::Backup {
                user,
                account_names,
                reply,
            } => {
                let _ = reply.send(self.op_backup(user, account_names));
            }
            Command::SubscribeNotify { user, reply } => {
                let _ = reply.send(self.op_subscribe_notify(user));
            }
            Command::MembersList { user, reply } => {
                let _ = reply.send(self.op_members_list(user));
            }
            Command::Shutdown { .. } => {}
        }
    }

    fn read_cache<R>(&self, f: impl FnOnce(&ManifestCache) -> R) -> R {
        let guard = self
            .cache
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&guard)
    }

    fn write_cache<R>(&self, f: impl FnOnce(&mut ManifestCache) -> R) -> R {
        let mut guard = self
            .cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    fn op_manifest_list(
        &self,
        user: Option<UserId>,
    ) -> Result<Vec<ManifestRecord>, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_read(user)?;
            let mut list = Vec::new();
            for (id, (rec, _)) in &cache.entries {
                if cache.can_read_manifest(room_auth, user, *id) {
                    list.push(rec.clone());
                }
            }
            Ok(list)
        })
    }

    fn op_manifest_new(
        &mut self,
        user: Option<UserId>,
        body: String,
    ) -> Result<ManifestId, BanquetteError> {
        let (next_id, existing_channels) = self.read_cache(|cache| {
            cache.require_r_auth_write(user)?;
            Ok::<_, BanquetteError>((cache.next_manifest_id()?, cache.total_channels()))
        })?;

        let size_limit = self.config.manifest.size_limit_bytes();
        if body.len() > size_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "manifest size {} exceeds limit {size_limit}",
                body.len()
            )));
        }

        let parsed = ManifestDoc::parse(next_id, &body)
            .map_err(|e| BanquetteError::BadRequest(e.to_string()))?;

        let (final_body, final_doc) = match user {
            Some(uid) => {
                let has_explicit_owner = parsed
                    .meta_auth()
                    .and_then(|a| a.users.get(&uid))
                    .is_some_and(|p| p.can_own());
                if has_explicit_owner {
                    (body, parsed)
                } else {
                    let injected = inject_creator_ownership(&body, uid)?;
                    if injected.len() > size_limit {
                        return Err(BanquetteError::LimitExceeded(format!(
                            "manifest size {} exceeds limit {size_limit}",
                            injected.len()
                        )));
                    }
                    let doc = ManifestDoc::parse(next_id, &injected)
                        .map_err(|e| BanquetteError::BadRequest(e.to_string()))?;
                    (injected, doc)
                }
            }
            None => (body, parsed),
        };

        let new_total_channels = existing_channels.saturating_add(final_doc.channels.len());
        if new_total_channels > self.config.channel.channel_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "total room channels {new_total_channels} exceeds channel-limit {}",
                self.config.channel.channel_limit
            )));
        }

        let timestamp = jiff::Timestamp::now().as_second();
        insert_manifest_with_piggyback(
            &mut self.conn,
            &mut self.dirty,
            next_id,
            timestamp,
            &final_body,
        )?;

        let rec = ManifestRecord {
            manifest_id: next_id,
            timestamp,
            body: final_body,
        };
        self.write_cache(|cache| {
            cache.entries.insert(next_id, (rec, final_doc));
        });

        let _ = self.notify_tx.send(NotifyEvent::ManifestNew {
            manifest_id: next_id,
            timestamp,
        });

        Ok(next_id)
    }

    fn op_manifest_set(
        &mut self,
        user: Option<UserId>,
        manifest_id: ManifestId,
        body: String,
    ) -> Result<(), BanquetteError> {
        let (old_channels, total_channels) = self.read_cache(|cache| {
            let room_auth = cache.room_auth()?;
            let r_auth = room_auth.eval_r_auth(user);
            if manifest_id.is_root() {
                if !r_auth.can_own() {
                    return Err(BanquetteError::Forbidden);
                }
            } else if !r_auth.can_write() {
                return Err(BanquetteError::Forbidden);
            }

            let (_, old_doc) = cache.entries.get(&manifest_id).ok_or_else(|| {
                BanquetteError::BadRequest(format!("manifest {manifest_id} does not exist"))
            })?;

            if !manifest_id.is_root() {
                let meta_auth = old_doc.meta_auth().ok_or_else(|| {
                    BanquetteError::BadRequest(format!(
                        "manifest {manifest_id} missing [meta.auth]"
                    ))
                })?;
                if !room_auth.eval_c_auth(meta_auth, user).can_own() {
                    return Err(BanquetteError::Forbidden);
                }
            }

            Ok((old_doc.channels.len(), cache.total_channels()))
        })?;

        let size_limit = self.config.manifest.size_limit_bytes();
        if body.len() > size_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "manifest size {} exceeds limit {size_limit}",
                body.len()
            )));
        }

        let new_doc = ManifestDoc::parse(manifest_id, &body)
            .map_err(|e| BanquetteError::BadRequest(e.to_string()))?;

        let new_total_channels = total_channels
            .saturating_sub(old_channels)
            .saturating_add(new_doc.channels.len());
        if new_total_channels > self.config.channel.channel_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "total room channels {new_total_channels} exceeds channel-limit {}",
                self.config.channel.channel_limit
            )));
        }

        let timestamp = jiff::Timestamp::now().as_second();
        update_manifest_with_piggyback(
            &mut self.conn,
            &mut self.dirty,
            manifest_id,
            timestamp,
            &body,
        )?;

        let rec = ManifestRecord {
            manifest_id,
            timestamp,
            body,
        };
        self.write_cache(|cache| {
            cache.entries.insert(manifest_id, (rec, new_doc));
        });

        let _ = self.notify_tx.send(NotifyEvent::ManifestSet {
            manifest_id,
            timestamp,
        });

        Ok(())
    }

    fn op_channel_append(
        &mut self,
        user: Option<UserId>,
        addr: Address64,
        payload: Vec<u8>,
    ) -> Result<AppendResult, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_write(user)?;
            if cache.total_channels() > self.config.channel.channel_limit {
                return Err(BanquetteError::LimitExceeded(format!(
                    "total room channels {} exceeds channel-limit {}",
                    cache.total_channels(),
                    self.config.channel.channel_limit
                )));
            }
            let (_, doc) = cache.entries.get(&addr.manifest_id()).ok_or_else(|| {
                BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
            })?;
            let ch = doc
                .find_channel(addr.local_id())
                .ok_or_else(|| BanquetteError::NotFound(format!("channel {addr} not found")))?;
            if !room_auth.eval_c_auth(&ch.auth, user).can_write() {
                return Err(BanquetteError::Forbidden);
            }
            Ok(())
        })?;

        let append_limit = self.config.channel.append_size_limit_bytes();
        if payload.len() > append_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "payload size {} exceeds append-size-limit {append_limit}",
                payload.len()
            )));
        }

        let (max_seq, current_bytes) = channel_stats(&self.conn, addr)?;
        let channel_limit_bytes = self.config.channel.channel_size_limit_bytes() as u64;
        let new_total_bytes = current_bytes.saturating_add(payload.len() as u64);
        if new_total_bytes > channel_limit_bytes {
            return Err(BanquetteError::LimitExceeded(format!(
                "channel {addr} size {new_total_bytes} exceeds channel-size-limit {channel_limit_bytes}"
            )));
        }

        let seq = max_seq
            .checked_add(1)
            .ok_or_else(|| BanquetteError::LimitExceeded("channel seq overflow".into()))?;
        let entropy = Entropy::random()?;
        let timestamp = jiff::Timestamp::now().as_second();

        append_message_with_piggyback(
            &mut self.conn,
            &mut self.dirty,
            addr,
            seq,
            timestamp,
            entropy,
            user,
            &payload,
        )?;

        let head = Head96::new(addr.manifest_id(), addr.local_id(), seq);
        let _ = self.notify_tx.send(NotifyEvent::ChannelHead {
            channel: addr,
            head,
        });

        Ok(AppendResult {
            head,
            seq,
            timestamp,
            entropy,
        })
    }

    fn op_channel_catchup(
        &self,
        user: Option<UserId>,
        addr: Address64,
        after_seq: u32,
    ) -> Result<Vec<ChannelMessage>, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_read(user)?;
            let (_, doc) = cache.entries.get(&addr.manifest_id()).ok_or_else(|| {
                BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
            })?;
            let ch = doc
                .find_channel(addr.local_id())
                .ok_or_else(|| BanquetteError::NotFound(format!("channel {addr} not found")))?;
            if !room_auth.eval_c_auth(&ch.auth, user).can_read() {
                return Err(BanquetteError::Forbidden);
            }
            Ok(())
        })?;

        catchup_messages(&self.conn, addr, after_seq)
    }

    fn op_state_read(
        &self,
        user: Option<UserId>,
        addr: Address64,
    ) -> Result<StateReadResult, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_read(user)?;
            let (_, doc) = cache.entries.get(&addr.manifest_id()).ok_or_else(|| {
                BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
            })?;
            let st = doc
                .find_state(addr.local_id())
                .ok_or_else(|| BanquetteError::NotFound(format!("state {addr} not found")))?;
            if !room_auth.eval_c_auth(&st.auth, user).can_read() {
                return Err(BanquetteError::Forbidden);
            }
            Ok(())
        })?;

        let mut entries = read_committed_state(&self.conn, addr)?;
        if let Some(dirty_map) = self.dirty.get(&addr) {
            for (k, v_opt) in dirty_map {
                match v_opt {
                    Some(v) => {
                        entries.insert(k.clone(), v.clone());
                    }
                    None => {
                        entries.remove(k);
                    }
                }
            }
        }
        let seq = self.state_seqs.get(&addr).copied().unwrap_or(0);
        Ok(StateReadResult {
            incrn: self.incrn,
            seq,
            entries,
        })
    }

    fn op_state_mutate(
        &mut self,
        user: Option<UserId>,
        addr: Address64,
        set: BTreeMap<String, Vec<u8>>,
        delete: Vec<String>,
    ) -> Result<StateMutateResult, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_write(user)?;
            let (_, doc) = cache.entries.get(&addr.manifest_id()).ok_or_else(|| {
                BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
            })?;
            let st = doc
                .find_state(addr.local_id())
                .ok_or_else(|| BanquetteError::NotFound(format!("state {addr} not found")))?;
            if !room_auth.eval_c_auth(&st.auth, user).can_write() {
                return Err(BanquetteError::Forbidden);
            }
            Ok(())
        })?;

        let delta_limit = self.config.state.delta_size_limit_bytes();
        let delta_size = compute_delta_size(&set, &delete);
        if delta_size > delta_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state delta size {delta_size} exceeds delta-size-limit {delta_limit}"
            )));
        }

        let mut effective_keys = read_committed_state_keys(&self.conn, addr)?;
        if let Some(dirty_map) = self.dirty.get(&addr) {
            for (k, v_opt) in dirty_map {
                match v_opt {
                    Some(_) => {
                        effective_keys.insert(k.clone());
                    }
                    None => {
                        effective_keys.remove(k);
                    }
                }
            }
        }
        for k in &delete {
            effective_keys.remove(k);
        }
        for k in set.keys() {
            effective_keys.insert(k.clone());
        }

        if effective_keys.len() > self.config.state.kv_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state {addr} key count {} exceeds kv-limit {}",
                effective_keys.len(),
                self.config.state.kv_limit
            )));
        }

        {
            let entry = self.dirty.entry(addr).or_default();
            for k in &delete {
                entry.insert(k.clone(), None);
            }
            for (k, v) in &set {
                entry.insert(k.clone(), Some(v.clone()));
            }
        }

        let seq_entry = self.state_seqs.entry(addr).or_insert(0);
        *seq_entry = seq_entry.saturating_add(1);
        let new_seq = *seq_entry;

        let total_dirty_entries: usize = self.dirty.values().map(BTreeMap::len).sum();
        if total_dirty_entries >= self.config.state.dirty_buffer {
            flush_all_dirty(&mut self.conn, &mut self.dirty)?;
        }

        let _ = self.notify_tx.send(NotifyEvent::StateDelta {
            state: addr,
            incrn: self.incrn,
            seq: new_seq,
            set,
            delete,
        });

        Ok(StateMutateResult {
            incrn: self.incrn,
            seq: new_seq,
        })
    }

    fn op_state_snapshot_take(
        &mut self,
        user: Option<UserId>,
        addr: Address64,
        keys: Vec<String>,
    ) -> Result<u64, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_write(user)?;
            let (_, doc) = cache.entries.get(&addr.manifest_id()).ok_or_else(|| {
                BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
            })?;
            let st = doc
                .find_state(addr.local_id())
                .ok_or_else(|| BanquetteError::NotFound(format!("state {addr} not found")))?;
            if !room_auth.eval_c_auth(&st.auth, user).can_read() {
                return Err(BanquetteError::Forbidden);
            }
            Ok(())
        })?;

        flush_single_state(&mut self.conn, &mut self.dirty, addr)?;
        take_snapshot(&mut self.conn, addr, keys, self.config.state.snapshot_limit)
    }

    fn op_state_snapshot_get(
        &self,
        user: Option<UserId>,
        addr: Address64,
        snaps: Vec<u64>,
    ) -> Result<Vec<SnapshotRecord>, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_read(user)?;
            let (_, doc) = cache.entries.get(&addr.manifest_id()).ok_or_else(|| {
                BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
            })?;
            let st = doc
                .find_state(addr.local_id())
                .ok_or_else(|| BanquetteError::NotFound(format!("state {addr} not found")))?;
            if !room_auth.eval_c_auth(&st.auth, user).can_read() {
                return Err(BanquetteError::Forbidden);
            }
            Ok(())
        })?;

        get_snapshots(&self.conn, addr, snaps)
    }

    fn readable_channel_addrs(
        &self,
        user: Option<UserId>,
    ) -> Result<Vec<Address64>, BanquetteError> {
        self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_read(user)?;
            let mut addrs = Vec::new();
            for (&manifest_id, (_, doc)) in &cache.entries {
                for ch in &doc.channels {
                    if room_auth.eval_c_auth(&ch.auth, user).can_read() {
                        addrs.push(Address64::new(manifest_id, ch.ptr));
                    }
                }
            }
            Ok(addrs)
        })
    }

    fn op_channel_account_ids(&self, user: Option<UserId>) -> Result<Vec<UserId>, BanquetteError> {
        let addrs = self.readable_channel_addrs(user)?;
        collect_channel_account_ids(&self.conn, &addrs)
    }

    fn op_backup(
        &mut self,
        user: Option<UserId>,
        account_names: BTreeMap<UserId, String>,
    ) -> Result<Vec<u8>, BanquetteError> {
        let (manifests, channel_addrs, state_addrs) = self.read_cache(|cache| {
            let room_auth = cache.require_r_auth_read(user)?;
            let mut manifests = Vec::new();
            let mut channels = Vec::new();
            let mut states = Vec::new();
            for (&manifest_id, (rec, doc)) in &cache.entries {
                if cache.can_read_manifest(room_auth, user, manifest_id) {
                    manifests.push(rec.clone());
                }
                for ch in &doc.channels {
                    if room_auth.eval_c_auth(&ch.auth, user).can_read() {
                        channels.push(Address64::new(manifest_id, ch.ptr));
                    }
                }
                for st in &doc.states {
                    if room_auth.eval_c_auth(&st.auth, user).can_read() {
                        states.push(Address64::new(manifest_id, st.ptr));
                    }
                }
            }
            Ok::<_, BanquetteError>((manifests, channels, states))
        })?;

        let now = tokio::time::Instant::now();
        while let Some(&oldest) = self.backup_timestamps.front() {
            if now.saturating_duration_since(oldest) >= BACKUP_WINDOW {
                self.backup_timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.backup_timestamps.len() >= self.config.backup_request_per_hour as usize {
            return Err(BanquetteError::RateLimited);
        }
        self.backup_timestamps.push_back(now);

        flush_all_dirty(&mut self.conn, &mut self.dirty)?;

        let mut channels_data = Vec::with_capacity(channel_addrs.len());
        for addr in channel_addrs {
            let msgs = catchup_messages(&self.conn, addr, 0)?;
            channels_data.push((addr, msgs));
        }

        let mut states_data = Vec::with_capacity(state_addrs.len());
        let mut snapshots_data = Vec::new();
        for addr in state_addrs {
            let entries = read_committed_state(&self.conn, addr)?;
            states_data.push((addr, entries));
            let snaps = read_all_snapshots(&self.conn, addr)?;
            if !snaps.is_empty() {
                snapshots_data.push((addr, snaps));
            }
        }

        build_backup_zip(
            &manifests,
            &channels_data,
            &states_data,
            &snapshots_data,
            &account_names,
        )
    }

    fn op_subscribe_notify(&self, user: Option<UserId>) -> Result<NotifyReceiver, BanquetteError> {
        self.read_cache(|cache| {
            cache.require_r_auth_read(user)?;
            Ok::<_, BanquetteError>(())
        })?;

        if let Some(uid) = user {
            let mut guard = self
                .active_counts
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard.entry(uid).or_insert(0) += 1;
        }

        Ok(NotifyReceiver {
            rx: self.notify_tx.subscribe(),
            user,
            cache: Arc::clone(&self.cache),
            active_counts: Arc::clone(&self.active_counts),
        })
    }

    fn op_members_list(&self, user: Option<UserId>) -> Result<Vec<RoomMember>, BanquetteError> {
        self.read_cache(|cache| {
            cache.require_r_auth_read(user)?;
            Ok::<_, BanquetteError>(())
        })?;

        let active_set: BTreeSet<UserId> = {
            let guard = self
                .active_counts
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.keys().copied().collect()
        };

        let mut all_ids = self.members.clone();
        all_ids.extend(active_set.iter().copied());

        Ok(all_ids
            .into_iter()
            .map(|uid| RoomMember {
                user_id: uid,
                active: active_set.contains(&uid),
            })
            .collect())
    }
}

fn random_u64() -> Result<u64, BanquetteError> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|e| BanquetteError::Core(CoreError::Rng(e.to_string())))?;
    Ok(u64::from_le_bytes(bytes))
}

fn compute_delta_size(set: &BTreeMap<String, Vec<u8>>, delete: &[String]) -> usize {
    let set_bytes = set.iter().fold(0usize, |acc, (k, v)| {
        acc.saturating_add(k.len()).saturating_add(v.len())
    });
    let del_bytes = delete
        .iter()
        .fold(0usize, |acc, k| acc.saturating_add(k.len()));
    set_bytes.saturating_add(del_bytes)
}

fn inject_creator_ownership(body: &str, uid: UserId) -> Result<String, BanquetteError> {
    let mut val: toml::Value = toml::from_str(body)
        .map_err(|e| BanquetteError::BadRequest(format!("invalid TOML: {e}")))?;
    let root = val
        .as_table_mut()
        .ok_or_else(|| BanquetteError::BadRequest("manifest root must be a table".into()))?;
    let meta = root
        .get_mut("meta")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| BanquetteError::BadRequest("missing [meta] table".into()))?;
    let auth = meta
        .get_mut("auth")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| BanquetteError::BadRequest("missing [meta.auth] table".into()))?;
    auth.insert(
        uid.to_hex(),
        toml::Value::Integer(i64::from(PermBits::ALL.bits())),
    );
    toml::to_string(&val)
        .map_err(|e| BanquetteError::BadRequest(format!("failed to serialize manifest: {e}")))
}
