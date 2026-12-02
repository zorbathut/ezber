mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::Path;

use shuhari_core::anki_snapshot::{SnapshotStored, snapshot_path};
use shuhari_core::event::EventBody;
use shuhari_core::store::{AnkiImported, StorePaths};
use shuhari_core::{Error, ErrorUser};
use support::{
    AnkiFixture, Scene, collection_execute, dir_names, dir_state, error_user, path_with_suffix,
    sha256_hex, store_open,
};

fn decompress(path: &Path) -> Vec<u8> {
    zstd::stream::decode_all(std::fs::File::open(path).unwrap()).unwrap()
}

#[test]
fn snapshot_is_named_by_hash_of_a_standalone_delete_mode_file() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.snapshot, SnapshotStored::New);
    let paths = StorePaths::new(&scene.data);
    let names = dir_names(&paths.snapshots);
    assert_eq!(
        names,
        vec![format!("{}.anki2.zst", imported.summary.snapshot_sha256)]
    );
    let stored = snapshot_path(&paths, &imported.summary.snapshot_sha256);
    let bytes = decompress(&stored);
    assert_eq!(sha256_hex(&bytes), imported.summary.snapshot_sha256);
    // Bytes 18 and 19 of the header are the file format write and read versions: 1 for rollback-journal (DELETE) mode, 2 for WAL.
    assert_eq!(&bytes[18..20], &[1, 1]);
    // The source, as Anki leaves it, is marked WAL.
    assert_eq!(&std::fs::read(&scene.collection).unwrap()[18..20], &[2, 2]);
}

// This holds within one build: the hash also depends on the bundled SQLite version (see `anki_snapshot`).
#[test]
fn snapshot_unchanged_collection_stores_no_new_file_but_records_an_import() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let second = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(second.snapshot, SnapshotStored::Existing);
    assert_eq!(
        first.summary.snapshot_sha256,
        second.summary.snapshot_sha256
    );
    assert_eq!(dir_names(&StorePaths::new(&scene.data).snapshots).len(), 1);
    let events = store.events().unwrap();
    assert_eq!(events.len(), 2);
    assert!(matches!(events[1].body().unwrap(), EventBody::Import(_)));
}

#[test]
fn snapshot_damaged_existing_file_is_replaced() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let stored = snapshot_path(
        &StorePaths::new(&scene.data),
        &first.summary.snapshot_sha256,
    );
    let good = std::fs::read(&stored).unwrap();
    std::fs::write(&stored, b"not zstd at all").unwrap();
    let second = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(second.snapshot, SnapshotStored::Replaced);
    assert_eq!(
        sha256_hex(&decompress(&stored)),
        first.summary.snapshot_sha256
    );
    assert_eq!(std::fs::read(&stored).unwrap(), good);
}

#[test]
fn snapshot_changed_collection_stores_a_second_file() {
    let mut fixture = AnkiFixture::standard();
    let scene = Scene::with_fixture(&fixture);
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    fixture.revlog_mut(1_720_000_000_001).usn = 77;
    fixture.write(&scene.collection);
    let second = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(second.snapshot, SnapshotStored::New);
    assert_eq!(dir_names(&StorePaths::new(&scene.data).snapshots).len(), 2);
}

fn assert_refused_without_trace(
    scene: &Scene,
    result: Result<AnkiImported, Error>,
    expected: fn(&ErrorUser) -> bool,
) {
    let error = error_user(result);
    assert!(expected(&error), "wrong error: {error:?}");
    let paths = StorePaths::new(&scene.data);
    assert!(
        dir_names(&paths.snapshots).is_empty(),
        "a refused import stores no snapshot"
    );
    assert!(
        dir_names(&paths.tmp).is_empty(),
        "a refused import leaves no scratch file"
    );
    let store = store_open(&scene.data);
    assert!(
        store.events().unwrap().is_empty(),
        "a refused import writes no event"
    );
}

fn import_once(scene: &Scene, source: &Path) -> Result<AnkiImported, Error> {
    let mut store = store_open(&scene.data);
    store.anki_import(source, AnkiImportReplace::IfNoDeckImport)
}

#[test]
fn snapshot_other_schema_versions_are_refused() {
    for version in [11, 17, 19] {
        let mut fixture = AnkiFixture::standard();
        fixture.schema_version = version;
        let scene = Scene::with_fixture(&fixture);
        let result = import_once(&scene, &scene.collection);
        assert_refused_without_trace(
            &scene,
            result,
            |error| matches!(error, ErrorUser::AnkiSchemaUnsupported { found, .. } if *found != 18),
        );
    }
}

#[test]
fn snapshot_refused_when_wal_file_present() {
    let scene = Scene::new();
    std::fs::write(path_with_suffix(&scene.collection, "-wal"), b"").unwrap();
    let before = dir_state(scene.collection.parent().unwrap());
    let result = import_once(&scene, &scene.collection);
    assert_refused_without_trace(&scene, result, |error| {
        matches!(error, ErrorUser::AnkiOpen { .. })
    });
    assert_eq!(dir_state(scene.collection.parent().unwrap()), before);
}

#[test]
fn snapshot_refused_when_rollback_journal_present() {
    let scene = Scene::new();
    std::fs::write(path_with_suffix(&scene.collection, "-journal"), b"").unwrap();
    let result = import_once(&scene, &scene.collection);
    assert_refused_without_trace(&scene, result, |error| {
        matches!(error, ErrorUser::AnkiOpen { .. })
    });
}

// Unix only: Windows lets only an administrator or a machine in developer mode make a symbolic link.
#[cfg(unix)]
#[test]
fn snapshot_symlinked_source_is_checked_at_its_target() {
    let scene = Scene::new();
    let elsewhere = scene.root.path().join("links");
    std::fs::create_dir(&elsewhere).unwrap();
    let link = elsewhere.join("collection.anki2");
    std::os::unix::fs::symlink(&scene.collection, &link).unwrap();

    // The journal sits beside the real file, not beside the link.
    let wal = path_with_suffix(&scene.collection, "-wal");
    std::fs::write(&wal, b"").unwrap();
    let result = import_once(&scene, &link);
    assert_refused_without_trace(&scene, result, |error| {
        matches!(error, ErrorUser::AnkiOpen { .. })
    });

    std::fs::remove_file(&wal).unwrap();
    let summary = import_once(&scene, &link).unwrap().summary;
    assert_eq!(summary.source_path, link.to_str().unwrap());
    assert_eq!(
        summary.source_path_canonical,
        dunce::canonicalize(&scene.collection)
            .unwrap()
            .to_str()
            .unwrap()
    );
}

#[test]
fn snapshot_refused_when_collection_missing() {
    let scene = Scene::new();
    let missing = scene.collection.with_file_name("no such collection.anki2");
    let result = import_once(&scene, &missing);
    assert_refused_without_trace(&scene, result, |error| {
        matches!(error, ErrorUser::AnkiMissing { .. })
    });
}

#[test]
fn snapshot_refused_when_not_a_collection() {
    let scene = Scene::new();
    let other = scene.collection.with_file_name("plain.sqlite");
    rusqlite::Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);")
        .unwrap();
    let garbage = scene.collection.with_file_name("garbage.anki2");
    std::fs::write(&garbage, vec![7u8; 8192]).unwrap();
    for path in [other, garbage] {
        let result = import_once(&scene, &path);
        assert_refused_without_trace(&scene, result, |error| {
            matches!(error, ErrorUser::AnkiNotCollection { .. })
        });
    }
}

#[test]
fn snapshot_refused_when_integrity_check_fails() {
    let scene = Scene::new();
    // Indexes on the `COLLATE unicase` name columns built in reverse order.
    AnkiFixture::standard()
        .write_with_collation(&scene.collection, |a, b| support::unicase_compare(b, a));
    let result = import_once(&scene, &scene.collection);
    assert_refused_without_trace(&scene, result, |error| {
        matches!(error, ErrorUser::AnkiIntegrity { .. })
    });
}

#[test]
fn snapshot_refused_when_an_integer_column_holds_a_real() {
    for (table, column, sql) in [
        (
            "revlog",
            "ivl",
            "UPDATE revlog SET ivl = 1.5 WHERE id = 1720000000002",
        ),
        (
            "cards",
            "due",
            "UPDATE cards SET due = 950.25 WHERE id = 1710000000001",
        ),
        // TEXT affinity would turn an integer into text, so a blob is what a text column can wrongly hold.
        (
            "notes",
            "flds",
            "UPDATE notes SET flds = x'6b69746170' WHERE id = 1705000000001",
        ),
    ] {
        let scene = Scene::new();
        collection_execute(&scene.collection, sql);
        let result = import_once(&scene, &scene.collection);
        assert_refused_without_trace(&scene, result, |error| {
            matches!(error, ErrorUser::AnkiCell { .. })
        });
        match error_user(import_once(&scene, &scene.collection)) {
            ErrorUser::AnkiCell {
                table: found_table,
                column: found_column,
                key,
                ..
            } => {
                assert_eq!((found_table, found_column), (table, column));
                assert!(sql.ends_with(&key), "the row is named: {key}");
            }
            other => panic!("expected AnkiCell, got {other:?}"),
        }
    }
}

#[test]
fn snapshot_leaves_source_directory_untouched() {
    let scene = Scene::new();
    let profile = scene.collection.parent().unwrap();
    // Anki can leave a shared-memory file behind with no WAL file, as the real profile has; it must be left alone too.
    std::fs::write(
        path_with_suffix(&scene.collection, "-shm"),
        vec![0u8; 32768],
    )
    .unwrap();
    let before = dir_state(profile);
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    assert_eq!(dir_state(profile), before);
}

#[test]
fn snapshot_handles_awkward_characters_in_paths() {
    let root = tempfile::tempdir().unwrap();
    // A `?` would end the path in the `file:` URI SQLite opens; Windows allows none in a name.
    let name = if cfg!(windows) {
        "User 1 #2 %20 x=y&immutable=0"
    } else {
        "User 1 #2 %20 ?x=y&immutable=0"
    };
    let profile = root.path().join(name);
    std::fs::create_dir(&profile).unwrap();
    let collection = profile.join("my collection.anki2");
    AnkiFixture::standard().write(&collection);
    let data = root.path().join("data dir with spaces");
    let before = dir_state(&profile);
    let mut store = store_open(&data);
    let imported = store
        .anki_import(&collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.source_path, collection.to_str().unwrap());
    assert_eq!(imported.summary.rows_revlog, 7);
    drop(store);
    assert_eq!(dir_state(&profile), before);
}

#[test]
fn snapshot_import_summary_counts_rows() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let summary = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap()
        .summary;
    assert_eq!(summary.anki_schema_version, 18);
    assert_eq!(summary.source_path, scene.collection.to_str().unwrap());
    assert_eq!(
        (
            summary.rows_revlog,
            summary.rows_cards,
            summary.rows_notes,
            summary.rows_decks,
            summary.rows_notetypes,
            summary.rows_graves
        ),
        (7, 3, 3, 3, 2, 2)
    );
}
