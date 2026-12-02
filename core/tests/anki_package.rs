//! Reading deck packages: the current format read whole, every other format and every damaged or oversized package refused, saying what, with nothing left behind.

mod support;

use std::path::PathBuf;

use shuhari_core::ErrorUser;
use shuhari_core::anki_package::{AnkiPackage, PackageLimits, package_read};
use shuhari_core::store::StorePaths;
use support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, FIXTURE_NOTETYPE_BASIC, FIXTURE_NOTETYPE_CLOZE,
    PackageFixture, PackageMember, collection_execute, dir_names, error_user,
    package_media_list_encode, package_member_mark_deflated, package_member_rename,
    package_members_write, package_meta_encode, sha256_hex, zstd_encode,
};

struct Place {
    root: tempfile::TempDir,
    paths: StorePaths,
}

impl Place {
    fn new() -> Place {
        let root = tempfile::tempdir().unwrap();
        let paths = StorePaths::new(&root.path().join("data"));
        Place { root, paths }
    }

    fn package(&self) -> PathBuf {
        self.root.path().join("deck.apkg")
    }

    fn read(&self, limits: &PackageLimits) -> Result<AnkiPackage, shuhari_core::Error> {
        package_read(&self.paths, &self.package(), limits)
    }

    /// Reading refused, and every scratch file it made is gone.
    fn refused(&self, limits: &PackageLimits) -> ErrorUser {
        let error = error_user(self.read(limits));
        assert_eq!(dir_names(&self.paths.tmp), Vec::<String>::new());
        error
    }

    fn write_members(&self, members: &[PackageMember]) {
        package_members_write(&self.package(), members);
    }
}

fn fixture() -> PackageFixture {
    PackageFixture::new(AnkiFixture::standard())
        .with_media("house.jpg", b"house image bytes")
        .with_media("kitap.mp3", b"sound")
}

fn invalid_detail(error: ErrorUser) -> String {
    match error {
        ErrorUser::PackageInvalid { detail, .. } => detail,
        other => panic!("expected an invalid package, got {other:?}"),
    }
}

fn member_set(members: &mut [PackageMember], name: &str, bytes: Vec<u8>) {
    members
        .iter_mut()
        .find(|member| member.name == name)
        .unwrap()
        .bytes = bytes;
}

#[test]
fn a_current_package_is_read_whole() {
    let place = Place::new();
    fixture().write(&place.package());
    let package = place.read(&PackageLimits::DEFAULT).unwrap();
    assert_eq!(package.format, 3);
    assert_eq!(package.file_name, "deck.apkg");
    assert_eq!(
        package.sha256,
        sha256_hex(&std::fs::read(place.package()).unwrap())
    );
    let standard = AnkiFixture::standard();
    assert_eq!(package.content.cards, standard.cards);
    assert_eq!(package.content.notes, standard.notes);
    assert_eq!(package.content.revlog, standard.revlog);
    let media: Vec<(String, String, u64)> = package
        .media
        .iter()
        .map(|media| (media.name.clone(), media.sha256.clone(), media.size))
        .collect();
    assert_eq!(
        media,
        vec![
            (
                "house.jpg".to_string(),
                sha256_hex(b"house image bytes"),
                17
            ),
            ("kitap.mp3".to_string(), sha256_hex(b"sound"), 5),
        ]
    );
    drop(package);
    assert_eq!(dir_names(&place.paths.tmp), Vec::<String>::new());
}

#[test]
fn a_package_without_media_is_read() {
    let place = Place::new();
    PackageFixture::new(AnkiFixture::standard()).write(&place.package());
    assert!(
        place
            .read(&PackageLimits::DEFAULT)
            .unwrap()
            .media
            .is_empty()
    );
}

#[test]
fn older_and_newer_formats_are_refused_as_such() {
    let place = Place::new();
    let members = fixture().members();
    let without_meta: Vec<PackageMember> = members
        .iter()
        .filter(|member| member.name != "meta")
        .cloned()
        .collect();
    place.write_members(&without_meta);
    assert!(matches!(
        place.refused(&PackageLimits::DEFAULT),
        ErrorUser::PackageFormatOlder { .. }
    ));
    for (version, newer) in [(1, false), (2, false), (0, true), (4, true)] {
        let mut members = members.clone();
        member_set(&mut members, "meta", package_meta_encode(version));
        place.write_members(&members);
        let error = place.refused(&PackageLimits::DEFAULT);
        match (newer, error) {
            (false, ErrorUser::PackageFormatOlder { .. }) => {}
            (true, ErrorUser::PackageFormatNewer { found, .. }) => assert_eq!(found, version),
            (_, other) => panic!("version {version}: {other:?}"),
        }
    }
}

#[test]
fn a_package_without_its_collection_or_media_list_is_refused() {
    let place = Place::new();
    for missing in ["collection.anki21b", "media"] {
        let members: Vec<PackageMember> = fixture()
            .members()
            .into_iter()
            .filter(|member| member.name != missing)
            .collect();
        place.write_members(&members);
        let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
        assert!(detail.contains(missing), "{detail}");
    }
}

#[test]
fn a_damaged_zstd_stream_is_refused() {
    let place = Place::new();
    let mut members = fixture().members();
    let mut collection = members[1].bytes.clone();
    let middle = collection.len() / 2;
    collection.truncate(middle);
    member_set(&mut members, "collection.anki21b", collection);
    place.write_members(&members);
    invalid_detail(place.refused(&PackageLimits::DEFAULT));
    let mut members = fixture().members();
    member_set(
        &mut members,
        "collection.anki21b",
        b"not zstd at all".to_vec(),
    );
    place.write_members(&members);
    invalid_detail(place.refused(&PackageLimits::DEFAULT));
    let mut members = fixture().members();
    member_set(&mut members, "0", b"not zstd at all".to_vec());
    place.write_members(&members);
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("house.jpg"), "{detail}");
}

#[test]
fn a_collection_that_is_no_database_is_refused() {
    let place = Place::new();
    let mut members = fixture().members();
    member_set(
        &mut members,
        "collection.anki21b",
        zstd_encode(b"plain text, not SQLite"),
    );
    place.write_members(&members);
    invalid_detail(place.refused(&PackageLimits::DEFAULT));
}

#[test]
fn every_cap_is_enforced() {
    let place = Place::new();
    fixture().write(&place.package());
    let size = std::fs::metadata(place.package()).unwrap().len();
    let cases: Vec<(&str, PackageLimits)> = vec![
        (
            "file",
            PackageLimits {
                file_bytes_max: size - 1,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "collection compressed",
            PackageLimits {
                collection_bytes_max: 100,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "collection decompressed",
            PackageLimits {
                collection_uncompressed_max: 4096,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "media list",
            PackageLimits {
                media_list_bytes_max: 10,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "media count",
            PackageLimits {
                media_count_max: 1,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "media file",
            PackageLimits {
                media_file_bytes_max: 16,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "media total",
            PackageLimits {
                media_total_bytes_max: 21,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "rows",
            PackageLimits {
                table_rows_max: 6,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "template",
            PackageLimits {
                template_bytes_max: 20,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "field",
            PackageLimits {
                note_field_bytes_max: 20,
                ..PackageLimits::DEFAULT
            },
        ),
        (
            "note",
            PackageLimits {
                note_bytes_max: 28,
                ..PackageLimits::DEFAULT
            },
        ),
    ];
    for (what, limits) in cases {
        let error = place.refused(&limits);
        assert!(
            matches!(error, ErrorUser::PackageInvalid { .. }),
            "{what}: {error:?}"
        );
    }
    // Just at each cap, read.
    let at = PackageLimits {
        file_bytes_max: size,
        media_count_max: 2,
        media_file_bytes_max: 17,
        media_total_bytes_max: 22,
        table_rows_max: 7,
        ..PackageLimits::DEFAULT
    };
    place.read(&at).unwrap();
}

#[test]
fn a_media_file_unlike_its_entry_is_refused() {
    let place = Place::new();
    let package = fixture();
    let mut wrong_size = package.media_entries();
    wrong_size[0].size += 1;
    let mut short = package.media_entries();
    short[1].size -= 1;
    let mut wrong_sha1 = package.media_entries();
    wrong_sha1[1].sha1[0] ^= 1;
    let mut short_sha1 = package.media_entries();
    short_sha1[0].sha1.pop();
    for (entries, name) in [
        (wrong_size, "house.jpg"),
        (short, "kitap.mp3"),
        (wrong_sha1, "kitap.mp3"),
        (short_sha1, "house.jpg"),
    ] {
        let mut members = package.members();
        member_set(&mut members, "media", package_media_list_encode(&entries));
        place.write_members(&members);
        let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
        assert!(detail.contains(name), "{detail}");
    }
}

#[test]
fn a_media_name_that_is_not_a_plain_file_name_is_refused() {
    let place = Place::new();
    let names = [
        "../house.jpg",
        "sub/house.jpg",
        "sub\\house.jpg",
        "..",
        ".",
        "",
        "line\nbreak.jpg",
        // "é" decomposed: not NFC.
        "caf\u{65}\u{301}.jpg",
    ];
    for name in names {
        let package = PackageFixture::new(AnkiFixture::standard()).with_media(name, b"x");
        package.write(&place.package());
        let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
        assert!(
            detail.contains("not a plain file name"),
            "{name:?}: {detail}"
        );
    }
    let package = PackageFixture::new(AnkiFixture::standard())
        .with_media("same.jpg", b"x")
        .with_media("same.jpg", b"y");
    package.write(&place.package());
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("twice"), "{detail}");
    // An NFC name outside ASCII is a plain file name.
    PackageFixture::new(AnkiFixture::standard())
        .with_media("café.jpg", b"x")
        .write(&place.package());
    place.read(&PackageLimits::DEFAULT).unwrap();
}

#[test]
fn members_beyond_what_the_package_accounts_for_are_refused() {
    let place = Place::new();
    let limits = PackageLimits {
        media_count_max: 2,
        ..PackageLimits::DEFAULT
    };
    let mut members = fixture().members();
    members.push(PackageMember {
        name: "2".to_string(),
        bytes: zstd_encode(b"x"),
    });
    place.write_members(&members);
    let detail = invalid_detail(place.refused(&limits));
    assert!(detail.contains("members"), "{detail}");
    // Within the count, a member the media list does not name.
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("\"2\""), "{detail}");
    let mut members = fixture().members();
    members.push(PackageMember {
        name: "notes.txt".to_string(),
        bytes: b"x".to_vec(),
    });
    place.write_members(&members);
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("notes.txt"), "{detail}");
    // A media file the list names, absent.
    let members: Vec<PackageMember> = fixture()
        .members()
        .into_iter()
        .filter(|member| member.name != "1")
        .collect();
    place.write_members(&members);
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("kitap.mp3"), "{detail}");
}

#[test]
fn two_members_of_one_name_are_refused() {
    let place = Place::new();
    let mut members = fixture().members();
    members.push(PackageMember {
        name: "dupe".to_string(),
        bytes: b"x".to_vec(),
    });
    members.push(PackageMember {
        name: "dupf".to_string(),
        bytes: b"y".to_vec(),
    });
    place.write_members(&members);
    package_member_rename(&place.package(), "dupf", "dupe");
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("same name"), "{detail}");
}

#[test]
fn a_compressed_member_is_refused() {
    let place = Place::new();
    fixture().write(&place.package());
    package_member_mark_deflated(&place.package(), "media");
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("\"media\""), "{detail}");
}

/// Writes the package with its collection changed by `sql` first.
fn write_with_sql(place: &Place, sql: &str) {
    let root = tempfile::tempdir().unwrap();
    let collection = root.path().join("c.anki2");
    AnkiFixture::standard().write(&collection);
    collection_execute(&collection, sql);
    let mut members = fixture().members();
    member_set(
        &mut members,
        "collection.anki21b",
        zstd_encode(&std::fs::read(&collection).unwrap()),
    );
    place.write_members(&members);
}

#[test]
fn a_collection_with_a_view_or_trigger_is_refused() {
    let place = Place::new();
    write_with_sql(&place, "CREATE VIEW v AS SELECT 1;");
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("view"), "{detail}");
    write_with_sql(
        &place,
        "CREATE TRIGGER t AFTER INSERT ON tags BEGIN SELECT 1; END;",
    );
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("trigger"), "{detail}");
    // A table read that is a view instead.
    write_with_sql(
        &place,
        "DROP TABLE graves; CREATE TABLE graves_real (oid integer); ",
    );
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("graves"), "{detail}");
}

#[test]
fn a_collection_of_another_shape_is_refused_naming_the_package() {
    let place = Place::new();
    write_with_sql(&place, "ALTER TABLE notes DROP COLUMN sfld;");
    let error = place.refused(&PackageLimits::DEFAULT);
    let ErrorUser::PackageInvalid { path, detail } = error else {
        panic!("{error:?}")
    };
    assert_eq!(path, dunce::canonicalize(place.package()).unwrap());
    assert!(detail.contains("sfld"), "{detail}");
    write_with_sql(&place, "CREATE VIRTUAL TABLE words USING fts5(text);");
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("virtual table"), "{detail}");
    // A cell of the wrong type: named by table, row and column, not by a scratch file.
    write_with_sql(
        &place,
        "UPDATE notes SET mod = 1.5 WHERE id = 1705000000001;",
    );
    let error = place.refused(&PackageLimits::DEFAULT);
    let ErrorUser::PackageInvalid { path, detail } = error else {
        panic!("{error:?}")
    };
    assert_eq!(path, dunce::canonicalize(place.package()).unwrap());
    assert!(
        detail.contains("notes") && detail.contains("mod"),
        "{detail}"
    );
}

/// A package whose collection is `fixture`, refused with a detail naming `expected`.
fn content_refused(fixture: AnkiFixture, expected: &str) {
    let place = Place::new();
    PackageFixture::new(fixture).write(&place.package());
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains(expected), "{expected}: {detail}");
}

#[test]
fn a_collection_that_does_not_hold_together_is_refused() {
    let mut fixture = AnkiFixture::standard();
    fixture.cards[0].nid = 42;
    content_refused(fixture, "card 1710000000001 has note 42");
    let mut fixture = AnkiFixture::standard();
    fixture.cards[0].did = 42;
    content_refused(fixture, "home deck 42");
    let mut fixture = AnkiFixture::standard();
    fixture.notes[0].mid = 42;
    content_refused(fixture, "note type 42");
    let mut fixture = AnkiFixture::standard();
    fixture.notes[0].fields.push("third".to_string());
    content_refused(fixture, "3 fields");
    let mut fixture = AnkiFixture::standard();
    fixture.cards[0].ord = 1;
    content_refused(fixture, "beyond the templates");
    let mut fixture = AnkiFixture::standard();
    fixture.notes[1].guid = fixture.notes[0].guid.clone();
    content_refused(fixture, "gUiD1");
    let mut fixture = AnkiFixture::standard();
    fixture.cards[1].nid = fixture.cards[0].nid;
    content_refused(fixture, "two cards of ord 0");
    let mut fixture = AnkiFixture::standard();
    fixture.cards.remove(1);
    content_refused(fixture, "note 1705000000002 has no card");
}

#[test]
fn a_template_nested_too_deep_is_refused() {
    let mut fixture = AnkiFixture::standard();
    let depth = shuhari_core::template::TEMPLATE_NESTING_MAX + 1;
    fixture.notetypes[0].templates[0].a_format = format!(
        "{}{{{{Back}}}}{}",
        "{{#Back}}".repeat(depth),
        "{{/Back}}".repeat(depth)
    );
    content_refused(fixture, "nest");
}

#[test]
fn a_package_refused_leaves_no_file_behind() {
    // Refused late, after the collection and a media file are decompressed.
    let place = Place::new();
    let package = fixture();
    let mut entries = package.media_entries();
    entries[1].sha1[0] ^= 1;
    let mut members = package.members();
    member_set(&mut members, "media", package_media_list_encode(&entries));
    place.write_members(&members);
    place.refused(&PackageLimits::DEFAULT);
}

#[test]
fn ids_ords_and_dues_out_of_range_are_refused() {
    for id in [0, -5, (1 << 53) + 1, i64::MAX] {
        let mut fixture = AnkiFixture::standard();
        let card = fixture.cards[0].id;
        fixture.revlog.retain(|row| row.cid != card);
        fixture.cards[0].id = id;
        content_refused(fixture, &format!("card id {id}"));
        let mut fixture = AnkiFixture::standard();
        let note = fixture.notes[0].id;
        fixture.notes[0].id = id;
        for card in &mut fixture.cards {
            if card.nid == note {
                card.nid = id;
            }
        }
        content_refused(fixture, &format!("note id {id}"));
        let mut fixture = AnkiFixture::standard();
        fixture.decks[1].id = id;
        for card in &mut fixture.cards {
            if card.did == FIXTURE_DECK_TURKISH {
                card.did = id;
            }
            if card.odid == FIXTURE_DECK_TURKISH {
                card.odid = id;
            }
        }
        content_refused(fixture, &format!("deck id {id}"));
        let mut fixture = AnkiFixture::standard();
        fixture.notetypes[1].id = id;
        for note in &mut fixture.notes {
            if note.mid == FIXTURE_NOTETYPE_CLOZE {
                note.mid = id;
            }
        }
        content_refused(fixture, &format!("note type id {id}"));
    }
    // A cloze card's ord is its cloze number, beyond any template, but not beyond what Anki stores.
    let mut fixture = AnkiFixture::standard();
    fixture.cards[2].ord = 70_000;
    content_refused(fixture, "ord 70000");
    for due in [1 << 41, -(1 << 41), i64::MAX] {
        let mut fixture = AnkiFixture::standard();
        fixture.cards[0].due = due;
        content_refused(fixture, &format!("due {due}"));
    }
}

/// A package whose `table` has no primary key, with its row of `id` given twice.
fn write_duplicated(place: &Place, table: &str, id: i64) {
    write_with_sql(
        place,
        &format!(
            "CREATE TABLE copy AS SELECT * FROM {table}; DROP TABLE {table}; ALTER TABLE copy RENAME TO {table}; INSERT INTO {table} SELECT * FROM {table} WHERE id = {id};"
        ),
    );
}

#[test]
fn an_id_given_twice_is_refused() {
    let place = Place::new();
    for (table, id, what) in [
        ("cards", 1_710_000_000_001, "card id"),
        ("notes", 1_705_000_000_001, "note id"),
        ("decks", FIXTURE_DECK_TURKISH, "deck id"),
        ("notetypes", FIXTURE_NOTETYPE_BASIC, "note type id"),
    ] {
        write_duplicated(&place, table, id);
        let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
        assert!(
            detail.contains(&format!("{what} {id}")) && detail.contains("twice"),
            "{table}: {detail}"
        );
    }
}

#[test]
fn css_and_template_work_over_their_caps_are_refused() {
    let mut fixture = AnkiFixture::standard();
    fixture.notetypes[0].css = "x".repeat(100);
    let place = Place::new();
    PackageFixture::new(fixture).write(&place.package());
    let detail = invalid_detail(place.refused(&PackageLimits {
        notetype_css_bytes_max: 99,
        ..PackageLimits::DEFAULT
    }));
    assert!(detail.contains("CSS"), "{detail}");
    place
        .read(&PackageLimits {
            notetype_css_bytes_max: 100,
            ..PackageLimits::DEFAULT
        })
        .unwrap();
    // Every card renders its template: three cards, two of Basic (9 + 40 bytes), one of cloze (14 + 32).
    let work: usize = AnkiFixture::standard()
        .cards
        .iter()
        .map(|card| {
            let fixture = AnkiFixture::standard();
            let note = fixture
                .notes
                .iter()
                .find(|note| note.id == card.nid)
                .unwrap();
            let notetype = fixture.notetypes.iter().find(|t| t.id == note.mid).unwrap();
            notetype.templates[0].q_format.len() + notetype.templates[0].a_format.len()
        })
        .sum();
    PackageFixture::new(AnkiFixture::standard()).write(&place.package());
    let detail = invalid_detail(place.refused(&PackageLimits {
        template_work_bytes_max: work - 1,
        ..PackageLimits::DEFAULT
    }));
    assert!(detail.contains("template"), "{detail}");
    place
        .read(&PackageLimits {
            template_work_bytes_max: work,
            ..PackageLimits::DEFAULT
        })
        .unwrap();
}

#[test]
fn a_media_name_longer_than_a_file_name_may_be_is_refused() {
    let place = Place::new();
    PackageFixture::new(AnkiFixture::standard())
        .with_media(&format!("{}.jpg", "a".repeat(252)), b"x")
        .write(&place.package());
    let detail = invalid_detail(place.refused(&PackageLimits::DEFAULT));
    assert!(detail.contains("255"), "{detail}");
    PackageFixture::new(AnkiFixture::standard())
        .with_media(&format!("{}.jpg", "a".repeat(251)), b"x")
        .write(&place.package());
    place.read(&PackageLimits::DEFAULT).unwrap();
}

/// The package is opened once, to copy it; everything after reads the copy. So a file rewritten or deleted after the copy changes nothing of what is read, and the hash is of the bytes read.
#[test]
fn a_package_is_read_from_its_one_copy_whatever_becomes_of_the_file_after() {
    use shuhari_core::anki_package::{package_copy, package_read_copy};
    let place = Place::new();
    fixture().write(&place.package());
    let original = std::fs::read(place.package()).unwrap();
    let summary = |package: &AnkiPackage| {
        (
            package.sha256.clone(),
            package.content.cards.len(),
            package
                .media
                .iter()
                .map(|media| (media.name.clone(), media.sha256.clone()))
                .collect::<Vec<_>>(),
        )
    };
    let expected = summary(&place.read(&PackageLimits::DEFAULT).unwrap());
    assert_eq!(expected.0, sha256_hex(&original));
    // Rewritten in place after the copy: another package entirely.
    let copied = package_copy(&place.paths, &place.package(), &PackageLimits::DEFAULT).unwrap();
    assert_eq!(copied.sha256(), sha256_hex(&original));
    PackageFixture::new(AnkiFixture::review_deck()).write(&place.package());
    assert_ne!(std::fs::read(place.package()).unwrap(), original);
    let rewritten = package_read_copy(&place.paths, copied, &PackageLimits::DEFAULT).unwrap();
    assert_eq!(summary(&rewritten), expected);
    drop(rewritten);
    // Deleted after the copy.
    fixture().write(&place.package());
    let copied = package_copy(&place.paths, &place.package(), &PackageLimits::DEFAULT).unwrap();
    std::fs::remove_file(place.package()).unwrap();
    let read = package_read_copy(&place.paths, copied, &PackageLimits::DEFAULT).unwrap();
    assert_eq!(summary(&read), expected);
    drop(read);
    assert_eq!(
        dir_names(&place.paths.tmp),
        Vec::<String>::new(),
        "the copy is removed once read"
    );
}
