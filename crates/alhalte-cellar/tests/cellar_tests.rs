//! Integration tests for `alhalte-cellar`.

use std::collections::HashSet;
use std::sync::Arc;

use alhalte_cellar::CellarError;
use alhalte_cellar::CellarService;
use alhalte_cellar::SYSTEM_OWNER;
use alhalte_cellar::db::Database;
use alhalte_cellar::model::{
    StoreRequest, StoreStatus, UnregisterRequest, WriteCredentials, format_tin_id,
};
use alhalte_cellar::run_garbage_collection;
use alhalte_cellar::storage::StorageManager;
use alhalte_cellar::verifier::{
    InMemorySessionVerifier, MaitreDVerifier, SessionVerifier, VerifierMode,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tempfile::tempdir;
use tin::TinContent;
use tower::ServiceExt;

/// Helper to generate a dummy tin and its tin_id using `tin` crate.
fn create_test_tin(text: &str) -> (Vec<u8>, tin::TinId) {
    let t = TinContent::from(text);
    t.encode_plaintext(tin::Compression::Zstd).unwrap()
}

/// Asserts a `POST /store` answer is `200 OK` with exactly `{"result": <expected>}`.
async fn assert_store_check_result(resp: axum::response::Response, expected: &str) {
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload, serde_json::json!({ "result": expected }));
}

// spec: alhalte-cellar/model
#[tokio::test]
async fn test_sqlite_and_file_entity_model() {
    let dir = tempdir().unwrap();
    let storage_dir = dir.path().join("tin");
    let db_path = dir.path().join("cellar.sqlite3");

    let storage = StorageManager::new(&storage_dir).unwrap();
    let conn = Database::open(&db_path).unwrap();

    let (tin_bytes, tin_id) = create_test_tin("test entity model");
    let tin_hex = format_tin_id(&tin_id);
    let wrapped_key = Some(vec![1, 2, 3, 4, 5]);

    // 1. Write file to storage. The on-disk name is always hex(tin_id).
    let saved_path = storage.write_tin(&tin_id, &tin_bytes).unwrap();
    assert!(saved_path.is_file());
    assert_eq!(saved_path.file_name().unwrap().to_str().unwrap(), tin_hex);
    assert!(storage.has_tin_file(&tin_id));

    // 2. Insert reference to SQLite DB
    Database::insert_reference(&conn, &tin_id, 100, wrapped_key.as_deref()).unwrap();

    // 3. Verify reference query
    let reference = Database::get_reference(&conn, &tin_id, Some(100))
        .unwrap()
        .expect("reference row must exist");
    assert_eq!(reference.tin_id, tin_id);
    assert_eq!(reference.owner, 100);
    assert_eq!(reference.wrapped_key, wrapped_key);

    // 4. Verify without owner filter
    let any_ref = Database::get_reference(&conn, &tin_id, None)
        .unwrap()
        .expect("reference row must exist without owner filter");
    assert_eq!(any_ref.owner, 100);
}

// spec: alhalte-cellar/storage 0001 the entity file name is hex(tin_id) (Issue #197)
#[test]
fn test_entity_file_name_is_hex_tin_id() {
    let dir = tempdir().unwrap();
    let storage = StorageManager::new(dir.path()).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("file name invariant");
    let tin_hex = format_tin_id(&tin_id);

    assert_eq!(StorageManager::relative_name(&tin_id), tin_hex);

    let saved_path = storage.write_tin(&tin_id, &tin_bytes).unwrap();
    assert_eq!(saved_path, dir.path().join(&tin_hex));
    assert_eq!(
        saved_path.file_name().and_then(|n| n.to_str()),
        Some(tin_hex.as_str())
    );

    let files = storage.list_tin_files().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, tin_id);
    assert_eq!(
        files[0].1.file_name().and_then(|n| n.to_str()),
        Some(tin_hex.as_str())
    );
}

/// Returns whether `table` currently exposes a column named `column`.
fn table_has_column(conn: &rusqlite::Connection, table: &str, column: &str) -> bool {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    names.iter().any(|name| name == column)
}

/// Returns whether an index named `name` exists in the schema.
fn index_exists(conn: &rusqlite::Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1",
        [name],
        |_| Ok(()),
    )
    .is_ok()
}

// spec: alhalte-cellar/db 0001 legacy `path` column is dropped without losing references (Issue #197)
#[tokio::test]
async fn test_migration_drops_legacy_path_column() {
    let dir = tempdir().unwrap();
    let storage_dir = dir.path().join("tin");
    let db_path = dir.path().join("legacy.sqlite3");

    let (tin_bytes, tin_id) = create_test_tin("legacy row content");
    let tin_hex = format_tin_id(&tin_id);
    let wrapped_key = vec![0xAA, 0xBB];

    // Build a pre-#197 database: tin_references still carries `path`.
    {
        let legacy = rusqlite::Connection::open(&db_path).unwrap();
        legacy
            .execute_batch(
                "CREATE TABLE tin_references (
                    tin_id BLOB NOT NULL,
                    path TEXT NOT NULL,
                    owner INTEGER NOT NULL,
                    wrapped_key BLOB,
                    PRIMARY KEY (tin_id, owner)
                );
                CREATE INDEX idx_tin_references_path ON tin_references(path);
                CREATE INDEX idx_tin_references_tin_id ON tin_references(tin_id);",
            )
            .unwrap();
        legacy
            .execute(
                "INSERT INTO tin_references (tin_id, path, owner, wrapped_key)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![tin_id.as_slice(), tin_hex, 7i64, wrapped_key],
            )
            .unwrap();
    }

    // Re-open through the production entry point, which migrates in place.
    let conn = Database::open(&db_path).unwrap();

    // The legacy column and its index are gone.
    assert!(!table_has_column(&conn, "tin_references", "path"));
    assert!(!index_exists(&conn, "idx_tin_references_path"));

    // The reference survived the migration: tin_id / owner / wrapped_key are intact.
    let reference = Database::get_reference(&conn, &tin_id, Some(7))
        .unwrap()
        .expect("migrated reference row must survive");
    assert_eq!(reference.tin_id, tin_id);
    assert_eq!(reference.owner, 7);
    assert_eq!(reference.wrapped_key, Some(wrapped_key));
    assert_eq!(
        Database::get_all_referenced_tin_ids(&conn).unwrap(),
        HashSet::from([tin_id])
    );

    // The migrated database accepts new writes without a path argument.
    let storage = StorageManager::new(&storage_dir).unwrap();
    storage.write_tin(&tin_id, &tin_bytes).unwrap();
    Database::insert_reference(&conn, &tin_id, 8, None).unwrap();
    assert!(Database::has_owner_reference(&conn, &tin_id, 8).unwrap());
    assert!(Database::has_owner_reference(&conn, &tin_id, 7).unwrap());

    // ...and GC keeps the file because the migrated rows still reference it.
    let stats = run_garbage_collection(&storage, &conn).unwrap();
    assert_eq!(stats.scanned_files, 1);
    assert_eq!(stats.deleted_files, 0);
    assert!(storage.has_tin_file(&tin_id));
}

// spec: alhalte-cellar/gc 0001 GC matches files by hex(tin_id) of the referenced set (Issue #197)
#[test]
fn test_gc_keeps_exactly_the_referenced_tin_set() {
    let dir = tempdir().unwrap();
    let storage = StorageManager::new(dir.path()).unwrap();
    let conn = Database::open_in_memory().unwrap();

    let mut referenced = Vec::new();
    for text in ["kept one", "kept two"] {
        let (tin_bytes, tin_id) = create_test_tin(text);
        storage.write_tin(&tin_id, &tin_bytes).unwrap();
        Database::insert_reference(&conn, &tin_id, 1, None).unwrap();
        referenced.push(format_tin_id(&tin_id));
    }

    let (orphan_bytes, orphan_id) = create_test_tin("orphaned content");
    storage.write_tin(&orphan_id, &orphan_bytes).unwrap();
    assert_eq!(referenced.len(), 2);

    let stats = run_garbage_collection(&storage, &conn).unwrap();
    assert_eq!(stats.scanned_files, 3);
    assert_eq!(stats.deleted_files, 1);

    let remaining: HashSet<String> = storage
        .list_tin_files()
        .unwrap()
        .into_iter()
        .map(|(tin_id, _, _)| format_tin_id(&tin_id))
        .collect();
    assert_eq!(remaining, referenced.into_iter().collect());
    assert!(!storage.has_tin_file(&orphan_id));
}

// spec: alhalte-cellar/session-verifier
#[tokio::test]
async fn test_session_verifier_authorization() {
    let verifier = InMemorySessionVerifier::new();

    // Initially unauthorized
    assert!(!verifier.verify_session(1, 101).await.unwrap());

    // Allow session
    verifier.allow(1, 101);
    assert!(verifier.verify_session(1, 101).await.unwrap());
    assert!(!verifier.verify_session(1, 999).await.unwrap());
    assert!(!verifier.verify_session(2, 101).await.unwrap());

    // Revoke session
    verifier.revoke(1, 101);
    assert!(!verifier.verify_session(1, 101).await.unwrap());
}

// spec: alhalte-cellar/session-verifier
#[tokio::test]
async fn test_maitre_d_verifier_http_mock() {
    // Spin up a mock HTTP server responding to /api/verify-session
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        loop {
            if let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap();
                    let req_str = String::from_utf8_lossy(&buf[..n]);

                    if req_str.contains("owner=42") && req_str.contains("session_id=100") {
                        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK";
                        stream.write_all(resp.as_bytes()).await.unwrap();
                    } else {
                        let resp =
                            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 12\r\n\r\nUnauthorized";
                        stream.write_all(resp.as_bytes()).await.unwrap();
                    }
                });
            }
        }
    });

    let verifier = MaitreDVerifier::new_http(format!("http://{addr}"));

    // Valid session
    assert!(verifier.verify_session(42, 100).await.unwrap());

    // Invalid session
    assert!(!verifier.verify_session(42, 999).await.unwrap());
}

// spec: alhalte-cellar/session-verifier
#[tokio::test]
async fn test_maitre_d_verifier_unix_socket_mock() {
    let dir = tempdir().unwrap();
    let socket_path = dir.path().join("maitre-d.sock");

    let listener = tokio::net::UnixListener::bind(&socket_path).unwrap();

    tokio::spawn(async move {
        loop {
            if let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap();
                    let req_str = String::from_utf8_lossy(&buf[..n]);

                    if req_str.contains("owner=77") && req_str.contains("session_id=88") {
                        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK";
                        stream.write_all(resp.as_bytes()).await.unwrap();
                    } else {
                        let resp =
                            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 12\r\n\r\nUnauthorized";
                        stream.write_all(resp.as_bytes()).await.unwrap();
                    }
                });
            }
        }
    });

    let verifier = MaitreDVerifier::new_unix(&socket_path);

    // Valid session
    assert!(verifier.verify_session(77, 88).await.unwrap());

    // Invalid session
    assert!(!verifier.verify_session(77, 99).await.unwrap());
}

// spec: alhalte-cellar/session-verifier (Issue #153)
#[test]
fn test_verifier_mode_resolution() {
    // No endpoint and no explicit allow-all is a startup error, not a silent deny-all.
    let err = VerifierMode::resolve(None, None, false).unwrap_err();
    assert!(matches!(err, CellarError::Configuration(_)));

    let allow_all = VerifierMode::resolve(None, None, true).unwrap();
    assert_eq!(allow_all, VerifierMode::AllowAll);
    assert!(allow_all.is_allow_all());

    // A UNIX socket takes precedence over an HTTP URL.
    let socket_path = std::path::PathBuf::from("/run/alhalte/maitre-d.sock");
    assert_eq!(
        VerifierMode::resolve(
            Some("http://127.0.0.1:8080".to_string()),
            Some(socket_path.clone()),
            false,
        )
        .unwrap(),
        VerifierMode::UnixSocket(socket_path.clone())
    );

    let http =
        VerifierMode::resolve(Some("http://127.0.0.1:8080".to_string()), None, false).unwrap();
    assert_eq!(
        http,
        VerifierMode::Http("http://127.0.0.1:8080".to_string())
    );
    assert!(!http.is_allow_all());

    // Startup logging names the selected mode.
    assert!(allow_all.to_string().contains("allow-all"));
    assert!(http.to_string().contains("HTTP"));
    assert!(
        VerifierMode::UnixSocket(socket_path)
            .to_string()
            .contains("UNIX socket")
    );
}

// spec: alhalte-cellar/session-verifier + store-upload-required (Issue #153)
#[tokio::test]
async fn test_store_with_maitre_d_verifier_mock() {
    // Loopback-only mock of maitre-d's /api/verify-session endpoint.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        loop {
            if let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 1024];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let response =
                        if request.contains("owner=42") && request.contains("session_id=100") {
                            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK"
                        } else {
                            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 12\r\n\r\nUnauthorized"
                        };
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        }
    });

    let dir = tempdir().unwrap();
    let verifier = Arc::new(MaitreDVerifier::new_http(format!("http://{addr}")));
    let service =
        Arc::new(CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap());
    let (tin_bytes, tin_id) = create_test_tin("stored through maitre-d verifier");

    // A session accepted by maitre-d can check and upload.
    let store_req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };
    assert_eq!(
        service
            .store_check(&store_req, WriteCredentials::session(42, 100))
            .await
            .unwrap(),
        StoreStatus::UploadRequired
    );
    let result = service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(42, 100))
        .await
        .unwrap();
    assert!(result.written_to_disk);
    assert!(service.storage().has_tin_file(&tin_id));

    // A session rejected by maitre-d is unauthorized for both store phases.
    let check_err = service
        .store_check(&store_req, WriteCredentials::session(42, 999))
        .await
        .unwrap_err();
    assert!(matches!(
        check_err,
        CellarError::Unauthorized {
            owner: 42,
            session_id: 999
        }
    ));
    let payload_err = service
        .store_payload(
            tin::TinId([0xAB; 32]),
            b"rejected",
            None,
            WriteCredentials::session(42, 999),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        payload_err,
        CellarError::Unauthorized {
            owner: 42,
            session_id: 999
        }
    ));

    // The rejection surfaces as HTTP 401 through the router.
    let app = service.into_router();
    let req = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "42")
        .header("X-Alhalte-Session-Id", "999")
        .body(Body::from(serde_json::to_vec(&store_req).unwrap()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// spec: alhalte-cellar/store-upload-required
#[tokio::test]
async fn test_store_result_upload_required() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(10, 100);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("content for upload_required");

    let req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    // Store check reports upload_required through the service API.
    let status = service
        .store_check(&req, WriteCredentials::session(10, 100))
        .await
        .unwrap();
    assert_eq!(status, StoreStatus::UploadRequired);

    // Client uploads payload
    let res = service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(10, 100))
        .await
        .unwrap();
    assert!(res.written_to_disk);
    assert!(res.reference_added);

    // Verify file exists on disk
    assert!(service.storage().has_tin_file(&tin_id));
}

// spec: alhalte-cellar/store-deduplicated
#[tokio::test]
async fn test_store_result_deduplicated() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(10, 100);
    verifier.allow(20, 200);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("shared deduplicated content");

    // Owner 10 uploads first
    let res = service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(10, 100))
        .await
        .unwrap();
    assert!(res.written_to_disk);

    // Owner 20 sends store_check for the exact same tin
    let req2 = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: Some(vec![0xAA, 0xBB]),
    };

    let status = service
        .store_check(&req2, WriteCredentials::session(20, 200))
        .await
        .unwrap();
    // Must report deduplicated.
    assert_eq!(status, StoreStatus::Deduplicated);

    // Verify only ONE file exists in storage
    let files = service.storage().list_tin_files().unwrap();
    assert_eq!(files.len(), 1);

    // But BOTH owners can download the tin!
    let (data10, key10) = service.download(&tin_id, Some(10)).await.unwrap();
    assert_eq!(data10, tin_bytes);
    assert_eq!(key10, None);

    let (data20, key20) = service.download(&tin_id, Some(20)).await.unwrap();
    assert_eq!(data20, tin_bytes);
    assert_eq!(key20, Some(vec![0xAA, 0xBB]));
}

// spec: alhalte-cellar/store-already-owned
#[tokio::test]
async fn test_store_result_already_owned() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(10, 100);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("content for already_owned");

    // Owner 10 stores the tin
    service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(10, 100))
        .await
        .unwrap();

    // Owner 10 checks store again for the same tin
    let req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    let status = service
        .store_check(&req, WriteCredentials::session(10, 100))
        .await
        .unwrap();
    // Must report already_owned.
    assert_eq!(status, StoreStatus::AlreadyOwned);
}

// spec: alhalte-cellar/anti-oracle
#[tokio::test]
async fn test_anti_oracle_mode() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(10, 100);
    verifier.allow(20, 200);

    // Anti-oracle is ENABLED
    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, true).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("secret anti-oracle content");

    // Owner 10 uploads
    let res10 = service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(10, 100))
        .await
        .unwrap();
    assert!(res10.written_to_disk);

    // Owner 20 checks store: Even though file exists, anti_oracle reports upload_required!
    let req20 = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: Some(vec![9, 9, 9]),
    };

    let status = service
        .store_check(&req20, WriteCredentials::session(20, 200))
        .await
        .unwrap();
    assert_eq!(status, StoreStatus::UploadRequired);

    // Owner 20 sends payload: It should be discarded (written_to_disk: false),
    // but reference_added should still be true!
    let res20 = service
        .store_payload(
            tin_id,
            &tin_bytes,
            Some(vec![9, 9, 9]),
            WriteCredentials::session(20, 200),
        )
        .await
        .unwrap();
    assert!(!res20.written_to_disk);
    assert!(res20.reference_added);

    // Owner 20 can now download
    let (data, key) = service.download(&tin_id, Some(20)).await.unwrap();
    assert_eq!(data, tin_bytes);
    assert_eq!(key, Some(vec![9, 9, 9]));
}

// spec: alhalte-cellar/download
#[tokio::test]
async fn test_download_tin_and_wrapped_key() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(1, 10);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("downloadable tin");
    let wrapped_key = vec![11, 22, 33, 44];

    service
        .store_payload(
            tin_id,
            &tin_bytes,
            Some(wrapped_key.clone()),
            WriteCredentials::session(1, 10),
        )
        .await
        .unwrap();

    let (downloaded_bytes, downloaded_key) = service.download(&tin_id, Some(1)).await.unwrap();
    assert_eq!(downloaded_bytes, tin_bytes);
    assert_eq!(downloaded_key, Some(wrapped_key));

    // Non-existent tin download returns NotFound
    let missing_id = tin::TinId([0xFFu8; 32]);
    assert!(service.download(&missing_id, None).await.is_err());
}

// spec: alhalte-cellar/owner-label download without owner resolves any reference (Issue #198/#245)
#[tokio::test]
async fn test_download_without_owner_returns_another_owners_reference() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(100, 1000);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("tin that only account 100 stored");
    let wrapped_key = vec![7, 8, 9];

    // Only owner 100 gets a reference row.
    service
        .store_payload(
            tin_id,
            &tin_bytes,
            Some(wrapped_key.clone()),
            WriteCredentials::session(100, 1000),
        )
        .await
        .unwrap();

    // `owner` only narrows the lookup, so omitting it still resolves the row:
    // anyone holding the 32-byte tin id can fetch the bytes (Issue #245).
    let (downloaded_bytes, downloaded_key) = service.download(&tin_id, None).await.unwrap();
    assert_eq!(downloaded_bytes, tin_bytes);
    assert_eq!(downloaded_key, Some(wrapped_key));

    // A different owner label is not a reference and gets nothing.
    assert!(service.download(&tin_id, Some(200)).await.is_err());
}

// spec: alhalte-cellar/unregister
#[tokio::test]
async fn test_unregister_removes_ownership_reference() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(1, 10);
    verifier.allow(2, 20);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes, tin_id) = create_test_tin("content to unregister");

    service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(1, 10))
        .await
        .unwrap();
    service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(2, 20))
        .await
        .unwrap();

    // Owner 1 unregisters
    let unregistered = service
        .unregister(&tin_id, WriteCredentials::session(1, 10))
        .await
        .unwrap();
    assert!(unregistered);

    // Owner 1 can no longer download with owner=1 filter
    assert!(service.download(&tin_id, Some(1)).await.is_err());

    // Owner 2 still retains reference and can download
    let (data, _) = service.download(&tin_id, Some(2)).await.unwrap();
    assert_eq!(data, tin_bytes);

    // Entity file is STILL in storage (not deleted until GC)
    assert!(service.storage().has_tin_file(&tin_id));
}

// spec: alhalte-cellar/gc
#[tokio::test]
async fn test_garbage_collection() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(1, 10);

    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    let (tin_bytes1, tin_id1) = create_test_tin("retained content");
    let (tin_bytes2, tin_id2) = create_test_tin("orphaned content");

    service
        .store_payload(tin_id1, &tin_bytes1, None, WriteCredentials::session(1, 10))
        .await
        .unwrap();
    service
        .store_payload(tin_id2, &tin_bytes2, None, WriteCredentials::session(1, 10))
        .await
        .unwrap();

    // Unregister tin_id2 so it becomes orphaned
    service
        .unregister(&tin_id2, WriteCredentials::session(1, 10))
        .await
        .unwrap();

    // Pre-GC: both files exist on disk
    assert!(service.storage().has_tin_file(&tin_id1));
    assert!(service.storage().has_tin_file(&tin_id2));

    // Run GC
    let stats = service.run_gc().await.unwrap();
    assert_eq!(stats.scanned_files, 2);
    assert_eq!(stats.deleted_files, 1);
    assert!(stats.freed_bytes > 0);

    // Post-GC: tin_id1 remains, tin_id2 is gone!
    assert!(service.storage().has_tin_file(&tin_id1));
    assert!(!service.storage().has_tin_file(&tin_id2));
}

// spec: alhalte-cellar/http-api
#[tokio::test]
async fn test_http_api_flow() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(100, 1000);
    verifier.allow(200, 2000);

    let service =
        Arc::new(CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap());
    let app = service.clone().into_router();

    let (tin_bytes, tin_id) = create_test_tin("HTTP API test payload");
    let hex_id = format_tin_id(&tin_id);

    // 1. POST /store -> 200 with result "upload_required". The body carries no
    //    ownership claim: the caller is identified by the headers (Issue #191).
    let store_req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: Some(vec![1, 2, 3]),
    };

    let req = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .body(Body::from(serde_json::to_vec(&store_req).unwrap()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_store_check_result(resp, "upload_required").await;

    // 2. PUT /store/{tin_id} -> Upload body
    let req = Request::builder()
        .method("PUT")
        .uri(format!("/store/{hex_id}"))
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .header("X-Alhalte-Wrapped-Key", "010203")
        .header("Content-Type", "application/octet-stream")
        .body(Body::from(tin_bytes.clone()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // 3. GET /download/{tin_id} -> Download body and check header
    let req = Request::builder()
        .method("GET")
        .uri(format!("/download/{hex_id}?owner=100"))
        .body(Body::empty())
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get("X-Alhalte-Wrapped-Key").unwrap(),
        "010203"
    );
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body_bytes.as_ref(), &tin_bytes);

    // 4. POST /store by second owner -> 200 with result "deduplicated"
    let store_req2 = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    let req = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "200")
        .header("X-Alhalte-Session-Id", "2000")
        .body(Body::from(serde_json::to_vec(&store_req2).unwrap()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_store_check_result(resp, "deduplicated").await;

    // 5. POST /store by owner 100 again -> 200 with result "already_owned"
    let req = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .body(Body::from(serde_json::to_vec(&store_req).unwrap()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_store_check_result(resp, "already_owned").await;

    // 6. POST /unregister by owner 100
    let unreg = UnregisterRequest { tin_id };
    let req = Request::builder()
        .method("POST")
        .uri("/unregister")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .body(Body::from(serde_json::to_vec(&unreg).unwrap()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 7. POST /gc -> Garbage collection trigger
    let req = Request::builder()
        .method("POST")
        .uri("/gc")
        .body(Body::empty())
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// spec: alhalte-cellar/handlers raises the upload body limit above Axum's 2 MiB default (Issue #109 / #146)
#[tokio::test]
async fn test_store_accepts_body_larger_than_default_limit() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(100, 1000);

    let service =
        Arc::new(CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap());
    let app = service.clone().into_router();

    // Deliberately uncompressed so the wire body really exceeds 2 MiB.
    let text = "x".repeat(3 * 1024 * 1024 + 1);
    let (tin_bytes, tin_id) = TinContent::from(text.as_str())
        .encode_plaintext(tin::Compression::None)
        .unwrap();
    assert!(
        tin_bytes.len() > 2 * 1024 * 1024,
        "test payload must exceed the default body limit"
    );
    let hex_id = format_tin_id(&tin_id);

    let req = Request::builder()
        .method("PUT")
        .uri(format!("/store/{hex_id}"))
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .header("Content-Type", "application/octet-stream")
        .body(Body::from(tin_bytes.clone()))
        .unwrap();

    // Axum's default 2 MiB limit would answer 413 here.
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let req = Request::builder()
        .method("GET")
        .uri(format!("/download/{hex_id}?owner=100"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), tin_bytes.as_slice());
}

// spec: alhalte-cellar/cli
#[test]
fn test_cli_bistrot_argument_compatibility() {
    // Matching arguments generated by bistrot:
    // ["--host", "127.0.0.1", "--port", "8081", "--storage-path", "/custom/tin", "--db-path", "/custom/cellar.sqlite3"]
    let args1 = [
        "alhalte-cellar",
        "--host",
        "0.0.0.0",
        "--port",
        "9090",
        "--storage-path",
        "/custom/tin",
        "--db-path",
        "/custom/cellar.sqlite3",
    ];

    let parsed1 = alhalte_cellar::parse_cli_args(args1).unwrap();
    assert_eq!(parsed1.host, "0.0.0.0");
    assert_eq!(parsed1.port, 9090);
    assert_eq!(
        parsed1.storage_path,
        std::path::PathBuf::from("/custom/tin")
    );
    assert_eq!(
        parsed1.db_path,
        std::path::PathBuf::from("/custom/cellar.sqlite3")
    );
    assert!(!parsed1.anti_oracle);

    // With --anti-oracle flag
    let args2 = ["alhalte-cellar", "--port", "8081", "--anti-oracle"];
    let parsed2 = alhalte_cellar::parse_cli_args(args2).unwrap();
    assert!(parsed2.anti_oracle);

    // With --anti-oracle true
    let args3 = ["alhalte-cellar", "--port", "8081", "--anti-oracle", "true"];
    let parsed3 = alhalte_cellar::parse_cli_args(args3).unwrap();
    assert!(parsed3.anti_oracle);

    // With --anti-oracle false
    let args4 = ["alhalte-cellar", "--port", "8081", "--anti-oracle", "false"];
    let parsed4 = alhalte_cellar::parse_cli_args(args4).unwrap();
    assert!(!parsed4.anti_oracle);

    // Session verifier flags generated by bistrot (Issue #153)
    let args5 = [
        "alhalte-cellar",
        "--port",
        "8081",
        "--maitre-d-url",
        "http://127.0.0.1:8080",
        "--allow-all-sessions",
    ];
    let parsed5 = alhalte_cellar::parse_cli_args(args5).unwrap();
    assert_eq!(
        parsed5.maitre_d_url.as_deref(),
        Some("http://127.0.0.1:8080")
    );
    assert!(parsed5.allow_all_sessions);
    assert_eq!(parsed5.maitre_d_socket, None);

    let args6 = [
        "alhalte-cellar",
        "--port",
        "8081",
        "--maitre-d-socket",
        "/run/alhalte/maitre-d.sock",
    ];
    let parsed6 = alhalte_cellar::parse_cli_args(args6).unwrap();
    assert_eq!(
        parsed6.maitre_d_socket,
        Some(std::path::PathBuf::from("/run/alhalte/maitre-d.sock"))
    );
    assert!(!parsed6.allow_all_sessions);

    let args7 = [
        "alhalte-cellar",
        "--port",
        "8081",
        "--max-tin-size",
        "10485760",
    ];
    let parsed7 = alhalte_cellar::parse_cli_args(args7).unwrap();
    assert_eq!(parsed7.max_tin_size, 10_485_760);
}

// ---------------------------------------------------------------------------
// Issue #157: internal service token for trusted room-state writes
// ---------------------------------------------------------------------------

// spec: alhalte-cellar/service-token 0001 internal store authorized without a user session
#[tokio::test]
async fn test_service_token_authorizes_internal_writes_without_a_session() {
    let dir = tempdir().unwrap();
    // The verifier denies every session, so success can only come from the token.
    let verifier = Arc::new(InMemorySessionVerifier::new());
    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false)
        .unwrap()
        .with_service_token("service-secret");
    assert!(service.has_service_token());

    let (tin_bytes, tin_id) = create_test_tin("internal room state");
    let req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    // Valid token: upload required, then payload accepted.
    assert_eq!(
        service
            .store_check_with_token(&req, WriteCredentials::service(), Some("service-secret"))
            .await
            .unwrap(),
        StoreStatus::UploadRequired
    );
    let result = service
        .store_payload_with_token(
            tin_id,
            &tin_bytes,
            None,
            WriteCredentials::service(),
            Some("service-secret"),
        )
        .await
        .unwrap();
    assert!(result.written_to_disk);

    // Wrong token fails closed (401), never falling back to session verification.
    let err = service
        .store_check_with_token(&req, WriteCredentials::service(), Some("wrong-secret"))
        .await
        .unwrap_err();
    assert!(matches!(err, CellarError::Unauthorized { .. }));

    // No token and no session fails as before.
    let err = service
        .store_check_with_token(&req, WriteCredentials::service(), None)
        .await
        .unwrap_err();
    assert!(matches!(err, CellarError::Unauthorized { .. }));

    // A token-bearing request is still rejected when none is configured.
    let dir2 = tempdir().unwrap();
    let tokenless = CellarService::new_with_in_memory_db(
        dir2.path(),
        Arc::new(InMemorySessionVerifier::allow_all_verifier()),
        false,
    )
    .unwrap();
    assert!(!tokenless.has_service_token());
    let err = tokenless
        .store_check_with_token(&req, WriteCredentials::service(), Some("service-secret"))
        .await
        .unwrap_err();
    assert!(matches!(err, CellarError::Unauthorized { .. }));

    // Invalid token without any session.
    assert!(
        service
            .unregister_with_token(&tin_id, WriteCredentials::service(), Some("wrong"))
            .await
            .is_err(),
        "a wrong service token must not unregister"
    );
    assert!(
        service
            .unregister_with_token(&tin_id, WriteCredentials::service(), Some("service-secret"))
            .await
            .unwrap(),
        "the valid service token must unregister the reference"
    );
}

// spec: alhalte-cellar/service-token 0002 user sessions still work for the public proxy
#[tokio::test]
async fn test_service_token_keeps_user_session_verification() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(7, 70);
    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false)
        .unwrap()
        .with_service_token("service-secret");

    let (tin_bytes, tin_id) = create_test_tin("user session content");
    let user_req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };
    // A normal user request without the service token is verified against the session.
    assert_eq!(
        service
            .store_check(&user_req, WriteCredentials::session(7, 70))
            .await
            .unwrap(),
        StoreStatus::UploadRequired
    );
    service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(7, 70))
        .await
        .unwrap();

    // Revoked sessions are still rejected even though a service token exists.
    let err = service
        .store_check(&user_req, WriteCredentials::session(7, 71))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CellarError::Unauthorized {
            owner: 7,
            session_id: 71
        }
    ));
}

// spec: alhalte-cellar/service-token 0003 header plumbing through the HTTP router
#[tokio::test]
async fn test_service_token_header_is_accepted_by_the_router() {
    let dir = tempdir().unwrap();
    let service = Arc::new(
        CellarService::new_with_in_memory_db(
            dir.path(),
            Arc::new(InMemorySessionVerifier::new()),
            false,
        )
        .unwrap()
        .with_service_token("service-secret"),
    );
    let (tin_bytes, tin_id) = create_test_tin("router internal store");
    let app = Arc::clone(&service).into_router();

    let req_body = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(serde_json::to_vec(&req_body).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_store_check_result(resp, "upload_required").await;

    let upload = Request::builder()
        .method("POST")
        .uri(format!("/store/{}", format_tin_id(&tin_id)))
        .header("X-Alhalte-Owner", "42")
        .header("X-Alhalte-Session-Id", "0")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(tin_bytes.clone()))
        .unwrap();
    let resp = app.clone().oneshot(upload).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Wrong token -> 401.
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Service-Token", "nope")
        .body(Body::from(serde_json::to_vec(&req_body).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Unregister with the token removes the reference. The body carries only the
    // tin id; the ownership label comes from the token.
    let unregister_body = serde_json::json!({
        "tin_id": format_tin_id(&tin_id),
    });
    let request = Request::builder()
        .method("POST")
        .uri("/unregister")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(serde_json::to_vec(&unregister_body).unwrap()))
        .unwrap();
    let resp = app.oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// ---------------------------------------------------------------------------
// Issue #198: `owner` is a reference label, not an authorization boundary
// ---------------------------------------------------------------------------

// spec: alhalte-cellar/owner-label 0001 service-token writes are labelled SYSTEM_OWNER
#[tokio::test]
async fn test_service_token_store_and_unregister_use_the_system_owner_label() {
    let dir = tempdir().unwrap();
    // The verifier denies every session, so success can only come from the token.
    let service = Arc::new(
        CellarService::new_with_in_memory_db(
            dir.path(),
            Arc::new(InMemorySessionVerifier::new()),
            false,
        )
        .unwrap()
        .with_service_token("service-secret"),
    );
    let app = Arc::clone(&service).into_router();

    let (tin_bytes, tin_id) = create_test_tin("system-owned room state");
    let hex_id = format_tin_id(&tin_id);
    let req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    // The claimed owner header is ignored: the token decides the reference label.
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "42")
        .header("X-Alhalte-Session-Id", "0")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(serde_json::to_vec(&req).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_store_check_result(resp, "upload_required").await;

    let upload = Request::builder()
        .method("POST")
        .uri(format!("/store/{hex_id}"))
        .header("X-Alhalte-Owner", "42")
        .header("X-Alhalte-Session-Id", "0")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(tin_bytes.clone()))
        .unwrap();
    let resp = app.clone().oneshot(upload).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        payload["owner"], SYSTEM_OWNER,
        "service-token writes must be labelled with the system owner"
    );

    // The row exists under the system owner and not under the claimed owner.
    assert!(service.download(&tin_id, Some(SYSTEM_OWNER)).await.is_ok());
    assert!(matches!(
        service.download(&tin_id, Some(42)).await.unwrap_err(),
        CellarError::NotFound(_)
    ));

    // A second store is already_owned for the system owner, independent of the
    // (changed) owner header.
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "999")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(serde_json::to_vec(&req).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_store_check_result(resp, "already_owned").await;

    // Unregister is normalized the same way, so GC reclaims the entity.
    let request = Request::builder()
        .method("POST")
        .uri("/unregister")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "42")
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(
            serde_json::to_vec(&UnregisterRequest { tin_id }).unwrap(),
        ))
        .unwrap();
    let resp = app.oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let stats = service.run_gc().await.unwrap();
    assert_eq!(
        stats.deleted_files, 1,
        "GC must reclaim the system-owned entity: {stats:?}"
    );
    assert!(service.download(&tin_id, None).await.is_err());
}

// spec: alhalte-cellar/owner-label 0002 service-token uploads need no owner / session
#[tokio::test]
async fn test_service_token_upload_without_owner_headers() {
    let dir = tempdir().unwrap();
    let service = Arc::new(
        CellarService::new_with_in_memory_db(
            dir.path(),
            Arc::new(InMemorySessionVerifier::new()),
            false,
        )
        .unwrap()
        .with_service_token("service-secret"),
    );
    let app = Arc::clone(&service).into_router();

    let (tin_bytes, tin_id) = create_test_tin("router internal store without owner");
    let upload = Request::builder()
        .method("POST")
        .uri(format!("/store/{}", format_tin_id(&tin_id)))
        .header("X-Alhalte-Service-Token", "service-secret")
        .body(Body::from(tin_bytes.clone()))
        .unwrap();
    let resp = app.clone().oneshot(upload).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["owner"], SYSTEM_OWNER);

    // The reference is readable without an owner filter. Download never
    // authorizes; `owner` only narrows the row lookup.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/tin/{}", format_tin_id(&tin_id)))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Without a token, an upload with no owner / session is rejected.
    let (other_bytes, other_tin) = create_test_tin("router anonymous store");
    let anonymous = Request::builder()
        .method("POST")
        .uri(format!("/store/{}", format_tin_id(&other_tin)))
        .body(Body::from(other_bytes))
        .unwrap();
    let resp = app.oneshot(anonymous).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// spec: alhalte-cellar/owner-label 0003 user sessions keep their own label, spoofing fails
#[tokio::test]
async fn test_user_session_owner_label_is_bound_to_the_session() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(7, 70);
    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false)
        .unwrap()
        .with_service_token("service-secret");

    let (tin_bytes, tin_id) = create_test_tin("user-owned content");
    let req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };
    assert_eq!(
        service
            .store_check(&req, WriteCredentials::session(7, 70))
            .await
            .unwrap(),
        StoreStatus::UploadRequired
    );
    let result = service
        .store_payload(tin_id, &tin_bytes, None, WriteCredentials::session(7, 70))
        .await
        .unwrap();
    assert_eq!(
        result.owner, 7,
        "a user session keeps its own account as the reference label"
    );
    assert!(service.download(&tin_id, Some(7)).await.is_ok());
    assert!(
        service.download(&tin_id, Some(SYSTEM_OWNER)).await.is_err(),
        "a user write must not be labelled with the system owner"
    );

    // Claiming another owner with this session is rejected: the header pair must
    // satisfy the session verifier, and the body has no say at all.
    assert!(matches!(
        service
            .store_check(&req, WriteCredentials::session(8, 70))
            .await
            .unwrap_err(),
        CellarError::Unauthorized {
            owner: 8,
            session_id: 70
        }
    ));
}

// ---------------------------------------------------------------------------
// Issue #191: ownership is derived from auth headers, never from the body
// ---------------------------------------------------------------------------

// spec: alhalte-cellar/owner-label 0004 a body carrying owner / session_id is rejected (Issue #191)
#[tokio::test]
async fn test_body_owner_and_session_fields_are_rejected_with_400() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(100, 1000);
    let service = Arc::new(
        CellarService::new_with_in_memory_db(dir.path(), verifier, false)
            .unwrap()
            .with_service_token("service-secret"),
    );
    let app = Arc::clone(&service).into_router();

    let (tin_bytes, tin_id) = create_test_tin("legacy body claim");
    let hex_id = format_tin_id(&tin_id);

    // A valid session header does not excuse the legacy body fields: the request
    // is malformed, so the answer is 400 rather than a silently rewired write.
    for body in [
        serde_json::json!({
            "owner": 100,
            "session_id": 1000,
            "tin_id": hex_id,
            "size": tin_bytes.len(),
        }),
        serde_json::json!({
            "owner": 100,
            "tin_id": hex_id,
            "size": tin_bytes.len(),
        }),
        serde_json::json!({
            "tin_id": hex_id,
            "size": tin_bytes.len(),
            "unknown_field": 1,
        }),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri("/store")
            .header("Content-Type", "application/json")
            .header("X-Alhalte-Owner", "100")
            .header("X-Alhalte-Session-Id", "1000")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap();
        let resp = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "store body {body} must be rejected"
        );
    }

    // The unregister contract is the same.
    for body in [
        serde_json::json!({ "owner": 100, "session_id": 1000, "tin_id": hex_id }),
        serde_json::json!({ "session_id": 1000, "tin_id": hex_id }),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri("/unregister")
            .header("Content-Type", "application/json")
            .header("X-Alhalte-Service-Token", "service-secret")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap();
        let resp = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "unregister body {body} must be rejected"
        );
    }

    // Nothing reached the database: the reference was never created.
    assert!(service.download(&tin_id, None).await.is_err());
}

// spec: alhalte-cellar/owner-label 0005 header-only handshake stores and downloads (Issue #191)
#[tokio::test]
async fn test_header_credentials_store_and_download_without_body_owner() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(100, 1000);
    let service =
        Arc::new(CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap());
    let app = Arc::clone(&service).into_router();

    let (tin_bytes, tin_id) = create_test_tin("header-only transfer");
    let hex_id = format_tin_id(&tin_id);
    let store_req = StoreRequest {
        tin_id,
        size: tin_bytes.len() as u64,
        wrapped_key: None,
    };

    // 1. Handshake: the body has no ownership claim, the headers carry it.
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .body(Body::from(serde_json::to_vec(&store_req).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_store_check_result(resp, "upload_required").await;

    // 2. Upload.
    let request = Request::builder()
        .method("PUT")
        .uri(format!("/store/{hex_id}"))
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "1000")
        .body(Body::from(tin_bytes.clone()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["owner"], 100);

    // 3. Download returns the same bytes.
    let request = Request::builder()
        .method("GET")
        .uri(format!("/tin/{hex_id}"))
        .header("X-Alhalte-Owner", "100")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), tin_bytes.as_slice());

    // 4. A spoofed owner header without a matching session is rejected.
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "100")
        .header("X-Alhalte-Session-Id", "9999")
        .body(Body::from(serde_json::to_vec(&store_req).unwrap()))
        .unwrap();
    let resp = app.oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// Issue #192: generic aliases (`room/<room_id>/head`) and GC reference union
// ---------------------------------------------------------------------------

// spec: alhalte-cellar/alias 0001 alias name validation
#[test]
fn test_alias_name_validation() {
    // The room-head convention and other hierarchical names are accepted.
    for name in [
        "room/9f3a7c1e5b2d8046/head",
        "room/777/head",
        "a",
        "A-Z_0.9:x",
    ] {
        assert_eq!(alhalte_cellar::validate_alias_name(name).unwrap(), name);
    }

    // Empty, over-long, whitespace, non-ASCII and URL-unsafe names are refused.
    assert!(alhalte_cellar::validate_alias_name("").is_err());
    assert!(alhalte_cellar::validate_alias_name("room head").is_err());
    assert!(alhalte_cellar::validate_alias_name("room/ヘッド").is_err());
    assert!(alhalte_cellar::validate_alias_name("room/*/head").is_err());
    let too_long = "a".repeat(alhalte_cellar::MAX_ALIAS_NAME_BYTES + 1);
    assert!(alhalte_cellar::validate_alias_name(&too_long).is_err());
}

// spec: alhalte-cellar/alias 0002 alias pointers round-trip through the database
#[test]
fn test_alias_database_round_trip() {
    let conn = Database::open_in_memory().unwrap();
    let name = "room/00000000000000aa/head";
    let first = tin::TinId([0x01u8; 32]);
    let second = tin::TinId([0x02u8; 32]);

    // An unset alias has no target.
    assert_eq!(Database::get_alias(&conn, name).unwrap(), None);

    // The first write has no previous target; the second reports the old one.
    assert_eq!(
        Database::set_alias(&conn, name, &first, 1000).unwrap(),
        None
    );
    assert_eq!(Database::get_alias(&conn, name).unwrap(), Some(first));
    assert_eq!(
        Database::set_alias(&conn, name, &second, 2000).unwrap(),
        Some(first),
        "the superseded alias target must be reported"
    );
    assert_eq!(Database::get_alias(&conn, name).unwrap(), Some(second));

    // GC reads every alias target, not just tin_references rows.
    assert_eq!(
        Database::get_all_alias_tin_ids(&conn).unwrap(),
        HashSet::from([second])
    );
    assert_eq!(
        Database::get_all_referenced_tin_ids(&conn).unwrap(),
        HashSet::new(),
        "alias pointers are not tin_references rows"
    );

    // Aliases are independent per name and deletion is idempotent.
    assert_eq!(Database::get_alias(&conn, "room/other/head").unwrap(), None);
    assert!(Database::delete_alias(&conn, name).unwrap());
    assert!(!Database::delete_alias(&conn, name).unwrap());
    assert_eq!(Database::get_alias(&conn, name).unwrap(), None);
}

// spec: alhalte-cellar/alias 0003 HTTP alias API is service-token only
#[tokio::test]
async fn test_alias_http_api_requires_the_service_token() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    // Owner 7 holds a valid session: it must still not be allowed to write an alias.
    verifier.allow(7, 70);
    let service = Arc::new(
        CellarService::new_with_in_memory_db(dir.path(), verifier, false)
            .unwrap()
            .with_service_token("service-secret"),
    );
    let app = Arc::clone(&service).into_router();

    let (_, first) = create_test_tin("first room head");
    let (_, second) = create_test_tin("second room head");
    let name = "room/9f3a7c1e5b2d8046/head";
    let uri = format!("/alias/{name}");
    let json_body = serde_json::json!({ "tin_id": format_tin_id(&first) });

    // Reads of an unset alias are 404.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // A user session is not an alias credential.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(&uri)
                .header("Content-Type", "application/json")
                .header("X-Alhalte-Owner", "7")
                .header("X-Alhalte-Session-Id", "70")
                .body(Body::from(serde_json::to_vec(&json_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // No token and a wrong token both fail closed.
    for token in [None, Some("wrong-secret")] {
        let mut builder = Request::builder()
            .method("PUT")
            .uri(&uri)
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            builder = builder.header("X-Alhalte-Service-Token", token);
        }
        let resp = app
            .clone()
            .oneshot(
                builder
                    .body(Body::from(serde_json::to_vec(&json_body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // The service token writes the alias, and the response echoes the target.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(&uri)
                .header("Content-Type", "application/json")
                .header("X-Alhalte-Service-Token", "service-secret")
                .body(Body::from(serde_json::to_vec(&json_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["tin_id"], format_tin_id(&first));

    // The wildcard route keeps the slashes of a hierarchical name.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["tin_id"], format_tin_id(&first));

    // Moving the alias replaces the target.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(&uri)
                .header("Content-Type", "application/json")
                .header("X-Alhalte-Service-Token", "service-secret")
                .body(Body::from(
                    serde_json::to_vec(&serde_json::json!({ "tin_id": format_tin_id(&second) }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Deleting releases the alias and is reported; a repeated delete is not an error.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(&uri)
                .header("X-Alhalte-Service-Token", "service-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["deleted"].as_bool(), Some(true));

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(&uri)
                .header("X-Alhalte-Service-Token", "service-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["deleted"].as_bool(), Some(false));

    // A deleted alias reads as 404 again.
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

// spec: alhalte-cellar/gc 0002 GC keeps alias targets and releases moved ones
#[tokio::test]
async fn test_gc_keeps_the_tin_an_alias_points_at() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(1, 10);
    let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false)
        .unwrap()
        .with_service_token("service-secret");
    let alias = "room/0000000000000001/head";

    let (first_bytes, first_tin) = create_test_tin("first aliased head");
    let (second_bytes, second_tin) = create_test_tin("second aliased head");
    for (bytes, tin_id) in [(&first_bytes, first_tin), (&second_bytes, second_tin)] {
        service
            .store_payload_with_token(
                tin_id,
                bytes,
                None,
                alhalte_cellar::WriteCredentials::service(),
                Some("service-secret"),
            )
            .await
            .unwrap();
        // The alias (not the reference row) is what keeps the head alive below.
        service
            .unregister_with_token(
                &tin_id,
                alhalte_cellar::WriteCredentials::service(),
                Some("service-secret"),
            )
            .await
            .unwrap();
    }

    // Point the alias at the first head, then move it to the second before GC.
    // The move is what makes the first head collectable; the current target is
    // never collected.
    assert_eq!(
        service
            .set_alias_with_token(alias, &first_tin, Some("service-secret"))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        service
            .set_alias_with_token(alias, &second_tin, Some("service-secret"))
            .await
            .unwrap(),
        Some(first_tin),
        "the superseded alias target must be reported"
    );

    let stats = service.run_gc().await.unwrap();
    assert_eq!(stats.scanned_files, 2);
    assert_eq!(
        stats.deleted_files, 1,
        "only the moved-away head may be collected: {stats:?}"
    );
    assert!(
        !service.storage().has_tin_file(&first_tin),
        "a head the alias no longer points at is collectable"
    );
    assert!(
        service.storage().has_tin_file(&second_tin),
        "the alias target must survive GC"
    );

    // Deleting the alias releases the current head too.
    assert!(
        service
            .delete_alias_with_token(alias, Some("service-secret"))
            .await
            .unwrap()
    );
    let stats = service.run_gc().await.unwrap();
    assert_eq!(stats.deleted_files, 1);
    assert!(!service.storage().has_tin_file(&second_tin));
}

// spec: alhalte-cellar/max-tin-size (Issue #299)
#[tokio::test]
async fn test_max_tin_size_rejection() {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    verifier.allow(1, 10);
    let limit = 100u64;
    let service = Arc::new(
        CellarService::new_with_in_memory_db(dir.path(), verifier, false)
            .unwrap()
            .with_max_tin_size(limit),
    );
    let app = Arc::clone(&service).into_router();

    // 1. POST /store with size > max_tin_size should return 413 Payload Too Large
    let (_tin_bytes, tin_id) = create_test_tin("small content");
    let hex_id = format_tin_id(&tin_id);
    let oversized_store_req = StoreRequest {
        tin_id,
        size: limit + 1,
        wrapped_key: None,
    };
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "1")
        .header("X-Alhalte-Session-Id", "10")
        .body(Body::from(
            serde_json::to_vec(&oversized_store_req).unwrap(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 2. PUT /store/{tin_id} with body > max_tin_size should return 413 Payload Too Large
    let oversized_body = vec![0u8; (limit + 10) as usize];
    let upload_req = Request::builder()
        .method("PUT")
        .uri(format!("/store/{hex_id}"))
        .header("X-Alhalte-Owner", "1")
        .header("X-Alhalte-Session-Id", "10")
        .body(Body::from(oversized_body))
        .unwrap();
    let resp = app.clone().oneshot(upload_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 3. Allowed size passes check
    let allowed_store_req = StoreRequest {
        tin_id,
        size: limit,
        wrapped_key: None,
    };
    let request = Request::builder()
        .method("POST")
        .uri("/store")
        .header("Content-Type", "application/json")
        .header("X-Alhalte-Owner", "1")
        .header("X-Alhalte-Session-Id", "10")
        .body(Body::from(serde_json::to_vec(&allowed_store_req).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(request).await.unwrap();
    assert_store_check_result(resp, "upload_required").await;
}
