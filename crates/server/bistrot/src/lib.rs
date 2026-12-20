//! `bistrot` — Official statically linked Alhalte Restaurant server (`alht`).
//!
//! Hosts the unified HTTP router (`/maitre-d/*`, `/cellar/*`, `/banquette/{room}/*`, SPA),
//! statically links `maitre-d`, `cellar`, `banquette`, and `carte`, and provides `alht serve`
//! and `alht gbgc`.

#![forbid(unsafe_code)]

pub mod router;

use std::path::Path;

use banquette::{RoomGcReport, gc_room_db};
use carte::{CarteError, RestaurantConfig};
use cellar::{Cellar, GcReport};
use maitre_d::{MaitreDError, scan_room_db_paths};
use thiserror::Error;

pub use router::{build_api_router, build_app};

/// Default minimum age (1 hour) for unbound tins and `.tmp` files deleted by `alht gbgc`.
pub const DEFAULT_GC_MIN_AGE_SECS: u64 = 3600;

/// Errors produced by `bistrot`.
#[derive(Debug, Error)]
pub enum BistrotError {
    /// Failed to load or parse `Restaurant.toml`.
    #[error("configuration error: {0}")]
    Config(#[from] CarteError),

    /// `maitre-d` initialization or runtime error.
    #[error("maitre-d error: {0}")]
    MaitreD(#[from] MaitreDError),

    /// `cellar` error.
    #[error("cellar error: {0}")]
    Cellar(#[from] cellar::CellarError),

    /// `banquette` error during room GC.
    #[error("banquette error: {0}")]
    Banquette(#[from] banquette::BanquetteError),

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
        return Err(BistrotError::Config(CarteError::InvalidConfig(format!(
            "config file not found: {}",
            target.display()
        ))));
    }
    Ok(RestaurantConfig::load_file(target)?)
}
