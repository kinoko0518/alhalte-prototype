//! SQLite persistence for `maitre-d` (`accounts`, `session`, `room`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use carte::{RoomId, SessionId, TinId, UserId};
use jiff::Timestamp;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use crate::error::MaitreDError;
use crate::types::{RoomSummary, UserProfile};

/// Stored account row from `accounts`.
#[derive(Clone, Debug)]
pub(crate) struct AccountRecord {
    pub user_id: UserId,
    pub username: String,
    pub pwdhash: Vec<u8>,
    pub dispname: String,
    pub icon: Option<TinId>,
}

/// Active session row resolved from `session`.
#[derive(Clone, Copy, Debug)]
pub struct ActiveSession {
    /// Active 128-bit session identifier.
    pub session_id: SessionId,
    /// Authenticated account identifier.
    pub user_id: UserId,
    /// Session expiration UNIX timestamp (seconds).
    pub expired_at: i64,
}

fn parse_opt_tin(bytes: Option<Vec<u8>>) -> Result<Option<TinId>, MaitreDError> {
    Ok(bytes.map(|b| TinId::from_slice(&b)).transpose()?)
}

fn query_profile_row(
    conn: &Connection,
    user_id: UserId,
) -> Result<Option<UserProfile>, MaitreDError> {
    let mut stmt =
        conn.prepare_cached("SELECT username, dispname, icon FROM accounts WHERE user_id = ?1")?;
    let row = stmt
        .query_row([user_id.as_bytes().as_slice()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<Vec<u8>>>(2)?,
            ))
        })
        .optional()?;
    row.map(|(username, dispname, icon_bytes)| {
        Ok(UserProfile {
            user_id,
            username,
            dispname,
            icon: parse_opt_tin(icon_bytes)?,
        })
    })
    .transpose()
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

/// Thread-safe handle to `<data-dir>/maitre-d/maitre-d.db`.
#[derive(Debug)]
pub(crate) struct MaitreDDb {
    conn: Mutex<Connection>,
}

impl MaitreDDb {
    /// Opens or initializes `<data_dir>/maitre-d/maitre-d.db` with WAL and `synchronous = FULL`.
    pub(crate) fn open(data_dir: &Path) -> Result<Self, MaitreDError> {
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

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, MaitreDError> {
        self.conn
            .lock()
            .map_err(|_| MaitreDError::Internal("maitre-d database mutex poisoned".into()))
    }

    /// Checks whether an account with `username` already exists.
    pub(crate) fn username_exists(&self, username: &str) -> Result<bool, MaitreDError> {
        let conn = self.lock()?;
        let row: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM accounts WHERE username = ?1 LIMIT 1",
                [username],
                |r| r.get(0),
            )
            .optional()?;
        Ok(row.is_some())
    }

    /// Inserts a new account row, mapping UNIQUE constraint violations to [`MaitreDError::Conflict`].
    pub(crate) fn insert_account(
        &self,
        user_id: UserId,
        username: &str,
        pwdhash: &[u8],
        dispname: &str,
        icon: Option<TinId>,
    ) -> Result<(), MaitreDError> {
        let conn = self.lock()?;
        let icon_blob: Option<&[u8]> = icon.as_ref().map(|t| t.as_bytes().as_slice());
        let res = conn.execute(
            "INSERT INTO accounts (user_id, username, pwdhash, dispname, icon)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                user_id.as_bytes().as_slice(),
                username,
                pwdhash,
                dispname,
                icon_blob,
            ],
        );
        match res {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == ErrorCode::ConstraintViolation =>
            {
                Err(MaitreDError::Conflict(format!(
                    "username '{username}' already exists"
                )))
            }
            Err(e) => Err(MaitreDError::Db(e)),
        }
    }

    /// Looks up an account by `username`.
    pub(crate) fn find_account_by_username(
        &self,
        username: &str,
    ) -> Result<Option<AccountRecord>, MaitreDError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT user_id, username, pwdhash, dispname, icon
                 FROM accounts
                 WHERE username = ?1",
                [username],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<Vec<u8>>>(4)?,
                    ))
                },
            )
            .optional()?;

        row.map(|(user_bytes, username, pwdhash, dispname, icon_bytes)| {
            Ok(AccountRecord {
                user_id: UserId::from_slice(&user_bytes)?,
                username,
                pwdhash,
                dispname,
                icon: parse_opt_tin(icon_bytes)?,
            })
        })
        .transpose()
    }

    /// Looks up a public user profile by `user_id`.
    pub(crate) fn find_profile_by_id(
        &self,
        user_id: UserId,
    ) -> Result<Option<UserProfile>, MaitreDError> {
        let conn = self.lock()?;
        query_profile_row(&conn, user_id)
    }

    /// Updates `dispname` and/or `icon` for an existing account and returns the updated [`UserProfile`].
    pub(crate) fn update_account_profile(
        &self,
        user_id: UserId,
        dispname: Option<&str>,
        icon: Option<Option<TinId>>,
    ) -> Result<UserProfile, MaitreDError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let current = query_profile_row(&tx, user_id)?.ok_or(MaitreDError::Unauthorized)?;

        let next_dispname = dispname.map_or(current.dispname, str::to_owned);
        let next_icon = icon.unwrap_or(current.icon);

        if dispname.is_some() || icon.is_some() {
            let icon_blob: Option<&[u8]> = next_icon.as_ref().map(|t| t.as_bytes().as_slice());
            tx.execute(
                "UPDATE accounts SET dispname = ?1, icon = ?2 WHERE user_id = ?3",
                params![next_dispname, icon_blob, user_id.as_bytes().as_slice()],
            )?;
        }
        tx.commit()?;

        Ok(UserProfile {
            user_id,
            username: current.username,
            dispname: next_dispname,
            icon: next_icon,
        })
    }

    /// Resolves public profiles for up to 128 `user_ids`, skipping missing accounts.
    pub(crate) fn resolve_profiles_batch(
        &self,
        user_ids: &[UserId],
    ) -> Result<Vec<UserProfile>, MaitreDError> {
        let conn = self.lock()?;
        let mut seen = HashSet::with_capacity(user_ids.len());
        let mut out = Vec::with_capacity(user_ids.len());

        for &uid in user_ids {
            if seen.insert(uid)
                && let Some(profile) = query_profile_row(&conn, uid)?
            {
                out.push(profile);
            }
        }
        Ok(out)
    }

    /// Resolves display names for `user_ids` (used for `/banquette/{room}/backup`).
    pub(crate) fn resolve_dispnames(
        &self,
        user_ids: &[UserId],
    ) -> Result<BTreeMap<UserId, String>, MaitreDError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare_cached("SELECT dispname FROM accounts WHERE user_id = ?1")?;
        let mut names = BTreeMap::new();
        for &uid in user_ids {
            if let Some(dispname) = stmt
                .query_row([uid.as_bytes().as_slice()], |r| r.get::<_, String>(0))
                .optional()?
            {
                names.insert(uid, dispname);
            }
        }
        Ok(names)
    }

    /// Inserts a new authentication session.
    pub(crate) fn insert_session(
        &self,
        session_id: SessionId,
        user_id: UserId,
        expired_at: i64,
    ) -> Result<(), MaitreDError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO session (session_id, user_id, expired_at) VALUES (?1, ?2, ?3)",
            params![
                session_id.as_bytes().as_slice(),
                user_id.as_bytes().as_slice(),
                expired_at,
            ],
        )?;
        Ok(())
    }

    /// Resolves `session_id` if it exists and `expired_at > now`.
    ///
    /// Expired sessions found during lookup are deleted from the `session` table.
    pub(crate) fn resolve_session(
        &self,
        session_id: SessionId,
    ) -> Result<Option<ActiveSession>, MaitreDError> {
        let conn = self.lock()?;
        let row: Option<(Vec<u8>, i64)> = conn
            .query_row(
                "SELECT user_id, expired_at FROM session WHERE session_id = ?1",
                [session_id.as_bytes().as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let Some((user_bytes, expired_at)) = row else {
            return Ok(None);
        };

        let now = Timestamp::now().as_second();
        if expired_at <= now {
            conn.execute(
                "DELETE FROM session WHERE session_id = ?1",
                [session_id.as_bytes().as_slice()],
            )?;
            return Ok(None);
        }

        let user_id = UserId::from_slice(&user_bytes)?;
        Ok(Some(ActiveSession {
            session_id,
            user_id,
            expired_at,
        }))
    }

    /// Deletes a session row by `session_id`.
    pub(crate) fn delete_session(&self, session_id: SessionId) -> Result<(), MaitreDError> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM session WHERE session_id = ?1",
            [session_id.as_bytes().as_slice()],
        )?;
        Ok(())
    }

    /// Checks whether inserting another room would stay strictly below `capacity`.
    pub(crate) fn check_room_capacity(&self, capacity: usize) -> Result<(), MaitreDError> {
        let conn = self.lock()?;
        check_room_capacity_on(&conn, capacity)
    }

    /// Atomically checks `COUNT(*) < capacity` and inserts a new room record.
    pub(crate) fn create_room(
        &self,
        room_id: RoomId,
        room_meta: &str,
        owner: UserId,
        capacity: usize,
    ) -> Result<(), MaitreDError> {
        let mut conn = self.lock()?;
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

    /// Removes a room row (used to roll back if banquette initialization fails).
    pub(crate) fn delete_room(&self, room_id: RoomId) -> Result<(), MaitreDError> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM room WHERE room_id = ?1",
            [room_id.as_bytes().as_slice()],
        )?;
        Ok(())
    }

    /// Looks up the `owner` of `room_id` if the room exists in the `room` table.
    pub(crate) fn find_room_owner(&self, room_id: RoomId) -> Result<Option<UserId>, MaitreDError> {
        let conn = self.lock()?;
        let owner_bytes: Option<Vec<u8>> = conn
            .query_row(
                "SELECT owner FROM room WHERE room_id = ?1",
                [room_id.as_bytes().as_slice()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(owner_bytes.map(|b| UserId::from_slice(&b)).transpose()?)
    }

    /// Updates `room_meta` for `room_id`.
    pub(crate) fn update_room_meta(
        &self,
        room_id: RoomId,
        room_meta: &str,
    ) -> Result<(), MaitreDError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE room SET room_meta = ?1 WHERE room_id = ?2",
            params![room_meta, room_id.as_bytes().as_slice()],
        )?;
        Ok(())
    }

    /// Lists all rooms owned by `owner`.
    pub(crate) fn list_rooms_by_owner(
        &self,
        owner: UserId,
    ) -> Result<Vec<RoomSummary>, MaitreDError> {
        let conn = self.lock()?;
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
}
