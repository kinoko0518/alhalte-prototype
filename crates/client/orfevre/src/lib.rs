//! `orfevre` — Client-side DAG layout (`hotesse`), `Generast` AST & HTML renderer (`cuisinier`),
//! OverwrapMap timeline resolution (`timeline`), standalone log/ZIP exporter (`emporter`),
//! and coarse-grained browser WASM facade (`wasm`) for Alhalte v2.
//!
//! Shared server/client protocol types live in `carte`; external VTT importers live in `apporter`.

#![forbid(unsafe_code)]

pub mod error;
pub mod generast;
pub mod timeline;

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
pub use generast::GenerastNode;
pub use timeline::{
    MessageAttachment, RawCatchupMessage, ResolvedOverwrapMessage, resolve_overwrap_timeline,
};
