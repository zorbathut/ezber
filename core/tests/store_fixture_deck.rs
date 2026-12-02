//! Fixtures written by versions that import deck packages. Each must load in every future version: never regenerate or edit one, and never weaken its test. A later version that writes something new gets its own fixture beside them.
//!
//! - `tests/fixtures/store-v2-deck1/` was written by `store_fixture_v2_deck1_write` below, by the version that first imported deck packages: a store that imported the review deck with its media, handed the Turkish deck over and loaded a model, then merged a deck package of the Turkish deck that changes one note, adds a note with a picture to it and a note in a deck the collection lacked, `Kelimeler`, which the import created and handed over; then it reviewed a new card.
//!
//! A writer function is kept only as a record of how its fixture was made. The checked-in fixture is the truth: a writer run by a later version writes something different, so it is never rerun to "update" a fixture.

mod support;

use std::path::{Path, PathBuf};

use shuhari_core::anki_package::PackageLimits;
use shuhari_core::anki_read::{AnkiDeck, AnkiDeckKind};
use shuhari_core::deck_handover::{CardEligibility, cards_eligibility};
use shuhari_core::deck_import::{DeckImportOptions, deck_imports_stale};
use shuhari_core::event::{EventBody, EventDeckImportDeck};
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::store::{AnkiImportReplace, DeckImportDone, StoreOpenMode, StorePaths};
use shuhari_core::store_event::event_export_jsonl;
use shuhari_core::template::MediaBase;
use support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, PackageFixture, SESSION_MEDIA_BASE, SessionScene,
    card_turkish, dir_names, note_basic, store_open_mode, turkish_export,
};

const DECK_CREATED: i64 = 1_790_000_000_001;
const CARD_PICTURE: i64 = 1_741_000_000_001;
const CARD_CREATED_DECK: i64 = 1_741_000_000_002;
const NOTE_CHANGED: i64 = 1_705_000_000_004;

fn fixture_deck1_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v2-deck1")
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
fn store_fixture_v2_deck1_loads() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    // The store writes backups and the index on open, so work on a copy.
    copy_dir(&fixture_deck1_dir().join("data"), &data);
    let mut store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        [
            "import",
            "deck-handover",
            "model-fit",
            "import",
            "deck-handover",
            "review"
        ]
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture_deck1_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    // The deck import reads as an import with its part, merged into the first.
    let EventBody::Import(first) = events[0].body().unwrap() else {
        panic!("an import")
    };
    assert_eq!(first.deck_import, None);
    let EventBody::Import(deck) = events[3].body().unwrap() else {
        panic!("an import")
    };
    let part = deck.deck_import.clone().unwrap();
    assert!(part.extra.is_empty() && deck.extra.is_empty());
    assert_eq!(part.package_file_name, "deck.apkg");
    assert_eq!(part.package_format, 3);
    assert_eq!(
        part.base_import_event_id.as_deref(),
        Some(events[0].event_id.as_str())
    );
    assert!(!part.remove_missing);
    let decks: Vec<(i64, bool)> = part
        .decks
        .iter()
        .map(|deck: &EventDeckImportDeck| (deck.deck_id, deck.created))
        .collect();
    assert_eq!(
        decks,
        vec![(FIXTURE_DECK_TURKISH, false), (DECK_CREATED, true)]
    );
    assert_eq!(
        (
            part.notes_added,
            part.notes_changed,
            part.cards_added,
            part.cards_removed
        ),
        (2, 1, 2, 0)
    );
    assert_eq!(
        (deck.revlog_new, deck.revlog_changed, deck.revlog_vanished),
        (0, 0, 0)
    );
    let EventBody::DeckHandover(handover) = events[4].body().unwrap() else {
        panic!("a handover")
    };
    assert_eq!(handover.deck_id, DECK_CREATED);
    assert_eq!(handover.import_event_id, events[3].event_id);
    assert!(deck_imports_stale(&store.ledger().unwrap()).is_empty());

    // The index built from the snapshots holds the merged collection, its media, and both new cards scheduled.
    let index = store.index().unwrap();
    assert!(index.card(CARD_PICTURE).unwrap().is_some());
    assert_eq!(
        index.card(CARD_CREATED_DECK).unwrap().unwrap().did,
        DECK_CREATED
    );
    assert_eq!(
        index.note(NOTE_CHANGED).unwrap().unwrap().fields[1],
        "water, a drink"
    );
    assert!(index.media_lookup("kalem.jpg").unwrap().is_some());
    assert!(index.media_lookup("house.jpg").unwrap().is_some());
    let ledger = store.ledger().unwrap();
    let eligibility = cards_eligibility(store.index().unwrap(), &ledger).unwrap();
    assert_eq!(eligibility[&CARD_PICTURE], CardEligibility::Eligible);
    assert_eq!(eligibility[&CARD_CREATED_DECK], CardEligibility::Eligible);
    assert_eq!(store.index_inconsistencies().unwrap(), vec![]);
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(status.cards_excluded.is_empty());
    assert_eq!(status.reviews, 1);
    let collected = shuhari_core::card_history::collection_inputs(session.store()).unwrap();
    assert!(collected.inputs.notices.is_empty());
    let EventBody::Review(review) = events[5].body().unwrap() else {
        panic!("a review")
    };
    let reviewed = shuhari_core::event::card_id_anki_parse(&review.card_id).unwrap();
    assert_eq!(collected.inputs.cards[&reviewed].reviews.len(), 1);
}

/// Writes the first deck-import fixture. Run once, by hand, when the fixture was first made: `SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_deck -- --ignored store_fixture_v2_deck1_write`. Never rerun it to "update" the checked-in fixture.
#[test]
#[ignore]
fn store_fixture_v2_deck1_write() {
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let collection = AnkiFixture::review_deck().media_referenced();
    let scene = SessionScene::with_fixture(&collection);
    scene.scene.media_files_put();
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    session.model_load_frozen(&scene.frozen).unwrap();
    scene.clock.advance(3_600_000);
    let mut package = turkish_export(&collection);
    package
        .notes
        .iter_mut()
        .find(|note| note.id == NOTE_CHANGED)
        .unwrap()
        .fields[1] = "water, a drink".to_string();
    package.notes.push(note_basic(
        1_740_000_000_001,
        "kalem",
        "<img src=\"kalem.jpg\">",
    ));
    package
        .cards
        .push(card_turkish(CARD_PICTURE, 1_740_000_000_001, Some(9)));
    package
        .notes
        .push(note_basic(1_740_000_000_002, "kelime", "word"));
    let mut created = card_turkish(CARD_CREATED_DECK, 1_740_000_000_002, Some(10));
    created.did = DECK_CREATED;
    package.cards.push(created);
    package.decks.push(AnkiDeck {
        id: DECK_CREATED,
        name: "Kelimeler".to_string(),
        mtime_secs: 1_790_000_000,
        usn: -1,
        kind: AnkiDeckKind::Normal,
    });
    let path = scene.scene.root.path().join("deck.apkg");
    PackageFixture::new(package)
        .with_media("kalem.jpg", b"pen picture")
        .write(&path);
    let options = DeckImportOptions {
        remove_missing: false,
        limits: PackageLimits::DEFAULT,
    };
    let DeckImportDone::Imported(_) = session.deck_import(&path, &options).unwrap() else {
        panic!("imported")
    };
    scene.clock.advance(3_600_000);
    let SessionNext::Presented(_) = session.review_new().unwrap() else {
        panic!("a card is up")
    };
    session.review_shown(scene.clock.peek()).unwrap();
    session
        .review_reveal(
            shuhari_core::event::EventRevealButton::Show,
            scene.clock.peek(),
            vec![],
        )
        .unwrap();
    session
        .review_grade(
            Grade::Good,
            false,
            scene.clock.peek(),
            scene.clock.peek(),
            vec![],
        )
        .unwrap();
    let store = session.into_store();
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
