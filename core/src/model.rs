//! The memory model: FSRS-7 on exact elapsed time, fitted and run as the research driver (`research/fsrs-driver/src/lib.rs`) runs it, which is how the model was validated (condition C4 of the backtest).
//!
//! Elapsed times enter as integer milliseconds and become days only at the call into the library.

use fsrs::{
    CardPrefix, CardPrefixes, CardReviews, ComputeParametersInput, ComputeParametersVersion, FSRS,
    FSRSItem, FSRSReview, MemoryState, TrainingConfig, compute_parameters_from_card_prefixes,
};

use crate::history::{HistoryInstance, HistoryRun};

pub const MODEL_DAY_MS: i64 = 86_400_000;

/// The fsrs-rs git revision this build runs: the one `Cargo.toml` pins (a test holds the two together), recorded with every fit.
pub const MODEL_FSRS_REVISION: &str = "47b8a16fd7c670ba25c5a06dfd46609d8d212046";

/// How far ahead `ModelCrossing::find` looks for a crossing: 100 years.
pub const MODEL_CROSSING_HORIZON_MS: u64 = 100 * 365 * MODEL_DAY_MS as u64;

/// The library's default FSRS-7 parameters, for a collection that has no fit yet.
pub const MODEL_DEFAULT_PARAMETERS: [f32; 34] = fsrs::DEFAULT_PARAMETERS;

/// Elapsed time in the unit the library takes: days, as `f32`. The division is done in `f64` and rounded once, as the research package's gaps were (computed in `f64`, read by the driver as `f32`).
pub fn model_days(elapsed_ms: u64) -> f32 {
    (elapsed_ms as f64 / MODEL_DAY_MS as f64) as f32
}

/// A run of reviews as the library takes it: each review with the gap before it, the first with a gap of 0.
fn model_reviews(run: HistoryRun<'_>) -> Vec<FSRSReview> {
    run.reviews()
        .iter()
        .zip(run.gaps_ms())
        .map(|(review, gap_ms)| FSRSReview {
            rating: review.grade.rating(),
            delta_t: model_days(gap_ms),
        })
        .collect()
}

/// A card's memory after its history.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelState {
    inner: MemoryState,
}

impl ModelState {
    pub fn stability(&self) -> f32 {
        self.inner.stability
    }

    pub fn difficulty(&self) -> f32 {
        self.inner.difficulty
    }

    /// FSRS-7's fast stability component.
    pub fn stability_fast(&self) -> f32 {
        self.inner.stability_fast
    }
}

/// One training target: the review at `position` (1 or more) of instance `instance`, predicted from the reviews before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelTarget {
    pub instance: usize,
    pub position: usize,
}

/// What a fit trains on: every review after the first of every instance (condition C4 trains on all targets), each predicted from the reviews before it in its instance.
#[derive(Debug, Clone)]
pub struct ModelItems {
    prefixes: CardPrefixes,
    targets: Vec<ModelTarget>,
}

impl ModelItems {
    /// Built as the research package's `items_build` builds a request from its targets table, so the same instances in the same order give the same fit.
    ///
    /// The order of `instances` matters: an instance's index is its card id in the library, which orders the training batches. The research package numbers instances by Anki card id (as a number), then by time.
    ///
    /// Targets are sorted by answer time, ties by instance and then position (the targets table's order): the library weights an item by its position, so the order must be chronological. Instances with a single review have no target and are left out, keeping their index.
    pub fn from_instances(instances: &[HistoryInstance]) -> ModelItems {
        let mut keyed: Vec<(i64, ModelTarget)> = instances
            .iter()
            .enumerate()
            .flat_map(|(instance, history)| {
                history
                    .reviews()
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(move |(position, review)| {
                        (review.time_ms, ModelTarget { instance, position })
                    })
            })
            .collect();
        keyed.sort_by_key(|&(time_ms, target)| (time_ms, target.instance, target.position));
        let mut card_index: Vec<Option<u32>> = vec![None; instances.len()];
        let mut cards = Vec::new();
        for (instance, history) in instances.iter().enumerate() {
            if history.reviews().len() > 1 {
                card_index[instance] =
                    Some(u32::try_from(cards.len()).expect("fewer than 2^32 instances"));
                cards.push(CardReviews {
                    card_id: i64::try_from(instance).expect("fewer than 2^63 instances"),
                    reviews: model_reviews(history.run()),
                });
            }
        }
        let prefixes = keyed
            .iter()
            .map(|&(_, target)| CardPrefix {
                card_index: card_index[target.instance]
                    .expect("an instance with a target is a card"),
                len: u32::try_from(target.position + 1).expect("fewer than 2^32 reviews"),
            })
            .collect();
        ModelItems {
            prefixes: CardPrefixes { cards, prefixes },
            targets: keyed.into_iter().map(|(_, target)| target).collect(),
        }
    }

    /// The targets in the order the library receives them.
    pub fn targets(&self) -> &[ModelTarget] {
        &self.targets
    }
}

/// Whether a fit actually trained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFallback {
    None,
    /// The library judged the data too small and returned its default parameters unchanged.
    Default,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelFit {
    pub parameters: Vec<f32>,
    pub fallback: ModelFallback,
}

/// Fit FSRS-7 with the research driver's configuration: the library's default training settings (its own epochs and learning rate for FSRS-7, batch size 512, items with more than 256 reviews of history dropped) passed explicitly with the seed set, short-term memory on, scheduling penalties off.
pub fn model_fit(items: &ModelItems, seed: u64) -> Result<ModelFit, ModelError> {
    if items.targets.is_empty() {
        return Err(ModelError::FitNothing);
    }
    let input = ComputeParametersInput {
        model_version: ComputeParametersVersion::Fsrs7,
        enable_short_term: true,
        enable_sched_penalties: false,
        // Must be `Some`: with `None` the library keeps its internal defaults, which differ from what the research driver trained with (for FSRS-7, histories of up to 1024 reviews kept instead of 256).
        training_config: Some(TrainingConfig {
            seed,
            ..Default::default()
        }),
        ..Default::default()
    };
    let parameters =
        compute_parameters_from_card_prefixes(&items.prefixes, input).map_err(|error| {
            ModelError::FitFailed {
                detail: format!("{error:?}"),
            }
        })?;
    // The library checks the result only for infinities; building the model refuses NaN and anything it would clip.
    Model::new(&parameters).map_err(|error| ModelError::FitInvalid {
        detail: error.to_string(),
    })?;
    // The library returns its defaults instead of an error when it judges the data too small.
    let fallback = if parameters == MODEL_DEFAULT_PARAMETERS {
        ModelFallback::Default
    } else {
        ModelFallback::None
    };
    Ok(ModelFit {
        parameters,
        fallback,
    })
}

/// When recall falls below a threshold, as elapsed time since the last review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelCrossing {
    /// Recall is below the threshold straight after the review.
    AlreadyBelow,
    /// The first millisecond at which recall is below the threshold.
    At { elapsed_ms: u64 },
    /// Recall stays at or above the threshold for the whole horizon.
    NotWithin { horizon_ms: u64 },
}

impl ModelCrossing {
    /// Find the crossing of a non-increasing recall curve by bisection over whole milliseconds, up to `MODEL_CROSSING_HORIZON_MS`.
    pub fn find(recall: impl Fn(u64) -> f32, threshold: f32) -> ModelCrossing {
        if recall(0) < threshold {
            return ModelCrossing::AlreadyBelow;
        }
        if recall(MODEL_CROSSING_HORIZON_MS) >= threshold {
            return ModelCrossing::NotWithin {
                horizon_ms: MODEL_CROSSING_HORIZON_MS,
            };
        }
        // Invariant: recall(at_or_above) >= threshold > recall(below).
        let (mut at_or_above, mut below) = (0, MODEL_CROSSING_HORIZON_MS);
        while below - at_or_above > 1 {
            let middle = at_or_above + (below - at_or_above) / 2;
            if recall(middle) < threshold {
                below = middle;
            } else {
                at_or_above = middle;
            }
        }
        ModelCrossing::At { elapsed_ms: below }
    }
}

/// FSRS-7 with one set of parameters.
#[derive(Debug, Clone)]
pub struct Model {
    fsrs: FSRS,
}

impl Model {
    /// Only FSRS-7's 34 parameters (the library would also take FSRS-6's and quietly run that model instead), and only ones within the library's bounds (it would quietly clamp the rest), so the model that runs is the one recorded.
    pub fn new(parameters: &[f32]) -> Result<Model, ModelError> {
        if parameters.len() != MODEL_DEFAULT_PARAMETERS.len() {
            return Err(ModelError::ParameterCount {
                expected: MODEL_DEFAULT_PARAMETERS.len(),
                found: parameters.len(),
            });
        }
        let fsrs = FSRS::new(parameters).map_err(|error| ModelError::ParameterInvalid {
            detail: format!("{error:?}"),
        })?;
        let effective = fsrs_parameters(&fsrs)?;
        if let Some(index) =
            (0..parameters.len()).find(|&index| parameters[index] != effective[index])
        {
            return Err(ModelError::ParameterClipped {
                index,
                given: parameters[index],
                clipped: effective[index],
            });
        }
        Ok(Model { fsrs })
    }

    /// The memory state after a run of reviews: an instance, a prefix of one, or one extended by a hypothetical answer.
    ///
    /// The library starts the state from the first review's grade alone and steps it through each later review with that review's gap, which is the same walk its prefix prediction (what the research driver called) makes.
    pub fn state(&self, run: HistoryRun<'_>) -> Result<ModelState, ModelError> {
        let inner = self
            .fsrs
            .memory_state(
                FSRSItem {
                    reviews: model_reviews(run),
                },
                None,
            )
            .map_err(|error| ModelError::StateInvalid {
                detail: format!("{error:?}"),
            })?;
        Ok(ModelState { inner })
    }

    /// Predicted probability of recall `elapsed_ms` after the last review.
    pub fn recall(&self, state: &ModelState, elapsed_ms: u64) -> f32 {
        // The method, not the free function `fsrs::current_retrievability`, which ignores FSRS-7's fast stability component.
        self.fsrs
            .current_retrievability(state.inner, model_days(elapsed_ms))
    }

    pub fn crossing_time(&self, state: &ModelState, threshold: f32) -> ModelCrossing {
        ModelCrossing::find(|elapsed_ms| self.recall(state, elapsed_ms), threshold)
    }
}

/// The parameters a library model actually runs with, after its clamping. fsrs-rs exposes no accessor for them at this revision (`FSRS::parameters` is crate-private), so they are read from its derived `Debug` output (`FSRS { parameters: [..], version: .. }`); if that format changes, this fails rather than letting a clipped model through unchecked.
fn fsrs_parameters(fsrs: &FSRS) -> Result<Vec<f32>, ModelError> {
    let text = format!("{fsrs:?}");
    let unreadable = || ModelError::LibraryUnreadable {
        detail: format!("cannot read the parameters from {text:?}"),
    };
    let (_, rest) = text.split_once("parameters: [").ok_or_else(unreadable)?;
    let (list, _) = rest.split_once(']').ok_or_else(unreadable)?;
    let parameters = list
        .split(", ")
        .map(|value| value.parse::<f32>().map_err(|_| unreadable()))
        .collect::<Result<Vec<f32>, ModelError>>()?;
    if parameters.len() != MODEL_DEFAULT_PARAMETERS.len() {
        return Err(unreadable());
    }
    Ok(parameters)
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModelError {
    #[error("FSRS-7 takes {expected} parameters, got {found}")]
    ParameterCount { expected: usize, found: usize },
    #[error("the parameters are not valid FSRS-7 parameters: {detail}")]
    ParameterInvalid { detail: String },
    #[error(
        "parameter {index} is {given}, outside the library's bounds; it would run as {clipped}"
    )]
    ParameterClipped {
        index: usize,
        given: f32,
        clipped: f32,
    },
    #[error("internal error: the FSRS library's state could not be read: {detail}")]
    LibraryUnreadable { detail: String },
    #[error("the reviews give no finite memory state: {detail}")]
    StateInvalid { detail: String },
    #[error("there is nothing to fit: no instance has a review after its first")]
    FitNothing,
    #[error("training failed: {detail}")]
    FitFailed { detail: String },
    #[error("training produced unusable parameters: {detail}")]
    FitInvalid { detail: String },
}
