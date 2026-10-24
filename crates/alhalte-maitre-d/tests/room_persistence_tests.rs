//! Room state persistence, restore, and internal credential tests (Issue #157).
//!
//! These tests exercise the real manager / spawner / banquette server stack with
//! an in-memory or loopback cellar. No external network is used.
//!
//! Issue #192 moved the room head from `maitre-d`'s `room_heads` table to
//! cellar's generic alias `room/<room_id>/head`, so every test that used to read
//! the head from SQLite reads the alias from the [`CellarSink`] instead.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use alhalte_banquette::{
    CellarSink, ClientFrame, HttpCellarSink, InMemoryCellarSink, Room, RoomPermissionLevel,
    ServerFrame, room_head_alias,
};
use alhalte_cellar::{CellarService, InMemorySessionVerifier};
use alhalte_maitre_d::{
    AppState, BanquetteEndpoint, BanquetteSpawner, Database, InProcessBanquetteSpawner,
    MockOAuthProvider, ProcessBanquetteSpawner, RoomBridgeManager, SubHash, create_router,
    hash_sub,
};
use tempfile::tempdir;
use tin::{TinContent, TinId};

/// Room ID used by the persistence tests (canonical 16-hex form).
/// Hashes a test `sub` the way the OAuth path does (Issue #190).
fn test_sub_hash(sub: &str) -> SubHash {
    let mut sub = sub.to_string();
    hash_sub("test-salt", &mut sub)
}

const ROOM_ID_HEX: &str = "9f3a7c1e5b2d8046";
const ROOM_ID: u64 = 0x9f3a7c1e5b2d8046;
const ADMIN: u64 = 1;

/// Spawns a loopback cellar with the given optional internal service token.
async fn spawn_cellar(
    service_token: Option<&str>,
) -> (std::net::SocketAddr, Arc<CellarService>, tempfile::TempDir) {
    let dir = tempdir().unwrap();
    let verifier = Arc::new(InMemorySessionVerifier::new());
    let mut service = CellarService::new_with_in_memory_db(dir.path(), verifier, false).unwrap();
    if let Some(token) = service_token {
        service = service.with_service_token(token);
    }
    let service = Arc::new(service);
    let app = Arc::clone(&service).into_router();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, service, dir)
}

/// Creates a registered room whose creator becomes banquette's initial Admin.
fn registered_room(db: &Database) -> (u64, u64) {
    let account = db
        .get_or_create_account(&test_sub_hash("sub-persist-admin"), "Admin", None, 1000)
        .unwrap();
    db.create_room(ROOM_ID_HEX, "Persistence room", account.account_id, 1000)
        .unwrap();
    let session = db.create_session(account.account_id, 1000).unwrap();
    (account.account_id, session.session_id)
}

/// Reads frames from a client receiver until `pred` matches or the timeout expires.
async fn wait_for_frame(
    rx: &mut tokio::sync::mpsc::Receiver<ServerFrame>,
    mut pred: impl FnMut(&ServerFrame) -> bool,
) -> ServerFrame {
    for _ in 0..50 {
        match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
            Ok(Some(frame)) => {
                if pred(&frame) {
                    return frame;
                }
            }
            Ok(None) => break,
            Err(_) => continue,
        }
    }
    panic!("expected server frame was not received");
}

/// Polls cellar until the room's head alias is set, returning the head tin.
async fn wait_for_alias_head(cellar: &dyn CellarSink, room_id: u64) -> tin::TinId {
    let alias = room_head_alias(room_id);
    for _ in 0..100 {
        if let Some(head) = cellar.get_alias(&alias).await.unwrap() {
            return head;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the room head alias {alias} was never set");
}

/// Returns the value following `flag` in an argument vector.
fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let index = args.iter().position(|arg| arg == flag)?;
    args.get(index + 1).map(String::as_str)
}

/// Reads the repository's default `Restaurant.toml` and returns the parsed
/// config.
///
/// The bundled local development configuration keeps plaintext secrets, so it is
/// parsed with the documented development escape hatch (Issue #194).
fn default_restaurant_config() -> alhalte_restaurant::RestaurantToml {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("Restaurant.toml");
    alhalte_restaurant::load_restaurant_from_path_with_options(
        &path,
        &alhalte_restaurant::ParseOptions {
            age_key: None,
            allow_plaintext_secrets: true,
        },
    )
    .expect("the default Restaurant.toml must parse")
}

// spec: alhalte-maitre-d/room-head 0002 whole room survives a banquette restart
#[tokio::test]
async fn test_room_state_restored_after_banquette_restart() {
    let temp_dir = tempdir().unwrap();
    let db = Database::new_in_memory().unwrap();
    let (account_id, session_id) = registered_room(&db);

    // The test owns the sink so it can read the head alias after shutdown.
    let cellar = Arc::new(InMemoryCellarSink::new());
    let spawner = Arc::new(InProcessBanquetteSpawner::new(
        temp_dir.path().to_path_buf(),
        cellar.clone(),
        8,
    ));
    let manager = RoomBridgeManager::new(spawner.clone());

    let bridge = manager
        .get_or_create_room(ROOM_ID, account_id)
        .await
        .expect("new room starts");
    let mut rx = bridge.register_client(1, account_id, session_id).await;

    // Populate scenes, state, characters, logs, admins, and permissions.
    bridge.send_client_frame(
        1,
        ClientFrame::CreateScene {
            scene_id: "tavern".to_string(),
            inherit_juices: false,
            name: None,
        },
    );
    wait_for_frame(
        &mut rx,
        |frame| matches!(frame, ServerFrame::SceneCreated { scene_id } if scene_id == "tavern"),
    )
    .await;

    bridge.send_client_frame(
        1,
        ClientFrame::UpdateState {
            scene_id: "tavern".to_string(),
            key: "custom::weather".to_string(),
            value: TinContent::from("rain"),
        },
    );
    wait_for_frame(
        &mut rx,
        |frame| matches!(frame, ServerFrame::StateUpdated { key, .. } if key == "custom::weather"),
    )
    .await;

    bridge.send_client_frame(
        1,
        ClientFrame::CreateCharacter {
            data: HashMap::from([("std::name".to_string(), TinContent::from("Alice"))]),
        },
    );
    let created = wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::CharacterCreated { .. })
    })
    .await;
    let character_id = match created {
        ServerFrame::CharacterCreated { character_id } => character_id,
        _ => unreachable!(),
    };

    bridge.send_client_frame(
        1,
        ClientFrame::MoveCharacter {
            character_id,
            to_scene_id: "tavern".to_string(),
        },
    );
    wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::CharacterMoved { .. })
    })
    .await;

    // Logs are appended to the root scene the client is in, so the append
    // broadcast is observable here. (The moved character already appended a
    // `character-came` entry to the tavern log.)
    bridge.send_client_frame(
        1,
        ClientFrame::AppendLog {
            scene_id: "/".to_string(),
            entry: Some(TinContent::from("hello")),
        },
    );
    wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::LogEventAppended { .. })
    })
    .await;

    // Issue #199: the room-wide default permission replaced the `done` flag.
    bridge.send_client_frame(
        1,
        ClientFrame::SetDefaultPermission {
            permission: RoomPermissionLevel::Viewer,
        },
    );
    wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::PermissionsUpdated { .. })
    })
    .await;

    // Graceful shutdown persists the final state and moves the head alias.
    assert!(
        spawner.shutdown_room(ROOM_ID).await,
        "the in-process room must be tracked"
    );
    let head = wait_for_alias_head(cellar.as_ref(), ROOM_ID).await;
    manager.remove_room(ROOM_ID).await;

    // A new bridge must restore the room from the alias, not start empty.
    let restored = manager
        .get_or_create_room(ROOM_ID, account_id)
        .await
        .expect("the aliased head must restore the room");

    // Export after a restore is a required #192 path: the archive comes from
    // the restored room and must not be empty. banquette builds the ZIP itself
    // since Issue #193, so this also round-trips the archive format.
    let export = restored
        .export_room(Some(account_id), true)
        .await
        .expect("export of the restored room");
    let room_data = alhalte_banquette::export::RoomArchive::load_from_slice(&export)
        .expect("the exported ZIP must be readable")
        .room;

    assert_eq!(room_data.room_id, ROOM_ID);
    assert_eq!(
        room_data.default_permission,
        RoomPermissionLevel::Viewer,
        "default permission must be restored"
    );
    assert_eq!(room_data.chunk_exponent, 8);
    assert!(room_data.scenes.contains_key("/"));
    let tavern = room_data.scenes.get("tavern").expect("tavern restored");
    assert_eq!(
        <&str>::try_from(tavern.states.get("custom::weather").unwrap()).unwrap(),
        "rain"
    );
    assert_eq!(tavern.biblio.head, (0, 1));
    // The character was created in `/` and then moved to `tavern`, so the root
    // log holds the `character-gone` event followed by the appended "hello"
    // (Issue #160: creation assigns a scene membership).
    assert_eq!(
        room_data
            .scenes
            .get("/")
            .expect("root scene restored")
            .biblio
            .head,
        (0, 2)
    );
    assert!(tavern.present_characters.contains(&character_id));
    assert_eq!(room_data.character_biblio.len(), 1);
    // Issue #199: room permissions are part of `RoomData`, not `"/"` state.
    assert_eq!(
        room_data.permissions.get(&ADMIN),
        Some(&RoomPermissionLevel::Admin),
        "administrator set must be restored"
    );
    assert!(
        !room_data
            .scenes
            .get("/")
            .unwrap()
            .states
            .contains_key("std::admins"),
        "room permissions must not be mirrored into scene state"
    );

    // The restored banquette serves the same data over the client protocol.
    let mut rx = restored.register_client(2, account_id, session_id).await;
    restored.send_client_frame(2, ClientFrame::ListScenes);
    let scene_list = wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::SceneList { .. })
    })
    .await;
    match scene_list {
        ServerFrame::SceneList { scenes } => {
            assert!(scenes.iter().any(|s| s.id == "/"));
            assert!(scenes.iter().any(|s| s.id == "tavern"));
        }
        _ => unreachable!(),
    }

    restored.send_client_frame(
        2,
        ClientFrame::QueryState {
            scene_id: "tavern".to_string(),
        },
    );
    let snapshot = wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::StateSnapshot { .. })
    })
    .await;
    match snapshot {
        ServerFrame::StateSnapshot { states, .. } => {
            assert_eq!(
                <&str>::try_from(states.get("custom::weather").unwrap()).unwrap(),
                "rain"
            );
        }
        _ => unreachable!(),
    }

    // The head is still the alias target, and maitre-d stores no copy of it.
    assert_eq!(
        cellar.get_alias(&room_head_alias(ROOM_ID)).await.unwrap(),
        Some(head)
    );

    spawner.shutdown_room(ROOM_ID).await;
}

// spec: alhalte-maitre-d/room-head 0003 the heartbeat moves the head alias
#[tokio::test]
async fn test_heartbeat_moves_the_room_head_alias() {
    let temp_dir = tempdir().unwrap();
    let db = Database::new_in_memory().unwrap();
    let (account_id, _session_id) = registered_room(&db);

    let cellar = Arc::new(InMemoryCellarSink::new());
    // A 500 ms heartbeat leaves a comfortable window to read the alias (a
    // subsequent persist moves it and unregisters the previous head).
    let spawner = Arc::new(
        InProcessBanquetteSpawner::new(temp_dir.path().to_path_buf(), cellar.clone(), 8)
            .with_heartbeat_interval(Duration::from_millis(500)),
    );
    let manager = RoomBridgeManager::new(spawner.clone());

    let bridge = manager
        .get_or_create_room(ROOM_ID, account_id)
        .await
        .expect("new room starts");
    let mut rx = bridge.register_client(1, account_id, 1).await;
    bridge.send_client_frame(
        1,
        ClientFrame::CreateScene {
            scene_id: "garden".to_string(),
            inherit_juices: false,
            name: None,
        },
    );
    wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::SceneCreated { .. })
    })
    .await;

    // The aliased head is the RoomData tin of the current state and restores.
    let alias = room_head_alias(ROOM_ID);
    let mut restored = None;
    for _ in 0..10 {
        let Some(head) = cellar.get_alias(&alias).await.unwrap() else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        match Room::load_from_cellar(cellar.as_ref(), &head, ROOM_ID).await {
            Ok(room) => {
                restored = Some(room);
                break;
            }
            // A heartbeat may have superseded the head between read and load.
            Err(_) => continue,
        }
    }
    let restored = restored.expect("the aliased head must be loadable");
    assert!(restored.scene_biblio.contains_key("garden"));

    spawner.shutdown_room(ROOM_ID).await;
}

// spec: alhalte-maitre-d/room-head 0004 a head that cannot be restored fails the spawn
#[tokio::test]
async fn test_missing_or_corrupt_head_is_not_replaced_by_an_empty_room() {
    let temp_dir = tempdir().unwrap();
    let db = Database::new_in_memory().unwrap();
    let (account_id, session_id) = registered_room(&db);

    let cellar = Arc::new(InMemoryCellarSink::new());
    let alias = room_head_alias(ROOM_ID);
    let spawner = Arc::new(InProcessBanquetteSpawner::new(
        temp_dir.path().to_path_buf(),
        cellar.clone(),
        8,
    ));
    let manager = RoomBridgeManager::new(spawner.clone());
    let state = AppState::new(
        db.clone(),
        "salt",
        Arc::new(MockOAuthProvider::new()),
        manager.clone(),
    );
    let app = create_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // 1. The alias points at a tin that is not stored.
    let missing = TinId([0xABu8; 32]);
    cellar.set_alias(&alias, &missing).await.unwrap();
    let err = manager
        .get_or_create_room(ROOM_ID, account_id)
        .await
        .err()
        .expect("a missing head must fail the spawn");
    assert!(
        err.to_string().contains("failed to restore room"),
        "clear restore error expected, got: {err}"
    );
    assert_eq!(cellar.get_alias(&alias).await.unwrap(), Some(missing));

    // The export route reports a 5xx instead of an empty ZIP.
    let response = reqwest::Client::new()
        .get(format!(
            "http://{addr}/api/room/{ROOM_ID_HEX}/export/zip?account_id={account_id}&session_id={session_id}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        reqwest::StatusCode::INTERNAL_SERVER_ERROR
    );
    let body = response.text().await.unwrap();
    assert!(body.contains("error"), "error body expected, got {body}");
    assert_eq!(cellar.get_alias(&alias).await.unwrap(), Some(missing));

    // 2. The aliased tin exists but does not decode into a RoomData tin.
    let garbage = TinId([0xCDu8; 32]);
    cellar
        .store_tin(ADMIN, 0, b"garbled room head", &garbage, None)
        .await
        .unwrap();
    cellar.set_alias(&alias, &garbage).await.unwrap();
    let err = manager
        .get_or_create_room(ROOM_ID, account_id)
        .await
        .err()
        .expect("a garbled head must fail the spawn");
    assert!(
        err.to_string().contains("failed to restore room"),
        "clear restore error expected, got: {err}"
    );
    assert_eq!(cellar.get_alias(&alias).await.unwrap(), Some(garbage));
}

// spec: alhalte-maitre-d/room-head 0005 internal credential + retention end to end
#[tokio::test]
async fn test_internal_service_token_store_and_old_head_retention() {
    let (addr, service, _dir) = spawn_cellar(Some("test-service-token")).await;
    let sink =
        HttpCellarSink::new(format!("http://{addr}")).with_service_token("test-service-token");
    let alias = room_head_alias(ROOM_ID);

    let mut room = Room::new(ROOM_ID, ADMIN, 8).unwrap();
    room.create_scene(ADMIN, "tavern", None).unwrap();
    room.update_scene_state(
        ADMIN,
        "tavern",
        "custom::weather".to_string(),
        TinContent::from("rain"),
    )
    .unwrap();

    // The store succeeds without any user session; only the service token
    // authorizes it, and the same token moves the head alias.
    let first_head = room.persist(&sink).await.expect("token store");
    assert_eq!(room.head_tin, Some(first_head));
    assert_eq!(sink.get_alias(&alias).await.unwrap(), Some(first_head));
    assert!(service.download(&first_head, None).await.is_ok());

    // A second persist moves the alias and unregisters the superseded head so GC
    // can reclaim it.
    room.update_scene_state(
        ADMIN,
        "tavern",
        "custom::weather".to_string(),
        TinContent::from("snow"),
    )
    .unwrap();
    let second_head = room.persist(&sink).await.expect("token store");
    assert_ne!(first_head, second_head);
    assert_eq!(
        sink.get_alias(&alias).await.unwrap(),
        Some(second_head),
        "the alias is the only head pointer"
    );
    assert!(
        service.download(&first_head, None).await.is_err(),
        "the old head reference must be unregistered"
    );
    let stats = service.run_gc().await.unwrap();
    assert!(
        stats.deleted_files >= 1,
        "GC should reclaim the old head file, got {stats:?}"
    );
    // The aliased head survives GC and restores the latest state.
    assert!(service.download(&second_head, None).await.is_ok());
    let restored = Room::load_or_create(&sink, ROOM_ID, ADMIN, 8)
        .await
        .expect("the alias must restore through the internal credential");
    assert_eq!(
        <&str>::try_from(
            restored
                .scene_biblio
                .get("tavern")
                .unwrap()
                .state
                .get("custom::weather")
                .unwrap()
        )
        .unwrap(),
        "snow"
    );

    // A sink without the token is rejected by the cellar verifier (401).
    let untokened = HttpCellarSink::new(format!("http://{addr}"));
    let err = room
        .persist(&untokened)
        .await
        .expect_err("session-less internal write without a token must fail");
    assert!(
        format!("{err}").contains("401") || format!("{err}").contains("Unexpected response status"),
        "expected an authorization failure, got: {err}"
    );
    // The failed store did not advance the head or move the alias.
    assert_eq!(room.head_tin, Some(second_head));
    assert_eq!(sink.get_alias(&alias).await.unwrap(), Some(second_head));
    assert!(service.download(&second_head, None).await.is_ok());
}

// spec: alhalte-maitre-d/room-head 0006 the process spawner passes no --room-tin
// spec: alhalte-bistrot/secrets 0003 secrets are forwarded as file paths, never argv
#[test]
fn test_process_spawner_forwards_no_room_tin_and_a_token_file() {
    let token_path = std::path::Path::new("/run/alhalte/secrets/cellar-service-token");
    let spawner = ProcessBanquetteSpawner::new(
        "/usr/local/bin/alhalte-banquette",
        "/run/alhalte",
        "http://127.0.0.1:8081",
        8,
    )
    .with_service_token_file(token_path);
    let socket = std::path::Path::new("/run/alhalte/banquette-1.sock");

    let args = spawner.command_args(1, 42, socket);
    assert!(
        !args.iter().any(|arg| arg == "--room-tin"),
        "banquette restores itself from cellar, so no restore flag may be passed"
    );
    assert!(
        args.windows(2)
            .any(|w| w[0] == "--room-id" && w[1] == "0000000000000001")
    );
    assert!(
        args.windows(2)
            .any(|w| w[0] == "--service-token-file" && w[1] == token_path.display().to_string())
    );
    assert!(
        !args.iter().any(|arg| arg == "--service-token"),
        "the token value must never be passed as an argument"
    );

    // A value-only token is forwarded through the environment, not argv.
    let value_only = ProcessBanquetteSpawner::new(
        "/usr/local/bin/alhalte-banquette",
        "/run/alhalte",
        "http://127.0.0.1:8081",
        8,
    )
    .with_service_token("secret-token");
    let args = value_only.command_args(1, 42, socket);
    assert!(
        !args.iter().any(|arg| arg == "secret-token"),
        "the token value must never be passed as an argument"
    );

    // Debug must not leak the token.
    let debug = format!("{value_only:?}");
    assert!(
        !debug.contains("secret-token"),
        "token leaked in Debug: {debug}"
    );
    assert!(debug.contains("<redacted>"));
}

// spec: alhalte-restaurant/service-token 0002 the default Restaurant.toml persists room state
// spec: alhalte-restaurant/secrets 0006 the default config injects the token as a file
#[tokio::test]
async fn test_default_restaurant_config_authorizes_room_persistence() {
    let config = default_restaurant_config();
    let token = config
        .cellar
        .service_token
        .as_deref()
        .expect("the default Restaurant.toml must configure an internal service token")
        .to_string();

    // cafe and bistrot pass the same secret file to both long-lived services,
    // and neither argument list carries the value.
    let token_path = config
        .secrets_dir()
        .join("cellar-service-token")
        .display()
        .to_string();
    let maitre_args = alhalte_restaurant::generate_maitre_d_args(
        &config,
        &alhalte_restaurant::MaitreDArgsOptions::default(),
    );
    let cellar_args = alhalte_restaurant::generate_cellar_args(&config);
    assert_eq!(
        arg_after(&maitre_args, "--service-token-file"),
        Some(token_path.as_str())
    );
    assert_eq!(
        arg_after(&cellar_args, "--service-token-file"),
        Some(token_path.as_str())
    );
    for args in [&maitre_args, &cellar_args] {
        assert!(!args.contains(&token));
        assert!(!args.iter().any(|arg| arg == "--service-token"));
    }

    // maitre-d forwards the injected file path to every spawned banquette.
    let spawner = ProcessBanquetteSpawner::new(
        "/usr/local/bin/alhalte-banquette",
        "/run/alhalte",
        "http://127.0.0.1:8081",
        config.banquette.chunk_size_exponent,
    )
    .with_service_token_file(
        arg_after(&maitre_args, "--service-token-file")
            .expect("maitre-d token file forwarded to banquette"),
    );
    let banquette_args = spawner.command_args(
        ROOM_ID,
        ADMIN,
        std::path::Path::new("/run/alhalte/banquette.sock"),
    );
    assert_eq!(
        arg_after(&banquette_args, "--service-token-file"),
        Some(token_path.as_str())
    );
    assert!(!banquette_args.contains(&token));
    assert!(
        !banquette_args.iter().any(|arg| arg == "--room-tin"),
        "the head is read from cellar, not passed by maitre-d"
    );

    // With the real session verifier and the default token, the internal
    // RoomData store is accepted (no 401), moves the head alias, and restores.
    let (addr, service, _dir) = spawn_cellar(Some(token.as_str())).await;
    let sink = HttpCellarSink::new(format!("http://{addr}")).with_service_token(token.as_str());
    let alias = room_head_alias(ROOM_ID);
    let mut room = Room::new(ROOM_ID, ADMIN, config.banquette.chunk_size_exponent).unwrap();
    room.create_scene(ADMIN, "tavern", None).unwrap();
    let head = room
        .persist(&sink)
        .await
        .expect("the default local configuration must authorize persistence");
    assert_eq!(sink.get_alias(&alias).await.unwrap(), Some(head));
    assert!(service.download(&head, None).await.is_ok());
    let restored = Room::load_or_create(&sink, ROOM_ID, ADMIN, 8)
        .await
        .expect("the persisted room must restore through the same token");
    assert!(restored.scene_biblio.contains_key("tavern"));
}

// spec: alhalte-maitre-d/room-head 0007 graceful shutdown_room sends ShutdownRoom and moves head (Issue #291)
#[cfg(unix)]
#[tokio::test]
async fn test_manager_shutdown_room_gracefully_persists_final_state() {
    let temp_dir = tempdir().unwrap();
    let db = Database::new_in_memory().unwrap();
    let (account_id, _session_id) = registered_room(&db);

    let cellar = Arc::new(InMemoryCellarSink::new());
    // Heartbeat is set long so the test persists only via ShutdownRoom
    let spawner = Arc::new(
        InProcessBanquetteSpawner::new(temp_dir.path().to_path_buf(), cellar.clone(), 8)
            .with_heartbeat_interval(Duration::from_secs(3600)),
    );
    let manager = RoomBridgeManager::new(spawner);

    let bridge = manager
        .get_or_create_room(ROOM_ID, account_id)
        .await
        .expect("new room starts");
    let mut rx = bridge.register_client(1, account_id, 1).await;
    bridge.send_client_frame(
        1,
        ClientFrame::CreateScene {
            scene_id: "parlor".to_string(),
            inherit_juices: false,
            name: None,
        },
    );
    wait_for_frame(&mut rx, |frame| {
        matches!(frame, ServerFrame::SceneCreated { .. })
    })
    .await;

    // Gracefully shutting down the room via RoomBridgeManager sends ShutdownRoom
    // frame over IPC, waits for banquette to persist the final state, and reaps it.
    let had_room = manager.shutdown_room(ROOM_ID).await;
    assert!(had_room, "the active room bridge must have been present");

    // The head alias in cellar must be updated with the newly created scene
    let head = wait_for_alias_head(cellar.as_ref(), ROOM_ID).await;
    let restored = Room::load_from_cellar(cellar.as_ref(), &head, ROOM_ID)
        .await
        .expect("head must be loadable");
    assert!(
        restored.scene_biblio.contains_key("parlor"),
        "the final scene state must be persisted"
    );
}

// spec: alhalte-maitre-d/room-head 0008 graceful shutdown_all persists all active rooms (Issue #291)
#[cfg(unix)]
#[tokio::test]
async fn test_manager_shutdown_all_gracefully_persists_all_active_rooms() {
    let temp_dir = tempdir().unwrap();
    let db = Database::new_in_memory().unwrap();
    let (account_id, _session_id) = registered_room(&db);

    let room_1: u64 = 0x1001;
    let room_2: u64 = 0x1002;

    let cellar = Arc::new(InMemoryCellarSink::new());
    let spawner = Arc::new(
        InProcessBanquetteSpawner::new(temp_dir.path().to_path_buf(), cellar.clone(), 8)
            .with_heartbeat_interval(Duration::from_secs(3600)),
    );
    let manager = RoomBridgeManager::new(spawner);

    let bridge_1 = manager
        .get_or_create_room(room_1, account_id)
        .await
        .expect("room 1 starts");
    let mut rx_1 = bridge_1.register_client(1, account_id, 1).await;
    bridge_1.send_client_frame(
        1,
        ClientFrame::CreateScene {
            scene_id: "library".to_string(),
            inherit_juices: false,
            name: None,
        },
    );
    wait_for_frame(&mut rx_1, |frame| {
        matches!(frame, ServerFrame::SceneCreated { .. })
    })
    .await;

    let bridge_2 = manager
        .get_or_create_room(room_2, account_id)
        .await
        .expect("room 2 starts");
    let mut rx_2 = bridge_2.register_client(2, account_id, 1).await;
    bridge_2.send_client_frame(
        2,
        ClientFrame::CreateScene {
            scene_id: "observatory".to_string(),
            inherit_juices: false,
            name: None,
        },
    );
    wait_for_frame(&mut rx_2, |frame| {
        matches!(frame, ServerFrame::SceneCreated { .. })
    })
    .await;

    // Shutdown all active rooms at once
    manager.shutdown_all().await;

    // Both room aliases must be present and contain their final states
    let head_1 = wait_for_alias_head(cellar.as_ref(), room_1).await;
    let restored_1 = Room::load_from_cellar(cellar.as_ref(), &head_1, room_1)
        .await
        .expect("room 1 head must be loadable");
    assert!(restored_1.scene_biblio.contains_key("library"));

    let head_2 = wait_for_alias_head(cellar.as_ref(), room_2).await;
    let restored_2 = Room::load_from_cellar(cellar.as_ref(), &head_2, room_2)
        .await
        .expect("room 2 head must be loadable");
    assert!(restored_2.scene_biblio.contains_key("observatory"));
}

#[cfg(unix)]
fn write_executable_script(path: &std::path::Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, content).unwrap();
    let mut perms = std::fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).unwrap();
}

// spec: alhalte-maitre-d/spawner 0001 spawned child processes are tracked and reaped automatically on exit (Issue #292)
#[cfg(unix)]
#[tokio::test]
async fn test_process_spawner_reaps_exited_child_automatically() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("short-lived-banquette.sh");
    write_executable_script(&script, "#!/bin/sh\nsleep 0.05\nexit 0\n");

    let spawner = ProcessBanquetteSpawner::new(
        &script,
        dir.path().join("sockets"),
        "http://127.0.0.1:8081",
        8,
    );

    spawner
        .spawn_banquette(ROOM_ID, ADMIN)
        .await
        .expect("spawn succeeds");
    let pid = spawner
        .tracked_pid(ROOM_ID)
        .await
        .expect("spawned child PID must be tracked");

    // Wait for the background reaper task to observe the child's exit and remove it.
    let mut reaped = false;
    for _ in 0..50 {
        if spawner.tracked_pid(ROOM_ID).await.is_none() {
            reaped = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        reaped,
        "ProcessBanquetteSpawner must reap the child and remove its tracking entry"
    );
    assert_eq!(spawner.tracked_room_count().await, 0);

    // On Linux, a reaped process no longer exists in `/proc/<pid>`.
    let proc_stat = std::path::PathBuf::from(format!("/proc/{pid}/stat"));
    if std::path::Path::new("/proc").is_dir() {
        assert!(
            !proc_stat.exists(),
            "reaped child (pid={pid}) must not remain as a zombie in /proc"
        );
    }
}

// spec: alhalte-maitre-d/spawner 0002 respawning the same room stops and reaps the previous child before starting the replacement (Issue #292)
#[cfg(unix)]
#[tokio::test]
async fn test_process_spawner_stops_previous_child_before_respawning_same_room() {
    let dir = tempdir().unwrap();
    let log_file = dir.path().join("lifecycle.log");
    let script = dir.path().join("trapping-banquette.sh");
    write_executable_script(
        &script,
        &format!(
            "#!/bin/sh\n\
             SOCKET=\"\"\n\
             while [ $# -gt 0 ]; do\n\
               if [ \"$1\" = \"--socket\" ]; then SOCKET=\"$2\"; shift 2; else shift; fi\n\
             done\n\
             touch \"$SOCKET\"\n\
             echo \"start:$$\" >> \"{}\"\n\
             trap 'echo \"stop:$$\" >> \"{}\"; rm -f \"$SOCKET\"; exit 0' TERM INT\n\
             while true; do sleep 0.02; done\n",
            log_file.display(),
            log_file.display()
        ),
    );

    let spawner = ProcessBanquetteSpawner::new(
        &script,
        dir.path().join("sockets"),
        "http://127.0.0.1:8081",
        8,
    )
    .with_shutdown_timeout(Duration::from_secs(2));

    let endpoint1 = spawner
        .spawn_banquette(ROOM_ID, ADMIN)
        .await
        .expect("first spawn succeeds");
    let pid1 = spawner
        .tracked_pid(ROOM_ID)
        .await
        .expect("first child is tracked");

    let BanquetteEndpoint::UnixSocket(socket_path) = &endpoint1;
    // Wait until the first script creates its socket marker and writes its start line.
    for _ in 0..50 {
        if socket_path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(socket_path.exists(), "first child created its socket file");

    // Respawn the same room: the first child must be stopped and reaped BEFORE
    // the second child is launched, so they never fight over the socket or head alias.
    let endpoint2 = spawner
        .spawn_banquette(ROOM_ID, ADMIN)
        .await
        .expect("second spawn succeeds");
    assert_eq!(endpoint1, endpoint2);
    let pid2 = spawner
        .tracked_pid(ROOM_ID)
        .await
        .expect("second child is tracked");
    assert_ne!(pid1, pid2, "replacement must be a fresh process");

    // Wait for the second child to record its start line.
    for _ in 0..50 {
        if let Ok(text) = std::fs::read_to_string(&log_file)
            && text.contains(&format!("start:{pid2}"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let log = std::fs::read_to_string(&log_file).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(
        lines,
        vec![
            format!("start:{pid1}"),
            format!("stop:{pid1}"),
            format!("start:{pid2}"),
        ],
        "previous child must stop completely before the new child starts"
    );

    // Shut down the remaining room and verify socket cleanup.
    assert!(spawner.shutdown_room(ROOM_ID).await);
    assert_eq!(spawner.tracked_room_count().await, 0);
    assert!(
        !socket_path.exists(),
        "UNIX socket file must be cleaned up after shutdown"
    );
}

// spec: alhalte-maitre-d/spawner 0003 unresponsive child processes are force-killed and reaped after the shutdown timeout (Issue #292)
#[cfg(unix)]
#[tokio::test]
async fn test_process_spawner_force_kills_unresponsive_child_and_cleans_up_socket() {
    let dir = tempdir().unwrap();
    let ready_file = dir.path().join("ready");
    let script = dir.path().join("stubborn-banquette.sh");
    // Ignores SIGTERM so the spawner has to fall back to SIGKILL after the timeout.
    write_executable_script(
        &script,
        &format!(
            "#!/bin/sh\n\
             trap '' TERM INT\n\
             SOCKET=\"\"\n\
             while [ $# -gt 0 ]; do\n\
               if [ \"$1\" = \"--socket\" ]; then SOCKET=\"$2\"; shift 2; else shift; fi\n\
             done\n\
             touch \"$SOCKET\"\n\
             touch \"{}\"\n\
             while true; do sleep 1; done\n",
            ready_file.display()
        ),
    );

    let spawner = ProcessBanquetteSpawner::new(
        &script,
        dir.path().join("sockets"),
        "http://127.0.0.1:8081",
        8,
    )
    .with_shutdown_timeout(Duration::from_millis(100));

    let endpoint = spawner
        .spawn_banquette(ROOM_ID, ADMIN)
        .await
        .expect("spawn succeeds");
    let pid = spawner
        .tracked_pid(ROOM_ID)
        .await
        .expect("stubborn child is tracked");
    let BanquetteEndpoint::UnixSocket(socket_path) = &endpoint;

    for _ in 0..50 {
        if ready_file.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        ready_file.exists(),
        "stubborn child installed its signal ignore"
    );
    assert!(socket_path.exists());

    // `shutdown_all` waits for the 100 ms grace period, then kills and reaps the child.
    spawner.shutdown_all().await;
    assert_eq!(spawner.tracked_room_count().await, 0);
    assert!(
        !socket_path.exists(),
        "socket file must be removed even when the child was force-killed"
    );

    if std::path::Path::new("/proc").is_dir() {
        assert!(
            !std::path::PathBuf::from(format!("/proc/{pid}/stat")).exists(),
            "force-killed child (pid={pid}) must be reaped"
        );
    }
}
