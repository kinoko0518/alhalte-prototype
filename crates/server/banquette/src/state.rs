//! State key-value storage, in-memory dirty buffer, flushing, and snapshots for `banquette`.

use std::collections::{BTreeMap, HashSet};

use carte::config::BanquetteConfig;
use carte::{Address64, UserId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::BanquetteError;
use crate::manifest::ResourceKind;
use crate::room::{SharedManifestCache, read_unpoisoned, with_piggyback_tx};
use crate::sse::NotifyHub;
use crate::types::{NotifyEvent, SnapshotRecord, StateMutateResult, StateReadResult};

/// Sentinel key used to represent a snapshot with zero matching keys
/// inside the `(manifest_id, state_id, snap, key)` schema.
const EMPTY_SNAPSHOT_SENTINEL: &str = "\0";

/// In-memory dirty state buffer: `state_addr -> (key -> Some(value) | None for delete)`.
pub(crate) type DirtyStates = BTreeMap<Address64, BTreeMap<String, Option<String>>>;

/// In-memory state coordinator holding the dirty write buffer, per-state sequence numbers,
/// and the actor incarnation number.
pub(crate) struct StateStore {
    dirty: DirtyStates,
    seqs: BTreeMap<Address64, u64>,
    incrn: u64,
}

impl StateStore {
    pub(crate) fn new(incrn: u64) -> Self {
        Self {
            dirty: DirtyStates::new(),
            seqs: BTreeMap::new(),
            incrn,
        }
    }

    pub(crate) fn dirty_mut(&mut self) -> &mut DirtyStates {
        &mut self.dirty
    }

    /// Flushes all dirty states to SQLite in a single transaction.
    pub(crate) fn flush_all(&mut self, conn: &mut Connection) -> Result<(), BanquetteError> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        with_piggyback_tx(conn, &mut self.dirty, |_| Ok(()))
    }

    /// Flushes a single state's dirty entries and removes it from the buffer.
    pub(crate) fn flush_single(
        &mut self,
        conn: &mut Connection,
        addr: Address64,
    ) -> Result<(), BanquetteError> {
        let Some(changes) = self.dirty.get(&addr) else {
            return Ok(());
        };
        if changes.is_empty() {
            self.dirty.remove(&addr);
            return Ok(());
        }
        let tx = conn.transaction()?;
        write_single_state_dirty_to_tx(&tx, addr, changes)?;
        tx.commit()?;
        self.dirty.remove(&addr);
        Ok(())
    }

    pub(crate) fn read(
        &self,
        conn: &Connection,
        cache: &SharedManifestCache,
        user: Option<UserId>,
        addr: Address64,
    ) -> Result<StateReadResult, BanquetteError> {
        read_unpoisoned(cache).require_resource_auth(
            user,
            addr,
            ResourceKind::State,
            false,
            false,
        )?;

        let mut entries = read_committed_state(conn, addr)?;
        if let Some(dirty_map) = self.dirty.get(&addr) {
            for (k, v_opt) in dirty_map {
                match v_opt {
                    Some(v) => {
                        entries.insert(k.clone(), v.clone());
                    }
                    None => {
                        entries.remove(k);
                    }
                }
            }
        }
        let seq = self.seqs.get(&addr).copied().unwrap_or(0);
        Ok(StateReadResult {
            incrn: self.incrn,
            seq,
            entries,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mutate(
        &mut self,
        conn: &mut Connection,
        config: &BanquetteConfig,
        cache: &SharedManifestCache,
        sse: &NotifyHub,
        user: Option<UserId>,
        addr: Address64,
        set: BTreeMap<String, String>,
        delete: Vec<String>,
    ) -> Result<StateMutateResult, BanquetteError> {
        read_unpoisoned(cache).require_resource_auth(
            user,
            addr,
            ResourceKind::State,
            true,
            true,
        )?;

        let delta_limit = config.state.delta_size_limit_bytes();
        let delta_size = compute_delta_size(&set, &delete);
        if delta_size > delta_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state delta size {delta_size} exceeds delta-size-limit {delta_limit}"
            )));
        }

        let mut effective_keys = read_committed_state_keys(conn, addr)?;
        if let Some(dirty_map) = self.dirty.get(&addr) {
            for (k, v_opt) in dirty_map {
                match v_opt {
                    Some(_) => {
                        effective_keys.insert(k.clone());
                    }
                    None => {
                        effective_keys.remove(k);
                    }
                }
            }
        }
        for k in &delete {
            effective_keys.remove(k);
        }
        for k in set.keys() {
            effective_keys.insert(k.clone());
        }

        if effective_keys.len() > config.state.kv_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state {addr} key count {} exceeds kv-limit {}",
                effective_keys.len(),
                config.state.kv_limit
            )));
        }

        {
            let entry = self.dirty.entry(addr).or_default();
            for k in &delete {
                entry.insert(k.clone(), None);
            }
            for (k, v) in &set {
                entry.insert(k.clone(), Some(v.clone()));
            }
        }

        let seq_entry = self.seqs.entry(addr).or_insert(0);
        *seq_entry = seq_entry.saturating_add(1);
        let new_seq = *seq_entry;

        let total_dirty_entries: usize = self.dirty.values().map(BTreeMap::len).sum();
        if total_dirty_entries >= config.state.dirty_buffer {
            self.flush_all(conn)?;
        }

        sse.publish(NotifyEvent::StateDelta {
            state: addr,
            incrn: self.incrn,
            seq: new_seq,
            set,
            delete,
        });

        Ok(StateMutateResult {
            incrn: self.incrn,
            seq: new_seq,
        })
    }

    pub(crate) fn snapshot_take(
        &mut self,
        conn: &mut Connection,
        config: &BanquetteConfig,
        cache: &SharedManifestCache,
        user: Option<UserId>,
        addr: Address64,
        keys: Vec<String>,
    ) -> Result<u64, BanquetteError> {
        read_unpoisoned(cache).require_resource_auth(
            user,
            addr,
            ResourceKind::State,
            true,
            false,
        )?;
        self.flush_single(conn, addr)?;
        take_snapshot(conn, addr, keys, config.state.snapshot_limit)
    }

    pub(crate) fn snapshot_get(
        &self,
        conn: &Connection,
        cache: &SharedManifestCache,
        user: Option<UserId>,
        addr: Address64,
        snaps: Vec<u64>,
    ) -> Result<Vec<SnapshotRecord>, BanquetteError> {
        read_unpoisoned(cache).require_resource_auth(
            user,
            addr,
            ResourceKind::State,
            false,
            false,
        )?;
        get_snapshots(conn, addr, snaps)
    }
}

fn compute_delta_size(set: &BTreeMap<String, String>, delete: &[String]) -> usize {
    let set_bytes = set.iter().fold(0usize, |acc, (k, v)| {
        acc.saturating_add(k.len()).saturating_add(v.len())
    });
    let del_bytes = delete
        .iter()
        .fold(0usize, |acc, k| acc.saturating_add(k.len()));
    set_bytes.saturating_add(del_bytes)
}

/// Writes a single state's dirty mutations into an active SQLite transaction.
pub(crate) fn write_single_state_dirty_to_tx(
    tx: &Transaction<'_>,
    addr: Address64,
    changes: &BTreeMap<String, Option<String>>,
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
                upsert_stmt.execute(params![m_id, s_id, key.as_str(), val.as_str()])?;
            }
            None => {
                delete_stmt.execute(params![m_id, s_id, key.as_str()])?;
            }
        }
    }
    Ok(())
}

/// Writes all dirty state mutations into an active SQLite transaction.
pub(crate) fn write_dirty_to_tx(
    tx: &Transaction<'_>,
    dirty: &DirtyStates,
) -> Result<(), BanquetteError> {
    for (&addr, changes) in dirty {
        write_single_state_dirty_to_tx(tx, addr, changes)?;
    }
    Ok(())
}

/// Reads all committed KV pairs for a state from SQLite.
pub(crate) fn read_committed_state(
    conn: &Connection,
    addr: Address64,
) -> Result<BTreeMap<String, String>, BanquetteError> {
    let mut stmt = conn
        .prepare_cached("SELECT key, value FROM states WHERE manifest_id = ?1 AND state_id = ?2")?;
    let rows = stmt.query_map(
        params![i64::from(addr.manifest_id().0), i64::from(addr.local_id())],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;

    let mut map = BTreeMap::new();
    for row in rows {
        let (k, v) = row?;
        map.insert(k, v);
    }
    Ok(map)
}

fn read_committed_state_keys(
    conn: &Connection,
    addr: Address64,
) -> Result<HashSet<String>, BanquetteError> {
    let mut stmt =
        conn.prepare_cached("SELECT key FROM states WHERE manifest_id = ?1 AND state_id = ?2")?;
    let rows = stmt.query_map(
        params![i64::from(addr.manifest_id().0), i64::from(addr.local_id())],
        |row| row.get::<_, String>(0),
    )?;

    let mut keys = HashSet::new();
    for row in rows {
        keys.insert(row?);
    }
    Ok(keys)
}

/// Inserts snapshot rows for `addr` and `snap_i64` into an active SQLite transaction.
pub(crate) fn insert_snapshot_rows(
    tx: &Transaction<'_>,
    addr: Address64,
    snap_i64: i64,
    entries: &BTreeMap<String, String>,
) -> Result<(), BanquetteError> {
    let m_id = i64::from(addr.manifest_id().0);
    let s_id = i64::from(addr.local_id());
    let mut stmt = tx.prepare_cached(
        "INSERT INTO snapshot (manifest_id, state_id, snap, key, value) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    if entries.is_empty() {
        stmt.execute(params![m_id, s_id, snap_i64, EMPTY_SNAPSHOT_SENTINEL, ""])?;
    } else {
        for (k, v) in entries {
            stmt.execute(params![m_id, s_id, snap_i64, k.as_str(), v.as_str()])?;
        }
    }
    Ok(())
}

fn take_snapshot(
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
        let prev_entries = read_snapshot_entries(conn, addr, prev_snap_i64)?.unwrap_or_default();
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
    insert_snapshot_rows(&tx, addr, new_snap_i64, &resolved)?;
    tx.commit()?;
    Ok(new_snap)
}

fn read_snapshot_entries(
    conn: &Connection,
    addr: Address64,
    snap_i64: i64,
) -> Result<Option<BTreeMap<String, String>>, BanquetteError> {
    let mut stmt = conn.prepare_cached(
        "SELECT key, value FROM snapshot WHERE manifest_id = ?1 AND state_id = ?2 AND snap = ?3",
    )?;
    let rows = stmt.query_map(
        params![
            i64::from(addr.manifest_id().0),
            i64::from(addr.local_id()),
            snap_i64
        ],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;

    let mut found = false;
    let mut map = BTreeMap::new();
    for row in rows {
        found = true;
        let (k, v) = row?;
        if k == EMPTY_SNAPSHOT_SENTINEL {
            continue;
        }
        map.insert(k, v);
    }
    Ok(found.then_some(map))
}

fn get_snapshots(
    conn: &Connection,
    addr: Address64,
    snaps: Vec<u64>,
) -> Result<Vec<SnapshotRecord>, BanquetteError> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for snap in snaps {
        if !seen.insert(snap) {
            continue;
        }
        let Ok(snap_i64) = i64::try_from(snap) else {
            continue;
        };
        if let Some(entries) = read_snapshot_entries(conn, addr, snap_i64)? {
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
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;

    let mut by_snap: BTreeMap<u64, BTreeMap<String, String>> = BTreeMap::new();
    for row in rows {
        let (snap_i64, k, v) = row?;
        let snap = u64::try_from(snap_i64).map_err(|_| {
            BanquetteError::BadRequest(format!("invalid snapshot id in db: {snap_i64}"))
        })?;
        let entries = by_snap.entry(snap).or_default();
        if k == EMPTY_SNAPSHOT_SENTINEL {
            continue;
        }
        entries.insert(k, v);
    }

    Ok(by_snap
        .into_iter()
        .map(|(snap, entries)| SnapshotRecord { snap, entries })
        .collect())
}
