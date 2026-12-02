//! The app's fitting of the model on a worker thread (`shuhari_app::model_fit_run`), with the runner stood in: what it ends in, that only one runs, that it and a table build never compute at once, that an out-of-date fit starts again, that the app fits by itself when a fit is due, and that a fit the app started lands only at Home's reading of the status, with the table for it started at once.

use shuhari_core::store::AnkiImportReplace;
use std::num::NonZeroUsize;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use shuhari_app::app_state::{AppState, BACKUP_EVERY_WRITES};
use shuhari_app::commands;
use shuhari_app::dto::{
    DeckHandoverRequest, ImportRunRequest, ModelFitDue, ModelFitOutcome, ModelFitRun,
    ModelFitRunRequest,
};
use shuhari_app::efficiency_build::EfficiencyRunner;
use shuhari_app::model_fit_run::ModelFitRunner;
use shuhari_core::event::{EventBody, EventModelFitRequest, EventRevealButton};
use shuhari_core::history::Grade;
use shuhari_core::model::{ModelError, ModelFit, ModelItems, model_fit};
use shuhari_core::session::SessionNext;
use shuhari_core::settings::SettingsChange;
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, Mailbox, RandomFake, SessionScene, SyncDevice,
    mailbox_receive, mailbox_send,
};

fn threads() -> NonZeroUsize {
    NonZeroUsize::new(2).unwrap()
}

/// Every seed's fit is one real fit with seed 1, trained once: a fit that beats the defaults without training 40 times.
fn fitter_trained() -> impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync {
    let trained: OnceLock<Result<ModelFit, ModelError>> = OnceLock::new();
    move |items, _| trained.get_or_init(|| model_fit(items, 1)).clone()
}

/// A runner that fits with `fitter_trained`, logging "fit" in `log`.
fn runner_trained(log: Arc<Mutex<Vec<&'static str>>>) -> ModelFitRunner {
    Arc::new(move |job| {
        log.lock().unwrap().push("fit");
        Ok(job.run_with(threads(), fitter_trained())?)
    })
}

/// A table builder that only logs "table" in `log` and fails, which Home shows and nothing records.
fn efficiency_logged(log: Arc<Mutex<Vec<&'static str>>>) -> EfficiencyRunner {
    Arc::new(move |_| {
        log.lock().unwrap().push("table");
        Err(shuhari_app::dto::ErrorReport::internal("test-table"))
    })
}

fn state_open(
    scene: &SessionScene,
    fit: ModelFitRunner,
    automatic: bool,
    efficiency: Option<EfficiencyRunner>,
) -> AppState {
    state_open_backing_up(scene, fit, automatic, efficiency, BACKUP_EVERY_WRITES)
}

/// `state_open`, backing the log up every `backup_every_writes` writes.
fn state_open_backing_up(
    scene: &SessionScene,
    fit: ModelFitRunner,
    automatic: bool,
    efficiency: Option<EfficiencyRunner>,
    backup_every_writes: u32,
) -> AppState {
    AppState::open(
        &scene.scene.data,
        Box::new(scene.clock.clone()),
        Box::new(RandomFake::new(11)),
        false,
        backup_every_writes,
        None,
        efficiency,
        fit,
        automatic,
        shuhari_app::sync_run::SyncAllowance::Allowed(
            shuhari_app::sync_run::sync_remote_open_http(),
        ),
    )
    .expect("the app state opens")
}

fn import(state: &AppState, scene: &SessionScene) {
    commands::import_run(
        state,
        ImportRunRequest {
            collection_path: scene.scene.collection.to_str().unwrap().to_string(),
            replace: None,
        },
    )
    .expect("import");
}

/// Imported, the deck handed over, and the scene's frozen file (the defaults) the model in use.
fn ready(state: &AppState, scene: &SessionScene) {
    import(state, scene);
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

fn run_of(state: &AppState) -> ModelFitRun {
    commands::status(state).unwrap().model_fit.run
}

fn model_events(state: &AppState) -> Vec<shuhari_core::event::EventModelFit> {
    let events = state.lock_recovered().session.store().events().unwrap();
    events
        .iter()
        .filter_map(|event| match event.body() {
            Ok(EventBody::ModelFit(fit)) => Some(fit),
            _ => None,
        })
        .collect()
}

fn model_event(state: &AppState) -> shuhari_core::event::EventModelFit {
    let events = state.lock_recovered().session.store().events().unwrap();
    events
        .iter()
        .rev()
        .find_map(|event| match event.body() {
            Ok(EventBody::ModelFit(fit)) => Some(fit),
            _ => None,
        })
        .unwrap()
}

#[test]
fn an_asked_fit_runs_on_a_worker_and_ends_with_the_fit_adopted() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open(&scene, runner_trained(Arc::clone(&log)), false, None);
    ready(&state, &scene);
    assert_eq!(run_of(&state), ModelFitRun::Idle);
    let started = commands::model_fit_start(&state).unwrap();
    assert!(matches!(
        started,
        ModelFitRun::Running {
            request: ModelFitRunRequest::Asked,
            ..
        }
    ));
    state.model_fit_join();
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
    assert_eq!(status.model_fit.due, ModelFitDue::NotDue);
    assert_eq!(status.model_fit.reviews_since, 0);
    let since = status.model_fit.since.unwrap();
    assert!(since.fit);
    assert_eq!(since.event_id, status.model.unwrap().event_id);
    assert_eq!(
        model_event(&state).request,
        Some(EventModelFitRequest::Asked)
    );
    assert_eq!(*log.lock().unwrap(), ["fit"]);
}

#[test]
fn a_fit_that_fails_or_panics_ends_as_failed_and_records_nothing() {
    for runner in [
        Arc::new(|_: &_| Err(shuhari_app::dto::ErrorReport::internal("test-failure")))
            as ModelFitRunner,
        Arc::new(
            |_: &_| -> Result<shuhari_core::session::SessionFitRun, shuhari_app::dto::ErrorReport> {
                panic!("test-panic")
            },
        ) as ModelFitRunner,
    ] {
        let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
        let state = state_open(&scene, runner, false, None);
        ready(&state, &scene);
        let before = state
            .lock_recovered()
            .session
            .store()
            .events()
            .unwrap()
            .len();
        commands::model_fit_start(&state).unwrap();
        state.model_fit_join();
        match run_of(&state) {
            ModelFitRun::Failed { message } => assert!(message.contains("test-"), "{message}"),
            other => panic!("failed: {other:?}"),
        }
        assert_eq!(
            state
                .lock_recovered()
                .session
                .store()
                .events()
                .unwrap()
                .len(),
            before
        );
        // The app goes on: reviewing still works.
        commands::review_next(&state).unwrap();
    }
}

/// A runner that says it started and waits for the test's signal before fitting with `fitter_trained`; logs "fit" for each fit.
fn runner_waiting(
    log: Arc<Mutex<Vec<&'static str>>>,
) -> (ModelFitRunner, Receiver<()>, Sender<()>) {
    let (started_send, started) = channel();
    let (go, go_receive) = channel::<()>();
    let started_send = Mutex::new(started_send);
    let go_receive = Mutex::new(go_receive);
    let runner: ModelFitRunner = Arc::new(move |job| {
        log.lock().unwrap().push("fit");
        started_send.lock().unwrap().send(()).unwrap();
        go_receive.lock().unwrap().recv().unwrap();
        Ok(job.run_with(threads(), fitter_trained())?)
    });
    (runner, started, go)
}

#[test]
fn one_fit_at_a_time_and_no_table_is_built_until_it_has_ended() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (runner, started, go) = runner_waiting(Arc::clone(&log));
    let state = state_open(
        &scene,
        runner,
        false,
        Some(efficiency_logged(Arc::clone(&log))),
    );
    ready(&state, &scene);
    commands::model_fit_start(&state).unwrap();
    started.recv().unwrap();
    // A second press meanwhile changes nothing; Home reads the fit running, with its seeds, and no table build starts.
    assert!(matches!(
        commands::model_fit_start(&state).unwrap(),
        ModelFitRun::Running { .. }
    ));
    match run_of(&state) {
        ModelFitRun::Running {
            seeds_total,
            seeds_done,
            ..
        } => {
            assert_eq!((seeds_total, seeds_done), (Some(40), Some(0)));
        }
        other => panic!("running: {other:?}"),
    }
    // Reviewing goes on while it runs.
    commands::review_next(&state).unwrap();
    go.send(()).unwrap();
    // The fit stores the model it adopted, and starts the table's build for it in the same step: no reading of the status is needed.
    state.model_fit_join();
    state.efficiency_build_join();
    assert_eq!(*log.lock().unwrap(), ["fit", "table"]);
}

#[test]
fn a_fit_out_of_date_when_it_ends_is_not_recorded_and_starts_again() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (runner, started, go) = runner_waiting(Arc::clone(&log));
    let state = state_open(&scene, runner, false, None);
    ready(&state, &scene);
    commands::model_fit_start(&state).unwrap();
    started.recv().unwrap();
    // The model in use changes while the fit runs.
    let defaults = state
        .with_session(|session| session.model_default())
        .unwrap()
        .unwrap()
        .event
        .event_id;
    go.send(()).unwrap();
    started.recv().unwrap();
    go.send(()).unwrap();
    state.model_fit_join();
    assert_eq!(*log.lock().unwrap(), ["fit", "fit"]);
    assert!(matches!(
        run_of(&state),
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            ..
        }
    ));
    // Weighed against the model in use when it ended.
    assert_eq!(
        model_event(&state).replaced.unwrap().model_fit_event_id,
        defaults
    );
}

#[test]
fn the_app_fits_by_itself_after_an_import_when_there_is_no_model_and_not_when_none_is_due() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open(&scene, runner_trained(Arc::clone(&log)), true, None);
    // Before any import: too little to fit, and nothing starts.
    state.model_fit_kick_automatic();
    state.model_fit_join();
    assert!(log.lock().unwrap().is_empty());
    assert!(matches!(
        commands::status(&state).unwrap().model_fit.due,
        ModelFitDue::TooLittle { .. }
    ));
    import(&state, &scene);
    state.model_fit_join();
    assert_eq!(*log.lock().unwrap(), ["fit"]);
    // Ended, but not stored until Home reads the status.
    assert!(model_events(&state).is_empty());
    let status = commands::status(&state).unwrap();
    assert!(matches!(
        status.model_fit.run,
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            ..
        }
    ));
    assert_eq!(
        model_event(&state).request,
        Some(EventModelFitRequest::Automatic)
    );
    // Not due now: the start-up kick starts nothing.
    state.model_fit_kick_automatic();
    state.model_fit_join();
    assert_eq!(*log.lock().unwrap(), ["fit"]);
}

#[test]
fn with_automatic_fits_off_a_due_fit_starts_only_when_asked() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open(&scene, runner_trained(Arc::clone(&log)), false, None);
    import(&state, &scene);
    state.model_fit_kick_automatic();
    state.model_fit_join();
    assert!(log.lock().unwrap().is_empty());
    assert_eq!(
        commands::status(&state).unwrap().model_fit.due,
        ModelFitDue::First
    );
}

/// One review of the card the scheduler offers, through the session.
fn review_once(state: &AppState) {
    state
        .with_session(|session| {
            let SessionNext::Presented(_) = session.review_next().unwrap() else {
                panic!("a card is due")
            };
            session.review_shown(1).unwrap();
            session
                .review_reveal(EventRevealButton::Show, 2, Vec::new())
                .unwrap();
            session
                .review_grade(Grade::Good, false, 3, 4, Vec::new())
                .unwrap();
        })
        .unwrap();
}

/// Refits due after every review.
fn refit_after_one(state: &AppState) {
    state
        .with_session(|session| {
            session
                .settings_set(&SettingsChange {
                    refit_after_reviews: Some(1),
                    ..Default::default()
                })
                .map(|_| ())
        })
        .unwrap()
        .unwrap();
}

#[test]
fn an_automatic_fit_that_ends_during_a_sitting_lands_only_at_home_s_reading_with_its_table_started()
{
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (runner, started, go) = runner_waiting(Arc::clone(&log));
    let state = state_open(
        &scene,
        runner,
        true,
        Some(efficiency_logged(Arc::clone(&log))),
    );
    // The library's defaults in use: a first fit is due, which nothing has started yet.
    ready_quiet(&state, &scene, |session, _| {
        session.model_default().map(|_| ())
    });
    let before = model_event_id(&state);
    review_once(&state);
    assert_eq!(run_of_dto(&state), ModelFitRun::Idle);
    assert!(matches!(
        commands::status(&state).unwrap().model_fit.run,
        ModelFitRun::Running {
            request: ModelFitRunRequest::Automatic,
            ..
        }
    ));
    started.recv().unwrap();
    // A sitting starts, and the fit ends while its card is up.
    let card = commands::review_next(&state).unwrap();
    go.send(()).unwrap();
    state.model_fit_join();
    assert_eq!(model_event_id(&state), before, "not stored mid-sitting");
    assert!(matches!(run_of_dto(&state), ModelFitRun::Running { .. }));
    // The card is finished, and the sitting goes on, under the model it began with.
    drop(card);
    state
        .with_session(|session| {
            session.review_shown(1).unwrap();
            session
                .review_reveal(EventRevealButton::Show, 2, Vec::new())
                .unwrap();
            session
                .review_grade(Grade::Good, false, 3, 4, Vec::new())
                .unwrap();
        })
        .unwrap();
    review_once(&state);
    assert_eq!(model_event_id(&state), before);
    assert_eq!(*log.lock().unwrap(), ["fit"]);
    // Home's reading stores it, and the table for it is started in the same step.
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
    assert_ne!(status.model.unwrap().event_id, before);
    assert_eq!(
        model_event(&state).request,
        Some(EventModelFitRequest::Automatic)
    );
    state.efficiency_build_join();
    assert_eq!(*log.lock().unwrap(), ["fit", "table"]);
}

#[test]
fn an_automatic_fit_out_of_date_at_home_s_reading_and_no_longer_due_is_not_started_again() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (runner, started, go) = runner_waiting(Arc::clone(&log));
    let state = state_open(&scene, runner, true, None);
    import(&state, &scene);
    commands::deck_handover(
        &state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
    // The import started a first fit; a model is loaded while it runs, and none is due after.
    started.recv().unwrap();
    state
        .with_session(|session| session.model_load_frozen(&scene.frozen).map(|_| ()))
        .unwrap()
        .unwrap();
    go.send(()).unwrap();
    state.model_fit_join();
    let loaded = model_event_id(&state);
    let status = commands::status(&state).unwrap();
    assert_eq!(status.model_fit.run, ModelFitRun::Idle);
    assert_eq!(status.model_fit.due, ModelFitDue::NotDue);
    assert_eq!(model_event_id(&state), loaded, "nothing stored");
    assert_eq!(*log.lock().unwrap(), ["fit"]);
}

#[test]
fn a_failed_automatic_fit_is_not_started_again_at_every_reading() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let calls = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&calls);
    let runner: ModelFitRunner = Arc::new(move |_| {
        *counted.lock().unwrap() += 1;
        Err(shuhari_app::dto::ErrorReport::internal("test-failure"))
    });
    let state = state_open(&scene, runner, true, None);
    import(&state, &scene);
    state.model_fit_join();
    assert_eq!(*calls.lock().unwrap(), 1);
    for _ in 0..3 {
        let status = commands::status(&state).unwrap();
        assert_eq!(status.model_fit.due, ModelFitDue::First);
        assert!(matches!(status.model_fit.run, ModelFitRun::Failed { .. }));
        state.model_fit_join();
    }
    assert_eq!(*calls.lock().unwrap(), 1, "latched");
    // The button still fits.
    commands::model_fit_start(&state).unwrap();
    state.model_fit_join();
    assert_eq!(*calls.lock().unwrap(), 2);
}

#[test]
fn a_fit_waits_for_a_table_build_under_way_to_end() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (fit_runner, fit_started, fit_go) = runner_waiting(Arc::clone(&log));
    let (table_started_send, table_started) = channel();
    let (table_go, table_go_receive) = channel::<()>();
    let table_started_send = Mutex::new(table_started_send);
    let table_go_receive = Mutex::new(table_go_receive);
    let table_log = Arc::clone(&log);
    // The first build waits for the test's signal; the one the adopted fit starts does not.
    let first = std::sync::atomic::AtomicBool::new(true);
    let table: EfficiencyRunner = Arc::new(move |_| {
        table_log.lock().unwrap().push("table");
        if first.swap(false, std::sync::atomic::Ordering::SeqCst) {
            table_started_send.lock().unwrap().send(()).unwrap();
            table_go_receive.lock().unwrap().recv().unwrap();
        }
        table_log.lock().unwrap().push("table-end");
        Err(shuhari_app::dto::ErrorReport::internal("test-table"))
    });
    let state = state_open(&scene, fit_runner, false, Some(table));
    ready(&state, &scene);
    // Home's reading starts the table's build; a fit asked for meanwhile does not compute until it has ended.
    commands::status(&state).unwrap();
    table_started.recv().unwrap();
    commands::model_fit_start(&state).unwrap();
    assert_eq!(
        fit_started.recv_timeout(std::time::Duration::from_millis(300)),
        Err(RecvTimeoutError::Timeout),
        "the fit computed while the table was being built"
    );
    table_go.send(()).unwrap();
    fit_started.recv().unwrap();
    fit_go.send(()).unwrap();
    state.model_fit_join();
    state.efficiency_build_join();
    assert_eq!(
        *log.lock().unwrap(),
        ["table", "table-end", "fit", "table", "table-end"]
    );
}

#[test]
fn an_automatic_refit_kept_by_the_kind_guard_reads_so_on_home() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    // The model in use: the research frozen file, whose recall keeps falling; the trained fit's levels off and beats it.
    let frozen: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../research/frozen/owner-2026-11-10.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let falling: Vec<f32> =
        serde_json::from_value(frozen["conditions"]["C4"]["parameters"].clone()).unwrap();
    shuhari_core::test_support::frozen_write(&scene.frozen, &falling);
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open(&scene, runner_trained(Arc::clone(&log)), true, None);
    ready_quiet(&state, &scene, |session, scene| {
        session.model_load_frozen(&scene.frozen).map(|_| ())
    });
    refit_after_one(&state);
    review_once(&state);
    commands::status(&state).unwrap();
    state.model_fit_join();
    let status = commands::status(&state).unwrap();
    assert!(
        matches!(
            status.model_fit.run,
            ModelFitRun::Done {
                outcome: ModelFitOutcome::KeptKindGuard,
                ..
            }
        ),
        "{:?}",
        status.model_fit.run
    );
    let kept = status.model.unwrap().kept.unwrap();
    assert!(kept.automatic && kept.kind_guard);
}

#[test]
fn with_the_defaults_in_use_a_first_fit_is_due_and_the_app_makes_it() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open(&scene, runner_trained(Arc::clone(&log)), true, None);
    import(&state, &scene);
    state.model_fit_join();
    // Undo the first fit's chance: the defaults loaded over it, then Home's reading.
    commands::status(&state).unwrap();
    state
        .with_session(|session| session.model_default().map(|_| ()))
        .unwrap()
        .unwrap();
    let status = commands::status(&state).unwrap();
    assert!(matches!(status.model_fit.run, ModelFitRun::Running { .. }));
    state.model_fit_join();
    let status = commands::status(&state).unwrap();
    assert!(matches!(
        status.model_fit.run,
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            ..
        }
    ));
    assert_eq!(*log.lock().unwrap(), ["fit", "fit"]);
}

#[test]
fn an_adopted_fit_reads_as_not_in_use_once_a_later_model_arrives_from_another_store() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open(&scene, runner_trained(Arc::clone(&log)), false, None);
    ready(&state, &scene);
    commands::model_fit_start(&state).unwrap();
    state.model_fit_join();
    assert!(matches!(
        run_of(&state),
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            in_use_instead: None,
            ..
        }
    ));
    // Another store loads a model, stamped a day after this one's clock, and its events are merged here.
    let mut other = SyncDevice::open(
        &scene.scene.root.path().join("other"),
        scene.clock.peek() + 86_400_000,
        12,
    );
    other.session.model_load_frozen(&scene.frozen).unwrap();
    let later = model_event_id_of(&mut other.session);
    let mut mailbox = Mailbox::new("test-mailbox");
    mailbox_send(&mut other.session, &mut mailbox, 100);
    state
        .with_session(|session| mailbox_receive(session, &mailbox, 100))
        .unwrap()
        .expect("events to merge");
    match run_of(&state) {
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            in_use_instead: Some(instead),
            ..
        } => assert_eq!(instead.event_id, later),
        other => panic!("an adopted fit not in use: {other:?}"),
    }
}

fn model_event_id_of(session: &mut shuhari_core::session::Session) -> String {
    shuhari_core::model_source::ModelInUse::latest(&session.store().ledger().unwrap())
        .unwrap()
        .entry
        .event_id
}

/// Imported, the deck handed over and `model` put in use, through the session, so that no automatic fit is started on the way.
fn ready_quiet(
    state: &AppState,
    scene: &SessionScene,
    model: impl FnOnce(
        &mut shuhari_core::session::Session,
        &SessionScene,
    ) -> Result<(), shuhari_core::Error>,
) {
    state
        .with_session(|session| {
            session.anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)?;
            session.deck_handover(FIXTURE_DECK_TURKISH)?;
            model(session, scene)
        })
        .unwrap()
        .unwrap();
}

fn run_of_dto(state: &AppState) -> ModelFitRun {
    state.model_fit_run_dto(None)
}

fn model_event_id(state: &AppState) -> String {
    shuhari_core::model_source::ModelInUse::latest(
        &state.lock_recovered().session.store().ledger().unwrap(),
    )
    .unwrap()
    .entry
    .event_id
}

/// How many backups of the log the scene's store holds.
fn backups_count(scene: &SessionScene) -> usize {
    std::fs::read_dir(scene.scene.data.join("backups"))
        .map(|entries| entries.count())
        .unwrap_or(0)
}

#[test]
fn a_fit_stored_asked_for_or_automatic_counts_toward_the_next_backup() {
    // Asked for: the worker stores it.
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let log = Arc::new(Mutex::new(Vec::new()));
    let state = state_open_backing_up(&scene, runner_trained(Arc::clone(&log)), false, None, 1);
    ready(&state, &scene);
    let before = backups_count(&scene);
    commands::model_fit_start(&state).unwrap();
    state.model_fit_join();
    assert_eq!(backups_count(&scene), before + 1);
    // Automatic: Home's reading stores it.
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let state = state_open_backing_up(&scene, runner_trained(Arc::clone(&log)), true, None, 1);
    import(&state, &scene);
    state.model_fit_join();
    let before = backups_count(&scene);
    assert!(matches!(
        commands::status(&state).unwrap().model_fit.run,
        ModelFitRun::Done {
            outcome: ModelFitOutcome::Adopted,
            ..
        }
    ));
    assert_eq!(backups_count(&scene), before + 1);
    assert_eq!(*log.lock().unwrap(), ["fit", "fit"]);
}
