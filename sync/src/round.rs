//! One round of sync with a server: check where the server stands, upload the files it lacks, send this store's events, take in the server's, then fetch the media the latest import's cards reference.
//!
//! Every step can be repeated: the server passes over events and files it holds, a merge passes over events the store holds, a file is written only whole and checked, and each cursor moves only once what it records is done. So a round that fails anywhere, or a process that dies in one, leaves the store as consistent as before, and the next round carries on.
//!
//! The round needs the session only for short local steps (`SyncLocal`), never while it waits on the server: reading what to send and which files the events need, each merge, and recording what was sent. Files are read and written beside the session (`ezber_core::store_file`).

use std::collections::{BTreeMap, BTreeSet};

use ezber_core::Error;
use ezber_core::session::Session;
use ezber_core::store::{EventsMerged, StorePaths};
use ezber_core::store_event::EventWire;
use ezber_core::store_file::{
    FileKind, FileRef, file_check, file_path, file_read, file_write, files_held, files_required,
    media_wanted,
};

use crate::protocol::PROTOCOL_EVENTS_BODY_MAX;
use crate::remote::{RecordUnusable, SyncError, SyncRemote};

/// How far the server's clock and this device's may differ before a round warns: further apart than a phone's clock drifts between network time checks, near enough that the order of reviews made minutes apart on two devices is still right. **[guess]**
pub const SYNC_CLOCK_SKEW_WARN_MS: i64 = 2 * 60_000;

/// How many events a round sends or asks for at once; a server gives at most `PROTOCOL_EVENTS_LIMIT_MAX`.
const SYNC_EVENTS_PAGE: usize = 500;

/// The most payload text a round sends at once: a quarter of the largest request a server takes, leaving room for the rest of each event and for escaping, so that a page of unusually large events still fits.
const SYNC_EVENTS_PAGE_BYTES: usize = PROTOCOL_EVENTS_BODY_MAX / 4;

/// The session, for the round's short local steps. The command line holds the session throughout; an app holding it behind a lock takes the lock for each step, so that reviewing goes on while the round waits on the server.
pub trait SyncLocal {
    fn with_session<T>(
        &mut self,
        step: impl FnOnce(&mut Session) -> Result<T, Error>,
    ) -> Result<T, Error>;
}

impl SyncLocal for Session {
    fn with_session<T>(
        &mut self,
        step: impl FnOnce(&mut Session) -> Result<T, Error>,
    ) -> Result<T, Error> {
        step(self)
    }
}

/// Something a round noticed that does not stop it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncWarning {
    /// The server is reached over plain HTTP on another machine: the credentials and the data are sent in clear.
    Unencrypted,
    /// The server's clock and this device's differ by more than `SYNC_CLOCK_SKEW_WARN_MS`: events this device writes are put where its clock says.
    ClockSkew { local_ms: i64, server_ms: i64 },
}

/// The files a step moved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncFilesMoved {
    pub up: Vec<FileRef>,
    pub down: Vec<FileRef>,
    /// Files too large for a server to take, with their sizes: never uploaded, so other devices go without them.
    pub too_large: Vec<(FileRef, u64)>,
    /// Files this store holds that are not what their names name (damaged on its disk), with what is wrong: not uploaded.
    pub damaged: Vec<(FileRef, String)>,
    /// Files the server refused, with what it said.
    pub refused: Vec<(FileRef, String)>,
    /// Files the store's imports need that neither it nor the server holds: a store that does must sync before any store can use those imports.
    pub lacking: Vec<FileRef>,
}

/// What sending did (`sync_push`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncPushed {
    pub mailbox_id: String,
    pub warnings: Vec<SyncWarning>,
    pub files: SyncFilesMoved,
    /// Events sent, this store's own and, to a mailbox it had never exchanged with, every other it holds.
    pub sent: usize,
}

/// The media a store wants: those the latest import's cards reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncMedia {
    /// Fetched by this round.
    pub fetched: usize,
    /// Held now, of `wanted`.
    pub here: usize,
    pub wanted: usize,
    /// Wanted, not held, and not on the server either (by name).
    pub absent: Vec<String>,
    /// Wanted and held, but not of the size the manifest says (damaged on this device; by name): not counted here, and not replaced.
    pub damaged: Vec<String>,
}

/// How a round ended.
#[derive(Debug)]
pub enum SyncEnd {
    /// A merge was refused because a card is up: an expected race with reviewing. What was merged stays; the next round resumes from there.
    Interrupted,
    /// Everything the server held was merged. Fetching the media comes after and can fail on its own, which leaves the events merged.
    Finished { media: Result<SyncMedia, SyncError> },
}

/// What a round did (`sync_round`).
#[derive(Debug)]
pub struct SyncRound {
    pub pushed: SyncPushed,
    /// Files fetched for the events taken in.
    pub files_down: Vec<FileRef>,
    /// Each merge, in order.
    pub merged: Vec<EventsMerged>,
    /// Records passed over as unreadable, and as written by a newer version (`SyncReceived`).
    pub skipped_unreadable: usize,
    pub skipped_newer: usize,
    pub end: SyncEnd,
}

/// Checks where the server stands, uploads every file the store's events need that the server lacks, and sends the store's events. Touches no state of the session, so it can run while a card is up.
pub fn sync_push(
    remote: &mut impl SyncRemote,
    local: &mut impl SyncLocal,
) -> Result<SyncPushed, SyncError> {
    let info = remote.info()?;
    let (local_ms, cursors, paths) = local.with_session(|session| {
        let store = session.store();
        Ok((
            store.now().time_ms,
            store.mailbox_cursors(&info.mailbox_id)?,
            store.paths().clone(),
        ))
    })?;
    if info.through < cursors.received_through {
        return Err(SyncError::ServerBehind {
            server_through: info.through,
            received_through: cursors.received_through,
        });
    }
    let mut warnings = Vec::new();
    if remote.unencrypted() {
        warnings.push(SyncWarning::Unencrypted);
    }
    if (info.time_ms - local_ms).abs() > SYNC_CLOCK_SKEW_WARN_MS {
        warnings.push(SyncWarning::ClockSkew {
            local_ms,
            server_ms: info.time_ms,
        });
    }
    let files = files_upload(remote, local, &paths)?;
    let sent = events_send(remote, local, &info.mailbox_id)?;
    Ok(SyncPushed {
        mailbox_id: info.mailbox_id,
        warnings,
        files,
        sent,
    })
}

/// What taking in the server's events did (`sync_receive`).
#[derive(Debug)]
pub struct SyncReceived {
    /// Files fetched for the events taken in.
    pub files_down: Vec<FileRef>,
    /// Each merge, in order.
    pub merged: Vec<EventsMerged>,
    /// A merge was refused because a card is up (`SyncEnd::Interrupted`).
    pub interrupted: bool,
    /// Records passed over as unreadable (`RecordUnusable::Unreadable`).
    pub skipped_unreadable: usize,
    /// Records passed over as written by a newer version (`RecordUnusable::Newer`).
    pub skipped_newer: usize,
}

/// One round: `sync_push`, `sync_receive`, then, unless that stopped short, `sync_media`.
pub fn sync_round(
    remote: &mut impl SyncRemote,
    local: &mut impl SyncLocal,
) -> Result<SyncRound, SyncError> {
    let pushed = sync_push(remote, local)?;
    let received = sync_receive(remote, local, &pushed.mailbox_id)?;
    let end = if received.interrupted {
        SyncEnd::Interrupted
    } else {
        SyncEnd::Finished {
            media: sync_media(remote, local),
        }
    };
    Ok(SyncRound {
        pushed,
        files_down: received.files_down,
        merged: received.merged,
        skipped_unreadable: received.skipped_unreadable,
        skipped_newer: received.skipped_newer,
        end,
    })
}

/// Takes in the server's events after this store's cursor for the mailbox `mailbox_id` (as `sync_push` found it), page by page, the files of each page's events new to the store fetched before it is merged.
pub fn sync_receive(
    remote: &mut impl SyncRemote,
    local: &mut impl SyncLocal,
    mailbox_id: &str,
) -> Result<SyncReceived, SyncError> {
    let paths = local.with_session(|session| Ok(session.store().paths().clone()))?;
    let mut received = SyncReceived {
        files_down: Vec::new(),
        merged: Vec::new(),
        interrupted: false,
        skipped_unreadable: 0,
        skipped_newer: 0,
    };
    loop {
        let after = local.with_session(|session| {
            Ok(session
                .store()
                .mailbox_cursors(mailbox_id)?
                .received_through)
        })?;
        let page = remote.events_after(after, SYNC_EVENTS_PAGE)?;
        if page.is_empty() {
            break;
        }
        for (_, unusable) in &page.skipped {
            match unusable {
                RecordUnusable::Unreadable => received.skipped_unreadable += 1,
                RecordUnusable::Newer => received.skipped_newer += 1,
            }
        }
        // Only the events the store does not hold need their files: a merge passes over the rest.
        let new: Vec<EventWire> = local.with_session(|session| {
            let store = session.store();
            let mut new = Vec::new();
            for (_, event) in &page.events {
                if !store.event_held(&event.event_id)? {
                    new.push(event.clone());
                }
            }
            Ok(new)
        })?;
        for event in &new {
            let fetched = files_fetch(remote, &paths, files_required(std::slice::from_ref(event)))
                .map_err(|error| match error {
                    SyncError::FileAbsent { kind, name } => SyncError::ImportFileAbsent {
                        event_id: event.event_id.clone(),
                        kind,
                        name,
                    },
                    other => other,
                })?;
            received.files_down.extend(fetched);
        }
        // Records skipped are passed over for good under this mailbox id: they are offered again only under a new one, after the server starts again.
        let skipped: Vec<i64> = page.skipped.iter().map(|(number, _)| *number).collect();
        match local.with_session(|session| {
            session.events_merge(&page.events, &skipped, mailbox_id, page.through)
        }) {
            Ok(merged) => received.merged.push(merged),
            // A card came up while the round waited on the server: expected, and the merge refused touched nothing. The next round resumes here.
            Err(Error::SessionTransition { .. }) => {
                received.interrupted = true;
                return Ok(received);
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(received)
}

/// The names of the files of every kind the store holds.
fn files_held_all(paths: &StorePaths) -> Result<BTreeMap<FileKind, BTreeSet<String>>, Error> {
    FileKind::ALL
        .into_iter()
        .map(|kind| Ok((kind, files_held(paths, kind)?)))
        .collect()
}

/// Fetches each of `files` the store does not hold; the ones fetched.
fn files_fetch(
    remote: &mut impl SyncRemote,
    paths: &StorePaths,
    files: impl IntoIterator<Item = FileRef>,
) -> Result<Vec<FileRef>, SyncError> {
    let held = files_held_all(paths)?;
    let mut fetched = Vec::new();
    for file in files {
        if held[&file.kind].contains(&file.name) {
            continue;
        }
        let bytes = remote.file_get(file.kind, &file.name)?;
        file_write(paths, file.kind, &file.name, &bytes)?;
        fetched.push(file);
    }
    Ok(fetched)
}

/// Makes the server hold every file the store's events need: each import's snapshot and media manifest and the media the latest import's cards reference, every round, so that a server restored, an upload cut off or a crash is made good by the next round. A required file the store lacks and the server holds is fetched, which repairs a store copied without it.
fn files_upload(
    remote: &mut impl SyncRemote,
    local: &mut impl SyncLocal,
    paths: &StorePaths,
) -> Result<SyncFilesMoved, SyncError> {
    let needed = local.with_session(|session| session.store().files_needed())?;
    let mut remote_held = BTreeMap::new();
    for kind in FileKind::ALL {
        remote_held.insert(kind, remote.files_held(kind)?);
    }
    let mut moved = SyncFilesMoved::default();
    let held_here = files_held_all(paths)?;
    let missing_here = needed.required.iter().filter(|file| {
        !held_here[&file.kind].contains(&file.name) && remote_held[&file.kind].contains(&file.name)
    });
    moved.down = files_fetch(remote, paths, missing_here.cloned())?;
    let held_here = files_held_all(paths)?;
    moved.lacking = needed
        .required
        .iter()
        .filter(|file| !held_here[&file.kind].contains(&file.name))
        .cloned()
        .collect();
    let media = match &needed.manifest_latest {
        Some(manifest) if held_here[&FileKind::Manifest].contains(manifest) => {
            media_wanted(paths, manifest)?.into_keys().collect()
        }
        // The latest manifest is lacking, and reported so: which media its cards reference cannot be known, and the events still go.
        _ => BTreeSet::new(),
    };
    let wanted = needed
        .required
        .into_iter()
        .chain(media.into_iter().map(|name| FileRef {
            kind: FileKind::Media,
            name,
        }));
    for file in wanted {
        if !held_here[&file.kind].contains(&file.name)
            || remote_held[&file.kind].contains(&file.name)
        {
            continue;
        }
        // A file that cannot go is reported and passed over, so that it never keeps the events from being sent.
        let path = file_path(paths, file.kind, &file.name);
        let size = std::fs::metadata(&path)
            .map_err(|error| {
                SyncError::Core(ezber_core::Error::Io {
                    path,
                    source: error,
                })
            })?
            .len();
        if size > file.kind.size_max() {
            moved.too_large.push((file, size));
            continue;
        }
        let bytes = file_read(paths, file.kind, &file.name)?;
        if let Err(detail) = file_check(file.kind, &file.name, &bytes) {
            moved.damaged.push((file, detail));
            continue;
        }
        match remote.file_put(file.kind, &file.name, &bytes) {
            Ok(()) => moved.up.push(file),
            Err(SyncError::Refused { detail }) => moved.refused.push((file, detail)),
            Err(error) => return Err(error),
        }
    }
    Ok(moved)
}

/// Sends the store's outgoing events (`ezber_core::store::Store::events_outgoing`) in pages, and records them sent once the server holds them all: recorded after a page, an interrupted first send to a mailbox under a new id would leave the other stores' events in later pages unsent for good. How many were sent.
fn events_send(
    remote: &mut impl SyncRemote,
    local: &mut impl SyncLocal,
    mailbox_id: &str,
) -> Result<usize, SyncError> {
    let outgoing = local.with_session(|session| session.store().events_outgoing(mailbox_id))?;
    let mut start = 0;
    while start < outgoing.events.len() {
        let mut end = start;
        let mut bytes = 0;
        while end < outgoing.events.len() && end - start < SYNC_EVENTS_PAGE {
            bytes += outgoing.events[end].payload.len();
            if end > start && bytes > SYNC_EVENTS_PAGE_BYTES {
                break;
            }
            end += 1;
        }
        remote.events_append(&outgoing.events[start..end])?;
        start = end;
    }
    if let Some(through_seq) = outgoing.through_seq {
        local
            .with_session(|session| session.store().events_sent_record(mailbox_id, through_seq))?;
    }
    Ok(outgoing.events.len())
}

/// The media of a round: fetches the media the latest import's cards reference that the store lacks, one file at a time, each written whole, so that a round cut off resumes with the next file.
pub fn sync_media(
    remote: &mut impl SyncRemote,
    local: &mut impl SyncLocal,
) -> Result<SyncMedia, SyncError> {
    let (manifest, paths) = local.with_session(|session| {
        let store = session.store();
        Ok((store.files_needed()?.manifest_latest, store.paths().clone()))
    })?;
    let paths = &paths;
    let wanted = match &manifest {
        Some(manifest) => media_wanted(paths, manifest)?,
        None => BTreeMap::new(),
    };
    let held = files_held(paths, FileKind::Media)?;
    let mut media = SyncMedia {
        fetched: 0,
        here: 0,
        wanted: wanted.len(),
        absent: Vec::new(),
        damaged: Vec::new(),
    };
    let mut missing = Vec::new();
    for (name, size) in &wanted {
        if !held.contains(name) {
            missing.push(name);
            continue;
        }
        // A file of another size than its manifest says is damaged, and not counted here; one damaged without changing size is not seen (checking each file's content every round would read every file).
        let path = file_path(paths, FileKind::Media, name);
        let held_size = std::fs::metadata(&path)
            .map_err(|source| SyncError::Core(Error::Io { path, source }))?
            .len();
        if held_size == *size {
            media.here += 1;
        } else {
            media.damaged.push(name.clone());
        }
    }
    for name in missing {
        match remote.file_get(FileKind::Media, name) {
            Ok(bytes) => {
                file_write(paths, FileKind::Media, name, &bytes)?;
                media.fetched += 1;
                media.here += 1;
            }
            // Not uploaded (yet, or ever, if no device that has it syncs), or too large to be: the cards show without it.
            Err(SyncError::FileAbsent { .. }) => media.absent.push(name.clone()),
            Err(error) => return Err(error),
        }
    }
    Ok(media)
}
