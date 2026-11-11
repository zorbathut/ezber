//! Where the model in use comes from, recorded as `model-fit` events: a fit of the store's reviews, or the parameters of a research frozen file. The model in use is the latest such event's. With none, nothing that needs a model runs: there is no implicit default model.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::card_history::CardInputs;
use crate::error::io_error;
use crate::event::{EventModelFit, EventModelGaps, EventModelName, EventModelSource};
use crate::event_ledger::{EventLedger, LedgerEntry};
use crate::history::{HistoryInstance, HistoryRowRole, history_row_role};
use crate::model::{
    MODEL_DEFAULT_PARAMETERS, MODEL_FSRS_REVISION, Model, ModelError, ModelFallback, ModelItems,
    model_fit,
};
use crate::settings::EventUnusable;
use crate::{Error, ErrorUser};

/// The research frozen-file format this reads (`research/frozen/*.json`, `format_version`).
const FROZEN_FORMAT_VERSION: i64 = 1;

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

#[derive(Deserialize)]
struct Frozen {
    format_version: i64,
    fsrs_revision: String,
    seed: u64,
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
}

/// The `model-fit` event loading condition C4 of a research frozen file. The file must be of the format this reads, fitted with the fsrs-rs revision this build runs, and its C4 must be FSRS-7 on exact gaps with parameters `Model::new` accepts.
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
    if frozen.format_version != FROZEN_FORMAT_VERSION {
        return Err(invalid(format!(
            "format version {} (this program reads {FROZEN_FORMAT_VERSION})",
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
    let canonical = std::fs::canonicalize(path).map_err(io_error(path))?;
    Ok(EventModelFit {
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
        seed: Some(frozen.seed),
        training_targets: condition.training_targets,
        training_instances: None,
        data_cutoff_ms: Some(frozen.cutoff_ms),
        fallback: false,
        client: None,
        extra: Default::default(),
    })
}

/// The `model-fit` event of a fit to `instances` (in `card_history::fit_instances` order) with `seed`. A fit the library abandons for its defaults is refused rather than recorded: it would replace a model fitted to more data (adopting the defaults is `model_default_event`, on purpose).
pub(crate) fn model_fit_event(
    instances: &[(i64, HistoryInstance)],
    seed: u64,
) -> Result<EventModelFit, Error> {
    let runs: Vec<HistoryInstance> = instances
        .iter()
        .map(|(_, instance)| instance.clone())
        .collect();
    let items = ModelItems::from_instances(&runs);
    let fit = model_fit(&items, seed).map_err(|error| match error {
        ModelError::FitNothing => ErrorUser::FitNothing.into(),
        other => Error::Internal(format!("fitting the model: {other}")),
    })?;
    if fit.fallback == ModelFallback::Default {
        return Err(ErrorUser::FitFallback.into());
    }
    let data_cutoff_ms = runs
        .iter()
        .map(HistoryInstance::last_review_ms)
        .max()
        .ok_or_else(|| Error::Internal("a fit with targets has no reviews".to_string()))?;
    Ok(EventModelFit {
        source: EventModelSource::Fit,
        model: Some(EventModelName::Fsrs7),
        gaps: Some(EventModelGaps::ExactDays),
        frozen_sha256: None,
        frozen_path: None,
        frozen_condition: None,
        fsrs_revision: MODEL_FSRS_REVISION.to_string(),
        parameters: fit.parameters,
        seed: Some(seed),
        training_targets: Some(items.targets().len() as u64),
        training_instances: Some(runs.len() as u64),
        data_cutoff_ms: Some(data_cutoff_ms),
        fallback: false,
        client: None,
        extra: Default::default(),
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
        training_targets: None,
        training_instances: None,
        data_cutoff_ms: None,
        fallback: false,
        client: None,
        extra: Default::default(),
    }
}

/// Graded reviews (Anki rows the history rule uses as reviews, and Ezber reviews) answered after `cutoff_ms`, or all of them when there is no cutoff: data the model in use has not seen.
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
            let ezber = card
                .reviews
                .iter()
                .filter(|review| review.time_ms > cutoff_ms)
                .count();
            (anki + ezber) as u64
        })
        .sum()
}
