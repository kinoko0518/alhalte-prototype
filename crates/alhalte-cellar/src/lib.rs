//! # alhalte-cellar
//!
//! Deduplicated content-addressable storage service and garbage collector for the Alhalte ecosystem.
//!
//! ## Overview
//!
//! `alhalte-cellar` stores binary `tin` files as physical entities on disk and indexes references
//! as rows in an SQLite database: `(tin_id: [u8; 32], owner: u64, wrapped_key: Option<Vec<u8>>)`.
//! The entity file name on disk is always `hex(tin_id)`; no path is persisted.
//!
//! A generic `aliases(name TEXT PRIMARY KEY, tin_id BLOB NOT NULL, updated_at INTEGER NOT NULL)`
//! table points a name at a tin, and `GET` / `PUT` / `DELETE /alias/{name}` expose it. Alias
//! writes require the internal service token, while reads are unauthenticated like downloads.
//! `alhalte-banquette` keeps its room head at `room/<room_id>/head`; GC keeps alias targets, so
//! the current head survives even when no `tin_references` row points at it (Issue #192).
//!
//! When receiving a store request:
//! - Validates the owner's session rights via [`SessionVerifier`].
//! - Answers `POST /store` with `200 OK` and a [`StoreResponse`] body whose
//!   `result` is one of:
//!   - `upload_required`: the tin is not yet stored, so the client must upload it.
//!   - `deduplicated`: the tin is already stored by another owner; the existing
//!     entity is linked, a new DB reference row is inserted, and no upload is needed.
//!   - `already_owned`: the tin is already owned by the same owner.
//! - In **anti-oracle** mode (`--anti-oracle true`): always answers
//!   `upload_required` and discards the uploaded payload if the entity is
//!   already present.
//!
//! ## Example
//!
//! ```no_run
//! use std::sync::Arc;
//! use alhalte_cellar::{
//!     CellarConfig, CellarService, InMemorySessionVerifier, StoreRequest, StoreStatus,
//!     WriteCredentials,
//! };
//! use tempfile::tempdir;
//!
//! # #[tokio::main]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let dir = tempdir()?;
//! let verifier = Arc::new(InMemorySessionVerifier::new());
//! verifier.allow(42, 100);
//!
//! let service = CellarService::new_with_in_memory_db(dir.path(), verifier, false)?;
//! // The body carries metadata only; the caller is identified by the headers.
//! let req = StoreRequest {
//!     tin_id: alhalte_cellar::TinId([1u8; 32]),
//!     size: 10,
//!     wrapped_key: None,
//! };
//!
//! let status = service
//!     .store_check(&req, WriteCredentials::session(42, 100))
//!     .await?;
//! assert_eq!(status, StoreStatus::UploadRequired);
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod cli;
pub mod db;
pub mod error;
pub mod gc;
pub mod handlers;
pub mod model;
pub mod secret_file;
pub mod service;
pub mod storage;
pub mod verifier;

pub use cli::{CliArgs, parse_cli_args};

pub use db::Database;
pub use error::{CellarError, Result};
pub use gc::run_garbage_collection;
pub use handlers::create_router;
pub use model::{
    AliasRequest, AliasResponse, GcStats, MAX_ALIAS_NAME_BYTES, SYSTEM_OWNER, StoreRequest,
    StoreResponse, StoreResult, StoreStatus, TinReference, UnregisterRequest, WriteCredentials,
    format_tin_id, parse_tin_id, validate_alias_name,
};
pub use secret_file::{SecretFileError, read_secret_file, resolve_secret};
pub use service::{CellarConfig, CellarService, DEFAULT_MAX_TIN_SIZE};
pub use storage::StorageManager;
pub use tin::TinId;
pub use verifier::{
    InMemorySessionVerifier, MaitreDTarget, MaitreDVerifier, SessionVerifier, VerifierMode,
};
