//! `alhalte-bistrot` — Official statically linked Alhalte Restaurant server (`alht`).
//!
//! Combines `alhalte-maitre-d`, `alhalte-cellar`, and `alhalte-banquette` into a single
//! binary with `alht serve` and `alht gbgc` subcommands, plus optional Argenterie SPA serving.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use alhalte_banquette::{RoomGcReport, gc_room_db};
use alhalte_cellar::{Cellar, GcReport};
use alhalte_core::{CoreError, RestaurantConfig};
use alhalte_maitre_d::{MaitreD, MaitreDError, scan_room_db_paths};
use axum::Router;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use thiserror::Error;
use tower_http::services::ServeDir;

/// Default minimum age (1 hour) for unbound tins and `.tmp` files deleted by `alht gbgc`.
pub const DEFAULT_GC_MIN_AGE_SECS: u64 = 3600;

/// Errors produced by `alhalte-bistrot`.
#[derive(Debug, Error)]
pub enum BistrotError {
    /// Failed to load or parse `Restaurant.toml`.
    #[error("configuration error: {0}")]
    Config(#[from] CoreError),

    /// `maitre-d` initialization or runtime error.
    #[error("maitre-d error: {0}")]
    MaitreD(#[from] MaitreDError),

    /// `cellar` error.
    #[error("cellar error: {0}")]
    Cellar(#[from] alhalte_cellar::CellarError),

    /// `banquette` error during room GC.
    #[error("banquette error: {0}")]
    Banquette(#[from] alhalte_banquette::BanquetteError),

    /// Filesystem or network I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Summary returned by [`run_gbgc`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GbgcSummary {
    /// `cellar` file GC counts.
    pub cellar: GcReport,
    /// Number of room SQLite databases scanned.
    pub rooms_scanned: usize,
    /// Aggregated `banquette` row deletions across all rooms.
    pub total_deleted_messages: usize,
    /// Aggregated `states` row deletions across all rooms.
    pub total_deleted_states: usize,
    /// Aggregated `snapshot` row deletions across all rooms.
    pub total_deleted_snapshots: usize,
}

/// Builds the full HTTP application [`Router`] combining API routes and optional Argenterie SPA serving.
///
/// When `config.restaurant.web_root` is configured:
/// - `GET /` serves `<web-root>/index.html` (Argenterie Home screen)
/// - `GET /banquette/{room}` and `GET /banquette/{room}/` serve `<web-root>/index.html` (Room screen)
/// - Static assets (`/assets/*`, `/jargon/*`, `/wasm/*`, etc.) are served via [`ServeDir`]
/// - Unknown API paths under `/maitre-d/*`, `/cellar/*`, `/banquette/{room}/*` return `404`
pub fn build_app(maitre: MaitreD) -> Router {
    let api_router = maitre.router();
    let Some(web_root) = maitre.config().restaurant.web_root.clone() else {
        return api_router;
    };

    let index_path = web_root.join("index.html");
    let index_for_home = index_path.clone();
    let index_for_room = index_path.clone();
    let index_for_room_slash = index_path;

    let spa_routes = Router::new()
        .route("/", get(move || serve_index_html(index_for_home.clone())))
        .route(
            "/banquette/{room}",
            get(move || serve_index_html(index_for_room.clone())),
        )
        .route(
            "/banquette/{room}/",
            get(move || serve_index_html(index_for_room_slash.clone())),
        );

    api_router
        .merge(spa_routes)
        .fallback_service(ServeDir::new(web_root))
}

async fn serve_index_html(path: PathBuf) -> Response {
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "text/html; charset=utf-8"),
                (CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Argenterie index.html not found").into_response(),
    }
}

/// Executes garbage collection (`alht gbgc`):
/// 1. Removes unbound `cellar` tins and stale `.tmp` files older than `min_age_secs`.
/// 2. Removes unreferenced `messages`, `states`, and `snapshot` rows from every room DB.
pub fn run_gbgc(config: &RestaurantConfig, min_age_secs: u64) -> Result<GbgcSummary, BistrotError> {
    let cellar = Cellar::open(&config.restaurant.data_dir, config.cellar.clone())?;
    let cellar_report = cellar.gc(min_age_secs)?;

    let room_dbs = scan_room_db_paths(&config.restaurant.data_dir)?;
    let mut summary = GbgcSummary {
        cellar: cellar_report,
        rooms_scanned: room_dbs.len(),
        ..GbgcSummary::default()
    };

    for db_path in room_dbs {
        let report: RoomGcReport = gc_room_db(&db_path)?;
        summary.total_deleted_messages += report.deleted_messages;
        summary.total_deleted_states += report.deleted_states;
        summary.total_deleted_snapshots += report.deleted_snapshots;
    }

    Ok(summary)
}

/// Loads `Restaurant.toml` from an explicit path or defaults to `./Restaurant.toml`.
/// Fails closed if the file does not exist.
pub fn load_config(path: Option<&Path>) -> Result<RestaurantConfig, BistrotError> {
    let target = path.unwrap_or_else(|| Path::new("Restaurant.toml"));
    if !target.exists() {
        return Err(BistrotError::Config(CoreError::InvalidConfig(format!(
            "config file not found: {}",
            target.display()
        ))));
    }
    Ok(RestaurantConfig::load_file(target)?)
}
