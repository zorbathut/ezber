//! What the server is to the device, below encryption (`SyncTransport`): a mailbox of sealed records numbered as they arrive, a store of sealed blobs by id that any of its users may read, and each user's links from their files to those blobs. Nothing here is readable without the account's key; `encrypted::EncryptedRemote` seals and opens it. The HTTP client (`http::HttpTransport`) is the real one; the tests use one in memory.

use std::collections::BTreeSet;

use crate::remote::SyncError;

/// Where the server's mailbox stands, and the account's key-check value (`crypt::AccountKeys::check`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransportInfo {
    /// Names the mailbox; a new one each time the server starts or the account is reset.
    pub mailbox_id: String,
    pub time_ms: i64,
    /// The highest number the mailbox has given a record; 0 when it holds none.
    pub through: i64,
    pub key_check: Vec<u8>,
}

/// A record, an event sealed (`crypt::record_seal`), with the event's id in clear beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordSealed {
    pub event_id: String,
    pub sealed: Vec<u8>,
}

/// A link, sealed, from one of the user's files to its blob, under its opaque id (`crypt::link_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSealed {
    pub id: String,
    pub sealed: Vec<u8>,
}

/// A server, below encryption.
pub trait SyncTransport {
    /// Whether what passes between this device and the server crosses a network in clear.
    fn unencrypted(&self) -> bool {
        false
    }

    fn info(&mut self) -> Result<TransportInfo, SyncError>;

    /// Up to `limit` of the records after the mailbox's number `after`, each with its number, in arrival order; possibly fewer though more follow (a page is limited in bytes too), and none when there are none after `after`.
    fn records_after(
        &mut self,
        after: i64,
        limit: usize,
    ) -> Result<Vec<(i64, RecordSealed)>, SyncError>;

    /// Appends the records whose event ids the mailbox does not hold, in the order given, passing over the others whatever their bytes: the receiving device's merge refuses an event held with other content.
    ///
    /// `mailbox_id` is the mailbox they are meant for, as `info` gave it; one that is no longer the account's is refused whole (`SyncError::MailboxChanged`).
    fn records_append(
        &mut self,
        mailbox_id: &str,
        records: &[RecordSealed],
    ) -> Result<(), SyncError>;

    /// Which of `ids` the server holds blobs of.
    fn blobs_held(&mut self, ids: &[String]) -> Result<BTreeSet<String>, SyncError>;

    /// The blob `id`; None when the server holds none of that id.
    fn blob_get(&mut self, id: &str) -> Result<Option<Vec<u8>>, SyncError>;

    /// Stores a blob, which the server checks against its id (`crypt::blob_id`); one held already is left as it is.
    fn blob_put(&mut self, id: &str, sealed: &[u8]) -> Result<(), SyncError>;

    /// Every link of the user's.
    fn links(&mut self) -> Result<Vec<LinkSealed>, SyncError>;

    /// Stores a link in the mailbox `mailbox_id` (as `records_append`), in place of any the user holds of that id: only the user's own devices write their links, and one that finds a link it cannot open puts a sound one over it.
    fn link_put(&mut self, mailbox_id: &str, link: &LinkSealed) -> Result<(), SyncError>;
}
