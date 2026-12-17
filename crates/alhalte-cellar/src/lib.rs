//! Content-addressed storage (`cellar`) for Alhalte v2.
//!
//! `alhalte-cellar` stores immutable binary objects addressed by their 256-bit
//! BLAKE3 digest ([`TinId`]) under `<data-dir>/cellar/tin/{xx}/{tin_id}`,
//! backed by a SQLite ownership index (`<data-dir>/cellar/cellar.db`) as the
//! single source of truth (SSoT) for existence, per-account quotas, and GC.

#![forbid(unsafe_code)]

pub mod error;

use std::collections::HashSet;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use alhalte_core::config::CellarConfig;
use alhalte_core::{CoreError, TinId, UserId};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub use error::CellarError;

/// Result returned after storing bytes into `cellar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreResult {
    /// BLAKE3-256 content identifier of the stored bytes.
    pub tin_id: TinId,
    /// Size of the stored object in bytes.
    pub size: u64,
}

/// Ownership metadata for a tin bound to an account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedTin {
    /// Content identifier of the owned tin.
    pub tin_id: TinId,
    /// UNIX timestamp (seconds) when the ownership binding was recorded.
    pub timestamp: i64,
    /// Size of the object in bytes.
    pub size: u64,
    /// Optional owner-scoped TOML metadata (e.g. `filename`, `mimetype`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub meta: String,
}

/// Validates owner-scoped TOML metadata against the configured byte limit and
/// TOML table syntax.
///
/// An empty (or whitespace-only) string is always accepted as cleared metadata.
pub fn validate_meta(meta: &str, max_bytes: usize) -> Result<(), CellarError> {
    if meta.len() > max_bytes {
        return Err(CellarError::InvalidMeta(format!(
            "metadata size {} bytes exceeds limit of {max_bytes} bytes",
            meta.len()
        )));
    }
    if !meta.trim().is_empty() {
        toml::from_str::<toml::Table>(meta)
            .map_err(|err| CellarError::InvalidMeta(format!("invalid TOML table: {err}")))?;
    }
    Ok(())
}

/// Summary of files removed by [`Cellar::gc`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcReport {
    /// Number of unbound tin files deleted from `cellar/tin/*/*`.
    pub deleted_tins: usize,
    /// Number of stale temporary files deleted from `cellar/*.tmp`.
    pub deleted_tmps: usize,
}

#[derive(Debug)]
struct CellarInner {
    root_dir: PathBuf,
    config: CellarConfig,
    db: Mutex<Connection>,
}

/// Thread-safe, cheaply cloneable handle to an Alhalte `cellar` CAS store.
#[derive(Clone, Debug)]
pub struct Cellar {
    inner: Arc<CellarInner>,
}

impl Cellar {
    /// Opens or initializes a `cellar` store under `<data_dir>/cellar`.
    ///
    /// Creates the directory layout (`<data_dir>/cellar/tin`), opens
    /// `<data_dir>/cellar/cellar.db` with `WAL` journal mode and `FULL`
    /// synchronous durability, and ensures the `ownerships` schema exists.
    pub fn open(data_dir: &Path, config: CellarConfig) -> Result<Self, CellarError> {
        let root_dir = data_dir.join("cellar");
        let tin_root = root_dir.join("tin");
        std::fs::create_dir_all(&tin_root)?;

        let db_path = root_dir.join("cellar.db");
        let conn = Connection::open(&db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS ownerships (
                 owner BLOB NOT NULL,
                 tin_id BLOB NOT NULL,
                 timestamp INTEGER NOT NULL,
                 size INTEGER NOT NULL,
                 meta TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (owner, tin_id)
             );
             CREATE INDEX IF NOT EXISTS idx_ownerships_tin_id ON ownerships(tin_id);",
        )?;

        Ok(Self {
            inner: Arc::new(CellarInner {
                root_dir,
                config,
                db: Mutex::new(conn),
            }),
        })
    }

    /// Returns the `cellar` configuration this handle was opened with.
    #[must_use]
    pub fn config(&self) -> &CellarConfig {
        &self.inner.config
    }

    /// Stores `bytes` in `cellar` and binds ownership to `owner` with empty
    /// metadata.
    ///
    /// Equivalent to calling [`Cellar::store_with_meta`] with `meta = ""`.
    pub fn store(&self, owner: UserId, bytes: &[u8]) -> Result<StoreResult, CellarError> {
        self.store_with_meta(owner, bytes, "")
    }

    /// Stores `bytes` in `cellar` and binds ownership to `owner` with optional
    /// owner-scoped TOML metadata `meta`.
    ///
    /// Deduplicates by BLAKE3-256 [`TinId`]:
    /// - Re-storing a tin already owned by `owner` incurs zero quota increment;
    ///   when `meta` is non-empty it replaces the existing owner metadata, and
    ///   when `meta` is empty it preserves any existing owner metadata.
    /// - Storing a tin already owned by another account skips writing the blob
    ///   file, while still enforcing `owner`'s byte and inode quotas and
    ///   recording `owner`'s independent `meta`.
    /// - If no ownership exists in the DB, writes to a temporary file, calls
    ///   `sync_all`, atomically renames to `<data-dir>/cellar/tin/{xx}/{tin_id}`
    ///   (overwriting any stale unbound file), and syncs the shard directory
    ///   before recording ownership in SQLite.
    pub fn store_with_meta(
        &self,
        owner: UserId,
        bytes: &[u8],
        meta: &str,
    ) -> Result<StoreResult, CellarError> {
        validate_meta(meta, self.inner.config.meta_size_limit_bytes())?;

        let tin_id = TinId::hash_bytes(bytes);
        let size = bytes.len() as u64;
        let size_i64 = i64::try_from(size).map_err(|_| CellarError::QuotaExceeded {
            reason: format!("object size {size} exceeds maximum representable size"),
        })?;

        let conn = self.lock_db()?;

        let already_owned = has_ownership(&conn, owner, tin_id)?;
        if !already_owned {
            self.check_quotas(&conn, owner, size)?;
        }

        let any_bound = has_any_ownership(&conn, tin_id)?;
        if !any_bound {
            self.write_tin_atomically(tin_id, bytes)?;
        }

        let now_unix = Timestamp::now().as_second();
        conn.execute(
            "INSERT INTO ownerships (owner, tin_id, timestamp, size, meta)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(owner, tin_id) DO UPDATE SET
                 timestamp = excluded.timestamp,
                 size = excluded.size,
                 meta = CASE
                     WHEN excluded.meta != '' THEN excluded.meta
                     ELSE ownerships.meta
                 END",
            params![
                owner.as_bytes().as_slice(),
                tin_id.as_bytes().as_slice(),
                now_unix,
                size_i64,
                meta,
            ],
        )?;

        Ok(StoreResult { tin_id, size })
    }

    /// Updates `owner`'s TOML metadata for an already-owned `tin_id`.
    ///
    /// Returns [`CellarError::InvalidMeta`] if `meta` exceeds `meta-size-limit`
    /// or is not a valid TOML table, and [`CellarError::NotFound`] if `owner`
    /// does not own `tin_id`.
    pub fn set_meta(&self, owner: UserId, tin_id: TinId, meta: &str) -> Result<(), CellarError> {
        validate_meta(meta, self.inner.config.meta_size_limit_bytes())?;
        let conn = self.lock_db()?;
        let affected = conn.execute(
            "UPDATE ownerships SET meta = ?1 WHERE owner = ?2 AND tin_id = ?3",
            params![
                meta,
                owner.as_bytes().as_slice(),
                tin_id.as_bytes().as_slice(),
            ],
        )?;
        if affected == 0 {
            return Err(CellarError::NotFound);
        }
        Ok(())
    }

    /// Removes `owner`'s ownership binding for `tin_id`.
    ///
    /// Returns `Ok(true)` if a binding existed and was removed, or `Ok(false)`
    /// if `owner` did not own `tin_id`. The underlying file on disk is left for
    /// [`Cellar::gc`] to reclaim once no ownership bindings remain.
    pub fn abandon(&self, owner: UserId, tin_id: TinId) -> Result<bool, CellarError> {
        let conn = self.lock_db()?;
        let affected = conn.execute(
            "DELETE FROM ownerships WHERE owner = ?1 AND tin_id = ?2",
            params![owner.as_bytes().as_slice(), tin_id.as_bytes().as_slice()],
        )?;
        Ok(affected > 0)
    }

    /// Reads the raw bytes for `tin_id` if at least one ownership binding exists.
    ///
    /// Checks the SQLite `ownerships` table as the SSoT first; returns
    /// [`CellarError::NotFound`] if no binding exists even if an unbound file
    /// still sits on disk awaiting garbage collection.
    pub fn download(&self, tin_id: TinId) -> Result<Vec<u8>, CellarError> {
        let conn = self.lock_db()?;
        if !has_any_ownership(&conn, tin_id)? {
            return Err(CellarError::NotFound);
        }
        let path = self.tin_path(tin_id);
        Ok(std::fs::read(path)?)
    }

    /// Looks up a non-empty TOML metadata string for `tin_id`.
    ///
    /// Prefers `preferred_owner`'s ownership metadata when present, falling back
    /// to the most recently updated non-empty metadata bound to `tin_id`.
    pub fn lookup_meta(
        &self,
        tin_id: TinId,
        preferred_owner: Option<UserId>,
    ) -> Result<Option<String>, CellarError> {
        let conn = self.lock_db()?;
        if let Some(owner) = preferred_owner {
            let own_meta: Option<String> = conn
                .query_row(
                    "SELECT meta FROM ownerships
                     WHERE owner = ?1 AND tin_id = ?2 AND meta != ''
                     LIMIT 1",
                    params![owner.as_bytes().as_slice(), tin_id.as_bytes().as_slice()],
                    |row| row.get(0),
                )
                .optional()?;
            if own_meta.is_some() {
                return Ok(own_meta);
            }
        }
        let any_meta: Option<String> = conn
            .query_row(
                "SELECT meta FROM ownerships
                 WHERE tin_id = ?1 AND meta != ''
                 ORDER BY timestamp DESC
                 LIMIT 1",
                [tin_id.as_bytes().as_slice()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(any_meta)
    }

    /// Lists all tins currently owned by `owner`.
    pub fn list(&self, owner: UserId) -> Result<Vec<OwnedTin>, CellarError> {
        let conn = self.lock_db()?;
        let mut stmt = conn.prepare(
            "SELECT tin_id, timestamp, size, meta
             FROM ownerships
             WHERE owner = ?1
             ORDER BY timestamp ASC, tin_id ASC",
        )?;
        let rows = stmt.query_map([owner.as_bytes().as_slice()], |row| {
            let tin_bytes: Vec<u8> = row.get(0)?;
            let timestamp: i64 = row.get(1)?;
            let size: i64 = row.get(2)?;
            let meta: String = row.get(3)?;
            Ok((tin_bytes, timestamp, size, meta))
        })?;

        let mut owned = Vec::new();
        for row in rows {
            let (tin_bytes, timestamp, size_i64, meta) = row?;
            let tin_id = TinId::from_slice(&tin_bytes)?;
            let size = u64::try_from(size_i64).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("negative tin size {size_i64} in database"),
                )
            })?;
            owned.push(OwnedTin {
                tin_id,
                timestamp,
                size,
                meta,
            });
        }
        Ok(owned)
    }

    /// Checks whether `tin_id` has at least one active ownership binding in SQLite.
    pub fn claim(&self, tin_id: TinId) -> Result<bool, CellarError> {
        let conn = self.lock_db()?;
        has_any_ownership(&conn, tin_id)
    }

    /// Deletes unbound tin files (`cellar/tin/*/*`) and stale temporary files
    /// (`cellar/*.tmp`) whose modification time is at least `min_age_secs` old.
    pub fn gc(&self, min_age_secs: u64) -> Result<GcReport, CellarError> {
        let conn = self.lock_db()?;
        let now = SystemTime::now();

        let mut stmt = conn.prepare("SELECT DISTINCT tin_id FROM ownerships")?;
        let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        let mut bound = HashSet::new();
        for row in rows {
            let bytes = row?;
            bound.insert(TinId::from_slice(&bytes)?);
        }
        drop(stmt);

        let mut report = GcReport::default();

        let tin_root = self.inner.root_dir.join("tin");
        if tin_root.exists() {
            for shard_entry in std::fs::read_dir(&tin_root)? {
                let shard_entry = shard_entry?;
                if !shard_entry.file_type()?.is_dir() {
                    continue;
                }
                for file_entry in std::fs::read_dir(shard_entry.path())? {
                    let file_entry = file_entry?;
                    if !file_entry.file_type()?.is_file() {
                        continue;
                    }
                    let Some(name) = file_entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    let Ok(tin_id) = name.parse::<TinId>() else {
                        continue;
                    };
                    if bound.contains(&tin_id) {
                        continue;
                    }
                    let metadata = file_entry.metadata()?;
                    if is_old_enough(&metadata, now, min_age_secs)? {
                        std::fs::remove_file(file_entry.path())?;
                        report.deleted_tins += 1;
                    }
                }
            }
        }

        for entry in std::fs::read_dir(&self.inner.root_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "tmp") {
                let metadata = entry.metadata()?;
                if is_old_enough(&metadata, now, min_age_secs)? {
                    std::fs::remove_file(&path)?;
                    report.deleted_tmps += 1;
                }
            }
        }

        Ok(report)
    }

    fn lock_db(&self) -> Result<MutexGuard<'_, Connection>, CellarError> {
        self.inner
            .db
            .lock()
            .map_err(|_| CellarError::Io(std::io::Error::other("cellar database mutex poisoned")))
    }

    fn tin_path(&self, tin_id: TinId) -> PathBuf {
        self.inner
            .root_dir
            .join("tin")
            .join(tin_id.shard_prefix())
            .join(tin_id.to_hex())
    }

    fn check_quotas(
        &self,
        conn: &Connection,
        owner: UserId,
        add_size: u64,
    ) -> Result<(), CellarError> {
        let (used_bytes_i64, used_count_i64): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(size), 0), COUNT(*) FROM ownerships WHERE owner = ?1",
            [owner.as_bytes().as_slice()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        let used_bytes = u64::try_from(used_bytes_i64).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("negative SUM(size) {used_bytes_i64} in database"),
            )
        })?;
        let used_count = u64::try_from(used_count_i64).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("negative COUNT(*) {used_count_i64} in database"),
            )
        })?;

        let byte_limit = self.inner.config.bindable_bytes_limit();
        if used_bytes
            .checked_add(add_size)
            .is_none_or(|total| total > byte_limit)
        {
            return Err(CellarError::QuotaExceeded {
                reason: format!(
                    "bindable bytes quota exceeded: used={used_bytes}, add={add_size}, limit={byte_limit}"
                ),
            });
        }

        let inode_limit = self.inner.config.inode_per_account;
        if used_count
            .checked_add(1)
            .is_none_or(|total| total > inode_limit)
        {
            return Err(CellarError::QuotaExceeded {
                reason: format!(
                    "inode quota exceeded: used={used_count}, add=1, limit={inode_limit}"
                ),
            });
        }

        Ok(())
    }

    fn write_tin_atomically(&self, tin_id: TinId, bytes: &[u8]) -> Result<(), CellarError> {
        let mut rand_bytes = [0u8; 8];
        getrandom::fill(&mut rand_bytes).map_err(|e| CoreError::Rng(e.to_string()))?;
        let rand_hex = hex::encode(rand_bytes);

        let tin_hex = tin_id.to_hex();
        let tmp_path = self
            .inner
            .root_dir
            .join(format!("{tin_hex}.{rand_hex}.tmp"));
        let shard_dir = self.inner.root_dir.join("tin").join(tin_id.shard_prefix());
        let target_path = shard_dir.join(&tin_hex);

        let write_result = (|| -> Result<(), CellarError> {
            {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp_path)?;
                file.write_all(bytes)?;
                file.sync_all()?;
            }
            std::fs::create_dir_all(&shard_dir)?;
            std::fs::rename(&tmp_path, &target_path)?;
            let dir = File::open(&shard_dir)?;
            dir.sync_all()?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
        write_result
    }
}

fn has_ownership(conn: &Connection, owner: UserId, tin_id: TinId) -> Result<bool, CellarError> {
    let row: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM ownerships WHERE owner = ?1 AND tin_id = ?2 LIMIT 1",
            params![owner.as_bytes().as_slice(), tin_id.as_bytes().as_slice()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.is_some())
}

fn has_any_ownership(conn: &Connection, tin_id: TinId) -> Result<bool, CellarError> {
    let row: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM ownerships WHERE tin_id = ?1 LIMIT 1",
            [tin_id.as_bytes().as_slice()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.is_some())
}

fn is_old_enough(
    metadata: &Metadata,
    now: SystemTime,
    min_age_secs: u64,
) -> Result<bool, CellarError> {
    let mtime = metadata.modified()?;
    let age_secs = now.duration_since(mtime).map_or(0, |d| d.as_secs());
    Ok(age_secs >= min_age_secs)
}
