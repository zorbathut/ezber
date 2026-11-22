//! `ezber-cli deck-import` and the `import` it constrains, driven as a user would: a preview writes nothing and says what would change, listing the cards the package lacks up to a cap; the import records one import and hands over nothing it did not create; an Anki collection import over it is refused unless asked to replace everything.

use std::path::Path;
use std::process::Command;

use ezber_core::store::{StoreOpenMode, StorePaths};
use ezber_core::test_support::{
    AnkiFixture, FIXTURE_DECK_DEFAULT, FIXTURE_DECK_TURKISH, FIXTURE_NOTETYPE_BASIC,
    PackageFixture, Scene, card_turkish, note_basic, store_open_mode, tree_state,
};

const CLI: &str = env!("CARGO_BIN_EXE_ezber-cli");

/// Runs `ezber-cli` with `args`; its standard output, or a failure with everything it printed.
fn cli(args: &[&str]) -> Result<String, String> {
    let output = Command::new(CLI).args(args).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    if output.status.success() {
        Ok(stdout)
    } else {
        assert!(!stderr.contains("panicked"), "{stderr}");
        Err(format!("{stdout}{stderr}"))
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

const CARD_NEW: i64 = 1_741_000_000_001;

/// A package of the Turkish deck holding one new card only, beside the Default deck: every card the collection has in that deck is missing from it.
fn package_one_new() -> PackageFixture {
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .decks
        .retain(|deck| deck.id == FIXTURE_DECK_DEFAULT || deck.id == FIXTURE_DECK_TURKISH);
    fixture
        .notetypes
        .retain(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC);
    fixture.notes = vec![note_basic(1_740_000_000_001, "kalem", "pen")];
    fixture.cards = vec![card_turkish(CARD_NEW, 1_740_000_000_001, Some(9))];
    fixture.revlog.clear();
    fixture.graves.clear();
    PackageFixture::new(fixture)
}

/// What a deck import must leave alone when it writes nothing: the log and every file the events name.
fn store_files(data: &Path) -> Vec<Vec<(String, String)>> {
    let paths = StorePaths::new(data);
    [paths.snapshots, paths.media, paths.media_manifests]
        .iter()
        .map(|dir| {
            if dir.exists() {
                tree_state(dir)
            } else {
                Vec::new()
            }
        })
        .collect()
}

fn events(data: &Path) -> usize {
    store_open_mode(data, StoreOpenMode::ReadOnly)
        .unwrap()
        .events()
        .unwrap()
        .len()
}

#[test]
fn a_preview_writes_nothing_and_the_import_then_does_what_it_said() {
    let scene = Scene::with_fixture(&AnkiFixture::review_deck_wide(25));
    let data = text(&scene.data);
    cli(&[
        "import",
        "--data-dir",
        data,
        "--collection",
        text(&scene.collection),
    ])
    .unwrap();
    let package = scene.root.path().join("deck.apkg");
    package_one_new().write(&package);
    let files = store_files(&scene.data);
    let count = events(&scene.data);
    let preview = cli(&[
        "deck-import",
        "--data-dir",
        data,
        "--package",
        text(&package),
        "--preview",
    ])
    .unwrap();
    assert_eq!(store_files(&scene.data), files);
    assert_eq!(events(&scene.data), count);
    // Every card of the deck but the new one is missing; a listing is capped and says how many more.
    let missing = 25 + 5;
    let listed = preview
        .lines()
        .filter(|line| line.trim_start().starts_with("anki:"))
        .count();
    assert!(listed > 0 && listed < missing, "{preview}");
    let rest = (missing - listed).to_string();
    assert!(
        preview
            .lines()
            .any(|line| line.contains(&rest) && !line.contains("anki:")),
        "{preview}"
    );
    assert!(preview.contains(&format!("{missing}")), "{preview}");
    let imported = cli(&[
        "deck-import",
        "--data-dir",
        data,
        "--package",
        text(&package),
    ])
    .unwrap();
    assert_ne!(imported, preview);
    assert_eq!(events(&scene.data), count + 1);
    // The plan printed is the same both times.
    let plan = |text: &str| -> Vec<String> {
        text.lines()
            .skip_while(|line| !line.starts_with("package "))
            .map(str::to_string)
            .collect()
    };
    assert_eq!(plan(&imported), plan(&preview));
    // Again: nothing to do, nothing written.
    let again = cli(&[
        "deck-import",
        "--data-dir",
        data,
        "--package",
        text(&package),
    ])
    .unwrap();
    assert_eq!(events(&scene.data), count + 1);
    assert_ne!(again, imported);
    // With removal, the missing cards go.
    cli(&[
        "deck-import",
        "--data-dir",
        data,
        "--package",
        text(&package),
        "--remove-missing",
    ])
    .unwrap();
    let mut store = store_open_mode(&scene.data, StoreOpenMode::ReadOnly).unwrap();
    let cards = store.index().unwrap().cards().unwrap();
    assert_eq!(
        cards
            .iter()
            .filter(|card| card.deck_home() == FIXTURE_DECK_TURKISH)
            .map(|card| card.id)
            .collect::<Vec<_>>(),
        vec![CARD_NEW]
    );
}

#[test]
fn a_preview_into_a_new_directory_leaves_none_behind() {
    let scene = Scene::new();
    let package = scene.root.path().join("deck.apkg");
    // Merged into nothing, every deck is created, its parent too, which the package has as Anki exports it.
    let mut fixture = package_one_new();
    fixture
        .collection
        .decks
        .push(ezber_core::anki_read::AnkiDeck {
            id: 1_790_000_000_001,
            name: "a languages".to_string(),
            mtime_secs: 0,
            usn: 0,
            kind: ezber_core::anki_read::AnkiDeckKind::Normal,
        });
    fixture.write(&package);
    let preview = cli(&[
        "deck-import",
        "--data-dir",
        text(&scene.data),
        "--package",
        text(&package),
        "--preview",
    ])
    .unwrap();
    assert!(!preview.is_empty());
    assert!(!scene.data.exists());
    // Imported for real, the store is made, with the deck's card in it.
    cli(&[
        "deck-import",
        "--data-dir",
        text(&scene.data),
        "--package",
        text(&package),
    ])
    .unwrap();
    // The import, and the handover of each deck it created.
    assert_eq!(events(&scene.data), 3);
}

#[test]
fn an_anki_import_over_a_deck_import_is_refused_unless_it_replaces_everything() {
    let scene = Scene::with_fixture(&AnkiFixture::review_deck());
    let data = text(&scene.data);
    let import = [
        "import",
        "--data-dir",
        data,
        "--collection",
        text(&scene.collection),
    ];
    cli(&import).unwrap();
    let package = scene.root.path().join("deck.apkg");
    package_one_new().write(&package);
    cli(&[
        "deck-import",
        "--data-dir",
        data,
        "--package",
        text(&package),
    ])
    .unwrap();
    let count = events(&scene.data);
    let refused = cli(&import).unwrap_err();
    assert!(refused.contains("1 cards"), "{refused}");
    assert_eq!(events(&scene.data), count);
    let mut replacing = import.to_vec();
    replacing.push("--replace-everything");
    cli(&replacing).unwrap();
    assert_eq!(events(&scene.data), count + 1);
    cli(&import).unwrap();
}

#[test]
fn a_package_of_an_older_format_is_refused_and_writes_nothing() {
    let scene = Scene::with_fixture(&AnkiFixture::review_deck());
    let data = text(&scene.data);
    cli(&[
        "import",
        "--data-dir",
        data,
        "--collection",
        text(&scene.collection),
    ])
    .unwrap();
    let package = scene.root.path().join("old.apkg");
    let members: Vec<_> = package_one_new()
        .members()
        .into_iter()
        .filter(|member| member.name != "meta")
        .collect();
    ezber_core::test_support::package_members_write(&package, &members);
    let files = store_files(&scene.data);
    let refused = cli(&[
        "deck-import",
        "--data-dir",
        data,
        "--package",
        text(&package),
    ])
    .unwrap_err();
    assert!(!refused.is_empty());
    assert_eq!(store_files(&scene.data), files);
}
