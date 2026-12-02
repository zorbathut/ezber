//! Fixtures written by versions of the store that sync (store format version 2). Each must load in every future version: never regenerate or edit one, and never weaken its test. A later version that writes something new gets its own fixture beside them.
//!
//! - `tests/fixtures/store-v2-sync1/` was written by `store_fixture_v2_sync1_write` below, by the version that first merged events from a mailbox: a store that imported the review deck, handed the Turkish deck over and loaded a model, sent all of it to the mailbox `fixture-mailbox`, reviewed the learned card (Again) three years on, and merged what a second store sent back: that store's merge markers, its own review of a card, and its correction of the first store's review to Easy, stamped by its clock an hour before the review, so that it sorts before it. The first store's own marker of that merge, sent on; both mailbox cursors in `meta`.
//!
//! A writer function is kept only as a record of how its fixture was made. The checked-in fixture is the truth: a writer run by a later version writes something different, so it is never rerun to "update" a fixture.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::{Path, PathBuf};

use shuhari_core::event::{
    EventBody, EventPayload, EventRevealButton, EventReviewCorrection, EventSyncMerged,
};
use shuhari_core::event_ledger::events_fold_order;
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::SchedulerAsk;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::store::{StoreOpenMode, StorePaths};
use shuhari_core::store_event::event_export_jsonl;
use shuhari_core::template::MediaBase;
use support::{
    AnkiFixture, DAY_MS, FIXTURE_DECK_TURKISH, Mailbox, REVIEW_CARD_LEARNED, SESSION_MEDIA_BASE,
    SESSION_START_MS, SessionScene, SyncDevice, dir_names, store_open_mode,
};

const MAILBOX: &str = "fixture-mailbox";

fn fixture_sync1_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v2-sync1")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn store_fixture_v2_sync1_loads() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    // The store writes backups and the index on open, so work on a copy.
    copy_dir(&fixture_sync1_dir().join("data"), &data);
    // The fixture's log has its name from before the rename from Ezber until it is opened.
    let format: i64 = rusqlite::Connection::open(StorePaths::new(&data).log_legacy)
        .unwrap()
        .query_row(
            "SELECT value FROM meta WHERE key = 'format_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(format, 2);
    // Its schema is the one this version creates: tables, columns, guards and the triggers keeping the device id.
    let schema = |log: &Path| -> Vec<String> {
        let connection = rusqlite::Connection::open(log).unwrap();
        let mut statement = connection
            .prepare("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<String>>>()
            .unwrap()
    };
    let fresh = root.path().join("fresh");
    drop(support::store_open(&fresh));
    assert_eq!(
        schema(&StorePaths::new(&data).log_legacy),
        schema(&StorePaths::new(&fresh).log)
    );
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let own: Vec<_> = events
        .iter()
        .filter(|event| event.origin_seq.is_none())
        .collect();
    let received: Vec<_> = events
        .iter()
        .filter(|event| event.origin_seq.is_some())
        .collect();
    assert_eq!(
        own.iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        [
            "import",
            "deck-handover",
            "model-fit",
            "review",
            EventSyncMerged::KIND
        ]
    );
    assert!(own.iter().all(|event| event.device_id == store.device_id()));
    assert!(
        received
            .iter()
            .all(|event| event.device_id != store.device_id())
    );
    let kinds: Vec<&str> = received.iter().map(|event| event.kind.as_str()).collect();
    assert!(kinds.contains(&EventSyncMerged::KIND));
    assert!(kinds.contains(&"review"));
    assert!(kinds.contains(&EventReviewCorrection::KIND));
    // Every marker names the mailbox and how far its writer held it.
    let markers: Vec<EventSyncMerged> = events
        .iter()
        .filter_map(|event| match event.body().unwrap() {
            EventBody::SyncMerged(marker) => Some(marker),
            _ => None,
        })
        .collect();
    assert_eq!(markers.len(), 3);
    for marker in &markers {
        assert_eq!(marker.mailbox_id, MAILBOX);
        assert!(marker.mailbox_through >= 1);
        assert!(marker.extra.is_empty());
    }
    let cursors = store.mailbox_cursors(MAILBOX).unwrap();
    // The first store's own marker held the mailbox up to the second store's last events; that marker given back to it moved the cursor on by one.
    assert_eq!(
        markers.last().unwrap().mailbox_through + 1,
        cursors.received_through
    );
    assert!(cursors.received_through > 0);
    assert_eq!(cursors.sent_through, own.last().unwrap().seq);

    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture_sync1_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    // The fold is in time order, and the correction, stamped an hour before the review it corrects, sorts before it and applies to it.
    let fold = events_fold_order(&events);
    assert!(fold.iter().map(|event| event.time_ms).is_sorted());
    let place = |kind: &str, own: bool| {
        fold.iter()
            .position(|event| event.kind == kind && event.origin_seq.is_none() == own)
            .unwrap()
    };
    assert!(place(EventReviewCorrection::KIND, false) < place("review", true));
    let review_id = own[3].event_id.clone();
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let collected = shuhari_core::card_history::collection_inputs(session.store()).unwrap();
    assert!(collected.inputs.notices.is_empty());
    let in_force = collected.inputs.cards[&REVIEW_CARD_LEARNED]
        .review_in_force(&review_id)
        .unwrap()
        .unwrap();
    assert_eq!(in_force.grade, Some(Grade::Easy));
    let status = session.status().unwrap();
    assert!(status.cards_excluded.is_empty());
    assert_eq!(status.reviews, 2);
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    drop(session);
    // The review this store made is worked out again from its log as it had arrived.
    let rebuilt = support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    assert_eq!(rebuilt.len(), 1);
}

fn review(device: &mut SyncDevice, grade: Grade) -> String {
    let SessionNext::Presented(card) = device.session.review_next().unwrap() else {
        panic!("a card is up")
    };
    device.session.review_shown(1).unwrap();
    device
        .session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let event = device
        .session
        .review_grade(grade, false, 3, 4, vec![])
        .unwrap()
        .event;
    assert!(!card.card_id.is_empty());
    event.event_id
}

/// Writes the first sync fixture. Run once, by hand, when the fixture was first made: `SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_sync -- --ignored store_fixture_v2_sync1_write`. Never rerun it to "update" the checked-in fixture.
#[test]
#[ignore]
fn store_fixture_v2_sync1_write() {
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck());
    let mut mailbox = Mailbox::new(MAILBOX);
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    a.exchange(&mut mailbox, &[]);
    let mut b = SyncDevice::open(
        &scene.scene.root.path().join("b"),
        SESSION_START_MS - 2 * 3_600_000,
        8,
    );
    b.exchange(&mut mailbox, &[&scene.scene.data]);
    a.exchange(&mut mailbox, &[]);
    a.clock.advance(3 * 365 * DAY_MS);
    let reviewed = review(&mut a, Grade::Again);
    let reviewed_ms = a.session.store().events().unwrap().last().unwrap().time_ms;
    a.exchange(&mut mailbox, &[]);
    b.exchange(&mut mailbox, &[]);
    b.clock.set(reviewed_ms - 3_600_000);
    b.session
        .review_correct(&reviewed, Some(Grade::Easy), None)
        .unwrap();
    b.clock.set(reviewed_ms + 60_000);
    review(&mut b, Grade::Good);
    b.exchange(&mut mailbox, &[]);
    a.exchange(&mut mailbox, &[]);
    let store = a.session.into_store();
    assert_eq!(store.events_unsent(MAILBOX).unwrap(), vec![]);
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    for dir in ["snapshots", "media", "media-manifests"] {
        if scene.scene.data.join(dir).exists() {
            copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
        }
    }
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}
