//! Per-room actor coordinator (`RoomActor`), [`BanquetteHandle`], and SQLite room connection setup.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex as StdMutex, MutexGuard, RwLock as StdRwLock, RwLockReadGuard, RwLockWriteGuard,
};
use std::time::{Duration, Instant};

use carte::config::BanquetteConfig;
use carte::{Address64, CarteError, ManifestId, RoomId, UserId};
use rusqlite::{Connection, Transaction};
use tokio::sync::{mpsc, oneshot};

use crate::backup::{BackupLimiter, op_backup};
use crate::channel::{op_append, op_catchup};
use crate::ephemeral::op_send as op_ephemeral_send;
use crate::error::BanquetteError;
use crate::manifest::{ManifestCache, init_and_load_manifests, op_list, op_new, op_set};
use crate::members::MemberRegistry;
use crate::sse::{NotifyHub, NotifyReceiver};
use crate::state::{DirtyStates, StateStore, write_dirty_to_tx};
use crate::types::{
    AppendResult, ChannelMessage, EphemeralSendResult, ManifestRecord, NotifyEvent, RoomMember,
    SnapshotRecord, StateMutateResult, StateReadResult,
};

const COMMAND_CHANNEL_CAPACITY: usize = 256;

pub(crate) type SharedManifestCache = Arc<StdRwLock<ManifestCache>>;

pub(crate) fn lock_unpoisoned<T>(m: &StdMutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn read_unpoisoned<T>(rw: &StdRwLock<T>) -> RwLockReadGuard<'_, T> {
    rw.read().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn write_unpoisoned<T>(rw: &StdRwLock<T>) -> RwLockWriteGuard<'_, T> {
    rw.write().unwrap_or_else(|p| p.into_inner())
}

/// Opens a per-room SQLite database with WAL + `synchronous = FULL` and ensures schema exists.
pub(crate) fn open_room_db(db_path: &Path) -> Result<Connection, BanquetteError> {
    if let Some(parent) = db_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = FULL;
        CREATE TABLE IF NOT EXISTS manifests (
            manifest_id INTEGER PRIMARY KEY,
            timestamp INTEGER NOT NULL,
            body TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS messages (
            manifest_id INTEGER NOT NULL,
            channel_id INTEGER NOT NULL,
            seq INTEGER NOT NULL,
            timestamp INTEGER NOT NULL,
            entropy BLOB NOT NULL,
            account_id BLOB NOT NULL,
            payload TEXT NOT NULL,
            PRIMARY KEY (manifest_id, channel_id, seq)
        );
        CREATE TABLE IF NOT EXISTS states (
            manifest_id INTEGER NOT NULL,
            state_id INTEGER NOT NULL,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY (manifest_id, state_id, key)
        );
        CREATE TABLE IF NOT EXISTS snapshot (
            manifest_id INTEGER NOT NULL,
            state_id INTEGER NOT NULL,
            snap INTEGER NOT NULL,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY (manifest_id, state_id, snap, key)
        );
        CREATE TABLE IF NOT EXISTS members (
            account_id BLOB PRIMARY KEY
        );
        ",
    )?;
    Ok(conn)
}

/// Runs `op` inside a SQLite transaction that piggybacks all pending dirty state writes,
/// clearing `dirty` upon commit.
pub(crate) fn with_piggyback_tx<T>(
    conn: &mut Connection,
    dirty: &mut DirtyStates,
    op: impl FnOnce(&Transaction<'_>) -> Result<T, BanquetteError>,
) -> Result<T, BanquetteError> {
    let tx = conn.transaction()?;
    write_dirty_to_tx(&tx, dirty)?;
    let out = op(&tx)?;
    tx.commit()?;
    dirty.clear();
    Ok(out)
}

enum CommandOp {
    ManifestList {
        reply: oneshot::Sender<Result<Vec<ManifestRecord>, BanquetteError>>,
    },
    ManifestNew {
        body: String,
        reply: oneshot::Sender<Result<ManifestId, BanquetteError>>,
    },
    ManifestSet {
        manifest_id: ManifestId,
        body: String,
        reply: oneshot::Sender<Result<(), BanquetteError>>,
    },
    ChannelAppend {
        addr: Address64,
        payload: String,
        reply: oneshot::Sender<Result<AppendResult, BanquetteError>>,
    },
    ChannelCatchup {
        addr: Address64,
        after_seq: u32,
        reply: oneshot::Sender<Result<Vec<ChannelMessage>, BanquetteError>>,
    },
    StateRead {
        addr: Address64,
        reply: oneshot::Sender<Result<StateReadResult, BanquetteError>>,
    },
    StateMutate {
        addr: Address64,
        set: BTreeMap<String, String>,
        delete: Vec<String>,
        reply: oneshot::Sender<Result<StateMutateResult, BanquetteError>>,
    },
    StateSnapshotTake {
        addr: Address64,
        keys: Vec<String>,
        reply: oneshot::Sender<Result<u64, BanquetteError>>,
    },
    StateSnapshotGet {
        addr: Address64,
        snaps: Vec<u64>,
        reply: oneshot::Sender<Result<Vec<SnapshotRecord>, BanquetteError>>,
    },
    EphemeralSend {
        addr: Address64,
        payload: String,
        reply: oneshot::Sender<Result<EphemeralSendResult, BanquetteError>>,
    },
    Backup {
        account_names: BTreeMap<UserId, String>,
        reply: oneshot::Sender<Result<Vec<u8>, BanquetteError>>,
    },
    SubscribeNotify {
        reply: oneshot::Sender<Result<NotifyReceiver, BanquetteError>>,
    },
    MembersList {
        reply: oneshot::Sender<Result<Vec<RoomMember>, BanquetteError>>,
    },
}

enum Command {
    Op {
        user: Option<UserId>,
        op: CommandOp,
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
        let members = MemberRegistry::load(&conn)?;
        let cache = Arc::new(StdRwLock::new(ManifestCache::from_loaded(loaded)));
        let incrn = random_u64()?;
        let last_activity = Arc::new(StdMutex::new(Instant::now()));

        let (tx, rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let (sse, disconnect_rx, _disconnect_tx) = NotifyHub::new();

        let actor = RoomActor {
            conn,
            config,
            cache,
            members,
            states: StateStore::new(incrn),
            sse,
            _disconnect_tx,
            backup_limiter: BackupLimiter::default(),
        };

        tokio::spawn(actor.run(rx, disconnect_rx));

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
        *lock_unpoisoned(&self.last_activity)
    }

    async fn call<T>(
        &self,
        make_cmd: impl FnOnce(oneshot::Sender<Result<T, BanquetteError>>) -> Command,
    ) -> Result<T, BanquetteError> {
        *lock_unpoisoned(&self.last_activity) = Instant::now();
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(make_cmd(reply_tx))
            .await
            .map_err(|_| BanquetteError::Closed)?;
        reply_rx.await.map_err(|_| BanquetteError::Closed)?
    }

    async fn call_op<T>(
        &self,
        user: Option<UserId>,
        make_op: impl FnOnce(oneshot::Sender<Result<T, BanquetteError>>) -> CommandOp,
    ) -> Result<T, BanquetteError> {
        self.call(|reply| Command::Op {
            user,
            op: make_op(reply),
        })
        .await
    }

    /// Lists all manifests readable by `user`.
    pub async fn manifest_list(
        &self,
        user: Option<UserId>,
    ) -> Result<Vec<ManifestRecord>, BanquetteError> {
        self.call_op(user, |reply| CommandOp::ManifestList { reply })
            .await
    }

    /// Creates a new manifest, assigning the next `ManifestId` and ensuring `user` has
    /// `[meta.auth]` ownership (`0b0111`).
    pub async fn manifest_new(
        &self,
        user: Option<UserId>,
        body: String,
    ) -> Result<ManifestId, BanquetteError> {
        self.call_op(user, |reply| CommandOp::ManifestNew { body, reply })
            .await
    }

    /// Replaces an existing manifest's TOML body.
    pub async fn manifest_set(
        &self,
        user: Option<UserId>,
        manifest_id: ManifestId,
        body: String,
    ) -> Result<(), BanquetteError> {
        self.call_op(user, |reply| CommandOp::ManifestSet {
            manifest_id,
            body,
            reply,
        })
        .await
    }

    /// Appends a message payload to the channel at `addr`, piggybacking dirty state flushes.
    pub async fn channel_append(
        &self,
        user: Option<UserId>,
        addr: Address64,
        payload: String,
    ) -> Result<AppendResult, BanquetteError> {
        self.call_op(user, |reply| CommandOp::ChannelAppend {
            addr,
            payload,
            reply,
        })
        .await
    }

    /// Reads channel messages at `addr` with `seq > after_seq`.
    pub async fn channel_catchup(
        &self,
        user: Option<UserId>,
        addr: Address64,
        after_seq: u32,
    ) -> Result<Vec<ChannelMessage>, BanquetteError> {
        self.call_op(user, |reply| CommandOp::ChannelCatchup {
            addr,
            after_seq,
            reply,
        })
        .await
    }

    /// Reads the current state entries at `addr` (SQLite merged with dirty buffer).
    pub async fn state_read(
        &self,
        user: Option<UserId>,
        addr: Address64,
    ) -> Result<StateReadResult, BanquetteError> {
        self.call_op(user, |reply| CommandOp::StateRead { addr, reply })
            .await
    }

    /// Applies key-value updates (`set`) and removals (`delete`) to the state at `addr`.
    pub async fn state_mutate(
        &self,
        user: Option<UserId>,
        addr: Address64,
        set: BTreeMap<String, String>,
        delete: Vec<String>,
    ) -> Result<StateMutateResult, BanquetteError> {
        self.call_op(user, |reply| CommandOp::StateMutate {
            addr,
            set,
            delete,
            reply,
        })
        .await
    }

    /// Flushes the target state at `addr` and captures a deduplicated snapshot of `keys`.
    pub async fn state_snapshot_take(
        &self,
        user: Option<UserId>,
        addr: Address64,
        keys: Vec<String>,
    ) -> Result<u64, BanquetteError> {
        self.call_op(user, |reply| CommandOp::StateSnapshotTake {
            addr,
            keys,
            reply,
        })
        .await
    }

    /// Retrieves stored snapshots for `addr` matching `snaps`.
    pub async fn state_snapshot_get(
        &self,
        user: Option<UserId>,
        addr: Address64,
        snaps: Vec<u64>,
    ) -> Result<Vec<SnapshotRecord>, BanquetteError> {
        self.call_op(user, |reply| CommandOp::StateSnapshotGet {
            addr,
            snaps,
            reply,
        })
        .await
    }

    /// Broadcasts a validated ephemeral TOML payload on `addr` to all readable SSE subscribers
    /// without persisting to SQLite.
    pub async fn ephemeral_send(
        &self,
        user: Option<UserId>,
        addr: Address64,
        payload: String,
    ) -> Result<EphemeralSendResult, BanquetteError> {
        self.call_op(user, |reply| CommandOp::EphemeralSend {
            addr,
            payload,
            reply,
        })
        .await
    }

    /// Exports an uncompressed (`Stored`) ZIP backup containing readable manifests, channels,
    /// states, snapshots, and `account.toml`, subject to `backup_request_per_hour`.
    pub async fn backup(
        &self,
        user: Option<UserId>,
        account_names: BTreeMap<UserId, String>,
    ) -> Result<Vec<u8>, BanquetteError> {
        self.call_op(user, |reply| CommandOp::Backup {
            account_names,
            reply,
        })
        .await
    }

    /// Subscribes to real-time room notifications filtered by `user`'s current read permissions.
    pub async fn subscribe_notify(
        &self,
        user: Option<UserId>,
    ) -> Result<NotifyReceiver, BanquetteError> {
        self.call_op(user, |reply| CommandOp::SubscribeNotify { reply })
            .await
    }

    /// Lists all authenticated accounts recorded in `members` along with their live SSE
    /// connection (`active`) status.
    pub async fn members(&self, user: Option<UserId>) -> Result<Vec<RoomMember>, BanquetteError> {
        self.call_op(user, |reply| CommandOp::MembersList { reply })
            .await
    }

    /// Flushes all dirty state buffers to SQLite and cleanly terminates the room actor task.
    pub async fn shutdown(&self) -> Result<(), BanquetteError> {
        self.call(|reply| Command::Shutdown { reply }).await
    }
}

struct RoomActor {
    conn: Connection,
    config: BanquetteConfig,
    cache: SharedManifestCache,
    members: MemberRegistry,
    states: StateStore,
    sse: NotifyHub,
    _disconnect_tx: mpsc::UnboundedSender<UserId>,
    backup_limiter: BackupLimiter,
}

impl RoomActor {
    async fn run(
        mut self,
        mut rx: mpsc::Receiver<Command>,
        mut disconnect_rx: mpsc::UnboundedReceiver<UserId>,
    ) {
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
                            let res = self.states.flush_all(&mut self.conn);
                            let _ = reply.send(res);
                            break;
                        }
                        Some(Command::Op { user, op }) => {
                            self.dispatch(user, op);
                        }
                        None => {
                            let _ = self.states.flush_all(&mut self.conn);
                            break;
                        }
                    }
                }
                Some(uid) = disconnect_rx.recv() => {
                    self.sse.publish(NotifyEvent::MemberPresence {
                        user_id: uid,
                        active: false,
                    });
                }
                _ = flush_interval.tick() => {
                    let _ = self.states.flush_all(&mut self.conn);
                }
            }
        }
    }

    fn dispatch(&mut self, user: Option<UserId>, op: CommandOp) {
        self.members
            .record_if_readable(&self.conn, &self.cache, user);
        match op {
            CommandOp::ManifestList { reply } => {
                let _ = reply.send(op_list(&self.cache, user));
            }
            CommandOp::ManifestNew { body, reply } => {
                let _ = reply.send(op_new(
                    &mut self.conn,
                    &self.config,
                    &self.cache,
                    &mut self.states,
                    &self.sse,
                    user,
                    body,
                ));
            }
            CommandOp::ManifestSet {
                manifest_id,
                body,
                reply,
            } => {
                let _ = reply.send(op_set(
                    &mut self.conn,
                    &self.config,
                    &self.cache,
                    &mut self.states,
                    &self.sse,
                    user,
                    manifest_id,
                    body,
                ));
            }
            CommandOp::ChannelAppend {
                addr,
                payload,
                reply,
            } => {
                let _ = reply.send(op_append(
                    &mut self.conn,
                    &self.config,
                    &self.cache,
                    &mut self.states,
                    &self.sse,
                    user,
                    addr,
                    payload,
                ));
            }
            CommandOp::ChannelCatchup {
                addr,
                after_seq,
                reply,
            } => {
                let _ = reply.send(op_catchup(&self.conn, &self.cache, user, addr, after_seq));
            }
            CommandOp::StateRead { addr, reply } => {
                let _ = reply.send(self.states.read(&self.conn, &self.cache, user, addr));
            }
            CommandOp::StateMutate {
                addr,
                set,
                delete,
                reply,
            } => {
                let _ = reply.send(self.states.mutate(
                    &mut self.conn,
                    &self.config,
                    &self.cache,
                    &self.sse,
                    user,
                    addr,
                    set,
                    delete,
                ));
            }
            CommandOp::StateSnapshotTake { addr, keys, reply } => {
                let _ = reply.send(self.states.snapshot_take(
                    &mut self.conn,
                    &self.config,
                    &self.cache,
                    user,
                    addr,
                    keys,
                ));
            }
            CommandOp::StateSnapshotGet { addr, snaps, reply } => {
                let _ = reply.send(self.states.snapshot_get(
                    &self.conn,
                    &self.cache,
                    user,
                    addr,
                    snaps,
                ));
            }
            CommandOp::EphemeralSend {
                addr,
                payload,
                reply,
            } => {
                let _ = reply.send(op_ephemeral_send(
                    &self.config,
                    &self.cache,
                    &self.sse,
                    user,
                    addr,
                    payload,
                ));
            }
            CommandOp::Backup {
                account_names,
                reply,
            } => {
                let _ = reply.send(op_backup(
                    &mut self.conn,
                    &self.config,
                    &self.cache,
                    &mut self.states,
                    &mut self.backup_limiter,
                    user,
                    account_names,
                ));
            }
            CommandOp::SubscribeNotify { reply } => {
                let _ = reply.send(self.sse.subscribe(&self.cache, &self.members, user));
            }
            CommandOp::MembersList { reply } => {
                let _ = reply.send(self.members.list(&self.cache, user));
            }
        }
    }
}

fn random_u64() -> Result<u64, BanquetteError> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes)
        .map_err(|e| BanquetteError::Core(CarteError::Rng(e.to_string())))?;
    Ok(u64::from_le_bytes(bytes))
}
