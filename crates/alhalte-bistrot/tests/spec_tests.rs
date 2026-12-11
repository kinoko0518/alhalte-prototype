//! Integration tests for `alhalte-bistrot` (`alht serve` routing & `alht gbgc`).

use alhalte_bistrot::{build_app, load_config, run_gbgc};
use alhalte_core::{RestaurantConfig, TinId, UserId};
use alhalte_maitre_d::MaitreD;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use tempfile::TempDir;
use tower::ServiceExt;

const TEST_PEPPER: &[u8] = b"bistrot-integration-pepper";

// spec: ARCHITECTURE.md#bistrot missing Restaurant.toml fails closed
#[test]
fn missing_config_fails_closed() {
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("does-not-exist.toml");
    assert!(load_config(Some(&missing)).is_err());
}

// spec: ARCHITECTURE.md#bistrot SPA routing (/ and /banquette/{room}) + API isolation
#[tokio::test]
async fn spa_serves_home_and_room_while_api_stays_isolated() {
    let dir = TempDir::new().unwrap();
    let web_root = dir.path().join("web");
    std::fs::create_dir_all(web_root.join("assets")).unwrap();
    std::fs::write(
        web_root.join("index.html"),
        "<!doctype html><div id=app></div>",
    )
    .unwrap();
    std::fs::write(web_root.join("assets/app.js"), "console.log('alhalte');").unwrap();

    let mut cfg = RestaurantConfig::default();
    cfg.restaurant.data_dir = dir.path().join("data");
    cfg.restaurant.web_root = Some(web_root);
    cfg.restaurant.secure_cookie = false;

    let maitre = MaitreD::open(cfg, TEST_PEPPER.to_vec()).unwrap();
    let app = build_app(maitre.clone());

    // GET / -> index.html
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );

    // GET /banquette/{room} -> index.html
    let room_hex = "0123456789abcdef0123456789abcdef";
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/banquette/{room_hex}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );

    // GET /banquette/{room}/ -> index.html
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/banquette/{room_hex}/"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Static asset served
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/assets/app.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // API route /maitre-d/requirement still returns TOML with exact spec strings
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/maitre-d/requirement")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let body_str = std::str::from_utf8(&body).unwrap();
    assert!(body_str.contains("username = \"lower+snake\""));
    assert!(body_str.contains("icon = \"image/webp;base64\""));

    maitre.shutdown_all().await;
}

// spec: ARCHITECTURE.md#bistrot alht gbgc deletes unbound tins & orphaned room data
#[tokio::test]
async fn gbgc_cleans_unbound_tins_and_orphaned_room_rows() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RestaurantConfig::default();
    cfg.restaurant.data_dir = dir.path().join("data");
    cfg.restaurant.secure_cookie = false;

    let maitre = MaitreD::open(cfg.clone(), TEST_PEPPER.to_vec()).unwrap();
    let owner = UserId::from_raw([0x42; 16]);
    let stored = maitre.cellar().store(owner, b"garbage-collect-me").unwrap();
    assert!(maitre.cellar().abandon(owner, stored.tin_id).unwrap());

    // Create a room via HTTP API, add a manifest + channel message, then rotate manifest to orphan channel
    let app = build_app(maitre.clone());
    let reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/maitre-d/register")
                .header(header::CONTENT_TYPE, "application/toml")
                .body(Body::from(
                    "username = \"gcuser\"\npassword = \"secret\"\ndispname = \"GC User\"\n",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);

    let auth = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/maitre-d/auth")
                .header(header::CONTENT_TYPE, "application/toml")
                .body(Body::from("username = \"gcuser\"\npassword = \"secret\"\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(auth.status(), StatusCode::OK);
    let cookie = auth
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let new_room = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/maitre-d/new-room")
                .header(header::CONTENT_TYPE, "application/toml")
                .header(header::COOKIE, &cookie)
                .body(Body::from(""))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(new_room.status(), StatusCode::CREATED);
    let room_toml: toml::Value = toml::from_str(
        std::str::from_utf8(
            &axum::body::to_bytes(new_room.into_body(), 65536)
                .await
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let room_id = room_toml["room_id"].as_str().unwrap();

    // Create manifest 1 with channel ptr=1
    let m_new = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/banquette/{room_id}/manifest/new"))
                .header(header::CONTENT_TYPE, "application/toml")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    "[meta]\nscheme = \"argenterie.scene\"\n[meta.auth]\ndefault = 0b0110\n\n[[channel]]\nbinding = \"argenterie.scene.log.scene\"\nptr = 1\n[channel.auth]\ndefault = 0b0110\n",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(m_new.status(), StatusCode::CREATED);

    // Append a message to channel (manifest 1, ptr 1 => 0000000100000001)
    let append = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!(
                    "/banquette/{room_id}/channel/0000000100000001/append"
                ))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .header(header::COOKIE, &cookie)
                .body(Body::from("content = \"hello\"\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(append.status(), StatusCode::CREATED);

    // Rotate manifest 1 so channel ptr=1 is no longer referenced (now ptr=2)
    let m_set = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/banquette/{room_id}/manifest/00000001/set"))
                .header(header::CONTENT_TYPE, "application/toml")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    "[meta]\nscheme = \"argenterie.scene\"\n[meta.auth]\ndefault = 0b0111\n\n[[channel]]\nbinding = \"argenterie.scene.log.scene\"\nptr = 2\n[channel.auth]\ndefault = 0b0110\n",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(m_set.status(), StatusCode::OK);

    maitre.shutdown_all().await;

    // Run gbgc with min_age = 0s for deterministic testing
    let summary = run_gbgc(&cfg, 0).unwrap();
    assert_eq!(summary.cellar.deleted_tins, 1);
    assert_eq!(summary.rooms_scanned, 1);
    assert_eq!(summary.total_deleted_messages, 1);
    assert_eq!(TinId::hash_bytes(b"garbage-collect-me"), stored.tin_id);
}
