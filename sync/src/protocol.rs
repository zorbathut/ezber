//! What the client and the server send each other: JSON under `/v1` (records, keys and blobs sealed on the device, `crypt`), and HTTP Basic on every request but `GET /v1/salt`: the user's name and a secret, which is `auth` in lowercase hexadecimal (`crypt::PasswordKeys::auth_text`) for an account set up, or the setup code (`protocol_setup_code_canonical`) for the one request that sets an account up. The server keeps only each secret's hash (`protocol_secret_hash`). Binary values in JSON are standard base64 with padding.
//!
//! - `GET /v1/salt?user=NAME`, without credentials → `ProtocolSalt`: the salt a device stretches the password with before it can sign in.
//! - `PUT /v1/account` with `ProtocolAccountSetup`, under the setup code: sets the account up, once (204); 409 when another request set it up first, 401 when the code is not the account's (wrong, or used already).
//! - `GET /v1/account` → `ProtocolAccount`: the account's key, wrapped, for a device signing in.
//! - `POST /v1/password` with `ProtocolPasswordChange`: the new password's `auth` hash and the key wrapped anew (204); 409 when the account changed since the request's credentials were checked, or the key is not the account's.
//! - `GET /v1/info` → `ProtocolInfo`.
//! - `GET /v1/events?after=N&limit=M` → `[ProtocolRecord]`, in arrival order, at most `PROTOCOL_EVENTS_LIMIT_MAX` and, past the first, `PROTOCOL_EVENTS_PAGE_BYTES` of records.
//! - `POST /v1/events?mailbox_id=ID` with `[ProtocolRecordNew]` → `ProtocolAppended`: the records whose event ids the mailbox does not hold are appended in order, the others passed over whatever they hold.
//! - `POST /v1/blobs/held` with `[id]` (at most `PROTOCOL_HELD_IDS_MAX`) → the ids of those the server holds, sorted; each is marked used.
//! - `GET /v1/blobs/<id>` → the blob, to any user (404 when there is none), marked used; `PUT /v1/blobs/<id>` with the blob: taken only when it hashes to its id (`crypt::blob_id`), at most `PROTOCOL_BLOB_SIZE_MAX` bytes (201, or 204 when held already).
//! - `GET /v1/links` → `[ProtocolLink]`, the user's, by id; `PUT /v1/links/<id>?mailbox_id=ID` with the sealed link, at most `PROTOCOL_LINK_SIZE_MAX` bytes: stored in place of any the user holds of that id (201, or 204 when one was replaced).
//!
//! A write to the mailbox (records, links) names the mailbox id `GET /v1/info` gave, and is refused with 409 and `PROTOCOL_MAILBOX_CHANGED` when that is no longer the account's: the server started again, or the account was set up again, since.
//!
//! A failure is a status with a `ProtocolError` body: 400 for a request no device sends (an id or a body of the wrong shape), 401 for credentials not taken, 404 for no such route or blob, 408 for a body that did not arrive in time, 409 as above, 413 for a body over its limit, 422 for a blob that does not hash to its id.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shuhari_core::store_file::FILE_SNAPSHOT_SIZE_MAX;

/// The error of a write refused as meant for a mailbox no longer the account's, by which the client tells it from other refusals.
pub const PROTOCOL_MAILBOX_CHANGED: &str = "the mailbox changed since this device read it: the server started again, or the account was set up again";

/// The largest body of `POST /v1/events` a server takes.
pub const PROTOCOL_EVENTS_BODY_MAX: usize = 32 << 20;

/// The most records `GET /v1/events` gives at once, whatever `limit` asks.
pub const PROTOCOL_EVENTS_LIMIT_MAX: usize = 1000;

/// The most record bytes `GET /v1/events` gives at once, beyond the first record: a page of unusually large records stays small enough to hold.
pub const PROTOCOL_EVENTS_PAGE_BYTES: usize = 8 << 20;

/// The most blob ids `POST /v1/blobs/held` takes at once.
pub const PROTOCOL_HELD_IDS_MAX: usize = 1000;

/// The largest blob a server takes: the largest file a device sends (a snapshot), sealed (its tag).
pub const PROTOCOL_BLOB_SIZE_MAX: u64 = FILE_SNAPSHOT_SIZE_MAX + 16;

/// The largest sealed link a server takes: a link is one block of a record (`crypt::record_seal`) with room to spare.
pub const PROTOCOL_LINK_SIZE_MAX: usize = 4096;

/// The longest event id a server takes; a store's are UUIDs.
pub const PROTOCOL_EVENT_ID_LEN_MAX: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolInfo {
    pub mailbox_id: String,
    pub time_ms: i64,
    /// The highest number the mailbox has given a record; 0 when it holds none.
    pub through: i64,
    /// The account's key-check value (`crypt::AccountKeys::check`), hexadecimal.
    pub key_check: String,
}

/// A record as the mailbox gives it: the number it gave it, the event's id in clear, and the event sealed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolRecord {
    pub number: i64,
    pub event_id: String,
    /// Base64.
    pub record: String,
}

/// A record as a device sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolRecordNew {
    pub event_id: String,
    /// Base64.
    pub record: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolAppended {
    /// Records appended; the rest were passed over.
    pub appended: u64,
}

/// A link as the server gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolLink {
    pub id: String,
    /// Base64.
    pub record: String,
}

/// What the first device sends to set an account up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolAccountSetup {
    /// `protocol_secret_hash` of the secret the account's devices will sign in with.
    pub auth_hash: String,
    /// The account's key wrapped under the password's key (`crypt::MasterKey::wrap`), base64.
    pub wrapped_mk: String,
    /// The account's key-check value, hexadecimal.
    pub key_check: String,
    /// The account salt the password was stretched with (`crypt::AccountSalt`), hexadecimal.
    pub account_salt: String,
}

/// The account salt of a user (`GET /v1/salt?user=NAME`, asked before signing in, so without credentials): the account's, or a stable stand-in when the name has no account set up (`crypt::salt_fake`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolSalt {
    /// Hexadecimal.
    pub account_salt: String,
}

/// What a device signing in is given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolAccount {
    /// Base64.
    pub wrapped_mk: String,
    /// Hexadecimal.
    pub key_check: String,
}

/// A new password, as a device sends it: the same account key, wrapped under the new password's key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolPasswordChange {
    pub auth_hash: String,
    /// Base64.
    pub wrapped_mk: String,
    /// The key-check value of the key wrapped, hexadecimal: the server refuses a change whose key is not the account's (409), as a device still holding the key of an account since set up again would otherwise wrap its old key over the account's.
    pub key_check: String,
    /// The new account salt the new password was stretched with, hexadecimal.
    pub account_salt: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolError {
    pub error: String,
    /// The event a refusal is about, when it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
}

/// The hash by which the server knows a secret (`auth` as sent, or a setup code canonical): SHA-256 of its text, hexadecimal. The secrets are random and long, so a fast hash is enough: nobody can guess one from its hash.
pub fn protocol_secret_hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// A setup code as it is compared: its letters and digits, lowercase, so that one typed with the dashes it was printed with, or without them, or in capitals, is the same code.
pub fn protocol_setup_code_canonical(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Whether `event_id` is one a server takes: 1 to `PROTOCOL_EVENT_ID_LEN_MAX` visible ASCII characters.
pub fn protocol_event_id_valid(event_id: &str) -> bool {
    (1..=PROTOCOL_EVENT_ID_LEN_MAX).contains(&event_id.len())
        && event_id.bytes().all(|b| b.is_ascii_graphic())
}

/// The length of the body of `POST /v1/events` carrying `records` as JSON (`ProtocolRecordNew`), by which a device keeps a request within `PROTOCOL_EVENTS_BODY_MAX`.
pub fn protocol_records_body_len(records: &[crate::transport::RecordSealed]) -> usize {
    // `[`, `]`, the commas, and each `{"event_id":…,"record":"…"}`: the id as JSON says it, the record in padded base64.
    let items: usize = records
        .iter()
        .map(|record| {
            let id = serde_json::to_string(&record.event_id)
                .expect("a string is JSON")
                .len();
            r#"{"event_id":,"record":""}"#.len() + id + record.sealed.len().div_ceil(3) * 4
        })
        .sum();
    2 + items + records.len().saturating_sub(1)
}

/// The longest user name.
pub const PROTOCOL_USER_NAME_MAX: usize = 32;

/// Whether `name` is a user name: 1 to `PROTOCOL_USER_NAME_MAX` of lowercase letters, digits, `-` and `_`. A closed set, so a name can name a directory and can never hold the `:` that ends a name in HTTP Basic.
pub fn protocol_user_name_valid(name: &str) -> bool {
    (1..=PROTOCOL_USER_NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The password a password file holds: its text without one line break at its end (as an editor or `echo` leaves it); None for one empty after that. Whatever else it holds is the password, spaces included.
pub fn protocol_password_from_file(text: &str) -> Option<String> {
    let password = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    (!password.is_empty()).then(|| password.to_string())
}
