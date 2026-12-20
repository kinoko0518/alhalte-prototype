//! `orfevre` — Client-side DAG layout (`hotesse`), `Generast` HTML renderer (`cuisinier`),
//! standalone log/ZIP exporter (`emporter`), and browser WASM facade (`wasm`) for Alhalte v2.
//!
//! Shared schemas, authorization, and timeline OverwrapMap live in `carte`;
//! external VTT importers live in `apporter`.

#![forbid(unsafe_code)]

pub mod error;

#[cfg(feature = "cuisinier")]
pub mod cuisinier;
#[cfg(feature = "emporter")]
pub mod emporter;
#[cfg(feature = "emporter")]
mod emporter_html;
#[cfg(feature = "hotesse")]
pub mod hotesse;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use error::OrfevreError;
