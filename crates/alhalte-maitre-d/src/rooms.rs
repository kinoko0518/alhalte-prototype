//! `banquette` room actor lifecycle manager (on-demand spawn, capacity eviction, scale-to-zero).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use alhalte_banquette::BanquetteHandle;
use alhalte_core::config::RestaurantConfig;
use alhalte_core::{RoomId, UserId};
use tokio::sync::{RwLock, watch};

use crate::db::MaitreDDb;
use crate::error::MaitreDError;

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

/// Returns the per-room SQLite database path `<data_dir>/banquette/{room_id}.db`.
#[must_use]
pub(crate) fn room_db_path(banquette_dir: &Path, room_id: RoomId) -> PathBuf {
    banquette_dir.join(format!("{}.db", room_id.to_base64url()))
}

/// Removes a per-room SQLite database file and its WAL/SHM sidecars if present.
pub(crate) fn cleanup_room_db_files(db_path: &Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("db-shm"));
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

    /// Returns a [`watch::Receiver`] notified when [`Self::shutdown_all`] is called.
    pub(crate) fn subscribe_stop(&self) -> watch::Receiver<bool> {
        self.stop_tx.subscribe()
    }

    /// Computes `<data_dir>/banquette/{room_id}.db` for `room_id`.
    #[must_use]
    pub(crate) fn db_path(&self, room_id: RoomId) -> PathBuf {
        room_db_path(&self.banquette_dir, room_id)
    }

    /// Returns the number of currently active in-memory `banquette` actors.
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

    /// Returns an active [`BanquetteHandle`] for `room_id`, or spawns one on demand if `room_id`
    /// exists in `maitre-d.db`.
    pub(crate) async fn get_or_spawn(
        &self,
        db: &MaitreDDb,
        room_id: RoomId,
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

        let owner = db
            .find_room_owner(room_id)?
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
