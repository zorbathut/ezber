use std::path::PathBuf;

/// Everything the core can fail with. `User` is a mistake or a condition the user can act on, reported as a plain message; the rest are bugs.
///
/// Failures of the environment that a user can cause and fix (disk full, permission denied, read-only filesystem, a database busy or locked by another program) are `User` errors: `io_error` and the conversion from SQLite errors classify them.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    User(#[from] ErrorUser),
    #[error("SQLite: {0}")]
    Sqlite(rusqlite::Error),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Writing to the caller's output stream failed, as when a pipe closes.
    #[error("writing output: {0}")]
    Output(std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// A review-session command arrived in a state it does not apply to: a front end out of step with the session.
    #[error("{action} is not possible while {state}")]
    SessionTransition {
        action: &'static str,
        state: &'static str,
    },
    #[error("{0}")]
    Internal(String),
}

#[derive(Debug, thiserror::Error)]
pub enum ErrorUser {
    #[error("no Shuhari store at {dir}; run an import to create one")]
    StoreMissing { dir: PathBuf },
    #[error("{dir} is not empty and holds no Shuhari store; give a new or empty directory")]
    StoreDirNotEmpty { dir: PathBuf },
    #[error("another Shuhari process has the data directory {dir} open")]
    StoreLocked { dir: PathBuf },
    #[error(
        "the store at {dir} has format version {found}, newer than this program supports ({supported}); use a newer version of Shuhari"
    )]
    StoreFormatNewer {
        dir: PathBuf,
        found: i64,
        supported: i64,
    },
    #[error("{path} is not a usable Shuhari store: {detail}")]
    StoreInvalid { path: PathBuf, detail: String },
    #[error("event {seq} (kind {kind:?}) in the log cannot be read by this version: {detail}")]
    EventInvalid {
        seq: i64,
        kind: String,
        detail: String,
    },
    #[error("snapshot {path} is unusable: {detail}")]
    SnapshotCorrupt { path: PathBuf, detail: String },
    #[error("no Anki collection at {path}")]
    AnkiMissing { path: PathBuf },
    #[error("{path} is not an Anki collection: {detail}")]
    AnkiNotCollection { path: PathBuf, detail: String },
    #[error(
        "Anki appears to be open, or did not shut down cleanly ({detail}); close Anki and retry"
    )]
    AnkiOpen { path: PathBuf, detail: String },
    #[error("{path} has Anki schema version {found}; only version {supported} is supported")]
    AnkiSchemaUnsupported {
        path: PathBuf,
        found: i64,
        supported: i64,
    },
    #[error(
        "{path} fails SQLite's integrity check: {report}; Anki's Tools > Check Database may repair it"
    )]
    AnkiIntegrity { path: PathBuf, report: String },
    #[error(
        "{path}: table {table}, row {key}: column {column} {problem}; Anki's Tools > Check Database may repair this"
    )]
    // The table and column are the reader's own names, never text from the file; held as `&'static str`, they keep `Error` under clippy's `result_large_err` limit on Windows, where a `PathBuf` is larger than on Unix.
    AnkiCell {
        path: PathBuf,
        table: &'static str,
        key: String,
        column: &'static str,
        /// What is wrong with the value, e.g. "holds a real number where Anki writes an integer".
        problem: String,
    },
    #[error("{path}: {detail}")]
    AnkiFormat { path: PathBuf, detail: String },
    #[error("path {path:?} is not valid UTF-8")]
    PathNotUtf8 { path: PathBuf },
    #[error("{path}: {source}")]
    Filesystem {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("database: {detail}")]
    Storage { detail: String },
    #[error("{path} exists but is not a directory, so it cannot be Anki's media folder")]
    MediaDirNotDirectory { path: PathBuf },
    #[error("{path} changed while it was being imported; close Anki and retry")]
    MediaChanged { path: PathBuf },
    #[error("media manifest {path} is unusable: {detail}")]
    MediaManifestUnusable { path: PathBuf, detail: String },
    #[error("nothing has been imported yet; import an Anki collection first")]
    ImportNone,
    #[error("there is no deck {deck_id} in the latest import")]
    DeckUnknown { deck_id: i64 },
    #[error("deck {deck_id} ({name}) is a filtered deck; hand over the decks its cards come from")]
    DeckFiltered { deck_id: i64, name: String },
    #[error(
        "no memory model has been set up; fit one to the reviews, load frozen parameters, or adopt the library's defaults"
    )]
    ModelNone,
    #[error("there is nothing to fit the model to: no learning run has a review after its first")]
    FitNothing,
    #[error(
        "there are too few reviews to fit the model to (the library would fall back to its default parameters); nothing was recorded. To use the defaults on purpose, adopt them with model-default"
    )]
    FitFallback,
    #[error("cannot fit with those seeds: {detail}")]
    FitSeeds { detail: String },
    #[error("{path} is not a usable frozen model file: {detail}")]
    FrozenInvalid { path: PathBuf, detail: String },
    #[error("invalid settings: {detail}")]
    SettingsInvalid { detail: String },
    #[error("no efficiency table can be built: {reason}")]
    EfficiencyUnsupported {
        reason: crate::efficiency::EfficiencyUnsupported,
    },
    #[error("there is no card {card_id} in the latest import")]
    CardUnknown { card_id: String },
    #[error("there is no review event {event_id}")]
    ReviewUnknown { event_id: String },
    #[error("a correction changes the grade, the guess mark or both; give at least one")]
    CorrectionEmpty,
    #[error(
        "review {event_id} has no grade in force (a stuck press, or a review this version leaves out), so it has no guess mark to set or clear; give it a grade too"
    )]
    GuessStuck { event_id: String },
    #[error(
        "the mailbox gave event {event_id} with other content than the one this store holds, so nothing was merged; held {held}, received {received}"
    )]
    SyncEventConflict {
        event_id: String,
        held: String,
        received: String,
    },
    #[error("{kind} {name} is not one a store can take: {detail}")]
    FileInvalid {
        kind: crate::store_file::FileKind,
        name: String,
        detail: String,
    },
    #[error(
        "{kind} {path} is missing; this store needs it. Sync with a server that holds it, or copy it from another store's directory"
    )]
    StoreFileMissing {
        kind: crate::store_file::FileKind,
        path: PathBuf,
    },
    #[error(
        "the mailbox gave event {event_id}, which no store can hold ({detail}), so nothing was merged; the server holding it needs repair"
    )]
    SyncEventInvalid { event_id: String, detail: String },
    #[error(
        "import {event_id} needs {kind} {name}, which this store does not hold yet, so nothing was merged; fetch the file before merging the import"
    )]
    SyncFileMissing {
        event_id: String,
        kind: crate::store_file::FileKind,
        name: String,
    },
    #[error(
        "the mailbox {mailbox_id} numbered a batch of events in a way no working mailbox does, so nothing was merged: {detail}"
    )]
    SyncMailboxNumbers { mailbox_id: String, detail: String },
    #[error(
        "{path} is a deck package of an older format ({format}), which this version of Shuhari does not read yet; export the deck again from a current Anki"
    )]
    PackageFormatOlder { path: PathBuf, format: String },
    #[error(
        "{path} is a deck package of format {found}, newer than this version of Shuhari reads ({supported}); use a newer version of Shuhari"
    )]
    PackageFormatNewer {
        path: PathBuf,
        found: i32,
        supported: i32,
    },
    #[error("{path} is not a usable deck package: {detail}; nothing was imported")]
    PackageInvalid { path: PathBuf, detail: String },
    #[error("the deck package cannot be merged into the collection: {detail}; nothing was changed")]
    DeckImportClash { detail: String },
    #[error(
        "the store changed since this deck import was planned ({detail}); nothing was changed, run the deck import again"
    )]
    DeckImportStale { detail: String },
    #[error(
        "this device's clock reads {now_ms} (ms since the epoch), not after the import the deck package is merged into ({base_ms}): the deck import would never be in force; nothing was changed, set the clock right and run it again"
    )]
    DeckImportClockBehind { now_ms: i64, base_ms: i64 },
    #[error(
        "the import in force is a deck import: {cards_dropped} cards now in Shuhari are not in this Anki collection and would be dropped, and what deck imports changed in other cards would be undone; nothing was imported. Import it replacing everything to do so anyway"
    )]
    AnkiImportOverDeckImport {
        cards_dropped: u64,
        /// The deck import in force, which the count was worked out against.
        import_event_id: String,
    },
    #[error(
        "the collection changed since replacing everything was shown: another import is in force, or the Anki collection would drop other cards; nothing was imported, look again"
    )]
    AnkiImportReplaceChanged,
    #[error(
        "the deck import's {what} would be {size} bytes, more than the {max} a store sends and a server takes, so other devices could never fetch it; nothing was recorded"
    )]
    DeckImportTooLarge { what: String, size: u64, max: u64 },
    #[error(
        "the environment variable {name} is set, which this program read under its name before the rename from Ezber; it reads {replacement} now: set that instead, and unset {name}"
    )]
    EnvRetired { name: String, replacement: String },
}

impl ErrorUser {
    /// A stable identifier of the kind of mistake, for a front end to act on; the message is for people and may change.
    pub fn code(&self) -> &'static str {
        match self {
            ErrorUser::StoreMissing { .. } => "store-missing",
            ErrorUser::EnvRetired { .. } => "env-retired",
            ErrorUser::StoreDirNotEmpty { .. } => "store-dir-not-empty",
            ErrorUser::StoreLocked { .. } => "store-locked",
            ErrorUser::StoreFormatNewer { .. } => "store-format-newer",
            ErrorUser::StoreInvalid { .. } => "store-invalid",
            ErrorUser::EventInvalid { .. } => "event-invalid",
            ErrorUser::SnapshotCorrupt { .. } => "snapshot-corrupt",
            ErrorUser::AnkiMissing { .. } => "anki-missing",
            ErrorUser::AnkiNotCollection { .. } => "anki-not-collection",
            ErrorUser::AnkiOpen { .. } => "anki-open",
            ErrorUser::AnkiSchemaUnsupported { .. } => "anki-schema-unsupported",
            ErrorUser::AnkiIntegrity { .. } => "anki-integrity",
            ErrorUser::AnkiCell { .. } => "anki-cell",
            ErrorUser::AnkiFormat { .. } => "anki-format",
            ErrorUser::PathNotUtf8 { .. } => "path-not-utf8",
            ErrorUser::Filesystem { .. } => "filesystem",
            ErrorUser::Storage { .. } => "storage",
            ErrorUser::MediaDirNotDirectory { .. } => "media-dir-not-directory",
            ErrorUser::MediaChanged { .. } => "media-changed",
            ErrorUser::MediaManifestUnusable { .. } => "media-manifest-unusable",
            ErrorUser::ImportNone => "import-none",
            ErrorUser::DeckUnknown { .. } => "deck-unknown",
            ErrorUser::DeckFiltered { .. } => "deck-filtered",
            ErrorUser::ModelNone => "model-none",
            ErrorUser::FitNothing => "fit-nothing",
            ErrorUser::FitFallback => "fit-fallback",
            ErrorUser::FitSeeds { .. } => "fit-seeds",
            ErrorUser::FrozenInvalid { .. } => "frozen-invalid",
            ErrorUser::SettingsInvalid { .. } => "settings-invalid",
            ErrorUser::EfficiencyUnsupported { .. } => "efficiency-unsupported",
            ErrorUser::CardUnknown { .. } => "card-unknown",
            ErrorUser::ReviewUnknown { .. } => "review-unknown",
            ErrorUser::CorrectionEmpty => "correction-empty",
            ErrorUser::GuessStuck { .. } => "guess-stuck",
            ErrorUser::SyncEventConflict { .. } => "sync-event-conflict",
            ErrorUser::SyncMailboxNumbers { .. } => "sync-mailbox-numbers",
            ErrorUser::FileInvalid { .. } => "file-invalid",
            ErrorUser::SyncFileMissing { .. } => "sync-file-missing",
            ErrorUser::SyncEventInvalid { .. } => "sync-event-invalid",
            ErrorUser::StoreFileMissing { .. } => "store-file-missing",
            ErrorUser::PackageFormatOlder { .. } => "package-format-older",
            ErrorUser::PackageFormatNewer { .. } => "package-format-newer",
            ErrorUser::PackageInvalid { .. } => "package-invalid",
            ErrorUser::DeckImportClash { .. } => "deck-import-clash",
            ErrorUser::DeckImportStale { .. } => "deck-import-stale",
            ErrorUser::DeckImportClockBehind { .. } => "deck-import-clock-behind",
            ErrorUser::AnkiImportOverDeckImport { .. } => "anki-import-over-deck-import",
            ErrorUser::AnkiImportReplaceChanged => "anki-import-replace-changed",
            ErrorUser::DeckImportTooLarge { .. } => "deck-import-too-large",
        }
    }
}

/// An error as a front end receives it: `kind` is `user` (a mistake or condition the user can act on), `transition` (a review step the session was not ready for: a front end out of step) or `internal` (a bug); `code` is stable, `message` is for people.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ErrorReport {
    pub kind: String,
    pub code: String,
    pub message: String,
}

impl Error {
    pub fn report(&self) -> ErrorReport {
        let (kind, code) = match self {
            Error::User(error) => ("user", error.code()),
            Error::SessionTransition { .. } => ("transition", "session-transition"),
            Error::Output(_) => ("user", "output"),
            Error::Sqlite(_) | Error::Io { .. } | Error::Json(_) | Error::Internal(_) => {
                ("internal", "internal")
            }
        };
        ErrorReport {
            kind: kind.to_string(),
            code: code.to_string(),
            message: self.to_string(),
        }
    }
}

/// Whether an I/O failure is one the user's environment caused and the user can fix.
fn io_kind_is_environment(kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind;
    matches!(
        kind,
        ErrorKind::PermissionDenied
            | ErrorKind::ReadOnlyFilesystem
            | ErrorKind::StorageFull
            | ErrorKind::QuotaExceeded
            | ErrorKind::FileTooLarge
            | ErrorKind::ResourceBusy
            | ErrorKind::WouldBlock
    )
}

pub(crate) fn io_error(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.into();
    move |source| {
        if io_kind_is_environment(source.kind()) {
            ErrorUser::Filesystem { path, source }.into()
        } else {
            Error::Io { path, source }
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Error {
        use rusqlite::ErrorCode;
        match error.sqlite_error_code() {
            Some(
                ErrorCode::DiskFull
                | ErrorCode::ReadOnly
                | ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::CannotOpen
                | ErrorCode::PermissionDenied
                | ErrorCode::SystemIoFailure,
            ) => ErrorUser::Storage {
                detail: error.to_string(),
            }
            .into(),
            _ => Error::Sqlite(error),
        }
    }
}
