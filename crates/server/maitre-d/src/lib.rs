//! Account, session, Argon2id+pepper auth, and `banquette` lifecycle manager (`maitre-d`)
//! for Alhalte v2.
//!
//! `maitre-d` is HTTP-agnostic: HTTP routing lives in `bistrot`.
//! Modules are split vertically by domain (`account`, `session`, `room`) so each domain
//! encapsulates both its business rules and its SQLite queries.

#![forbid(unsafe_code)]

mod account;
mod error;
mod room;
mod session;
pub mod types;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use carte::config::{AccessPolicy, RestaurantConfig};
use cellar::Cellar;
use rusqlite::Connection;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

pub use account::{MAX_USERS_BATCH, pepper_from_env, validate_username};
pub use error::MaitreDError;
pub use room::{MAX_ROOM_META_BYTES, scan_room_db_paths};
pub use session::{ActiveSession, SESSION_COOKIE_NAME};

use room::{DEFAULT_REAPER_INTERVAL, RoomManager};

#[derive(Debug)]
pub(crate) struct MaitreDInner {
    pub(crate) config: RestaurantConfig,
    pub(crate) pepper: Vec<u8>,
    conn: Mutex<Connection>,
    pub(crate) cellar: Cellar,
    pub(crate) rooms: RoomManager,
}

/// Thread-safe, cheaply cloneable coordinator for `maitre-d`, `cellar`, and `banquette` rooms.
#[derive(Clone, Debug)]
pub struct MaitreD {
    pub(crate) inner: Arc<MaitreDInner>,
}

impl MaitreD {
    /// Opens `maitre-d` (`<data-dir>/maitre-d/maitre-d.db`), initializes `cellar`
    /// (`<data-dir>/cellar`), prepares `<data-dir>/banquette`, and starts the background
    /// idle-room reaper if called within an active Tokio runtime.
    pub fn open(config: RestaurantConfig, pepper: Vec<u8>) -> Result<Self, MaitreDError> {
        Self::open_with_reaper_interval(config, pepper, DEFAULT_REAPER_INTERVAL)
    }

    /// Opens `maitre-d` with a custom background idle-room reaper interval.
    pub fn open_with_reaper_interval(
        config: RestaurantConfig,
        pepper: Vec<u8>,
        reaper_interval: Duration,
    ) -> Result<Self, MaitreDError> {
        if pepper.is_empty() {
            return Err(MaitreDError::MissingPepper);
        }

        let conn = open_maitre_d_db(&config.restaurant.data_dir)?;
        let cellar = Cellar::open(&config.restaurant.data_dir, config.cellar.clone())?;
        let rooms = RoomManager::new(config.clone())?;

        let maitre_d = Self {
            inner: Arc::new(MaitreDInner {
                config,
                pepper,
                conn: Mutex::new(conn),
                cellar,
                rooms,
            }),
        };

        if let Ok(rt) = Handle::try_current() {
            drop(maitre_d.spawn_reaper_on(&rt, reaper_interval));
        }

        Ok(maitre_d)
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

    pub(crate) fn lock_db(&self) -> Result<MutexGuard<'_, Connection>, MaitreDError> {
        self.inner
            .conn
            .lock()
            .map_err(|_| MaitreDError::Internal("maitre-d database mutex poisoned".into()))
    }
}

pub(crate) fn require_public_policy(
    policy: AccessPolicy,
    message: &str,
) -> Result<(), MaitreDError> {
    if policy == AccessPolicy::Private {
        return Err(MaitreDError::Forbidden(message.to_string()));
    }
    Ok(())
}

/// Opens or initializes `<data_dir>/maitre-d/maitre-d.db` with WAL and `synchronous = FULL`.
fn open_maitre_d_db(data_dir: &Path) -> Result<Connection, MaitreDError> {
    let dir = data_dir.join("maitre-d");
    std::fs::create_dir_all(&dir)?;
    let db_path = dir.join("maitre-d.db");

    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = FULL;
        CREATE TABLE IF NOT EXISTS accounts (
            user_id BLOB PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            pwdhash BLOB NOT NULL,
            dispname TEXT NOT NULL,
            icon BLOB
        );
        CREATE TABLE IF NOT EXISTS session (
            session_id BLOB PRIMARY KEY,
            user_id BLOB NOT NULL,
            expired_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS room (
            room_id BLOB PRIMARY KEY,
            room_meta TEXT NOT NULL,
            owner BLOB NOT NULL
        );
        ",
    )?;
    Ok(conn)
}
