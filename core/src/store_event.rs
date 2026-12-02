//! Appending to and reading the event log, the `event` table of `shuhari.db`.
//!
//! The table is append-only: triggers refuse UPDATE, DELETE and an INSERT that would replace a row, and this module offers neither. Rows are read and exported exactly as stored, so nothing an older or newer writer put there is lost.
//!
//! What a payload may be is decided once, by the table's CHECK: RFC 8259 JSON (SQLite's `json_valid`) whose top level is an object. Export passes every such payload through as text, duplicate keys and lone surrogates included; the typed view of a known kind is stricter (see `event`) and refuses per event, never for the whole log.

use std::io::Write;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::env::Moment;
use crate::event::{EventBody, EventPayload, event_payload_write};
use crate::{Error, ErrorUser};

/// The format version of the events this program writes, stated in each event's `format_version`: the envelope and the payloads' rules (see `event`). The store's own format (`store::STORE_FORMAT_VERSION`) is another matter: a store of a later format still holds events of this one.
pub const EVENT_FORMAT_VERSION: i64 = 1;

/// Part of the persisted format: the table and its guards. Columns are never removed or retyped; a column added later must be nullable or have a default, and comes last, as `ALTER TABLE` puts it (`EVENT_SCHEMA_ORIGIN_ADD`).
///
/// `seq` is where the event arrived in this store's log. `origin_seq` is NULL for an event written by this store and, for one received from another store, its writer's `seq` for it, so that every store numbers a device's events alike (`event_ledger::events_fold_order`).
pub(crate) const EVENT_SCHEMA: &str = "
CREATE TABLE event (
    seq INTEGER PRIMARY KEY,
    event_id TEXT NOT NULL UNIQUE,
    device_id TEXT NOT NULL,
    format_version INTEGER NOT NULL,
    time_ms INTEGER NOT NULL,
    utc_offset_minutes INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object'),
    origin_seq INTEGER
) STRICT;
CREATE TRIGGER event_append_only_update BEFORE UPDATE ON event BEGIN SELECT RAISE(ABORT, 'the event log is append-only'); END;
CREATE TRIGGER event_append_only_delete BEFORE DELETE ON event BEGIN SELECT RAISE(ABORT, 'the event log is append-only'); END;
-- INSERT OR REPLACE deletes the row it replaces without firing delete triggers, so a clashing insert is refused here.
CREATE TRIGGER event_append_only_replace BEFORE INSERT ON event WHEN EXISTS (SELECT 1 FROM event WHERE seq = NEW.seq OR event_id = NEW.event_id) BEGIN SELECT RAISE(ABORT, 'the event log is append-only'); END;
";

/// Brings an `event` table of store format 1 to the shape `EVENT_SCHEMA` creates. Adding a nullable column rewrites no row.
pub(crate) const EVENT_SCHEMA_ORIGIN_ADD: &str = "ALTER TABLE event ADD COLUMN origin_seq INTEGER";

/// An event row exactly as stored; `payload` is the stored JSON text, untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct EventRecord {
    /// Where the event arrived in this store's log.
    pub seq: i64,
    pub event_id: String,
    pub device_id: String,
    pub format_version: i64,
    pub time_ms: i64,
    /// Read as stored; our writer stores an `i32`, another writer might not have.
    pub utc_offset_minutes: i64,
    pub kind: String,
    pub payload: String,
    /// None for an event this store wrote; for one received from another store, its number in its writer's log (see `EVENT_SCHEMA`).
    pub origin_seq: Option<i64>,
}

impl EventRecord {
    /// The typed view; a payload this version cannot read is an error naming this event, not the log.
    pub fn body(&self) -> Result<EventBody, Error> {
        EventBody::parse(&self.kind, &self.payload).map_err(|detail| {
            ErrorUser::EventInvalid {
                seq: self.seq,
                kind: self.kind.clone(),
                detail,
            }
            .into()
        })
    }
}

pub(crate) fn event_append<P: EventPayload>(
    connection: &Connection,
    device_id: &str,
    moment: Moment,
    event_id: String,
    payload: &P,
) -> Result<EventRecord, Error> {
    // Our writer's rules are enforced here and nowhere on reading (see `event`).
    if let Err(detail) = payload.write_check() {
        return Err(Error::Internal(format!(
            "refusing to write a {} event that breaks the writer's rules: {detail}",
            P::KIND
        )));
    }
    let payload = event_payload_write(payload)?;
    // The writer must never write what the reader refuses.
    if let Err(detail) = EventBody::parse(P::KIND, &payload) {
        return Err(Error::Internal(format!(
            "refusing to write a {} event its own reader rejects: {detail}",
            P::KIND
        )));
    }
    connection.execute(
        "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![event_id, device_id, EVENT_FORMAT_VERSION, moment.time_ms, moment.utc_offset_minutes, P::KIND, payload],
    )?;
    Ok(EventRecord {
        seq: connection.last_insert_rowid(),
        event_id,
        device_id: device_id.to_string(),
        format_version: EVENT_FORMAT_VERSION,
        time_ms: moment.time_ms,
        utc_offset_minutes: moment.utc_offset_minutes.into(),
        kind: P::KIND.to_string(),
        payload,
        origin_seq: None,
    })
}

/// An event as it travels between stores: every column but where it arrived in a store's log, with `number`, its writer's `seq` for it (`EventRecord::origin_seq` for an event received, `seq` for one written here), which every store gives it alike. As JSON, its fields by name, `payload` a string holding the stored text exactly, never parsed or written again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventWire {
    pub number: i64,
    pub event_id: String,
    pub device_id: String,
    pub format_version: i64,
    pub time_ms: i64,
    pub utc_offset_minutes: i64,
    pub kind: String,
    pub payload: String,
}

impl EventWire {
    pub fn of_record(event: &EventRecord) -> EventWire {
        EventWire {
            number: event.origin_seq.unwrap_or(event.seq),
            event_id: event.event_id.clone(),
            device_id: event.device_id.clone(),
            format_version: event.format_version,
            time_ms: event.time_ms,
            utc_offset_minutes: event.utc_offset_minutes,
            kind: event.kind.clone(),
            payload: event.payload.clone(),
        }
    }
}

/// The event with id `event_id`, if the log holds it.
pub(crate) fn event_by_id(
    connection: &Connection,
    has_origin: bool,
    event_id: &str,
) -> Result<Option<EventRecord>, Error> {
    Ok(event_read(connection, has_origin, "WHERE event_id = ?1", [event_id])?.pop())
}

/// Whether `payload` is one the table's CHECK takes (`EVENT_SCHEMA`): RFC 8259 JSON whose top level is an object. Asked of SQLite, as the CHECK is, so that a check made before an insert, here or by a server, agrees with the table (a test pins the two together). `connection` is any SQLite connection.
pub fn event_payload_valid(connection: &Connection, payload: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT CASE WHEN json_valid(?1) THEN json_type(?1) = 'object' ELSE 0 END",
        [payload],
        |row| row.get(0),
    )?)
}

/// Stores an event received from another store, verbatim, its writer's number as its `origin_seq`. Nothing is checked beyond the table's own guards: it is the writer's event, and a reader takes what it can (see `event`).
pub(crate) fn event_insert_received(
    connection: &Connection,
    event: &EventWire,
) -> Result<EventRecord, Error> {
    connection.execute(
        "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload, origin_seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![event.event_id, event.device_id, event.format_version, event.time_ms, event.utc_offset_minutes, event.kind, event.payload, event.number],
    )?;
    Ok(EventRecord {
        seq: connection.last_insert_rowid(),
        event_id: event.event_id.clone(),
        device_id: event.device_id.clone(),
        format_version: event.format_version,
        time_ms: event.time_ms,
        utc_offset_minutes: event.utc_offset_minutes,
        kind: event.kind.clone(),
        payload: event.payload.clone(),
        origin_seq: Some(event.number),
    })
}

/// The events written by this store (`origin_seq` NULL, whatever their device id: a store restored from a backup may hold its own events received back) after `after_seq`, in `seq` order.
pub(crate) fn event_read_written_after(
    connection: &Connection,
    has_origin: bool,
    after_seq: i64,
) -> Result<Vec<EventRecord>, Error> {
    let written = if has_origin {
        "AND origin_seq IS NULL"
    } else {
        ""
    };
    event_read(
        connection,
        has_origin,
        &format!("WHERE seq > ?1 {written}"),
        [after_seq],
    )
}

/// Every event, in `seq` order. A table of store format 1 (`has_origin` false: one that has never merged) has no `origin_seq`: every event in it was written there or copied in whole.
pub(crate) fn event_read_all(
    connection: &Connection,
    has_origin: bool,
) -> Result<Vec<EventRecord>, Error> {
    event_read(connection, has_origin, "", [])
}

/// The events `filter` (a WHERE clause over `params`, or nothing) selects, in `seq` order.
fn event_read<P: rusqlite::Params>(
    connection: &Connection,
    has_origin: bool,
    filter: &str,
    params: P,
) -> Result<Vec<EventRecord>, Error> {
    let origin = if has_origin {
        "origin_seq"
    } else {
        "NULL AS origin_seq"
    };
    let mut statement = connection.prepare(&format!("SELECT seq, event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload, {origin} FROM event {filter} ORDER BY seq"))?;
    let events = statement
        .query_map(params, |row| {
            Ok(EventRecord {
                seq: row.get(0)?,
                event_id: row.get(1)?,
                device_id: row.get(2)?,
                format_version: row.get(3)?,
                time_ms: row.get(4)?,
                utc_offset_minutes: row.get(5)?,
                kind: row.get(6)?,
                payload: row.get(7)?,
                origin_seq: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(events)
}

/// The highest `seq` in the log, 0 when it is empty.
pub(crate) fn event_seq_max(connection: &Connection) -> Result<i64, Error> {
    Ok(
        connection.query_row("SELECT coalesce(max(seq), 0) FROM event", [], |row| {
            row.get(0)
        })?,
    )
}

#[derive(Serialize)]
struct EventLine<'a> {
    seq: i64,
    event_id: &'a str,
    device_id: &'a str,
    format_version: i64,
    time_ms: i64,
    utc_offset_minutes: i64,
    kind: &'a str,
    payload: &'a RawValue,
    /// Absent for an event written by the store exported, as every event of a store before format 2 was, so that such an export reads as it always has.
    #[serde(skip_serializing_if = "Option::is_none")]
    origin_seq: Option<i64>,
}

/// Writes the events as JSON lines, one object per event with the row's columns by name (`origin_seq` only when set) and `payload` embedded as the stored JSON text. The only change made to that text is that line breaks become spaces: in valid JSON they can only be whitespace between tokens (a string cannot hold a raw control character), so this changes no value and keeps one event per line. Whitespace around the outermost value is also dropped.
pub fn event_export_jsonl(events: &[EventRecord], out: &mut dyn Write) -> Result<(), Error> {
    for event in events {
        // Validated before the line breaks are touched, so that one inside a string (which would make the text invalid) is never turned into a valid space.
        serde_json::from_str::<&RawValue>(&event.payload)?;
        let one_line = event.payload.replace(['\n', '\r'], " ");
        let payload: &RawValue = serde_json::from_str(&one_line)?;
        let line = EventLine {
            seq: event.seq,
            event_id: &event.event_id,
            device_id: &event.device_id,
            format_version: event.format_version,
            time_ms: event.time_ms,
            utc_offset_minutes: event.utc_offset_minutes,
            kind: &event.kind,
            payload,
            origin_seq: event.origin_seq,
        };
        let mut text = serde_json::to_string(&line)?;
        text.push('\n');
        out.write_all(text.as_bytes()).map_err(Error::Output)?;
    }
    Ok(())
}
