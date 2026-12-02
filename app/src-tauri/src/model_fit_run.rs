//! The app fits the model on a worker thread: when asked (Home's button, `AppState::model_fit_start`), and by itself when the refit rule says a fit is due (`shuhari_core::model_source::model_refit_due`), which it checks at start-up, after an import and at each of Home's readings of the status, never after a review (`AppState::model_fit_kick`). The session's lock is held only to take the job and to store the outcome, never while the seeds are fitted, so reviewing goes on meanwhile.
//!
//! **When a fit lands.** A fit asked for is stored as soon as it ends: the button is on Home. An automatic fit's run is kept when it ends (`ModelFitState::Finished`) and stored at Home's next reading of the status (`AppState::model_fit_finished_store`), so that the model never changes by itself in the middle of a sitting; it is checked for being out of date then. Storing a fit that made a new model the model in use starts the efficiency table's build for it in the same step, so that a sitting started at once has a table to read.
//!
//! **One at a time, and before the efficiency table.** A second fit is never started while one runs or waits to be stored (a second press is an expected race and changes nothing). While a fit runs, no efficiency table is built (`AppState::efficiency_kick` starts none), and a fit waits for a table build already under way to end (both hold the app's background lock while they compute), so the two never compete for the processors and a table is never built for a model about to be replaced.
//!
//! **Out of date, and the latch.** A fit whose job went out of date while it ran (the model in use changed, or an import changed Anki's history: `shuhari_core::session::SessionFitOutOfDate`) is not recorded. One asked for starts again from a new job at once; an automatic one starts again at the same reading if one is still due. After `MODEL_FIT_ATTEMPTS_MAX` such fits in a row, or after a fit fails or panics, the fit ends as failed, with why on Home and in the app's log; an automatic failure also sets a latch for this process (`ModelFitLatch`), so that a fit that cannot succeed is not started again at every reading.
//!
//! This is not built on `efficiency_build` though the shape is alike: a build is keyed by what it builds for and retried by Home's every reading of the status, while a fit is started by a press or by the due rule, reports progress and an outcome, and lands at a moment of its own; what they share is the catching of panics, a few lines each.

use std::num::NonZeroUsize;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use shuhari_core::Error;
use shuhari_core::event::{EventBody, EventModelFitKeptReason};
use shuhari_core::model::{MODEL_FIT_THREADS_PER_FIT, model_fit_threads};
use shuhari_core::model_source::{ModelFitKeptReason, ModelFitRequest};
use shuhari_core::session::{SessionFitJob, SessionFitRun, SessionFitStored, SessionModelRefit};

use crate::background::{background_compute, priority_lower};
use crate::commands::panic_text;
use crate::dto::{
    ErrorReport, ModelFitInUseInstead, ModelFitOutcome, ModelFitRun, ModelFitRunRequest,
};

/// How many processors a fit leaves to the window and to a review sitting, when there are enough for one fit beside them.
pub const MODEL_FIT_PROCESSORS_SPARED: usize = 2;

/// How many fits in a row may find their job out of date when they end before the fitting gives up.
pub const MODEL_FIT_ATTEMPTS_MAX: u32 = 8;

/// Fits a job. The app's (`model_fit_runner_default`) trains for real at low priority; a test stands in its own, to fail, panic, fit with a stand-in or wait for its signal.
pub type ModelFitRunner =
    Arc<dyn Fn(&SessionFitJob) -> Result<SessionFitRun, ErrorReport> + Send + Sync>;

/// How many fits the app runs at once on a machine with `available` processors: as many as leave `MODEL_FIT_PROCESSORS_SPARED` processors free, each keeping `model::MODEL_FIT_THREADS_PER_FIT` busy, up to the core's cap (`model::model_fit_threads`); and always one, which on fewer than four processors leaves fewer free.
pub fn model_fit_threads_app(available: NonZeroUsize) -> NonZeroUsize {
    let fits =
        available.get().saturating_sub(MODEL_FIT_PROCESSORS_SPARED) / MODEL_FIT_THREADS_PER_FIT;
    NonZeroUsize::new(fits)
        .unwrap_or(NonZeroUsize::MIN)
        .min(model_fit_threads(available))
}

/// Trains for real, `model_fit_threads_app` fits at once, at the lowest priority (`background::background_compute`).
pub fn model_fit_runner_default() -> ModelFitRunner {
    Arc::new(|job| {
        let available = std::thread::available_parallelism()
            .map_err(|error| ErrorReport::internal(format!("counting processors: {error}")))?;
        let fits = model_fit_threads_app(available);
        // A panic is raised again on the worker, whose catch reports it as the fit's failure.
        background_compute("model-fit-compute", || Ok(job.run(fits, &priority_lower)?))
    })
}

/// What the refit rule said at a reading, as the app's fitting reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFitRule {
    pub due: bool,
    /// The attempt or load the rule counts from (`shuhari_core::model_source::ModelRefitSince`).
    pub since_event_id: Option<String>,
    pub reviews_since: u64,
    pub refit_after_reviews: u64,
}

impl ModelFitRule {
    pub fn of(refit: &SessionModelRefit) -> ModelFitRule {
        ModelFitRule {
            due: refit.due.is_due(),
            since_event_id: refit.since.as_ref().map(|since| since.event_id.clone()),
            reviews_since: refit.reviews_since,
            refit_after_reviews: refit.refit_after_reviews,
        }
    }
}

/// Holds automatic fits back after one failed, or after `MODEL_FIT_ATTEMPTS_MAX` in a row were out of date: set from the rule as it read when that fit started, it holds while the rule counts from the same attempt or load and fewer than the setting's count of reviews more have accrued; with a setting of 0, which only a first fit is due under, until the attempt or load changes. It lives in this process only: a restart tries again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFitLatch {
    since_event_id: Option<String>,
    reviews_since: u64,
}

impl ModelFitLatch {
    pub fn at(rule: &ModelFitRule) -> ModelFitLatch {
        ModelFitLatch {
            since_event_id: rule.since_event_id.clone(),
            reviews_since: rule.reviews_since,
        }
    }

    pub fn holds(&self, rule: &ModelFitRule) -> bool {
        self.since_event_id == rule.since_event_id
            && (rule.refit_after_reviews == 0
                || rule.reviews_since < self.reviews_since.saturating_add(rule.refit_after_reviews))
    }
}

/// Where the app's fitting stands.
#[derive(Debug)]
pub enum ModelFitState {
    Idle,
    /// A fit is under way: started, and once its job is taken, with how many seeds, the count of those done going up as it runs.
    Running {
        request: ModelFitRequest,
        job: Option<ModelFitRunning>,
    },
    /// An automatic fit's run, ended, waiting for Home's next reading of the status to store it.
    Finished {
        run: Box<SessionFitRun>,
        job: Option<ModelFitRunning>,
    },
    Failed {
        message: String,
    },
    /// The last fit was recorded at `time_ms` as the event `event_id`.
    Done {
        adopted: bool,
        kept_reason: Option<ModelFitKeptReason>,
        time_ms: i64,
        event_id: String,
    },
}

#[derive(Clone, Debug)]
pub struct ModelFitRunning {
    pub seeds_total: usize,
    pub seeds_done: Arc<AtomicUsize>,
}

impl ModelFitState {
    /// What Home is told, against the model in use as the reading found it (its event id and time): an adopted fit that is not that model names it, as a model received from another store and stamped later sorts after the fit, which may have arrived since the fit was stored. A run waiting to be stored reads as running: Home's reading stores it before it is told anything.
    pub fn dto(&self, in_use: Option<(&str, i64)>) -> ModelFitRun {
        let running = |request, job: &Option<ModelFitRunning>| ModelFitRun::Running {
            request: request_dto(request),
            seeds_done: job
                .as_ref()
                .map(|job| job.seeds_done.load(Ordering::Relaxed) as u64),
            seeds_total: job.as_ref().map(|job| job.seeds_total as u64),
        };
        match self {
            ModelFitState::Idle => ModelFitRun::Idle,
            ModelFitState::Running { request, job } => running(*request, job),
            ModelFitState::Finished { job, .. } => running(ModelFitRequest::Automatic, job),
            ModelFitState::Failed { message } => ModelFitRun::Failed {
                message: message.clone(),
            },
            ModelFitState::Done {
                adopted,
                kept_reason,
                time_ms,
                event_id,
            } => ModelFitRun::Done {
                in_use_instead: in_use
                    .filter(|(in_use_id, _)| *adopted && in_use_id != event_id)
                    .map(|(in_use_id, in_use_ms)| ModelFitInUseInstead {
                        event_id: in_use_id.to_string(),
                        time_ms: in_use_ms,
                    }),
                outcome: match (adopted, kept_reason) {
                    (true, _) => ModelFitOutcome::Adopted,
                    (false, Some(ModelFitKeptReason::AutomaticKindGuard)) => {
                        ModelFitOutcome::KeptKindGuard
                    }
                    (false, _) => ModelFitOutcome::KeptMargin,
                },
                time_ms: *time_ms,
            },
        }
    }
}

pub fn request_dto(request: ModelFitRequest) -> ModelFitRunRequest {
    match request {
        ModelFitRequest::Asked => ModelFitRunRequest::Asked,
        ModelFitRequest::Automatic => ModelFitRunRequest::Automatic,
    }
}

/// How a fit's worker ended, when it did not fail: a fit asked for, stored; an automatic fit's run, to be stored at Home's next reading.
pub enum ModelFitWorked {
    Stored(ModelFitStoredSummary),
    Finished(Box<SessionFitRun>),
}

/// The app's fitting: where it stands, and what holds automatic fits back.
#[derive(Debug)]
pub struct ModelFitControl {
    pub state: ModelFitState,
    /// For the automatic fit under way or waiting: the latch it sets if it fails, from the rule as it read when the fit started.
    latch_pending: Option<ModelFitLatch>,
    latch: Option<ModelFitLatch>,
    /// Automatic fits in a row found out of date when Home's reading stored them.
    out_of_date: u32,
}

impl Default for ModelFitControl {
    fn default() -> Self {
        ModelFitControl {
            state: ModelFitState::Idle,
            latch_pending: None,
            latch: None,
            out_of_date: 0,
        }
    }
}

impl ModelFitControl {
    /// Whether a fit is under way or waiting to be stored.
    pub fn busy(&self) -> bool {
        matches!(
            self.state,
            ModelFitState::Running { .. } | ModelFitState::Finished { .. }
        )
    }

    /// Whether to start an automatic fit at a reading of the rule: when it is due, no fit is under way or waiting, and the latch does not hold. A latch that no longer holds is lifted.
    pub fn automatic_wanted(&mut self, rule: &ModelFitRule) -> bool {
        if self.busy() {
            return false;
        }
        if let Some(latch) = &self.latch {
            if latch.holds(rule) {
                return false;
            }
            self.latch = None;
        }
        rule.due
    }

    /// Marks a fit started: an automatic one with the rule it started at, a fit asked for with none.
    pub fn started(&mut self, request: ModelFitRequest, rule: Option<&ModelFitRule>) {
        self.state = ModelFitState::Running { request, job: None };
        self.latch_pending = rule.map(ModelFitLatch::at);
    }

    /// The job taken: from now on Home sees its seeds counted.
    pub fn job_taken(&mut self, running: ModelFitRunning) {
        if let ModelFitState::Running { job, .. } = &mut self.state {
            *job = Some(running);
        }
    }

    /// The worker ended with `worked`. Returns whether a new model became the model in use.
    pub fn ended(&mut self, worked: Result<ModelFitWorked, ErrorReport>) -> bool {
        let job = match &mut self.state {
            ModelFitState::Running { job, .. } => job.take(),
            _ => None,
        };
        match worked {
            Ok(ModelFitWorked::Stored(stored)) => self.stored(stored),
            Ok(ModelFitWorked::Finished(run)) => {
                self.state = ModelFitState::Finished { run, job };
                false
            }
            Err(error) => {
                self.failed(error);
                false
            }
        }
    }

    /// Takes the automatic fit's run waiting to be stored, if any; the fit stays busy until `finished_stored`.
    pub fn finished_take(&mut self) -> Option<Box<SessionFitRun>> {
        match std::mem::replace(&mut self.state, ModelFitState::Idle) {
            ModelFitState::Finished { run, job } => {
                self.state = ModelFitState::Running {
                    request: ModelFitRequest::Automatic,
                    job,
                };
                Some(run)
            }
            other => {
                self.state = other;
                None
            }
        }
    }

    /// What storing the run `finished_take` gave came to. Out of date, it is counted, and the fitting gives up at `MODEL_FIT_ATTEMPTS_MAX` in a row; otherwise it is idle, and the same reading starts another fit if one is still due. Returns whether a new model became the model in use.
    pub fn finished_stored(
        &mut self,
        outcome: Result<ModelFitStoreOutcome<ModelFitStoredSummary>, ErrorReport>,
    ) -> bool {
        match outcome {
            Ok(ModelFitStoreOutcome::Stored(stored)) => self.stored(stored),
            Ok(ModelFitStoreOutcome::OutOfDate) => {
                self.out_of_date += 1;
                if self.out_of_date >= MODEL_FIT_ATTEMPTS_MAX {
                    self.failed(ErrorReport::internal(format!(
                        "the model or the history changed during each of {MODEL_FIT_ATTEMPTS_MAX} fits in a row"
                    )));
                } else {
                    self.state = ModelFitState::Idle;
                }
                false
            }
            Err(error) => {
                self.failed(error);
                false
            }
        }
    }

    fn stored(&mut self, stored: ModelFitStoredSummary) -> bool {
        self.state = ModelFitState::Done {
            adopted: stored.adopted,
            kept_reason: stored.kept_reason,
            time_ms: stored.time_ms,
            event_id: stored.event_id,
        };
        self.latch_pending = None;
        self.latch = None;
        self.out_of_date = 0;
        stored.adopted
    }

    /// Ends as failed; an automatic fit sets the latch.
    fn failed(&mut self, error: ErrorReport) {
        eprintln!("shuhari: fitting the model failed: {}", error.message);
        self.state = ModelFitState::Failed {
            message: error.message,
        };
        if let Some(latch) = self.latch_pending.take() {
            self.latch = Some(latch);
        }
        self.out_of_date = 0;
    }
}

/// What `store` reports: a fit recorded, or not because its job went out of date.
pub enum ModelFitStoreOutcome<T> {
    Stored(T),
    OutOfDate,
}

/// A fit asked for: `take` the job, `run` it, `store` the outcome; while the outcome comes back out of date, again, at most `MODEL_FIT_ATTEMPTS_MAX` times.
pub fn model_fit_loop<J, R, T>(
    mut take: impl FnMut() -> Result<J, ErrorReport>,
    mut run: impl FnMut(&J) -> Result<R, ErrorReport>,
    mut store: impl FnMut(R) -> Result<ModelFitStoreOutcome<T>, ErrorReport>,
) -> Result<T, ErrorReport> {
    for _ in 0..MODEL_FIT_ATTEMPTS_MAX {
        let job = take()?;
        let outcome = run(&job)?;
        match store(outcome)? {
            ModelFitStoreOutcome::Stored(stored) => return Ok(stored),
            // An expected race: the model or the history changed while the fit ran; fit again from what is in use now.
            ModelFitStoreOutcome::OutOfDate => {}
        }
    }
    Err(ErrorReport::internal(format!(
        "the model or the history changed during each of {MODEL_FIT_ATTEMPTS_MAX} fits in a row"
    )))
}

/// What a stored fit came to, for `ModelFitState::Done`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFitStoredSummary {
    pub adopted: bool,
    pub kept_reason: Option<ModelFitKeptReason>,
    pub time_ms: i64,
    pub event_id: String,
}

/// The summary of what `Session::model_fit_store` gave back, or that it was out of date.
pub fn model_fit_stored_summary(
    stored: Result<SessionFitStored, Error>,
) -> Result<ModelFitStoreOutcome<ModelFitStoredSummary>, ErrorReport> {
    Ok(match stored? {
        SessionFitStored::OutOfDate(why) => {
            eprintln!("shuhari: a fit was out of date when it was to be stored ({why:?})");
            ModelFitStoreOutcome::OutOfDate
        }
        SessionFitStored::Written(fitted) => {
            let kept_reason = match fitted.written.event.body() {
                Ok(EventBody::ModelFitKept(kept)) => match kept.kept_reason {
                    Some(EventModelFitKeptReason::AutomaticKindGuard) => {
                        Some(ModelFitKeptReason::AutomaticKindGuard)
                    }
                    _ => Some(ModelFitKeptReason::Margin),
                },
                _ => None,
            };
            ModelFitStoreOutcome::Stored(ModelFitStoredSummary {
                adopted: fitted.adopted,
                kept_reason,
                time_ms: fitted.written.event.time_ms,
                event_id: fitted.written.event.event_id,
            })
        }
    })
}

/// A fit's work on the worker thread, with a panic in it caught as a failure, so that a fit always ends.
pub fn model_fit_run_caught<T>(
    work: impl FnOnce() -> Result<T, ErrorReport>,
) -> Result<T, ErrorReport> {
    std::panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        Err(ErrorReport::internal(format!(
            "a bug stopped the fit: {}",
            panic_text(&*panic)
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fit_leaves_two_processors_counting_its_helper_threads_and_runs_at_least_one() {
        let fits = |n: usize| model_fit_threads_app(NonZeroUsize::new(n).unwrap()).get();
        assert_eq!(MODEL_FIT_THREADS_PER_FIT, 2);
        for (processors, expected) in [
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (6, 2),
            (8, 3),
            (9, 3),
        ] {
            assert_eq!(fits(processors), expected, "{processors} processors");
        }
        // Where one fit fits beside the two, the threads that run leave two free.
        for processors in 4..=18 {
            assert!(
                fits(processors) * MODEL_FIT_THREADS_PER_FIT + MODEL_FIT_PROCESSORS_SPARED
                    <= processors,
                "{processors} processors"
            );
        }
        // Never more than the core's cap.
        assert_eq!(fits(64), shuhari_core::model::MODEL_FIT_THREADS_MAX);
    }

    #[test]
    fn an_asked_fit_out_of_date_starts_again_and_a_failure_ends_the_loop() {
        let mut taken = 0;
        let stored = model_fit_loop(
            || {
                taken += 1;
                Ok(taken)
            },
            |job| Ok(*job),
            |run| {
                Ok(if run == 1 {
                    ModelFitStoreOutcome::OutOfDate
                } else {
                    ModelFitStoreOutcome::Stored(run)
                })
            },
        )
        .unwrap();
        assert_eq!(stored, 2);
        // Out of date every time: it gives up, saying so.
        let mut runs = 0;
        let endless = model_fit_loop(
            || Ok(()),
            |_| {
                runs += 1;
                Ok(())
            },
            |_| Ok(ModelFitStoreOutcome::<()>::OutOfDate),
        );
        assert!(endless.is_err());
        assert_eq!(runs, MODEL_FIT_ATTEMPTS_MAX);
        // A run that fails stops the loop with its error, storing nothing.
        let mut stored = 0;
        let failed = model_fit_loop(
            || Ok(()),
            |_| -> Result<(), ErrorReport> { Err(ErrorReport::internal("no memory")) },
            |_| {
                stored += 1;
                Ok(ModelFitStoreOutcome::Stored(()))
            },
        );
        assert!(failed.is_err());
        assert_eq!(stored, 0);
    }

    #[test]
    fn a_panic_is_caught_as_a_failure() {
        let caught = model_fit_run_caught(|| -> Result<(), ErrorReport> { panic!("test-panic") });
        assert!(matches!(caught, Err(error) if error.message.contains("test-panic")));
    }

    fn rule(since: &str, reviews_since: u64, refit_after_reviews: u64) -> ModelFitRule {
        ModelFitRule {
            due: true,
            since_event_id: Some(since.to_string()),
            reviews_since,
            refit_after_reviews,
        }
    }

    fn summary(adopted: bool) -> ModelFitStoredSummary {
        ModelFitStoredSummary {
            adopted,
            kept_reason: (!adopted).then_some(ModelFitKeptReason::Margin),
            time_ms: 7,
            event_id: "test-fit".to_string(),
        }
    }

    #[test]
    fn a_failed_automatic_fit_latches_until_the_reference_changes_or_the_setting_s_reviews_accrue()
    {
        let mut control = ModelFitControl::default();
        let at = rule("e-1", 600, 500);
        assert!(control.automatic_wanted(&at));
        control.started(ModelFitRequest::Automatic, Some(&at));
        assert!(!control.automatic_wanted(&at), "busy");
        control.ended(Err(ErrorReport::internal("test-failure")));
        assert!(matches!(control.state, ModelFitState::Failed { .. }));
        // Held while the reference is the same and fewer than 500 more reviews accrued.
        assert!(!control.automatic_wanted(&at));
        assert!(!control.automatic_wanted(&rule("e-1", 1_099, 500)));
        assert!(control.automatic_wanted(&rule("e-1", 1_100, 500)));
        // Lifted then; a new reference lifts it too.
        control.started(ModelFitRequest::Automatic, Some(&at));
        control.ended(Err(ErrorReport::internal("test-failure")));
        assert!(!control.automatic_wanted(&at));
        assert!(control.automatic_wanted(&rule("e-2", 0, 500)));
        // At a setting of 0 (a first fit), only a new reference lifts it.
        let first = rule("e-3", 10, 0);
        control.started(ModelFitRequest::Automatic, Some(&first));
        control.ended(Err(ErrorReport::internal("test-failure")));
        assert!(!control.automatic_wanted(&rule("e-3", 1_000_000, 0)));
        assert!(control.automatic_wanted(&rule("e-4", 0, 0)));
        // A fit asked for that fails sets no latch.
        let mut control = ModelFitControl::default();
        control.started(ModelFitRequest::Asked, None);
        control.ended(Err(ErrorReport::internal("test-failure")));
        assert!(control.automatic_wanted(&at));
        // Not due: never.
        assert!(!control.automatic_wanted(&ModelFitRule { due: false, ..at }));
    }

    #[test]
    fn an_automatic_fit_out_of_date_at_home_s_reading_goes_idle_and_gives_up_latched_at_the_limit()
    {
        let mut control = ModelFitControl::default();
        let at = rule("e-1", 600, 500);
        for attempt in 1..=MODEL_FIT_ATTEMPTS_MAX {
            assert!(control.automatic_wanted(&at), "attempt {attempt}");
            control.started(ModelFitRequest::Automatic, Some(&at));
            control.state = ModelFitState::Idle;
            control.finished_stored(Ok(ModelFitStoreOutcome::OutOfDate));
        }
        assert!(matches!(control.state, ModelFitState::Failed { .. }));
        assert!(!control.automatic_wanted(&at), "latched");
        // A fit stored clears the count and the latch.
        let mut control = ModelFitControl::default();
        control.started(ModelFitRequest::Automatic, Some(&at));
        control.finished_stored(Ok(ModelFitStoreOutcome::OutOfDate));
        assert!(matches!(control.state, ModelFitState::Idle));
        assert_eq!(control.out_of_date, 1);
        assert!(control.finished_stored(Ok(ModelFitStoreOutcome::Stored(summary(true)))));
        assert_eq!(control.out_of_date, 0);
        assert!(matches!(
            control.state.dto(Some(("test-fit", 7))),
            ModelFitRun::Done {
                outcome: ModelFitOutcome::Adopted,
                time_ms: 7,
                in_use_instead: None,
            }
        ));
    }

    #[test]
    fn each_stored_outcome_reads_differently_on_home() {
        let outcome = |adopted, kept_reason| match (ModelFitState::Done {
            adopted,
            kept_reason,
            time_ms: 0,
            event_id: "test-fit".to_string(),
        })
        .dto(Some(("test-fit", 0)))
        {
            ModelFitRun::Done { outcome, .. } => outcome,
            other => panic!("done: {other:?}"),
        };
        assert_eq!(outcome(true, None), ModelFitOutcome::Adopted);
        assert_eq!(
            outcome(false, Some(ModelFitKeptReason::Margin)),
            ModelFitOutcome::KeptMargin
        );
        assert_eq!(
            outcome(false, Some(ModelFitKeptReason::AutomaticKindGuard)),
            ModelFitOutcome::KeptKindGuard
        );
    }

    #[test]
    fn an_adopted_fit_reads_as_not_in_use_whenever_another_model_is_in_use_at_the_reading() {
        let done = |adopted| ModelFitState::Done {
            adopted,
            kept_reason: (!adopted).then_some(ModelFitKeptReason::Margin),
            time_ms: 7,
            event_id: "test-fit".to_string(),
        };
        let instead = |state: &ModelFitState, in_use| match state.dto(in_use) {
            ModelFitRun::Done { in_use_instead, .. } => in_use_instead,
            other => panic!("done: {other:?}"),
        };
        assert_eq!(instead(&done(true), Some(("test-fit", 7))), None);
        assert_eq!(
            instead(&done(true), Some(("test-model-later", 9))),
            Some(ModelFitInUseInstead {
                event_id: "test-model-later".to_string(),
                time_ms: 9,
            })
        );
        // A fit that kept the model in use names none.
        assert_eq!(instead(&done(false), Some(("test-model-later", 9))), None);
    }
}
