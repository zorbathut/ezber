//! How long the owner takes to answer a card, by outcome, from his own log: the expected minutes of a review that the usefulness indicator counts work in (`indicator`).
//!
//! **Observations.** Answers in the review phase only, as the indicator counts the minutes of due cards: a first showing and a first day's steps take a different time. Every graded row of Anki's current revlog of kind Review (`history::ANKI_KIND_REVIEW`; Learning, Relearning, Filtered (cram) and Manual rows are left out), rows of cards no longer in the collection included, its `time` column capped at `ANSWER_TIME_CAP_MS` (Anki caps it there by default, and Ezber's own study time is capped there too); a row with a negative time is left out and counted. And every Ezber review a person made (not `scripted`) of a card past its first day (`history::HistoryCard::ezber_past_first_day`, so a card whose history cannot be built contributes none), timed as study time times it (`study::StudyShowing::of_review`: from the question shown to the answer, by the core's receipt times, less the time the window was unfocused, capped likewise). A review the history leaves out for an unusable grade is left out here too.
//!
//! **Outcome.** Anki's Again is not recalled, its other grades recalled. An Ezber review is not recalled when the model counts it so (`history::HistoryInForce::model_grade`: Again, a stuck press or a guess), after its corrections, the latest in the log winning for each of the grade and the mark; a correction with an unusable grade is left out, as the history leaves it out.
//!
//! **Medians.** Of each outcome, the median in whole milliseconds (an even count takes the mean of the middle two), floored at `ANSWER_TIME_FLOOR_SECONDS`. With fewer than `ANSWER_TIME_OBSERVATIONS_MIN` observations in all, or none of one outcome, `ANSWER_TIME_DEFAULT_SECONDS` stands for both, and the result says so.

use std::collections::{BTreeMap, BTreeSet};

use crate::anki_read::AnkiRevlog;
use crate::card_history::CardInputs;
use crate::event::{EventReview, EventReviewCorrection};
use crate::event_ledger::{EventLedger, LedgerEntry};
use crate::history::{ANKI_KIND_REVIEW, Grade, HistoryInForce};
use crate::study::{STUDY_SHOWING_MAX_MS, StudyShowing};

/// Fewer observations than this, in all, and the medians are not trusted.
pub const ANSWER_TIME_OBSERVATIONS_MIN: usize = 200;

/// **[guess]** The answer seconds used for either outcome until the log holds enough of the owner's own.
pub const ANSWER_TIME_DEFAULT_SECONDS: f64 = 6.0;

/// The least either median is taken as, so that a review never takes no time.
pub const ANSWER_TIME_FLOOR_SECONDS: f64 = 0.5;

/// The longest an observation counts, as Anki and Ezber's study time cap it.
pub const ANSWER_TIME_CAP_MS: i64 = STUDY_SHOWING_MAX_MS;

/// Where the answer seconds come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerSecondsSource {
    /// The medians of the owner's observations.
    Measured,
    /// `ANSWER_TIME_DEFAULT_SECONDS`: too few observations.
    Default,
}

/// Expected answer seconds by outcome, and what they rest on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnswerSeconds {
    pub recalled: f64,
    pub not_recalled: f64,
    pub source: AnswerSecondsSource,
    /// The observations of each outcome, whichever the source.
    pub observations_recalled: usize,
    pub observations_not_recalled: usize,
}

impl AnswerSeconds {
    /// The expected minutes of a review of a card recalled with probability `recall`: each outcome's seconds weighted by its probability.
    pub fn expected_minutes(&self, recall: f64) -> f64 {
        (recall * self.recalled + (1.0 - recall) * self.not_recalled) / 60.0
    }
}

/// One Ezber review as an observation.
#[derive(Clone, Debug, PartialEq)]
struct AnswerEzber {
    active_ms: i64,
    in_force: HistoryInForce,
}

/// Every observation, kept so that the live state can add to them and equal a rebuild.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnswerTimes {
    /// Anki's observations, each sorted.
    anki_recalled: Vec<i64>,
    anki_not_recalled: Vec<i64>,
    /// Anki's graded rows with a negative time, left out.
    pub anki_excluded: usize,
    /// Ezber's, by review event id, whatever the card's phase.
    ezber: BTreeMap<String, AnswerEzber>,
    /// Of each card with Ezber reviews, the review event ids of those made past its first day: only these of `ezber` count.
    ezber_past_first_day: BTreeMap<i64, BTreeSet<String>>,
}

impl AnswerTimes {
    /// The observations of the current revlog and the log.
    pub fn from_log(
        revlog: &[AnkiRevlog],
        ledger: &EventLedger,
        cards: &BTreeMap<i64, CardInputs>,
    ) -> AnswerTimes {
        let mut times = AnswerTimes::default();
        for row in revlog {
            if row.kind != ANKI_KIND_REVIEW {
                continue;
            }
            let Some(grade) = Grade::from_rating(row.ease) else {
                continue;
            };
            if row.time < 0 {
                times.anki_excluded += 1;
                continue;
            }
            let time_ms = row.time.min(ANSWER_TIME_CAP_MS);
            if grade == Grade::Again {
                times.anki_not_recalled.push(time_ms);
            } else {
                times.anki_recalled.push(time_ms);
            }
        }
        times.anki_recalled.sort_unstable();
        times.anki_not_recalled.sort_unstable();
        // Reviews and corrections in fold order, so that the latest correction wins.
        enum Step<'a> {
            Review(&'a LedgerEntry<EventReview>),
            Correction(&'a LedgerEntry<EventReviewCorrection>),
        }
        let mut steps: Vec<(i64, Step)> = ledger
            .reviews
            .iter()
            .map(|entry| (entry.place, Step::Review(entry)))
            .chain(
                ledger
                    .corrections
                    .iter()
                    .map(|entry| (entry.place, Step::Correction(entry))),
            )
            .collect();
        steps.sort_by_key(|(place, _)| *place);
        for (_, step) in steps {
            match step {
                Step::Review(entry) => times.review_add(entry),
                Step::Correction(entry) => times.correction_add(&entry.payload),
            }
        }
        for (card_id, inputs) in cards {
            times.card_update(*card_id, inputs);
        }
        times
    }

    /// Takes which of a card's Ezber reviews were made past its first day from its inputs as they now stand; after each review or correction of the card, as either can move its later reviews into or out of its first day.
    pub fn card_update(&mut self, card_id: i64, inputs: &CardInputs) {
        // A history that cannot be built leaves its reviews' phases unknown, so none counts; an eligible card's is reported among the excluded cards.
        let past: BTreeSet<String> = match inputs.history(card_id) {
            Ok(history) => {
                let places: BTreeSet<i64> =
                    history.ezber_past_first_day().iter().copied().collect();
                inputs
                    .reviews
                    .iter()
                    .filter(|review| places.contains(&review.place))
                    .map(|review| review.review_id.clone())
                    .collect()
            }
            Err(_) => BTreeSet::new(),
        };
        if past.is_empty() {
            self.ezber_past_first_day.remove(&card_id);
        } else {
            self.ezber_past_first_day.insert(card_id, past);
        }
    }

    /// Adds a review, which comes after every event already added in the log.
    pub fn review_add(&mut self, entry: &LedgerEntry<EventReview>) {
        let Some(showing) = StudyShowing::of_review(entry) else {
            return;
        };
        let grade = match entry.payload.grade {
            None => None,
            Some(rating) => match Grade::from_rating(i64::from(rating)) {
                Some(grade) => Some(grade),
                // Left out of the history too, and reported there.
                None => return,
            },
        };
        self.ezber.insert(
            entry.event_id.clone(),
            AnswerEzber {
                active_ms: showing.active_ms,
                in_force: HistoryInForce {
                    grade,
                    guessed: entry.payload.guessed == Some(true),
                },
            },
        );
    }

    /// Adds a correction, which comes after every event already added in the log. One of a review that is no observation (a script's) changes nothing.
    pub fn correction_add(&mut self, correction: &EventReviewCorrection) {
        let grade = match correction.grade {
            None => None,
            Some(rating) => match Grade::from_rating(i64::from(rating)) {
                Some(grade) => Some(grade),
                // Left out of the history too, and reported there.
                None => return,
            },
        };
        let Some(observation) = self.ezber.get_mut(&correction.review_event_id) else {
            return;
        };
        if let Some(grade) = grade {
            observation.in_force.grade = Some(grade);
        }
        if let Some(guessed) = correction.guessed {
            observation.in_force.guessed = guessed;
        }
    }

    /// The medians, or the default when there are too few observations.
    pub fn seconds(&self) -> AnswerSeconds {
        let mut ezber_recalled = Vec::new();
        let mut ezber_not_recalled = Vec::new();
        let past: BTreeSet<&str> = self
            .ezber_past_first_day
            .values()
            .flatten()
            .map(String::as_str)
            .collect();
        for (event_id, observation) in &self.ezber {
            if !past.contains(event_id.as_str()) {
                continue;
            }
            if observation.in_force.model_grade() == Grade::Again {
                ezber_not_recalled.push(observation.active_ms);
            } else {
                ezber_recalled.push(observation.active_ms);
            }
        }
        ezber_recalled.sort_unstable();
        ezber_not_recalled.sort_unstable();
        let recalled = [self.anki_recalled.as_slice(), &ezber_recalled];
        let not_recalled = [self.anki_not_recalled.as_slice(), &ezber_not_recalled];
        let observations_recalled = self.anki_recalled.len() + ezber_recalled.len();
        let observations_not_recalled = self.anki_not_recalled.len() + ezber_not_recalled.len();
        let measured = observations_recalled + observations_not_recalled
            >= ANSWER_TIME_OBSERVATIONS_MIN
            && observations_recalled > 0
            && observations_not_recalled > 0;
        if !measured {
            return AnswerSeconds {
                recalled: ANSWER_TIME_DEFAULT_SECONDS,
                not_recalled: ANSWER_TIME_DEFAULT_SECONDS,
                source: AnswerSecondsSource::Default,
                observations_recalled,
                observations_not_recalled,
            };
        }
        AnswerSeconds {
            recalled: (median_ms(recalled) / 1_000.0).max(ANSWER_TIME_FLOOR_SECONDS),
            not_recalled: (median_ms(not_recalled) / 1_000.0).max(ANSWER_TIME_FLOOR_SECONDS),
            source: AnswerSecondsSource::Measured,
            observations_recalled,
            observations_not_recalled,
        }
    }
}

/// The median of the union of two sorted lists, not both empty: the middle value, or the mean of the middle two.
fn median_ms(lists: [&[i64]; 2]) -> f64 {
    let count = lists[0].len() + lists[1].len();
    let upper = kth(lists, count / 2);
    if count % 2 == 1 {
        upper as f64
    } else {
        (kth(lists, count / 2 - 1) as f64 + upper as f64) / 2.0
    }
}

/// The `k`th (from 0) smallest of the union of two sorted lists, by walking both.
fn kth([a, b]: [&[i64]; 2], k: usize) -> i64 {
    let (mut i, mut j) = (0, 0);
    loop {
        let take_a = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) => x <= y,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => unreachable!("k is below the lists' total length"),
        };
        let value = if take_a { a[i] } else { b[j] };
        if i + j == k {
            return value;
        }
        if take_a {
            i += 1;
        } else {
            j += 1;
        }
    }
}
