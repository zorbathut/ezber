//! The guessable kind: which cards' early reviews are left out of the indicator's levels and offered after the rest, by their history and by how their answer stands in their deck.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeMap;

use shuhari_core::anki_read::AnkiDeck;
use shuhari_core::guessable::{
    GUESSABLE_ANSWER_SHARE_MIN, GUESSABLE_DECK_CARDS_MIN, GuessableRule, GuessableShare,
    guessable_first_sight, guessable_kind,
};
use shuhari_core::history::{Grade, HistoryInstance, HistoryReview};
use shuhari_core::model::MODEL_DAY_MS;
use support::{
    AnkiFixture, FIXTURE_CARD_FILTERED, FIXTURE_DECK_DEFAULT, FIXTURE_DECK_FILTERED,
    REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY, Scene, card_turkish, note_basic, store_open,
};

fn run(reviews: &[(i64, Grade)]) -> HistoryInstance {
    let mut instance = HistoryInstance::new(HistoryReview {
        time_ms: reviews[0].0,
        grade: reviews[0].1,
    });
    for &(time_ms, grade) in &reviews[1..] {
        instance = instance.extended(HistoryReview { time_ms, grade }).unwrap();
    }
    instance
}

/// The history condition alone: under the rule before answers were looked at, it is the whole rule.
fn first_sight(instance: &HistoryInstance) -> bool {
    guessable_kind(
        guessable_first_sight(instance),
        None,
        GuessableRule::FirstSight,
    )
}

#[test]
fn a_card_passed_on_first_sight_and_never_failed_on_a_later_day_is_of_the_guessable_kind_under_the_rule_before()
 {
    let day = MODEL_DAY_MS;
    assert!(first_sight(&run(&[(0, Grade::Good)])));
    assert!(first_sight(&run(&[
        (0, Grade::Hard),
        (3 * day, Grade::Good),
        (20 * day, Grade::Easy)
    ])));
    // A failure within the day of the review before is not on a later day.
    assert!(first_sight(&run(&[
        (0, Grade::Good),
        (3 * day, Grade::Good),
        (3 * day + 600_000, Grade::Again),
        (3 * day + 1_200_000, Grade::Good)
    ])));
    assert!(first_sight(&run(&[
        (0, Grade::Good),
        (day - 1, Grade::Again)
    ])));
    assert!(!first_sight(&run(&[(0, Grade::Good), (day, Grade::Again)])));
    assert!(!first_sight(&run(&[
        (0, Grade::Good),
        (3 * day, Grade::Good),
        (30 * day, Grade::Again),
        (31 * day, Grade::Good)
    ])));
    // A first exposure is not a pass on first sight.
    assert!(!first_sight(&run(&[
        (0, Grade::Again),
        (60_000, Grade::Good)
    ])));
}

fn share(answer_cards: u64, deck_answered: u64) -> GuessableShare {
    GuessableShare {
        answer_cards,
        deck_answered,
    }
}

#[test]
fn an_answer_is_common_from_a_third_of_its_deck_in_a_deck_of_ten_cards_with_an_answer() {
    assert_eq!(
        (
            GUESSABLE_ANSWER_SHARE_MIN.cards,
            GUESSABLE_ANSWER_SHARE_MIN.of
        ),
        (1, 3)
    );
    assert_eq!(GUESSABLE_DECK_CARDS_MIN, 10);
    // Exactly a third, and just under.
    assert!(share(4, 12).common());
    assert!(!share(3, 12).common());
    assert!(share(10, 30).common());
    assert!(!share(9, 28).common());
    assert!(share(1_000_000_000, 3_000_000_000).common());
    assert!(!share(999_999_999, 3_000_000_000).common());
    // A deck of fewer than ten cards with an answer has no common answer.
    assert!(!share(9, 9).common());
    assert!(!share(3, 9).common());
    assert!(share(10, 10).common());
}

#[test]
fn a_card_is_of_the_guessable_kind_when_both_its_history_and_its_answer_say_so() {
    let day = MODEL_DAY_MS;
    let passed = run(&[(0, Grade::Good), (3 * day, Grade::Good)]);
    let failed = run(&[(0, Grade::Good), (3 * day, Grade::Again)]);
    let common = share(8, 12);
    let rare = share(1, 12);
    let rule = GuessableRule::FirstSightCommonAnswer;
    assert!(guessable_kind(
        guessable_first_sight(&passed),
        Some(&common),
        rule
    ));
    assert!(!guessable_kind(
        guessable_first_sight(&passed),
        Some(&rare),
        rule
    ));
    assert!(
        !guessable_kind(guessable_first_sight(&passed), None, rule),
        "a card with no answer"
    );
    assert!(!guessable_kind(
        guessable_first_sight(&failed),
        Some(&common),
        rule
    ));
    assert!(!guessable_kind(
        guessable_first_sight(&failed),
        Some(&rare),
        rule
    ));
    assert!(!guessable_kind(guessable_first_sight(&failed), None, rule));
    // The rule before reads the history alone.
    for answer in [Some(&common), Some(&rare), None] {
        assert!(guessable_kind(
            guessable_first_sight(&passed),
            answer,
            GuessableRule::FirstSight
        ));
        assert!(!guessable_kind(
            guessable_first_sight(&failed),
            answer,
            GuessableRule::FirstSight
        ));
    }
}

const SHARE_NOTE_FIRST: i64 = 1_740_000_000_000;
const SHARE_CARD_FIRST: i64 = 1_741_000_000_000;
const SHARE_DECK_SUB: i64 = 1_700_000_000_009;

/// The review deck (in the Turkish deck: book, water, bread and apple, and the cloze card, which has no answer, from the filtered deck; in the Default deck, a picture) with `yes` more cards in the Turkish deck answered "Yes", in assorted spellings, and three in a subdeck of it.
fn share_fixture(yes: i64) -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck();
    fixture.decks.push(AnkiDeck {
        id: SHARE_DECK_SUB,
        name: "a languages\u{1f}Türkçe\u{1f}evet".to_string(),
        mtime_secs: 1_700_000_000,
        usn: 2,
        kind: shuhari_core::anki_read::AnkiDeckKind::Normal,
    });
    let spellings = ["Yes", "yes", " <b>YES</b>", "yes&nbsp;"];
    for index in 0..yes + 3 {
        let note = SHARE_NOTE_FIRST + index;
        fixture.notes.push(note_basic(
            note,
            &format!("evet {index}"),
            spellings[index as usize % 4],
        ));
        let mut card = card_turkish(SHARE_CARD_FIRST + index, note, Some(10 + index));
        if index >= yes {
            card.did = SHARE_DECK_SUB;
        }
        fixture.cards.push(card);
    }
    fixture
}

fn shares_of(fixture: &AnkiFixture) -> BTreeMap<i64, GuessableShare> {
    let scene = Scene::with_fixture(fixture);
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store.index().unwrap().card_answer_shares().unwrap()
}

#[test]
fn the_index_counts_each_card_s_answer_among_its_home_deck_s_cards() {
    let shares = shares_of(&share_fixture(8));
    // The Turkish deck: book, water, bread, apple, the cloze card and eight cards answered yes; twelve with an answer.
    let yes = share(8, 12);
    for index in 0..8 {
        assert_eq!(shares[&(SHARE_CARD_FIRST + index)], yes, "{index}");
    }
    assert_eq!(shares[&REVIEW_CARD_LEARNED], share(1, 12));
    assert_eq!(shares[&REVIEW_CARD_NEW_EARLY], share(1, 12));
    // No answer, no share, and no count in the share of others: the cloze card and the Default deck's picture.
    assert!(!shares.contains_key(&FIXTURE_CARD_FILTERED));
    assert!(!shares.contains_key(&1_710_000_000_002));
    // The subdeck is a deck of its own, not pooled with the deck above it.
    for index in 8..11 {
        assert_eq!(shares[&(SHARE_CARD_FIRST + index)], share(3, 3), "{index}");
    }
    assert!(yes.common() && !shares[&REVIEW_CARD_LEARNED].common());
    assert_eq!(shares.len(), 4 + 8 + 3);
}

#[test]
fn a_card_moved_to_another_deck_is_counted_there() {
    let mut fixture = share_fixture(8);
    let moved = SHARE_CARD_FIRST;
    fixture
        .cards
        .iter_mut()
        .find(|card| card.id == moved)
        .unwrap()
        .did = FIXTURE_DECK_DEFAULT;
    let shares = shares_of(&fixture);
    assert_eq!(shares[&moved], share(1, 1));
    assert_eq!(shares[&(SHARE_CARD_FIRST + 1)], share(7, 11));
    // A card in a filtered deck counts in its home deck.
    let mut fixture = share_fixture(8);
    let card = fixture
        .cards
        .iter_mut()
        .find(|card| card.id == moved)
        .unwrap();
    card.odid = card.did;
    card.did = FIXTURE_DECK_FILTERED;
    assert_eq!(shares_of(&fixture)[&moved], share(8, 12));
}

#[test]
fn a_deck_at_and_under_ten_cards_with_an_answer() {
    // Book, water, bread, apple and five yes: nine with an answer.
    let shares = shares_of(&share_fixture(5));
    let yes = shares[&SHARE_CARD_FIRST];
    assert_eq!(yes, share(5, 9));
    assert!(!yes.common());
    let shares = shares_of(&share_fixture(6));
    let yes = shares[&SHARE_CARD_FIRST];
    assert_eq!(yes, share(6, 10));
    assert!(yes.common());
}

#[test]
fn cards_with_no_answer_do_not_dilute_the_share_of_those_with_one() {
    // The Turkish deck with 300 cloze cards beside its 30 with an answer, 26 of them yes: the yes cards' answer is common there.
    let mut fixture = share_fixture(26);
    for index in 0..300 {
        let note = 1_742_000_000_000 + index;
        fixture.notes.push(shuhari_core::anki_read::AnkiNote {
            id: note,
            guid: format!("cloze{index}"),
            mid: support::FIXTURE_NOTETYPE_CLOZE,
            mod_secs: 1_705_000_100,
            usn: 4,
            tags: String::new(),
            fields: vec![format!("{{{{c1::şehir {index}}}}}"), String::new()],
            csum: 0,
            flags: 0,
            data: String::new(),
        });
        fixture.cards.push(card_turkish(
            1_743_000_000_000 + index,
            note,
            Some(1_000 + index),
        ));
    }
    let shares = shares_of(&fixture);
    assert_eq!(shares[&SHARE_CARD_FIRST], share(26, 30));
    assert!(shares[&SHARE_CARD_FIRST].common());
    assert!(!shares.contains_key(&1_743_000_000_000));
}
