//! Media import: every regular file of the media folder stored once by content (whether or not a renderable card references it), symbolic links and other entries skipped and reported but never followed, a manifest per import, missing files recorded rather than refused, and the latest import's media looked up by name.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::{Path, PathBuf};

use shuhari_core::ErrorUser;
use shuhari_core::event::EventBody;
use shuhari_core::media::{
    MEDIA_MANIFEST_FORMAT_VERSION, MediaManifest, MediaManifestEntry, media_manifest_path,
    media_manifest_read,
};
use shuhari_core::store::{StoreOpenMode, StorePaths};
use support::{
    AnkiFixture, FIXTURE_CARD_FILTERED, MEDIA_HOUSE, Scene, dir_names, dir_state, error_user,
    sha256_hex, store_open, store_open_mode,
};

fn entry(name: &str, bytes: &[u8]) -> MediaManifestEntry {
    MediaManifestEntry {
        name: name.to_string(),
        sha256: sha256_hex(bytes),
        size: bytes.len() as u64,
    }
}

#[test]
fn media_import_stores_every_file_and_records_the_referenced_and_missing() {
    let scene = Scene::with_media();
    let source_before = dir_state(&scene.media_dir());
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let summary = &imported.summary;
    assert_eq!(summary.media_files, Some(4));
    assert_eq!(summary.media_skipped, Some(0));
    assert_eq!(summary.media_referenced, Some(4));
    assert_eq!(summary.media_stored_new, Some(4));
    assert_eq!(summary.media_missing, Some(1));
    assert_eq!(summary.media_dir_present, Some(true));
    assert_eq!(
        summary.media_dir.as_deref(),
        dunce::canonicalize(scene.media_dir()).unwrap().to_str()
    );
    // The cloze card is the only one Shuhari cannot render.
    assert_eq!(summary.cards_unsupported, Some(1));
    assert_eq!(
        imported.media.manifest,
        MediaManifest {
            format_version: MEDIA_MANIFEST_FORMAT_VERSION,
            media: vec![
                entry("house.jpg", MEDIA_HOUSE),
                entry("kitap.mp3", b"sound"),
                entry("paper.jpg", b"paper"),
                entry("unreferenced.jpg", b"never referenced"),
            ],
            referenced: Some(vec![
                "gone.png".to_string(),
                "house.jpg".to_string(),
                "kitap.mp3".to_string(),
                "paper.jpg".to_string(),
            ]),
            missing: vec!["gone.png".to_string()],
            skipped: vec![],
        }
    );
    let paths = StorePaths::new(&scene.data);
    let mut blobs = vec![
        sha256_hex(MEDIA_HOUSE),
        sha256_hex(b"sound"),
        sha256_hex(b"paper"),
        sha256_hex(b"never referenced"),
    ];
    blobs.sort();
    assert_eq!(dir_names(&paths.media), blobs);
    assert_eq!(
        std::fs::read(paths.media.join(sha256_hex(MEDIA_HOUSE))).unwrap(),
        MEDIA_HOUSE
    );
    assert_eq!(
        summary.media_manifest_sha256.as_deref(),
        Some(imported.media.manifest_sha256.as_str())
    );
    assert_eq!(
        dir_state(&scene.media_dir()),
        source_before,
        "the media folder is only read"
    );
    assert!(dir_names(&paths.tmp).is_empty());
}

#[test]
fn media_unchanged_is_stored_once_across_imports() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let paths = StorePaths::new(&scene.data);
    let blobs = dir_state(&paths.media);
    let second = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(second.summary.media_stored_new, Some(0));
    assert_eq!(second.media.manifest_sha256, first.media.manifest_sha256);
    assert_eq!(
        dir_state(&paths.media),
        blobs,
        "no blob is rewritten when nothing changed"
    );
    assert_eq!(dir_names(&paths.media_manifests).len(), 1);
}

#[test]
fn media_changed_file_under_the_same_name_is_a_new_blob_and_manifest() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let first = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    scene.media_put("house.jpg", b"a different house");
    let second = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(second.summary.media_stored_new, Some(1));
    assert_ne!(second.media.manifest_sha256, first.media.manifest_sha256);
    let paths = StorePaths::new(&scene.data);
    assert_eq!(dir_names(&paths.media).len(), 5, "the old blob is kept");
    assert_eq!(dir_names(&paths.media_manifests).len(), 2);
    assert_eq!(
        store.media_path("house.jpg").unwrap(),
        Some(paths.media.join(sha256_hex(b"a different house"))),
        "lookup follows the latest import"
    );
}

#[test]
fn media_blob_of_the_wrong_size_is_replaced() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let blob = StorePaths::new(&scene.data)
        .media
        .join(sha256_hex(MEDIA_HOUSE));
    std::fs::write(&blob, b"truncat").unwrap();
    let again = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(again.summary.media_stored_new, Some(1));
    assert_eq!(std::fs::read(&blob).unwrap(), MEDIA_HOUSE);
}

#[test]
fn media_folder_absent_makes_every_name_missing_without_failing() {
    let scene = Scene::with_fixture(&AnkiFixture::media());
    assert!(!scene.media_dir().exists());
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.media_dir_present, Some(false));
    assert_eq!(imported.summary.media_referenced, Some(4));
    assert_eq!(imported.summary.media_missing, Some(4));
    assert_eq!(imported.summary.media_stored_new, Some(0));
    assert!(imported.media.manifest.media.is_empty());
    let media = store.index().unwrap().media().unwrap().unwrap();
    assert_eq!(
        media.missing,
        vec!["gone.png", "house.jpg", "kitap.mp3", "paper.jpg"]
    );
    assert!(!scene.media_dir().exists(), "nothing is created there");
}

#[test]
fn media_folder_that_is_a_file_is_refused() {
    let scene = Scene::with_fixture(&AnkiFixture::media());
    std::fs::write(scene.media_dir(), b"not a folder").unwrap();
    let mut store = store_open(&scene.data);
    assert!(matches!(
        error_user(store.anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)),
        ErrorUser::MediaDirNotDirectory { .. }
    ));
}

#[test]
fn media_lookup_by_name() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let path = store
        .media_path("house.jpg")
        .unwrap()
        .expect("house.jpg is stored");
    assert_eq!(std::fs::read(path).unwrap(), MEDIA_HOUSE);
    assert_eq!(store.media_path("gone.png").unwrap(), None);
    assert!(
        store.media_path("unreferenced.jpg").unwrap().is_some(),
        "every file is kept, referenced or not"
    );
}

// Unix only: Windows lets only an administrator or a machine in developer mode make a symbolic link.
#[cfg(unix)]
#[test]
fn media_symbolic_links_and_other_entries_are_skipped_reported_and_never_followed() {
    use shuhari_core::media::{MediaSkipKind, MediaSkipped};
    let scene = Scene::with_media();
    let outside = scene.root.path().join("outside.jpg");
    std::fs::write(&outside, b"private file outside the media folder").unwrap();
    std::os::unix::fs::symlink(&outside, scene.media_dir().join("link.jpg")).unwrap();
    std::os::unix::fs::symlink(
        scene.media_dir().join("gone-target"),
        scene.media_dir().join("dangling.jpg"),
    )
    .unwrap();
    std::fs::create_dir(scene.media_dir().join("a folder")).unwrap();
    std::fs::write(scene.media_dir().join("a folder/inside.jpg"), b"x").unwrap();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.media_files, Some(4));
    assert_eq!(imported.summary.media_skipped, Some(3));
    assert_eq!(
        imported.media.manifest.skipped,
        vec![
            MediaSkipped {
                name: "a folder".to_string(),
                kind: MediaSkipKind::Directory
            },
            MediaSkipped {
                name: "dangling.jpg".to_string(),
                kind: MediaSkipKind::Symlink
            },
            MediaSkipped {
                name: "link.jpg".to_string(),
                kind: MediaSkipKind::Symlink
            },
        ]
    );
    let paths = StorePaths::new(&scene.data);
    assert!(
        !dir_names(&paths.media).contains(&sha256_hex(b"private file outside the media folder"))
    );
    assert_eq!(store.media_path("link.jpg").unwrap(), None);
    let media = store.index().unwrap().media().unwrap().unwrap();
    assert_eq!(media.skipped.len(), 3);
}

// Unix only: Windows lets only an administrator or a machine in developer mode make a symbolic link.
#[cfg(unix)]
#[test]
fn media_folder_that_is_a_symbolic_link_is_not_followed() {
    let scene = Scene::with_media();
    let real = scene.root.path().join("real media");
    std::fs::rename(scene.media_dir(), &real).unwrap();
    std::os::unix::fs::symlink(&real, scene.media_dir()).unwrap();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.media_dir_present, Some(false));
    assert_eq!(imported.summary.media_files, Some(0));
    assert_eq!(imported.summary.media_missing, Some(4));
}

fn manifest_sha256(store: &mut shuhari_core::store::Store) -> String {
    store
        .index()
        .unwrap()
        .media()
        .unwrap()
        .unwrap()
        .manifest_sha256
}

#[test]
fn media_manifest_round_trips_and_is_checked_against_its_name() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let paths = StorePaths::new(&scene.data);
    let sha256 = manifest_sha256(&mut store);
    assert_eq!(
        media_manifest_read(&paths, &sha256).unwrap(),
        imported.media.manifest
    );
    let text = std::fs::read_to_string(media_manifest_path(&paths, &sha256)).unwrap();
    assert!(
        text.find("\"house.jpg\"").unwrap() < text.find("\"kitap.mp3\"").unwrap(),
        "sorted by name: {text}"
    );
    std::fs::write(
        media_manifest_path(&paths, &sha256),
        text.replace("house", "horse"),
    )
    .unwrap();
    assert!(matches!(
        error_user(media_manifest_read(&paths, &sha256)),
        ErrorUser::MediaManifestUnusable { .. }
    ));
}

/// Stores manifest text under its own hash, as some writer might have.
fn manifest_put(paths: &StorePaths, text: &str) -> String {
    let sha256 = sha256_hex(text.as_bytes());
    std::fs::create_dir_all(&paths.media_manifests).unwrap();
    std::fs::write(media_manifest_path(paths, &sha256), text).unwrap();
    sha256
}

#[test]
fn media_manifest_with_later_fields_loads_and_a_newer_format_does_not() {
    let root = tempfile::tempdir().unwrap();
    let paths = StorePaths::new(root.path());
    let later = manifest_put(
        &paths,
        r#"{"format_version":1,"media":[{"name":"a.jpg","sha256":"00","size":1,"mime":"image/jpeg"}],"missing":[],"source":"phone"}"#,
    );
    let first_format = media_manifest_read(&paths, &later).unwrap();
    assert_eq!(first_format.media[0].name, "a.jpg");
    // A first-format manifest listed only referenced files: which were referenced is not separately known.
    assert_eq!(first_format.referenced, None);
    assert!(first_format.skipped.is_empty());
    let newer = manifest_put(&paths, r#"{"format_version":3,"media":[],"missing":[]}"#);
    assert!(matches!(
        error_user(media_manifest_read(&paths, &newer)),
        ErrorUser::MediaManifestUnusable { .. }
    ));
    let unsorted = manifest_put(
        &paths,
        r#"{"format_version":1,"media":[],"missing":["b","a"]}"#,
    );
    assert!(media_manifest_read(&paths, &unsorted).is_err());
}

/// What the index says about the latest import's renderability and media.
fn derived(
    store: &mut shuhari_core::store::Store,
) -> (
    Vec<(i64, String)>,
    Option<shuhari_core::anki_index::IndexMedia>,
) {
    let index = store.index().unwrap();
    (index.cards_unsupported().unwrap(), index.media().unwrap())
}

#[test]
fn media_and_unsupported_lists_are_rebuilt_from_snapshot_and_manifest() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let before = derived(&mut store);
    assert_eq!(before.0.len(), 1);
    assert_eq!(before.0[0].0, FIXTURE_CARD_FILTERED);
    assert!(before.0[0].1.contains("cloze"), "{}", before.0[0].1);
    assert_eq!(before.1.as_ref().unwrap().missing, vec!["gone.png"]);
    assert_eq!(before.1.as_ref().unwrap().present, 4);
    drop(store);
    std::fs::remove_file(StorePaths::new(&scene.data).index).unwrap();
    let mut store = store_open(&scene.data);
    assert_eq!(derived(&mut store), before);
    assert!(store.index_rebuilt().is_some());
}

fn fixture_v1() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1/data")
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
fn media_imports_from_before_media_load_with_no_media_recorded() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture_v1(), &data);
    let mut store = store_open_mode(&data, StoreOpenMode::Existing).unwrap();
    for event in store.events().unwrap() {
        let EventBody::Import(import) = event.body().unwrap() else {
            panic!("the fixture holds only imports")
        };
        assert_eq!(import.media_manifest_sha256, None);
        assert_eq!(import.cards_unsupported, None);
    }
    let (unsupported, media) = derived(&mut store);
    assert_eq!(media, None);
    assert_eq!(
        unsupported.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![FIXTURE_CARD_FILTERED],
        "renderability is derived from the snapshot even for old imports"
    );
    assert_eq!(store.media_path("house.jpg").unwrap(), None);
}
