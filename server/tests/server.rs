//! The server binary on a loopback port: every endpoint behind a user's name and password, kinds and names checked before any path is built, bodies limited, files checked against their names, events numbered in arrival order without a gap and given back exactly as sent.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use ezber_core::store::StorePaths;
use ezber_core::store_file::{FileKind, file_read};
use ezber_core::test_support::{MEDIA_HOUSE, Scene, sha256_hex, store_open};
use serde_json::{Value, json};

const BINARY: &str = env!("CARGO_BIN_EXE_ezber-server");

/// A server serving a temporary directory, its output collected; stopped when dropped.
struct Server {
    child: Child,
    base: String,
    dir: tempfile::TempDir,
    output: Arc<Mutex<Vec<u8>>>,
    agent: ureq::Agent,
}

fn command(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut all: Vec<&str> = args.to_vec();
    let dir_text = dir.to_str().unwrap();
    all.extend(["--data-dir", dir_text]);
    Command::new(BINARY).args(&all).output().unwrap()
}

impl Server {
    fn start() -> Server {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new(BINARY)
            .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
            .arg(dir.path().join("data"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let base = line
            .trim()
            .strip_prefix("ezber-server: listening on ")
            .unwrap_or_else(|| panic!("{line:?}"))
            .to_string();
        let output = Arc::new(Mutex::new(line.into_bytes()));
        let stderr = child.stderr.take().unwrap();
        for mut source in [Box::new(stdout) as Box<dyn Read + Send>, Box::new(stderr)] {
            let output = Arc::clone(&output);
            std::thread::spawn(move || {
                let mut buffer = Vec::new();
                source.read_to_end(&mut buffer).unwrap();
                output.lock().unwrap().extend(buffer);
            });
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        Server {
            child,
            base,
            dir,
            output,
            agent,
        }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// Adds the user `name` with the password `password_of(name)`; the `Authorization` header for them.
    fn user_add(&self, name: &str) -> String {
        let file = self.dir.path().join(format!("{name}.password"));
        std::fs::write(&file, format!("{}\n", password_of(name))).unwrap();
        let output = command(
            &self.data(),
            &[
                "user",
                "add",
                name,
                "--password-file",
                file.to_str().unwrap(),
            ],
        );
        assert!(output.status.success(), "{output:?}");
        basic(name, &password_of(name))
    }

    /// Sends a request; its status and body.
    fn request(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<&[u8]>,
    ) -> (u16, Vec<u8>) {
        let url = format!("{}{path}", self.base);
        let request = ureq::http::Request::builder().method(method).uri(&url);
        let request = match auth {
            Some(auth) => request.header("Authorization", auth),
            None => request,
        };
        let mut response = match body {
            Some(body) => self.agent.run(request.body(body.to_vec()).unwrap()),
            None => self.agent.run(request.body(()).unwrap()),
        }
        .unwrap();
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(1 << 30)
            .read_to_vec()
            .unwrap();
        (status, bytes)
    }

    fn json(&self, method: &str, path: &str, auth: &str, body: Option<&Value>) -> (u16, Value) {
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
    fn printed(&mut self) -> String {
        let printed = self.printed_all();
        assert_eq!(
            printed.lines().count(),
            1,
            "only where it listens: {printed}"
        );
        printed
    }

    /// Everything the server printed, once it has ended.
    fn printed_all(&mut self) -> String {
        if self.child.try_wait().unwrap().is_none() {
            self.child.kill().unwrap();
            self.child.wait().unwrap();
            // The readers end when the pipes close.
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Already ended when `printed` was called.
        if let Err(error) = self.child.kill() {
            eprintln!("stopping the test server: {error}");
        }
        if let Err(error) = self.child.wait() {
            eprintln!("waiting for the test server: {error}");
        }
    }
}

/// The test password of the user `name`.
fn password_of(name: &str) -> String {
    format!("test-password for {name} with spaces: and a colon")
}

/// An HTTP Basic `Authorization` header.
fn basic(name: &str, password: &str) -> String {
    use base64::Engine;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{name}:{password}"))
    )
}

fn event(id: &str, number: i64, payload: &str) -> Value {
    json!({
        "event_id": id,
        "device_id": "test-device",
        "format_version": 1,
        "time_ms": 1_800_000_000_000_i64 + number,
        "utc_offset_minutes": 60,
        "kind": "review",
        "number": number,
        "payload": payload,
    })
}

/// Every route, with a body where it takes one.
fn routes(name: &str) -> Vec<(&'static str, String, Option<Vec<u8>>)> {
    vec![
        ("GET", "/v1/info".to_string(), None),
        ("GET", "/v1/events?after=0".to_string(), None),
        ("POST", "/v1/events".to_string(), Some(b"[]".to_vec())),
        ("GET", "/v1/files/media".to_string(), None),
        ("GET", format!("/v1/files/media/{name}"), None),
        ("HEAD", format!("/v1/files/media/{name}"), None),
        (
            "PUT",
            format!("/v1/files/media/{name}"),
            Some(b"x".to_vec()),
        ),
    ]
}

#[test]
fn every_endpoint_refuses_a_request_without_credentials_it_knows() {
    let mut server = Server::start();
    let phone = server.user_add("phone");
    let other = server.user_add("desktop");
    let name = sha256_hex(b"x");
    // Every refusal reads alike: an unknown user's as a wrong password's.
    let unauthorized = |server: &Server, header: Option<&str>, label: &str| {
        for (method, path, body) in routes(&name) {
            let (status, bytes) = server.request(method, &path, header, body.as_deref());
            assert_eq!(status, 401, "{label}: {method} {path}");
            if method != "HEAD" {
                assert_eq!(
                    serde_json::from_slice::<Value>(&bytes).unwrap(),
                    json!({"error": "unauthorized"}),
                    "{label}: nothing more is said"
                );
            }
        }
    };
    unauthorized(&server, None, "no credentials");
    unauthorized(&server, Some("Bearer phone"), "not Basic");
    unauthorized(&server, Some("Basic !!!"), "not base64");
    // Guessed at under another name: enough failures lock a user's credentials for a while.
    server.user_add("guessed");
    unauthorized(&server, Some(&basic("guessed", "wrong")), "wrong password");
    unauthorized(&server, Some(&basic("nobody", "wrong")), "unknown user");
    unauthorized(
        &server,
        Some(&basic("Phone", &password_of("phone"))),
        "a name in capitals is another name",
    );
    for (method, path, body) in routes(&name) {
        let (status, _) = server.request(method, &path, Some(&phone), body.as_deref());
        assert!(status != 401, "{method} {path}: {status}");
    }
    // A new password, set by another process while the server runs: the old is refused at once, the new works.
    let file = server.dir.path().join("new.password");
    std::fs::write(&file, "test-new-password\n").unwrap();
    let output = command(
        &server.data(),
        &[
            "user",
            "password",
            "phone",
            "--password-file",
            file.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let renewed = basic("phone", "test-new-password");
    assert_eq!(
        server.request("GET", "/v1/info", Some(&renewed), None).0,
        200
    );
    unauthorized(&server, Some(&phone), "old password");
    assert_eq!(
        server.request("GET", "/v1/info", Some(&renewed), None).0,
        200,
        "a device with the new password is not locked out by one still trying the old"
    );
    // Removed: refused at once; another user still works.
    let output = command(&server.data(), &["user", "remove", "phone"]);
    assert!(output.status.success(), "{output:?}");
    unauthorized(&server, Some(&renewed), "removed user");
    assert_eq!(server.request("GET", "/v1/info", Some(&other), None).0, 200);
    // It reports the many refusals, by name only.
    let printed = server.printed_all();
    for secret in [
        password_of("phone"),
        "test-new-password".to_string(),
        phone.clone(),
    ] {
        assert!(!printed.contains(&secret), "{printed}");
    }
}

#[test]
fn a_password_is_kept_only_as_its_slow_hash() {
    let server = Server::start();
    let phone = server.user_add("phone");
    assert_eq!(server.request("GET", "/v1/info", Some(&phone), None).0, 200);
    assert!(
        !command(
            &server.data(),
            &["user", "add", "phone", "--password-file", "/dev/null"]
        )
        .status
        .success(),
        "one user a name"
    );
    for bad in ["Phone", "a b", "a:b", "", &"x".repeat(33), "../x"] {
        let file = server.dir.path().join("bad.password");
        std::fs::write(&file, "test-password\n").unwrap();
        let output = command(
            &server.data(),
            &[
                "user",
                "add",
                bad,
                "--password-file",
                file.to_str().unwrap(),
            ],
        );
        assert!(!output.status.success(), "{bad:?}");
    }
    let encoded = phone.strip_prefix("Basic ").unwrap().to_string();
    let mut files = vec![server.data()];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(
                std::fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        for text in [
            password_of("phone"),
            encoded.clone(),
            "test-password".to_string(),
        ] {
            assert!(
                !bytes
                    .windows(text.len())
                    .any(|window| window == text.as_bytes()),
                "{} holds the password",
                path.display()
            );
        }
    }
    let db = rusqlite::Connection::open(server.data().join("server.db")).unwrap();
    let phc: String = db
        .query_row(
            "SELECT password_phc FROM user WHERE name = 'phone'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(phc.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{phc}");
}

#[test]
fn each_user_has_a_mailbox_and_files_of_their_own() {
    let server = Server::start();
    let (one, two) = (server.user_add("one"), server.user_add("two"));
    server.json(
        "POST",
        "/v1/events",
        &one,
        Some(&json!([event("test-a", 1, "{}")])),
    );
    let name = sha256_hex(b"one's file");
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/files/media/{name}"),
                Some(&one),
                Some(b"one's file")
            )
            .0,
        201
    );
    assert_eq!(server.json("GET", "/v1/info", &two, None).1["through"], 0);
    assert_eq!(
        server.json("GET", "/v1/events?after=0", &two, None).1,
        json!([])
    );
    assert_eq!(
        server.json("GET", "/v1/files/media", &two, None).1,
        json!([])
    );
    assert_eq!(
        server
            .request("GET", &format!("/v1/files/media/{name}"), Some(&two), None)
            .0,
        404
    );
    // The same event id in another's mailbox, with other content: theirs to hold.
    let (status, _) = server.json(
        "POST",
        "/v1/events",
        &two,
        Some(&json!([event("test-a", 1, "{\"other\":1}")])),
    );
    assert_eq!(status, 200);
    let (_, one_info) = server.json("GET", "/v1/info", &one, None);
    let (_, two_info) = server.json("GET", "/v1/info", &two, None);
    assert_eq!(
        (one_info["through"].clone(), two_info["through"].clone()),
        (json!(1), json!(1))
    );
    assert_ne!(one_info["mailbox_id"], two_info["mailbox_id"]);
    assert_eq!(
        server.json("GET", "/v1/files/media", &one, None).1,
        json!([name])
    );
}

#[test]
fn kinds_and_names_are_checked_before_any_path_is_built() {
    let server = Server::start();
    let auth = server.user_add("phone");
    let valid = sha256_hex(b"x");
    let cases = [
        format!("/v1/files/snapshots/{valid}"),
        format!("/v1/files/Media/{valid}"),
        format!("/v1/files/media/{}", valid.to_uppercase()),
        format!("/v1/files/media/{}", &valid[1..]),
        format!("/v1/files/media/{valid}0"),
        "/v1/files/media/..%2F..%2Fserver.db".to_string(),
        "/v1/files/media/..%2Fserver.db".to_string(),
        "/v1/files/media/../../server.db".to_string(),
        format!("/v1/files/media/{}%2F..", &valid[3..]),
        "/v1/files/..%2Fmedia".to_string(),
        "/v1/files/tmp".to_string(),
    ];
    let before = tree(&server.data());
    for path in &cases {
        for method in ["GET", "HEAD", "PUT"] {
            let (status, bytes) = server.request(
                method,
                path,
                Some(&auth),
                (method == "PUT").then_some(&b"x"[..]),
            );
            assert!(
                status == 400 || status == 404 || status == 405,
                "{method} {path}: {status}"
            );
            assert!(
                !String::from_utf8_lossy(&bytes).contains("SQLite"),
                "{method} {path}"
            );
        }
    }
    assert_eq!(tree(&server.data()), before, "nothing written");
}

/// Every file under `dir`, relative.
fn tree(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(
                std::fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
        } else if !path.to_string_lossy().ends_with("-shm")
            && !path.to_string_lossy().ends_with("-wal")
        {
            found.push(
                path.strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    found.sort();
    found
}

#[test]
fn files_are_taken_only_when_they_are_what_their_names_name_and_given_back_as_taken() {
    let server = Server::start();
    let auth = server.user_add("phone");
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let imported = store.anki_import(&scene.collection).unwrap();
    let paths = StorePaths::new(&scene.data);
    let files = [
        (FileKind::Snapshot, imported.summary.snapshot_sha256.clone()),
        (FileKind::Manifest, imported.media.manifest_sha256.clone()),
        (FileKind::Media, sha256_hex(MEDIA_HOUSE)),
    ];
    for (kind, name) in &files {
        let bytes = file_read(&paths, *kind, name).unwrap();
        let path = format!("/v1/files/{}/{name}", kind.word());
        assert_eq!(server.request("GET", &path, Some(&auth), None).0, 404);
        assert_eq!(server.request("HEAD", &path, Some(&auth), None).0, 404);
        let mut corrupt = bytes.clone();
        let middle = corrupt.len() / 2;
        corrupt[middle] ^= 1;
        for refused in [corrupt, bytes[..bytes.len() / 2].to_vec(), Vec::new()] {
            assert_eq!(
                server.request("PUT", &path, Some(&auth), Some(&refused)).0,
                422,
                "{kind:?}"
            );
        }
        assert_eq!(
            server.request("PUT", &path, Some(&auth), Some(&bytes)).0,
            201
        );
        assert_eq!(
            server.request("PUT", &path, Some(&auth), Some(&bytes)).0,
            204,
            "held: left as it is"
        );
        assert_eq!(
            server.request("PUT", &path, Some(&auth), Some(b"other")).0,
            204
        );
        assert_eq!(
            server.request("GET", &path, Some(&auth), None),
            (200, bytes.clone())
        );
        let (status, body) = server.request("HEAD", &path, Some(&auth), None);
        assert_eq!((status, body.len()), (200, 0));
        let (status, listed) =
            server.json("GET", &format!("/v1/files/{}", kind.word()), &auth, None);
        assert_eq!((status, listed), (200, json!([name])));
    }
    assert!(
        tree(&server.data().join("tmp")).is_empty(),
        "nothing left in tmp"
    );
}

#[test]
fn bodies_larger_than_their_limits_are_refused() {
    let server = Server::start();
    let auth = server.user_add("phone");
    let events = vec![b' '; ezber_sync::protocol::PROTOCOL_EVENTS_BODY_MAX + 1];
    assert_eq!(
        server
            .request("POST", "/v1/events", Some(&auth), Some(&events))
            .0,
        413
    );
    let manifest = vec![b' '; ezber_core::store_file::FILE_MANIFEST_SIZE_MAX as usize + 1];
    let name = sha256_hex(&manifest);
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/files/manifest/{name}"),
                Some(&auth),
                Some(&manifest)
            )
            .0,
        413
    );
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 0);
    assert_eq!(
        server.json("GET", "/v1/files/manifest", &auth, None).1,
        json!([])
    );
}

#[test]
fn events_come_back_numbered_in_arrival_order_with_their_payload_text_exactly_as_sent() {
    let mut server = Server::start();
    let auth = server.user_add("phone");
    let odd = "{ \"grade\" :3,\n\t\"grade\":4 , \"note\":\"test-marker \\u00e9\\ud83d\\ude00 \\\"q\\\" \\/ \\ud800\" ,\"n\":1.50e3}";
    let first = vec![event("test-a", 1, "{}"), event("test-b", 2, odd)];
    let (status, appended) = server.json("POST", "/v1/events", &auth, Some(&json!(first)));
    assert_eq!((status, appended), (200, json!({"appended": 2})));
    let (_, got) = server.json("GET", "/v1/events?after=0", &auth, None);
    assert_eq!(
        got,
        json!([{"mailbox_number": 1, "event": first[0]}, {"mailbox_number": 2, "event": first[1]}])
    );
    assert_eq!(
        got[1]["event"]["payload"].as_str().unwrap(),
        odd,
        "byte for byte"
    );
    // Sent again: passed over.
    let (status, appended) = server.json("POST", "/v1/events", &auth, Some(&json!(first)));
    assert_eq!((status, appended), (200, json!({"appended": 0})));
    // One new and one held with other content: refused whole, naming the event, no number given away.
    let mut altered = first[1].clone();
    altered["payload"] = json!(odd.replacen("3", "2", 1));
    let (status, refused) = server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([event("test-c", 3, "{}"), altered])),
    );
    assert_eq!(status, 409);
    assert_eq!(refused["event_id"], "test-b");
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 2);
    // The same event twice in one batch, and a new one: numbered on from 3.
    let later = vec![
        event("test-c", 3, "{}"),
        event("test-c", 3, "{}"),
        event("test-d", 4, "{}"),
    ];
    let (_, appended) = server.json("POST", "/v1/events", &auth, Some(&json!(later)));
    assert_eq!(appended, json!({"appended": 2}));
    let (_, got) = server.json("GET", "/v1/events?after=1&limit=2", &auth, None);
    let numbers: Vec<i64> = got
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["mailbox_number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, [2, 3]);
    let (_, got) = server.json("GET", "/v1/events?after=3", &auth, None);
    assert_eq!(got[0]["event"]["event_id"], "test-d");
    assert_eq!(got[0]["mailbox_number"], 4);
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 4);
    // A payload no store can hold: refused whole, naming the event, nothing appended.
    for payload in ["[]", "\"text\"", "not json", ""] {
        let (status, refused) = server.json(
            "POST",
            "/v1/events",
            &auth,
            Some(&json!([
                event("test-e", 5, "{}"),
                event("test-bad", 6, payload)
            ])),
        );
        assert_eq!(status, 400, "{payload:?}");
        assert_eq!(refused["event_id"], "test-bad");
    }
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 4);
    // Whitespace around the payload is the writer's text, and kept.
    let padded = " \n {\"a\": 1}\t ";
    server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([event("test-padded", 5, padded)])),
    );
    let (_, got) = server.json("GET", "/v1/events?after=4", &auth, None);
    assert_eq!(got[0]["event"]["payload"].as_str().unwrap(), padded);
    // Not a list of events.
    assert_eq!(
        server
            .request(
                "POST",
                "/v1/events",
                Some(&auth),
                Some(b"[{\"event_id\": 1}]")
            )
            .0,
        400
    );
    let printed = server.printed();
    assert!(!printed.contains("test-marker"), "{printed}");
}

#[test]
fn the_server_tells_its_time() {
    let server = Server::start();
    let auth = server.user_add("phone");
    let (_, info) = server.json("GET", "/v1/info", &auth, None);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!((info["time_ms"].as_i64().unwrap() - now).abs() < 60_000);
    assert_eq!(info["through"], 0);
}

#[test]
fn the_data_directory_is_private_and_served_by_one_server_at_a_time() {
    let server = Server::start();
    server.user_add("phone");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&server.data()), 0o700);
        // One made open to others is closed again.
        std::fs::set_permissions(server.data(), std::fs::Permissions::from_mode(0o755)).unwrap();
        server.user_add("desktop");
        assert_eq!(mode(&server.data()), 0o700);
    }
    let mut second = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(server.data())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A second server that started serving would never end: it is given a while, then stopped and the test failed.
    let waited = std::time::Instant::now();
    let status = loop {
        if let Some(status) = second.try_wait().unwrap() {
            break status;
        }
        if waited.elapsed() > std::time::Duration::from_secs(10) {
            second.kill().unwrap();
            second.wait().unwrap();
            panic!("a second server started on the same data directory");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(!status.success());
    let mut said = String::new();
    second
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(said.contains("another ezber-server"), "{said}");
    assert_eq!(
        server.request("GET", "/v1/info", Some("x"), None).0,
        401,
        "the first still serves"
    );
}

#[test]
fn every_failure_carries_the_protocol_s_error_body() {
    let server = Server::start();
    let auth = server.user_add("phone");
    for (method, path, status) in [
        ("GET", "/v1/nothing", 404),
        ("GET", "/", 404),
        ("PATCH", "/v1/info", 405),
        ("DELETE", "/v1/events", 405),
        ("GET", "/v1/events?after=x", 400),
        ("GET", "/v1/events?unknown=1", 400),
        ("GET", "/v1/files/media/%FF", 400),
    ] {
        let (got, bytes) = server.request(method, path, Some(&auth), None);
        assert_eq!(got, status, "{method} {path}");
        let body: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| panic!("{method} {path}: {}", String::from_utf8_lossy(&bytes)));
        assert!(body["error"].is_string(), "{method} {path}: {body}");
    }
}

#[test]
fn head_gives_a_file_s_size_and_a_page_of_events_is_limited_in_bytes() {
    let server = Server::start();
    let auth = server.user_add("phone");
    let name = sha256_hex(b"twelve bytes");
    let path = format!("/v1/files/media/{name}");
    assert_eq!(
        server
            .request("PUT", &path, Some(&auth), Some(b"twelve bytes"))
            .0,
        201
    );
    let response = server
        .agent
        .head(format!("{}{path}", server.base))
        .header("Authorization", &auth)
        .call()
        .unwrap();
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(response.headers()["content-length"], "12");
    // Three events of 5 MiB of payload each: a page gives one at a time.
    let large = format!("{{\"x\":\"{}\"}}", "x".repeat(5 << 20));
    for number in 1..=3 {
        let (status, _) = server.json(
            "POST",
            "/v1/events",
            &auth,
            Some(&json!([event(
                &format!("test-large-{number}"),
                number,
                &large
            )])),
        );
        assert_eq!(status, 200);
    }
    for after in 0..3 {
        let (_, got) = server.json("GET", &format!("/v1/events?after={after}"), &auth, None);
        assert_eq!(got.as_array().unwrap().len(), 1, "after {after}");
    }
}

#[test]
fn a_user_removed_and_added_again_by_another_process_has_only_the_new_password() {
    let server = Server::start();
    let old = server.user_add("phone");
    assert_eq!(server.request("GET", "/v1/info", Some(&old), None).0, 200);
    let output = command(&server.data(), &["user", "remove", "phone"]);
    assert!(output.status.success(), "{output:?}");
    let file = server.dir.path().join("again.password");
    std::fs::write(&file, "test-password-added-again\n").unwrap();
    let output = command(
        &server.data(),
        &[
            "user",
            "add",
            "phone",
            "--password-file",
            file.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(server.request("GET", "/v1/info", Some(&old), None).0, 401);
    let new = basic("phone", "test-password-added-again");
    assert_eq!(server.request("GET", "/v1/info", Some(&new), None).0, 200);
}

#[test]
fn a_password_is_long_and_one_line() {
    let server = Server::start();
    for (password, label) in [
        ("short-pass\n", "11 characters"),
        ("first line\nsecond line\n", "two lines"),
        ("\n", "empty"),
    ] {
        let file = server.dir.path().join("rule.password");
        std::fs::write(&file, password).unwrap();
        let output = command(
            &server.data(),
            &[
                "user",
                "add",
                "phone",
                "--password-file",
                file.to_str().unwrap(),
            ],
        );
        assert!(!output.status.success(), "{label}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.contains("ezber-server:") && !said.contains("panicked"),
            "{label}: {said}"
        );
    }
    let file = server.dir.path().join("rule.password");
    std::fs::write(&file, "twelve chars\r\n").unwrap();
    let output = command(
        &server.data(),
        &[
            "user",
            "add",
            "phone",
            "--password-file",
            file.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        server
            .request(
                "GET",
                "/v1/info",
                Some(&basic("phone", "twelve chars")),
                None
            )
            .0,
        200
    );
    // From standard input, as from a file.
    let mut child = Command::new(BINARY)
        .args(["user", "password", "phone", "--data-dir"])
        .arg(server.data())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"from standard input\n")
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(
        server
            .request(
                "GET",
                "/v1/info",
                Some(&basic("phone", "from standard input")),
                None
            )
            .0,
        200
    );
}

/// Refused sign-ins past a threshold are reported, once a minute per name, by name only.
#[test]
fn many_refused_sign_ins_are_reported_by_name_only() {
    let mut server = Server::start();
    server.user_add("phone");
    for attempt in 0..ezber_server::SERVER_REFUSED_REPORTED_FROM + 3 {
        let wrong = basic("phone", &format!("test-guess-{attempt}"));
        assert_eq!(server.request("GET", "/v1/info", Some(&wrong), None).0, 401);
    }
    let printed = server.printed_all();
    let reports: Vec<&str> = printed
        .lines()
        .filter(|line| line.contains("refused sign-ins"))
        .collect();
    assert_eq!(reports.len(), 1, "{printed}");
    assert!(reports[0].contains("'phone'"), "{printed}");
    assert!(!printed.contains("test-guess"), "{printed}");
}

/// The table's own CHECK refuses a payload no store can hold, whatever the requests' guard lets through.
#[test]
fn a_mailbox_refuses_a_payload_no_store_can_hold_on_its_own() {
    let server = Server::start();
    let auth = server.user_add("phone");
    server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([event("test-a", 1, "{}")])),
    );
    let mailbox = rusqlite::Connection::open(server.data().join("users/phone/mailbox.db")).unwrap();
    let insert = |payload: &str| {
        mailbox.execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, writer_number, payload) VALUES (?1, 'test-device', 1, 0, 0, 'review', 1, ?2)",
            rusqlite::params![format!("test-{payload}"), payload],
        )
    };
    for payload in ["[]", "\"text\"", "not json"] {
        assert!(insert(payload).is_err(), "{payload:?}");
    }
    insert(" {\"a\": 1} ").unwrap();
}

/// Starting clears the server's own leftovers in `tmp/`, and nothing else there.
#[test]
fn a_start_clears_only_the_server_s_own_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let tmp = data.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("ezber-server-tmp-left-by-a-crash"), b"x").unwrap();
    std::fs::write(tmp.join("someone-else-s"), b"x").unwrap();
    let mut child = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(&data)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(line.contains("listening"), "{line}");
    assert_eq!(tree(&tmp), ["someone-else-s"]);
}

/// Two devices uploading the same file at once: both succeed, one storing it, the other finding it stored.
#[test]
fn the_same_file_uploaded_twice_at_once_succeeds_for_both() {
    let server = std::sync::Arc::new(Server::start());
    let auth = server.user_add("phone");
    for round in 0..5u8 {
        let bytes: Vec<u8> = (0..2_000_000u32).map(|n| (n % 251) as u8 ^ round).collect();
        let path = format!("/v1/files/media/{}", sha256_hex(&bytes));
        let uploads: Vec<_> = (0..2)
            .map(|_| {
                let (server, auth, path, bytes) = (
                    std::sync::Arc::clone(&server),
                    auth.clone(),
                    path.clone(),
                    bytes.clone(),
                );
                std::thread::spawn(move || {
                    server.request("PUT", &path, Some(&auth), Some(&bytes)).0
                })
            })
            .collect();
        let mut statuses: Vec<u16> = uploads
            .into_iter()
            .map(|upload| upload.join().unwrap())
            .collect();
        statuses.sort();
        assert!(
            statuses == [201, 204] || statuses == [201, 201],
            "{statuses:?}"
        );
    }
}

#[test]
fn what_the_server_writes_is_its_owner_s_alone() {
    let server = Server::start();
    let auth = server.user_add("phone");
    server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([event("test-a", 1, "{}")])),
    );
    let name = sha256_hex(b"a file");
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/files/media/{name}"),
                Some(&auth),
                Some(b"a file")
            )
            .0,
        201
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut pending = vec![server.data()];
        let mut seen = 0;
        while let Some(path) = pending.pop() {
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode & 0o077, 0, "{} is {mode:o}", path.display());
            seen += 1;
            if path.is_dir() {
                pending.extend(
                    std::fs::read_dir(&path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
            }
        }
        assert!(seen >= 8, "{seen}");
    }
}
