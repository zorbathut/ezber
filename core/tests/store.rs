mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use shuhari_core::ErrorUser;
use shuhari_core::event::EventBody;
use shuhari_core::store::{STORE_FORMAT_VERSION, Store, StoreBackup, StoreOpenMode, StorePaths};
use shuhari_core::store_event::{EVENT_FORMAT_VERSION, event_export_jsonl};
use support::{
    ClockFake, RandomFake, Scene, dir_names, error_user, store_open, store_open_at, store_open_mode,
};

#[test]
fn store_existing_mode_refuses_a_missing_store() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("nothing here");
    for mode in [StoreOpenMode::Existing, StoreOpenMode::ReadOnly] {
        assert!(matches!(
            error_user(store_open_mode(&dir, mode)),
            ErrorUser::StoreMissing { .. }
        ));
    }
    assert!(!dir.exists(), "refusing must not create the directory");
}

#[test]
fn store_create_refuses_a_non_empty_directory_without_touching_it() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("someone else's");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
    assert!(matches!(
        error_user(store_open_mode(&dir, StoreOpenMode::CreateIfMissing)),
        ErrorUser::StoreDirNotEmpty { .. }
    ));
    assert_eq!(dir_names(&dir), ["notes.txt"]);
}

#[test]
fn store_create_refuses_a_directory_holding_only_names_a_store_uses() {
    // A `lock` or `tmp` that is not ours must survive: only a missing or completely empty directory receives a store.
    let root = tempfile::tempdir().unwrap();
    let only_lock = root.path().join("only lock");
    std::fs::create_dir(&only_lock).unwrap();
    std::fs::write(only_lock.join("lock"), b"someone's").unwrap();
    let only_tmp = root.path().join("only tmp");
    std::fs::create_dir_all(only_tmp.join("tmp/thesis")).unwrap();
    std::fs::write(only_tmp.join("tmp/thesis/chapter1.tex"), b"\\chapter{One}").unwrap();
    for dir in [&only_lock, &only_tmp] {
        let before = support::tree_state(dir);
        assert!(matches!(
            error_user(store_open_mode(dir, StoreOpenMode::CreateIfMissing)),
            ErrorUser::StoreDirNotEmpty { .. }
        ));
        assert_eq!(support::tree_state(dir), before, "{}", dir.display());
    }
}

#[test]
fn store_create_accepts_an_empty_directory() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("empty");
    std::fs::create_dir(&dir).unwrap();
    assert!(store_open(&dir).opened().created);
}

#[test]
fn store_create_writes_format_version_and_device_id() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    let store = store_open(&dir);
    assert!(store.opened().created);
    let connection = Connection::open(StorePaths::new(&dir).log).unwrap();
    let version: i64 = connection
        .query_row(
            "SELECT value FROM meta WHERE key = 'format_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, STORE_FORMAT_VERSION);
    let device: String = connection
        .query_row(
            "SELECT value FROM meta WHERE key = 'device_id'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(device, store.device_id());
    let origin: Option<i64> = connection
        .query_row(
            "SELECT count(*) FROM pragma_table_info('event') WHERE name = 'origin_seq' AND \"notnull\" = 0",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        origin,
        Some(1),
        "a new store has the nullable origin_seq column"
    );
}

#[test]
fn store_events_written_here_have_no_origin_and_the_event_format_version() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.event.origin_seq, None);
    assert_eq!(imported.event.format_version, EVENT_FORMAT_VERSION);
    assert_eq!(EVENT_FORMAT_VERSION, 1, "the event format has not changed");
    assert_eq!(store.events().unwrap(), vec![imported.event]);
}

#[test]
fn store_device_id_is_stable_across_reopen() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    let first = store_open_at(&dir, support::FAKE_CLOCK_START_MS, 10)
        .device_id()
        .to_string();
    // A different random source on reopen must not change the device id.
    let second = store_open_at(&dir, support::FAKE_CLOCK_START_MS, 20);
    assert!(!second.opened().created);
    assert_eq!(second.device_id(), first);
}

#[test]
fn store_device_id_cannot_be_changed_at_sql_level() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    let device = store_open(&dir).device_id().to_string();
    let connection = Connection::open(StorePaths::new(&dir).log).unwrap();
    assert!(
        connection
            .execute(
                "UPDATE meta SET value = 'other' WHERE key = 'device_id'",
                []
            )
            .is_err()
    );
    assert!(
        connection
            .execute(
                "UPDATE meta SET key = 'device_id' WHERE key = 'format_version'",
                []
            )
            .is_err()
    );
    assert!(
        connection
            .execute("DELETE FROM meta WHERE key = 'device_id'", [])
            .is_err()
    );
    assert!(
        connection
            .execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('device_id', 'other')",
                []
            )
            .is_err()
    );
    let stored: String = connection
        .query_row(
            "SELECT value FROM meta WHERE key = 'device_id'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, device);
}

#[test]
fn store_newer_format_version_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    drop(store_open(&dir));
    Connection::open(StorePaths::new(&dir).log)
        .unwrap()
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'format_version'",
            [STORE_FORMAT_VERSION + 1],
        )
        .unwrap();
    for mode in [StoreOpenMode::Existing, StoreOpenMode::ReadOnly] {
        match error_user(store_open_mode(&dir, mode)) {
            ErrorUser::StoreFormatNewer {
                found, supported, ..
            } => assert_eq!(
                (found, supported),
                (STORE_FORMAT_VERSION + 1, STORE_FORMAT_VERSION)
            ),
            other => panic!("expected StoreFormatNewer, got {other:?}"),
        }
    }
}

#[test]
fn store_second_open_is_refused_while_the_first_is_open() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    let first = store_open(&dir);
    for mode in [
        StoreOpenMode::CreateIfMissing,
        StoreOpenMode::Existing,
        StoreOpenMode::ReadOnly,
    ] {
        assert!(
            matches!(
                error_user(store_open_mode(&dir, mode)),
                ErrorUser::StoreLocked { .. }
            ),
            "{mode:?}"
        );
    }
    drop(first);
    assert!(store_open_mode(&dir, StoreOpenMode::Existing).is_ok());
}

#[test]
fn store_backup_written_only_when_log_grew() {
    let scene = Scene::new();
    let backups = StorePaths::new(&scene.data).backups;

    let mut store = store_open_at(&scene.data, 1_800_000_000_000, 1);
    assert!(
        matches!(store.opened().backup, StoreBackup::NotNeeded),
        "an empty log needs no backup"
    );
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    assert!(dir_names(&backups).is_empty());

    let store = store_open_at(&scene.data, 1_800_000_100_000, 1);
    let StoreBackup::Written(first) = &store.opened().backup else {
        panic!(
            "the log grew, so a backup is written: {:?}",
            store.opened().backup
        )
    };
    let first = first.clone();
    drop(store);
    assert_eq!(dir_names(&backups).len(), 1);
    assert!(first.starts_with(&backups));
    let backed_up: i64 = Connection::open(&first)
        .unwrap()
        .query_row("SELECT count(*) FROM event", [], |row| row.get(0))
        .unwrap();
    assert_eq!(backed_up, 1);

    let store = store_open_at(&scene.data, 1_800_000_200_000, 1);
    assert!(
        matches!(store.opened().backup, StoreBackup::NotNeeded),
        "nothing new since the last backup"
    );
    drop(store);

    let mut store = store_open_at(&scene.data, 1_800_000_300_000, 1);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    // A long-lived process backs up without reopening.
    let second = store
        .backup_if_grown()
        .unwrap()
        .expect("the log grew again");
    assert_eq!(store.backup_if_grown().unwrap(), None);
    drop(store);
    assert_ne!(first, second);
    let names = dir_names(&backups);
    assert_eq!(names.len(), 2, "old backups are kept: {names:?}");
    let backed_up: i64 = Connection::open(&second)
        .unwrap()
        .query_row("SELECT count(*) FROM event", [], |row| row.get(0))
        .unwrap();
    assert_eq!(backed_up, 2);
}

/// A backup named as a build from before the rename from Ezber named them counts as one: a store opened again after the rename with nothing new needs none.
#[test]
fn store_backup_named_before_the_rename_counts() {
    let scene = Scene::new();
    let backups = StorePaths::new(&scene.data).backups;
    let mut store = store_open_at(&scene.data, 1_800_000_000_000, 1);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    let store = store_open_at(&scene.data, 1_800_000_100_000, 1);
    let StoreBackup::Written(written) = &store.opened().backup else {
        panic!("the log grew: {:?}", store.opened().backup)
    };
    let name = written.file_name().unwrap().to_str().unwrap();
    let legacy = backups.join(name.replacen("shuhari-", "ezber-", 1));
    assert_ne!(written, &legacy);
    std::fs::rename(written, &legacy).unwrap();
    drop(store);
    let store = store_open_at(&scene.data, 1_800_000_200_000, 1);
    assert!(
        matches!(store.opened().backup, StoreBackup::NotNeeded),
        "{:?}",
        store.opened().backup
    );
    drop(store);
    assert_eq!(dir_names(&backups).len(), 1);
}

/// A store whose log is under its name from before the rename from Ezber opens in every mode, the log renamed and its events all there; a directory holding a log under both names is refused untouched.
#[test]
fn store_log_named_before_the_rename_is_renamed_at_open() {
    let scene = Scene::new();
    let paths = StorePaths::new(&scene.data);
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    for mode in [
        StoreOpenMode::ReadOnly,
        StoreOpenMode::Existing,
        StoreOpenMode::CreateIfMissing,
    ] {
        std::fs::rename(&paths.log, &paths.log_legacy).unwrap();
        assert!(paths.log_present().unwrap());
        let store = store_open_mode(&scene.data, mode).unwrap();
        assert!(!store.opened().created, "{mode:?}");
        assert_eq!(store.events().unwrap().len(), 1, "{mode:?}");
        drop(store);
        assert!(paths.log.exists() && !paths.log_legacy.exists(), "{mode:?}");
    }

    std::fs::copy(&paths.log, &paths.log_legacy).unwrap();
    let names = dir_names(&scene.data);
    for mode in [StoreOpenMode::ReadOnly, StoreOpenMode::Existing] {
        assert!(matches!(
            error_user(store_open_mode(&scene.data, mode)),
            ErrorUser::StoreInvalid { .. }
        ));
    }
    assert_eq!(dir_names(&scene.data), names);
}

/// Set for the child process of `store_log_named_before_the_rename_with_a_hot_journal_is_rolled_back_at_open`: the store's directory.
const HOT_JOURNAL_CHILD_ENV: &str = "SHUHARI_TEST_HOT_JOURNAL_CHILD";

/// A writer of the old build killed mid-transaction leaves a rollback journal beside `ezber.db` and half its changes in it; opening the store renames both, and SQLite rolls the change back under the new name.
#[test]
fn store_log_named_before_the_rename_with_a_hot_journal_is_rolled_back_at_open() {
    if let Some(data) = std::env::var_os(HOT_JOURNAL_CHILD_ENV) {
        // The child: a change to every page of a table, too large for its page cache, so that SQLite writes part of it over the database's pages before the commit, then a crash.
        let connection = Connection::open(Path::new(&data).join("ezber.db")).unwrap();
        connection
            .execute_batch(
                "PRAGMA cache_size = 1; BEGIN; UPDATE test_bulk SET value = zeroblob(500);",
            )
            .unwrap();
        std::process::abort();
    }
    let bulk = |log: &Path| -> String {
        Connection::open(log)
            .unwrap()
            .query_row(
                "SELECT group_concat(hex(value), ',') FROM (SELECT value FROM test_bulk ORDER BY n)",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let scene = Scene::new();
    let paths = StorePaths::new(&scene.data);
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    Connection::open(&paths.log)
        .unwrap()
        .execute_batch(
            "CREATE TABLE test_bulk (n INTEGER PRIMARY KEY, value BLOB NOT NULL); WITH RECURSIVE k(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM k WHERE n < 400) INSERT INTO test_bulk SELECT n, randomblob(500) FROM k;",
        )
        .unwrap();
    std::fs::rename(&paths.log, &paths.log_legacy).unwrap();
    let bulk_before = bulk(&paths.log_legacy);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "store_log_named_before_the_rename_with_a_hot_journal_is_rolled_back_at_open",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HOT_JOURNAL_CHILD_ENV, &scene.data)
        .output()
        .unwrap();
    assert!(!output.status.success(), "the child crashed");
    let journal_legacy = scene.data.join("ezber.db-journal");
    assert!(std::fs::metadata(&journal_legacy).unwrap().len() > 0);
    let store = store_open_mode(&scene.data, StoreOpenMode::Existing).unwrap();
    assert_eq!(store.events().unwrap().len(), 1);
    drop(store);
    assert!(!paths.log_legacy.exists() && !journal_legacy.exists());
    assert!(
        !scene.data.join("shuhari.db-journal").exists(),
        "rolled back"
    );
    let connection = Connection::open(&paths.log).unwrap();
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    drop(connection);
    assert_eq!(bulk(&paths.log), bulk_before, "the change was rolled back");
}

#[test]
fn store_read_only_open_writes_no_backup() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    let store = store_open_mode(&scene.data, StoreOpenMode::ReadOnly).unwrap();
    assert!(matches!(store.opened().backup, StoreBackup::Skipped));
    assert_eq!(store.events().unwrap().len(), 1);
    drop(store);
    assert!(dir_names(&StorePaths::new(&scene.data).backups).is_empty());
}

#[test]
fn store_failed_backup_does_not_block_opening() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    // A file where the backups directory should be makes every backup fail.
    std::fs::write(StorePaths::new(&scene.data).backups, b"in the way").unwrap();
    let store = store_open_mode(&scene.data, StoreOpenMode::Existing).unwrap();
    assert!(
        matches!(store.opened().backup, StoreBackup::Failed(_)),
        "{:?}",
        store.opened().backup
    );
    assert_eq!(store.events().unwrap().len(), 1);
}

#[test]
fn store_open_sweeps_only_its_own_scratch_files() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    drop(store_open(&dir));
    let tmp = StorePaths::new(&dir).tmp;
    std::fs::create_dir_all(tmp.join("thesis")).unwrap();
    std::fs::write(tmp.join("thesis/chapter1.tex"), b"mine").unwrap();
    std::fs::write(tmp.join("notes.txt"), b"mine").unwrap();
    // A directory with our prefix is still not ours: we never create directories there.
    std::fs::create_dir_all(tmp.join("shuhari-tmp-not-a-file")).unwrap();
    std::fs::write(tmp.join("shuhari-tmp-not-a-file/inside"), b"mine").unwrap();
    std::fs::write(tmp.join("shuhari-tmp-crashed.anki2"), b"half a copy").unwrap();
    // Left by a build from before the rename from Ezber.
    std::fs::write(tmp.join("ezber-tmp-crashed.db"), b"half a log").unwrap();
    let store = store_open_mode(&dir, StoreOpenMode::ReadOnly).unwrap();
    assert_eq!(store.opened().tmp_swept, 2);
    assert_eq!(
        dir_names(&tmp),
        ["notes.txt", "shuhari-tmp-not-a-file", "thesis"]
    );
    assert!(tmp.join("thesis/chapter1.tex").exists());
    assert!(tmp.join("shuhari-tmp-not-a-file/inside").exists());
}

#[test]
fn store_refused_import_into_a_new_directory_leaves_nothing_behind() {
    let scene = Scene::new();
    let missing = scene.collection.with_file_name("typo.anki2");
    let result = Store::open_and_import(
        &scene.data,
        &missing,
        AnkiImportReplace::IfNoDeckImport,
        Box::new(ClockFake::new()),
        Box::new(RandomFake::new(1)),
        support::client_test(),
    );
    assert!(matches!(error_user(result), ErrorUser::AnkiMissing { .. }));
    assert!(
        !scene.data.exists(),
        "the directory created for the import is removed again"
    );

    std::fs::create_dir(&scene.data).unwrap();
    let mut fixture = support::AnkiFixture::standard();
    fixture.schema_version = 17;
    fixture.write(&scene.collection);
    let result = Store::open_and_import(
        &scene.data,
        &scene.collection,
        AnkiImportReplace::IfNoDeckImport,
        Box::new(ClockFake::new()),
        Box::new(RandomFake::new(1)),
        support::client_test(),
    );
    assert!(matches!(
        error_user(result),
        ErrorUser::AnkiSchemaUnsupported { .. }
    ));
    assert!(
        dir_names(&scene.data).is_empty(),
        "an empty directory given for the import is left empty: {:?}",
        dir_names(&scene.data)
    );
}

#[test]
fn store_refused_import_into_an_existing_store_keeps_it() {
    let scene = Scene::new();
    let (store, _) = Store::open_and_import(
        &scene.data,
        &scene.collection,
        AnkiImportReplace::IfNoDeckImport,
        Box::new(ClockFake::new()),
        Box::new(RandomFake::new(1)),
        support::client_test(),
    )
    .unwrap();
    drop(store);
    let result = Store::open_and_import(
        &scene.data,
        &scene.collection.with_file_name("typo.anki2"),
        AnkiImportReplace::IfNoDeckImport,
        Box::new(ClockFake::new()),
        Box::new(RandomFake::new(1)),
        support::client_test(),
    );
    assert!(matches!(error_user(result), ErrorUser::AnkiMissing { .. }));
    assert_eq!(
        store_open_mode(&scene.data, StoreOpenMode::ReadOnly)
            .unwrap()
            .events()
            .unwrap()
            .len(),
        1
    );
}

// Unix only: it makes places unwritable by their mode.
#[cfg(unix)]
#[test]
fn store_unwritable_places_are_user_errors() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let locked = root.path().join("read-only parent");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = store_open_mode(&locked.join("data"), StoreOpenMode::CreateIfMissing);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(error_user(result), ErrorUser::Filesystem { .. }));

    let scene = Scene::new();
    drop(store_open(&scene.data));
    let log = StorePaths::new(&scene.data).log;
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o444)).unwrap();
    let mut store = store_open_mode(&scene.data, StoreOpenMode::Existing).unwrap();
    let result = store.anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport);
    drop(store);
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(error_user(result), ErrorUser::Storage { .. }));
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1")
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

// The fixture under `tests/fixtures/store-v1/` was written by format version 1 of the store. It must load in every future version: never regenerate or edit it, and never weaken this test. A later format gets its own fixture beside it.
#[test]
fn store_fixture_v1_loads() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    // The store writes backups and the index on open, so work on a copy.
    copy_dir(&fixture_dir().join("data"), &data);
    let mut store = store_open_mode(&data, StoreOpenMode::Existing).expect("the v1 fixture loads");
    let events = store.events().unwrap();
    assert_eq!(events.len(), 2);
    for event in &events {
        let EventBody::Import(import) = event.body().unwrap() else {
            panic!("the fixture holds only imports")
        };
        assert_eq!(import.anki_schema_version, 18);
        assert_eq!(
            (
                import.rows_revlog,
                import.rows_cards,
                import.rows_notes,
                import.rows_decks,
                import.rows_notetypes,
                import.rows_graves
            ),
            (7, 3, 3, 3, 2, 2)
        );
        assert!(import.source_path.ends_with("/User 1/collection.anki2"));
        assert_eq!(import.source_path, import.source_path_canonical);
        assert!(import.extra.is_empty());
    }
    let EventBody::Import(first) = events[0].body().unwrap() else {
        unreachable!()
    };
    let EventBody::Import(second) = events[1].body().unwrap() else {
        unreachable!()
    };
    assert_eq!(
        (
            first.revlog_new,
            first.revlog_changed,
            first.revlog_vanished,
            first.revlog_reappeared
        ),
        (7, 0, 0, 0)
    );
    assert_eq!(
        (
            second.revlog_new,
            second.revlog_changed,
            second.revlog_vanished,
            second.revlog_reappeared
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(first.snapshot_sha256, second.snapshot_sha256);

    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    // The index is not part of the fixture; it is rebuilt from the snapshot.
    let counts = store.index().unwrap().counts().unwrap();
    assert!(store.index_rebuilt().is_some());
    assert_eq!(
        (
            counts.cards,
            counts.notes,
            counts.decks,
            counts.notetypes,
            counts.revlog_current,
            counts.revlog_vanished
        ),
        (3, 3, 3, 2, 7, 0)
    );
    assert!(store.index_inconsistencies().unwrap().is_empty());
}

/// Writes the v1 fixture. Run once, by hand, when the fixture was first made: `SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store -- --ignored store_fixture_v1_write`. Never rerun it to "update" the checked-in fixture.
#[test]
#[ignore]
fn store_fixture_v1_write() {
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(data_out.join("snapshots")).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    for name in dir_names(&paths.snapshots) {
        std::fs::copy(
            paths.snapshots.join(&name),
            data_out.join("snapshots").join(&name),
        )
        .unwrap();
    }
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_ledger_kept_is_the_log_s_after_each_append_and_after_a_write_past_the_store() {
    use shuhari_core::event_ledger::EventLedger;
    use shuhari_core::settings::SettingsChange;
    let scene = support::SessionScene::with_fixture(&support::AnkiFixture::review_deck_wide(3));
    let mut session = scene.session();
    let fresh = |session: &mut shuhari_core::session::Session| {
        EventLedger::read(&session.store().events().unwrap())
    };
    let before = session.store().ledger().unwrap();
    assert_eq!(*before, fresh(&mut session));
    assert!(
        std::sync::Arc::ptr_eq(&before, &session.store().ledger().unwrap()),
        "kept while the log is unchanged"
    );
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(3.0),
            ..Default::default()
        })
        .unwrap();
    let after = session.store().ledger().unwrap();
    assert_ne!(*after, *before);
    assert_eq!(*after, fresh(&mut session));
    // A row another connection appends, as no writer of ours can while the store is open, is read all the same.
    Connection::open(scene.scene.data.join("shuhari.db"))
        .unwrap()
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) SELECT 'outside', device_id, format_version, time_ms + 1, utc_offset_minutes, kind, payload FROM event ORDER BY seq DESC LIMIT 1",
            [],
        )
        .unwrap();
    let outside = session.store().ledger().unwrap();
    assert_ne!(*outside, *after);
    assert_eq!(*outside, fresh(&mut session));
}

/// Every column of every event as SQLite holds it, each value quoted, so that a byte changed anywhere shows.
fn event_rows_quoted(log: &Path) -> Vec<String> {
    let connection = Connection::open(log).unwrap();
    let mut statement = connection
        .prepare("SELECT quote(seq) || '|' || quote(event_id) || '|' || quote(device_id) || '|' || quote(format_version) || '|' || quote(time_ms) || '|' || quote(utc_offset_minutes) || '|' || quote(kind) || '|' || quote(CAST(payload AS BLOB)) FROM event ORDER BY seq")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap()
}

fn log_format_version(log: &Path) -> i64 {
    Connection::open(log)
        .unwrap()
        .query_row(
            "SELECT value FROM meta WHERE key = 'format_version'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn log_has_origin_seq(log: &Path) -> bool {
    Connection::open(log)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM pragma_table_info('event') WHERE name = 'origin_seq'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
        == 1
}

#[test]
fn store_v1_opened_read_only_is_read_and_left_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture_dir().join("data"), &data);
    let paths = StorePaths::new(&data);
    // The fixture's log has its name from before the rename from Ezber until it is opened.
    let before = std::fs::read(&paths.log_legacy).unwrap();
    let store =
        store_open_mode(&data, StoreOpenMode::ReadOnly).expect("a v1 store opens read-only");
    let events = store.events().unwrap();
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| event.origin_seq.is_none()));
    assert_eq!(store.ledger().unwrap().imports.len(), 2);
    drop(store);
    assert_eq!(
        std::fs::read(&paths.log).unwrap(),
        before,
        "nothing written"
    );
    assert!(!StorePaths::new(&data).backups.exists());
}

/// The schema of `shuhari.db` as SQLite states it, its tables, columns and triggers.
fn log_schema(log: &Path) -> Vec<String> {
    let connection = Connection::open(log).unwrap();
    let mut statement = connection
        .prepare("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap()
}

/// A store of format 2 with one import, and the events it has to send.
fn store_sender() -> (Scene, Vec<(i64, shuhari_core::store_event::EventWire)>) {
    let scene = Scene::new();
    let mut store = support::store_open_at(&scene.data, 1_800_000_000_000, 41);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let unsent = store.events_unsent("m").unwrap();
    (scene, (1..).zip(unsent).collect())
}

#[test]
fn store_v1_used_without_merging_stays_v1() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture_dir().join("data"), &data);
    // The fixture's log has its name from before the rename from Ezber until it is opened.
    let schema = log_schema(&StorePaths::new(&data).log_legacy);
    let rows = event_rows_quoted(&StorePaths::new(&data).log_legacy);
    let log = StorePaths::new(&data).log;
    let mut store = store_open_mode(&data, StoreOpenMode::Existing).expect("a v1 store opens");
    let scene = Scene::new();
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.event.format_version, EVENT_FORMAT_VERSION);
    assert_eq!(imported.event.origin_seq, None);
    let events = store.events().unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|event| event.origin_seq.is_none()));
    // What it has written, the import with them, is all it has to send; reading that changes nothing.
    let unsent = store.events_unsent("m").unwrap();
    assert_eq!(unsent.len(), 3);
    assert_eq!(unsent[2].number, imported.event.seq);
    drop(store);
    assert_eq!(log_format_version(&log), 1);
    assert_eq!(
        log_schema(&log),
        schema,
        "a build of format 1 can still open it"
    );
    assert_eq!(event_rows_quoted(&log)[..2], rows[..]);
}

#[test]
fn store_v1_is_brought_to_v2_by_its_first_merge_after_a_backup() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture_dir().join("data"), &data);
    // The fixture's log has its name from before the rename from Ezber until it is opened.
    let rows = event_rows_quoted(&StorePaths::new(&data).log_legacy);
    let log = StorePaths::new(&data).log;
    let store = store_open_mode(&data, StoreOpenMode::Existing).unwrap();
    let backups_before = dir_names(&StorePaths::new(&data).backups);
    let mut session = shuhari_core::session::Session::new(
        store,
        shuhari_core::template::MediaBase::new(support::SESSION_MEDIA_BASE).unwrap(),
    );
    let (sender, batch) = store_sender();
    support::store_files_copy(&sender.data, &data);
    let merged = session.events_merge(&batch, &[], "m", 1).unwrap();
    assert_eq!(merged.arrived.len(), 1);
    let backups: Vec<String> = dir_names(&StorePaths::new(&data).backups)
        .into_iter()
        .filter(|name| !backups_before.contains(name))
        .collect();
    assert_eq!(backups.len(), 1, "a backup made for the migration");
    let backup = StorePaths::new(&data).backups.join(&backups[0]);
    // The backup is the store as it was: format 1, its events.
    assert_eq!(log_format_version(&backup), 1);
    assert!(!log_has_origin_seq(&backup));
    assert_eq!(event_rows_quoted(&backup), rows);
    // The store is format 2, every event it held as it was, none of those with an origin.
    assert_eq!(log_format_version(&log), STORE_FORMAT_VERSION);
    assert!(log_has_origin_seq(&log));
    assert_eq!(event_rows_quoted(&log)[..2], rows[..], "no event changed");
    let events = session.store().events().unwrap();
    assert!(events[..2].iter().all(|event| event.origin_seq.is_none()));
    assert_eq!(events[2].origin_seq, Some(batch[0].1.number));
}

#[test]
fn store_v1_is_not_migrated_without_its_backup() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture_dir().join("data"), &data);
    // The fixture's log has its name from before the rename from Ezber until it is opened.
    let rows = event_rows_quoted(&StorePaths::new(&data).log_legacy);
    let schema = log_schema(&StorePaths::new(&data).log_legacy);
    let log = StorePaths::new(&data).log;
    let store = store_open_mode(&data, StoreOpenMode::Existing).unwrap();
    let mut session = shuhari_core::session::Session::new(
        store,
        shuhari_core::template::MediaBase::new(support::SESSION_MEDIA_BASE).unwrap(),
    );
    // A file where the backups directory should be (the one opening wrote moved aside) makes the backup fail.
    let backups = StorePaths::new(&data).backups;
    std::fs::rename(&backups, root.path().join("backups aside")).unwrap();
    std::fs::write(&backups, b"in the way").unwrap();
    let (sender, batch) = store_sender();
    support::store_files_copy(&sender.data, &data);
    assert!(matches!(
        session.events_merge(&batch, &[], "m", 1),
        Err(shuhari_core::Error::Io { path, .. }) if path == backups
    ));
    drop(session);
    assert_eq!(log_format_version(&log), 1, "left at format 1");
    assert_eq!(log_schema(&log), schema);
    assert_eq!(event_rows_quoted(&log), rows, "nothing merged");
}

/// A copy of the format 1 fixture opened for writing, in a session driven by `clock`, and the log's path.
fn v1_session(
    root: &Path,
    clock: &support::ClockManual,
) -> (shuhari_core::session::Session, PathBuf) {
    let data = root.join("data");
    copy_dir(&fixture_dir().join("data"), &data);
    let store = support::store_open_clock(&data, clock, 43);
    let session = shuhari_core::session::Session::new(
        store,
        shuhari_core::template::MediaBase::new(support::SESSION_MEDIA_BASE).unwrap(),
    );
    (session, StorePaths::new(&data).log)
}

#[test]
fn store_v1_merging_nothing_or_a_conflict_is_left_at_format_1_byte_for_byte() {
    let root = tempfile::tempdir().unwrap();
    let clock = support::ClockManual::new(1_900_000_000_000, 1_000);
    let (mut session, log) = v1_session(root.path(), &clock);
    let before = std::fs::read(&log).unwrap();
    // An empty batch.
    let merged = session.events_merge(&[], &[], "m", 0).unwrap();
    assert!(merged.arrived.is_empty() && merged.marker.is_none());
    assert!(std::fs::read(&log).unwrap() == before, "nothing written");
    // A batch whose one new event comes with an event it holds, altered.
    let held = session.store().events().unwrap().remove(0);
    let mut altered = shuhari_core::store_event::EventWire::of_record(&held);
    altered.time_ms += 1;
    let (_sender, mut batch) = store_sender();
    batch.push((2, altered));
    assert!(matches!(
        error_user(session.events_merge(&batch, &[], "m", 2)),
        ErrorUser::SyncEventConflict { .. }
    ));
    drop(session);
    assert!(std::fs::read(&log).unwrap() == before, "nothing written");
    assert_eq!(log_format_version(&log), 1);
}

#[test]
fn store_v1_first_merge_in_the_millisecond_of_the_open_s_backup_has_a_backup_of_its_own() {
    let root = tempfile::tempdir().unwrap();
    // A clock standing still: the open's backup and the merge's are made at one reading.
    let clock = support::ClockManual::new(1_900_000_000_000, 0);
    let (mut session, log) = v1_session(root.path(), &clock);
    let (sender, batch) = store_sender();
    support::store_files_copy(&sender.data, log.parent().unwrap());
    session.events_merge(&batch, &[], "m", 1).unwrap();
    assert_eq!(log_format_version(&log), 2);
    let backups = dir_names(&log.parent().unwrap().join("backups"));
    assert_eq!(backups.len(), 2, "{backups:?}");
    drop(session);
    // Both are read as backups of the log as far as it then went.
    let store = store_open_mode(log.parent().unwrap(), StoreOpenMode::Existing).unwrap();
    assert!(
        matches!(store.opened().backup, StoreBackup::Written(_)),
        "the merge grew the log"
    );
}

#[test]
fn store_v1_recording_events_sent_keeps_format_1_and_still_opens() {
    let root = tempfile::tempdir().unwrap();
    let clock = support::ClockManual::new(1_900_000_000_000, 1_000);
    let (mut session, log) = v1_session(root.path(), &clock);
    let schema = log_schema(&log);
    let unsent = session.store().events_unsent("m").unwrap();
    session
        .store()
        .events_sent_record("m", unsent.last().unwrap().number)
        .unwrap();
    assert_eq!(
        session.store().mailbox_cursors("m").unwrap().sent_through,
        unsent.last().unwrap().number
    );
    drop(session);
    assert_eq!(log_format_version(&log), 1);
    assert!(!log_has_origin_seq(&log));
    assert_eq!(log_schema(&log), schema);
    // The cursor is one more `meta` row, which a reader of format 1 passes over.
    for mode in [StoreOpenMode::ReadOnly, StoreOpenMode::Existing] {
        let store = store_open_mode(log.parent().unwrap(), mode).unwrap();
        assert_eq!(store.events().unwrap().len(), 2);
        assert!(store.events_unsent("m").unwrap().is_empty());
    }
}
