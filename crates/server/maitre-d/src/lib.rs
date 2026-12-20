//! Account, session, Argon2id+pepper auth, and `banquette` lifecycle manager (`maitre-d`)
//! for Alhalte v2.
//!
//! `maitre-d` is HTTP-agnostic: HTTP routing lives in `bistrot`.

#![forbid(unsafe_code)]

mod auth;
mod db;
mod error;
mod rooms;
pub mod types;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use banquette::{BanquetteHandle, remove_sqlite_files};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use carte::config::{AccessPolicy, RestaurantConfig};
use carte::{RoomId, SessionId, TinId, UserId};
use cellar::Cellar;
use jiff::Timestamp;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

pub use auth::{SESSION_COOKIE_NAME, pepper_from_env, validate_username};
pub use db::ActiveSession;
pub use error::MaitreDError;
pub use rooms::scan_room_db_paths;

use auth::{hash_password, verify_password};
use db::MaitreDDb;
use rooms::{DEFAULT_REAPER_INTERVAL, RoomManager};
use types::{
    AuthRequest, AuthResponse, CurrentResponse, RegisterRequest, RegisterResponse, RoomSummary,
    UpdateAccountRequest, UserProfile,
};

/// Maximum room metadata size in bytes (`room.room_meta`).
pub const MAX_ROOM_META_BYTES: usize = 1024;
/// Maximum number of user IDs accepted by batch profile resolution.
pub const MAX_USERS_BATCH: usize = 128;
const ICON_META: &str = "filename = \"icon.webp\"\nmimetype = \"image/webp\"\n";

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

    // -----------------------------------------------------------------------
    // Account & session domain services
    // -----------------------------------------------------------------------

    /// Resolves an active non-expired session by `session_id`.
    pub fn resolve_session(
        &self,
        session_id: SessionId,
    ) -> Result<Option<ActiveSession>, MaitreDError> {
        self.inner.db.resolve_session(session_id)
    }

    /// Registers a new user account, enforcing `account-policy`, username format, and icon upload.
    pub fn register_account(&self, req: RegisterRequest) -> Result<RegisterResponse, MaitreDError> {
        require_public_policy(
            self.config().maitre_d.account_policy,
            "account registration is disabled (account-policy = private)",
        )?;
        if !validate_username(&req.username) {
            return Err(MaitreDError::BadRequest(
                "username must match [a-z0-9_]{3,32}".into(),
            ));
        }
        if req.password.is_empty() {
            return Err(MaitreDError::BadRequest(
                "password must not be empty".into(),
            ));
        }
        if req.dispname.trim().is_empty() {
            return Err(MaitreDError::BadRequest(
                "dispname must not be empty".into(),
            ));
        }
        if self.inner.db.username_exists(&req.username)? {
            return Err(MaitreDError::Conflict(format!(
                "username '{}' already exists",
                req.username
            )));
        }

        let icon_bytes = req.icon.as_deref().map(decode_icon_base64).transpose()?;
        let user_id = UserId::random()?;
        let pwdhash = hash_password(&req.password, &self.inner.pepper)?;
        let icon_tin = icon_bytes
            .as_deref()
            .map(|bytes| self.store_account_icon(user_id, bytes))
            .transpose()?;

        if let Err(err) =
            self.inner
                .db
                .insert_account(user_id, &req.username, &pwdhash, &req.dispname, icon_tin)
        {
            if let Some(tin) = icon_tin {
                let _ = self.cellar().abandon(user_id, tin);
            }
            return Err(err);
        }

        Ok(RegisterResponse {
            user_id,
            username: req.username,
            dispname: req.dispname,
            icon: icon_tin,
        })
    }

    /// Authenticates credentials and creates a new session.
    pub fn authenticate(&self, req: AuthRequest) -> Result<AuthResponse, MaitreDError> {
        let account = self
            .inner
            .db
            .find_account_by_username(&req.username)?
            .ok_or(MaitreDError::Unauthorized)?;

        if !verify_password(&req.password, &account.pwdhash, &self.inner.pepper)? {
            return Err(MaitreDError::Unauthorized);
        }

        let session_id = SessionId::random()?;
        let expired_at = Timestamp::now()
            .as_second()
            .saturating_add(self.config().maitre_d.session_ttl_secs);
        self.inner
            .db
            .insert_session(session_id, account.user_id, expired_at)?;

        Ok(AuthResponse {
            session_id,
            user_id: account.user_id,
            username: account.username,
            dispname: account.dispname,
            icon: account.icon,
            expired_at,
        })
    }

    /// Fetches the current authenticated account profile for `session`.
    pub fn current_account(
        &self,
        session: &ActiveSession,
    ) -> Result<CurrentResponse, MaitreDError> {
        let profile = self
            .inner
            .db
            .find_profile_by_id(session.user_id)?
            .ok_or(MaitreDError::Unauthorized)?;
        Ok(CurrentResponse {
            user_id: profile.user_id,
            username: profile.username,
            dispname: profile.dispname,
            icon: profile.icon,
            expired_at: session.expired_at,
        })
    }

    /// Updates `dispname` and/or `icon` for the authenticated user.
    pub fn update_account(
        &self,
        session: &ActiveSession,
        req: UpdateAccountRequest,
    ) -> Result<CurrentResponse, MaitreDError> {
        if let Some(ref dispname) = req.dispname
            && dispname.trim().is_empty()
        {
            return Err(MaitreDError::BadRequest(
                "dispname must not be empty".into(),
            ));
        }

        let icon_update = match req.icon.as_deref() {
            None => None,
            Some(raw) if raw.trim().is_empty() => Some(None),
            Some(raw) => {
                let bytes = decode_icon_base64(raw)?;
                Some(Some(self.store_account_icon(session.user_id, &bytes)?))
            }
        };

        let profile = self.inner.db.update_account_profile(
            session.user_id,
            req.dispname.as_deref(),
            icon_update,
        )?;
        Ok(CurrentResponse {
            user_id: profile.user_id,
            username: profile.username,
            dispname: profile.dispname,
            icon: profile.icon,
            expired_at: session.expired_at,
        })
    }

    /// Deletes a session on logout.
    pub fn logout(&self, session_id: SessionId) -> Result<(), MaitreDError> {
        self.inner.db.delete_session(session_id)
    }

    /// Looks up a public user profile by `username`.
    pub fn get_user_by_username(&self, username: &str) -> Result<UserProfile, MaitreDError> {
        if !validate_username(username) {
            return Err(MaitreDError::BadRequest(
                "username must match [a-z0-9_]{3,32}".into(),
            ));
        }
        let account = self
            .inner
            .db
            .find_account_by_username(username)?
            .ok_or_else(|| MaitreDError::NotFound(format!("user '{username}' not found")))?;
        Ok(UserProfile {
            user_id: account.user_id,
            username: account.username,
            dispname: account.dispname,
            icon: account.icon,
        })
    }

    /// Resolves public user profiles for a batch of `user_ids`.
    pub fn resolve_profiles_batch(
        &self,
        user_ids: &[UserId],
    ) -> Result<Vec<UserProfile>, MaitreDError> {
        if user_ids.len() > MAX_USERS_BATCH {
            return Err(MaitreDError::BadRequest(format!(
                "user_ids count {} exceeds maximum {MAX_USERS_BATCH}",
                user_ids.len()
            )));
        }
        self.inner.db.resolve_profiles_batch(user_ids)
    }

    /// Resolves `UserId -> dispname` mappings for room backup generation.
    pub fn resolve_dispnames(
        &self,
        user_ids: &[UserId],
    ) -> Result<BTreeMap<UserId, String>, MaitreDError> {
        self.inner.db.resolve_dispnames(user_ids)
    }

    // -----------------------------------------------------------------------
    // Room lifecycle domain services
    // -----------------------------------------------------------------------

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
        let room_id = RoomId::random()?;
        self.inner.db.create_room(
            room_id,
            room_meta,
            owner,
            self.config().maitre_d.banquette_capacity,
        )?;
        if let Err(err) = self.inner.rooms.init_room(room_id, owner).await {
            let _ = self.inner.db.delete_room(room_id);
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
        self.inner.db.check_room_capacity(capacity)?;

        let room_id = RoomId::random()?;
        let db_path = self.inner.rooms.db_path(room_id);
        banquette::import_room_zip(&db_path, &self.config().banquette, owner, zip_bytes)
            .map_err(|e| MaitreDError::from_banquette(e, false))?;

        if let Err(err) = self
            .inner
            .db
            .create_room(room_id, room_meta, owner, capacity)
        {
            remove_sqlite_files(&db_path);
            return Err(err);
        }
        Ok(room_id)
    }

    /// Lists rooms owned by `owner`.
    pub fn list_rooms_by_owner(&self, owner: UserId) -> Result<Vec<RoomSummary>, MaitreDError> {
        self.inner.db.list_rooms_by_owner(owner)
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
        self.inner.db.update_room_meta(room_id, room_meta)
    }

    /// Deletes `room_id`, evicts its actor, and removes its SQLite files (owner-only).
    pub async fn delete_room(&self, actor: UserId, room_id: RoomId) -> Result<(), MaitreDError> {
        self.verify_room_owner(actor, room_id, "only the room owner can delete this room")?;
        self.inner.db.delete_room(room_id)?;
        self.inner.rooms.evict_room(room_id).await;
        remove_sqlite_files(&self.inner.rooms.db_path(room_id));
        Ok(())
    }

    /// Resolves an active [`BanquetteHandle`] for `room_id`, spawning it on demand.
    pub async fn get_or_spawn_room(
        &self,
        room_id: RoomId,
    ) -> Result<BanquetteHandle, MaitreDError> {
        self.inner.rooms.get_or_spawn(&self.inner.db, room_id).await
    }

    fn verify_room_owner(
        &self,
        actor: UserId,
        room_id: RoomId,
        forbidden_msg: &str,
    ) -> Result<(), MaitreDError> {
        let owner = self
            .inner
            .db
            .find_room_owner(room_id)?
            .ok_or_else(|| MaitreDError::NotFound(format!("room {room_id} not found")))?;
        if owner != actor {
            return Err(MaitreDError::Forbidden(forbidden_msg.to_string()));
        }
        Ok(())
    }

    fn store_account_icon(&self, user_id: UserId, bytes: &[u8]) -> Result<TinId, MaitreDError> {
        let limit = self.cellar().config().bindable_bytes_limit();
        let stored = self
            .cellar()
            .store_with_meta(user_id, bytes, ICON_META)
            .map_err(|e| MaitreDError::from_cellar_store(e, bytes.len(), limit))?;
        Ok(stored.tin_id)
    }
}

fn require_public_policy(policy: AccessPolicy, message: &str) -> Result<(), MaitreDError> {
    if policy == AccessPolicy::Private {
        return Err(MaitreDError::Forbidden(message.to_string()));
    }
    Ok(())
}

fn decode_icon_base64(raw: &str) -> Result<Vec<u8>, MaitreDError> {
    let trimmed = raw.trim();
    let b64_part = if let Some(after_scheme) = trimmed.strip_prefix("data:") {
        let Some((_, data)) = after_scheme.split_once(";base64,") else {
            return Err(MaitreDError::BadRequest(
                "invalid data URI for icon: expected ';base64,'".into(),
            ));
        };
        data
    } else {
        trimmed
    };
    let b64_trimmed = b64_part.trim();
    if b64_trimmed.is_empty() {
        return Err(MaitreDError::BadRequest(
            "icon base64 data must not be empty".into(),
        ));
    }
    STANDARD
        .decode(b64_trimmed)
        .map_err(|e| MaitreDError::BadRequest(format!("invalid base64 icon: {e}")))
}
