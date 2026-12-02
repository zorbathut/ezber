//! The app syncs with the server set up in `sync.json` (`shuhari_sync`) on threads of its own, the session's lock taken for each short local step of a round and never while it waits on the server (`RunSides`), so that reviewing goes on meanwhile.
//!
//! **When.** A whole round at start-up, each time Home is shown and when asked for (`sync_round_start`). This store's events are sent on their own (`shuhari_sync::sync_push`) as each write the app makes asks (`app_state::written_after`): an answer (a stuck press's review written as its card is taken down among them) at most every `SYNC_PUSH_AFTER_ANSWER_MIN_MS`, by the answers' own times; a correction or a card taken down without a review never, as it goes with the next sending or round; any other write (a settings change, a handover, an import, a fit stored, asked for or automatic) at once, whatever the answers' pace, so that it reaches the other devices without waiting for a round. They are also sent when the app goes to the background, so that reviews made on the phone leave it even if Home is never shown again (`sync_push_start`). Events a round merges in, and the marker it appends for them, ask for nothing. Nothing runs on a timer.
//!
//! **At most one round and one sending at once** (`SyncStarter::dispatch`). One asked for while it cannot start is started once it can, one for however many were asked for meanwhile. A sending never runs while a round takes events in, and a round waits for a sending to end; a sending may run beside a round's media, as both pass the server only what it lacks. When the settings are set up anew or forgotten, a run under way gives up at its next step, touching neither the store nor the server again and recording nothing, and a run under the new settings may start at once beside it (`RunSides`). What a round noticed before it failed is kept for Home.
//!
//! **A round's events, then its media.** Once the events are in (`shuhari_sync::sync_push`, then `shuhari_sync::sync_receive`), the app's media resolver is renewed (a received import's media would otherwise be refused until a restart), the round counts as settled for the refit that waits for one (`AppState::model_fit_kick`), and `generation` goes up so that Home reads the status again; then the media its cards reference are fetched (`shuhari_sync::sync_media`), which on a device joining takes far longer, and the cards show without their files meanwhile. A round interrupted because a card went up is normal: what was merged stays, and the next round resumes. A failed round is shown on Home and stops nothing else.
//!
//! **The account.** Joining it (setting sync up, or the password entered again) and changing its password run on a thread of their own too, as stretching the password takes up to a second or more on a phone and the server may be slow, and never take the session's lock; one at a time (`SyncControl::account`). Each writes `sync.json` only if the settings are still those it started under, and then counts as the settings set up anew (`SyncStarter::settings_changed`), so that a run under way with the old `auth` records nothing.
//!
//! **"Enter your password again."** A round or a sending refused because the server no longer takes this device's `auth`, or because the account's key is no longer this device's, sets `password_needed`; while it stands no round or sending starts (`SyncStarter::dispatch`), and only new settings clear it.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;

use shuhari_core::Error;
use shuhari_core::media::MediaResolver;
use shuhari_core::session::Session;
use shuhari_core::store::{EventsMerged, StorePaths};
use shuhari_core::store_event::EventWire;
use shuhari_core::store_file::{FileKind, FileRef};
use shuhari_sync::account::{AccountJoined, account_join, account_password_change};
use shuhari_sync::config::{
    SyncConfig, sync_config_path, sync_config_read, sync_config_remove, sync_config_write,
};
use shuhari_sync::http::server_url_check;
use shuhari_sync::{
    RemoteInfo, RemotePage, SyncError, SyncLocal, SyncMedia, SyncPushed, SyncRemote, sync_media,
    sync_push, sync_receive,
};
use zeroize::Zeroizing;

use crate::app_state::{AppSession, media_resolver_put};
use crate::commands::panic_text;
use crate::dto::{
    SyncAccount, SyncConfigState, SyncCounts, SyncFailed, SyncFileKind, SyncImportStopped,
    SyncJoined, SyncLast, SyncMediaHere, SyncOff, SyncRoundPhase, SyncState, SyncWarning,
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
    Arc::new(|config| Ok(Box::new(config.remote()?)))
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

    fn events_after(&mut self, after: i64, limit: usize) -> Result<RemotePage, SyncError> {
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
    /// Records passed over by the rounds under these settings: each is passed over for good under its mailbox id, so only the round that first meets it counts it.
    records_unreadable: u64,
    records_newer: u64,
    generation: u64,
    /// A join or a password change under way, or how the last ended.
    account: Option<SyncAccount>,
    /// The server refused this device's credentials or key: nothing runs until new settings are written.
    password_needed: bool,
}

impl SyncControl {
    /// Whether a round has taken the events in, or failed, since the app started.
    pub fn settled(&self) -> bool {
        self.settled
    }

    fn account_busy(&self) -> bool {
        matches!(
            self.account,
            Some(SyncAccount::Joining | SyncAccount::PasswordChanging)
        )
    }
}

/// Whether a run's failure means the device must be given the password again: its `auth` was refused (the password changed or the account set up again elsewhere), or its key is not the account's.
fn error_password_needed(error: &SyncError) -> bool {
    matches!(
        error,
        SyncError::CredentialsRefused | SyncError::KeyMismatch
    )
}

fn joined_of(joined: AccountJoined) -> SyncJoined {
    match joined {
        AccountJoined::SetUp => SyncJoined::SetUp,
        AccountJoined::SignedIn => SyncJoined::SignedIn,
        AccountJoined::SignedInCodeRefused => SyncJoined::SignedInCodeRefused,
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
    /// Held while `sync.json` is written or removed together with the epoch going up, so that a join ending and the settings being forgotten cannot interleave.
    settings: Arc<Mutex<()>>,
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
            settings: Arc::new(Mutex::new(())),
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

    /// Why this app does not sync, if it does not.
    pub fn off(&self) -> Option<SyncOff> {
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
        let mut warnings = control.warnings.clone();
        if control.records_unreadable > 0 {
            warnings.push(SyncWarning::RecordsUnreadable {
                count: control.records_unreadable,
            });
        }
        if control.records_newer > 0 {
            warnings.push(SyncWarning::RecordsNewer {
                count: control.records_newer,
            });
        }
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
            warnings,
            events_unknown: control.events_unknown.unwrap_or(0),
            generation: control.generation,
            account: control.account.clone(),
            password_needed: control.password_needed,
        }
    }

    /// The settings were set up anew or removed: what the rounds under the old ones did is forgotten, and a run under way records nothing; with settings, a round under them is asked for.
    pub fn settings_changed(&self) {
        self.settings_changed_with(|_| {});
    }

    /// `settings_changed`, with `update` applied to the control under the same lock as the round under the new settings is started, so that nobody reading in between sees them set up and nothing under way.
    fn settings_changed_with(&self, update: impl FnOnce(&mut SyncControl)) {
        let active = self.active();
        self.dispatch(|control| {
            control.epoch += 1;
            control.last = None;
            control.finished_ms = None;
            control.push_failed = None;
            control.media = None;
            control.warnings.clear();
            control.events_unknown = None;
            control.records_unreadable = 0;
            control.records_newer = 0;
            control.password_needed = false;
            if !control.account_busy() {
                control.account = None;
            }
            control.generation += 1;
            // Asked for under the old settings; with none now, nothing is to run.
            control.push_wanted = false;
            control.round_wanted = active;
            // A run under the old settings gives up at its next step and records nothing; one under the new may start at once, beside it.
            control.round = None;
            control.round_since_ms = None;
            control.pushing = false;
            update(control);
        });
    }

    /// Writes `config` as the settings and counts them as set up anew (`settings_changed_with`, with `update`), unless the settings changed since `epoch`: then nothing, and false.
    fn settings_write(
        &self,
        epoch: u64,
        config: &SyncConfig,
        update: impl FnOnce(&mut SyncControl),
    ) -> Result<bool, SyncError> {
        let _settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        if self.control().epoch != epoch {
            return Ok(false);
        }
        sync_config_write(&self.paths, config)?;
        self.settings_changed_with(update);
        Ok(true)
    }

    /// Removes the settings, and counts that as a change if there were any.
    pub fn settings_forget(&self) -> Result<(), SyncError> {
        let _settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        // None to remove is a second press after the first removed them: an expected race.
        if sync_config_remove(&self.paths)? {
            self.settings_changed();
        }
        Ok(())
    }

    /// Joins the account on a thread of its own (`shuhari_sync::account::account_join`), and with what that gives sets sync up anew; Home follows it in `SyncState::account`. One asked for while a step on the account runs is a second press of the button, an expected race, and is dropped.
    pub fn account_join_start(
        &self,
        server_url: String,
        user: String,
        password: Zeroizing<String>,
        setup_code: Option<Zeroizing<String>>,
    ) {
        let failed = |message: String, bug: bool| SyncAccount::JoinFailed { message, bug };
        self.account_start("setting up", SyncAccount::Joining, failed, move || {
            let (config, joined) = account_join(
                &server_url,
                &user,
                &password,
                setup_code.as_ref().map(|code| code.as_str()),
            )?;
            Ok((
                config,
                SyncAccount::Joined {
                    joined: joined_of(joined),
                },
            ))
        });
    }

    /// Gives the account a new password on a thread of its own (`shuhari_sync::account::account_password_change`), from the settings written, and writes the settings that gives; as `account_join_start`.
    pub fn password_change_start(&self, new_password: Zeroizing<String>) {
        let failed =
            |message: String, bug: bool| SyncAccount::PasswordChangeFailed { message, bug };
        let paths = self.paths.clone();
        self.account_start(
            "changing the password",
            SyncAccount::PasswordChanging,
            failed,
            move || {
                // Read after the step's epoch is taken, so that settings forgotten meanwhile are not written back.
                let config = sync_config_read(&paths)?;
                Ok((
                    account_password_change(&config, &new_password)?,
                    SyncAccount::PasswordChanged,
                ))
            },
        );
    }

    /// Runs `work`, the step on the account `what` shown as `running` meanwhile, on a thread of its own, unless a step runs already. `work` gives the settings to write and what to show once they are; `failed` what to show of a failure, from its message and whether it is a bug.
    fn account_start(
        &self,
        what: &'static str,
        running: SyncAccount,
        failed: fn(String, bool) -> SyncAccount,
        work: impl FnOnce() -> Result<(SyncConfig, SyncAccount), SyncError> + Send + 'static,
    ) {
        let epoch = {
            let mut control = self.control();
            // A second press while one runs: an expected race.
            if control.account_busy() {
                return;
            }
            control.account = Some(running);
            control.generation += 1;
            control.epoch
        };
        let starter = self.clone();
        self.spawn(
            "sync-account",
            move || {
                let outcome =
                    std::panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
                        Err(SyncError::Core(Error::Internal(format!(
                            "a bug stopped {what}: {}",
                            panic_text(&*panic)
                        ))))
                    });
                starter.account_ended(epoch, outcome, failed);
            },
            |starter| {
                starter.account_ended(
                    epoch,
                    Err(SyncError::Remote {
                        detail: format!("{what} could not be started"),
                    }),
                    failed,
                );
            },
        );
    }

    /// Records how a step on the account ended: on success, the settings it gave written and set up anew, with what it gave shown; on failure, `failed`, and a refusal of the credentials asks for the password again. A step that outlived the settings it started under (they were forgotten meanwhile) records nothing.
    fn account_ended(
        &self,
        epoch: u64,
        outcome: Result<(SyncConfig, SyncAccount), SyncError>,
        failed: fn(String, bool) -> SyncAccount,
    ) {
        let error = match outcome {
            Ok((config, shown)) => {
                let changed = shown == SyncAccount::PasswordChanged;
                match self.settings_write(epoch, &config, |control| control.account = Some(shown)) {
                    Ok(true) => return,
                    // The settings were forgotten meanwhile, an expected race: a join is dropped, but a password changed on the server stays changed, and is said so.
                    Ok(false) => {
                        self.control().account = changed.then_some(SyncAccount::PasswordChanged);
                        return;
                    }
                    // The server holds the new password, which this device could not keep: it must be given it again.
                    Err(error) if changed => {
                        eprintln!(
                            "shuhari: sync: the password changed, but its settings could not be written: {error}"
                        );
                        let mut control = self.control();
                        control.account = Some(SyncAccount::PasswordChangeFailed {
                            message: format!(
                                "the server took the new password, but this device could not keep it ({error}); enter the new password again"
                            ),
                            bug: false,
                        });
                        control.password_needed = true;
                        control.generation += 1;
                        return;
                    }
                    Err(error) => error,
                }
            }
            Err(error) => error,
        };
        eprintln!(
            "shuhari: sync: a step on the account failed{}: {error}",
            if error.is_bug() { " on a bug" } else { "" }
        );
        let mut control = self.control();
        if control.epoch != epoch {
            control.account = None;
            return;
        }
        control.account = Some(failed(error.to_string(), error.is_bug()));
        if error_password_needed(&error) {
            control.password_needed = true;
        }
        control.generation += 1;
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

    /// `push_start` after an answer recorded at `answer_ms`, unless one was asked for after an answer less than `SYNC_PUSH_AFTER_ANSWER_MIN_MS` before it: the answers meanwhile go with the next sending or round. Only answers keep this pace: a sending asked for after any other write neither waits for it nor moves it.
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
            // While the server refuses this device's credentials or key, every run would be refused too.
            let blocked = control.password_needed;
            let round =
                !blocked && control.round_wanted && control.round.is_none() && !control.pushing;
            if round {
                control.round_wanted = false;
                // The round sends them.
                control.push_wanted = false;
                control.round = Some(SyncRoundPhase::Exchanging);
            }
            let push = !blocked
                && control.push_wanted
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
                eprintln!("shuhari: the {name} thread could not be started: {error}");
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
        warnings.extend(warnings_merged(&received.merged));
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
            control.records_unreadable += received.skipped_unreadable as u64;
            control.records_newer += received.skipped_newer as u64;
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
                    eprintln!("shuhari: sync: fetching media stopped: {error}");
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
                    "shuhari: sync: the round failed{}: {error}",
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
                if error_password_needed(&error) {
                    control.password_needed = true;
                }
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
            let error = outcome.err();
            if let Some(error) = &error {
                eprintln!("shuhari: sync: sending failed: {error}");
                if error_password_needed(error) {
                    control.password_needed = true;
                }
            }
            control.push_failed = error.map(|error| SyncFailed {
                time_ms,
                message: error.to_string(),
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
                eprintln!("shuhari: sync: the media received cannot be served: {error}");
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
            shuhari_sync::SyncWarning::Unencrypted => {}
            shuhari_sync::SyncWarning::ClockSkew {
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

/// What the events taken in did that Home should say: a deck import they left merged into another collection than the one in force before it.
fn warnings_merged(merged: &[EventsMerged]) -> Vec<SyncWarning> {
    merged
        .iter()
        .flat_map(|merged| &merged.deck_imports_stale)
        .map(|stale| SyncWarning::DeckImportStale {
            message: stale.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use shuhari_core::deck_import::DeckImportStale;

    use super::*;

    #[test]
    fn each_deck_import_a_merge_left_stale_is_a_warning_in_the_core_s_words() {
        let stale = |event_id: &str| DeckImportStale {
            event_id: event_id.to_string(),
            base_event_id: Some("base".to_string()),
            previous_event_id: Some("other".to_string()),
        };
        let merged = |stale: Vec<DeckImportStale>| EventsMerged {
            arrived: Vec::new(),
            marker: None,
            deck_imports_stale: stale,
        };
        assert_eq!(warnings_merged(&[merged(Vec::new())]), Vec::new());
        assert_eq!(
            warnings_merged(&[
                merged(vec![stale("a")]),
                merged(Vec::new()),
                merged(vec![stale("b")])
            ]),
            vec![
                SyncWarning::DeckImportStale {
                    message: stale("a").to_string()
                },
                SyncWarning::DeckImportStale {
                    message: stale("b").to_string()
                },
            ]
        );
    }
}
