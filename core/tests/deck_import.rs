//! Deck import: each merge rule and each refusal, the history kept whole, media, eligibility, the index, idempotence, and the store's other paths (a first import, the Anki-import refusal, a stale base).

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use shuhari_core::ErrorUser;
use shuhari_core::anki_package::PackageLimits;
use shuhari_core::anki_read::{AnkiDeck, AnkiDeckKind};
use shuhari_core::anki_snapshot::snapshot_open;
use shuhari_core::card_history::collection_inputs;
use shuhari_core::deck_handover::{
    CardEligibility, CardLeftTo, cards_eligibility, cards_left_find, deck_seen_read,
};
use shuhari_core::deck_import::{
    DeckImportOptions, DeckImportPlan, DeckImportStale, deck_import_prepare, deck_import_store,
    deck_imports_stale,
};
use shuhari_core::event::{EventBody, EventPayload, card_id_anki};
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::store::{AnkiImportReplace, DeckImportDone, DeckImported, Store};
use support::{
    AnkiFixture, FIXTURE_DECK_DEFAULT, FIXTURE_DECK_FILTERED, FIXTURE_DECK_TURKISH,
    FIXTURE_NOTETYPE_BASIC, FIXTURE_NOTETYPE_CLOZE, Mailbox, PackageFixture, REVIEW_CARD_LEARNED,
    REVIEW_CARD_NEW_EARLY, REVIEW_CARD_NEW_LATE, REVIEW_CARD_SUSPENDED, SESSION_START_MS,
    SessionScene, SyncDevice, card_turkish, error_user, mailbox_receive, mailbox_send, note_basic,
    store_files_copy, turkish_export, unicase_compare,
};

const NOTE_NEW: i64 = 1_740_000_000_001;
const CARD_NEW: i64 = 1_741_000_000_001;

fn options() -> DeckImportOptions {
    DeckImportOptions {
        remove_missing: false,
        limits: PackageLimits::DEFAULT,
    }
}

fn removing() -> DeckImportOptions {
    DeckImportOptions {
        remove_missing: true,
        ..options()
    }
}

/// The review deck's Turkish deck exported, with one new note and its new card added.
fn turkish_plus_one() -> AnkiFixture {
    plus_one(&AnkiFixture::review_deck())
}

/// The Turkish deck of `collection` exported, with one new note and its new card added.
fn plus_one(collection: &AnkiFixture) -> AnkiFixture {
    let mut export = turkish_export(collection);
    export.notes.push(note_basic(NOTE_NEW, "kalem", "pen"));
    export.cards.push(card_turkish(CARD_NEW, NOTE_NEW, Some(9)));
    export
}

fn package_write(scene: &SessionScene, name: &str, package: &PackageFixture) -> PathBuf {
    let path = scene.scene.root.path().join(name);
    package.write(&path);
    path
}

fn imported(done: DeckImportDone) -> DeckImported {
    match done {
        DeckImportDone::Imported(imported) => *imported,
        DeckImportDone::Nothing(plan) => panic!("nothing to do: {plan:?}"),
        DeckImportDone::Previewed(plan) => panic!("a preview: {plan:?}"),
    }
}

fn deck_import(session: &mut Session, package: &Path, options: &DeckImportOptions) -> DeckImported {
    imported(session.deck_import(package, options).unwrap())
}

fn clash_detail(error: ErrorUser) -> String {
    match error {
        ErrorUser::DeckImportClash { detail } => detail,
        other => panic!("expected a clash, got {other:?}"),
    }
}

/// The latest import's snapshot, decompressed, held open while used.
fn snapshot_latest(store: &mut Store) -> shuhari_core::anki_snapshot::SnapshotOpen {
    let sha256 = store
        .index()
        .unwrap()
        .import_latest()
        .unwrap()
        .unwrap()
        .snapshot_sha256;
    snapshot_open(store.paths(), &sha256).unwrap()
}

/// Every row of `table`, every cell, in primary-key order.
fn table(path: &Path, table: &str) -> Vec<Vec<Value>> {
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .create_collation("unicase", unicase_compare)
        .unwrap();
    let mut statement = connection
        .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
        .unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            (0..columns)
                .map(|index| row.get::<_, Value>(index))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

fn row(path: &Path, name: &str, id: i64) -> Option<Vec<Value>> {
    table(path, name)
        .into_iter()
        .find(|row| row[0] == Value::Integer(id))
}

const TABLES_UNTOUCHED: [&str; 6] = ["revlog", "graves", "col", "config", "deck_config", "tags"];

/// Every table of the two snapshots, row for row: the ones a merge never touches, and the others except for `changed` rows (by table and id).
fn snapshots_differ_only_in(before: &Path, after: &Path, changed: &[(&str, i64)]) {
    for name in TABLES_UNTOUCHED {
        assert_eq!(table(before, name), table(after, name), "{name}");
    }
    for name in [
        "notes",
        "cards",
        "decks",
        "notetypes",
        "fields",
        "templates",
    ] {
        let keep = |rows: Vec<Vec<Value>>| -> Vec<Vec<Value>> {
            rows.into_iter()
                .filter(|row| {
                    !changed
                        .iter()
                        .any(|(table, id)| *table == name && row[0] == Value::Integer(*id))
                })
                .collect()
        };
        assert_eq!(
            keep(table(before, name)),
            keep(table(after, name)),
            "{name}"
        );
    }
}

fn eligibility(session: &mut Session) -> BTreeMap<i64, CardEligibility> {
    let ledger = session.store().ledger().unwrap();
    cards_eligibility(session.store().index().unwrap(), &ledger).unwrap()
}

#[test]
fn a_package_of_a_handed_over_deck_adds_its_new_card_and_leaves_every_other_row_as_it_was() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let before = snapshot_latest(session.store());
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()),
    );
    let done = deck_import(&mut session, &package, &options());
    let plan = &done.plan;
    assert_eq!(plan.decks.len(), 1);
    assert_eq!(plan.decks[0].deck_id, Some(FIXTURE_DECK_TURKISH));
    assert!(!plan.decks[0].created && plan.decks[0].handed_over);
    assert_eq!(
        (
            plan.notes_added,
            plan.notes_changed,
            plan.cards_added,
            plan.cards_removed
        ),
        (1, 0, 1, 0)
    );
    assert!(plan.cards_missing.is_empty());
    assert!(plan.notetypes_added.is_empty() && plan.notetypes_changed.is_empty());
    assert_eq!(
        plan.revlog_not_imported,
        turkish_plus_one().revlog.len() as u64
    );
    assert!(
        done.handovers.is_empty(),
        "the deck existed, and keeps its handover"
    );
    let summary = &done.imported.summary;
    let part = summary.deck_import.as_ref().unwrap();
    assert_eq!(part.base_import_event_id, plan.base_import_event_id);
    assert_eq!((part.notes_added, part.cards_added), (1, 1));
    assert_eq!(
        (
            summary.revlog_new,
            summary.revlog_changed,
            summary.revlog_vanished,
            summary.revlog_reappeared
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        summary.rows_cards,
        AnkiFixture::review_deck().cards.len() as u64 + 1
    );
    assert_eq!(summary.source_path, package.to_str().unwrap());
    let after = snapshot_latest(session.store());
    snapshots_differ_only_in(
        before.path(),
        after.path(),
        &[("notes", NOTE_NEW), ("cards", CARD_NEW)],
    );
    // The new card, new, in the deck; the package's note row verbatim.
    let card = row(after.path(), "cards", CARD_NEW).unwrap();
    let integer = |value: &Value| match value {
        Value::Integer(value) => *value,
        other => panic!("{other:?}"),
    };
    let cells: Vec<i64> = card[..17].iter().map(integer).collect();
    assert_eq!(
        cells,
        vec![
            CARD_NEW,
            NOTE_NEW,
            FIXTURE_DECK_TURKISH,
            0,
            1_710_000_000,
            -1,
            0,
            0,
            9,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0
        ]
    );
    assert_eq!(card[17], Value::Text(String::new()));
    let note = row(after.path(), "notes", NOTE_NEW).unwrap();
    assert_eq!(note[1], Value::Text(format!("guid{NOTE_NEW}")));
    assert_eq!(note[6], Value::Text("kalem\u{1f}pen".to_string()));
    // Shuhari schedules it: the deck was handed over before it joined.
    assert_eq!(
        eligibility(&mut session)[&CARD_NEW],
        CardEligibility::Eligible
    );
    assert_eq!(session.store().index_inconsistencies().unwrap(), vec![]);
}

#[test]
fn a_deck_is_matched_by_name_as_anki_compares_names() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    let deck = export
        .decks
        .iter_mut()
        .find(|deck| deck.id == FIXTURE_DECK_TURKISH)
        .unwrap();
    deck.id = 1_790_000_000_001;
    deck.name = "A LANGUAGES\u{1f}TÜRKÇE".to_string();
    for card in &mut export.cards {
        card.did = 1_790_000_000_001;
    }
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.decks[0].deck_id, Some(FIXTURE_DECK_TURKISH));
    assert_eq!(done.plan.decks[0].name, "a languages::Türkçe");
    assert!(!done.plan.decks[0].created);
    let after = snapshot_latest(session.store());
    assert_eq!(
        row(after.path(), "cards", CARD_NEW).unwrap()[2],
        Value::Integer(FIXTURE_DECK_TURKISH)
    );
}

/// A package of one deck `name` (id `deck_id`) holding one new card, beside the Default deck, with the decks `parents` too.
fn package_one_deck(name: &str, deck_id: i64, parents: &[(i64, &str)]) -> AnkiFixture {
    let mut export = turkish_plus_one();
    export.cards.retain(|card| card.id == CARD_NEW);
    export.notes.retain(|note| note.id == NOTE_NEW);
    export
        .notetypes
        .retain(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC);
    export.revlog.clear();
    export.cards[0].did = deck_id;
    let normal = |id: i64, name: &str| AnkiDeck {
        id,
        name: name.to_string(),
        mtime_secs: 1_740_000_000,
        usn: 3,
        kind: AnkiDeckKind::Normal,
    };
    export.decks.retain(|deck| deck.id == FIXTURE_DECK_DEFAULT);
    export.decks.push(normal(deck_id, name));
    for (id, parent) in parents {
        export.decks.push(normal(*id, parent));
    }
    export
}

#[test]
fn a_deck_the_collection_lacks_is_created_with_its_parents_and_handed_over() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(package_one_deck(
            "Dil\u{1f}Kelimeler",
            1_790_000_000_002,
            &[(1_790_000_000_001, "Dil")],
        )),
    );
    let done = deck_import(&mut session, &package, &options());
    let decks: Vec<(i64, Option<i64>, String, bool, bool)> = done
        .plan
        .decks
        .iter()
        .map(|deck| {
            (
                deck.package_deck_id,
                deck.deck_id,
                deck.name.clone(),
                deck.created,
                deck.handed_over,
            )
        })
        .collect();
    assert_eq!(
        decks,
        vec![
            (
                1_790_000_000_001,
                Some(1_790_000_000_001),
                "Dil".to_string(),
                true,
                true
            ),
            (
                1_790_000_000_002,
                Some(1_790_000_000_002),
                "Dil::Kelimeler".to_string(),
                true,
                true
            ),
        ]
    );
    // Both handed over, in the import's transaction, after it in the fold.
    let handovers: Vec<(i64, Vec<String>)> = done
        .handovers
        .iter()
        .map(|event| {
            let EventBody::DeckHandover(handover) = event.body().unwrap() else {
                panic!("a handover")
            };
            assert_eq!(handover.import_event_id, done.imported.event.event_id);
            assert_eq!(event.time_ms, done.imported.event.time_ms);
            assert!(event.seq > done.imported.event.seq);
            (
                handover.deck_id,
                handover
                    .cards
                    .iter()
                    .map(|card| card.card_id.clone())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        handovers,
        vec![
            (1_790_000_000_001, vec![]),
            (1_790_000_000_002, vec![card_id_anki(CARD_NEW)]),
        ]
    );
    assert_eq!(
        eligibility(&mut session)[&CARD_NEW],
        CardEligibility::Eligible
    );
    let after = snapshot_latest(session.store());
    assert_eq!(
        row(after.path(), "decks", 1_790_000_000_002).unwrap()[1],
        Value::Text("Dil\u{1f}Kelimeler".to_string())
    );
}

#[test]
fn a_created_deck_takes_a_fresh_id_when_its_own_is_taken() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    // The filtered deck's id, under another name.
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(package_one_deck("Yeni", FIXTURE_DECK_FILTERED, &[])),
    );
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.decks[0].deck_id, Some(FIXTURE_DECK_FILTERED + 1));
    assert!(done.plan.decks[0].created);
    assert_eq!(done.handovers.len(), 1);
}

#[test]
fn a_filtered_deck_on_either_side_is_refused() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = package_one_deck("Süzgeç", 1_790_000_000_003, &[]);
    export.decks[1].kind = AnkiDeckKind::Filtered;
    let package = package_write(&scene, "a.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(
        detail.contains("Süzgeç") && detail.contains("package"),
        "{detail}"
    );
    // A normal deck of the package named as a filtered deck of the collection.
    let package = package_write(
        &scene,
        "b.apkg",
        &PackageFixture::new(package_one_deck("bFILTERED", 1_790_000_000_004, &[])),
    );
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(
        detail.contains("Bfiltered") && detail.contains("collection"),
        "{detail}"
    );
}

#[test]
fn a_deck_no_card_is_added_to_is_not_created() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    // The learned card, held already, moved to a deck the collection lacks.
    export.decks.push(AnkiDeck {
        id: 1_790_000_000_005,
        name: "Boş".to_string(),
        mtime_secs: 0,
        usn: 0,
        kind: AnkiDeckKind::Normal,
    });
    export
        .cards
        .iter_mut()
        .find(|card| card.id == REVIEW_CARD_LEARNED)
        .unwrap()
        .did = 1_790_000_000_005;
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    let empty = done
        .plan
        .decks
        .iter()
        .find(|deck| deck.package_deck_id == 1_790_000_000_005)
        .unwrap();
    assert_eq!((empty.deck_id, empty.created), (None, false));
    assert!(done.handovers.is_empty());
    let after = snapshot_latest(session.store());
    assert_eq!(row(after.path(), "decks", 1_790_000_000_005), None);
}

#[test]
fn a_note_type_the_collection_lacks_is_inserted_and_renamed_when_its_name_is_taken() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    // The package's Basic under another id: the collection's Basic has the name.
    let mut export = package_one_deck("Yeni", 1_790_000_000_008, &[]);
    export.notetypes[0].id = 1_600_000_000_009;
    export.notetypes[0].name = "BASIC".to_string();
    export.notes[0].mid = 1_600_000_000_009;
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.notetypes_added.len(), 1);
    let added = &done.plan.notetypes_added[0];
    assert_eq!(
        (
            added.id,
            added.name.as_str(),
            added.package_name_unused.as_deref()
        ),
        (1_600_000_000_009, "BASIC+", Some("BASIC"))
    );
    let after = snapshot_latest(session.store());
    assert_eq!(
        row(after.path(), "notetypes", 1_600_000_000_009).unwrap()[1],
        Value::Text("BASIC+".to_string())
    );
    assert_eq!(
        table(after.path(), "fields")
            .iter()
            .filter(|row| row[0] == Value::Integer(1_600_000_000_009))
            .count(),
        2
    );
    assert_eq!(
        eligibility(&mut session)[&CARD_NEW],
        CardEligibility::Eligible
    );
}

#[test]
fn a_note_type_with_the_same_fields_and_templates_is_replaced_when_it_differs() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    export
        .notetypes
        .iter_mut()
        .find(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC)
        .unwrap()
        .css = ".card { color: navy; }".to_string();
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.notetypes_changed.len(), 1);
    let changed = &done.plan.notetypes_changed[0];
    assert_eq!(changed.id, FIXTURE_NOTETYPE_BASIC);
    assert_eq!(changed.package_name_unused, None);
    // The Default deck's card is the one outside the package that uses it.
    assert_eq!(changed.cards_other, 1);
    let content = session
        .store()
        .index()
        .unwrap()
        .notetype(FIXTURE_NOTETYPE_BASIC)
        .unwrap()
        .unwrap();
    assert_eq!(content.css, ".card { color: navy; }");
}

/// A note type replaced can change whether cards outside the package render; the plan counts them.
#[test]
fn a_replaced_note_type_counts_the_cards_outside_the_package_it_makes_unrenderable() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    export
        .notetypes
        .iter_mut()
        .find(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC)
        .unwrap()
        .templates[0]
        .q_format = "{{Front}}{{Nowhere}}".to_string();
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    // The Default deck's card; the package's own cards are not counted.
    assert_eq!(done.plan.cards_support_changed, 1);
    assert!(matches!(
        eligibility(&mut session)[&CARD_NEW],
        CardEligibility::Unsupported(_)
    ));
}

#[test]
fn a_replaced_note_type_keeps_the_collection_s_name_when_the_package_s_is_another_s() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    // Only the name differs, and the collection's cloze has it: nothing to replace.
    let mut export = package_one_deck("Yeni", 1_790_000_000_009, &[]);
    export.notetypes[0].name = "CLOZE".to_string();
    let package = package_write(&scene, "renamed.apkg", &PackageFixture::new(export.clone()));
    let plan = session
        .store()
        .deck_import_preview(&package, &options())
        .unwrap();
    assert!(plan.notetypes_changed.is_empty(), "{plan:?}");
    export.notetypes[0].css = "changed".to_string();
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    let changed = &done.plan.notetypes_changed[0];
    assert_eq!(
        (
            changed.name.as_str(),
            changed.package_name_unused.as_deref()
        ),
        ("Basic", Some("CLOZE"))
    );
    let notetype = session
        .store()
        .index()
        .unwrap()
        .notetype(FIXTURE_NOTETYPE_BASIC)
        .unwrap()
        .unwrap();
    assert_eq!(
        (notetype.name.as_str(), notetype.css.as_str()),
        ("Basic", "changed")
    );
}

#[test]
fn a_note_type_with_other_fields_or_templates_is_refused() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    export
        .notetypes
        .iter_mut()
        .find(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC)
        .unwrap()
        .fields[1]
        .name = "Answer".to_string();
    let package = package_write(&scene, "a.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(
        detail.contains("Basic") && detail.contains("Answer"),
        "{detail}"
    );
    let mut export = turkish_plus_one();
    let basic = export
        .notetypes
        .iter_mut()
        .find(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC)
        .unwrap();
    let mut second = basic.templates[0].clone();
    second.ord = 1;
    second.name = "Card 2".to_string();
    basic.templates.push(second);
    let package = package_write(&scene, "b.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(detail.contains("2 templates"), "{detail}");
}

#[test]
fn a_matched_note_takes_the_package_s_row_under_its_own_id_only_when_its_content_differs() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let before = snapshot_latest(session.store());
    let mut export = turkish_plus_one();
    // Note 4 changed, under another id in the package; note 5 only re-stamped.
    let note = export
        .notes
        .iter_mut()
        .find(|note| note.id == 1_705_000_000_004)
        .unwrap();
    note.id = 1_750_000_000_004;
    note.fields[1] = "water, a drink".to_string();
    note.mod_secs = 1_760_000_000;
    note.usn = 12;
    export
        .cards
        .iter_mut()
        .find(|card| card.nid == 1_705_000_000_004)
        .unwrap()
        .nid = 1_750_000_000_004;
    let note = export
        .notes
        .iter_mut()
        .find(|note| note.id == 1_705_000_000_005)
        .unwrap();
    note.mod_secs = 1_760_000_001;
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &options());
    assert_eq!((done.plan.notes_changed, done.plan.notes_added), (1, 1));
    let after = snapshot_latest(session.store());
    snapshots_differ_only_in(
        before.path(),
        after.path(),
        &[
            ("notes", NOTE_NEW),
            ("cards", CARD_NEW),
            ("notes", 1_705_000_000_004),
        ],
    );
    let note = row(after.path(), "notes", 1_705_000_000_004).unwrap();
    assert_eq!(note[3], Value::Integer(1_760_000_000));
    assert_eq!(note[4], Value::Integer(12));
    assert_eq!(note[6], Value::Text("su\u{1f}water, a drink".to_string()));
    assert_eq!(row(after.path(), "notes", 1_750_000_000_004), None);
    // Its card is left exactly as it was, on the same note.
    assert_eq!(
        row(before.path(), "cards", REVIEW_CARD_NEW_LATE),
        row(after.path(), "cards", REVIEW_CARD_NEW_LATE)
    );
}

#[test]
fn a_note_whose_match_clashes_is_refused() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    export
        .notes
        .iter_mut()
        .find(|note| note.id == 1_705_000_000_004)
        .unwrap()
        .mid = FIXTURE_NOTETYPE_CLOZE;
    let package = package_write(&scene, "a.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(detail.contains("guid1705000000004"), "{detail}");
    // A new guid on the id of another note.
    let mut export = turkish_plus_one();
    let note = export
        .notes
        .iter_mut()
        .find(|note| note.id == NOTE_NEW)
        .unwrap();
    note.id = 1_705_000_000_002;
    export
        .cards
        .iter_mut()
        .find(|card| card.id == CARD_NEW)
        .unwrap()
        .nid = 1_705_000_000_002;
    let package = package_write(&scene, "b.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(
        detail.contains("1705000000002") && detail.contains("gUiD2"),
        "{detail}"
    );
    // A card on the id of another card.
    let mut export = turkish_plus_one();
    export
        .cards
        .iter_mut()
        .find(|card| card.id == CARD_NEW)
        .unwrap()
        .id = 1_710_000_000_002;
    let package = package_write(&scene, "c.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(detail.contains("1710000000002"), "{detail}");
}

#[test]
fn a_guid_held_by_two_notes_of_the_collection_is_refused() {
    let mut collection = AnkiFixture::review_deck();
    collection
        .notes
        .iter_mut()
        .find(|note| note.id == 1_705_000_000_006)
        .unwrap()
        .guid = "guid1705000000005".to_string();
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()),
    );
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(
        detail.contains("guid1705000000005") && detail.contains("2 notes"),
        "{detail}"
    );
}

#[test]
fn a_new_card_learned_in_the_package_goes_after_the_new_cards_in_package_id_order() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    // Before the new card in id order, learned in the package.
    export
        .notes
        .push(note_basic(1_740_000_000_000, "defter", "notebook"));
    let mut learned = card_turkish(1_741_000_000_000, 1_740_000_000_000, None);
    learned.reps = 9;
    learned.flags = 2;
    learned.data = "{\"s\":3}".to_string();
    export.cards.push(learned);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    deck_import(&mut session, &package, &options());
    let after = snapshot_latest(session.store());
    let learned = row(after.path(), "cards", 1_741_000_000_000).unwrap();
    // The collection's new cards are due at 3 and 5; the package's own new card keeps its 9.
    assert_eq!(
        learned[6..17],
        [0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0].map(Value::Integer)
    );
    assert_eq!(learned[17], Value::Text(String::new()));
    assert_eq!(
        row(after.path(), "cards", CARD_NEW).unwrap()[8],
        Value::Integer(9)
    );
}

#[test]
fn cards_missing_from_the_package_are_listed_and_removed_only_when_asked() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut export = turkish_plus_one();
    export.cards.retain(|card| card.id != REVIEW_CARD_SUSPENDED);
    export.notes.retain(|note| note.id != 1_705_000_000_006);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let plan = session
        .store()
        .deck_import_preview(&package, &options())
        .unwrap();
    let missing: Vec<(i64, i64, String)> = plan
        .cards_missing
        .iter()
        .map(|card| (card.card_id, card.deck_id, card.question.clone()))
        .collect();
    assert_eq!(
        missing,
        vec![(
            REVIEW_CARD_SUSPENDED,
            FIXTURE_DECK_TURKISH,
            "elma".to_string()
        )]
    );
    assert_eq!(plan.cards_removed, 0);
    let kept = deck_import(&mut session, &package, &options());
    assert_eq!((kept.plan.cards_removed, kept.plan.notes_removed), (0, 0));
    assert!(
        session
            .store()
            .index()
            .unwrap()
            .card(REVIEW_CARD_SUSPENDED)
            .unwrap()
            .is_some()
    );
    let removed = deck_import(&mut session, &package, &removing());
    assert_eq!(removed.plan.cards_missing.len(), 1);
    assert_eq!(
        (removed.plan.cards_removed, removed.plan.notes_removed),
        (1, 1)
    );
    let index = session.store().index().unwrap();
    assert!(index.card(REVIEW_CARD_SUSPENDED).unwrap().is_none());
    assert!(index.note(1_705_000_000_006).unwrap().is_none());
    // Reported as having left its handed-over deck.
    let ledger = session.store().ledger().unwrap();
    let index = session.store().index().unwrap();
    let seen = deck_seen_read(index, &ledger).unwrap();
    let left = cards_left_find(&index.cards().unwrap(), &ledger, &seen);
    assert!(
        left.iter()
            .any(|card| card.card_id == REVIEW_CARD_SUSPENDED && card.to == CardLeftTo::Deleted)
    );
}

#[test]
fn importing_the_same_package_again_writes_nothing() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()).with_media("kalem.jpg", b"pen picture"),
    );
    deck_import(&mut session, &package, &options());
    let events = session.store().events().unwrap().len();
    let tree = support::tree_state(&scene.scene.data.join("snapshots"));
    match session.deck_import(&package, &removing()).unwrap() {
        DeckImportDone::Nothing(plan) => assert!(plan.changes_nothing()),
        other => panic!("expected nothing to do, got {other:?}"),
    }
    assert_eq!(session.store().events().unwrap().len(), events);
    assert_eq!(
        support::tree_state(&scene.scene.data.join("snapshots")),
        tree
    );
}

#[test]
fn version_b_over_version_a_with_removal_leaves_the_deck_as_b_has_it() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let a = turkish_plus_one();
    let package_a = package_write(&scene, "a.apkg", &PackageFixture::new(a));
    deck_import(&mut session, &package_a, &options());
    let mut b = turkish_plus_one();
    b.cards.retain(|card| card.id != REVIEW_CARD_NEW_EARLY);
    b.notes.retain(|note| note.id != 1_705_000_000_005);
    b.notes
        .iter_mut()
        .find(|note| note.id == NOTE_NEW)
        .unwrap()
        .fields[1] = "pencil".to_string();
    b.notes
        .push(note_basic(1_740_000_000_002, "silgi", "eraser"));
    b.cards
        .push(card_turkish(1_741_000_000_002, 1_740_000_000_002, Some(10)));
    let package_b = package_write(&scene, "b.apkg", &PackageFixture::new(b.clone()));
    deck_import(&mut session, &package_b, &removing());
    let index = session.store().index().unwrap();
    let deck_cards: Vec<(i64, i64, i64)> = index
        .cards()
        .unwrap()
        .iter()
        .filter(|card| card.deck_home() == FIXTURE_DECK_TURKISH)
        .map(|card| (card.id, card.nid, card.ord))
        .collect();
    let b_cards: Vec<(i64, i64, i64)> = b
        .cards
        .iter()
        .map(|card| (card.id, card.nid, card.ord))
        .collect();
    let mut b_cards = b_cards;
    b_cards.sort();
    assert_eq!(deck_cards, b_cards);
    let notes = index.notes().unwrap();
    for note in &b.notes {
        let held = notes.iter().find(|held| held.guid == note.guid).unwrap();
        assert_eq!(held.fields, note.fields, "{}", note.guid);
    }
    assert!(notes.iter().all(|note| note.guid != "guid1705000000005"));
}

/// Reviews the card the scheduler puts up, graded `grade`.
fn review(scene: &SessionScene, session: &mut Session, new: bool, grade: Grade) -> String {
    let next = if new {
        session.review_new()
    } else {
        session.review_next()
    }
    .unwrap();
    let SessionNext::Presented(card) = next else {
        panic!("a card is up")
    };
    session.review_shown(scene.clock.peek()).unwrap();
    scene.clock.advance(4_000);
    session
        .review_reveal(
            shuhari_core::event::EventRevealButton::Show,
            scene.clock.peek(),
            vec![],
        )
        .unwrap();
    session
        .review_grade(
            grade,
            false,
            scene.clock.peek(),
            scene.clock.peek() + 500,
            vec![],
        )
        .unwrap();
    card.card_id
}

#[test]
fn the_history_of_every_card_is_kept_whole() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let reviewed = review(&scene, &mut session, false, Grade::Good);
    review(&scene, &mut session, true, Grade::Again);
    let reviewed = shuhari_core::event::card_id_anki_parse(&reviewed).unwrap();
    let before = collection_inputs(session.store()).unwrap().inputs.cards;
    assert!(!before[&reviewed].reviews.is_empty());
    // The card reviewed in Shuhari is removed; its reviews stay, in the log and in the inputs.
    let mut export = turkish_plus_one();
    let note = export
        .cards
        .iter()
        .find(|card| card.id == reviewed)
        .unwrap()
        .nid;
    export.cards.retain(|card| card.nid != note);
    export.notes.retain(|other| other.id != note);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &removing());
    assert!(done.plan.cards_removed >= 1);
    let summary = &done.imported.summary;
    assert_eq!(
        (
            summary.revlog_new,
            summary.revlog_changed,
            summary.revlog_vanished
        ),
        (0, 0, 0)
    );
    let after = collection_inputs(session.store()).unwrap().inputs.cards;
    assert_eq!(after, before);
    assert!(
        session
            .store()
            .index()
            .unwrap()
            .card(reviewed)
            .unwrap()
            .is_none()
    );
}

#[test]
fn media_old_and_new_resolve_and_a_name_of_other_content_is_refused() {
    let collection = AnkiFixture::review_deck().media_referenced();
    let scene = SessionScene::with_fixture(&collection);
    scene.scene.media_files_put();
    let mut session = scene.session();
    let mut export = plus_one(&collection);
    export
        .notes
        .iter_mut()
        .find(|note| note.id == NOTE_NEW)
        .unwrap()
        .fields[1] = "<img src=\"kalem.jpg\">".to_string();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(export.clone()).with_media("kalem.jpg", b"pen picture"),
    );
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.media_added, 1);
    let media = &done.imported.summary;
    assert_eq!(media.media_files, Some(5));
    assert_eq!(media.media_stored_new, Some(1));
    for (name, bytes) in [
        ("house.jpg", &b"house image bytes"[..]),
        ("kalem.jpg", b"pen picture"),
    ] {
        let path = session.store().media_path(name).unwrap().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), bytes, "{name}");
    }
    let resolver = session.media_resolver().unwrap();
    assert!(resolver.resolve("paper.jpg").is_some());
    let index = session.store().index().unwrap();
    assert_eq!(
        index.media().unwrap().unwrap().missing,
        vec!["gone.png".to_string()]
    );
    // The same name, other bytes.
    let package = package_write(
        &scene,
        "clash.apkg",
        &PackageFixture::new(export).with_media("house.jpg", b"another house"),
    );
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(
        detail.contains("house.jpg") && detail.contains("later"),
        "{detail}"
    );
    // A name Anki marks as unused (`_`) is no exception.
    let package = package_write(
        &scene,
        "underscore.apkg",
        &PackageFixture::new(plus_one(&collection))
            .with_media("_style.css", b"a")
            .with_media("_style.css2", b"b"),
    );
    deck_import(&mut session, &package, &options());
    let package = package_write(
        &scene,
        "underscore-clash.apkg",
        &PackageFixture::new(plus_one(&collection)).with_media("_style.css", b"c"),
    );
    clash_detail(error_user(session.deck_import(&package, &options())));
}

#[test]
fn the_index_rebuilt_from_the_log_is_the_one_the_import_made() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(package_one_deck("Yeni", 1_790_000_000_006, &[])),
    );
    deck_import(&mut session, &package, &options());
    let live = index_dump(session.store());
    let data = scene.scene.data.clone();
    drop(session);
    // A full rebuild.
    std::fs::remove_file(data.join("index.db")).unwrap();
    let mut store = support::store_open(&data);
    assert_eq!(index_dump(&mut store), live);
    // An index that applied only the first import applies the deck import on top, as a rebuild does.
    let root = tempfile::tempdir().unwrap();
    let prefix = root.path().join("prefix");
    let deck_seq = store
        .events()
        .unwrap()
        .iter()
        .find(|event| {
            event.kind == shuhari_core::event::EventImport::KIND
                && event.payload.contains("deck_import")
        })
        .unwrap()
        .seq;
    drop(store);
    support::store_copy_before(&data, deck_seq, &prefix);
    std::fs::remove_file(prefix.join("index.db")).unwrap();
    let mut store = support::store_open(&prefix);
    store.index().unwrap();
    drop(store);
    // Bring the full log back over the prefix store's index.
    std::fs::copy(data.join("shuhari.db"), prefix.join("shuhari.db")).unwrap();
    let mut store = support::store_open(&prefix);
    store.index().unwrap();
    assert_eq!(store.index_rebuilt(), None, "the prefix was applied on top");
    assert_eq!(index_dump(&mut store), live);
}

fn index_dump(store: &mut Store) -> String {
    let index = store.index().unwrap();
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        index.imports().unwrap(),
        index.cards().unwrap(),
        index.notes().unwrap(),
        index.decks().unwrap(),
        index.notetypes().unwrap(),
        index.cards_unsupported().unwrap(),
        index.cards_deck_first_seen().unwrap(),
        index.media_entries().unwrap(),
        index.revlog_classifications().unwrap(),
    )
}

#[test]
fn a_deck_package_can_be_the_first_import_and_its_cards_reviewed() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(package_one_deck("Yeni", 1_790_000_000_007, &[])),
    );
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.base_import_event_id, None);
    assert_eq!(
        done.imported
            .summary
            .deck_import
            .as_ref()
            .unwrap()
            .base_import_event_id,
        None
    );
    assert_eq!(done.imported.summary.rows_revlog, 0);
    assert_eq!(done.imported.summary.rows_graves, 0);
    assert_eq!(done.handovers.len(), 1);
    let index = session.store().index().unwrap();
    assert_eq!(index.cards().unwrap().len(), 1);
    assert_eq!(index.decks().unwrap().len(), 1);
    session.model_load_frozen(&scene.frozen).unwrap();
    assert_eq!(
        review(&scene, &mut session, true, Grade::Good),
        card_id_anki(CARD_NEW)
    );
}

#[test]
fn an_anki_import_after_a_deck_import_is_refused_unless_it_replaces_everything() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()),
    );
    let deck = deck_import(&mut session, &package, &options());
    let error =
        error_user(session.anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport));
    match error {
        ErrorUser::AnkiImportOverDeckImport {
            cards_dropped,
            import_event_id,
        } => {
            assert_eq!(cards_dropped, 1);
            assert_eq!(import_event_id, deck.imported.event.event_id);
        }
        other => panic!("{other:?}"),
    }
    let imported = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::Everything)
        .unwrap();
    assert_eq!(imported.summary.deck_import, None);
    assert!(
        session
            .store()
            .index()
            .unwrap()
            .card(CARD_NEW)
            .unwrap()
            .is_none()
    );
    // The latest import is a collection's again: no refusal now.
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
}

/// Replacing everything as it was shown: refused once the import in force or what it would drop is no longer what the refusal said, imported while it is.
#[test]
fn an_anki_import_replacing_what_was_shown_is_refused_once_that_changed() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()),
    );
    let first = deck_import(&mut session, &package, &options());
    let shown = |import_event_id: &str, cards_dropped: u64| AnkiImportReplace::AsShown {
        import_event_id: import_event_id.to_string(),
        cards_dropped,
    };
    let changed = |result| {
        assert!(matches!(
            error_user(result),
            ErrorUser::AnkiImportReplaceChanged
        ));
    };
    let before = session.store().events().unwrap().len();
    // The count shown differs from what it would drop now.
    changed(session.anki_import(
        &scene.scene.collection,
        shown(&first.imported.event.event_id, 2),
    ));
    // Another deck import since: another import in force, more cards dropped.
    let mut more = turkish_plus_one();
    more.notes.push(note_basic(NOTE_NEW + 1, "kitap", "book"));
    more.cards
        .push(card_turkish(CARD_NEW + 1, NOTE_NEW + 1, Some(10)));
    let package = package_write(&scene, "more.apkg", &PackageFixture::new(more));
    let second = deck_import(&mut session, &package, &options());
    let events = session.store().events().unwrap().len();
    assert_eq!(events, before + 1);
    changed(session.anki_import(
        &scene.scene.collection,
        shown(&first.imported.event.event_id, 1),
    ));
    assert_eq!(session.store().events().unwrap().len(), events);
    let imported = session
        .anki_import(
            &scene.scene.collection,
            shown(&second.imported.event.event_id, 2),
        )
        .unwrap();
    assert_eq!(imported.summary.deck_import, None);
    // An Anki import in force: there is nothing a refusal showed to replace.
    changed(session.anki_import(&scene.scene.collection, shown(&imported.event.event_id, 0)));
}

#[test]
fn a_deck_import_whose_base_changed_or_whose_clock_is_behind_is_refused() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()),
    );
    let paths = session.store().paths().clone();
    let base = session.store().deck_import_base().unwrap();
    let stored = deck_import_store(
        &paths,
        deck_import_prepare(&paths, base.clone(), &package, &options()).unwrap(),
    )
    .unwrap();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert!(matches!(
        error_user(session.deck_import_commit(stored)),
        ErrorUser::DeckImportStale { .. }
    ));
    // A handover meanwhile.
    let base = session.store().deck_import_base().unwrap();
    let stored = deck_import_store(
        &paths,
        deck_import_prepare(&paths, base, &package, &options()).unwrap(),
    )
    .unwrap();
    session.deck_handover(FIXTURE_DECK_DEFAULT).unwrap();
    assert!(matches!(
        error_user(session.deck_import_commit(stored)),
        ErrorUser::DeckImportStale { .. }
    ));
    // The clock behind the base.
    let base = session.store().deck_import_base().unwrap();
    let stored = deck_import_store(
        &paths,
        deck_import_prepare(&paths, base, &package, &options()).unwrap(),
    )
    .unwrap();
    scene.clock.set(1_700_000_000_000);
    assert!(matches!(
        error_user(session.deck_import_commit(stored)),
        ErrorUser::DeckImportClockBehind { .. }
    ));
    assert!(deck_imports_stale(&session.store().ledger().unwrap()).is_empty());
    assert!(session.status().unwrap().deck_imports_stale.is_empty());
}

#[test]
fn a_preview_writes_nothing_and_says_what_the_import_would_do() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()).with_media("kalem.jpg", b"x"),
    );
    let data = scene.scene.data.clone();
    let state = |dir: &str| {
        let dir = data.join(dir);
        if dir.exists() {
            support::tree_state(&dir)
        } else {
            Vec::new()
        }
    };
    let before: Vec<_> = ["snapshots", "media", "media-manifests"].map(state).into();
    let events = session.store().events().unwrap();
    let plan: DeckImportPlan = session
        .store()
        .deck_import_preview(&package, &options())
        .unwrap();
    assert_eq!((plan.cards_added, plan.media_added), (1, 1));
    let after: Vec<_> = ["snapshots", "media", "media-manifests"].map(state).into();
    assert_eq!(before, after);
    assert_eq!(session.store().events().unwrap(), events);
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan, plan);
}

#[test]
fn a_second_device_merging_a_deck_import_ends_with_the_same_cards() {
    let scene = SessionScene::new();
    let mut mailbox = Mailbox::new("deck-mailbox");
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(package_one_deck("Yeni", 1_790_000_000_010, &[]))
            .with_media("kalem.jpg", b"pen"),
    );
    deck_import(&mut a.session, &package, &options());
    a.exchange(&mut mailbox, &[]);
    let mut b = SyncDevice::open(&scene.scene.root.path().join("b"), SESSION_START_MS, 8);
    b.exchange(&mut mailbox, &[&scene.scene.data]);
    let imports_and_handovers = |device: &mut SyncDevice| {
        let ledger = device.session.store().ledger().unwrap();
        let imports: Vec<String> = ledger
            .imports
            .iter()
            .map(|entry| entry.event_id.clone())
            .collect();
        (
            imports,
            ledger.handovers.keys().copied().collect::<Vec<i64>>(),
        )
    };
    assert_eq!(imports_and_handovers(&mut b), imports_and_handovers(&mut a));
    assert_eq!(
        imports_and_handovers(&mut b).1,
        vec![FIXTURE_DECK_TURKISH, 1_790_000_000_010]
    );
    let cards = |device: &mut SyncDevice| device.session.store().index().unwrap().cards().unwrap();
    assert_eq!(cards(&mut b), cards(&mut a));
    assert_eq!(eligibility(&mut b.session), eligibility(&mut a.session));
    assert_eq!(
        eligibility(&mut b.session)[&CARD_NEW],
        CardEligibility::Eligible
    );
    let media = |device: &mut SyncDevice| {
        device
            .session
            .store()
            .index()
            .unwrap()
            .media_entries()
            .unwrap()
    };
    assert_eq!(media(&mut b), media(&mut a));
}

#[test]
fn a_deck_import_merged_into_an_older_collection_is_reported_by_the_merge_and_the_ledger() {
    let scene = SessionScene::new();
    let mut mailbox = Mailbox::new("deck-mailbox");
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    let base = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.clock.advance(600_000);
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()),
    );
    let deck = deck_import(&mut a.session, &package, &options());
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    // Another device imports a collection, by its clock between the two.
    let mut b = SyncDevice::open(
        &scene.scene.root.path().join("b"),
        SESSION_START_MS + 300_000,
        8,
    );
    let other = b
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    mailbox_send(&mut b.session, &mut mailbox, usize::MAX);
    store_files_copy(&scene.scene.data, &b.data);
    let merged = mailbox_receive(&mut b.session, &mailbox, usize::MAX).unwrap();
    let expected = vec![DeckImportStale {
        event_id: deck.imported.event.event_id.clone(),
        base_event_id: Some(base.event.event_id.clone()),
        previous_event_id: Some(other.event.event_id.clone()),
    }];
    assert_eq!(merged.deck_imports_stale, expected);
    store_files_copy(&b.data, &scene.scene.data);
    let merged = mailbox_receive(&mut a.session, &mailbox, usize::MAX).unwrap();
    assert_eq!(merged.deck_imports_stale, expected);
    assert_eq!(
        deck_imports_stale(&a.session.store().ledger().unwrap()),
        expected
    );
    let status = a.session.status().unwrap();
    assert_eq!(status.deck_imports_stale, expected);
    // The import in force is the deck import; the latest collection import made on each device is that device's own.
    let event_id = |entry: Option<shuhari_core::event_ledger::LedgerEntry<_>>| {
        entry.map(|entry| entry.event_id)
    };
    assert_eq!(
        event_id(status.import_latest),
        Some(deck.imported.event.event_id.clone())
    );
    assert_eq!(
        event_id(status.anki_import_here),
        Some(base.event.event_id.clone())
    );
    assert_eq!(
        event_id(b.session.status().unwrap().anki_import_here),
        Some(other.event.event_id.clone())
    );
    // A merge that brings nothing new of the kind says nothing again.
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let merged = mailbox_receive(&mut b.session, &mailbox, usize::MAX).unwrap();
    assert!(merged.deck_imports_stale.is_empty());
}

/// A removed card is as a card deleted in Anki: an Anki row of it dropped as a conflict while its deck was Shuhari's (a "Forget" after the handover) is no longer dropped once the card is gone, and joins its inputs.
#[test]
fn a_removed_card_s_dropped_anki_rows_join_its_history_as_for_a_card_deleted_in_anki() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut collection = AnkiFixture::review_deck();
    let mut forget =
        support::revlog_kind(SESSION_START_MS + 86_400_000, REVIEW_CARD_NEW_LATE, 0, 4);
    forget.factor = 0;
    collection.revlog.push(forget.clone());
    collection.write(&scene.scene.collection);
    let reimport = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(reimport.summary.conflicts_dropped, Some(1));
    let before = collection_inputs(session.store()).unwrap().inputs.cards;
    assert!(
        before
            .get(&REVIEW_CARD_NEW_LATE)
            .is_none_or(|inputs| inputs.anki_rows.iter().all(|row| row.time_ms != forget.id))
    );
    let mut export = plus_one(&collection);
    export.cards.retain(|card| card.id != REVIEW_CARD_NEW_LATE);
    export.notes.retain(|note| note.id != 1_705_000_000_004);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &removing());
    assert_eq!(done.plan.cards_removed, 1);
    assert_eq!(done.imported.summary.conflicts_dropped, Some(0));
    let after = collection_inputs(session.store()).unwrap().inputs.cards;
    assert!(
        after[&REVIEW_CARD_NEW_LATE]
            .anki_rows
            .iter()
            .any(|row| row.time_ms == forget.id)
    );
}

#[test]
fn a_created_deck_does_not_take_the_id_of_a_deck_once_handed_over() {
    const DECK_GONE: i64 = 1_750_000_000_000;
    let mut collection = AnkiFixture::review_deck();
    collection.decks.push(AnkiDeck {
        id: DECK_GONE,
        name: "Eski".to_string(),
        mtime_secs: 0,
        usn: 0,
        kind: AnkiDeckKind::Normal,
    });
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    session.deck_handover(DECK_GONE).unwrap();
    // The deck deleted in Anki: its id is free in the collection, but was Shuhari's.
    AnkiFixture::review_deck().write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(package_one_deck("Yeni", DECK_GONE, &[])),
    );
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.decks[0].deck_id, Some(DECK_GONE + 1));
    assert!(done.plan.decks[0].created);
}

/// A collection deck id as high as ids go, held by Anki: a deck created with a fresh id is refused rather than wrapped, and one that keeps its own id needs no fresh one.
#[test]
fn a_fresh_deck_id_beyond_the_highest_is_refused_not_wrapped() {
    let mut collection = AnkiFixture::review_deck();
    collection.decks.push(AnkiDeck {
        id: i64::MAX,
        name: "Sonuncu".to_string(),
        mtime_secs: 0,
        usn: 0,
        kind: AnkiDeckKind::Normal,
    });
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "taken.apkg",
        &PackageFixture::new(package_one_deck("Yeni", FIXTURE_DECK_FILTERED, &[])),
    );
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(detail.contains(&i64::MAX.to_string()), "{detail}");
    let package = package_write(
        &scene,
        "free.apkg",
        &PackageFixture::new(package_one_deck("Yeni", 1_790_000_000_011, &[])),
    );
    let done = deck_import(&mut session, &package, &options());
    assert_eq!(done.plan.decks[0].deck_id, Some(1_790_000_000_011));
}

#[test]
fn a_card_after_a_new_card_due_as_late_as_dues_go_is_refused_not_wrapped() {
    let mut collection = AnkiFixture::review_deck();
    collection
        .cards
        .iter_mut()
        .find(|card| card.id == REVIEW_CARD_NEW_LATE)
        .unwrap()
        .due = i64::MAX;
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    let mut export = plus_one(&collection);
    export
        .cards
        .iter_mut()
        .find(|card| card.id == REVIEW_CARD_NEW_LATE)
        .unwrap()
        .due = 5;
    // Learned in the package: placed after the collection's new cards.
    let card = export
        .cards
        .iter_mut()
        .find(|card| card.id == CARD_NEW)
        .unwrap();
    card.kind = 2;
    card.queue = 2;
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let detail = clash_detail(error_user(session.deck_import(&package, &options())));
    assert!(detail.contains(&CARD_NEW.to_string()), "{detail}");
}

/// Merged into nothing, the base is an empty collection of Anki's own layout: nothing of the package but what the merge takes reaches the snapshot.
#[test]
fn a_first_deck_import_takes_nothing_of_the_package_but_what_it_merges() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    let root = tempfile::tempdir().unwrap();
    let collection = root.path().join("c.anki2");
    let fixture = package_one_deck("Yeni", 1_790_000_000_012, &[]);
    fixture.write(&collection);
    support::collection_execute(
        &collection,
        "CREATE TABLE stray (x); INSERT INTO stray VALUES (1); INSERT INTO deck_config VALUES (7, 'Mine', 0, 0, x''); INSERT INTO tags VALUES ('stray', 0, 0, NULL); INSERT INTO config VALUES ('stray', 0, 0, x'00');",
    );
    let mut members = PackageFixture::new(fixture).members();
    members
        .iter_mut()
        .find(|member| member.name == "collection.anki21b")
        .unwrap()
        .bytes = support::zstd_encode(&std::fs::read(&collection).unwrap());
    let package = scene.scene.root.path().join("deck.apkg");
    support::package_members_write(&package, &members);
    deck_import(&mut session, &package, &options());
    let snapshot = snapshot_latest(session.store());
    let schema = |path: &Path| -> Vec<(String, String)> {
        let connection = rusqlite::Connection::open(path).unwrap();
        let mut statement = connection
            .prepare("SELECT type, name FROM sqlite_master ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let fresh = root.path().join("fresh.anki2");
    let connection = rusqlite::Connection::open(&fresh).unwrap();
    connection
        .create_collation("unicase", unicase_compare)
        .unwrap();
    connection
        .execute_batch(shuhari_core::anki_read::ANKI_SCHEMA_18)
        .unwrap();
    drop(connection);
    assert_eq!(schema(snapshot.path()), schema(&fresh));
    for name in ["deck_config", "config", "tags", "graves", "revlog"] {
        assert_eq!(
            table(snapshot.path(), name),
            Vec::<Vec<Value>>::new(),
            "{name}"
        );
    }
    assert_eq!(table(snapshot.path(), "col").len(), 1);
    assert_eq!(table(snapshot.path(), "notes").len(), 1);
}

#[test]
fn a_merge_other_devices_could_never_fetch_is_refused_before_it_is_recorded() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let package = package_write(
        &scene,
        "deck.apkg",
        &PackageFixture::new(turkish_plus_one()).with_media("kalem.jpg", b"pen"),
    );
    let events = session.store().events().unwrap().len();
    for (limits, what) in [
        (
            PackageLimits {
                snapshot_uncompressed_max: 4096,
                ..PackageLimits::DEFAULT
            },
            "decompressed",
        ),
        (
            PackageLimits {
                snapshot_bytes_max: 100,
                ..PackageLimits::DEFAULT
            },
            "snapshot",
        ),
        (
            PackageLimits {
                manifest_bytes_max: 10,
                ..PackageLimits::DEFAULT
            },
            "manifest",
        ),
    ] {
        let options = DeckImportOptions {
            remove_missing: false,
            limits,
        };
        match error_user(session.deck_import(&package, &options)) {
            ErrorUser::DeckImportTooLarge { what: found, .. } => {
                assert!(found.contains(what), "{found}")
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(session.store().events().unwrap().len(), events);
    }
    // The defaults are the sizes a store sends.
    assert_eq!(
        (
            PackageLimits::DEFAULT.snapshot_bytes_max,
            PackageLimits::DEFAULT.snapshot_uncompressed_max,
            PackageLimits::DEFAULT.manifest_bytes_max
        ),
        (
            shuhari_core::store_file::FILE_SNAPSHOT_SIZE_MAX,
            shuhari_core::store_file::FILE_SNAPSHOT_UNCOMPRESSED_MAX,
            shuhari_core::store_file::FILE_MANIFEST_SIZE_MAX
        )
    );
}

/// A note with one card missing from the package in a merged deck, and another card that stays (another ord, in another deck), keeps its row when the missing card is removed.
#[test]
fn a_note_that_still_has_a_card_is_not_removed() {
    const NOTETYPE_TWO: i64 = 1_600_000_000_008;
    const NOTE_TWO: i64 = 1_705_000_000_008;
    let mut collection = AnkiFixture::review_deck();
    let mut two = collection.notetypes[0].clone();
    two.id = NOTETYPE_TWO;
    two.name = "Basic (and reversed)".to_string();
    let mut reverse = two.templates[0].clone();
    reverse.ord = 1;
    reverse.name = "Card 2".to_string();
    reverse.q_format = "{{Back}}".to_string();
    two.templates.push(reverse);
    collection.notetypes.push(two);
    let mut note = note_basic(NOTE_TWO, "kapı", "door");
    note.mid = NOTETYPE_TWO;
    collection.notes.push(note);
    collection
        .cards
        .push(card_turkish(1_710_000_000_081, NOTE_TWO, Some(7)));
    let mut other = card_turkish(1_710_000_000_082, NOTE_TWO, Some(8));
    other.ord = 1;
    other.did = FIXTURE_DECK_DEFAULT;
    collection.cards.push(other);
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    let mut export = plus_one(&collection);
    export.cards.retain(|card| card.nid != NOTE_TWO);
    export.notes.retain(|note| note.id != NOTE_TWO);
    export
        .notetypes
        .retain(|notetype| notetype.id != NOTETYPE_TWO);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let done = deck_import(&mut session, &package, &removing());
    assert_eq!((done.plan.cards_removed, done.plan.notes_removed), (1, 0));
    let index = session.store().index().unwrap();
    assert!(index.card(1_710_000_000_081).unwrap().is_none());
    assert!(index.card(1_710_000_000_082).unwrap().is_some());
    assert!(index.note(NOTE_TWO).unwrap().is_some());
}

/// A card missing from the package whose question is only a picture is listed by its note's sort field, or failing that by its first field with any text.
#[test]
fn a_missing_card_whose_question_is_a_picture_is_listed_by_its_sort_field() {
    let mut collection = AnkiFixture::review_deck();
    collection
        .notes
        .iter_mut()
        .find(|note| note.id == 1_705_000_000_006)
        .unwrap()
        .fields = vec!["<img src=\"face.jpg\">".to_string(), "Ayşe".to_string()];
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    let mut export = plus_one(&collection);
    export.cards.retain(|card| card.id != REVIEW_CARD_SUSPENDED);
    export.notes.retain(|note| note.id != 1_705_000_000_006);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export.clone()));
    let question = |session: &mut Session| {
        session
            .store()
            .deck_import_preview(&package, &options())
            .unwrap()
            .cards_missing[0]
            .question
            .clone()
    };
    // The fixture's sort field is the picture's markup: no text, so the first field with any.
    assert_eq!(question(&mut session), "Ayşe");
    support::collection_execute(
        &scene.scene.collection,
        "UPDATE notes SET sfld = 'Ayşe Yılmaz' WHERE id = 1705000000006;",
    );
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(question(&mut session), "Ayşe Yılmaz");
}

/// A missing card's question reads with a space where a block tag or a line break stood, so that two lines are two words; inline tags part nothing.
#[test]
fn a_missing_card_whose_question_has_lines_is_listed_with_a_space_between_them() {
    let mut collection = AnkiFixture::review_deck();
    collection
        .notes
        .iter_mut()
        .find(|note| note.id == 1_705_000_000_006)
        .unwrap()
        .fields = vec![
        "<div>el<b>ma</b></div><div>kırmızı</div>bir<br>iki".to_string(),
        "apple".to_string(),
    ];
    let scene = SessionScene::with_fixture(&collection);
    let mut session = scene.session();
    let mut export = plus_one(&collection);
    export.cards.retain(|card| card.id != REVIEW_CARD_SUSPENDED);
    export.notes.retain(|note| note.id != 1_705_000_000_006);
    let package = package_write(&scene, "deck.apkg", &PackageFixture::new(export));
    let plan = session
        .store()
        .deck_import_preview(&package, &options())
        .unwrap();
    assert_eq!(plan.cards_missing[0].question, "elma kırmızı bir iki");
}

#[test]
fn a_listing_of_missing_cards_is_capped_and_each_question_cut_where_it_is_long() {
    use shuhari_core::deck_import::{
        DECK_IMPORT_MISSING_LISTED, DECK_IMPORT_QUESTION_CHARS, DeckImportCardMissing,
    };
    let missing = |card_id: i64, question: String| DeckImportCardMissing {
        card_id,
        deck_id: FIXTURE_DECK_TURKISH,
        question,
    };
    let exact = "ş".repeat(DECK_IMPORT_QUESTION_CHARS);
    assert_eq!(missing(1, exact.clone()).question_short(), exact);
    let long = missing(1, format!("{exact}ğ")).question_short();
    assert_eq!(long, format!("{exact}…"));
    let mut plan = DeckImportPlan {
        package_file_name: "deck.apkg".to_string(),
        package_sha256: String::new(),
        base_import_event_id: None,
        remove_missing: false,
        decks: Vec::new(),
        notetypes_added: Vec::new(),
        notetypes_changed: Vec::new(),
        notes_added: 0,
        notes_changed: 0,
        notes_removed: 0,
        cards_added: 0,
        cards_missing: Vec::new(),
        cards_removed: 0,
        cards_support_changed: 0,
        media_added: 0,
        revlog_not_imported: 0,
    };
    assert_eq!(plan.cards_missing_listed(), (&[][..], 0));
    plan.cards_missing = (0..DECK_IMPORT_MISSING_LISTED as i64 + 3)
        .map(|id| missing(id, format!("q{id}")))
        .collect();
    let (listed, more) = plan.cards_missing_listed();
    assert_eq!(listed, &plan.cards_missing[..DECK_IMPORT_MISSING_LISTED]);
    assert_eq!(more, 3);
}
