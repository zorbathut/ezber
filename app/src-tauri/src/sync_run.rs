//! The app syncs with the server set up in `sync.json` (`ezber_sync`) on threads of its own, the session's lock taken for each short local step of a round and never while it waits on the server (`RunSides`), so that reviewing goes on meanwhile.
//!
//! **When.** A whole round at start-up, each time Home is shown and when asked for (`sync_round_start`); this store's events sent on their own (`ezber_sync::sync_push`) after an answer is recorded, at most every `SYNC_PUSH_AFTER_ANSWER_MIN_MS`, and when the app goes to the background, so that reviews made on the phone leave it even if Home is never shown again (`sync_push_start`). Nothing runs on a timer.
//!
//! **At most one round and one sending at once** (`SyncStarter::dispatch`). One asked for while it cannot start is started once it can, one for however many were asked for meanwhile. A sending never runs while a round takes events in, and a round waits for a sending to end; a sending may run beside a round's media, as both pass the server only what it lacks. When the settings are set up anew or forgotten, a run under way gives up at its next step, touching neither the store nor the server again and recording nothing, and a run under the new settings may start at once beside it (`RunSides`). What a round noticed before it failed is kept for Home.
//!
//! **A round's events, then its media.** Once the events are in (`ezber_sync::sync_push`, then `ezber_sync::sync_receive`), the app's media resolver is renewed (a received import's media would otherwise be refused until a restart), the round counts as settled for the refit that waits for one (`AppState::model_fit_kick`), and `generation` goes up so that Home reads the status again; then the media its cards reference are fetched (`ezber_sync::sync_media`), which on a device joining takes far longer, and the cards show without their files meanwhile. A round interrupted because a card went up is normal: what was merged stays, and the next round resumes. A failed round is shown on Home and stops nothing else.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;

use ezber_core::Error;
use ezber_core::media::MediaResolver;
use ezber_core::session::Session;
use ezber_core::store::StorePaths;
use ezber_core::store_event::EventWire;
use ezber_core::store_file::{FileKind, FileRef};
use ezber_sync::config::{SyncConfig, sync_config_path, sync_config_read};
use ezber_sync::http::{HttpRemote, server_url_check};
use ezber_sync::{
    RemoteInfo, SyncError, SyncLocal, SyncMedia, SyncPushed, SyncRemote, sync_media, sync_push,
    sync_receive,
};

use crate::app_state::{AppSession, media_resolver_put};
use crate::commands::panic_text;
use crate::dto::{
    SyncConfigState, SyncCounts, SyncFailed, SyncFileKind, SyncImportStopped, SyncLast,
    SyncMediaHere, SyncOff, SyncRoundPhase, SyncState, SyncWarning,
};

/// The least time between two sendings started after answers, by the answers' own times: reviews leave the device within this of being made, and a sitting does not keep the network busy. **[guess]**
pub const SYNC_PUSH_AFTER_ANSWER_MIN_MS: i64 = 30_000;

/// Opens the way to the server `sync.json` names. The app's (`sync_remote_open_http`) is the HTTP client; a test stands in its own around it.
pub type SyncRemoteOpen =
    Arc<dyn Fn(&SyncConfig) -> Result<Box<dyn SyncRemote + Send>, SyncError> + Send + Sync>;

/// Whether an app syncs: with the way to the server, or not, and why.
pub enum SyncAllowance {
    Allowed(SyncRemoteOpen),
    Withheld(SyncOff),
}

pub fn sync_remote_open_http() -> SyncRemoteOpen {
    Arc::new(|config| {
        Ok(Box::new(HttpRemote::new(
            &config.server_url,
            &config.user,
            &config.password,
        )?))
    })
}

/// What a run asks of the server and of the store, given up once the settings it started under are set up anew or forgotten (`SyncStarter::settings_changed`): every step first checks the settings' epoch, so that a run that outlives its settings, waiting on a slow server say, does nothing further when it wakes.
struct RunSides<'a> {
    starter: &'a SyncStarter,
    epoch: u64,
}

impl RunSides<'_> {
    fn current(&self) -> bool {
        self.starter.control().epoch == self.epoch
    }
}

/// The message of a run given up; never shown, as a run given up records nothing.
const SYNC_ABANDONED: &str = "the sync settings changed while this ran";

/// The server as a run uses it (`RunSides`).
struct RemoteRun<'a> {
    remote: Box<dyn SyncRemote + Send>,
    sides: RunSides<'a>,
}

impl RemoteRun<'_> {
    fn current(&self) -> Result<(), SyncError> {
        if self.sides.current() {
            Ok(())
        } else {
            Err(SyncError::Remote {
                detail: SYNC_ABANDONED.to_string(),
            })
        }
    }
}

impl SyncRemote for RemoteRun<'_> {
    fn unencrypted(&self) -> bool {
        self.remote.unencrypted()
    }

    fn info(&mut self) -> Result<RemoteInfo, SyncError> {
        self.current()?;
        self.remote.info()
    }

    fn events_after(
        &mut self,
        after: i64,
        limit: usize,
    ) -> Result<Vec<(i64, EventWire)>, SyncError> {
        self.current()?;
        self.remote.events_after(after, limit)
    }

    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError> {
        self.current()?;
        self.remote.events_append(events)
    }

    fn files_held(
        &mut self,
        kind: FileKind,
    ) -> Result<std::collections::BTreeSet<String>, SyncError> {
        self.current()?;
        self.remote.files_held(kind)
    }

    fn file_get(&mut self, kind: FileKind, name: &str) -> Result<Vec<u8>, SyncError> {
        self.current()?;
        self.remote.file_get(kind, name)
    }

    fn file_put(&mut self, kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), SyncError> {
        self.current()?;
        self.remote.file_put(kind, name, bytes)
    }
}

/// The app's session as a run's local side: the lock is taken for each step and let go before the run goes back to the server, and the step is refused, under the lock, once the run's settings are gone. A lock poisoned by a panic fails the step: the session's state in memory cannot be trusted then.
impl SyncLocal for RunSides<'_> {
    fn with_session<T>(
        &mut self,
        step: impl FnOnce(&mut Session) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut locked = self.starter.session.lock().map_err(|_| {
            Error::Internal(
                "a bug left the session's state untrustworthy; restart the app".to_string(),
            )
        })?;
        if !self.current() {
            return Err(Error::Internal(SYNC_ABANDONED.to_string()));
        }
        step(&mut locked.session)
    }
}

/// Where the app's syncing stands, in memory only: after a restart nothing has run.
#[derive(Debug, Default)]
pub struct SyncControl {
    round: Option<SyncRoundPhase>,
    round_since_ms: Option<i64>,
    pushing: bool,
    /// Asked for while it could not start; started once it can (`SyncStarter::dispatch`).
    round_wanted: bool,
    push_wanted: bool,
    /// The time of the answer the last sending after an answer was asked for at.
    push_answer_last_ms: Option<i64>,
    /// Goes up when the settings are set up anew or forgotten: a run started under other settings records nothing of what it did.
    epoch: u64,
    /// A round has taken the events in, or failed, since the app started: an automatic refit waits for that while sync is set up.
    settled: bool,
    last: Option<SyncLast>,
    finished_ms: Option<i64>,
    push_failed: Option<SyncFailed>,
    media: Option<SyncMediaHere>,
    warnings: Vec<SyncWarning>,
    /// None until a round since start has counted them.
    events_unknown: Option<u64>,
    generation: u64,
}

impl SyncControl {
    /// Whether a round has taken the events in, or failed, since the app started.
    pub fn settled(&self) -> bool {
        self.settled
    }
}

/// What starts a round or a sending, shared with the threads that run them.
#[derive(Clone)]
pub struct SyncStarter {
    session: Arc<Mutex<AppSession>>,
    /// The app's media resolver, which the media scheme reads.
    media: Arc<RwLock<MediaResolver>>,
    paths: StorePaths,
    control: Arc<Mutex<SyncControl>>,
    allowance: Arc<SyncAllowance>,
    /// The threads started, for `join`.
    workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl SyncStarter {
    pub fn new(
        session: Arc<Mutex<AppSession>>,
        media: Arc<RwLock<MediaResolver>>,
        paths: StorePaths,
        allowance: SyncAllowance,
    ) -> SyncStarter {
        SyncStarter {
            session,
            media,
            paths,
            control: Arc::new(Mutex::new(SyncControl::default())),
            allowance: Arc::new(allowance),
            workers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn control(&self) -> MutexGuard<'_, SyncControl> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether sync is set up: `sync.json` is beside the store, usable or not.
    pub fn configured(&self) -> bool {
        sync_config_path(&self.paths).exists()
    }

    /// Whether this app syncs: sync is set up, and the app is allowed to.
    pub fn active(&self) -> bool {
        matches!(*self.allowance, SyncAllowance::Allowed(_)) && self.configured()
    }

    fn off(&self) -> Option<SyncOff> {
        match &*self.allowance {
            SyncAllowance::Allowed(_) => None,
            SyncAllowance::Withheld(off) => Some(*off),
        }
    }

    /// Where syncing stands, for Home. Takes no lock of the session's, so that it answers while the store cannot.
    pub fn state(&self) -> SyncState {
        let config = if self.configured() {
            match sync_config_read(&self.paths) {
                Ok(config) => SyncConfigState::SetUp {
                    unencrypted: server_url_check(&config.server_url)
                        .is_ok_and(|url| url.unencrypted),
                    server_url: config.server_url,
                    user: config.user,
                },
                Err(error) => SyncConfigState::Unusable {
                    message: error.to_string(),
                },
            }
        } else {
            SyncConfigState::None
        };
        let control = self.control();
        SyncState {
            config,
            off: self.off(),
            round: control.round,
            round_since_ms: control.round_since_ms,
            pushing: control.pushing,
            last: control.last.clone(),
            finished_ms: control.finished_ms,
            push_failed: control.push_failed.clone(),
            media: control.media.clone(),
            warnings: control.warnings.clone(),
            events_unknown: control.events_unknown.unwrap_or(0),
            generation: control.generation,
        }
    }

    /// The settings were set up anew or removed: what the rounds under the old ones did is forgotten, and a run under way records nothing; with settings, a round under them is asked for.
    pub fn settings_changed(&self) {
        {
            let mut control = self.control();
            control.epoch += 1;
            control.last = None;
            control.finished_ms = None;
            control.push_failed = None;
            control.media = None;
            control.warnings.clear();
            control.events_unknown = None;
            control.generation += 1;
            // Asked for under the old settings; with none now, nothing is to run.
            control.round_wanted = false;
            control.push_wanted = false;
            // A run under the old settings gives up at its next step and records nothing; one under the new may start at once, beside it.
            control.round = None;
            control.round_since_ms = None;
            control.pushing = false;
        }
        self.round_start();
    }

    /// Asks for a round. It starts on a thread of its own when sync is set up and neither a round nor a sending runs; otherwise it starts once they have ended, one round for however many were asked for meanwhile.
    pub fn round_start(&self) {
        if !self.active() {
            return;
        }
        self.dispatch(|control| control.round_wanted = true);
    }

    /// Asks for this store's events to be sent. It starts on a thread of its own when sync is set up, no sending runs, and no round is taking events in; otherwise it starts once it can, one for however many were asked for meanwhile, or not at all if a round starts first, which sends them too.
    pub fn push_start(&self) {
        if !self.active() {
            return;
        }
        self.dispatch(|control| control.push_wanted = true);
    }

    /// `push_start` after an answer recorded at `answer_ms`, unless one was asked for after an answer less than `SYNC_PUSH_AFTER_ANSWER_MIN_MS` before it: the answers meanwhile go with the next sending or round.
    pub fn push_after_answer(&self, answer_ms: i64) {
        if !self.active() {
            return;
        }
        {
            let mut control = self.control();
            if control
                .push_answer_last_ms
                .is_some_and(|last| answer_ms - last < SYNC_PUSH_AFTER_ANSWER_MIN_MS)
            {
                return;
            }
            control.push_answer_last_ms = Some(answer_ms);
        }
        self.push_start();
    }

    /// Starts what is asked for and can start now. A sending never runs while a round takes events in: a merge between the sending's reading of the server and of the store's cursors would read as a server that lost events. Beside a round's media it may: no merge happens then.
    /// `update` is applied to the control under the same lock as the decision, so that nobody reading in between sees a run ended and none started.
    fn dispatch(&self, update: impl FnOnce(&mut SyncControl)) {
        let (round, push) = {
            let mut control = self.control();
            update(&mut control);
            let round = control.round_wanted && control.round.is_none() && !control.pushing;
            if round {
                control.round_wanted = false;
                // The round sends them.
                control.push_wanted = false;
                control.round = Some(SyncRoundPhase::Exchanging);
            }
            let push = control.push_wanted
                && !control.pushing
                && control.round != Some(SyncRoundPhase::Exchanging);
            if push {
                control.push_wanted = false;
                control.pushing = true;
            }
            (
                round.then_some(control.epoch),
                push.then_some(control.epoch),
            )
        };
        if let Some(epoch) = round {
            let now_ms = self.now_ms();
            self.control().round_since_ms = Some(now_ms);
            let starter = self.clone();
            self.spawn(
                "sync-round",
                move || starter.round_run(epoch),
                |starter| {
                    starter.round_ended(
                        epoch,
                        Err(SyncError::Remote {
                            detail: "the round could not be started".to_string(),
                        }),
                        Vec::new(),
                    )
                },
            );
        }
        if let Some(epoch) = push {
            let starter = self.clone();
            self.spawn(
                "sync-push",
                move || starter.push_run(epoch),
                |starter| {
                    starter.push_ended(
                        epoch,
                        Err(SyncError::Remote {
                            detail: "sending could not be started".to_string(),
                        }),
                    )
                },
            );
        }
    }

    /// Runs `work` on a thread named `name`, or `failed` if no thread can be started.
    fn spawn(
        &self,
        name: &str,
        work: impl FnOnce() + Send + 'static,
        failed: impl FnOnce(&SyncStarter),
    ) {
        match std::thread::Builder::new()
            .name(name.to_string())
            .spawn(work)
        {
            Ok(worker) => {
                let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
                // Those ended are let go, so that the list does not grow with every round.
                workers.retain(|worker| !worker.is_finished());
                workers.push(worker);
            }
            Err(error) => {
                eprintln!("ezber: the {name} thread could not be started: {error}");
                failed(self);
            }
        }
    }

    /// Waits for every round and sending started so far, and those they start, to end: a test seam, so that a test sees them end without polling.
    pub fn join(&self) {
        loop {
            let workers: Vec<JoinHandle<()>> =
                std::mem::take(&mut *self.workers.lock().unwrap_or_else(PoisonError::into_inner));
            if workers.is_empty() {
                return;
            }
            for worker in workers {
                worker
                    .join()
                    .expect("a sync thread catches every panic of its work");
            }
        }
    }

    fn sides(&self, epoch: u64) -> RunSides<'_> {
        RunSides {
            starter: self,
            epoch,
        }
    }

    fn remote(&self, epoch: u64) -> Result<RemoteRun<'_>, SyncError> {
        let SyncAllowance::Allowed(remote_open) = &*self.allowance else {
            return Err(SyncError::Config {
                detail: "this app does not sync".to_string(),
            });
        };
        let config = sync_config_read(&self.paths)?;
        Ok(RemoteRun {
            remote: remote_open(&config)?,
            sides: self.sides(epoch),
        })
    }

    /// The store's clock now, to stamp what Home shows; read even after a panic poisoned the lock, as reading the clock changes nothing.
    fn now_ms(&self) -> i64 {
        self.session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .session
            .store()
            .now()
            .time_ms
    }

    /// The round's work, a panic in it caught as its failure; what it noticed, failed or not, is kept for Home.
    fn round_run(&self, epoch: u64) {
        let mut warnings = Vec::new();
        let outcome =
            std::panic::catch_unwind(AssertUnwindSafe(|| self.round_work(epoch, &mut warnings)))
                .unwrap_or_else(|panic| {
                    Err(SyncError::Core(Error::Internal(format!(
                        "a bug stopped the round: {}",
                        panic_text(&*panic)
                    ))))
                });
        self.round_ended(epoch, outcome, warnings);
    }

    /// Sends, takes in the server's events and records where the round stands at that point, then, unless a card going up interrupted it, fetches the media. `warnings` gathers what the round noticed, for Home.
    fn round_work(&self, epoch: u64, warnings: &mut Vec<SyncWarning>) -> Result<(), SyncError> {
        let mut remote = self.remote(epoch)?;
        let pushed = sync_push(&mut remote, &mut self.sides(epoch))?;
        warnings.extend(warnings_pushed(&pushed));
        let received = sync_receive(&mut remote, &mut self.sides(epoch), &pushed.mailbox_id);
        // Even after a failure: pages merged before it may have brought an import in.
        warnings.extend(self.media_renew(epoch));
        let received = received?;
        let arrived: u64 = received
            .merged
            .iter()
            .map(|merged| merged.arrived.len() as u64)
            .sum();
        // Read only when something arrived, or at the first round since start: reading the log is slow on a long one, and is done under the session's lock.
        let events_unknown = if arrived > 0 || self.control().events_unknown.is_none() {
            Some(
                self.sides(epoch)
                    .with_session(|session| Ok(session.store().ledger()?.unknown))?,
            )
        } else {
            None
        };
        let counts = SyncCounts {
            sent: pushed.sent as u64,
            received: arrived,
            files_up: pushed.files.up.len() as u64,
            files_down: (pushed.files.down.len() + received.files_down.len()) as u64,
        };
        let time_ms = self.now_ms();
        {
            let mut control = self.control();
            if control.epoch != epoch {
                return Ok(());
            }
            control.warnings = warnings.clone();
            if events_unknown.is_some() {
                control.events_unknown = events_unknown;
            }
            control.generation += 1;
            if received.interrupted {
                control.last = Some(SyncLast::Interrupted { time_ms, counts });
                return Ok(());
            }
            control.last = Some(SyncLast::Finished { time_ms, counts });
            control.finished_ms = Some(time_ms);
            control.push_failed = None;
            control.settled = true;
            control.round = Some(SyncRoundPhase::Media);
        }
        // A sending asked for while the events were exchanged may run beside the media.
        self.dispatch(|_| {});
        match sync_media(&mut remote, &mut self.sides(epoch)) {
            Ok(media) => {
                warnings.extend(warnings_media(&media));
                let mut control = self.control();
                if control.epoch == epoch {
                    control.media = Some(SyncMediaHere {
                        here: media.here as u64,
                        wanted: media.wanted as u64,
                    });
                }
            }
            Err(error) => {
                if self.sides(epoch).current() {
                    eprintln!("ezber: sync: fetching media stopped: {error}");
                }
                warnings.push(SyncWarning::MediaFailed {
                    message: error.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Records how a round ended, with what it noticed, unless its settings are gone: a round that outlived them records nothing, which is expected after the user set sync up anew or forgot it.
    fn round_ended(&self, epoch: u64, outcome: Result<(), SyncError>, warnings: Vec<SyncWarning>) {
        let time_ms = self.now_ms();
        self.dispatch(|control| {
            if control.epoch != epoch {
                return;
            }
            control.warnings = warnings;
            if let Err(error) = outcome {
                eprintln!(
                    "ezber: sync: the round failed{}: {error}",
                    if error.is_bug() { " on a bug" } else { "" }
                );
                control.last = Some(SyncLast::Failed {
                    time_ms,
                    message: error.to_string(),
                    import_stopped: match &error {
                        SyncError::ImportFileAbsent {
                            event_id,
                            kind,
                            name,
                        } => Some(SyncImportStopped {
                            event_id: event_id.clone(),
                            file_kind: file_kind(*kind),
                            name: name.clone(),
                        }),
                        _ => None,
                    },
                });
                control.settled = true;
            }
            control.round = None;
            control.round_since_ms = None;
            control.generation += 1;
        });
    }

    fn push_run(&self, epoch: u64) {
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
            sync_push(&mut self.remote(epoch)?, &mut self.sides(epoch))
        }))
        .unwrap_or_else(|panic| {
            Err(SyncError::Core(Error::Internal(format!(
                "a bug stopped sending: {}",
                panic_text(&*panic)
            ))))
        });
        self.push_ended(epoch, outcome);
    }

    /// Records how a sending ended, unless its settings are gone (as `round_ended`).
    fn push_ended(&self, epoch: u64, outcome: Result<SyncPushed, SyncError>) {
        let time_ms = self.now_ms();
        self.dispatch(|control| {
            if control.epoch != epoch {
                return;
            }
            control.push_failed = outcome.err().map(|error| {
                eprintln!("ezber: sync: sending failed: {error}");
                SyncFailed {
                    time_ms,
                    message: error.to_string(),
                }
            });
            control.pushing = false;
        });
    }

    /// Gives the media scheme the media of the latest import as the store now holds it; a failure is a warning, as the events received stand.
    fn media_renew(&self, epoch: u64) -> Option<SyncWarning> {
        match self
            .sides(epoch)
            .with_session(|session| session.media_resolver())
        {
            Ok(resolver) => {
                media_resolver_put(&self.media, resolver);
                None
            }
            Err(error) => {
                eprintln!("ezber: sync: the media received cannot be served: {error}");
                Some(SyncWarning::MediaUnserved {
                    message: error.to_string(),
                })
            }
        }
    }
}

fn file_kind(kind: FileKind) -> SyncFileKind {
    match kind {
        FileKind::Snapshot => SyncFileKind::Snapshot,
        FileKind::Manifest => SyncFileKind::Manifest,
        FileKind::Media => SyncFileKind::Media,
    }
}

/// What sending noticed, for Home. Plain HTTP is not among them: Home says so from the settings, whether or not a round got as far as asking the server.
fn warnings_pushed(pushed: &SyncPushed) -> Vec<SyncWarning> {
    let mut warnings = Vec::new();
    for warning in &pushed.warnings {
        match warning {
            ezber_sync::SyncWarning::Unencrypted => {}
            ezber_sync::SyncWarning::ClockSkew {
                local_ms,
                server_ms,
            } => warnings.push(SyncWarning::ClockSkew {
                local_ms: *local_ms,
                server_ms: *server_ms,
            }),
        }
    }
    let files = &pushed.files;
    let named = |file: &FileRef| (file_kind(file.kind), file.name.clone());
    for (file, bytes) in &files.too_large {
        let (file_kind, name) = named(file);
        warnings.push(SyncWarning::FileTooLarge {
            file_kind,
            name,
            bytes: *bytes,
        });
    }
    for (file, detail) in &files.damaged {
        let (file_kind, name) = named(file);
        warnings.push(SyncWarning::FileDamaged {
            file_kind,
            name,
            detail: detail.clone(),
        });
    }
    for (file, detail) in &files.refused {
        let (file_kind, name) = named(file);
        warnings.push(SyncWarning::FileRefused {
            file_kind,
            name,
            detail: detail.clone(),
        });
    }
    for file in &files.lacking {
        let (file_kind, name) = named(file);
        warnings.push(SyncWarning::FileLacking { file_kind, name });
    }
    warnings
}

fn warnings_media(media: &SyncMedia) -> Vec<SyncWarning> {
    let mut warnings = Vec::new();
    if !media.absent.is_empty() {
        warnings.push(SyncWarning::MediaAbsent {
            count: media.absent.len() as u64,
        });
    }
    if !media.damaged.is_empty() {
        warnings.push(SyncWarning::MediaDamaged {
            count: media.damaged.len() as u64,
        });
    }
    warnings
}
