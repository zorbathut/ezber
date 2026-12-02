mod support;

use rusqlite::Connection;
use shuhari_core::ErrorUser;
use shuhari_core::anki_index::RevlogClassification;
use shuhari_core::anki_index::{AnkiIndex, IndexRebuildReason};
use shuhari_core::anki_snapshot::snapshot_path;
use shuhari_core::efficiency::EfficiencyStored;
use shuhari_core::event::{EventBody, EventImport};
use shuhari_core::store::AnkiImportReplace;
use shuhari_core::store::{Store, StoreOpenMode, StorePaths};
use shuhari_core::store_event::event_export_jsonl;
use shuhari_core::store_file::{FileKind, file_path, file_write};
use support::{
    AnkiFixture, FIXTURE_CARD_FILTERED, FIXTURE_DECK_FILTERED, FIXTURE_DECK_TURKISH, Scene,
    error_user, revlog_row, store_open, store_open_mode,
};

const ROW_KEPT: i64 = 1_720_000_000_001;
const ROW_CHANGED: i64 = 1_720_000_000_002;
const ROW_USN_ONLY: i64 = 1_720_000_000_003;
const ROW_VANISHING: i64 = 1_720_000_000_004;
const ROW_NEW: i64 = 1_720_000_000_100;

fn counts(import: &EventImport) -> (u64, u64, u64, u64) {
    (
        import.revlog_new,
        import.revlog_changed,
        import.revlog_vanished,
        import.revlog_reappeared,
    )
}

/// Four imports: the standard collection; then one row changed, one changed only in `usn`, one removed and one added; then the removed row back; then the same file again.
fn scene_with_history() -> (Scene, Store, Vec<EventImport>) {
    let mut fixture = AnkiFixture::standard();
    let scene = Scene::with_fixture(&fixture);
    let mut store = store_open(&scene.data);
    let mut summaries = vec![
        store
            .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
            .unwrap()
            .summary,
    ];

    fixture.revlog_mut(ROW_CHANGED).ivl = 9;
    fixture.revlog_mut(ROW_USN_ONLY).usn = 99;
    let vanishing = fixture
        .revlog
        .iter()
        .position(|row| row.id == ROW_VANISHING)
        .unwrap();
    let vanished_row = fixture.revlog.remove(vanishing);
    fixture
        .revlog
        .push(revlog_row(ROW_NEW, 1_710_000_000_001, 2));
    fixture.write(&scene.collection);
    summaries.push(
        store
            .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
            .unwrap()
            .summary,
    );

    fixture.revlog.push(vanished_row);
    fixture.write(&scene.collection);
    summaries.push(
        store
            .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
            .unwrap()
            .summary,
    );

    summaries.push(
        store
            .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
            .unwrap()
            .summary,
    );
    (scene, store, summaries)
}

#[test]
fn index_classifies_revlog_rows_across_snapshots() {
    let (_scene, _store, summaries) = scene_with_history();
    assert_eq!(
        counts(&summaries[0]),
        (7, 0, 0, 0),
        "everything is new at the first import"
    );
    assert_eq!(
        counts(&summaries[1]),
        (1, 1, 1, 0),
        "one new, one changed (the usn-only change does not count), one vanished"
    );
    assert_eq!(
        counts(&summaries[2]),
        (0, 0, 0, 1),
        "the vanished row is back, unchanged"
    );
    assert_eq!(counts(&summaries[3]), (0, 0, 0, 0));
    assert_eq!(summaries[3].snapshot_sha256, summaries[2].snapshot_sha256);
}

#[test]
fn index_reports_vanished_rows_with_where_they_were_last_seen() {
    let mut fixture = AnkiFixture::standard();
    let scene = Scene::with_fixture(&fixture);
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    fixture.revlog.retain(|row| row.id != ROW_VANISHING);
    fixture.write(&scene.collection);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();

    let vanished = store.index().unwrap().revlog_vanished().unwrap();
    assert_eq!(vanished.len(), 1);
    assert_eq!(
        vanished[0].row,
        revlog_row(ROW_VANISHING, 1_710_000_000_002, 4)
    );
    assert_eq!(vanished[0].last_seen_event_id, first.event.event_id);
    assert_eq!(
        vanished[0].last_seen_snapshot_sha256,
        first.summary.snapshot_sha256
    );
    let current = store.index().unwrap().revlog_current().unwrap();
    assert_eq!(current.len(), 6);
    assert!(current.iter().all(|row| row.id != ROW_VANISHING));
    assert_eq!(store.index().unwrap().counts().unwrap().revlog_vanished, 1);
}

#[test]
fn index_reappeared_row_is_current_again() {
    let (_scene, mut store, _) = scene_with_history();
    let current = store.index().unwrap().revlog_current().unwrap();
    assert!(current.iter().any(|row| row.id == ROW_VANISHING));
    assert!(store.index().unwrap().revlog_vanished().unwrap().is_empty());
}

#[test]
fn index_current_revlog_is_the_latest_version_of_each_row() {
    let (_scene, mut store, _) = scene_with_history();
    let current = store.index().unwrap().revlog_current().unwrap();
    let ids: Vec<i64> = current.iter().map(|row| row.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "rows come in id order");
    assert_eq!(
        current
            .iter()
            .find(|row| row.id == ROW_CHANGED)
            .unwrap()
            .ivl,
        9
    );
    assert_eq!(
        current
            .iter()
            .find(|row| row.id == ROW_USN_ONLY)
            .unwrap()
            .usn,
        99
    );
    assert_eq!(
        current.iter().find(|row| row.id == ROW_KEPT).unwrap(),
        &revlog_row(ROW_KEPT, 1_710_000_000_001, 3)
    );
    assert!(current.iter().any(|row| row.id == ROW_NEW));
}

#[test]
fn index_filtered_deck_card_reports_its_home_deck() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let cards = store.index().unwrap().cards().unwrap();
    let card = cards
        .iter()
        .find(|card| card.id == FIXTURE_CARD_FILTERED)
        .unwrap();
    assert_eq!(card.did, FIXTURE_DECK_FILTERED);
    assert_eq!(card.deck_home(), FIXTURE_DECK_TURKISH);
    let decks = store.index().unwrap().decks().unwrap();
    assert_eq!(
        decks.iter().find(|deck| deck.id == card.did).unwrap().kind,
        shuhari_core::anki_read::AnkiDeckKind::Filtered
    );
    let others: Vec<_> = cards
        .iter()
        .filter(|card| card.id != FIXTURE_CARD_FILTERED)
        .collect();
    assert!(others.iter().all(|card| card.deck_home() == card.did));
}

#[derive(Debug, PartialEq)]
struct IndexAnswers {
    imports: Vec<shuhari_core::anki_index::IndexImport>,
    cards: Vec<shuhari_core::anki_read::AnkiCard>,
    notes: Vec<shuhari_core::anki_read::AnkiNote>,
    decks: Vec<shuhari_core::anki_read::AnkiDeck>,
    notetypes: Vec<shuhari_core::anki_read::AnkiNotetype>,
    revlog_current: Vec<shuhari_core::anki_read::AnkiRevlog>,
    revlog_vanished: Vec<shuhari_core::anki_index::RevlogVanished>,
    revlog_history: Vec<shuhari_core::anki_index::RevlogHistory>,
    counts: shuhari_core::anki_index::IndexCounts,
    answer_shares: std::collections::BTreeMap<i64, shuhari_core::guessable::GuessableShare>,
}

fn answers(index: &AnkiIndex) -> IndexAnswers {
    IndexAnswers {
        imports: index.imports().unwrap(),
        cards: index.cards().unwrap(),
        notes: index.notes().unwrap(),
        decks: index.decks().unwrap(),
        notetypes: index.notetypes().unwrap(),
        revlog_current: index.revlog_current().unwrap(),
        revlog_vanished: index.revlog_vanished().unwrap(),
        revlog_history: index.revlog_history().unwrap(),
        counts: index.counts().unwrap(),
        answer_shares: index.card_answer_shares().unwrap(),
    }
}

#[test]
fn index_deleted_and_rebuilt_gives_identical_answers() {
    // A history in which a row vanishes and stays vanished, so the rebuilt vanished list is not trivially empty.
    let mut fixture = AnkiFixture::standard();
    let scene = Scene::with_fixture(&fixture);
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    fixture.revlog_mut(ROW_CHANGED).factor = 1300;
    fixture.revlog.retain(|row| row.id != ROW_VANISHING);
    fixture.notes[0].fields[1] = "a book".to_string();
    fixture.write(&scene.collection);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let before = answers(store.index().unwrap());
    assert_eq!(before.revlog_vanished.len(), 1);
    assert_eq!(before.imports.len(), 3);
    drop(store);

    std::fs::remove_file(StorePaths::new(&scene.data).index).unwrap();
    let mut store = store_open(&scene.data);
    assert_eq!(answers(store.index().unwrap()), before);
    assert_eq!(store.index_rebuilt(), Some(&IndexRebuildReason::Missing));

    // The classification recomputed from the snapshots alone, during the rebuild, equals what each import event recorded.
    let recorded: Vec<(u64, u64, u64, u64)> = store
        .events()
        .unwrap()
        .iter()
        .map(|event| match event.body().unwrap() {
            EventBody::Import(import) => counts(&import),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    let recomputed: Vec<(u64, u64, u64, u64)> = store
        .index()
        .unwrap()
        .revlog_classifications()
        .unwrap()
        .iter()
        .map(|(_, c)| (c.new, c.changed, c.vanished, c.reappeared))
        .collect();
    assert_eq!(recomputed, vec![(7, 0, 0, 0), (0, 1, 1, 0), (0, 0, 0, 0)]);
    assert_eq!(recorded, recomputed);
    assert!(store.index_inconsistencies().unwrap().is_empty());
}

#[test]
fn index_rebuild_reports_an_import_whose_recorded_counts_disagree() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    // A second import of the same snapshot (after the first in the fold, by its time) whose writer recorded counts the snapshots do not bear out.
    let mut wrong: serde_json::Value = serde_json::from_str(&first.event.payload).unwrap();
    wrong["revlog_new"] = serde_json::json!(3);
    Connection::open(StorePaths::new(&scene.data).log)
        .unwrap()
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES ('foreign', 'other', 1, ?1, 0, 'import', ?2)",
            rusqlite::params![first.event.time_ms + 1, wrong.to_string()],
        )
        .unwrap();
    // The index then lags the log by that import, which it applies on opening.
    let mut store = store_open(&scene.data);
    let inconsistencies = store.index_inconsistencies().unwrap();
    assert_eq!(store.index_rebuilt(), None);
    assert_eq!(inconsistencies.len(), 1);
    assert_eq!(inconsistencies[0].seq, 2);
    assert_eq!(
        inconsistencies[0].recorded,
        RevlogClassification {
            new: 3,
            changed: 0,
            vanished: 0,
            reappeared: 0
        }
    );
    assert_eq!(
        inconsistencies[0].recomputed,
        RevlogClassification {
            new: 0,
            changed: 0,
            vanished: 0,
            reappeared: 0
        }
    );
}

#[test]
fn index_missing_snapshot_fails_the_index_but_not_the_log() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.data);
    std::fs::remove_file(snapshot_path(&paths, &imported.summary.snapshot_sha256)).unwrap();
    std::fs::remove_file(&paths.index).unwrap();

    let mut store = store_open_mode(&scene.data, StoreOpenMode::ReadOnly)
        .expect("the log opens without its cache");
    let events = store.events().unwrap();
    assert_eq!(events, vec![imported.event.clone()]);
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap().lines().count(), 1);
    let snapshot = snapshot_path(&paths, &imported.summary.snapshot_sha256);
    assert!(matches!(
        error_user(store.index().map(|_| ())),
        ErrorUser::StoreFileMissing { kind: FileKind::Snapshot, path } if path == snapshot
    ));
    assert!(
        !paths.index.exists(),
        "a failed rebuild leaves no partial index"
    );
    drop(store);

    // An import, which needs the index, is refused the same way, unless it brings the missing snapshot back.
    let mut fixture = AnkiFixture::standard();
    fixture.revlog.retain(|row| row.id != ROW_VANISHING);
    let changed = scene.root.path().join("changed.anki2");
    fixture.write(&changed);
    let mut store = store_open(&scene.data);
    assert!(matches!(
        error_user(store.anki_import(&changed, AnkiImportReplace::IfNoDeckImport)),
        ErrorUser::StoreFileMissing { .. }
    ));
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .expect("importing the same collection again restores its snapshot");
    assert_eq!(store.index().unwrap().imports().unwrap().len(), 2);
}

/// A store copied by hand without its files, or a log restored beside files that do not reach so far: what needs the index fails, naming the file missing, until the file is put back.
#[test]
fn index_works_again_once_a_missing_file_is_put_back() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.data);
    let kept = scene.root.path().join("kept");
    std::fs::create_dir(&kept).unwrap();
    for (kind, name) in [
        (FileKind::Snapshot, &imported.summary.snapshot_sha256),
        (FileKind::Manifest, &imported.media.manifest_sha256),
    ] {
        let path = file_path(&paths, kind, name);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&paths.index).unwrap();
        let mut store = store_open(&scene.data);
        let error = error_user(store.index().map(|_| ()));
        assert!(
            matches!(&error, ErrorUser::StoreFileMissing { kind: missing, path: named } if *missing == kind && *named == path),
            "{error:?}"
        );
        assert!(error.to_string().contains(name.as_str()), "{error}");
        assert!(error.to_string().contains("missing"), "{error}");
        file_write(&paths, kind, name, &bytes).unwrap();
        store
            .index()
            .expect("the index builds once the file is back");
    }
}

#[test]
fn index_version_mismatch_forces_rebuild() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let before = answers(store.index().unwrap());
    drop(store);
    {
        // Pretend an older build wrote this index, and plant a difference a rebuild would undo.
        let connection = Connection::open(StorePaths::new(&scene.data).index).unwrap();
        connection
            .execute(
                "UPDATE index_meta SET value = value - 1 WHERE key = 'index_version'",
                [],
            )
            .unwrap();
        connection.execute("DELETE FROM card", []).unwrap();
    }
    let mut store = store_open(&scene.data);
    assert_eq!(answers(store.index().unwrap()), before);
    assert!(
        matches!(
            store.index_rebuilt(),
            Some(IndexRebuildReason::Version { .. })
        ),
        "{:?}",
        store.index_rebuilt()
    );
}

#[test]
fn index_lacking_a_table_of_its_version_is_rebuilt() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let before = answers(store.index().unwrap());
    drop(store);
    let index_path = StorePaths::new(&scene.data).index;
    let tables: Vec<String> = {
        let connection = Connection::open(&index_path).unwrap();
        let mut statement = connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name != 'index_meta' ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(
        tables.contains(&"efficiency_table".to_string()),
        "{tables:?}"
    );
    for table in &tables {
        {
            // An index recording this version with one of its tables gone, as a development build of this version could leave it.
            let connection = Connection::open(&index_path).unwrap();
            connection
                .execute(&format!("DROP TABLE {table}"), [])
                .unwrap();
        }
        let mut store = store_open(&scene.data);
        assert_eq!(answers(store.index().unwrap()), before, "{table}");
        assert_eq!(
            store.index().unwrap().efficiency_table_read().unwrap(),
            None
        );
        assert_eq!(
            store.index_rebuilt(),
            Some(&IndexRebuildReason::Unreadable {
                detail: format!("it has no {table} table")
            })
        );
    }
}

#[test]
fn index_fresh_index_is_reused() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    let mut store = store_open(&scene.data);
    store.index().unwrap();
    assert_eq!(store.index_rebuilt(), None);
}

/// A table as the index stores it, made up: the index keeps whatever it is given.
fn efficiency_planted() -> EfficiencyStored {
    EfficiencyStored {
        key: "test-key".to_string(),
        entries: "test-entries".to_string(),
    }
}

#[test]
fn index_missing_the_latest_imports_applies_them() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .index()
        .unwrap()
        .efficiency_table_write(&efficiency_planted())
        .unwrap();
    drop(store);
    let index_path = StorePaths::new(&scene.data).index;
    let stale = scene.root.path().join("stale-index.db");
    std::fs::copy(&index_path, &stale).unwrap();
    // Another random seed, so that the event ids drawn differ from the first opening's; a clock a day on.
    let mut store =
        support::store_open_at(&scene.data, support::FAKE_CLOCK_START_MS + 86_400_000, 2);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let before = answers(store.index().unwrap());
    let imports = store.index().unwrap().imports().unwrap();
    drop(store);
    // An index that has not seen the latest imports, as after a crash between appending an event and committing the index, or after imports arrived from another store.
    std::fs::copy(&stale, &index_path).unwrap();
    let mut store = store_open(&scene.data);
    assert_eq!(answers(store.index().unwrap()), before);
    assert_eq!(store.index().unwrap().imports().unwrap(), imports);
    assert_eq!(
        store.index_rebuilt(),
        None,
        "brought up to date, not rebuilt"
    );
    assert_eq!(
        store.index().unwrap().efficiency_table_read().unwrap(),
        Some(efficiency_planted())
    );
}

#[test]
fn index_whose_imports_are_not_a_start_of_the_log_s_is_rebuilt_keeping_its_efficiency_table() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let second = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .index()
        .unwrap()
        .efficiency_table_write(&efficiency_planted())
        .unwrap();
    drop(store);
    // An import from another store stamped between the two: the fold puts it second, where the index applied this store's second import.
    Connection::open(StorePaths::new(&scene.data).log)
        .unwrap()
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES ('foreign', 'other', 1, ?1, 0, 'import', ?2)",
            rusqlite::params![first.event.time_ms, first.event.payload],
        )
        .unwrap();
    assert!(first.event.time_ms < second.event.time_ms);
    let mut store = store_open(&scene.data);
    let imports: Vec<String> = store
        .index()
        .unwrap()
        .imports()
        .unwrap()
        .into_iter()
        .map(|import| import.event_id)
        .collect();
    assert_eq!(store.index_rebuilt(), Some(&IndexRebuildReason::Imports));
    assert_eq!(
        imports,
        [
            first.event.event_id.as_str(),
            "foreign",
            second.event.event_id.as_str()
        ]
    );
    assert_eq!(
        store.index().unwrap().efficiency_table_read().unwrap(),
        Some(efficiency_planted()),
        "the table depends on no import"
    );
}

/// Rendering every card of a collection, with each note type's CSS processed once, finds what rendering each card alone finds: the same cards unsupported for the same reasons, the same media.
#[test]
fn every_card_rendered_together_is_as_each_rendered_alone() {
    use shuhari_core::anki_render::{anki_card_render, anki_cards_render};
    let mut fixture = AnkiFixture::media();
    // A second note type whose CSS is refused, and cards of both.
    let mut refused = fixture.notetypes[0].clone();
    refused.id = 1_600_000_000_009;
    refused.name = "Refused".to_string();
    refused.css = "@import url(x.css);".to_string();
    fixture.notetypes.push(refused);
    let mut note = fixture.notes[1].clone();
    note.id = 1_705_000_000_009;
    note.guid = "refusedcss".to_string();
    note.mid = 1_600_000_000_009;
    fixture.notes.push(note);
    let mut card = fixture.cards[1].clone();
    card.id = 1_710_000_000_009;
    card.nid = 1_705_000_000_009;
    fixture.cards.push(card);
    let scene = Scene::with_fixture(&fixture);
    let content = shuhari_core::anki_read::AnkiCollection::open(&scene.collection)
        .unwrap()
        .content()
        .unwrap();
    let together = anki_cards_render(&content);
    let base = shuhari_core::template::MediaBase::new("shuhari-listing:/").unwrap();
    let mut unsupported = Vec::new();
    let mut media = std::collections::BTreeSet::new();
    for card in &content.cards {
        let note = content.notes.iter().find(|note| note.id == card.nid);
        let notetype = note.and_then(|note| content.notetypes.iter().find(|t| t.id == note.mid));
        match anki_card_render(card, note, notetype, &base) {
            Ok(rendered) => media.extend(rendered.media().iter().cloned()),
            Err(reason) => unsupported.push((card.id, reason)),
        }
    }
    assert_eq!(together.unsupported, unsupported);
    assert_eq!(together.media, media);
    assert!(unsupported.iter().any(|(id, _)| *id == 1_710_000_000_009));
    assert!(media.contains("paper.jpg"));
}
