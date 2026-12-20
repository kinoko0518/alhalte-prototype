//! Append-only channel log operations and SQLite persistence for `banquette`.

use carte::config::BanquetteConfig;
use carte::{Address64, Entropy, Head96, UserId};
use rusqlite::{Connection, params};

use crate::error::BanquetteError;
use crate::manifest::ResourceKind;
use crate::room::{SharedManifestCache, read_unpoisoned, with_piggyback_tx};
use crate::sse::NotifyHub;
use crate::state::StateStore;
use crate::types::{AppendResult, ChannelMessage, NotifyEvent};

/// Returns `(max_seq, total_payload_bytes)` for a channel.
fn channel_stats(conn: &Connection, addr: Address64) -> Result<(u32, u64), BanquetteError> {
    let (max_seq_i64, total_bytes_i64): (i64, i64) = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0), COALESCE(SUM(LENGTH(CAST(payload AS BLOB))), 0)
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
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Vec<u8>>(2)?,
                row.get::<_, Vec<u8>>(3)?,
                row.get::<_, String>(4)?,
            ))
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn op_append(
    conn: &mut Connection,
    config: &BanquetteConfig,
    cache: &SharedManifestCache,
    states: &mut StateStore,
    sse: &NotifyHub,
    user: Option<UserId>,
    addr: Address64,
    payload: String,
) -> Result<AppendResult, BanquetteError> {
    {
        let guard = read_unpoisoned(cache);
        guard.require_r_auth(user, true)?;
        if guard.total_channels() > config.channel.channel_limit {
            return Err(BanquetteError::LimitExceeded(format!(
                "total room channels {} exceeds channel-limit {}",
                guard.total_channels(),
                config.channel.channel_limit
            )));
        }
        guard.require_resource_auth(user, addr, ResourceKind::Channel, true, true)?;
    }

    let append_limit = config.channel.append_size_limit_bytes();
    if payload.len() > append_limit {
        return Err(BanquetteError::LimitExceeded(format!(
            "payload size {} exceeds append-size-limit {append_limit}",
            payload.len()
        )));
    }

    let (max_seq, current_bytes) = channel_stats(conn, addr)?;
    let channel_limit_bytes = config.channel.channel_size_limit_bytes() as u64;
    let new_total_bytes = current_bytes.saturating_add(payload.len() as u64);
    if new_total_bytes > channel_limit_bytes {
        return Err(BanquetteError::LimitExceeded(format!(
            "channel {addr} size {new_total_bytes} exceeds channel-size-limit {channel_limit_bytes}"
        )));
    }

    let seq = max_seq
        .checked_add(1)
        .ok_or_else(|| BanquetteError::LimitExceeded("channel seq overflow".into()))?;
    let entropy = Entropy::random()?;
    let timestamp = jiff::Timestamp::now().as_second();
    let account_blob: &[u8] = match user {
        Some(ref uid) => uid.as_bytes().as_slice(),
        None => &[],
    };

    with_piggyback_tx(conn, states.dirty_mut(), |tx| {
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
                payload.as_str(),
            ],
        )?;
        Ok(())
    })?;

    let head = Head96::new(addr.manifest_id(), addr.local_id(), seq);
    sse.publish(NotifyEvent::ChannelHead {
        channel: addr,
        head,
    });

    Ok(AppendResult {
        head,
        seq,
        timestamp,
        entropy,
    })
}

pub(crate) fn op_catchup(
    conn: &Connection,
    cache: &SharedManifestCache,
    user: Option<UserId>,
    addr: Address64,
    after_seq: u32,
) -> Result<Vec<ChannelMessage>, BanquetteError> {
    read_unpoisoned(cache).require_resource_auth(
        user,
        addr,
        ResourceKind::Channel,
        false,
        false,
    )?;
    catchup_messages(conn, addr, after_seq)
}
