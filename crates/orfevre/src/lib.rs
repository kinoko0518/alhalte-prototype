//! `orfevre` — Argenterie Scheme interpreter, client cache, DAG layout, renderer,
//! external converter, and standalone exporter for Alhalte v2.

#![forbid(unsafe_code)]

pub mod error;

#[cfg(feature = "carte")]
pub mod carte;
#[cfg(feature = "cuisinier")]
pub mod cuisinier;
#[cfg(feature = "emporter")]
pub mod emporter;
#[cfg(feature = "exotique")]
pub mod exotique;
#[cfg(feature = "exotique")]
pub use exotique as apporter;
#[cfg(feature = "garcon")]
pub mod garcon;
#[cfg(feature = "hotesse")]
pub mod hotesse;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use error::OrfevreError;
