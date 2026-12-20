use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read};
use std::time::Duration;

use banquette::{
    BanquetteError, BanquetteHandle, ImportRoomReport, NotifyEvent, RoomGcReport, gc_room_db,
    import_room_zip,
};
use carte::config::{BanquetteConfig, ChannelConfig, ManifestConfig, StateConfig};
use carte::{Address64, ManifestId, RoomId, UserId};
use rusqlite::Connection;
use tempfile::TempDir;
use zip::{CompressionMethod, ZipArchive};

fn uid(b: u8) -> UserId {
    UserId::from_raw([b; 16])
}

fn rid(b: u8) -> RoomId {
    RoomId::from_raw([0, 0, 0, 0, 0, 0, 0, b])
}

fn make_root_manifest(
    gm: UserId,
    pl: UserId,
    spectator: UserId,
    omni_spectator: UserId,
    default_r_auth: u8,
) -> String {
    format!(
        r#"[room.auth]
default = 0b{default_r_auth:04b}
"{gm}" = 0b0111
"{pl}" = 0b0110
"{spectator}" = 0b0110
"{omni}" = 0b0100

[room.postmask]
default = 0b00001111
"{gm}" = 0b11111111
"{pl}" = 0b00001111
"{spectator}" = 0b00000100
"{omni}" = 0b01000100
"#,
        gm = gm.to_hex(),
        pl = pl.to_hex(),
        spectator = spectator.to_hex(),
        omni = omni_spectator.to_hex(),
    )
}

#[tokio::test]
async fn manifest_0_init_wal_and_reopen_preserves_existing() {
    // spec: ARCHITECTURE.md#banquette SQLite WAL + FULL + manifest 0 init
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);
    let room = rid(10);

    let handle =
        BanquetteHandle::spawn(room, db_path.clone(), BanquetteConfig::default(), Some(gm))
            .unwrap();
    let incrn1 = handle.incrn();
    let t0 = handle.last_activity();

    let list = handle.manifest_list(Some(gm)).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].manifest_id, ManifestId::ROOT);
    assert!(list[0].body.contains(&gm.to_hex()));
    assert!(handle.last_activity() >= t0);

    handle.shutdown().await.unwrap();

    // Check WAL & synchronous = FULL on SQLite
    {
        let conn = Connection::open(&db_path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let sync_val: i64 = conn
            .query_row("PRAGMA synchronous", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sync_val, 2); // FULL = 2
    }

    // Reopen with creator = None preserves existing manifest 0 and assigns new incrn
    let other = uid(99);
    let handle2 = BanquetteHandle::spawn(
        room,
        db_path,
        BanquetteConfig::default(),
        Some(other), // ignored because manifests table is non-empty
    )
    .unwrap();
    assert_ne!(handle2.incrn(), incrn1);
    let list2 = handle2.manifest_list(Some(gm)).await.unwrap();
    assert_eq!(list2.len(), 1);
    assert!(list2[0].body.contains(&gm.to_hex()));
    assert!(!list2[0].body.contains(&other.to_hex()));
    handle2.shutdown().await.unwrap();
}

#[tokio::test]
async fn manifest_new_assigns_id_creator_ownership_and_limits() {
    // spec: ARCHITECTURE.md#banquette manifest/new
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);
    let pl = uid(2);

    let config = BanquetteConfig {
        manifest: ManifestConfig { size_limit: 1 }, // 1 KiB
        channel: ChannelConfig {
            channel_limit: 2,
            ..ChannelConfig::default()
        },
        ..BanquetteConfig::default()
    };

    let handle = BanquetteHandle::spawn(rid(11), db_path, config, Some(gm)).unwrap();

    // PL creates manifest without explicitly listing self in [meta.auth]
    let m1_toml = r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100

[[channel]]
binding = "argenterie.scene.log.main"
ptr = 1

[channel.auth]
default = 0b0110
"#;
    let m1_id = handle
        .manifest_new(Some(pl), m1_toml.to_string())
        .await
        .unwrap();
    assert_eq!(m1_id, ManifestId(1));

    // PL now owns manifest 1 and can update it via manifest_set
    let m1_updated = format!(
        r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100
"{pl}" = 0b0111

[[channel]]
binding = "argenterie.scene.log.main"
ptr = 1

[channel.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.sub"
ptr = 2

[channel.auth]
default = 0b0110
"#,
        pl = pl.to_hex()
    );
    handle
        .manifest_set(Some(pl), m1_id, m1_updated)
        .await
        .unwrap();

    // Exceeding channel_limit (currently 2, adding 1 more -> 3 > 2) fails
    let m2_over_channels = r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.extra"
ptr = 1

[channel.auth]
default = 0b0110
"#;
    let err = handle
        .manifest_new(Some(gm), m2_over_channels.to_string())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Exceeding manifest size_limit (1 KiB) fails
    let big_body = format!(
        "[meta]\nscheme = \"{}\"\n[meta.auth]\ndefault = 0b0110\n",
        "a".repeat(2048)
    );
    let err = handle.manifest_new(Some(gm), big_body).await.unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Including [room] in manifest/new is rejected as BadRequest
    let with_room = r#"[room.auth]
default = 0b0111
[room.postmask]
default = 0b00001111
[meta]
scheme = "bad"
[meta.auth]
default = 0b0110
"#;
    let err = handle
        .manifest_new(Some(gm), with_room.to_string())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::BadRequest(_)));

    handle.shutdown().await.unwrap();
}

#[tokio::test]
async fn manifest_set_rejects_escalation_ownerless_nonexistent_and_unauthorized() {
    // spec: ARCHITECTURE.md#banquette manifest/set
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);
    let pl = uid(2);

    let handle =
        BanquetteHandle::spawn(rid(12), db_path, BanquetteConfig::default(), Some(gm)).unwrap();

    let m1_toml = format!(
        r#"[meta]
scheme = "argenterie.character"

[meta.auth]
default = 0b0100
"{gm}" = 0b0111
"#
    );
    let m1 = handle
        .manifest_new(Some(gm), m1_toml.clone())
        .await
        .unwrap();

    // Nonexistent target -> BadRequest (400)
    let err = handle
        .manifest_set(Some(gm), ManifestId(99), m1_toml.clone())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::BadRequest(_)));

    // PL lacks r-auth ownership on manifest 0 -> Forbidden
    let err = handle
        .manifest_set(
            Some(pl),
            ManifestId::ROOT,
            "[room.auth]\ndefault = 0b0111\n[room.postmask]\ndefault = 0b00001111\n".into(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::Forbidden));

    // GM tries to remove all owners from manifest 0 -> BadRequest (400)
    let ownerless_root = r#"[room.auth]
default = 0b0110

[room.postmask]
default = 0b00001111
"#;
    let err = handle
        .manifest_set(Some(gm), ManifestId::ROOT, ownerless_root.into())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::BadRequest(_)));

    // PL lacks c-auth ownership on manifest 1 -> Forbidden
    let err = handle
        .manifest_set(Some(pl), m1, m1_toml.clone())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::Forbidden));

    // GM tries to put [room] inside manifest 1 -> BadRequest (400)
    let escalated = format!(
        "{m1_toml}\n[room.auth]\ndefault = 0b0111\n[room.postmask]\ndefault = 0b00001111\n"
    );
    let err = handle
        .manifest_set(Some(gm), m1, escalated)
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::BadRequest(_)));

    // Duplicate ptr in manifest -> BadRequest (400)
    let dup_ptr = r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0111
[[state]]
binding = "a"
ptr = 10
[state.auth]
default = 0b0110
[[state]]
binding = "b"
ptr = 10
[state.auth]
default = 0b0110
"#
    .to_string();
    let err = handle
        .manifest_set(Some(gm), m1, dup_ptr)
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::BadRequest(_)));

    // Nothing was mutated: manifest 1 still matches original m1_toml
    let list = handle.manifest_list(Some(gm)).await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].body, m1_toml);

    handle.shutdown().await.unwrap();
}

#[tokio::test]
async fn auth_roles_r_auth_c_auth_and_postmask_matrix() {
    // spec: ARCHITECTURE.md#権限モデル（r-auth / c-auth / postmask）
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);
    let pl = uid(2);
    let spectator = uid(3);
    let omni = uid(4);

    let handle =
        BanquetteHandle::spawn(rid(13), db_path, BanquetteConfig::default(), Some(gm)).unwrap();

    // Unauthenticated default has r-auth = 0b0000 (cannot even read)
    let root_body = make_root_manifest(gm, pl, spectator, omni, 0b0000);
    handle
        .manifest_set(Some(gm), ManifestId::ROOT, root_body)
        .await
        .unwrap();

    // Create manifest 1 with:
    // - [meta.auth]: default = 0b0000, pl = 0b0100 (GM denied in c-auth, PL can read, omni denied in c-auth)
    // - channel 1 (public): default = 0b0110
    // - channel 2 (secret): default = 0b0000
    // - state 3 (public): default = 0b0110
    // - state 4 (secret): default = 0b0000
    let m1_body = format!(
        r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0000
"{gm}" = 0b0000
"{pl}" = 0b0100

[[channel]]
binding = "public.log"
ptr = 1
[channel.auth]
default = 0b0110

[[channel]]
binding = "secret.log"
ptr = 2
[channel.auth]
default = 0b0000

[[state]]
binding = "public.state"
ptr = 3
[state.auth]
default = 0b0110

[[state]]
binding = "secret.state"
ptr = 4
[state.auth]
default = 0b0000
"#
    );
    let m1 = handle.manifest_new(Some(gm), m1_body).await.unwrap();

    let pub_ch = Address64::new(m1, 1);
    let sec_ch = Address64::new(m1, 2);
    let pub_st = Address64::new(m1, 3);
    let sec_st = Address64::new(m1, 4);

    // Unauthenticated (None) has r-auth = 0b0000 -> Forbidden everywhere
    assert!(matches!(
        handle.manifest_list(None).await.unwrap_err(),
        BanquetteError::Forbidden
    ));
    assert!(matches!(
        handle.channel_catchup(None, pub_ch, 0).await.unwrap_err(),
        BanquetteError::Forbidden
    ));

    // GM has postmask 0b1111_1111 -> overrides c-auth=0b0000 and can read/write secret resources & manifest 1
    assert_eq!(handle.manifest_list(Some(gm)).await.unwrap().len(), 2);
    handle
        .channel_append(Some(gm), sec_ch, "gm secret".into())
        .await
        .unwrap();
    let mut gm_set = BTreeMap::new();
    gm_set.insert("hp".into(), "99".into());
    handle
        .state_mutate(Some(gm), sec_st, gm_set, vec![])
        .await
        .unwrap();

    // PL has postmask 0b0000_1111 -> can read/write public, forbidden on secret
    handle
        .channel_append(Some(pl), pub_ch, "pl public".into())
        .await
        .unwrap();
    assert!(matches!(
        handle
            .channel_append(Some(pl), sec_ch, "nope".into())
            .await
            .unwrap_err(),
        BanquetteError::Forbidden
    ));
    assert!(matches!(
        handle
            .channel_catchup(Some(pl), sec_ch, 0)
            .await
            .unwrap_err(),
        BanquetteError::Forbidden
    ));
    assert!(matches!(
        handle.state_read(Some(pl), sec_st).await.unwrap_err(),
        BanquetteError::Forbidden
    ));

    // Spectator has r-auth=0b0110, postmask=0b0000_0100 -> can read public, cannot write public, cannot read secret
    assert_eq!(
        handle
            .channel_catchup(Some(spectator), pub_ch, 0)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(matches!(
        handle
            .channel_append(Some(spectator), pub_ch, "fail".into())
            .await
            .unwrap_err(),
        BanquetteError::Forbidden
    ));
    assert!(matches!(
        handle
            .channel_catchup(Some(spectator), sec_ch, 0)
            .await
            .unwrap_err(),
        BanquetteError::Forbidden
    ));

    // Omniscient Spectator has r-auth=0b0100, postmask=0b0100_0100 -> CAN read secret channel/state/manifest, CANNOT write
    assert_eq!(handle.manifest_list(Some(omni)).await.unwrap().len(), 2);
    assert_eq!(
        handle
            .channel_catchup(Some(omni), sec_ch, 0)
            .await
            .unwrap()
            .len(),
        1
    );
    let sec_state = handle.state_read(Some(omni), sec_st).await.unwrap();
    assert_eq!(sec_state.entries.get("hp").unwrap(), "99");
    assert!(matches!(
        handle
            .channel_append(Some(omni), pub_ch, "fail".into())
            .await
            .unwrap_err(),
        BanquetteError::Forbidden
    ));
    assert!(matches!(
        handle
            .state_mutate(Some(omni), pub_st, BTreeMap::new(), vec![])
            .await
            .unwrap_err(),
        BanquetteError::Forbidden
    ));

    handle.shutdown().await.unwrap();
}

#[tokio::test]
async fn channel_append_catchup_limits_and_piggyback_flush() {
    // spec: ARCHITECTURE.md#banquette channel + piggyback flush
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);

    let config = BanquetteConfig {
        channel: ChannelConfig {
            append_size_limit: 1,  // 1 KiB
            channel_size_limit: 2, // 2 KiB
            channel_limit: 16,
        },
        state: StateConfig {
            flush_duration: 600_000, // very long so timer won't fire during test
            dirty_buffer: 100,
            ..StateConfig::default()
        },
        ..BanquetteConfig::default()
    };

    let handle = BanquetteHandle::spawn(rid(14), db_path.clone(), config, Some(gm)).unwrap();

    // Allow unauthenticated append/read via root default = 0b0110
    let m1 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
[[channel]]
binding = "log"
ptr = 1
[channel.auth]
default = 0b0110
[[state]]
binding = "tabletop"
ptr = 2
[state.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();

    let ch = Address64::new(m1, 1);
    let st = Address64::new(m1, 2);

    // Mutate state (stays in dirty buffer, not yet in SQLite)
    let mut set = BTreeMap::new();
    set.insert("token".into(), "goblin".into());
    handle
        .state_mutate(Some(gm), st, set, vec![])
        .await
        .unwrap();

    {
        let conn = Connection::open(&db_path).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM states", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "state should still be buffered before piggyback");
    }

    // Append message (unauthenticated None -> account_id = None, plus piggyback flush!)
    let r1 = handle
        .channel_append(None, ch, "a".repeat(1024))
        .await
        .unwrap();
    assert_eq!(r1.seq, 1);
    assert_eq!(r1.head.seq, 1);

    // Verify dirty state was flushed via piggyback in SQLite!
    {
        let conn = Connection::open(&db_path).unwrap();
        let val: String = conn
            .query_row(
                "SELECT value FROM states WHERE manifest_id = 1 AND state_id = 2 AND key = ?1",
                ["token"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(val, "goblin");
    }

    // Append second message as GM (total 2048 bytes == 2 KiB limit)
    let r2 = handle
        .channel_append(Some(gm), ch, "b".repeat(1024))
        .await
        .unwrap();
    assert_eq!(r2.seq, 2);
    assert_ne!(r1.entropy, r2.entropy);

    // Append exceeds append_size_limit (1025 > 1024)
    let err = handle
        .channel_append(Some(gm), ch, "c".repeat(1025))
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Append exceeds channel_size_limit (2048 + 1 > 2048)
    let err = handle
        .channel_append(Some(gm), ch, "c".into())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Catchup after=0 and after=1
    let all = handle.channel_catchup(None, ch, 0).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].account_id, None);
    assert_eq!(all[1].account_id, Some(gm));

    let tail = handle.channel_catchup(None, ch, 1).await.unwrap();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0].seq, 2);
    assert_eq!(tail[0].payload, "b".repeat(1024));

    handle.shutdown().await.unwrap();
}

#[tokio::test]
async fn state_dirty_buffer_periodic_flush_limits_and_shutdown_flush() {
    // spec: ARCHITECTURE.md#banquette state
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);

    let config = BanquetteConfig {
        state: StateConfig {
            flush_duration: 100, // 100ms for periodic flush test
            kv_limit: 3,
            delta_size_limit: 1, // 1 KiB
            snapshot_limit: 10,
            dirty_buffer: 3,
        },
        ..BanquetteConfig::default()
    };

    let handle = BanquetteHandle::spawn(rid(15), db_path.clone(), config, Some(gm)).unwrap();
    let m1 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
[[state]]
binding = "tabletop"
ptr = 1
[state.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();
    let st = Address64::new(m1, 1);

    // 2 dirty entries (< dirty_buffer=3) stay in memory initially
    let mut set1 = BTreeMap::new();
    set1.insert("k1".into(), "v1".into());
    set1.insert("k2".into(), "v2".into());
    let m_res1 = handle
        .state_mutate(Some(gm), st, set1, vec![])
        .await
        .unwrap();
    assert_eq!(m_res1.incrn, handle.incrn());
    assert_eq!(m_res1.seq, 1);

    // Read merges dirty buffer transparently
    let r1 = handle.state_read(Some(gm), st).await.unwrap();
    assert_eq!(r1.seq, 1);
    assert_eq!(r1.entries.len(), 2);

    // Wait for periodic flush_duration (100ms) -> persisted to SQLite
    tokio::time::sleep(Duration::from_millis(220)).await;
    {
        let conn = Connection::open(&db_path).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM states", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }

    // Exceeding delta_size_limit (1 KiB) fails
    let mut big_set = BTreeMap::new();
    big_set.insert("big".into(), "x".repeat(1025));
    let err = handle
        .state_mutate(Some(gm), st, big_set, vec![])
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Adding 2 more keys when 2 already exist -> 4 > kv_limit(3) fails
    let mut over_kv = BTreeMap::new();
    over_kv.insert("k3".into(), "v3".into());
    over_kv.insert("k4".into(), "v4".into());
    let err = handle
        .state_mutate(Some(gm), st, over_kv, vec![])
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Delete k1 while adding k3 & k4 -> 3 <= kv_limit(3) succeeds!
    // Also total dirty entries = 3 (k1=None, k3=Some, k4=Some) >= dirty_buffer(3) -> flushes immediately!
    let mut swap_set = BTreeMap::new();
    swap_set.insert("k3".into(), "v3".into());
    swap_set.insert("k4".into(), "v4".into());
    let m_res2 = handle
        .state_mutate(Some(gm), st, swap_set, vec!["k1".into()])
        .await
        .unwrap();
    assert_eq!(m_res2.seq, 2);

    {
        let conn = Connection::open(&db_path).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM states", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 3);
    }

    // One more buffered mutation flushed by shutdown()
    let mut final_set = BTreeMap::new();
    final_set.insert("k2".into(), "v2_updated".into());
    handle
        .state_mutate(Some(gm), st, final_set, vec![])
        .await
        .unwrap();
    handle.shutdown().await.unwrap();

    // After shutdown, handle returns Closed
    assert!(matches!(
        handle.state_read(Some(gm), st).await.unwrap_err(),
        BanquetteError::Closed
    ));

    // Verify shutdown flushed k2_updated
    let conn = Connection::open(&db_path).unwrap();
    let v: String = conn
        .query_row(
            "SELECT value FROM states WHERE manifest_id = 1 AND state_id = 1 AND key = ?1",
            ["k2"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(v, "v2_updated");
}

#[tokio::test]
async fn state_snapshot_take_dedup_get_and_limit() {
    // spec: ARCHITECTURE.md#banquette state/snapshot
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);

    let config = BanquetteConfig {
        state: StateConfig {
            snapshot_limit: 3,
            dirty_buffer: 100,
            flush_duration: 600_000,
            ..StateConfig::default()
        },
        ..BanquetteConfig::default()
    };

    let handle = BanquetteHandle::spawn(rid(16), db_path, config, Some(gm)).unwrap();
    let m1 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
[[state]]
binding = "char"
ptr = 1
[state.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();
    let st = Address64::new(m1, 1);

    // Empty snapshot (no keys exist yet) -> snap 1, dedup -> snap 1
    let s_empty_1 = handle
        .state_snapshot_take(Some(gm), st, vec!["missing".into()])
        .await
        .unwrap();
    assert_eq!(s_empty_1, 1);
    let s_empty_dup = handle
        .state_snapshot_take(Some(gm), st, vec!["missing".into()])
        .await
        .unwrap();
    assert_eq!(s_empty_dup, 1);

    // Mutate without flushing first -> snapshot_take flushes target state first
    let mut set = BTreeMap::new();
    set.insert("hp".into(), "12".into());
    set.insert("mp".into(), "8".into());
    handle
        .state_mutate(Some(gm), st, set, vec![])
        .await
        .unwrap();

    // Taking snapshot of ["hp"] -> snap 2
    let s2 = handle
        .state_snapshot_take(Some(gm), st, vec!["hp".into(), "hp".into()])
        .await
        .unwrap();
    assert_eq!(s2, 2);

    // Mutate "mp" only -> taking snapshot of ["hp"] deduplicates to snap 2!
    let mut set_mp = BTreeMap::new();
    set_mp.insert("mp".into(), "4".into());
    handle
        .state_mutate(Some(gm), st, set_mp, vec![])
        .await
        .unwrap();
    let s2_dup = handle
        .state_snapshot_take(Some(gm), st, vec!["hp".into()])
        .await
        .unwrap();
    assert_eq!(s2_dup, 2);

    // Taking snapshot of ["hp", "mp"] -> snap 3
    let s3 = handle
        .state_snapshot_take(Some(gm), st, vec!["mp".into(), "hp".into()])
        .await
        .unwrap();
    assert_eq!(s3, 3);

    // Snapshot limit = 3 reached -> changing hp and taking another snapshot fails
    let mut set_hp = BTreeMap::new();
    set_hp.insert("hp".into(), "1".into());
    handle
        .state_mutate(Some(gm), st, set_hp, vec![])
        .await
        .unwrap();
    let err = handle
        .state_snapshot_take(Some(gm), st, vec!["hp".into()])
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::LimitExceeded(_)));

    // Snapshot get retrieves [1, 2, 3, 999(nonexistent skipped)]
    let snaps = handle
        .state_snapshot_get(Some(gm), st, vec![1, 2, 3, 999])
        .await
        .unwrap();
    assert_eq!(snaps.len(), 3);
    assert!(snaps[0].entries.is_empty());
    assert_eq!(snaps[1].entries.get("hp").unwrap(), "12");
    assert_eq!(snaps[1].entries.len(), 1);
    assert_eq!(snaps[2].entries.get("hp").unwrap(), "12");
    assert_eq!(snaps[2].entries.get("mp").unwrap(), "4");

    handle.shutdown().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn backup_uncompressed_zip_permissions_and_rate_limit() {
    // spec: ARCHITECTURE.md#banquette backup
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);
    let pl = uid(2);

    let config = BanquetteConfig {
        backup_request_per_hour: 2,
        state: StateConfig {
            dirty_buffer: 100,
            flush_duration: 600_000,
            ..StateConfig::default()
        },
        ..BanquetteConfig::default()
    };

    let handle = BanquetteHandle::spawn(rid(17), db_path, config, Some(gm)).unwrap();
    handle
        .manifest_set(
            Some(gm),
            ManifestId::ROOT,
            format!(
                r#"[room.auth]
default = 0b0000
"{gm}" = 0b0111
"{pl}" = 0b0110

[room.postmask]
default = 0b00001111
"{gm}" = 0b11111111
"{pl}" = 0b00001111
"#,
                gm = gm.to_hex(),
                pl = pl.to_hex(),
            ),
        )
        .await
        .unwrap();

    // Public manifest 1 (visible to PL) with channel 1 (visible) and channel 2 (secret),
    // state 1 (visible) and state 2 (secret)
    let m1 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0100
[[channel]]
binding = "pub.log"
ptr = 1
[channel.auth]
default = 0b0110
[[channel]]
binding = "sec.log"
ptr = 2
[channel.auth]
default = 0b0000
[[state]]
binding = "pub.st"
ptr = 1
[state.auth]
default = 0b0110
[[state]]
binding = "sec.st"
ptr = 2
[state.auth]
default = 0b0000
"#
            .into(),
        )
        .await
        .unwrap();

    // Secret manifest 2 (invisible to PL)
    let _m2 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.secret"
[meta.auth]
default = 0b0000
"#
            .into(),
        )
        .await
        .unwrap();

    // Post as PL in pub channel, as GM in secret channel
    handle
        .channel_append(Some(pl), Address64::new(m1, 1), "hello".into())
        .await
        .unwrap();
    handle
        .channel_append(Some(gm), Address64::new(m1, 2), "secret".into())
        .await
        .unwrap();

    // Mutate pub state (buffered dirty)
    let mut set = BTreeMap::new();
    set.insert("scene".into(), "tavern".into());
    handle
        .state_mutate(Some(gm), Address64::new(m1, 1), set, vec![])
        .await
        .unwrap();

    // Members list includes both GM and PL, while backup account.toml only emits authors
    // who posted in channels readable by PL (not GM who posted only in secret channel).
    let room_members = handle.members(Some(pl)).await.unwrap();
    assert!(room_members.iter().any(|m| m.user_id == pl));
    assert!(room_members.iter().any(|m| m.user_id == gm));

    let mut names = BTreeMap::new();
    names.insert(pl, "Alice".to_string());
    names.insert(gm, "GameMaster".to_string());

    let zip_bytes = handle.backup(Some(pl), names.clone()).await.unwrap();

    // Inspect ZIP
    let mut archive = ZipArchive::new(Cursor::new(&zip_bytes)).unwrap();
    let mut file_names = HashSet::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).unwrap();
        assert_eq!(f.compression(), CompressionMethod::Stored);
        let name = f.name().to_string();
        file_names.insert(name.clone());
        let mut content = String::new();
        f.read_to_string(&mut content).unwrap();

        if name == "account.toml" {
            let parsed: BTreeMap<String, String> = toml::from_str(&content).unwrap();
            assert_eq!(parsed.get(&pl.to_hex()).map(String::as_str), Some("Alice"));
            assert!(!parsed.contains_key(&gm.to_hex()));
        } else if name == format!("states/{}.toml", Address64::new(m1, 1).to_hex()) {
            assert!(content.contains("scene"));
        }
    }

    assert!(file_names.contains("manifests/00000000.toml"));
    assert!(file_names.contains("manifests/00000001.toml"));
    assert!(!file_names.contains("manifests/00000002.toml"));
    assert!(file_names.contains(&format!("channels/{}.toml", Address64::new(m1, 1).to_hex())));
    assert!(!file_names.contains(&format!("channels/{}.toml", Address64::new(m1, 2).to_hex())));
    assert!(file_names.contains(&format!("states/{}.toml", Address64::new(m1, 1).to_hex())));
    assert!(!file_names.contains(&format!("states/{}.toml", Address64::new(m1, 2).to_hex())));
    assert!(file_names.contains("account.toml"));

    // Rate limit: backup_request_per_hour = 2 -> 2nd succeeds, 3rd returns RateLimited
    let _ = handle.backup(Some(pl), names.clone()).await.unwrap();
    let err = handle.backup(Some(pl), names.clone()).await.unwrap_err();
    assert!(matches!(err, BanquetteError::RateLimited));

    // Advance 1 hour + 1 second -> rate limit window expires
    tokio::time::advance(Duration::from_secs(3601)).await;
    let _ = handle.backup(Some(pl), names).await.unwrap();

    handle.shutdown().await.unwrap();
}

#[tokio::test]
async fn notify_sse_filters_events_by_live_read_permission() {
    // spec: ARCHITECTURE.md#banquette notify
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);
    let pl = uid(2);
    let spectator = uid(3);
    let omni = uid(4);

    let handle =
        BanquetteHandle::spawn(rid(18), db_path, BanquetteConfig::default(), Some(gm)).unwrap();
    handle
        .manifest_set(
            Some(gm),
            ManifestId::ROOT,
            make_root_manifest(gm, pl, spectator, omni, 0b0000),
        )
        .await
        .unwrap();

    let m1 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0100
[[channel]]
binding = "secret"
ptr = 1
[channel.auth]
default = 0b0000
[[state]]
binding = "public"
ptr = 2
[state.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();

    let mut rx_pl = handle.subscribe_notify(Some(pl)).await.unwrap();
    let mut rx_omni = handle.subscribe_notify(Some(omni)).await.unwrap();

    // Unauthenticated cannot even subscribe
    assert!(matches!(
        handle.subscribe_notify(None).await.unwrap_err(),
        BanquetteError::Forbidden
    ));

    // 1. Append to secret channel -> omni gets it, PL skips it
    let sec_ch = Address64::new(m1, 1);
    handle
        .channel_append(Some(gm), sec_ch, "whisper".into())
        .await
        .unwrap();

    // 2. Mutate public state -> both get it
    let pub_st = Address64::new(m1, 2);
    let mut set = BTreeMap::new();
    set.insert("turn".into(), "1".into());
    handle
        .state_mutate(Some(gm), pub_st, set, vec![])
        .await
        .unwrap();

    let pl_ev0 = rx_pl.recv().await.unwrap();
    assert_eq!(pl_ev0.event_name(), "member_presence");
    assert!(matches!(
        pl_ev0,
        NotifyEvent::MemberPresence {
            user_id,
            active: true
        } if user_id == omni
    ));

    let pl_ev1 = rx_pl.recv().await.unwrap();
    assert_eq!(pl_ev1.event_name(), "state_delta");
    assert!(matches!(pl_ev1, NotifyEvent::StateDelta { state, seq: 1, .. } if state == pub_st));

    let omni_ev1 = rx_omni.recv().await.unwrap();
    assert_eq!(omni_ev1.event_name(), "channel_head");
    let omni_ev2 = rx_omni.recv().await.unwrap();
    assert_eq!(omni_ev2.event_name(), "state_delta");

    // 3. Revoke PL's r-auth read permission dynamically via manifest_set(0)
    handle
        .manifest_set(
            Some(gm),
            ManifestId::ROOT,
            format!(
                r#"[room.auth]
default = 0b0000
"{gm}" = 0b0111
"{pl}" = 0b0000
"{omni}" = 0b0100

[room.postmask]
default = 0b00001111
"{gm}" = 0b11111111
"{pl}" = 0b00001111
"{omni}" = 0b01000100
"#,
                gm = gm.to_hex(),
                pl = pl.to_hex(),
                omni = omni.to_hex(),
            ),
        )
        .await
        .unwrap();

    // 4. Mutate public state again -> omni gets StateDelta, PL does NOT!
    let mut set2 = BTreeMap::new();
    set2.insert("turn".into(), "2".into());
    handle
        .state_mutate(Some(gm), pub_st, set2, vec![])
        .await
        .unwrap();

    let omni_ev3 = rx_omni.recv().await.unwrap();
    assert_eq!(omni_ev3.event_name(), "manifest_set");
    let omni_ev4 = rx_omni.recv().await.unwrap();
    assert!(matches!(omni_ev4, NotifyEvent::StateDelta { seq: 2, .. }));

    // PL should receive nothing before shutdown closes channel
    handle.shutdown().await.unwrap();
    assert!(rx_pl.recv().await.is_none());
    assert!(rx_omni.recv().await.is_none());
}

#[tokio::test]
async fn gc_room_db_removes_orphaned_channels_states_and_snapshots() {
    // spec: ARCHITECTURE.md#bistrot alht gbgc
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("room.db");
    let gm = uid(1);

    let handle = BanquetteHandle::spawn(
        rid(19),
        db_path.clone(),
        BanquetteConfig::default(),
        Some(gm),
    )
    .unwrap();

    let m1 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
[[channel]]
binding = "old.log"
ptr = 1
[channel.auth]
default = 0b0110
[[state]]
binding = "old.st"
ptr = 2
[state.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();

    let m2 = handle
        .manifest_new(
            Some(gm),
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
[[channel]]
binding = "keep.log"
ptr = 1
[channel.auth]
default = 0b0110
[[state]]
binding = "keep.st"
ptr = 1
[state.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();

    // Populate m1 (to be orphaned) and m2 (to be kept)
    handle
        .channel_append(Some(gm), Address64::new(m1, 1), "orphan msg 1".into())
        .await
        .unwrap();
    handle
        .channel_append(Some(gm), Address64::new(m1, 1), "orphan msg 2".into())
        .await
        .unwrap();
    let mut s1 = BTreeMap::new();
    s1.insert("k1".into(), "v1".into());
    s1.insert("k2".into(), "v2".into());
    handle
        .state_mutate(Some(gm), Address64::new(m1, 2), s1, vec![])
        .await
        .unwrap();
    handle
        .state_snapshot_take(
            Some(gm),
            Address64::new(m1, 2),
            vec!["k1".into(), "k2".into()],
        )
        .await
        .unwrap();

    handle
        .channel_append(Some(gm), Address64::new(m2, 1), "keep msg".into())
        .await
        .unwrap();
    let mut s2 = BTreeMap::new();
    s2.insert("keep".into(), "yes".into());
    handle
        .state_mutate(Some(gm), Address64::new(m2, 1), s2, vec![])
        .await
        .unwrap();
    handle
        .state_snapshot_take(Some(gm), Address64::new(m2, 1), vec!["keep".into()])
        .await
        .unwrap();

    // Rotate manifest 1 so channel 1 and state 2 are no longer declared
    handle
        .manifest_set(
            Some(gm),
            m1,
            r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
[[channel]]
binding = "new.log"
ptr = 99
[channel.auth]
default = 0b0110
"#
            .into(),
        )
        .await
        .unwrap();

    handle.shutdown().await.unwrap();

    let report = gc_room_db(&db_path).unwrap();
    assert_eq!(
        report,
        RoomGcReport {
            deleted_messages: 2,
            deleted_states: 2,
            deleted_snapshots: 2,
        }
    );

    // Reopen and verify m2's data is completely intact
    let handle2 =
        BanquetteHandle::spawn(rid(19), db_path, BanquetteConfig::default(), None).unwrap();
    let msgs = handle2
        .channel_catchup(Some(gm), Address64::new(m2, 1), 0)
        .await
        .unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].payload, "keep msg");
    let st = handle2
        .state_read(Some(gm), Address64::new(m2, 1))
        .await
        .unwrap();
    assert_eq!(st.entries.get("keep").unwrap(), "yes");
    let snaps = handle2
        .state_snapshot_get(Some(gm), Address64::new(m2, 1), vec![1])
        .await
        .unwrap();
    assert_eq!(snaps.len(), 1);
    assert_eq!(snaps[0].entries.get("keep").unwrap(), "yes");
    handle2.shutdown().await.unwrap();
}

#[tokio::test]
async fn backup_snapshots_and_import_room_zip_roundtrip_and_lockout_rejection() {
    // spec: ARCHITECTURE.md#banquette backup snapshots/<16hex>.toml + import_room_zip
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let dir = TempDir::new().unwrap();
    let src_db = dir.path().join("src.db");
    let gm = uid(1);
    let pl = uid(2);

    let handle =
        BanquetteHandle::spawn(rid(20), src_db, BanquetteConfig::default(), Some(gm)).unwrap();

    let m1 = handle
        .manifest_new(
            Some(gm),
            format!(
                r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100
"{gm}" = 0b0111

[[channel]]
binding = "argenterie.scene.log.main"
ptr = 1

[channel.auth]
default = 0b0110

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1

[state.auth]
default = 0b0110
"#,
                gm = gm.to_hex()
            ),
        )
        .await
        .unwrap();

    let ch_addr = Address64::new(m1, 1);
    let st_addr = Address64::new(m1, 1);

    let msg1 = handle
        .channel_append(Some(gm), ch_addr, "hello world".into())
        .await
        .unwrap();
    let msg2 = handle
        .channel_append(Some(pl), ch_addr, "日本語メッセージ\n2行目".into())
        .await
        .unwrap();

    let mut st_set = BTreeMap::new();
    st_set.insert("title".into(), "Tavern".into());
    st_set.insert("note".into(), "霧の港町".into());
    handle
        .state_mutate(Some(gm), st_addr, st_set, vec![])
        .await
        .unwrap();

    let snap1 = handle
        .state_snapshot_take(Some(gm), st_addr, vec!["title".into(), "note".into()])
        .await
        .unwrap();
    assert_eq!(snap1, 1);
    let snap2 = handle
        .state_snapshot_take(Some(gm), st_addr, vec!["missing_key".into()])
        .await
        .unwrap();
    assert_eq!(snap2, 2);

    let mut names = BTreeMap::new();
    names.insert(gm, "GameMaster".to_string());
    names.insert(pl, "Player".to_string());
    let backup_zip = handle.backup(Some(gm), names).await.unwrap();
    handle.shutdown().await.unwrap();

    // Verify channels/*.toml & snapshots/*.toml serialize readable UTF-8 strings in backup ZIP
    {
        let mut archive = ZipArchive::new(Cursor::new(&backup_zip)).unwrap();
        let ch_path = format!("channels/{}.toml", ch_addr.to_hex());
        let mut ch_file = archive.by_name(&ch_path).unwrap();
        let mut ch_content = String::new();
        ch_file.read_to_string(&mut ch_content).unwrap();
        assert!(ch_content.contains("payload = \"hello world\""));
        drop(ch_file);

        let snap_path = format!("snapshots/{}.toml", st_addr.to_hex());
        let mut snap_file = archive.by_name(&snap_path).unwrap();
        assert_eq!(snap_file.compression(), CompressionMethod::Stored);
        let mut content = String::new();
        snap_file.read_to_string(&mut content).unwrap();
        assert!(content.contains("[[snapshots]]"));
        assert!(content.contains("title = \"Tavern\""));
        assert!(content.contains("note = \"霧の港町\""));
    }

    // Re-pack backup entries as Deflated to verify import_room_zip handles both Stored & Deflated
    let deflated_zip = {
        let mut src = ZipArchive::new(Cursor::new(&backup_zip)).unwrap();
        let mut out_buf = Vec::new();
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut out_buf));
            for i in 0..src.len() {
                let mut f = src.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut bytes = Vec::new();
                f.read_to_end(&mut bytes).unwrap();
                zw.start_file(&name, opts).unwrap();
                zw.write_all(&bytes).unwrap();
            }
            zw.finish().unwrap();
        }
        out_buf
    };

    // Import into a brand new room DB
    let dst_db = dir.path().join("imported.db");
    let report = import_room_zip(&dst_db, &BanquetteConfig::default(), gm, &deflated_zip).unwrap();
    assert_eq!(
        report,
        ImportRoomReport {
            manifests: 2,
            states: 1,
            messages: 2,
            snapshots: 2,
        }
    );

    // Spawn BanquetteHandle on imported DB and verify all contents match
    let imported =
        BanquetteHandle::spawn(rid(21), dst_db, BanquetteConfig::default(), None).unwrap();
    let manifests = imported.manifest_list(Some(gm)).await.unwrap();
    assert_eq!(manifests.len(), 2);

    let msgs = imported
        .channel_catchup(Some(gm), ch_addr, 0)
        .await
        .unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].head, msg1.head);
    assert_eq!(msgs[0].entropy, msg1.entropy);
    assert_eq!(msgs[0].payload, "hello world");
    assert_eq!(msgs[1].head, msg2.head);
    assert_eq!(msgs[1].account_id, Some(pl));
    assert_eq!(msgs[1].payload, "日本語メッセージ\n2行目");

    let st = imported.state_read(Some(gm), st_addr).await.unwrap();
    assert_eq!(st.entries.get("title").unwrap(), "Tavern");
    assert_eq!(st.entries.get("note").unwrap(), "霧の港町");

    let snaps = imported
        .state_snapshot_get(Some(gm), st_addr, vec![1, 2])
        .await
        .unwrap();
    assert_eq!(snaps.len(), 2);
    assert_eq!(snaps[0].snap, 1);
    assert_eq!(snaps[0].entries.get("title").unwrap(), "Tavern");
    assert_eq!(snaps[0].entries.get("note").unwrap(), "霧の港町");
    assert_eq!(snaps[1].snap, 2);
    assert!(snaps[1].entries.is_empty());
    imported.shutdown().await.unwrap();

    // Lockout rejection: importing as `pl` (who lacks ownership in manifest 0) fails with BadRequest
    // and does NOT leave a partial DB file behind.
    let lockout_db = dir.path().join("lockout.db");
    let err =
        import_room_zip(&lockout_db, &BanquetteConfig::default(), pl, &backup_zip).unwrap_err();
    assert!(matches!(err, BanquetteError::BadRequest(_)));
    assert!(!lockout_db.exists());
}

#[tokio::test]
async fn members_table_persists_authenticated_visitors_and_tracks_live_sse_activity() {
    // spec: banquette members tracking & active SSE presence
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("members.db");
    let gm = uid(1);
    let pl = uid(2);
    let outsider = uid(9);

    let handle = BanquetteHandle::spawn(
        rid(99),
        db_path.clone(),
        BanquetteConfig::default(),
        Some(gm),
    )
    .unwrap();

    // Creator is recorded automatically on initialization
    let initial = handle.members(Some(gm)).await.unwrap();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].user_id, gm);
    assert!(!initial[0].active);

    // Default room auth allows pl to read -> pl gets recorded on first request
    let _ = handle.manifest_list(Some(pl)).await.unwrap();
    let after_visit = handle.members(Some(gm)).await.unwrap();
    assert_eq!(after_visit.len(), 2);
    assert!(after_visit.iter().any(|m| m.user_id == pl && !m.active));

    // Live SSE connections mark member active (multi-tab refcount) and emit member_presence
    let mut rx_gm = handle.subscribe_notify(Some(gm)).await.unwrap();
    let rx1 = handle.subscribe_notify(Some(pl)).await.unwrap();
    let join_ev = rx_gm.recv().await.unwrap();
    assert!(matches!(
        join_ev,
        NotifyEvent::MemberPresence {
            user_id,
            active: true
        } if user_id == pl
    ));
    let rx2 = handle.subscribe_notify(Some(pl)).await.unwrap();
    let while_online = handle.members(Some(gm)).await.unwrap();
    assert!(while_online.iter().any(|m| m.user_id == pl && m.active));

    drop(rx1);
    let still_online = handle.members(Some(gm)).await.unwrap();
    assert!(still_online.iter().any(|m| m.user_id == pl && m.active));

    drop(rx2);
    let leave_ev = rx_gm.recv().await.unwrap();
    assert!(matches!(
        leave_ev,
        NotifyEvent::MemberPresence {
            user_id,
            active: false
        } if user_id == pl
    ));
    drop(rx_gm);
    let after_offline = handle.members(Some(gm)).await.unwrap();
    assert!(after_offline.iter().any(|m| m.user_id == pl && !m.active));

    // Lock room default to 0b0000 so outsider is forbidden and NOT recorded
    let locked_m0 = format!(
        r#"[room.auth]
default = 0b0000
"{gm_hex}" = 0b0111

[room.postmask]
default = 0b00001111
"{gm_hex}" = 0b11111111
"#,
        gm_hex = gm.to_hex()
    );
    handle
        .manifest_set(Some(gm), ManifestId::ROOT, locked_m0)
        .await
        .unwrap();
    let err = handle.manifest_list(Some(outsider)).await.unwrap_err();
    assert!(matches!(err, BanquetteError::Forbidden));

    handle.shutdown().await.unwrap();

    // Reopen DB: persisted members remain and outsider was not added
    let reopened =
        BanquetteHandle::spawn(rid(99), db_path, BanquetteConfig::default(), None).unwrap();
    let persisted = reopened.members(Some(gm)).await.unwrap();
    assert_eq!(persisted.len(), 2);
    assert!(persisted.iter().any(|m| m.user_id == gm));
    assert!(persisted.iter().any(|m| m.user_id == pl));
    assert!(!persisted.iter().any(|m| m.user_id == outsider));
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn ephemeral_broadcasts_validated_toml_with_permission_filtering_and_zero_persistence() {
    // spec: ARCHITECTURE.md / banquette ephemeral primitive
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ephemeral.db");
    let gm = uid(1);
    let pl = uid(2);

    let mut cfg = BanquetteConfig::default();
    cfg.ephemeral.payload_size_limit = 1; // 1 KiB for limit check

    let handle = BanquetteHandle::spawn(rid(100), db_path.clone(), cfg, Some(gm)).unwrap();

    let m1 = handle
        .manifest_new(
            Some(gm),
            format!(
                r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0110
"{gm}" = 0b0111

[[ephemeral]]
binding = "argenterie.scene.ephemeral"
ptr = 1
[ephemeral.auth]
default = 0b0110

[[ephemeral]]
binding = "argenterie.log.ephemeral.2"
ptr = 2
[ephemeral.auth]
default = 0b0000
"{gm}" = 0b0111
"#,
                gm = gm.to_hex()
            ),
        )
        .await
        .unwrap();

    let pub_addr = Address64::new(m1, 1);
    let sec_addr = Address64::new(m1, 2);

    let mut rx_gm = handle.subscribe_notify(Some(gm)).await.unwrap();
    let mut rx_pl = handle.subscribe_notify(Some(pl)).await.unwrap();
    // Drain PL's MemberPresence(active=true) on GM's receiver
    let _ = rx_gm.recv().await.unwrap();

    // 1. Secret ephemeral: PL cannot write (403); GM sends and only GM receives it.
    let err = handle
        .ephemeral_send(Some(pl), sec_addr, "[typing]\nactive = true\n".into())
        .await
        .unwrap_err();
    assert!(matches!(err, BanquetteError::Forbidden));

    handle
        .ephemeral_send(Some(gm), sec_addr, "[secret]\nnote = \"gm-only\"\n".into())
        .await
        .unwrap();

    // 2. Public ephemeral: PL sends and both GM and PL receive it.
    let payload = "[typing]\nchannel = \"0000000100000001\"\nactive = true\nspeaker = \"Alice\"\n";
    let res = handle
        .ephemeral_send(Some(pl), pub_addr, payload.into())
        .await
        .unwrap();
    assert!(res.timestamp > 0);

    // GM receives secret event first, then public event
    let ev_gm_1 = rx_gm.recv().await.unwrap();
    assert!(matches!(
        ev_gm_1,
        NotifyEvent::Ephemeral {
            ephemeral,
            account_id: Some(sender),
            ..
        } if ephemeral == sec_addr && sender == gm
    ));
    let ev_gm_2 = rx_gm.recv().await.unwrap();
    assert!(matches!(
        ev_gm_2,
        NotifyEvent::Ephemeral {
            ephemeral,
            account_id: Some(sender),
            payload: ref p,
            ..
        } if ephemeral == pub_addr && sender == pl && p == payload
    ));

    // PL skipped the secret event and receives ONLY the public event
    let ev_pl = rx_pl.recv().await.unwrap();
    assert!(matches!(
        ev_pl,
        NotifyEvent::Ephemeral {
            ephemeral,
            account_id: Some(sender),
            payload: ref p,
            ..
        } if ephemeral == pub_addr && sender == pl && p == payload
    ));

    // 3. Invalid TOML -> BadRequest, oversized -> LimitExceeded, unknown ptr -> NotFound
    assert!(matches!(
        handle
            .ephemeral_send(Some(pl), pub_addr, "not = [valid toml".into())
            .await
            .unwrap_err(),
        BanquetteError::BadRequest(_)
    ));
    let huge = format!("v = \"{}\"\n", "x".repeat(2048));
    assert!(matches!(
        handle
            .ephemeral_send(Some(pl), pub_addr, huge)
            .await
            .unwrap_err(),
        BanquetteError::LimitExceeded(_)
    ));
    assert!(matches!(
        handle
            .ephemeral_send(Some(pl), Address64::new(m1, 99), "ok = true\n".into())
            .await
            .unwrap_err(),
        BanquetteError::NotFound(_)
    ));

    handle.shutdown().await.unwrap();

    // 4. Verify zero persistence in SQLite tables (states/messages/snapshot untouched)
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let msg_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
        .unwrap();
    let state_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM states", [], |r| r.get(0))
        .unwrap();
    assert_eq!(msg_count, 0);
    assert_eq!(state_count, 0);
}
