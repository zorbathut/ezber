//! A deck's first-day cost from hand-built card histories (`deck_cost`).

use shuhari_core::card_history::{CardInputs, CardStudy};
use shuhari_core::deck_cost::{
    DECK_COST_ROUGH_CARDS, DeckCost, DeckCostCard, DeckCostRun, deck_cost, deck_cost_card,
    deck_costs,
};
use shuhari_core::history::{
    ANKI_KIND_LEARNING, ANKI_KIND_MANUAL, ANKI_KIND_REVIEW, Grade, HistoryAnkiRow,
    HistoryCorrection, HistoryLearning, HistoryResponse, HistoryShuhariReview,
};
use shuhari_core::scheduler::SCHEDULER_NEW_CARD_FIRST_DAY_MS;

const SECOND_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const P: i64 = SCHEDULER_NEW_CARD_FIRST_DAY_MS;

/// A card built up review by review, its Shuhari places following their order.
#[derive(Default)]
struct Card {
    inputs: CardInputs,
    place: i64,
}

impl Card {
    fn anki(mut self, time_ms: i64, kind: i64, ease: i64, ivl: i64, taken_ms: i64) -> Card {
        self.inputs.anki_rows.push(HistoryAnkiRow {
            time_ms,
            kind,
            ease,
            factor: 2500,
            ivl,
            taken_ms,
        });
        self
    }

    /// A Shuhari review answered at `time_ms` after `active_ms` of study (None: a script drove it).
    fn review(mut self, time_ms: i64, grade: Grade, active_ms: Option<i64>) -> Card {
        self.place += 1;
        self.inputs.reviews.push(HistoryShuhariReview {
            review_id: format!("r{}", self.place),
            place: self.place,
            time_ms,
            response: HistoryResponse::Graded(grade),
            guessed: false,
        });
        self.inputs.showings.push(CardStudy {
            place: self.place,
            end_ms: time_ms,
            active_ms,
        });
        self
    }

    fn abandoned(mut self, end_ms: i64, active_ms: i64) -> Card {
        self.place += 1;
        self.inputs.showings.push(CardStudy {
            place: self.place,
            end_ms,
            active_ms: Some(active_ms),
        });
        self
    }

    fn correct(mut self, review: i64, grade: Grade) -> Card {
        self.place += 1;
        self.inputs.corrections.push(HistoryCorrection {
            review_id: format!("r{review}"),
            place: self.place,
            grade: Some(grade),
            guessed: None,
        });
        self
    }

    fn cost(&self) -> DeckCostCard {
        deck_cost_card(1, &self.inputs)
    }
}

/// A Shuhari first day: shown and failed, recalled a minute later, confirmed ten minutes after, followed up 13 hours later; each showing taking `seconds`.
fn shuhari_day(start_ms: i64, seconds: i64) -> Card {
    let s = Some(seconds * SECOND_MS);
    Card::default()
        .review(start_ms, Grade::Again, s)
        .review(start_ms + MINUTE_MS, Grade::Good, s)
        .review(start_ms + 11 * MINUTE_MS, Grade::Good, s)
        .review(start_ms + 13 * HOUR_MS, Grade::Good, s)
}

fn ended(so_far_ms: i64) -> DeckCostCard {
    DeckCostCard {
        runs: vec![DeckCostRun {
            so_far_ms,
            going: None,
        }],
    }
}

#[test]
fn a_deck_with_nothing_to_go_on_costs_the_prior() {
    assert_eq!(deck_cost([]), DeckCost::PRIOR);
    assert_eq!(deck_cost([&DeckCostCard::default()]).cost_ms, P);
    assert_eq!(DeckCost::PRIOR.minutes(), 0.65);
    assert!(DeckCost::PRIOR.rough());
}

#[test]
fn a_deck_s_own_figure_is_shrunk_toward_the_prior_by_three_cards() {
    let dear = ended(3 * MINUTE_MS);
    for n in [1_u64, 3, 30] {
        let cards: Vec<&DeckCostCard> = (0..n).map(|_| &dear).collect();
        let cost = deck_cost(cards);
        let n = n as i64;
        let expected = (n * 3 * MINUTE_MS + 3 * P) as f64 / (n + 3) as f64;
        assert_eq!(cost.cost_ms, expected.round() as i64, "n = {n}");
        assert_eq!((cost.runs, cost.runs_ended), (n as u64, n as u64));
        assert_eq!(cost.ended_ms, n * 3 * MINUTE_MS);
        assert_eq!(cost.rough(), (n as u64) < DECK_COST_ROUGH_CARDS);
    }
    // Many cards: close to the deck's own mean.
    let cards: Vec<&DeckCostCard> = (0..3000).map(|_| &dear).collect();
    assert!((deck_cost(cards).cost_ms - 3 * MINUTE_MS).abs() < 200);
}

#[test]
fn a_card_in_its_first_day_counts_what_it_cost_so_far_and_its_rest_never_below_the_ended_figure() {
    let going = |so_far_ms, learning| DeckCostCard {
        runs: vec![DeckCostRun {
            so_far_ms,
            going: Some(learning),
        }],
    };
    // Nothing ended: the ended figure is the prior, so a just-started card counts as the prior.
    let just_started = going(5 * SECOND_MS, HistoryLearning::Unrecalled);
    assert_eq!(deck_cost([&just_started]).cost_ms, P);
    // A hard card under way raises it at once: 4 minutes so far and the unrecalled rest of 0.5 minutes.
    let hard = going(4 * MINUTE_MS, HistoryLearning::Unrecalled);
    let cost = deck_cost([&hard]);
    assert_eq!(
        cost.cost_ms,
        (4 * MINUTE_MS + 30 * SECOND_MS + 3 * P + 2) / 4
    );
    assert_eq!(
        (cost.runs, cost.runs_ended, cost.going_ms),
        (1, 0, 4 * MINUTE_MS)
    );
    // With ended cards the rest is scaled by their figure: two ended cards of 3 minutes give (6 + 1.95) / 5 minutes; the held rest of 0.1 minutes is scaled by that over 0.65.
    let dear = ended(3 * MINUTE_MS);
    let e0 = ((6 * MINUTE_MS + 3 * P) as f64 / 5.0).round() as i64;
    let held = going(2 * MINUTE_MS, HistoryLearning::Held { confirmed_ms: 0 });
    let rest = ((6 * SECOND_MS) as f64 * e0 as f64 / P as f64).round() as i64;
    let contribution = (2 * MINUTE_MS + rest).max(e0);
    let cost = deck_cost([&dear, &dear, &held]);
    assert_eq!(
        cost.cost_ms,
        ((6 * MINUTE_MS + contribution + 3 * P) as f64 / 6.0).round() as i64
    );
    // And floored at it.
    let cheap_so_far = going(SECOND_MS, HistoryLearning::Confirming { recalled_ms: 0 });
    let cost = deck_cost([&dear, &dear, &cheap_so_far]);
    assert_eq!(
        cost.cost_ms,
        ((6 * MINUTE_MS + e0 + 3 * P) as f64 / 6.0).round() as i64
    );
}

#[test]
fn decks_are_figured_apart() {
    let dear = ended(3 * MINUTE_MS);
    let cheap = ended(10 * SECOND_MS);
    let costs = deck_costs([(7, &dear), (9, &cheap), (7, &dear)]);
    assert_eq!(costs.len(), 2);
    assert!(costs[&7].cost_ms > P && costs[&9].cost_ms < P);
    assert_eq!(costs[&7].runs, 2);
}

#[test]
fn a_shuhari_first_day_counts_every_showing_through_its_follow_up_and_nothing_after() {
    let card = shuhari_day(HOUR_MS, 20).review(3 * 24 * HOUR_MS, Grade::Good, Some(20 * SECOND_MS));
    assert_eq!(card.cost(), ended(80 * SECOND_MS));
    // Until the follow-up it is still going on, held after its confirmation.
    let card = Card::default()
        .review(HOUR_MS, Grade::Again, Some(20 * SECOND_MS))
        .review(HOUR_MS + MINUTE_MS, Grade::Good, Some(20 * SECOND_MS))
        .review(HOUR_MS + 11 * MINUTE_MS, Grade::Good, Some(20 * SECOND_MS));
    assert_eq!(
        card.cost().runs,
        vec![DeckCostRun {
            so_far_ms: 60 * SECOND_MS,
            going: Some(HistoryLearning::Held {
                confirmed_ms: HOUR_MS + 11 * MINUTE_MS
            }),
        }]
    );
}

#[test]
fn each_showing_counts_at_most_a_minute_from_either_source() {
    let card = Card::default()
        .anki(HOUR_MS, ANKI_KIND_LEARNING, 1, -60, 5 * MINUTE_MS)
        .anki(
            HOUR_MS + MINUTE_MS,
            ANKI_KIND_LEARNING,
            3,
            1,
            10 * SECOND_MS,
        );
    assert_eq!(card.cost(), ended(70 * SECOND_MS));
    let card = shuhari_day(HOUR_MS, 600);
    assert_eq!(card.cost(), ended(4 * MINUTE_MS));
}

#[test]
fn an_anki_first_day_ends_at_graduation_and_cram_rows_in_it_count() {
    let cram_kind = shuhari_core::history::ANKI_KIND_FILTERED;
    let mut card = Card::default()
        .anki(HOUR_MS, ANKI_KIND_LEARNING, 1, -60, 10 * SECOND_MS)
        .anki(HOUR_MS + MINUTE_MS, cram_kind, 3, 1, 7 * SECOND_MS)
        .anki(
            HOUR_MS + 2 * MINUTE_MS,
            ANKI_KIND_LEARNING,
            3,
            1,
            5 * SECOND_MS,
        )
        .anki(
            HOUR_MS + 24 * HOUR_MS,
            ANKI_KIND_REVIEW,
            3,
            3,
            4 * SECOND_MS,
        );
    // A cram row is filtered with a zero factor.
    card.inputs.anki_rows[1].factor = 0;
    assert_eq!(card.cost(), ended(22 * SECOND_MS));
}

#[test]
fn a_first_day_begun_in_anki_carries_on_in_shuhari() {
    let card = Card::default()
        .anki(HOUR_MS, ANKI_KIND_LEARNING, 1, -60, 10 * SECOND_MS)
        .review(HOUR_MS + MINUTE_MS, Grade::Good, Some(20 * SECOND_MS))
        .review(HOUR_MS + 11 * MINUTE_MS, Grade::Good, Some(20 * SECOND_MS))
        .review(HOUR_MS + 13 * HOUR_MS, Grade::Good, Some(20 * SECOND_MS));
    assert_eq!(card.cost(), ended(70 * SECOND_MS));
}

#[test]
fn abandonments_count_in_their_first_day_and_before_the_first_review() {
    let card = Card::default()
        .abandoned(HOUR_MS - MINUTE_MS, 30 * SECOND_MS)
        .review(HOUR_MS, Grade::Again, Some(20 * SECOND_MS))
        .abandoned(HOUR_MS + 30 * SECOND_MS, 9 * SECOND_MS)
        .review(HOUR_MS + MINUTE_MS, Grade::Good, Some(20 * SECOND_MS))
        .review(HOUR_MS + 11 * MINUTE_MS, Grade::Good, Some(20 * SECOND_MS))
        .review(HOUR_MS + 13 * HOUR_MS, Grade::Good, Some(20 * SECOND_MS))
        .abandoned(HOUR_MS + 30 * HOUR_MS, 40 * SECOND_MS);
    assert_eq!(card.cost(), ended(119 * SECOND_MS));
}

#[test]
fn a_scripted_showing_or_an_untimed_anki_row_leaves_its_run_out() {
    let card = Card::default()
        .review(HOUR_MS, Grade::Again, Some(20 * SECOND_MS))
        .review(HOUR_MS + MINUTE_MS, Grade::Good, None);
    assert_eq!(card.cost(), DeckCostCard::default());
    let card = Card::default().anki(HOUR_MS, ANKI_KIND_LEARNING, 1, -60, -1);
    assert_eq!(card.cost(), DeckCostCard::default());
}

#[test]
fn a_run_reset_in_its_first_day_is_left_out_and_the_next_one_counts() {
    let card = Card::default()
        .anki(HOUR_MS, ANKI_KIND_LEARNING, 1, -60, 10 * SECOND_MS)
        .anki(HOUR_MS + MINUTE_MS, ANKI_KIND_MANUAL, 0, 0, 0)
        .anki(2 * HOUR_MS, ANKI_KIND_LEARNING, 3, 1, 6 * SECOND_MS);
    let mut card = card;
    // A reset is a Manual row with a zero factor.
    card.inputs.anki_rows[1].factor = 0;
    assert_eq!(card.cost(), ended(6 * SECOND_MS));
}

#[test]
fn a_correction_that_moves_the_end_of_a_first_day_moves_what_it_counts() {
    // Passed on first sight, confirmed a minute later, and reviewed again in the hold: that review ends the first day. Corrected to a failed confirmation, the card is back to its first step, the review after it starts a new confirmation, and the recall the next day ends the first day there.
    let card = Card::default()
        .review(HOUR_MS, Grade::Good, Some(10 * SECOND_MS))
        .review(HOUR_MS + MINUTE_MS, Grade::Good, Some(10 * SECOND_MS))
        .review(HOUR_MS + 2 * MINUTE_MS, Grade::Good, Some(10 * SECOND_MS))
        .review(HOUR_MS + 13 * HOUR_MS, Grade::Good, Some(10 * SECOND_MS));
    assert_eq!(card.cost(), ended(30 * SECOND_MS));
    let card = card.correct(2, Grade::Again);
    assert_eq!(card.cost(), ended(40 * SECOND_MS));
}

#[test]
fn a_card_whose_history_cannot_be_built_counts_nothing() {
    let mut card = shuhari_day(HOUR_MS, 10);
    card.inputs.reviews[1].place = card.inputs.reviews[0].place;
    assert_eq!(card.cost(), DeckCostCard::default());
}

#[test]
fn a_showing_between_a_reset_and_the_next_run_counts_toward_that_run_and_one_past_a_first_day_toward_none()
 {
    // Learned in Anki, reset, shown in Shuhari and taken down, then learned again in Shuhari: the abandonment is the new run's first showing.
    let mut card = Card::default()
        .anki(HOUR_MS, ANKI_KIND_LEARNING, 3, 1, 10 * SECOND_MS)
        .anki(2 * HOUR_MS, ANKI_KIND_MANUAL, 0, 0, 0);
    card.inputs.anki_rows[1].factor = 0;
    let card = card
        .abandoned(3 * HOUR_MS, 30 * SECOND_MS)
        .review(4 * HOUR_MS, Grade::Good, Some(5 * SECOND_MS))
        .review(4 * HOUR_MS + MINUTE_MS, Grade::Good, Some(5 * SECOND_MS))
        .review(4 * HOUR_MS + 13 * HOUR_MS, Grade::Good, Some(5 * SECOND_MS));
    assert_eq!(
        card.cost().runs,
        vec![
            DeckCostRun {
                so_far_ms: 10 * SECOND_MS,
                going: None
            },
            DeckCostRun {
                so_far_ms: 45 * SECOND_MS,
                going: None
            },
        ]
    );
    // Without the reset, the abandonment comes after the first day ended, in the same run: it counts toward none.
    let card = Card::default()
        .anki(HOUR_MS, ANKI_KIND_LEARNING, 3, 1, 10 * SECOND_MS)
        .abandoned(3 * HOUR_MS, 30 * SECOND_MS);
    assert_eq!(card.cost(), ended(10 * SECOND_MS));
}
