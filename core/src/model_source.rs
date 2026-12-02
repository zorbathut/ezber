//! Where the model in use comes from, recorded as `model-fit` events: a fit of the store's reviews, or the parameters of a research frozen file. The model in use is the latest such event's. With none, nothing that needs a model runs: there is no implicit default model.
//!
//! A fit tries several seeds, and replaces the model in use only if a fit is better on the same reviews by a margin that is larger for a fit of the other kind (`model_fit_choose`); a refit that replaces nothing is recorded as a `model-fit-kept` event, which changes nothing. An automatic fit, which the app starts by itself when `model_refit_due` says one is due, never changes a model in use whose recall keeps falling for one whose recall levels off, and as a first fit prefers the kind whose recall keeps falling (`model_fit_choose`).

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::card_history::CardInputs;
use crate::error::io_error;
use crate::event::{
    EventFields, EventImport, EventModelFit, EventModelFitChosen, EventModelFitKept,
    EventModelFitKeptReason, EventModelFitReplaced, EventModelFitRequest, EventModelGaps,
    EventModelKind, EventModelName, EventModelSource,
};
use crate::event_ledger::{EventLedger, LedgerEntry};
use crate::history::{HistoryInstance, HistoryRowRole, history_row_role};
use crate::model::{
    MODEL_DEFAULT_PARAMETERS, MODEL_FSRS_REVISION, Model, ModelError, ModelFit, ModelFitBest,
    ModelFitTooLittle, ModelItems, ModelSeedFit, ModelSeedOutcome, model_fit_best, model_loss,
};
use crate::model_fingerprint::{ModelFitKind, model_fit_kind};
use crate::settings::EventUnusable;
use crate::{Error, ErrorUser};

/// The research frozen-file formats this reads (`research/frozen/*.json`, `format_version`): 1, with one seed for every condition (`seed`), and 2, with each condition's own seed, the seeds tried and its training loss.
const FROZEN_FORMAT_VERSIONS: [i64; 2] = [1, 2];

/// **[guess]** A fit of the same kind as the model in use (`model_fingerprint::ModelFitKind`) replaces it only if its loss on the same reviews is lower by more than this. Refitting after a few new reviews moved one seed's loss by 0.0015 on the owner's history, so smaller differences are mostly noise, and switching on them would make the schedule wander.
pub const MODEL_FIT_MARGIN_SAME_KIND: f64 = 0.001;

/// **[guess]** A fit of the other kind replaces the model in use only if lower by more than this. In sample the best fits of the two kinds differ by 0.0024 on the owner's history, and out of sample by 0.0003 (design section 15): the history cannot tell them apart, while switching changes when cards come due and the daily workload. The comparison is biased toward the new fit, whose loss is measured on reviews it was trained on while the model in use may never have seen some of them, so the margin must cover that too.
pub const MODEL_FIT_MARGIN_OTHER_KIND: f64 = 0.003;

/// The margin a fit of `kind` must beat a model in use of `incumbent_kind` by.
pub fn model_fit_margin(kind: ModelFitKind, incumbent_kind: ModelFitKind) -> f64 {
    if kind == incumbent_kind {
        MODEL_FIT_MARGIN_SAME_KIND
    } else {
        MODEL_FIT_MARGIN_OTHER_KIND
    }
}

/// Whether `best_loss` is lower than `incumbent_loss` by more than `margin`.
pub(crate) fn model_fit_beats(best_loss: f64, incumbent_loss: f64, margin: f64) -> bool {
    best_loss < incumbent_loss - margin
}

/// The model in use as a candidate against new fits: its loss on their reviews and its kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelFitScore {
    pub loss: f64,
    pub kind: ModelFitKind,
    /// Whether it is a model of the history (fitted, or loaded from a frozen file), not the library's defaults (`model_default_event`), which an automatic fit treats as no model (`model_fit_choose`).
    pub fitted: bool,
}

/// Who asked for a fit: the person (the app's button, the command-line tool) or the app by itself, when `model_refit_due` found one due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFitRequest {
    Asked,
    Automatic,
}

impl ModelFitRequest {
    pub fn event(self) -> EventModelFitRequest {
        match self {
            ModelFitRequest::Asked => EventModelFitRequest::Asked,
            ModelFitRequest::Automatic => EventModelFitRequest::Automatic,
        }
    }
}

/// Why a refit kept the model in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFitKeptReason {
    /// No fit beat it by the margin for its kind.
    Margin,
    /// A fit whose recall levels off beat a model in use whose recall keeps falling by the margin, and the refit was automatic (see `model_fit_choose`).
    AutomaticKindGuard,
}

impl ModelFitKeptReason {
    pub fn event(self) -> EventModelFitKeptReason {
        match self {
            ModelFitKeptReason::Margin => EventModelFitKeptReason::Margin,
            ModelFitKeptReason::AutomaticKindGuard => EventModelFitKeptReason::AutomaticKindGuard,
        }
    }
}

/// By which rule `model_fit_choose` chose the fit it adopts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFitChosen {
    /// The lowest loss, or, against a model in use, the lower loss of the fits that beat it by the margin for their kinds.
    Loss,
    /// An automatic first fit's lowest loss of the kind whose recall keeps falling, over a fit of lower loss whose recall levels off.
    FirstKind,
}

impl ModelFitChosen {
    pub fn event(self) -> EventModelFitChosen {
        match self {
            ModelFitChosen::Loss => EventModelFitChosen::Loss,
            ModelFitChosen::FirstKind => EventModelFitChosen::FirstKind,
        }
    }
}

/// What `model_fit_choose` decided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelFitChoice<'a> {
    Adopt {
        fit: &'a ModelSeedFit,
        chosen: ModelFitChosen,
    },
    /// The model in use stays, and why; with no model in use, only when no fit trained.
    Keep(ModelFitKeptReason),
}

/// The fit to adopt, if any. With no model in use (or one that could not be scored), the trained fit with the lowest loss. Otherwise the best fit of the model in use's kind and the best of the other kind are each compared with it by their own margin (`model_fit_margin`), and of those that beat it the lower loss is adopted; with equal losses, the one of the same kind, as the smaller change. This is the rule for a fit asked for (the app's button, the command-line tool), whose verification and the research parity rest on it.
///
/// **An automatic first fit chooses by kind.** With no fitted model in use (none, one that could not be scored, or the library's defaults: `ModelFitScore::fitted`), an automatic fit (`ModelFitRequest::Automatic`) takes the lowest loss among the fits whose recall keeps falling when at least one seed trained to that kind, and the lowest loss overall only when none did; over the defaults it must still beat them by the margin for its kind, or they are kept. This is a judgement resting on the 2026-11-13 study (design section 16): once fits are converged the levelling-off kind is worse on held-out reviews by 0.004, so the lower training loss of a levelling-off seed is not taken as the better fit. The kind is told by recall a year after two passes below 0.67 **[guess]** (`model_fingerprint::model_fit_kind`).
///
/// **The automatic kind guard.** An automatic refit never replaces a model in use whose recall keeps falling with a fit whose recall levels off, for the same reason: a refit that lands there by the seed is treated as worse, not as better by the margin. Only the best fit of the same kind can then be adopted; when the other one alone beat the margin, the model in use is kept for this reason. There is no rule for the other direction: an automatic refit over a model in use whose recall levels off is weighed by the margins alone, like a fit asked for.
pub fn model_fit_choose(
    best: &ModelFitBest,
    incumbent: Option<ModelFitScore>,
    request: ModelFitRequest,
) -> ModelFitChoice<'_> {
    fn beats(chosen: &ModelSeedFit, incumbent: ModelFitScore) -> bool {
        chosen.trained().is_some_and(|trained| {
            model_fit_beats(
                trained.loss,
                incumbent.loss,
                model_fit_margin(trained.kind, incumbent.kind),
            )
        })
    }
    let loss = ModelFitChosen::Loss;
    if request == ModelFitRequest::Automatic && incumbent.is_none_or(|incumbent| !incumbent.fitted)
    {
        let lowest = best.chosen();
        let falling = best.chosen_of_kind(|kind| kind == ModelFitKind::RecallKeepsFalling);
        let (fit, chosen) = match (falling, lowest) {
            (Some(falling), Some(lowest)) if !std::ptr::eq(falling, lowest) => {
                (falling, ModelFitChosen::FirstKind)
            }
            (Some(fit), _) | (None, Some(fit)) => (fit, loss),
            (None, None) => return ModelFitChoice::Keep(ModelFitKeptReason::Margin),
        };
        return match incumbent {
            Some(defaults) if !beats(fit, defaults) => {
                ModelFitChoice::Keep(ModelFitKeptReason::Margin)
            }
            _ => ModelFitChoice::Adopt { fit, chosen },
        };
    }
    let Some(incumbent) = incumbent else {
        return best
            .chosen()
            .map_or(ModelFitChoice::Keep(ModelFitKeptReason::Margin), |fit| {
                ModelFitChoice::Adopt { fit, chosen: loss }
            });
    };
    let same = best
        .chosen_of_kind(|kind| kind == incumbent.kind)
        .filter(|chosen| beats(chosen, incumbent));
    let other = best
        .chosen_of_kind(|kind| kind != incumbent.kind)
        .filter(|chosen| beats(chosen, incumbent));
    let guarded =
        request == ModelFitRequest::Automatic && incumbent.kind == ModelFitKind::RecallKeepsFalling;
    let other_allowed = other.filter(|_| !guarded);
    let adopt = |fit| ModelFitChoice::Adopt { fit, chosen: loss };
    match (same, other_allowed) {
        (Some(same), Some(other)) => {
            let loss = |chosen: &ModelSeedFit| {
                chosen
                    .trained()
                    .map_or(f64::INFINITY, |trained| trained.loss)
            };
            adopt(if loss(other) < loss(same) {
                other
            } else {
                same
            })
        }
        (Some(chosen), None) | (None, Some(chosen)) => adopt(chosen),
        (None, None) if other.is_some() => {
            ModelFitChoice::Keep(ModelFitKeptReason::AutomaticKindGuard)
        }
        (None, None) => ModelFitChoice::Keep(ModelFitKeptReason::Margin),
    }
}

pub fn model_fit_kind_event(kind: ModelFitKind) -> EventModelKind {
    match kind {
        ModelFitKind::RecallKeepsFalling => EventModelKind::RecallKeepsFalling,
        ModelFitKind::RecallLevelsOff => EventModelKind::RecallLevelsOff,
    }
}

/// The condition of a frozen file whose parameters are loaded: FSRS-7 on exact gaps, trained on all targets, the configuration the core runs.
pub const FROZEN_CONDITION: &str = "C4";

/// The model in use and the event it comes from.
#[derive(Clone, Debug)]
pub struct ModelInUse {
    pub entry: LedgerEntry<EventModelFit>,
    pub model: Model,
}

impl ModelInUse {
    /// The model of the latest `model-fit` event this build can run; None if there is none. Events for another model, other gaps, or parameters this build refuses are skipped (`unusable` lists them), and the model before them stays in use.
    pub fn latest(ledger: &EventLedger) -> Option<ModelInUse> {
        ledger.model_fits.iter().rev().find_map(|entry| {
            ModelInUse::usable(&entry.payload)
                .ok()
                .map(|model| ModelInUse {
                    entry: entry.clone(),
                    model,
                })
        })
    }

    /// The model of the latest usable `model-fit` event before the place `place` in the fold: the one an event there replaced.
    pub fn latest_before(ledger: &EventLedger, place: i64) -> Option<ModelInUse> {
        ledger
            .model_fits
            .iter()
            .rev()
            .filter(|entry| entry.place < place)
            .find_map(|entry| {
                ModelInUse::usable(&entry.payload)
                    .ok()
                    .map(|model| ModelInUse {
                        entry: entry.clone(),
                        model,
                    })
            })
    }

    /// The latest usable model, or the error telling the user to set one up.
    pub fn required(ledger: &EventLedger) -> Result<ModelInUse, Error> {
        ModelInUse::latest(ledger).ok_or_else(|| ErrorUser::ModelNone.into())
    }

    /// Model-fit events this build cannot run, in log order.
    pub fn unusable(ledger: &EventLedger) -> Vec<EventUnusable> {
        ledger
            .model_fits
            .iter()
            .filter_map(|entry| {
                ModelInUse::usable(&entry.payload)
                    .err()
                    .map(|reason| EventUnusable {
                        event_id: entry.event_id.clone(),
                        reason,
                    })
            })
            .collect()
    }

    /// An event without `model` or `gaps` was written before those fields existed, by a version that ran only FSRS-7 on exact days.
    fn usable(fit: &EventModelFit) -> Result<Model, String> {
        match &fit.model {
            None | Some(EventModelName::Fsrs7) => {}
            Some(other) => {
                return Err(format!(
                    "model {:?} is not one this build runs",
                    other.as_str()
                ));
            }
        }
        match &fit.gaps {
            None | Some(EventModelGaps::ExactDays) => {}
            Some(other) => {
                return Err(format!(
                    "gaps {:?} are not ones this build measures",
                    other.as_str()
                ));
            }
        }
        Model::new(&fit.parameters).map_err(|error| error.to_string())
    }
}

/// The fields of a frozen file this reads; the research package's `frozen_validate` is the full definition.
#[derive(Deserialize)]
struct Frozen {
    format_version: i64,
    fsrs_revision: String,
    /// Format 1 only.
    #[serde(default)]
    seed: Option<u64>,
    cutoff_ms: i64,
    conditions: BTreeMap<String, FrozenCondition>,
}

#[derive(Deserialize)]
struct FrozenCondition {
    model: i64,
    gap_kind: String,
    parameters: Vec<f32>,
    #[serde(default)]
    training_targets: Option<u64>,
    /// Format 2 on: the condition's chosen seed, every seed fitted, and the chosen fit's mean log loss over its training targets.
    #[serde(default)]
    seed: Option<u64>,
    #[serde(default)]
    seeds_tried: Option<Vec<u64>>,
    #[serde(default)]
    training_loss: Option<f64>,
}

/// The `model-fit` event loading condition C4 of a research frozen file. The file must be of the format this reads, fitted with the fsrs-rs revision this build runs, and its C4 must be FSRS-7 on exact gaps with parameters `Model::new` accepts.
///
/// The one definition of the format is the research package's `frozen_validate` (`research/src/shuhari_research/forward.py`). This reads only the fields the core uses, and refuses in them what that refuses, including what distinguishes format 2 from 1: no top-level `seed`, each condition's `seed`, `seeds_tried` and `training_loss`, and the `added_after_analysis` mark with its reason exactly when it is true. Both sides check the shared sample `research/tests/data/frozen-format-2-sample.json` and the refusals listed in `research/tests/data/frozen-format-2-refused.json`.
pub(crate) fn model_frozen_event(path: &Path) -> Result<EventModelFit, Error> {
    let invalid = |detail: String| -> Error {
        ErrorUser::FrozenInvalid {
            path: path.to_path_buf(),
            detail,
        }
        .into()
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(invalid("there is no such file".to_string()));
        }
        Err(error) => return Err(io_error(path)(error)),
    };
    let frozen: Frozen =
        serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
    let keys: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
    if !FROZEN_FORMAT_VERSIONS.contains(&frozen.format_version) {
        return Err(invalid(format!(
            "format version {} (this program reads {FROZEN_FORMAT_VERSIONS:?})",
            frozen.format_version
        )));
    }
    if frozen.fsrs_revision != MODEL_FSRS_REVISION {
        return Err(invalid(format!(
            "fitted with fsrs-rs {}, while this build runs {MODEL_FSRS_REVISION}",
            frozen.fsrs_revision
        )));
    }
    let condition = frozen
        .conditions
        .get(FROZEN_CONDITION)
        .ok_or_else(|| invalid(format!("it has no condition {FROZEN_CONDITION}")))?;
    if condition.model != 7 || condition.gap_kind != "exact" {
        return Err(invalid(format!(
            "its {FROZEN_CONDITION} is model {} on {} gaps, not FSRS-7 on exact gaps",
            condition.model, condition.gap_kind
        )));
    }
    Model::new(&condition.parameters).map_err(|error| invalid(error.to_string()))?;
    let mark_keys = ["added_after_analysis", "added_after_analysis_reason"];
    let (seed, seeds_tried, loss, added_after_analysis) = if frozen.format_version == 1 {
        if let Some(key) = mark_keys.iter().find(|key| keys.contains_key(**key)) {
            return Err(invalid(format!("format 1 has no {key}")));
        }
        (
            frozen
                .seed
                .ok_or_else(|| invalid("it has no seed".to_string()))?,
            None,
            None,
            None,
        )
    } else {
        if keys.contains_key("seed") {
            return Err(invalid(
                "format 2 has no top-level seed; each condition states its own".to_string(),
            ));
        }
        let added_after_analysis = match (
            keys.get("added_after_analysis"),
            keys.get("added_after_analysis_reason"),
        ) {
            (Some(serde_json::Value::Bool(true)), Some(serde_json::Value::String(reason)))
                if !reason.trim().is_empty() =>
            {
                Some(reason.clone())
            }
            (Some(serde_json::Value::Bool(false)), Some(serde_json::Value::Null)) => None,
            _ => {
                return Err(invalid(
                    "it states added_after_analysis as true with a reason, or false with none"
                        .to_string(),
                ));
            }
        };
        let missing = |what: &str| invalid(format!("its {FROZEN_CONDITION} has no {what}"));
        (
            condition.seed.ok_or_else(|| missing("seed"))?,
            Some(
                condition
                    .seeds_tried
                    .clone()
                    .ok_or_else(|| missing("seeds_tried"))?,
            ),
            Some(
                condition
                    .training_loss
                    .ok_or_else(|| missing("training_loss"))?,
            ),
            added_after_analysis,
        )
    };
    let kind = model_fit_kind(
        &Model::new(&condition.parameters).map_err(|error| invalid(error.to_string()))?,
    )
    .map_err(|error| invalid(error.to_string()))?;
    let canonical = dunce::canonicalize(path).map_err(io_error(path))?;
    let event = EventModelFit {
        source: EventModelSource::FrozenFile,
        model: Some(EventModelName::Fsrs7),
        gaps: Some(EventModelGaps::ExactDays),
        frozen_sha256: Some(hex::encode(Sha256::digest(&bytes))),
        frozen_path: Some(
            canonical
                .to_str()
                .ok_or_else(|| ErrorUser::PathNotUtf8 {
                    path: canonical.clone(),
                })?
                .to_string(),
        ),
        frozen_condition: Some(FROZEN_CONDITION.to_string()),
        fsrs_revision: frozen.fsrs_revision,
        parameters: condition.parameters.clone(),
        seed: Some(seed),
        seeds_tried,
        loss,
        kind: Some(model_fit_kind_event(kind)),
        request: None,
        chosen: None,
        replaced: None,
        frozen_added_after_analysis: added_after_analysis,
        training_targets: condition.training_targets,
        training_instances: None,
        data_cutoff_ms: Some(frozen.cutoff_ms),
        fallback: false,
        client: None,
        extra: Default::default(),
    };
    // What the file states must be what the log can record (a chosen seed among those tried, a loss that is one), so a file the writer would refuse is the user's to fix, not a bug.
    event.write_check().map_err(invalid)?;
    Ok(event)
}

/// The model in use when a fit was made, as a candidate against it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFitIncumbent {
    pub event_id: String,
    /// Its loss on the reviews the new fit was trained on, and its kind; why it has none, if the model cannot predict them, which leaves it no candidate.
    pub score: Result<ModelFitScore, String>,
}

/// The model in use scored as a candidate against fits of `items`.
pub(crate) fn model_fit_incumbent(items: &ModelItems, in_use: &ModelInUse) -> ModelFitIncumbent {
    let score = || -> Result<ModelFitScore, ModelError> {
        Ok(ModelFitScore {
            loss: model_loss(items, &in_use.model)?,
            kind: model_fit_kind(&in_use.model)?,
            fitted: in_use.entry.payload.source != EventModelSource::Default,
        })
    };
    ModelFitIncumbent {
        event_id: in_use.entry.event_id.clone(),
        score: score().map_err(|error| error.to_string()),
    }
}

/// What a fit decided: the event to append, which either makes the chosen fit the model in use (`model-fit`) or records that the model in use was kept (`model-fit-kept`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ModelFitEvent {
    Adopted(EventModelFit),
    Kept(EventModelFitKept),
}

/// A fit with each of several seeds, the decision, and the model in use it was weighed against.
#[derive(Clone, Debug)]
pub(crate) struct ModelFitDecided {
    pub event: ModelFitEvent,
    pub best: ModelFitBest,
    pub incumbent: Option<ModelFitIncumbent>,
    /// The model of the fit adopted or, when the model in use was kept, of the best fit by loss.
    pub model: Model,
}

/// The learning runs of `instances` (in `card_history::fit_instances` order) and the items a fit trains on.
pub(crate) fn model_fit_items(
    instances: &[(i64, HistoryInstance)],
) -> (Vec<HistoryInstance>, ModelItems) {
    let runs: Vec<HistoryInstance> = instances
        .iter()
        .map(|(_, instance)| instance.clone())
        .collect();
    let items = ModelItems::from_instances(&runs);
    (runs, items)
}

/// Fits `items` (built from `runs`) with every seed (`model::model_fit_best`, with `worker_start` and `fit`) and decides against `incumbent`, the model in use if there is one, by `model_fit_choose` under the rule for `request`. A seed that fails is left out like one that fell back; the fit is refused only if none trained: as `ErrorUser::FitFallback` when every seed fell back to the library's defaults (recording them would replace a model fitted to more data; adopting them is `model_default_event`, on purpose), and as an internal error naming each seed's failure otherwise.
#[allow(clippy::too_many_arguments)]
pub(crate) fn model_fit_decide(
    runs: &[HistoryInstance],
    items: &ModelItems,
    seeds: &[u64],
    threads: NonZeroUsize,
    worker_start: &(dyn Fn() + Sync),
    incumbent: Option<ModelFitIncumbent>,
    request: ModelFitRequest,
    fit: impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync,
) -> Result<ModelFitDecided, Error> {
    let internal = |error: ModelError| Error::Internal(format!("fitting the model: {error}"));
    let best =
        model_fit_best(items, seeds, threads, worker_start, fit).map_err(|error| match error {
            ModelError::FitNothing => ErrorUser::FitNothing.into(),
            ModelError::FitSeeds { detail } => ErrorUser::FitSeeds { detail }.into(),
            other => internal(other),
        })?;
    let Some(best_overall) = best.chosen() else {
        let failures: Vec<String> = best
            .tried()
            .iter()
            .filter_map(|tried| match &tried.outcome {
                ModelSeedOutcome::Failed { reason } => {
                    Some(format!("seed {}: {reason}", tried.seed))
                }
                _ => None,
            })
            .collect();
        if failures.is_empty() {
            return Err(ErrorUser::FitFallback.into());
        }
        return Err(Error::Internal(format!(
            "no seed trained: {}",
            failures.join("; ")
        )));
    };
    let score = incumbent
        .as_ref()
        .and_then(|incumbent| incumbent.score.as_ref().ok().copied());
    let (chosen, chosen_by, kept_reason) = match model_fit_choose(&best, score, request) {
        ModelFitChoice::Adopt { fit, chosen } => (Some(fit), Some(chosen), None),
        ModelFitChoice::Keep(reason) => (None, None, Some(reason)),
    };
    let shown = chosen.unwrap_or(best_overall);
    let trained = shown
        .trained()
        .ok_or_else(|| Error::Internal("a chosen fit did not train".to_string()))?;
    let model = Model::new(&trained.parameters).map_err(internal)?;
    let data_cutoff_ms = runs
        .iter()
        .map(HistoryInstance::last_review_ms)
        .max()
        .ok_or_else(|| Error::Internal("a fit with targets has no reviews".to_string()))?;
    let event = match (chosen, &incumbent, score) {
        (None, Some(incumbent), Some(score)) => ModelFitEvent::Kept(EventModelFitKept {
            model_fit_event_id: incumbent.event_id.clone(),
            incumbent_loss: score.loss,
            incumbent_kind: model_fit_kind_event(score.kind),
            margin_same_kind: MODEL_FIT_MARGIN_SAME_KIND,
            margin_other_kind: MODEL_FIT_MARGIN_OTHER_KIND,
            model: EventModelName::Fsrs7,
            gaps: EventModelGaps::ExactDays,
            fsrs_revision: MODEL_FSRS_REVISION.to_string(),
            seeds_tried: seeds.to_vec(),
            best_seed: shown.seed,
            best_loss: trained.loss,
            best_kind: model_fit_kind_event(trained.kind),
            best_parameters: trained.parameters.clone(),
            training_targets: items.targets().len() as u64,
            training_instances: runs.len() as u64,
            data_cutoff_ms,
            request: Some(request.event()),
            kept_reason: kept_reason.map(ModelFitKeptReason::event),
            client: None,
            extra: Default::default(),
        }),
        (None, _, _) => {
            return Err(Error::Internal(
                "no fit was chosen with no model in use to keep".to_string(),
            ));
        }
        (Some(_), _, _) => ModelFitEvent::Adopted(EventModelFit {
            source: EventModelSource::Fit,
            model: Some(EventModelName::Fsrs7),
            gaps: Some(EventModelGaps::ExactDays),
            frozen_sha256: None,
            frozen_path: None,
            frozen_condition: None,
            fsrs_revision: MODEL_FSRS_REVISION.to_string(),
            parameters: trained.parameters.clone(),
            seed: Some(shown.seed),
            seeds_tried: Some(seeds.to_vec()),
            loss: Some(trained.loss),
            kind: Some(model_fit_kind_event(trained.kind)),
            request: Some(request.event()),
            chosen: chosen_by.map(ModelFitChosen::event),
            replaced: incumbent.as_ref().zip(score).map(|(incumbent, score)| {
                EventModelFitReplaced {
                    model_fit_event_id: incumbent.event_id.clone(),
                    loss: score.loss,
                    kind: model_fit_kind_event(score.kind),
                    margin_same_kind: MODEL_FIT_MARGIN_SAME_KIND,
                    margin_other_kind: MODEL_FIT_MARGIN_OTHER_KIND,
                    extra: Default::default(),
                }
            }),
            frozen_added_after_analysis: None,
            training_targets: Some(items.targets().len() as u64),
            training_instances: Some(runs.len() as u64),
            data_cutoff_ms: Some(data_cutoff_ms),
            fallback: false,
            client: None,
            extra: Default::default(),
        }),
    };
    Ok(ModelFitDecided {
        event,
        best,
        incumbent,
        model,
    })
}

/// The `model-fit` event adopting the library's default FSRS-7 parameters, for a collection with too little data to fit.
pub(crate) fn model_default_event() -> EventModelFit {
    EventModelFit {
        source: EventModelSource::Default,
        model: Some(EventModelName::Fsrs7),
        gaps: Some(EventModelGaps::ExactDays),
        frozen_sha256: None,
        frozen_path: None,
        frozen_condition: None,
        fsrs_revision: MODEL_FSRS_REVISION.to_string(),
        parameters: MODEL_DEFAULT_PARAMETERS.to_vec(),
        seed: None,
        seeds_tried: None,
        loss: None,
        kind: Some(model_fit_kind_event(
            model_fit_kind(&Model::new(&MODEL_DEFAULT_PARAMETERS).expect("the defaults run"))
                .expect("the defaults give the fixed histories a memory state"),
        )),
        request: None,
        chosen: None,
        replaced: None,
        frozen_added_after_analysis: None,
        training_targets: None,
        training_instances: None,
        data_cutoff_ms: None,
        fallback: false,
        client: None,
        extra: Default::default(),
    }
}

/// The latest fit attempt or model load in the log: the `model-fit` (of any source) or `model-fit-kept` event latest in it in fold order, unless this device has attempted a fit since that event arrived here, when it is the latest such attempt. The refit rule counts what it has not seen from there. Without that exception a load from another device stamped later than this device's clock would stay the latest for as long as the clocks disagree, and every fit attempted meanwhile would leave the refit due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRefitSince {
    pub event_id: String,
    /// Its place in the fold.
    pub place: i64,
    /// Where it arrived in this store's log, and who wrote it.
    pub seq: i64,
    pub device_id: String,
    pub time_ms: i64,
    /// Whether it was a fit attempt (a fit adopted or kept), not a frozen file or the defaults loaded.
    pub fit: bool,
    /// The latest review it was fitted on; None for the defaults, which saw none.
    pub data_cutoff_ms: Option<i64>,
}

impl ModelRefitSince {
    /// `device_id` is this store's.
    pub fn latest(ledger: &EventLedger, device_id: &str) -> Option<ModelRefitSince> {
        let fits = ledger.model_fits.iter().map(|entry| ModelRefitSince {
            event_id: entry.event_id.clone(),
            place: entry.place,
            seq: entry.seq,
            device_id: entry.device_id.clone(),
            time_ms: entry.time_ms,
            fit: entry.payload.source == EventModelSource::Fit,
            data_cutoff_ms: entry.payload.data_cutoff_ms,
        });
        let kept = ledger.model_fits_kept.iter().map(|entry| ModelRefitSince {
            event_id: entry.event_id.clone(),
            place: entry.place,
            seq: entry.seq,
            device_id: entry.device_id.clone(),
            time_ms: entry.time_ms,
            fit: true,
            data_cutoff_ms: Some(entry.payload.data_cutoff_ms),
        });
        let all: Vec<ModelRefitSince> = fits.chain(kept).collect();
        let latest = all.iter().max_by_key(|since| since.place)?;
        let own_since = all
            .iter()
            .filter(|since| since.fit && since.device_id == device_id && since.seq > latest.seq)
            .max_by_key(|since| since.seq);
        Some(own_since.unwrap_or(latest).clone())
    }
}

/// The rows of Anki's review log an import found new, changed, vanished or back again.
pub fn import_rows_changed(import: &EventImport) -> u64 {
    import.revlog_new + import.revlog_changed + import.revlog_vanished + import.revlog_reappeared
}

/// What the refit rule reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRefitInput {
    /// Whether there is a model to refit rather than a first fit to make: a model in use other than the library's defaults (a fit, or a frozen file), or a fit attempt since the defaults were loaded (one that kept them), from which the reviews are then counted. The defaults are not a fit of the history, so a first fit is due over them as soon as one would train.
    pub model: bool,
    /// Whether a fit of the history now would train (`ModelItems::fit_enough`).
    pub enough: Result<(), ModelFitTooLittle>,
    /// Reviews the latest attempt or load has not seen (`reviews_after` its data cutoff).
    pub reviews_since: u64,
    /// Anki review rows that imports after it changed (`import_rows_changed`).
    pub rows_changed_since: u64,
}

/// Whether the app fits the model by itself now, and why (`model_refit_due`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelRefitDue {
    /// No fitted model is in use (none, or the library's defaults with no attempt since), and the history is enough to fit.
    First,
    /// The reviews the last attempt has not seen reached the setting.
    Reviews,
    /// Imports since the last attempt changed that many rows of Anki's history.
    Imported,
    NotDue,
    /// The setting is 0: no refit by itself.
    Off,
    /// A fit would not train, so none is started.
    TooLittle(ModelFitTooLittle),
}

impl ModelRefitDue {
    pub fn is_due(self) -> bool {
        matches!(
            self,
            ModelRefitDue::First | ModelRefitDue::Reviews | ModelRefitDue::Imported
        )
    }
}

/// The rule for automatic fits, with the setting `refit_after_reviews`. With no model to refit (`ModelRefitInput::model`: none in use, or the library's defaults), a first fit is due whenever the history is enough to fit, whatever the setting: nothing is scheduled without a model, and the defaults are no fit of the history. With a model, a setting of 0 means never; otherwise a refit is due when the last attempt (an attempt that kept the model in use counts, so a kept fit does not come due again at once), or the model's load if there was no attempt since, has not seen at least that many reviews, or imports since it changed at least that many rows of Anki's history; and never when a fit would not train.
pub fn model_refit_due(input: &ModelRefitInput, refit_after_reviews: u64) -> ModelRefitDue {
    if input.model && refit_after_reviews == 0 {
        return ModelRefitDue::Off;
    }
    if let Err(too_little) = input.enough {
        return ModelRefitDue::TooLittle(too_little);
    }
    if !input.model {
        ModelRefitDue::First
    } else if input.reviews_since >= refit_after_reviews {
        ModelRefitDue::Reviews
    } else if input.rows_changed_since >= refit_after_reviews {
        ModelRefitDue::Imported
    } else {
        ModelRefitDue::NotDue
    }
}

/// Reviews (Anki rows the history rule uses as reviews, and every Shuhari review, a stuck press or a guess included) answered after `cutoff_ms`, or all of them when there is no cutoff: data the model in use has not seen.
pub fn reviews_after(inputs: &BTreeMap<i64, CardInputs>, cutoff_ms: Option<i64>) -> u64 {
    let cutoff_ms = cutoff_ms.unwrap_or(i64::MIN);
    inputs
        .values()
        .map(|card| {
            let anki = card
                .anki_rows
                .iter()
                .filter(|row| {
                    history_row_role(row) == HistoryRowRole::Review && row.time_ms > cutoff_ms
                })
                .count();
            let shuhari = card
                .reviews
                .iter()
                .filter(|review| review.time_ms > cutoff_ms)
                .count();
            (anki + shuhari) as u64
        })
        .sum()
}

/// The reviews a fit with data cutoff `cutoff_ms` did not see: those `reviews_after` counts, and each Shuhari review in `arrived_after` (by event id: those that reached the store after the fit) however early its time.
pub fn reviews_unseen(
    inputs: &BTreeMap<i64, CardInputs>,
    cutoff_ms: Option<i64>,
    arrived_after: &std::collections::HashSet<String>,
) -> u64 {
    let cutoff = cutoff_ms.unwrap_or(i64::MIN);
    let early_arrivals: u64 = inputs
        .values()
        .map(|card| {
            card.reviews
                .iter()
                .filter(|review| {
                    review.time_ms <= cutoff && arrived_after.contains(&review.review_id)
                })
                .count() as u64
        })
        .sum();
    reviews_after(inputs, cutoff_ms) + early_arrivals
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Grade, HistoryReview};
    use crate::model::{MODEL_DAY_MS, ModelFallback};

    fn runs() -> Vec<HistoryInstance> {
        (0..4)
            .map(|card| {
                let mut history = HistoryInstance::new(HistoryReview {
                    time_ms: card,
                    grade: Grade::Good,
                });
                for review in 1..5 {
                    history = history
                        .extended(HistoryReview {
                            time_ms: card + review * MODEL_DAY_MS,
                            grade: if review == 3 {
                                Grade::Again
                            } else {
                                Grade::Good
                            },
                        })
                        .unwrap();
                }
                history
            })
            .collect()
    }

    fn defaults(_: &ModelItems, _: u64) -> Result<ModelFit, ModelError> {
        Ok(ModelFit {
            parameters: MODEL_DEFAULT_PARAMETERS.to_vec(),
            fallback: ModelFallback::None,
        })
    }

    fn decide(incumbent: Option<ModelFitIncumbent>) -> ModelFitDecided {
        let runs = runs();
        let items = ModelItems::from_instances(&runs);
        model_fit_decide(
            &runs,
            &items,
            &[1, 2],
            NonZeroUsize::new(2).unwrap(),
            &|| {},
            incumbent,
            ModelFitRequest::Asked,
            defaults,
        )
        .unwrap()
    }

    #[test]
    fn a_model_in_use_that_cannot_be_scored_is_no_candidate_and_the_best_fit_is_adopted() {
        let decided = decide(Some(ModelFitIncumbent {
            event_id: "m-test".to_string(),
            score: Err("test-reason".to_string()),
        }));
        let ModelFitEvent::Adopted(fit) = decided.event else {
            panic!("adopted: {:?}", decided.event)
        };
        assert_eq!(
            fit.replaced, None,
            "nothing was weighed, so nothing is recorded as replaced"
        );
        assert_eq!(fit.seed, Some(1));
        assert_eq!(
            decided.incumbent.unwrap().score,
            Err("test-reason".to_string())
        );
    }

    #[test]
    fn a_model_in_use_that_does_as_well_is_kept_with_both_scores_on_record() {
        let runs = runs();
        let items = ModelItems::from_instances(&runs);
        let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
        let score = ModelFitScore {
            loss: model_loss(&items, &model).unwrap(),
            kind: model_fit_kind(&model).unwrap(),
            fitted: true,
        };
        let decided = decide(Some(ModelFitIncumbent {
            event_id: "m-test".to_string(),
            score: Ok(score),
        }));
        let ModelFitEvent::Kept(kept) = decided.event else {
            panic!("kept: {:?}", decided.event)
        };
        assert_eq!(kept.model_fit_event_id, "m-test");
        assert_eq!(
            (kept.incumbent_loss, kept.best_loss),
            (score.loss, score.loss)
        );
        assert_eq!(kept.incumbent_kind, model_fit_kind_event(score.kind));
        assert!(kept.write_check().is_ok());
    }
}
