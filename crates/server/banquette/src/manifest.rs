//! Manifest cache, authorization evaluation, and SQLite persistence for `banquette`.

use std::collections::BTreeMap;

use carte::config::BanquetteConfig;
use carte::{
    Address64, ManifestDoc, ManifestId, PermBits, RoomAuth, UserId, default_root_manifest_toml,
};
use rusqlite::{Connection, params};

use crate::error::BanquetteError;
use crate::room::{SharedManifestCache, read_unpoisoned, with_piggyback_tx, write_unpoisoned};
use crate::sse::NotifyHub;
use crate::state::StateStore;
use crate::types::{ManifestRecord, NotifyEvent};

#[derive(Clone, Copy)]
pub(crate) enum ResourceKind {
    Channel,
    State,
    Ephemeral,
}

/// In-memory cache of parsed room manifests shared with SSE receivers for live permission filtering.
#[derive(Debug, Default)]
pub(crate) struct ManifestCache {
    pub(crate) entries: BTreeMap<ManifestId, (ManifestRecord, ManifestDoc)>,
}

impl ManifestCache {
    pub(crate) fn from_loaded(loaded: Vec<(ManifestRecord, ManifestDoc)>) -> Self {
        let entries = loaded
            .into_iter()
            .map(|(rec, doc)| (rec.manifest_id, (rec, doc)))
            .collect();
        Self { entries }
    }

    pub(crate) fn room_auth(&self) -> Result<&RoomAuth, BanquetteError> {
        let (_, root_doc) = self
            .entries
            .get(&ManifestId::ROOT)
            .ok_or_else(|| BanquetteError::NotFound("root manifest 0 not found".into()))?;
        root_doc
            .room
            .as_ref()
            .map(|r| &r.auth)
            .ok_or_else(|| BanquetteError::NotFound("root manifest 0 missing [room]".into()))
    }

    pub(crate) fn require_r_auth(
        &self,
        user: Option<UserId>,
        write: bool,
    ) -> Result<&RoomAuth, BanquetteError> {
        let room_auth = self.room_auth()?;
        let perms = room_auth.eval_r_auth(user);
        let ok = if write {
            perms.can_write()
        } else {
            perms.can_read()
        };
        if !ok {
            return Err(BanquetteError::Forbidden);
        }
        Ok(room_auth)
    }

    pub(crate) fn require_resource_auth(
        &self,
        user: Option<UserId>,
        addr: Address64,
        kind: ResourceKind,
        require_r_write: bool,
        require_c_write: bool,
    ) -> Result<(), BanquetteError> {
        let room_auth = self.require_r_auth(user, require_r_write)?;
        let (_, doc) = self.entries.get(&addr.manifest_id()).ok_or_else(|| {
            BanquetteError::NotFound(format!("manifest {} not found", addr.manifest_id()))
        })?;
        let auth = match kind {
            ResourceKind::Channel => {
                &doc.find_channel(addr.local_id())
                    .ok_or_else(|| BanquetteError::NotFound(format!("channel {addr} not found")))?
                    .auth
            }
            ResourceKind::State => {
                &doc.find_state(addr.local_id())
                    .ok_or_else(|| BanquetteError::NotFound(format!("state {addr} not found")))?
                    .auth
            }
            ResourceKind::Ephemeral => {
                &doc.find_ephemeral(addr.local_id())
                    .ok_or_else(|| BanquetteError::NotFound(format!("ephemeral {addr} not found")))?
                    .auth
            }
        };
        let perms = room_auth.eval_c_auth(auth, user);
        let ok = if require_c_write {
            perms.can_write()
        } else {
            perms.can_read()
        };
        if !ok {
            return Err(BanquetteError::Forbidden);
        }
        Ok(())
    }

    pub(crate) fn can_read_manifest(
        &self,
        room_auth: &RoomAuth,
        user: Option<UserId>,
        id: ManifestId,
    ) -> bool {
        self.entries.get(&id).is_some_and(|(_, doc)| {
            doc.meta_auth()
                .map_or(id.is_root(), |m| room_auth.eval_c_auth(m, user).can_read())
        })
    }

    pub(crate) fn can_receive_notify(&self, user: Option<UserId>, event: &NotifyEvent) -> bool {
        match event {
            NotifyEvent::ChannelHead { channel, .. } => self
                .require_resource_auth(user, *channel, ResourceKind::Channel, false, false)
                .is_ok(),
            NotifyEvent::StateDelta { state, .. } => self
                .require_resource_auth(user, *state, ResourceKind::State, false, false)
                .is_ok(),
            NotifyEvent::Ephemeral { ephemeral, .. } => self
                .require_resource_auth(user, *ephemeral, ResourceKind::Ephemeral, false, false)
                .is_ok(),
            NotifyEvent::ManifestNew { manifest_id, .. }
            | NotifyEvent::ManifestSet { manifest_id, .. } => self
                .require_r_auth(user, false)
                .is_ok_and(|room_auth| self.can_read_manifest(room_auth, user, *manifest_id)),
            NotifyEvent::MemberPresence { .. } => self.require_r_auth(user, false).is_ok(),
        }
    }

    pub(crate) fn total_channels(&self) -> usize {
        self.entries
            .values()
            .map(|(_, doc)| doc.channels.len())
            .sum()
    }

    pub(crate) fn next_manifest_id(&self) -> Result<ManifestId, BanquetteError> {
        let max_id = self.entries.keys().next_back().map_or(0, |id| id.0);
        let next = max_id
            .checked_add(1)
            .ok_or_else(|| BanquetteError::LimitExceeded("manifest_id space exhausted".into()))?;
        Ok(ManifestId(next))
    }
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

/// Loads and parses all manifests ordered by `manifest_id ASC`.
pub(crate) fn load_all_manifests(
    conn: &Connection,
) -> Result<Vec<(ManifestRecord, ManifestDoc)>, BanquetteError> {
    let mut stmt = conn
        .prepare("SELECT manifest_id, timestamp, body FROM manifests ORDER BY manifest_id ASC")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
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

pub(crate) fn op_list(
    cache: &SharedManifestCache,
    user: Option<UserId>,
) -> Result<Vec<ManifestRecord>, BanquetteError> {
    let guard = read_unpoisoned(cache);
    let room_auth = guard.require_r_auth(user, false)?;
    Ok(guard
        .entries
        .iter()
        .filter(|&(&id, _)| guard.can_read_manifest(room_auth, user, id))
        .map(|(_, (rec, _))| rec.clone())
        .collect())
}

fn check_manifest_size(config: &BanquetteConfig, body: &str) -> Result<(), BanquetteError> {
    let size_limit = config.manifest.size_limit_bytes();
    if body.len() > size_limit {
        return Err(BanquetteError::LimitExceeded(format!(
            "manifest size {} exceeds limit {size_limit}",
            body.len()
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn commit_manifest(
    conn: &mut Connection,
    config: &BanquetteConfig,
    cache: &SharedManifestCache,
    states: &mut StateStore,
    sse: &NotifyHub,
    manifest_id: ManifestId,
    body: String,
    doc: ManifestDoc,
    base_channels: usize,
    is_new: bool,
) -> Result<(), BanquetteError> {
    let new_total_channels = base_channels.saturating_add(doc.channels.len());
    if new_total_channels > config.channel.channel_limit {
        return Err(BanquetteError::LimitExceeded(format!(
            "total room channels {new_total_channels} exceeds channel-limit {}",
            config.channel.channel_limit
        )));
    }

    let timestamp = jiff::Timestamp::now().as_second();
    with_piggyback_tx(conn, states.dirty_mut(), |tx| {
        if is_new {
            tx.execute(
                "INSERT INTO manifests (manifest_id, timestamp, body) VALUES (?1, ?2, ?3)",
                params![i64::from(manifest_id.0), timestamp, body.as_str()],
            )?;
        } else {
            tx.execute(
                "UPDATE manifests SET timestamp = ?1, body = ?2 WHERE manifest_id = ?3",
                params![timestamp, body.as_str(), i64::from(manifest_id.0)],
            )?;
        }
        Ok(())
    })?;

    let rec = ManifestRecord {
        manifest_id,
        timestamp,
        body,
    };
    write_unpoisoned(cache)
        .entries
        .insert(manifest_id, (rec, doc));

    let event = if is_new {
        NotifyEvent::ManifestNew {
            manifest_id,
            timestamp,
        }
    } else {
        NotifyEvent::ManifestSet {
            manifest_id,
            timestamp,
        }
    };
    sse.publish(event);
    Ok(())
}

pub(crate) fn op_new(
    conn: &mut Connection,
    config: &BanquetteConfig,
    cache: &SharedManifestCache,
    states: &mut StateStore,
    sse: &NotifyHub,
    user: Option<UserId>,
    body: String,
) -> Result<ManifestId, BanquetteError> {
    let (next_id, existing_channels) = {
        let guard = read_unpoisoned(cache);
        guard.require_r_auth(user, true)?;
        (guard.next_manifest_id()?, guard.total_channels())
    };

    check_manifest_size(config, &body)?;
    let parsed = ManifestDoc::parse(next_id, &body)
        .map_err(|e| BanquetteError::BadRequest(e.to_string()))?;

    let (final_body, final_doc) = match user {
        Some(uid)
            if !parsed
                .meta_auth()
                .and_then(|a| a.users.get(&uid))
                .is_some_and(|p| p.can_own()) =>
        {
            let injected = inject_creator_ownership(&body, uid)?;
            check_manifest_size(config, &injected)?;
            let doc = ManifestDoc::parse(next_id, &injected)
                .map_err(|e| BanquetteError::BadRequest(e.to_string()))?;
            (injected, doc)
        }
        _ => (body, parsed),
    };

    commit_manifest(
        conn,
        config,
        cache,
        states,
        sse,
        next_id,
        final_body,
        final_doc,
        existing_channels,
        true,
    )?;
    Ok(next_id)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn op_set(
    conn: &mut Connection,
    config: &BanquetteConfig,
    cache: &SharedManifestCache,
    states: &mut StateStore,
    sse: &NotifyHub,
    user: Option<UserId>,
    manifest_id: ManifestId,
    body: String,
) -> Result<(), BanquetteError> {
    let base_channels = {
        let guard = read_unpoisoned(cache);
        let room_auth = guard.room_auth()?;
        let r_auth = room_auth.eval_r_auth(user);
        if manifest_id.is_root() {
            if !r_auth.can_own() {
                return Err(BanquetteError::Forbidden);
            }
        } else if !r_auth.can_write() {
            return Err(BanquetteError::Forbidden);
        }

        let (_, old_doc) = guard.entries.get(&manifest_id).ok_or_else(|| {
            BanquetteError::BadRequest(format!("manifest {manifest_id} does not exist"))
        })?;

        if !manifest_id.is_root() {
            let meta_auth = old_doc.meta_auth().ok_or_else(|| {
                BanquetteError::BadRequest(format!("manifest {manifest_id} missing [meta.auth]"))
            })?;
            if !room_auth.eval_c_auth(meta_auth, user).can_own() {
                return Err(BanquetteError::Forbidden);
            }
        }

        guard
            .total_channels()
            .saturating_sub(old_doc.channels.len())
    };

    check_manifest_size(config, &body)?;
    let new_doc = ManifestDoc::parse(manifest_id, &body)
        .map_err(|e| BanquetteError::BadRequest(e.to_string()))?;

    commit_manifest(
        conn,
        config,
        cache,
        states,
        sse,
        manifest_id,
        body,
        new_doc,
        base_channels,
        false,
    )
}

fn inject_creator_ownership(body: &str, uid: UserId) -> Result<String, BanquetteError> {
    let mut val: toml::Value = toml::from_str(body)
        .map_err(|e| BanquetteError::BadRequest(format!("invalid TOML: {e}")))?;
    let auth = val
        .as_table_mut()
        .ok_or_else(|| BanquetteError::BadRequest("manifest root must be a table".into()))?
        .get_mut("meta")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| BanquetteError::BadRequest("missing [meta] table".into()))?
        .get_mut("auth")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| BanquetteError::BadRequest("missing [meta.auth] table".into()))?;
    auth.insert(
        uid.to_hex(),
        toml::Value::Integer(i64::from(PermBits::ALL.bits())),
    );
    toml::to_string(&val)
        .map_err(|e| BanquetteError::BadRequest(format!("failed to serialize manifest: {e}")))
}
