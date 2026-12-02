//! Choosing the next card. Pure: the moment, the cards and the recall curve are all passed in.
//!
//! **One answer.** `SchedulerPaced::decide` first works out where every eligible card stands now (`SchedulerSurvey`): on offer, with why and what it is ranked by, or not on offer, with why not and when it will be, if that is known. The pick, the candidate list the log records, the "nothing now, next at" answer and every count shown beside them are read off that one answer, so they agree by construction.
//!
//! **Priority.** Returning cards whose time has come (lapse returns, learners back after their re-show gap, and confirmations), then due cards, then new cards, then the cards not yet due: first those whose efficiency is estimated and that are not of the guessable kind (`SchedulerOffer::Early`), then those of the guessable kind (`SchedulerOffer::EarlyGuessable`), then those with no estimate (`SchedulerOffer::EarlyUnestimated`). Within each: returning cards by the moment their time came, oldest first (a lapse return its failure plus `SCHEDULER_LAPSE_RETURN_MS`, a learner the end of its re-show gap, a confirmation its recall plus its delay), due cards lowest predicted recall first, new cards in their order, early cards highest efficiency first, the guessable and those with no estimate soonest to come due first (those that never come due within the horizon last); ties by card id. A card is never on offer inside the re-show gap of its last showing. A decision offers every card it may: nothing is held back for being of little use, and how much use the work on offer is, is the indicator's to say.
//!
//! **Cards not yet due.** A card under the threshold rule, not due, out of its re-show gap and with predicted recall below `SCHEDULER_AHEAD_RECALL_MAX` is on offer, after everything due and new. When an efficiency estimate is given (`SchedulerEfficiency`: the model's estimate of what a minute reviewing it now buys, relative to a review at the threshold), a card of the guessable kind (passed at its first showing, never failed on a later day, and with an answer common in its deck, `guessable::GuessableShare::common`: on a third or more of the deck's cards with an answer, in a deck of ten or more of them; `guessable::guessable_kind`. It looks efficient because it is guessed) is offered after every card with an estimate, and a card whose estimate cannot be taken after those; without one (no table for the model and settings in use) every such card is offered as one with no estimate.
//!
//! **Lapse returns.** A card that lapsed in Shuhari, and has not been recalled since, waits for its return whatever the model predicts, and is on offer again `SCHEDULER_LAPSE_RETURN_MS` after its latest failure or once `SCHEDULER_LAPSE_RETURN_SHOWINGS` other cards have been shown since it, whichever comes first (and its re-show gap has passed). A failed return is a failure since the lapse, so it waits again, timed from that failure; the first successful recall ends it, and the threshold rule takes over. The time runs from the failure as the history times it (the running maximum of the core clock over the card's reviews), so if the clock steps back after the failure the return by time is delayed by the step, unless the showings come first: a step back never holds it forever, nor brings it at once.
//!
//! **First day of a new card.** Derived from the log (`history::HistoryCard::learning`), so a rebuild always agrees. From its first showing until its first successful recall (a review the model counts as recalled: not a guess, not a stuck press), a card is on offer again whenever its re-show gap has passed (`SchedulerPhase::Learning`). After that recall, its one confirmation is on offer once the card's confirmation delay has passed since the recall (`SchedulerPhase::LearningConfirm`); a card passed on its very first showing goes straight there. A failed confirmation sends it back to the first step, and the next first recall starts a new confirmation with the same delay. A passed confirmation holds the card off offer for `SCHEDULER_LEARNING_HOLD_MS` whatever the model predicts (`SchedulerPhase::LearningHold`); when the hold ends the card is on offer for one follow-up review, whatever the model predicts; after that it is an ordinary card: passed, under the threshold rule; failed, a lapse with its return (it has been recalled before, hours earlier). A recall at least four hours after the review before it ends the first day at once, with no hold and no follow-up (`history::HistoryCard::learning`).
//!
//! The follow-up costs every new card one review more than the model would ask for. It mirrors Anki's one-day graduation interval, and it guards against trusting a first-sight pass, which the owner's history shows is often a guess and which the model over-credits: without it a card passed on first sight would next be seen days or weeks later, and later for the ten-minute arm than for the one-minute arm, so the next review would differ by arm for a reason other than the arm. It is the experiment's outcome measure: every new card has its first next-day review at the same moment after its confirmation, whatever its arm and whatever the model says. Nothing waits on a sitting: a learner or confirmation not taken before the user stops is on offer whenever a later moment finds its time has come, hours or days later.
//!
//! Stated plainly, as the design does: with the ten-minute confirmation this is Anki's learning steps with the gap enforced. Under Anki the owner's face cards got 6 to 8 showings on their first day and were passed 26% of the time the next day. The model's own preference, about four passes a minute apart, is not supported by his history either. Which confirmation delay is better is therefore tested rather than asserted: each card is assigned one of two delays, a minute or ten (`SchedulerConfirmArm`), by a draw from its id and the device's (`scheduler_confirm_draw`; the session takes a card's first recorded assignment instead when the log has one), recorded with every learning pick, unless a setting fixes one. The setting in force at each decision governs: a change between a card's recall and its confirmation changes that card's delay. Its records stay truthful (each states the delay that applied), but an analysis of the experiment must leave such cards out.
//!
//! **Intake.** For the scheduler's own choice, a new card is on offer, after everything due and before the cards not yet due, only while the room the day's target leaves holds its first day: the target, less the study of the last rolling 24 hours that counts toward it (`study`, under the rule `SchedulerIntake::counted`: in force, every showing but those of cards picked as not yet due), less what the cards in their first day still cost. What a first day costs is the intake's rule (`SchedulerIntakeCost`): in force, the card's own deck's figure (`SchedulerCard::first_day_ms`, `deck_cost`), and a card in its first day still costs its phase's rest (`scheduler_first_day_rest_minutes`) scaled by its deck's figure over `SCHEDULER_NEW_CARD_FIRST_DAY_MS`; so a cheap deck's new card can be on offer while a dear deck's waits, in the one new-card order. A card that does not fit waits until the window frees enough for it, if it ever can; a deck dearer than the whole target never fits. A new card asked for is on offer regardless. Everything is worked out in whole milliseconds, so that a boundary falls exactly where the minutes say.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

use crate::model::{MODEL_DAY_MS, Model, ModelCrossing, ModelState};
use crate::study::{StudyCounted, StudyLog};

/// The longest re-show gap `SchedulerPaced` accepts: a year.
pub const SCHEDULER_RESHOW_GAP_MAX_MS: i64 = 365 * MODEL_DAY_MS;

/// `SchedulerPaced`'s name in the review log.
pub const SCHEDULER_PACED_NAME: &str = "paced";

/// **[guess]** for the spacing: how long after a lapse in Shuhari the card is on offer again, whatever its predicted recall. Ten minutes after a lapse the owner passed 57% where the model predicted 65 to 71%, and the cards the model would have held back were recalled 81% of the time (design section 15, "Scheduling changes the measurements point to"); no benefit to later recall was detectable, so this rests on the threshold rule, not on proven gain.
pub const SCHEDULER_LAPSE_RETURN_MS: i64 = 10 * 60_000;

/// **[guess]** ...or after this many showings of other cards since the lapse, whichever comes first, so that a quick sitting does not end before the card returns. Same evidence as `SCHEDULER_LAPSE_RETURN_MS`.
pub const SCHEDULER_LAPSE_RETURN_SHOWINGS: u64 = 30;

/// **[guess]** No card whose predicted recall is at or above this is offered before it is due: a review then teaches almost nothing.
pub const SCHEDULER_AHEAD_RECALL_MAX: f32 = 0.97;

/// **[guess]** How long a card is held after its confirmation is passed, whatever the model predicts: "then leave it until tomorrow" (design section 15, "Scheduling changes the measurements point to").
pub const SCHEDULER_LEARNING_HOLD_MS: i64 = 12 * 3_600_000;

/// **[measured]** in simulation (stage 0 of the indicator plan, under the first-day rules here): the study minutes a new card takes on its first day. A new card is admitted automatically only while the day's target leaves at least this much.
pub const SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES: f64 = 0.65;

/// `SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES` in whole milliseconds (`scheduler_minutes_ms`): also the prior a deck's own first-day cost is shrunk toward (`deck_cost`). The history's pooled mean of first-day minutes over its decks, 0.645 (deck study of 2026-11-24), agrees.
pub const SCHEDULER_NEW_CARD_FIRST_DAY_MS: i64 = 39_000;

/// Minutes in whole milliseconds, as the intake reckons them.
pub fn scheduler_minutes_ms(minutes: f64) -> i64 {
    (minutes * 60_000.0).round() as i64
}

/// **[guess]**, splitting the measured `SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES` over the steps of a first day: the study minutes still to come for a card not yet recalled (re-shows, its confirmation and its follow-up), for one awaiting its confirmation (the confirmation and the follow-up), and for one held or awaiting its follow-up.
pub const SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES: f64 = 0.50;
pub const SCHEDULER_FIRST_DAY_REST_CONFIRMING_MINUTES: f64 = 0.15;
pub const SCHEDULER_FIRST_DAY_REST_HELD_MINUTES: f64 = 0.10;

/// What a card's first day still costs, in study minutes, by its phase; None for a card past its first day.
pub fn scheduler_first_day_rest_minutes(phase: SchedulerPhase) -> Option<f64> {
    match phase {
        SchedulerPhase::Learning => Some(SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES),
        SchedulerPhase::LearningConfirm { .. } => Some(SCHEDULER_FIRST_DAY_REST_CONFIRMING_MINUTES),
        SchedulerPhase::LearningHold { .. } => Some(SCHEDULER_FIRST_DAY_REST_HELD_MINUTES),
        SchedulerPhase::Review | SchedulerPhase::LapseReturn { .. } => None,
    }
}

/// The probability of each arm of the confirmation-delay experiment.
pub const SCHEDULER_CONFIRM_ARM_PROBABILITY: f64 = 0.5;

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

/// The model's estimate of a card's efficiency, a review now relative to one at the recall threshold (`efficiency::efficiency_of` in the program, a fake in tests).
pub trait SchedulerEfficiency {
    type State;

    /// The efficiency of a review now of a card in `state` whose predicted recall now is `predicted_recall`; None when it cannot be taken.
    fn efficiency(&self, state: &Self::State, predicted_recall: f32) -> Option<f64>;
}

/// An arm of the confirmation-delay experiment: how long after a new card's first successful recall its one confirmation comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerConfirmArm {
    Minute1,
    Minutes10,
}

impl SchedulerConfirmArm {
    pub const ALL: [SchedulerConfirmArm; 2] =
        [SchedulerConfirmArm::Minute1, SchedulerConfirmArm::Minutes10];

    pub fn delay_ms(self) -> i64 {
        match self {
            SchedulerConfirmArm::Minute1 => 60_000,
            SchedulerConfirmArm::Minutes10 => 600_000,
        }
    }

    /// The arm a draw uniform in [0, 1) assigns: the first `SCHEDULER_CONFIRM_ARM_PROBABILITY` of the range to a minute.
    pub fn of_draw(draw: f64) -> SchedulerConfirmArm {
        if draw < SCHEDULER_CONFIRM_ARM_PROBABILITY {
            SchedulerConfirmArm::Minute1
        } else {
            SchedulerConfirmArm::Minutes10
        }
    }
}

/// A card's draw for the confirmation-delay experiment, uniform in [0, 1): the first 53 bits of the SHA-256 of the experiment's name, the store's device id and the card id. A pure function of the three, so it is the same on every rebuild and needs nothing stored; and different on another device's store, whose cards are assigned independently.
pub fn scheduler_confirm_draw(device_id: &str, card_id: &str) -> f64 {
    let mut hash = Sha256::new();
    for part in ["learning-confirm-delay", device_id, card_id] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    let digest = hash.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    (u64::from_be_bytes(first) >> 11) as f64 / (1u64 << 53) as f64
}

/// Which rules decide when a reviewed card is on offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerPhase {
    /// The threshold rule.
    Review,
    /// It lapsed in Shuhari and has not been recalled since (`history::HistoryCard::failure_since_lapse`): its return is pending, timed from its last review, the latest failure (see the module documentation).
    LapseReturn {
        /// Showings of other cards (reviews, and cards shown and abandoned) since the latest failure, by place in the fold; counted up to `SCHEDULER_LAPSE_RETURN_SHOWINGS`, beyond which more make no difference.
        showings_since: u64,
    },
    /// In its first day, not recalled since its first showing or its latest failure (`history::HistoryLearning::Unrecalled`): on offer again once its re-show gap has passed, whatever the model predicts.
    Learning,
    /// In its first day, recalled at `recalled_ms` and not yet confirmed: its one confirmation is on offer `confirm_ms` after that recall (and out of its re-show gap), whatever the model predicts.
    LearningConfirm { recalled_ms: i64, confirm_ms: i64 },
    /// Its confirmation was passed at `confirmed_ms`: not on offer for `SCHEDULER_LEARNING_HOLD_MS` after it, then on offer for its follow-up, whatever the model predicts.
    LearningHold { confirmed_ms: i64 },
}

/// What the model knows about a card that has been reviewed.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerMemory<S> {
    pub state: S,
    pub last_review_ms: i64,
    pub phase: SchedulerPhase,
    /// Its open run is of the guessable kind (`guessable::guessable_kind`): offered, when not due, after the cards whose efficiency is estimated.
    pub guessable: bool,
}

/// A card the scheduler may choose. The caller passes only eligible cards (handed over, renderable, not suspended).
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerCard<S> {
    pub card_id: String,
    /// None for a card with no model history: a new card.
    pub memory: Option<SchedulerMemory<S>>,
    /// When the card was last put in front of the user in Shuhari, answered or not; None if never. A review (in Shuhari or Anki) counts as a showing too, so the scheduler uses the later of this and the last review.
    pub last_shown_ms: Option<i64>,
    /// New cards are offered lowest key first.
    pub new_order: i64,
    /// What a new card of its deck costs on its first day (`deck_cost::DeckCost::cost_ms`), positive; read under `SchedulerIntakeCost::DeckFirstDay`.
    pub first_day_ms: i64,
}

/// What a decision is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerAsk {
    /// The scheduler's own choice.
    Next,
    /// The user asked for a new card, whatever else is on offer.
    New,
}

/// Why a card is on offer, in priority order (`SchedulerReason::ALL`); the returning reasons share one tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchedulerReason {
    LapseReturn,
    Learning,
    LearningConfirm,
    LearningFollowup,
    Due,
    New,
    Early,
    EarlyGuessable,
    EarlyUnestimated,
}

/// The tiers cards on offer are offered in, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchedulerTier {
    /// Lapse returns, learners and confirmations, by the moment their time came.
    Returning,
    Due,
    New,
    Early,
    EarlyGuessable,
    EarlyUnestimated,
}

impl SchedulerReason {
    /// Every reason, in priority order.
    pub const ALL: [SchedulerReason; 9] = [
        SchedulerReason::LapseReturn,
        SchedulerReason::Learning,
        SchedulerReason::LearningConfirm,
        SchedulerReason::LearningFollowup,
        SchedulerReason::Due,
        SchedulerReason::New,
        SchedulerReason::Early,
        SchedulerReason::EarlyGuessable,
        SchedulerReason::EarlyUnestimated,
    ];

    pub fn tier(self) -> SchedulerTier {
        match self {
            SchedulerReason::LapseReturn
            | SchedulerReason::Learning
            | SchedulerReason::LearningConfirm
            | SchedulerReason::LearningFollowup => SchedulerTier::Returning,
            SchedulerReason::Due => SchedulerTier::Due,
            SchedulerReason::New => SchedulerTier::New,
            SchedulerReason::Early => SchedulerTier::Early,
            SchedulerReason::EarlyGuessable => SchedulerTier::EarlyGuessable,
            SchedulerReason::EarlyUnestimated => SchedulerTier::EarlyUnestimated,
        }
    }

    /// Whether a card on offer for this reason is not yet due (`SchedulerOffer::Early` and the two after it).
    pub fn not_due(self) -> bool {
        matches!(
            self.tier(),
            SchedulerTier::Early | SchedulerTier::EarlyGuessable | SchedulerTier::EarlyUnestimated
        )
    }

    /// Whether a card on offer for this reason counts as ready for review (as Home counts them): every reason but a new card and one not yet due.
    pub fn ready(self) -> bool {
        matches!(self.tier(), SchedulerTier::Returning | SchedulerTier::Due)
    }
}

/// A card on offer, with what it is ranked by.
#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerOffer {
    /// Its lapse return has come: `SCHEDULER_LAPSE_RETURN_MS` after its latest failure at `failed_ms`, or `SCHEDULER_LAPSE_RETURN_SHOWINGS` showings of other cards after it. Ranked oldest failure first.
    LapseReturn {
        predicted_recall: f32,
        failed_ms: i64,
    },
    /// A learner whose re-show gap ended at `due_ms`.
    Learning { predicted_recall: f32, due_ms: i64 },
    /// A learner's confirmation, whose delay after its recall ended at `due_ms`.
    LearningConfirm { predicted_recall: f32, due_ms: i64 },
    /// A first day's follow-up, whose hold ended at `due_ms`.
    LearningFollowup { predicted_recall: f32, due_ms: i64 },
    /// Its predicted recall is below the threshold. Ranked lowest recall first.
    Due { predicted_recall: f32 },
    /// No model history. Ranked by its order key.
    New { order: i64 },
    /// Not yet due, its efficiency estimated and not of the guessable kind. Ranked highest efficiency first.
    Early {
        predicted_recall: f32,
        efficiency: f64,
    },
    /// Not yet due, of the guessable kind, with an efficiency estimate given (`efficiency` its own, None when it cannot be taken); `due_at_ms` is when it falls below the threshold, None if not within the horizon. Ranked soonest due first.
    EarlyGuessable {
        predicted_recall: f32,
        due_at_ms: Option<i64>,
        efficiency: Option<f64>,
    },
    /// Not yet due, with no efficiency: none was given, or, not of the guessable kind, its own cannot be taken. Ranked soonest due first, as `EarlyGuessable`.
    EarlyUnestimated {
        predicted_recall: f32,
        due_at_ms: Option<i64>,
    },
}

impl SchedulerOffer {
    pub fn reason(&self) -> SchedulerReason {
        match self {
            SchedulerOffer::LapseReturn { .. } => SchedulerReason::LapseReturn,
            SchedulerOffer::Learning { .. } => SchedulerReason::Learning,
            SchedulerOffer::LearningConfirm { .. } => SchedulerReason::LearningConfirm,
            SchedulerOffer::LearningFollowup { .. } => SchedulerReason::LearningFollowup,
            SchedulerOffer::Due { .. } => SchedulerReason::Due,
            SchedulerOffer::New { .. } => SchedulerReason::New,
            SchedulerOffer::Early { .. } => SchedulerReason::Early,
            SchedulerOffer::EarlyGuessable { .. } => SchedulerReason::EarlyGuessable,
            SchedulerOffer::EarlyUnestimated { .. } => SchedulerReason::EarlyUnestimated,
        }
    }

    /// Its efficiency, for a card not yet due whose efficiency was taken.
    pub fn efficiency(&self) -> Option<f64> {
        match *self {
            SchedulerOffer::Early { efficiency, .. } => Some(efficiency),
            SchedulerOffer::EarlyGuessable { efficiency, .. } => efficiency,
            SchedulerOffer::LapseReturn { .. }
            | SchedulerOffer::Learning { .. }
            | SchedulerOffer::LearningConfirm { .. }
            | SchedulerOffer::LearningFollowup { .. }
            | SchedulerOffer::Due { .. }
            | SchedulerOffer::New { .. }
            | SchedulerOffer::EarlyUnestimated { .. } => None,
        }
    }

    /// None for a new card, which has no history to predict from.
    pub fn predicted_recall(&self) -> Option<f32> {
        match *self {
            SchedulerOffer::LapseReturn {
                predicted_recall, ..
            }
            | SchedulerOffer::Learning {
                predicted_recall, ..
            }
            | SchedulerOffer::LearningConfirm {
                predicted_recall, ..
            }
            | SchedulerOffer::LearningFollowup {
                predicted_recall, ..
            }
            | SchedulerOffer::Due { predicted_recall }
            | SchedulerOffer::Early {
                predicted_recall, ..
            }
            | SchedulerOffer::EarlyGuessable {
                predicted_recall, ..
            }
            | SchedulerOffer::EarlyUnestimated {
                predicted_recall, ..
            } => Some(predicted_recall),
            SchedulerOffer::New { .. } => None,
        }
    }

    /// For a returning card, the moment its time came, which it is ranked by among them: a lapse return's failure plus the spacing, a learner's, a confirmation's or a follow-up's `due_ms`.
    pub fn returning_ms(&self) -> Option<i64> {
        match *self {
            SchedulerOffer::LapseReturn { failed_ms, .. } => {
                Some(failed_ms.saturating_add(SCHEDULER_LAPSE_RETURN_MS))
            }
            SchedulerOffer::Learning { due_ms, .. }
            | SchedulerOffer::LearningConfirm { due_ms, .. }
            | SchedulerOffer::LearningFollowup { due_ms, .. } => Some(due_ms),
            SchedulerOffer::Due { .. }
            | SchedulerOffer::New { .. }
            | SchedulerOffer::Early { .. }
            | SchedulerOffer::EarlyGuessable { .. }
            | SchedulerOffer::EarlyUnestimated { .. } => None,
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
    /// A learner inside its re-show gap.
    Learning,
    /// A learner recalled at `recalled_ms` whose confirmation has not come, or has come inside the re-show gap.
    LearningConfirm { recalled_ms: i64 },
    /// Held after its confirmation, passed at `confirmed_ms`; its follow-up comes when the hold ends.
    LearningHold { confirmed_ms: i64 },
    /// A new card held back because the study of the last 24 hours that counts toward the day's target leaves no room in it for its first day.
    Intake,
    /// Inside the re-show gap of its last showing.
    ReshowGap,
    /// Not due, and its predicted recall has not yet fallen below `SCHEDULER_AHEAD_RECALL_MAX`.
    RecallHigh,
}

impl SchedulerWait {
    /// Whether it is a learner waiting for its re-show or its confirmation (`SchedulerLearners`).
    pub fn learner(self) -> bool {
        matches!(
            self,
            SchedulerWait::Learning | SchedulerWait::LearningConfirm { .. }
        )
    }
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
    /// The earliest moment it is on offer for the same ask if nothing else changes (no more study, in particular), always after now; None if never (it never falls below `SCHEDULER_AHEAD_RECALL_MAX` within the horizon, or the day's target leaves no room for a new card even with no study in the last 24 hours). A lapse return that more showings would bring sooner says only its time here.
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
    pub intake: SchedulerIntakeState,
}

/// What decides whether new cards are on offer for the scheduler's own choice: the day's target and the study that counts against it.
#[derive(Debug, Clone, Copy)]
pub struct SchedulerIntake<'a> {
    /// The target daily work, in study minutes per rolling 24 hours.
    pub target_minutes: f64,
    pub study: &'a StudyLog,
    /// Which of `study`'s showings count against the target: `StudyCounted::ExceptEarly` for every decision but one worked out again under the rule its record states.
    pub counted: StudyCounted,
    /// What a first day is charged at: `SchedulerIntakeCost::DeckFirstDay` for every decision but one worked out again under the rule its record states.
    pub cost: SchedulerIntakeCost,
}

/// What the intake charges for a new card's first day (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerIntakeCost {
    /// `SCHEDULER_NEW_CARD_FIRST_DAY_MS` for every card, and the rests as they are: the rule of decisions recorded before `DeckFirstDay`.
    Fixed,
    /// The card's deck's own figure (`SchedulerCard::first_day_ms`), and the rests scaled by it: the rule in force.
    DeckFirstDay,
}

impl SchedulerIntakeCost {
    /// What `card`'s first day is charged at under this rule.
    pub fn card_ms<S>(self, card: &SchedulerCard<S>) -> i64 {
        match self {
            SchedulerIntakeCost::Fixed => SCHEDULER_NEW_CARD_FIRST_DAY_MS,
            SchedulerIntakeCost::DeckFirstDay => card.first_day_ms,
        }
    }
}

/// What a card in `phase` still costs of its first day, in whole milliseconds, when a whole first day of its deck costs `first_day_ms`: its phase's rest scaled by that over `SCHEDULER_NEW_CARD_FIRST_DAY_MS`, rounded; None for a card past its first day.
pub fn scheduler_first_day_rest_ms(phase: SchedulerPhase, first_day_ms: i64) -> Option<i64> {
    let rest_ms = scheduler_minutes_ms(scheduler_first_day_rest_minutes(phase)?);
    let scaled = i128::from(rest_ms) * i128::from(first_day_ms);
    let prior = i128::from(SCHEDULER_NEW_CARD_FIRST_DAY_MS);
    Some(i64::try_from((2 * scaled + prior) / (2 * prior)).unwrap_or(i64::MAX))
}

/// The intake at a decision.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchedulerIntakeState {
    /// Study minutes in the last 24 hours, every showing.
    pub study_minutes: f64,
    /// Of those, the minutes counted toward the day's target (`SchedulerIntake::counted`), which decide the intake.
    pub study_counted_minutes: f64,
    pub target_minutes: f64,
    /// Whether new cards are on offer for the scheduler's own choice: while the room left holds the first day of the cheapest new card out of its re-show gap (of any new card under `SchedulerIntakeCost::Fixed`; with none out of its gap, a first day at `SCHEDULER_NEW_CARD_FIRST_DAY_MS`); a new card asked for is on offer either way.
    pub admitted: bool,
    /// How many new cards the room holds: the new cards out of their re-show gap in their order, each taken while its first day fits in what is left and then taken from it (one that does not fit is passed over, as what is left only shrinks).
    pub new_fit: usize,
    /// What those cards' first days cost in all, in minutes (the number of them times `SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES` under `SchedulerIntakeCost::Fixed`).
    pub new_fit_minutes: f64,
    /// When, if no more study comes, new cards are admitted again; None when they are now, or never would be.
    pub admits_at_ms: Option<i64>,
    /// What the intake charges for the cheapest first day among the new cards out of their re-show gap; None with none.
    pub cheapest_ms: Option<i64>,
    /// The target less the counted study and what the first days under way still cost, in whole milliseconds: what new cards' first days must fit in. Negative past the target.
    pub room_ms: i64,
    /// The cards in their first day, and the study minutes their first days still cost (`scheduler_first_day_rest_ms`), which the intake counts as already spent.
    pub learning_cards: usize,
    pub learning_minutes: f64,
    /// The same, of those not held after their confirmation: every card in its first day but those held whose follow-up is not yet on offer.
    pub learning_active_cards: usize,
    pub learning_active_minutes: f64,
}

/// Learners not yet reviewed: re-shows, confirmations and follow-ups on offer, and re-shows and confirmations waiting for their time (not cards held after their confirmation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerLearners {
    pub on_offer: usize,
    pub waiting: usize,
    /// The earliest moment one is on offer (at or before now when one is); None when there is none.
    pub first_at_ms: Option<i64>,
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

    /// The cards ready for review: every card on offer but new ones and those not yet due (`SchedulerReason::ready`).
    pub fn ready_count(&self) -> usize {
        self.offered
            .iter()
            .filter(|offered| offered.offer.reason().ready())
            .count()
    }

    pub fn learners(&self) -> SchedulerLearners {
        let on_offer = self
            .offered
            .iter()
            .filter(|offered| offered.offer.reason().tier() == SchedulerTier::Returning)
            .filter(|offered| offered.offer.reason() != SchedulerReason::LapseReturn)
            .count();

        let waiting: Vec<&SchedulerWaiting> = self
            .waiting
            .iter()
            .filter(|waiting| waiting.wait.learner())
            .collect();
        SchedulerLearners {
            on_offer,
            waiting: waiting.len(),
            first_at_ms: if on_offer > 0 {
                Some(self.now_ms)
            } else {
                waiting.iter().filter_map(|waiting| waiting.until_ms).min()
            },
        }
    }

    /// The earliest moment a returning card not yet on offer comes on offer: a lapse return, a learner, a confirmation, or a follow-up at the end of its hold; None when none waits.
    pub fn returning_next_at_ms(&self) -> Option<i64> {
        self.waiting
            .iter()
            .filter(|waiting| {
                waiting.wait.learner()
                    || matches!(
                        waiting.wait,
                        SchedulerWait::LapseReturn { .. } | SchedulerWait::LearningHold { .. }
                    )
            })
            .filter_map(|waiting| waiting.until_ms)
            .min()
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

    /// The earliest moment a card waiting for something other than its lapse return or as a learner comes on offer; None if never.
    fn next_at_ms(&self, counts: impl Fn(&SchedulerWaiting) -> bool) -> Option<i64> {
        self.waiting
            .iter()
            .filter(|waiting| {
                !matches!(waiting.wait, SchedulerWait::LapseReturn { .. })
                    && !waiting.wait.learner()
            })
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
    /// Whether the user's request, not the scheduler, chose it: every pick asked for as a new card.
    pub user_override: bool,
}

/// Nothing to show now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchedulerNothing {
    /// The earliest moment a card comes on offer by the rules for the ask other than a lapse return or a learner (for a new card asked for, a new card); None if never.
    pub next_at_ms: Option<i64>,
    pub lapse_returns: SchedulerLapseReturns,
    pub learners: SchedulerLearners,
    pub intake: SchedulerIntakeState,
}

impl SchedulerNothing {
    /// The earliest moment anything comes on offer, a lapse return and a learner included.
    pub fn any_at_ms(&self) -> Option<i64> {
        [
            self.next_at_ms,
            self.lapse_returns.first_at_ms,
            self.learners.first_at_ms,
        ]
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

    /// Where every card stands now for `ask`, and the card chosen from that, or when there will be one. With `efficiency`, the cards not due have their efficiency estimated, which orders them (see the module documentation).
    pub fn decide<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
        ask: SchedulerAsk,
        intake: SchedulerIntake,
        efficiency: Option<&dyn SchedulerEfficiency<State = S>>,
    ) -> Result<SchedulerDecision, SchedulerError> {
        let survey = self.survey(recall, now_ms, cards, ask, intake, efficiency)?;
        let place = match ask {
            SchedulerAsk::Next => (!survey.offered.is_empty()).then_some(0),
            SchedulerAsk::New => survey
                .offered
                .iter()
                .position(|offered| offered.offer.reason() == SchedulerReason::New),
        };
        let choice = match place {
            Some(place) => {
                let SchedulerOffered { card_id, offer } = survey.offered[place].clone();
                SchedulerChoice::Card(SchedulerPick {
                    user_override: ask == SchedulerAsk::New,
                    card_id,
                    offer,
                    place,
                })
            }
            None => SchedulerChoice::Nothing(SchedulerNothing {
                next_at_ms: match ask {
                    SchedulerAsk::Next => survey.next_at_ms(|_| true),
                    SchedulerAsk::New => {
                        survey.next_at_ms(|waiting| waiting.kind == SchedulerKind::New)
                    }
                },
                lapse_returns: survey.lapse_returns(),
                learners: survey.learners(),
                intake: survey.intake,
            }),
        };
        Ok(SchedulerDecision { survey, choice })
    }

    /// Where every card stands at `now_ms` for `ask`. What is on offer for a new card asked for differs from the scheduler's own choice only in the new cards: they are on offer whatever the intake says.
    fn survey<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        cards: &[SchedulerCard<S>],
        ask: SchedulerAsk,
        intake: SchedulerIntake,
        efficiency: Option<&dyn SchedulerEfficiency<State = S>>,
    ) -> Result<SchedulerSurvey, SchedulerError> {
        let study_minutes = intake.study.minutes(now_ms, StudyCounted::All);
        let study_counted_ms = intake.study.milliseconds(now_ms, intake.counted);
        let rest_ms = |card: &SchedulerCard<S>| {
            scheduler_first_day_rest_ms(card.memory.as_ref()?.phase, intake.cost.card_ms(card))
        };
        let learning_rest: Vec<i64> = cards.iter().filter_map(rest_ms).collect();
        let committed_ms: i64 = learning_rest
            .iter()
            .fold(0, |sum, ms| sum.saturating_add(*ms));
        let target_ms = scheduler_minutes_ms(intake.target_minutes);
        let room = |study_ms: i64| {
            target_ms
                .saturating_sub(study_ms)
                .saturating_sub(committed_ms)
        };
        let room_ms = room(study_counted_ms);
        // When a first day of `cost_ms` fits, if no more study comes: worked out once per cost.
        let mut fits_at: BTreeMap<i64, Option<i64>> = BTreeMap::new();
        let mut fits_at_of = |cost_ms: i64| {
            *fits_at.entry(cost_ms).or_insert_with(|| {
                intake
                    .study
                    .first_at(now_ms, intake.counted, |study_ms| room(study_ms) >= cost_ms)
            })
        };
        let mut new_free: Vec<&SchedulerCard<S>> = cards
            .iter()
            .filter(|card| {
                card.memory.is_none() && self.reshow_at(card).is_none_or(|at_ms| at_ms <= now_ms)
            })
            .collect();
        // A card inside its gap cannot come whatever the room, so it says nothing of whether new cards are admitted.
        let cheapest_free_ms = new_free.iter().map(|card| intake.cost.card_ms(card)).min();
        let cheapest_ms = cheapest_free_ms.unwrap_or(SCHEDULER_NEW_CARD_FIRST_DAY_MS);
        let admitted = room_ms >= cheapest_ms;
        let admits_at_ms = if admitted {
            None
        } else {
            fits_at_of(cheapest_ms)
        };
        new_free.sort_by(|a, b| (a.new_order, &a.card_id).cmp(&(b.new_order, &b.card_id)));
        let (mut new_fit, mut new_fit_ms, mut left_ms) = (0_usize, 0_i64, room_ms);
        for card in new_free {
            let cost_ms = intake.cost.card_ms(card);
            if cost_ms <= left_ms {
                new_fit += 1;
                new_fit_ms = new_fit_ms.saturating_add(cost_ms);
                left_ms -= cost_ms;
            }
        }
        let (mut active_cards, mut active_ms) = (0, 0_i64);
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
            let new_admitted = match &card.memory {
                Some(_) => None,
                None => {
                    let cost_ms = intake.cost.card_ms(card);
                    Some(if ask == SchedulerAsk::New || room_ms >= cost_ms {
                        Ok(())
                    } else {
                        Err(fits_at_of(cost_ms))
                    })
                }
            };
            let standing = self.standing(recall, now_ms, card, efficiency, new_admitted);
            if let Some(memory) = &card.memory
                && let Some(ms) = rest_ms(card)
                && !matches!(
                    (&standing, memory.phase),
                    (Err(_), SchedulerPhase::LearningHold { .. })
                )
            {
                active_cards += 1;
                active_ms += ms;
            }
            match standing {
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
            intake: SchedulerIntakeState {
                study_minutes,
                study_counted_minutes: study_counted_ms as f64 / 60_000.0,
                target_minutes: intake.target_minutes,
                admitted,
                new_fit,
                new_fit_minutes: match intake.cost {
                    SchedulerIntakeCost::Fixed => {
                        new_fit as f64 * SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES
                    }
                    SchedulerIntakeCost::DeckFirstDay => new_fit_ms as f64 / 60_000.0,
                },
                admits_at_ms,
                cheapest_ms: cheapest_free_ms,
                room_ms,
                learning_cards: learning_rest.len(),
                // From the whole milliseconds, so that it does not depend on the order of the cards.
                learning_minutes: committed_ms as f64 / 60_000.0,
                learning_active_cards: active_cards,
                learning_active_minutes: active_ms as f64 / 60_000.0,
            },
        })
    }

    /// The moment the card may be shown again (`reshow_at_of`).
    fn reshow_at<S>(&self, card: &SchedulerCard<S>) -> Option<i64> {
        self.reshow_at_of(
            card.last_shown_ms,
            card.memory.as_ref().map(|memory| memory.last_review_ms),
        )
    }

    /// The moment a card last shown at `last_shown_ms` and last reviewed at `last_review_ms` may be shown again: the re-show gap after the later of the two. None if it has never been either.
    pub fn reshow_at_of(
        &self,
        last_shown_ms: Option<i64>,
        last_review_ms: Option<i64>,
    ) -> Option<i64> {
        let seen_ms = last_shown_ms.max(last_review_ms)?;
        Some(seen_ms.saturating_add(self.reshow_gap_ms))
    }

    /// One card's standing: on offer, or waiting. A new card is on offer only if `new_admitted` is `Ok` (its first day fits in the room the intake leaves, or one was asked for); otherwise it waits until the moment it holds. `new_admitted` is None for a card that is not new.
    fn standing<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        card: &SchedulerCard<S>,
        efficiency: Option<&dyn SchedulerEfficiency<State = S>>,
        new_admitted: Option<Result<(), Option<i64>>>,
    ) -> Result<SchedulerOffer, SchedulerWaiting> {
        let reshow_at_ms = self.reshow_at(card);
        let reshow_free = reshow_at_ms.is_none_or(|reshow_ms| reshow_ms <= now_ms);
        let waiting = |wait, until_ms, kind| SchedulerWaiting {
            card_id: card.card_id.clone(),
            wait,
            until_ms,
            kind,
        };
        // The later of a moment and the end of the re-show gap; never, if the moment is never.
        let after_gap = |at_ms: Option<i64>| {
            at_ms.map(|at_ms| reshow_at_ms.map_or(at_ms, |gap_ms| at_ms.max(gap_ms)))
        };
        let Some(memory) = &card.memory else {
            return if let Some(Err(admits_at_ms)) = new_admitted {
                Err(waiting(
                    SchedulerWait::Intake,
                    after_gap(admits_at_ms),
                    SchedulerKind::New,
                ))
            } else if reshow_free {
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
        match memory.phase {
            SchedulerPhase::LapseReturn { showings_since } => {
                let failed_ms = memory.last_review_ms;
                let by_time_ms = failed_ms.saturating_add(SCHEDULER_LAPSE_RETURN_MS);
                let returned =
                    by_time_ms <= now_ms || showings_since >= SCHEDULER_LAPSE_RETURN_SHOWINGS;
                if returned && reshow_free {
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
                }
            }
            SchedulerPhase::Learning => {
                // A reviewed card has been seen: its gap runs from the later of its last review and its last showing.
                let due_ms = card
                    .last_shown_ms
                    .map_or(memory.last_review_ms, |shown_ms| {
                        shown_ms.max(memory.last_review_ms)
                    })
                    .saturating_add(self.reshow_gap_ms);
                if due_ms <= now_ms {
                    Ok(SchedulerOffer::Learning {
                        predicted_recall,
                        due_ms,
                    })
                } else {
                    Err(waiting(SchedulerWait::Learning, Some(due_ms), reviewed))
                }
            }
            SchedulerPhase::LearningConfirm {
                recalled_ms,
                confirm_ms,
            } => {
                let due_ms = recalled_ms.saturating_add(confirm_ms);
                if due_ms <= now_ms && reshow_free {
                    Ok(SchedulerOffer::LearningConfirm {
                        predicted_recall,
                        due_ms,
                    })
                } else {
                    Err(waiting(
                        SchedulerWait::LearningConfirm { recalled_ms },
                        after_gap(Some(due_ms)),
                        reviewed,
                    ))
                }
            }
            SchedulerPhase::LearningHold { confirmed_ms } => {
                let release_ms = confirmed_ms.saturating_add(SCHEDULER_LEARNING_HOLD_MS);
                if release_ms <= now_ms && reshow_free {
                    Ok(SchedulerOffer::LearningFollowup {
                        predicted_recall,
                        due_ms: release_ms,
                    })
                } else {
                    Err(waiting(
                        SchedulerWait::LearningHold { confirmed_ms },
                        after_gap(Some(release_ms)),
                        reviewed,
                    ))
                }
            }
            SchedulerPhase::Review => self
                .review_standing(
                    recall,
                    now_ms,
                    memory,
                    predicted_recall,
                    efficiency,
                    reshow_at_ms,
                )
                .map_err(|(wait, until_ms)| waiting(wait, until_ms, reviewed)),
        }
    }

    /// A reviewed card's standing by the threshold rule and the limit on cards not due (`SCHEDULER_AHEAD_RECALL_MAX`), its efficiency estimated with `efficiency` when it is not due: on offer, or why not and until when.
    fn review_standing<S>(
        &self,
        recall: &dyn SchedulerRecall<State = S>,
        now_ms: i64,
        memory: &SchedulerMemory<S>,
        predicted_recall: f32,
        efficiency: Option<&dyn SchedulerEfficiency<State = S>>,
        reshow_at_ms: Option<i64>,
    ) -> Result<SchedulerOffer, (SchedulerWait, Option<i64>)> {
        let reshow_free = reshow_at_ms.is_none_or(|reshow_ms| reshow_ms <= now_ms);
        let crossing_at = |threshold: f32| {
            recall
                .crossing(&memory.state, threshold)
                .moment_ms(memory.last_review_ms)
        };
        let due = predicted_recall < self.recall_threshold;
        let recall_low = predicted_recall < SCHEDULER_AHEAD_RECALL_MAX;
        if reshow_free && due {
            return Ok(SchedulerOffer::Due { predicted_recall });
        }
        if reshow_free && recall_low {
            let due_at_ms = crossing_at(self.recall_threshold);
            return Ok(match efficiency {
                Some(efficiency) if memory.guessable => SchedulerOffer::EarlyGuessable {
                    predicted_recall,
                    due_at_ms,
                    efficiency: efficiency.efficiency(&memory.state, predicted_recall),
                },
                Some(efficiency) => match efficiency.efficiency(&memory.state, predicted_recall) {
                    Some(efficiency) => SchedulerOffer::Early {
                        predicted_recall,
                        efficiency,
                    },
                    None => SchedulerOffer::EarlyUnestimated {
                        predicted_recall,
                        due_at_ms,
                    },
                },
                None => SchedulerOffer::EarlyUnestimated {
                    predicted_recall,
                    due_at_ms,
                },
            });
        }
        // On offer once out of its gap and, if not due by then, with its recall below the limit; under a threshold above the limit it comes due first.
        let on_offer_ms = if due || recall_low {
            Some(now_ms)
        } else {
            crossing_at(self.recall_threshold.max(SCHEDULER_AHEAD_RECALL_MAX))
        };
        let wait = if reshow_free {
            SchedulerWait::RecallHigh
        } else {
            SchedulerWait::ReshowGap
        };
        let until_ms =
            on_offer_ms.map(|at_ms| reshow_at_ms.map_or(at_ms, |gap_ms| at_ms.max(gap_ms)));
        Err((wait, until_ms))
    }
}

/// The order cards on offer are offered in: by tier, then each tier's own ranking, then card id.
fn offer_order(a: &SchedulerOffered, b: &SchedulerOffered) -> Ordering {
    let ranking = match (&a.offer, &b.offer) {
        (
            SchedulerOffer::Due {
                predicted_recall: x,
            },
            SchedulerOffer::Due {
                predicted_recall: y,
            },
        ) => x.total_cmp(y),
        (SchedulerOffer::New { order: x }, SchedulerOffer::New { order: y }) => x.cmp(y),
        (
            SchedulerOffer::LapseReturn { .. }
            | SchedulerOffer::Learning { .. }
            | SchedulerOffer::LearningConfirm { .. }
            | SchedulerOffer::LearningFollowup { .. },
            SchedulerOffer::LapseReturn { .. }
            | SchedulerOffer::Learning { .. }
            | SchedulerOffer::LearningConfirm { .. }
            | SchedulerOffer::LearningFollowup { .. },
        ) => a.offer.returning_ms().cmp(&b.offer.returning_ms()),
        (
            SchedulerOffer::Early { efficiency: x, .. },
            SchedulerOffer::Early { efficiency: y, .. },
        ) => y.total_cmp(x),
        // Soonest due first; a card that never comes due within the horizon comes last.
        (
            SchedulerOffer::EarlyGuessable { due_at_ms: x, .. },
            SchedulerOffer::EarlyGuessable { due_at_ms: y, .. },
        )
        | (
            SchedulerOffer::EarlyUnestimated { due_at_ms: x, .. },
            SchedulerOffer::EarlyUnestimated { due_at_ms: y, .. },
        ) => x.is_none().cmp(&y.is_none()).then_with(|| x.cmp(y)),
        // Two tiers: ordered by tier above. Listing the variants makes a new reason fail to compile until it has a ranking.
        (
            SchedulerOffer::LapseReturn { .. }
            | SchedulerOffer::Learning { .. }
            | SchedulerOffer::LearningConfirm { .. }
            | SchedulerOffer::LearningFollowup { .. }
            | SchedulerOffer::Due { .. }
            | SchedulerOffer::New { .. }
            | SchedulerOffer::Early { .. }
            | SchedulerOffer::EarlyGuessable { .. }
            | SchedulerOffer::EarlyUnestimated { .. },
            _,
        ) => Ordering::Equal,
    };
    a.offer
        .reason()
        .tier()
        .cmp(&b.offer.reason().tier())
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
