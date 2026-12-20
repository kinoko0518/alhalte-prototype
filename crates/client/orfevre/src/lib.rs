//! `orfevre` — Client-side DAG layout (`hotesse`), `Generast` HTML renderer (`cuisinier`),
//! standalone log/ZIP exporter (`emporter`), and browser WASM facade (`wasm`) for Alhalte v2.
//!
//! Shared schemas, authorization, timeline OverwrapMap, and external VTT `apporter` live in `carte`.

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
