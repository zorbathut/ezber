//! The app builds the efficiency table for the model and settings in use by itself, so that the estimate is never left "estimating" for want of someone running a command: whenever Home reads the status and the table is missing, stale (after a fit or a change of threshold or re-show gap) or unreadable, a build starts on a worker thread (`AppState::efficiency_kick`), unless one is running. The session's lock is held only to take the job and to keep the table, never while it is built, so reviewing goes on meanwhile. A table that comes back built for a model or settings no longer in use is not kept, and the build starts again for those in use. A build that fails, or panics, is shown on Home as failed, with why in the app's log, and is not tried again for the model and settings it was building for until a build for others has ended or the app restarts; for any others a build starts as usual. No table can be built at a threshold the table does not support; Home says so.

use std::num::NonZeroUsize;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use shuhari_core::efficiency::{EfficiencyNotReady, EfficiencyStatus, EfficiencyTable};
use shuhari_core::session::{SessionEfficiency, SessionEfficiencyJob, SessionEfficiencyStored};
use shuhari_core::{Error, ErrorUser};

use crate::background::{background_compute, priority_lower};
use crate::commands::panic_text;
use crate::dto::{EfficiencyBuild, ErrorReport};

/// How many times a build starts again because the model or settings changed while it ran, before it gives up.
pub const EFFICIENCY_BUILD_ATTEMPTS_MAX: u32 = 8;

/// Builds the table a job describes, on the worker thread. The app's (`efficiency_runner_default`) builds for real at low priority; a test stands in its own, to fail, panic or wait for its signal.
pub type EfficiencyRunner =
    Arc<dyn Fn(&SessionEfficiencyJob) -> Result<EfficiencyTable, ErrorReport> + Send + Sync>;

/// How many processors a build leaves to the window and a review sitting. On Android two: a phone draws the window on the same few processors, and a build there takes minutes rather than seconds, longer than a low priority alone can be trusted to keep the window smooth. On the desktop none, as the low priority suffices there.
pub const EFFICIENCY_PROCESSORS_SPARED: usize = if cfg!(target_os = "android") { 2 } else { 0 };

/// How many threads a build runs on, on a machine with `available` processors: as many as leave `spared` free, and always one.
pub fn efficiency_threads_app(available: NonZeroUsize, spared: usize) -> NonZeroUsize {
    NonZeroUsize::new(available.get().saturating_sub(spared)).unwrap_or(NonZeroUsize::MIN)
}

/// Builds the table on `efficiency_threads_app` threads, at the lowest priority (`background::background_compute`).
pub fn efficiency_runner_default() -> EfficiencyRunner {
    Arc::new(|job| {
        let available = std::thread::available_parallelism()
            .map_err(|error| ErrorReport::internal(format!("counting processors: {error}")))?;
        let threads = efficiency_threads_app(available, EFFICIENCY_PROCESSORS_SPARED);
        background_compute("efficiency-compute", || {
            Ok(job.run(threads, &priority_lower)?)
        })
    })
}

/// Where the app's building of the table stands. `key_digest` names the model and settings a build is or was for (`shuhari_core::efficiency::EfficiencyKey::digest`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EfficiencyBuildState {
    Idle,
    Running { key_digest: String },
    Failed { key_digest: String },
}

/// Whether to start a build, for a table that stands at `status` for the key of digest `key_digest`: when it is missing, stale or unreadable and no build is running, unless the last one failed for this same key.
pub fn efficiency_build_wanted(
    status: &EfficiencyStatus,
    key_digest: &str,
    state: &EfficiencyBuildState,
) -> bool {
    let buildable = matches!(
        status,
        EfficiencyStatus::NotReady(
            EfficiencyNotReady::Absent
                | EfficiencyNotReady::Stale { .. }
                | EfficiencyNotReady::Unreadable { .. }
        )
    );
    match state {
        EfficiencyBuildState::Running { .. } => false,
        EfficiencyBuildState::Failed { key_digest: failed } if failed == key_digest => false,
        EfficiencyBuildState::Idle | EfficiencyBuildState::Failed { .. } => buildable,
    }
}

/// What Home is told of the build, for the key of digest `key_digest` now in use: a failure for another key is no longer news (a build for this one will start).
pub fn efficiency_build_dto(state: &EfficiencyBuildState, key_digest: &str) -> EfficiencyBuild {
    match state {
        EfficiencyBuildState::Idle => EfficiencyBuild::Idle,
        EfficiencyBuildState::Running { .. } => EfficiencyBuild::Running,
        EfficiencyBuildState::Failed { key_digest: failed } if failed == key_digest => {
            EfficiencyBuild::Failed
        }
        EfficiencyBuildState::Failed { .. } => EfficiencyBuild::Idle,
    }
}

/// What reading the status does about the build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EfficiencyKick {
    /// Start one for the key of digest `key_digest`.
    Start { key_digest: String },
    /// Start none, and tell Home this.
    Report(EfficiencyBuild),
}

/// What to do about the build, given where the table for the model and settings in use stands (`read`) and the build's state. A failure to read that is not the user's to act on shows on Home as a failed build and goes to the log; it is not recorded, so the next read tries again.
pub fn efficiency_kick_plan(
    read: Result<SessionEfficiency, Error>,
    state: &EfficiencyBuildState,
) -> EfficiencyKick {
    let efficiency = match read {
        Ok(efficiency) => efficiency,
        // No model in use, or nothing imported: no table to build, and Home says why there is no outlook.
        Err(Error::User(_)) => return EfficiencyKick::Report(EfficiencyBuild::Idle),
        Err(error) => {
            eprintln!("shuhari: reading where the efficiency table stands failed: {error}");
            return EfficiencyKick::Report(EfficiencyBuild::Failed);
        }
    };
    let key_digest = match efficiency.key.digest() {
        Ok(key_digest) => key_digest,
        Err(error) => {
            eprintln!("shuhari: the efficiency table's key cannot be digested: {error}");
            return EfficiencyKick::Report(EfficiencyBuild::Failed);
        }
    };
    if efficiency_build_wanted(&efficiency.status, &key_digest, state) {
        if let EfficiencyStatus::NotReady(why) = &efficiency.status {
            eprintln!("shuhari: building the efficiency table: {why:?}");
        }
        EfficiencyKick::Start { key_digest }
    } else {
        EfficiencyKick::Report(efficiency_build_dto(state, &key_digest))
    }
}

/// How a build ended, when it did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EfficiencyBuildEnd {
    /// The table was kept, at the `builds`th build.
    Kept { builds: u32 },
    /// The model or settings changed meanwhile to ones no table can be built for, which Home explains.
    Unbuildable,
}

/// A build: `take` the job for the model and settings in use (None when no table can be built for them), `run` it, `store` the table; while the table comes back out of date (the model or settings changed meanwhile), again, at most `EFFICIENCY_BUILD_ATTEMPTS_MAX` times.
pub fn efficiency_build_loop<J, T>(
    mut take: impl FnMut() -> Result<Option<J>, ErrorReport>,
    mut run: impl FnMut(&J) -> Result<T, ErrorReport>,
    mut store: impl FnMut(&T) -> Result<SessionEfficiencyStored, ErrorReport>,
) -> Result<EfficiencyBuildEnd, ErrorReport> {
    for builds in 1..=EFFICIENCY_BUILD_ATTEMPTS_MAX {
        let Some(job) = take()? else {
            return Ok(EfficiencyBuildEnd::Unbuildable);
        };
        let table = run(&job)?;
        match store(&table)? {
            SessionEfficiencyStored::Kept => return Ok(EfficiencyBuildEnd::Kept { builds }),
            // An expected race: the model or the settings changed while the table was built; build it for those in use now.
            SessionEfficiencyStored::OutOfDate => {}
        }
    }
    Err(ErrorReport::internal(format!(
        "the model or the settings changed during each of {EFFICIENCY_BUILD_ATTEMPTS_MAX} builds of the efficiency table in a row"
    )))
}

/// The job for the model and settings in use from `job`, the session's answer: None when no table can be built for them, which happens when they changed to such settings while a table was built.
pub fn efficiency_job_or_none(
    job: Result<SessionEfficiencyJob, Error>,
) -> Result<Option<SessionEfficiencyJob>, ErrorReport> {
    match job {
        Ok(job) => Ok(Some(job)),
        Err(Error::User(ErrorUser::EfficiencyUnsupported { .. })) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// A whole build on the worker thread, begun for the key of digest `key_digest`: the loop, with a panic in it caught, so that a build always ends. Returns the state it ends in: failed, for the key of the job it was building when it failed (the model and settings may have changed since it began), or idle.
pub fn efficiency_build_run(
    key_digest: String,
    mut take: impl FnMut() -> Result<Option<SessionEfficiencyJob>, ErrorReport>,
    runner: &EfficiencyRunner,
    store: impl FnMut(&EfficiencyTable) -> Result<SessionEfficiencyStored, ErrorReport>,
) -> EfficiencyBuildState {
    let mut key_last = key_digest;
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
        efficiency_build_loop(
            || {
                let job = take()?;
                if let Some(job) = &job {
                    key_last = job.key.digest().map_err(|error| {
                        ErrorReport::internal(format!("the efficiency table's key: {error}"))
                    })?;
                }
                Ok(job)
            },
            |job| runner(job),
            store,
        )
    }))
    .unwrap_or_else(|panic| {
        Err(ErrorReport::internal(format!(
            "a bug stopped the build: {}",
            panic_text(&*panic)
        )))
    });
    match outcome {
        Ok(_) => EfficiencyBuildState::Idle,
        Err(error) => {
            eprintln!(
                "shuhari: building the efficiency table failed: {}",
                error.message
            );
            EfficiencyBuildState::Failed {
                key_digest: key_last,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shuhari_core::efficiency::{EfficiencyKeyPart, EfficiencyUnsupported};

    fn statuses() -> Vec<(EfficiencyStatus, bool)> {
        vec![
            (EfficiencyStatus::Ready { states: 3 }, false),
            (EfficiencyStatus::NotReady(EfficiencyNotReady::Absent), true),
            (
                EfficiencyStatus::NotReady(EfficiencyNotReady::Stale {
                    changes: vec![EfficiencyKeyPart::ModelFit],
                }),
                true,
            ),
            (
                EfficiencyStatus::NotReady(EfficiencyNotReady::Unreadable {
                    detail: "damaged".to_string(),
                }),
                true,
            ),
            (
                EfficiencyStatus::NotReady(EfficiencyNotReady::Unsupported {
                    reason: EfficiencyUnsupported::RecallThreshold { threshold: 0.99 },
                }),
                false,
            ),
        ]
    }

    fn failed(key: &str) -> EfficiencyBuildState {
        EfficiencyBuildState::Failed {
            key_digest: key.to_string(),
        }
    }

    #[test]
    fn a_build_starts_for_a_missing_stale_or_unreadable_table_never_two_at_once_nor_again_after_failing_for_the_same_key()
     {
        for (status, buildable) in statuses() {
            assert_eq!(
                efficiency_build_wanted(&status, "k", &EfficiencyBuildState::Idle),
                buildable,
                "{status:?}"
            );
            assert!(!efficiency_build_wanted(
                &status,
                "k",
                &EfficiencyBuildState::Running {
                    key_digest: "other".to_string()
                }
            ));
            assert!(!efficiency_build_wanted(&status, "k", &failed("k")));
            assert_eq!(
                efficiency_build_wanted(&status, "k", &failed("other")),
                buildable
            );
        }
    }

    #[test]
    fn a_build_leaves_the_processors_it_spares_and_runs_on_at_least_one() {
        let threads = |available: usize, spared: usize| {
            efficiency_threads_app(NonZeroUsize::new(available).unwrap(), spared).get()
        };
        for (available, spared, expected) in [
            (8, 2, 6),
            (4, 2, 2),
            (3, 2, 1),
            (2, 2, 1),
            (1, 2, 1),
            (8, 0, 8),
            (1, 0, 1),
        ] {
            assert_eq!(
                threads(available, spared),
                expected,
                "{available} processors, {spared} spared"
            );
        }
    }

    #[test]
    fn home_is_told_of_a_failure_only_for_the_key_in_use() {
        assert_eq!(
            efficiency_build_dto(&failed("k"), "k"),
            EfficiencyBuild::Failed
        );
        assert_eq!(
            efficiency_build_dto(&failed("k"), "new"),
            EfficiencyBuild::Idle
        );
        assert_eq!(
            efficiency_build_dto(
                &EfficiencyBuildState::Running {
                    key_digest: "k".to_string()
                },
                "new"
            ),
            EfficiencyBuild::Running
        );
    }

    #[test]
    fn a_status_that_cannot_be_read_shows_as_a_failed_build_unless_it_is_the_user_s_to_act_on() {
        let state = EfficiencyBuildState::Idle;
        assert_eq!(
            efficiency_kick_plan(Err(Error::Internal("the index broke".to_string())), &state),
            EfficiencyKick::Report(EfficiencyBuild::Failed)
        );
        assert_eq!(
            efficiency_kick_plan(Err(ErrorUser::ModelNone.into()), &state),
            EfficiencyKick::Report(EfficiencyBuild::Idle)
        );
    }

    #[test]
    fn a_table_out_of_date_is_built_again_for_the_key_in_use_and_a_failure_is_returned() {
        // The settings change during the first build: its table is not kept, and a second is built for the new key.
        let mut keys = vec!["first", "second"].into_iter();
        let mut built = Vec::new();
        let end = efficiency_build_loop(
            || Ok(keys.next()),
            |job| Ok(format!("table for {job}")),
            |table| {
                built.push(table.clone());
                Ok(if table.ends_with("second") {
                    SessionEfficiencyStored::Kept
                } else {
                    SessionEfficiencyStored::OutOfDate
                })
            },
        )
        .unwrap();
        assert_eq!(end, EfficiencyBuildEnd::Kept { builds: 2 });
        assert_eq!(built, ["table for first", "table for second"]);
        // A run that fails stops the loop with its error, keeping nothing.
        let mut stored = 0;
        let failed = efficiency_build_loop(
            || Ok(Some(())),
            |_| -> Result<(), ErrorReport> { Err(ErrorReport::internal("no memory")) },
            |_| {
                stored += 1;
                Ok(SessionEfficiencyStored::Kept)
            },
        );
        assert!(failed.is_err());
        assert_eq!(stored, 0);
        // Out of date every time: it gives up, saying so.
        let mut runs = 0;
        let endless = efficiency_build_loop(
            || Ok(Some(())),
            |_| {
                runs += 1;
                Ok(())
            },
            |_| Ok(SessionEfficiencyStored::OutOfDate),
        );
        assert!(endless.is_err());
        assert_eq!(runs, EFFICIENCY_BUILD_ATTEMPTS_MAX);
    }

    #[test]
    fn a_build_whose_settings_became_unbuildable_meanwhile_ends_without_failing() {
        let mut jobs = vec![Some("first"), None].into_iter();
        let mut runs = 0;
        let end = efficiency_build_loop(
            || Ok(jobs.next().flatten()),
            |_| {
                runs += 1;
                Ok(())
            },
            |_| Ok(SessionEfficiencyStored::OutOfDate),
        );
        assert_eq!(end, Ok(EfficiencyBuildEnd::Unbuildable));
        assert_eq!(runs, 1);
        let unsupported = ErrorUser::EfficiencyUnsupported {
            reason: EfficiencyUnsupported::RecallThreshold { threshold: 0.99 },
        };
        assert!(matches!(
            efficiency_job_or_none(Err(unsupported.into())),
            Ok(None)
        ));
        assert!(efficiency_job_or_none(Err(Error::Internal("broke".to_string()))).is_err());
    }
}
