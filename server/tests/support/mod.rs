//! The server binary on a loopback port, and what the tests do with it: users added through its commands, accounts set up with a made-up secret (no password stretched) or joined as a device does, and every file of its data directory read raw.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::Value;
use shuhari_sync::config::SyncConfig;
use shuhari_sync::crypt::MasterKey;
use shuhari_sync::encrypted::EncryptedRemote;
use shuhari_sync::http::HttpTransport;
use shuhari_sync::protocol::{ProtocolAccountSetup, protocol_secret_hash};

pub const BINARY: &str = env!("CARGO_BIN_EXE_shuhari-server");

/// The password the tests' devices choose.
pub const PASSWORD: &str = "test-password-zqx-Kp7vW2mR9tL4";

/// Runs one of the binary's commands on the data directory `dir`.
pub fn command(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut all: Vec<&str> = args.to_vec();
    all.extend(["--data-dir", dir.to_str().unwrap()]);
    Command::new(BINARY).args(&all).output().unwrap()
}

/// The setup code a `user add` or `user reset` printed: its first line.
fn setup_code_of(output: &std::process::Output) -> String {
    assert!(output.status.success(), "{output:?}");
    let printed = String::from_utf8(output.stdout.clone()).unwrap();
    let code = printed.lines().next().unwrap().to_string();
    assert_eq!(code.len(), 26 + 6, "{printed}");
    code
}

/// Adds the user `name` with the binary; their setup code.
pub fn user_add(data: &Path, name: &str) -> String {
    setup_code_of(&command(data, &["user", "add", name]))
}

/// Resets the user `name` with the binary; their new setup code.
pub fn user_reset(data: &Path, name: &str) -> String {
    setup_code_of(&command(data, &["user", "reset", name]))
}

/// An HTTP Basic `Authorization` header.
pub fn basic(name: &str, secret: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{name}:{secret}"))
    )
}

pub fn base64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn base64_decode(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap()
}

/// The made-up secret a test account of `name` signs in with, in place of a device's `auth`.
pub fn secret_of(name: &str) -> String {
    format!("test-secret-of-{name}")
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

/// Sends a request to the server at `base`; its status, its `WWW-Authenticate` header and its body.
/// `path` with the mailbox id a write names (`shuhari_sync::protocol`, "A write to the mailbox"), as `GET /v1/info` gives it under `auth` now, unless it names one already: a test about something else writes as a device does. A test of the id itself names it.
fn mailbox_id_named(
    agent: &ureq::Agent,
    base: &str,
    method: &str,
    path: &str,
    auth: Option<&str>,
) -> String {
    let write = (method == "POST" && path == "/v1/events")
        || (method == "PUT" && path.starts_with("/v1/links/"));
    if !write || path.contains('?') {
        return path.to_string();
    }
    let (status, _, bytes) = request_full(agent, base, "GET", "/v1/info", auth, None);
    let mailbox_id = if status == 200 {
        serde_json::from_slice::<Value>(&bytes).unwrap()["mailbox_id"]
            .as_str()
            .unwrap()
            .to_string()
    } else {
        // Refused as the write will be, before its query is read.
        "test-no-mailbox".to_string()
    };
    format!("{path}?mailbox_id={mailbox_id}")
}

pub fn request_full(
    agent: &ureq::Agent,
    base: &str,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: Option<&[u8]>,
) -> (u16, Option<String>, Vec<u8>) {
    let path = &mailbox_id_named(agent, base, method, path, auth);
    let request = ureq::http::Request::builder()
        .method(method)
        .uri(format!("{base}{path}"));
    let request = match auth {
        Some(auth) => request.header("Authorization", auth),
        None => request,
    };
    let mut response = match body {
        Some(body) => agent.run(request.body(body.to_vec()).unwrap()),
        None => agent.run(request.body(()).unwrap()),
    }
    .unwrap();
    let status = response.status().as_u16();
    let authenticate = response
        .headers()
        .get("www-authenticate")
        .map(|value| value.to_str().unwrap().to_string());
    let bytes = response
        .body_mut()
        .with_config()
        .limit(1 << 30)
        .read_to_vec()
        .unwrap();
    (status, authenticate, bytes)
}

/// Sets the account `name` up as its first device would, under its setup code, with `secret` for `auth` and `master`'s key check; the `Authorization` header it then signs in with.
pub fn account_setup_raw(
    base: &str,
    name: &str,
    code: &str,
    secret: &str,
    master: &MasterKey,
) -> String {
    let setup = ProtocolAccountSetup {
        auth_hash: protocol_secret_hash(secret),
        wrapped_mk: base64_encode(b"test-wrapped-key-of-no-password"),
        key_check: hex::encode(master.keys().check),
        account_salt: hex::encode([0x5a; 16]),
    };
    let canonical = shuhari_sync::protocol::protocol_setup_code_canonical(code);
    let (status, _, bytes) = request_full(
        &agent(),
        base,
        "PUT",
        "/v1/account",
        Some(&basic(name, &canonical)),
        Some(&serde_json::to_vec(&setup).unwrap()),
    );
    assert_eq!(status, 204, "{}", String::from_utf8_lossy(&bytes));
    basic(name, secret)
}

/// A server serving a directory of its own, its output collected; stopped when dropped.
pub struct Server {
    process: Option<Process>,
    pub base: String,
    pub dir: tempfile::TempDir,
    output: Arc<Mutex<Vec<u8>>>,
    pub agent: ureq::Agent,
    /// Set by a test that makes the server fail on purpose; otherwise an internal error it logs fails the test.
    pub internal_errors_expected: bool,
}

/// A server's process and the threads collecting what it prints.
struct Process {
    child: Child,
    readers: Vec<std::thread::JoinHandle<()>>,
}

/// Starts the binary serving `data`: its process, the base URL it listens on and what it prints, collected.
fn spawn(data: &Path) -> (Process, String, Arc<Mutex<Vec<u8>>>) {
    let mut child = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(data)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let stderr = child.stderr.take().unwrap();
    let output = Arc::new(Mutex::new(Vec::new()));
    let mut readers = vec![collect(Box::new(stderr), &output)];
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let Some(base) = line.trim().strip_prefix("shuhari-server: listening on ") else {
        child.kill().unwrap();
        child.wait().unwrap();
        for reader in readers {
            reader.join().unwrap();
        }
        panic!(
            "{line:?}: {}",
            String::from_utf8_lossy(&output.lock().unwrap())
        );
    };
    let base = base.to_string();
    output.lock().unwrap().extend(line.into_bytes());
    readers.push(collect(Box::new(stdout), &output));
    (Process { child, readers }, base, output)
}

/// Copies what `source` gives into `output` as it comes, on a thread of its own that ends when the pipe closes.
fn collect(
    mut source: Box<dyn Read + Send>,
    output: &Arc<Mutex<Vec<u8>>>,
) -> std::thread::JoinHandle<()> {
    let output = Arc::clone(output);
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            let read = source.read(&mut buffer).unwrap();
            if read == 0 {
                return;
            }
            output.lock().unwrap().extend(&buffer[..read]);
        }
    })
}

impl Server {
    pub fn start() -> Server {
        let dir = tempfile::tempdir().unwrap();
        let (process, base, output) = spawn(&dir.path().join("data"));
        Server {
            process: Some(process),
            base,
            dir,
            output,
            agent: agent(),
            internal_errors_expected: false,
        }
    }

    pub fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// Kills the server, as a crash would, and starts it again on the same data.
    pub fn restart(&mut self) {
        self.stop();
        let (process, base, output) = spawn(&self.data());
        self.process = Some(process);
        self.base = base;
        self.output = output;
    }

    /// Kills the server, as a crash would, once what it printed is all collected. An internal error it logged, or a panic, fails the test.
    pub fn stop(&mut self) {
        if let Some(mut process) = self.process.take() {
            process.child.kill().unwrap();
            process.child.wait().unwrap();
            for reader in process.readers {
                reader.join().unwrap();
            }
            let printed = self.printed();
            assert!(!printed.contains("panicked"), "{printed}");
            assert!(
                self.internal_errors_expected || !printed.contains("internal error"),
                "{printed}"
            );
        }
    }

    /// Adds the user `name`; their setup code.
    pub fn user_add(&self, name: &str) -> String {
        user_add(&self.data(), name)
    }

    /// Adds the user `name` and sets their account up with `secret_of(name)` and a key of its own; the `Authorization` header.
    pub fn user_ready(&self, name: &str) -> String {
        self.user_ready_with(name, &MasterKey::random())
    }

    /// `user_ready` with the key `master`.
    pub fn user_ready_with(&self, name: &str, master: &MasterKey) -> String {
        let code = self.user_add(name);
        account_setup_raw(&self.base, name, &code, &secret_of(name), master)
    }

    /// The server as a device sees it, below `SyncRemote`, for the user `name` set up by `user_ready_with` with `master`.
    pub fn remote(&self, name: &str, master: &MasterKey) -> EncryptedRemote<HttpTransport> {
        EncryptedRemote::new(
            HttpTransport::new(&self.base, name, &secret_of(name)).unwrap(),
            master,
        )
    }

    /// Joins the account `name` as a device does (`account_join`), stretching the password: with `code`, setting it up, or signing in.
    pub fn join(&self, name: &str, password: &str, code: Option<&str>) -> SyncConfig {
        shuhari_sync::account::account_join(&self.base, name, password, code)
            .unwrap()
            .0
    }

    pub fn request(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<&[u8]>,
    ) -> (u16, Vec<u8>) {
        let (status, _, bytes) = request_full(&self.agent, &self.base, method, path, auth, body);
        (status, bytes)
    }

    pub fn json(&self, method: &str, path: &str, auth: &str, body: Option<&Value>) -> (u16, Value) {
        let text = body.map(|body| body.to_string());
        let (status, bytes) =
            self.request(method, path, Some(auth), text.as_deref().map(str::as_bytes));
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&bytes)))
        };
        (status, value)
    }

    /// Everything the server printed so far.
    pub fn printed(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    /// Everything the server printed, once it has been stopped.
    pub fn printed_all(&mut self) -> String {
        self.stop();
        self.printed()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // A test failing already is not failed again here, and its server is stopped all the same.
        if std::thread::panicking() {
            if let Some(mut process) = self.process.take() {
                if let Err(error) = process.child.kill() {
                    eprintln!("stopping the test server: {error}");
                }
                if let Err(error) = process.child.wait() {
                    eprintln!("waiting for the test server: {error}");
                }
            }
            return;
        }
        self.stop();
    }
}

/// Every file under `dir`, relative and `/`-separated, sorted; SQLite's passing `-shm` and `-wal` left out.
pub fn tree(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = files_all(dir)
        .into_iter()
        .map(|path| {
            path.strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .filter(|path| !path.ends_with("-shm") && !path.ends_with("-wal"))
        .collect();
    found.sort();
    found
}

/// Every file under `dir`, with its path.
pub fn files_all(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(
                std::fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
        } else if path.exists() {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// Every file of a running server's data directory `dir`, to read; on Windows but its `lock`, which the server holds and Windows refuses to read (it holds nothing).
pub fn files_at_rest(dir: &Path) -> Vec<PathBuf> {
    let lock = dir.join("lock");
    files_all(dir)
        .into_iter()
        .filter(|path| !cfg!(windows) || *path != lock)
        .collect()
}

/// Whether `needle` appears anywhere in `haystack`.
pub fn bytes_contain(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}
