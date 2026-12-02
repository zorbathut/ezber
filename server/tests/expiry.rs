//! Blobs dated by the day of their last use, and deleted at a start once unused for long before the newest use; never while the server runs, and sent again by the next round of a device that needs them.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SESSION_START_MS, SessionScene, SyncDevice,
};
use shuhari_server::SERVER_BLOB_UNUSED_MAX_DAYS;
use shuhari_sync::crypt::blob_id;
use shuhari_sync::sync_round;
use support::{PASSWORD, Server, basic, tree};

const DAY: Duration = Duration::from_secs(86_400);

fn today() -> SystemTime {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    UNIX_EPOCH + Duration::from_secs(now - now % 86_400)
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

fn modified_set(path: &Path, time: SystemTime) {
    // Opened for writing, as Windows asks to set a file's times.
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

/// Puts a blob of `bytes`; its id.
fn put(server: &Server, auth: &str, bytes: &[u8]) -> String {
    let id = blob_id(bytes);
    assert_eq!(
        server
            .request("PUT", &format!("/v1/blobs/{id}"), Some(auth), Some(bytes))
            .0,
        201
    );
    id
}

#[test]
fn a_blob_is_dated_by_the_day_of_its_last_use_and_never_back() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    let blob = |id: &str| server.data().join("blobs").join(id);
    let today = today();
    let today = || today;
    let created = put(&server, &auth, b"test created");
    assert_eq!(modified(&blob(&created)), today(), "a day, not a moment");
    // Used later today, or with a time ahead of today's midnight: kept exactly.
    let ahead = today() + Duration::from_secs(5);
    modified_set(&blob(&created), ahead);
    assert_eq!(
        server
            .request("GET", &format!("/v1/blobs/{created}"), Some(&auth), None)
            .0,
        200
    );
    assert_eq!(modified(&blob(&created)), ahead);
    // Older than today: moved up to today's midnight, by each kind of use.
    let fetched = put(&server, &auth, b"test fetched");
    let asked = put(&server, &auth, b"test asked");
    let sent = put(&server, &auth, b"test sent again");
    let untouched = put(&server, &auth, b"test untouched");
    for id in [&fetched, &asked, &sent, &untouched] {
        modified_set(&blob(id), today() - 3 * DAY);
    }
    server.request("GET", &format!("/v1/blobs/{fetched}"), Some(&auth), None);
    server.json("POST", "/v1/blobs/held", &auth, Some(&json!([asked])));
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/blobs/{sent}"),
                Some(&auth),
                Some(b"test sent again")
            )
            .0,
        204
    );
    for id in [&fetched, &asked, &sent] {
        assert_eq!(modified(&blob(id)), today(), "{id}");
    }
    assert_eq!(modified(&blob(&untouched)), today() - 3 * DAY);
}

/// Counted back from the newest use of any blob, not from now: here every blob is long unused, as after an outage, and only those unused for long before the newest go. Then a blob made old while the server runs stays until the next start.
#[test]
fn a_start_deletes_the_blobs_unused_for_long_before_the_newest_use_and_nothing_while_serving() {
    let mut server = Server::start();
    let auth = server.user_ready("phone");
    let blobs = server.data().join("blobs");
    let newest = put(&server, &auth, b"test newest");
    let kept = put(&server, &auth, b"test kept");
    let expired = put(&server, &auth, b"test expired");
    std::fs::write(blobs.join("not-a-blob"), b"x").unwrap();
    let newest_use = today() - 1000 * DAY;
    let max = SERVER_BLOB_UNUSED_MAX_DAYS as u32;
    modified_set(&blobs.join(&newest), newest_use + Duration::from_secs(3600));
    modified_set(&blobs.join(&kept), newest_use - max * DAY);
    modified_set(
        &blobs.join(&expired),
        newest_use - (max + 1) * DAY + Duration::from_secs(3600),
    );
    modified_set(&blobs.join("not-a-blob"), newest_use - 5000 * DAY);
    server.restart();
    let mut left = vec![newest.clone(), kept.clone(), "not-a-blob".to_string()];
    left.sort();
    assert_eq!(tree(&blobs), left);
    let told = |server: &Server| -> Vec<String> {
        server
            .printed()
            .lines()
            // What every start says: where it listens, and off Unix that the data is not made private.
            .filter(|line| !line.contains("listening") && !line.contains("warning: this platform"))
            .map(str::to_string)
            .collect()
    };
    let said = told(&server);
    assert!(said.len() == 1 && said[0].contains(" 1 "), "{said:?}");
    // Made old while the server runs, and passed by every request: it stays until the next start.
    modified_set(&blobs.join(&newest), newest_use - 2000 * DAY);
    let today_s = put(&server, &auth, b"test used today");
    server.json("POST", "/v1/blobs/held", &auth, Some(&json!([kept])));
    assert_eq!(tree(&blobs).len(), 4);
    assert!(told(&server).len() == 1, "nothing more said");
    server.restart();
    let mut left = vec![today_s, kept, "not-a-blob".to_string()];
    left.sort();
    assert_eq!(
        tree(&blobs),
        left,
        "the one asked after today was used today"
    );
    let said = told(&server);
    assert!(said.len() == 1 && said[0].contains(" 1 "), "{said:?}");
    // A start with nothing to delete says nothing.
    server.restart();
    assert_eq!(told(&server), Vec::<String>::new());
}

/// A blob dated in the future (a clock that ran ahead) neither makes the others look unused nor keeps its date once used.
#[test]
fn a_blob_dated_in_the_future_holds_up_no_expiry_and_is_set_back_when_used() {
    let mut server = Server::start();
    let auth = server.user_ready("phone");
    let blobs = server.data().join("blobs");
    let today = today();
    let ahead = put(&server, &auth, b"test ahead");
    let recent = put(&server, &auth, b"test recent");
    let old = put(&server, &auth, b"test old");
    modified_set(&blobs.join(&ahead), today + 1000 * DAY);
    modified_set(&blobs.join(&recent), today - 30 * DAY);
    modified_set(
        &blobs.join(&old),
        today - (SERVER_BLOB_UNUSED_MAX_DAYS as u32 + 1) * DAY,
    );
    server.restart();
    let mut left = vec![ahead.clone(), recent];
    left.sort();
    assert_eq!(
        tree(&blobs),
        left,
        "counted back from today, not from the future date"
    );
    server.json("POST", "/v1/blobs/held", &auth, Some(&json!([ahead])));
    assert_eq!(modified(&blobs.join(&ahead)), today);
}

/// A device whose files' blobs expired sends them again at its next round, and another device then reads them.
#[test]
fn a_blob_expired_is_sent_again_by_the_next_round() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck().media_referenced());
    scene.scene.media_files_put();
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let mut server = Server::start();
    let code = server.user_add("owner");
    let config = server.join("owner", PASSWORD, Some(&code));
    let first = sync_round(&mut config.remote().unwrap(), &mut a.session).unwrap();
    let sent = first.pushed.files.up.len();
    assert!(
        sent >= 3,
        "a snapshot, a manifest and media: {:?}",
        first.pushed.files
    );
    let blobs = server.data().join("blobs");
    let held = tree(&blobs);
    assert_eq!(held.len(), sent);
    for id in &held {
        modified_set(
            &blobs.join(id),
            today() - (SERVER_BLOB_UNUSED_MAX_DAYS as u32 + 30) * DAY,
        );
    }
    // A use today by someone, so that the device's blobs are the long unused ones.
    put(&server, &basic("owner", &config.auth), b"test used today");
    server.restart();
    assert_eq!(tree(&blobs), [blob_id(b"test used today")]);
    let config = shuhari_sync::config::SyncConfig {
        server_url: server.base.clone(),
        ..config
    };
    let again = sync_round(&mut config.remote().unwrap(), &mut a.session).unwrap();
    assert_eq!(
        again.pushed.files.up, first.pushed.files.up,
        "every file sent again"
    );
    let mut b = SyncDevice::open(&scene.scene.root.path().join("b"), SESSION_START_MS, 8);
    let config_b = shuhari_sync::config::SyncConfig {
        server_url: server.base.clone(),
        ..server.join("owner", PASSWORD, None)
    };
    let round = sync_round(&mut config_b.remote().unwrap(), &mut b.session).unwrap();
    let shuhari_sync::SyncEnd::Finished { media } = round.end else {
        panic!("interrupted")
    };
    let media = media.unwrap();
    assert!(media.absent.is_empty() && media.fetched > 0, "{media:?}");
}
