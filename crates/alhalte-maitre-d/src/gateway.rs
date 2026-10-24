//! WebSocket room demultiplexer and local-transport bridge with `alhalte-banquette`.
//!
//! The protocol codec is transport-independent: Unix uses a UNIX domain socket,
//! Windows uses a named pipe (Tokio 1.54 does not expose AF_UNIX on Windows).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use alhalte_banquette::{
    BanquetteToMaitreD, ClientFrame, MaitreDToBanquette, ProtocolCodec, RoomPermissionLevel,
    ServerFrame,
};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(windows)]
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::sync::{RwLock, mpsc, oneshot, watch};
use tokio_util::codec::Framed;

use crate::error::{MaitreDError, Result};
use crate::spawner::{BanquetteEndpoint, BanquetteSpawner};

type ExportResponseSender = oneshot::Sender<std::result::Result<Vec<u8>, String>>;

/// A transport-agnostic banquette connection.
trait AsyncReadWrite: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncReadWrite for T {}

type BoxedStream = Box<dyn AsyncReadWrite>;

/// How long a one-shot permission request waits for an answer from banquette.
///
/// A permission query always produces one `AccountPermissionResponse`, and a
/// permission mutation produces exactly one `PermissionsUpdated` or `Error`.
/// The timeout only guards against a wedged room process.
const PERMISSION_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Grace period to wait for a `banquette` instance to acknowledge `ShutdownRoom`
/// and complete its final persist to `cellar` before reporting a timeout (Issue #291).
const ROOM_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

/// Active bidirectional bridge connecting WebSocket clients in a room with a `banquette` process.
pub struct RoomBridge {
    /// 64-bit room identifier.
    pub room_id: u64,
    /// Connected client senders (client_id -> channel to client WebSocket).
    clients: Arc<RwLock<HashMap<u64, mpsc::Sender<ServerFrame>>>>,
    /// Current scene association for each client.
    client_scenes: Arc<RwLock<HashMap<u64, String>>>,
    /// Unbounded sender queue into the banquette transport.
    to_banquette_tx: mpsc::UnboundedSender<MaitreDToBanquette>,
    /// Pending export snapshot response senders.
    pending_exports: Arc<RwLock<HashMap<u64, ExportResponseSender>>>,
    /// Pending `QueryAccountPermission` response senders.
    pending_permission_queries: Arc<RwLock<HashMap<u64, oneshot::Sender<RoomPermissionLevel>>>>,
    /// Monotonic counter for export request IDs.
    export_counter: Arc<AtomicU64>,
    /// Monotonic counter for `QueryAccountPermission` request IDs.
    permission_counter: Arc<AtomicU64>,
    /// Client ID namespace for the transient clients used by permission requests.
    ///
    /// Real WebSocket clients are allocated upward from 1, so this counter walks
    /// down from `u64::MAX`; the two namespaces cannot collide.
    proxy_client_counter: Arc<AtomicU64>,
    /// Signaled when the banquette reader loop terminates (after final persist on graceful shutdown).
    terminated_rx: watch::Receiver<bool>,
}

impl RoomBridge {
    /// Spawns a banquette for `room_id`, connects to its local endpoint, and returns the bridge.
    ///
    /// `admin_account` is the room creator, which banquette makes its initial
    /// `Admin` when the room starts from scratch. No room head is passed: banquette
    /// restores itself from cellar's `room/<room_id>/head` alias, and a head that
    /// cannot be restored fails the spawn instead of yielding an empty room
    /// (Issue #192).
    ///
    /// # Errors
    ///
    /// Returns an error when the spawner fails (including a persisted head that
    /// cannot be downloaded, decoded, or validated) or the local transport does
    /// not become connectable in time.
    pub async fn new(
        room_id: u64,
        admin_account: u64,
        spawner: Arc<dyn BanquetteSpawner>,
        on_terminated: impl Fn(u64) + Send + Sync + 'static,
    ) -> Result<Self> {
        let clients = Arc::new(RwLock::new(HashMap::new()));
        let client_scenes = Arc::new(RwLock::new(HashMap::new()));
        let pending_exports = Arc::new(RwLock::new(HashMap::new()));
        let pending_permission_queries = Arc::new(RwLock::new(HashMap::new()));
        let export_counter = Arc::new(AtomicU64::new(1));
        let permission_counter = Arc::new(AtomicU64::new(1));
        let proxy_client_counter = Arc::new(AtomicU64::new(u64::MAX));
        let (to_banquette_tx, mut to_banquette_rx) =
            mpsc::unbounded_channel::<MaitreDToBanquette>();
        let (terminated_tx, terminated_rx) = watch::channel(false);

        let bridge_clients = Arc::clone(&clients);
        let bridge_scenes = Arc::clone(&client_scenes);
        let bridge_exports = Arc::clone(&pending_exports);
        let bridge_permission_queries = Arc::clone(&pending_permission_queries);

        tracing::info!("Launching banquette for room {room_id}...");
        let endpoint = spawner.spawn_banquette(room_id, admin_account).await?;

        // Connect to the local transport with a retry loop. Named-pipe/server
        // startup can take longer than a UNIX socket bind, so allow 30 seconds.
        let stream = match Self::connect_with_retry(&endpoint, 600, Duration::from_millis(50)).await
        {
            Ok(stream) => stream,
            Err(err) => {
                // Ensure any child process that failed to bind or wedged during startup
                // is stopped and reaped instead of lingering (Issue #292).
                let _ = spawner.shutdown_room(room_id).await;
                return Err(err);
            }
        };

        tracing::info!(
            "Connected to banquette for room {room_id} at {}",
            endpoint.describe()
        );

        let (read_half, write_half) = tokio::io::split(stream);
        let mut writer = Framed::new(write_half, ProtocolCodec::<MaitreDToBanquette>::new());
        let mut reader = Framed::new(read_half, ProtocolCodec::<BanquetteToMaitreD>::new());

        // Task to flush and stream outgoing frames to banquette
        let write_task = tokio::spawn(async move {
            while let Some(msg) = to_banquette_rx.recv().await {
                let is_shutdown = matches!(msg, MaitreDToBanquette::ShutdownRoom);
                if let Err(e) = writer.send(msg).await {
                    tracing::error!("Error writing frame to banquette: {e:?}");
                    break;
                }
                if is_shutdown {
                    let _ = writer.flush().await;
                    break;
                }
            }
        });

        tokio::spawn(async move {
            // Read incoming responses and broadcasts from banquette
            while let Some(item) = reader.next().await {
                match item {
                    Ok(frame) => {
                        Self::dispatch_banquette_frame(
                            frame,
                            room_id,
                            &bridge_clients,
                            &bridge_scenes,
                            &bridge_exports,
                            &bridge_permission_queries,
                        )
                        .await;
                    }
                    Err(e) => {
                        tracing::error!(
                            "Error reading frame from banquette for room {room_id}: {e:?}"
                        );
                        break;
                    }
                }
            }

            write_task.abort();
            tracing::info!("Banquette bridge for room {room_id} terminated");
            {
                let mut pending = bridge_exports.write().await;
                pending.clear();
            }
            {
                let mut pending = bridge_permission_queries.write().await;
                pending.clear();
            }
            on_terminated(room_id);
            let _ = terminated_tx.send(true);
        });

        Ok(Self {
            room_id,
            clients,
            client_scenes,
            to_banquette_tx,
            pending_exports,
            pending_permission_queries,
            export_counter,
            permission_counter,
            proxy_client_counter,
            terminated_rx,
        })
    }

    /// Requests a graceful shutdown of the room's `banquette` process over the
    /// local IPC transport and waits for the bridge to terminate (Issue #291).
    ///
    /// On receipt of [`MaitreDToBanquette::ShutdownRoom`], `banquette` stops its
    /// heartbeat loop, persists the final room state to `cellar` (moving
    /// `room/<room_id>/head` and releasing the superseded head reference), emits
    /// [`BanquetteToMaitreD::RoomTerminated`], and closes the transport.
    pub async fn shutdown(&self) -> Result<()> {
        let _ = self.to_banquette_tx.send(MaitreDToBanquette::ShutdownRoom);
        let mut rx = self.terminated_rx.clone();
        if *rx.borrow_and_update() {
            return Ok(());
        }
        match tokio::time::timeout(ROOM_SHUTDOWN_TIMEOUT, rx.changed()).await {
            Ok(_) => Ok(()),
            Err(_) => Err(MaitreDError::Banquette(format!(
                "Timed out waiting for banquette room {:016x} to shut down",
                self.room_id
            ))),
        }
    }

    /// Retries connecting to the banquette local transport until ready or timeout.
    async fn connect_with_retry(
        endpoint: &BanquetteEndpoint,
        max_attempts: usize,
        delay: Duration,
    ) -> Result<BoxedStream> {
        for _attempt in 0..max_attempts {
            match endpoint {
                #[cfg(unix)]
                BanquetteEndpoint::UnixSocket(path) => {
                    if path.exists()
                        && let Ok(stream) = UnixStream::connect(path).await
                    {
                        return Ok(Box::new(stream));
                    }
                }
                #[cfg(windows)]
                BanquetteEndpoint::NamedPipe(name) => {
                    // ERROR_PIPE_BUSY (231) means the server exists but has no
                    // free instance yet; NotFound means it has not created the
                    // first instance. Both are retryable.
                    match ClientOptions::new().open(name) {
                        Ok(client) => return Ok(Box::new(client)),
                        Err(error)
                            if error.kind() == std::io::ErrorKind::NotFound
                                || error.raw_os_error() == Some(231) => {}
                        Err(error) => {
                            return Err(MaitreDError::Banquette(format!(
                                "Failed to connect to banquette {}: {error}",
                                endpoint.describe()
                            )));
                        }
                    }
                }
            }
            tokio::time::sleep(delay).await;
        }
        Err(MaitreDError::Banquette(format!(
            "Timed out waiting for banquette {}",
            endpoint.describe()
        )))
    }

    /// Dispatches frames received from `banquette` to connected WebSocket clients and pending queries.
    async fn dispatch_banquette_frame(
        frame: BanquetteToMaitreD,
        room_id: u64,
        clients: &Arc<RwLock<HashMap<u64, mpsc::Sender<ServerFrame>>>>,
        client_scenes: &Arc<RwLock<HashMap<u64, String>>>,
        pending_exports: &Arc<RwLock<HashMap<u64, ExportResponseSender>>>,
        pending_permission_queries: &Arc<
            RwLock<HashMap<u64, oneshot::Sender<RoomPermissionLevel>>>,
        >,
    ) {
        match frame {
            BanquetteToMaitreD::SendToClient { client_id, frame } => {
                let cl = clients.read().await;
                if let Some(tx) = cl.get(&client_id) {
                    let _ = tx.send(frame).await;
                }
            }
            BanquetteToMaitreD::BroadcastToRoom { frame } => {
                let cl = clients.read().await;
                for tx in cl.values() {
                    let _ = tx.send(frame.clone()).await;
                }
            }
            BanquetteToMaitreD::BroadcastToScene { scene_id, frame } => {
                let cl = clients.read().await;
                let scenes = client_scenes.read().await;
                for (cid, tx) in cl.iter() {
                    let matches = match scenes.get(cid) {
                        Some(curr_scene) => curr_scene == &scene_id,
                        None => scene_id == "/",
                    };
                    if matches {
                        let _ = tx.send(frame.clone()).await;
                    }
                }
            }
            BanquetteToMaitreD::Pong => {
                tracing::trace!("Received Pong from banquette");
            }
            BanquetteToMaitreD::RoomTerminated { reason } => {
                tracing::info!("Banquette process reported room termination: {reason}");
                let cl = clients.read().await;
                for tx in cl.values() {
                    let _ = tx
                        .send(ServerFrame::Error {
                            code: "ROOM_TERMINATED".to_string(),
                            message: reason.clone(),
                        })
                        .await;
                }
            }
            BanquetteToMaitreD::ExportRoomResponse { request_id, result } => {
                let mut pending = pending_exports.write().await;
                if let Some(tx) = pending.remove(&request_id) {
                    let _ = tx.send(result);
                }
            }
            // answer to `RoomBridge::query_account_permission`.
            BanquetteToMaitreD::AccountPermissionResponse {
                request_id,
                account_id,
                permission,
            } => {
                let mut pending = pending_permission_queries.write().await;
                if let Some(tx) = pending.remove(&request_id) {
                    let _ = tx.send(permission);
                } else {
                    tracing::debug!(
                        "room {} account {account_id} permission {permission:?} (request {request_id}) had no waiter",
                        format!("{room_id:016x}")
                    );
                }
            }
        }
    }

    /// Asks banquette for the effective permission of `account_id`.
    ///
    /// `0` asks for the room default, which is what an anonymous client gets.
    /// The answer is banquette's `RoomData.permissions` /
    /// `RoomData.default_permission`; `maitre-d` has no permission table of its
    /// own (Issue #200).
    ///
    /// # Errors
    ///
    /// Returns an error when the request cannot be delivered or banquette does
    /// not answer before [`PERMISSION_REQUEST_TIMEOUT`].
    pub async fn query_account_permission(&self, account_id: u64) -> Result<RoomPermissionLevel> {
        let request_id = self.permission_counter.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending_permission_queries.write().await;
            pending.insert(request_id, tx);
        }

        if let Err(e) = self
            .to_banquette_tx
            .send(MaitreDToBanquette::QueryAccountPermission {
                request_id,
                account_id,
            })
        {
            let mut pending = self.pending_permission_queries.write().await;
            pending.remove(&request_id);
            return Err(MaitreDError::Banquette(format!(
                "Failed to send QueryAccountPermission to banquette: {e}"
            )));
        }

        match tokio::time::timeout(PERMISSION_REQUEST_TIMEOUT, rx).await {
            Ok(Ok(permission)) => Ok(permission),
            Ok(Err(_)) => Err(MaitreDError::Banquette(
                "Permission response channel dropped".to_string(),
            )),
            Err(_) => {
                let mut pending = self.pending_permission_queries.write().await;
                pending.remove(&request_id);
                Err(MaitreDError::Banquette(
                    "Account permission query timed out".to_string(),
                ))
            }
        }
    }

    /// Returns the room's permission table as banquette sees it.
    ///
    /// The query is sent as `account_id` through a transient client, so
    /// banquette itself decides whether that account may read the table. A
    /// `None` answer means banquette returned nothing (an account without
    /// access to the root scene).
    ///
    /// # Errors
    ///
    /// Returns an error when the request cannot be delivered or banquette does
    /// not answer before [`PERMISSION_REQUEST_TIMEOUT`].
    pub async fn permissions_snapshot(
        &self,
        account_id: u64,
    ) -> Result<Option<(RoomPermissionLevel, BTreeMap<u64, RoomPermissionLevel>)>> {
        let frame = self
            .send_permission_frame(account_id, ClientFrame::QueryPermissions, |frame| {
                matches!(
                    frame,
                    ServerFrame::PermissionsSnapshot { .. } | ServerFrame::Error { .. }
                )
            })
            .await?;

        match frame {
            ServerFrame::PermissionsSnapshot {
                default_permission,
                permissions,
            } => Ok(Some((default_permission, permissions))),
            ServerFrame::Error { code, message } => Err(MaitreDError::RoomPermissionRefused(
                format!("banquette refused the permission request ({code}): {message}"),
            )),
            other => Err(MaitreDError::Banquette(format!(
                "unexpected answer to QueryPermissions: {other:?}"
            ))),
        }
    }

    /// Applies [`ClientFrame::SetMemberPermission`] as `caller_account`.
    ///
    /// banquette authorizes the request: a caller that is not an administrator,
    /// or a demotion of the last administrator, comes back as an `Error` frame
    /// and is surfaced as [`MaitreDError::Banquette`].
    ///
    /// # Errors
    ///
    /// See [`RoomBridge::query_account_permission`]; a refused permission change
    /// is also an error.
    pub async fn set_member_permission(
        &self,
        caller_account: u64,
        target_account: u64,
        permission: RoomPermissionLevel,
    ) -> Result<()> {
        self.send_permission_mutation(
            caller_account,
            ClientFrame::SetMemberPermission {
                account_id: target_account,
                permission,
            },
        )
        .await
    }

    /// Applies [`ClientFrame::SetDefaultPermission`] as `caller_account`.
    ///
    /// # Errors
    ///
    /// See [`RoomBridge::set_member_permission`].
    pub async fn set_default_permission(
        &self,
        caller_account: u64,
        permission: RoomPermissionLevel,
    ) -> Result<()> {
        self.send_permission_mutation(
            caller_account,
            ClientFrame::SetDefaultPermission { permission },
        )
        .await
    }

    /// Sends a permission mutation and waits for banquette's acknowledgement.
    async fn send_permission_mutation(
        &self,
        caller_account: u64,
        frame: ClientFrame,
    ) -> Result<()> {
        let frame = self
            .send_permission_frame(caller_account, frame, |frame| {
                matches!(
                    frame,
                    ServerFrame::PermissionsUpdated { .. } | ServerFrame::Error { .. }
                )
            })
            .await?;

        match frame {
            ServerFrame::PermissionsUpdated { .. } => Ok(()),
            ServerFrame::Error { code, message } => Err(MaitreDError::RoomPermissionRefused(
                format!("banquette refused the permission request ({code}): {message}"),
            )),
            other => Err(MaitreDError::Banquette(format!(
                "unexpected answer to a permission change: {other:?}"
            ))),
        }
    }

    /// Sends one client frame through a transient client and returns the first
    /// frame banquette addresses to it that `accept` matches.
    ///
    /// Room / scene broadcasts reach the transient client as well, so frames
    /// that are not the answer are skipped until the deadline.
    async fn send_permission_frame(
        &self,
        account_id: u64,
        frame: ClientFrame,
        mut accept: impl FnMut(&ServerFrame) -> bool,
    ) -> Result<ServerFrame> {
        let client_id = self.proxy_client_counter.fetch_sub(1, Ordering::Relaxed);
        let mut rx = self.register_client(client_id, account_id, 0).await;

        if let Err(e) = self
            .to_banquette_tx
            .send(MaitreDToBanquette::ClientMessage { client_id, frame })
        {
            self.unregister_client(client_id).await;
            return Err(MaitreDError::Banquette(format!(
                "Failed to send a permission request to banquette: {e}"
            )));
        }

        let deadline = tokio::time::Instant::now() + PERMISSION_REQUEST_TIMEOUT;
        let mut answer = None;
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(frame)) => {
                    if accept(&frame) {
                        answer = Some(frame);
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }

        self.unregister_client(client_id).await;

        match answer {
            Some(frame) => Ok(frame),
            None => Err(MaitreDError::Banquette(
                "banquette did not answer the permission request".to_string(),
            )),
        }
    }

    /// Registers a client connection to this room, returning a receiver for incoming server frames.
    pub async fn register_client(
        &self,
        client_id: u64,
        account_id: u64,
        session_id: u64,
    ) -> mpsc::Receiver<ServerFrame> {
        let (tx, rx) = mpsc::channel(128);
        {
            let mut cl = self.clients.write().await;
            cl.insert(client_id, tx);
        }
        {
            let mut scenes = self.client_scenes.write().await;
            scenes.insert(client_id, "/".to_string());
        }

        let _ = self
            .to_banquette_tx
            .send(MaitreDToBanquette::ClientConnected {
                client_id,
                account_id,
                session_id,
            });

        rx
    }

    /// Unregisters a client from this room.
    pub async fn unregister_client(&self, client_id: u64) {
        {
            let mut cl = self.clients.write().await;
            cl.remove(&client_id);
        }
        {
            let mut scenes = self.client_scenes.write().await;
            scenes.remove(&client_id);
        }

        let _ = self
            .to_banquette_tx
            .send(MaitreDToBanquette::ClientDisconnected { client_id });
    }

    /// Sends a ServerFrame to a specific connected client.
    pub async fn send_to_client(&self, client_id: u64, frame: ServerFrame) {
        let cl = self.clients.read().await;
        if let Some(tx) = cl.get(&client_id) {
            let _ = tx.send(frame).await;
        }
    }

    /// Forwards a client frame to the room's `banquette` process.
    ///
    /// Every `ClientFrame` is forwarded unchanged: authorization (including the
    /// viewer/full-access split) is enforced by banquette's room permission
    /// table, never by `maitre-d` (Issue #200).
    pub fn send_client_frame(&self, client_id: u64, frame: ClientFrame) {
        // Track scene movements locally so scene broadcasts are demultiplexed.
        match &frame {
            ClientFrame::EnterScene { scene_id } => {
                let scenes = Arc::clone(&self.client_scenes);
                let sid = scene_id.clone();
                tokio::spawn(async move {
                    scenes.write().await.insert(client_id, sid);
                });
            }
            ClientFrame::LeaveScene { .. } => {
                let scenes = Arc::clone(&self.client_scenes);
                tokio::spawn(async move {
                    scenes.write().await.remove(&client_id);
                });
            }
            _ => {}
        }

        let _ = self
            .to_banquette_tx
            .send(MaitreDToBanquette::ClientMessage { client_id, frame });
    }

    /// Requests the room export ZIP from the room's `banquette` process.
    ///
    /// `include_state` selects `type=full` (state included) or `type=logs`
    /// (state emptied). banquette builds the archive itself, which keeps the
    /// scene authorization on the side that owns the permission table
    /// (Issue #193).
    ///
    /// # Errors
    ///
    /// Returns an error when the request cannot be delivered, banquette reports
    /// an export failure, or no response arrives within 30 seconds.
    pub async fn export_room(
        &self,
        caller_account: Option<u64>,
        include_state: bool,
    ) -> Result<Vec<u8>> {
        let req_id = self.export_counter.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending_exports.write().await;
            pending.insert(req_id, tx);
        }

        if let Err(e) = self.to_banquette_tx.send(MaitreDToBanquette::ExportRoom {
            request_id: req_id,
            caller_account,
            include_state,
        }) {
            let mut pending = self.pending_exports.write().await;
            pending.remove(&req_id);
            return Err(MaitreDError::Banquette(format!(
                "Failed to send ExportRoom to banquette: {e}"
            )));
        }

        match tokio::time::timeout(Duration::from_secs(30), rx).await {
            Ok(Ok(Ok(zip_bytes))) => Ok(zip_bytes),
            Ok(Ok(Err(err_msg))) => Err(MaitreDError::Banquette(err_msg)),
            Ok(Err(_)) => Err(MaitreDError::Banquette(
                "Export response channel dropped".to_string(),
            )),
            Err(_) => {
                let mut pending = self.pending_exports.write().await;
                pending.remove(&req_id);
                Err(MaitreDError::Banquette(
                    "Export request timed out".to_string(),
                ))
            }
        }
    }
}

/// Global registry managing active [`RoomBridge`] instances.
#[derive(Clone)]
pub struct RoomBridgeManager {
    rooms: Arc<RwLock<HashMap<u64, Arc<RoomBridge>>>>,
    spawner: Arc<dyn BanquetteSpawner>,
}

impl RoomBridgeManager {
    /// Creates a new [`RoomBridgeManager`].
    ///
    /// The manager holds no room state: the head pointer is cellar's
    /// `room/<room_id>/head` alias, read by banquette itself (Issue #192).
    pub fn new(spawner: Arc<dyn BanquetteSpawner>) -> Self {
        Self {
            rooms: Arc::new(RwLock::new(HashMap::new())),
            spawner,
        }
    }

    /// Obtains an existing [`RoomBridge`] or spawns a banquette and connects to it.
    ///
    /// `admin_account` is the room's `rooms.creator_account`. It is the only
    /// source of the initial administrator: neither the connecting account nor a
    /// database role decides it (Issue #200). It is used only when banquette
    /// starts a brand-new room; a room with a head is restored from cellar.
    ///
    /// # Errors
    ///
    /// Returns an error when banquette cannot be spawned or connected. A head
    /// that exists but cannot be restored surfaces here instead of yielding an
    /// empty room, because banquette fails its own startup in that case.
    pub async fn get_or_create_room(
        &self,
        room_id: u64,
        admin_account: u64,
    ) -> Result<Arc<RoomBridge>> {
        // Held across the awaited spawn so two concurrent callers cannot start
        // two banquette processes for the same room.
        let mut rooms = self.rooms.write().await;
        if let Some(bridge) = rooms.get(&room_id) {
            return Ok(Arc::clone(bridge));
        }

        let rooms_ref = Arc::clone(&self.rooms);
        let on_term = move |rid: u64| {
            let rooms_inner = Arc::clone(&rooms_ref);
            tokio::spawn(async move {
                rooms_inner.write().await.remove(&rid);
            });
        };

        let bridge = Arc::new(
            RoomBridge::new(room_id, admin_account, Arc::clone(&self.spawner), on_term).await?,
        );

        rooms.insert(room_id, Arc::clone(&bridge));
        Ok(bridge)
    }

    /// Explicitly removes a room from management.
    pub async fn remove_room(&self, room_id: u64) {
        let mut rooms = self.rooms.write().await;
        rooms.remove(&room_id);
    }

    /// Gracefully shuts down the active room for `room_id` by sending
    /// [`MaitreDToBanquette::ShutdownRoom`] over IPC and waiting for the
    /// spawner's instance to exit (Issue #291, #292).
    ///
    /// Returns `true` when an active [`RoomBridge`] was present or the spawner stopped a tracked instance.
    pub async fn shutdown_room(&self, room_id: u64) -> bool {
        let bridge = {
            let mut rooms = self.rooms.write().await;
            rooms.remove(&room_id)
        };
        let had_bridge = bridge.is_some();
        if let Some(bridge) = bridge
            && let Err(e) = bridge.shutdown().await
        {
            tracing::warn!("Graceful ShutdownRoom for room {room_id:016x} failed: {e}");
        }
        let stopped = self.spawner.shutdown_room(room_id).await;
        had_bridge || stopped
    }

    /// Gracefully shuts down all active rooms managed by this gateway (Issue #291, #292).
    ///
    /// Sends [`MaitreDToBanquette::ShutdownRoom`] to every active [`RoomBridge`]
    /// so each `banquette` persists its final room state to `cellar` before
    /// exiting, then stops and reaps all tracked spawner instances.
    pub async fn shutdown_all(&self) {
        let bridges = {
            let mut rooms = self.rooms.write().await;
            std::mem::take(&mut *rooms)
        };
        for (room_id, bridge) in bridges {
            if let Err(e) = bridge.shutdown().await {
                tracing::warn!("Graceful ShutdownRoom for room {room_id:016x} failed: {e}");
            }
        }
        self.spawner.shutdown_all().await;    }
}
