//! What a new card of a deck costs on its first day, in study time, from the log: the figure the intake charges for a new card of that deck (`scheduler::SchedulerIntakeCost::DeckFirstDay`). Pure: a card's inputs in, its figures out; a deck's figure is a pass over its cards' (`deck_cost`).
//!
//! **A first day** is a learning run's, as the history rule has it (`history::HistoryInstance::first_day`): from the run's first review through the review after which the card is no longer in its first day (`history::HistoryCard::learning`), that review included. In Shuhari that is the follow-up after the hold, or a recall hours after the review before; under Anki, graduation. So a Shuhari first day holds the next day's follow-up, and an Anki one ends without Anki's one-day review: the same asymmetry the intake's rests carry (`scheduler::SCHEDULER_FIRST_DAY_REST_HELD_MINUTES` is the follow-up). Each run is one sample; a run closed by a reset while in its first day is left out, its first day never having ended. The session takes the figures over eligible cards only (`deck_handover`), the cards the intake can offer: suspended cards are left out, Anki's leeches among them, so a hard deck's figure may read low.
//!
//! **What counts**, each showing capped at `study::STUDY_SHOWING_MAX_MS`: every graded Anki row in the window (cram rows too: the card was shown), at its revlog `time`; every Shuhari showing in it (`card_history::CardInputs::showings`), at its study time: the reviews the history takes in, at their place in its merge order, and the others (abandonments reported shown, reviews the history leaves out), placed among the card's Shuhari reviews by fold place, at the time of the review before them (the history's running maximum), or their own end before any. Such a showing with no run open at it, before the card's first run or between a reset and the next run, counts toward the run that comes next: the card was being shown as new. A run with a showing a script drove in its first day, or an Anki row with a negative time, is left out rather than counted at less than it cost.
//!
//! **A deck's figure** (`DeckCost`), in whole milliseconds so that it does not depend on the order cards are taken in. With `P` the prior (`scheduler::SCHEDULER_NEW_CARD_FIRST_DAY_MS`) and `k` `DECK_COST_SHRINK_CARDS`, a sum `S` over `n` samples is shrunk to the collection as `(S + k·P) / (n + k)`, rounded; with no samples that is `P`. First the runs whose first day has ended give `E0`. A run still in its first day contributes its minutes so far plus the rest its phase still costs scaled by `E0 / P` (`scheduler::SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES` and the two after it), and never less than `E0`: so a card just started does not count as a cheap one, while a hard card under way raises the figure at once, rather than only once its first day ends the next day. `E0` comes from the ended runs alone, so the figure is not circular. The deck's figure is the shrunk sum of both kinds.

use std::collections::BTreeMap;

use crate::card_history::CardInputs;
use crate::history::{Grade, HistoryFirstDayEnd, HistoryKey, HistoryLearning};
use crate::scheduler::{
    SCHEDULER_FIRST_DAY_REST_CONFIRMING_MINUTES, SCHEDULER_FIRST_DAY_REST_HELD_MINUTES,
    SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES, SCHEDULER_NEW_CARD_FIRST_DAY_MS,
    scheduler_minutes_ms,
};
use crate::study::STUDY_SHOWING_MAX_MS;

/// **[estimated]** How many cards' worth the collection's figure weighs against a deck's own: the owner's history's within-card variance of first-day minutes over the variance between its decks' means (3.07, deck study of 2026-11-24).
pub const DECK_COST_SHRINK_CARDS: i64 = 3;

/// **[guess]** Below this many samples a deck's figure is shown as a rough estimate: the deck study's "re-estimate after about ten more cards".
pub const DECK_COST_ROUGH_CARDS: u64 = 10;

/// One learning run of a card counted toward its deck's figure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckCostRun {
    /// The study time of its first day so far: all of it, once the day has ended.
    pub so_far_ms: i64,
    /// Where it stands while its first day is still going on; None once it has ended.
    pub going: Option<HistoryLearning>,
}

/// A card's runs counted toward its deck's figure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeckCostCard {
    pub runs: Vec<DeckCostRun>,
}

/// What a deck's new card is charged on its first day, and what that rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckCost {
    pub cost_ms: i64,
    /// Samples: runs whose first day ended, and runs still in it.
    pub runs: u64,
    pub runs_ended: u64,
    /// The study time of the ended runs' first days, and of the others' so far, unshrunk.
    pub ended_ms: i64,
    pub going_ms: i64,
}

impl DeckCost {
    /// The figure of a deck with nothing to go on: the collection's.
    pub const PRIOR: DeckCost = DeckCost {
        cost_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
        runs: 0,
        runs_ended: 0,
        ended_ms: 0,
        going_ms: 0,
    };

    pub fn minutes(&self) -> f64 {
        self.cost_ms as f64 / 60_000.0
    }

    /// Whether it rests on fewer than `DECK_COST_ROUGH_CARDS` samples.
    pub fn rough(&self) -> bool {
        self.runs < DECK_COST_ROUGH_CARDS
    }
}

/// `a / b` rounded half up, for `a ≥ 0` and `b > 0`.
fn div_round(a: i64, b: i64) -> i64 {
    (2 * a + b) / (2 * b)
}

fn shrink(sum_ms: i64, samples: u64) -> i64 {
    let samples = i64::try_from(samples).unwrap_or(i64::MAX / 4);
    div_round(
        sum_ms.saturating_add(DECK_COST_SHRINK_CARDS * SCHEDULER_NEW_CARD_FIRST_DAY_MS),
        samples + DECK_COST_SHRINK_CARDS,
    )
}

/// What a first day in `learning` still costs at the prior's rate.
fn rest_ms(learning: HistoryLearning) -> i64 {
    scheduler_minutes_ms(match learning {
        HistoryLearning::Unrecalled => SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES,
        HistoryLearning::Confirming { .. } => SCHEDULER_FIRST_DAY_REST_CONFIRMING_MINUTES,
        HistoryLearning::Held { .. } => SCHEDULER_FIRST_DAY_REST_HELD_MINUTES,
    })
}

/// A deck's figure over its cards (see the module documentation).
pub fn deck_cost<'a>(cards: impl IntoIterator<Item = &'a DeckCostCard>) -> DeckCost {
    let runs: Vec<&DeckCostRun> = cards.into_iter().flat_map(|card| &card.runs).collect();
    let (mut ended_ms, mut runs_ended, mut going_ms) = (0_i64, 0_u64, 0_i64);
    for run in &runs {
        match run.going {
            None => {
                ended_ms = ended_ms.saturating_add(run.so_far_ms);
                runs_ended += 1;
            }
            Some(_) => going_ms = going_ms.saturating_add(run.so_far_ms),
        }
    }
    let ended_cost_ms = shrink(ended_ms, runs_ended);
    let contributed_ms = runs
        .iter()
        .filter_map(|run| {
            let learning = run.going?;
            let rest = div_round(
                rest_ms(learning).saturating_mul(ended_cost_ms),
                SCHEDULER_NEW_CARD_FIRST_DAY_MS,
            );
            Some(run.so_far_ms.saturating_add(rest).max(ended_cost_ms))
        })
        .fold(ended_ms, i64::saturating_add);
    DeckCost {
        cost_ms: shrink(contributed_ms, runs.len() as u64),
        runs: runs.len() as u64,
        runs_ended,
        ended_ms,
        going_ms,
    }
}

/// The figure of each deck of `cards` (deck id and the card's figures), by deck id.
pub fn deck_costs<'a>(
    cards: impl IntoIterator<Item = (i64, &'a DeckCostCard)>,
) -> BTreeMap<i64, DeckCost> {
    let mut by_deck: BTreeMap<i64, Vec<&DeckCostCard>> = BTreeMap::new();
    for (deck_id, card) in cards {
        by_deck.entry(deck_id).or_default().push(card);
    }
    by_deck
        .into_iter()
        .map(|(deck_id, cards)| (deck_id, deck_cost(cards)))
        .collect()
}

/// One showing placed in the card's merge order, with its capped time; None for one with no usable time.
struct Placed {
    key: HistoryKey,
    ms: Option<i64>,
    /// A Shuhari showing the history does not take in, which may come before the card's first run.
    other: bool,
}

/// A card's runs counted toward its deck's figure; none when its history cannot be built (such a card is reported where it is excluded).
pub fn deck_cost_card(card_id: i64, inputs: &CardInputs) -> DeckCostCard {
    let Ok(history) = inputs.history(card_id) else {
        return DeckCostCard::default();
    };
    let mut placed = Vec::new();
    for row in &inputs.anki_rows {
        if Grade::from_rating(row.ease).is_none() {
            continue;
        }
        let ms = (row.taken_ms >= 0).then_some(row.taken_ms);
        placed.push(Placed {
            key: HistoryKey::anki(row.time_ms),
            ms,
            other: false,
        });
    }
    let review_times: BTreeMap<i64, i64> = inputs
        .reviews
        .iter()
        .map(|review| (review.place, review.time_ms))
        .collect();
    for showing in &inputs.showings {
        let (time_ms, other) = match review_times.get(&showing.place) {
            Some(&time_ms) => (time_ms, false),
            None => (
                review_times
                    .range(..showing.place)
                    .next_back()
                    .map_or(showing.end_ms, |(_, &time_ms)| time_ms),
                true,
            ),
        };
        placed.push(Placed {
            key: HistoryKey::shuhari(time_ms, showing.place),
            ms: showing.active_ms,
            other,
        });
    }
    let instances = history.instances();
    let mut sums: Vec<Option<i64>> = vec![Some(0); instances.len()];
    for showing in &placed {
        let index = instances
            .iter()
            .position(|instance| {
                instance
                    .first_day()
                    .is_some_and(|day| day.holds(showing.key))
            })
            .or_else(|| {
                // A showing with no run open at it, before the card's first run or after a reset, is part of the first day of the run that comes next.
                if !showing.other {
                    return None;
                }
                let next = instances.iter().position(|instance| {
                    instance
                        .first_day()
                        .is_some_and(|day| showing.key < day.first)
                })?;
                let open_before = next.checked_sub(1).is_some_and(|before| {
                    instances[before]
                        .closed_at()
                        .is_none_or(|closed| showing.key < closed)
                });
                (!open_before).then_some(next)
            });
        if let Some(index) = index {
            sums[index] = sums[index]
                .zip(showing.ms)
                .map(|(sum, ms)| sum.saturating_add(ms.min(STUDY_SHOWING_MAX_MS)));
        }
    }
    let runs = instances
        .iter()
        .zip(sums)
        .filter_map(|(instance, sum)| {
            let so_far_ms = sum?;
            match instance.first_day()?.end {
                HistoryFirstDayEnd::Ended { .. } => Some(DeckCostRun {
                    so_far_ms,
                    going: None,
                }),
                HistoryFirstDayEnd::Going => Some(DeckCostRun {
                    so_far_ms,
                    going: Some(history.learning()?),
                }),
                HistoryFirstDayEnd::Cut => None,
            }
        })
        .collect();
    DeckCostCard { runs }
}
