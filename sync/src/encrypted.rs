//! The server as a round uses it (`SyncRemote`), over a transport that sees only sealed records, blobs and links (`transport::SyncTransport`): events are sealed before they leave and opened as they arrive, files are sealed into blobs and found again through the user's links (`crypt`).
//!
//! **Records a device cannot use.** A record that does not open under the account's record key (damaged, or put there by someone without the key), that opens but is not an event of this version, that names another event than the id beside it, or whose payload no store can hold, is passed over by number (`RemotePage::skipped`), counted as unreadable or as written by a newer version, and the round goes on. The merge moves the cursor past it, so it is offered again only under a new mailbox id (after the server starts again).
//!
//! **Files.** A file is sealed under a key made from its content (`crypt::blob_key_media` for media, `crypt::blob_key_personal` for snapshots and manifests) into a blob named by a hash of the sealed bytes. The user's link for the file, sealed under the record key and named by an HMAC of the file's kind and name, holds the blob's id and key. A blob is stored before its link, so that a link never names a blob that was never sent; a blob may still go (expired, or the server restored), and then the file reads as absent here and the next round sends it again.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use shuhari_core::store_event::{EventWire, event_payload_valid};
use shuhari_core::store_file::FileKind;
use zeroize::Zeroizing;

use crate::crypt::{
    AccountKeys, CRYPT_EVENT_VERSION, MasterKey, blob_id, blob_key_media, blob_key_personal,
    blob_open, blob_seal, bytes_equal_constant_time, event_associated, link_associated, link_id,
    record_open, record_seal,
};
use crate::protocol::{PROTOCOL_EVENTS_BODY_MAX, PROTOCOL_HELD_IDS_MAX, protocol_records_body_len};
use crate::remote::{RecordUnusable, RemoteInfo, RemotePage, SyncError, SyncRemote};
use crate::transport::{LinkSealed, RecordSealed, SyncTransport};

/// The most events sent at once.
const ENCRYPTED_APPEND_COUNT_MAX: usize = 500;

/// What a link holds, sealed: which file, its blob, and the blob's key. Part of the format of what devices keep on the server.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkPlain {
    kind: String,
    name: String,
    blob: String,
    /// The blob's key, hexadecimal.
    key: Zeroizing<String>,
}

/// A link as this device holds it, opened.
struct Link {
    blob: String,
    key: Zeroizing<[u8; 32]>,
}

/// The server, sealed and opened with the account's keys.
pub struct EncryptedRemote<T: SyncTransport> {
    transport: T,
    keys: AccountKeys,
    /// For `event_payload_valid`, which asks SQLite, as a store's own check does.
    sqlite: rusqlite::Connection,
    /// The user's links, by file, read once (`links_load`) and kept up with what this instance puts.
    links: Option<BTreeMap<(FileKind, String), Link>>,
    /// Whether the links were read again after a file was missing from them (`file_get`).
    links_reread: bool,
    /// Blob ids the server was found to hold.
    blobs_present: BTreeSet<String>,
    /// The mailbox `info` found, which every write names (`SyncTransport::records_append`).
    mailbox_id: Option<String>,
}

impl<T: SyncTransport> EncryptedRemote<T> {
    pub fn new(transport: T, master_key: &MasterKey) -> EncryptedRemote<T> {
        EncryptedRemote {
            transport,
            keys: master_key.keys(),
            sqlite: rusqlite::Connection::open_in_memory()
                .expect("an in-memory SQLite database opens"),
            links: None,
            links_reread: false,
            blobs_present: BTreeSet::new(),
            mailbox_id: None,
        }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.transport
    }

    /// The record of `event`: its version byte and its wire form as JSON, the payload's text exactly, sealed under the record key and bound to its id.
    fn event_seal(&self, event: &EventWire) -> Result<RecordSealed, SyncError> {
        let mut plaintext = Zeroizing::new(vec![CRYPT_EVENT_VERSION]);
        serde_json::to_writer(&mut *plaintext, event)
            .map_err(|error| SyncError::Core(error.into()))?;
        Ok(RecordSealed {
            event_id: event.event_id.clone(),
            sealed: record_seal(
                &self.keys.record,
                &event_associated(&event.event_id),
                &plaintext,
            ),
        })
    }

    /// The event a record holds, or why it cannot be used here.
    fn event_open(
        &self,
        record: &RecordSealed,
    ) -> Result<Result<EventWire, RecordUnusable>, SyncError> {
        let opened = self.event_parse(record);
        Ok(match opened {
            // A payload no store can hold would refuse its whole batch at every merge.
            Ok(event) if !event_payload_valid(&self.sqlite, &event.payload)? => {
                Err(RecordUnusable::Unreadable)
            }
            other => other,
        })
    }

    /// The event a record holds, its payload unchecked, or why it cannot be used here.
    fn event_parse(&self, record: &RecordSealed) -> Result<EventWire, RecordUnusable> {
        let plaintext = record_open(
            &self.keys.record,
            &event_associated(&record.event_id),
            &record.sealed,
        )
        .map_err(|_| RecordUnusable::Unreadable)?;
        let (version, json) = plaintext.split_first().ok_or(RecordUnusable::Unreadable)?;
        if *version > CRYPT_EVENT_VERSION {
            return Err(RecordUnusable::Newer);
        }
        if *version != CRYPT_EVENT_VERSION {
            return Err(RecordUnusable::Unreadable);
        }
        let event: EventWire = match serde_json::from_slice(json) {
            Ok(event) => event,
            // An object with fields this version does not know is a newer version's; anything else is no event at all.
            Err(_) => {
                return Err(
                    match serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(json)
                    {
                        Ok(fields)
                            if fields
                                .keys()
                                .any(|field| !EVENT_WIRE_FIELDS.contains(&field.as_str())) =>
                        {
                            RecordUnusable::Newer
                        }
                        _ => RecordUnusable::Unreadable,
                    },
                );
            }
        };
        // The id in clear is what the server passes over repeats by; the sealed one is what the store merges by: they must agree.
        if event.event_id != record.event_id {
            return Err(RecordUnusable::Unreadable);
        }
        Ok(event)
    }

    /// The key a file is sealed under.
    fn file_key(&self, kind: FileKind, plaintext: &[u8]) -> Zeroizing<[u8; 32]> {
        match kind {
            FileKind::Media => blob_key_media(plaintext),
            FileKind::Snapshot | FileKind::Manifest => {
                blob_key_personal(&self.keys.file, plaintext)
            }
        }
    }

    /// Reads the user's links and opens them; a link that does not open, or opens to something no device writes, is passed over, and its file reads as absent.
    fn links_read(&mut self) -> Result<BTreeMap<(FileKind, String), Link>, SyncError> {
        let mut links = BTreeMap::new();
        for sealed in self.transport.links()? {
            let Ok(plaintext) = record_open(
                &self.keys.record,
                &link_associated(&sealed.id),
                &sealed.sealed,
            ) else {
                continue;
            };
            let Ok(plain) = serde_json::from_slice::<LinkPlain>(&plaintext) else {
                continue;
            };
            let Some(kind) = FileKind::parse(&plain.kind) else {
                continue;
            };
            // A link is found by the id its file's kind and name give; one under another id is not this file's.
            if sealed.id != link_id(&self.keys.index, kind.word(), &plain.name) {
                continue;
            }
            let Some(key) = hex::decode(plain.key.as_str())
                .ok()
                .and_then(|key| <[u8; 32]>::try_from(key).ok())
            else {
                continue;
            };
            links.insert(
                (kind, plain.name),
                Link {
                    blob: plain.blob,
                    key: Zeroizing::new(key),
                },
            );
        }
        Ok(links)
    }

    /// The links, read at the first use (`links_read`).
    fn links_load(&mut self) -> Result<&BTreeMap<(FileKind, String), Link>, SyncError> {
        if self.links.is_none() {
            let links = self.links_read()?;
            self.blobs_held_ask(links.values().map(|link| link.blob.clone()).collect())?;
            self.links = Some(links);
        }
        Ok(self.links.as_ref().expect("read just now"))
    }

    /// Asks the server which of `ids` it holds, beyond those known to be held, and remembers those it does.
    fn blobs_held_ask(&mut self, ids: BTreeSet<String>) -> Result<(), SyncError> {
        let asked: Vec<String> = ids
            .into_iter()
            .filter(|id| !self.blobs_present.contains(id))
            .collect();
        for chunk in asked.chunks(PROTOCOL_HELD_IDS_MAX) {
            let held = self.transport.blobs_held(chunk)?;
            self.blobs_present.extend(held);
        }
        Ok(())
    }

    /// The mailbox writes are meant for: the one `info` found (a round asks it first), or, for a write without one, the one `info` finds now.
    fn mailbox_for_writes(&mut self) -> Result<String, SyncError> {
        if self.mailbox_id.is_none() {
            self.info()?;
        }
        Ok(self.mailbox_id.clone().expect("set by info"))
    }

    /// Sends `records`, a page at a time within the server's limits. A record too large for any page is refused here, naming its event.
    fn records_send(&mut self, records: &[RecordSealed]) -> Result<(), SyncError> {
        let mailbox_id = self.mailbox_for_writes()?;
        let mut start = 0;
        while start < records.len() {
            let mut end = start + 1;
            if protocol_records_body_len(&records[start..end]) > PROTOCOL_EVENTS_BODY_MAX {
                return Err(SyncError::Refused {
                    detail: format!(
                        "event {} is too large for the server to take",
                        records[start].event_id
                    ),
                });
            }
            while end < records.len()
                && end - start < ENCRYPTED_APPEND_COUNT_MAX
                && protocol_records_body_len(&records[start..=end]) <= PROTOCOL_EVENTS_BODY_MAX
            {
                end += 1;
            }
            self.transport
                .records_append(&mailbox_id, &records[start..end])?;
            start = end;
        }
        Ok(())
    }
}

/// The fields of `EventWire` as JSON, by which an event from a newer version, with fields of its own, is told from no event at all. A test pins it to the type.
const EVENT_WIRE_FIELDS: [&str; 8] = [
    "number",
    "event_id",
    "device_id",
    "format_version",
    "time_ms",
    "utc_offset_minutes",
    "kind",
    "payload",
];

impl<T: SyncTransport> SyncRemote for EncryptedRemote<T> {
    fn unencrypted(&self) -> bool {
        self.transport.unencrypted()
    }

    /// Where the mailbox stands, once the account's key-check value shows that this device's key is the account's: with another key it would send records no device can read and pass over every record it receives.
    fn info(&mut self) -> Result<RemoteInfo, SyncError> {
        let info = self.transport.info()?;
        if !bytes_equal_constant_time(&info.key_check, &self.keys.check) {
            return Err(SyncError::KeyMismatch);
        }
        self.mailbox_id = Some(info.mailbox_id.clone());
        Ok(RemoteInfo {
            mailbox_id: info.mailbox_id,
            time_ms: info.time_ms,
            through: info.through,
        })
    }

    fn events_after(&mut self, after: i64, limit: usize) -> Result<RemotePage, SyncError> {
        let records = self.transport.records_after(after, limit)?;
        let mut page = RemotePage {
            through: records.last().map_or(0, |(number, _)| *number),
            ..RemotePage::default()
        };
        for (number, record) in &records {
            match self.event_open(record)? {
                Ok(event) => page.events.push((*number, event)),
                Err(unusable) => page.skipped.push((*number, unusable)),
            }
        }
        Ok(page)
    }

    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError> {
        let records = events
            .iter()
            .map(|event| self.event_seal(event))
            .collect::<Result<Vec<_>, _>>()?;
        self.records_send(&records)
    }

    fn files_held(&mut self, kind: FileKind) -> Result<BTreeSet<String>, SyncError> {
        self.links_load()?;
        let links = self.links.as_ref().expect("loaded just now");
        Ok(links
            .iter()
            .filter(|((held, _), link)| *held == kind && self.blobs_present.contains(&link.blob))
            .map(|((_, name), _)| name.clone())
            .collect())
    }

    /// Opens the file's blob as its link names it. A file missing from the links is looked for once more in links read again, at most once per instance: another device may have sent it since they were read.
    fn file_get(&mut self, kind: FileKind, name: &str) -> Result<Vec<u8>, SyncError> {
        let absent = || SyncError::FileAbsent {
            kind,
            name: name.to_string(),
        };
        let key = (kind, name.to_string());
        if !self.links_load()?.contains_key(&key) && !self.links_reread {
            self.links_reread = true;
            self.links = None;
            self.links_load()?;
        }
        let Some(link) = self.links.as_ref().expect("loaded just now").get(&key) else {
            return Err(absent());
        };
        let (blob, file_key) = (link.blob.clone(), link.key.clone());
        let Some(sealed) = self.transport.blob_get(&blob)? else {
            self.blobs_present.remove(&blob);
            return Err(absent());
        };
        blob_open(&file_key, sealed).map_err(|_| SyncError::Remote {
            detail: format!("the server's copy of {kind} {name} does not open with its key: it is damaged, or not that file"),
        })
    }

    /// Seals the file into its blob, sends the blob unless the server holds it, and then the link to it unless the user holds one this device can open: one it cannot (damaged) is replaced.
    fn file_put(&mut self, kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), SyncError> {
        self.links_load()?;
        let key = self.file_key(kind, bytes);
        let sealed = blob_seal(&key, bytes.to_vec());
        let id = blob_id(&sealed);
        self.blobs_held_ask(BTreeSet::from([id.clone()]))?;
        if !self.blobs_present.contains(&id) {
            self.transport.blob_put(&id, &sealed)?;
            self.blobs_present.insert(id.clone());
        }
        drop(sealed);
        let file = (kind, name.to_string());
        if self
            .links
            .as_ref()
            .expect("loaded above")
            .contains_key(&file)
        {
            return Ok(());
        }
        let link_id = link_id(&self.keys.index, kind.word(), name);
        let plain = Zeroizing::new(
            serde_json::to_vec(&LinkPlain {
                kind: kind.word().to_string(),
                name: name.to_string(),
                blob: id.clone(),
                key: Zeroizing::new(hex::encode(*key)),
            })
            .map_err(|error| SyncError::Core(error.into()))?,
        );
        let sealed = record_seal(&self.keys.record, &link_associated(&link_id), &plain);
        let mailbox_id = self.mailbox_for_writes()?;
        self.transport.link_put(
            &mailbox_id,
            &LinkSealed {
                id: link_id,
                sealed,
            },
        )?;
        self.links
            .as_mut()
            .expect("loaded above")
            .insert(file, Link { blob: id, key });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_told_apart_are_the_wire_event_s_own() {
        let event = EventWire {
            number: 1,
            event_id: String::new(),
            device_id: String::new(),
            format_version: 1,
            time_ms: 0,
            utc_offset_minutes: 0,
            kind: String::new(),
            payload: String::new(),
        };
        let serde_json::Value::Object(fields) = serde_json::to_value(&event).unwrap() else {
            panic!("an event is an object")
        };
        let mut fields: Vec<&str> = fields.keys().map(String::as_str).collect();
        fields.sort_unstable();
        let mut known = EVENT_WIRE_FIELDS.to_vec();
        known.sort_unstable();
        assert_eq!(fields, known);
    }
}
