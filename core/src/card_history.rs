//! The adapter from stored data to model histories: per card, its Anki revlog rows as the index has them now and its Ezber review events, as `history` takes them.
//!
//! Anki rows are the latest import's revlog (`AnkiIndex::revlog_current`), so rows that vanished from Anki (undone or deleted) are left out, without the dropped conflicts (see `deck_handover`).
//!
//! **Order and time of Ezber's own events.** Ezber's events are ordered by their place in the fold (`event_ledger::events_fold_order`: by the envelope time their writer's clock gave them, at one clock reading by the order their writer wrote them), never by the times in their payloads. A correction applies to its review, by id, wherever each sorts; of several corrections of one review, the latest in the fold wins. A review is timed by the core's clock when its answer reached it (the grade, or the stuck press), the clock the scheduler runs on; and so that a clock stepping back, or two devices' clocks disagreeing, can neither reorder a card's reviews nor make its history invalid, the time used is the running maximum, over the card's reviews in fold order, of those receipt times. The raw times stay in the log, untouched; the front end's own stamps are kept there for analysis.
//!
//! **Events this version cannot interpret** never fail anything: each is left out and reported as a `CardNotice`. A review with a grade of 1 to 4 is a graded review whatever its response mode or reveal button says (a later version's typed answer is still a self-assessed grade here); a stuck press without a grade is a failure; any other review without a usable grade, a review of a card that is not an Anki card's, and a correction of a review not used, with an unusable grade, or carrying neither a grade nor a guess mark are reported and left out, the rest of the card's history standing. A review that is left out still counts as a showing, since the card was in front of the user.
//!
//! **Guesses.** A review's guess mark (absent meaning not marked) and a correction's go to the history rule, which counts a guessed answer as not recalled (`history::HistoryInForce::model_grade`); the pressed grade stays in the log. A mark another writer put on a stuck press, which our writer never does, changes nothing (a stuck press is not recalled either way) and is reported.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::Error;
use crate::anki_read::{AnkiCard, AnkiRevlog};
use crate::deck_handover::{Conflict, ConflictKind, DeckSeen, conflicts_find, deck_seen_read};
use crate::event::{EventRevealButton, EventReview, EventReviewAbandoned, card_id_anki_parse};
use crate::event_ledger::{EventLedger, LedgerEntry};
use crate::history::{
    Grade, HistoryAnkiRow, HistoryCard, HistoryCorrection, HistoryError, HistoryEzberReview,
    HistoryInForce, HistoryInstance, HistoryResponse, ezber_in_force,
};
use crate::store::Store;
use crate::study::StudyShowing;

/// Everything one card's history is built from, and the study time of its showings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardInputs {
    pub anki_rows: Vec<HistoryAnkiRow>,
    pub reviews: Vec<HistoryEzberReview>,
    pub corrections: Vec<HistoryCorrection>,
    /// The latest time (core clock) the card was reported shown in Ezber, reviewed or abandoned.
    pub last_shown_ms: Option<i64>,
    /// Each Anki row's answer time, its revlog `time` column as Anki logged it, by the row's id (`HistoryAnkiRow::time_ms`).
    pub anki_taken_ms: BTreeMap<i64, i64>,
    /// Every Ezber showing of the card in fold order: each review, those the history leaves out included, and each abandonment of the card reported shown.
    pub showings: Vec<CardStudy>,
}

/// One Ezber showing of a card and its study time (`study::StudyShowing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardStudy {
    pub place: i64,
    /// When it ended, by the core's clock.
    pub end_ms: i64,
    /// None for a showing a script drove, which is nobody's study.
    pub active_ms: Option<i64>,
}

/// An event left out of the histories, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardNotice {
    /// The card it is about, when that is known.
    pub card_id: Option<i64>,
    pub event_id: String,
    pub reason: String,
}

/// A card whose history cannot be used at all: it is left out of scheduling and fitting, and reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardProblem {
    pub card_id: i64,
    pub reason: String,
}

/// Every card's inputs, by numeric Anki id, with the events left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardsInputs {
    pub cards: BTreeMap<i64, CardInputs>,
    pub notices: Vec<CardNotice>,
}

/// What a review contributes to its card's history, or why it contributes nothing.
fn review_interpret(review: &EventReview) -> Result<(i64, HistoryResponse), String> {
    match (review.grade, &review.reveal_button) {
        (Some(grade), _) => {
            let grade = Grade::from_rating(i64::from(grade))
                .ok_or_else(|| format!("its grade {grade} is not 1 to 4"))?;
            Ok((
                review
                    .answered_received_ms
                    .unwrap_or(review.reveal_received_ms),
                HistoryResponse::Graded(grade),
            ))
        }
        (None, EventRevealButton::Stuck) => Ok((review.reveal_received_ms, HistoryResponse::Stuck)),
        (None, button) => Err(format!(
            "it has no grade and its reveal button {:?} is not a stuck press",
            button.as_str()
        )),
    }
}

impl CardInputs {
    pub fn history(&self, card_id: i64) -> Result<HistoryCard, CardProblem> {
        HistoryCard::from_reviews(&self.anki_rows, &self.reviews, &self.corrections).map_err(
            |error| CardProblem {
                card_id,
                reason: error.to_string(),
            },
        )
    }

    /// How many of the card's reviews have a grade in force marked as a guess.
    pub fn reviews_guessed(&self) -> Result<usize, HistoryError> {
        Ok(ezber_in_force(&self.reviews, &self.corrections)?
            .iter()
            .filter(|in_force| in_force.grade.is_some() && in_force.guessed)
            .count())
    }

    /// The grade and guess mark in force for one of the card's reviews after its corrections; None if the review is not among those used.
    pub fn review_in_force(
        &self,
        review_event_id: &str,
    ) -> Result<Option<HistoryInForce>, HistoryError> {
        let Some(index) = self
            .reviews
            .iter()
            .position(|review| review.review_id == review_event_id)
        else {
            return Ok(None);
        };
        Ok(Some(
            ezber_in_force(&self.reviews, &self.corrections)?[index],
        ))
    }

    fn shown_at(&mut self, time_ms: i64) {
        self.last_shown_ms = self.last_shown_ms.max(Some(time_ms));
    }

    /// Adds a review, which must come after every review already added in the fold. Returns why it is left out of the history, if it is.
    pub(crate) fn review_add(&mut self, entry: &LedgerEntry<EventReview>) -> Result<(), String> {
        self.shown_at(entry.payload.shown_received_ms);
        self.showings.push(CardStudy {
            place: entry.place,
            end_ms: StudyShowing::review_end_ms(entry),
            active_ms: StudyShowing::of_review(entry).map(|showing| showing.active_ms),
        });
        let (received_ms, response) = review_interpret(&entry.payload)?;
        let time_ms = self
            .reviews
            .last()
            .map_or(received_ms, |previous| previous.time_ms.max(received_ms));
        self.reviews.push(HistoryEzberReview {
            review_id: entry.event_id.clone(),
            place: entry.place,
            time_ms,
            response,
            guessed: entry.payload.guessed == Some(true),
        });
        Ok(())
    }

    /// Adds a correction of one of this card's reviews. Returns why it is left out, if it is.
    pub(crate) fn correction_add(
        &mut self,
        place: i64,
        review_event_id: &str,
        grade: Option<u8>,
        guessed: Option<bool>,
    ) -> Result<(), String> {
        if grade.is_none() && guessed.is_none() {
            return Err("it changes neither the grade nor the guess mark".to_string());
        }
        let grade = grade
            .map(|grade| {
                Grade::from_rating(i64::from(grade))
                    .ok_or_else(|| format!("its grade {grade} is not 1 to 4"))
            })
            .transpose()?;
        if self
            .reviews
            .iter()
            .all(|review| review.review_id != review_event_id)
        {
            return Err(format!(
                "review {review_event_id} is not used, so neither is its correction"
            ));
        }
        self.corrections.push(HistoryCorrection {
            review_id: review_event_id.to_string(),
            place,
            grade,
            guessed,
        });
        Ok(())
    }

    pub(crate) fn abandoned_add(&mut self, entry: &LedgerEntry<EventReviewAbandoned>) {
        let Some(shown_ms) = entry.payload.shown_received_ms else {
            return;
        };
        self.shown_at(shown_ms);
        self.showings.push(CardStudy {
            place: entry.place,
            end_ms: entry.payload.abandoned_received_ms,
            active_ms: StudyShowing::of_abandoned(entry).map(|showing| showing.active_ms),
        });
    }
}

/// A card put in front of the user: every review, and every abandonment of a card reported shown. A lapse returns after enough showings of other cards (`scheduler::SCHEDULER_LAPSE_RETURN_SHOWINGS`), counted by place in the fold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardShowing {
    pub place: i64,
    /// The Anki card shown; None for a card id that is not an Anki card's (from another writer), still a showing of some other card.
    pub card_id: Option<i64>,
}

impl CardShowing {
    pub fn of_review(entry: &LedgerEntry<EventReview>) -> CardShowing {
        CardShowing {
            place: entry.place,
            card_id: card_id_anki_parse(&entry.payload.card_id).ok(),
        }
    }

    /// None for a card taken down before it was reported shown.
    pub fn of_abandoned(entry: &LedgerEntry<EventReviewAbandoned>) -> Option<CardShowing> {
        entry.payload.shown_received_ms.map(|_| CardShowing {
            place: entry.place,
            card_id: card_id_anki_parse(&entry.payload.card_id).ok(),
        })
    }
}

/// Every showing in the log, in fold order.
pub fn card_showings(ledger: &EventLedger) -> Vec<CardShowing> {
    let mut showings: Vec<CardShowing> = ledger
        .reviews
        .iter()
        .map(CardShowing::of_review)
        .chain(
            ledger
                .abandoned
                .iter()
                .filter_map(CardShowing::of_abandoned),
        )
        .collect();
    showings.sort_by_key(|showing| showing.place);
    showings
}

/// The card of every review event whose card id is an Anki card's, by review event id.
pub fn reviews_card(ledger: &EventLedger) -> HashMap<String, i64> {
    ledger
        .reviews
        .iter()
        .filter_map(|entry| {
            card_id_anki_parse(&entry.payload.card_id)
                .ok()
                .map(|card_id| (entry.event_id.clone(), card_id))
        })
        .collect()
}

/// Every card's inputs: each card with a current revlog row or an Ezber event, whether or not it is still in the collection. Never fails; what it cannot use is in `notices`.
pub fn cards_inputs(
    revlog_current: &[AnkiRevlog],
    conflicts: &[Conflict],
    ledger: &EventLedger,
) -> CardsInputs {
    let dropped: HashSet<i64> = conflicts
        .iter()
        .filter(|conflict| conflict.kind == ConflictKind::Dropped)
        .map(|conflict| conflict.row.id)
        .collect();
    let mut inputs = CardsInputs::default();
    for row in revlog_current {
        if dropped.contains(&row.id) {
            continue;
        }
        let card = inputs.cards.entry(row.cid).or_default();
        card.anki_taken_ms.insert(row.id, row.time);
        card.anki_rows.push(HistoryAnkiRow {
            time_ms: row.id,
            kind: row.kind,
            ease: row.ease,
            factor: row.factor,
            ivl: row.ivl,
        });
    }
    let review_cards = reviews_card(ledger);
    // Reviews and abandonments merged in fold order, then corrections in fold order: a correction refers to its review by id and applies to it wherever each sorts (another device's clock may put a correction before its review).
    enum Step<'a> {
        Review(&'a LedgerEntry<EventReview>),
        Correction(&'a LedgerEntry<crate::event::EventReviewCorrection>),
        Abandoned(&'a LedgerEntry<EventReviewAbandoned>),
    }
    let mut shown: Vec<(i64, Step)> = Vec::new();
    shown.extend(
        ledger
            .reviews
            .iter()
            .map(|entry| (entry.place, Step::Review(entry))),
    );
    shown.extend(
        ledger
            .abandoned
            .iter()
            .map(|entry| (entry.place, Step::Abandoned(entry))),
    );
    shown.sort_by_key(|(place, _)| *place);
    let corrections = ledger
        .corrections
        .iter()
        .map(|entry| (entry.place, Step::Correction(entry)));
    let mut notices: Vec<(i64, CardNotice)> = Vec::new();
    for (place, step) in shown.into_iter().chain(corrections) {
        let (card_id, event_id, outcome) = match step {
            Step::Review(entry) => match card_id_anki_parse(&entry.payload.card_id) {
                Ok(card_id) => (
                    Some(card_id),
                    &entry.event_id,
                    inputs.cards.entry(card_id).or_default().review_add(entry),
                ),
                Err(reason) => (None, &entry.event_id, Err(reason)),
            },
            Step::Correction(entry) => {
                let review_id = &entry.payload.review_event_id;
                match review_cards.get(review_id) {
                    Some(&card_id) => (
                        Some(card_id),
                        &entry.event_id,
                        inputs.cards.entry(card_id).or_default().correction_add(
                            entry.place,
                            review_id,
                            entry.payload.grade,
                            entry.payload.guessed,
                        ),
                    ),
                    None => (
                        None,
                        &entry.event_id,
                        Err(format!(
                            "it corrects {review_id}, which is no review of an Anki card"
                        )),
                    ),
                }
            }
            Step::Abandoned(entry) => match card_id_anki_parse(&entry.payload.card_id) {
                Ok(card_id) => {
                    inputs
                        .cards
                        .entry(card_id)
                        .or_default()
                        .abandoned_add(entry);
                    (Some(card_id), &entry.event_id, Ok(()))
                }
                Err(reason) => (None, &entry.event_id, Err(reason)),
            },
        };
        if let Err(reason) = outcome {
            notices.push((
                place,
                CardNotice {
                    card_id,
                    event_id: event_id.clone(),
                    reason,
                },
            ));
        }
    }
    notices.sort_by_key(|(place, _)| *place);
    inputs.notices = notices.into_iter().map(|(_, notice)| notice).collect();
    // A guess mark on a stuck press no correction has graded, from the review or a correction: not one our writer makes, and meaningless, so reported.
    for (card_id, card) in &inputs.cards {
        let Ok(in_force) = ezber_in_force(&card.reviews, &card.corrections) else {
            // A card whose reviews cannot be put together is reported as a whole when its history is built.
            continue;
        };
        for (review, in_force) in card.reviews.iter().zip(in_force) {
            if in_force.grade.is_none() && in_force.guessed {
                inputs.notices.push(CardNotice {
                    card_id: Some(*card_id),
                    event_id: review.review_id.clone(),
                    reason: "it is a stuck press marked as a guess; a stuck press is not recalled, marked or not, so the mark is ignored".to_string(),
                });
            }
        }
    }
    inputs
}

/// Every learning run of every card whose history can be used, ordered by numeric Anki card id and then by time: the order the research package numbers instances in, which the fit's batches depend on (see `model::ModelItems::from_instances`). Cards whose history cannot be used are left out and returned.
pub fn fit_instances(
    inputs: &BTreeMap<i64, CardInputs>,
) -> (Vec<(i64, HistoryInstance)>, Vec<CardProblem>) {
    let mut instances = Vec::new();
    let mut problems = Vec::new();
    for (card_id, card) in inputs {
        match card.history(*card_id) {
            Ok(history) => {
                for instance in history.instances() {
                    instances.push((*card_id, instance.clone()));
                }
            }
            Err(problem) => problems.push(problem),
        }
    }
    (instances, problems)
}

/// The latest import and the log, read into what histories, scheduling and reports are built from.
#[derive(Clone, Debug)]
pub struct CollectionInputs {
    pub ledger: Arc<EventLedger>,
    /// Cards of the latest import, by id.
    pub cards: Vec<AnkiCard>,
    pub seen: HashMap<(i64, i64), DeckSeen>,
    pub conflicts: Vec<Conflict>,
    pub inputs: CardsInputs,
    /// The latest import's revlog (`AnkiIndex::revlog_current`), every row, the dropped conflicts included.
    pub revlog: Vec<AnkiRevlog>,
}

pub fn collection_inputs(store: &mut Store) -> Result<CollectionInputs, Error> {
    let ledger = store.ledger()?;
    let index = store.index()?;
    let revlog = index.revlog_current()?;
    let cards = index.cards()?;
    let seen = deck_seen_read(index, &ledger)?;
    let conflicts = conflicts_find(&revlog, &cards, &ledger, &seen);
    let inputs = cards_inputs(&revlog, &conflicts, &ledger);
    Ok(CollectionInputs {
        ledger,
        cards,
        seen,
        conflicts,
        inputs,
        revlog,
    })
}
