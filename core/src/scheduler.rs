//! Choosing the next card. Pure: the moment, the cards and the recall curve are all passed in.
//!
//! **One answer.** `SchedulerPaced::decide` first works out where every eligible card stands now (`SchedulerSurvey`): on offer, with why and what it is ranked by, or not on offer, with why not and when it will be, if that is known. The pick, the candidate list the log records, the "nothing now, next at" answer and every count shown beside them are read off that one answer, so they agree by construction.
//!
//! **Priority.** Lapse returns whose time has come, then due cards, then new cards, then, only when the user asks to work ahead, cards not yet due. Within each: lapse returns oldest failure first, due cards lowest predicted recall first, new cards in their order, cards ahead soonest to come due first; ties by card id. A card is never on offer inside the re-show gap of its last showing.
//!
//! **Lapse returns.** A card that lapsed in Ezber, and has not been recalled since, waits for its return whatever the model predicts, and is on offer again `SCHEDULER_LAPSE_RETURN_MS` after its latest failure or once `SCHEDULER_LAPSE_RETURN_SHOWINGS` other cards have been shown since it, whichever comes first (and its re-show gap has passed). A failed return is a failure since the lapse, so it waits again, timed from that failure; the first successful recall ends it, and the threshold rule takes over. The time runs from the failure as the history times it (the running maximum of the core clock over the card's reviews), so if the clock steps back after the failure the return by time is delayed by the step, unless the showings come first: a step back never holds it forever, nor brings it at once.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::model::{MODEL_DAY_MS, Model, ModelCrossing, ModelState};

/// The longest re-show gap `SchedulerPaced` accepts: a year.
pub const SCHEDULER_RESHOW_GAP_MAX_MS: i64 = 365 * MODEL_DAY_MS;

/// `SchedulerPaced`'s name in the review log.
pub const SCHEDULER_PACED_NAME: &str = "paced";

/// **[guess]** for the spacing: how long after a lapse in Ezber the card is on offer again, whatever its predicted recall. Ten minutes after a lapse the owner passed 57% where the model predicted 65 to 71%, and the cards the model would have held back were recalled 81% of the time (design section 15, "Scheduling changes the measurements point to"); no benefit to later recall was detectable, so this rests on the threshold rule, not on proven gain.
pub const SCHEDULER_LAPSE_RETURN_MS: i64 = 10 * 60_000;

/// **[guess]** ...or after this many showings of other cards since the lapse, whichever comes first, so that a quick sitting does not end before the card returns. Same evidence as `SCHEDULER_LAPSE_RETURN_MS`.
pub const SCHEDULER_LAPSE_RETURN_SHOWINGS: u64 = 30;

/// **[guess]** No card whose predicted recall is above this is offered ahead of time: a review then teaches almost nothing.
pub const SCHEDULER_AHEAD_RECALL_MAX: f32 = 0.97;

/// The recall curve a scheduler reads; `Model` in the program, a fake in tests.
pub trait SchedulerRecall {
    type State;

    /// Predicted recall `elapsed_ms` after the last review; non-increasing in `elapsed_ms`.
    fn recall(&self, state: &Self::State, elapsed_ms: u64) -> f32;

    /// When recall after the last review falls below `threshold`. It depends only on the state and the threshold, never on the moment of scheduling, so a caller may answer it from a cache keyed by both.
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

/// Which rules decide when a reviewed card is on offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerPhase {
    /// The threshold rule.
    Review,
    /// It lapsed in Ezber and has not been recalled since (`history::HistoryCard::failure_since_lapse`): its return is pending, timed from its last review, the latest failure (see the module documentation).
    LapseReturn {
        /// Showings of other cards (reviews, and cards shown and abandoned) since the latest failure, by place in the log; counted up to `SCHEDULER_LAPSE_RETURN_SHOWINGS`, beyond which more make no difference.
        showings_since: u64,
    },
}

/// What the model knows about a card that has been reviewed.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerMemory<S> {
    pub state: S,
    pub last_review_ms: i64,
    pub phase: SchedulerPhase,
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

/// What a decision is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerAsk {
    /// The scheduler's own choice.
    Next,
    /// The user asked to work ahead: cards not yet due are on offer too, after everything else.
    Ahead,
    /// The user asked for a new card, whatever else is on offer.
    New,
}

/// Why a card is on offer, in priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchedulerReason {
    LapseReturn,
    Due,
    New,
    Ahead,
}

/// A card on offer, with what it is ranked by.
#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerOffer {
    /// Its lapse return has come: `SCHEDULER_LAPSE_RETURN_MS` after its latest failure at `failed_ms`, or `SCHEDULER_LAPSE_RETURN_SHOWINGS` showings of other cards after it. Ranked oldest failure first.
    LapseReturn {
        predicted_recall: f32,
        failed_ms: i64,
    },
    /// Its predicted recall is below the threshold. Ranked lowest recall first.
    Due { predicted_recall: f32 },
    /// No model history. Ranked by its order key.
    New { order: i64 },
    /// Not yet due, on the user's request; `due_at_ms` is when it falls below the threshold, None if not within the horizon. Ranked soonest due first.
    Ahead {
        predicted_recall: f32,
        due_at_ms: Option<i64>,
    },
}

impl SchedulerOffer {
    pub fn reason(&self) -> SchedulerReason {
        match self {
            SchedulerOffer::LapseReturn { .. } => SchedulerReason::LapseReturn,
            SchedulerOffer::Due { .. } => SchedulerReason::Due,
            SchedulerOffer::New { .. } => SchedulerReason::New,
            SchedulerOffer::Ahead { .. } => SchedulerReason::Ahead,
        }
    }

    /// None for a new card, which has no history to predict from.
    pub fn predicted_recall(&self) -> Option<f32> {
        match *self {
            SchedulerOffer::LapseReturn {
                predicted_recall, ..
            }
            | SchedulerOffer::Due { predicted_recall }
            | SchedulerOffer::Ahead {
                predicted_recall, ..
            } => Some(predicted_recall),
            SchedulerOffer::New { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerOffered {
    pub card_id: String,
    pub offer: SchedulerOffer,
}

/// Why a card is not on offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerWait {
    /// Its lapse return is pending and has not come, or has come inside the re-show gap.
    LapseReturn { failed_ms: i64, showings_since: u64 },
    /// Inside the re-show gap of its last showing.
    ReshowGap,
    /// Its predicted recall is at or above the threshold.
    NotDue,
    /// Asked to work ahead: not due, and its predicted recall has not yet fallen below `SCHEDULER_AHEAD_RECALL_MAX`.
    AheadRecallHigh,
}

/// What kind of card a waiting card is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SchedulerKind {
    /// No model history.
    New,
    Reviewed {
        predicted_recall: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerWaiting {
    pub card_id: String,
    pub wait: SchedulerWait,
    /// The earliest moment it is on offer for the same ask if nothing else changes, always after now; None if never (it never falls below the threshold within the horizon). A lapse return that more showings would bring sooner says only its time here.
    pub until_ms: Option<i64>,
    pub kind: SchedulerKind,
}

/// Where every eligible card stands at one moment for one ask.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerSurvey {
    pub now_ms: i64,
    /// Every card on offer, in the order they are offered.
    pub offered: Vec<SchedulerOffered>,
    /// Every other card, by card id.
    pub waiting: Vec<SchedulerWaiting>,
    /// Ordered by card id, then kind.
    pub anomalies: Vec<SchedulerAnomaly>,
}

/// Lapse returns not yet reviewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerLapseReturns {
    /// On offer or waiting.
    pub pending: usize,
    /// The earliest moment one is on offer (at or before now when one is); None when none is pending.
    pub first_at_ms: Option<i64>,
}

impl SchedulerSurvey {
    /// Cards on offer for `reason`.
    pub fn offered_count(&self, reason: SchedulerReason) -> usize {
        self.offered
            .iter()
            .filter(|offered| offered.offer.reason() == reason)
            .count()
    }

    /// The cards ready for review: lapse returns and due cards on offer.
    pub fn ready_count(&self) -> usize {
        self.offered_count(SchedulerReason::LapseReturn) + self.offered_count(SchedulerReason::Due)
    }

    pub fn lapse_returns(&self) -> SchedulerLapseReturns {
        let offered = self
            .offered
            .iter()
            .filter(|offered| offered.offer.reason() == SchedulerReason::LapseReturn)
            .count();
        let waiting: Vec<&SchedulerWaiting> = self
            .waiting
            .iter()
            .filter(|waiting| matches!(waiting.wait, SchedulerWait::LapseReturn { .. }))
            .collect();
        SchedulerLapseReturns {
            pending: offered + waiting.len(),
            first_at_ms: if offered > 0 {
                Some(self.now_ms)
            } else {
                waiting.iter().filter_map(|waiting| waiting.until_ms).min()
            },
        }
    }

    /// The earliest moment a card waiting for something other than its lapse return comes on offer; None if never.
    fn next_at_ms(&self, counts: impl Fn(&SchedulerWaiting) -> bool) -> Option<i64> {
        self.waiting
            .iter()
            .filter(|waiting| !matches!(waiting.wait, SchedulerWait::LapseReturn { .. }))
            .filter(|waiting| counts(waiting))
            .filter_map(|waiting| waiting.until_ms)
            .min()
    }
}

/// The card chosen, as it stood on offer.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerPick {
    pub card_id: String,
    pub offer: SchedulerOffer,
    /// Its 0-based place among the cards on offer.
    pub place: usize,
    /// Whether the user's request, not the scheduler, chose it: every pick asked for as a new card, and a card ahead of time.
    pub user_override: bool,
}

/// Nothing to show now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerNothing {
    /// The earliest moment a card comes on offer by the rules for the ask other than a lapse return (for a new card asked for, a new card); None if never.
    pub next_at_ms: Option<i64>,
    pub lapse_returns: SchedulerLapseReturns,
}

impl SchedulerNothing {
    /// The earliest moment anything comes on offer, a lapse return included.
    pub fn any_at_ms(&self) -> Option<i64> {
        [self.next_at_ms, self.lapse_returns.first_at_ms]
            .into_iter()
            .flatten()
            .min()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerChoice {
    Card(SchedulerPick),
    Nothing(SchedulerNothing),
}

/// What a scheduler decided, and the survey it decided from.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerDecision {
    pub survey: SchedulerSurvey,
    pub choice: SchedulerChoice,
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

/// The scheduler. A card is due when its predicted recall is below the threshold; no card is shown again until the re-show gap has passed since it was last shown or reviewed. See the module documentation for the order and the lapse returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchedulerPaced {
    recall_threshold: f32,
    reshow_gap_ms: i64,
}

impl SchedulerPaced {
    pub fn new(
        recall_threshold: f32,
        reshow_gap_ms: i64,
    ) -> Result<SchedulerPaced, SchedulerError> {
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
        Ok(SchedulerPaced {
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

    /// Where every card stands now for `ask`, and the card chosen from that, or when there will be one.
    pub fn decide<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
        ask: SchedulerAsk,
    ) -> Result<SchedulerDecision, SchedulerError> {
        let survey = self.survey(recall, now_ms, cards, ask)?;
        let place = match ask {
            SchedulerAsk::Next | SchedulerAsk::Ahead => (!survey.offered.is_empty()).then_some(0),
            SchedulerAsk::New => survey
                .offered
                .iter()
                .position(|offered| offered.offer.reason() == SchedulerReason::New),
        };
        let choice = match place {
            Some(place) => {
                let SchedulerOffered { card_id, offer } = survey.offered[place].clone();
                SchedulerChoice::Card(SchedulerPick {
                    user_override: ask == SchedulerAsk::New
                        || offer.reason() == SchedulerReason::Ahead,
                    card_id,
                    offer,
                    place,
                })
            }
            None => SchedulerChoice::Nothing(SchedulerNothing {
                next_at_ms: match ask {
                    SchedulerAsk::Next | SchedulerAsk::Ahead => survey.next_at_ms(|_| true),
                    SchedulerAsk::New => {
                        survey.next_at_ms(|waiting| waiting.kind == SchedulerKind::New)
                    }
                },
                lapse_returns: survey.lapse_returns(),
            }),
        };
        Ok(SchedulerDecision { survey, choice })
    }

    /// Where every card stands at `now_ms` for `ask`: asked to work ahead, cards not yet due are on offer too. What is on offer for a new card asked for may differ from the scheduler's own choice only in the new cards (it is the same in this version).
    fn survey<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
        ask: SchedulerAsk,
    ) -> Result<SchedulerSurvey, SchedulerError> {
        let ahead = ask == SchedulerAsk::Ahead;
        let mut seen = BTreeSet::new();
        let mut anomalies = Vec::new();
        let mut offered = Vec::new();
        let mut waiting = Vec::new();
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
            match self.standing(recall, now_ms, card, ahead) {
                Ok(offer) => offered.push(SchedulerOffered {
                    card_id: card.card_id.clone(),
                    offer,
                }),
                Err(wait) => waiting.push(wait),
            }
        }
        anomalies.sort();
        offered.sort_by(offer_order);
        waiting.sort_by(|a: &SchedulerWaiting, b| a.card_id.cmp(&b.card_id));
        Ok(SchedulerSurvey {
            now_ms,
            offered,
            waiting,
            anomalies,
        })
    }

    /// The moment the card may be shown again: the re-show gap after the later of its last showing and its last review. None if it has never been either.
    fn reshow_at<S>(&self, card: &SchedulerCard<S>) -> Option<i64> {
        let reviewed_ms = card.memory.as_ref().map(|memory| memory.last_review_ms);
        let seen_ms = card.last_shown_ms.max(reviewed_ms)?;
        Some(seen_ms.saturating_add(self.reshow_gap_ms))
    }

    /// One card's standing: on offer, or waiting.
    fn standing<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        card: &SchedulerCard<S>,
        ahead: bool,
    ) -> Result<SchedulerOffer, SchedulerWaiting> {
        let reshow_at_ms = self.reshow_at(card);
        let reshow_free = reshow_at_ms.is_none_or(|reshow_ms| reshow_ms <= now_ms);
        let waiting = |wait, until_ms, kind| SchedulerWaiting {
            card_id: card.card_id.clone(),
            wait,
            until_ms,
            kind,
        };
        let Some(memory) = &card.memory else {
            return if reshow_free {
                Ok(SchedulerOffer::New {
                    order: card.new_order,
                })
            } else {
                Err(waiting(
                    SchedulerWait::ReshowGap,
                    reshow_at_ms,
                    SchedulerKind::New,
                ))
            };
        };
        // A review after now counts as just made; its re-show gap keeps the card back anyway.
        let elapsed_ms = if memory.last_review_ms > now_ms {
            0
        } else {
            now_ms.abs_diff(memory.last_review_ms)
        };
        let predicted_recall = recall.recall(&memory.state, elapsed_ms);
        let reviewed = SchedulerKind::Reviewed { predicted_recall };
        let crossing_at = |threshold: f32| {
            recall
                .crossing(&memory.state, threshold)
                .moment_ms(memory.last_review_ms)
        };
        // The later of a moment and the end of the re-show gap; never, if the moment is never.
        let after_gap = |at_ms: Option<i64>| {
            at_ms.map(|at_ms| reshow_at_ms.map_or(at_ms, |gap_ms| at_ms.max(gap_ms)))
        };
        if let SchedulerPhase::LapseReturn { showings_since } = memory.phase {
            let failed_ms = memory.last_review_ms;
            let by_time_ms = failed_ms.saturating_add(SCHEDULER_LAPSE_RETURN_MS);
            let returned =
                by_time_ms <= now_ms || showings_since >= SCHEDULER_LAPSE_RETURN_SHOWINGS;
            return if returned && reshow_free {
                Ok(SchedulerOffer::LapseReturn {
                    predicted_recall,
                    failed_ms,
                })
            } else {
                let until_ms = if returned {
                    reshow_at_ms
                } else {
                    after_gap(Some(by_time_ms))
                };
                Err(waiting(
                    SchedulerWait::LapseReturn {
                        failed_ms,
                        showings_since,
                    },
                    until_ms,
                    reviewed,
                ))
            };
        }
        let due = predicted_recall < self.recall_threshold;
        if due && reshow_free {
            return Ok(SchedulerOffer::Due { predicted_recall });
        }
        let due_at_ms = || crossing_at(self.recall_threshold);
        if ahead && reshow_free && predicted_recall < SCHEDULER_AHEAD_RECALL_MAX {
            return Ok(SchedulerOffer::Ahead {
                predicted_recall,
                due_at_ms: due_at_ms(),
            });
        }
        // When it comes on offer: when it comes due, or, asked to work ahead, when it falls below the ahead limit if that is sooner.
        let on_offer_ms = if due {
            Some(now_ms)
        } else if ahead {
            [due_at_ms(), crossing_at(SCHEDULER_AHEAD_RECALL_MAX)]
                .into_iter()
                .flatten()
                .min()
        } else {
            due_at_ms()
        };
        let wait = if !reshow_free {
            SchedulerWait::ReshowGap
        } else if ahead {
            SchedulerWait::AheadRecallHigh
        } else {
            SchedulerWait::NotDue
        };
        Err(waiting(wait, after_gap(on_offer_ms), reviewed))
    }
}

/// The order cards on offer are offered in: by reason (`SchedulerReason`'s order), then each reason's own ranking, then card id.
fn offer_order(a: &SchedulerOffered, b: &SchedulerOffered) -> Ordering {
    let ranking = match (&a.offer, &b.offer) {
        (
            SchedulerOffer::LapseReturn { failed_ms: x, .. },
            SchedulerOffer::LapseReturn { failed_ms: y, .. },
        ) => x.cmp(y),
        (
            SchedulerOffer::Due {
                predicted_recall: x,
            },
            SchedulerOffer::Due {
                predicted_recall: y,
            },
        ) => x.total_cmp(y),
        (SchedulerOffer::New { order: x }, SchedulerOffer::New { order: y }) => x.cmp(y),
        // A card that never comes due within the horizon comes last.
        (
            SchedulerOffer::Ahead { due_at_ms: x, .. },
            SchedulerOffer::Ahead { due_at_ms: y, .. },
        ) => x.is_none().cmp(&y.is_none()).then_with(|| x.cmp(y)),
        // Two reasons: ordered by reason above. Listing the variants makes a new reason fail to compile until it has a ranking.
        (
            SchedulerOffer::LapseReturn { .. }
            | SchedulerOffer::Due { .. }
            | SchedulerOffer::New { .. }
            | SchedulerOffer::Ahead { .. },
            _,
        ) => Ordering::Equal,
    };
    a.offer
        .reason()
        .cmp(&b.offer.reason())
        .then(ranking)
        .then_with(|| a.card_id.cmp(&b.card_id))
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
