//! Per-room engine (`banquette`) split vertically by domain:
//! `manifest`, `channel`, `state` (including snapshots), `ephemeral`, `sse`, `members`, and `backup`.

#![forbid(unsafe_code)]

mod backup;
mod channel;
mod ephemeral;
mod error;
mod manifest;
mod members;
mod room;
mod sse;
mod state;
mod types;

pub use backup::{gc_room_db, import_room_zip, remove_sqlite_files};
pub use error::BanquetteError;
pub use room::BanquetteHandle;
pub use sse::NotifyReceiver;
pub use types::{
    AppendResult, ChannelMessage, EphemeralSendResult, ImportRoomReport, ManifestRecord,
    NotifyEvent, RoomGcReport, RoomMember, SnapshotRecord, StateMutateResult, StateReadResult,
};
