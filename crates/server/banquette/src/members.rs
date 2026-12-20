//! Room member persistence (`members` table) and live SSE presence tracking for `banquette`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex as StdMutex};

use carte::UserId;
use rusqlite::{Connection, params};

use crate::error::BanquetteError;
use crate::room::{SharedManifestCache, lock_unpoisoned, read_unpoisoned};
use crate::types::RoomMember;

pub(crate) type ActiveCounts = Arc<StdMutex<BTreeMap<UserId, usize>>>;

/// Tracks persisted authenticated room visitors and live SSE connection counts.
pub(crate) struct MemberRegistry {
    persisted: BTreeSet<UserId>,
    active_counts: ActiveCounts,
}

impl MemberRegistry {
    pub(crate) fn load(conn: &Connection) -> Result<Self, BanquetteError> {
        let mut stmt = conn.prepare("SELECT account_id FROM members")?;
        let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        let mut persisted = BTreeSet::new();
        for row in rows {
            let blob = row?;
            if let Ok(bytes) = <[u8; 16]>::try_from(blob.as_slice()) {
                persisted.insert(UserId(bytes));
            }
        }
        Ok(Self {
            persisted,
            active_counts: Arc::new(StdMutex::new(BTreeMap::new())),
        })
    }

    pub(crate) fn active_counts(&self) -> ActiveCounts {
        Arc::clone(&self.active_counts)
    }

    /// Records an authenticated visitor with room read permission into `members`.
    pub(crate) fn record_if_readable(
        &mut self,
        conn: &Connection,
        cache: &SharedManifestCache,
        user: Option<UserId>,
    ) {
        let Some(uid) = user else {
            return;
        };
        if self.persisted.contains(&uid) {
            return;
        }
        let can_read = read_unpoisoned(cache)
            .require_r_auth(Some(uid), false)
            .is_ok();
        if can_read
            && conn
                .execute(
                    "INSERT OR IGNORE INTO members (account_id) VALUES (?1)",
                    params![uid.as_bytes().as_slice()],
                )
                .is_ok()
        {
            self.persisted.insert(uid);
        }
    }

    /// Increments live SSE count for `uid`; returns `true` when transitioning `0 -> 1`.
    pub(crate) fn mark_connected(&self, uid: UserId) -> bool {
        let mut guard = lock_unpoisoned(&self.active_counts);
        let entry = guard.entry(uid).or_insert(0);
        *entry += 1;
        *entry == 1
    }

    /// Lists all recorded room members and their live SSE active state.
    pub(crate) fn list(
        &self,
        cache: &SharedManifestCache,
        user: Option<UserId>,
    ) -> Result<Vec<RoomMember>, BanquetteError> {
        read_unpoisoned(cache).require_r_auth(user, false)?;

        let active_set: BTreeSet<UserId> = lock_unpoisoned(&self.active_counts)
            .keys()
            .copied()
            .collect();

        let mut all_ids = self.persisted.clone();
        all_ids.extend(active_set.iter().copied());

        Ok(all_ids
            .into_iter()
            .map(|uid| RoomMember {
                user_id: uid,
                active: active_set.contains(&uid),
            })
            .collect())
    }
}

/// Decrements live SSE count for `uid`; returns `true` when transitioning `1 -> 0`.
pub(crate) fn mark_disconnected(active_counts: &ActiveCounts, uid: UserId) -> bool {
    let mut guard = lock_unpoisoned(active_counts);
    if let Some(count) = guard.get_mut(&uid) {
        if *count <= 1 {
            guard.remove(&uid);
            return true;
        }
        *count -= 1;
    }
    false
}
