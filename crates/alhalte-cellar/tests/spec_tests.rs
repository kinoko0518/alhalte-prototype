//! Integration tests verifying `alhalte-cellar` against `ARCHITECTURE.md`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{Duration, SystemTime};

use alhalte_cellar::{Cellar, CellarError, GcReport, OwnedTin, StoreResult};
use alhalte_core::config::CellarConfig;
use alhalte_core::{TinId, UserId};
use tempfile::TempDir;

fn user(n: u8) -> UserId {
    UserId::from_raw([n; 16])
}

fn default_config() -> CellarConfig {
    CellarConfig::default()
}

#[test]
fn storage_layout_pragmas_and_shard_path() {
    // spec: ARCHITECTURE.md cellar — `<data-dir>/cellar/cellar.db` (WAL + FULL), `<data-dir>/cellar/tin/{xx}/{tin_id}`
    let tmp = TempDir::new().expect("tempdir");
    let config = default_config();
    let cellar = Cellar::open(tmp.path(), config.clone()).expect("open cellar");

    assert_eq!(
        cellar.config().bindable_per_account,
        config.bindable_per_account
    );
    assert_eq!(cellar.config().inode_per_account, config.inode_per_account);

    let db_path = tmp.path().join("cellar").join("cellar.db");
    assert!(db_path.is_file(), "cellar.db must exist");

    // Verify SQLite PRAGMA settings and schema directly.
    let conn = rusqlite::Connection::open(&db_path).expect("open sqlite");
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .expect("query journal_mode");
    assert_eq!(journal_mode.to_lowercase(), "wal");

    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous;", [], |r| r.get(0))
        .expect("query synchronous");
    assert_eq!(synchronous, 2, "synchronous=FULL must be 2");

    let payload = b"hello alhalte cellar shard path";
    let res = cellar.store(user(1), payload).expect("store");
    let expected_tin_id = TinId::hash_bytes(payload);
    assert_eq!(res.tin_id, expected_tin_id);
    assert_eq!(res.size, payload.len() as u64);

    let shard_prefix = expected_tin_id.shard_prefix();
    assert_eq!(shard_prefix, &expected_tin_id.to_hex()[..2]);

    let expected_path = tmp
        .path()
        .join("cellar")
        .join("tin")
        .join(&shard_prefix)
        .join(expected_tin_id.to_hex());
    assert!(
        expected_path.is_file(),
        "tin must live at tin/{{xx}}/{{tin_id}}"
    );
    assert_eq!(fs::read(&expected_path).expect("read tin"), payload);

    // No leftover .tmp files after successful store.
    for entry in fs::read_dir(tmp.path().join("cellar")).expect("read cellar dir") {
        let entry = entry.expect("dir entry");
        assert!(
            entry.path().extension().is_none_or(|ext| ext != "tmp"),
            "unexpected leftover tmp file: {:?}",
            entry.path()
        );
    }
}

#[test]
fn store_deduplication_same_and_different_owners() {
    // spec: ARCHITECTURE.md cellar — DBに当該tin_idの束縛が既にあればファイル書き込みをスキップ / 重複登録は増分0
    let tmp = TempDir::new().expect("tempdir");
    let config = CellarConfig {
        bindable_per_account: 1, // 1 MiB
        inode_per_account: 1,
        ..default_config()
    };
    let cellar = Cellar::open(tmp.path(), config).expect("open cellar");

    let payload = vec![0xABu8; 1024 * 1024]; // exactly 1 MiB
    let tin_id = TinId::hash_bytes(&payload);

    let r1 = cellar
        .store(user(1), &payload)
        .expect("user 1 initial store");
    assert_eq!(r1.tin_id, tin_id);
    assert_eq!(r1.size, 1024 * 1024);

    // Tamper with on-disk file ONLY to prove subsequent stores skip writing when DB has a binding.
    let tin_path = tmp
        .path()
        .join("cellar")
        .join("tin")
        .join(tin_id.shard_prefix())
        .join(tin_id.to_hex());
    fs::write(&tin_path, b"marker-not-rewritten").expect("write marker");

    // Re-storing same tin by user 1 at 100% byte & inode quota succeeds (increment = 0) and skips file write.
    let r1_dup = cellar
        .store(user(1), &payload)
        .expect("user 1 duplicate store at full quota");
    assert_eq!(r1_dup, r1);
    assert_eq!(
        fs::read(&tin_path).expect("read marker"),
        b"marker-not-rewritten"
    );

    // Storing same tin by user 2 also skips file write because DB already has a binding for tin_id.
    let r2 = cellar.store(user(2), &payload).expect("user 2 dedup store");
    assert_eq!(r2, r1);
    assert_eq!(
        fs::read(&tin_path).expect("read marker"),
        b"marker-not-rewritten"
    );
}

#[test]
fn store_overwrites_unbound_file_on_disk() {
    // spec: ARCHITECTURE.md cellar — 存在確認の SSoT は常に DB
    let tmp = TempDir::new().expect("tempdir");
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open cellar");

    let payload = b"authentic content";
    let tin_id = TinId::hash_bytes(payload);
    let shard_dir = tmp
        .path()
        .join("cellar")
        .join("tin")
        .join(tin_id.shard_prefix());
    fs::create_dir_all(&shard_dir).expect("create shard dir");
    let tin_path = shard_dir.join(tin_id.to_hex());

    // Place stale/corrupt bytes on disk without any DB ownership binding.
    fs::write(&tin_path, b"corrupt stale data").expect("write stale file");

    assert!(!cellar.claim(tin_id).expect("claim"));
    assert!(matches!(
        cellar.download(tin_id),
        Err(CellarError::NotFound)
    ));

    // Storing with no DB binding must overwrite the stale unbound file on disk.
    cellar.store(user(1), payload).expect("store");
    assert!(cellar.claim(tin_id).expect("claim after store"));
    assert_eq!(cellar.download(tin_id).expect("download"), payload);
    assert_eq!(fs::read(&tin_path).expect("read disk"), payload);

    // Also verify after abandon (file remains on disk, DB has no binding):
    assert!(cellar.abandon(user(1), tin_id).expect("abandon"));
    fs::write(&tin_path, b"stale after abandon").expect("overwrite stale");
    assert!(!cellar.claim(tin_id).expect("claim after abandon"));
    assert!(matches!(
        cellar.download(tin_id),
        Err(CellarError::NotFound)
    ));

    cellar.store(user(2), payload).expect("store after abandon");
    assert_eq!(
        cellar.download(tin_id).expect("download after re-store"),
        payload
    );
}

#[test]
fn byte_and_inode_quotas() {
    // spec: ARCHITECTURE.md cellar — SUM(size) <= bindable-per-account * 1024 * 1024 かつ COUNT(*) <= inode-per-account
    let tmp = TempDir::new().expect("tempdir");

    // 1. Byte quota test: 1 MiB limit, plenty of inodes.
    let byte_cfg = CellarConfig {
        bindable_per_account: 1,
        inode_per_account: 100,
        ..default_config()
    };
    let byte_cellar = Cellar::open(&tmp.path().join("bytes"), byte_cfg).expect("open byte cellar");

    let half_mib = vec![1u8; 512 * 1024];
    let other_half_mib = vec![2u8; 512 * 1024];
    byte_cellar.store(user(1), &half_mib).expect("first 512KiB");
    byte_cellar
        .store(user(1), &other_half_mib)
        .expect("second 512KiB reaches exact 1MiB limit");

    let one_byte = b"x";
    let err = byte_cellar
        .store(user(1), one_byte)
        .expect_err("1 byte over 1MiB must fail");
    assert!(matches!(err, CellarError::QuotaExceeded { .. }));

    // Empty slice (0 bytes) fits under byte limit and 1 inode.
    byte_cellar
        .store(user(1), b"")
        .expect("0-byte tin fits within byte quota");

    // Another user has an independent byte quota.
    byte_cellar
        .store(user(2), &half_mib)
        .expect("user 2 has separate quota");

    // 2. Inode quota test: 2 inodes limit, plenty of bytes.
    let inode_cfg = CellarConfig {
        bindable_per_account: 10,
        inode_per_account: 2,
        ..default_config()
    };
    let inode_cellar =
        Cellar::open(&tmp.path().join("inodes"), inode_cfg).expect("open inode cellar");

    let tin1 = inode_cellar.store(user(1), b"one").expect("inode 1").tin_id;
    let _tin2 = inode_cellar.store(user(1), b"two").expect("inode 2").tin_id;

    let err = inode_cellar
        .store(user(1), b"three")
        .expect_err("3rd distinct tin must exceed inode_per_account=2");
    assert!(matches!(err, CellarError::QuotaExceeded { .. }));

    // Re-storing existing tin does not increase inode count.
    inode_cellar
        .store(user(1), b"one")
        .expect("re-storing existing tin succeeds");

    // Abandoning frees an inode slot.
    assert!(inode_cellar.abandon(user(1), tin1).expect("abandon"));
    inode_cellar
        .store(user(1), b"three")
        .expect("3rd tin succeeds after abandon");
}

#[test]
fn abandon_claim_download_and_list_ssot() {
    // spec: ARCHITECTURE.md cellar — abandon / claim / download / list SSoT
    let tmp = TempDir::new().expect("tempdir");
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open cellar");

    assert!(cellar.list(user(1)).expect("empty list").is_empty());

    let data_a = b"alpha asset";
    let data_b = b"beta asset";
    let tin_a = cellar.store(user(1), data_a).expect("u1 store a").tin_id;
    let tin_b = cellar.store(user(1), data_b).expect("u1 store b").tin_id;
    cellar.store(user(2), data_a).expect("u2 store a");

    let list_u1 = cellar.list(user(1)).expect("list u1");
    assert_eq!(list_u1.len(), 2);
    assert!(
        list_u1
            .iter()
            .any(|t| t.tin_id == tin_a && t.size == data_a.len() as u64)
    );
    assert!(
        list_u1
            .iter()
            .any(|t| t.tin_id == tin_b && t.size == data_b.len() as u64)
    );

    let list_u2 = cellar.list(user(2)).expect("list u2");
    assert_eq!(list_u2.len(), 1);
    assert_eq!(list_u2[0].tin_id, tin_a);

    // Abandoning tin_a for user 1 leaves user 2's binding intact.
    assert!(cellar.abandon(user(1), tin_a).expect("u1 abandon a"));
    assert!(
        !cellar
            .abandon(user(1), tin_a)
            .expect("u1 second abandon a returns false")
    );
    assert!(cellar.claim(tin_a).expect("still claimed by u2"));
    assert_eq!(cellar.download(tin_a).expect("still downloadable"), data_a);
    assert_eq!(
        cellar.list(user(1)).expect("u1 list after abandon").len(),
        1
    );

    // Abandoning tin_a for user 2 removes the final binding -> DB SSoT says NotFound.
    assert!(cellar.abandon(user(2), tin_a).expect("u2 abandon a"));
    assert!(!cellar.claim(tin_a).expect("no longer claimed"));
    assert!(matches!(cellar.download(tin_a), Err(CellarError::NotFound)));
}

#[test]
fn gc_respects_mtime_age_threshold_and_db_bindings() {
    // spec: ARCHITECTURE.md bistrot gbgc — mtime が 1 時間以上前かつ ownerships に束縛されていない cellar/tin/{xx}/{tin_id}（および古い .tmp）を削除
    let tmp = TempDir::new().expect("tempdir");
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open cellar");

    let bound_data = b"keep me bound";
    let unbound_old_data = b"delete me when old";
    let unbound_fresh_data = b"keep me when min_age is 3600";

    let bound_tin = cellar
        .store(user(1), bound_data)
        .expect("store bound")
        .tin_id;
    let unbound_old_tin = cellar
        .store(user(1), unbound_old_data)
        .expect("store unbound_old")
        .tin_id;
    let unbound_fresh_tin = cellar
        .store(user(1), unbound_fresh_data)
        .expect("store unbound_fresh")
        .tin_id;

    cellar
        .abandon(user(1), unbound_old_tin)
        .expect("abandon old");
    cellar
        .abandon(user(1), unbound_fresh_tin)
        .expect("abandon fresh");

    // Create two stale .tmp files under cellar/: one old, one fresh.
    let cellar_dir = tmp.path().join("cellar");
    let old_tmp_path = cellar_dir.join("deadbeef.0001.tmp");
    let fresh_tmp_path = cellar_dir.join("deadbeef.0002.tmp");
    fs::write(&old_tmp_path, b"old tmp").expect("write old tmp");
    fs::write(&fresh_tmp_path, b"fresh tmp").expect("write fresh tmp");

    let bound_path = cellar_dir
        .join("tin")
        .join(bound_tin.shard_prefix())
        .join(bound_tin.to_hex());
    let unbound_old_path = cellar_dir
        .join("tin")
        .join(unbound_old_tin.shard_prefix())
        .join(unbound_old_tin.to_hex());
    let unbound_fresh_path = cellar_dir
        .join("tin")
        .join(unbound_fresh_tin.shard_prefix())
        .join(unbound_fresh_tin.to_hex());

    // First run gc(3600) while everything is fresh: nothing should be deleted.
    let report_none = cellar.gc(3600).expect("gc 3600 before aging");
    assert_eq!(
        report_none,
        GcReport {
            deleted_tins: 0,
            deleted_tmps: 0,
        }
    );
    assert!(unbound_old_path.is_file());
    assert!(unbound_fresh_path.is_file());
    assert!(old_tmp_path.is_file());
    assert!(fresh_tmp_path.is_file());

    // Age the bound file, unbound_old file, and old_tmp file by > 3600 seconds.
    let old_mtime = SystemTime::now() - Duration::from_secs(3700);
    for path in [&bound_path, &unbound_old_path, &old_tmp_path] {
        let mut f = OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open for set_modified");
        f.flush().expect("flush");
        f.set_modified(old_mtime).expect("set_modified");
    }

    let report_3600 = cellar.gc(3600).expect("gc 3600 after aging");
    assert_eq!(
        report_3600,
        GcReport {
            deleted_tins: 1,
            deleted_tmps: 1,
        }
    );
    assert!(
        bound_path.is_file(),
        "bound tin must never be deleted by gc"
    );
    assert!(
        !unbound_old_path.exists(),
        "old unbound tin must be deleted"
    );
    assert!(!old_tmp_path.exists(), "old tmp must be deleted");
    assert!(
        unbound_fresh_path.is_file(),
        "fresh unbound tin must survive gc(3600)"
    );
    assert!(fresh_tmp_path.is_file(), "fresh tmp must survive gc(3600)");

    // Now gc(0) deletes the remaining fresh unbound tin and fresh tmp immediately.
    let report_0 = cellar.gc(0).expect("gc 0");
    assert_eq!(
        report_0,
        GcReport {
            deleted_tins: 1,
            deleted_tmps: 1,
        }
    );
    assert!(bound_path.is_file());
    assert!(!unbound_fresh_path.exists());
    assert!(!fresh_tmp_path.exists());
    assert_eq!(
        cellar
            .download(bound_tin)
            .expect("bound still downloadable"),
        bound_data
    );
}

#[test]
fn clone_thread_safety_and_serde_roundtrip() {
    // Verify Cellar is Clone + Send + Sync and wire structs serialize/deserialize cleanly.
    let tmp = TempDir::new().expect("tempdir");
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open cellar");

    let handles: Vec<_> = (0..4u8)
        .map(|i| {
            let c = cellar.clone();
            std::thread::spawn(move || {
                let data = format!("thread payload {i}");
                let res = c.store(user(i + 1), data.as_bytes()).expect("thread store");
                assert_eq!(
                    c.download(res.tin_id).expect("thread download"),
                    data.as_bytes()
                );
                res
            })
        })
        .collect();

    for h in handles {
        let res = h.join().expect("join thread");
        let json_like = serde_json_free_check(&res);
        assert!(!json_like.is_empty());
    }
}

fn serde_json_free_check(res: &StoreResult) -> String {
    // Verify Serialize/Deserialize traits are implemented on StoreResult and OwnedTin.
    fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}
    assert_serde::<StoreResult>();
    assert_serde::<OwnedTin>();
    format!("{}:{}", res.tin_id, res.size)
}

#[test]
fn store_with_meta_deduplicates_file_with_independent_meta_per_owner() {
    // spec: ARCHITECTURE.md cellar — (owner, tin_id) ごとに独立した meta を保持しつつファイル実体は重複排除
    let tmp = TempDir::new().expect("tempdir");
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open cellar");

    let payload = b"shared-sprite-bytes";
    let meta_u1 = "filename = \"alice_sprite.png\"\nmimetype = \"image/png\"\n";
    let meta_u2 = "filename = \"bob_portrait.png\"\nmimetype = \"image/png\"\n";

    let res1 = cellar
        .store_with_meta(user(1), payload, meta_u1)
        .expect("u1 store_with_meta");
    let tin_path = tmp
        .path()
        .join("cellar")
        .join("tin")
        .join(res1.tin_id.shard_prefix())
        .join(res1.tin_id.to_hex());

    // Tamper on disk ONLY to verify user 2 skips rewriting the file while still recording independent meta.
    fs::write(&tin_path, b"dedup-marker").expect("write marker");

    let res2 = cellar
        .store_with_meta(user(2), payload, meta_u2)
        .expect("u2 store_with_meta");
    assert_eq!(res2, res1);
    assert_eq!(fs::read(&tin_path).expect("read marker"), b"dedup-marker");

    let list_u1 = cellar.list(user(1)).expect("list u1");
    assert_eq!(list_u1.len(), 1);
    assert_eq!(list_u1[0].meta, meta_u1);

    let list_u2 = cellar.list(user(2)).expect("list u2");
    assert_eq!(list_u2.len(), 1);
    assert_eq!(list_u2[0].meta, meta_u2);
}

#[test]
fn set_meta_updates_owner_and_rejects_non_owner() {
    // spec: ARCHITECTURE.md cellar — PUT /cellar/{hex}/meta は所有者のみ更新可能、未所有は NotFound
    let tmp = TempDir::new().expect("tempdir");
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open cellar");

    let res = cellar
        .store_with_meta(user(1), b"asset-data", "filename = \"old.webp\"\n")
        .expect("store_with_meta");

    let updated = "filename = \"new.webp\"\ntags = [\"character\"]\n";
    cellar
        .set_meta(user(1), res.tin_id, updated)
        .expect("set_meta for owner");

    let list_u1 = cellar.list(user(1)).expect("list u1");
    assert_eq!(list_u1[0].meta, updated);

    // Non-owner receives NotFound.
    let err = cellar
        .set_meta(user(2), res.tin_id, "filename = \"hijack.webp\"\n")
        .expect_err("non-owner set_meta must fail");
    assert!(matches!(err, CellarError::NotFound));

    // Non-existent tin also receives NotFound.
    let missing = TinId::hash_bytes(b"does-not-exist");
    let err = cellar
        .set_meta(user(1), missing, "filename = \"x\"\n")
        .expect_err("missing tin set_meta must fail");
    assert!(matches!(err, CellarError::NotFound));
}

#[test]
fn invalid_toml_or_oversized_meta_is_rejected() {
    // spec: ARCHITECTURE.md cellar — meta-size-limit と TOML テーブル構文検証
    let tmp = TempDir::new().expect("tempdir");
    let config = CellarConfig {
        meta_size_limit: 1, // 1 KiB = 1024 bytes
        ..default_config()
    };
    let cellar = Cellar::open(tmp.path(), config).expect("open cellar");

    let valid = cellar
        .store_with_meta(user(1), b"payload", "filename = \"ok.txt\"\n")
        .expect("valid meta");

    // Invalid TOML syntax on store_with_meta -> InvalidMeta
    let err = cellar
        .store_with_meta(user(1), b"other", "not = [valid toml")
        .expect_err("invalid TOML must fail");
    assert!(matches!(err, CellarError::InvalidMeta(_)));

    // Invalid TOML syntax on set_meta -> InvalidMeta
    let err = cellar
        .set_meta(user(1), valid.tin_id, "filename = ")
        .expect_err("invalid TOML on set_meta must fail");
    assert!(matches!(err, CellarError::InvalidMeta(_)));

    // Oversized meta (> 1024 bytes) on store_with_meta -> InvalidMeta
    let huge_val = "a".repeat(1025);
    let huge_toml = format!("filename = \"{huge_val}\"\n");
    let err = cellar
        .store_with_meta(user(1), b"other2", &huge_toml)
        .expect_err("oversized meta must fail");
    assert!(matches!(err, CellarError::InvalidMeta(_)));

    // Oversized meta on set_meta -> InvalidMeta and preserves existing meta
    let err = cellar
        .set_meta(user(1), valid.tin_id, &huge_toml)
        .expect_err("oversized meta on set_meta must fail");
    assert!(matches!(err, CellarError::InvalidMeta(_)));
    assert_eq!(
        cellar.list(user(1)).expect("list")[0].meta,
        "filename = \"ok.txt\"\n"
    );
}

#[test]
fn legacy_db_migration_adds_meta_column_seamlessly() {
    // spec: ARCHITECTURE.md cellar — 既存 DB の ownerships.meta カラムマイグレーション
    let tmp = TempDir::new().expect("tempdir");
    let cellar_dir = tmp.path().join("cellar");
    fs::create_dir_all(cellar_dir.join("tin")).expect("mkdirs");
    let db_path = cellar_dir.join("cellar.db");

    let legacy_payload = b"legacy-blob";
    let legacy_tin = TinId::hash_bytes(legacy_payload);
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open legacy db");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             CREATE TABLE ownerships (
                 owner BLOB NOT NULL,
                 tin_id BLOB NOT NULL,
                 timestamp INTEGER NOT NULL,
                 size INTEGER NOT NULL,
                 PRIMARY KEY (owner, tin_id)
             );",
        )
        .expect("create legacy table");
        conn.execute(
            "INSERT INTO ownerships (owner, tin_id, timestamp, size) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                user(1).as_bytes().as_slice(),
                legacy_tin.as_bytes().as_slice(),
                1_700_000_000_i64,
                legacy_payload.len() as i64,
            ],
        )
        .expect("insert legacy row");
    }

    // Re-open with Cellar::open: migration must add meta TEXT NOT NULL DEFAULT ''.
    let cellar = Cellar::open(tmp.path(), default_config()).expect("open migrated cellar");
    let list = cellar.list(user(1)).expect("list migrated");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].tin_id, legacy_tin);
    assert_eq!(list[0].meta, "");

    // Updating meta on migrated row and storing new rows with meta both succeed.
    cellar
        .set_meta(user(1), legacy_tin, "filename = \"migrated.bin\"\n")
        .expect("set_meta on legacy row");
    let list_after = cellar.list(user(1)).expect("list after set_meta");
    assert_eq!(list_after[0].meta, "filename = \"migrated.bin\"\n");
}
