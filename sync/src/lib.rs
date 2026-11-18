//! Sync between Ezber stores through a server, a mailbox and file store on a machine of the owner's.
//!
//! The server numbers events as they arrive and keeps files by name; a store sends what it wrote, takes in what it has not seen (`ezber_core::session::Session::events_merge`) and fetches the files the events name. One round of that is written once (`round`), against a small interface to the server (`remote::SyncRemote`), so that the same round runs against the HTTP client and against the in-memory server the tests use.

pub mod config;
pub mod http;
pub mod protocol;
pub mod remote;
pub mod round;

pub use remote::{RemoteInfo, SyncError, SyncRemote};
pub use round::{
    SYNC_CLOCK_SKEW_WARN_MS, SyncEnd, SyncExchanged, SyncFilesMoved, SyncLocal, SyncMedia,
    SyncPushed, SyncRound, SyncWarning, sync_exchange, sync_media, sync_push, sync_round,
};
