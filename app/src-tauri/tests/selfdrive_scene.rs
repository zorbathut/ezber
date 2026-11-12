//! The scene the app's self-drive script runs on (`app/src/selfdrive.ts`), written on request: the review deck of the core's tests (a learned card due, two new cards, a suspended one) with one more new card, so that a card never shown is on offer where the script needs a question at once.

use ezber_core::test_support::{AnkiFixture, card_turkish, note_basic};

/// The fourth card of the Turkish deck: new, after the other two in Anki's order.
const SCENE_CARD_NEW_LAST: i64 = 1_710_000_000_007;

fn selfdrive_scene() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck();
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

/// Writes the scene's collection to `collection.anki2` in `EZBER_SELFDRIVE_SCENE_OUT`: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored`. Then import it with `ezber-cli`, hand over deck 1700000000001 and load a model.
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
