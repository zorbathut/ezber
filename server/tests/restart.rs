//! The server binary stopped and started again, and restored from a copy of its data: devices syncing through it over HTTP lose nothing, at the cost of one whole exchange after each start.

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use shuhari_core::event::EventRevealButton;
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::store_event::EventWire;
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SESSION_START_MS, SessionScene, SyncDevice,
};
use shuhari_server::{ServerPaths, user_add};
use shuhari_sync::account::account_join;
use shuhari_sync::config::SyncConfig;
use shuhari_sync::{SyncRemote, SyncRound, sync_round};

const BINARY: &str = env!("CARGO_BIN_EXE_shuhari-server");
const HOUR_MS: i64 = 3_600_000;
const PASSWORD: &str = "test-password-of-the-restarts";

/// The server serving `data` on a loopback port; stopped (killed, as a crash would) when dropped.
struct Running {
    child: Child,
    base: String,
}

fn start(data: &Path) -> Running {
    let mut child = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(data)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let base = line
        .trim()
        .strip_prefix("shuhari-server: listening on ")
        .unwrap_or_else(|| panic!("{line:?}"))
        .to_string();
    Running { child, base }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Err(error) = self.child.kill() {
            eprintln!("stopping the test server: {error}");
        }
        if let Err(error) = self.child.wait() {
            eprintln!("waiting for the test server: {error}");
        }
    }
}

/// The settings of a device that joined the account, for the server at `server`'s address; each start listens on a port of its own, so the settings follow it.
fn at(config: &SyncConfig, server: &Running) -> SyncConfig {
    SyncConfig {
        server_url: server.base.clone(),
        ..config.clone()
    }
}

fn round(server: &Running, config: &SyncConfig, device: &mut SyncDevice) -> SyncRound {
    sync_round(
        &mut at(config, server).remote().unwrap(),
        &mut device.session,
    )
    .unwrap()
}

/// The event ids the server holds.
fn server_ids(server: &Running, config: &SyncConfig) -> Vec<String> {
    let mut remote = at(config, server).remote().unwrap();
    let mut ids = Vec::new();
    let mut after = 0;
    loop {
        let page = remote.events_after(after, 1000).unwrap();
        if page.is_empty() {
            return ids;
        }
        assert!(page.skipped.is_empty(), "every record opens");
        after = page.through;
        ids.extend(page.events.into_iter().map(|(_, event)| event.event_id));
    }
}

fn review(session: &mut Session) {
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
}

fn ids(device: &mut SyncDevice) -> BTreeSet<String> {
    device.fold_ids().into_iter().collect()
}

fn dir_copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            dir_copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A scene, a first device that imported, handed over and loaded a model, the server's data directory with the user added, and the server started on it with the account set up by that device: the device's settings. Every device joins once, so the password is stretched once each.
fn setup() -> (
    SessionScene,
    SyncDevice,
    std::path::PathBuf,
    Running,
    SyncConfig,
) {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    let data = scene.scene.root.path().join("server");
    let code = user_add(&ServerPaths::new(&data), "test-user").unwrap();
    let server = start(&data);
    let (config, _) = account_join(&server.base, "test-user", PASSWORD, Some(&code)).unwrap();
    (scene, a, data, server, config)
}

#[test]
fn a_server_started_again_loses_nothing_for_one_whole_exchange() {
    let (scene, mut a, data, server, config) = setup();
    let mut b = SyncDevice::open(
        &scene.scene.root.path().join("b"),
        SESSION_START_MS + HOUR_MS,
        8,
    );
    let (config_b, _) = account_join(&server.base, "test-user", PASSWORD, None).unwrap();
    round(&server, &config, &mut a);
    round(&server, &config_b, &mut b);
    review(&mut a.session);
    round(&server, &config, &mut a);
    drop(server);
    let server = start(&data);
    review(&mut b.session);
    // Under the new mailbox id each device sends everything it holds, and takes everything in.
    for (device, config) in [(&mut b, &config_b), (&mut a, &config)] {
        let held = device.session.store().events().unwrap().len();
        assert_eq!(round(&server, config, device).pushed.sent, held);
    }
    for _ in 0..2 {
        round(&server, &config, &mut a);
        round(&server, &config_b, &mut b);
    }
    let (ia, ib) = (ids(&mut a), ids(&mut b));
    assert_eq!(ia, ib);
    let held = server_ids(&server, &config);
    assert_eq!(
        held.len(),
        held.iter().collect::<BTreeSet<_>>().len(),
        "each event once"
    );
    assert_eq!(held.into_iter().collect::<BTreeSet<_>>(), ia);
}

#[test]
fn a_server_restored_from_an_older_copy_and_started_again_loses_nothing() {
    let (scene, mut a, data, server, config) = setup();
    let device = |name: &str, hours: i64, seed: u64| {
        SyncDevice::open(
            &scene.scene.root.path().join(name),
            SESSION_START_MS + hours * HOUR_MS,
            seed,
        )
    };
    let (mut b, mut c) = (device("b", 1, 8), device("c", 2, 9));
    let (config_b, _) = account_join(&server.base, "test-user", PASSWORD, None).unwrap();
    let (config_c, _) = account_join(&server.base, "test-user", PASSWORD, None).unwrap();
    for (device, config) in [(&mut a, &config), (&mut b, &config_b), (&mut c, &config_c)] {
        round(&server, config, device);
    }
    round(&server, &config, &mut a);
    // A copy of the data, taken with the server stopped.
    drop(server);
    let backup = scene.scene.root.path().join("server-backup");
    dir_copy(&data, &backup);
    // After it: the first device reviews and syncs; the second takes that in.
    let server = start(&data);
    for _ in 0..3 {
        review(&mut a.session);
    }
    round(&server, &config, &mut a);
    round(&server, &config_b, &mut b);
    drop(server);
    // Restored: stop, restore, start.
    std::fs::remove_dir_all(&data).unwrap();
    dir_copy(&backup, &data);
    let server = start(&data);
    review(&mut c.session);
    round(&server, &config_c, &mut c);
    for _ in 0..3 {
        for (device, config) in [(&mut a, &config), (&mut b, &config_b), (&mut c, &config_c)] {
            round(&server, config, device);
        }
    }
    let all: BTreeSet<String> = [&mut a, &mut b, &mut c].into_iter().flat_map(ids).collect();
    for device in [&mut a, &mut b, &mut c] {
        assert_eq!(ids(device), all, "every device holds every event");
    }
    assert_eq!(
        server_ids(&server, &config)
            .into_iter()
            .collect::<BTreeSet<_>>(),
        all,
        "and so does the server"
    );
}

/// What one whole exchange after a start costs with 20,000 events on both devices. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn measure_the_exchange_after_a_start_at_20000_events() {
    let (scene, mut a, data, server, config) = setup();
    let payload = format!("{{\"test\":\"{}\"}}", "x".repeat(600));
    let crafted: Vec<(i64, EventWire)> = (1..=20_000)
        .map(|number| {
            (
                number,
                EventWire {
                    number,
                    event_id: format!("crafted-{number:06}"),
                    device_id: "crafted-device".to_string(),
                    format_version: 1,
                    time_ms: SESSION_START_MS - HOUR_MS + number,
                    utc_offset_minutes: 0,
                    kind: "test-crafted".to_string(),
                    payload: payload.clone(),
                },
            )
        })
        .collect();
    a.session
        .events_merge(&crafted, &[], "mailbox-elsewhere", 20_000)
        .unwrap();
    let mut b = SyncDevice::open(
        &scene.scene.root.path().join("b"),
        SESSION_START_MS + HOUR_MS,
        8,
    );
    let (config_b, _) = account_join(&server.base, "test-user", PASSWORD, None).unwrap();
    let timed = |server: &Running, device: &mut SyncDevice, config: &SyncConfig, label: &str| {
        let started = std::time::Instant::now();
        let outcome = round(server, config, device);
        let received: usize = outcome
            .merged
            .iter()
            .map(|merged| merged.arrived.len())
            .sum();
        eprintln!(
            "{label}: {:.2} s, sent {}, received {received} new",
            started.elapsed().as_secs_f64(),
            outcome.pushed.sent
        );
    };
    timed(&server, &mut a, &config, "first device, first sync");
    timed(&server, &mut b, &config_b, "second device joining");
    drop(server);
    let server = start(&data);
    let started = std::time::Instant::now();
    timed(&server, &mut a, &config, "after a start, first device");
    timed(&server, &mut b, &config_b, "after a start, second device");
    eprintln!(
        "whole exchange after a start: {:.2} s",
        started.elapsed().as_secs_f64()
    );
}
