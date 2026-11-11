//! Appending to and reading the event log, the `event` table of `ezber.db`.
//!
//! The table is append-only: triggers refuse UPDATE, DELETE and an INSERT that would replace a row, and this module offers neither. Rows are read and exported exactly as stored, so nothing an older or newer writer put there is lost.
//!
//! What a payload may be is decided once, by the table's CHECK: RFC 8259 JSON (SQLite's `json_valid`) whose top level is an object. Export passes every such payload through as text, duplicate keys and lone surrogates included; the typed view of a known kind is stricter (see `event`) and refuses per event, never for the whole log.

use std::io::Write;

use rusqlite::Connection;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::env::Moment;
use crate::event::{EventBody, EventPayload, event_payload_write};
use crate::store::STORE_FORMAT_VERSION;
use crate::{Error, ErrorUser};

/// Part of the persisted format: the table and its guards. Columns are never removed or retyped; a column added later must be nullable or have a default.
pub(crate) const EVENT_SCHEMA: &str = "
CREATE TABLE event (
    seq INTEGER PRIMARY KEY,
    event_id TEXT NOT NULL UNIQUE,
    device_id TEXT NOT NULL,
    format_version INTEGER NOT NULL,
    time_ms INTEGER NOT NULL,
    utc_offset_minutes INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object')
) STRICT;
CREATE TRIGGER event_append_only_update BEFORE UPDATE ON event BEGIN SELECT RAISE(ABORT, 'the event log is append-only'); END;
CREATE TRIGGER event_append_only_delete BEFORE DELETE ON event BEGIN SELECT RAISE(ABORT, 'the event log is append-only'); END;
-- INSERT OR REPLACE deletes the row it replaces without firing delete triggers, so a clashing insert is refused here.
CREATE TRIGGER event_append_only_replace BEFORE INSERT ON event WHEN EXISTS (SELECT 1 FROM event WHERE seq = NEW.seq OR event_id = NEW.event_id) BEGIN SELECT RAISE(ABORT, 'the event log is append-only'); END;
";

/// An event row exactly as stored; `payload` is the stored JSON text, untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct EventRecord {
    pub seq: i64,
    pub event_id: String,
    pub device_id: String,
    pub format_version: i64,
    pub time_ms: i64,
    /// Read as stored; our writer stores an `i32`, another writer might not have.
    pub utc_offset_minutes: i64,
    pub kind: String,
    pub payload: String,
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
        rusqlite::params![event_id, device_id, STORE_FORMAT_VERSION, moment.time_ms, moment.utc_offset_minutes, P::KIND, payload],
    )?;
    Ok(EventRecord {
        seq: connection.last_insert_rowid(),
        event_id,
        device_id: device_id.to_string(),
        format_version: STORE_FORMAT_VERSION,
        time_ms: moment.time_ms,
        utc_offset_minutes: moment.utc_offset_minutes.into(),
        kind: P::KIND.to_string(),
        payload,
    })
}

/// Every event, in `seq` order.
pub(crate) fn event_read_all(connection: &Connection) -> Result<Vec<EventRecord>, Error> {
    let mut statement = connection.prepare("SELECT seq, event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload FROM event ORDER BY seq")?;
    let events = statement
        .query_map([], |row| {
            Ok(EventRecord {
                seq: row.get(0)?,
                event_id: row.get(1)?,
                device_id: row.get(2)?,
                format_version: row.get(3)?,
                time_ms: row.get(4)?,
                utc_offset_minutes: row.get(5)?,
                kind: row.get(6)?,
                payload: row.get(7)?,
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
}

/// Writes the events as JSON lines, one object per event with the row's columns by name and `payload` embedded as the stored JSON text. The only change made to that text is that line breaks become spaces: in valid JSON they can only be whitespace between tokens (a string cannot hold a raw control character), so this changes no value and keeps one event per line. Whitespace around the outermost value is also dropped.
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
        };
        let mut text = serde_json::to_string(&line)?;
        text.push('\n');
        out.write_all(text.as_bytes()).map_err(Error::Output)?;
    }
    Ok(())
}
