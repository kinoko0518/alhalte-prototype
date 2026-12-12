//! SQLite persistence and garbage collection for `alhalte-banquette`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Read};
use std::path::Path;

use alhalte_core::config::BanquetteConfig;
use alhalte_core::{
    Address64, Entropy, Head96, ManifestDoc, ManifestId, UserId, default_root_manifest_toml,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Deserialize;
use zip::ZipArchive;

use crate::error::BanquetteError;
use crate::types::{
    ChannelMessage, ImportRoomReport, ManifestRecord, RoomGcReport, SnapshotRecord,
};

/// Invalid UTF-8 sentinel key used to represent a snapshot with zero matching keys
/// inside the `(manifest_id, state_id, snap, key)` schema.
const EMPTY_SNAPSHOT_SENTINEL: &[u8] = &[0xff];

/// In-memory dirty state buffer: `state_addr -> (key -> Some(value) | None for delete)`.
pub(crate) type DirtyStates = BTreeMap<Address64, BTreeMap<String, Option<Vec<u8>>>>;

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
            payload BLOB NOT NULL,
            PRIMARY KEY (manifest_id, channel_id, seq)
        );
        CREATE TABLE IF NOT EXISTS states (
            manifest_id INTEGER NOT NULL,
            state_id INTEGER NOT NULL,
            key BLOB NOT NULL,
            value BLOB NOT NULL,
            PRIMARY KEY (manifest_id, state_id, key)
        );
        CREATE TABLE IF NOT EXISTS snapshot (
            manifest_id INTEGER NOT NULL,
            state_id INTEGER NOT NULL,
            snap INTEGER NOT NULL,
            key BLOB NOT NULL,
            value BLOB NOT NULL,
            PRIMARY KEY (manifest_id, state_id, snap, key)
        );
        CREATE TABLE IF NOT EXISTS members (
            account_id BLOB PRIMARY KEY
        );
        ",
    )?;
    Ok(conn)
}

/// Initializes manifest 0 if `manifests` is empty and `creator` is provided,
/// then loads and parses all manifest records.
pub(crate) fn init_and_load_manifests(
    conn: &mut Connection,
    creator: Option<UserId>,
) -> Result<Vec<(ManifestRecord, ManifestDoc)>, BanquetteError> {
    let tx = conn.transaction()?;
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM manifests", [], |row| row.get(0))?;
    if count == 0
        && let Some(uid) = creator
    {
        let body = default_root_manifest_toml(uid);
        let ts = jiff::Timestamp::now().as_second();
        tx.execute(
            "INSERT INTO manifests (manifest_id, timestamp, body) VALUES (?1, ?2, ?3)",
            params![i64::from(ManifestId::ROOT.0), ts, body],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO members (account_id) VALUES (?1)",
            params![uid.as_bytes().as_slice()],
        )?;
    }
    tx.commit()?;

    load_all_manifests(conn)
}

/// Loads all recorded room member `UserId`s from the `members` table.
pub(crate) fn load_all_members(conn: &Connection) -> Result<BTreeSet<UserId>, BanquetteError> {
    let mut stmt = conn.prepare("SELECT account_id FROM members")?;
    let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
    let mut out = BTreeSet::new();
    for row in rows {
        let blob = row?;
        if let Ok(bytes) = <[u8; 16]>::try_from(blob.as_slice()) {
            out.insert(UserId(bytes));
        }
    }
    Ok(out)
}

/// Records an authenticated `UserId` in the `members` table if not already present.
pub(crate) fn insert_member(conn: &Connection, user_id: UserId) -> Result<(), BanquetteError> {
    conn.execute(
        "INSERT OR IGNORE INTO members (account_id) VALUES (?1)",
        params![user_id.as_bytes().as_slice()],
    )?;
    Ok(())
}

/// Loads and parses all manifests ordered by `manifest_id ASC`.
pub(crate) fn load_all_manifests(
    conn: &Connection,
) -> Result<Vec<(ManifestRecord, ManifestDoc)>, BanquetteError> {
    let mut stmt = conn
        .prepare("SELECT manifest_id, timestamp, body FROM manifests ORDER BY manifest_id ASC")?;
    let rows = stmt.query_map([], |row| {
        let id_i64: i64 = row.get(0)?;
        let timestamp: i64 = row.get(1)?;
        let body: String = row.get(2)?;
        Ok((id_i64, timestamp, body))
    })?;

    let mut out = Vec::new();
    for row in rows {
        let (id_i64, timestamp, body) = row?;
        let id_u32 = u32::try_from(id_i64).map_err(|_| {
            BanquetteError::BadRequest(format!("manifest_id out of u32 range in db: {id_i64}"))
        })?;
        let manifest_id = ManifestId(id_u32);
        let doc = ManifestDoc::parse(manifest_id, &body)?;
        out.push((
            ManifestRecord {
                manifest_id,
                timestamp,
                body,
            },
            doc,
        ));
    }
    Ok(out)
}

/// Writes all dirty state mutations into an active SQLite transaction.
pub(crate) fn write_dirty_to_tx(
    tx: &Transaction<'_>,
    dirty: &DirtyStates,
) -> Result<(), BanquetteError> {
    if dirty.is_empty() {
        return Ok(());
    }
    let mut upsert_stmt = tx.prepare_cached(
        "INSERT INTO states (manifest_id, state_id, key, value)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(manifest_id, state_id, key) DO UPDATE SET value = excluded.value",
    )?;
    let mut delete_stmt = tx.prepare_cached(
        "DELETE FROM states WHERE manifest_id = ?1 AND state_id = ?2 AND key = ?3",
    )?;

    for (&addr, changes) in dirty {
        let m_id = i64::from(addr.manifest_id().0);
        let s_id = i64::from(addr.local_id());
        for (key, val_opt) in changes {
            match val_opt {
                Some(val) => {
                    upsert_stmt.execute(params![m_id, s_id, key.as_bytes(), val.as_slice()])?;
                }
                None => {
                    delete_stmt.execute(params![m_id, s_id, key.as_bytes()])?;
                }
            }
        }
    }
    Ok(())
}

/// Writes a single state's dirty mutations into an active SQLite transaction.
pub(crate) fn write_single_state_dirty_to_tx(
    tx: &Transaction<'_>,
    addr: Address64,
    changes: &BTreeMap<String, Option<Vec<u8>>>,
) -> Result<(), BanquetteError> {
    if changes.is_empty() {
        return Ok(());
    }
    let m_id = i64::from(addr.manifest_id().0);
    let s_id = i64::from(addr.local_id());
    let mut upsert_stmt = tx.prepare_cached(
        "INSERT INTO states (manifest_id, state_id, key, value)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(manifest_id, state_id, key) DO UPDATE SET value = excluded.value",
    )?;
    let mut delete_stmt = tx.prepare_cached(
        "DELETE FROM states WHERE manifest_id = ?1 AND state_id = ?2 AND key = ?3",
    )?;

    for (key, val_opt) in changes {
        match val_opt {
            Some(val) => {
                upsert_stmt.execute(params![m_id, s_id, key.as_bytes(), val.as_slice()])?;
            }
            None => {
                delete_stmt.execute(params![m_id, s_id, key.as_bytes()])?;
            }
        }
    }
    Ok(())
}

/// Flushes all dirty states in a dedicated transaction and clears the dirty buffer on commit.
pub(crate) fn flush_all_dirty(
    conn: &mut Connection,
    dirty: &mut DirtyStates,
) -> Result<(), BanquetteError> {
    if dirty.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    write_dirty_to_tx(&tx, dirty)?;
    tx.commit()?;
    dirty.clear();
    Ok(())
}

/// Flushes a single state's dirty entries (if any) and removes it from the dirty buffer.
pub(crate) fn flush_single_state(
    conn: &mut Connection,
    dirty: &mut DirtyStates,
    addr: Address64,
) -> Result<(), BanquetteError> {
    let Some(changes) = dirty.get(&addr) else {
        return Ok(());
    };
    if changes.is_empty() {
        dirty.remove(&addr);
        return Ok(());
    }
    let tx = conn.transaction()?;
    write_single_state_dirty_to_tx(&tx, addr, changes)?;
    tx.commit()?;
    dirty.remove(&addr);
    Ok(())
}

/// Inserts a newly created manifest and piggybacks any dirty state flush in the same transaction.
pub(crate) fn insert_manifest_with_piggyback(
    conn: &mut Connection,
    dirty: &mut DirtyStates,
    manifest_id: ManifestId,
    timestamp: i64,
    body: &str,
) -> Result<(), BanquetteError> {
    let tx = conn.transaction()?;
    write_dirty_to_tx(&tx, dirty)?;
    tx.execute(
        "INSERT INTO manifests (manifest_id, timestamp, body) VALUES (?1, ?2, ?3)",
        params![i64::from(manifest_id.0), timestamp, body],
    )?;
    tx.commit()?;
    dirty.clear();
    Ok(())
}

/// Updates an existing manifest and piggybacks any dirty state flush in the same transaction.
pub(crate) fn update_manifest_with_piggyback(
    conn: &mut Connection,
    dirty: &mut DirtyStates,
    manifest_id: ManifestId,
    timestamp: i64,
    body: &str,
) -> Result<(), BanquetteError> {
    let tx = conn.transaction()?;
    write_dirty_to_tx(&tx, dirty)?;
    tx.execute(
        "UPDATE manifests SET timestamp = ?1, body = ?2 WHERE manifest_id = ?3",
        params![timestamp, body, i64::from(manifest_id.0)],
    )?;
    tx.commit()?;
    dirty.clear();
    Ok(())
}

/// Returns `(max_seq, total_payload_bytes)` for a channel.
pub(crate) fn channel_stats(
    conn: &Connection,
    addr: Address64,
) -> Result<(u32, u64), BanquetteError> {
    let (max_seq_i64, total_bytes_i64): (i64, i64) = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0), COALESCE(SUM(LENGTH(payload)), 0)
         FROM messages
         WHERE manifest_id = ?1 AND channel_id = ?2",
        params![i64::from(addr.manifest_id().0), i64::from(addr.local_id())],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let max_seq = u32::try_from(max_seq_i64).map_err(|_| {
        BanquetteError::BadRequest(format!("channel seq out of u32 range: {max_seq_i64}"))
    })?;
    let total_bytes = u64::try_from(total_bytes_i64).unwrap_or(0);
    Ok((max_seq, total_bytes))
}

/// Appends a channel message and piggybacks dirty state writes in the same SQLite transaction.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_message_with_piggyback(
    conn: &mut Connection,
    dirty: &mut DirtyStates,
    addr: Address64,
    seq: u32,
    timestamp: i64,
    entropy: Entropy,
    user: Option<UserId>,
    payload: &[u8],
) -> Result<(), BanquetteError> {
    let account_blob: &[u8] = match user {
        Some(ref uid) => uid.as_bytes().as_slice(),
        None => &[],
    };
    let tx = conn.transaction()?;
    write_dirty_to_tx(&tx, dirty)?;
    tx.execute(
        "INSERT INTO messages (manifest_id, channel_id, seq, timestamp, entropy, account_id, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            i64::from(addr.manifest_id().0),
            i64::from(addr.local_id()),
            i64::from(seq),
            timestamp,
            entropy.as_bytes().as_slice(),
            account_blob,
            payload,
        ],
    )?;
    tx.commit()?;
    dirty.clear();
    Ok(())
}

/// Fetches channel messages with `seq > after_seq` ordered by `seq ASC`.
pub(crate) fn catchup_messages(
    conn: &Connection,
    addr: Address64,
    after_seq: u32,
) -> Result<Vec<ChannelMessage>, BanquetteError> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, timestamp, entropy, account_id, payload
         FROM messages
         WHERE manifest_id = ?1 AND channel_id = ?2 AND seq > ?3
         ORDER BY seq ASC",
    )?;
    let manifest_id = addr.manifest_id();
    let channel_id = addr.local_id();

    let rows = stmt.query_map(
        params![
            i64::from(manifest_id.0),
            i64::from(channel_id),
            i64::from(after_seq)
        ],
        |row| {
            let seq_i64: i64 = row.get(0)?;
            let timestamp: i64 = row.get(1)?;
            let entropy_blob: Vec<u8> = row.get(2)?;
            let account_blob: Vec<u8> = row.get(3)?;
            let payload: Vec<u8> = row.get(4)?;
            Ok((seq_i64, timestamp, entropy_blob, account_blob, payload))
        },
    )?;

    let mut out = Vec::new();
    for row in rows {
        let (seq_i64, timestamp, entropy_blob, account_blob, payload) = row?;
        let seq = u32::try_from(seq_i64).map_err(|_| {
            BanquetteError::BadRequest(format!("message seq out of u32 range: {seq_i64}"))
        })?;
        let entropy = Entropy::from_slice(&entropy_blob)?;
        let account_id = if account_blob.is_empty() {
            None
        } else {
            Some(UserId::from_slice(&account_blob)?)
        };
        out.push(ChannelMessage {
            head: Head96::new(manifest_id, channel_id, seq),
            seq,
            timestamp,
            entropy,
            account_id,
            payload,
        });
    }
    Ok(out)
}

/// Reads all committed KV pairs for a state from SQLite.
pub(crate) fn read_committed_state(
    conn: &Connection,
    addr: Address64,
) -> Result<BTreeMap<String, Vec<u8>>, BanquetteError> {
    let mut stmt = conn
        .prepare_cached("SELECT key, value FROM states WHERE manifest_id = ?1 AND state_id = ?2")?;
    let rows = stmt.query_map(
        params![i64::from(addr.manifest_id().0), i64::from(addr.local_id())],
        |row| {
            let k: Vec<u8> = row.get(0)?;
            let v: Vec<u8> = row.get(1)?;
            Ok((k, v))
        },
    )?;

    let mut map = BTreeMap::new();
    for row in rows {
        let (k, v) = row?;
        let key_str = String::from_utf8(k).map_err(|e| {
            BanquetteError::BadRequest(format!("non-UTF8 state key in database: {e}"))
        })?;
        map.insert(key_str, v);
    }
    Ok(map)
}

/// Reads all committed keys for a state from SQLite (for KV limit computation).
pub(crate) fn read_committed_state_keys(
    conn: &Connection,
    addr: Address64,
) -> Result<HashSet<String>, BanquetteError> {
    let mut stmt =
        conn.prepare_cached("SELECT key FROM states WHERE manifest_id = ?1 AND state_id = ?2")?;
    let rows = stmt.query_map(
        params![i64::from(addr.manifest_id().0), i64::from(addr.local_id())],
        |row| row.get::<_, Vec<u8>>(0),
    )?;

    let mut keys = HashSet::new();
    for row in rows {
        let k = row?;
        let key_str = String::from_utf8(k).map_err(|e| {
            BanquetteError::BadRequest(format!("non-UTF8 state key in database: {e}"))
        })?;
        keys.insert(key_str);
    }
    Ok(keys)
}

/// Resolves requested `keys` from committed `states`, deduplicates against the latest
/// snapshot, checks `snapshot_limit`, and inserts a new snapshot row set if needed.
pub(crate) fn take_snapshot(
    conn: &mut Connection,
    addr: Address64,
    mut keys: Vec<String>,
    snapshot_limit: usize,
) -> Result<u64, BanquetteError> {
    keys.sort();
    keys.dedup();

    let committed = read_committed_state(conn, addr)?;
    let mut resolved = BTreeMap::new();
    for k in keys {
        if let Some(v) = committed.get(&k) {
            resolved.insert(k, v.clone());
        }
    }

    let m_id = i64::from(addr.manifest_id().0);
    let s_id = i64::from(addr.local_id());

    let prev_snap_opt: Option<i64> = conn
        .query_row(
            "SELECT MAX(snap) FROM snapshot WHERE manifest_id = ?1 AND state_id = ?2",
            params![m_id, s_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();

    if let Some(prev_snap_i64) = prev_snap_opt {
        let prev_entries = read_snapshot_entries(conn, addr, prev_snap_i64)?;
        if prev_entries == resolved {
            let prev_snap = u64::try_from(prev_snap_i64).map_err(|_| {
                BanquetteError::BadRequest(format!("invalid snapshot id in db: {prev_snap_i64}"))
            })?;
            return Ok(prev_snap);
        }
    }

    let snap_count_i64: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT snap) FROM snapshot WHERE manifest_id = ?1 AND state_id = ?2",
        params![m_id, s_id],
        |row| row.get(0),
    )?;
    let snap_count = usize::try_from(snap_count_i64).unwrap_or(usize::MAX);
    if snap_count >= snapshot_limit {
        return Err(BanquetteError::LimitExceeded(format!(
            "state {addr} reached snapshot limit ({snapshot_limit})"
        )));
    }

    let prev_snap_u64 = match prev_snap_opt {
        Some(v) => u64::try_from(v)
            .map_err(|_| BanquetteError::BadRequest(format!("invalid snapshot id in db: {v}")))?,
        None => 0,
    };
    let new_snap = prev_snap_u64
        .checked_add(1)
        .ok_or_else(|| BanquetteError::LimitExceeded("snapshot sequence overflow".into()))?;
    let new_snap_i64 = i64::try_from(new_snap)
        .map_err(|_| BanquetteError::LimitExceeded("snapshot sequence exceeds i64::MAX".into()))?;

    let tx = conn.transaction()?;
    if resolved.is_empty() {
        tx.execute(
            "INSERT INTO snapshot (manifest_id, state_id, snap, key, value) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![m_id, s_id, new_snap_i64, EMPTY_SNAPSHOT_SENTINEL, b"".as_slice()],
        )?;
    } else {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO snapshot (manifest_id, state_id, snap, key, value) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (k, v) in &resolved {
            stmt.execute(params![
                m_id,
                s_id,
                new_snap_i64,
                k.as_bytes(),
                v.as_slice()
            ])?;
        }
    }
    tx.commit()?;
    Ok(new_snap)
}

fn read_snapshot_entries(
    conn: &Connection,
    addr: Address64,
    snap_i64: i64,
) -> Result<BTreeMap<String, Vec<u8>>, BanquetteError> {
    let mut stmt = conn.prepare_cached(
        "SELECT key, value FROM snapshot WHERE manifest_id = ?1 AND state_id = ?2 AND snap = ?3",
    )?;
    let rows = stmt.query_map(
        params![
            i64::from(addr.manifest_id().0),
            i64::from(addr.local_id()),
            snap_i64
        ],
        |row| {
            let k: Vec<u8> = row.get(0)?;
            let v: Vec<u8> = row.get(1)?;
            Ok((k, v))
        },
    )?;

    let mut map = BTreeMap::new();
    for row in rows {
        let (k, v) = row?;
        if k == EMPTY_SNAPSHOT_SENTINEL {
            continue;
        }
        let key_str = String::from_utf8(k).map_err(|e| {
            BanquetteError::BadRequest(format!("non-UTF8 snapshot key in database: {e}"))
        })?;
        map.insert(key_str, v);
    }
    Ok(map)
}

/// Fetches requested snapshots for a state, skipping nonexistent snapshot numbers.
pub(crate) fn get_snapshots(
    conn: &Connection,
    addr: Address64,
    snaps: Vec<u64>,
) -> Result<Vec<SnapshotRecord>, BanquetteError> {
    let m_id = i64::from(addr.manifest_id().0);
    let s_id = i64::from(addr.local_id());
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for snap in snaps {
        if !seen.insert(snap) {
            continue;
        }
        let Ok(snap_i64) = i64::try_from(snap) else {
            continue;
        };
        let mut stmt = conn.prepare_cached(
            "SELECT key, value FROM snapshot
             WHERE manifest_id = ?1 AND state_id = ?2 AND snap = ?3",
        )?;
        let rows = stmt.query_map(params![m_id, s_id, snap_i64], |row| {
            let k: Vec<u8> = row.get(0)?;
            let v: Vec<u8> = row.get(1)?;
            Ok((k, v))
        })?;

        let mut found = false;
        let mut entries = BTreeMap::new();
        for row in rows {
            found = true;
            let (k, v) = row?;
            if k == EMPTY_SNAPSHOT_SENTINEL {
                continue;
            }
            let key_str = String::from_utf8(k).map_err(|e| {
                BanquetteError::BadRequest(format!("non-UTF8 snapshot key in database: {e}"))
            })?;
            entries.insert(key_str, v);
        }
        if found {
            out.push(SnapshotRecord { snap, entries });
        }
    }
    Ok(out)
}

/// Reads all stored snapshots for `addr` ordered by `snap ASC`.
pub(crate) fn read_all_snapshots(
    conn: &Connection,
    addr: Address64,
) -> Result<Vec<SnapshotRecord>, BanquetteError> {
    let m_id = i64::from(addr.manifest_id().0);
    let s_id = i64::from(addr.local_id());
    let mut stmt = conn.prepare_cached(
        "SELECT snap, key, value FROM snapshot
         WHERE manifest_id = ?1 AND state_id = ?2
         ORDER BY snap ASC, key ASC",
    )?;
    let rows = stmt.query_map(params![m_id, s_id], |row| {
        let snap_i64: i64 = row.get(0)?;
        let k: Vec<u8> = row.get(1)?;
        let v: Vec<u8> = row.get(2)?;
        Ok((snap_i64, k, v))
    })?;

    let mut by_snap: BTreeMap<u64, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for row in rows {
        let (snap_i64, k, v) = row?;
        let snap = u64::try_from(snap_i64).map_err(|_| {
            BanquetteError::BadRequest(format!("invalid snapshot id in db: {snap_i64}"))
        })?;
        let entries = by_snap.entry(snap).or_default();
        if k == EMPTY_SNAPSHOT_SENTINEL {
            continue;
        }
        let key_str = String::from_utf8(k).map_err(|e| {
            BanquetteError::BadRequest(format!("non-UTF8 snapshot key in database: {e}"))
        })?;
        entries.insert(key_str, v);
    }

    Ok(by_snap
        .into_iter()
        .map(|(snap, entries)| SnapshotRecord { snap, entries })
        .collect())
}

/// Collects distinct non-empty author `UserId`s from the given list of readable channel addresses.
pub(crate) fn collect_channel_account_ids(
    conn: &Connection,
    channels: &[Address64],
) -> Result<Vec<UserId>, BanquetteError> {
    let mut users = HashSet::new();
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT account_id FROM messages
         WHERE manifest_id = ?1 AND channel_id = ?2 AND LENGTH(account_id) > 0",
    )?;

    for &addr in channels {
        let rows = stmt.query_map(
            params![i64::from(addr.manifest_id().0), i64::from(addr.local_id())],
            |row| row.get::<_, Vec<u8>>(0),
        )?;
        for row in rows {
            let blob = row?;
            users.insert(UserId::from_slice(&blob)?);
        }
    }
    let mut list: Vec<UserId> = users.into_iter().collect();
    list.sort();
    Ok(list)
}

/// Deletes rows from `messages`, `states`, and `snapshot` in `db_path` that are no longer
/// referenced by any manifest currently stored in `manifests`.
pub fn gc_room_db(db_path: &Path) -> Result<RoomGcReport, BanquetteError> {
    let mut conn = Connection::open(db_path)?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;")?;

    let manifests = load_all_manifests(&conn)?;
    let mut valid_channels: HashSet<(i64, i64)> = HashSet::new();
    let mut valid_states: HashSet<(i64, i64)> = HashSet::new();

    for (rec, doc) in &manifests {
        let m_id = i64::from(rec.manifest_id.0);
        for ch in &doc.channels {
            valid_channels.insert((m_id, i64::from(ch.ptr)));
        }
        for st in &doc.states {
            valid_states.insert((m_id, i64::from(st.ptr)));
        }
    }

    let tx = conn.transaction()?;

    let deleted_messages = delete_orphaned_pairs(
        &tx,
        "SELECT DISTINCT manifest_id, channel_id FROM messages",
        "DELETE FROM messages WHERE manifest_id = ?1 AND channel_id = ?2",
        &valid_channels,
    )?;
    let deleted_states = delete_orphaned_pairs(
        &tx,
        "SELECT DISTINCT manifest_id, state_id FROM states",
        "DELETE FROM states WHERE manifest_id = ?1 AND state_id = ?2",
        &valid_states,
    )?;
    let deleted_snapshots = delete_orphaned_pairs(
        &tx,
        "SELECT DISTINCT manifest_id, state_id FROM snapshot",
        "DELETE FROM snapshot WHERE manifest_id = ?1 AND state_id = ?2",
        &valid_states,
    )?;

    tx.commit()?;

    Ok(RoomGcReport {
        deleted_messages,
        deleted_states,
        deleted_snapshots,
    })
}

fn delete_orphaned_pairs(
    tx: &Transaction<'_>,
    select_sql: &str,
    delete_sql: &str,
    valid: &HashSet<(i64, i64)>,
) -> Result<usize, BanquetteError> {
    let existing: Vec<(i64, i64)> = {
        let mut stmt = tx.prepare(select_sql)?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut pairs = Vec::new();
        for row in rows {
            pairs.push(row?);
        }
        pairs
    };

    let mut deleted = 0usize;
    let mut del_stmt = tx.prepare(delete_sql)?;
    for (m_id, local_id) in existing {
        if !valid.contains(&(m_id, local_id)) {
            deleted += del_stmt.execute(params![m_id, local_id])?;
        }
    }
    Ok(deleted)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BackupStateValue {
    Bytes(Vec<u8>),
    Str(String),
}

#[derive(Deserialize)]
struct BackupStateFile {
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    entries: BTreeMap<String, BackupStateValue>,
    #[serde(default)]
    entries_b64: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct BackupChannelFile {
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    messages: Vec<ChannelMessage>,
}

#[derive(Deserialize)]
struct BackupSnapshotItem {
    snap: u64,
    #[serde(default)]
    entries: BTreeMap<String, String>,
    #[serde(default)]
    entries_b64: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct BackupSnapshotFile {
    #[serde(default)]
    snapshots: Vec<BackupSnapshotItem>,
}

const MAX_IMPORT_ZIP_ENTRIES: usize = 65_536;

fn is_fixed_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn read_zip_entry_utf8<R: Read>(
    mut file: R,
    declared_size: u64,
    max_entry_bytes: usize,
    total_read: &mut usize,
    max_total_bytes: usize,
    entry_name: &str,
) -> Result<String, BanquetteError> {
    if declared_size > max_entry_bytes as u64 {
        return Err(BanquetteError::LimitExceeded(format!(
            "zip entry '{entry_name}' declared size {declared_size} exceeds limit {max_entry_bytes}"
        )));
    }
    let cap = max_entry_bytes.saturating_add(1) as u64;
    let mut buf = Vec::new();
    file.by_ref().take(cap).read_to_end(&mut buf)?;
    if buf.len() > max_entry_bytes {
        return Err(BanquetteError::LimitExceeded(format!(
            "zip entry '{entry_name}' uncompressed size exceeds limit {max_entry_bytes}"
        )));
    }
    *total_read = total_read.checked_add(buf.len()).ok_or_else(|| {
        BanquetteError::LimitExceeded("zip archive uncompressed size overflow".into())
    })?;
    if *total_read > max_total_bytes {
        return Err(BanquetteError::LimitExceeded(format!(
            "zip archive uncompressed size exceeds total limit {max_total_bytes}"
        )));
    }
    String::from_utf8(buf).map_err(|e| {
        BanquetteError::BadRequest(format!("zip entry '{entry_name}' is not valid UTF-8: {e}"))
    })
}

fn decode_state_entries(
    file: BackupStateFile,
    entry_name: &str,
) -> Result<BTreeMap<String, Vec<u8>>, BanquetteError> {
    let mut out = BTreeMap::new();
    for (k, v) in file.entries {
        let bytes = match v {
            BackupStateValue::Bytes(b) => b,
            BackupStateValue::Str(s) => s.into_bytes(),
        };
        out.insert(k, bytes);
    }
    for (k, b64) in file.entries_b64 {
        if out.contains_key(&k) {
            return Err(BanquetteError::BadRequest(format!(
                "duplicate key '{k}' in entries and entries_b64 in '{entry_name}'"
            )));
        }
        let decoded = STANDARD.decode(b64.trim()).map_err(|e| {
            BanquetteError::BadRequest(format!(
                "invalid base64 for key '{k}' in '{entry_name}': {e}"
            ))
        })?;
        out.insert(k, decoded);
    }
    Ok(out)
}

fn decode_snapshot_entries(
    entries: BTreeMap<String, String>,
    entries_b64: BTreeMap<String, String>,
    entry_name: &str,
) -> Result<BTreeMap<String, Vec<u8>>, BanquetteError> {
    let mut out = BTreeMap::new();
    for (k, v) in entries {
        out.insert(k, v.into_bytes());
    }
    for (k, b64) in entries_b64 {
        if out.contains_key(&k) {
            return Err(BanquetteError::BadRequest(format!(
                "duplicate key '{k}' in snapshot entries and entries_b64 in '{entry_name}'"
            )));
        }
        let decoded = STANDARD.decode(b64.trim()).map_err(|e| {
            BanquetteError::BadRequest(format!(
                "invalid base64 for snapshot key '{k}' in '{entry_name}': {e}"
            ))
        })?;
        out.insert(k, decoded);
    }
    Ok(out)
}

fn remove_sqlite_files(db_path: &Path) {
    let _ = std::fs::remove_file(db_path);
    let wal_path = db_path.with_extension("db-wal");
    let shm_path = db_path.with_extension("db-shm");
    let _ = std::fs::remove_file(wal_path);
    let _ = std::fs::remove_file(shm_path);
}

/// Imports a room backup or template ZIP archive (Stored or Deflated) into a newly created
/// per-room SQLite database at `db_path` inside a single atomic transaction.
///
/// Validates all ZIP entries against `config`, requires `manifests/00000000.toml` to exist and
/// grant `[room.auth]` ownership to `creator`, and cleans up `db_path` if any step fails.
pub fn import_room_zip(
    db_path: &Path,
    config: &BanquetteConfig,
    creator: UserId,
    zip_bytes: &[u8],
) -> Result<ImportRoomReport, BanquetteError> {
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| BanquetteError::BadRequest(format!("invalid ZIP archive: {e}")))?;
    if archive.len() > MAX_IMPORT_ZIP_ENTRIES {
        return Err(BanquetteError::LimitExceeded(format!(
            "zip entry count {} exceeds maximum {MAX_IMPORT_ZIP_ENTRIES}",
            archive.len()
        )));
    }

    let manifest_limit = config.manifest.size_limit_bytes();
    let channel_toml_limit = config
        .channel
        .channel_size_limit_bytes()
        .saturating_mul(8)
        .saturating_add(1024 * 1024)
        .min(256 * 1024 * 1024);
    let state_toml_limit = config
        .state
        .kv_limit
        .max(1)
        .saturating_mul(config.state.delta_size_limit_bytes().max(4096))
        .saturating_mul(6)
        .clamp(4 * 1024 * 1024, 256 * 1024 * 1024);
    let snapshot_toml_limit = config
        .state
        .snapshot_limit
        .max(1)
        .saturating_mul(64 * 1024)
        .clamp(4 * 1024 * 1024, 256 * 1024 * 1024);
    let max_total_bytes = config
        .channel
        .channel_size_limit_bytes()
        .saturating_mul(16)
        .clamp(64 * 1024 * 1024, 512 * 1024 * 1024);

    let mut total_read: usize = 0;
    let mut manifests: BTreeMap<ManifestId, (String, ManifestDoc)> = BTreeMap::new();
    let mut raw_states: BTreeMap<Address64, (String, String)> = BTreeMap::new();
    let mut raw_channels: BTreeMap<Address64, (String, String)> = BTreeMap::new();
    let mut raw_snapshots: BTreeMap<Address64, (String, String)> = BTreeMap::new();

    for idx in 0..archive.len() {
        let file = archive
            .by_index(idx)
            .map_err(|e| BanquetteError::BadRequest(format!("corrupt ZIP entry {idx}: {e}")))?;
        let name = file.name().to_string();
        if file.is_dir() || name.ends_with('/') || name == "account.toml" {
            continue;
        }

        let declared_size = file.size();

        if let Some(stem) = name
            .strip_prefix("manifests/")
            .and_then(|rest| rest.strip_suffix(".toml"))
        {
            if !is_fixed_lower_hex(stem, 8) {
                return Err(BanquetteError::BadRequest(format!(
                    "invalid manifest filename '{name}'"
                )));
            }
            let manifest_id: ManifestId = stem.parse()?;
            if manifests.contains_key(&manifest_id) {
                return Err(BanquetteError::BadRequest(format!(
                    "duplicate manifest entry '{name}'"
                )));
            }
            let body = read_zip_entry_utf8(
                file,
                declared_size,
                manifest_limit,
                &mut total_read,
                max_total_bytes,
                &name,
            )?;
            let doc = ManifestDoc::parse(manifest_id, &body)?;
            manifests.insert(manifest_id, (body, doc));
        } else if let Some(stem) = name
            .strip_prefix("states/")
            .and_then(|rest| rest.strip_suffix(".toml"))
        {
            if !is_fixed_lower_hex(stem, 16) {
                return Err(BanquetteError::BadRequest(format!(
                    "invalid state filename '{name}'"
                )));
            }
            let addr: Address64 = stem.parse()?;
            if raw_states.contains_key(&addr) {
                return Err(BanquetteError::BadRequest(format!(
                    "duplicate state entry '{name}'"
                )));
            }
            let body = read_zip_entry_utf8(
                file,
                declared_size,
                state_toml_limit,
                &mut total_read,
                max_total_bytes,
                &name,
            )?;
            raw_states.insert(addr, (name, body));
        } else if let Some(stem) = name
            .strip_prefix("channels/")
            .and_then(|rest| rest.strip_suffix(".toml"))
        {
            if !is_fixed_lower_hex(stem, 16) {
                return Err(BanquetteError::BadRequest(format!(
                    "invalid channel filename '{name}'"
                )));
            }
            let addr: Address64 = stem.parse()?;
            if raw_channels.contains_key(&addr) {
                return Err(BanquetteError::BadRequest(format!(
                    "duplicate channel entry '{name}'"
                )));
            }
            let body = read_zip_entry_utf8(
                file,
                declared_size,
                channel_toml_limit,
                &mut total_read,
                max_total_bytes,
                &name,
            )?;
            raw_channels.insert(addr, (name, body));
        } else if let Some(stem) = name
            .strip_prefix("snapshots/")
            .and_then(|rest| rest.strip_suffix(".toml"))
        {
            if !is_fixed_lower_hex(stem, 16) {
                return Err(BanquetteError::BadRequest(format!(
                    "invalid snapshot filename '{name}'"
                )));
            }
            let addr: Address64 = stem.parse()?;
            if raw_snapshots.contains_key(&addr) {
                return Err(BanquetteError::BadRequest(format!(
                    "duplicate snapshot entry '{name}'"
                )));
            }
            let body = read_zip_entry_utf8(
                file,
                declared_size,
                snapshot_toml_limit,
                &mut total_read,
                max_total_bytes,
                &name,
            )?;
            raw_snapshots.insert(addr, (name, body));
        } else {
            return Err(BanquetteError::BadRequest(format!(
                "unexpected ZIP entry '{name}'"
            )));
        }
    }

    let (_, root_doc) = manifests.get(&ManifestId::ROOT).ok_or_else(|| {
        BanquetteError::BadRequest("missing required manifests/00000000.toml".into())
    })?;
    let room_auth = &root_doc
        .room
        .as_ref()
        .ok_or_else(|| BanquetteError::BadRequest("manifest 0 missing [room]".into()))?
        .auth;
    if !room_auth.eval_r_auth(Some(creator)).can_own() {
        return Err(BanquetteError::BadRequest(
            "manifest 0 must grant ownership to creator".into(),
        ));
    }

    let total_channels: usize = manifests.values().map(|(_, doc)| doc.channels.len()).sum();
    if total_channels > config.channel.channel_limit {
        return Err(BanquetteError::LimitExceeded(format!(
            "total room channels {total_channels} exceeds channel-limit {}",
            config.channel.channel_limit
        )));
    }

    let mut parsed_states: BTreeMap<Address64, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for (addr, (entry_name, body)) in raw_states {
        let (_, doc) = manifests.get(&addr.manifest_id()).ok_or_else(|| {
            BanquetteError::BadRequest(format!(
                "state '{entry_name}' references undeclared manifest {}",
                addr.manifest_id()
            ))
        })?;
        if doc.find_state(addr.local_id()).is_none() {
            return Err(BanquetteError::BadRequest(format!(
                "state {addr} in '{entry_name}' is not declared in manifest {}",
                addr.manifest_id()
            )));
        }
        let parsed: BackupStateFile = toml::from_str(&body).map_err(|e| {
            BanquetteError::BadRequest(format!("invalid TOML in '{entry_name}': {e}"))
        })?;
        if let Some(ref declared_addr) = parsed.address
            && *declared_addr != addr.to_hex()
        {
            return Err(BanquetteError::BadRequest(format!(
                "state address mismatch in '{entry_name}': {declared_addr} != {addr}"
            )));
        }
        let entries = decode_state_entries(parsed, &entry_name)?;
        if entries.len() > config.state.kv_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state {addr} key count {} exceeds kv-limit {}",
                entries.len(),
                config.state.kv_limit
            )));
        }
        parsed_states.insert(addr, entries);
    }

    let channel_size_limit = config.channel.channel_size_limit_bytes();
    let mut parsed_channels: BTreeMap<Address64, Vec<ChannelMessage>> = BTreeMap::new();
    let mut total_messages: usize = 0;
    for (addr, (entry_name, body)) in raw_channels {
        let (_, doc) = manifests.get(&addr.manifest_id()).ok_or_else(|| {
            BanquetteError::BadRequest(format!(
                "channel '{entry_name}' references undeclared manifest {}",
                addr.manifest_id()
            ))
        })?;
        if doc.find_channel(addr.local_id()).is_none() {
            return Err(BanquetteError::BadRequest(format!(
                "channel {addr} in '{entry_name}' is not declared in manifest {}",
                addr.manifest_id()
            )));
        }
        let parsed: BackupChannelFile = toml::from_str(&body).map_err(|e| {
            BanquetteError::BadRequest(format!("invalid TOML in '{entry_name}': {e}"))
        })?;
        if let Some(ref declared_addr) = parsed.address
            && *declared_addr != addr.to_hex()
        {
            return Err(BanquetteError::BadRequest(format!(
                "channel address mismatch in '{entry_name}': {declared_addr} != {addr}"
            )));
        }
        let mut channel_bytes: usize = 0;
        let mut seen_seqs = HashSet::with_capacity(parsed.messages.len());
        for msg in &parsed.messages {
            if msg.seq == 0 || msg.head.channel_address() != addr || msg.head.seq != msg.seq {
                return Err(BanquetteError::BadRequest(format!(
                    "invalid message head/seq {} in '{entry_name}'",
                    msg.head
                )));
            }
            if !seen_seqs.insert(msg.seq) {
                return Err(BanquetteError::BadRequest(format!(
                    "duplicate seq {} in '{entry_name}'",
                    msg.seq
                )));
            }
            channel_bytes = channel_bytes
                .checked_add(msg.payload.len())
                .ok_or_else(|| BanquetteError::LimitExceeded("channel size overflow".into()))?;
            if channel_bytes > channel_size_limit {
                return Err(BanquetteError::LimitExceeded(format!(
                    "channel {addr} size {channel_bytes} exceeds channel-size-limit {channel_size_limit}"
                )));
            }
        }
        total_messages = total_messages.saturating_add(parsed.messages.len());
        parsed_channels.insert(addr, parsed.messages);
    }

    let mut parsed_snapshots: BTreeMap<Address64, Vec<SnapshotRecord>> = BTreeMap::new();
    let mut total_snapshots: usize = 0;
    for (addr, (entry_name, body)) in raw_snapshots {
        let (_, doc) = manifests.get(&addr.manifest_id()).ok_or_else(|| {
            BanquetteError::BadRequest(format!(
                "snapshot '{entry_name}' references undeclared manifest {}",
                addr.manifest_id()
            ))
        })?;
        if doc.find_state(addr.local_id()).is_none() {
            return Err(BanquetteError::BadRequest(format!(
                "snapshot {addr} in '{entry_name}' references undeclared state"
            )));
        }
        let parsed: BackupSnapshotFile = toml::from_str(&body).map_err(|e| {
            BanquetteError::BadRequest(format!("invalid TOML in '{entry_name}': {e}"))
        })?;
        if parsed.snapshots.len() > config.state.snapshot_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state {addr} snapshot count {} exceeds snapshot-limit {}",
                parsed.snapshots.len(),
                config.state.snapshot_limit
            )));
        }
        let mut seen_snaps = HashSet::with_capacity(parsed.snapshots.len());
        let mut recs = Vec::with_capacity(parsed.snapshots.len());
        for item in parsed.snapshots {
            if item.snap == 0 || i64::try_from(item.snap).is_err() {
                return Err(BanquetteError::BadRequest(format!(
                    "invalid snapshot id {} in '{entry_name}'",
                    item.snap
                )));
            }
            if !seen_snaps.insert(item.snap) {
                return Err(BanquetteError::BadRequest(format!(
                    "duplicate snapshot id {} in '{entry_name}'",
                    item.snap
                )));
            }
            let entries = decode_snapshot_entries(item.entries, item.entries_b64, &entry_name)?;
            recs.push(SnapshotRecord {
                snap: item.snap,
                entries,
            });
        }
        total_snapshots = total_snapshots.saturating_add(recs.len());
        parsed_snapshots.insert(addr, recs);
    }

    let report = ImportRoomReport {
        manifests: manifests.len(),
        states: parsed_states.len(),
        messages: total_messages,
        snapshots: total_snapshots,
    };

    let existed_before = db_path.exists();
    let res = (|| -> Result<(), BanquetteError> {
        let mut conn = open_room_db(db_path)?;
        let tx = conn.transaction()?;
        let now = jiff::Timestamp::now().as_second();

        {
            let mut m_stmt = tx.prepare_cached(
                "INSERT INTO manifests (manifest_id, timestamp, body) VALUES (?1, ?2, ?3)",
            )?;
            for (manifest_id, (body, _)) in &manifests {
                m_stmt.execute(params![i64::from(manifest_id.0), now, body])?;
            }
        }

        {
            let mut s_stmt = tx.prepare_cached(
                "INSERT INTO states (manifest_id, state_id, key, value) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (addr, entries) in &parsed_states {
                let m_id = i64::from(addr.manifest_id().0);
                let s_id = i64::from(addr.local_id());
                for (k, v) in entries {
                    s_stmt.execute(params![m_id, s_id, k.as_bytes(), v.as_slice()])?;
                }
            }
        }

        {
            let mut c_stmt = tx.prepare_cached(
                "INSERT INTO messages (manifest_id, channel_id, seq, timestamp, entropy, account_id, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (addr, messages) in &parsed_channels {
                let m_id = i64::from(addr.manifest_id().0);
                let c_id = i64::from(addr.local_id());
                for msg in messages {
                    let account_blob: &[u8] = match msg.account_id {
                        Some(ref uid) => uid.as_bytes().as_slice(),
                        None => &[],
                    };
                    c_stmt.execute(params![
                        m_id,
                        c_id,
                        i64::from(msg.seq),
                        msg.timestamp,
                        msg.entropy.as_bytes().as_slice(),
                        account_blob,
                        msg.payload.as_slice(),
                    ])?;
                }
            }
        }

        {
            let mut snap_stmt = tx.prepare_cached(
                "INSERT INTO snapshot (manifest_id, state_id, snap, key, value)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (addr, recs) in &parsed_snapshots {
                let m_id = i64::from(addr.manifest_id().0);
                let s_id = i64::from(addr.local_id());
                for rec in recs {
                    let snap_i64 = i64::try_from(rec.snap).map_err(|_| {
                        BanquetteError::BadRequest(format!("snapshot id {} out of range", rec.snap))
                    })?;
                    if rec.entries.is_empty() {
                        snap_stmt.execute(params![
                            m_id,
                            s_id,
                            snap_i64,
                            EMPTY_SNAPSHOT_SENTINEL,
                            b"".as_slice(),
                        ])?;
                    } else {
                        for (k, v) in &rec.entries {
                            snap_stmt.execute(params![
                                m_id,
                                s_id,
                                snap_i64,
                                k.as_bytes(),
                                v.as_slice(),
                            ])?;
                        }
                    }
                }
            }
        }

        tx.execute(
            "INSERT OR IGNORE INTO members (account_id) VALUES (?1)",
            params![creator.as_bytes().as_slice()],
        )?;

        tx.commit()?;
        Ok(())
    })();

    if let Err(err) = res {
        if !existed_before {
            remove_sqlite_files(db_path);
        }
        return Err(err);
    }

    Ok(report)
}
