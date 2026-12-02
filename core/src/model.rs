//! The memory model: FSRS-7 on exact elapsed time, fitted and run as the research driver (`research/fsrs-driver/src/lib.rs`) runs it, which is how the model was validated (condition C4 of the backtest).
//!
//! Elapsed times enter as integer milliseconds and become days only at the call into the library.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

use fsrs::{
    CardPrefix, CardPrefixes, CardReviews, ComputeParametersInput, ComputeParametersVersion, FSRS,
    FSRSItem, FSRSReview, MemoryState, TrainingConfig, compute_parameters_from_card_prefixes,
};

use crate::history::{Grade, HistoryInstance, HistoryRun};
use crate::model_fingerprint::{ModelFitKind, model_fit_kind};

pub const MODEL_DAY_MS: i64 = 86_400_000;

/// The fsrs-rs git revision this build runs: the one `Cargo.toml` pins (a test holds the two together), recorded with every fit.
pub const MODEL_FSRS_REVISION: &str = "47b8a16fd7c670ba25c5a06dfd46609d8d212046";

/// How far ahead `ModelCrossing::find` looks for a crossing: 100 years.
pub const MODEL_CROSSING_HORIZON_MS: u64 = 100 * 365 * MODEL_DAY_MS as u64;

/// The retention `Model::state_after` passes the library, which uses it only for the intervals it returns beside the states, never read here; any valid value gives the same states.
const MODEL_STEP_RETENTION: f32 = 0.9;

/// The range the library holds a state's difficulty to, both ends included: fsrs-rs's `D_MIN` and `D_MAX`, crate-private at this revision; a test holds the two together.
pub const MODEL_DIFFICULTY_RANGE: [f32; 2] = [1.0, 10.0];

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
    /// A state stored outside a model's walk, such as a state of the efficiency table's grid read back from the index (`efficiency::EfficiencyTable`).
    pub fn new(stability: f32, difficulty: f32, stability_fast: f32) -> ModelState {
        ModelState {
            inner: MemoryState {
                stability,
                difficulty,
                stability_fast,
            },
        }
    }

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

    /// Whether the library would train on these items, by its own rule (`training_card_prefixes.rs` at the pinned revision): it returns its default parameters instead when there are fewer than `MODEL_FIT_TARGETS_MIN` targets, or when every target is the first review of its card a day or more after the one before (each prefix holds exactly one gap of a day or more). A test holds this to what the library does.
    pub fn fit_enough(&self) -> Result<(), ModelFitTooLittle> {
        let prefixes = &self.prefixes.prefixes;
        if prefixes.len() < MODEL_FIT_TARGETS_MIN {
            return Err(ModelFitTooLittle::Targets {
                targets: prefixes.len(),
            });
        }
        let long_term = |prefix: &CardPrefix| {
            self.prefixes.cards[prefix.card_index as usize].reviews[..prefix.len as usize]
                .iter()
                .filter(|review| review.delta_t >= 1.0)
                .count()
        };
        if prefixes.iter().all(|prefix| long_term(prefix) == 1) {
            return Err(ModelFitTooLittle::FirstLongTermOnly);
        }
        Ok(())
    }
}

/// The fewest targets the library trains on: fsrs-rs's `MIN_ITEMS_TO_TRAIN`, crate-private at the pinned revision (a test holds the two together).
pub const MODEL_FIT_TARGETS_MIN: usize = 64;

/// Why the library would return its defaults for a fit instead of training (`ModelItems::fit_enough`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ModelFitTooLittle {
    #[error(
        "there are {targets} reviews to learn from (every review after a card's first), and a fit needs at least {MODEL_FIT_TARGETS_MIN}"
    )]
    Targets { targets: usize },
    #[error(
        "no card has been reviewed on two later days yet, which a fit needs to learn how memory holds over days"
    )]
    FirstLongTermOnly,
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

/// Predictions are clipped to `[MODEL_LOSS_CLIP, 1 - MODEL_LOSS_CLIP]` before they are scored, as the research package clips them (`metrics.CLIP`), so that a prediction of exactly 0 or 1 costs a large finite amount.
pub const MODEL_LOSS_CLIP: f64 = 1e-6;

/// The log loss of one prediction: natural log, the prediction clipped.
fn model_loss_one(recalled: bool, p: f32) -> f64 {
    let p = f64::from(p).clamp(MODEL_LOSS_CLIP, 1.0 - MODEL_LOSS_CLIP);
    if recalled { -p.ln() } else { -(1.0 - p).ln() }
}

/// The mean log loss of `model` over `items`' targets, each predicted from its true history (the reviews before it in its instance), summed in `f64` in the targets' order. This is the loss every fit is judged by: the research package's in-sample loss of a frozen condition is the same mean (`research/src/shuhari_research/forward.py`, `training_loss`), and an ignored parity test holds the two together on the owner's snapshot.
///
/// The predictions are the library's walk over each card's reviews (`predict_retrievability_from_card_prefixes`), the call the research driver's `predict` makes, so they are its predictions bit for bit. A target is recalled unless its grade is Again.
pub fn model_loss(items: &ModelItems, model: &Model) -> Result<f64, ModelError> {
    if items.targets.is_empty() {
        return Err(ModelError::LossNothing);
    }
    let cards = &items.prefixes.cards;
    let p = model
        .fsrs
        .predict_retrievability_from_card_prefixes(cards, &items.prefixes.prefixes, |_| true)
        .map_err(|error| ModelError::PredictFailed {
            detail: format!("{error:?}"),
        })?;
    if p.len() != items.prefixes.prefixes.len() {
        return Err(ModelError::PredictFailed {
            detail: format!(
                "{} predictions for {} targets",
                p.len(),
                items.prefixes.prefixes.len()
            ),
        });
    }
    let mut total = 0.0f64;
    for (prefix, &p) in items.prefixes.prefixes.iter().zip(&p) {
        if !(0.0..=1.0).contains(&p) {
            return Err(ModelError::PredictFailed {
                detail: format!("a prediction of {p} is not a probability"),
            });
        }
        let review = &cards[prefix.card_index as usize].reviews[prefix.len as usize - 1];
        total += model_loss_one(review.rating > 1, p);
    }
    Ok(total / p.len() as f64)
}

/// **[measured]** How many seeds a fit tries by default: on the owner's history, the lowest training loss of 40 seeds did best out of sample (design section 15).
pub const MODEL_FIT_SEEDS_DEFAULT: u64 = 40;

/// The most seeds one fit tries: each is a full training run, and the event that records the fit lists them all.
pub const MODEL_FIT_SEEDS_MAX: u64 = 1000;

/// The most fits run at once. Each concurrent fit holds its own copy of the training set while it trains, and keeps `MODEL_FIT_THREADS_PER_FIT` processors busy, so beyond this memory grows with no gain on a typical machine.
pub const MODEL_FIT_THREADS_MAX: usize = 8;

/// The threads one fit keeps busy: the one that trains, and a helper fsrs-rs starts beside it at the pinned revision to lay out the batches ahead of use (`training_windowed.rs`, `analytic_v6/worker.rs`), on any machine with two processors or more.
pub const MODEL_FIT_THREADS_PER_FIT: usize = 2;

/// The seeds a fit of `count` seeds tries: 1 to `count`; refused for none or more than `MODEL_FIT_SEEDS_MAX`.
pub fn model_fit_seeds(count: u64) -> Result<Vec<u64>, ModelError> {
    if !(1..=MODEL_FIT_SEEDS_MAX).contains(&count) {
        return Err(ModelError::FitSeeds {
            detail: format!("{count} seeds; a fit tries 1 to {MODEL_FIT_SEEDS_MAX}"),
        });
    }
    Ok((1..=count).collect())
}

/// How many fits to run at once on a machine with `available` processors: all of them, up to `MODEL_FIT_THREADS_MAX`.
pub fn model_fit_threads(available: NonZeroUsize) -> NonZeroUsize {
    available.min(NonZeroUsize::new(MODEL_FIT_THREADS_MAX).expect("the cap is not zero"))
}

/// A seed's fit that trained: its parameters, its loss on the items fitted, and its kind.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSeedTrained {
    pub parameters: Vec<f32>,
    pub loss: f64,
    pub kind: ModelFitKind,
}

/// What one seed's fit came to. Only a fit that trained can be chosen.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelSeedOutcome {
    Trained(ModelSeedTrained),
    /// The library returned its default parameters (see `ModelFallback::Default`).
    FellBack,
    /// Training failed, or gave parameters this build refuses or that predict nothing usable: why.
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelSeedFit {
    pub seed: u64,
    pub outcome: ModelSeedOutcome,
}

impl ModelSeedFit {
    pub fn trained(&self) -> Option<&ModelSeedTrained> {
        match &self.outcome {
            ModelSeedOutcome::Trained(trained) => Some(trained),
            _ => None,
        }
    }
}

/// The fits of several seeds, in the order the seeds were given.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFitBest {
    tried: Vec<ModelSeedFit>,
}

impl ModelFitBest {
    /// Fits made elsewhere, such as a stand-in in a test of the choice between fits.
    pub fn new(tried: Vec<ModelSeedFit>) -> ModelFitBest {
        ModelFitBest { tried }
    }

    pub fn tried(&self) -> &[ModelSeedFit] {
        &self.tried
    }

    /// The trained fit with the lowest loss, a tie going to the lowest seed; None if none trained.
    pub fn chosen(&self) -> Option<&ModelSeedFit> {
        self.chosen_of_kind(|_| true)
    }

    /// The same, among the fits whose kind `kind` accepts.
    pub fn chosen_of_kind(&self, kind: impl Fn(ModelFitKind) -> bool) -> Option<&ModelSeedFit> {
        self.tried
            .iter()
            .filter_map(|tried| tried.trained().map(|trained| (trained, tried)))
            .filter(|(trained, _)| kind(trained.kind))
            .min_by(|(a, x), (b, y)| a.loss.total_cmp(&b.loss).then(x.seed.cmp(&y.seed)))
            .map(|(_, tried)| tried)
    }
}

/// One seed's fit with `fit`, scored: a fit that errs or whose parameters cannot be scored is a failure of that seed, not of the whole fit.
fn model_seed_fit(
    items: &ModelItems,
    seed: u64,
    fit: &(impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync),
) -> ModelSeedFit {
    let scored = || -> Result<ModelSeedOutcome, ModelError> {
        let fitted = fit(items, seed)?;
        if fitted.fallback == ModelFallback::Default {
            return Ok(ModelSeedOutcome::FellBack);
        }
        let model = Model::new(&fitted.parameters)?;
        Ok(ModelSeedOutcome::Trained(ModelSeedTrained {
            loss: model_loss(items, &model)?,
            kind: model_fit_kind(&model)?,
            parameters: fitted.parameters,
        }))
    };
    ModelSeedFit {
        seed,
        outcome: scored().unwrap_or_else(|error| ModelSeedOutcome::Failed {
            reason: error.to_string(),
        }),
    }
}

/// Fits `items` once per seed with `fit` (`model_fit`, or a stand-in in tests), on up to `threads` threads, and scores each fit that trained with `model_loss` and `model_fingerprint::model_fit_kind`. A seed that fails is reported in its place and the others still count. The result depends only on the seeds and the fits, not on which thread finished first. Every thread it spawns calls `worker_start` before any work: the caller's per-thread setup, such as a priority the platform does not pass on to new threads.
///
/// Refused before any fit: no seed, a seed given twice, more than `MODEL_FIT_SEEDS_MAX`, or items with no target. Once started it runs to the end: there is no way to stop it early.
pub fn model_fit_best(
    items: &ModelItems,
    seeds: &[u64],
    threads: NonZeroUsize,
    worker_start: &(dyn Fn() + Sync),
    fit: impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync,
) -> Result<ModelFitBest, ModelError> {
    if seeds.is_empty() || seeds.len() as u64 > MODEL_FIT_SEEDS_MAX {
        return Err(ModelError::FitSeeds {
            detail: format!(
                "{} seeds; a fit tries 1 to {MODEL_FIT_SEEDS_MAX}",
                seeds.len()
            ),
        });
    }
    let mut distinct = seeds.to_vec();
    distinct.sort_unstable();
    if let Some(pair) = distinct.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(ModelError::FitSeeds {
            detail: format!("seed {} is given twice", pair[0]),
        });
    }
    if items.targets.is_empty() {
        return Err(ModelError::FitNothing);
    }
    // Workers take the next seed from a shared counter and keep their results with each seed's place, so the order is restored afterwards.
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, ModelSeedFit)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.get().min(seeds.len()))
            .map(|_| {
                scope.spawn(|| {
                    worker_start();
                    let mut mine = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&seed) = seeds.get(index) else {
                            return mine;
                        };
                        mine.push((index, model_seed_fit(items, seed, &fit)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_by_key(|(index, _)| *index);
    Ok(ModelFitBest {
        tried: done.into_iter().map(|(_, tried)| tried).collect(),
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

    /// The moment of the crossing for a card last reviewed at `last_review_ms`: the review itself when recall is below the threshold from it on, saturating at the end of time; None if not within the horizon.
    pub fn moment_ms(self, last_review_ms: i64) -> Option<i64> {
        match self {
            ModelCrossing::AlreadyBelow => Some(last_review_ms),
            ModelCrossing::At { elapsed_ms } => {
                Some(last_review_ms.saturating_add_unsigned(elapsed_ms))
            }
            ModelCrossing::NotWithin { .. } => None,
        }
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

    /// The memory state after one more review graded `grade`, `elapsed_ms` after the review that left `state`: the state of the run extended by that review, bit for bit (the library's one step, which its walk over a run takes for every review after the first), without walking the run again.
    pub fn state_after(
        &self,
        state: &ModelState,
        elapsed_ms: u64,
        grade: Grade,
    ) -> Result<ModelState, ModelError> {
        let next = self
            .fsrs
            .next_states_with_elapsed_days(
                Some(state.inner),
                MODEL_STEP_RETENTION,
                model_days(elapsed_ms),
            )
            .map_err(|error| ModelError::StateInvalid {
                detail: format!("{error:?}"),
            })?;
        let item = match grade {
            Grade::Again => next.again,
            Grade::Hard => next.hard,
            Grade::Good => next.good,
            Grade::Easy => next.easy,
        };
        Ok(ModelState { inner: item.memory })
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
    #[error("the seeds to fit with are unusable: {detail}")]
    FitSeeds { detail: String },
    #[error("there is no target to score")]
    LossNothing,
    #[error("predicting the targets failed: {detail}")]
    PredictFailed { detail: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loss_of_one_prediction_is_its_negative_log_likelihood_clipped() {
        assert_eq!(model_loss_one(true, 0.5), std::f64::consts::LN_2);
        assert_eq!(model_loss_one(false, 0.5), std::f64::consts::LN_2);
        assert_eq!(model_loss_one(true, 0.25), -(0.25f64.ln()));
        assert_eq!(model_loss_one(false, 0.25), -(0.75f64.ln()));
        // Certain and wrong costs about -ln(1e-6), 13.8, not infinity; as in the research package, the clipped prediction is subtracted from 1, not the clip taken as it is.
        assert_eq!(
            model_loss_one(false, 1.0),
            -((1.0 - (1.0 - MODEL_LOSS_CLIP)).ln())
        );
        assert_eq!(model_loss_one(true, 0.0), -(MODEL_LOSS_CLIP.ln()));
        assert_eq!(model_loss_one(true, 1.0), -((1.0 - MODEL_LOSS_CLIP).ln()));
    }
}

#[cfg(test)]
mod tests_fit_enough {
    use super::*;
    use crate::history::{HistoryInstance, HistoryReview};

    /// `cards` learning runs of `reviews` reviews each, a day or more apart, some failed.
    fn items(cards: i64, reviews: i64) -> ModelItems {
        let runs: Vec<HistoryInstance> = (0..cards)
            .map(|card| {
                let mut time_ms = card * 1_000;
                let mut run = HistoryInstance::new(HistoryReview {
                    time_ms,
                    grade: Grade::Good,
                });
                for review in 1..reviews {
                    time_ms += (1 + (card + review) % 3) * MODEL_DAY_MS;
                    let grade = if (card + review) % 4 == 0 {
                        Grade::Again
                    } else {
                        Grade::Good
                    };
                    run = run.extended(HistoryReview { time_ms, grade }).unwrap();
                }
                run
            })
            .collect();
        ModelItems::from_instances(&runs)
    }

    /// Whether the library trained on `items` or returned its defaults.
    fn trains(items: &ModelItems) -> bool {
        model_fit(items, 1).unwrap().fallback == ModelFallback::None
    }

    #[test]
    fn fit_enough_says_what_the_library_does() {
        // 63 targets: too few; 64: enough.
        let few = items(21, 4);
        assert_eq!(few.targets().len(), MODEL_FIT_TARGETS_MIN - 1);
        assert_eq!(
            few.fit_enough(),
            Err(ModelFitTooLittle::Targets {
                targets: MODEL_FIT_TARGETS_MIN - 1
            })
        );
        assert!(!trains(&few));
        let enough = items(16, 5);
        assert_eq!(enough.targets().len(), MODEL_FIT_TARGETS_MIN);
        assert_eq!(enough.fit_enough(), Ok(()));
        assert!(trains(&enough));
        // Many targets, but each the first review of its card a day or more on.
        let first = items(80, 2);
        assert_eq!(
            first.fit_enough(),
            Err(ModelFitTooLittle::FirstLongTermOnly)
        );
        assert!(!trains(&first));
        // Exactly one review a day or more on in every target but those with none, the same day's: enough, for the library as for the rule.
        let same_day = items_spaced(32, &[10 * 60_000, MODEL_DAY_MS]);
        assert_eq!(same_day.targets().len(), MODEL_FIT_TARGETS_MIN);
        assert_eq!(same_day.fit_enough(), Ok(()));
        assert!(trains(&same_day));
    }

    /// `cards` learning runs, each a first review and then one after each of `gaps_ms`, some failed.
    fn items_spaced(cards: i64, gaps_ms: &[i64]) -> ModelItems {
        let runs: Vec<HistoryInstance> = (0..cards)
            .map(|card| {
                let mut time_ms = card * 1_000;
                let mut run = HistoryInstance::new(HistoryReview {
                    time_ms,
                    grade: Grade::Good,
                });
                for (index, gap_ms) in gaps_ms.iter().enumerate() {
                    time_ms += gap_ms;
                    let grade = if (card + index as i64) % 3 == 0 {
                        Grade::Again
                    } else {
                        Grade::Good
                    };
                    run = run.extended(HistoryReview { time_ms, grade }).unwrap();
                }
                run
            })
            .collect();
        ModelItems::from_instances(&runs)
    }
}
