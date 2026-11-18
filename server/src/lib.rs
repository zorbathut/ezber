//! The Ezber sync server: for one user's devices, a mailbox that numbers events as they arrive and gives them back in that order, and a store of the files the events name, by kind and name. It relays and keeps; it never interprets an event's payload. The protocol is `ezber_sync::protocol`.
//!
//! One data directory is one user:
//!
//! - `server.db` — SQLite: `meta` (the format version), `event` (every event received, numbered in arrival order) and `token` (the SHA-256 of each device's token, by label; never the token itself). Persisted format.
//! - `files/<kind>/<name>` — the files, each checked against its name before it is put there.
//! - `tmp/` — files being received, each renamed into `files/` once checked; leftovers are removed when the server starts.
//! - `lock` — held by the server serving the directory, so that a second one refuses to start.
//!
//! The directory is made its owner's alone (mode 700).
//!
//! Every request carries a token (`Authorization: Bearer <token>`), looked up by its hash in `server.db` on every request, so a token added or revoked by another process takes effect at once.
//!
//! The mailbox's id is drawn anew each time the server starts and kept nowhere. A device keeps its place in the mailbox by the id, so after every start each device sends every event it holds and takes in every event the server holds, passing over what it has: one whole exchange per start. That is what makes a restore safe: a server started on an older copy of its data has given numbers that devices have already seen to no event yet, and under a new id none of them counts. The data must never be replaced under a running server. The server logs neither the token, nor payloads, nor file contents.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use ezber_core::store_event::{EventWire, event_payload_valid};
use ezber_core::store_file::{FileKind, file_check, file_name_valid};
use ezber_sync::protocol::{
    PROTOCOL_EVENTS_BODY_MAX, PROTOCOL_EVENTS_LIMIT_MAX, PROTOCOL_EVENTS_PAGE_BYTES,
    ProtocolAppended, ProtocolError, ProtocolEvent, ProtocolInfo,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Where `serve` listens unless told otherwise: this machine only, for a reverse proxy in front to reach.
pub const SERVER_LISTEN_DEFAULT: &str = "127.0.0.1:8470";

/// The format of `server.db` this program writes and reads.
const SERVER_FORMAT_VERSION: i64 = 1;

/// Part of the persisted format. `event.number` is the mailbox's number for the event: AUTOINCREMENT, so a number is never given twice, and events are never deleted, so the numbers run without a gap.
const SERVER_SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value ANY NOT NULL) STRICT;
CREATE TABLE token (label TEXT PRIMARY KEY NOT NULL, sha256 TEXT NOT NULL UNIQUE, created_ms INTEGER NOT NULL) STRICT;
CREATE TABLE event (
    number INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL UNIQUE,
    device_id TEXT NOT NULL,
    format_version INTEGER NOT NULL,
    time_ms INTEGER NOT NULL,
    utc_offset_minutes INTEGER NOT NULL,
    kind TEXT NOT NULL,
    writer_number INTEGER NOT NULL,
    -- What a store's log takes (`ezber_core::store_event::event_payload_valid`), so that no event is relayed that no store can hold.
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object')
) STRICT;
";

/// How long a request waits for `server.db` while another process (a token added or revoked) writes to it.
const SERVER_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Every file the server writes to `tmp/` is named with this, so that clearing it at start removes only its own.
const SERVER_TMP_PREFIX: &str = "ezber-server-tmp-";

const TOKEN_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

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
    pub files: PathBuf,
    pub tmp: PathBuf,
}

impl ServerPaths {
    pub fn new(dir: &Path) -> ServerPaths {
        ServerPaths {
            dir: dir.to_path_buf(),
            db: dir.join("server.db"),
            files: dir.join("files"),
            tmp: dir.join("tmp"),
        }
    }

    fn file(&self, kind: FileKind, name: &str) -> PathBuf {
        self.files.join(kind.word()).join(name)
    }
}

fn random_bytes() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the operating system's random source failed");
    bytes
}

fn time_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// Creates the data directory if it is missing, and makes it its owner's alone (mode 700), tightening one that is not: everything in it (the events, the token hashes, the files) is private, and a directory closed to others keeps every file in it so whatever mode the file was made with.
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

/// Takes the data directory's lock for as long as the returned file is kept: two servers on one directory would number events apart and clear each other's files in `tmp/`.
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
            "another ezber-server is serving {}",
            paths.dir.display()
        ))),
        Err(std::fs::TryLockError::Error(error)) => Err(io_error(&path)(error)),
    }
}

/// Opens `server.db`, creating the directory and the database if they are missing.
pub fn server_open(paths: &ServerPaths) -> Result<Connection, ServerError> {
    dir_private(&paths.dir)?;
    let mut connection = Connection::open(&paths.db)?;
    connection.busy_timeout(SERVER_BUSY_TIMEOUT)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let has_meta: i64 = transaction.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |row| row.get(0),
    )?;
    if has_meta == 0 {
        transaction.execute_batch(SERVER_SCHEMA)?;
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
    transaction.commit()?;
    if version != SERVER_FORMAT_VERSION {
        return Err(ServerError::User(format!(
            "{} has format version {version}; this program reads {SERVER_FORMAT_VERSION}",
            paths.db.display()
        )));
    }
    Ok(connection)
}

/// The token as hashed: the letters and digits of what was given, lowercased, so that a token typed with the dashes it was printed with, or without them, is the same token.
fn token_canonical(token: &str) -> String {
    token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn token_sha256(token: &str) -> String {
    hex::encode(Sha256::digest(token_canonical(token).as_bytes()))
}

/// 128 random bits as 26 characters of lowercase base32, in groups of four for reading out.
fn token_new() -> String {
    let bytes = random_bytes();
    let mut text = String::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            text.push(TOKEN_ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        text.push(TOKEN_ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    text.as_bytes()
        .chunks(4)
        .map(|group| std::str::from_utf8(group).expect("base32 is ASCII"))
        .collect::<Vec<_>>()
        .join("-")
}

/// Adds a token for a device, under `label`; returns the token, which is shown this once and stored only as its hash.
pub fn token_add(paths: &ServerPaths, label: &str) -> Result<String, ServerError> {
    if label.trim().is_empty() {
        return Err(ServerError::User("a token needs a label".to_string()));
    }
    let connection = server_open(paths)?;
    let token = token_new();
    let added = connection.execute(
        "INSERT INTO token (label, sha256, created_ms) VALUES (?1, ?2, ?3) ON CONFLICT (label) DO NOTHING",
        params![label, token_sha256(&token), time_now_ms()],
    )?;
    if added == 0 {
        return Err(ServerError::User(format!(
            "there is a token labelled {label:?} already; revoke it first, or choose another label"
        )));
    }
    Ok(token)
}

/// Revokes the token labelled `label`; the next request with it is refused.
pub fn token_revoke(paths: &ServerPaths, label: &str) -> Result<(), ServerError> {
    let connection = server_open(paths)?;
    if connection.execute("DELETE FROM token WHERE label = ?1", [label])? == 0 {
        return Err(ServerError::User(format!(
            "there is no token labelled {label:?}"
        )));
    }
    Ok(())
}

/// The labels of the tokens, sorted.
pub fn token_labels(paths: &ServerPaths) -> Result<Vec<String>, ServerError> {
    let connection = server_open(paths)?;
    let mut statement = connection.prepare("SELECT label FROM token ORDER BY label")?;
    let labels = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(labels)
}

/// Removes the files a server left in `tmp/` (named with `SERVER_TMP_PREFIX`); anything else there is left alone.
fn tmp_sweep(paths: &ServerPaths) -> Result<(), ServerError> {
    std::fs::create_dir_all(&paths.tmp).map_err(io_error(&paths.tmp))?;
    for entry in std::fs::read_dir(&paths.tmp).map_err(io_error(&paths.tmp))? {
        let entry = entry.map_err(io_error(&paths.tmp))?;
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(SERVER_TMP_PREFIX));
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

/// A request that failed, as the client is told.
struct Failure {
    status: StatusCode,
    error: String,
    event_id: Option<String>,
}

impl Failure {
    fn new(status: StatusCode, error: impl Into<String>) -> Failure {
        Failure {
            status,
            error: error.into(),
            event_id: None,
        }
    }

    /// A failure of the server itself: logged here, without anything the request carried, and reported as such.
    fn internal(detail: impl std::fmt::Display) -> Failure {
        eprintln!("ezber-server: internal error: {detail}");
        Failure::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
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
        (
            self.status,
            Json(ProtocolError {
                error: self.error,
                event_id: self.event_id,
            }),
        )
            .into_response()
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

fn db_open(paths: &ServerPaths) -> Result<Connection, Failure> {
    let connection = Connection::open(&paths.db)?;
    connection.busy_timeout(SERVER_BUSY_TIMEOUT)?;
    Ok(connection)
}

/// What every request sees: the data directory, and the mailbox id drawn when the server started.
struct ServerState {
    paths: ServerPaths,
    mailbox_id: String,
    body_timeout: Duration,
}

// The handlers mostly need the paths; this lets them use the state as the paths.
impl std::ops::Deref for ServerState {
    type Target = ServerPaths;

    fn deref(&self) -> &ServerPaths {
        &self.paths
    }
}

type Shared = Arc<ServerState>;

/// Lets a request through only with a token the server knows.
async fn auth(State(paths): State<Shared>, request: Request, next: Next) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(token_sha256);
    let Some(sha256) = token else {
        return Failure::new(StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    };
    let known = blocking(move || {
        Ok(db_open(&paths)?
            .query_row(
                "SELECT 1 FROM token WHERE sha256 = ?1",
                [sha256],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    })
    .await;
    match known {
        Ok(true) => next.run(request).await,
        Ok(false) => Failure::new(StatusCode::UNAUTHORIZED, "unauthorized").into_response(),
        Err(failure) => failure.into_response(),
    }
}

async fn info(State(paths): State<Shared>) -> Result<Json<ProtocolInfo>, Failure> {
    blocking(move || {
        let connection = db_open(&paths)?;
        let mailbox_id = paths.mailbox_id.clone();
        let through: i64 =
            connection.query_row("SELECT coalesce(max(number), 0) FROM event", [], |row| {
                row.get(0)
            })?;
        Ok(Json(ProtocolInfo {
            mailbox_id,
            time_ms: time_now_ms(),
            through,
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

fn event_row(row: &rusqlite::Row) -> rusqlite::Result<(i64, EventWire)> {
    Ok((
        row.get(0)?,
        EventWire {
            event_id: row.get(1)?,
            device_id: row.get(2)?,
            format_version: row.get(3)?,
            time_ms: row.get(4)?,
            utc_offset_minutes: row.get(5)?,
            kind: row.get(6)?,
            number: row.get(7)?,
            payload: row.get(8)?,
        },
    ))
}

const EVENT_COLUMNS: &str = "number, event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, writer_number, payload";

async fn events_get(
    State(paths): State<Shared>,
    query: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Json<Vec<ProtocolEvent>>, Failure> {
    let Query(query) =
        query.map_err(|rejection| Failure::new(StatusCode::BAD_REQUEST, rejection.body_text()))?;
    let limit = query
        .limit
        .unwrap_or(PROTOCOL_EVENTS_LIMIT_MAX)
        .min(PROTOCOL_EVENTS_LIMIT_MAX);
    blocking(move || {
        let connection = db_open(&paths)?;
        let mut statement = connection.prepare(&format!(
            "SELECT {EVENT_COLUMNS} FROM event WHERE number > ?1 ORDER BY number LIMIT ?2"
        ))?;
        let mut events = Vec::new();
        let mut bytes = 0;
        for row in statement.query_map(params![query.after, limit as i64], event_row)? {
            let (mailbox_number, event) = row?;
            // A page holds at least one event, however large.
            bytes += event.payload.len();
            if !events.is_empty() && bytes > PROTOCOL_EVENTS_PAGE_BYTES {
                break;
            }
            events.push(ProtocolEvent {
                mailbox_number,
                event,
            });
        }
        Ok(Json(events))
    })
    .await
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

/// Appends the events not held, in the order given; one held alike is passed over, and one held with other content, or with a payload no store can hold, refuses the whole batch. One transaction, so a refusal appends nothing and gives no number away.
async fn events_post(
    State(paths): State<Shared>,
    body: Body,
) -> Result<Json<ProtocolAppended>, Failure> {
    let bytes = body_read(&paths, body, PROTOCOL_EVENTS_BODY_MAX).await?;
    let events: Vec<EventWire> = serde_json::from_slice(&bytes).map_err(|error| {
        Failure::new(
            StatusCode::BAD_REQUEST,
            format!("not a list of events: {error}"),
        )
    })?;
    blocking(move || {
        let mut connection = db_open(&paths)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut appended = 0;
        for event in &events {
            let held = transaction
                .query_row(
                    &format!("SELECT {EVENT_COLUMNS} FROM event WHERE event_id = ?1"),
                    [&event.event_id],
                    event_row,
                )
                .optional()?;
            match held {
                Some((_, held)) if held == *event => {}
                Some(_) => {
                    return Err(Failure {
                        status: StatusCode::CONFLICT,
                        error: "an event of this id is held with other content; nothing was appended".to_string(),
                        event_id: Some(event.event_id.clone()),
                    });
                }
                None if !event_payload_valid(&transaction, &event.payload).map_err(Failure::internal)? => {
                    return Err(Failure {
                        status: StatusCode::BAD_REQUEST,
                        error: "an event's payload is not a JSON object, which no store can hold; nothing was appended".to_string(),
                        event_id: Some(event.event_id.clone()),
                    });
                }
                None => {
                    transaction.execute(
                        "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, writer_number, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![event.event_id, event.device_id, event.format_version, event.time_ms, event.utc_offset_minutes, event.kind, event.number, event.payload],
                    )?;
                    appended += 1;
                }
            }
        }
        transaction.commit()?;
        Ok(Json(ProtocolAppended { appended }))
    })
    .await
}

/// The kind a URL names, from the closed set; checked before any path is built.
fn kind_parse(word: &str) -> Result<FileKind, Failure> {
    FileKind::parse(word).ok_or_else(|| Failure::new(StatusCode::NOT_FOUND, "no such kind of file"))
}

/// The kind and name a URL names; checked before any path is built.
fn file_parse(word: &str, name: &str) -> Result<(FileKind, String), Failure> {
    let kind = kind_parse(word)?;
    if !file_name_valid(name) {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "a file name is 64 lowercase hexadecimal digits",
        ));
    }
    Ok((kind, name.to_string()))
}

/// A path a route matched but could not take apart (a name that is not UTF-8 once decoded, say).
fn path_refused(rejection: PathRejection) -> Failure {
    Failure::new(StatusCode::BAD_REQUEST, rejection.body_text())
}

async fn files_list(
    State(paths): State<Shared>,
    word: Result<UrlPath<String>, PathRejection>,
) -> Result<Json<Vec<String>>, Failure> {
    let UrlPath(word) = word.map_err(path_refused)?;
    let kind = kind_parse(&word)?;
    blocking(move || {
        let dir = paths.files.join(kind.word());
        let mut names = Vec::new();
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Json(names));
            }
            Err(error) => return Err(Failure::internal(format!("{}: {error}", dir.display()))),
        };
        for entry in entries {
            let entry = entry.map_err(Failure::internal)?;
            if let Some(name) = entry
                .file_name()
                .to_str()
                .filter(|name| file_name_valid(name))
            {
                names.push(name.to_string());
            }
        }
        names.sort();
        Ok(Json(names))
    })
    .await
}

/// A file's size, from its metadata only.
async fn file_head(
    State(paths): State<Shared>,
    path: Result<UrlPath<(String, String)>, PathRejection>,
) -> Result<Response, Failure> {
    let UrlPath((word, name)) = path.map_err(path_refused)?;
    let (kind, name) = file_parse(&word, &name)?;
    let path = paths.file(kind, &name);
    match tokio::fs::metadata(&path).await {
        Ok(metadata) => Ok((
            [
                (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                (header::CONTENT_LENGTH, metadata.len().to_string()),
            ],
            (),
        )
            .into_response()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(Failure::new(StatusCode::NOT_FOUND, "no such file"))
        }
        Err(error) => Err(Failure::internal(format!("{}: {error}", path.display()))),
    }
}

async fn file_get(
    State(paths): State<Shared>,
    path: Result<UrlPath<(String, String)>, PathRejection>,
) -> Result<Response, Failure> {
    let UrlPath((word, name)) = path.map_err(path_refused)?;
    let (kind, name) = file_parse(&word, &name)?;
    let path = paths.file(kind, &name);
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(Failure::new(StatusCode::NOT_FOUND, "no such file"))
        }
        Err(error) => Err(Failure::internal(format!("{}: {error}", path.display()))),
    }
}

/// Stores a file once it checks out against its name; one held already is left as it is.
async fn file_put(
    State(paths): State<Shared>,
    path: Result<UrlPath<(String, String)>, PathRejection>,
    body: Body,
) -> Result<StatusCode, Failure> {
    let UrlPath((word, name)) = path.map_err(path_refused)?;
    let (kind, name) = file_parse(&word, &name)?;
    let target = paths.file(kind, &name);
    if tokio::fs::try_exists(&target)
        .await
        .map_err(Failure::internal)?
    {
        return Ok(StatusCode::NO_CONTENT);
    }
    let bytes = body_read(&paths, body, kind.size_max() as usize).await?;
    blocking(move || {
        file_check(kind, &name, &bytes).map_err(|detail| {
            Failure::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("the {kind} is not the file its name names: {detail}"),
            )
        })?;
        let dir = target
            .parent()
            .expect("a file's path has its kind's directory");
        std::fs::create_dir_all(dir).map_err(Failure::internal)?;
        let temp = tempfile::Builder::new()
            .prefix(SERVER_TMP_PREFIX)
            .tempfile_in(&paths.tmp)
            .map_err(Failure::internal)?;
        std::fs::write(temp.path(), &bytes).map_err(Failure::internal)?;
        temp.as_file().sync_all().map_err(Failure::internal)?;
        match temp.persist_noclobber(&target) {
            Ok(_) => Ok(StatusCode::CREATED),
            // Stored meanwhile by another request; its name is its content.
            Err(_) if target.exists() => Ok(StatusCode::NO_CONTENT),
            Err(error) => Err(Failure::internal(error.error)),
        }
    })
    .await
}

/// The server's routes, every one behind the token check.
fn router(paths: ServerPaths, mailbox_id: String, limits: ServerLimits) -> Router {
    let shared: Shared = Arc::new(ServerState {
        paths,
        mailbox_id,
        body_timeout: limits.body_timeout,
    });
    Router::new()
        .route("/v1/info", get(info))
        .route("/v1/events", get(events_get).post(events_post))
        .route("/v1/files/{kind}", get(files_list))
        .route(
            "/v1/files/{kind}/{name}",
            get(file_get).head(file_head).put(file_put),
        )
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
                eprintln!("ezber-server: accepting a connection: {error}");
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

/// Serves the data directory at `paths` on `listen` within `limits` until the process ends, under a mailbox id of its own, calling `bound` with the address once listening (for `listen` with port 0, the port chosen).
pub fn serve(
    paths: ServerPaths,
    listen: &str,
    limits: ServerLimits,
    bound: impl FnOnce(SocketAddr),
) -> Result<(), ServerError> {
    server_open(&paths)?;
    // Held until the server ends.
    let _lock = dir_lock(&paths)?;
    tmp_sweep(&paths)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(io_error(&paths.dir))?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(listen)
            .await
            .map_err(|source| ServerError::User(format!("cannot listen on {listen}: {source}")))?;
        bound(listener.local_addr().map_err(io_error(&paths.dir))?);
        // A new mailbox id for every start (see the module's comment).
        let mailbox_id = hex::encode(random_bytes());
        connections_serve(listener, router(paths, mailbox_id, limits), limits).await;
        Ok(())
    })
}
