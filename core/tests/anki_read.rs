mod support;

use shuhari_core::ErrorUser;
use shuhari_core::anki_read::{AnkiCollection, AnkiContent, AnkiDeckKind, AnkiNotetypeKind};
use shuhari_core::anki_snapshot::snapshot_open;
use shuhari_core::store::AnkiImportReplace;
use shuhari_core::store::StorePaths;
use support::{
    AnkiFixture, FIXTURE_DECK_FILTERED, FIXTURE_NOTETYPE_CLOZE, Scene, dir_state, error_user,
    store_open,
};

fn content_of_import(fixture: &AnkiFixture) -> AnkiContent {
    let scene = Scene::with_fixture(fixture);
    let mut store = store_open(&scene.data);
    let sha = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap()
        .summary
        .snapshot_sha256;
    let snapshot = snapshot_open(&StorePaths::new(&scene.data), &sha).unwrap();
    snapshot.collection().content().unwrap()
}

fn sorted<T: Clone, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> Vec<T> {
    let mut items = items.to_vec();
    items.sort_by_key(key);
    items
}

#[test]
fn anki_read_returns_every_row_verbatim_in_id_order() {
    let fixture = AnkiFixture::standard();
    let content = content_of_import(&fixture);
    assert_eq!(content.schema_version, 18);
    assert_eq!(content.revlog, sorted(&fixture.revlog, |row| row.id));
    assert_eq!(content.cards, sorted(&fixture.cards, |card| card.id));
    assert_eq!(content.notes, sorted(&fixture.notes, |note| note.id));
    assert_eq!(content.decks, sorted(&fixture.decks, |deck| deck.id));
    assert_eq!(
        content.notetypes,
        sorted(&fixture.notetypes, |notetype| notetype.id)
    );
    assert_eq!(content.graves, 2);
}

#[test]
fn anki_read_decodes_protobuf_blobs() {
    let content = content_of_import(&AnkiFixture::standard());
    let filtered = content
        .decks
        .iter()
        .find(|deck| deck.id == FIXTURE_DECK_FILTERED)
        .unwrap();
    assert_eq!(filtered.kind, AnkiDeckKind::Filtered);
    assert_eq!(
        content
            .decks
            .iter()
            .filter(|deck| deck.kind == AnkiDeckKind::Normal)
            .count(),
        2
    );
    let cloze = content
        .notetypes
        .iter()
        .find(|notetype| notetype.id == FIXTURE_NOTETYPE_CLOZE)
        .unwrap();
    assert_eq!(cloze.kind, AnkiNotetypeKind::Cloze);
    assert_eq!(cloze.css, ".card { color: black; }");
    assert_eq!(cloze.templates[0].q_format, "{{cloze:Text}}");
    assert_eq!(
        cloze.templates[0].a_format,
        "{{cloze:Text}}<br>{{Back Extra}}"
    );
    assert_eq!(
        cloze
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>(),
        ["Text", "Back Extra"]
    );
}

#[test]
fn anki_read_splits_note_fields_and_keeps_empty_ones() {
    let content = content_of_import(&AnkiFixture::standard());
    let cloze_note = content
        .notes
        .iter()
        .find(|note| note.mid == FIXTURE_NOTETYPE_CLOZE)
        .unwrap();
    assert_eq!(
        cloze_note.fields,
        vec!["{{c1::Ankara}} is the capital".to_string(), String::new()]
    );
}

#[test]
fn anki_read_deck_name_human_joins_components() {
    let content = content_of_import(&AnkiFixture::standard());
    let names: Vec<String> = content.decks.iter().map(|deck| deck.name_human()).collect();
    assert_eq!(names, ["Default", "a languages::Türkçe", "Bfiltered"]);
}

#[test]
fn anki_read_refuses_unknown_notetype_kind() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let sha = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap()
        .summary
        .snapshot_sha256;
    let snapshot = snapshot_open(&StorePaths::new(&scene.data), &sha).unwrap();
    // Write a copy whose notetype config says kind 7 (field 1, varint) and read it back.
    let copy = scene.root.path().join("copy.anki2");
    std::fs::copy(snapshot.path(), &copy).unwrap();
    {
        let connection = rusqlite::Connection::open(&copy).unwrap();
        connection
            .execute(
                "UPDATE notetypes SET config = x'0807' WHERE id = ?1",
                [FIXTURE_NOTETYPE_CLOZE],
            )
            .unwrap();
    }
    let collection = AnkiCollection::open(&copy).unwrap();
    assert!(matches!(
        error_user(collection.content()),
        ErrorUser::AnkiFormat { .. }
    ));
}

#[test]
fn anki_read_opens_a_closed_collection_in_place_without_touching_it() {
    let fixture = AnkiFixture::standard();
    let scene = Scene::with_fixture(&fixture);
    let profile = scene.collection.parent().unwrap();
    let before = dir_state(profile);
    let content = AnkiCollection::open(&scene.collection)
        .unwrap()
        .content()
        .unwrap();
    assert_eq!(content.revlog.len(), fixture.revlog.len());
    assert_eq!(dir_state(profile), before);
}

// Unix only: Windows lets only an administrator or a machine in developer mode make a symbolic link.
#[cfg(unix)]
#[test]
fn anki_read_open_refuses_a_collection_with_a_journal_even_through_a_link() {
    use support::path_with_suffix;
    let scene = Scene::new();
    let link = scene.root.path().join("link.anki2");
    std::os::unix::fs::symlink(&scene.collection, &link).unwrap();
    for suffix in ["-wal", "-journal"] {
        let journal = path_with_suffix(&scene.collection, suffix);
        std::fs::write(&journal, b"").unwrap();
        for path in [&scene.collection, &link] {
            assert!(
                matches!(
                    error_user(AnkiCollection::open(path)),
                    ErrorUser::AnkiOpen { .. }
                ),
                "{suffix} via {path:?}"
            );
        }
        std::fs::remove_file(&journal).unwrap();
    }
    assert!(AnkiCollection::open(&link).is_ok());
}
