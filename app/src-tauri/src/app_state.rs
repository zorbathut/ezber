//! The app's state: the review session behind a mutex, the media of the latest import as a snapshot the media scheme reads without that mutex, and what the commands need beside them.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;

use shuhari_core::env::{Clock, Random};
use shuhari_core::event::EventClient;
use shuhari_core::media::MediaResolver;
use shuhari_core::session::Session;
use shuhari_core::store::{Store, StoreBackup, StoreOpenMode, StorePaths};
use shuhari_core::template::MediaBase;

use shuhari_core::model::{MODEL_FIT_SEEDS_DEFAULT, model_fit_seeds};
use shuhari_core::model_source::ModelFitRequest;
use shuhari_core::session::{SessionFitRun, SessionFitStored, SessionModelRefit};

use crate::dto::{AppInfo, EfficiencyBuild, ErrorKind, ErrorReport, ModelFitRun};
use crate::efficiency_build::{
    EfficiencyBuildState, EfficiencyKick, EfficiencyRunner, efficiency_build_dto,
    efficiency_build_run, efficiency_job_or_none, efficiency_kick_plan,
};
use crate::media_scheme::MEDIA_BASE_URL;
use crate::model_fit_run::{
    ModelFitControl, ModelFitRule, ModelFitRunner, ModelFitRunning, ModelFitStoreOutcome,
    ModelFitStoredSummary, ModelFitWorked, model_fit_loop, model_fit_run_caught,
    model_fit_stored_summary,
};
use crate::sync_run::{SyncAllowance, SyncStarter};

/// How many events the app appends between backups of the log, beside the backups at start and at close. **[guess]**: about one study session's worth.
pub const BACKUP_EVERY_WRITES: u32 = 50;

/// The app as the writer of the events it appends.
pub fn app_client() -> EventClient {
    EventClient {
        name: env!("CARGO_PKG_NAME").to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        build: option_env!("SHUHARI_BUILD_ID").map(str::to_string),
        extra: Default::default(),
    }
}

pub struct AppSession {
    pub session: Session,
    /// Writes since the last backup this process attempted (`written_after`).
    writes_since_backup: u32,
    backup_every_writes: u32,
}

/// When a write asks for this store's events to be sent (`written_after`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteSend {
    /// An answer, recorded at this time, a stuck press's review written as its card is taken down among them: paced by the answers' times (`SyncStarter::push_after_answer`).
    Answer(i64),
    /// Another event of the sitting (a correction, a card taken down without a review): it asks for nothing, and goes with the next sending or round.
    Sitting,
    /// Any other write (a settings change, a handover, an import, a fit stored): sent at once, whatever the answers' pace.
    Now,
}

/// What every write a command or a fit makes goes through once it is in the log: counts it toward the next backup (every `backup_every_writes` writes, the log is backed up if it grew), lets go of the session, and asks for a sending as `send` says. Returns the warning if the backup failed. Two writes do not come here, and neither count nor ask: the card taken down at close (`commands::close`), as the backup at close follows at once and the app is going; and the `sync-merged` marker the core appends under this device's id as a round merges events in (`Session::events_merge`), which, like the events merged, goes with the next sending or round.
///
/// The session's lock is let go first because asking may start a round wanted meanwhile, which reads the clock under that lock. The fit's lock may still be held (`AppState::model_fit_finished_store`): no thread that syncs takes it.
fn written_after(
    mut locked: MutexGuard<'_, AppSession>,
    sync: &SyncStarter,
    send: WriteSend,
) -> Option<String> {
    locked.writes_since_backup += 1;
    let warning = if locked.writes_since_backup < locked.backup_every_writes {
        None
    } else {
        locked.writes_since_backup = 0;
        locked
            .session
            .store()
            .backup_if_grown()
            .err()
            .map(|error| format!("backing up the event log failed: {error}"))
    };
    drop(locked);
    match send {
        WriteSend::Answer(time_ms) => sync.push_after_answer(time_ms),
        WriteSend::Sitting => {}
        WriteSend::Now => sync.push_start(),
    }
    warning
}

/// Stores a fit's run (`Session::model_fit_store`); when that wrote (the new model, or the model in use kept), the write goes through `written_after` as one sent at once. A run out of date writes nothing. A failed backup is logged, as a fit has no reply to carry it.
fn model_fit_store_written(
    mut locked: MutexGuard<'_, AppSession>,
    sync: &SyncStarter,
    run: SessionFitRun,
) -> Result<ModelFitStoreOutcome<ModelFitStoredSummary>, ErrorReport> {
    let stored = locked.session.model_fit_store(run);
    if matches!(stored, Ok(SessionFitStored::Written(_)))
        && let Some(warning) = written_after(locked, sync, WriteSend::Now)
    {
        eprintln!("shuhari: {warning}");
    }
    model_fit_stored_summary(stored)
}

pub struct AppState {
    /// Shared with the threads that build the efficiency table and fit the model.
    session: Arc<Mutex<AppSession>>,
    efficiency: EfficiencyStarter,
    /// Shared with the thread that fits the model (`model_fit_run`).
    fit: Arc<Mutex<ModelFitControl>>,
    fit_runner: ModelFitRunner,
    /// Whether the app fits by itself when a fit is due (`model_fit_kick`): always, but while self-driving a script other than `autofit`.
    fit_automatic: bool,
    /// The thread of the fit started last, for `model_fit_join`.
    fit_worker: Mutex<Option<JoinHandle<()>>>,
    /// Shared with the threads that sync, which renew it once a round has taken events in.
    media: Arc<RwLock<MediaResolver>>,
    sync: SyncStarter,
    media_base: MediaBase,
    paths: StorePaths,
    import_running: AtomicBool,
    info: AppInfo,
}

/// What starts a build of the efficiency table (`AppState::efficiency_kick`), shared with the thread that fits the model, which starts one when it stores a fit that made a new model the model in use.
#[derive(Clone)]
struct EfficiencyStarter {
    session: Arc<Mutex<AppSession>>,
    state: Arc<Mutex<EfficiencyBuildState>>,
    /// What builds the table when the app builds it by itself; None for no builds, as in tests of other things and in the self-drive scripts that do not look at the estimate, so that no build lands while they run.
    runner: Option<EfficiencyRunner>,
    /// The thread of the build started last, for `AppState::efficiency_build_join`.
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// Held by a table build or a fit while it computes, so that the two never run at once.
    background: Arc<Mutex<()>>,
    fit: Arc<Mutex<ModelFitControl>>,
}

impl EfficiencyStarter {
    /// `AppState::efficiency_kick`.
    fn kick(&self) -> EfficiencyBuild {
        let Some(runner) = &self.runner else {
            return EfficiencyBuild::Idle;
        };
        // While a fit runs or waits to be stored, no table is built: it may be for a model about to be replaced. The fit that stores a new model starts the build for it.
        if self
            .fit
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .busy()
        {
            return EfficiencyBuild::Idle;
        }
        // Held from reading where the table stands until the build has started: a build that lands in between cannot leave a reading taken before it to start another.
        let mut build = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let read = match self.session.lock() {
            Ok(mut locked) => locked.session.efficiency_status(),
            Err(_) => return EfficiencyBuild::Idle,
        };
        let key_digest = match efficiency_kick_plan(read, &build) {
            EfficiencyKick::Start { key_digest } => key_digest,
            EfficiencyKick::Report(report) => return report,
        };
        *build = EfficiencyBuildState::Running {
            key_digest: key_digest.clone(),
        };
        let session = Arc::clone(&self.session);
        let state = Arc::clone(&self.state);
        let runner = Arc::clone(runner);
        let background = Arc::clone(&self.background);
        let thread_key_digest = key_digest.clone();
        let spawned = std::thread::Builder::new()
            .name("efficiency-build".to_string())
            .spawn(move || {
                let _computing = background.lock().unwrap_or_else(PoisonError::into_inner);
                let lock = || session.lock().map_err(|_| poisoned());
                let ended = efficiency_build_run(
                    thread_key_digest,
                    || efficiency_job_or_none(lock()?.session.efficiency_job()),
                    &runner,
                    |table| Ok(lock()?.session.efficiency_store(table)?),
                );
                *state.lock().unwrap_or_else(PoisonError::into_inner) = ended;
            });
        match spawned {
            Ok(worker) => {
                *self.worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
            }
            Err(error) => {
                eprintln!("shuhari: the efficiency build could not be started: {error}");
                *build = EfficiencyBuildState::Failed {
                    key_digest: key_digest.clone(),
                };
            }
        }
        efficiency_build_dto(&build, &key_digest)
    }
}

/// A command panicked while holding the session, so what the session holds in memory may be half-changed (the log itself is safe: an event is appended whole or not at all). Anything but reading the status and the work at close is refused until a restart.
fn poisoned() -> ErrorReport {
    ErrorReport::app(
        ErrorKind::Internal,
        "state-poisoned",
        "a bug stopped a command halfway, so the app's state in memory cannot be trusted; nothing more will be recorded until you restart the app (everything recorded so far is safe)",
    )
}

impl AppState {
    /// Opens (creating it if the directory is missing or empty) the store in `data_dir` and a session over it. `scripted` marks every review the session writes as driven by a script; `collection_path_default` is what the import field suggests before anything has been imported; `efficiency_runner` builds the efficiency table, None for no builds; `fit_runner` fits the model, by itself when `fit_automatic`; `sync` says whether the app syncs, and how it reaches the server.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        data_dir: &Path,
        clock: Box<dyn Clock>,
        random: Box<dyn Random>,
        scripted: bool,
        backup_every_writes: u32,
        collection_path_default: Option<String>,
        efficiency_runner: Option<EfficiencyRunner>,
        fit_runner: ModelFitRunner,
        fit_automatic: bool,
        sync: SyncAllowance,
    ) -> Result<AppState, ErrorReport> {
        let store = Store::open(
            data_dir,
            StoreOpenMode::CreateIfMissing,
            clock,
            random,
            app_client(),
        )?;
        let mut warnings = Vec::new();
        if let StoreBackup::Failed(error) = &store.opened().backup {
            warnings.push(format!("backing up the event log at start failed: {error}"));
        }
        let paths = store.paths().clone();
        let media_base = MediaBase::new(MEDIA_BASE_URL)
            .map_err(|error| ErrorReport::internal(error.to_string()))?;
        let mut session = Session::new(store, media_base.clone());
        session.scripted_set(scripted);
        let media = session.media_resolver()?;
        let info = AppInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            data_dir: data_dir.to_string_lossy().into_owned(),
            collection_path_default,
            debug: cfg!(debug_assertions),
            selfdrive: None,
            warnings,
        };
        let session = Arc::new(Mutex::new(AppSession {
            session,
            writes_since_backup: 0,
            backup_every_writes,
        }));
        let fit = Arc::new(Mutex::new(ModelFitControl::default()));
        let media = Arc::new(RwLock::new(media));
        Ok(AppState {
            sync: SyncStarter::new(
                Arc::clone(&session),
                Arc::clone(&media),
                paths.clone(),
                sync,
            ),
            efficiency: EfficiencyStarter {
                session: Arc::clone(&session),
                state: Arc::new(Mutex::new(EfficiencyBuildState::Idle)),
                runner: efficiency_runner,
                worker: Arc::new(Mutex::new(None)),
                background: Arc::new(Mutex::new(())),
                fit: Arc::clone(&fit),
            },
            fit,
            fit_runner,
            fit_automatic,
            fit_worker: Mutex::new(None),
            session,
            media,
            media_base,
            paths,
            import_running: AtomicBool::new(false),
            info,
        })
    }

    pub fn info(&self) -> &AppInfo {
        &self.info
    }

    pub fn info_mut(&mut self) -> &mut AppInfo {
        &mut self.info
    }

    pub fn media_base(&self) -> &MediaBase {
        &self.media_base
    }

    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, AppSession>, ErrorReport> {
        self.session.lock().map_err(|_| poisoned())
    }

    /// The session even after a panic left the lock poisoned: only for reading the status, and for the best-effort work at close.
    pub fn lock_recovered(&self) -> MutexGuard<'_, AppSession> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `written_after`, with this app's syncing.
    pub fn written(&self, locked: MutexGuard<'_, AppSession>, send: WriteSend) -> Option<String> {
        written_after(locked, &self.sync, send)
    }

    /// Runs `f` on the session under its lock.
    pub fn with_session<T>(&self, f: impl FnOnce(&mut Session) -> T) -> Result<T, ErrorReport> {
        Ok(f(&mut self.lock()?.session))
    }

    /// Starts building the efficiency table on a worker thread when the table for the model and settings in use is missing, stale or unreadable and no build is running (`efficiency_build`); returns where the building stands, for Home. After a panic the session cannot be trusted, so nothing is started (Home says to restart).
    pub fn efficiency_kick(&self) -> EfficiencyBuild {
        self.efficiency.kick()
    }

    /// Waits for the build started last, if any, to end: a test seam, so that a test sees a build end without polling.
    #[doc(hidden)]
    pub fn efficiency_build_join(&self) {
        let worker = self
            .efficiency
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            worker
                .join()
                .expect("a build's thread catches every panic of the build");
        }
    }

    fn fit_control(&self) -> MutexGuard<'_, ModelFitControl> {
        self.fit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the app's fitting stands, for Home, against the model in use as Home's reading found it (`ModelFitState::dto`).
    pub fn model_fit_run_dto(&self, in_use: Option<(&str, i64)>) -> ModelFitRun {
        self.fit_control().state.dto(in_use)
    }

    /// Starts a fit asked for, on a worker thread (`model_fit_run`), unless one is running or waits to be stored: a second press is an expected race (the button is disabled while a fit runs) and changes nothing. Returns where the fitting stands.
    pub fn model_fit_start(&self) -> Result<ModelFitRun, ErrorReport> {
        // After a panic the session cannot be trusted, and nothing may be recorded.
        drop(self.lock()?);
        let mut control = self.fit_control();
        if !control.busy() {
            self.model_fit_spawn(&mut control, ModelFitRequest::Asked, None);
        }
        // Running now, or failed to start: no fit is done, so no model in use is needed to tell it.
        Ok(control.state.dto(None))
    }

    /// Starts an automatic fit when the app fits by itself, the refit rule as read in `refit` says one is due, and nothing holds it back (`ModelFitControl::automatic_wanted`). Home's reading of the status calls it with the rule it read; `model_fit_kick_automatic` reads the rule first.
    pub fn model_fit_kick(&self, refit: &SessionModelRefit) {
        // After a panic the session cannot be trusted, and nothing may be recorded.
        if !self.fit_automatic || self.session.is_poisoned() {
            return;
        }
        if self.model_fit_waits_for_sync() {
            return;
        }
        let rule = ModelFitRule::of(refit);
        let mut control = self.fit_control();
        if control.automatic_wanted(&rule) {
            eprintln!("shuhari: fitting the model by itself: {:?}", refit.due);
            self.model_fit_spawn(&mut control, ModelFitRequest::Automatic, Some(&rule));
        }
    }

    /// While sync is set up, an automatic fit waits until a round since start has taken the server's events in, or failed, so that it fits what the other devices did too and does not race a fit one of them made (DESIGN.md section 18, "Refits"). Home's next reading after that starts it: the round's end makes Home read the status again.
    fn model_fit_waits_for_sync(&self) -> bool {
        self.sync.active() && !self.sync.control().settled()
    }

    /// `model_fit_kick` after reading the rule, which reads the whole log under the session's lock, so it is called off the window's thread: at start-up and after an import.
    pub fn model_fit_kick_automatic(&self) {
        if !self.fit_automatic || self.model_fit_waits_for_sync() {
            return;
        }
        let refit = match self.lock() {
            Ok(mut locked) => locked.session.model_refit(),
            Err(_) => return,
        };
        match refit {
            Ok(refit) => self.model_fit_kick(&refit),
            // Anything the rule cannot read is a bug, shown when Home reads the status.
            Err(error) => eprintln!("shuhari: reading whether a fit is due failed: {error}"),
        }
    }

    /// Stores the run of an automatic fit that ended since the last reading, if any (`model_fit_run`, "When a fit lands"): called by Home's reading of the status before it reads, so that the reading shows the model it made. Storing a fit that made a new model the model in use starts the table's build for it.
    pub fn model_fit_finished_store(&self) {
        let mut control = self.fit_control();
        let Some(run) = control.finished_take() else {
            return;
        };
        let outcome = self
            .lock()
            .and_then(|locked| model_fit_store_written(locked, &self.sync, *run));
        let adopted = control.finished_stored(outcome);
        drop(control);
        if adopted {
            self.efficiency.kick();
        }
    }

    /// Spawns the fit's worker, `control` marked as running before anything reads it again. The session's lock and the fit's are never held together but with the fit's taken first (`model_fit_finished_store`).
    fn model_fit_spawn(
        &self,
        control: &mut ModelFitControl,
        request: ModelFitRequest,
        rule: Option<&ModelFitRule>,
    ) {
        control.started(request, rule);
        let session = Arc::clone(&self.session);
        let fit = Arc::clone(&self.fit);
        let runner = Arc::clone(&self.fit_runner);
        let efficiency = self.efficiency.clone();
        let sync = self.sync.clone();
        let spawned = std::thread::Builder::new()
            .name("model-fit".to_string())
            .spawn(move || {
                let worked = model_fit_run_caught(|| {
                    let _computing = efficiency
                        .background
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let lock = || session.lock().map_err(|_| poisoned());
                    let seeds = model_fit_seeds(MODEL_FIT_SEEDS_DEFAULT)
                        .map_err(|error| ErrorReport::internal(error.to_string()))?;
                    let take = || {
                        let job = lock()?.session.model_fit_job(&seeds, request)?;
                        fit.lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .job_taken(ModelFitRunning {
                                seeds_total: job.seeds().len(),
                                seeds_done: job.seeds_done(),
                            });
                        Ok(job)
                    };
                    match request {
                        ModelFitRequest::Asked => model_fit_loop(
                            take,
                            |job| runner(job),
                            |run| model_fit_store_written(lock()?, &sync, run),
                        )
                        .map(ModelFitWorked::Stored),
                        ModelFitRequest::Automatic => {
                            let job = take()?;
                            Ok(ModelFitWorked::Finished(Box::new(runner(&job)?)))
                        }
                    }
                });
                let adopted = fit
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .ended(worked);
                if adopted {
                    efficiency.kick();
                }
            });
        match spawned {
            Ok(worker) => {
                *self
                    .fit_worker
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(worker);
            }
            Err(error) => {
                control.ended(Err(ErrorReport::internal(format!(
                    "the fit could not be started: {error}"
                ))));
            }
        }
    }

    /// Waits for the fit started last, if any, to end: a test seam, so that a test sees a fit end without polling.
    #[doc(hidden)]
    pub fn model_fit_join(&self) {
        let worker = self
            .fit_worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            worker
                .join()
                .expect("a fit's thread catches every panic of the fit");
        }
    }

    /// Makes the session look for and build tables of `recipe`, as a test seam (`shuhari_core::session::Session::efficiency_recipe_set`).
    #[doc(hidden)]
    pub fn efficiency_recipe_set(
        &self,
        recipe: shuhari_core::efficiency::EfficiencyRecipe,
    ) -> Result<(), ErrorReport> {
        self.lock()?.session.efficiency_recipe_set(recipe);
        Ok(())
    }

    /// The app's syncing (`sync_run`).
    pub fn sync(&self) -> &SyncStarter {
        &self.sync
    }

    /// The media of the latest import; never waits for the session.
    pub fn media_resolver(&self) -> MediaResolver {
        match self.media.read() {
            Ok(media) => media.clone(),
            // A writer panicked mid-assignment of a cheap clone; the value there is still a whole resolver.
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn media_resolver_set(&self, resolver: MediaResolver) {
        media_resolver_put(&self.media, resolver);
    }

    /// Claims the right to run an import; refused while another is running.
    pub fn import_claim(&self) -> Result<ImportClaim<'_>, ErrorReport> {
        if self.import_running.swap(true, Ordering::SeqCst) {
            return Err(ErrorReport::app(
                ErrorKind::User,
                "import-running",
                "an import is already running; wait for it to finish",
            ));
        }
        Ok(ImportClaim {
            running: &self.import_running,
        })
    }
}

/// Puts `resolver` in place of the media resolver the media scheme reads.
pub(crate) fn media_resolver_put(media: &RwLock<MediaResolver>, resolver: MediaResolver) {
    match media.write() {
        Ok(mut media) => *media = resolver,
        // A writer panicked mid-assignment of a cheap clone; the value there is still a whole resolver.
        Err(poisoned) => *poisoned.into_inner() = resolver,
    }
}

/// Held while an import runs; releases the claim when dropped, whatever the import's outcome.
pub struct ImportClaim<'a> {
    running: &'a AtomicBool,
}

impl Drop for ImportClaim<'_> {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

/// The app state, or why the app could not start (no usable data directory, a store that would not open): every command then fails with that error, which the front end shows instead of its screens.
pub struct AppStartup(Result<std::sync::Arc<AppState>, ErrorReport>);

impl AppStartup {
    pub fn new(state: Result<AppState, ErrorReport>) -> AppStartup {
        AppStartup(state.map(std::sync::Arc::new))
    }

    pub fn get(&self) -> Result<&std::sync::Arc<AppState>, ErrorReport> {
        self.0.as_ref().map_err(Clone::clone)
    }
}
