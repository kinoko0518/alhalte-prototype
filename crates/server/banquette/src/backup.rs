//! Room ZIP backup export (with hourly rate limiting), atomic ZIP import, and room DB GC.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::time::Duration;

use carte::config::BanquetteConfig;
use carte::{Address64, ManifestDoc, ManifestId, UserId, is_fixed_lower_hex};
use rusqlite::{Connection, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::channel::catchup_messages;
use crate::error::BanquetteError;
use crate::manifest::load_all_manifests;
use crate::room::{SharedManifestCache, open_room_db, read_unpoisoned};
use crate::state::{StateStore, insert_snapshot_rows, read_all_snapshots, read_committed_state};
use crate::types::{
    ChannelMessage, ImportRoomReport, ManifestRecord, RoomGcReport, SnapshotRecord,
};

const BACKUP_WINDOW: Duration = Duration::from_secs(3600);
const MAX_IMPORT_ZIP_ENTRIES: usize = 65_536;

/// Sliding-window hourly rate limiter for room backup requests.
#[derive(Default)]
pub(crate) struct BackupLimiter {
    timestamps: VecDeque<tokio::time::Instant>,
}

impl BackupLimiter {
    pub(crate) fn check_and_record(&mut self, max_per_hour: u32) -> Result<(), BanquetteError> {
        let now = tokio::time::Instant::now();
        while let Some(&oldest) = self.timestamps.front() {
            if now.saturating_duration_since(oldest) >= BACKUP_WINDOW {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.timestamps.len() >= max_per_hour as usize {
            return Err(BanquetteError::RateLimited);
        }
        self.timestamps.push_back(now);
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn op_backup(
    conn: &mut Connection,
    config: &BanquetteConfig,
    cache: &SharedManifestCache,
    states: &mut StateStore,
    limiter: &mut BackupLimiter,
    user: Option<UserId>,
    account_names: BTreeMap<UserId, String>,
) -> Result<Vec<u8>, BanquetteError> {
    let (manifests, channel_addrs, state_addrs) = {
        let guard = read_unpoisoned(cache);
        let room_auth = guard.require_r_auth(user, false)?;
        let mut manifests = Vec::new();
        let mut channels = Vec::new();
        let mut states_list = Vec::new();
        for (&manifest_id, (rec, doc)) in &guard.entries {
            if guard.can_read_manifest(room_auth, user, manifest_id) {
                manifests.push(rec.clone());
            }
            for ch in &doc.channels {
                if room_auth.eval_c_auth(&ch.auth, user).can_read() {
                    channels.push(Address64::new(manifest_id, ch.ptr));
                }
            }
            for st in &doc.states {
                if room_auth.eval_c_auth(&st.auth, user).can_read() {
                    states_list.push(Address64::new(manifest_id, st.ptr));
                }
            }
        }
        (manifests, channels, states_list)
    };

    limiter.check_and_record(config.backup_request_per_hour)?;
    states.flush_all(conn)?;

    let mut channels_data = Vec::with_capacity(channel_addrs.len());
    for addr in channel_addrs {
        channels_data.push((addr, catchup_messages(conn, addr, 0)?));
    }

    let mut states_data = Vec::with_capacity(state_addrs.len());
    let mut snapshots_data = Vec::new();
    for addr in state_addrs {
        states_data.push((addr, read_committed_state(conn, addr)?));
        let snaps = read_all_snapshots(conn, addr)?;
        if !snaps.is_empty() {
            snapshots_data.push((addr, snaps));
        }
    }

    build_backup_zip(
        &manifests,
        &channels_data,
        &states_data,
        &snapshots_data,
        &account_names,
    )
}

#[derive(Serialize)]
struct ChannelBackupToml<'a> {
    address: String,
    messages: &'a [ChannelMessage],
}

#[derive(Serialize)]
struct StateBackupToml<'a> {
    address: String,
    entries: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct SnapshotBackupToml<'a> {
    snapshots: &'a [SnapshotRecord],
}

fn build_backup_zip(
    manifests: &[ManifestRecord],
    channels: &[(Address64, Vec<ChannelMessage>)],
    states: &[(Address64, BTreeMap<String, String>)],
    snapshots: &[(Address64, Vec<SnapshotRecord>)],
    account_names: &BTreeMap<UserId, String>,
) -> Result<Vec<u8>, BanquetteError> {
    let mut cursor = Cursor::new(Vec::new());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    {
        let mut zip = ZipWriter::new(&mut cursor);

        for rec in manifests {
            let path = format!("manifests/{}.toml", rec.manifest_id.to_hex());
            write_zip_bytes(&mut zip, &path, options, rec.body.as_bytes())?;
        }

        let mut posted_users: BTreeSet<UserId> = BTreeSet::new();
        for (addr, messages) in channels {
            for msg in messages {
                if let Some(uid) = msg.account_id {
                    posted_users.insert(uid);
                }
            }
            let doc = ChannelBackupToml {
                address: addr.to_hex(),
                messages,
            };
            write_zip_toml(
                &mut zip,
                &format!("channels/{}.toml", addr.to_hex()),
                options,
                &doc,
            )?;
        }

        for (addr, entries) in states {
            let doc = StateBackupToml {
                address: addr.to_hex(),
                entries,
            };
            write_zip_toml(
                &mut zip,
                &format!("states/{}.toml", addr.to_hex()),
                options,
                &doc,
            )?;
        }

        for (addr, recs) in snapshots {
            if recs.is_empty() {
                continue;
            }
            let doc = SnapshotBackupToml { snapshots: recs };
            write_zip_toml(
                &mut zip,
                &format!("snapshots/{}.toml", addr.to_hex()),
                options,
                &doc,
            )?;
        }

        // Only emit accounts that actually posted in channels readable by the requesting user,
        // preventing secret-channel author leakage even when `account_names` contains all members.
        let accounts_map: BTreeMap<String, String> = posted_users
            .into_iter()
            .map(|uid| {
                let dispname = account_names
                    .get(&uid)
                    .cloned()
                    .unwrap_or_else(|| uid.to_hex());
                (uid.to_hex(), dispname)
            })
            .collect();
        write_zip_toml(&mut zip, "account.toml", options, &accounts_map)?;

        zip.finish().map_err(zip_err_to_io)?;
    }

    Ok(cursor.into_inner())
}

fn write_zip_bytes<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    path: &str,
    options: SimpleFileOptions,
    bytes: &[u8],
) -> Result<(), BanquetteError> {
    zip.start_file(path, options).map_err(zip_err_to_io)?;
    zip.write_all(bytes)?;
    Ok(())
}

fn write_zip_toml<W: Write + std::io::Seek, T: Serialize>(
    zip: &mut ZipWriter<W>,
    path: &str,
    options: SimpleFileOptions,
    value: &T,
) -> Result<(), BanquetteError> {
    let serialized = toml::to_string(value).map_err(|e| {
        BanquetteError::BadRequest(format!("backup TOML serialization failed: {e}"))
    })?;
    write_zip_bytes(zip, path, options, serialized.as_bytes())
}

fn zip_err_to_io(err: zip::result::ZipError) -> BanquetteError {
    BanquetteError::Io(std::io::Error::other(err.to_string()))
}

// ============================================================================
// Garbage Collection & Room ZIP Import
// ============================================================================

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

/// Best-effort removes a SQLite database file along with its `-wal` and `-shm` sidecar files.
pub fn remove_sqlite_files(db_path: &Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("db-shm"));
}

#[derive(Deserialize)]
struct BackupStateFile {
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    entries: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct BackupChannelFile {
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    messages: Vec<ChannelMessage>,
}

#[derive(Deserialize)]
struct BackupSnapshotFile {
    #[serde(default)]
    snapshots: Vec<SnapshotRecord>,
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

#[allow(clippy::too_many_arguments)]
fn insert_zip_addr_entry<R: Read>(
    dest: &mut BTreeMap<Address64, (String, String)>,
    kind: &str,
    stem: &str,
    name: String,
    file: R,
    declared_size: u64,
    limit: usize,
    total_read: &mut usize,
    max_total_bytes: usize,
) -> Result<(), BanquetteError> {
    if !is_fixed_lower_hex(stem, 16) {
        return Err(BanquetteError::BadRequest(format!(
            "invalid {kind} filename '{name}'"
        )));
    }
    let addr: Address64 = stem.parse()?;
    if dest.contains_key(&addr) {
        return Err(BanquetteError::BadRequest(format!(
            "duplicate {kind} entry '{name}'"
        )));
    }
    let body = read_zip_entry_utf8(
        file,
        declared_size,
        limit,
        total_read,
        max_total_bytes,
        &name,
    )?;
    dest.insert(addr, (name, body));
    Ok(())
}

fn parse_declared_zip_toml<T: DeserializeOwned>(
    manifests: &BTreeMap<ManifestId, (String, ManifestDoc)>,
    addr: Address64,
    entry_name: &str,
    body: &str,
    kind: &str,
    is_channel: bool,
) -> Result<T, BanquetteError> {
    let (_, doc) = manifests.get(&addr.manifest_id()).ok_or_else(|| {
        BanquetteError::BadRequest(format!(
            "{kind} '{entry_name}' references undeclared manifest {}",
            addr.manifest_id()
        ))
    })?;
    let declared = if is_channel {
        doc.find_channel(addr.local_id()).is_some()
    } else {
        doc.find_state(addr.local_id()).is_some()
    };
    if !declared {
        return Err(BanquetteError::BadRequest(format!(
            "{kind} {addr} in '{entry_name}' is not declared in manifest {}",
            addr.manifest_id()
        )));
    }
    toml::from_str(body)
        .map_err(|e| BanquetteError::BadRequest(format!("invalid TOML in '{entry_name}': {e}")))
}

fn check_declared_address(
    declared: Option<&str>,
    addr: Address64,
    entry_name: &str,
    kind: &str,
) -> Result<(), BanquetteError> {
    if let Some(declared_addr) = declared
        && declared_addr != addr.to_hex()
    {
        return Err(BanquetteError::BadRequest(format!(
            "{kind} address mismatch in '{entry_name}': {declared_addr} != {addr}"
        )));
    }
    Ok(())
}

/// Imports a room backup or template ZIP archive (Stored or Deflated) into a newly created
/// per-room SQLite database at `db_path` inside a single atomic transaction.
///
/// Records `creator` and every non-empty `account_id` appearing in imported channel logs
/// into the `members` table so room membership remains the single source of truth.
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
            .and_then(|r| r.strip_suffix(".toml"))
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
            .and_then(|r| r.strip_suffix(".toml"))
        {
            let stem = stem.to_string();
            insert_zip_addr_entry(
                &mut raw_states,
                "state",
                &stem,
                name,
                file,
                declared_size,
                state_toml_limit,
                &mut total_read,
                max_total_bytes,
            )?;
        } else if let Some(stem) = name
            .strip_prefix("channels/")
            .and_then(|r| r.strip_suffix(".toml"))
        {
            let stem = stem.to_string();
            insert_zip_addr_entry(
                &mut raw_channels,
                "channel",
                &stem,
                name,
                file,
                declared_size,
                channel_toml_limit,
                &mut total_read,
                max_total_bytes,
            )?;
        } else if let Some(stem) = name
            .strip_prefix("snapshots/")
            .and_then(|r| r.strip_suffix(".toml"))
        {
            let stem = stem.to_string();
            insert_zip_addr_entry(
                &mut raw_snapshots,
                "snapshot",
                &stem,
                name,
                file,
                declared_size,
                snapshot_toml_limit,
                &mut total_read,
                max_total_bytes,
            )?;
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

    let mut parsed_states: BTreeMap<Address64, BTreeMap<String, String>> = BTreeMap::new();
    for (addr, (entry_name, body)) in raw_states {
        let parsed: BackupStateFile =
            parse_declared_zip_toml(&manifests, addr, &entry_name, &body, "state", false)?;
        check_declared_address(parsed.address.as_deref(), addr, &entry_name, "state")?;
        if parsed.entries.len() > config.state.kv_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "state {addr} key count {} exceeds kv-limit {}",
                parsed.entries.len(),
                config.state.kv_limit
            )));
        }
        parsed_states.insert(addr, parsed.entries);
    }

    let channel_size_limit = config.channel.channel_size_limit_bytes();
    let mut parsed_channels: BTreeMap<Address64, Vec<ChannelMessage>> = BTreeMap::new();
    let mut total_messages: usize = 0;
    let mut imported_members: BTreeSet<UserId> = BTreeSet::from([creator]);
    for (addr, (entry_name, body)) in raw_channels {
        let parsed: BackupChannelFile =
            parse_declared_zip_toml(&manifests, addr, &entry_name, &body, "channel", true)?;
        check_declared_address(parsed.address.as_deref(), addr, &entry_name, "channel")?;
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
            if let Some(uid) = msg.account_id {
                imported_members.insert(uid);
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
        let parsed: BackupSnapshotFile =
            parse_declared_zip_toml(&manifests, addr, &entry_name, &body, "snapshot", false)?;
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
            recs.push(item);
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
                    s_stmt.execute(params![m_id, s_id, k.as_str(), v.as_str()])?;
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
                        msg.payload.as_str(),
                    ])?;
                }
            }
        }

        for (&addr, recs) in &parsed_snapshots {
            for rec in recs {
                let snap_i64 = i64::try_from(rec.snap).map_err(|_| {
                    BanquetteError::BadRequest(format!("snapshot id {} out of range", rec.snap))
                })?;
                insert_snapshot_rows(&tx, addr, snap_i64, &rec.entries)?;
            }
        }

        {
            let mut mem_stmt =
                tx.prepare_cached("INSERT OR IGNORE INTO members (account_id) VALUES (?1)")?;
            for uid in &imported_members {
                mem_stmt.execute(params![uid.as_bytes().as_slice()])?;
            }
        }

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
