//! The usefulness indicator: whether studying now is worth it, as a level and the numbers behind it (design section 15, "The indicator"). Pure: the scheduler's survey for its own choice at a moment, the memory of the due cards on offer, the model, the settings, the expected answer seconds and the reference rate are all passed in.
//!
//! **Memory not lost.** For a card on offer as due: `U = κ(max(S, 1 day)) · c(1) / m`, in card-days per minute. `c(1)` is what reviewing the card now adds to its recall summed over the next day (`indicator_day`): the expected recall curve after a review now less the curve if it is not reviewed, integrated over 24 hours. The curve after a review is the mixture over the outcomes, the state after Again with probability `1 − R` and the state after Good with probability `R`, `R` its predicted recall now: every pass is taken as Good, a simplification that stage 0's measurements found moves the rankings and totals by under 1%. `κ(S) = (S / 2 days)^−0.27` turns one day's gain into what waiting a day costs, fitted against simulated one-day skips; S is floored at a day, as unfloored it inflates a card just seen about fourteen-fold. `m` is the card's expected minutes (`answer_time::AnswerSeconds::expected_minutes`). Cards returning (lapse returns, learners, confirmations, follow-ups) have no U: they count as minutes of memory-saving work only. Cards not on offer (held, inside their re-show gap, not due, new cards the intake holds back) count for nothing. A fitted model can rate a review now as leaving less recalled over the day than none (a negative `c(1)`, so a negative U): such a card is never urgent, and its cost of waiting counts as 0 (`indicator_due`, `indicator_cost_day`), while its own U is kept as it is.
//!
//! **The integral** is a composite 8-point Gauss–Legendre rule over panels that start at `INDICATOR_PANEL_FIRST_DAYS` and double in width up to the horizon (the last cut at it): 18 panels, 144 points, for a day. Recall after a failure falls steeply over the first minutes, which the short first panels resolve; a test holds it to a finer integration within 1e-6 card-days.
//!
//! **The reference rate** `U_ref` is the median over the collection's cards past their first day of U at the moment each falls below the recall threshold (`indicator_crossing`, no sooner than its re-show gap after its last review; cards that never fall below it within the model's horizon are left out); with fewer than `INDICATOR_REFERENCE_CARDS_MIN` such cards, or a median that is not positive (as at a threshold so high that a review when due mostly loses memory), it is unknown and the urgent rule is not applied. When the efficiency table for the model in use is ready and the collection has fewer than `INDICATOR_REFERENCE_COLLECTION_MIN` such cards, it is the same median over the table's grid states instead (`IndicatorReferenceKind::ModelGrid`), the typical card coming due under the model, for a collection too small to say; if the grid gives none, the collection's own stands. The urgent cut-off is `urgent_reference_multiple × U_ref`.
//!
//! **Efficiency** (`IndicatorEfficiency`), the model's estimate (`efficiency`), as the scheduler's survey estimated it: for every card on offer not yet due whose efficiency the survey estimated (`scheduler::SchedulerOffer::Early` and `EarlyGuessable`, the latter of the guessable kind, `guessable::guessable_kind`), its efficiency relative to a review at the threshold and its expected minutes. The survey's offers are the one source: a card not due is on offer exactly when it is out of its re-show gap with predicted recall below `scheduler::SCHEDULER_AHEAD_RECALL_MAX` (held cards, lapse returns and learners are never among them), and the survey estimates every such card when it is given an estimate; a card whose estimate cannot be taken has none and counts nowhere. Unknown ("estimating") until the table for the model and settings in use is ready, never known at a threshold the table does not support, and unknown while there is no reference minute. The reference minute is taken over the collection's cards with a memory, or, with fewer than `INDICATOR_REFERENCE_COLLECTION_MIN` of them, over the table's grid states when they give one (the kind is `IndicatorReferenceKind` again).
//!
//! **Early work** (`IndicatorEarly`): of the cards whose efficiency is estimated, those not of the guessable kind at or above each of the settings' three cut-offs (good, fair, low), in cards and expected minutes; the guessable kind at or above each is counted apart, as left out. Cards of the guessable kind never count towards a level; the scheduler offers them after every card whose efficiency is estimated.
//!
//! **Levels** (`indicator_level`), from the amounts in minutes: work now when at least `INDICATOR_URGENT_MINUTES_MIN` of due work is at or above the urgent cut-off, or memory-saving work exceeds the maximum; a good time when memory-saving work and early work at the good cut-off together, or the new cards the intake admits (`scheduler::SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES` each), reach the minimum in force. Below that, once efficiency is estimated: take it or leave it when memory-saving work and early work at the fair cut-off together reach it; time to burn when they do at the low cut-off; otherwise stop. Work reaches a minimum when it is more than none and at least the minimum. While efficiency is not estimated the three are not told apart (`IndicatorLevel::BelowGood`). The level is a reading only: what is on offer does not depend on it.
//!
//! **The reason** (`indicator_reason`): the level comes from a reason, which carries the numbers its rule read: which rule gave the level, what kept it from the one above, below a good time why new cards do not make one (`IndicatorNewIntake`), and whether counting the guessable kind would have given a higher level. It is worked out at each reading and never recorded.
//!
//! **Cards left unfinished** (`IndicatorUnfinished`): while cards in their first day are on offer or one is due back within the re-show gap, or a lapse return is on offer, the reading says so beside the level, whatever the level; they never take its place.
//!
//! **Two readings** (`IndicatorMinimum`): deciding whether to start, the minimum in force is the setting's, as sitting down costs something; while reviewing, there is none, as going on costs nothing. So while reviewing it is a good time as long as any due or returning card, any card not yet due at the good cut-off, or a new card that fits is on offer. Work now, and the cards left unfinished, are read the same way in both.

use std::collections::BTreeMap;

use crate::answer_time::AnswerSeconds;
use crate::deck_cost::DeckCost;
use crate::efficiency::{EfficiencyNotReady, EfficiencyReference, EfficiencyReferenceNone};
use crate::history::Grade;
use crate::model::{MODEL_DAY_MS, Model, ModelCrossing, ModelError, ModelState};
use crate::scheduler::{
    SchedulerIntakeState, SchedulerKind, SchedulerOffer, SchedulerReason, SchedulerSurvey,
    SchedulerTier, SchedulerWait, scheduler_minutes_ms,
};

/// **[measured]** in simulation (stage 0): the exponent of κ, fitted against simulated one-day skip costs to within 20%.
pub const INDICATOR_KAPPA_EXPONENT: f64 = -0.27;

/// The stability at which κ is 1.
pub const INDICATOR_KAPPA_SCALE_DAYS: f64 = 2.0;

/// The stability κ is floored at.
pub const INDICATOR_KAPPA_FLOOR_DAYS: f64 = 1.0;

/// What a review now is weighed over: the next day.
pub const INDICATOR_HORIZON_DAYS: f64 = 1.0;

/// The width of the integral's first panel (see the module documentation): under a second.
pub const INDICATOR_PANEL_FIRST_DAYS: f64 = 1e-5;

/// Fewer cards than this to take the reference rate over, and it is unknown.
pub const INDICATOR_REFERENCE_CARDS_MIN: usize = 30;

/// **[guess]** Fewer of the collection's cards than this to take the reference rate or the reference minute of efficiency over, and it is taken over the efficiency table's grid states instead, when the table is ready and they give one.
pub const INDICATOR_REFERENCE_COLLECTION_MIN: usize = 50;

/// At least this much urgent work, in minutes, makes it time to work now.
pub const INDICATOR_URGENT_MINUTES_MIN: f64 = 1.0;

/// At most this many of the cards carrying half of the cost of waiting are listed.
pub const INDICATOR_HALF_LISTED_MAX: usize = 20;

/// A due card on offer that has been due for more than this many days puts the cost of the backlog on predictions further ahead than the history can confirm (`Indicator::caveat_long_range`).
pub const INDICATOR_LONG_RANGE_DUE_DAYS: i64 = 7;

/// The days a deck's recent intake is counted over.
pub const INDICATOR_DECK_RATE_DAYS: i64 = 7;

/// The nodes on [−1, 1] and weights of 8-point Gauss–Legendre quadrature, the positive half (the rule is symmetric).
const GAUSS_LEGENDRE_8: [(f64, f64); 4] = [
    (0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (0.796_666_477_413_626_7, 0.222_381_034_453_374_5),
    (0.960_289_856_497_536_3, 0.101_228_536_290_376_3),
];

/// κ: what one day's gain from a review is worth as the cost of waiting a day, by the card's stability in days, floored at `INDICATOR_KAPPA_FLOOR_DAYS`.
pub fn indicator_kappa(stability_days: f64) -> f64 {
    (stability_days.max(INDICATOR_KAPPA_FLOOR_DAYS) / INDICATOR_KAPPA_SCALE_DAYS)
        .powf(INDICATOR_KAPPA_EXPONENT)
}

/// `f` integrated over `[0, len_days]` by the composite rule of the module documentation; 0 for a length of 0 or less.
pub fn indicator_integrate(f: impl Fn(f64) -> f64, len_days: f64) -> f64 {
    if len_days <= 0.0 {
        return 0.0;
    }
    let mut total = 0.0;
    let (mut start, mut end) = (0.0, INDICATOR_PANEL_FIRST_DAYS.min(len_days));
    loop {
        let (middle, half) = ((start + end) / 2.0, (end - start) / 2.0);
        for (node, weight) in GAUSS_LEGENDRE_8 {
            total += weight * half * (f(middle - half * node) + f(middle + half * node));
        }
        if end >= len_days {
            return total;
        }
        start = end;
        end = (end * 2.0).min(len_days);
    }
}

/// What reviewing a card now is worth over the next day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorDay {
    /// Predicted recall now.
    pub recall: f64,
    /// `c(1)`: card-days of recall a review now adds over the next day.
    pub gain_card_days: f64,
    /// `κ · c(1)`: card-days lost by waiting a day instead.
    pub cost_card_days: f64,
}

fn recall_at(model: &Model, state: &ModelState, elapsed_ms: u64, days: f64) -> f64 {
    let offset_ms = (days * MODEL_DAY_MS as f64).round() as u64;
    f64::from(model.recall(state, elapsed_ms.saturating_add(offset_ms)))
}

/// `c(1)` and the cost of waiting a day, for a card in `state` reviewed `elapsed_ms` after its last review (see the module documentation).
pub fn indicator_day(
    model: &Model,
    state: &ModelState,
    elapsed_ms: u64,
) -> Result<IndicatorDay, ModelError> {
    let recall = f64::from(model.recall(state, elapsed_ms));
    let again = model.state_after(state, elapsed_ms, Grade::Again)?;
    let good = model.state_after(state, elapsed_ms, Grade::Good)?;
    let gain_card_days = indicator_integrate(
        |days| {
            (1.0 - recall) * recall_at(model, &again, 0, days)
                + recall * recall_at(model, &good, 0, days)
                - recall_at(model, state, elapsed_ms, days)
        },
        INDICATOR_HORIZON_DAYS,
    );
    Ok(IndicatorDay {
        recall,
        gain_card_days,
        cost_card_days: indicator_kappa(f64::from(state.stability())) * gain_card_days,
    })
}

/// A card at the moment it comes due: what a review then would be worth (its rate is `cost / expected minutes`, which `indicator_reference` works out under the answer seconds in force).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorCrossing {
    pub at_ms: i64,
    pub day: IndicatorDay,
}

/// A card's value at the moment it falls below the threshold (`crossing`, from `last_review_ms`), or at the end of its re-show gap if that is later; None if it never falls below it within the model's horizon.
pub fn indicator_crossing(
    model: &Model,
    state: &ModelState,
    last_review_ms: i64,
    crossing: ModelCrossing,
    reshow_gap_ms: i64,
) -> Result<Option<IndicatorCrossing>, ModelError> {
    let Some(crossing_ms) = crossing.moment_ms(last_review_ms) else {
        return Ok(None);
    };
    let at_ms = crossing_ms.max(last_review_ms.saturating_add(reshow_gap_ms));
    let elapsed_ms = at_ms.abs_diff(last_review_ms);
    Ok(Some(IndicatorCrossing {
        at_ms,
        day: indicator_day(model, state, elapsed_ms)?,
    }))
}

/// What a reference (the reference rate, or the reference minute of efficiency) was taken over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorReferenceKind {
    /// The collection's cards: for the reference rate those past their first day that come due, for the reference minute those with a memory.
    Collection,
    /// The efficiency table's grid states, as the collection had only `collection_cards` to take it over (fewer than `INDICATOR_REFERENCE_COLLECTION_MIN`).
    ModelGrid { collection_cards: usize },
}

/// Why there is no reference rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndicatorReferenceUnknown {
    /// Fewer than `INDICATOR_REFERENCE_CARDS_MIN` to take it over.
    TooFew,
    /// The median is this, not a positive number: a cut-off from it would make every due card urgent.
    NotPositive { median: f64 },
}

/// The reference rate, card-days per minute, or why there is none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndicatorReference {
    /// The median over `cards` cards, or grid states, as `kind` says.
    Known {
        u_ref: f64,
        cards: usize,
        kind: IndicatorReferenceKind,
    },
    /// None over `cards` cards, or grid states, as `kind` says: why.
    Unknown {
        cards: usize,
        kind: IndicatorReferenceKind,
        why: IndicatorReferenceUnknown,
    },
}

impl IndicatorReference {
    pub fn u_ref(&self) -> Option<f64> {
        match *self {
            IndicatorReference::Known { u_ref, .. } => Some(u_ref),
            IndicatorReference::Unknown { .. } => None,
        }
    }
}

/// The median of the rates at the crossings given, under `answer`, taken over what `kind` says.
pub fn indicator_reference<'a>(
    crossings: impl IntoIterator<Item = &'a IndicatorCrossing>,
    answer: &AnswerSeconds,
    kind: IndicatorReferenceKind,
) -> IndicatorReference {
    let mut rates: Vec<f64> = crossings
        .into_iter()
        .map(|crossing| crossing.day.cost_card_days / answer.expected_minutes(crossing.day.recall))
        .collect();
    let cards = rates.len();
    if cards < INDICATOR_REFERENCE_CARDS_MIN {
        return IndicatorReference::Unknown {
            cards,
            kind,
            why: IndicatorReferenceUnknown::TooFew,
        };
    }
    rates.sort_by(f64::total_cmp);
    let upper = rates[cards / 2];
    let median = if cards % 2 == 1 {
        upper
    } else {
        (rates[cards / 2 - 1] + upper) / 2.0
    };
    if !(median > 0.0 && median.is_finite()) {
        return IndicatorReference::Unknown {
            cards,
            kind,
            why: IndicatorReferenceUnknown::NotPositive { median },
        };
    }
    IndicatorReference::Known {
        u_ref: median,
        cards,
        kind,
    }
}

/// The level of usefulness. The owner's five, and, while efficiency is not estimated, one for the three lowest not told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorLevel {
    /// 5: "You should absolutely work right now".
    WorkNow,
    /// 4: "This is a good time to work".
    GoodTime,
    /// 3: "Take it or leave it".
    TakeItOrLeaveIt,
    /// 2: "If you have time to burn".
    TimeToBurn,
    /// 1: "Seriously, stop".
    Stop,
    /// Below a good time; which of 3 to 1 needs the efficiency estimate.
    BelowGood,
}

impl IndicatorLevel {
    /// A good time or better.
    pub fn good_or_better(self) -> bool {
        matches!(self, IndicatorLevel::WorkNow | IndicatorLevel::GoodTime)
    }

    /// The owner's number for it, 5 to 1; None for the three lowest not told apart.
    pub fn number(self) -> Option<u8> {
        match self {
            IndicatorLevel::WorkNow => Some(5),
            IndicatorLevel::GoodTime => Some(4),
            IndicatorLevel::TakeItOrLeaveIt => Some(3),
            IndicatorLevel::TimeToBurn => Some(2),
            IndicatorLevel::Stop => Some(1),
            IndicatorLevel::BelowGood => None,
        }
    }
}

/// Cards not due of one kind at or above an efficiency cut-off, and their expected minutes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorBand {
    pub cutoff: f64,
    pub cards: usize,
    pub minutes: f64,
}

/// The early work a level is read off (see the module documentation): cards not of the guessable kind at each cut-off, and those of the guessable kind at each, left out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorEarly {
    pub good: IndicatorBand,
    pub fair: IndicatorBand,
    pub low: IndicatorBand,
    /// Of the guessable kind at the low cut-off.
    pub guessable: IndicatorBand,
    pub guessable_good: IndicatorBand,
    pub guessable_fair: IndicatorBand,
}

/// The amounts a level is read off, in minutes, and the state of the intake, which says why no new card fits when none does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorAmounts {
    pub memory_saving_minutes: f64,
    pub urgent_minutes: f64,
    /// Whether urgency could be judged (the reference rate is known); while it cannot, `urgent_minutes` is 0.
    pub urgent_judged: bool,
    pub new_fit_minutes: f64,
    /// None while efficiency is not estimated.
    pub early: Option<IndicatorEarly>,
    pub new_intake: IndicatorNewIntake,
}

/// Where the intake stands for new cards (`scheduler::SchedulerIntakeState`), in the order it is told: no new card unseen on offer or waiting for the intake; a target of 0; the cheapest new card's first day more than the whole target; the day's target used; or new cards admitted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndicatorNewIntake {
    NoneUnseen,
    TargetZero,
    /// The cheapest new card out of its re-show gap costs `first_day_minutes` on its first day, more than the whole target of `target_minutes`: none comes by itself however long the wait.
    TooDear {
        first_day_minutes: f64,
        target_minutes: f64,
    },
    /// New cards again at `admits_at_ms` if no more study comes; None when the target leaves no room for one even then.
    TargetUsed {
        admits_at_ms: Option<i64>,
    },
    Admitted,
}

/// The settings the indicator reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorSettings {
    pub amount_min_minutes: f64,
    pub amount_max_minutes: f64,
    pub urgent_reference_multiple: f64,
    pub reshow_gap_ms: i64,
    /// The efficiency cut-offs, good above fair above low.
    pub efficiency_good: f64,
    pub efficiency_fair: f64,
    pub efficiency_low: f64,
}

/// Which minimum amount of work a reading holds the levels below work now to (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorMinimum {
    /// The setting's (`IndicatorSettings::amount_min_minutes`): the reading for deciding whether to start.
    Setting,
    /// None: the reading while reviewing, where going on costs nothing.
    Zero,
}

impl IndicatorMinimum {
    /// The minimum in force, in minutes, for the setting's `amount_min_minutes`.
    pub fn minutes(self, amount_min_minutes: f64) -> f64 {
        match self {
            IndicatorMinimum::Setting => amount_min_minutes,
            IndicatorMinimum::Zero => 0.0,
        }
    }
}

/// Due work and early work at a cut-off against the minimum in force: the sum a level's rule reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorReasonSum {
    pub due_minutes: f64,
    /// The cut-off the early work is counted at; while efficiency is not estimated there is no early work, and `early_minutes` is 0.
    pub cutoff: f64,
    pub early_minutes: f64,
    /// `due_minutes + early_minutes`, as the rule adds them.
    pub total_minutes: f64,
}

impl IndicatorReasonSum {
    fn of(due_minutes: f64, cutoff: f64, early_minutes: f64) -> IndicatorReasonSum {
        IndicatorReasonSum {
            due_minutes,
            cutoff,
            early_minutes,
            total_minutes: due_minutes + early_minutes,
        }
    }
}

/// Why new cards do not make a good time, below one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndicatorReasonNew {
    /// No new card unseen is on offer (none is left, or each is inside its re-show gap) or waits for the intake.
    NoneUnseen,
    TargetZero,
    /// As `IndicatorNewIntake::TooDear` says.
    TooDear {
        first_day_minutes: f64,
        target_minutes: f64,
    },
    /// The day's target is used, as `IndicatorNewIntake::TargetUsed` says.
    TargetUsed {
        admits_at_ms: Option<i64>,
    },
    /// The intake admits new cards, but those that fit (`minutes`, perhaps none) do not reach the minimum in force.
    Short {
        minutes: f64,
    },
}

/// Early work of the guessable kind left out at the cut-off a reason below a good time says fell short (`minutes`), and the level counting the guessable kind would give, when higher (`raise`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorReasonGuessable {
    pub minutes: f64,
    pub raise: Option<IndicatorReasonRaise>,
}

/// The level counting the guessable kind would give, the cut-off it would be reached at, and the guessable minutes there: at or above the cut-off that fell short, so among `IndicatorReasonGuessable::minutes`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorReasonRaise {
    pub level: IndicatorLevel,
    pub cutoff: f64,
    pub minutes: f64,
}

/// Why the level is what it is and not the one above, with the numbers the rule read (see the module documentation). The level is `IndicatorReason::level`. Below a good time each case says why new cards do not make one; the sums at the cut-offs above the one carrying the level are not repeated, as each band holds the ones above it, so a sum short at one cut-off is short at every cut-off above it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndicatorReason {
    /// At least `urgent_minutes_min` of urgent work (`urgent`), more due work than the maximum (`over_maximum`), or both.
    WorkNow {
        urgent: bool,
        urgent_minutes: f64,
        urgent_minutes_min: f64,
        over_maximum: bool,
        due_minutes: f64,
        maximum_minutes: f64,
    },
    /// Due work and early work at the good cut-off reach the minimum in force (`due`, when they do), or the new cards that fit do (`new_minutes`, when they do), or both. Not work now: `urgent_minutes` under `urgent_minutes_min` (or urgency not judged, as `urgent_judged` says), and `due_minutes` not over `maximum_minutes`.
    GoodTime {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        due: Option<IndicatorReasonSum>,
        new_minutes: Option<f64>,
        urgent_judged: bool,
        urgent_minutes: f64,
        urgent_minutes_min: f64,
        due_minutes: f64,
        maximum_minutes: f64,
    },
    /// `reached` at the fair cut-off reaches the minimum; `short` at the good one does not. `guessable`: the guessable kind left out at `short`'s cut-off, when there is any.
    TakeItOrLeaveIt {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        reached: IndicatorReasonSum,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
        guessable: Option<IndicatorReasonGuessable>,
    },
    /// `reached` at the low cut-off reaches the minimum; `short` at the fair one does not.
    TimeToBurn {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        reached: IndicatorReasonSum,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
        guessable: Option<IndicatorReasonGuessable>,
    },
    /// `short` at the low cut-off does not reach the minimum.
    Stop {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
        guessable: Option<IndicatorReasonGuessable>,
    },
    /// Due work alone (`short`, with no early work) does not reach the minimum, and with no efficiency estimate the three levels below a good time are not told apart.
    BelowGood {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
    },
}

impl IndicatorReason {
    pub fn level(&self) -> IndicatorLevel {
        match self {
            IndicatorReason::WorkNow { .. } => IndicatorLevel::WorkNow,
            IndicatorReason::GoodTime { .. } => IndicatorLevel::GoodTime,
            IndicatorReason::TakeItOrLeaveIt { .. } => IndicatorLevel::TakeItOrLeaveIt,
            IndicatorReason::TimeToBurn { .. } => IndicatorLevel::TimeToBurn,
            IndicatorReason::Stop { .. } => IndicatorLevel::Stop,
            IndicatorReason::BelowGood { .. } => IndicatorLevel::BelowGood,
        }
    }
}

/// The level by the owner's rule under `minimum` (see the module documentation); urgent work counts only when the reference rate is known, which the caller has seen to in `amounts.urgent_minutes`.
pub fn indicator_level(
    amounts: &IndicatorAmounts,
    settings: &IndicatorSettings,
    minimum: IndicatorMinimum,
) -> IndicatorLevel {
    indicator_reason(amounts, settings, minimum).level()
}

/// Why the level by the owner's rule under `minimum` is what it is (see `indicator_level`). Below a good time, the guessable kind left out at the cut-off that fell short is said too, with the level counting it at each cut-off would give, when higher.
pub fn indicator_reason(
    amounts: &IndicatorAmounts,
    settings: &IndicatorSettings,
    minimum: IndicatorMinimum,
) -> IndicatorReason {
    let mut reason = indicator_reason_rule(amounts, settings, minimum);
    let Some(early) = amounts.early else {
        return reason;
    };
    let counted = |band: IndicatorBand, guessable: IndicatorBand| IndicatorBand {
        cutoff: band.cutoff,
        cards: band.cards + guessable.cards,
        minutes: band.minutes + guessable.minutes,
    };
    let none = |band: IndicatorBand| IndicatorBand {
        cutoff: band.cutoff,
        cards: 0,
        minutes: 0.0,
    };
    let with_guessable = IndicatorAmounts {
        early: Some(IndicatorEarly {
            good: counted(early.good, early.guessable_good),
            fair: counted(early.fair, early.guessable_fair),
            low: counted(early.low, early.guessable),
            guessable: none(early.guessable),
            guessable_good: none(early.guessable_good),
            guessable_fair: none(early.guessable_fair),
        }),
        ..*amounts
    };
    let level = indicator_reason_rule(&with_guessable, settings, minimum).level();
    let raise = (level.number() > reason.level().number()).then(|| {
        let band = match level {
            IndicatorLevel::GoodTime => early.guessable_good,
            IndicatorLevel::TakeItOrLeaveIt => early.guessable_fair,
            IndicatorLevel::TimeToBurn => early.guessable,
            IndicatorLevel::WorkNow | IndicatorLevel::Stop | IndicatorLevel::BelowGood => {
                unreachable!("the guessable kind counts only as early work, which reaches 2 to 4")
            }
        };
        IndicatorReasonRaise {
            level,
            cutoff: band.cutoff,
            minutes: band.minutes,
        }
    });
    let (guessable, short) = match &mut reason {
        IndicatorReason::TakeItOrLeaveIt { guessable, .. } => (guessable, early.guessable_good),
        IndicatorReason::TimeToBurn { guessable, .. } => (guessable, early.guessable_fair),
        IndicatorReason::Stop { guessable, .. } => (guessable, early.guessable),
        IndicatorReason::WorkNow { .. }
        | IndicatorReason::GoodTime { .. }
        | IndicatorReason::BelowGood { .. } => return reason,
    };
    *guessable = (short.minutes > 0.0).then_some(IndicatorReasonGuessable {
        minutes: short.minutes,
        raise,
    });
    reason
}

/// The owner's rule, with no word on the guessable kind.
fn indicator_reason_rule(
    amounts: &IndicatorAmounts,
    settings: &IndicatorSettings,
    minimum: IndicatorMinimum,
) -> IndicatorReason {
    let minimum_minutes = minimum.minutes(settings.amount_min_minutes);
    // More than none as well: against no minimum, no work at all would otherwise reach it.
    let reach = |minutes: f64| minutes > 0.0 && minutes >= minimum_minutes;
    let due_minutes = amounts.memory_saving_minutes;
    let urgent = amounts.urgent_minutes >= INDICATOR_URGENT_MINUTES_MIN;
    let over_maximum = due_minutes > settings.amount_max_minutes;
    if urgent || over_maximum {
        return IndicatorReason::WorkNow {
            urgent,
            urgent_minutes: amounts.urgent_minutes,
            urgent_minutes_min: INDICATOR_URGENT_MINUTES_MIN,
            over_maximum,
            due_minutes,
            maximum_minutes: settings.amount_max_minutes,
        };
    }
    // The cut-off from the band, as at the fair and low cut-offs, while there is one; the setting's otherwise, with no early work.
    let good = match amounts.early {
        Some(early) => IndicatorReasonSum::of(due_minutes, early.good.cutoff, early.good.minutes),
        None => IndicatorReasonSum::of(due_minutes, settings.efficiency_good, 0.0),
    };
    let due_reaches = reach(good.total_minutes);
    let new_reaches = reach(amounts.new_fit_minutes);
    if due_reaches || new_reaches {
        return IndicatorReason::GoodTime {
            minimum,
            minimum_minutes,
            due: due_reaches.then_some(good),
            new_minutes: new_reaches.then_some(amounts.new_fit_minutes),
            urgent_judged: amounts.urgent_judged,
            urgent_minutes: amounts.urgent_minutes,
            urgent_minutes_min: INDICATOR_URGENT_MINUTES_MIN,
            due_minutes,
            maximum_minutes: settings.amount_max_minutes,
        };
    }
    // New cards that fit are short of the minimum whatever the intake is said to be; the reading admits none without them.
    let new = match amounts.new_intake {
        _ if amounts.new_fit_minutes > 0.0 => IndicatorReasonNew::Short {
            minutes: amounts.new_fit_minutes,
        },
        IndicatorNewIntake::Admitted => IndicatorReasonNew::Short { minutes: 0.0 },
        IndicatorNewIntake::NoneUnseen => IndicatorReasonNew::NoneUnseen,
        IndicatorNewIntake::TargetZero => IndicatorReasonNew::TargetZero,
        IndicatorNewIntake::TooDear {
            first_day_minutes,
            target_minutes,
        } => IndicatorReasonNew::TooDear {
            first_day_minutes,
            target_minutes,
        },
        IndicatorNewIntake::TargetUsed { admits_at_ms } => {
            IndicatorReasonNew::TargetUsed { admits_at_ms }
        }
    };
    let Some(early) = amounts.early else {
        return IndicatorReason::BelowGood {
            minimum,
            minimum_minutes,
            short: good,
            new,
        };
    };
    let fair = IndicatorReasonSum::of(due_minutes, early.fair.cutoff, early.fair.minutes);
    let low = IndicatorReasonSum::of(due_minutes, early.low.cutoff, early.low.minutes);
    if reach(fair.total_minutes) {
        IndicatorReason::TakeItOrLeaveIt {
            minimum,
            minimum_minutes,
            reached: fair,
            short: good,
            new,
            guessable: None,
        }
    } else if reach(low.total_minutes) {
        IndicatorReason::TimeToBurn {
            minimum,
            minimum_minutes,
            reached: low,
            short: fair,
            new,
            guessable: None,
        }
    } else {
        IndicatorReason::Stop {
            minimum,
            minimum_minutes,
            short: low,
            new,
            guessable: None,
        }
    }
}

/// A card's memory, for the due cards on offer.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorMemory {
    pub card_id: String,
    pub state: ModelState,
    pub last_review_ms: i64,
    /// When it fell below the recall threshold (`model::ModelCrossing::moment_ms`).
    pub due_since_ms: i64,
}

/// A deck handed over with cards not yet seen.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorDeckIntake {
    pub deck_id: i64,
    pub name: String,
    /// Eligible cards with no open learning run.
    pub unseen: usize,
    /// Eligible cards whose open learning run began in the last `INDICATOR_DECK_RATE_DAYS` days.
    pub introduced_recent: usize,
    /// What a new card of the deck costs on its first day (`deck_cost`).
    pub first_day: DeckCost,
    /// Its new cards out of their re-show gap, and what the intake charges for one's first day under its rule (`scheduler::SchedulerIntakeCost`).
    pub new_free: usize,
    pub charged_ms: i64,
}

/// Why a deck's new cards out of their re-show gap do not come by themselves while the intake is open for some (`IndicatorDeck::held`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndicatorDeckHeld {
    /// Its first day costs more than the `room_minutes` the target leaves now.
    Room {
        first_day_minutes: f64,
        room_minutes: f64,
    },
    /// Its first day costs more than the whole target: only a new card asked for comes.
    Target {
        first_day_minutes: f64,
        target_minutes: f64,
    },
}

/// What the efficiency estimate is read from.
#[derive(Clone, Copy, Debug)]
pub enum IndicatorEfficiencyInput<'a> {
    /// The table for the model and settings in use is not ready: why.
    NotReady(&'a EfficiencyNotReady),
    /// The table is ready, with `grid_states` grid states, but what `kind` says gives no reference minute: why.
    Unreferenced {
        grid_states: usize,
        kind: IndicatorReferenceKind,
        reason: EfficiencyReferenceNone,
    },
    /// The table is ready, with `grid_states` grid states, and the survey was given the estimate with `reference` (taken over what `reference_kind` says).
    Ready {
        grid_states: usize,
        reference: EfficiencyReference,
        reference_kind: IndicatorReferenceKind,
    },
}

/// Everything the indicator is read from.
#[derive(Clone, Copy, Debug)]
pub struct IndicatorInput<'a> {
    /// For the scheduler's own choice.
    pub survey: &'a SchedulerSurvey,
    pub model: &'a Model,
    /// The memory of every card on offer as due, at least; others are ignored.
    pub memories: &'a [IndicatorMemory],
    pub settings: IndicatorSettings,
    pub answer: AnswerSeconds,
    pub reference: IndicatorReference,
    pub decks: &'a [IndicatorDeckIntake],
    pub efficiency: IndicatorEfficiencyInput<'a>,
    /// The reading's.
    pub minimum: IndicatorMinimum,
}

/// Cards left unfinished, shown beside the level: lapse returns on offer, with their expected minutes, and cards in their first day and not held (`scheduler::SchedulerIntakeState::learning_active_cards`), on offer or waiting, with what their first days still cost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorUnfinished {
    /// Lapse returns on offer: failed earlier and due back.
    pub returns_cards: usize,
    /// Their expected minutes at the answer times.
    pub returns_minutes: f64,
    /// Cards in their first day and not held, whether on offer or waiting.
    pub first_day_cards: usize,
    /// What their first days still cost (`scheduler::scheduler_first_day_rest_minutes`).
    pub first_day_minutes: f64,
}

impl IndicatorUnfinished {
    pub fn cards(&self) -> usize {
        self.returns_cards + self.first_day_cards
    }

    pub fn minutes(&self) -> f64 {
        self.returns_minutes + self.first_day_minutes
    }
}

/// Returning cards not yet on offer: lapse returns, re-shows and confirmations waiting (not cards held after their confirmation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorReturning {
    pub cards: usize,
    pub first_at_ms: i64,
}

/// A due card on offer, with what reviewing it now is worth.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorDue {
    pub card_id: String,
    pub minutes: f64,
    pub day: IndicatorDay,
    /// Card-days per minute; negative when a review now would leave less recalled over the day than none.
    pub u: f64,
    /// At or above the urgent cut-off, when there is one, and with a positive gain.
    pub urgent: bool,
}

/// A due card on offer worked out: its rate, and whether it is urgent. A card whose review now gains nothing or loses memory is never urgent, whatever the cut-off.
pub fn indicator_due(
    card_id: &str,
    minutes: f64,
    day: IndicatorDay,
    urgent_cutoff: Option<f64>,
) -> IndicatorDue {
    let u = day.cost_card_days / minutes;
    IndicatorDue {
        card_id: card_id.to_string(),
        minutes,
        day,
        u,
        urgent: day.gain_card_days > 0.0 && urgent_cutoff.is_some_and(|cutoff| u >= cutoff),
    }
}

/// What waiting a day costs over the due cards: each card's cost counted at 0 or more, as a review that would lose memory is no reason to work now and waiting on it costs nothing.
pub fn indicator_cost_day(due: &[IndicatorDue]) -> f64 {
    // Folded from 0, not summed: an empty float sum is -0.
    due.iter()
        .fold(0.0, |sum, due| sum + due.day.cost_card_days.max(0.0))
}

/// The fewest cards carrying at least half the cost of waiting a day.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorHalf {
    pub cards: usize,
    /// The first `INDICATOR_HALF_LISTED_MAX` of them, costliest first, ties by card id.
    pub card_ids: Vec<String>,
}

/// A deck's unseen cards and how long they last at the recent rate.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorDeck {
    pub deck_id: i64,
    pub name: String,
    pub cards_left: usize,
    pub introduced_recent: usize,
    /// None when none were introduced in the last `INDICATOR_DECK_RATE_DAYS` days.
    pub days_left: Option<f64>,
    /// What a new card of the deck costs on its first day (`deck_cost`).
    pub first_day: DeckCost,
    /// Why its new cards out of their re-show gap do not come by themselves, when that is their own first day's cost: more than the whole target, or, with some room left, more than that room. None with no such card, a target of 0, or no room left at all (the reading's reason says the target is used).
    pub held: Option<IndicatorDeckHeld>,
}

/// A card not due whose efficiency is estimated.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorNotDue {
    pub card_id: String,
    pub predicted_recall: f32,
    pub minutes: f64,
    /// Relative to a review at the threshold (`efficiency::efficiency_of`); None when its slope cannot be taken.
    pub efficiency: Option<f64>,
    /// Of the guessable kind (`guessable::guessable_kind`): it keeps its efficiency, but it counts towards no level, as an early review of it teaches little.
    pub guessable: bool,
}

/// The efficiency of work not due, estimated.
#[derive(Clone, Debug, PartialEq)]
pub struct IndicatorEfficient {
    /// The reference minute, and what it was taken over.
    pub reference: EfficiencyReference,
    pub reference_kind: IndicatorReferenceKind,
    pub grid_states: usize,
    /// Every card on offer not yet due whose efficiency is estimated, by card id.
    pub cards: Vec<IndicatorNotDue>,
}

impl IndicatorEfficient {
    /// The cards at or above `cutoff` efficiency of the guessable kind if `guessable`, of the other kind if not, and their minutes.
    pub fn band(&self, cutoff: f64, guessable: bool) -> IndicatorBand {
        let cards: Vec<&IndicatorNotDue> = self
            .cards
            .iter()
            .filter(|card| card.guessable == guessable)
            .filter(|card| {
                card.efficiency
                    .is_some_and(|efficiency| efficiency >= cutoff)
            })
            .collect();
        IndicatorBand {
            cutoff,
            cards: cards.len(),
            // Folded from 0, not summed: an empty float sum is -0.
            minutes: cards.iter().fold(0.0, |sum, card| sum + card.minutes),
        }
    }

    /// The early work at the settings' cut-offs.
    pub fn early(&self, settings: &IndicatorSettings) -> IndicatorEarly {
        IndicatorEarly {
            good: self.band(settings.efficiency_good, false),
            fair: self.band(settings.efficiency_fair, false),
            low: self.band(settings.efficiency_low, false),
            guessable: self.band(settings.efficiency_low, true),
            guessable_good: self.band(settings.efficiency_good, true),
            guessable_fair: self.band(settings.efficiency_fair, true),
        }
    }

    pub fn card(&self, card_id: &str) -> Option<&IndicatorNotDue> {
        self.cards.iter().find(|card| card.card_id == card_id)
    }
}

/// What is known of the efficiency of work not due.
#[derive(Clone, Debug, PartialEq)]
pub enum IndicatorEfficiency {
    /// Not estimated: the table for the model and settings in use is not ready, and why.
    NotReady(EfficiencyNotReady),
    /// The table is ready, with `grid_states` grid states, but what `kind` says gives no reference minute: why.
    Unreferenced {
        grid_states: usize,
        kind: IndicatorReferenceKind,
        reason: EfficiencyReferenceNone,
    },
    Ready(IndicatorEfficient),
}

/// The indicator's reading at a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Indicator {
    pub now_ms: i64,
    /// `reason.level()`.
    pub level: IndicatorLevel,
    /// Why the level is what it is and not the one above.
    pub reason: IndicatorReason,
    /// Shown beside whatever level applies.
    pub unfinished: Option<IndicatorUnfinished>,
    /// Shown beside whatever level applies.
    pub returning_soon: Option<IndicatorReturning>,
    pub amounts: IndicatorAmounts,
    /// The cards on offer for the scheduler's own choice that are due, returning or new.
    pub on_offer_cards: usize,
    /// The cards on offer for the scheduler's own choice that are not yet due (`scheduler::SchedulerReason::not_due`).
    pub not_due_cards: usize,
    /// Due cards and returning cards on offer.
    pub memory_saving_cards: usize,
    pub urgent_cards: usize,
    /// The setting's minimum, whatever the reading applied.
    pub amount_min_minutes: f64,
    pub amount_max_minutes: f64,
    /// The minimum the reading applied (`Indicator::minimum_minutes`).
    pub minimum: IndicatorMinimum,
    pub reference: IndicatorReference,
    /// The setting the urgent cut-off is a multiple of the reference by (`Indicator::urgent_cutoff`).
    pub urgent_reference_multiple: f64,
    /// New cards the intake admits now, as `amounts.new_fit_minutes` counts them.
    pub new_fit_cards: usize,
    pub efficiency: IndicatorEfficiency,
    /// Card-days lost by waiting one more day: the due cards on offer (`indicator_cost_day`).
    pub cost_day_card_days: f64,
    /// What is held, in cards' worth: the predicted recall now summed over every card with a memory (an expected count of cards recalled, not card-days).
    pub holdings_cards: f64,
    pub cost_half: IndicatorHalf,
    /// The earliest moment a reviewed card not on offer now comes on offer, due or not; None if never.
    pub next_on_offer_ms: Option<i64>,
    pub intake: SchedulerIntakeState,
    /// The decks with cards not yet seen, by deck id.
    pub decks: Vec<IndicatorDeck>,
    /// Every deck with eligible cards, those with none left unseen included, by deck id.
    pub decks_all: Vec<IndicatorDeck>,
    pub answer: AnswerSeconds,
    /// Every due card on offer, in offer order.
    pub due: Vec<IndicatorDue>,
    /// A due card on offer has been due for more than `INDICATOR_LONG_RANGE_DUE_DAYS`: the cost of the backlog rests on predictions further ahead than the history can confirm, which the display says.
    pub caveat_long_range: bool,
}

/// The rate at or above which a due card is urgent, for a reference rate `u_ref` and the setting's multiple of it.
pub fn indicator_urgent_cutoff(u_ref: f64, multiple: f64) -> f64 {
    multiple * u_ref
}

impl Indicator {
    /// The rate at or above which a due card was urgent; None when the reference was unknown.
    pub fn urgent_cutoff(&self) -> Option<f64> {
        self.reference
            .u_ref()
            .map(|u_ref| indicator_urgent_cutoff(u_ref, self.urgent_reference_multiple))
    }

    /// The cost of waiting a day as a share of what is held; None when nothing is.
    pub fn cost_day_share(&self) -> Option<f64> {
        (self.holdings_cards > 0.0).then(|| self.cost_day_card_days / self.holdings_cards)
    }

    /// The minimum in force for the reading's levels, in minutes: the setting's, or none while reviewing.
    pub fn minimum_minutes(&self) -> f64 {
        self.minimum.minutes(self.amount_min_minutes)
    }

    /// The efficiency estimate, when there is one.
    pub fn efficient(&self) -> Option<&IndicatorEfficient> {
        match &self.efficiency {
            IndicatorEfficiency::Ready(efficient) => Some(efficient),
            IndicatorEfficiency::NotReady(_) | IndicatorEfficiency::Unreferenced { .. } => None,
        }
    }

    pub fn due_of(&self, card_id: &str) -> Option<&IndicatorDue> {
        self.due.iter().find(|due| due.card_id == card_id)
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum IndicatorError {
    #[error("internal error: card {card_id} is on offer as due with no memory given")]
    MemoryMissing { card_id: String },
    #[error("internal error: card {card_id}'s next state: {error}")]
    Model { card_id: String, error: ModelError },
}

/// The indicator's reading (see the module documentation).
pub fn indicator_read(input: &IndicatorInput) -> Result<Indicator, IndicatorError> {
    let survey = input.survey;
    let now_ms = survey.now_ms;
    let memories: BTreeMap<&str, &IndicatorMemory> = input
        .memories
        .iter()
        .map(|memory| (memory.card_id.as_str(), memory))
        .collect();
    let urgent_cutoff = input
        .reference
        .u_ref()
        .map(|u_ref| indicator_urgent_cutoff(u_ref, input.settings.urgent_reference_multiple));
    let mut due = Vec::new();
    let (mut memory_saving_minutes, mut memory_saving_cards) = (0.0, 0);
    let (mut urgent_minutes, mut urgent_cards) = (0.0, 0);
    let mut holdings_cards = 0.0;
    let mut caveat_long_range = false;
    let (mut returns_cards, mut returns_minutes) = (0, 0.0);
    for offered in &survey.offered {
        let Some(recall) = offered.offer.predicted_recall() else {
            continue;
        };
        holdings_cards += f64::from(recall);
        let minutes = input.answer.expected_minutes(f64::from(recall));
        match offered.offer.reason().tier() {
            SchedulerTier::Returning => {
                if offered.offer.reason() == SchedulerReason::LapseReturn {
                    returns_cards += 1;
                    returns_minutes += minutes;
                }
            }
            SchedulerTier::Due => {
                let memory = memories.get(offered.card_id.as_str()).ok_or_else(|| {
                    IndicatorError::MemoryMissing {
                        card_id: offered.card_id.clone(),
                    }
                })?;
                // A review after now counts as just made, as the scheduler counts it.
                let elapsed_ms =
                    u64::try_from(now_ms.saturating_sub(memory.last_review_ms)).unwrap_or(0);
                let day =
                    indicator_day(input.model, &memory.state, elapsed_ms).map_err(|error| {
                        IndicatorError::Model {
                            card_id: offered.card_id.clone(),
                            error,
                        }
                    })?;
                let worked = indicator_due(&offered.card_id, minutes, day, urgent_cutoff);
                if worked.urgent {
                    urgent_minutes += minutes;
                    urgent_cards += 1;
                }
                due.push(worked);
                caveat_long_range |= now_ms.saturating_sub(memory.due_since_ms)
                    > INDICATOR_LONG_RANGE_DUE_DAYS * MODEL_DAY_MS;
            }
            // Nothing about them saves memory; cards not due are counted with the efficiency estimate.
            SchedulerTier::New
            | SchedulerTier::Early
            | SchedulerTier::EarlyGuessable
            | SchedulerTier::EarlyUnestimated => continue,
        }
        memory_saving_minutes += minutes;
        memory_saving_cards += 1;
    }
    for waiting in &survey.waiting {
        if let SchedulerKind::Reviewed { predicted_recall } = waiting.kind {
            holdings_cards += f64::from(predicted_recall);
        }
    }
    let efficiency = indicator_efficiency(input);
    let intake = survey.intake;
    let new_fit_cards = if intake.admitted { intake.new_fit } else { 0 };
    let target_ms = scheduler_minutes_ms(intake.target_minutes);
    let new_unseen = survey
        .offered
        .iter()
        .any(|offered| offered.offer.reason() == SchedulerReason::New)
        || survey
            .waiting
            .iter()
            .any(|waiting| waiting.wait == SchedulerWait::Intake);
    let amounts = IndicatorAmounts {
        memory_saving_minutes,
        urgent_minutes,
        urgent_judged: urgent_cutoff.is_some(),
        new_fit_minutes: if intake.admitted {
            intake.new_fit_minutes
        } else {
            0.0
        },
        early: match &efficiency {
            IndicatorEfficiency::Ready(efficient) => Some(efficient.early(&input.settings)),
            IndicatorEfficiency::NotReady(_) | IndicatorEfficiency::Unreferenced { .. } => None,
        },
        new_intake: if !new_unseen {
            IndicatorNewIntake::NoneUnseen
        } else if intake.target_minutes == 0.0 {
            IndicatorNewIntake::TargetZero
        } else if let Some(cheapest_ms) = intake
            .cheapest_ms
            .filter(|cheapest_ms| !intake.admitted && *cheapest_ms > target_ms)
        {
            IndicatorNewIntake::TooDear {
                first_day_minutes: cheapest_ms as f64 / 60_000.0,
                target_minutes: intake.target_minutes,
            }
        } else if !intake.admitted {
            IndicatorNewIntake::TargetUsed {
                admits_at_ms: intake.admits_at_ms,
            }
        } else {
            IndicatorNewIntake::Admitted
        },
    };
    let reason = indicator_reason(&amounts, &input.settings, input.minimum);
    let level = reason.level();
    let learners = survey.learners();
    let unfinished_due = learners.on_offer > 0
        || returns_cards > 0
        || learners
            .first_at_ms
            .is_some_and(|at_ms| at_ms <= now_ms.saturating_add(input.settings.reshow_gap_ms));
    let unfinished = unfinished_due.then_some(IndicatorUnfinished {
        returns_cards,
        returns_minutes,
        first_day_cards: intake.learning_active_cards,
        first_day_minutes: intake.learning_active_minutes,
    });
    let returning: Vec<i64> = survey
        .waiting
        .iter()
        .filter(|waiting| {
            waiting.wait.learner() || matches!(waiting.wait, SchedulerWait::LapseReturn { .. })
        })
        .filter_map(|waiting| waiting.until_ms)
        .collect();
    let returning_soon = returning
        .iter()
        .min()
        .map(|&first_at_ms| IndicatorReturning {
            cards: returning.len(),
            first_at_ms,
        });
    let cost_day_card_days = indicator_cost_day(&due);
    let cost_half = indicator_half(&due, cost_day_card_days);
    let next_on_offer_ms = survey
        .waiting
        .iter()
        .filter(|waiting| matches!(waiting.kind, SchedulerKind::Reviewed { .. }))
        .filter_map(|waiting| waiting.until_ms)
        .min();
    let mut decks_all: Vec<IndicatorDeck> = input
        .decks
        .iter()
        .map(|deck| IndicatorDeck {
            deck_id: deck.deck_id,
            name: deck.name.clone(),
            cards_left: deck.unseen,
            introduced_recent: deck.introduced_recent,
            days_left: (deck.unseen > 0 && deck.introduced_recent > 0).then(|| {
                deck.unseen as f64 * INDICATOR_DECK_RATE_DAYS as f64 / deck.introduced_recent as f64
            }),
            first_day: deck.first_day,
            held: (intake.target_minutes > 0.0 && deck.new_free > 0)
                .then(|| {
                    let first_day_minutes = deck.charged_ms as f64 / 60_000.0;
                    if deck.charged_ms > target_ms {
                        Some(IndicatorDeckHeld::Target {
                            first_day_minutes,
                            target_minutes: intake.target_minutes,
                        })
                    } else if deck.charged_ms > intake.room_ms && intake.room_ms > 0 {
                        Some(IndicatorDeckHeld::Room {
                            first_day_minutes,
                            room_minutes: intake.room_ms as f64 / 60_000.0,
                        })
                    } else {
                        None
                    }
                })
                .flatten(),
        })
        .collect();
    decks_all.sort_by_key(|deck| deck.deck_id);
    let decks: Vec<IndicatorDeck> = decks_all
        .iter()
        .filter(|deck| deck.cards_left > 0)
        .cloned()
        .collect();
    Ok(Indicator {
        now_ms,
        level,
        reason,
        unfinished,
        returning_soon,
        amounts,
        on_offer_cards: survey
            .offered
            .iter()
            .filter(|offered| !offered.offer.reason().not_due())
            .count(),
        not_due_cards: survey
            .offered
            .iter()
            .filter(|offered| offered.offer.reason().not_due())
            .count(),
        memory_saving_cards,
        urgent_cards,
        amount_min_minutes: input.settings.amount_min_minutes,
        amount_max_minutes: input.settings.amount_max_minutes,
        minimum: input.minimum,
        reference: input.reference,
        urgent_reference_multiple: input.settings.urgent_reference_multiple,
        new_fit_cards,
        efficiency,
        cost_day_card_days,
        holdings_cards,
        cost_half,
        next_on_offer_ms,
        intake,
        decks,
        decks_all,
        answer: input.answer,
        due,
        caveat_long_range,
    })
}

/// The cards whose efficiency is estimated, and their estimates, from the survey's offers (see the module documentation).
fn indicator_efficiency(input: &IndicatorInput) -> IndicatorEfficiency {
    let (grid_states, reference, reference_kind) = match input.efficiency {
        IndicatorEfficiencyInput::NotReady(not_ready) => {
            return IndicatorEfficiency::NotReady(not_ready.clone());
        }
        IndicatorEfficiencyInput::Unreferenced {
            grid_states,
            kind,
            reason,
        } => {
            return IndicatorEfficiency::Unreferenced {
                grid_states,
                kind,
                reason,
            };
        }
        IndicatorEfficiencyInput::Ready {
            grid_states,
            reference,
            reference_kind,
        } => (grid_states, reference, reference_kind),
    };
    let mut cards: Vec<IndicatorNotDue> = input
        .survey
        .offered
        .iter()
        .filter_map(|offered| {
            let (predicted_recall, efficiency, guessable) = match offered.offer {
                SchedulerOffer::Early {
                    predicted_recall,
                    efficiency,
                } => (predicted_recall, Some(efficiency), false),
                SchedulerOffer::EarlyGuessable {
                    predicted_recall,
                    efficiency,
                    ..
                } => (predicted_recall, efficiency, true),
                _ => return None,
            };
            Some(IndicatorNotDue {
                card_id: offered.card_id.clone(),
                predicted_recall,
                minutes: input.answer.expected_minutes(f64::from(predicted_recall)),
                efficiency,
                guessable,
            })
        })
        .collect();
    cards.sort_by(|a, b| a.card_id.cmp(&b.card_id));
    IndicatorEfficiency::Ready(IndicatorEfficient {
        reference,
        reference_kind,
        grid_states,
        cards,
    })
}

/// The fewest due cards whose costs, each at 0 or more as `indicator_cost_day` counts them, reach half of `total`, costliest first, ties by card id.
fn indicator_half(due: &[IndicatorDue], total: f64) -> IndicatorHalf {
    let mut costs: Vec<(&str, f64)> = due
        .iter()
        .map(|due| (due.card_id.as_str(), due.day.cost_card_days.max(0.0)))
        .collect();
    costs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut cards = 0;
    let mut sum = 0.0;
    if total > 0.0 {
        for (_, cost) in &costs {
            cards += 1;
            sum += cost;
            if sum >= total / 2.0 {
                break;
            }
        }
    }
    IndicatorHalf {
        cards,
        card_ids: costs
            .iter()
            .take(cards.min(INDICATOR_HALF_LISTED_MAX))
            .map(|(card_id, _)| card_id.to_string())
            .collect(),
    }
}
