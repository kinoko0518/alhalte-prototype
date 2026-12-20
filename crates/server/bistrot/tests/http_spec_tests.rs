//! Integration tests verifying `alhalte-maitre-d` against `ARCHITECTURE.md`.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use carte::config::{AccessPolicy, RestaurantConfig};
use carte::{Address64, ManifestId, RoomId, TinId, UserId};
use futures_util::StreamExt;
use rusqlite::Connection;
use tempfile::TempDir;
use tower::ServiceExt;
use zip::CompressionMethod;

use maitre_d::types::{
    AuthResponse, CellarListResponse, CellarStoreResponse, ChannelAppendResponse,
    ChannelCatchupResponse, CurrentResponse, ManifestListResponse, ManifestNewResponse,
    NewRoomResponse, RegisterResponse, RequirementResponse, RoomListResponse, SnapshotGetResponse,
    SnapshotTakeResponse, StateMutateResponse, StateReadResponse, UserProfile, UsersBatchResponse,
};
use maitre_d::{MaitreD, MaitreDError, scan_room_db_paths};

const TEST_PEPPER: &[u8] = b"super-secret-pepper-for-tests";

fn test_config(dir: &TempDir) -> RestaurantConfig {
    let mut cfg = RestaurantConfig::default();
    cfg.restaurant.data_dir = dir.path().to_path_buf();
    cfg.restaurant.secure_cookie = true;
    cfg
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    headers: Vec<(&str, &str)>,
    body: impl Into<Body>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        builder = builder.header(k, v);
    }
    let req = builder.body(body.into()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let resp_headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, resp_headers, bytes)
}

fn parse_toml<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> T {
    let s = std::str::from_utf8(bytes).unwrap();
    toml::from_str(s).unwrap_or_else(|e| panic!("failed to parse TOML ({e}):\n{s}"))
}

fn extract_set_cookie_pair(headers: &axum::http::HeaderMap) -> String {
    let raw = headers
        .get(header::SET_COOKIE)
        .expect("missing Set-Cookie")
        .to_str()
        .unwrap();
    raw.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn empty_pepper_is_rejected_and_db_schema_uses_wal() {
    // spec: ARCHITECTURE.md ALHALTE_PEPPER fail-closed & maitre-d SQLite WAL + synchronous=FULL
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);

    let err = MaitreD::open(cfg.clone(), Vec::new()).unwrap_err();
    assert!(matches!(err, MaitreDError::MissingPepper));

    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let db_path = dir.path().join("maitre-d").join("maitre-d.db");
    assert!(db_path.exists());

    let conn = Connection::open(&db_path).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_ascii_lowercase(), "wal");

    let mut tables = Vec::new();
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap();
    for row in stmt.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        tables.push(row.unwrap());
    }
    assert!(tables.contains(&"accounts".to_string()));
    assert!(tables.contains(&"session".to_string()));
    assert!(tables.contains(&"room".to_string()));

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn requirement_register_with_icon_auth_current_logout_and_csrf() {
    // spec: ARCHITECTURE.md maitre-d requirement/register/auth/current/logout & Cookie/CSRF
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // GET /maitre-d/requirement
    let (status, headers, body) = send(
        &app,
        Method::GET,
        "/maitre-d/requirement",
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("application/toml")
    );
    let req_doc: RequirementResponse = parse_toml(&body);
    assert!(!req_doc.register.username.is_empty());
    assert!(!req_doc.register.password.is_empty());
    assert!(!req_doc.register.dispname.is_empty());
    assert!(!req_doc.register.icon.is_empty());
    assert!(!req_doc.login.username.is_empty());
    assert!(!req_doc.login.password.is_empty());

    // CSRF rejection on POST without Content-Type or X-Alhalte-CSRF: 1
    let (status, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/json")],
        r#"username = "alice"
password = "pw"
dispname = "Alice""#,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // X-Alhalte-CSRF: 1 (case-insensitive) bypasses Content-Type check
    let (status, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("x-alhalte-csrf", "1")],
        r#"username = "BAD"
password = "pw"
dispname = "Bad""#,
    )
    .await;
    // Username fails [a-z0-9_]{3,32} -> 400 (passed CSRF!)
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Invalid short/long usernames
    for bad in ["ab", "A_user", "has-dash", &"a".repeat(33)] {
        let payload = format!("username = \"{bad}\"\npassword = \"pw\"\ndispname = \"User\"");
        let (st, _, _) = send(
            &app,
            Method::POST,
            "/maitre-d/register",
            vec![("Content-Type", "application/toml")],
            payload,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "expected 400 for {bad}");
    }

    // Register Alice with data:image/webp;base64 icon -> auto-stored in cellar
    let icon_raw = b"RIFFwebp-icon-bytes";
    let icon_data_uri = format!("data:image/webp;base64,{}", STANDARD.encode(icon_raw));
    let reg_body = format!(
        "username = \"alice_01\"\npassword = \"hunter2\"\ndispname = \"Alice\"\nicon = \"{icon_data_uri}\""
    );
    let (status, _, body) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        reg_body,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let reg_res: RegisterResponse = parse_toml(&body);
    assert_eq!(reg_res.username, "alice_01");
    assert_eq!(reg_res.dispname, "Alice");
    let icon_tin = reg_res.icon.expect("icon tin_id should be returned");
    assert_eq!(icon_tin, TinId::hash_bytes(icon_raw));

    // Verify icon actually exists in cellar and belongs to alice_01
    assert!(maitre.cellar().claim(icon_tin).unwrap());
    assert_eq!(maitre.cellar().download(icon_tin).unwrap(), icon_raw);
    let alice_tins = maitre.cellar().list(reg_res.user_id).unwrap();
    assert_eq!(alice_tins.len(), 1);
    assert_eq!(alice_tins[0].tin_id, icon_tin);
    assert_eq!(
        alice_tins[0].meta,
        "filename = \"icon.webp\"\nmimetype = \"image/webp\"\n"
    );

    // Duplicate registration returns 409 Conflict
    let (status, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice_01\"\npassword = \"x\"\ndispname = \"Dup\"",
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Wrong password returns 401
    let (status, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice_01\"\npassword = \"wrong\"",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Successful auth returns 200, TOML body, and Set-Cookie with HttpOnly; SameSite=Lax; Secure
    let (status, headers, body) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice_01\"\npassword = \"hunter2\"",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let set_cookie = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(set_cookie.starts_with("alhalte_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Path=/"));
    assert!(set_cookie.contains("Secure"));
    let cookie_kv = extract_set_cookie_pair(&headers);

    let auth_res: AuthResponse = parse_toml(&body);
    assert_eq!(auth_res.user_id, reg_res.user_id);
    assert_eq!(auth_res.username, "alice_01");
    assert_eq!(auth_res.icon, Some(icon_tin));

    // Verify pepper mismatch on another MaitreD instance opening same DB rejects auth!
    let mut cfg_other = test_config(&dir);
    cfg_other.restaurant.secure_cookie = false;
    let maitre_wrong_pepper = MaitreD::open(cfg_other, b"different-pepper".to_vec()).unwrap();
    let (status_wrong_pepper, _, _) = send(
        &bistrot::build_api_router(maitre_wrong_pepper.clone()),
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice_01\"\npassword = \"hunter2\"",
    )
    .await;
    assert_eq!(status_wrong_pepper, StatusCode::UNAUTHORIZED);
    maitre_wrong_pepper.shutdown_all().await;

    // GET /maitre-d/current unauthenticated -> 401
    let (status, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/current",
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // GET /maitre-d/current via Cookie -> 200
    let (status, _, body) = send(
        &app,
        Method::GET,
        "/maitre-d/current",
        vec![("Cookie", &cookie_kv)],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cur: CurrentResponse = parse_toml(&body);
    assert_eq!(cur.user_id, reg_res.user_id);
    assert_eq!(cur.dispname, "Alice");

    // GET /maitre-d/current via Authorization: Bearer -> 200
    let bearer = format!("Bearer {}", auth_res.session_id.to_hex());
    let (status, _, body) = send(
        &app,
        Method::GET,
        "/maitre-d/current",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cur2: CurrentResponse = parse_toml(&body);
    assert_eq!(cur2.user_id, reg_res.user_id);

    // POST /maitre-d/logout -> 204 + Max-Age=0 cookie, invalidates session
    let (status, headers, _) = send(
        &app,
        Method::POST,
        "/maitre-d/logout",
        vec![("Cookie", &cookie_kv), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let clear_cookie = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(clear_cookie.contains("Max-Age=0"));

    let (status, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/current",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn policies_and_user_resolution_and_cellar_endpoints() {
    // spec: ARCHITECTURE.md account-policy/room-policy/asset-policy, user/{username}, users, cellar HTTP
    let dir = TempDir::new().unwrap();

    // First register two users while public
    let mut cfg = test_config(&dir);
    cfg.restaurant.secure_cookie = false;
    let maitre_pub = MaitreD::open(cfg.clone(), TEST_PEPPER.to_vec()).unwrap();
    let app_pub = bistrot::build_api_router(maitre_pub.clone());

    let (st, _, b1) = send(
        &app_pub,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw1\"\ndispname = \"Alice\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let u1: RegisterResponse = parse_toml(&b1);

    let (st, _, b2) = send(
        &app_pub,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        format!(
            "username = \"bob\"\npassword = \"pw2\"\ndispname = \"Bob\"\nicon = \"{}\"",
            STANDARD.encode(b"bob-icon")
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let u2: RegisterResponse = parse_toml(&b2);

    let (st, _, auth_b) = send(
        &app_pub,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw1\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let auth: AuthResponse = parse_toml(&auth_b);
    let bearer = format!("Bearer {}", auth.session_id.to_hex());
    maitre_pub.shutdown_all().await;

    // Now reopen with all policies set to Private
    cfg.maitre_d.account_policy = AccessPolicy::Private;
    cfg.maitre_d.room_policy = AccessPolicy::Private;
    cfg.cellar.asset_policy = AccessPolicy::Private;
    cfg.cellar.bindable_per_account = 1; // 1 MiB
    cfg.cellar.inode_per_account = 2;

    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // account_policy = Private -> 403 on requirement & register
    let (st, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/requirement",
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"charlie\"\npassword = \"pw\"\ndispname = \"Charlie\"",
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // room_policy = Private -> 403 on new-room
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![("Authorization", &bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // user/{username}: 401 unauth, 400 invalid, 404 missing, 200 found
    let (st, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/user/bob",
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/user/Invalid!",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/user/nobody_here",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    let (st, _, body) = send(
        &app,
        Method::GET,
        "/maitre-d/user/bob",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bob_profile: UserProfile = parse_toml(&body);
    assert_eq!(bob_profile.user_id, u2.user_id);
    assert_eq!(bob_profile.dispname, "Bob");
    assert_eq!(bob_profile.icon, u2.icon);

    // POST /maitre-d/users (public batch resolution, max 128)
    let missing_id = UserId::random().unwrap();
    let batch_req = format!(
        "user_ids = [\"{}\", \"{}\", \"{}\"]",
        u1.user_id.to_hex(),
        missing_id.to_hex(),
        u2.user_id.to_hex()
    );
    let (st, _, body) = send(
        &app,
        Method::POST,
        "/maitre-d/users",
        vec![("Content-Type", "application/toml")],
        batch_req,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let batch_res: UsersBatchResponse = parse_toml(&body);
    assert_eq!(batch_res.users.len(), 2);

    // >128 items rejected with 400
    let too_many: Vec<String> = (0..129)
        .map(|_| format!("\"{}\"", UserId::random().unwrap().to_hex()))
        .collect();
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/users",
        vec![("Content-Type", "application/toml")],
        format!("user_ids = [{}]", too_many.join(", ")),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Cellar store / list / claim / download / abandon with asset_policy = Private
    let blob = b"hello cellar asset".to_vec();
    let (st, _, body) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/octet-stream"),
        ],
        blob.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let store_res: CellarStoreResponse = parse_toml(&body);
    assert_eq!(store_res.size, blob.len() as u64);

    // Unauthenticated claim/download blocked (401) because asset_policy = Private
    let dl_uri = format!("/cellar/{}/download", store_res.tin_id.to_hex());
    let claim_uri = format!("/cellar/{}/claim", store_res.tin_id.to_hex());
    let (st, _, _) = send(&app, Method::GET, &dl_uri, vec![], Body::empty()).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _, _) = send(&app, Method::GET, &claim_uri, vec![], Body::empty()).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Authenticated claim & download succeed
    let (st, _, _) = send(
        &app,
        Method::GET,
        &claim_uri,
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, hdrs, dl_bytes) = send(
        &app,
        Method::GET,
        &dl_uri,
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dl_bytes, blob);
    assert!(hdrs.contains_key(header::CACHE_CONTROL));

    // Cellar list
    let (st, _, body) = send(
        &app,
        Method::GET,
        "/cellar/list",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list_res: CellarListResponse = parse_toml(&body);
    assert_eq!(list_res.tins.len(), 1);
    assert_eq!(list_res.tins[0].tin_id, store_res.tin_id);

    // Oversized store (> 1 MiB) -> 413
    let too_big = vec![0xabu8; 1024 * 1024 + 10];
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/octet-stream"),
        ],
        too_big,
    )
    .await;
    assert_eq!(st, StatusCode::PAYLOAD_TOO_LARGE);

    // Abandon tin -> 204, subsequent claim/download -> 404
    let abandon_uri = format!("/cellar/{}/abandon", store_res.tin_id.to_hex());
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        &abandon_uri,
        vec![("Authorization", &bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    let (st, _, _) = send(
        &app,
        Method::GET,
        &claim_uri,
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn full_room_workflow_and_backup_zip_and_sse_notify() {
    // spec: ARCHITECTURE.md new-room/list/manifest/channel/state/snapshot/backup/notify/shutdown_all
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register & auth Alice
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"\ndispname = \"Alice Display\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let alice: RegisterResponse = parse_toml(&b);

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let auth: AuthResponse = parse_toml(&b);
    let bearer = format!("Bearer {}", auth.session_id.to_hex());

    // Create room -> 201
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        "room_meta = \"CoC Session 1\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let created: NewRoomResponse = parse_toml(&b);
    let room_hex = created.room_id.to_base64url();
    assert_eq!(room_hex.len(), 9);

    // Verify room DB path is listed by list_room_db_paths & scan_room_db_paths
    let paths = maitre.list_room_db_paths().unwrap();
    assert_eq!(paths.len(), 1);
    assert_eq!(scan_room_db_paths(dir.path()).unwrap(), paths);

    // GET /maitre-d/list returns created room
    let (st, _, b) = send(
        &app,
        Method::GET,
        "/maitre-d/list",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list: RoomListResponse = parse_toml(&b);
    assert_eq!(list.rooms.len(), 1);
    assert_eq!(list.rooms[0].room_id, created.room_id);
    assert_eq!(list.rooms[0].room_meta, "CoC Session 1");

    // GET manifest/list as unauthenticated user (default r-auth = 0b0110)
    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_hex}/manifest/list"),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let mlist: ManifestListResponse = parse_toml(&b);
    assert_eq!(mlist.manifests.len(), 1);
    assert_eq!(mlist.manifests[0].manifest_id, ManifestId::ROOT);

    // POST manifest/new (authenticated Alice)
    let scene_manifest = r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100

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
"#;
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_hex}/manifest/new"),
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        scene_manifest,
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let mnew: ManifestNewResponse = parse_toml(&b);
    assert_eq!(mnew.manifest_id, ManifestId(1));

    // Invalid manifest/set (e.g. [room] in manifest 1) -> 400
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &format!("/banquette/{room_hex}/manifest/{}/set", mnew.manifest_id.to_hex()),
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        "[meta]\nscheme = \"s\"\n[meta.auth]\ndefault = 4\n[room.auth]\ndefault = 7\n[room.postmask]\ndefault = 15\n",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Valid manifest/set updating scene manifest 1 (Alice has injected ownership in [meta.auth])
    let updated_manifest = format!(
        r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100
"{}" = 0b0111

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
        alice.user_id.to_hex()
    );
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &format!(
            "/banquette/{room_hex}/manifest/{}/set",
            mnew.manifest_id.to_hex()
        ),
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        updated_manifest,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Subscribe to SSE /notify BEFORE appending channel message
    let notify_req = Request::builder()
        .method(Method::GET)
        .uri(format!("/banquette/{room_hex}/notify"))
        .body(Body::empty())
        .unwrap();
    let notify_resp = app.clone().oneshot(notify_req).await.unwrap();
    assert_eq!(notify_resp.status(), StatusCode::OK);
    let mut notify_stream = notify_resp.into_body().into_data_stream();

    // Channel append (authenticated Alice -> seq 1) and (unauthenticated guest -> seq 2)
    let ch_addr = Address64::new(mnew.manifest_id, 1);
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_hex}/channel/{}/append", ch_addr.to_hex()),
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/octet-stream"),
        ],
        "hello world".as_bytes().to_vec(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let app1: ChannelAppendResponse = parse_toml(&b);
    assert_eq!(app1.seq, 1);

    // Invalid UTF-8 channel append is rejected with 400 Bad Request
    let (st, _, _) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_hex}/channel/{}/append", ch_addr.to_hex()),
        vec![("Content-Type", "application/octet-stream")],
        vec![0xffu8, 0x00, 0xfe],
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Unauthenticated UTF-8 channel append
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_hex}/channel/{}/append", ch_addr.to_hex()),
        vec![("Content-Type", "application/octet-stream")],
        "guest message".as_bytes().to_vec(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let app2: ChannelAppendResponse = parse_toml(&b);
    assert_eq!(app2.seq, 2);

    // Verify SSE stream received channel_head event frame
    let chunk = tokio::time::timeout(Duration::from_secs(2), notify_stream.next())
        .await
        .expect("timed out waiting for SSE frame")
        .unwrap()
        .unwrap();
    let sse_text = std::str::from_utf8(&chunk).unwrap();
    assert!(sse_text.contains("event: channel_head"));
    assert!(sse_text.contains("data: "));

    // Channel catchup ?after=0 and ?after=1
    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!(
            "/banquette/{room_hex}/channel/{}/catchup?after=0",
            ch_addr.to_hex()
        ),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let catchup: ChannelCatchupResponse = parse_toml(&b);
    assert_eq!(catchup.messages.len(), 2);
    assert_eq!(catchup.messages[0].payload, "hello world");
    assert_eq!(catchup.messages[0].account_id, Some(alice.user_id));
    assert_eq!(catchup.messages[1].payload, "guest message");
    assert_eq!(catchup.messages[1].account_id, None);

    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!(
            "/banquette/{room_hex}/channel/{}/catchup?after=1",
            ch_addr.to_hex()
        ),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let catchup2: ChannelCatchupResponse = parse_toml(&b);
    assert_eq!(catchup2.messages.len(), 1);
    assert_eq!(catchup2.messages[0].seq, 2);

    // State mutate -> read -> snapshot take -> snapshot get
    let st_addr = Address64::new(mnew.manifest_id, 1);
    let mutate_toml = "[set]\nhp = \"15\"\nname = \"Hero\"\nnote = \"ready\"\n";
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_hex}/state/{}/mutate", st_addr.to_hex()),
        vec![("Content-Type", "application/toml")],
        mutate_toml,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let mut_res: StateMutateResponse = parse_toml(&b);
    assert_eq!(mut_res.seq, 1);
    assert_eq!(mut_res.incrn.len(), 16);

    // Delete one key
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_hex}/state/{}/mutate", st_addr.to_hex()),
        vec![("Content-Type", "application/toml")],
        "delete = [\"name\"]\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let mut_res2: StateMutateResponse = parse_toml(&b);
    assert_eq!(mut_res2.seq, 2);
    assert_eq!(mut_res2.incrn, mut_res.incrn);

    // Read state
    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_hex}/state/{}/read", st_addr.to_hex()),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let read_res: StateReadResponse = parse_toml(&b);
    assert_eq!(read_res.incrn, mut_res.incrn);
    assert_eq!(read_res.seq, 2);
    assert_eq!(
        read_res.entries.get("hp").map(String::as_str),
        Some("\"15\"")
    );
    assert!(!read_res.entries.contains_key("name"));
    assert_eq!(
        read_res.entries.get("note").map(String::as_str),
        Some("\"ready\"")
    );

    // Snapshot take & get
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!(
            "/banquette/{room_hex}/state/{}/snapshot/take",
            st_addr.to_hex()
        ),
        vec![("Content-Type", "application/toml")],
        "keys = [\"hp\", \"note\"]\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_take: SnapshotTakeResponse = parse_toml(&b);
    assert_eq!(snap_take.snap, 1);

    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!(
            "/banquette/{room_hex}/state/{}/snapshot/get",
            st_addr.to_hex()
        ),
        vec![("Content-Type", "application/toml")],
        format!("snaps = [{}]\n", snap_take.snap),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_get: SnapshotGetResponse = parse_toml(&b);
    assert_eq!(snap_get.snapshots.len(), 1);
    assert_eq!(
        snap_get.snapshots[0].entries.get("hp").map(String::as_str),
        Some("\"15\"")
    );

    // Backup ZIP -> uncompressed Stored + account.toml with Alice's dispname
    let (st, hdrs, zip_bytes) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_hex}/backup"),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        hdrs.get(header::CONTENT_TYPE).unwrap(),
        HeaderValue::from_static("application/zip")
    );

    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
    let mut found_account_toml = false;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        assert_eq!(file.compression(), CompressionMethod::Stored);
        if file.name() == "account.toml" {
            found_account_toml = true;
            let mut contents = String::new();
            std::io::Read::read_to_string(&mut file, &mut contents).unwrap();
            let accounts: BTreeMap<String, String> = toml::from_str(&contents).unwrap();
            assert_eq!(
                accounts.get(&alice.user_id.to_hex()).map(String::as_str),
                Some("Alice Display")
            );
        }
    }
    assert!(found_account_toml);

    // Graceful shutdown flushes all rooms
    maitre.shutdown_all().await;
    assert_eq!(maitre.active_room_count().await, 0);
}

#[tokio::test]
async fn banquette_capacity_limit_and_idle_eviction() {
    // spec: ARCHITECTURE.md banquette-limit, banquette-capacity, banquette-idle-timeout scale-to-zero
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.maitre_d.banquette_limit = 1;
    cfg.maitre_d.banquette_capacity = 2;
    cfg.maitre_d.banquette_idle_timeout = 1; // 1 second

    let maitre =
        MaitreD::open_with_reaper_interval(cfg, TEST_PEPPER.to_vec(), Duration::from_millis(50))
            .unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register & auth
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"\ndispname = \"Alice\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let auth: AuthResponse = parse_toml(&b);
    let bearer = format!("Bearer {}", auth.session_id.to_hex());

    // Create 2 rooms (hits capacity = 2)
    let (st, _, b1) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![("Authorization", &bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let r1: NewRoomResponse = parse_toml(&b1);

    let (st, _, b2) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![("Authorization", &bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let r2: NewRoomResponse = parse_toml(&b2);

    // 3rd room exceeds banquette_capacity -> 507 Insufficient Storage
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![("Authorization", &bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::INSUFFICIENT_STORAGE);

    // Nonexistent room -> 404 Not Found
    let missing_room = RoomId::random().unwrap();
    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{}/manifest/list", missing_room.to_base64url()),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Room 1 is active (limit = 1). Accessing Room 2 immediately returns 503 Service Unavailable
    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{}/manifest/list", r1.room_id.to_base64url()),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{}/manifest/list", r2.room_id.to_base64url()),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);

    // Wait past banquette_idle_timeout (1s) -> reaper scales active rooms to zero!
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(maitre.active_room_count().await, 0);

    // Now Room 2 spawns on demand and succeeds (200 OK)
    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{}/manifest/list", r2.room_id.to_base64url()),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(maitre.active_room_count().await, 1);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn expired_session_is_rejected_and_removed() {
    // spec: ARCHITECTURE.md session expired_at > now
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.maitre_d.session_ttl_secs = -10; // immediately expired

    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"\ndispname = \"Alice\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let auth: AuthResponse = parse_toml(&b);
    let bearer = format!("Bearer {}", auth.session_id.to_hex());

    // Using expired session returns 401 and deletes the row from SQLite
    let (st, _, _) = send(
        &app,
        Method::GET,
        "/maitre-d/current",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let conn = Connection::open(dir.path().join("maitre-d").join("maitre-d.db")).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM session", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn import_room_roundtrip_from_backup_and_lockout_and_policy_checks() {
    // spec: ARCHITECTURE.md POST /maitre-d/import-room, CSRF application/zip, room_policy
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register & auth Alice and Bob
    for (u, d) in [("alice", "Alice"), ("bob", "Bob")] {
        let (st, _, _) = send(
            &app,
            Method::POST,
            "/maitre-d/register",
            vec![("Content-Type", "application/toml")],
            format!("username = \"{u}\"\npassword = \"pw\"\ndispname = \"{d}\""),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
    }

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let alice: AuthResponse = parse_toml(&b);
    let alice_bearer = format!("Bearer {}", alice.session_id.to_hex());

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bob: AuthResponse = parse_toml(&b);
    let bob_bearer = format!("Bearer {}", bob.session_id.to_hex());

    // Alice creates a room and populates manifest, channel, state, snapshot
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "room_meta = \"Original\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let orig_room: NewRoomResponse = parse_toml(&b);
    let orig_hex = orig_room.room_id.to_base64url();

    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{orig_hex}/manifest/new"),
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        r#"[meta]
scheme = "argenterie.scene"
[meta.auth]
default = 0b0100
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
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let m1: ManifestNewResponse = parse_toml(&b);

    let addr = Address64::new(m1.manifest_id, 1);
    let (st, _, _) = send(
        &app,
        Method::POST,
        &format!("/banquette/{orig_hex}/channel/{}/append", addr.to_hex()),
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/octet-stream"),
        ],
        b"imported hello".to_vec(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _, _) = send(
        &app,
        Method::POST,
        &format!("/banquette/{orig_hex}/state/{}/mutate", addr.to_hex()),
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "[set]\nhp = \"22\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!(
            "/banquette/{orig_hex}/state/{}/snapshot/take",
            addr.to_hex()
        ),
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "keys = [\"hp\"]\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap: SnapshotTakeResponse = parse_toml(&b);
    assert_eq!(snap.snap, 1);

    // Export backup ZIP
    let (st, _, backup_zip) = send(
        &app,
        Method::GET,
        &format!("/banquette/{orig_hex}/backup"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Import as Alice with Content-Type: application/zip (no X-Alhalte-CSRF header needed)
    let (st, hdrs, b) = send(
        &app,
        Method::POST,
        "/maitre-d/import-room",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/zip"),
        ],
        backup_zip.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert!(
        hdrs.get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("application/toml")
    );
    let imported_room: NewRoomResponse = parse_toml(&b);
    assert_ne!(imported_room.room_id, orig_room.room_id);
    let new_hex = imported_room.room_id.to_base64url();

    // Verify manifests, messages, states, and snapshots match in the imported room
    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!("/banquette/{new_hex}/manifest/list"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let manifests: ManifestListResponse = parse_toml(&b);
    assert_eq!(manifests.manifests.len(), 2);

    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!(
            "/banquette/{new_hex}/channel/{}/catchup?after=0",
            addr.to_hex()
        ),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let catchup: ChannelCatchupResponse = parse_toml(&b);
    assert_eq!(catchup.messages.len(), 1);
    assert_eq!(catchup.messages[0].payload, "imported hello");

    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!("/banquette/{new_hex}/state/{}/read", addr.to_hex()),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let state_read: StateReadResponse = parse_toml(&b);
    assert_eq!(
        state_read.entries.get("hp").map(String::as_str),
        Some("\"22\"")
    );

    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{new_hex}/state/{}/snapshot/get", addr.to_hex()),
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "snaps = [1]\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_get: SnapshotGetResponse = parse_toml(&b);
    assert_eq!(snap_get.snapshots.len(), 1);
    assert_eq!(
        snap_get.snapshots[0].entries.get("hp").map(String::as_str),
        Some("\"22\"")
    );

    // Bob importing Alice's backup (where manifest 0 doesn't grant Bob ownership) -> 400
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/import-room",
        vec![
            ("Authorization", &bob_bearer),
            ("Content-Type", "application/zip"),
        ],
        backup_zip.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    maitre.shutdown_all().await;

    // room_policy = Private -> 403 Forbidden
    let priv_dir = TempDir::new().unwrap();
    let mut priv_cfg = test_config(&priv_dir);
    priv_cfg.maitre_d.room_policy = AccessPolicy::Private;
    let priv_maitre = MaitreD::open(priv_cfg, TEST_PEPPER.to_vec()).unwrap();
    let priv_app = bistrot::build_api_router(priv_maitre.clone());

    let (st, _, _) = send(
        &priv_app,
        Method::POST,
        "/maitre-d/import-room",
        vec![("Content-Type", "application/zip")],
        backup_zip,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    priv_maitre.shutdown_all().await;
}

#[tokio::test]
async fn cellar_meta_header_list_and_put_meta_endpoint() {
    // spec: ARCHITECTURE.md cellar — X-Alhalte-Meta (Base64 UTF-8 TOML), GET /cellar/list meta, PUT /cellar/{hex}/meta
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.cellar.meta_size_limit = 1; // 1 KiB = 1024 bytes
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register & auth Alice and Bob
    for (u, p, d) in [("alice", "pw1", "Alice"), ("bob", "pw2", "Bob")] {
        let (st, _, _) = send(
            &app,
            Method::POST,
            "/maitre-d/register",
            vec![("Content-Type", "application/toml")],
            format!("username = \"{u}\"\npassword = \"{p}\"\ndispname = \"{d}\""),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
    }

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw1\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let alice_auth: AuthResponse = parse_toml(&b);
    let alice_bearer = format!("Bearer {}", alice_auth.session_id.to_hex());

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw2\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bob_auth: AuthResponse = parse_toml(&b);
    let bob_bearer = format!("Bearer {}", bob_auth.session_id.to_hex());

    // 1. POST /cellar/store with X-Alhalte-Meta containing Japanese UTF-8 filename
    let jp_meta = "filename = \"立ち絵_笑顔.webp\"\nmimetype = \"image/webp\"\n";
    let jp_meta_b64 = STANDARD.encode(jp_meta.as_bytes());
    let blob = b"sprite-webp-bytes".to_vec();
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/octet-stream"),
            ("X-Alhalte-Meta", &jp_meta_b64),
        ],
        blob.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let stored: CellarStoreResponse = parse_toml(&b);
    let tin_hex = stored.tin_id.to_hex();

    // 2. GET /cellar/list returns meta for Alice
    let (st, _, b) = send(
        &app,
        Method::GET,
        "/cellar/list",
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list: CellarListResponse = parse_toml(&b);
    assert_eq!(list.tins.len(), 1);
    assert_eq!(list.tins[0].tin_id, stored.tin_id);
    assert_eq!(list.tins[0].meta, jp_meta);

    // 3. Invalid base64, invalid UTF-8, invalid TOML, or oversized X-Alhalte-Meta -> 400
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/octet-stream"),
            ("X-Alhalte-Meta", "!!!not-base64!!!"),
        ],
        blob.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let invalid_utf8_b64 = STANDARD.encode([0xff, 0xfe, 0xfd]);
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/octet-stream"),
            ("X-Alhalte-Meta", &invalid_utf8_b64),
        ],
        blob.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let invalid_toml_b64 = STANDARD.encode(b"filename = [unclosed");
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/octet-stream"),
            ("X-Alhalte-Meta", &invalid_toml_b64),
        ],
        blob.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let oversized_toml = format!("filename = \"{}\"\n", "x".repeat(1025));
    let oversized_b64 = STANDARD.encode(oversized_toml.as_bytes());
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/octet-stream"),
            ("X-Alhalte-Meta", &oversized_b64),
        ],
        blob,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // 4. PUT /cellar/{hex}/meta checks: 401 unauth, 403 CSRF, 404 non-owner, 400 invalid TOML, 200 rename
    let meta_uri = format!("/cellar/{tin_hex}/meta");
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &meta_uri,
        vec![("Content-Type", "application/toml")],
        "filename = \"anon.webp\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, _, _) = send(
        &app,
        Method::PUT,
        &meta_uri,
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "text/plain"),
        ],
        "filename = \"no-csrf.webp\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, _, _) = send(
        &app,
        Method::PUT,
        &meta_uri,
        vec![
            ("Authorization", &bob_bearer),
            ("Content-Type", "application/toml"),
        ],
        "filename = \"bob.webp\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    let (st, _, _) = send(
        &app,
        Method::PUT,
        &meta_uri,
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "broken = [toml",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _, _) = send(
        &app,
        Method::PUT,
        &meta_uri,
        vec![("Authorization", &alice_bearer), ("X-Alhalte-CSRF", "1")],
        oversized_toml.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let renamed_meta = "filename = \"立ち絵_怒り.webp\"\nmimetype = \"image/webp\"\n";
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &meta_uri,
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        renamed_meta,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, b) = send(
        &app,
        Method::GET,
        "/cellar/list",
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list_after: CellarListResponse = parse_toml(&b);
    assert_eq!(list_after.tins.len(), 1);
    assert_eq!(list_after.tins[0].meta, renamed_meta);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn delete_room_enforces_owner_auth_shuts_down_actor_and_removes_db_files() {
    // spec: ARCHITECTURE.md POST /maitre-d/import-room X-Alhalte-Room-Meta & DELETE /maitre-d/room/{room}/delete
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register & auth Alice (owner) and Bob (non-owner)
    for (u, d) in [("alice", "Alice"), ("bob", "Bob")] {
        let (st, _, _) = send(
            &app,
            Method::POST,
            "/maitre-d/register",
            vec![("Content-Type", "application/toml")],
            format!("username = \"{u}\"\npassword = \"pw\"\ndispname = \"{d}\""),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
    }

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let alice_auth: AuthResponse = parse_toml(&b);
    let alice_bearer = format!("Bearer {}", alice_auth.session_id.to_hex());

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bob_auth: AuthResponse = parse_toml(&b);
    let bob_bearer = format!("Bearer {}", bob_auth.session_id.to_hex());

    // Create a seed room to obtain a valid backup ZIP for import-room
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "room_meta = \"Seed\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let seed_room: NewRoomResponse = parse_toml(&b);
    let seed_hex = seed_room.room_id.to_base64url();

    let (st, _, backup_zip) = send(
        &app,
        Method::GET,
        &format!("/banquette/{seed_hex}/backup"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Invalid X-Alhalte-Room-Meta headers (bad base64, bad UTF-8, > 1024 bytes) -> 400
    for bad_meta in [
        "!!!not-base64!!!".to_string(),
        STANDARD.encode([0xff, 0xfe, 0xfd]),
        STANDARD.encode(vec![b'a'; 1025]),
    ] {
        let (st, _, _) = send(
            &app,
            Method::POST,
            "/maitre-d/import-room",
            vec![
                ("Authorization", &alice_bearer),
                ("Content-Type", "application/zip"),
                ("X-Alhalte-Room-Meta", &bad_meta),
            ],
            backup_zip.clone(),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    // Import room with UTF-8 X-Alhalte-Room-Meta
    let imported_meta = "新クトゥルフ卓・第1夜";
    let imported_meta_b64 = STANDARD.encode(imported_meta.as_bytes());
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/import-room",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/zip"),
            ("X-Alhalte-Room-Meta", &imported_meta_b64),
        ],
        backup_zip,
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let imported_room: NewRoomResponse = parse_toml(&b);
    let room_hex = imported_room.room_id.to_base64url();

    // GET /maitre-d/list includes imported room with decoded room_meta
    let (st, _, b) = send(
        &app,
        Method::GET,
        "/maitre-d/list",
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list: RoomListResponse = parse_toml(&b);
    assert!(
        list.rooms
            .iter()
            .any(|r| r.room_id == imported_room.room_id && r.room_meta == imported_meta)
    );

    // Spawn the imported room actor via /banquette/{room}/manifest/list
    // First shut down seed_room via reap or check active count delta after spawning imported room
    let before_active = maitre.active_room_count().await;
    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_hex}/manifest/list"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(maitre.active_room_count().await, before_active + 1);

    let db_path = dir.path().join("banquette").join(format!("{room_hex}.db"));
    assert!(db_path.exists());

    // CSRF check: DELETE without X-Alhalte-CSRF: 1 or non-simple Content-Type -> 403
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        &format!("/maitre-d/room/{room_hex}/delete"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Unauthenticated DELETE -> 401
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        &format!("/maitre-d/room/{room_hex}/delete"),
        vec![("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Invalid hex room_id -> 400
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        "/maitre-d/room/not-hex/delete",
        vec![("Authorization", &alice_bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Another user (Bob) DELETE -> 403 Forbidden (room remains intact)
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        &format!("/maitre-d/room/{room_hex}/delete"),
        vec![("Authorization", &bob_bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(db_path.exists());

    // Missing room DELETE -> 404 Not Found
    let missing_room = RoomId::random().unwrap();
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        &format!("/maitre-d/room/{}/delete", missing_room.to_base64url()),
        vec![("Authorization", &alice_bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Owner DELETE -> 204 No Content, removes DB row, shuts down actor, removes DB files
    let (st, _, _) = send(
        &app,
        Method::DELETE,
        &format!("/maitre-d/room/{room_hex}/delete"),
        vec![("Authorization", &alice_bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // Active actor count drops, DB files removed
    assert_eq!(maitre.active_room_count().await, before_active);
    assert!(!db_path.exists());
    assert!(!db_path.with_extension("db-wal").exists());
    assert!(!db_path.with_extension("db-shm").exists());

    // Removed from GET /maitre-d/list
    let (st, _, b) = send(
        &app,
        Method::GET,
        "/maitre-d/list",
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list_after: RoomListResponse = parse_toml(&b);
    assert!(
        !list_after
            .rooms
            .iter()
            .any(|r| r.room_id == imported_room.room_id)
    );

    // Subsequent /banquette/{room}/manifest/list returns 404
    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_hex}/manifest/list"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn maitre_d_update_account_profile() {
    // spec: ARCHITECTURE.md PUT /maitre-d/account
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, b"test-pepper".to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register Alice without an icon
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"secret\"\ndispname = \"Alice\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let reg: RegisterResponse = parse_toml(&b);
    assert_eq!(reg.icon, None);

    // Authenticate
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"secret\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let auth: AuthResponse = parse_toml(&b);
    let bearer = format!("Bearer {}", auth.session_id.to_hex());

    // CSRF check: PUT without Content-Type application/toml or X-Alhalte-CSRF -> 403
    let (st, _, _) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![("Authorization", &bearer), ("Content-Type", "text/plain")],
        "dispname = \"Hack\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Unauthenticated -> 401
    let (st, _, _) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![("Content-Type", "application/toml")],
        "dispname = \"Anon\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Empty/whitespace dispname -> 400
    let (st, _, _) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        "dispname = \"   \"\n",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Invalid base64 icon -> 400
    let (st, _, _) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        "icon = \"!!!not-base64!!!\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Update dispname + upload icon
    let icon1_bytes = b"RIFFwebp-icon-v1";
    let icon1_uri = format!("data:image/webp;base64,{}", STANDARD.encode(icon1_bytes));
    let (st, _, b) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        format!("dispname = \"Alice Updated\"\nicon = \"{icon1_uri}\"\n"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let updated: CurrentResponse = parse_toml(&b);
    assert_eq!(updated.user_id, reg.user_id);
    assert_eq!(updated.username, "alice");
    assert_eq!(updated.dispname, "Alice Updated");
    assert_eq!(updated.expired_at, auth.expired_at);
    let expected_tin1 = TinId::hash_bytes(icon1_bytes);
    assert_eq!(updated.icon, Some(expected_tin1));

    // Verify cellar stored icon with filename = "icon.webp"
    assert_eq!(
        maitre.cellar().download(expected_tin1).unwrap(),
        icon1_bytes
    );
    let tins = maitre.cellar().list(reg.user_id).unwrap();
    let icon1_meta = tins.iter().find(|t| t.tin_id == expected_tin1).unwrap();
    assert!(icon1_meta.meta.contains("filename = \"icon.webp\""));

    // Update dispname only -> preserves existing icon
    let (st, _, b) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        "dispname = \"Alice v2\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let updated2: CurrentResponse = parse_toml(&b);
    assert_eq!(updated2.dispname, "Alice v2");
    assert_eq!(updated2.icon, Some(expected_tin1));

    // Replace icon with raw base64 (preserving dispname)
    let icon2_bytes = b"RIFFwebp-icon-v2";
    let icon2_b64 = STANDARD.encode(icon2_bytes);
    let (st, _, b) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        format!("icon = \"{icon2_b64}\"\n"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let updated3: CurrentResponse = parse_toml(&b);
    let expected_tin2 = TinId::hash_bytes(icon2_bytes);
    assert_eq!(updated3.dispname, "Alice v2");
    assert_eq!(updated3.icon, Some(expected_tin2));
    assert_eq!(
        maitre.cellar().download(expected_tin2).unwrap(),
        icon2_bytes
    );

    // Clear icon with ""
    let (st, _, b) = send(
        &app,
        Method::PUT,
        "/maitre-d/account",
        vec![
            ("Authorization", &bearer),
            ("Content-Type", "application/toml"),
        ],
        "icon = \"\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cleared: CurrentResponse = parse_toml(&b);
    assert_eq!(cleared.dispname, "Alice v2");
    assert_eq!(cleared.icon, None);

    // GET /maitre-d/current reflects cleared icon and updated dispname
    let (st, _, b) = send(
        &app,
        Method::GET,
        "/maitre-d/current",
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cur: CurrentResponse = parse_toml(&b);
    assert_eq!(cur, cleared);

    maitre.shutdown_all().await;
}

// spec: maitre-d/room-meta PUT /maitre-d/room/{room}/meta updates room_meta for owner only
#[tokio::test]
async fn spec_update_room_meta_owner_only_and_limits() {
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, b"test-pepper".to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw-alice\"\ndispname = \"Alice\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw-alice\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let alice_auth: AuthResponse = parse_toml(&b);

    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw-bob\"\ndispname = \"Bob\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw-bob\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bob_auth: AuthResponse = parse_toml(&b);

    let alice_bearer = format!("Bearer {}", alice_auth.session_id.to_hex());
    let bob_bearer = format!("Bearer {}", bob_auth.session_id.to_hex());

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        "room_meta = \"Initial Room\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let created: NewRoomResponse = parse_toml(&b);
    let path = format!("/maitre-d/room/{}/meta", created.room_id);

    // Unauthenticated -> 401
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &path,
        vec![("Content-Type", "application/toml")],
        "room_meta = \"Anon\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Non-owner -> 403
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &path,
        vec![
            ("Authorization", &bob_bearer),
            ("Content-Type", "application/toml"),
        ],
        "room_meta = \"Stolen\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Exceeds 1024 bytes -> 400
    let too_long = "x".repeat(1025);
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &path,
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        format!("room_meta = \"{too_long}\"\n"),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Owner updates room_meta with TOML containing name + thumbnail -> 204
    let next_meta = "name = \"Updated Room\"\nthumbnail = \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"\n";
    let req_body = toml::to_string(&toml::toml! { room_meta = next_meta }).unwrap();
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &path,
        vec![
            ("Authorization", &alice_bearer),
            ("Content-Type", "application/toml"),
        ],
        req_body,
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // GET /maitre-d/list reflects updated room_meta
    let (st, _, b) = send(
        &app,
        Method::GET,
        "/maitre-d/list",
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list: RoomListResponse = parse_toml(&b);
    let entry = list
        .rooms
        .iter()
        .find(|r| r.room_id == created.room_id)
        .expect("room present in list");
    assert_eq!(entry.room_meta, next_meta);

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn banquette_members_endpoint_lists_visitors_and_active_flag() {
    // spec: GET /banquette/{room}/members
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"\ndispname = \"Alice\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let alice: AuthResponse = parse_toml(&b);
    let alice_bearer = format!("Bearer {}", alice.session_id.to_hex());

    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw\"\ndispname = \"Bob\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"bob\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bob: AuthResponse = parse_toml(&b);
    let bob_bearer = format!("Bearer {}", bob.session_id.to_hex());

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![("Authorization", &alice_bearer), ("X-Alhalte-CSRF", "1")],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let created: NewRoomResponse = parse_toml(&b);
    let room_id_str = created.room_id.to_string();

    // Bob accesses the room -> recorded automatically in `members`
    let (st, _, _) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_id_str}/manifest/list"),
        vec![("Authorization", &bob_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // GET /banquette/{room}/members returns both Alice and Bob
    let (st, _, b) = send(
        &app,
        Method::GET,
        &format!("/banquette/{room_id_str}/members"),
        vec![("Authorization", &alice_bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let parsed: toml::Value = parse_toml(&b);
    let members = parsed
        .get("members")
        .and_then(toml::Value::as_array)
        .expect("members array");
    assert_eq!(members.len(), 2);
    let ids: Vec<&str> = members
        .iter()
        .filter_map(|m| m.get("user_id").and_then(toml::Value::as_str))
        .collect();
    assert!(ids.contains(&alice.user_id.to_hex().as_str()));
    assert!(ids.contains(&bob.user_id.to_hex().as_str()));

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn cellar_download_sets_content_disposition_from_meta_and_query() {
    // spec: cellar download filename resolution (meta.filename & ?filename=...&download=1)
    let dir = TempDir::new().unwrap();
    let maitre = MaitreD::open(test_config(&dir), TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"\ndispname = \"Alice\"",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"alice\"\npassword = \"pw\"",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let alice: AuthResponse = parse_toml(&b);
    let bearer = format!("Bearer {}", alice.session_id.to_hex());

    let meta_toml = "filename = \"戦闘BGM.opus\"\nmimetype = \"audio/opus\"\n";
    let meta_b64 = base64::engine::general_purpose::STANDARD.encode(meta_toml.as_bytes());
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/cellar/store",
        vec![
            ("Authorization", &bearer),
            ("X-Alhalte-CSRF", "1"),
            ("X-Alhalte-Meta", &meta_b64),
        ],
        b"fake-opus-bytes".to_vec(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let stored: toml::Value = parse_toml(&b);
    let tin_id = stored.get("tin_id").and_then(toml::Value::as_str).unwrap();

    // Default download uses meta.filename with inline Content-Disposition (RFC 5987 UTF-8)
    let (st, hdrs, body) = send(
        &app,
        Method::GET,
        &format!("/cellar/{tin_id}/download"),
        vec![("Authorization", &bearer)],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body.as_slice(), b"fake-opus-bytes");
    let cd = hdrs
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cd.starts_with("inline;"), "expected inline, got {cd}");
    assert!(
        cd.contains("filename*=UTF-8''%E6%88%A6%E9%97%98BGM.opus"),
        "expected UTF-8 encoded filename, got {cd}"
    );

    // Explicit ?filename=...&download=1 switches to attachment and no-store
    let (st, hdrs, _) = send(
        &app,
        Method::GET,
        &format!("/cellar/{tin_id}/download?filename=boss.opus&download=1"),
        vec![],
        Body::empty(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cd2 = hdrs
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        cd2.starts_with("attachment;"),
        "expected attachment, got {cd2}"
    );
    assert!(cd2.contains("filename=\"boss.opus\""), "got {cd2}");
    assert_eq!(
        hdrs.get(header::CACHE_CONTROL).unwrap().to_str().unwrap(),
        "no-store"
    );

    maitre.shutdown_all().await;
}

#[tokio::test]
async fn ephemeral_http_send_and_sse_broadcast() {
    // spec: ARCHITECTURE.md / banquette ephemeral HTTP + SSE
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = bistrot::build_api_router(maitre.clone());

    // Register & auth GM
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/maitre-d/register",
        vec![("Content-Type", "application/toml")],
        "username = \"gm_eph\"\npassword = \"secret123\"\ndispname = \"GM\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/auth",
        vec![("Content-Type", "application/toml")],
        "username = \"gm_eph\"\npassword = \"secret123\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let gm_auth: AuthResponse = parse_toml(&b);
    let gm_bearer = format!("Bearer {}", gm_auth.session_id.to_hex());

    // Create room and add an [[ephemeral]] to manifest 0
    let (st, _, b) = send(
        &app,
        Method::POST,
        "/maitre-d/new-room",
        vec![
            ("Authorization", &gm_bearer),
            ("Content-Type", "application/toml"),
        ],
        "room_meta = \"name = \\\"Eph Room\\\"\"\n",
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let room: NewRoomResponse = parse_toml(&b);
    let room_b64 = room.room_id.to_base64url();

    let m0_body = format!(
        r#"[room.auth]
default = 0b0110
"{uid}" = 0b0111

[room.postmask]
default = 0b00001111
"{uid}" = 0b11111111

[[ephemeral]]
binding = "argenterie.scene.ephemeral"
ptr = 1

[ephemeral.auth]
default = 0b0110
"#,
        uid = gm_auth.user_id.to_hex()
    );
    let (st, _, _) = send(
        &app,
        Method::PUT,
        &format!("/banquette/{room_b64}/manifest/00000000/set"),
        vec![
            ("Authorization", &gm_bearer),
            ("Content-Type", "application/toml"),
        ],
        m0_body,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Subscribe to SSE /notify
    let sse_req = Request::builder()
        .method(Method::GET)
        .uri(format!("/banquette/{room_b64}/notify"))
        .header("Authorization", &gm_bearer)
        .body(Body::empty())
        .unwrap();
    let sse_resp = app.clone().oneshot(sse_req).await.unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    let mut sse_stream = sse_resp.into_body().into_data_stream();

    // Send valid TOML ephemeral payload
    let payload = "[typing]\nchannel = \"0000000000000001\"\nactive = true\nspeaker = \"GM\"\n";
    let (st, _, b) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_b64}/ephemeral/0000000000000001/send"),
        vec![
            ("Authorization", &gm_bearer),
            ("Content-Type", "application/toml"),
        ],
        payload,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let resp_toml: toml::Value = parse_toml(&b);
    assert!(
        resp_toml
            .get("timestamp")
            .and_then(toml::Value::as_integer)
            .is_some()
    );

    // Read SSE frame and verify ephemeral event envelope
    let chunk = tokio::time::timeout(Duration::from_secs(2), sse_stream.next())
        .await
        .expect("SSE timeout")
        .expect("SSE stream ended")
        .expect("SSE chunk error");
    let text = String::from_utf8(chunk.to_vec()).unwrap();
    assert!(text.contains("event: ephemeral"), "got: {text}");
    assert!(
        text.contains("\"ephemeral\":\"0000000000000001\""),
        "got: {text}"
    );
    assert!(
        text.contains(&format!("\"account_id\":\"{}\"", gm_auth.user_id.to_hex())),
        "got: {text}"
    );
    assert!(text.contains("speaker = \\\"GM\\\""), "got: {text}");

    // Invalid TOML -> 400 Bad Request
    let (st, _, _) = send(
        &app,
        Method::POST,
        &format!("/banquette/{room_b64}/ephemeral/0000000000000001/send"),
        vec![
            ("Authorization", &gm_bearer),
            ("Content-Type", "application/toml"),
        ],
        "bad = [toml",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    maitre.shutdown_all().await;
}
