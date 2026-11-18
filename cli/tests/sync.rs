//! Two stores syncing through a real server on a loopback port, driven through `ezber-cli` as a user would: they end holding the same events in the same order, the files with them.

use std::path::Path;
use std::process::Command;

use ezber_core::event_ledger::events_fold_order;
use ezber_core::store::{StoreOpenMode, StorePaths};
use ezber_core::store_file::{FileKind, file_read, files_held};
use ezber_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, Scene, sha256_hex, store_open_mode,
};
use ezber_server::{ServerPaths, serve, user_add};

const CLI: &str = env!("CARGO_BIN_EXE_ezber-cli");

/// Runs `ezber-cli` with `args`; its standard output, or a failure with everything it printed.
fn cli(args: &[&str]) -> Result<String, String> {
    let output = Command::new(CLI).args(args).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    if output.status.success() {
        Ok(stdout)
    } else {
        assert!(!stderr.contains("panicked"), "{stderr}");
        Err(format!("{stdout}{stderr}"))
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// A server on a loopback port serving `dir`, for the rest of the test process; its base URL.
fn server_start(dir: &Path) -> String {
    let paths = ServerPaths::new(dir);
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        serve(
            paths,
            "127.0.0.1:0",
            ezber_server::ServerLimits::DEFAULT,
            std::sync::Arc::new(ezber_server::ServerStats::default()),
            move |address| sender.send(address).unwrap(),
        )
        .unwrap();
    });
    format!("http://{}", receiver.recv().unwrap())
}

/// The event ids of the store at `data` in fold order.
fn fold_ids(data: &Path) -> Vec<String> {
    let store = store_open_mode(data, StoreOpenMode::ReadOnly).unwrap();
    events_fold_order(&store.events().unwrap())
        .into_iter()
        .map(|event| event.event_id.clone())
        .collect()
}

#[test]
fn two_stores_sync_through_the_server_and_end_alike() {
    let root = tempfile::tempdir().unwrap();
    let server_dir = root.path().join("server");
    let base = server_start(&server_dir);
    // One user for both devices; the password in a file as an editor leaves it.
    user_add(
        &ServerPaths::new(&server_dir),
        "owner",
        "test-password with spaces",
    )
    .unwrap();
    let password_file = root.path().join("owner.password");
    std::fs::write(&password_file, "test-password with spaces\n").unwrap();
    // A collection whose cards reference a media file larger than the HTTP libraries' default limits.
    let scene = Scene::with_fixture(&AnkiFixture::review_deck().media_referenced());
    scene.media_files_put();
    let large: Vec<u8> = (0..12_000_000_u32).map(|n| (n % 251) as u8).collect();
    scene.media_put("house.jpg", &large);
    let a = root.path().join("desktop");
    let b = root.path().join("phone");
    let deck = FIXTURE_DECK_TURKISH.to_string();
    cli(&[
        "import",
        "--data-dir",
        text(&a),
        "--collection",
        text(&scene.collection),
    ])
    .unwrap();
    cli(&["handover", "--data-dir", text(&a), "--deck", &deck]).unwrap();
    cli(&[
        "sync-setup",
        "--data-dir",
        text(&a),
        "--server",
        &base,
        "--user",
        "owner",
        "--password-file",
        text(&password_file),
    ])
    .unwrap();
    let first = cli(&["sync", "--data-dir", text(&a)]).unwrap();
    assert!(first.contains("uploaded 5 files"), "{first}");
    // The phone joins with nothing: setting up creates its store.
    assert!(!b.exists());
    cli(&[
        "sync-setup",
        "--data-dir",
        text(&b),
        "--server",
        &format!("{base}/"),
        "--user",
        "owner",
        "--password-file",
        text(&password_file),
    ])
    .unwrap();
    // A file the cards reference gone from the server (a server restored without it, say): the phone goes without it, and says so.
    let paper = sha256_hex(b"paper");
    std::fs::remove_file(server_dir.join("users/owner/files/media").join(&paper)).unwrap();
    let joined = cli(&["sync", "--data-dir", text(&b)]).unwrap();
    assert!(
        joined.contains("media: 2 of 3 media files here (2 fetched now)")
            && joined.contains("1 not on the server yet"),
        "{joined}"
    );
    // The desktop's next sync uploads it again.
    let repaired = cli(&["sync", "--data-dir", text(&a)]).unwrap();
    assert!(repaired.contains("uploaded 1 files"), "{repaired}");
    // Each writes something, then both sync until neither has anything new.
    cli(&[
        "settings",
        "--data-dir",
        text(&b),
        "--refit-after-reviews",
        "7",
    ])
    .unwrap();
    cli(&[
        "settings",
        "--data-dir",
        text(&a),
        "--daily-target-minutes",
        "25",
    ])
    .unwrap();
    // Each merge writes a marker the other takes in on its next sync; a merge of markers only writes none, so this settles.
    for data in [&a, &b].repeat(3) {
        cli(&["sync", "--data-dir", text(data)]).unwrap();
    }
    assert_eq!(fold_ids(&a), fold_ids(&b));
    let (pa, pb) = (StorePaths::new(&a), StorePaths::new(&b));
    for kind in [FileKind::Snapshot, FileKind::Manifest] {
        assert_eq!(
            files_held(&pa, kind).unwrap(),
            files_held(&pb, kind).unwrap()
        );
    }
    assert_eq!(
        file_read(&pb, FileKind::Media, &sha256_hex(&large)).unwrap(),
        large
    );
    assert!(
        !files_held(&pb, FileKind::Media)
            .unwrap()
            .contains(&sha256_hex(b"never referenced"))
    );
    let status = |data: &Path| {
        let status = cli(&["status", "--data-dir", text(data)]).unwrap();
        // The parts of the status that come from the log and the files, not from where the store is.
        status
            .lines()
            .filter(|line| !line.contains(text(data)))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(status(&a), status(&b));
    let settings = cli(&["settings", "--data-dir", text(&b)]).unwrap();
    assert!(
        settings.contains("25") && settings.contains('7'),
        "{settings}"
    );
    assert_eq!(file_read(&pb, FileKind::Media, &paper).unwrap(), b"paper");
    // A new password set on the server (a device lost, say): the old one is refused, and said so.
    ezber_server::user_password(&ServerPaths::new(&server_dir), "owner", "test-password-new")
        .unwrap();
    let refused = cli(&["sync", "--data-dir", text(&b)]).unwrap_err();
    assert!(
        refused.contains("did not accept the user name and password"),
        "{refused}"
    );
}

#[test]
fn plain_http_to_another_machine_is_taken_with_a_warning() {
    let root = tempfile::tempdir().unwrap();
    let password = root.path().join("password");
    std::fs::write(&password, "test-password\n").unwrap();
    let data = root.path().join("data");
    // 192.0.2.1 is reserved for documentation; nothing here connects to it.
    let set_up = cli(&[
        "sync-setup",
        "--data-dir",
        text(&data),
        "--server",
        "http://192.0.2.1:8470",
        "--user",
        "owner",
        "--password-file",
        text(&password),
    ])
    .unwrap();
    assert!(set_up.contains("not encrypted"), "{set_up}");
    for (server, data) in [
        ("https://192.0.2.1", "https"),
        ("http://127.0.0.1:8470", "loopback"),
    ] {
        let data = root.path().join(data);
        let set_up = cli(&[
            "sync-setup",
            "--data-dir",
            text(&data),
            "--server",
            server,
            "--user",
            "owner",
            "--password-file",
            text(&password),
        ])
        .unwrap();
        assert!(!set_up.contains("not encrypted"), "{set_up}");
    }
}
