//! What a round asks of a server (`SyncRemote`), and how a round fails (`SyncError`).

use std::collections::BTreeSet;

use shuhari_core::Error;
use shuhari_core::store_event::EventWire;
use shuhari_core::store_file::FileKind;

/// Where the server's mailbox stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteInfo {
    /// Names the mailbox; a new one each time the server starts, when every store starts again from its first event.
    pub mailbox_id: String,
    /// The server's clock now.
    pub time_ms: i64,
    /// The highest number the mailbox has given an event; 0 when it holds none.
    pub through: i64,
}

/// Why a record the mailbox gave cannot be used here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordUnusable {
    /// It is damaged, was put there by someone without this account's key, or holds an event no store can hold.
    Unreadable,
    /// It was written by a newer version of Shuhari, which this one cannot read: an update would read it.
    Newer,
}

/// A page of the mailbox's records (`SyncRemote::events_after`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemotePage {
    /// The events, each with the mailbox's number for it.
    pub events: Vec<(i64, EventWire)>,
    /// The numbers of the records that cannot be used here, and why.
    pub skipped: Vec<(i64, RecordUnusable)>,
    /// The highest number in the page, of an event or a record skipped; 0 when the page is empty.
    pub through: i64,
}

impl RemotePage {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.skipped.is_empty()
    }
}

/// A server, as a round uses it: a mailbox that numbers events as they arrive, from 1, in arrival order, never reusing a number under one mailbox id; and a store of files by kind and name.
pub trait SyncRemote {
    /// Whether what passes between this device and the server crosses a network in clear.
    fn unencrypted(&self) -> bool {
        false
    }

    fn info(&mut self) -> Result<RemoteInfo, SyncError>;

    /// Up to `limit` of the records after the mailbox's number `after`, in arrival order, each the event it holds or passed over as unusable; possibly fewer than `limit` though more follow, and none when there are none after `after`.
    fn events_after(&mut self, after: i64, limit: usize) -> Result<RemotePage, SyncError>;

    /// Appends the events the mailbox does not hold (by event id), in as many requests as the server's limits need, passing over those it holds, whatever they hold: the receiving device's merge refuses one held with other content.
    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError>;

    /// The names of the files of `kind` the server holds.
    fn files_held(&mut self, kind: FileKind) -> Result<BTreeSet<String>, SyncError>;

    /// The bytes of a file the server holds; `SyncError::FileAbsent` when it holds none of that name.
    fn file_get(&mut self, kind: FileKind, name: &str) -> Result<Vec<u8>, SyncError>;

    /// Stores a file, which the server checks against its name; one it holds already is left as it is.
    fn file_put(&mut self, kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), SyncError>;
}

/// How a sync fails. `Core` carries the store's own errors; everything else is about the server or the way to it, which the user can act on.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Core(#[from] Error),
    /// The server could not be reached, or answered with a failure or with something no working server sends.
    #[error("the sync server: {detail}")]
    Remote { detail: String },
    /// The server refused this device's credentials: the password was changed or the account reset on another device, or the user removed.
    #[error(
        "the sync server did not accept this device's credentials: the password was changed or the account set up again elsewhere, or the user removed. Enter the password again"
    )]
    CredentialsRefused,
    #[error(
        "the server holds fewer events ({server_through}) than this device has seen from its mailbox ({received_through}) under the same mailbox id: its data was replaced while it ran. Restart it; after a restart every device exchanges everything once, and nothing is lost"
    )]
    ServerBehind {
        server_through: i64,
        received_through: i64,
    },
    #[error("the sync server does not hold {kind} {name}")]
    FileAbsent { kind: FileKind, name: String },
    #[error(
        "import {event_id} needs {kind} {name}, which neither this device nor the server holds, so this device takes in nothing the server holds after that import. It goes on once a device that holds the file syncs; if none does (the file was lost on the device that made the import), receiving stays stopped at that import"
    )]
    ImportFileAbsent {
        event_id: String,
        kind: FileKind,
        name: String,
    },
    /// The server refused a request as one it does not take (a file it found damaged, a body too large): this request failed, the next may not.
    #[error("the sync server refused it: {detail}")]
    Refused { detail: String },
    /// The server refused a write as meant for a mailbox no longer the account's: it started again, or the account was set up again, during this round. Nothing was written; the next round starts afresh.
    #[error(
        "the sync server's mailbox changed during this round (it started again, or the account was set up again); nothing was written, and the next sync starts afresh"
    )]
    MailboxChanged,
    /// The account's key-check value is not this device's key's: the account was set up again with another key since this device joined it.
    #[error(
        "this device's key is not this account's (the account was set up again since): set sync up again on this device"
    )]
    KeyMismatch,
    /// The device's sync settings are missing or unusable.
    #[error("{detail}")]
    Config { detail: String },
}

impl SyncError {
    /// Whether this is a bug rather than something the user can act on.
    pub fn is_bug(&self) -> bool {
        match self {
            SyncError::Core(error) => !matches!(error, Error::User(_) | Error::Output(_)),
            _ => false,
        }
    }
}
