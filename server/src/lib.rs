//! The Shuhari sync server: for each user, a mailbox that numbers the records their devices send as they arrive and gives them back in that order, and the links from their files to blobs; for every user together, the blobs. Everything it keeps was sealed on a device (`shuhari_sync::crypt`): it sees no password and no plaintext, and validates nothing about what it keeps but its shape and, for a blob, that it hashes to its id. The protocol is `shuhari_sync::protocol`.
//!
//! The data directory:
//!
//! - `server.db` — SQLite: `meta` (the format version) and `user` (each user's state and the hashes of their secrets; see `user`). Persisted format.
//! - `users/<name>/<generation>/mailbox.db` — the user's records, numbered in arrival order, and links (`MAILBOX_SCHEMA`). Persisted format. Made when the account is set up; `<generation>` is the user's row's, renewed when the user is reset.
//! - `blobs/<id>` — every user's blobs (see `blob`).
//! - `tmp/` — blobs being received, each renamed into place once checked; leftovers are removed when the server starts.
//! - `lock` — held by the server serving the directory, so that a second one refuses to start.
//!
//! The directory is made its owner's alone (mode 700). A user reaches only their own mailbox: every path is built from the name and generation their credentials were checked for. Every SQLite connection deletes securely (`PRAGMA secure_delete`), so that what is deleted or replaced (a key wrapped under an old password, say) is overwritten in the database file; the rollback journal held a copy of the page until the commit unlinked it, and the disk below may keep old blocks, so this is a measure, not a guarantee.
//!
//! Every request carries a user's name and secret (HTTP Basic), checked against `server.db` as `user` describes, so a user added, reset or removed by another process takes effect at once. It speaks plain HTTP, for a proxy in front to put HTTPS around.
//!
//! Each user's mailbox id is drawn anew each time the server starts, and at an account's reset, and kept nowhere. A device keeps its place in the mailbox by the id, so after every start each device sends every event it holds and takes in every record the server holds, passing over what it has: one whole exchange per start. That is what makes a restore safe: a server started on an older copy of its data has given numbers that devices have already seen to no record yet, and under a new id none of them counts. The data must never be replaced under a running server. The server logs neither credentials nor anything a device sent.

mod blob;
mod user;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Extension, Path as UrlPath, Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine;
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde::Deserialize;
use shuhari_sync::crypt::{
    CRYPT_ACCOUNT_SALT_LEN, CRYPT_KEY_CHECK_LEN, blob_id, blob_id_valid, bytes_equal_constant_time,
    salt_fake,
};
use shuhari_sync::protocol::{
    PROTOCOL_BLOB_SIZE_MAX, PROTOCOL_EVENTS_BODY_MAX, PROTOCOL_EVENTS_LIMIT_MAX,
    PROTOCOL_EVENTS_PAGE_BYTES, PROTOCOL_HELD_IDS_MAX, PROTOCOL_LINK_SIZE_MAX,
    PROTOCOL_MAILBOX_CHANGED, ProtocolAccount, ProtocolAccountSetup, ProtocolAppended,
    ProtocolError, ProtocolInfo, ProtocolLink, ProtocolPasswordChange, ProtocolRecord,
    ProtocolRecordNew, ProtocolSalt, protocol_event_id_valid, protocol_secret_hash,
    protocol_user_name_valid,
};

pub use blob::SERVER_BLOB_UNUSED_MAX_DAYS;
pub use user::{UserListed, UserState, user_add, user_list, user_remove, user_reset};

/// Where `serve` listens unless told otherwise: this machine only, for a proxy in front to reach.
pub const SERVER_LISTEN_DEFAULT: &str = "127.0.0.1:8470";

/// The format of `server.db` this program writes and reads. Format 1 kept password hashes and plaintext events, from before encryption on the device; nothing in it can be carried over.
const SERVER_FORMAT_VERSION: i64 = 2;

/// Part of `server.db`'s persisted format, with `user::USER_SCHEMA`.
const SERVER_SCHEMA: &str =
    "CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value ANY NOT NULL) STRICT;";

/// Part of a mailbox's persisted format. `record.number` is the mailbox's number for the record, given as the highest so far plus one within the transaction that appends it; records are never deleted, so a number is never given twice and the numbers run without a gap. `event_id` is the event's id in clear, by which a record sent again is passed over. `link` holds the user's links by their opaque ids.
const MAILBOX_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS record (
    number INTEGER PRIMARY KEY,
    event_id TEXT NOT NULL UNIQUE,
    record BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS link (
    id TEXT PRIMARY KEY NOT NULL,
    record BLOB NOT NULL
) STRICT;
";

/// How long a request waits for a database while another process (a user added, say) writes to it.
const SERVER_BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// Every file the server writes to `tmp/` is named with this, so that clearing it at start removes only its own.
const SERVER_TMP_PREFIX: &str = "shuhari-server-tmp-";

/// `SERVER_TMP_PREFIX` before the project was renamed from Ezber: such files, left by a server of then, are the server's own too.
const SERVER_TMP_PREFIX_LEGACY: &str = "ezber-server-tmp-";

/// The largest body of `PUT /v1/account` and `POST /v1/password`: a few hashes and a wrapped key of under a hundred bytes, with room to spare.
const SERVER_ACCOUNT_BODY_MAX: usize = 4096;

/// The largest body of `POST /v1/blobs/held`: `PROTOCOL_HELD_IDS_MAX` ids of 64 characters as JSON, with room for spacing.
const SERVER_HELD_BODY_MAX: usize = PROTOCOL_HELD_IDS_MAX * 128;

/// How a command fails. `User` is a mistake or condition the operator can act on; the rest are bugs or failures of the machine.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("{0}")]
    User(String),
    #[error("SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> ServerError {
    let path = path.to_path_buf();
    move |source| ServerError::Io { path, source }
}

/// Where each part of a server's data directory lives.
#[derive(Clone, Debug)]
pub struct ServerPaths {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub users: PathBuf,
    pub blobs: PathBuf,
    pub tmp: PathBuf,
}

impl ServerPaths {
    pub fn new(dir: &Path) -> ServerPaths {
        ServerPaths {
            dir: dir.to_path_buf(),
            db: dir.join("server.db"),
            users: dir.join("users"),
            blobs: dir.join("blobs"),
            tmp: dir.join("tmp"),
        }
    }

    /// Where every generation of the user `name`'s data lives; the name must be valid (`protocol_user_name_valid`).
    pub fn user_dir(&self, name: &str) -> PathBuf {
        self.users.join(name)
    }

    /// Where the user `name`'s data of `generation` lives (a row's, so valid).
    pub fn generation_dir(&self, name: &str, generation: &str) -> PathBuf {
        self.user_dir(name).join(generation)
    }

    pub fn mailbox_db(&self, name: &str, generation: &str) -> PathBuf {
        self.generation_dir(name, generation).join("mailbox.db")
    }

    /// The blob `id`, which must be valid (`blob_id_valid`).
    pub fn blob(&self, id: &str) -> PathBuf {
        self.blobs.join(id)
    }
}

pub(crate) fn random_bytes() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the operating system's random source failed");
    bytes
}

pub(crate) fn time_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is set after 1970")
        .as_millis() as i64
}

/// Creates the data directory if it is missing, and makes it its owner's alone (mode 700), tightening one that is not: everything in it is private, and a directory closed to others keeps every file in it so whatever mode the file was made with.
fn dir_private(dir: &Path) -> Result<(), ServerError> {
    std::fs::create_dir_all(dir).map_err(io_error(dir))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(io_error(dir))?;
    }
    Ok(())
}

/// Deletes a directory and everything in it; one missing (a user never set up, say) is already as asked.
pub(crate) fn dir_remove(dir: &Path) -> Result<(), ServerError> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(dir)(error)),
    }
}

/// Makes every file and directory this process creates its owner's alone (umask 077), so that the data stays private in a copy made with tar or rsync too, not only behind the data directory's own mode. A setting of the process, which serves or administers one data directory.
pub fn files_private() {
    #[cfg(unix)]
    // SAFETY: umask only sets the process's file creation mask; it cannot fail.
    unsafe {
        libc::umask(0o077);
    }
}

/// Takes the data directory's lock for as long as the returned file is kept: two servers on one directory would number records apart and clear each other's files in `tmp/`.
fn dir_lock(paths: &ServerPaths) -> Result<std::fs::File, ServerError> {
    let path = paths.dir.join("lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(io_error(&path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(ServerError::User(format!(
            "another shuhari-server is serving {}",
            paths.dir.display()
        ))),
        Err(std::fs::TryLockError::Error(error)) => Err(io_error(&path)(error)),
    }
}

/// Opens a database as every connection of the server's is opened: waiting on another writer, and deleting securely, which is a setting of the connection.
fn db_open(path: &Path, flags: OpenFlags) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(SERVER_BUSY_TIMEOUT)?;
    let secure: i64 = connection.query_row("PRAGMA secure_delete = ON", [], |row| row.get(0))?;
    assert_eq!(secure, 1, "SQLite took secure_delete");
    Ok(connection)
}

/// Whether `dir` exists and holds anything.
fn dir_holds_anything(dir: &Path) -> Result<bool, ServerError> {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => Ok(entries.next().is_some()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error(dir)(error)),
    }
}

/// Opens `server.db`, creating the directory and the database if they are missing. A missing `server.db` beside users' data is refused rather than made anew: a new one names no user, and a start would then delete every mailbox as no user's.
pub fn server_open(paths: &ServerPaths) -> Result<Connection, ServerError> {
    dir_private(&paths.dir)?;
    if !paths.db.try_exists().map_err(io_error(&paths.db))?
        && (dir_holds_anything(&paths.users)? || dir_holds_anything(&paths.blobs)?)
    {
        return Err(ServerError::User(format!(
            "{} is missing, but {} holds users' data: put back the server.db that goes with it (from the backup it came from), or move the data directory away to start with an empty one",
            paths.db.display(),
            paths.dir.display()
        )));
    }
    let mut connection = db_open(&paths.db, OpenFlags::default())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let has_meta: i64 = transaction.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |row| row.get(0),
    )?;
    if has_meta == 0 {
        transaction.execute_batch(SERVER_SCHEMA)?;
        transaction.execute_batch(user::USER_SCHEMA)?;
        transaction.execute(
            "INSERT INTO meta (key, value) VALUES ('format_version', ?1)",
            [SERVER_FORMAT_VERSION],
        )?;
    }
    let version: i64 = transaction.query_row(
        "SELECT value FROM meta WHERE key = 'format_version'",
        [],
        |row| row.get(0),
    )?;
    if version == SERVER_FORMAT_VERSION {
        // The secret the stand-in salts of names with no account set up are made from (`salt_get`); drawn once, kept with the users.
        transaction.execute(
            "INSERT INTO meta (key, value) VALUES ('salt_secret', ?1) ON CONFLICT (key) DO NOTHING",
            [hex::encode([random_bytes(), random_bytes()].concat())],
        )?;
    }
    transaction.commit()?;
    match version {
        SERVER_FORMAT_VERSION => Ok(connection),
        1 => Err(ServerError::User(format!(
            "{} holds data from before sync was encrypted on the device, which this version cannot use: move the data directory {} away, start again with an empty one, add the users again, and set each account up again from its devices (they keep every event and file, and send them again)",
            paths.db.display(),
            paths.dir.display()
        ))),
        _ => Err(ServerError::User(format!(
            "{} has format version {version}; this program reads {SERVER_FORMAT_VERSION}",
            paths.db.display()
        ))),
    }
}

/// Opens `server.db` for a request: it exists, since the server opened it at start.
fn server_db(paths: &ServerPaths) -> rusqlite::Result<Connection> {
    db_open(&paths.db, OpenFlags::SQLITE_OPEN_READ_WRITE)
}

/// Removes the files a server left in `tmp/` (named with `SERVER_TMP_PREFIX` or `SERVER_TMP_PREFIX_LEGACY`); anything else there is left alone.
fn tmp_sweep(paths: &ServerPaths) -> Result<(), ServerError> {
    std::fs::create_dir_all(&paths.tmp).map_err(io_error(&paths.tmp))?;
    for entry in std::fs::read_dir(&paths.tmp).map_err(io_error(&paths.tmp))? {
        let entry = entry.map_err(io_error(&paths.tmp))?;
        let ours = entry.file_name().to_str().is_some_and(|name| {
            name.starts_with(SERVER_TMP_PREFIX) || name.starts_with(SERVER_TMP_PREFIX_LEGACY)
        });
        if ours
            && entry
                .file_type()
                .map_err(io_error(&entry.path()))?
                .is_file()
        {
            std::fs::remove_file(entry.path()).map_err(io_error(&entry.path()))?;
        }
    }
    Ok(())
}

/// Removes a file or a directory with everything in it, a symbolic link as itself, saying so: it is data no user's row names.
fn entry_remove(entry: &std::fs::DirEntry) -> Result<(), ServerError> {
    let path = entry.path();
    eprintln!(
        "shuhari-server: removing {}, which no user's row names (left by a user's removal or reset that stopped short)",
        path.display()
    );
    if entry.file_type().map_err(io_error(&path))?.is_dir() {
        std::fs::remove_dir_all(&path).map_err(io_error(&path))
    } else {
        std::fs::remove_file(&path).map_err(io_error(&path))
    }
}

/// Removes from `users/` every user's directory no row names and every generation of a user's that is not the row's: what a removal or a reset left behind, if it stopped before deleting it.
fn users_sweep(
    paths: &ServerPaths,
    generations: &BTreeMap<String, String>,
) -> Result<(), ServerError> {
    std::fs::create_dir_all(&paths.users).map_err(io_error(&paths.users))?;
    for entry in std::fs::read_dir(&paths.users).map_err(io_error(&paths.users))? {
        let entry = entry.map_err(io_error(&paths.users))?;
        let generation = entry
            .file_name()
            .to_str()
            .and_then(|name| generations.get(name));
        let is_dir = entry.file_type().map_err(io_error(&entry.path()))?.is_dir();
        let Some(generation) = generation.filter(|_| is_dir) else {
            entry_remove(&entry)?;
            continue;
        };
        for inner in std::fs::read_dir(entry.path()).map_err(io_error(&entry.path()))? {
            let inner = inner.map_err(io_error(&entry.path()))?;
            if inner.file_name().to_str() != Some(generation.as_str()) {
                entry_remove(&inner)?;
            }
        }
    }
    Ok(())
}

/// A request that failed, as the client is told.
struct Failure {
    status: StatusCode,
    error: String,
    event_id: Option<String>,
    /// For a failure of the server itself, what is logged when it is answered (`Failure::internal`).
    internal: Option<String>,
}

impl Failure {
    fn new(status: StatusCode, error: impl Into<String>) -> Failure {
        Failure {
            status,
            error: error.into(),
            event_id: None,
            internal: None,
        }
    }

    /// Credentials refused, for whatever reason: every such refusal reads alike.
    fn unauthorized() -> Failure {
        Failure::new(StatusCode::UNAUTHORIZED, "unauthorized")
    }

    fn bad_request(error: impl Into<String>) -> Failure {
        Failure::new(StatusCode::BAD_REQUEST, error)
    }

    /// A failure of the server itself: logged when answered (unless found to be an expected race first, `mailbox_step`), without anything the request carried, and reported as such.
    fn internal(detail: impl std::fmt::Display) -> Failure {
        Failure {
            internal: Some(detail.to_string()),
            ..Failure::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
        }
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Failure {
        Failure::internal(format!("SQLite: {error}"))
    }
}

impl From<ServerError> for Failure {
    fn from(error: ServerError) -> Failure {
        Failure::internal(error)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        if let Some(detail) = &self.internal {
            eprintln!("shuhari-server: internal error: {detail}");
        }
        let body = Json(ProtocolError {
            error: self.error,
            event_id: self.event_id,
        });
        if self.status == StatusCode::UNAUTHORIZED {
            return (
                self.status,
                [(header::WWW_AUTHENTICATE, "Basic realm=\"shuhari\"")],
                body,
            )
                .into_response();
        }
        (self.status, body).into_response()
    }
}

/// Runs a step that touches the disk off the async threads.
async fn blocking<T: Send + 'static>(
    step: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    tokio::task::spawn_blocking(step)
        .await
        .map_err(Failure::internal)?
}

/// Creates a mailbox, as the account is set up.
fn mailbox_create(paths: &ServerPaths, name: &str, generation: &str) -> Result<(), Failure> {
    std::fs::create_dir_all(paths.generation_dir(name, generation)).map_err(Failure::internal)?;
    let connection = db_open(&paths.mailbox_db(name, generation), OpenFlags::default())?;
    // Kept by the database from then on: readers (a device taking pages in) and the writer (another device's first exchange, thousands of records) go on beside each other instead of waiting on each other's locks.
    let mode: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    assert_eq!(mode, "wal", "SQLite took the write-ahead log");
    connection.execute_batch(MAILBOX_SCHEMA)?;
    Ok(())
}

/// Opens the mailbox of the account a request was let through for. It is never created here, so that a request checked against a generation since reset or removed never writes into the account's next one.
fn mailbox_open(paths: &ServerPaths, account: &AccountReady) -> Result<Connection, Failure> {
    let path = paths.mailbox_db(&account.name, &account.generation);
    db_open(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|error| Failure::internal(format!("{}: {error}", path.display())))
}

/// Runs `step` on the mailbox of the account a request was let through for, off the async threads. When it fails, the account's row is read again: changed since the request's credentials were checked (reset, removed, or a new password), the mailbox went or is going from under the request, an expected race, and the request is refused as such credentials now are; unchanged, it is the server's failure.
async fn mailbox_step<T: Send + 'static>(
    state: &Shared,
    account: &AccountReady,
    step: impl FnOnce(&mut Connection) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let (paths, opened) = (state.paths.clone(), account.clone());
    let result = blocking(move || step(&mut mailbox_open(&paths, &opened)?)).await;
    let Err(failure) = result else {
        return result;
    };
    if failure.internal.is_none() {
        return Err(failure);
    }
    let (paths, checked) = (state.paths.clone(), account.clone());
    let current = blocking(move || {
        Ok(matches!(
            user::user_lookup(&server_db(&paths)?, &checked.name)?,
            Some(user::UserRow::Ready { generation, auth_hash, .. })
                if generation == checked.generation && auth_hash == checked.auth_hash
        ))
    })
    .await?;
    if current {
        return Err(failure);
    }
    // The expected race: nothing to report.
    Err(Failure::unauthorized())
}

/// The bytes received in uploads (records, blobs and links) today, by user, printed when the day is over, so that the operator sees who sends how much and nothing else about it.
struct UploadLog {
    day: i64,
    bytes: BTreeMap<String, u64>,
}

impl UploadLog {
    /// The lines to print for the day counted, once `today` is another; the count starts again for `today`.
    fn roll(&mut self, today: i64) -> Vec<String> {
        if today == self.day {
            return Vec::new();
        }
        let day = std::mem::replace(&mut self.day, today);
        std::mem::take(&mut self.bytes)
            .into_iter()
            .map(|(name, bytes)| {
                format!(
                    "shuhari-server: uploads on {}: {name} sent {bytes} bytes",
                    blob::day_date(day)
                )
            })
            .collect()
    }

    /// Counts `bytes` received from `name` on `today`; the lines to print for the day before, if this upload is the first of a new day.
    fn record(&mut self, today: i64, name: &str, bytes: u64) -> Vec<String> {
        let lines = self.roll(today);
        *self.bytes.entry(name.to_string()).or_default() += bytes;
        lines
    }
}

/// What every request sees: the data directory, each account's mailbox id for this start, and the uploads counted today.
struct ServerState {
    paths: ServerPaths,
    /// `server.db`'s `salt_secret` (`salt_get`).
    salt_secret: Vec<u8>,
    /// By name and generation.
    mailbox_ids: Mutex<HashMap<(String, String), String>>,
    body_timeout: Duration,
    links_max: usize,
    uploads: Mutex<UploadLog>,
}

impl ServerState {
    /// The account's mailbox id for this start of the server and this generation of the account, drawn at its first use.
    fn mailbox_id(&self, account: &AccountReady) -> String {
        self.mailbox_ids
            .lock()
            .expect("never poisoned")
            .entry((account.name.clone(), account.generation.clone()))
            .or_insert_with(|| hex::encode(random_bytes()))
            .clone()
    }

    /// Reads the body of an upload (records, a blob or a link) and counts its bytes as received from the account's user.
    async fn upload_read(
        &self,
        account: &AccountReady,
        body: Body,
        limit: usize,
    ) -> Result<axum::body::Bytes, Failure> {
        let bytes = body_read(self, body, limit).await?;
        let today = blob::day_of(SystemTime::now());
        let lines = self.uploads.lock().expect("never poisoned").record(
            today,
            &account.name,
            bytes.len() as u64,
        );
        for line in lines {
            eprintln!("{line}");
        }
        Ok(bytes)
    }

    /// Prints the day's uploads once it is over, though nothing is uploaded the next day.
    fn uploads_roll(&self) {
        let today = blob::day_of(SystemTime::now());
        for line in self.uploads.lock().expect("never poisoned").roll(today) {
            eprintln!("{line}");
        }
    }
}

type Shared = Arc<ServerState>;

/// The account a request was let through for with its setup code: waiting for its first device.
#[derive(Clone, Debug)]
struct AccountNew {
    name: String,
    generation: String,
}

/// The account a request was let through for with its `auth`, as its row stood then.
#[derive(Clone, Debug)]
struct AccountReady {
    name: String,
    generation: String,
    /// The hash the request's secret was checked against.
    auth_hash: String,
    wrapped_mk: Vec<u8>,
    key_check: Vec<u8>,
}

/// Lets a request through only with a user's name and the secret their account's state takes: the setup code for `PUT /v1/account` while the account waits for its first device, and `auth` for every other route once it is set up. Every refusal reads alike, whether the name is unknown, the secret wrong or the route not one the account's state takes.
/// The most of a refused request's body read before it is answered: a client sends its whole body before it reads the answer, and one answered and cut off while it sends may lose the answer (a reset), so a small body is taken in first; a larger one, from someone not signed in, is not read further.
const AUTH_REFUSED_BODY_READ_MAX: usize = 64 << 10;

/// How long a refused request's body is waited for: a small one comes at once.
const AUTH_REFUSED_BODY_TIMEOUT: Duration = Duration::from_secs(10);

/// The answer to a request whose credentials are not taken, once its body is read as far as `AUTH_REFUSED_BODY_READ_MAX` allows.
async fn auth_refused(request: Request) -> Response {
    // Too large, cut off or slow: refused all the same, and the connection may then end under the client, which is all a client sending that much unauthenticated gets.
    #[allow(clippy::single_match)]
    match tokio::time::timeout(
        AUTH_REFUSED_BODY_TIMEOUT,
        axum::body::to_bytes(request.into_body(), AUTH_REFUSED_BODY_READ_MAX),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(_)) | Err(_) => {}
    }
    Failure::unauthorized().into_response()
}

async fn auth(State(state): State<Shared>, mut request: Request, next: Next) -> Response {
    // The one request made before a device can sign in.
    if request.method() == Method::GET && request.uri().path() == "/v1/salt" {
        return next.run(request).await;
    }
    let credentials = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(user::basic_parse);
    // The name is checked before it is looked up or put in any path.
    let Some((name, secret)) = credentials.filter(|(name, _)| protocol_user_name_valid(name))
    else {
        return auth_refused(request).await;
    };
    let row = {
        let (paths, name) = (state.paths.clone(), name.clone());
        blocking(move || Ok(user::user_lookup(&server_db(&paths)?, &name)?)).await
    };
    let row = match row {
        Ok(row) => row,
        Err(failure) => return failure.into_response(),
    };
    let secret_hash = protocol_secret_hash(&secret);
    let matches = |held: &str| bytes_equal_constant_time(held.as_bytes(), secret_hash.as_bytes());
    let setting_up = request.method() == Method::PUT && request.uri().path() == "/v1/account";
    match row {
        Some(user::UserRow::New {
            generation,
            setup_hash,
        }) if setting_up && matches(&setup_hash) => {
            request
                .extensions_mut()
                .insert(AccountNew { name, generation });
        }
        Some(user::UserRow::Ready {
            generation,
            auth_hash,
            wrapped_mk,
            key_check,
        }) if !setting_up && matches(&auth_hash) => {
            request.extensions_mut().insert(AccountReady {
                name,
                generation,
                auth_hash,
                wrapped_mk,
                key_check,
            });
        }
        _ => return auth_refused(request).await,
    }
    next.run(request).await
}

/// Reads a request's body, refusing one larger than `limit` or slower than the body timeout.
async fn body_read(
    state: &ServerState,
    body: Body,
    limit: usize,
) -> Result<axum::body::Bytes, Failure> {
    match tokio::time::timeout(state.body_timeout, axum::body::to_bytes(body, limit)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(_)) => Err(Failure::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("the body is larger than {limit} bytes, or was cut off"),
        )),
        Err(_) => Err(Failure::new(
            StatusCode::REQUEST_TIMEOUT,
            "the body did not arrive in time",
        )),
    }
}

/// A request's body as JSON of type `T`.
async fn body_json<T: serde::de::DeserializeOwned>(
    state: &ServerState,
    body: Body,
    limit: usize,
) -> Result<T, Failure> {
    json_parse(&body_read(state, body, limit).await?)
}

fn json_parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(bytes)
        .map_err(|error| Failure::bad_request(format!("not the body this route takes: {error}")))
}

/// Whether `text` is `len` bytes in lowercase hexadecimal, as a hash or key check is written.
fn hex_valid(text: &str, len: usize) -> bool {
    text.len() == 2 * len
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

fn base64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A `wrapped_mk` as a device sends it: base64 of something.
fn wrapped_mk_parse(text: &str) -> Result<Vec<u8>, Failure> {
    base64_decode(text)
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| Failure::bad_request("wrapped_mk is not base64 of a wrapped key"))
}

fn auth_hash_check(text: &str) -> Result<(), Failure> {
    if hex_valid(text, 32) {
        return Ok(());
    }
    Err(Failure::bad_request(
        "auth_hash is 64 lowercase hexadecimal digits",
    ))
}

fn account_salt_parse(text: &str) -> Result<Vec<u8>, Failure> {
    if !hex_valid(text, CRYPT_ACCOUNT_SALT_LEN) {
        return Err(Failure::bad_request(format!(
            "account_salt is {} lowercase hexadecimal digits",
            2 * CRYPT_ACCOUNT_SALT_LEN
        )));
    }
    Ok(hex::decode(text).expect("checked as hexadecimal"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaltQuery {
    user: String,
}

/// The account salt of a user, to anyone, as a device needs it before it can sign in: the account's once it is set up; for a name with no account set up (unknown, or waiting for its first device), a stand-in made from the server's secret and the name (`crypt::salt_fake`), the same at every asking and shaped alike, so that the answer tells nothing of which names exist or are set up. Nothing is gained from a salt but the right to stretch guesses with it, which the account's wrapped key already offers whoever holds the server's data.
async fn salt_get(
    State(state): State<Shared>,
    query: Result<Query<SaltQuery>, QueryRejection>,
) -> Result<Json<ProtocolSalt>, Failure> {
    let Query(query) = query.map_err(|rejection| Failure::bad_request(rejection.body_text()))?;
    if !protocol_user_name_valid(&query.user) {
        return Err(Failure::bad_request("not a user name"));
    }
    let held = {
        let (paths, name) = (state.paths.clone(), query.user.clone());
        blocking(move || Ok(user::account_salt_lookup(&server_db(&paths)?, &name)?)).await?
    };
    let salt = held.unwrap_or_else(|| salt_fake(&state.salt_secret, &query.user).to_vec());
    Ok(Json(ProtocolSalt {
        account_salt: hex::encode(salt),
    }))
}

/// Sets the account up, once: the first device's request wins; any other finds it set up (409).
async fn account_put(
    State(state): State<Shared>,
    Extension(account): Extension<AccountNew>,
    body: Body,
) -> Result<StatusCode, Failure> {
    let setup: ProtocolAccountSetup = body_json(&state, body, SERVER_ACCOUNT_BODY_MAX).await?;
    auth_hash_check(&setup.auth_hash)?;
    let wrapped_mk = wrapped_mk_parse(&setup.wrapped_mk)?;
    if !hex_valid(&setup.key_check, CRYPT_KEY_CHECK_LEN) {
        return Err(Failure::bad_request(format!(
            "key_check is {} lowercase hexadecimal digits",
            2 * CRYPT_KEY_CHECK_LEN
        )));
    }
    let key_check = hex::decode(&setup.key_check).expect("checked as hexadecimal");
    let account_salt = account_salt_parse(&setup.account_salt)?;
    blocking(move || {
        let mut connection = server_db(&state.paths)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !user::account_ready_set(
            &transaction,
            &account.name,
            &account.generation,
            &setup.auth_hash,
            &wrapped_mk,
            &key_check,
            &account_salt,
        )? {
            return Err(Failure::new(
                StatusCode::CONFLICT,
                "the account is set up already",
            ));
        }
        // Made before the row commits, so that an account set up always has its mailbox; made again harmlessly if the commit fails and the device tries again.
        mailbox_create(&state.paths, &account.name, &account.generation)?;
        transaction.commit()?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn account_get(Extension(account): Extension<AccountReady>) -> Json<ProtocolAccount> {
    Json(ProtocolAccount {
        wrapped_mk: base64_encode(&account.wrapped_mk),
        key_check: hex::encode(&account.key_check),
    })
}

/// Gives the account a new `auth` and its key wrapped anew, unless the account changed since this request's credentials were checked (409): two devices changing the password at once must not both win.
async fn password_post(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
    body: Body,
) -> Result<StatusCode, Failure> {
    let change: ProtocolPasswordChange = body_json(&state, body, SERVER_ACCOUNT_BODY_MAX).await?;
    auth_hash_check(&change.auth_hash)?;
    let wrapped_mk = wrapped_mk_parse(&change.wrapped_mk)?;
    let account_salt = account_salt_parse(&change.account_salt)?;
    // A device holding the key of an account since set up again (under the same password, so the same `auth`) would wrap its old key over the account's.
    if !bytes_equal_constant_time(
        change.key_check.as_bytes(),
        hex::encode(&account.key_check).as_bytes(),
    ) {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            "the key wrapped is not the account's: this device's key is from before the account was set up again",
        ));
    }
    blocking(move || {
        if !user::account_auth_set(
            &server_db(&state.paths)?,
            &account.name,
            &account.generation,
            &account.auth_hash,
            &change.auth_hash,
            &wrapped_mk,
            &account_salt,
        )? {
            return Err(Failure::new(
                StatusCode::CONFLICT,
                "the account changed since this request's credentials were checked",
            ));
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn info(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
) -> Result<Json<ProtocolInfo>, Failure> {
    let mailbox_id = state.mailbox_id(&account);
    let key_check = hex::encode(&account.key_check);
    mailbox_step(&state, &account, move |connection| {
        let through: i64 =
            connection.query_row("SELECT coalesce(max(number), 0) FROM record", [], |row| {
                row.get(0)
            })?;
        Ok(Json(ProtocolInfo {
            mailbox_id,
            time_ms: time_now_ms(),
            through,
            key_check,
        }))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsQuery {
    #[serde(default)]
    after: i64,
    limit: Option<usize>,
}

async fn events_get(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
    query: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Json<Vec<ProtocolRecord>>, Failure> {
    let Query(query) = query.map_err(|rejection| Failure::bad_request(rejection.body_text()))?;
    let limit = query
        .limit
        .unwrap_or(PROTOCOL_EVENTS_LIMIT_MAX)
        .min(PROTOCOL_EVENTS_LIMIT_MAX);
    mailbox_step(&state, &account, move |connection| {
        let mut statement = connection.prepare(
            "SELECT number, event_id, record FROM record WHERE number > ?1 ORDER BY number LIMIT ?2",
        )?;
        let mut records = Vec::new();
        let mut bytes = 0;
        let rows = statement.query_map(params![query.after, limit as i64], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, Vec<u8>>(2)?))
        })?;
        for row in rows {
            let (number, event_id, record) = row?;
            // A page holds at least one record, however large.
            bytes += record.len();
            if !records.is_empty() && bytes > PROTOCOL_EVENTS_PAGE_BYTES {
                break;
            }
            records.push(ProtocolRecord {
                number,
                event_id,
                record: base64_encode(&record),
            });
        }
        Ok(Json(records))
    })
    .await
}

/// Appends the records whose event ids the mailbox does not hold, in the order given, and passes over the others whatever they hold: the server cannot read a record, so it is the receiving device that refuses one held with other content. One transaction, so a refusal appends nothing and gives no number away.
async fn events_post(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
    query: Result<Query<WriteQuery>, QueryRejection>,
    body: Body,
) -> Result<Json<ProtocolAppended>, Failure> {
    let bytes = state
        .upload_read(&account, body, PROTOCOL_EVENTS_BODY_MAX)
        .await?;
    mailbox_id_check(&state, &account, query)?;
    let records: Vec<ProtocolRecordNew> = json_parse(&bytes)?;
    let refused = |event_id: &str, error: &str| Failure {
        event_id: Some(event_id.to_string()),
        ..Failure::bad_request(format!("{error}; nothing was appended"))
    };
    let mut decoded = Vec::with_capacity(records.len());
    for record in records {
        if !protocol_event_id_valid(&record.event_id) {
            return Err(refused(
                &record.event_id,
                "an event id is 1 to 128 visible ASCII characters",
            ));
        }
        let Some(bytes) = base64_decode(&record.record) else {
            return Err(refused(&record.event_id, "a record is base64"));
        };
        decoded.push((record.event_id, bytes));
    }
    mailbox_step(&state, &account, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut next: i64 =
            transaction.query_row("SELECT coalesce(max(number), 0) + 1 FROM record", [], |row| {
                row.get(0)
            })?;
        let mut appended = 0;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO record (number, event_id, record) VALUES (?1, ?2, ?3) ON CONFLICT (event_id) DO NOTHING",
            )?;
            for (event_id, bytes) in &decoded {
                // A number is taken only by a record appended, so one passed over leaves no gap.
                if insert.execute(params![next, event_id, bytes])? == 1 {
                    next += 1;
                    appended += 1;
                }
            }
        }
        transaction.commit()?;
        Ok(Json(ProtocolAppended { appended }))
    })
    .await
}

/// A path a route matched but could not take apart (an id that is not UTF-8 once decoded, say).
fn path_refused(rejection: PathRejection) -> Failure {
    Failure::bad_request(rejection.body_text())
}

/// The blob id a URL names; checked before any path is built.
fn blob_id_parse(id: Result<UrlPath<String>, PathRejection>) -> Result<String, Failure> {
    let UrlPath(id) = id.map_err(path_refused)?;
    if !blob_id_valid(&id) {
        return Err(Failure::bad_request(
            "a blob id is 64 lowercase hexadecimal digits",
        ));
    }
    Ok(id)
}

/// Which of the ids the server holds blobs of, sorted; each of those is marked used.
async fn blobs_held(
    State(state): State<Shared>,
    Extension(_): Extension<AccountReady>,
    body: Body,
) -> Result<Json<Vec<String>>, Failure> {
    let ids: Vec<String> = body_json(&state, body, SERVER_HELD_BODY_MAX).await?;
    if ids.len() > PROTOCOL_HELD_IDS_MAX {
        return Err(Failure::bad_request(format!(
            "at most {PROTOCOL_HELD_IDS_MAX} ids at once"
        )));
    }
    // Every id checked before any path is built.
    if !ids.iter().all(|id| blob_id_valid(id)) {
        return Err(Failure::bad_request(
            "a blob id is 64 lowercase hexadecimal digits",
        ));
    }
    blocking(move || {
        let mut held = BTreeSet::new();
        for id in ids {
            let path = state.paths.blob(&id);
            if path.try_exists().map_err(Failure::internal)? {
                blob::blob_used(&path)?;
                held.insert(id);
            }
        }
        Ok(Json(held.into_iter().collect()))
    })
    .await
}

/// A blob, to any user signed in: without the key one of its users' links holds, it is no use. Marked used.
async fn blob_get(
    State(state): State<Shared>,
    Extension(_): Extension<AccountReady>,
    id: Result<UrlPath<String>, PathRejection>,
) -> Result<Response, Failure> {
    let path = state.paths.blob(&blob_id_parse(id)?);
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Failure::new(StatusCode::NOT_FOUND, "no such blob"));
        }
        Err(error) => return Err(Failure::internal(format!("{}: {error}", path.display()))),
    };
    blocking(move || Ok(blob::blob_used(&path)?)).await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}

/// Stores a blob once it hashes to its id, dated today's midnight; one held already is left as it is, and marked used.
async fn blob_put(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
    id: Result<UrlPath<String>, PathRejection>,
    body: Body,
) -> Result<StatusCode, Failure> {
    let id = blob_id_parse(id)?;
    let target = state.paths.blob(&id);
    // Read whole even for a blob held already (another device's upload of it won a race): answered before its body was read, the client would find the connection closed under it.
    let bytes = state
        .upload_read(&account, body, PROTOCOL_BLOB_SIZE_MAX as usize)
        .await?;
    blocking(move || {
        if target.try_exists().map_err(Failure::internal)? {
            blob::blob_used(&target)?;
            return Ok(StatusCode::NO_CONTENT);
        }
        if blob_id(&bytes) != id {
            return Err(Failure::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "the blob does not hash to its id",
            ));
        }
        let temp = tempfile::Builder::new()
            .prefix(SERVER_TMP_PREFIX)
            .tempfile_in(&state.paths.tmp)
            .map_err(Failure::internal)?;
        std::fs::write(temp.path(), &bytes).map_err(Failure::internal)?;
        // Dated before it is renamed into place, so that no blob ever shows a time finer than its day.
        temp.as_file()
            .set_modified(blob::today_start())
            .map_err(Failure::internal)?;
        temp.as_file().sync_all().map_err(Failure::internal)?;
        match temp.persist_noclobber(&target) {
            Ok(_) => Ok(StatusCode::CREATED),
            // Stored meanwhile by another request; its id is its content.
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                Ok(StatusCode::NO_CONTENT)
            }
            Err(error) => Err(Failure::internal(error.error)),
        }
    })
    .await
}

/// The user's links, by id.
async fn links_get(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
) -> Result<Json<Vec<ProtocolLink>>, Failure> {
    mailbox_step(&state, &account, move |connection| {
        let mut statement = connection.prepare("SELECT id, record FROM link ORDER BY id")?;
        let links = statement
            .query_map([], |row| {
                Ok(ProtocolLink {
                    id: row.get(0)?,
                    record: base64_encode(&row.get::<_, Vec<u8>>(1)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(links))
    })
    .await
}

/// The mailbox a write was meant for, as `GET /v1/info` gave its id.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteQuery {
    mailbox_id: String,
}

/// Refuses a write meant for another mailbox than the account's now (409): the server started again, or the account was reset and set up again, since the device read `info`, and what it sends was sealed and numbered for that mailbox. Read after the body, so that the device hears the answer.
fn mailbox_id_check(
    state: &ServerState,
    account: &AccountReady,
    query: Result<Query<WriteQuery>, QueryRejection>,
) -> Result<(), Failure> {
    let Query(query) = query.map_err(|rejection| Failure::bad_request(rejection.body_text()))?;
    if query.mailbox_id != state.mailbox_id(account) {
        return Err(Failure::new(StatusCode::CONFLICT, PROTOCOL_MAILBOX_CHANGED));
    }
    Ok(())
}

/// Stores a link, in place of any the user holds of that id: a link is the user's alone, and a device that finds one it cannot open (damaged) puts a sound one over it.
async fn link_put(
    State(state): State<Shared>,
    Extension(account): Extension<AccountReady>,
    id: Result<UrlPath<String>, PathRejection>,
    query: Result<Query<WriteQuery>, QueryRejection>,
    body: Body,
) -> Result<StatusCode, Failure> {
    let UrlPath(id) = id.map_err(path_refused)?;
    // A link's id is an HMAC-SHA-256 (`crypt::link_id`), written as a blob id is.
    if !blob_id_valid(&id) {
        return Err(Failure::bad_request(
            "a link id is 64 lowercase hexadecimal digits",
        ));
    }
    let bytes = state
        .upload_read(&account, body, PROTOCOL_LINK_SIZE_MAX)
        .await?;
    mailbox_id_check(&state, &account, query)?;
    let links_max = state.links_max;
    mailbox_step(&state, &account, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let held: bool = transaction.query_row(
            "SELECT EXISTS (SELECT 1 FROM link WHERE id = ?1)",
            [&id],
            |row| row.get(0),
        )?;
        let count: i64 = transaction.query_row("SELECT count(*) FROM link", [], |row| row.get(0))?;
        if !held && count as usize >= links_max {
            return Err(Failure::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("this user holds the most links a user may, {links_max}: one for each file"),
            ));
        }
        transaction.execute(
            "INSERT INTO link (id, record) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET record = excluded.record",
            params![id, bytes.to_vec()],
        )?;
        transaction.commit()?;
        Ok(if !held {
            StatusCode::CREATED
        } else {
            StatusCode::NO_CONTENT
        })
    })
    .await
}

/// The server's routes, every one behind the check of the user's credentials.
fn router(shared: Shared) -> Router {
    Router::new()
        .route("/v1/salt", get(salt_get))
        .route("/v1/account", get(account_get).put(account_put))
        .route("/v1/password", post(password_post))
        .route("/v1/info", get(info))
        .route("/v1/events", get(events_get).post(events_post))
        .route("/v1/blobs/held", post(blobs_held))
        .route("/v1/blobs/{id}", get(blob_get).put(blob_put))
        .route("/v1/links", get(links_get))
        .route("/v1/links/{id}", put(link_put))
        .fallback(|| async { Failure::new(StatusCode::NOT_FOUND, "no such route") })
        .method_not_allowed_fallback(|| async {
            Failure::new(
                StatusCode::METHOD_NOT_ALLOWED,
                "no such method on this route",
            )
        })
        // Each route reads its body with its own limit.
        .layer(DefaultBodyLimit::disable())
        .layer(middleware::from_fn_with_state(shared.clone(), auth))
        .with_state(shared)
}

/// How the server limits its connections: nothing sits in front of it, so it must not let a slow or silent client hold it up.
#[derive(Clone, Copy, Debug)]
pub struct ServerLimits {
    /// Connections served at once; one more waits until one ends.
    pub connections_max: usize,
    /// How long a request's head may take to arrive, and also how long a kept-alive connection may wait for its next request.
    pub header_timeout: Duration,
    /// How long a request's body may take to arrive.
    pub body_timeout: Duration,
    /// How long a connection may last in all, whatever it is doing: the end for one whose client reads an answer too slowly.
    pub connection_timeout: Duration,
    /// The most links a user may hold: each is one file (a snapshot, a manifest, a media file) of theirs, and every round lists them all, so that a user holding `auth` alone cannot grow the listing past what a device reads (`shuhari_sync::http::HTTP_JSON_RESPONSE_MAX`).
    pub links_max: usize,
}

impl ServerLimits {
    pub const DEFAULT: ServerLimits = ServerLimits {
        // One person's few devices use a handful; this leaves room for a burst and stays far below a process's usual limit of 1024 open files.
        connections_max: 128,
        // A request head is a few hundred bytes; a device's next request follows within a second, and an idle connection is closed after this.
        header_timeout: Duration::from_secs(30),
        // The largest file at a slow phone connection's pace, as the client allows. **[guess]**
        body_timeout: Duration::from_secs(30 * 60),
        connection_timeout: Duration::from_secs(60 * 60),
        // A media folder of a hundred thousand files, as a manifest's limit allows (`FILE_MANIFEST_SIZE_MAX`), and its imports' snapshots and manifests; about 50 MiB listed as JSON, within a device's cap.
        links_max: 100_000,
    };
}

/// Accepts connections on `listener` and serves `router` on each, within `limits`.
async fn connections_serve(
    listener: tokio::net::TcpListener,
    router: Router,
    limits: ServerLimits,
) {
    let permits = Arc::new(tokio::sync::Semaphore::new(limits.connections_max));
    loop {
        let permit = Arc::clone(&permits)
            .acquire_owned()
            .await
            .expect("the semaphore is never closed");
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Out of file descriptors, say: reported, and tried again shortly rather than in a tight loop.
                eprintln!("shuhari-server: accepting a connection: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let service = hyper_util::service::TowerToHyperService::new(router.clone());
        tokio::spawn(async move {
            let connection = hyper::server::conn::http1::Builder::new()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(limits.header_timeout)
                .serve_connection(hyper_util::rt::TokioIo::new(stream), service);
            // Both ends spelt out, the expected failure with why it is not reported.
            #[allow(clippy::single_match)]
            match tokio::time::timeout(limits.connection_timeout, connection).await {
                Ok(Ok(())) => {}
                // A connection that fails or runs out of time is the client's doing (gone, too slow, or not speaking HTTP), an expected end: every request is one transaction or one file renamed into place, so nothing is left half done, and there is nothing to report.
                Ok(Err(_)) | Err(_) => {}
            }
            drop(permit);
        });
    }
}

/// Serves the data directory at `paths` on `listen` within `limits` until the process ends, calling `bound` with the address once listening (for `listen` with port 0, the port chosen). Before it listens, it clears its leftovers: files in `tmp/`, the data of users removed or reset whose deletion stopped short, and the blobs unused for long (`blob`); only then, so that nothing a running server holds is ever deleted under it.
pub fn serve(
    paths: ServerPaths,
    listen: &str,
    limits: ServerLimits,
    bound: impl FnOnce(SocketAddr),
) -> Result<(), ServerError> {
    files_private();
    // `dir_private` and `files_private` do nothing off Unix, the only platform the server is supported on.
    #[cfg(not(unix))]
    eprintln!(
        "shuhari-server: warning: this platform is not supported for serving; the data directory and the files in it are not made private to the server's user"
    );
    let connection = server_open(&paths)?;
    // Held until the server ends.
    let _lock = dir_lock(&paths)?;
    tmp_sweep(&paths)?;
    users_sweep(&paths, &user::user_generations(&connection)?)?;
    drop(connection);
    std::fs::create_dir_all(&paths.blobs).map_err(io_error(&paths.blobs))?;
    let expired = blob::blobs_expire(&paths)?;
    if expired > 0 {
        eprintln!(
            "shuhari-server: deleted {expired} blobs unused for more than {SERVER_BLOB_UNUSED_MAX_DAYS} days before the latest use of any"
        );
    }
    let salt_secret: Vec<u8> = {
        let text: String = server_open(&paths)?.query_row(
            "SELECT value FROM meta WHERE key = 'salt_secret'",
            [],
            |row| row.get(0),
        )?;
        hex::decode(text).map_err(|error| {
            ServerError::User(format!(
                "{}: its salt_secret is not hexadecimal: {error}",
                paths.db.display()
            ))
        })?
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(io_error(&paths.dir))?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(listen)
            .await
            .map_err(|source| ServerError::User(format!("cannot listen on {listen}: {source}")))?;
        bound(listener.local_addr().map_err(io_error(&paths.dir))?);
        // Each account's mailbox id is new at every start (see the module's comment): `ServerState::mailbox_id`.
        let shared: Shared = Arc::new(ServerState {
            paths,
            salt_secret,
            mailbox_ids: Mutex::new(HashMap::new()),
            body_timeout: limits.body_timeout,
            links_max: limits.links_max,
            uploads: Mutex::new(UploadLog {
                day: blob::day_of(SystemTime::now()),
                bytes: BTreeMap::new(),
            }),
        });
        let rolling = Arc::clone(&shared);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                rolling.uploads_roll();
            }
        });
        connections_serve(listener, router(shared), limits).await;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uploads_of_a_day_are_told_at_the_first_upload_of_the_next_by_user() {
        let mut log = UploadLog {
            day: 20_000,
            bytes: BTreeMap::new(),
        };
        assert!(log.record(20_000, "one", 10).is_empty());
        assert!(log.record(20_000, "two", 5).is_empty());
        assert!(log.record(20_000, "one", 7).is_empty());
        let told = log.record(20_001, "two", 3);
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(
            told[0].contains("one") && told[0].contains(" 17 "),
            "{told:?}"
        );
        assert!(
            told[1].contains("two") && told[1].contains(" 5 "),
            "{told:?}"
        );
        assert!(
            told.iter()
                .all(|line| line.contains(&blob::day_date(20_000)))
        );
        // Days without uploads tell nothing; the next tells only what came since.
        let told = log.record(20_005, "one", 1);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].contains("two") && told[0].contains(" 3 "),
            "{told:?}"
        );
    }
}
