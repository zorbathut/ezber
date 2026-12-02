//! The app's syncing (`shuhari_app::sync_run`) against a real server on a loopback port: rounds and sendings on threads of their own, never holding the session while they wait on the server; one round at a time; sending after answers held to its pace, and after every other write on Home at once; an interrupted round taken as normal; the refit that waits for a round; the media of an import received served at once; two app states ending alike; joining the account and changing its password off the command's thread; nothing running while the password must be entered again; records no device could have written counted; nothing secret in what the app shows or logs.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use shuhari_app::app_state::{AppState, BACKUP_EVERY_WRITES};
use shuhari_app::commands;
use shuhari_app::dto::{
    DeckHandoverRequest, DeckImportPreview, DeckImportPreviewRequest, DeckImportRun,
    DeckImportRunRequest, ErrorKind, ErrorReport, ImportRunRequest, ModelFitOutcome, ModelFitRun,
    RevealButton, ReviewAbandonRequest, ReviewAbandoned, ReviewCorrectRequest, ReviewGradeRequest,
    ReviewNext, ReviewRevealRequest, ReviewShownRequest, SettingsSetRequest, SyncAccount,
    SyncConfigState, SyncJoined, SyncLast, SyncOff, SyncPasswordChangeRequest, SyncRoundPhase,
    SyncSetupRequest, SyncState, SyncWarning,
};
use shuhari_app::media_scheme::{MEDIA_BASE_URL, media_respond};
use shuhari_app::model_fit_run::ModelFitRunner;
use shuhari_app::sync_run::{SYNC_PUSH_AFTER_ANSWER_MIN_MS, SyncAllowance, SyncRemoteOpen};
use shuhari_core::event_ledger::events_fold_order;
use shuhari_core::model::{ModelError, ModelFit, ModelItems, model_fit};
use shuhari_core::store_event::EventWire;
use shuhari_core::store_file::FileKind;
use shuhari_core::template::MediaBase;
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, PackageFixture, RandomFake, SessionScene, card_turkish,
    note_basic, turkish_export,
};
use shuhari_server::{ServerPaths, serve, user_add, user_reset};
use shuhari_sync::account::{account_join, account_password_change};
use shuhari_sync::config::{SyncConfig, sync_config_path, sync_config_read};
use shuhari_sync::crypt::{CRYPT_EVENT_VERSION, event_associated, record_seal};
use shuhari_sync::encrypted::EncryptedRemote;
use shuhari_sync::http::HttpTransport;
use shuhari_sync::protocol::protocol_setup_code_canonical;
use shuhari_sync::transport::{RecordSealed, SyncTransport};
use shuhari_sync::{RemoteInfo, RemotePage, SyncError, SyncRemote};
use tauri::http::{Method, Request, StatusCode};

const USER: &str = "owner";
const PASSWORD: &str = "test-password-for-sync";
const PASSWORD_NEW: &str = "test-password-changed";

/// A server on a loopback port serving `dir`, with the test's user and its account set up, for the rest of the test process; its base URL.
fn server_start(dir: &Path) -> String {
    let (base, paths) = server_serve(dir);
    // Set up here, as its first device would, so that the app states under test join it with the password.
    let code = user_add(&paths, USER).unwrap();
    account_join(&base, USER, PASSWORD, Some(&code)).unwrap();
    base
}

/// A server on a loopback port serving `dir`, with no user, for the rest of the test process; its base URL and its paths.
fn server_serve(dir: &Path) -> (String, ServerPaths) {
    let paths = ServerPaths::new(dir);
    let (sender, receiver) = channel();
    let serving = paths.clone();
    std::thread::spawn(move || {
        serve(
            serving,
            "127.0.0.1:0",
            shuhari_server::ServerLimits::DEFAULT,
            move |address| sender.send(address).unwrap(),
        )
        .unwrap();
    });
    (format!("http://{}", receiver.recv().unwrap()), paths)
}

/// The server as a device of the test's user sees it, for a test to look at what it holds.
fn remote_of(base: &str) -> EncryptedRemote<HttpTransport> {
    account_join(base, USER, PASSWORD, None)
        .unwrap()
        .0
        .remote()
        .unwrap()
}

/// Called with the name of each call a remote makes, before it is made, on the thread making it.
type CallHook = Arc<dyn Fn(&str) + Send + Sync>;

/// The HTTP client with `hook` called before each call.
struct RemoteHooked {
    inner: EncryptedRemote<HttpTransport>,
    hook: CallHook,
}

impl SyncRemote for RemoteHooked {
    fn unencrypted(&self) -> bool {
        self.inner.unencrypted()
    }

    fn info(&mut self) -> Result<RemoteInfo, SyncError> {
        (self.hook)("info");
        self.inner.info()
    }

    fn events_after(&mut self, after: i64, limit: usize) -> Result<RemotePage, SyncError> {
        (self.hook)("events_after");
        self.inner.events_after(after, limit)
    }

    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError> {
        (self.hook)("events_append");
        self.inner.events_append(events)
    }

    fn files_held(
        &mut self,
        kind: FileKind,
    ) -> Result<std::collections::BTreeSet<String>, SyncError> {
        (self.hook)("files_held");
        self.inner.files_held(kind)
    }

    fn file_get(&mut self, kind: FileKind, name: &str) -> Result<Vec<u8>, SyncError> {
        (self.hook)("file_get");
        self.inner.file_get(kind, name)
    }

    fn file_put(&mut self, kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), SyncError> {
        (self.hook)("file_put");
        self.inner.file_put(kind, name, bytes)
    }
}

/// The HTTP client with `hook`, counting each remote opened (each round or sending) in `opened`.
fn remote_open_hooked(hook: CallHook, opened: Arc<AtomicUsize>) -> SyncRemoteOpen {
    Arc::new(move |config: &SyncConfig| {
        opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(RemoteHooked {
            inner: config.remote()?,
            hook: Arc::clone(&hook),
        }) as Box<dyn SyncRemote + Send>)
    })
}

/// A gate a remote's first call waits at until it is opened.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn wait(&self) {
        let (open, changed) = &*self.0;
        let mut open = open.lock().unwrap();
        while !*open {
            open = changed.wait(open).unwrap();
        }
    }

    fn open(&self) {
        let (open, changed) = &*self.0;
        *open.lock().unwrap() = true;
        changed.notify_all();
    }

    fn close(&self) {
        *self.0.0.lock().unwrap() = false;
    }

    /// A hook that waits at the gate before every call to `info`, the first of each round or sending.
    fn hook(&self) -> CallHook {
        let gate = self.clone();
        Arc::new(move |call| {
            if call == "info" {
                gate.wait();
            }
        })
    }
}

fn hook_none() -> CallHook {
    Arc::new(|_| {})
}

fn fit_runner_unused() -> ModelFitRunner {
    Arc::new(
        |_| -> Result<shuhari_core::session::SessionFitRun, ErrorReport> {
            panic!("this test starts no fit")
        },
    )
}

fn state_open_in(
    data: &Path,
    scene: &SessionScene,
    seed: u64,
    fit: ModelFitRunner,
    fit_automatic: bool,
    remote_open: SyncRemoteOpen,
) -> Arc<AppState> {
    Arc::new(
        AppState::open(
            data,
            Box::new(scene.clock.clone()),
            Box::new(RandomFake::new(seed)),
            false,
            BACKUP_EVERY_WRITES,
            None,
            None,
            fit,
            fit_automatic,
            SyncAllowance::Allowed(remote_open),
        )
        .expect("the app state opens"),
    )
}

/// The scene's review deck with media, its media folder filled.
fn scene_media() -> SessionScene {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck().media_referenced());
    scene.scene.media_files_put();
    scene
}

/// Imported, the Turkish deck handed over and a model loaded: ready to review.
fn ready(state: &AppState, scene: &SessionScene) {
    commands::import_run(
        state,
        ImportRunRequest {
            collection_path: scene.scene.collection.to_str().unwrap().to_string(),
            replace: None,
        },
    )
    .unwrap();
    commands::deck_handover(
        state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
    state
        .with_session(|session| session.model_load_frozen(&scene.frozen).map(|_| ()))
        .unwrap()
        .unwrap();
}

/// Signs in with the test's password, as setting up on Home does, and waits for the join to end; where syncing stands then, with the round it starts.
fn setup(state: &AppState, base: &str) -> SyncState {
    let joined = setup_with(state, base, PASSWORD, None);
    assert_eq!(
        joined.account,
        Some(SyncAccount::Joined {
            joined: SyncJoined::SignedIn
        })
    );
    joined
}

/// Sets sync up as Home does and waits for the join to end, which runs on a thread of its own; where syncing stands then.
fn setup_with(state: &AppState, base: &str, password: &str, setup_code: Option<&str>) -> SyncState {
    commands::sync_setup(
        state,
        SyncSetupRequest {
            server_url: base.to_string(),
            user: USER.to_string(),
            password: password.to_string(),
            setup_code: setup_code.map(str::to_string),
        },
    )
    .unwrap();
    account_settled(state)
}

/// Waits until no join or password change runs (never for a round, which a closed gate may hold); where syncing stands then.
fn account_settled(state: &AppState) -> SyncState {
    let busy = |shown: &SyncState| {
        matches!(
            shown.account,
            Some(SyncAccount::Joining | SyncAccount::PasswordChanging)
        )
    };
    wait_until("the step on the account to end", || {
        !busy(&commands::sync_state(state).unwrap())
    });
    commands::sync_state(state).unwrap()
}

/// Puts the next card up and grades it Good; the answer's event time.
fn review_one(state: &AppState) -> i64 {
    let ReviewNext::Presented { .. } = commands::review_next(state).unwrap() else {
        panic!("a card to review")
    };
    commands::review_shown(state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: vec![],
        },
    )
    .unwrap();
    commands::review_grade(
        state,
        ReviewGradeRequest {
            grade: 3,
            guessed: false,
            answer_shown_ms: 2,
            answered_ms: 3,
            focus_lapses: vec![],
        },
    )
    .unwrap()
    .time_ms
}

fn fold_ids(state: &AppState) -> Vec<String> {
    let events = state.lock_recovered().session.store().events().unwrap();
    events_fold_order(&events)
        .into_iter()
        .map(|event| event.event_id.clone())
        .collect()
}

fn last(state: &AppState) -> SyncLast {
    commands::sync_state(state)
        .unwrap()
        .last
        .expect("a round has ended")
}

fn finished(state: &AppState) -> bool {
    matches!(last(state), SyncLast::Finished { .. })
}

#[test]
fn a_round_never_holds_the_session_while_it_waits_on_the_server() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    // Before each call to the server, another thread takes the session's lock, and must get it at once.
    let state_seen: Arc<OnceLock<Arc<AppState>>> = Arc::new(OnceLock::new());
    let probes = Arc::new(AtomicUsize::new(0));
    let refusals = Arc::new(Mutex::new(Vec::new()));
    let hook: CallHook = {
        let state_seen = Arc::clone(&state_seen);
        let probes = Arc::clone(&probes);
        let refusals = Arc::clone(&refusals);
        Arc::new(move |call| {
            let state = Arc::clone(state_seen.get().unwrap());
            let (sender, receiver) = channel();
            std::thread::spawn(move || {
                let taken = state.lock().is_ok();
                sender.send(taken).unwrap();
            });
            match receiver.recv_timeout(Duration::from_secs(10)) {
                Ok(true) => {
                    probes.fetch_add(1, Ordering::SeqCst);
                }
                other => refusals.lock().unwrap().push(format!("{call}: {other:?}")),
            }
        })
    };
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook, Arc::new(AtomicUsize::new(0))),
    );
    state_seen.set(Arc::clone(&state)).ok().unwrap();
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    assert!(finished(&state), "{:?}", last(&state));
    commands::sync_push(&state).unwrap();
    state.sync().join();
    assert_eq!(*refusals.lock().unwrap(), Vec::<String>::new());
    // Info, the three kinds' file lists, the uploads, the events sent and asked for, and the media: every kind of call was probed.
    assert!(probes.load(Ordering::SeqCst) > 10, "{probes:?}");
}

#[test]
fn two_app_states_sync_through_the_server_and_the_one_joining_serves_the_media_at_once() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let desktop = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&desktop, &scene);
    review_one(&desktop);
    setup(&desktop, &base);
    desktop.sync().join();
    assert!(finished(&desktop), "{:?}", last(&desktop));
    // The phone joins with nothing; setting up starts its first round.
    let phone = state_open_in(
        &scene.scene.root.path().join("phone"),
        &scene,
        12,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    let before = commands::sync_state(&phone).unwrap();
    assert_eq!(before.config, SyncConfigState::None);
    setup(&phone, &base);
    phone.sync().join();
    let joined = commands::sync_state(&phone).unwrap();
    match &joined.last {
        Some(SyncLast::Finished { counts, .. }) => assert!(counts.received > 0, "{counts:?}"),
        other => panic!("a finished round: {other:?}"),
    }
    let media = joined.media.expect("the media counted");
    assert_eq!((media.here, media.wanted), (3, 3));
    assert!(joined.generation >= 2);
    // The media scheme serves the import received at once, as it does an import made here.
    let resolver = phone.media_resolver();
    let url = MediaBase::new(MEDIA_BASE_URL)
        .unwrap()
        .with_versions(resolver.versions())
        .url("house.jpg");
    let request = Request::builder()
        .method(Method::GET)
        .uri(url.replace(MEDIA_BASE_URL, shuhari_app::media_scheme::MEDIA_BASE_WEBKIT))
        .body(Vec::new())
        .unwrap();
    let response = media_respond(&resolver, phone.media_base(), &request);
    assert_eq!(response.status(), StatusCode::OK);
    // The import names the desktop's collection, which Home does not offer on the phone.
    let made_here = |state: &AppState| {
        commands::status(state)
            .unwrap()
            .import_latest
            .unwrap()
            .made_here
    };
    assert!(made_here(&desktop));
    assert!(!made_here(&phone));
    // The phone reviews; both sync until neither has anything new, and end with the same events in the same order.
    review_one(&phone);
    phone.sync().join();
    for state in [&desktop, &phone].repeat(3) {
        commands::sync_now(state).unwrap();
        state.sync().join();
        assert!(finished(state), "{:?}", last(state));
    }
    assert_eq!(fold_ids(&desktop), fold_ids(&phone));
}

#[test]
fn one_round_runs_at_a_time_and_what_is_asked_for_meanwhile_runs_once_after() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let gate = Gate::default();
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(gate.hook(), Arc::clone(&opened)),
    );
    ready(&state, &scene);
    let set_up = setup(&state, &base);
    assert_eq!(
        set_up.round,
        Some(SyncRoundPhase::Exchanging),
        "setting up starts a round"
    );
    assert!(set_up.round_since_ms.is_some());
    for _ in 0..3 {
        assert!(commands::sync_now(&state).unwrap().round.is_some());
    }
    // No sending while a round takes events in.
    for _ in 0..2 {
        assert!(!commands::sync_push(&state).unwrap().pushing);
    }
    gate.open();
    state.sync().join();
    // The round; the sending, beside its media; one more round for the three asked for, after the sending.
    assert_eq!(opened.load(Ordering::SeqCst), 3);
    let ended = commands::sync_state(&state).unwrap();
    assert_eq!((ended.round, ended.pushing), (None, false));
    assert!(finished(&state));
    assert!(ended.finished_ms.is_some());
}

#[test]
fn sending_after_answers_is_asked_for_at_most_every_so_often_and_never_runs_twice_at_once() {
    // Many cards due, so that each answer finds another.
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let base = server_start(&scene.scene.root.path().join("server"));
    let gate = Gate::default();
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(gate.hook(), Arc::clone(&opened)),
    );
    ready(&state, &scene);
    // Not set up: answers send nothing.
    review_one(&state);
    assert_eq!(opened.load(Ordering::SeqCst), 0);
    setup(&state, &base);
    gate.open();
    state.sync().join();
    let opened_now = || opened.load(Ordering::SeqCst);
    assert_eq!(opened_now(), 1, "the round setting up starts");
    let first = review_one(&state);
    state.sync().join();
    assert_eq!(opened_now(), 2, "the first answer sends");
    // Another answer within the pace sends nothing; one past it does.
    let second = review_one(&state);
    assert!(second - first < SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    state.sync().join();
    assert_eq!(opened_now(), 2);
    scene.clock.advance(SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    review_one(&state);
    state.sync().join();
    assert_eq!(opened_now(), 3);
    // While a sending waits on the server, an answer past the pace starts no second one beside it, but one after it.
    gate.close();
    assert!(commands::sync_push(&state).unwrap().pushing);
    scene.clock.advance(SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    review_one(&state);
    assert_eq!(opened_now(), 4);
    gate.open();
    state.sync().join();
    assert_eq!(opened_now(), 5);
    assert!(!commands::sync_state(&state).unwrap().pushing);
}

#[test]
fn sending_as_the_app_goes_to_the_background_reaches_the_server() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let base = server_start(&scene.scene.root.path().join("server"));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    review_one(&state);
    state.sync().join();
    // Within the pace after the first answer: this one is sent only as the app goes to the background.
    review_one(&state);
    state.sync().join();
    let last_review = event_last_id(&state);
    let mut server = remote_of(&base);
    assert!(!server_holds(&mut server, &last_review));
    let pushing = commands::sync_push(&state).unwrap();
    assert!(pushing.pushing && pushing.round.is_none());
    state.sync().join();
    assert!(server_holds(&mut server, &last_review));
    assert_eq!(commands::sync_state(&state).unwrap().push_failed, None);
}

/// Whether the server holds the event `event_id`.
fn server_holds(server: &mut EncryptedRemote<HttpTransport>, event_id: &str) -> bool {
    server
        .events_after(0, 1000)
        .unwrap()
        .events
        .into_iter()
        .any(|(_, event)| event.event_id == event_id)
}

/// The id of the event the store appended last.
fn event_last_id(state: &AppState) -> String {
    state
        .lock_recovered()
        .session
        .store()
        .events()
        .unwrap()
        .last()
        .unwrap()
        .event_id
        .clone()
}

/// Runs `write`, which appends to the store with sync set up and nothing running, and checks that what it wrote is on the server once the sending it asked for has ended, with no round asked for: one remote opened (`opened`), the last round as it was.
fn sent_alone(
    state: &AppState,
    server: &mut EncryptedRemote<HttpTransport>,
    opened: &AtomicUsize,
    what: &str,
    write: impl FnOnce(),
) {
    state.sync().join();
    let opened_before = opened.load(Ordering::SeqCst);
    let last_before = commands::sync_state(state).unwrap().last;
    write();
    let written = event_last_id(state);
    state.sync().join();
    assert_eq!(
        opened.load(Ordering::SeqCst),
        opened_before + 1,
        "{what}: one sending"
    );
    let ended = commands::sync_state(state).unwrap();
    assert_eq!(ended.last, last_before, "{what}: no round");
    assert_eq!(ended.push_failed, None, "{what}");
    assert!(server_holds(server, &written), "{what}: on the server");
}

/// The review deck's Turkish deck exported to a package in the scene, with a new note and card added: a deck import that changes something.
fn package_one_in(scene: &SessionScene) -> String {
    let mut export = turkish_export(&AnkiFixture::review_deck());
    export
        .notes
        .push(note_basic(1_740_000_000_001, "kalem", "pen"));
    export
        .cards
        .push(card_turkish(1_741_000_000_001, 1_740_000_000_001, Some(9)));
    let path = scene.scene.root.path().join("deck.apkg");
    PackageFixture::new(export).write(&path);
    path.to_str().unwrap().to_string()
}

#[test]
fn each_write_on_home_is_sent_at_once_with_no_round_asked_for() {
    let scene = SessionScene::new();
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    setup(&state, &base);
    state.sync().join();
    assert!(finished(&state));
    let mut server = remote_of(&base);
    sent_alone(&state, &mut server, &opened, "an Anki import", || {
        commands::import_run(
            &state,
            ImportRunRequest {
                collection_path: scene.scene.collection.to_str().unwrap().to_string(),
                replace: None,
            },
        )
        .unwrap();
    });
    sent_alone(&state, &mut server, &opened, "a deck handover", || {
        commands::deck_handover(
            &state,
            DeckHandoverRequest {
                deck_id: FIXTURE_DECK_TURKISH,
            },
        )
        .unwrap();
    });
    sent_alone(&state, &mut server, &opened, "a settings change", || {
        commands::settings_set(
            &state,
            SettingsSetRequest {
                recall_threshold: Some(0.8),
                ..Default::default()
            },
        )
        .unwrap();
    });
    let package = package_one_in(&scene);
    sent_alone(&state, &mut server, &opened, "a deck import", || {
        let DeckImportPreview::Changes { plan } = commands::deck_import_preview(
            &state,
            DeckImportPreviewRequest {
                package_path: package.clone(),
                remove_missing: false,
            },
        )
        .unwrap() else {
            panic!("a deck import that changes something")
        };
        let run = commands::deck_import_run(
            &state,
            DeckImportRunRequest {
                package_path: plan.package_path.clone(),
                remove_missing: plan.remove_missing,
                package_sha256: plan.package_sha256.clone(),
                base_import_event_id: plan.base_import_event_id.clone(),
            },
        )
        .unwrap();
        assert!(matches!(run, DeckImportRun::Imported { .. }), "{run:?}");
    });
    // A preview, and a run with nothing to import, write nothing and ask for nothing.
    let opened_before = opened.load(Ordering::SeqCst);
    let DeckImportPreview::Nothing { plan } = commands::deck_import_preview(
        &state,
        DeckImportPreviewRequest {
            package_path: package.clone(),
            remove_missing: false,
        },
    )
    .unwrap() else {
        panic!("imported already")
    };
    let run = commands::deck_import_run(
        &state,
        DeckImportRunRequest {
            package_path: plan.package_path.clone(),
            remove_missing: plan.remove_missing,
            package_sha256: plan.package_sha256.clone(),
            base_import_event_id: plan.base_import_event_id.clone(),
        },
    )
    .unwrap();
    assert!(matches!(run, DeckImportRun::Nothing { .. }), "{run:?}");
    state.sync().join();
    assert_eq!(opened.load(Ordering::SeqCst), opened_before);
}

/// Every seed's fit is one real fit with seed 1, trained once: a fit that beats the defaults without training 40 times.
fn fit_runner_trained() -> ModelFitRunner {
    let trained: Arc<OnceLock<Result<ModelFit, ModelError>>> = Arc::new(OnceLock::new());
    Arc::new(move |job| {
        let trained = Arc::clone(&trained);
        Ok(job.run_with(
            NonZeroUsize::new(2).unwrap(),
            move |items: &ModelItems, _: u64| trained.get_or_init(|| model_fit(items, 1)).clone(),
        )?)
    })
}

#[test]
fn a_fit_asked_for_is_sent_at_once_once_stored() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_trained(),
        false,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    setup(&state, &base);
    state.sync().join();
    fit_due(&state, &scene);
    let mut server = remote_of(&base);
    sent_alone(&state, &mut server, &opened, "a fit asked for", || {
        commands::model_fit_start(&state).unwrap();
        state.model_fit_join();
    });
    assert!(matches!(
        commands::status(&state).unwrap().model_fit.run,
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            ..
        }
    ));
}

#[test]
fn an_automatic_fit_is_sent_at_once_when_home_s_reading_stores_it() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_trained(),
        true,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    setup(&state, &base);
    state.sync().join();
    assert!(finished(&state));
    // The import starts the fit, now that a round has settled; it ends, and waits for Home's reading.
    fit_due(&state, &scene);
    state.model_fit_join();
    let mut server = remote_of(&base);
    sent_alone(&state, &mut server, &opened, "an automatic fit", || {
        let status = commands::status(&state).unwrap();
        assert!(
            matches!(
                status.model_fit.run,
                ModelFitRun::Done {
                    outcome: ModelFitOutcome::Adopted,
                    ..
                }
            ),
            "{:?}",
            status.model_fit.run
        );
    });
}

#[test]
fn a_save_within_the_answers_pace_is_sent_and_leaves_that_pace_as_it_was() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    let opened_now = || opened.load(Ordering::SeqCst);
    assert_eq!(opened_now(), 1, "the round setting up starts");
    let first = review_one(&state);
    state.sync().join();
    assert_eq!(opened_now(), 2, "the first answer sends");
    // Halfway through the pace, a save is sent all the same.
    scene.clock.advance(SYNC_PUSH_AFTER_ANSWER_MIN_MS / 2);
    let mut server = remote_of(&base);
    let mut saved_ms = 0;
    sent_alone(
        &state,
        &mut server,
        &opened,
        "a save after an answer",
        || {
            saved_ms = commands::settings_set(
                &state,
                SettingsSetRequest {
                    recall_threshold: Some(0.8),
                    ..Default::default()
                },
            )
            .unwrap()
            .time_ms;
        },
    );
    assert!(saved_ms - first < SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    // An answer still within the pace of the first sends nothing; one past it sends, though it is within the pace of the save.
    let second = review_one(&state);
    assert!(second - first < SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    state.sync().join();
    assert_eq!(opened_now(), 3);
    scene.clock.advance(SYNC_PUSH_AFTER_ANSWER_MIN_MS / 2);
    let third = review_one(&state);
    assert!(third - first >= SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    assert!(third - saved_ms < SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    state.sync().join();
    assert_eq!(opened_now(), 4);
}

#[test]
fn a_stuck_press_s_review_written_as_its_card_is_taken_down_is_paced_as_an_answer() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    let opened_now = || opened.load(Ordering::SeqCst);
    let stuck_abandoned = |state: &AppState| {
        let ReviewNext::Presented { .. } = commands::review_next(state).unwrap() else {
            panic!("a card to review")
        };
        commands::review_shown(state, ReviewShownRequest { shown_ms: 1 }).unwrap();
        commands::review_reveal(
            state,
            ReviewRevealRequest {
                button: RevealButton::Stuck,
                reveal_ms: 2,
                focus_lapses: vec![],
            },
        )
        .unwrap();
        let ReviewAbandoned::Written { written } = commands::review_abandon(
            state,
            ReviewAbandonRequest {
                answer_shown_ms: Some(3),
                focus_lapses: vec![],
            },
        )
        .unwrap() else {
            panic!("the stuck press's review written")
        };
        assert_eq!(written.kind, "review");
        written
    };
    let first = review_one(&state);
    state.sync().join();
    assert_eq!(opened_now(), 2, "the first answer sends");
    // Within the pace of the first answer it sends nothing; past it, it sends.
    let within = stuck_abandoned(&state);
    assert!(within.time_ms - first < SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    state.sync().join();
    assert_eq!(opened_now(), 2);
    scene.clock.advance(SYNC_PUSH_AFTER_ANSWER_MIN_MS);
    let past = stuck_abandoned(&state);
    state.sync().join();
    assert_eq!(opened_now(), 3);
    assert!(server_holds(&mut remote_of(&base), &past.event_id));
}

#[test]
fn a_write_on_home_while_a_round_takes_events_in_is_sent_once_the_round_lets_it() {
    let scene = SessionScene::new();
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let pages = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(
            hook_holding("events_after", 0, Arc::clone(&pages), gate.clone()),
            Arc::clone(&opened),
        ),
    );
    ready(&state, &scene);
    // The round setting up starts has sent what was written, and waits taking the server's events in.
    setup(&state, &base);
    wait_until("the round to take events in", || {
        pages.load(Ordering::SeqCst) > 0
    });
    let saved = commands::settings_set(
        &state,
        SettingsSetRequest {
            recall_threshold: Some(0.8),
            ..Default::default()
        },
    )
    .unwrap();
    let waiting = commands::sync_state(&state).unwrap();
    assert_eq!(
        (waiting.round, waiting.pushing),
        (Some(SyncRoundPhase::Exchanging), false)
    );
    gate.open();
    state.sync().join();
    assert_eq!(
        opened.load(Ordering::SeqCst),
        2,
        "the round, then the sending"
    );
    assert!(finished(&state));
    assert!(server_holds(&mut remote_of(&base), &saved.event_id));
}

#[test]
fn events_a_round_merges_in_and_its_marker_start_no_sending() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let desktop = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&desktop, &scene);
    setup(&desktop, &base);
    desktop.sync().join();
    let opened = Arc::new(AtomicUsize::new(0));
    let phone = state_open_in(
        &scene.scene.root.path().join("phone"),
        &scene,
        12,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    let merged_count = |state: &AppState| {
        state
            .lock_recovered()
            .session
            .store()
            .events()
            .unwrap()
            .iter()
            .filter(|event| event.kind == "sync-merged")
            .count()
    };
    setup(&phone, &base);
    phone.sync().join();
    assert!(finished(&phone));
    assert_eq!(merged_count(&phone), 1, "the merge marked");
    assert_eq!(opened.load(Ordering::SeqCst), 1, "the round alone");
    // Another merge, of a review the desktop sent.
    review_one(&desktop);
    desktop.sync().join();
    commands::sync_now(&phone).unwrap();
    phone.sync().join();
    assert_eq!(merged_count(&phone), 2);
    assert_eq!(opened.load(Ordering::SeqCst), 2, "the second round alone");
}

#[test]
fn a_correction_or_a_card_taken_down_asks_for_no_sending_by_itself() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let base = server_start(&scene.scene.root.path().join("server"));
    let opened = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::clone(&opened)),
    );
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    review_one(&state);
    state.sync().join();
    let opened_before = opened.load(Ordering::SeqCst);
    let corrected = commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: event_last_id(&state),
            grade: Some(4),
            guessed: None,
        },
    )
    .unwrap();
    let ReviewNext::Presented { .. } = commands::review_next(&state).unwrap() else {
        panic!("a card to review")
    };
    let ReviewAbandoned::Written { .. } = commands::review_abandon(
        &state,
        ReviewAbandonRequest {
            answer_shown_ms: None,
            focus_lapses: vec![],
        },
    )
    .unwrap() else {
        panic!("the card taken down")
    };
    state.sync().join();
    assert_eq!(opened.load(Ordering::SeqCst), opened_before);
    // They go with the next sending.
    commands::sync_push(&state).unwrap();
    state.sync().join();
    let mut server = remote_of(&base);
    assert!(server_holds(&mut server, &corrected.event_id));
    assert!(server_holds(&mut server, &event_last_id(&state)));
}

#[test]
fn a_round_interrupted_by_a_card_going_up_is_not_a_failure_and_the_next_resumes() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let open = |data: &Path, seed| {
        state_open_in(
            data,
            &scene,
            seed,
            fit_runner_unused(),
            false,
            remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
        )
    };
    let desktop = open(&scene.scene.data, 11);
    ready(&desktop, &scene);
    setup(&desktop, &base);
    desktop.sync().join();
    let phone = open(&scene.scene.root.path().join("phone"), 12);
    setup(&phone, &base);
    phone.sync().join();
    assert!(finished(&phone));
    // The desktop reviews (and sends it); the phone has a card up when its round would merge it.
    review_one(&desktop);
    desktop.sync().join();
    let ReviewNext::Presented { .. } = commands::review_next(&phone).unwrap() else {
        panic!("a card to review")
    };
    commands::sync_now(&phone).unwrap();
    phone.sync().join();
    assert!(
        matches!(last(&phone), SyncLast::Interrupted { .. }),
        "{:?}",
        last(&phone)
    );
    // The phone answers; its next round takes the desktop's review in.
    commands::review_shown(&phone, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        &phone,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: vec![],
        },
    )
    .unwrap();
    commands::review_grade(
        &phone,
        ReviewGradeRequest {
            grade: 3,
            guessed: false,
            answer_shown_ms: 2,
            answered_ms: 3,
            focus_lapses: vec![],
        },
    )
    .unwrap();
    phone.sync().join();
    commands::sync_now(&phone).unwrap();
    phone.sync().join();
    match last(&phone) {
        SyncLast::Finished { counts, .. } => assert!(counts.received > 0, "{counts:?}"),
        other => panic!("a finished round: {other:?}"),
    }
}

/// A runner that logs "fit" in `log` and fails, which ends the fit as failed and records nothing.
fn fit_runner_logged(log: Arc<Mutex<Vec<&'static str>>>) -> ModelFitRunner {
    Arc::new(move |_| {
        log.lock().unwrap().push("fit");
        Err(ErrorReport::internal("test-fit"))
    })
}

/// Imported, from a collection with history enough to fit, and the deck handed over, with no model: a first automatic fit is due.
fn fit_due(state: &AppState, scene: &SessionScene) {
    commands::import_run(
        state,
        ImportRunRequest {
            collection_path: scene.scene.collection.to_str().unwrap().to_string(),
            replace: None,
        },
    )
    .unwrap();
    commands::deck_handover(
        state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
}

/// A loopback URL nothing listens at.
fn base_closed() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{address}")
}

/// Sync set up, as setting up leaves it, with a server that no longer answers: settings written as a sign-in would write them, which setting up itself cannot, as it must reach the server.
fn setup_closed(state: &AppState) {
    let config = SyncConfig::new(
        &base_closed(),
        USER,
        &shuhari_sync::crypt::PasswordKeys::of_stretched(&[3; 64]),
        &shuhari_sync::crypt::MasterKey::random(),
    )
    .unwrap();
    shuhari_sync::config::sync_config_write(state.paths(), &config).unwrap();
    state.sync().settings_changed();
}

#[test]
fn with_sync_set_up_an_automatic_fit_waits_for_a_round_and_a_fit_asked_for_does_not() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let base = server_start(&scene.scene.root.path().join("server"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let gate = Gate::default();
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_logged(Arc::clone(&log)),
        true,
        remote_open_hooked(gate.hook(), Arc::new(AtomicUsize::new(0))),
    );
    setup(&state, &base);
    fit_due(&state, &scene);
    let status = commands::status(&state).unwrap();
    assert_eq!(
        status.model_fit.run,
        ModelFitRun::Idle,
        "held while the round waits"
    );
    assert_eq!(*log.lock().unwrap(), Vec::<&str>::new());
    // The round takes the events in: Home's next reading starts the fit.
    gate.open();
    state.sync().join();
    assert!(finished(&state));
    commands::status(&state).unwrap();
    state.model_fit_join();
    assert_eq!(*log.lock().unwrap(), ["fit"]);
    // A fit asked for is never held: on another store, with its round waiting.
    let other = scene.scene.root.path().join("other");
    let gate = Gate::default();
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open_in(
        &other,
        &scene,
        12,
        fit_runner_logged(Arc::clone(&log)),
        false,
        remote_open_hooked(gate.hook(), Arc::new(AtomicUsize::new(0))),
    );
    setup(&state, &base);
    fit_due(&state, &scene);
    commands::model_fit_start(&state).unwrap();
    state.model_fit_join();
    assert_eq!(*log.lock().unwrap(), ["fit"]);
    gate.open();
    state.sync().join();
}

#[test]
fn a_failed_round_lets_an_automatic_fit_go_and_without_sync_none_waits() {
    for set_up in [true, false] {
        let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
        let log = Arc::new(Mutex::new(Vec::new()));
        let state = state_open_in(
            &scene.scene.data,
            &scene,
            11,
            fit_runner_logged(Arc::clone(&log)),
            true,
            remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
        );
        if set_up {
            setup_closed(&state);
            state.sync().join();
            assert!(
                matches!(last(&state), SyncLast::Failed { .. }),
                "{:?}",
                last(&state)
            );
        }
        fit_due(&state, &scene);
        commands::status(&state).unwrap();
        state.model_fit_join();
        assert_eq!(*log.lock().unwrap(), ["fit"], "set up: {set_up}");
    }
}

#[test]
fn the_sync_state_never_holds_the_password_and_setting_up_checks_as_the_command_line_does() {
    let scene = SessionScene::new();
    let base = server_start(&scene.scene.root.path().join("server"));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    let request = SyncSetupRequest {
        server_url: base.clone(),
        user: USER.to_string(),
        password: PASSWORD.to_string(),
        setup_code: Some("test-setup-code-in-debug".to_string()),
    };
    assert!(!format!("{request:?}").contains(PASSWORD));
    assert!(!format!("{request:?}").contains("test-setup-code-in-debug"));
    let change = SyncPasswordChangeRequest {
        new_password: PASSWORD_NEW.to_string(),
    };
    assert!(!format!("{change:?}").contains(PASSWORD_NEW));
    let set_up = setup(&state, &base);
    state.sync().join();
    for shown in [set_up, commands::sync_state(&state).unwrap()] {
        assert!(!serde_json::to_string(&shown).unwrap().contains(PASSWORD));
        assert!(!format!("{shown:?}").contains(PASSWORD));
        assert_eq!(
            shown.config,
            SyncConfigState::SetUp {
                server_url: base.clone(),
                user: USER.to_string(),
                unencrypted: false,
            }
        );
    }
    // What the command line refuses, setting up refuses with the same words, as the user's to fix, and writes nothing.
    let forgotten = commands::sync_forget(&state).unwrap();
    assert_eq!(forgotten.config, SyncConfigState::None);
    for (server_url, user, password, setup_code) in [
        ("ftp://sync.example.org", USER, PASSWORD, None),
        ("https://user:pw@sync.example.org", USER, PASSWORD, None),
        ("https://sync.example.org", "Owner", PASSWORD, None),
        ("https://sync.example.org", USER, "", None),
        ("https://sync.example.org", USER, "", Some("abcd")),
        ("https://sync.example.org", USER, "short", Some("abcd")),
    ] {
        let refused = commands::sync_setup(
            &state,
            SyncSetupRequest {
                server_url: server_url.to_string(),
                user: user.to_string(),
                password: password.to_string(),
                setup_code: setup_code.map(str::to_string),
            },
        )
        .unwrap_err();
        let expected = account_join(server_url, user, password, setup_code).unwrap_err();
        assert_eq!(
            (refused.kind, refused.message),
            (ErrorKind::User, expected.to_string())
        );
        assert!(!sync_config_path(state.paths()).exists());
    }
    // Plain HTTP to another machine is marked: settings for one written as setting up would write them (setting up itself would have to reach it).
    let mut plain = account_join(&base, USER, PASSWORD, None).unwrap().0;
    plain.server_url = "http://192.0.2.1:8470".to_string();
    shuhari_sync::config::sync_config_write(state.paths(), &plain).unwrap();
    assert!(matches!(
        commands::sync_state(&state).unwrap().config,
        SyncConfigState::SetUp {
            unencrypted: true,
            ..
        }
    ));
    std::fs::remove_file(sync_config_path(state.paths())).unwrap();
    // A password typed into the URL is never repeated: not in a refusal, nor for settings edited by hand.
    let in_url = "https://owner:test-secret-in-url@sync.example.org";
    let refused = commands::sync_setup(
        &state,
        SyncSetupRequest {
            server_url: in_url.to_string(),
            user: USER.to_string(),
            password: PASSWORD.to_string(),
            setup_code: None,
        },
    )
    .unwrap_err();
    assert!(!refused.message.contains("test-secret-in-url"));
    std::fs::write(
        sync_config_path(state.paths()),
        format!("{{\"server_url\":\"{in_url}\",\"user\":\"owner\",\"password\":\"x\"}}"),
    )
    .unwrap();
    let shown = commands::sync_state(&state).unwrap();
    assert!(matches!(shown.config, SyncConfigState::Unusable { .. }));
    assert!(!format!("{:?}", shown.config).contains("test-secret-in-url"));
}

#[test]
fn forgetting_the_server_leaves_the_store_and_its_events() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    let before = fold_ids(&state);
    let forgotten = commands::sync_forget(&state).unwrap();
    assert_eq!(forgotten.config, SyncConfigState::None);
    assert_eq!(forgotten.last, None);
    assert!(!sync_config_path(state.paths()).exists());
    assert_eq!(fold_ids(&state), before);
    assert!(state.paths().log.exists());
    // Nothing runs without settings: Home shown again starts no round.
    assert_eq!(commands::sync_now(&state).unwrap().round, None);
    // A second press finds nothing to remove, which is no failure.
    commands::sync_forget(&state).unwrap();
}

/// A hook that counts each call named `name` in `calls`, and waits at `gate` from the call numbered `from` on (counting from 0).
fn hook_holding(name: &'static str, from: usize, calls: Arc<AtomicUsize>, gate: Gate) -> CallHook {
    Arc::new(move |call| {
        if call == name && calls.fetch_add(1, Ordering::SeqCst) >= from {
            gate.wait();
        }
    })
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_round_taking_events_in_when_the_server_is_forgotten_merges_nothing_more_and_records_nothing() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let desktop = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&desktop, &scene);
    setup(&desktop, &base);
    desktop.sync().join();
    // The phone's round waits at its first page of events.
    let pages = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let phone = state_open_in(
        &scene.scene.root.path().join("phone"),
        &scene,
        12,
        fit_runner_unused(),
        false,
        remote_open_hooked(
            hook_holding("events_after", 0, Arc::clone(&pages), gate.clone()),
            Arc::new(AtomicUsize::new(0)),
        ),
    );
    setup(&phone, &base);
    wait_until("the first page asked for", || {
        pages.load(Ordering::SeqCst) == 1
    });
    commands::sync_forget(&phone).unwrap();
    gate.open();
    phone.sync().join();
    assert_eq!(pages.load(Ordering::SeqCst), 1, "no page asked for after");
    assert_eq!(fold_ids(&phone), Vec::<String>::new(), "nothing merged");
    let after = commands::sync_state(&phone).unwrap();
    assert_eq!(
        (after.config, after.last, after.round),
        (SyncConfigState::None, None, None)
    );
}

#[test]
fn a_round_fetching_media_when_the_server_is_forgotten_fetches_nothing_more() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let desktop = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&desktop, &scene);
    setup(&desktop, &base);
    desktop.sync().join();
    // The phone's round waits at its third file (a media file: the snapshot and the media list come first).
    let gets = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let phone = state_open_in(
        &scene.scene.root.path().join("phone"),
        &scene,
        12,
        fit_runner_unused(),
        false,
        remote_open_hooked(
            hook_holding("file_get", 2, Arc::clone(&gets), gate.clone()),
            Arc::new(AtomicUsize::new(0)),
        ),
    );
    setup(&phone, &base);
    wait_until("the third file asked for", || {
        gets.load(Ordering::SeqCst) == 3
    });
    // The events are in before the media: Home has been told, and reads the status again.
    let fetching = commands::sync_state(&phone).unwrap();
    assert_eq!(fetching.round, Some(SyncRoundPhase::Media));
    assert!(matches!(fetching.last, Some(SyncLast::Finished { .. })));
    assert!(fetching.generation >= 2, "{}", fetching.generation);
    commands::sync_forget(&phone).unwrap();
    gate.open();
    phone.sync().join();
    assert_eq!(gets.load(Ordering::SeqCst), 3, "no file fetched after");
    assert_eq!(commands::sync_state(&phone).unwrap().media, None);
}

#[test]
fn a_new_server_set_up_while_a_round_waits_on_the_old_one_syncs_at_once() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let good = server_start(&scene.scene.root.path().join("server"));
    // Only the first remote opened (the round with the old settings) waits, at its first call.
    let opened = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let hook: CallHook = {
        let gate = gate.clone();
        let opened = Arc::clone(&opened);
        Arc::new(move |_| {
            if opened.load(Ordering::SeqCst) == 1 {
                gate.wait();
            }
        })
    };
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook, Arc::clone(&opened)),
    );
    ready(&state, &scene);
    setup_closed(&state);
    wait_until("the old round to wait", || {
        opened.load(Ordering::SeqCst) == 1
    });
    commands::sync_forget(&state).unwrap();
    setup(&state, &good);
    wait_until("the new round to finish", || {
        matches!(
            commands::sync_state(&state).unwrap().last,
            Some(SyncLast::Finished { .. })
        )
    });
    gate.open();
    state.sync().join();
    assert!(finished(&state), "the old round recorded nothing over it");
}

#[test]
fn an_app_whose_sync_is_withheld_reaches_no_server_though_its_store_is_set_up() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let base = server_start(&scene.scene.root.path().join("server"));
    // A copy of a store set up to sync, opened by a development build not allowed to sync.
    let state = Arc::new(
        AppState::open(
            &scene.scene.data,
            Box::new(scene.clock.clone()),
            Box::new(RandomFake::new(11)),
            false,
            BACKUP_EVERY_WRITES,
            None,
            None,
            fit_runner_unused(),
            false,
            SyncAllowance::Withheld(SyncOff::DevelopmentBuild),
        )
        .unwrap(),
    );
    ready(&state, &scene);
    shuhari_sync::config::sync_config_write(
        state.paths(),
        &account_join(&base, USER, PASSWORD, None).unwrap().0,
    )
    .unwrap();
    commands::sync_now(&state).unwrap();
    commands::sync_push(&state).unwrap();
    review_one(&state);
    state.sync().round_start();
    state.sync().join();
    let shown = commands::sync_state(&state).unwrap();
    assert_eq!(shown.off, Some(SyncOff::DevelopmentBuild));
    assert!(matches!(shown.config, SyncConfigState::SetUp { .. }));
    assert_eq!(
        (shown.round, shown.pushing, shown.last),
        (None, false, None)
    );
    let mut server = remote_of(&base);
    assert_eq!(
        server.info().unwrap().through,
        0,
        "the server holds nothing"
    );
    // Nor does it reach the account: neither a password change nor a join (which would use a setup code up) is sent.
    let changed = commands::sync_password_change(
        &state,
        SyncPasswordChangeRequest {
            new_password: PASSWORD_NEW.to_string(),
        },
    )
    .unwrap_err();
    assert_eq!(changed.kind, ErrorKind::User);
    let joined = commands::sync_setup(
        &state,
        SyncSetupRequest {
            server_url: base.clone(),
            user: USER.to_string(),
            password: PASSWORD.to_string(),
            setup_code: None,
        },
    )
    .unwrap_err();
    assert_eq!(joined.kind, ErrorKind::User);
    state.sync().join();
    assert_eq!(commands::sync_state(&state).unwrap().account, None);
    assert!(
        account_join(&base, USER, PASSWORD, None).is_ok(),
        "the password is unchanged"
    );
}

#[test]
fn a_round_that_fails_receiving_keeps_what_its_sending_noticed() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let open = |data: &Path, seed| {
        state_open_in(
            data,
            &scene,
            seed,
            fit_runner_unused(),
            false,
            remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
        )
    };
    // The desktop lost its import's snapshot before it ever synced: no device can supply it.
    let desktop = open(&scene.scene.data, 11);
    ready(&desktop, &scene);
    let snapshot = desktop
        .with_session(|session| session.store().files_needed().unwrap())
        .unwrap()
        .required
        .into_iter()
        .find(|file| file.kind == FileKind::Snapshot)
        .unwrap();
    std::fs::remove_file(shuhari_core::store_file::file_path(
        desktop.paths(),
        FileKind::Snapshot,
        &snapshot.name,
    ))
    .unwrap();
    setup(&desktop, &base);
    desktop.sync().join();
    // The phone's receiving stops at that import; its clock, the test's, is far from the server's, and it says so.
    let phone = open(&scene.scene.root.path().join("phone"), 12);
    setup(&phone, &base);
    phone.sync().join();
    let state = commands::sync_state(&phone).unwrap();
    assert!(
        matches!(
            state.last,
            Some(SyncLast::Failed {
                import_stopped: Some(_),
                ..
            })
        ),
        "{:?}",
        state.last
    );
    assert!(
        state
            .warnings
            .iter()
            .any(|warning| matches!(warning, shuhari_app::dto::SyncWarning::ClockSkew { .. })),
        "{:?}",
        state.warnings
    );
}

#[test]
fn a_round_interrupted_by_a_card_up_does_not_let_an_automatic_fit_go() {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&state, &scene);
    // A card up before the first round: its own events come back from the server, and their merge waits for the card.
    let ReviewNext::Presented { .. } = commands::review_next(&state).unwrap() else {
        panic!("a card to review")
    };
    setup(&state, &base);
    state.sync().join();
    assert!(
        matches!(last(&state), SyncLast::Interrupted { .. }),
        "{:?}",
        last(&state)
    );
    assert!(!state.sync().control().settled());
}

#[test]
fn setting_up_sets_the_account_up_with_the_code_signs_in_without_and_signs_in_when_the_code_is_used()
 {
    let scene = scene_media();
    let (base, paths) = server_serve(&scene.scene.root.path().join("server"));
    let code = user_add(&paths, USER).unwrap();
    let open = |name: &str, seed| {
        state_open_in(
            &scene.scene.root.path().join(name),
            &scene,
            seed,
            fit_runner_unused(),
            false,
            remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
        )
    };
    // Not yet set up: the password alone signs nobody in, and nothing is written.
    let early = open("early", 10);
    let refused = setup_with(&early, &base, PASSWORD, None);
    assert!(
        matches!(&refused.account, Some(SyncAccount::JoinFailed { message, bug: false }) if !message.is_empty()),
        "{:?}",
        refused.account
    );
    assert_eq!(refused.config, SyncConfigState::None);
    assert!(!refused.password_needed);
    assert!(!sync_config_path(early.paths()).exists());
    // The first device, with the code; it syncs at once.
    let desktop = open("desktop", 11);
    ready(&desktop, &scene);
    let first = setup_with(&desktop, &base, PASSWORD, Some(&code));
    assert_eq!(
        first.account,
        Some(SyncAccount::Joined {
            joined: SyncJoined::SetUp
        })
    );
    assert!(matches!(first.config, SyncConfigState::SetUp { .. }));
    desktop.sync().join();
    assert!(finished(&desktop), "{:?}", last(&desktop));
    // Another, with the password only; and one given the code again, which is used up, signs in with the password.
    for (name, setup_code, joined) in [
        ("phone", None, SyncJoined::SignedIn),
        (
            "tablet",
            Some(code.as_str()),
            SyncJoined::SignedInCodeRefused,
        ),
    ] {
        let state = open(name, 12);
        let shown = setup_with(&state, &base, PASSWORD, setup_code);
        assert_eq!(
            shown.account,
            Some(SyncAccount::Joined { joined }),
            "{name}"
        );
        state.sync().join();
        assert!(finished(&state), "{name}: {:?}", last(&state));
        let held = fold_ids(&state);
        assert!(
            fold_ids(&desktop).iter().all(|id| held.contains(id)),
            "{name}"
        );
    }
    // The used code with another password: neither is taken.
    let shown = setup_with(&early, &base, PASSWORD_NEW, Some(&code));
    assert!(
        matches!(
            shown.account,
            Some(SyncAccount::JoinFailed { bug: false, .. })
        ),
        "{:?}",
        shown.account
    );
    assert!(!sync_config_path(early.paths()).exists());
}

/// A loopback server that takes connections and answers none, holding each until `gate` opens and closing it then; its base URL, and how many connections it took.
fn server_silent(gate: Gate) -> (String, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let accepted = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&accepted);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            counting.fetch_add(1, Ordering::SeqCst);
            gate.wait();
            drop(stream);
        }
    });
    (base, accepted)
}

#[test]
fn setting_up_runs_on_a_thread_of_its_own_without_the_session_and_a_second_press_meanwhile_is_dropped()
 {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(20));
    let gate = Gate::default();
    let (base, accepted) = server_silent(gate.clone());
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&state, &scene);
    let request = || SyncSetupRequest {
        server_url: base.clone(),
        user: USER.to_string(),
        password: PASSWORD.to_string(),
        setup_code: None,
    };
    let joining = commands::sync_setup(&state, request()).unwrap();
    assert_eq!(joining.account, Some(SyncAccount::Joining));
    assert_eq!(joining.config, SyncConfigState::None);
    wait_until("the join to reach the server", || {
        accepted.load(Ordering::SeqCst) == 1
    });
    // While it waits on the server, reviewing goes on, and a second press changes nothing.
    review_one(&state);
    assert_eq!(
        commands::sync_setup(&state, request()).unwrap().account,
        Some(SyncAccount::Joining)
    );
    gate.open();
    let ended = account_settled(&state);
    assert!(
        matches!(&ended.account, Some(SyncAccount::JoinFailed { message, bug: false }) if !message.is_empty()),
        "{:?}",
        ended.account
    );
    assert_eq!(ended.config, SyncConfigState::None);
    assert_eq!(ended.round, None);
    state.sync().join();
    assert_eq!(accepted.load(Ordering::SeqCst), 1, "one join reached it");
}

/// What makes the server stop taking a device that joined with the test's password, done from another device.
#[derive(Clone, Copy, Debug)]
enum Cutoff {
    /// The password is changed: the device's `auth` is refused.
    PasswordChanged,
    /// The account is reset and set up again with the same password: the device's `auth` is taken, but its key is not the account's.
    AccountSetUpAgain,
}

#[test]
fn once_the_server_stops_taking_this_device_nothing_runs_until_the_password_is_entered_again() {
    for cutoff in [Cutoff::PasswordChanged, Cutoff::AccountSetUpAgain] {
        let scene = scene_media();
        let (base, paths) = server_serve(&scene.scene.root.path().join("server"));
        let code = user_add(&paths, USER).unwrap();
        let opened = Arc::new(AtomicUsize::new(0));
        let desktop = state_open_in(
            &scene.scene.data,
            &scene,
            11,
            fit_runner_unused(),
            false,
            remote_open_hooked(hook_none(), Arc::clone(&opened)),
        );
        ready(&desktop, &scene);
        setup_with(&desktop, &base, PASSWORD, Some(&code));
        desktop.sync().join();
        assert!(finished(&desktop), "{cutoff:?}");
        let password = match cutoff {
            Cutoff::PasswordChanged => {
                let other = account_join(&base, USER, PASSWORD, None).unwrap().0;
                account_password_change(&other, PASSWORD_NEW).unwrap();
                PASSWORD_NEW
            }
            Cutoff::AccountSetUpAgain => {
                let code = user_reset(&paths, USER).unwrap();
                account_join(&base, USER, PASSWORD, Some(&code)).unwrap();
                PASSWORD
            }
        };
        // Another device of the account's, on the server as it stands now, joined with nothing.
        let phone = state_open_in(
            &scene.scene.root.path().join("phone"),
            &scene,
            12,
            fit_runner_unused(),
            false,
            remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
        );
        setup_with(&phone, &base, password, None);
        phone.sync().join();
        // The desktop's next sending (for one cutoff) or round (for the other) is refused, and says to enter the password again.
        match cutoff {
            Cutoff::PasswordChanged => {
                commands::sync_push(&desktop).unwrap();
                desktop.sync().join();
                let stopped = commands::sync_state(&desktop).unwrap();
                assert!(stopped.push_failed.is_some(), "{cutoff:?}");
            }
            Cutoff::AccountSetUpAgain => {
                commands::sync_now(&desktop).unwrap();
                desktop.sync().join();
                let stopped = commands::sync_state(&desktop).unwrap();
                assert!(
                    matches!(stopped.last, Some(SyncLast::Failed { .. })),
                    "{cutoff:?}"
                );
            }
        }
        let stopped = commands::sync_state(&desktop).unwrap();
        assert!(stopped.password_needed, "{cutoff:?}: {:?}", stopped.last);
        // Its key may no longer be the account's, which a password change would put back: refused.
        let change = commands::sync_password_change(
            &desktop,
            SyncPasswordChangeRequest {
                new_password: "test-password-refused".to_string(),
            },
        )
        .unwrap_err();
        assert_eq!(change.kind, ErrorKind::User, "{cutoff:?}");
        assert!(matches!(stopped.config, SyncConfigState::SetUp { .. }));
        // Nothing starts meanwhile: not Home shown, not the app going to the background, not answers.
        let opened_before = opened.load(Ordering::SeqCst);
        commands::sync_now(&desktop).unwrap();
        commands::sync_push(&desktop).unwrap();
        review_one(&desktop);
        scene.clock.advance(SYNC_PUSH_AFTER_ANSWER_MIN_MS);
        review_one(&desktop);
        desktop.sync().round_start();
        desktop.sync().join();
        assert_eq!(opened.load(Ordering::SeqCst), opened_before, "{cutoff:?}");
        let still = commands::sync_state(&desktop).unwrap();
        assert!(still.password_needed);
        assert_eq!((still.round, still.pushing), (None, false));
        // The password entered again (no code): it syncs again, sending what it did meanwhile and taking in what the server holds.
        let resumed = setup_with(&desktop, &base, password, None);
        assert_eq!(
            resumed.account,
            Some(SyncAccount::Joined {
                joined: SyncJoined::SignedIn
            }),
            "{cutoff:?}"
        );
        assert!(!resumed.password_needed, "{cutoff:?}");
        desktop.sync().join();
        assert!(finished(&desktop), "{cutoff:?}: {:?}", last(&desktop));
        // Until neither has anything new: a round may itself write an event.
        for state in [&phone, &desktop].repeat(2) {
            commands::sync_now(state).unwrap();
            state.sync().join();
            assert!(finished(state), "{cutoff:?}");
        }
        assert_eq!(fold_ids(&desktop), fold_ids(&phone), "{cutoff:?}");
    }
}

#[test]
fn changing_the_password_from_the_app_cuts_the_old_one_off_and_a_round_holding_the_old_auth_records_nothing()
 {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let gate = Gate::default();
    let infos = Arc::new(AtomicUsize::new(0));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(
            hook_holding("info", 0, Arc::clone(&infos), gate.clone()),
            Arc::new(AtomicUsize::new(0)),
        ),
    );
    ready(&state, &scene);
    let set_up = setup(&state, &base);
    gate.open();
    state.sync().join();
    assert!(finished(&state));
    // Refused at once: a password too short to choose.
    let refused = commands::sync_password_change(
        &state,
        SyncPasswordChangeRequest {
            new_password: "short".to_string(),
        },
    )
    .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::User);
    assert_eq!(
        commands::sync_state(&state).unwrap().account,
        set_up.account
    );
    // A round waits at the server with the old `auth` while the password changes.
    gate.close();
    let arrived = Arc::clone(&infos);
    let before = arrived.load(Ordering::SeqCst);
    commands::sync_now(&state).unwrap();
    wait_until("the round to hold the old auth", || {
        arrived.load(Ordering::SeqCst) == before + 1
    });
    let auth_before = sync_config_read(state.paths()).unwrap().auth;
    let changing = commands::sync_password_change(
        &state,
        SyncPasswordChangeRequest {
            new_password: PASSWORD_NEW.to_string(),
        },
    )
    .unwrap();
    assert_eq!(changing.account, Some(SyncAccount::PasswordChanging));
    let changed = account_settled(&state);
    assert_eq!(changed.account, Some(SyncAccount::PasswordChanged));
    assert_ne!(sync_config_read(state.paths()).unwrap().auth, auth_before);
    // The old round, its settings gone, records nothing (whether the server refuses it or its next step gives up); the round under the new settings syncs.
    gate.open();
    state.sync().join();
    let after = commands::sync_state(&state).unwrap();
    assert!(!after.password_needed);
    assert!(finished(&state), "{:?}", after.last);
    assert_eq!(after.account, Some(SyncAccount::PasswordChanged));
    // Another device signs in with the new password only.
    assert!(account_join(&base, USER, PASSWORD, None).is_err());
    assert!(account_join(&base, USER, PASSWORD_NEW, None).is_ok());
}

#[test]
fn records_no_device_of_the_account_could_read_are_passed_over_and_counted_until_the_settings_change()
 {
    let scene = scene_media();
    let base = server_start(&scene.scene.root.path().join("server"));
    let state = state_open_in(
        &scene.scene.data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&state, &scene);
    setup(&state, &base);
    state.sync().join();
    // Put on the server under the account's sign-in: bytes sealed under no key, and a record sealed under the account's key by a newer version.
    let config = sync_config_read(state.paths()).unwrap();
    let mut transport = HttpTransport::new(&base, USER, &config.auth).unwrap();
    let mailbox_id = transport.info().unwrap().mailbox_id;
    let newer_id = "test-record-newer";
    let mut newer = vec![CRYPT_EVENT_VERSION + 1];
    newer.extend_from_slice(b"{}");
    transport
        .records_append(
            &mailbox_id,
            &[
                RecordSealed {
                    event_id: "test-record-junk".to_string(),
                    sealed: vec![7; 64],
                },
                RecordSealed {
                    event_id: newer_id.to_string(),
                    sealed: record_seal(
                        &config.master_key().keys().record,
                        &event_associated(newer_id),
                        &newer,
                    ),
                },
            ],
        )
        .unwrap();
    let counted = |state: &AppState| {
        let shown = commands::sync_state(state).unwrap();
        let unreadable = shown
            .warnings
            .iter()
            .filter(|warning| **warning == SyncWarning::RecordsUnreadable { count: 1 })
            .count();
        let newer = shown
            .warnings
            .iter()
            .filter(|warning| **warning == SyncWarning::RecordsNewer { count: 1 })
            .count();
        (unreadable, newer)
    };
    // The round that meets them counts them, and a later round, which no longer meets them, keeps the count.
    for _ in 0..2 {
        commands::sync_now(&state).unwrap();
        state.sync().join();
        assert!(finished(&state), "{:?}", last(&state));
        assert_eq!(counted(&state), (1, 1));
    }
    // Set up anew: the counts are of the settings before.
    setup(&state, &base);
    state.sync().join();
    assert_eq!(counted(&state), (0, 0));
}

/// Set for the child process of `nothing_secret_reaches_what_the_app_shows_or_logs`: the server's base URL, the setup code and the data directory, separated by newlines.
const SECRETS_CHILD_ENV: &str = "SHUHARI_TEST_SECRETS_CHILD";
const SECRETS_TEST: &str = "nothing_secret_reaches_what_the_app_shows_or_logs";
const PASSWORD_THIRD: &str = "test-password-third-one";

/// Where syncing stands, printed as Home receives it and as a debug print shows it, for the parent to search.
fn secrets_shown(state: &AppState) {
    let shown = commands::sync_state(state).unwrap();
    eprintln!("test: state {}", serde_json::to_string(&shown).unwrap());
    eprintln!("test: state {shown:?}");
}

/// The child's part: sets the account up with the code, has its password changed elsewhere (so a round is refused and logged), fails to join with a wrong password, joins with the new one, changes it again; printing where syncing stands at each step.
fn secrets_child(spec: &str) {
    let mut lines = spec.lines();
    let (base, code, data) = (
        lines.next().unwrap(),
        lines.next().unwrap(),
        Path::new(lines.next().unwrap()),
    );
    let scene = scene_media();
    let state = state_open_in(
        data,
        &scene,
        11,
        fit_runner_unused(),
        false,
        remote_open_hooked(hook_none(), Arc::new(AtomicUsize::new(0))),
    );
    ready(&state, &scene);
    let set_up = setup_with(&state, base, PASSWORD, Some(code));
    assert!(matches!(set_up.account, Some(SyncAccount::Joined { .. })));
    state.sync().join();
    secrets_shown(&state);
    let other = account_join(base, USER, PASSWORD, None).unwrap().0;
    account_password_change(&other, PASSWORD_NEW).unwrap();
    commands::sync_now(&state).unwrap();
    state.sync().join();
    assert!(commands::sync_state(&state).unwrap().password_needed);
    secrets_shown(&state);
    let wrong = setup_with(&state, base, PASSWORD, None);
    assert!(matches!(
        wrong.account,
        Some(SyncAccount::JoinFailed { .. })
    ));
    secrets_shown(&state);
    setup_with(&state, base, PASSWORD_NEW, None);
    state.sync().join();
    commands::sync_password_change(
        &state,
        SyncPasswordChangeRequest {
            new_password: PASSWORD_THIRD.to_string(),
        },
    )
    .unwrap();
    assert_eq!(
        account_settled(&state).account,
        Some(SyncAccount::PasswordChanged)
    );
    state.sync().join();
    assert!(finished(&state));
    secrets_shown(&state);
}

#[test]
fn nothing_secret_reaches_what_the_app_shows_or_logs() {
    if let Ok(spec) = std::env::var(SECRETS_CHILD_ENV) {
        secrets_child(&spec);
        return;
    }
    // The app logs to its error output, which only a process of its own can read whole: this test runs its part in a child, this same test binary, and reads all it printed.
    let root = tempfile::tempdir().unwrap();
    let (base, paths) = server_serve(&root.path().join("server"));
    let code = user_add(&paths, USER).unwrap();
    let data = root.path().join("data");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([SECRETS_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(
            SECRETS_CHILD_ENV,
            format!("{base}\n{code}\n{}", data.display()),
        )
        .output()
        .unwrap();
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{printed}");
    // What it printed is what is to be searched: the states, a round refused, and a join refused.
    for expected in [
        "test: state {",
        "shuhari: sync: the round failed",
        "shuhari: sync: a step on the account failed",
    ] {
        assert!(printed.contains(expected), "{expected:?} in {printed}");
    }
    let config = sync_config_read(&shuhari_core::store::StorePaths::new(&data)).unwrap();
    // Each password's `auth` depends on the account salt it was stretched with, which each change draws anew: the last is in the settings, the others are gone with their salts.
    let mut secrets: Vec<String> = [PASSWORD, PASSWORD_NEW, PASSWORD_THIRD]
        .iter()
        .map(|password| password.to_string())
        .collect();
    secrets.extend([
        code.clone(),
        protocol_setup_code_canonical(&code),
        config.auth.to_string(),
        config.master_key.to_string(),
    ]);
    for secret in &secrets {
        assert!(!printed.contains(secret.as_str()), "a secret in {printed}");
    }
}
