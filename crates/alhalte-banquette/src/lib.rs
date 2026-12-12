//! Per-room tokio actor engine, SQLite persistence, state caching, SSE notifications,
//! backup export, and garbage collection for `alhalte-banquette`.

#![forbid(unsafe_code)]

mod actor;
mod backup;
mod db;
mod error;
mod types;

pub use actor::{BanquetteHandle, NotifyReceiver};
pub use backup::split_utf8_and_b64;
pub use db::{gc_room_db, import_room_zip, remove_sqlite_files};
pub use error::BanquetteError;
pub use types::{
    AppendResult, ChannelMessage, ImportRoomReport, ManifestRecord, NotifyEvent, RoomGcReport,
    RoomMember, SnapshotRecord, StateMutateResult, StateReadResult,
};
