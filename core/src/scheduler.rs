//! Choosing the next card. Pure: the moment, the cards and the recall curve are all passed in.

use std::collections::BTreeSet;

use crate::model::{MODEL_DAY_MS, Model, ModelCrossing, ModelState};

/// The longest re-show gap `SchedulerThreshold` accepts: a year.
pub const SCHEDULER_RESHOW_GAP_MAX_MS: i64 = 365 * MODEL_DAY_MS;

/// The recall curve a scheduler reads; `Model` in the program, a fake in tests.
pub trait SchedulerRecall {
    type State;

    /// Predicted recall `elapsed_ms` after the last review; non-increasing in `elapsed_ms`.
    fn recall(&self, state: &Self::State, elapsed_ms: u64) -> f32;

    /// When recall after the last review falls below `threshold`. It depends only on the state and the threshold, never on the moment of scheduling, so a caller may answer it from a cache.
    fn crossing(&self, state: &Self::State, threshold: f32) -> ModelCrossing {
        ModelCrossing::find(|elapsed_ms| self.recall(state, elapsed_ms), threshold)
    }
}

impl SchedulerRecall for Model {
    type State = ModelState;

    fn recall(&self, state: &ModelState, elapsed_ms: u64) -> f32 {
        Model::recall(self, state, elapsed_ms)
    }

    fn crossing(&self, state: &ModelState, threshold: f32) -> ModelCrossing {
        self.crossing_time(state, threshold)
    }
}

/// What the model knows about a card that has been reviewed.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerMemory<S> {
    pub state: S,
    pub last_review_ms: i64,
}

/// A card the scheduler may choose. The caller passes only eligible cards (handed over, renderable, not suspended).
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerCard<S> {
    pub card_id: String,
    /// None for a card with no model history: a new card.
    pub memory: Option<SchedulerMemory<S>>,
    /// When the card was last put in front of the user in Ezber, answered or not; None if never. A review (in Ezber or Anki) counts as a showing too, so the scheduler uses the later of this and the last review.
    pub last_shown_ms: Option<i64>,
    /// New cards are offered lowest key first.
    pub new_order: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerCandidate {
    pub card_id: String,
    pub predicted_recall: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerPickKind {
    /// `rank` is the card's 0-based position in the candidate list.
    Review {
        predicted_recall: f32,
        rank: usize,
    },
    New,
}

/// A chosen card with the full ranked candidate list it was chosen from (empty when there were none).
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerPick {
    pub card_id: String,
    pub kind: SchedulerPickKind,
    pub candidates: Vec<SchedulerCandidate>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerChoice {
    Card(SchedulerPick),
    /// Nothing to show now. `next_at_ms` is the earliest moment there will be something to show (a card becoming a candidate, or a new card's re-show gap ending); None if never.
    Nothing {
        next_at_ms: Option<i64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchedulerAnomalyKind {
    /// The card's last review is after the moment being scheduled for: a device with a wrong clock, or the clock stepping back. The card is treated as just reviewed.
    ReviewAfterNow,
    /// The card was last shown after the moment being scheduled for. Its re-show gap runs from that time.
    ShownAfterNow,
}

/// A card time after the moment being scheduled for. Scheduling carries on; the caller decides how to report it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SchedulerAnomaly {
    pub card_id: String,
    pub kind: SchedulerAnomalyKind,
    pub time_ms: i64,
    pub now_ms: i64,
}

/// What a scheduler decided, with what the caller needs beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerDecision {
    pub choice: SchedulerChoice,
    /// The earliest moment a card with history is a candidate, whatever was chosen: at or before now when one is a candidate now; None if none ever will be.
    pub next_review_at_ms: Option<i64>,
    /// Ordered by card id, then kind.
    pub anomalies: Vec<SchedulerAnomaly>,
}

pub trait Scheduler<S> {
    fn choose(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
    ) -> Result<SchedulerDecision, SchedulerError>;

    /// A new card on the user's request, whatever the candidates (which the pick lists). `Nothing` when no new card can be shown now, with when one can.
    fn choose_new(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
    ) -> Result<SchedulerDecision, SchedulerError>;
}

/// `SchedulerThreshold`'s name in the review log.
pub const SCHEDULER_THRESHOLD_NAME: &str = "threshold";

/// Show the card whose predicted recall has fallen below a threshold, highest recall first; new cards only when no card is below it. No card is shown again until the re-show gap has passed since it was last shown or reviewed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchedulerThreshold {
    recall_threshold: f32,
    reshow_gap_ms: i64,
}

impl SchedulerThreshold {
    pub fn new(
        recall_threshold: f32,
        reshow_gap_ms: i64,
    ) -> Result<SchedulerThreshold, SchedulerError> {
        if !(recall_threshold > 0.0 && recall_threshold < 1.0) {
            return Err(SchedulerError::ThresholdInvalid {
                value: recall_threshold,
            });
        }
        if !(0..=SCHEDULER_RESHOW_GAP_MAX_MS).contains(&reshow_gap_ms) {
            return Err(SchedulerError::ReshowGapInvalid {
                value: reshow_gap_ms,
            });
        }
        Ok(SchedulerThreshold {
            recall_threshold,
            reshow_gap_ms,
        })
    }

    pub fn recall_threshold(&self) -> f32 {
        self.recall_threshold
    }

    pub fn reshow_gap_ms(&self) -> i64 {
        self.reshow_gap_ms
    }

    /// The moment a card with history becomes a candidate: the later of its threshold crossing and the end of its re-show gap. None for a new card or one that never crosses.
    pub fn candidate_at_ms<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        card: &SchedulerCard<S>,
    ) -> Option<i64> {
        let memory = card.memory.as_ref()?;
        let crossing_ms = match recall.crossing(&memory.state, self.recall_threshold) {
            ModelCrossing::AlreadyBelow => memory.last_review_ms,
            ModelCrossing::At { elapsed_ms } => {
                memory.last_review_ms.saturating_add_unsigned(elapsed_ms)
            }
            ModelCrossing::NotWithin { .. } => return None,
        };
        Some(
            self.reshow_at(card)
                .map_or(crossing_ms, |reshow_ms| crossing_ms.max(reshow_ms)),
        )
    }

    /// The moment the card may be shown again: the re-show gap after the later of its last showing and its last review. None if it has never been either.
    fn reshow_at<S>(&self, card: &SchedulerCard<S>) -> Option<i64> {
        let reviewed_ms = card.memory.as_ref().map(|memory| memory.last_review_ms);
        let seen_ms = card.last_shown_ms.max(reviewed_ms)?;
        Some(seen_ms.saturating_add(self.reshow_gap_ms))
    }

    fn reshow_free<S>(&self, card: &SchedulerCard<S>, now_ms: i64) -> bool {
        self.reshow_at(card)
            .is_none_or(|reshow_ms| reshow_ms <= now_ms)
    }

    /// Cards with history whose predicted recall is below the threshold now and whose re-show gap has passed, highest recall first, ties by card id. A card reviewed after `now` has elapsed time 0, though its re-show gap keeps it out anyway.
    fn candidates<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
    ) -> Vec<SchedulerCandidate> {
        let mut candidates: Vec<SchedulerCandidate> = cards
            .iter()
            .filter(|card| self.reshow_free(card, now_ms))
            .filter_map(|card| {
                let memory = card.memory.as_ref()?;
                let elapsed_ms = if memory.last_review_ms > now_ms {
                    0
                } else {
                    now_ms.abs_diff(memory.last_review_ms)
                };
                let predicted_recall = recall.recall(&memory.state, elapsed_ms);
                (predicted_recall < self.recall_threshold).then(|| SchedulerCandidate {
                    card_id: card.card_id.clone(),
                    predicted_recall,
                })
            })
            .collect();
        candidates.sort_by(|a, b| {
            b.predicted_recall
                .total_cmp(&a.predicted_recall)
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        candidates
    }

    /// The new cards that can be shown now (out of their re-show gap), in the order they are offered: lowest order key first, ties by card id.
    pub fn new_queue<'a, S>(
        &self,
        now_ms: i64,
        cards: &'a [SchedulerCard<S>],
    ) -> Vec<&'a SchedulerCard<S>> {
        let mut queue: Vec<&SchedulerCard<S>> = cards
            .iter()
            .filter(|card| card.memory.is_none() && self.reshow_free(card, now_ms))
            .collect();
        queue.sort_by(|a, b| {
            a.new_order
                .cmp(&b.new_order)
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        queue
    }

    /// The new card offered first.
    fn new_first<'a, S>(
        &self,
        now_ms: i64,
        cards: &'a [SchedulerCard<S>],
    ) -> Option<&'a SchedulerCard<S>> {
        self.new_queue(now_ms, cards).into_iter().next()
    }

    /// The earliest moment a new card can be shown; None if there is no new card.
    fn new_next_at<S>(&self, cards: &[SchedulerCard<S>]) -> Option<i64> {
        cards
            .iter()
            .filter(|card| card.memory.is_none())
            .map(|card| self.reshow_at(card).unwrap_or(i64::MIN))
            .min()
    }

    /// The parts of a decision that do not depend on whether a new card was asked for.
    fn survey<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
    ) -> Result<Survey, SchedulerError> {
        let mut seen = BTreeSet::new();
        let mut anomalies = Vec::new();
        for card in cards {
            if !seen.insert(card.card_id.as_str()) {
                return Err(SchedulerError::CardDuplicate {
                    card_id: card.card_id.clone(),
                });
            }
            let late = [
                (
                    SchedulerAnomalyKind::ReviewAfterNow,
                    card.memory.as_ref().map(|memory| memory.last_review_ms),
                ),
                (SchedulerAnomalyKind::ShownAfterNow, card.last_shown_ms),
            ];
            for (kind, time_ms) in late {
                if let Some(time_ms) = time_ms
                    && time_ms > now_ms
                {
                    anomalies.push(SchedulerAnomaly {
                        card_id: card.card_id.clone(),
                        kind,
                        time_ms,
                        now_ms,
                    });
                }
            }
        }
        anomalies.sort();
        Ok(Survey {
            candidates: self.candidates(recall, now_ms, cards),
            next_review_at_ms: cards
                .iter()
                .filter_map(|card| self.candidate_at_ms(recall, card))
                .min(),
            anomalies,
        })
    }
}

struct Survey {
    candidates: Vec<SchedulerCandidate>,
    next_review_at_ms: Option<i64>,
    anomalies: Vec<SchedulerAnomaly>,
}

impl<S> Scheduler<S> for SchedulerThreshold {
    fn choose(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
    ) -> Result<SchedulerDecision, SchedulerError> {
        let Survey {
            candidates,
            next_review_at_ms,
            anomalies,
        } = self.survey(recall, now_ms, cards)?;
        let choice = if let Some(first) = candidates.first() {
            SchedulerChoice::Card(SchedulerPick {
                card_id: first.card_id.clone(),
                kind: SchedulerPickKind::Review {
                    predicted_recall: first.predicted_recall,
                    rank: 0,
                },
                candidates,
            })
        } else if let Some(card) = self.new_first(now_ms, cards) {
            SchedulerChoice::Card(SchedulerPick {
                card_id: card.card_id.clone(),
                kind: SchedulerPickKind::New,
                candidates,
            })
        } else {
            let next_at_ms = [next_review_at_ms, self.new_next_at(cards)]
                .into_iter()
                .flatten()
                .min();
            SchedulerChoice::Nothing { next_at_ms }
        };
        Ok(SchedulerDecision {
            choice,
            next_review_at_ms,
            anomalies,
        })
    }

    fn choose_new(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
    ) -> Result<SchedulerDecision, SchedulerError> {
        let Survey {
            candidates,
            next_review_at_ms,
            anomalies,
        } = self.survey(recall, now_ms, cards)?;
        let choice = match self.new_first(now_ms, cards) {
            Some(card) => SchedulerChoice::Card(SchedulerPick {
                card_id: card.card_id.clone(),
                kind: SchedulerPickKind::New,
                candidates,
            }),
            None => SchedulerChoice::Nothing {
                next_at_ms: self.new_next_at(cards),
            },
        };
        Ok(SchedulerDecision {
            choice,
            next_review_at_ms,
            anomalies,
        })
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SchedulerError {
    #[error("the recall threshold must be strictly between 0 and 1, got {value}")]
    ThresholdInvalid { value: f32 },
    #[error("the re-show gap must be from 0 to {SCHEDULER_RESHOW_GAP_MAX_MS} ms, got {value} ms")]
    ReshowGapInvalid { value: i64 },
    #[error("card {card_id:?} is listed twice")]
    CardDuplicate { card_id: String },
}
