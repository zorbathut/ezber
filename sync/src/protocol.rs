//! What the client and the server send each other: JSON under `/v1`, a user's name and password (HTTP Basic) on every request.
//!
//! - `GET /v1/info` → `ProtocolInfo`.
//! - `GET /v1/events?after=N&limit=M` → `[ProtocolEvent]`, in arrival order, at most `PROTOCOL_EVENTS_LIMIT_MAX` and, past the first, `PROTOCOL_EVENTS_PAGE_BYTES` of payload.
//! - `POST /v1/events` with `[EventWire]` → `ProtocolAppended`; 409 with `ProtocolError` naming the event when one is held with other content, and then nothing is appended.
//! - `GET /v1/files/<kind>` → the names held, sorted. `HEAD`, `GET`, `PUT /v1/files/<kind>/<name>`: the kind one of `ezber_core::store_file::FileKind`'s words, the name 64 lowercase hexadecimal digits; a file is taken only once it checks out against its name, at most `FileKind::size_max` bytes.
//!
//! A failure is a status with a `ProtocolError` body.

use ezber_core::store_event::EventWire;
use serde::{Deserialize, Serialize};

/// The largest body of `POST /v1/events` a server takes.
pub const PROTOCOL_EVENTS_BODY_MAX: usize = 32 << 20;

/// The most events `GET /v1/events` gives at once, whatever `limit` asks.
pub const PROTOCOL_EVENTS_LIMIT_MAX: usize = 1000;

/// The most payload text `GET /v1/events` gives at once, beyond the first event: a page of unusually large events stays small enough to hold.
pub const PROTOCOL_EVENTS_PAGE_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolInfo {
    pub mailbox_id: String,
    pub time_ms: i64,
    /// The highest number the mailbox has given an event; 0 when it holds none.
    pub through: i64,
}

/// An event with the number the mailbox gave it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolEvent {
    pub mailbox_number: i64,
    pub event: EventWire,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolAppended {
    /// Events appended; the rest were held alike.
    pub appended: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolError {
    pub error: String,
    /// The event held with other content, on a conflict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
}

/// The most blob ids `POST /v1/blobs/held` takes at once.
pub const PROTOCOL_HELD_IDS_MAX: usize = 1000;

/// The length of the body of `POST /v1/events` carrying `records`, as JSON (`ProtocolRecordNew`), by which a device keeps a request within `PROTOCOL_EVENTS_BODY_MAX`.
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
