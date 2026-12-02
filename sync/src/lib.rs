//! Sync between Shuhari stores through a server, a mailbox and file store on a machine of the owner's.
//!
//! The server numbers events as they arrive and keeps files; a store sends what it wrote, takes in what it has not seen (`shuhari_core::session::Session::events_merge`) and fetches the files the events name. Everything is sealed on the device under the account's key (`crypt`) before it leaves, so the server holds only ciphertext and never sees a password. One round is written once (`round`), against a small interface to the server (`remote::SyncRemote`), which `encrypted::EncryptedRemote` provides over a transport of sealed records and blobs (`transport::SyncTransport`): the HTTP client (`http`) or, in the tests, a server in memory. `account` joins a device to its account; `config` keeps what it needs to sync.

pub mod account;
pub mod config;
pub mod crypt;
pub mod encrypted;
pub mod http;
pub mod protocol;
pub mod remote;
pub mod round;
pub mod transport;

pub use remote::{RecordUnusable, RemoteInfo, RemotePage, SyncError, SyncRemote};
pub use round::{
    SYNC_CLOCK_SKEW_WARN_MS, SyncEnd, SyncFilesMoved, SyncLocal, SyncMedia, SyncPushed,
    SyncReceived, SyncRound, SyncWarning, sync_media, sync_push, sync_receive, sync_round,
};
