//! What the client and the server send each other: JSON under `/v1`, a bearer token on every request.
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
