//! The scenes the app's self-drive scripts run on (`app/src/selfdrive.ts`), written on request. For `stage4`: the review deck of the core's tests (a learned card due, two new cards, a suspended one) with one more new card, so that a card never shown is on offer where the script needs a question at once. For `indicator`: the same with 40 more learned cards, all long overdue, so that the indicator's reference rate is known and it is time to work now.

use ezber_core::test_support::{AnkiFixture, card_turkish, note_basic};

/// The fourth card of the Turkish deck: new, after the other two in Anki's order.
const SCENE_CARD_NEW_LAST: i64 = 1_710_000_000_007;

fn selfdrive_scene() -> AnkiFixture {
    selfdrive_scene_on(AnkiFixture::review_deck())
}

fn selfdrive_scene_on(mut fixture: AnkiFixture) -> AnkiFixture {
    fixture
        .notes
        .push(note_basic(1_705_000_000_007, "kedi", "cat"));
    fixture.cards.push(card_turkish(
        SCENE_CARD_NEW_LAST,
        1_705_000_000_007,
        Some(7),
    ));
    fixture
}

#[test]
fn the_scene_holds_one_more_new_card_than_the_review_deck() {
    let scene = selfdrive_scene();
    let new = |fixture: &AnkiFixture| fixture.cards.iter().filter(|card| card.kind == 0).count();
    assert_eq!(new(&scene), new(&AnkiFixture::review_deck()) + 1);
}

/// Writes the scene's collection to `collection.anki2` in `EZBER_SELFDRIVE_SCENE_OUT`: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored`. Then import it with `ezber-cli`, hand over deck 1700000000001 and load a model (which may build the efficiency table into the index; the scripts do not depend on it).
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene().write(&out.join("collection.anki2"));
}

/// Writes the `indicator` script's scene likewise: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored selfdrive_scene_indicator_write`.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_indicator_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene_on(AnkiFixture::review_deck_wide(40)).write(&out.join("collection.anki2"));
}

/// Writes the `fit` and `autofit` scripts' scene likewise: the review deck's collection with the history of 60 more cards, enough for a fit that trains: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored selfdrive_scene_fit_write`. For `fit`, import it, hand over deck 1700000000001 and put the library's defaults in use (`ezber-cli model-default`); for `autofit`, import it and hand the deck over only.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_fit_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene_on(AnkiFixture::trainable()).write(&out.join("collection.anki2"));
}
