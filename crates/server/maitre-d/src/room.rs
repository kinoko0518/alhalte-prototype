//! Room registry (`room` SQLite persistence) and `banquette` room actor lifecycle manager
//! (on-demand spawn, capacity eviction, scale-to-zero) for `maitre-d`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use banquette::{BanquetteHandle, remove_sqlite_files};
use carte::config::RestaurantConfig;
use carte::{RoomId, UserId};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::{RwLock, watch};

use crate::error::MaitreDError;
use crate::types::RoomSummary;
use crate::{MaitreD, require_public_policy};

/// Maximum room metadata size in bytes (`room.room_meta`).
pub const MAX_ROOM_META_BYTES: usize = 1024;

/// Default interval between background idle-room reaper sweeps.
pub(crate) const DEFAULT_REAPER_INTERVAL: Duration = Duration::from_secs(30);

/// Scans `<data_dir>/banquette/*.db` and returns all per-room SQLite database paths.
///
/// Intended for offline maintenance tools such as `alht gbgc`. Returns an empty list if the
/// `<data_dir>/banquette` directory does not exist yet.
pub fn scan_room_db_paths(data_dir: &Path) -> Result<Vec<PathBuf>, MaitreDError> {
    let dir = data_dir.join("banquette");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "db") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

#[must_use]
fn room_db_path(banquette_dir: &Path, room_id: RoomId) -> PathBuf {
    banquette_dir.join(format!("{}.db", room_id.to_base64url()))
}

fn check_room_capacity_on(conn: &Connection, capacity: usize) -> Result<(), MaitreDError> {
    let count_i64: i64 = conn.query_row("SELECT COUNT(*) FROM room", [], |r| r.get(0))?;
    let count = usize::try_from(count_i64).unwrap_or(usize::MAX);
    if count >= capacity {
        return Err(MaitreDError::InsufficientStorage(format!(
            "room capacity {capacity} reached"
        )));
    }
    Ok(())
}

fn find_room_owner_on(conn: &Connection, room_id: RoomId) -> Result<Option<UserId>, MaitreDError> {
    let owner_bytes: Option<Vec<u8>> = conn
        .query_row(
            "SELECT owner FROM room WHERE room_id = ?1",
            [room_id.as_bytes().as_slice()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(owner_bytes.map(|b| UserId::from_slice(&b)).transpose()?)
}

fn insert_room_checked_on(
    conn: &mut Connection,
    room_id: RoomId,
    room_meta: &str,
    owner: UserId,
    capacity: usize,
) -> Result<(), MaitreDError> {
    let tx = conn.transaction()?;
    check_room_capacity_on(&tx, capacity)?;
    tx.execute(
        "INSERT INTO room (room_id, room_meta, owner) VALUES (?1, ?2, ?3)",
        params![
            room_id.as_bytes().as_slice(),
            room_meta,
            owner.as_bytes().as_slice(),
        ],
    )?;
    tx.commit()?;
    Ok(())
}

fn delete_room_on(conn: &Connection, room_id: RoomId) -> Result<(), MaitreDError> {
    conn.execute(
        "DELETE FROM room WHERE room_id = ?1",
        [room_id.as_bytes().as_slice()],
    )?;
    Ok(())
}

/// Manages active [`BanquetteHandle`] instances with `banquette-limit` and `banquette-idle-timeout`.
#[derive(Debug)]
pub(crate) struct RoomManager {
    banquette_dir: PathBuf,
    config: RestaurantConfig,
    rooms: RwLock<HashMap<RoomId, BanquetteHandle>>,
    stop_tx: watch::Sender<bool>,
}

impl RoomManager {
    /// Creates a new [`RoomManager`] and ensures `<data_dir>/banquette` exists.
    pub(crate) fn new(config: RestaurantConfig) -> Result<Self, MaitreDError> {
        let banquette_dir = config.restaurant.data_dir.join("banquette");
        std::fs::create_dir_all(&banquette_dir)?;
        let (stop_tx, _) = watch::channel(false);
        Ok(Self {
            banquette_dir,
            config,
            rooms: RwLock::new(HashMap::new()),
            stop_tx,
        })
    }

    pub(crate) fn subscribe_stop(&self) -> watch::Receiver<bool> {
        self.stop_tx.subscribe()
    }

    #[must_use]
    pub(crate) fn db_path(&self, room_id: RoomId) -> PathBuf {
        room_db_path(&self.banquette_dir, room_id)
    }

    pub(crate) async fn active_count(&self) -> usize {
        self.rooms.read().await.len()
    }

    /// Eagerly initializes `<data_dir>/banquette/{room_id}.db` with manifest 0 (creator = `owner`)
    /// and registers the handle in memory if capacity allows (otherwise shuts it down cleanly so
    /// it scales to zero immediately while keeping manifest 0 persisted).
    pub(crate) async fn init_room(
        &self,
        room_id: RoomId,
        owner: UserId,
    ) -> Result<(), MaitreDError> {
        let db_path = room_db_path(&self.banquette_dir, room_id);
        let handle =
            BanquetteHandle::spawn(room_id, db_path, self.config.banquette.clone(), Some(owner))?;

        let limit = self.config.maitre_d.banquette_limit;
        let idle_timeout = Duration::from_secs(self.config.maitre_d.banquette_idle_timeout);

        let mut guard = self.rooms.write().await;
        if guard.len() >= limit {
            Self::evict_idle_locked(&mut guard, idle_timeout).await;
        }
        if guard.len() < limit {
            guard.insert(room_id, handle);
            drop(guard);
        } else {
            drop(guard);
            if let Err(err) = handle.shutdown().await {
                tracing::warn!(%room_id, error = %err, "failed to shut down newly initialized room actor");
            }
        }
        Ok(())
    }

    /// Returns an active [`BanquetteHandle`] for `room_id`, or spawns one on demand using
    /// `lookup_owner` to verify that `room_id` exists in `maitre-d.db`.
    pub(crate) async fn get_or_spawn(
        &self,
        room_id: RoomId,
        lookup_owner: impl FnOnce() -> Result<Option<UserId>, MaitreDError>,
    ) -> Result<BanquetteHandle, MaitreDError> {
        {
            let guard = self.rooms.read().await;
            if let Some(handle) = guard.get(&room_id) {
                return Ok(handle.clone());
            }
        }

        let mut guard = self.rooms.write().await;
        if let Some(handle) = guard.get(&room_id) {
            return Ok(handle.clone());
        }

        let owner = lookup_owner()?
            .ok_or_else(|| MaitreDError::NotFound(format!("room {room_id} not found")))?;

        let limit = self.config.maitre_d.banquette_limit;
        let idle_timeout = Duration::from_secs(self.config.maitre_d.banquette_idle_timeout);
        if guard.len() >= limit {
            Self::evict_idle_locked(&mut guard, idle_timeout).await;
        }
        if guard.len() >= limit {
            return Err(MaitreDError::ServiceUnavailable(format!(
                "active banquette room limit ({limit}) reached"
            )));
        }

        let db_path = room_db_path(&self.banquette_dir, room_id);
        let handle =
            BanquetteHandle::spawn(room_id, db_path, self.config.banquette.clone(), Some(owner))?;
        guard.insert(room_id, handle.clone());
        Ok(handle)
    }

    /// Shuts down and removes all active room actors whose `last_activity().elapsed()` meets or
    /// exceeds `banquette_idle_timeout`. Returns the number of evicted rooms.
    pub(crate) async fn reap_idle_rooms(&self) -> usize {
        let idle_timeout = Duration::from_secs(self.config.maitre_d.banquette_idle_timeout);
        let evicted = {
            let mut guard = self.rooms.write().await;
            Self::collect_idle_locked(&mut guard, idle_timeout)
        };
        let count = evicted.len();
        for (room_id, handle) in evicted {
            if let Err(err) = handle.shutdown().await {
                tracing::warn!(%room_id, error = %err, "failed to shut down idle room actor");
            }
        }
        count
    }

    /// Removes `room_id` from active in-memory rooms and shuts down its actor if running.
    pub(crate) async fn evict_room(&self, room_id: RoomId) {
        let handle = {
            let mut guard = self.rooms.write().await;
            guard.remove(&room_id)
        };
        if let Some(handle) = handle
            && let Err(err) = handle.shutdown().await
        {
            tracing::warn!(%room_id, error = %err, "failed to shut down deleted room actor");
        }
    }

    /// Gracefully shuts down all active room actors and stops the background reaper.
    pub(crate) async fn shutdown_all(&self) {
        let _ = self.stop_tx.send(true);
        let handles: Vec<(RoomId, BanquetteHandle)> = {
            let mut guard = self.rooms.write().await;
            guard.drain().collect()
        };
        for (room_id, handle) in handles {
            if let Err(err) = handle.shutdown().await {
                tracing::warn!(%room_id, error = %err, "failed to shut down room actor");
            }
        }
    }

    fn collect_idle_locked(
        guard: &mut HashMap<RoomId, BanquetteHandle>,
        idle_timeout: Duration,
    ) -> Vec<(RoomId, BanquetteHandle)> {
        let idle_ids: Vec<RoomId> = guard
            .iter()
            .filter_map(|(&id, handle)| {
                if handle.last_activity().elapsed() >= idle_timeout {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();

        let mut evicted = Vec::with_capacity(idle_ids.len());
        for id in idle_ids {
            if let Some(handle) = guard.remove(&id) {
                evicted.push((id, handle));
            }
        }
        evicted
    }

    async fn evict_idle_locked(
        guard: &mut HashMap<RoomId, BanquetteHandle>,
        idle_timeout: Duration,
    ) {
        let evicted = Self::collect_idle_locked(guard, idle_timeout);
        for (room_id, handle) in evicted {
            if let Err(err) = handle.shutdown().await {
                tracing::warn!(%room_id, error = %err, "failed to evict idle room actor");
            }
        }
    }
}

impl MaitreD {
    /// Gracefully shuts down all active `banquette` room actors and stops the background reaper.
    pub async fn shutdown_all(&self) {
        self.inner.rooms.shutdown_all().await;
    }

    /// Manually triggers one idle-room eviction sweep, returning the number of rooms shut down.
    pub async fn reap_idle_rooms(&self) -> usize {
        self.inner.rooms.reap_idle_rooms().await
    }

    /// Returns the number of currently running in-memory `banquette` room actors.
    pub async fn active_room_count(&self) -> usize {
        self.inner.rooms.active_count().await
    }

    /// Returns all `<data-dir>/banquette/*.db` file paths for garbage collection (`alht gbgc`).
    pub fn list_room_db_paths(&self) -> Result<Vec<PathBuf>, MaitreDError> {
        scan_room_db_paths(&self.inner.config.restaurant.data_dir)
    }

    /// Creates a new room owned by `owner` and initializes manifest 0.
    pub async fn create_room(
        &self,
        owner: UserId,
        room_meta: &str,
    ) -> Result<RoomId, MaitreDError> {
        require_public_policy(
            self.config().maitre_d.room_policy,
            "room creation is disabled (room-policy = private)",
        )?;
        if room_meta.len() > MAX_ROOM_META_BYTES {
            return Err(MaitreDError::BadRequest(format!(
                "room_meta size {} exceeds {MAX_ROOM_META_BYTES} bytes",
                room_meta.len()
            )));
        }
        let room_id = RoomId::random()?;
        {
            let mut conn = self.lock_db()?;
            insert_room_checked_on(
                &mut conn,
                room_id,
                room_meta,
                owner,
                self.config().maitre_d.banquette_capacity,
            )?;
        }
        if let Err(err) = self.inner.rooms.init_room(room_id, owner).await {
            if let Ok(conn) = self.lock_db() {
                let _ = delete_room_on(&conn, room_id);
            }
            return Err(err);
        }
        Ok(room_id)
    }

    /// Imports a room ZIP archive as a new room owned by `owner`.
    pub fn import_room(
        &self,
        owner: UserId,
        room_meta: &str,
        zip_bytes: &[u8],
    ) -> Result<RoomId, MaitreDError> {
        require_public_policy(
            self.config().maitre_d.room_policy,
            "room creation is disabled (room-policy = private)",
        )?;
        let limit_bytes = self.config().maitre_d.import_zip_limit_bytes();
        if zip_bytes.len() > limit_bytes {
            return Err(MaitreDError::PayloadTooLarge(format!(
                "import ZIP size {} exceeds import-zip-limit {limit_bytes}",
                zip_bytes.len()
            )));
        }
        let capacity = self.config().maitre_d.banquette_capacity;
        {
            let conn = self.lock_db()?;
            check_room_capacity_on(&conn, capacity)?;
        }

        let room_id = RoomId::random()?;
        let db_path = self.inner.rooms.db_path(room_id);
        banquette::import_room_zip(&db_path, &self.config().banquette, owner, zip_bytes)
            .map_err(|e| MaitreDError::from_banquette(e, false))?;

        let insert_res = {
            let mut conn = self.lock_db()?;
            insert_room_checked_on(&mut conn, room_id, room_meta, owner, capacity)
        };
        if let Err(err) = insert_res {
            remove_sqlite_files(&db_path);
            return Err(err);
        }
        Ok(room_id)
    }

    /// Lists rooms owned by `owner`.
    pub fn list_rooms_by_owner(&self, owner: UserId) -> Result<Vec<RoomSummary>, MaitreDError> {
        let conn = self.lock_db()?;
        let mut stmt = conn.prepare_cached(
            "SELECT room_id, room_meta FROM room WHERE owner = ?1 ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([owner.as_bytes().as_slice()], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (room_bytes, room_meta) = row?;
            out.push(RoomSummary {
                room_id: RoomId::from_slice(&room_bytes)?,
                room_meta,
            });
        }
        Ok(out)
    }

    /// Updates `room_meta` for `room_id`, requiring `actor` to be the room owner.
    pub fn update_room_meta(
        &self,
        actor: UserId,
        room_id: RoomId,
        room_meta: &str,
    ) -> Result<(), MaitreDError> {
        self.verify_room_owner(
            actor,
            room_id,
            "only the room owner can update room metadata",
        )?;
        if room_meta.len() > MAX_ROOM_META_BYTES {
            return Err(MaitreDError::BadRequest(format!(
                "room_meta exceeds {MAX_ROOM_META_BYTES} bytes"
            )));
        }
        let conn = self.lock_db()?;
        conn.execute(
            "UPDATE room SET room_meta = ?1 WHERE room_id = ?2",
            params![room_meta, room_id.as_bytes().as_slice()],
        )?;
        Ok(())
    }

    /// Deletes `room_id`, evicts its actor, and removes its SQLite files (owner-only).
    pub async fn delete_room(&self, actor: UserId, room_id: RoomId) -> Result<(), MaitreDError> {
        self.verify_room_owner(actor, room_id, "only the room owner can delete this room")?;
        {
            let conn = self.lock_db()?;
            delete_room_on(&conn, room_id)?;
        }
        self.inner.rooms.evict_room(room_id).await;
        remove_sqlite_files(&self.inner.rooms.db_path(room_id));
        Ok(())
    }

    /// Resolves an active [`BanquetteHandle`] for `room_id`, spawning it on demand.
    pub async fn get_or_spawn_room(
        &self,
        room_id: RoomId,
    ) -> Result<BanquetteHandle, MaitreDError> {
        self.inner
            .rooms
            .get_or_spawn(room_id, || {
                let conn = self.lock_db()?;
                find_room_owner_on(&conn, room_id)
            })
            .await
    }

    fn verify_room_owner(
        &self,
        actor: UserId,
        room_id: RoomId,
        forbidden_msg: &str,
    ) -> Result<(), MaitreDError> {
        let owner = {
            let conn = self.lock_db()?;
            find_room_owner_on(&conn, room_id)?
        }
        .ok_or_else(|| MaitreDError::NotFound(format!("room {room_id} not found")))?;
        if owner != actor {
            return Err(MaitreDError::Forbidden(forbidden_msg.to_string()));
        }
        Ok(())
    }
}
