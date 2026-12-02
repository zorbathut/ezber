//! Two stores syncing through a real server on a loopback port, driven through `shuhari-cli` as a user would: the first sets the account up with its setup code, the second signs in; they end holding the same events in the same order, the files with them; a password changed on one is asked for again on the other.

use std::path::Path;
use std::process::Command;

use shuhari_core::event_ledger::events_fold_order;
use shuhari_core::store::{StoreOpenMode, StorePaths};
use shuhari_core::store_file::{FileKind, file_read, files_held};
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, Scene, sha256_hex, store_open_mode,
};
use shuhari_server::{ServerPaths, serve, user_add};
use shuhari_sync::crypt::{blob_id, blob_key_media, blob_seal};

const CLI: &str = env!("CARGO_BIN_EXE_shuhari-cli");

/// Runs `shuhari-cli` with `args`; its standard output, or a failure with everything it printed.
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
            shuhari_server::ServerLimits::DEFAULT,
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
    // One user for both devices, added on the server with a setup code; the password, chosen by the first device, in a file as an editor leaves it.
    let code = user_add(&ServerPaths::new(&server_dir), "owner").unwrap();
    let code_file = root.path().join("owner.code");
    std::fs::write(&code_file, format!("{}\n", code.to_uppercase())).unwrap();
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
    let set_up = cli(&[
        "sync-setup",
        "--data-dir",
        text(&a),
        "--server",
        &base,
        "--user",
        "owner",
        "--password-file",
        text(&password_file),
        "--setup-code-file",
        text(&code_file),
    ])
    .unwrap();
    assert!(set_up.contains("set the account up"), "{set_up}");
    assert!(!set_up.contains("not encrypted"), "{set_up}");
    let first = cli(&["sync", "--data-dir", text(&a)]).unwrap();
    assert!(first.contains("uploaded 5 files"), "{first}");
    // The phone joins with nothing: setting up creates its store.
    assert!(!b.exists());
    // A wrong password is refused, and so is the setup code once used; the right password signs in.
    let wrong = root.path().join("wrong.password");
    std::fs::write(&wrong, "test-password wrong").unwrap();
    let setup_b = |password: &Path, code: Option<&Path>| {
        let mut args = vec![
            "sync-setup".to_string(),
            "--data-dir".to_string(),
            text(&b).to_string(),
            "--server".to_string(),
            format!("{base}/"),
            "--user".to_string(),
            "owner".to_string(),
            "--password-file".to_string(),
            text(password).to_string(),
        ];
        if let Some(code) = code {
            args.extend(["--setup-code-file".to_string(), text(code).to_string()]);
        }
        cli(&args.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let refused = setup_b(&wrong, None).unwrap_err();
    assert!(
        refused.contains("did not take this user name and password"),
        "{refused}"
    );
    let refused = setup_b(&wrong, Some(&code_file)).unwrap_err();
    assert!(refused.contains("took neither the setup code"), "{refused}");
    assert!(!StorePaths::new(&b).dir.join("sync.json").exists());
    let signed_in = setup_b(&password_file, Some(&code_file)).unwrap();
    assert!(
        signed_in.contains("the setup code was not taken"),
        "{signed_in}"
    );
    let signed_in = setup_b(&password_file, None).unwrap();
    assert!(
        signed_in.contains("signed in to the account") && !signed_in.contains("setup code"),
        "{signed_in}"
    );
    // A file the cards reference gone from the server (a server restored without it, say): the phone goes without it, and says so.
    let paper = sha256_hex(b"paper");
    let paper_blob = blob_id(&blob_seal(&blob_key_media(b"paper"), b"paper".to_vec()));
    std::fs::remove_file(server_dir.join("blobs").join(&paper_blob)).unwrap();
    let joined = cli(&["sync", "--data-dir", text(&b)]).unwrap();
    assert!(
        joined.contains("media: 2 of 3 media files here (2 fetched now)")
            && joined.contains("1 not on the server;"),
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
    // A new password given on the desktop: the phone's next sync is refused and asks for it; given it, the phone syncs again with everything it had.
    let new_password = root.path().join("new.password");
    std::fs::write(&new_password, "test-password-new\n").unwrap();
    let changed = cli(&[
        "sync-password",
        "--data-dir",
        text(&a),
        "--new-password-file",
        text(&new_password),
    ])
    .unwrap();
    assert!(changed.contains("password changed"), "{changed}");
    cli(&["sync", "--data-dir", text(&a)]).unwrap();
    let refused = cli(&["sync", "--data-dir", text(&b)]).unwrap_err();
    assert!(refused.contains("Enter the password again"), "{refused}");
    setup_b(&new_password, None).unwrap();
    cli(&["sync", "--data-dir", text(&b)]).unwrap();
    assert_eq!(fold_ids(&a), fold_ids(&b));
    // A new password shorter than a password must be is refused before anything is sent.
    let short = root.path().join("short.password");
    std::fs::write(&short, "short").unwrap();
    let refused = cli(&[
        "sync-password",
        "--data-dir",
        text(&a),
        "--new-password-file",
        text(&short),
    ])
    .unwrap_err();
    assert!(refused.contains("at least 12 characters"), "{refused}");
    cli(&["sync", "--data-dir", text(&a)]).unwrap();
}

/// Setting up over plain HTTP to another machine warns before anything is sent; to this machine it does not (above). 192.0.2.1 is reserved for documentation: the connection to it never completes, so the command is stopped once it has warned.
#[test]
fn plain_http_to_another_machine_is_warned_of_before_anything_is_sent() {
    use std::io::BufRead;
    let root = tempfile::tempdir().unwrap();
    let password = root.path().join("password");
    std::fs::write(&password, "test-password\n").unwrap();
    let data = root.path().join("data");
    let mut child = Command::new(CLI)
        .args([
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
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(line.contains("not encrypted"), "{line}");
}
