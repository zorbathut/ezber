//! The store: a data directory holding the event log, the Anki snapshots, the index cache and backups of the log.
//!
//! - `shuhari.db` — the event log (`event`, see `store_event`) and `meta` (format version, device id). Persisted format. A store written before the project was renamed has it as `ezber.db`, which opening renames (`log_legacy_rename`).
//! - `snapshots/<sha256>.anki2.zst` — every imported collection, whole (see `anki_snapshot`). Persisted.
//! - `media/<sha256>` and `media-manifests/<sha256>.json` — the media of every import, and which name stood for which file (see `media`). Persisted.
//! - `index.db` — a cache derived from the snapshots and the import events (see `anki_index`). Deletable at any time, opened only when something needs it, so the log stays readable whatever state the cache or the snapshots are in.
//! - `backups/` — online backups of `shuhari.db`, written when the log has grown since the last; never deleted automatically.
//! - `tmp/` — scratch files, every one named with `TMP_PREFIX` (or, left by a build from before the rename, `TMP_PREFIX_LEGACY`); such a file left there by a crash is removed at open. Nothing else in `tmp/` is touched.
//! - `lock` — held with an exclusive advisory lock for as long as a `Store` is open, so only one process uses the directory at a time.
//!
//! A store is created only in a missing or completely empty directory, and removing one that a failed first import created (`discard_new`) removes only files whose names show they are ours, and directories only once empty: nothing a user put there is ever deleted.
//!
//! The directory is always given by the caller; nothing here knows a default location. Every file is written to `tmp/` first and renamed into place, and the directory is synced after the rename, so a crash leaves either the old file or the new one.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::anki_index::{
    AnkiIndex, IndexDerived, IndexImport, IndexRebuildReason, RevlogClassification,
};
use crate::anki_read::{ANKI_QUEUE_SUSPENDED, AnkiCollection, AnkiContent};
use crate::anki_render::{AnkiCardsRendered, anki_cards_render};
use crate::anki_snapshot::{SnapshotStored, snapshot_copy, snapshot_store};
use crate::deck_handover::{
    Conflict, ConflictKind, DeckSeen, cards_left_find, conflicts_find, deck_handover_of,
    deck_seen_read, decks_missing_find,
};
use crate::deck_import::{
    DeckImportBase, DeckImportOptions, DeckImportPlan, DeckImportStale, DeckImportStored,
    deck_import_prepare, deck_import_store, deck_imports_stale,
};
use crate::env::{Clock, Moment, Random, random_id};
use crate::error::io_error;
use crate::event::{
    EventBody, EventClient, EventDeckImport, EventExtra, EventImport, EventPayload, EventSyncMerged,
};
use crate::event_ledger::{
    EventLater, EventLedger, EventNotInForce, event_appended_sorts_after, events_fold_order,
};
use crate::media::{MediaImported, media_blob_path, media_dir_of, media_import};
use crate::store_event::{
    EVENT_SCHEMA, EVENT_SCHEMA_ORIGIN_ADD, EventRecord, EventWire, event_append, event_by_id,
    event_insert_received, event_payload_valid, event_read_all, event_read_written_after,
    event_seq_max,
};
use crate::store_file::{FileRef, file_name_valid, file_path, import_files};
use crate::{Error, ErrorUser};

/// The format version of `shuhari.db` this program writes and the newest it reads. A database with a newer version is refused. Version 2 added `event.origin_seq` (see `store_event::EVENT_SCHEMA`). A store of version 1 is read and written as it is, so that a store that never syncs can still be opened by a build of version 1; it is brought to version 2 by its first merge, after a backup (`log_migrate`).
pub const STORE_FORMAT_VERSION: i64 = 2;

/// Part of the persisted format: `format_version`, `device_id`, and for each mailbox this store has exchanged events with, `mailbox-received-through:<mailbox id>` (the mailbox's number for the last event merged from it) and `mailbox-sent-through:<mailbox id>` (the `seq` of the last event of this store's own sent to it); see `Store::mailbox_cursors`. The device id is fixed when the database is created; the triggers keep it so.
const META_SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value ANY NOT NULL) STRICT;
CREATE TRIGGER meta_device_id_update BEFORE UPDATE ON meta WHEN OLD.key = 'device_id' OR NEW.key = 'device_id' BEGIN SELECT RAISE(ABORT, 'the device id never changes'); END;
CREATE TRIGGER meta_device_id_delete BEFORE DELETE ON meta WHEN OLD.key = 'device_id' BEGIN SELECT RAISE(ABORT, 'the device id never changes'); END;
CREATE TRIGGER meta_device_id_replace BEFORE INSERT ON meta WHEN NEW.key = 'device_id' AND EXISTS (SELECT 1 FROM meta WHERE key = 'device_id') BEGIN SELECT RAISE(ABORT, 'the device id never changes'); END;
";

/// How long a connection waits for a database another program holds before reporting it busy.
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Where each part of a store lives within its directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorePaths {
    pub dir: PathBuf,
    pub log: PathBuf,
    /// Where the log was before the project was renamed (Ezber to Shuhari); a log there is moved to `log` at open (`log_legacy_rename`).
    pub log_legacy: PathBuf,
    pub index: PathBuf,
    pub snapshots: PathBuf,
    pub media: PathBuf,
    pub media_manifests: PathBuf,
    pub backups: PathBuf,
    pub tmp: PathBuf,
    pub lock: PathBuf,
}

impl StorePaths {
    pub fn new(dir: &Path) -> StorePaths {
        StorePaths {
            dir: dir.to_path_buf(),
            log: dir.join(LOG_NAME),
            log_legacy: dir.join(LOG_NAME_LEGACY),
            index: dir.join("index.db"),
            snapshots: dir.join("snapshots"),
            media: dir.join("media"),
            media_manifests: dir.join("media-manifests"),
            backups: dir.join("backups"),
            tmp: dir.join("tmp"),
            lock: dir.join("lock"),
        }
    }

    /// Whether a log is here, under its name or its name from before the rename: whether the directory holds a store.
    pub fn log_present(&self) -> Result<bool, Error> {
        Ok(self.log.try_exists().map_err(io_error(&self.log))?
            || self
                .log_legacy
                .try_exists()
                .map_err(io_error(&self.log_legacy))?)
    }
}

/// The log's file name.
const LOG_NAME: &str = "shuhari.db";

/// The log's file name before the project was renamed from Ezber. Part of the persisted format: a store of then must still open.
const LOG_NAME_LEGACY: &str = "ezber.db";

/// What SQLite may keep beside a database, each found by the database's own name with this appended: the rollback journal (which holds what a crash interrupted, and must stay with its database), and the write-ahead log and its index, should the log ever have been switched to WAL by hand.
const LOG_COMPANION_SUFFIXES: [&str; 3] = ["-journal", "-wal", "-shm"];

pub(crate) fn sqlite_busy_timeout_set(connection: &Connection) -> Result<(), Error> {
    Ok(connection.busy_timeout(SQLITE_BUSY_TIMEOUT)?)
}

/// Every scratch file's name starts with this, so that sweeping `tmp/` removes only our own files.
pub const TMP_PREFIX: &str = "shuhari-tmp-";

/// `TMP_PREFIX` before the project was renamed: a scratch file so named, left by a crash of a build from then, is ours too.
const TMP_PREFIX_LEGACY: &str = "ezber-tmp-";

/// A scratch file in the store's `tmp/`, on the same filesystem as its final place, named `TMP_PREFIX`, `prefix`, random characters and `suffix`.
pub(crate) fn file_temp(
    paths: &StorePaths,
    prefix: &str,
    suffix: &str,
) -> Result<tempfile::NamedTempFile, Error> {
    std::fs::create_dir_all(&paths.tmp).map_err(io_error(&paths.tmp))?;
    tempfile::Builder::new()
        .prefix(&format!("{TMP_PREFIX}{prefix}"))
        .suffix(suffix)
        .tempfile_in(&paths.tmp)
        .map_err(io_error(&paths.tmp))
}

/// Makes a rename into `dir` durable.
pub(crate) fn dir_sync(dir: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(io_error(dir))?;
    // Other platforms offer no portable way to sync a directory; there the rename is as durable as the filesystem makes it.
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Renames a finished scratch file into place (replacing what is there when `replace` is set, refusing otherwise) and syncs the directory.
pub(crate) fn file_persist(
    temp: tempfile::TempPath,
    target: &Path,
    replace: bool,
) -> Result<(), Error> {
    file_persist_unsynced(temp, target, replace)?;
    dir_sync(
        target.parent().ok_or_else(|| {
            Error::Internal(format!("{} has no parent directory", target.display()))
        })?,
    )
}

/// `file_persist` without syncing the directory, for many renames into one directory followed by one `dir_sync`.
pub(crate) fn file_persist_unsynced(
    temp: tempfile::TempPath,
    target: &Path,
    replace: bool,
) -> Result<(), Error> {
    let result = if replace {
        temp.persist(target)
    } else {
        temp.persist_noclobber(target)
    };
    result.map_err(|error| io_error(target)(error.error))?;
    Ok(())
}

pub(crate) fn file_sha256(path: &Path) -> Result<String, Error> {
    let mut file = File::open(path).map_err(io_error(path))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(io_error(path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreOpenMode {
    /// Create a store in a missing or empty directory; open the one there otherwise.
    CreateIfMissing,
    /// Open an existing store for reading and writing.
    Existing,
    /// Open an existing store without writing to the log or its backups. The index cache may still be rebuilt, and a log under its name from before the rename is renamed (`log_legacy_rename`), which changes none of its bytes.
    ReadOnly,
}

/// Whether opening the store backed up the log.
#[derive(Debug)]
pub enum StoreBackup {
    /// Not attempted: the store was opened read-only.
    Skipped,
    /// The log had not grown since the last backup.
    NotNeeded,
    Written(PathBuf),
    /// The backup failed; the store opened anyway.
    Failed(Error),
}

/// What opening the store did.
#[derive(Debug)]
pub struct StoreOpened {
    pub created: bool,
    pub backup: StoreBackup,
    /// Leftover scratch files removed.
    pub tmp_swept: u64,
}

/// What an import of an Anki collection may do to cards a deck import brought, which a collection import replaces whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnkiImportReplace {
    /// Refused while the import in force is a deck import (`ErrorUser::AnkiImportOverDeckImport`, naming it and how many cards would be dropped).
    IfNoDeckImport,
    /// Imported only while the import in force is still the deck import `import_event_id` and the collection would drop exactly `cards_dropped` cards: what such a refusal said, shown to the user who then chose to replace everything. Refused otherwise (`ErrorUser::AnkiImportReplaceChanged`).
    AsShown {
        import_event_id: String,
        cards_dropped: u64,
    },
    /// Imported whatever the import in force is.
    Everything,
}

/// The outcome of an import.
#[derive(Clone, Debug, PartialEq)]
pub struct AnkiImported {
    pub event: EventRecord,
    /// When an import that sorts after this one is held, that one: the latest import, which the index and the session use.
    pub not_in_force: Option<EventNotInForce>,
    pub summary: EventImport,
    pub snapshot: SnapshotStored,
    pub media: MediaImported,
}

/// Where this store stands with one mailbox.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MailboxCursors {
    /// The mailbox's number for the last event merged from it; 0 before the first.
    pub received_through: i64,
    /// The `seq` of the last of this store's own events sent to it; 0 before the first.
    pub sent_through: i64,
}

const MAILBOX_RECEIVED: &str = "mailbox-received-through:";
const MAILBOX_SENT: &str = "mailbox-sent-through:";

fn meta_integer(log: &Connection, key: &str) -> Result<i64, Error> {
    let value: Option<i64> = log
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(value.unwrap_or(0))
}

/// Raises the cursor at `key` to `through`; a cursor never goes back, so a stale exchange repeated (an expected race: a batch fetched before the last merge, merged after it) leaves it where it is.
fn meta_cursor_raise(log: &Connection, key: &str, through: i64) -> Result<(), Error> {
    log.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = max(value, excluded.value)",
        rusqlite::params![key, through],
    )?;
    Ok(())
}

/// What a store sends a mailbox next (`Store::events_outgoing`).
#[derive(Clone, Debug, PartialEq)]
pub struct EventsOutgoing {
    pub events: Vec<EventWire>,
    /// The `seq` to record as sent (`Store::events_sent_record`) once the mailbox holds every one of `events`, and not before: an event's `number` is its writer's, not this store's; None when there is nothing to send.
    pub through_seq: Option<i64>,
}

/// What merging a batch of events from a mailbox did (`Store::events_merge`).
#[derive(Clone, Debug, PartialEq)]
pub struct EventsMerged {
    /// The events this store did not hold, as stored, in the batch's order.
    pub arrived: Vec<EventRecord>,
    /// The marker written, when any event arrived but markers.
    pub marker: Option<EventRecord>,
    /// Deck imports that the merge left merged into another collection than the one in force before them (`deck_import::deck_imports_stale`), which were not so before it.
    pub deck_imports_stale: Vec<DeckImportStale>,
}

/// The files a store's events name (`Store::files_needed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesNeeded {
    /// Every import's snapshot and media manifest.
    pub required: std::collections::BTreeSet<FileRef>,
    /// The latest import's media manifest; None when there is no import or it has none (it was made before media was imported).
    pub manifest_latest: Option<String>,
}

/// An import whose event records a different revlog classification from the one recomputed from its snapshot when the index was built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexInconsistency {
    pub seq: i64,
    pub event_id: String,
    pub recorded: RevlogClassification,
    pub recomputed: RevlogClassification,
}

pub struct Store {
    paths: StorePaths,
    mode: StoreOpenMode,
    log: Connection,
    /// The format version of `shuhari.db`: 1 until a store of version 1 first merges (`log_migrate`).
    log_format: i64,
    index: Option<AnkiIndex>,
    index_rebuilt: Option<IndexRebuildReason>,
    device_id: String,
    opened: StoreOpened,
    clock: Box<dyn Clock>,
    random: Box<dyn Random>,
    client: EventClient,
    dir_created: bool,
    /// The ledger last read (`Store::ledger`), with the log's highest `seq` when it was read.
    ledger: RefCell<Option<(i64, Arc<EventLedger>)>>,
    // Last, so the lock is released only after everything else is closed.
    lock: File,
}

/// Takes the directory's exclusive lock, held until the returned file is dropped.
fn store_lock(paths: &StorePaths) -> Result<File, Error> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&paths.lock)
        .map_err(io_error(&paths.lock))?;
    match file_try_lock(&file) {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(ErrorUser::StoreLocked {
            dir: paths.dir.clone(),
        }
        .into()),
        Err(TryLockError::Error(error)) => Err(io_error(&paths.lock)(error)),
    }
}

/// Takes `file`'s exclusive lock without waiting. On Unix with flock(2) itself, which is what the standard library's `File::try_lock` does on Linux and macOS, but which it does not support on Android: one code path for all of them, so the desktop's tests exercise what a phone runs.
#[cfg(unix)]
fn file_try_lock(file: &File) -> Result<(), TryLockError> {
    use std::os::fd::AsRawFd;
    // SAFETY: a plain system call on a descriptor `file` keeps open for the duration of the call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::WouldBlock {
        Err(TryLockError::WouldBlock)
    } else {
        Err(TryLockError::Error(error))
    }
}

#[cfg(not(unix))]
fn file_try_lock(file: &File) -> Result<(), TryLockError> {
    file.try_lock()
}

/// Whether a directory holds nothing at all. A directory without a log receives a new store only then: even a `lock` or `tmp` there may be someone else's.
fn dir_is_empty(dir: &Path) -> Result<bool, Error> {
    Ok(std::fs::read_dir(dir)
        .map_err(io_error(dir))?
        .next()
        .is_none())
}

/// Whether `name` is one this program gives the files of the store's directory `dir_name` (`snapshots`, `media`, …).
fn file_name_ours(dir_name: &str, name: &str) -> bool {
    let hash = file_name_valid;
    match dir_name {
        "snapshots" => name.strip_suffix(".anki2.zst").is_some_and(hash),
        "media" => hash(name),
        "media-manifests" => name.strip_suffix(".json").is_some_and(hash),
        "backups" => backup_seq(name).is_some(),
        "tmp" => name.starts_with(TMP_PREFIX) || name.starts_with(TMP_PREFIX_LEGACY),
        _ => false,
    }
}

/// The file SQLite keeps beside the database at `log` with `suffix` (one of `LOG_COMPANION_SUFFIXES`).
fn log_companion(log: &Path, suffix: &str) -> PathBuf {
    let mut name = log.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Moves a log still under its name from before the rename (`LOG_NAME_LEGACY`) to `LOG_NAME`, with whatever SQLite keeps beside it (`LOG_COMPANION_SUFFIXES`) moved first and made durable before the log moves, so that a crash part way leaves each piece findable by the database it belongs to: a rollback journal never ends up under another database's name, where SQLite would not roll it back. Only ever called under the lock, before anything reads the log. Refused, with nothing moved, when a log is under both names (which one is the store cannot be told), when a companion is under the old name with no log beside it (it belongs to no database here), or when a companion would replace one already there.
fn log_legacy_rename(paths: &StorePaths) -> Result<(), Error> {
    let exists = |path: &Path| path.try_exists().map_err(io_error(path));
    let refused = |detail: String| -> Error {
        ErrorUser::StoreInvalid {
            path: paths.dir.clone(),
            detail,
        }
        .into()
    };
    if !exists(&paths.log_legacy)? {
        for suffix in LOG_COMPANION_SUFFIXES {
            if exists(&log_companion(&paths.log_legacy, suffix))? {
                return Err(refused(format!(
                    "it holds {LOG_NAME_LEGACY}{suffix}, which SQLite keeps beside the log under its name before the program was renamed, but no {LOG_NAME_LEGACY}: it may hold changes a crash left half done, which belong to a log that is not here; find that log and put it back beside it"
                )));
            }
        }
        return Ok(());
    }
    if exists(&paths.log)? {
        return Err(refused(format!(
            "it holds both {LOG_NAME} and {LOG_NAME_LEGACY}, the log's name before the program was renamed; keep the one that is the store, move the other out of the directory"
        )));
    }
    let mut moved = false;
    for suffix in LOG_COMPANION_SUFFIXES {
        let from = log_companion(&paths.log_legacy, suffix);
        if !exists(&from)? {
            continue;
        }
        let to = log_companion(&paths.log, suffix);
        if exists(&to)? {
            return Err(refused(format!(
                "it holds both {LOG_NAME_LEGACY}{suffix} and {LOG_NAME}{suffix}, which SQLite keeps beside a log, and only {LOG_NAME_LEGACY} as the log; which belongs to it cannot be told"
            )));
        }
        std::fs::rename(&from, &to).map_err(io_error(&from))?;
        moved = true;
    }
    if moved {
        dir_sync(&paths.dir)?;
    }
    std::fs::rename(&paths.log_legacy, &paths.log).map_err(io_error(&paths.log_legacy))?;
    dir_sync(&paths.dir)
}

fn log_open(path: &Path, mode: StoreOpenMode) -> Result<Connection, Error> {
    let access = if mode == StoreOpenMode::ReadOnly {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let connection = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    sqlite_busy_timeout_set(&connection)?;
    Ok(connection)
}

/// Creates `shuhari.db` complete in a scratch file and moves it into place, so a crash never leaves a half-made store.
fn log_create(paths: &StorePaths, random: &mut dyn Random) -> Result<(), Error> {
    let temp = file_temp(paths, "shuhari-", ".db")?.into_temp_path();
    {
        let mut connection = Connection::open(&temp)?;
        let transaction = connection.transaction()?;
        transaction.execute_batch(META_SCHEMA)?;
        transaction.execute_batch(EVENT_SCHEMA)?;
        transaction.execute(
            "INSERT INTO meta (key, value) VALUES ('format_version', ?1)",
            [STORE_FORMAT_VERSION],
        )?;
        transaction.execute(
            "INSERT INTO meta (key, value) VALUES ('device_id', ?1)",
            [random_id(random)],
        )?;
        transaction.commit()?;
        connection.close().map_err(|(_, error)| error)?;
    }
    file_persist(temp, &paths.log, false)
}

/// Reads and checks `meta`; returns the device id and the format version.
fn meta_read(log: &Connection, paths: &StorePaths) -> Result<(String, i64), Error> {
    let invalid = |detail: String| -> Error {
        ErrorUser::StoreInvalid {
            path: paths.log.clone(),
            detail,
        }
        .into()
    };
    let has_meta = log.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |row| row.get::<_, i64>(0),
    );
    match has_meta {
        Ok(1) => {}
        Ok(_) => return Err(invalid("it has no meta table".to_string())),
        Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::NotADatabase) => {
            return Err(invalid(error.to_string()));
        }
        Err(error) => return Err(error.into()),
    }
    let value = |key: &str| {
        log.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
            row.get::<_, rusqlite::types::Value>(0)
        })
        .optional()
    };
    let format_version = match value("format_version")? {
        Some(rusqlite::types::Value::Integer(version)) => version,
        other => return Err(invalid(format!("its format_version is {other:?}"))),
    };
    if format_version > STORE_FORMAT_VERSION {
        return Err(ErrorUser::StoreFormatNewer {
            dir: paths.dir.clone(),
            found: format_version,
            supported: STORE_FORMAT_VERSION,
        }
        .into());
    }
    if format_version < 1 {
        return Err(invalid(format!("its format_version is {format_version}")));
    }
    match value("device_id")? {
        Some(rusqlite::types::Value::Text(device_id)) => Ok((device_id, format_version)),
        other => Err(invalid(format!("its device_id is {other:?}"))),
    }
}

/// Brings a log of store format 1 to format 2, in one transaction: the `origin_seq` column added (no row rewritten) and the version raised. Done only after a backup of the log as it was (`backup_write`), so that a build of format 1 can still be given the log it knew.
fn log_migrate(log: &mut Connection) -> Result<(), Error> {
    let transaction = log.transaction()?;
    transaction.execute_batch(EVENT_SCHEMA_ORIGIN_ADD)?;
    transaction.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'format_version'",
        [STORE_FORMAT_VERSION],
    )?;
    transaction.commit()?;
    Ok(())
}

/// Removes our scratch files left in `tmp/` (regular files named with `TMP_PREFIX`); only ever called under the lock, when no scratch file of ours is in use. Anything else there is left alone.
fn tmp_sweep(paths: &StorePaths) -> Result<u64, Error> {
    if !paths.tmp.try_exists().map_err(io_error(&paths.tmp))? {
        return Ok(0);
    }
    let mut swept = 0;
    for entry in std::fs::read_dir(&paths.tmp).map_err(io_error(&paths.tmp))? {
        let entry = entry.map_err(io_error(&paths.tmp))?;
        let path = entry.path();
        let ours = entry.file_type().map_err(io_error(&path))?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| file_name_ours("tmp", name));
        if ours {
            std::fs::remove_file(&path).map_err(io_error(&path))?;
            swept += 1;
        }
    }
    Ok(swept)
}

const BACKUP_PREFIX: &str = "shuhari-";
/// `BACKUP_PREFIX` before the project was renamed: backups so named are ours too, and count toward whether the log has grown since the last.
const BACKUP_PREFIX_LEGACY: &str = "ezber-";
const BACKUP_SEQ_MARK: &str = "-seq";
const BACKUP_SUFFIX: &str = ".db";

/// The highest event `seq` a backup file holds, from its name; None for a name not of our backups.
fn backup_seq(name: &str) -> Option<i64> {
    name.strip_prefix(BACKUP_PREFIX)
        .or_else(|| name.strip_prefix(BACKUP_PREFIX_LEGACY))?
        .strip_suffix(BACKUP_SUFFIX)?
        .rsplit_once(BACKUP_SEQ_MARK)?
        .1
        .parse::<i64>()
        .ok()
}

/// The highest event `seq` covered by a backup, read from the backup file names; 0 when there are none.
fn backup_seq_latest(backups: &Path) -> Result<i64, Error> {
    if !backups.try_exists().map_err(io_error(backups))? {
        return Ok(0);
    }
    let mut latest = 0;
    for entry in std::fs::read_dir(backups).map_err(io_error(backups))? {
        let name = entry.map_err(io_error(backups))?.file_name();
        // Files not named like our backups are someone else's and are left out of the reckoning.
        let seq = name.to_str().and_then(backup_seq);
        if let Some(seq) = seq {
            latest = latest.max(seq);
        }
    }
    Ok(latest)
}

/// Writes an online backup of the log if it has grown since the last backup (`backup_write`).
fn backup_if_grown(
    log: &Connection,
    paths: &StorePaths,
    moment: Moment,
) -> Result<Option<PathBuf>, Error> {
    if event_seq_max(log)? <= backup_seq_latest(&paths.backups)? {
        return Ok(None);
    }
    backup_write(log, paths, moment).map(Some)
}

/// Writes an online backup of the log, named by the UTC time and the highest `seq` it holds.
fn backup_write(log: &Connection, paths: &StorePaths, moment: Moment) -> Result<PathBuf, Error> {
    let seq = event_seq_max(log)?;
    let time = chrono::DateTime::from_timestamp_millis(moment.time_ms).ok_or_else(|| {
        Error::Internal(format!(
            "clock reading {} ms is out of range",
            moment.time_ms
        ))
    })?;
    std::fs::create_dir_all(&paths.backups).map_err(io_error(&paths.backups))?;
    // Two backups in one millisecond (a first merge right after the open's, by a clock standing still) are told apart by a count before the `seq` mark, which `backup_seq` reads past.
    let stamp = time.format("%Y%m%dT%H%M%S%.3fZ").to_string();
    let mut target = paths.backups.join(format!(
        "{BACKUP_PREFIX}{stamp}{BACKUP_SEQ_MARK}{seq}{BACKUP_SUFFIX}"
    ));
    let mut count = 1;
    while target.try_exists().map_err(io_error(&target))? {
        count += 1;
        target = paths.backups.join(format!(
            "{BACKUP_PREFIX}{stamp}-{count}{BACKUP_SEQ_MARK}{seq}{BACKUP_SUFFIX}"
        ));
    }
    let temp = file_temp(paths, "backup-", ".db")?;
    {
        let mut to = Connection::open(temp.path())?;
        let step = Backup::new(log, &mut to)?.step(-1)?;
        if step != StepResult::Done {
            return Err(ErrorUser::Storage {
                detail: format!(
                    "backing up the event log stopped at {step:?}; another program may be using {}",
                    paths.log.display()
                ),
            }
            .into());
        }
        to.close().map_err(|(_, error)| error)?;
    }
    temp.as_file().sync_all().map_err(io_error(temp.path()))?;
    file_persist(temp.into_temp_path(), &target, false)?;
    Ok(target)
}

/// Checks the mailbox's numbers of a batch and of the records passed over beside it (`Store::events_merge`): together consecutive, starting at most one past `received_through`, ending at `mailbox_through`. A mailbox numbers its records from 1 as they arrive and never reuses a number, so an honest one gives nothing else; what is wrong, otherwise.
fn mailbox_numbers_check(
    batch: &[(i64, EventWire)],
    skipped: &[i64],
    received_through: i64,
    mailbox_through: i64,
) -> Result<(), String> {
    let mut numbers: Vec<i64> = batch.iter().map(|(number, _)| *number).collect();
    numbers.extend_from_slice(skipped);
    numbers.sort_unstable();
    let (Some(first), Some(last)) = (numbers.first(), numbers.last()) else {
        return Ok(());
    };
    if *first < 1 {
        return Err(format!("it numbered an event {first}; numbers start at 1"));
    }
    if *first > received_through + 1 {
        return Err(format!(
            "the batch starts at number {first}, but this store holds the mailbox only up to {received_through}: events {} to {} are missing",
            received_through + 1,
            first - 1
        ));
    }
    if let Some(pair) = numbers.windows(2).find(|pair| pair[1] != pair[0] + 1) {
        return Err(format!(
            "number {} is followed by {}, not by {}",
            pair[0],
            pair[1],
            pair[0] + 1
        ));
    }
    if *last != mailbox_through {
        return Err(format!(
            "the batch ends at number {last} but was given as ending at {mailbox_through}"
        ));
    }
    Ok(())
}

impl Store {
    /// Opens the store in `dir`; events appended through it name `client` as their writer.
    pub fn open(
        dir: &Path,
        mode: StoreOpenMode,
        mut clock: Box<dyn Clock>,
        mut random: Box<dyn Random>,
        client: EventClient,
    ) -> Result<Store, Error> {
        let paths = StorePaths::new(dir);
        let mut dir_created = false;
        if !paths.log_present()? {
            if mode != StoreOpenMode::CreateIfMissing {
                return Err(ErrorUser::StoreMissing {
                    dir: dir.to_path_buf(),
                }
                .into());
            }
            if !dir.try_exists().map_err(io_error(dir))? {
                std::fs::create_dir_all(dir).map_err(io_error(dir))?;
                dir_created = true;
            } else if !dir_is_empty(dir)? {
                return Err(ErrorUser::StoreDirNotEmpty {
                    dir: dir.to_path_buf(),
                }
                .into());
            }
        }
        let lock = store_lock(&paths)?;
        log_legacy_rename(&paths)?;
        // Looked at again under the lock: another process may have created the store meanwhile.
        let created = if paths.log.try_exists().map_err(io_error(&paths.log))? {
            false
        } else if mode == StoreOpenMode::CreateIfMissing {
            log_create(&paths, &mut *random)?;
            true
        } else {
            return Err(ErrorUser::StoreMissing {
                dir: dir.to_path_buf(),
            }
            .into());
        };
        let log = log_open(&paths.log, mode)?;
        let (device_id, log_format) = meta_read(&log, &paths)?;
        let tmp_swept = tmp_sweep(&paths)?;
        let backup = if mode == StoreOpenMode::ReadOnly {
            StoreBackup::Skipped
        } else {
            match backup_if_grown(&log, &paths, clock.now()) {
                Ok(Some(path)) => StoreBackup::Written(path),
                Ok(None) => StoreBackup::NotNeeded,
                Err(error) => StoreBackup::Failed(error),
            }
        };
        Ok(Store {
            paths,
            mode,
            log,
            log_format,
            index: None,
            index_rebuilt: None,
            device_id,
            opened: StoreOpened {
                created,
                backup,
                tmp_swept,
            },
            clock,
            random,
            client,
            dir_created,
            ledger: RefCell::new(None),
            lock,
        })
    }

    /// Opens (creating if needed) the store in `dir` and imports `source` into it. If the import is refused and the store was created for it, the store is removed again, so a mistyped path leaves nothing behind.
    pub fn open_and_import(
        dir: &Path,
        source: &Path,
        replace: AnkiImportReplace,
        clock: Box<dyn Clock>,
        random: Box<dyn Random>,
        client: EventClient,
    ) -> Result<(Store, AnkiImported), Error> {
        let mut store = Store::open(dir, StoreOpenMode::CreateIfMissing, clock, random, client)?;
        match store.anki_import(source, replace) {
            Ok(imported) => Ok((store, imported)),
            Err(error) if store.opened.created => match store.discard_new() {
                Ok(()) => Err(error),
                Err(discard) => Err(Error::Internal(format!(
                    "{error}; removing the store created for this import then failed: {discard}"
                ))),
            },
            Err(error) => Err(error),
        }
    }

    /// Removes a store this `Store` created and that has no events yet: the files it wrote, which only it could have written into a directory that was missing or empty, identified by name; then each directory once it is empty. A file someone else put there meanwhile is left, with the directories that hold it.
    fn discard_new(self) -> Result<(), Error> {
        if !self.opened.created || event_seq_max(&self.log)? != 0 {
            return Err(Error::Internal(
                "refusing to remove a store that was not just created or has events".to_string(),
            ));
        }
        let Store {
            paths,
            log,
            index,
            dir_created,
            lock,
            ..
        } = self;
        drop(index);
        log.close().map_err(|(_, error)| error)?;
        for file in [&paths.log, &paths.index] {
            if file.try_exists().map_err(io_error(file))? {
                std::fs::remove_file(file).map_err(io_error(file))?;
            }
        }
        for dir in [
            &paths.snapshots,
            &paths.media,
            &paths.media_manifests,
            &paths.backups,
            &paths.tmp,
        ] {
            if !dir.try_exists().map_err(io_error(dir))? {
                continue;
            }
            let dir_name = dir
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| Error::Internal(format!("{} has no name", dir.display())))?;
            for entry in std::fs::read_dir(dir).map_err(io_error(dir))? {
                let entry = entry.map_err(io_error(dir))?;
                let path = entry.path();
                let ours = entry.file_type().map_err(io_error(&path))?.is_file()
                    && entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| file_name_ours(dir_name, name));
                if ours {
                    std::fs::remove_file(&path).map_err(io_error(&path))?;
                }
            }
            if dir_is_empty(dir)? {
                std::fs::remove_dir(dir).map_err(io_error(dir))?;
            }
        }
        drop(lock);
        std::fs::remove_file(&paths.lock).map_err(io_error(&paths.lock))?;
        if dir_created && dir_is_empty(&paths.dir)? {
            std::fs::remove_dir(&paths.dir).map_err(io_error(&paths.dir))?;
        }
        Ok(())
    }

    pub fn opened(&self) -> &StoreOpened {
        &self.opened
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    /// A reading of the injected clock.
    pub fn now(&mut self) -> Moment {
        self.clock.now()
    }

    /// Appends an event stamped with the clock now and a new random id, naming this store's client as its writer unless the payload names one; returns the row and the payload as written.
    pub(crate) fn event_append<P: EventPayload>(
        &mut self,
        payload: &P,
    ) -> Result<(EventRecord, P), Error> {
        self.writable()?;
        let mut payload = payload.clone();
        payload
            .client_mut()
            .get_or_insert_with(|| self.client.clone());
        let event_id = random_id(&mut *self.random);
        let moment = self.clock.now();
        let record = event_append(&self.log, &self.device_id, moment, event_id, &payload)?;
        Ok((record, payload))
    }

    /// The whole log, typed; an event this version cannot read is listed in the ledger, not an error.
    ///
    /// Read once and kept while the log is unchanged: a status reads it several times, and reading a long log takes most of a second. The log only grows (a trigger refuses any change or deletion of an event, and only the holder of the store's exclusive lock writes to it), so its highest `seq` names its content; it is asked for on every call, a single indexed query, and a ledger read at another is read again. So the ledger kept cannot differ from the log, whoever appended to it.
    pub fn ledger(&self) -> Result<Arc<EventLedger>, Error> {
        let seq_max = event_seq_max(&self.log)?;
        if let Some((read_at, ledger)) = &*self.ledger.borrow()
            && *read_at == seq_max
        {
            return Ok(Arc::clone(ledger));
        }
        let events = self.events()?;
        // Keyed by what was read, not by the query above, so that the key names exactly the events the ledger holds.
        let read_at = events.last().map_or(0, |event| event.seq);
        let ledger = Arc::new(EventLedger::read(&events));
        *self.ledger.borrow_mut() = Some((read_at, Arc::clone(&ledger)));
        Ok(ledger)
    }

    /// The stored file a media name stands for in the latest import; None for a name it holds no file for.
    pub fn media_path(&mut self, name: &str) -> Result<Option<PathBuf>, Error> {
        let entry = self.index()?.media_lookup(name)?;
        Ok(entry.map(|entry| media_blob_path(&self.paths, &entry.sha256)))
    }

    fn writable(&self) -> Result<(), Error> {
        if self.mode == StoreOpenMode::ReadOnly {
            return Err(Error::Internal(
                "the store was opened read-only".to_string(),
            ));
        }
        Ok(())
    }

    /// Backs up the log if it has grown since the last backup, as opening does; for a long-lived process to call from time to time.
    pub fn backup_if_grown(&mut self) -> Result<Option<PathBuf>, Error> {
        self.writable()?;
        backup_if_grown(&self.log, &self.paths, self.clock.now())
    }

    /// Every event, in `seq` order. Never touches the index or the snapshots.
    pub fn events(&self) -> Result<Vec<EventRecord>, Error> {
        event_read_all(&self.log, self.log_format >= 2)
    }

    /// Whether the log holds the event `event_id`.
    pub fn event_held(&self, event_id: &str) -> Result<bool, Error> {
        Ok(event_by_id(&self.log, self.log_format >= 2, event_id)?.is_some())
    }

    /// Where this store stands with the mailbox `mailbox_id`.
    pub fn mailbox_cursors(&self, mailbox_id: &str) -> Result<MailboxCursors, Error> {
        Ok(MailboxCursors {
            received_through: meta_integer(&self.log, &format!("{MAILBOX_RECEIVED}{mailbox_id}"))?,
            sent_through: meta_integer(&self.log, &format!("{MAILBOX_SENT}{mailbox_id}"))?,
        })
    }

    /// The events this store wrote that it has not yet sent to the mailbox `mailbox_id`, in `seq` order, each with its number for the mailbox (its `seq`). Events received from elsewhere are never sent on, not even this store's own received back (a store restored from a backup): their writer sent them.
    pub fn events_unsent(&self, mailbox_id: &str) -> Result<Vec<EventWire>, Error> {
        let sent = self.mailbox_cursors(mailbox_id)?.sent_through;
        Ok(
            event_read_written_after(&self.log, self.log_format >= 2, sent)?
                .iter()
                .map(EventWire::of_record)
                .collect(),
        )
    }

    /// What this store sends the mailbox `mailbox_id` next, in `seq` order: the events it wrote and has not sent it (`events_unsent`), or, on a mailbox it has neither sent to nor received from, every event it holds, so that a mailbox new, or under a new id after a server starts again, receives other stores' events from it too. The mailbox passes over events it holds, so sending one twice is harmless.
    pub fn events_outgoing(&self, mailbox_id: &str) -> Result<EventsOutgoing, Error> {
        let has_origin = self.log_format >= 2;
        let records = if self.mailbox_cursors(mailbox_id)? == MailboxCursors::default() {
            event_read_all(&self.log, has_origin)?
        } else {
            let sent = self.mailbox_cursors(mailbox_id)?.sent_through;
            event_read_written_after(&self.log, has_origin, sent)?
        };
        Ok(EventsOutgoing {
            through_seq: records.last().map(|event| event.seq),
            events: records.iter().map(EventWire::of_record).collect(),
        })
    }

    /// Records that the mailbox `mailbox_id` holds this store's own events up to the one at `through_seq` (the last `events_unsent` gave and the mailbox took).
    pub fn events_sent_record(&mut self, mailbox_id: &str, through_seq: i64) -> Result<(), Error> {
        self.writable()?;
        let seq_max = event_seq_max(&self.log)?;
        if through_seq > seq_max {
            return Err(Error::Internal(format!(
                "events up to {through_seq} cannot have been sent: the log ends at {seq_max}"
            )));
        }
        meta_cursor_raise(
            &self.log,
            &format!("{MAILBOX_SENT}{mailbox_id}"),
            through_seq,
        )
    }

    /// Merges a batch the mailbox `mailbox_id` gave: its events with the mailbox's numbers for them, in the mailbox's order, up to its number `mailbox_through`, in one transaction (a store of format 1 first backed up and brought to format 2). `skipped` are the numbers of the records between them that this device could not use (unreadable, or written by a newer version): they are passed over for good under this mailbox id, and the cursor moves past them as past the rest. The numbers of the batch and `skipped` together must run on without a gap, the first at most one past the last number merged from the mailbox (an earlier one is a stale repeat, harmless) and the last `mailbox_through`; a batch breaking that is refused whole. Each event this store does not hold is stored verbatim (`store_event::event_insert_received`); one it holds alike (its own sent and given back, or one that came another way) is passed over, and one it holds with other content refuses the whole batch, and so does an import among the events not held unless the store holds the files it names (`store_file::files_required`). Then, if any event arrived but merge markers, a marker of this merge is appended (`event::EventSyncMerged`), and the cursor is raised to `mailbox_through`. An import arriving drops the index, which is brought up to date in the fold's order on next use. `session::Session::events_merge` is the way in: the live state must follow.
    pub(crate) fn events_merge(
        &mut self,
        batch: &[(i64, EventWire)],
        skipped: &[i64],
        mailbox_id: &str,
        mailbox_through: i64,
    ) -> Result<EventsMerged, Error> {
        self.writable()?;
        if batch.is_empty() && skipped.is_empty() {
            // Nothing given, nothing to record.
            return Ok(EventsMerged {
                arrived: Vec::new(),
                marker: None,
                deck_imports_stale: Vec::new(),
            });
        }
        let received_through = self.mailbox_cursors(mailbox_id)?.received_through;
        mailbox_numbers_check(batch, skipped, received_through, mailbox_through).map_err(
            |detail| ErrorUser::SyncMailboxNumbers {
                mailbox_id: mailbox_id.to_string(),
                detail,
            },
        )?;
        // The batch is checked before anything is written: an event held with other content refuses it, and a store of format 1 is migrated only when an event will arrive.
        let mut new: Vec<&EventWire> = Vec::new();
        for (_, event) in batch {
            let held = match event_by_id(&self.log, self.log_format >= 2, &event.event_id)? {
                Some(held) => Some(EventWire::of_record(&held)),
                None => new
                    .iter()
                    .find(|earlier| earlier.event_id == event.event_id)
                    .map(|earlier| (*earlier).clone()),
            };
            match held {
                // An honest store never sends what its own log refused; checked here so that such an event refuses the batch with a reason, not as a failed insert.
                None if !event_payload_valid(&self.log, &event.payload)? => {
                    return Err(ErrorUser::SyncEventInvalid {
                        event_id: event.event_id.clone(),
                        detail: "its payload is not a JSON object".to_string(),
                    }
                    .into());
                }
                None => new.push(event),
                Some(held) if held == *event => {}
                Some(held) => {
                    return Err(ErrorUser::SyncEventConflict {
                        event_id: event.event_id.clone(),
                        held: format!("{held:?}"),
                        received: format!("{event:?}"),
                    }
                    .into());
                }
            }
        }
        // Files first: an import is merged only once the files it names are here, so that no import is ever held that the index cannot apply for want of a file another store has.
        for event in new.iter().filter(|event| event.kind == EventImport::KIND) {
            // An import this version cannot read names no file it can know of; the index leaves it out (`Store::imports`).
            let Ok(EventBody::Import(import)) = EventBody::parse(&event.kind, &event.payload)
            else {
                continue;
            };
            for file in import_files(&import) {
                let path = file_path(&self.paths, file.kind, &file.name);
                if !path.try_exists().map_err(io_error(&path))? {
                    return Err(ErrorUser::SyncFileMissing {
                        event_id: event.event_id.clone(),
                        kind: file.kind,
                        name: file.name,
                    }
                    .into());
                }
            }
        }
        let stale_before = if new.iter().any(|event| event.kind == EventImport::KIND) {
            deck_imports_stale(&*self.ledger()?)
        } else {
            Vec::new()
        };
        if !new.is_empty() && self.log_format < STORE_FORMAT_VERSION {
            // A failed backup fails the merge: the log is not changed without one.
            backup_write(&self.log, &self.paths, self.clock.now())?;
            log_migrate(&mut self.log)?;
            self.log_format = STORE_FORMAT_VERSION;
        }
        let transaction = self.log.transaction()?;
        let mut arrived = Vec::new();
        for event in new {
            arrived.push(event_insert_received(&transaction, event)?);
        }
        let marker = if arrived
            .iter()
            .any(|event| event.kind != EventSyncMerged::KIND)
        {
            let marker = EventSyncMerged {
                mailbox_id: mailbox_id.to_string(),
                mailbox_through,
                client: Some(self.client.clone()),
                extra: EventExtra::default(),
            };
            let event_id = random_id(&mut *self.random);
            let moment = self.clock.now();
            Some(event_append(
                &transaction,
                &self.device_id,
                moment,
                event_id,
                &marker,
            )?)
        } else {
            None
        };
        meta_cursor_raise(
            &transaction,
            &format!("{MAILBOX_RECEIVED}{mailbox_id}"),
            mailbox_through,
        )?;
        transaction.commit()?;
        let deck_imports_stale = if arrived.iter().any(|event| event.kind == EventImport::KIND) {
            self.index = None;
            deck_imports_stale(&*self.ledger()?)
                .into_iter()
                .filter(|stale| !stale_before.contains(stale))
                .collect()
        } else {
            Vec::new()
        };
        Ok(EventsMerged {
            arrived,
            marker,
            deck_imports_stale,
        })
    }

    /// The files the store's events name (`store_file`): what it must hold for every import, and the media manifest of the latest import (in fold order), whose referenced media it wants (`store_file::media_wanted`).
    pub fn files_needed(&self) -> Result<FilesNeeded, Error> {
        let imports = self.imports()?;
        Ok(FilesNeeded {
            required: imports
                .iter()
                .flat_map(|(_, import)| import_files(import))
                .collect(),
            manifest_latest: imports
                .last()
                .and_then(|(_, import)| import.media_manifest_sha256.clone()),
        })
    }

    /// The import events this version can read, in fold order (`event_ledger::events_fold_order`), the order the index applies them in. Only import events are parsed, so no other event can stop the index; an unreadable import is left out here (its snapshot cannot be known) and reported by the ledger.
    fn imports(&self) -> Result<Vec<(EventRecord, EventImport)>, Error> {
        let events = self.events()?;
        let mut imports = Vec::new();
        for event in events_fold_order(&events) {
            if event.kind != EventImport::KIND {
                continue;
            }
            if let Ok(EventBody::Import(import)) = event.body() {
                imports.push((event.clone(), import));
            }
        }
        Ok(imports)
    }

    fn index_ensure(&mut self) -> Result<(), Error> {
        if self.index.is_none() {
            let imports: Vec<IndexImport> = self
                .imports()?
                .into_iter()
                .map(|(event, import)| IndexImport {
                    event_id: event.event_id,
                    snapshot_sha256: import.snapshot_sha256,
                    media_manifest_sha256: import.media_manifest_sha256,
                })
                .collect();
            let (index, rebuilt) = AnkiIndex::open(&self.paths, &imports)?;
            self.index = Some(index);
            self.index_rebuilt = rebuilt;
        }
        Ok(())
    }

    /// The index, opened (and rebuilt if needed) on first use. Failing to build it fails only what needs it.
    pub fn index(&mut self) -> Result<&AnkiIndex, Error> {
        self.index_ensure()?;
        self.index
            .as_ref()
            .ok_or_else(|| Error::Internal("the index was not opened".to_string()))
    }

    /// Why the index was rebuilt when it was opened, if it was.
    pub fn index_rebuilt(&self) -> Option<&IndexRebuildReason> {
        self.index_rebuilt.as_ref()
    }

    /// Imports whose recorded revlog classification differs from the one the index recomputed from the snapshots.
    pub fn index_inconsistencies(&mut self) -> Result<Vec<IndexInconsistency>, Error> {
        let imports = self.imports()?;
        let recomputed = self.index()?.revlog_classifications()?;
        let mut inconsistencies = Vec::new();
        for ((event, import), (event_id, recomputed)) in imports.into_iter().zip(recomputed) {
            if event.event_id != event_id {
                return Err(Error::Internal(format!(
                    "the index lists import {event_id} where the log has {}",
                    event.event_id
                )));
            }
            let recorded = RevlogClassification {
                new: import.revlog_new,
                changed: import.revlog_changed,
                vanished: import.revlog_vanished,
                reappeared: import.revlog_reappeared,
            };
            if recorded != recomputed {
                inconsistencies.push(IndexInconsistency {
                    seq: event.seq,
                    event_id,
                    recorded,
                    recomputed,
                });
            }
        }
        Ok(inconsistencies)
    }

    /// Imports the Anki collection at `source`: `anki_import_prepare` then `anki_import_commit`.
    pub fn anki_import(
        &mut self,
        source: &Path,
        replace: AnkiImportReplace,
    ) -> Result<AnkiImported, Error> {
        self.writable()?;
        let paths = self.paths.clone();
        let prepared = anki_import_prepare(&paths, source)?;
        self.anki_import_commit(prepared, replace)
    }

    /// Records a prepared import: applies it to the index and appends its `import` event inside the index transaction. Short; the slow part is the preparation.
    pub fn anki_import_commit(
        &mut self,
        prepared: AnkiImportPrepared,
        replace: AnkiImportReplace,
    ) -> Result<AnkiImported, Error> {
        self.writable()?;
        Ok(self
            .import_record(prepared, ImportKind::Collection(replace))?
            .0)
    }

    /// Records an import whose snapshot, media and manifest are stored: applies it to the index and appends its `import` event inside the index transaction, with, for a deck import, the handover of each deck it created in the same transaction of the log. Returns those handovers too.
    fn import_record(
        &mut self,
        prepared: AnkiImportPrepared,
        kind: ImportKind,
    ) -> Result<(AnkiImported, Vec<EventRecord>), Error> {
        let ledger = self.ledger()?;
        let deck = match kind {
            ImportKind::Collection(replace) => {
                let latest_deck = ledger
                    .import_latest()
                    .filter(|latest| latest.payload.deck_import.is_some())
                    .map(|latest| latest.event_id.clone());
                // Counted here, where the index is open; the preparation has stored the snapshot and media by now, which is harmless: they are content-addressed, and merely unused.
                let mut cards_dropped = || -> Result<u64, Error> {
                    let held: HashSet<i64> =
                        prepared.content.cards.iter().map(|card| card.id).collect();
                    Ok(self
                        .index()?
                        .cards()?
                        .iter()
                        .filter(|card| !held.contains(&card.id))
                        .count() as u64)
                };
                match (replace, latest_deck) {
                    (AnkiImportReplace::Everything, _)
                    | (AnkiImportReplace::IfNoDeckImport, None) => {}
                    (AnkiImportReplace::IfNoDeckImport, Some(import_event_id)) => {
                        return Err(ErrorUser::AnkiImportOverDeckImport {
                            cards_dropped: cards_dropped()?,
                            import_event_id,
                        }
                        .into());
                    }
                    (
                        AnkiImportReplace::AsShown {
                            import_event_id,
                            cards_dropped: shown,
                        },
                        latest,
                    ) => {
                        if latest.as_ref() != Some(&import_event_id) || cards_dropped()? != shown {
                            return Err(ErrorUser::AnkiImportReplaceChanged.into());
                        }
                    }
                }
                None
            }
            ImportKind::Deck(deck) => {
                let now = DeckImportBase::of(&ledger);
                if now.import != deck.base.import {
                    return Err(ErrorUser::DeckImportStale {
                        detail: "another import is in force now".to_string(),
                    }
                    .into());
                }
                if now.decks_handed_over != deck.base.decks_handed_over {
                    return Err(ErrorUser::DeckImportStale {
                        detail: "a deck was handed over meanwhile".to_string(),
                    }
                    .into());
                }
                Some(deck)
            }
        };
        let AnkiImportPrepared {
            source_path,
            source_path_canonical,
            snapshot_sha256,
            content,
            snapshot,
            rendered,
            media,
            media_dir,
        } = prepared;
        self.index_ensure()?;
        let event_id = random_id(&mut *self.random);
        let moment = self.clock.now();
        if let Some(base) = deck.as_ref().and_then(|deck| deck.base.import.as_ref()) {
            let base_event = event_by_id(&self.log, self.log_format >= 2, &base.event_id)?
                .ok_or_else(|| Error::Internal(format!("the log lost import {}", base.event_id)))?;
            let number = event_seq_max(&self.log)? + 1;
            if !event_appended_sorts_after(moment.time_ms, &self.device_id, number, &base_event) {
                return Err(ErrorUser::DeckImportClockBehind {
                    now_ms: moment.time_ms,
                    base_ms: base_event.time_ms,
                }
                .into());
            }
        }
        let handover_ids: Vec<String> = deck
            .iter()
            .flat_map(|deck| &deck.created)
            .map(|_| random_id(&mut *self.random))
            .collect();
        let index = self
            .index
            .as_mut()
            .ok_or_else(|| Error::Internal("the index was not opened".to_string()))?;
        // Cards first seen in their deck at this import count from its moment.
        let mut seen = deck_seen_read(index, &ledger)?;
        for card in &content.cards {
            seen.entry((card.id, card.deck_home())).or_insert(DeckSeen {
                time_ms: moment.time_ms,
                suspended: card.queue == ANKI_QUEUE_SUSPENDED,
            });
        }
        let conflicts = conflicts_find(&content.revlog, &content.cards, &ledger, &seen);
        let cards_left = cards_left_find(&content.cards, &ledger, &seen).len() as u64;
        let decks_missing = decks_missing_find(&content.decks, &ledger).len() as u64;
        let import = IndexImport {
            event_id: event_id.clone(),
            snapshot_sha256: snapshot_sha256.clone(),
            media_manifest_sha256: Some(media.manifest_sha256.clone()),
        };
        let derived = IndexDerived::new(&rendered, Some(media.manifest.clone()));
        let (log, device_id, client) = (&self.log, &self.device_id, &self.client);
        // The event is appended inside the index transaction, which commits only after it: if the append fails the index is unchanged, and if the commit fails the index lags the log, which the next open detects and repairs by rebuilding.
        let (event, summary, handovers) = index.apply(&import, &content, &derived, |classification| {
            if deck.is_some()
                && (classification.new, classification.changed, classification.vanished) != (0, 0, 0)
            {
                return Err(Error::Internal(format!(
                    "a deck import carries the revlog over row for row, yet it classifies as {classification:?}"
                )));
            }
            let summary = EventImport {
                deck_import: deck.as_ref().map(|deck| deck.part.clone()),
                client: Some(client.clone()),
                ..event_import_of(&ImportCounts {
                    source_path: &source_path,
                    source_path_canonical: &source_path_canonical,
                    snapshot_sha256: &snapshot_sha256,
                    content: &content,
                    classification,
                    rendered: &rendered,
                    media: &media,
                    media_dir: &media_dir,
                    conflicts: &conflicts,
                    cards_left,
                    decks_missing,
                })
            };
            let transaction = log.unchecked_transaction()?;
            let event = event_append(&transaction, device_id, moment, event_id.clone(), &summary)?;
            // Each deck the import created is handed over, from the merged content: it exists nowhere else. Same moment, later in the log, so it sorts after the import.
            let mut handovers = Vec::new();
            for (deck_id, handover_id) in deck
                .iter()
                .flat_map(|deck| &deck.created)
                .zip(&handover_ids)
            {
                let mut handover =
                    deck_handover_of(&content.decks, &content.cards, *deck_id, event_id.clone())?;
                handover.client = Some(client.clone());
                handovers.push(event_append(
                    &transaction,
                    device_id,
                    moment,
                    handover_id.clone(),
                    &handover,
                )?);
            }
            transaction.commit()?;
            Ok((event, summary, handovers))
        })?;
        // The index applied the import last; if the fold puts another import after it (one from another device whose clock was ahead), the index is opened again on next use, and rebuilt in the fold's order. The import is recorded, so this cannot fail it: a log that cannot be read again drops the index too, and the next use that opens it reports why.
        let last = self
            .imports()
            .map(|imports| imports.last().map(|(last, _)| last.clone()));
        let not_in_force = match &last {
            Ok(Some(last)) if last.event_id == event.event_id => None,
            Ok(Some(last)) => {
                self.index = None;
                Some(EventNotInForce {
                    part: "the latest import".to_string(),
                    in_force: EventLater {
                        event_id: last.event_id.clone(),
                        device_id: last.device_id.clone(),
                        time_ms: last.time_ms,
                    },
                })
            }
            _ => {
                self.index = None;
                None
            }
        };
        Ok((
            AnkiImported {
                event,
                not_in_force,
                summary,
                snapshot,
                media,
            },
            handovers,
        ))
    }

    /// The import a deck import would merge into now, and the handovers its plan depends on: for `deck_import::deck_import_prepare`, which can then run without the store.
    pub fn deck_import_base(&self) -> Result<DeckImportBase, Error> {
        Ok(DeckImportBase::of(&*self.ledger()?))
    }

    /// What importing the deck package at `package` would do, writing nothing but scratch files.
    pub fn deck_import_preview(
        &self,
        package: &Path,
        options: &DeckImportOptions,
    ) -> Result<DeckImportPlan, Error> {
        let base = self.deck_import_base()?;
        Ok(deck_import_prepare(&self.paths, base, package, options)?.plan)
    }

    /// Imports the deck package at `package`: `deck_import_prepare`, then, unless that changes nothing, `deck_import_store` and `deck_import_commit`.
    pub fn deck_import(
        &mut self,
        package: &Path,
        options: &DeckImportOptions,
    ) -> Result<DeckImportDone, Error> {
        self.writable()?;
        let base = self.deck_import_base()?;
        let prepared = deck_import_prepare(&self.paths, base, package, options)?;
        if prepared.plan.changes_nothing() {
            return Ok(DeckImportDone::Nothing(prepared.plan));
        }
        let stored = deck_import_store(&self.paths, prepared)?;
        Ok(DeckImportDone::Imported(Box::new(
            self.deck_import_commit(stored)?,
        )))
    }

    /// Records a stored deck import: refused if the import in force or the decks handed over changed since it was planned, or if this store's clock would put it before the import it was merged into; then applied as any import, with a handover of each deck it created.
    pub fn deck_import_commit(&mut self, stored: DeckImportStored) -> Result<DeckImported, Error> {
        self.writable()?;
        let DeckImportStored {
            base,
            prepared,
            part,
            created,
            plan,
        } = stored;
        let (imported, handovers) = self.import_record(
            prepared,
            ImportKind::Deck(Box::new(DeckImportRecord {
                base,
                part,
                created,
            })),
        )?;
        Ok(DeckImported {
            imported,
            handovers,
            plan,
        })
    }

    /// Opens (creating if needed) the store in `dir` and imports, or with `preview` only plans, the deck package at `package`. A store created for this is removed again when nothing is recorded in it (a preview, an import that changes nothing, a refusal), so it gives no store back then.
    #[allow(clippy::too_many_arguments)]
    pub fn open_and_deck_import(
        dir: &Path,
        package: &Path,
        options: &DeckImportOptions,
        preview: bool,
        clock: Box<dyn Clock>,
        random: Box<dyn Random>,
        client: EventClient,
    ) -> Result<(Option<Store>, DeckImportDone), Error> {
        let mut store = Store::open(dir, StoreOpenMode::CreateIfMissing, clock, random, client)?;
        let done = if preview {
            store
                .deck_import_preview(package, options)
                .map(DeckImportDone::Previewed)
        } else {
            store.deck_import(package, options)
        };
        let recorded = matches!(done, Ok(DeckImportDone::Imported(_)));
        if !store.opened.created || recorded {
            return done.map(|done| (Some(store), done));
        }
        match (done, store.discard_new()) {
            (done, Ok(())) => done.map(|done| (None, done)),
            (Err(error), Err(discard)) => Err(Error::Internal(format!(
                "{error}; removing the store created for this import then failed: {discard}"
            ))),
            (Ok(_), Err(discard)) => Err(discard),
        }
    }
}

/// Which kind of import is recorded.
enum ImportKind {
    Collection(AnkiImportReplace),
    Deck(Box<DeckImportRecord>),
}

/// What recording a deck import needs beyond any import's.
struct DeckImportRecord {
    base: DeckImportBase,
    part: EventDeckImport,
    /// Decks it created, each handed over.
    created: Vec<i64>,
}

/// What a deck import did.
#[derive(Debug)]
pub enum DeckImportDone {
    /// Recorded, with its plan and the handover of each deck it created.
    Imported(Box<DeckImported>),
    /// It changes nothing; nothing was written.
    Nothing(DeckImportPlan),
    /// Planned only, as asked; nothing was written.
    Previewed(DeckImportPlan),
}

#[derive(Debug)]
pub struct DeckImported {
    pub imported: AnkiImported,
    pub handovers: Vec<EventRecord>,
    pub plan: DeckImportPlan,
}

/// What an import event records, gathered while it is applied.
struct ImportCounts<'a> {
    source_path: &'a str,
    source_path_canonical: &'a str,
    snapshot_sha256: &'a str,
    content: &'a AnkiContent,
    classification: RevlogClassification,
    rendered: &'a AnkiCardsRendered,
    media: &'a MediaImported,
    media_dir: &'a str,
    conflicts: &'a [Conflict],
    cards_left: u64,
    decks_missing: u64,
}

/// The import event for what an import applied, every field filled, with no client.
fn event_import_of(counts: &ImportCounts) -> EventImport {
    let conflicts_count = |kind: ConflictKind| {
        counts
            .conflicts
            .iter()
            .filter(|conflict| conflict.kind == kind)
            .count() as u64
    };
    let (content, media, rendered) = (counts.content, counts.media, counts.rendered);
    EventImport {
        source_path: counts.source_path.to_string(),
        source_path_canonical: counts.source_path_canonical.to_string(),
        snapshot_sha256: counts.snapshot_sha256.to_string(),
        anki_schema_version: content.schema_version,
        rows_revlog: content.revlog.len() as u64,
        rows_cards: content.cards.len() as u64,
        rows_notes: content.notes.len() as u64,
        rows_decks: content.decks.len() as u64,
        rows_notetypes: content.notetypes.len() as u64,
        rows_graves: content.graves,
        revlog_new: counts.classification.new,
        revlog_changed: counts.classification.changed,
        revlog_vanished: counts.classification.vanished,
        revlog_reappeared: counts.classification.reappeared,
        media_dir: Some(counts.media_dir.to_string()),
        media_dir_present: Some(media.dir_present),
        media_manifest_sha256: Some(media.manifest_sha256.clone()),
        media_files: Some(media.manifest.media.len() as u64),
        media_skipped: Some(media.manifest.skipped.len() as u64),
        media_referenced: Some(rendered.media.len() as u64),
        media_stored_new: Some(media.stored_new),
        media_missing: Some(media.manifest.missing.len() as u64),
        cards_unsupported: Some(rendered.unsupported.len() as u64),
        conflicts_kept: Some(conflicts_count(ConflictKind::Kept)),
        conflicts_dropped: Some(conflicts_count(ConflictKind::Dropped)),
        handover_cards_left: Some(counts.cards_left),
        handover_decks_missing: Some(counts.decks_missing),
        deck_import: None,
        client: None,
        extra: EventExtra::default(),
    }
}

/// An import's slow part done: the collection copied, checked, read and stored as a snapshot, every card rendered, and the media folder's files stored with their manifest. Nothing in the log or index has changed yet; `Store::anki_import_commit` records it. Dropping it records nothing; what it stored is content-addressed, so an unrecorded snapshot or blob is merely unused.
pub struct AnkiImportPrepared {
    pub(crate) source_path: String,
    pub(crate) source_path_canonical: String,
    pub(crate) snapshot_sha256: String,
    pub(crate) content: AnkiContent,
    pub(crate) snapshot: SnapshotStored,
    pub(crate) rendered: AnkiCardsRendered,
    pub(crate) media: MediaImported,
    pub(crate) media_dir: String,
}

/// Prepares an import of the collection at `source` into the store at `paths`, without touching its log or index, so it can run on another thread while the store is in use. The source and its media folder are only read.
pub fn anki_import_prepare(paths: &StorePaths, source: &Path) -> Result<AnkiImportPrepared, Error> {
    let copy = snapshot_copy(source, paths)?;
    // Read before storing, so a collection we cannot read leaves no snapshot behind.
    let content = AnkiCollection::open(copy.path())?.content()?;
    let snapshot = snapshot_store(paths, &copy)?;
    let rendered = anki_cards_render(&content);
    let media_dir = media_dir_of(Path::new(&copy.source_path_canonical));
    let media = media_import(paths, &media_dir, &rendered.media)?;
    let media_dir_text = media_dir
        .to_str()
        .ok_or_else(|| ErrorUser::PathNotUtf8 {
            path: media_dir.clone(),
        })?
        .to_string();
    Ok(AnkiImportPrepared {
        source_path: copy.source_path.clone(),
        source_path_canonical: copy.source_path_canonical.clone(),
        snapshot_sha256: copy.sha256.clone(),
        content,
        snapshot,
        rendered,
        media,
        media_dir: media_dir_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ClockStill;

    impl Clock for ClockStill {
        fn now(&mut self) -> Moment {
            Moment {
                time_ms: 1_800_000_000_000,
                utc_offset_minutes: 0,
            }
        }
    }

    struct RandomCount(u8);

    impl Random for RandomCount {
        fn bytes_16(&mut self) -> [u8; 16] {
            self.0 += 1;
            [self.0; 16]
        }
    }

    /// Discarding a store this process created removes what it can identify as its own and nothing else: a file someone put there meanwhile keeps itself and the directories it is in.
    #[test]
    fn discarding_a_new_store_removes_only_its_own_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("data");
        let store = Store::open(
            &dir,
            StoreOpenMode::CreateIfMissing,
            Box::new(ClockStill),
            Box::new(RandomCount(0)),
            EventClient::core(),
        )
        .unwrap();
        let paths = store.paths.clone();
        let hash = "ab".repeat(32);
        let ours = [
            paths.snapshots.join(format!("{hash}.anki2.zst")),
            paths.media.join(&hash),
            paths.media_manifests.join(format!("{hash}.json")),
            paths.tmp.join("shuhari-tmp-left.db"),
            // Left by a build from before the rename from Ezber.
            paths.tmp.join("ezber-tmp-left.db"),
            paths.backups.join("ezber-20260101T000000.000Z-seq0.db"),
        ];
        let foreign = [
            paths.snapshots.join("notes.txt"),
            paths.media.join("thesis/chapter1.tex"),
            paths.tmp.join("thesis/chapter1.tex"),
        ];
        for file in ours.iter().chain(&foreign) {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"x").unwrap();
        }
        store.discard_new().unwrap();
        for file in &ours {
            assert!(!file.exists(), "{} is ours and goes", file.display());
        }
        for file in &foreign {
            assert!(file.exists(), "{} is not ours and stays", file.display());
        }
        assert!(!paths.log.exists() && !paths.lock.exists());
        assert!(
            !paths.media_manifests.exists(),
            "a directory left empty goes"
        );
        assert!(dir.exists(), "the directory still holds someone's files");
    }

    /// A log under its name from before the rename moves to its name now, and what SQLite keeps beside it moves with it, each by the name SQLite looks for; a log under both names is refused, and nothing is moved.
    #[test]
    fn a_log_under_its_old_name_moves_with_its_journal() {
        let root = tempfile::tempdir().unwrap();
        let paths = StorePaths::new(root.path());
        std::fs::write(&paths.log_legacy, b"log").unwrap();
        std::fs::write(root.path().join("ezber.db-journal"), b"journal").unwrap();
        log_legacy_rename(&paths).unwrap();
        assert_eq!(std::fs::read(&paths.log).unwrap(), b"log");
        assert_eq!(
            std::fs::read(root.path().join("shuhari.db-journal")).unwrap(),
            b"journal"
        );
        assert!(!paths.log_legacy.exists());
        assert!(!root.path().join("ezber.db-journal").exists());
        // Nothing under the old name: nothing to do.
        log_legacy_rename(&paths).unwrap();
        assert_eq!(std::fs::read(&paths.log).unwrap(), b"log");

        std::fs::write(&paths.log_legacy, b"other").unwrap();
        let Err(Error::User(ErrorUser::StoreInvalid { .. })) = log_legacy_rename(&paths) else {
            panic!("a log under both names is refused");
        };
        assert_eq!(std::fs::read(&paths.log).unwrap(), b"log");
        assert_eq!(std::fs::read(&paths.log_legacy).unwrap(), b"other");
    }

    /// A companion under the old name with no old log beside it, or one that would replace a companion of the new name, is refused, and nothing moves.
    #[test]
    fn a_companion_under_its_old_name_is_never_left_behind_or_put_over_another() {
        let refused = |paths: &StorePaths| {
            let Err(Error::User(ErrorUser::StoreInvalid { .. })) = log_legacy_rename(paths) else {
                panic!("refused");
            };
        };
        let root = tempfile::tempdir().unwrap();
        let paths = StorePaths::new(root.path());
        std::fs::write(&paths.log, b"log").unwrap();
        std::fs::write(root.path().join("ezber.db-journal"), b"orphan").unwrap();
        refused(&paths);
        assert_eq!(dir_listing(root.path()), ["ezber.db-journal", "shuhari.db"]);

        let root = tempfile::tempdir().unwrap();
        let paths = StorePaths::new(root.path());
        std::fs::write(&paths.log_legacy, b"log").unwrap();
        std::fs::write(root.path().join("ezber.db-wal"), b"old").unwrap();
        std::fs::write(root.path().join("shuhari.db-wal"), b"new").unwrap();
        refused(&paths);
        assert_eq!(
            dir_listing(root.path()),
            ["ezber.db", "ezber.db-wal", "shuhari.db-wal"]
        );
    }

    fn dir_listing(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}
