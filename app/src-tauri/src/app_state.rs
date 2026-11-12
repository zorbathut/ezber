//! The app's state: the review session behind a mutex, the media of the latest import as a snapshot the media scheme reads without that mutex, and what the commands need beside them.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;

use ezber_core::env::{Clock, Random};
use ezber_core::event::EventClient;
use ezber_core::media::MediaResolver;
use ezber_core::session::Session;
use ezber_core::store::{Store, StoreBackup, StoreOpenMode, StorePaths};
use ezber_core::template::MediaBase;

use crate::dto::{AppInfo, EfficiencyBuild, ErrorKind, ErrorReport};
use crate::efficiency_build::{
    EfficiencyBuildState, EfficiencyKick, EfficiencyRunner, efficiency_build_dto,
    efficiency_build_run, efficiency_job_or_none, efficiency_kick_plan,
};
use crate::media_scheme::MEDIA_BASE_URL;

/// How many events the app appends between backups of the log, beside the backups at start and at close. **[guess]**: about one study session's worth.
pub const BACKUP_EVERY_WRITES: u32 = 50;

/// The app as the writer of the events it appends.
pub fn app_client() -> EventClient {
    EventClient {
        name: env!("CARGO_PKG_NAME").to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        build: option_env!("EZBER_BUILD_ID").map(str::to_string),
        extra: Default::default(),
    }
}

pub struct AppSession {
    pub session: Session,
    /// Events appended since the last backup this process attempted.
    writes_since_backup: u32,
    backup_every_writes: u32,
}

impl AppSession {
    /// Counts one appended event and, every `backup_every_writes` of them, backs the log up; returns the warning if that failed.
    pub fn written_count(&mut self) -> Option<String> {
        self.writes_since_backup += 1;
        if self.writes_since_backup < self.backup_every_writes {
            return None;
        }
        self.writes_since_backup = 0;
        self.session
            .store()
            .backup_if_grown()
            .err()
            .map(|error| format!("backing up the event log failed: {error}"))
    }
}

pub struct AppState {
    /// Shared with the thread that builds the efficiency table.
    session: Arc<Mutex<AppSession>>,
    efficiency: Arc<Mutex<EfficiencyBuildState>>,
    /// What builds the efficiency table when the app builds it by itself (`AppState::efficiency_kick`); None for no builds, as in tests of other things and in the self-drive scripts that do not look at the estimate, so that no build lands while they run.
    efficiency_runner: Option<EfficiencyRunner>,
    /// The thread of the build started last, for `efficiency_build_join`.
    efficiency_worker: Mutex<Option<JoinHandle<()>>>,
    media: RwLock<MediaResolver>,
    media_base: MediaBase,
    paths: StorePaths,
    import_running: AtomicBool,
    info: AppInfo,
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
    /// Opens (creating it if the directory is missing or empty) the store in `data_dir` and a session over it. `scripted` marks every review the session writes as driven by a script; `collection_path_default` is what the import field suggests before anything has been imported; `efficiency_runner` builds the efficiency table, None for no builds.
    pub fn open(
        data_dir: &Path,
        clock: Box<dyn Clock>,
        random: Box<dyn Random>,
        scripted: bool,
        backup_every_writes: u32,
        collection_path_default: Option<String>,
        efficiency_runner: Option<EfficiencyRunner>,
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
        Ok(AppState {
            efficiency: Arc::new(Mutex::new(EfficiencyBuildState::Idle)),
            efficiency_runner,
            efficiency_worker: Mutex::new(None),
            session: Arc::new(Mutex::new(AppSession {
                session,
                writes_since_backup: 0,
                backup_every_writes,
            })),
            media: RwLock::new(media),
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

    /// Runs `f` on the session under its lock.
    pub fn with_session<T>(&self, f: impl FnOnce(&mut Session) -> T) -> Result<T, ErrorReport> {
        Ok(f(&mut self.lock()?.session))
    }

    /// Starts building the efficiency table on a worker thread when the table for the model and settings in use is missing, stale or unreadable and no build is running (`efficiency_build`); returns where the building stands, for Home. After a panic the session cannot be trusted, so nothing is started (Home says to restart).
    pub fn efficiency_kick(&self) -> EfficiencyBuild {
        let Some(runner) = &self.efficiency_runner else {
            return EfficiencyBuild::Idle;
        };
        // Held from reading where the table stands until the build has started: a build that lands in between cannot leave a reading taken before it to start another.
        let mut build = self
            .efficiency
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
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
        let state = Arc::clone(&self.efficiency);
        let runner = Arc::clone(runner);
        let thread_key_digest = key_digest.clone();
        let spawned = std::thread::Builder::new()
            .name("efficiency-build".to_string())
            .spawn(move || {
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
                *self
                    .efficiency_worker
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(worker);
            }
            Err(error) => {
                eprintln!("ezber: the efficiency build could not be started: {error}");
                *build = EfficiencyBuildState::Failed {
                    key_digest: key_digest.clone(),
                };
            }
        }
        efficiency_build_dto(&build, &key_digest)
    }

    /// Waits for the build started last, if any, to end: a test seam, so that a test sees a build end without polling.
    #[doc(hidden)]
    pub fn efficiency_build_join(&self) {
        let worker = self
            .efficiency_worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            worker
                .join()
                .expect("a build's thread catches every panic of the build");
        }
    }

    /// Makes the session look for and build tables of `recipe`, as a test seam (`ezber_core::session::Session::efficiency_recipe_set`).
    #[doc(hidden)]
    pub fn efficiency_recipe_set(
        &self,
        recipe: ezber_core::efficiency::EfficiencyRecipe,
    ) -> Result<(), ErrorReport> {
        self.lock()?.session.efficiency_recipe_set(recipe);
        Ok(())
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
        match self.media.write() {
            Ok(mut media) => *media = resolver,
            Err(poisoned) => *poisoned.into_inner() = resolver,
        }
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
