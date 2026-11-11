//! A model's fingerprint: what one set of parameters says about a few fixed histories, which kind of fit it is, and how many reviews a day it projects for the collection. Worked out from the parameters whenever it is shown, never stored.
//!
//! Fits of the same history with different seeds land in two kinds of solution that fit the reviews almost equally well and behave very differently (design section 15): one predicts recall that keeps falling over the years, the other recall that levels off, and they disagree about how soon a passed card comes due and so about the daily workload. The fingerprint is what tells them apart at a glance, and `model_change` says when a change of model is large enough to point out. The long-range figures are the model's extrapolation, which the history cannot confirm.

use crate::history::{Grade, HistoryInstance, HistoryReview};
use crate::model::{MODEL_DAY_MS, Model, ModelCrossing, ModelError, ModelState};

/// The gap between the two passes of `model_fingerprint_two_passes`: three days.
pub const MODEL_FINGERPRINT_TWO_PASSES_GAP_MS: i64 = 3 * MODEL_DAY_MS;

/// How long after the second of the two passes the first figure reads recall: a year.
pub const MODEL_FINGERPRINT_RECALL_AFTER_MS: i64 = 365 * MODEL_DAY_MS;

/// The threshold the lapsed mature card is timed against: a fixed figure, unlike the first-sight card's, which uses the settings' threshold.
pub const MODEL_FINGERPRINT_LAPSE_THRESHOLD: f32 = 0.90;

/// **[guess]** The gaps, in days, between the passes of the made-up mature card after its first-sight Good: roughly doubling, as intervals grow under a threshold scheduler.
const MODEL_FINGERPRINT_MATURE_GAPS_DAYS: [i64; 6] = [1, 3, 7, 16, 35, 75];

/// **[guess]** How long after its last pass the made-up mature card is failed.
const MODEL_FINGERPRINT_LAPSE_GAP_DAYS: i64 = 150;

/// **[guess]** A fit whose recall a year after two passes (`ModelFingerprint::recall_after_two_passes`) is at least this is of the kind whose long-range recall levels off. On the owner's history the fits of 40 seeds clustered at 0.45 to 0.54 and at about 0.80, with one fit at 0.61 (design section 15); the cut sits in the gap, nearer the lower cluster's outlier than its centre.
pub const MODEL_FIT_KIND_LEVELS_OFF_FROM: f32 = 0.67;

/// The window the projected workload counts over: the next 14 days.
pub const MODEL_WORKLOAD_DAYS: i64 = 14;

/// The most due moments one card is counted for in the window. A model under which a card passed is due again at once (or after a moment) would otherwise never finish the walk; a card that reaches this is reported (`ModelWorkload::cards_capped`). 14 days at one review a minute would be 20,160; this is well above any card a threshold scheduler with a re-show gap shows in a fortnight.
pub const MODEL_WORKLOAD_DUE_PER_CARD_MAX: usize = 200;

/// **[guess]** A change of projected workload by more than this share of the old figure, either way, is large enough to point out...
pub const MODEL_WORKLOAD_CHANGE_LARGE: f64 = 0.25;

/// **[guess]** ...provided it is at least this many reviews a day, so that a nearly empty collection's figure going from 0 to 0.3 is not called a large change.
pub const MODEL_WORKLOAD_CHANGE_FLOOR: f64 = 1.0;

/// **[guess]** A first-sight Good's due time changing by more than this factor, either way, is large enough to point out: the two kinds of fit differ by a factor of about six (hours against days).
pub const MODEL_FIRST_GOOD_DUE_CHANGE_LARGE: f64 = 2.0;

/// Which of the two kinds of fit a model is, named for what it predicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFitKind {
    /// Long-range recall keeps falling: recall a year after two passes below `MODEL_FIT_KIND_LEVELS_OFF_FROM`. Passed cards come due after days.
    RecallKeepsFalling,
    /// Long-range recall levels off: at or above it. Passed cards come due within hours, and the daily workload is higher.
    RecallLevelsOff,
}

/// What a model says about the fixed histories and about the collection.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFingerprint {
    /// Predicted recall `MODEL_FINGERPRINT_RECALL_AFTER_MS` after the second of two passes `MODEL_FINGERPRINT_TWO_PASSES_GAP_MS` apart (`model_fingerprint_two_passes`).
    pub recall_after_two_passes: f32,
    /// The kind of fit, read off `recall_after_two_passes`.
    pub kind: ModelFitKind,
    /// When a card passed (Good) on first sight falls below the recall threshold (`model_fingerprint_first_good`).
    pub first_good_due: ModelCrossing,
    /// When a mature card that lapses falls below `MODEL_FINGERPRINT_LAPSE_THRESHOLD` after the lapse (`model_fingerprint_mature_lapse`).
    pub lapse_due: ModelCrossing,
    pub workload: ModelWorkload,
}

/// Reviews a day the model projects for the collection over the next `MODEL_WORKLOAD_DAYS`, assuming every review is passed: each card is walked forward through the window, due when its recall falls below the threshold (now, if that is already past), passed with Good there, and due again when the new state crosses; every due moment counts. Since failures, the re-show gap and the time the user actually has are ignored, this is a figure for comparing models on one collection, not a forecast.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelWorkload {
    pub reviews_per_day: f64,
    /// The cards given, each with a learning run open.
    pub cards: usize,
    /// Cards whose history (or a pass added to it) gives this model no memory state; their due moments before that are counted.
    pub cards_unusable: usize,
    /// Cards counted `MODEL_WORKLOAD_DUE_PER_CARD_MAX` times, where the walk stopped.
    pub cards_capped: usize,
}

/// What changes from one model to another, of what the fingerprint shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelChange {
    pub kind_changed: bool,
    /// The projected workload changes by more than `MODEL_WORKLOAD_CHANGE_LARGE` (see `model_workload_change_large`).
    pub workload_change_large: bool,
    /// A first-sight Good's due time changes by more than a factor of `MODEL_FIRST_GOOD_DUE_CHANGE_LARGE`.
    pub first_good_due_change_large: bool,
}

impl ModelChange {
    /// Whether the change is large enough to point out to the user.
    pub fn flagged(&self) -> bool {
        self.kind_changed || self.workload_change_large || self.first_good_due_change_large
    }
}

fn made_up(time_ms: i64, grade: Grade) -> HistoryReview {
    HistoryReview { time_ms, grade }
}

fn made_up_extended(history: HistoryInstance, review: HistoryReview) -> HistoryInstance {
    history
        .extended(review)
        .expect("a made-up history goes forward in time")
}

/// Good on first sight, then Good `MODEL_FINGERPRINT_TWO_PASSES_GAP_MS` (three days) later.
pub fn model_fingerprint_two_passes() -> HistoryInstance {
    made_up_extended(
        HistoryInstance::new(made_up(0, Grade::Good)),
        made_up(MODEL_FINGERPRINT_TWO_PASSES_GAP_MS, Grade::Good),
    )
}

/// Good on first sight.
pub fn model_fingerprint_first_good() -> HistoryInstance {
    HistoryInstance::new(made_up(0, Grade::Good))
}

/// A made-up mature card that lapses: Good on first sight, Good after each of `MODEL_FINGERPRINT_MATURE_GAPS_DAYS` (1, 3, 7, 16, 35 and 75 days, each after the one before; 137 days in all), then Again `MODEL_FINGERPRINT_LAPSE_GAP_DAYS` (150) days after the last pass. A stand-in for a typical mature card, not drawn from anyone's history.
pub fn model_fingerprint_mature_lapse() -> HistoryInstance {
    let mut time_ms = 0;
    let mut history = HistoryInstance::new(made_up(time_ms, Grade::Good));
    for gap_days in MODEL_FINGERPRINT_MATURE_GAPS_DAYS {
        time_ms += gap_days * MODEL_DAY_MS;
        history = made_up_extended(history, made_up(time_ms, Grade::Good));
    }
    made_up_extended(
        history,
        made_up(
            time_ms + MODEL_FINGERPRINT_LAPSE_GAP_DAYS * MODEL_DAY_MS,
            Grade::Again,
        ),
    )
}

fn recall_after_two_passes(model: &Model) -> Result<f32, ModelError> {
    let state = model.state(model_fingerprint_two_passes().run())?;
    Ok(model.recall(&state, MODEL_FINGERPRINT_RECALL_AFTER_MS as u64))
}

fn fit_kind_of(recall_after_two_passes: f32) -> ModelFitKind {
    if recall_after_two_passes >= MODEL_FIT_KIND_LEVELS_OFF_FROM {
        ModelFitKind::RecallLevelsOff
    } else {
        ModelFitKind::RecallKeepsFalling
    }
}

/// The kind of fit `model` is. Fails only if the model gives the two-pass history no memory state.
pub fn model_fit_kind(model: &Model) -> Result<ModelFitKind, ModelError> {
    recall_after_two_passes(model).map(fit_kind_of)
}

/// The fingerprint of `model` with the recall threshold `threshold`, over `current` (the open learning run of each card the scheduler may show) at `now_ms`. Fails only if the model gives one of the fixed histories no memory state.
pub fn model_fingerprint(
    model: &Model,
    threshold: f32,
    current: &[HistoryInstance],
    now_ms: i64,
) -> Result<ModelFingerprint, ModelError> {
    let recall_after_two_passes = recall_after_two_passes(model)?;
    let first_good = model.state(model_fingerprint_first_good().run())?;
    let lapsed = model.state(model_fingerprint_mature_lapse().run())?;
    Ok(ModelFingerprint {
        recall_after_two_passes,
        kind: fit_kind_of(recall_after_two_passes),
        first_good_due: model.crossing_time(&first_good, threshold),
        lapse_due: model.crossing_time(&lapsed, MODEL_FINGERPRINT_LAPSE_THRESHOLD),
        workload: model_workload(model, threshold, current, now_ms),
    })
}

/// When a card in `state` after `history` is next due: the crossing of `threshold`, or now if that is past; None if not within the horizon.
fn due_at(
    model: &Model,
    state: &ModelState,
    history: &HistoryInstance,
    threshold: f32,
    now_ms: i64,
) -> Option<i64> {
    let due_ms = match model.crossing_time(state, threshold) {
        ModelCrossing::AlreadyBelow => history.last_review_ms(),
        ModelCrossing::At { elapsed_ms } => {
            history.last_review_ms().saturating_add_unsigned(elapsed_ms)
        }
        ModelCrossing::NotWithin { .. } => return None,
    };
    Some(due_ms.max(now_ms))
}

/// The projected workload (see `ModelWorkload`) of `current` under `model` at `now_ms`. The window is half-open: a card due exactly at its end is not counted.
pub fn model_workload(
    model: &Model,
    threshold: f32,
    current: &[HistoryInstance],
    now_ms: i64,
) -> ModelWorkload {
    let window_end_ms = now_ms.saturating_add(MODEL_WORKLOAD_DAYS * MODEL_DAY_MS);
    let mut due = 0usize;
    let mut cards_unusable = 0usize;
    let mut cards_capped = 0usize;
    for card in current {
        let mut history = card.clone();
        let mut counted = 0usize;
        loop {
            let Ok(state) = model.state(history.run()) else {
                // Reported in `cards_unusable`.
                cards_unusable += 1;
                break;
            };
            let Some(due_ms) = due_at(model, &state, &history, threshold, now_ms)
                .filter(|&due_ms| due_ms < window_end_ms)
            else {
                break;
            };
            counted += 1;
            if counted == MODEL_WORKLOAD_DUE_PER_CARD_MAX {
                cards_capped += 1;
                break;
            }
            history = made_up_extended(history, made_up(due_ms, Grade::Good));
        }
        due += counted;
    }
    ModelWorkload {
        reviews_per_day: due as f64 / MODEL_WORKLOAD_DAYS as f64,
        cards: current.len(),
        cards_unusable,
        cards_capped,
    }
}

/// Whether going from `before` to `after` reviews a day is a large change: by more than `MODEL_WORKLOAD_CHANGE_LARGE` of `before`, and by at least `MODEL_WORKLOAD_CHANGE_FLOOR`.
pub fn model_workload_change_large(before: f64, after: f64) -> bool {
    let change = (after - before).abs();
    change > MODEL_WORKLOAD_CHANGE_LARGE * before && change >= MODEL_WORKLOAD_CHANGE_FLOOR
}

/// A first-sight Good's due time as one number to compare: now for one due at once, the horizon for one never due.
fn first_good_due_ms(crossing: ModelCrossing) -> f64 {
    match crossing {
        ModelCrossing::AlreadyBelow => 0.0,
        ModelCrossing::At { elapsed_ms } => elapsed_ms as f64,
        ModelCrossing::NotWithin { horizon_ms } => horizon_ms as f64,
    }
}

/// What changes, of what the fingerprint shows, from the model of `before` to that of `after` (both over the same cards and threshold).
pub fn model_change(before: &ModelFingerprint, after: &ModelFingerprint) -> ModelChange {
    let (a, b) = (
        first_good_due_ms(before.first_good_due),
        first_good_due_ms(after.first_good_due),
    );
    ModelChange {
        kind_changed: before.kind != after.kind,
        workload_change_large: model_workload_change_large(
            before.workload.reviews_per_day,
            after.workload.reviews_per_day,
        ),
        first_good_due_change_large: a.max(b) > MODEL_FIRST_GOOD_DUE_CHANGE_LARGE * a.min(b),
    }
}
