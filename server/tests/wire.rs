//! What the server is sent and what it keeps, read raw: two devices sync a collection with distinctive text, events and media through a recording forwarder, the server killed once in the middle of an upload; no byte the devices sent, and no file the server holds, carries the password, the account's key, an event's payload, a media file's name, or a file's plaintext.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shuhari_core::event::EventRevealButton;
use shuhari_core::history::Grade;
use shuhari_core::session::SessionNext;
use shuhari_core::store::StorePaths;
use shuhari_core::store_event::EventWire;
use shuhari_core::store_file::{FileKind, file_read, files_held};
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SESSION_START_MS, SessionScene, SyncDevice, sha256_hex,
};
use shuhari_sync::account::account_join;
use shuhari_sync::sync_round;
use support::{PASSWORD, Server, base64_encode, bytes_contain, files_at_rest};

/// A forwarder on a loopback port to the server at `target` (which may change, as the server starts again on another port), recording every byte a client sends; slowed, when asked, to a pace an upload can be caught at.
struct Forwarder {
    address: SocketAddr,
    target: Arc<Mutex<SocketAddr>>,
    sent: Arc<Mutex<Vec<u8>>>,
    slow: Arc<AtomicBool>,
}

/// Copies `from` to `to` until either ends, recording into `record` what passes.
fn copy(
    mut from: TcpStream,
    mut to: TcpStream,
    record: Option<Arc<Mutex<Vec<u8>>>>,
    slow: Arc<AtomicBool>,
) {
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        if let Some(record) = &record {
            record.lock().unwrap().extend_from_slice(&buffer[..read]);
            if slow.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if to.write_all(&buffer[..read]).is_err() {
            break;
        }
    }
    // Either end gone: the other is closed too, as a proxy would.
    for stream in [&from, &to] {
        if let Err(error) = stream.shutdown(Shutdown::Both) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotConnected, "{error}");
        }
    }
}

impl Forwarder {
    fn start(target: SocketAddr) -> Forwarder {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let forwarder = Forwarder {
            address: listener.local_addr().unwrap(),
            target: Arc::new(Mutex::new(target)),
            sent: Arc::new(Mutex::new(Vec::new())),
            slow: Arc::new(AtomicBool::new(false)),
        };
        let (target, sent, slow) = (
            Arc::clone(&forwarder.target),
            Arc::clone(&forwarder.sent),
            Arc::clone(&forwarder.slow),
        );
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let client = client.unwrap();
                let target = *target.lock().unwrap();
                // The server stopped: the client finds the connection closed, as it would without a forwarder.
                let Ok(server) = TcpStream::connect(target) else {
                    continue;
                };
                let (client_in, server_in) =
                    (client.try_clone().unwrap(), server.try_clone().unwrap());
                let (sent, slow_up, slow_down) =
                    (Arc::clone(&sent), Arc::clone(&slow), Arc::clone(&slow));
                std::thread::spawn(move || copy(client_in, server, Some(sent), slow_up));
                std::thread::spawn(move || copy(server_in, client, None, slow_down));
            }
        });
        forwarder
    }

    fn retarget(&self, server: &Server) {
        *self.target.lock().unwrap() = address_of(server);
    }

    fn sent_len(&self) -> usize {
        self.sent.lock().unwrap().len()
    }
}

fn address_of(server: &Server) -> SocketAddr {
    server
        .base
        .strip_prefix("http://")
        .unwrap()
        .parse()
        .unwrap()
}

const SOUND_NAME: &str = "zqxsoundname5521.mp3";
const PICTURE_NAME: &str = "zqxlargepicture9187.jpg";
const NOTE_MARKER: &str = "zqxNoteFrontMarker7731";
const PAYLOAD_MARKER: &str = "zqxPayloadMarker4410";
const PICTURE_MARKER: &str = "zqxLargePictureBytes";

fn sound_bytes() -> Vec<u8> {
    (0..40)
        .flat_map(|n| format!("zqxSoundBytes-{n:03}|").into_bytes())
        .collect()
}

/// Large enough to be caught in the middle of its upload at the forwarder's slowed pace.
fn picture_bytes() -> Vec<u8> {
    (0..300_000)
        .flat_map(|n| format!("{PICTURE_MARKER}-{n:07}|").into_bytes())
        .collect()
}

/// The texts that must never reach the server, by what they are: each with a few of its forms.
fn needles(plain: &[(&str, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    let mut needles = Vec::new();
    for (what, bytes) in plain {
        needles.push((what.to_string(), bytes.clone()));
        needles.push((
            format!("{what} (base64)"),
            base64_encode(bytes).into_bytes(),
        ));
        needles.push((format!("{what} (hex)"), hex::encode(bytes).into_bytes()));
    }
    needles
}

/// Windows of a file's bytes, at its start, middle and end: what a file sent in clear would show wherever it lay.
fn windows(what: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let len = 48.min(bytes.len());
    [0, (bytes.len() - len) / 2, bytes.len() - len]
        .into_iter()
        .map(|start| {
            (
                format!("{what} at {start}"),
                bytes[start..start + len].to_vec(),
            )
        })
        .collect()
}

fn assert_none_in(label: &str, haystack: &[u8], needles: &[(String, Vec<u8>)]) {
    for (what, needle) in needles {
        assert!(!bytes_contain(haystack, needle), "{label} holds {what}");
    }
}

/// Every file of the server's data directory, read raw.
fn assert_none_at_rest(server: &Server, needles: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut all = Vec::new();
    for path in files_at_rest(&server.data()) {
        let bytes = std::fs::read(&path).unwrap();
        assert_none_in(&path.display().to_string(), &bytes, needles);
        all.extend(bytes);
    }
    all
}

#[test]
fn neither_what_the_devices_send_nor_what_the_server_keeps_holds_anything_in_clear() {
    let mut fixture = AnkiFixture::review_deck().media_referenced();
    fixture.notes[0].fields = vec![
        format!("kitap {NOTE_MARKER}"),
        format!("book [sound:{SOUND_NAME}] <img src=\"{PICTURE_NAME}\">"),
    ];
    let scene = SessionScene::with_fixture(&fixture);
    scene.scene.media_files_put();
    scene.scene.media_put(SOUND_NAME, &sound_bytes());
    scene.scene.media_put(PICTURE_NAME, &picture_bytes());
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    let imported = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    let SessionNext::Presented(_) = a.session.review_next().unwrap() else {
        panic!("a card is up")
    };
    a.session.review_shown(1).unwrap();
    a.session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    a.session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    let crafted: Vec<(i64, EventWire)> = (1..=30)
        .map(|number| {
            (
                number,
                EventWire {
                    number,
                    event_id: format!("test-crafted-{number:04}"),
                    device_id: "test-crafted-device".to_string(),
                    format_version: 1,
                    time_ms: SESSION_START_MS - 3_600_000 + number,
                    utc_offset_minutes: 0,
                    kind: "test-crafted".to_string(),
                    payload: format!("{{\"test\":\"{PAYLOAD_MARKER}-{number}\"}}"),
                },
            )
        })
        .collect();
    a.session
        .events_merge(&crafted, &[], "mailbox-elsewhere", 30)
        .unwrap();
    let paths_a = StorePaths::new(&scene.scene.data);
    let snapshot = file_read(
        &paths_a,
        FileKind::Snapshot,
        &imported.summary.snapshot_sha256,
    )
    .unwrap();
    let manifest = file_read(
        &paths_a,
        FileKind::Manifest,
        &imported.media.manifest_sha256,
    )
    .unwrap();
    assert!(
        bytes_contain(&manifest, SOUND_NAME.as_bytes()),
        "the manifest names the media in clear on the device"
    );

    let mut server = Server::start();
    let code = server.user_add("owner");
    let forwarder = Forwarder::start(address_of(&server));
    let url = format!("http://{}", forwarder.address);
    let (config_a, _) = account_join(&url, "owner", PASSWORD, Some(&code)).unwrap();
    let mut plain: Vec<(&str, Vec<u8>)> = vec![
        ("the password", PASSWORD.as_bytes().to_vec()),
        (
            "user:password",
            b"owner:"
                .iter()
                .chain(PASSWORD.as_bytes())
                .copied()
                .collect(),
        ),
        ("the account's key", config_a.master_key.as_bytes().to_vec()),
        (
            "the account's key's bytes",
            hex::decode(config_a.master_key.as_str()).unwrap(),
        ),
        ("a note's text", NOTE_MARKER.as_bytes().to_vec()),
        ("an event's payload", PAYLOAD_MARKER.as_bytes().to_vec()),
        ("a media file's name", SOUND_NAME.as_bytes().to_vec()),
        (
            "another media file's name",
            PICTURE_NAME.as_bytes().to_vec(),
        ),
        ("a media file", sound_bytes()),
        ("a large media file", PICTURE_MARKER.as_bytes().to_vec()),
        ("the snapshot", snapshot.clone()),
        ("the manifest", manifest.clone()),
    ];
    plain.push((
        "user:password in base64 of a header",
        format!(
            "Basic {}",
            base64_encode(format!("owner:{PASSWORD}").as_bytes())
        )
        .into_bytes(),
    ));
    let mut needles = needles(&plain);
    needles.extend(windows("the snapshot", &snapshot));
    needles.extend(windows("the manifest", &manifest));
    needles.extend(windows("a large media file", &picture_bytes()));

    // The first round killed in the middle of the large file's upload, its body partly received.
    forwarder.slow.store(true, Ordering::SeqCst);
    let before = forwarder.sent_len();
    std::thread::scope(|scope| {
        let round = scope.spawn(|| sync_round(&mut config_a.remote().unwrap(), &mut a.session));
        let waited = Instant::now();
        while forwarder.sent_len() < before + (3 << 20) {
            assert!(
                waited.elapsed() < Duration::from_secs(120),
                "the upload never got going"
            );
            assert!(
                !round.is_finished(),
                "the round ended before the large file was halfway: {:?}",
                round
                    .join()
                    .map(|round| round.map(|round| round.pushed.files))
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        server.stop();
        assert!(
            round.join().unwrap().is_err(),
            "the server went in the middle of the round"
        );
    });
    forwarder.slow.store(false, Ordering::SeqCst);
    assert_none_at_rest(&server, &needles);

    // Started again; both devices sync everything through it.
    server.restart();
    forwarder.retarget(&server);
    let mut b = SyncDevice::open(
        &scene.scene.root.path().join("b"),
        SESSION_START_MS + 3_600_000,
        8,
    );
    let (config_b, _) = account_join(&url, "owner", PASSWORD, None).unwrap();
    for _ in 0..3 {
        for (config, device) in [(&config_a, &mut a), (&config_b, &mut b)] {
            let round = sync_round(&mut config.remote().unwrap(), &mut device.session).unwrap();
            assert_eq!((round.skipped_unreadable, round.skipped_newer), (0, 0));
        }
    }
    // It all crossed: the second device holds the crafted events and the media, from the server alone.
    let ids_b = b.fold_ids();
    assert!(
        crafted
            .iter()
            .all(|(_, event)| ids_b.contains(&event.event_id))
    );
    let paths_b = StorePaths::new(&scene.scene.root.path().join("b"));
    let media_b = files_held(&paths_b, FileKind::Media).unwrap();
    for bytes in [sound_bytes(), picture_bytes()] {
        let name = sha256_hex(&bytes);
        assert!(media_b.contains(&name), "{media_b:?}");
        assert_eq!(file_read(&paths_b, FileKind::Media, &name).unwrap(), bytes);
    }

    // The password changed through the forwarder too, and the second device signing in with the new one: neither password leaves a device either.
    const PASSWORD_NEW: &str = "test-wire-password-changed";
    let changed = shuhari_sync::account::account_password_change(&config_a, PASSWORD_NEW).unwrap();
    let (rejoined, _) = account_join(&url, "owner", PASSWORD_NEW, None).unwrap();
    assert_eq!(*rejoined.master_key, *changed.master_key);
    let new_needles = self::needles(&[
        ("the new password", PASSWORD_NEW.as_bytes().to_vec()),
        (
            "user:new password",
            format!("owner:{PASSWORD_NEW}").into_bytes(),
        ),
    ]);
    needles.extend(new_needles);
    // On the wire: the requests, headers and all.
    let sent = forwarder.sent.lock().unwrap().clone();
    for request in [
        &b"PUT /v1/account"[..],
        b"GET /v1/account",
        b"POST /v1/events",
        b"GET /v1/events",
        b"PUT /v1/blobs/",
        b"GET /v1/blobs/",
        b"PUT /v1/links/",
        b"GET /v1/salt",
        b"POST /v1/password",
        b"authorization: Basic",
    ] {
        assert!(
            bytes_contain(&sent.to_ascii_lowercase(), &request.to_ascii_lowercase()),
            "the capture holds {}",
            String::from_utf8_lossy(request)
        );
    }
    assert_none_in("the requests", &sent, &needles);
    // At rest: every file, the databases' journals and `tmp/` included.
    let at_rest = assert_none_at_rest(&server, &needles);
    assert!(
        bytes_contain(&at_rest, b"test-crafted-0001"),
        "event ids are kept in clear, and found by this search"
    );
    assert!(
        bytes_contain(
            &at_rest,
            shuhari_sync::protocol::protocol_secret_hash(&changed.auth).as_bytes()
        ),
        "the hash of `auth` is kept, and found"
    );
}
