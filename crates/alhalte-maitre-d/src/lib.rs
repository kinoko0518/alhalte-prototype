//! Account, session, Argon2id+pepper auth, `banquette` lifecycle manager, and HTTP router
//! (`maitre-d`) for Alhalte v2.
//!
//! `alhalte-maitre-d` owns:
//! - `<data-dir>/maitre-d/maitre-d.db` (`accounts`, `session`, `room`),
//! - Argon2id password hashing keyed with `ALHALTE_PEPPER`,
//! - HttpOnly/SameSite=Lax session cookies and `Authorization: Bearer` tokens,
//! - CSRF enforcement on `POST`/`PUT`/`DELETE` requests,
//! - On-demand `BanquetteHandle` spawning, `banquette-limit`/`banquette-capacity` enforcement,
//!   and scale-to-zero idle room eviction,
//! - The unified Axum HTTP router covering `/maitre-d/*`, `/cellar/*`, and `/banquette/{room}/*`.

#![forbid(unsafe_code)]

mod auth;
mod db;
mod error;
mod rooms;
mod router;
pub mod types;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use alhalte_cellar::Cellar;
use alhalte_core::config::RestaurantConfig;
use axum::Router;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

pub use auth::{SESSION_COOKIE_NAME, pepper_from_env, validate_username};
pub use error::MaitreDError;
pub use rooms::scan_room_db_paths;

use db::MaitreDDb;
use rooms::{DEFAULT_REAPER_INTERVAL, RoomManager};

#[derive(Debug)]
struct MaitreDInner {
    config: RestaurantConfig,
    pepper: Vec<u8>,
    db: MaitreDDb,
    cellar: Cellar,
    rooms: RoomManager,
}

/// Thread-safe, cheaply cloneable coordinator for `maitre-d`, `cellar`, and `banquette` rooms.
#[derive(Clone, Debug)]
pub struct MaitreD {
    inner: Arc<MaitreDInner>,
}

impl MaitreD {
    /// Opens `maitre-d` (`<data-dir>/maitre-d/maitre-d.db`), initializes `cellar`
    /// (`<data-dir>/cellar`), prepares `<data-dir>/banquette`, and starts the background
    /// idle-room reaper if called within an active Tokio runtime.
    ///
    /// Rejects an empty `pepper` (fail-closed per `ARCHITECTURE.md`).
    pub fn open(config: RestaurantConfig, pepper: Vec<u8>) -> Result<Self, MaitreDError> {
        Self::open_with_reaper_interval(config, pepper, DEFAULT_REAPER_INTERVAL)
    }

    /// Opens `maitre-d` with a custom background idle-room reaper interval.
    ///
    /// Rejects an empty `pepper`.
    pub fn open_with_reaper_interval(
        config: RestaurantConfig,
        pepper: Vec<u8>,
        reaper_interval: Duration,
    ) -> Result<Self, MaitreDError> {
        if pepper.is_empty() {
            return Err(MaitreDError::MissingPepper);
        }

        let db = MaitreDDb::open(&config.restaurant.data_dir)?;
        let cellar = Cellar::open(&config.restaurant.data_dir, config.cellar.clone())?;
        let rooms = RoomManager::new(config.clone())?;

        let maitre_d = Self {
            inner: Arc::new(MaitreDInner {
                config,
                pepper,
                db,
                cellar,
                rooms,
            }),
        };

        if let Ok(rt) = Handle::try_current() {
            drop(maitre_d.spawn_reaper_on(&rt, reaper_interval));
        }

        Ok(maitre_d)
    }

    /// Spawns the background idle-room reaper task on the current Tokio runtime and returns its
    /// [`JoinHandle`]. The task exits automatically when [`Self::shutdown_all`] is called or when
    /// all [`MaitreD`] clones are dropped.
    pub fn start_reaper(&self, interval: Duration) -> Result<JoinHandle<()>, MaitreDError> {
        let rt = Handle::try_current()
            .map_err(|_| MaitreDError::Internal("no active tokio runtime for reaper".into()))?;
        Ok(self.spawn_reaper_on(&rt, interval))
    }

    fn spawn_reaper_on(&self, rt: &Handle, interval: Duration) -> JoinHandle<()> {
        let weak = Arc::downgrade(&self.inner);
        let mut stop_rx = self.inner.rooms.subscribe_stop();
        let period = interval.max(Duration::from_millis(10));

        rt.spawn(async move {
            let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        let Some(inner) = weak.upgrade() else {
                            break;
                        };
                        let _ = inner.rooms.reap_idle_rooms().await;
                    }
                    changed = stop_rx.changed() => {
                        if changed.is_err() || *stop_rx.borrow() {
                            break;
                        }
                    }
                }
            }
        })
    }

    /// Builds the complete Axum [`Router`] for `/maitre-d/*`, `/cellar/*`, and `/banquette/{room}/*`.
    pub fn router(&self) -> Router {
        router::build_router(self.clone())
    }

    /// Gracefully shuts down all active `banquette` room actors (flushing dirty state buffers)
    /// and stops the background reaper task.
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

    /// Returns the [`RestaurantConfig`] this `MaitreD` instance was opened with.
    #[must_use]
    pub fn config(&self) -> &RestaurantConfig {
        &self.inner.config
    }

    /// Returns a reference to the underlying [`Cellar`] store.
    #[must_use]
    pub fn cellar(&self) -> &Cellar {
        &self.inner.cellar
    }

    pub(crate) fn db(&self) -> &MaitreDDb {
        &self.inner.db
    }

    pub(crate) fn rooms(&self) -> &RoomManager {
        &self.inner.rooms
    }

    pub(crate) fn pepper(&self) -> &[u8] {
        &self.inner.pepper
    }
}
