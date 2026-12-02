//! The files import events name, as they travel between stores: listed, read and written by kind and name, each checked against its name before it is written, and which of them a store's events need.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeSet;

use rusqlite::Connection;
use shuhari_core::ErrorUser;
use shuhari_core::anki_snapshot::snapshot_open;
use shuhari_core::media::{MediaManifest, MediaManifestEntry, media_manifest_read};
use shuhari_core::store::StorePaths;
use shuhari_core::store_file::{
    FileKind, FileRef, FileWritten, file_check, file_read, file_write, files_held, files_required,
    media_wanted,
};
use support::{MEDIA_HOUSE, Scene, error_user, sha256_hex, store_open};

/// A store that imported `Scene::with_media`, and one file of each kind it holds: its snapshot, its manifest and the blob of `house.jpg`.
fn files_of_an_import(scene: &Scene) -> Vec<(FileKind, String, Vec<u8>)> {
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let paths = store.paths().clone();
    [
        (FileKind::Snapshot, imported.summary.snapshot_sha256.clone()),
        (FileKind::Manifest, imported.media.manifest_sha256.clone()),
        (FileKind::Media, sha256_hex(MEDIA_HOUSE)),
    ]
    .into_iter()
    .map(|(kind, name)| {
        let bytes = file_read(&paths, kind, &name).unwrap();
        (kind, name, bytes)
    })
    .collect()
}

#[test]
fn a_file_is_written_only_when_its_bytes_are_the_file_its_name_names() {
    let scene = Scene::with_media();
    let files = files_of_an_import(&scene);
    let other = StorePaths::new(&scene.root.path().join("other"));
    for (index, (kind, name, bytes)) in files.iter().enumerate() {
        let (other_name, other_bytes) = {
            let (_, name, bytes) = &files[(index + 1) % files.len()];
            (name.clone(), bytes.clone())
        };
        let mut flipped = bytes.clone();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 0x01;
        let refused = [
            ("corrupt", name.clone(), flipped),
            ("truncated", name.clone(), bytes[..bytes.len() / 2].to_vec()),
            ("empty", name.clone(), Vec::new()),
            ("misnamed", other_name, bytes.clone()),
            ("another file under this name", name.clone(), other_bytes),
        ];
        for (case, name, bytes) in refused {
            assert!(
                matches!(
                    error_user(file_write(&other, *kind, &name, &bytes)),
                    ErrorUser::FileInvalid { .. }
                ),
                "{kind:?}: {case}"
            );
            assert!(
                file_check(*kind, &name, &bytes).is_err(),
                "{kind:?}: {case}"
            );
            assert!(
                files_held(&other, *kind).unwrap().is_empty(),
                "{kind:?}: {case}"
            );
        }
        assert!(file_check(*kind, name, bytes).is_ok());
        assert_eq!(
            file_write(&other, *kind, name, bytes).unwrap(),
            FileWritten::New
        );
        assert_eq!(
            files_held(&other, *kind).unwrap(),
            BTreeSet::from([name.clone()])
        );
        assert_eq!(&file_read(&other, *kind, name).unwrap(), bytes);
        // Held already: left as it is, whatever is given.
        assert_eq!(
            file_write(&other, *kind, name, b"anything").unwrap(),
            FileWritten::Held
        );
        assert_eq!(&file_read(&other, *kind, name).unwrap(), bytes);
    }
    // What was written reads as the store reads its own.
    snapshot_open(&other, &files[0].1).unwrap();
    media_manifest_read(&other, &files[1].1).unwrap();
    // No scratch file left behind by the refusals.
    assert!(std::fs::read_dir(&other.tmp).unwrap().next().is_none());
}

#[test]
fn a_manifest_whose_bytes_hash_to_its_name_but_do_not_read_as_a_manifest_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let paths = StorePaths::new(root.path());
    for bytes in [
        &b"{}"[..],
        b"not json",
        br#"{"format_version": 9, "media": [], "missing": []}"#,
    ] {
        let name = sha256_hex(bytes);
        assert!(matches!(
            error_user(file_write(&paths, FileKind::Manifest, &name, bytes)),
            ErrorUser::FileInvalid { .. }
        ));
    }
    // A media file is any bytes.
    let name = sha256_hex(b"not json");
    file_write(&paths, FileKind::Media, &name, b"not json").unwrap();
}

#[test]
fn a_name_that_is_not_64_lowercase_hexadecimal_digits_is_refused_before_any_path_is_used() {
    let root = tempfile::tempdir().unwrap();
    let paths = StorePaths::new(&root.path().join("store"));
    let valid = sha256_hex(b"x");
    let names = [
        valid.to_uppercase(),
        valid[1..].to_string(),
        format!("{valid}0"),
        format!("../{}", &valid[3..]),
        format!("{}/..", &valid[3..]),
        String::new(),
    ];
    for kind in FileKind::ALL {
        for name in &names {
            assert!(matches!(
                error_user(file_write(&paths, kind, name, b"x")),
                ErrorUser::FileInvalid { .. }
            ));
            assert!(matches!(
                error_user(file_read(&paths, kind, name)),
                ErrorUser::FileInvalid { .. }
            ));
        }
    }
    assert!(!paths.dir.exists(), "nothing created");
}

#[test]
fn files_held_lists_only_names_of_the_kind() {
    let scene = Scene::with_media();
    let files = files_of_an_import(&scene);
    let paths = StorePaths::new(&scene.data);
    // Someone else's files beside ours, and a name of ours in another kind's form.
    std::fs::write(paths.snapshots.join("notes.txt"), b"x").unwrap();
    std::fs::write(paths.snapshots.join(&files[0].1), b"x").unwrap();
    std::fs::write(paths.media.join(format!("{}.json", files[2].1)), b"x").unwrap();
    std::fs::create_dir(paths.media.join(sha256_hex(b"a directory"))).unwrap();
    assert_eq!(
        files_held(&paths, FileKind::Snapshot).unwrap(),
        BTreeSet::from([files[0].1.clone()])
    );
    assert_eq!(
        files_held(&paths, FileKind::Manifest).unwrap(),
        BTreeSet::from([files[1].1.clone()])
    );
    let media = files_held(&paths, FileKind::Media).unwrap();
    assert_eq!(
        media.len(),
        4,
        "every file of the folder, referenced or not"
    );
    assert!(media.contains(&files[2].1));
    assert!(
        files_held(
            &StorePaths::new(&scene.root.path().join("none")),
            FileKind::Media
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn an_import_needs_its_snapshot_and_manifest_and_wants_only_the_media_its_cards_reference() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let required = BTreeSet::from([
        FileRef {
            kind: FileKind::Snapshot,
            name: imported.summary.snapshot_sha256.clone(),
        },
        FileRef {
            kind: FileKind::Manifest,
            name: imported.media.manifest_sha256.clone(),
        },
    ]);
    assert_eq!(files_required(&store.events_unsent("m").unwrap()), required);
    let needed = store.files_needed().unwrap();
    assert_eq!(needed.required, required);
    assert_eq!(
        needed.manifest_latest.as_deref(),
        Some(imported.media.manifest_sha256.as_str())
    );
    let wanted: BTreeSet<String> = media_wanted(store.paths(), &imported.media.manifest_sha256)
        .unwrap()
        .into_keys()
        .collect();
    assert_eq!(
        wanted,
        BTreeSet::from([
            sha256_hex(MEDIA_HOUSE),
            sha256_hex(b"sound"),
            sha256_hex(b"paper")
        ]),
        "not unreferenced.jpg"
    );
}

#[test]
fn a_format_1_manifest_wants_every_file_it_lists() {
    // Format 1 listed only the referenced names that had a file.
    let manifest = MediaManifest {
        format_version: 1,
        media: vec![MediaManifestEntry {
            name: "house.jpg".to_string(),
            sha256: sha256_hex(MEDIA_HOUSE),
            size: MEDIA_HOUSE.len() as u64,
        }],
        referenced: None,
        missing: vec!["gone.png".to_string()],
        skipped: Vec::new(),
    };
    let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    let name = sha256_hex(&bytes);
    let root = tempfile::tempdir().unwrap();
    let paths = StorePaths::new(root.path());
    file_write(&paths, FileKind::Manifest, &name, &bytes).unwrap();
    assert_eq!(
        media_wanted(&paths, &name)
            .unwrap()
            .into_keys()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([sha256_hex(MEDIA_HOUSE)])
    );
}

#[test]
fn an_import_made_before_media_was_imported_needs_only_its_snapshot_and_wants_no_media() {
    let scene = Scene::with_media();
    let mut store = store_open(&scene.data);
    let imported = store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    drop(store);
    // An import as written before media was imported, later in the fold than the one with media.
    let mut payload: serde_json::Value = serde_json::from_str(&imported.event.payload).unwrap();
    let fields = payload.as_object_mut().unwrap();
    fields.retain(|key, _| !key.starts_with("media_"));
    Connection::open(StorePaths::new(&scene.data).log)
        .unwrap()
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES ('before-media', 'other', 1, ?1, 0, 'import', ?2)",
            rusqlite::params![imported.event.time_ms + 1, payload.to_string()],
        )
        .unwrap();
    let store = store_open(&scene.data);
    let needed = store.files_needed().unwrap();
    assert_eq!(needed.manifest_latest, None);
    assert_eq!(
        needed.required.len(),
        2,
        "the first import's snapshot and manifest; the second's snapshot is the same"
    );
    let events: Vec<_> = store
        .events()
        .unwrap()
        .iter()
        .map(shuhari_core::store_event::EventWire::of_record)
        .collect();
    assert_eq!(
        files_required(&events[1..]),
        BTreeSet::from([FileRef {
            kind: FileKind::Snapshot,
            name: imported.summary.snapshot_sha256.clone()
        }])
    );
}
