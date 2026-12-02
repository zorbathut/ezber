//! The command layer against real stores built from synthetic collections: what each command returns and what it appends, without a Tauri runtime.

use serde_json::Value;
use shuhari_app::app_state::{AppState, BACKUP_EVERY_WRITES};
use shuhari_app::commands;
use shuhari_app::dto::{
    BrowseAnkiRole, BrowseCardRequest, BrowseReview, BrowseSearchRequest, BrowseState,
    DeckHandoverRequest, DeckImportDeckState, DeckImportPlan, DeckImportPreview,
    DeckImportPreviewRequest, DeckImportRun, DeckImportRunRequest, ErrorKind, ErrorReport,
    FocusLapse, ImportReplaceShown, ImportRun, ImportRunOutcome, ImportRunRequest, ImportSnapshot,
    ImportSummary, ModelDue, ModelKind, RevealButton, ReviewAbandonRequest, ReviewAbandoned,
    ReviewCard, ReviewContinueRequest, ReviewCorrectRequest, ReviewGradeRequest, ReviewNext,
    ReviewPick, ReviewPrevious, ReviewRevealRequest, ReviewShownRequest, SettingsSetRequest,
    StatusOutlook,
};
use shuhari_app::efficiency_build::{EfficiencyRunner, efficiency_runner_default};
use shuhari_app::media_scheme::{MEDIA_BASE_URL, MEDIA_BASE_WEBKIT, media_respond};
use shuhari_core::event::{EventBody, EventReview, card_id_anki};
use shuhari_core::store_event::EventRecord;
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, PackageFixture, REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY,
    REVIEW_CARD_SUSPENDED, RandomFake, SessionScene, card_turkish, note_basic, turkish_export,
};
use tauri::http::{Method, Request, StatusCode};

fn state_open(scene: &SessionScene, scripted: bool, backup_every_writes: u32) -> AppState {
    AppState::open(
        &scene.scene.data,
        Box::new(scene.clock.clone()),
        Box::new(RandomFake::new(11)),
        scripted,
        backup_every_writes,
        None,
        None,
        fit_runner_unused(),
        false,
        shuhari_app::sync_run::SyncAllowance::Allowed(
            shuhari_app::sync_run::sync_remote_open_http(),
        ),
    )
    .expect("the app state opens")
}

/// A fit runner for tests that start no fit.
fn fit_runner_unused() -> shuhari_app::model_fit_run::ModelFitRunner {
    std::sync::Arc::new(
        |_| -> Result<shuhari_core::session::SessionFitRun, ErrorReport> {
            panic!("this test starts no fit")
        },
    )
}

fn anki_imported(outcome: ImportRunOutcome) -> ImportRun {
    match outcome {
        ImportRunOutcome::Imported { run } => *run,
        other => panic!("expected an import, got {other:?}"),
    }
}

fn import(state: &AppState, scene: &SessionScene) {
    anki_imported(
        commands::import_run(
            state,
            ImportRunRequest {
                collection_path: scene.scene.collection.to_str().unwrap().to_string(),
                replace: None,
            },
        )
        .expect("import"),
    );
}

/// Imported, the Turkish deck handed over and a model loaded: ready to review.
fn state_ready(scene: &SessionScene) -> AppState {
    let state = state_open(scene, false, BACKUP_EVERY_WRITES);
    import(&state, scene);
    commands::deck_handover(
        &state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .expect("handover");
    state
        .with_session(|session| session.model_load_frozen(&scene.frozen).map(|_| ()))
        .unwrap()
        .expect("model");
    state
}

fn events(state: &AppState) -> Vec<EventRecord> {
    // Recovered, so a test can read the log after it poisoned the lock on purpose.
    state.lock_recovered().session.store().events().unwrap()
}

fn payload(event: &EventRecord) -> Value {
    serde_json::from_str(&event.payload).unwrap()
}

fn review_of(event: &EventRecord) -> EventReview {
    match event.body().unwrap() {
        EventBody::Review(review) => review,
        other => panic!("expected a review, got {other:?}"),
    }
}

fn card(next: ReviewNext) -> ReviewCard {
    match next {
        ReviewNext::Presented { card } => card,
        ReviewNext::Nothing { .. } => panic!("expected a card"),
    }
}

fn lapse(lost_ms: i64, regained_ms: Option<i64>) -> FocusLapse {
    FocusLapse {
        lost_ms,
        regained_ms,
    }
}

/// `url`, a media URL in the page's form, as wry hands it to the scheme's handler: on Android and Windows it turns the page's `http://shuharimedia.localhost/` back into the scheme's form.
fn handed_over(url: &str) -> String {
    url.replacen(MEDIA_BASE_URL, MEDIA_BASE_WEBKIT, 1)
}

fn error_of<T: std::fmt::Debug>(result: Result<T, ErrorReport>) -> ErrorReport {
    result.expect_err("the command fails")
}

#[test]
fn status_before_any_import_says_so_and_names_no_model() {
    let scene = SessionScene::new();
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    let status = commands::status(&state).unwrap();
    assert_eq!(status.import_latest, None);
    assert!(status.decks.is_empty());
    assert_eq!(status.model, None);
    match status.outlook {
        StatusOutlook::Unavailable { error } => assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::User, "import-none")
        ),
        other => panic!("expected no outlook, got {other:?}"),
    }
}

#[test]
fn status_describes_the_import_the_decks_the_model_and_the_outlook() {
    let scene = SessionScene::new();
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    import(&state, &scene);
    let status = commands::status(&state).unwrap();
    let summary = status.import_latest.clone().expect("an import");
    assert_eq!(
        summary.source_path,
        scene.scene.collection.to_str().unwrap()
    );
    assert_eq!(summary.rows_cards, 6);
    assert_eq!(summary.cards_unsupported, Some(1));
    assert_eq!(status.unsupported.len(), 1, "the cloze card, by its reason");
    assert_eq!(status.unsupported[0].cards, 1);
    match &status.outlook {
        StatusOutlook::Unavailable { error } => assert_eq!(error.code, "model-none"),
        other => panic!("expected no outlook without a model, got {other:?}"),
    }
    let turkish = status
        .decks
        .iter()
        .find(|deck| deck.deck_id == FIXTURE_DECK_TURKISH)
        .unwrap();
    assert_eq!(turkish.name, "a languages::Türkçe");
    assert_eq!((turkish.handed_over_ms, turkish.eligible), (None, 0));

    commands::deck_handover(
        &state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
    state
        .with_session(|session| session.model_load_frozen(&scene.frozen).map(|_| ()))
        .unwrap()
        .unwrap();
    let status = commands::status(&state).unwrap();
    let turkish = status
        .decks
        .iter()
        .find(|deck| deck.deck_id == FIXTURE_DECK_TURKISH)
        .unwrap();
    assert!(turkish.handed_over_ms.is_some());
    assert_eq!(turkish.refreshed_ms, None);
    assert_eq!(
        turkish.eligible, 3,
        "learned and two new; the suspended card and the unsupported one are not"
    );
    let model = status.model.expect("a model");
    assert_eq!(model.source, shuhari_app::dto::ModelSource::FrozenFile);
    assert!(model.frozen_path.is_some());
    assert_eq!(
        (
            status.settings.scheduler_event_id.clone(),
            status.settings.indicator_event_id.clone()
        ),
        (None, None)
    );
    match status.outlook {
        StatusOutlook::Ready {
            ready,
            new_available,
            eligible,
            ..
        } => assert_eq!((ready, new_available, eligible), (1, 2, 3)),
        other => panic!("expected a card ready, got {other:?}"),
    }

    commands::deck_handover(
        &state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
    let status = commands::status(&state).unwrap();
    let turkish = status
        .decks
        .iter()
        .find(|deck| deck.deck_id == FIXTURE_DECK_TURKISH)
        .unwrap();
    assert!(
        turkish.refreshed_ms.is_some(),
        "a second handover refreshes the suspensions"
    );
}

#[test]
fn status_describes_how_the_model_was_chosen_and_its_fingerprint() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let state = state_ready(&scene);
    let model = commands::status(&state).unwrap().model.expect("a model");
    // The scene's frozen file states no seeds tried and no loss, and was not added after analysis.
    assert_eq!((model.seed_count, model.loss), (None, None));
    assert_eq!(model.added_after_analysis, None);
    assert_eq!((&model.kept, &model.replaced), (&None, &None));
    let fingerprint = model.fingerprint.expect("a fingerprint");
    assert_eq!(model.fingerprint_problem, None);
    assert!(fingerprint.recall_after_two_passes > 0.0);
    assert_eq!(fingerprint.recall_after_ms, 365 * 86_400_000);
    assert_eq!(fingerprint.two_passes_gap_ms, 3 * 86_400_000);
    // The scene's frozen parameters are the library's defaults, of the kind whose recall levels off.
    assert_eq!(fingerprint.kind, ModelKind::RecallLevelsOff);
    assert!(matches!(fingerprint.first_good_due, ModelDue::After { .. }));
    assert_eq!(fingerprint.lapse_threshold, 0.9);
    assert_eq!(fingerprint.workload_days, 14);
    assert_eq!(
        (
            fingerprint.workload_cards,
            fingerprint.workload_cards_unusable,
            fingerprint.workload_cards_capped
        ),
        (1, 0, 0)
    );

    let threads = std::num::NonZeroUsize::new(2).unwrap();
    let fitted = state
        .with_session(|session| session.model_fit(&[1, 2], threads))
        .unwrap()
        .expect("a fit");
    assert!(fitted.adopted);
    let model = commands::status(&state).unwrap().model.expect("a model");
    assert_eq!(model.source, shuhari_app::dto::ModelSource::Fit);
    assert_eq!(model.seed_count, Some(2));
    let chosen = fitted.best.chosen().unwrap();
    assert_eq!(model.seed, Some(chosen.seed));
    assert_eq!(model.loss, chosen.trained().map(|trained| trained.loss));
    assert_eq!(model.training_targets, Some(1 + 60 * 11));
    // It replaced the frozen model; the comparison is the fit's own.
    let replaced = model.replaced.expect("what it replaced");
    let comparison = replaced.comparison.expect("a comparison");
    let change = fitted.change.unwrap();
    assert_eq!(
        (
            comparison.kind_changed,
            comparison.workload_change_large,
            comparison.first_good_due_change_large,
            comparison.flagged
        ),
        (
            change.kind_changed,
            change.workload_change_large,
            change.first_good_due_change_large,
            change.flagged()
        )
    );
    assert_eq!(comparison.fingerprint.kind, ModelKind::RecallLevelsOff);

    let again = state
        .with_session(|session| session.model_fit(&[2, 1], threads))
        .unwrap()
        .expect("a refit");
    assert!(!again.adopted);
    let kept = commands::status(&state)
        .unwrap()
        .model
        .expect("a model")
        .kept
        .expect("the refit that kept it");
    assert_eq!(kept.event_id, again.written.event.event_id);
    assert_eq!(kept.seed_count, 2);
    assert_eq!(kept.best_loss, kept.incumbent_loss);
    assert_eq!(kept.best_kind, kept.incumbent_kind);
    assert_eq!(
        (kept.margin_same_kind, kept.margin_other_kind),
        (0.001, 0.003)
    );
    assert!(!kept.comparison.expect("a comparison").flagged);
}

#[test]
fn status_carries_the_mark_of_a_frozen_file_added_after_analysis() {
    let scene = SessionScene::new();
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/tests/data/frozen-format-2-sample.json");
    std::fs::copy(sample, &scene.frozen).unwrap();
    let state = state_ready(&scene);
    let model = commands::status(&state).unwrap().model.expect("a model");
    assert!(
        model
            .added_after_analysis
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(model.seed_count, Some(1));
}

#[test]
fn show_answer_then_grade_writes_one_review_with_the_front_end_times_and_the_app_as_client() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let card = card(commands::review_next(&state).unwrap());
    assert_eq!(card.card_id, format!("anki:{REVIEW_CARD_LEARNED}"));
    assert_eq!(
        (
            card.pick,
            card.user_override,
            card.ready,
            card.new_available_other
        ),
        (ReviewPick::Review, false, 1, 2)
    );
    assert!(card.predicted_recall.is_some() && card.rank == Some(0));
    assert!(card.question_document.contains("kitap"));
    let before = events(&state).len();
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 5_000 }).unwrap();
    let answer = commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 6_000,
            focus_lapses: vec![lapse(5_100, Some(5_200))],
        },
    )
    .unwrap();
    assert!(answer.answer_document.contains("book"));
    assert_eq!(events(&state).len(), before, "revealing writes nothing");
    let written = commands::review_grade(
        &state,
        ReviewGradeRequest {
            grade: 3,
            guessed: false,
            answer_shown_ms: 6_500,
            answered_ms: 7_000,
            focus_lapses: vec![lapse(6_600, None)],
        },
    )
    .unwrap();
    assert_eq!(written.kind, "review");
    assert!(written.warnings.is_empty(), "{:?}", written.warnings);
    let all = events(&state);
    assert_eq!(all.len(), before + 1);
    let event = all.last().unwrap();
    assert_eq!(event.event_id, written.event_id);
    let review = review_of(event);
    assert_eq!(
        (
            review.shown_ms,
            review.reveal_ms,
            review.answer_shown_ms,
            review.answered_ms,
            review.grade
        ),
        (5_000, 6_000, Some(6_500), Some(7_000), Some(3))
    );
    assert_eq!(review.reveal_button.as_str(), "show");
    assert_eq!(review.focus_lapses.len(), 2);
    assert_eq!(
        (
            review.focus_lapses[0].lost_ms,
            review.focus_lapses[0].regained_ms
        ),
        (5_100, Some(5_200))
    );
    assert_eq!(
        (
            review.focus_lapses[1].lost_ms,
            review.focus_lapses[1].regained_ms
        ),
        (6_600, None)
    );
    let json = payload(event);
    assert_eq!(json["client"]["name"], "shuhari-app");
    assert!(
        json.get("scripted").is_none(),
        "a person's review is not marked scripted"
    );
}

#[test]
fn stuck_then_continue_writes_a_review_without_a_grade_and_a_script_marks_it() {
    let scene = SessionScene::new();
    let state = state_open(&scene, true, BACKUP_EVERY_WRITES);
    import(&state, &scene);
    commands::deck_handover(
        &state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
    state
        .with_session(|session| session.model_load_frozen(&scene.frozen).map(|_| ()))
        .unwrap()
        .unwrap();
    let card = card(commands::review_new(&state).unwrap());
    assert_eq!(card.card_id, format!("anki:{REVIEW_CARD_NEW_EARLY}"));
    assert_eq!(
        (card.pick, card.user_override, card.new_available_other),
        (ReviewPick::New, true, 1)
    );
    assert_eq!(
        card.ready, 1,
        "the cards ready for review, not the new cards on offer beside them"
    );
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 10_000 }).unwrap();
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Stuck,
            reveal_ms: 12_000,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let written = commands::review_continue(
        &state,
        ReviewContinueRequest {
            answer_shown_ms: 12_100,
            continued_ms: 13_000,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let all = events(&state);
    let review = review_of(all.last().unwrap());
    assert_eq!(all.last().unwrap().event_id, written.event_id);
    assert_eq!(review.reveal_button.as_str(), "stuck");
    assert_eq!(
        (review.grade, review.answer_shown_ms, review.continued_ms),
        (None, Some(12_100), Some(13_000))
    );
    assert_eq!(review.scripted, Some(true));
    assert!(review.scheduler.user_override);
}

#[test]
fn undo_shows_the_previous_card_and_corrects_its_grade() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    assert_eq!(
        commands::review_previous(&state).unwrap(),
        ReviewPrevious::Nothing
    );
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let graded = commands::review_grade(
        &state,
        ReviewGradeRequest {
            grade: 3,
            guessed: false,
            answer_shown_ms: 3,
            answered_ms: 4,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let previous = match commands::review_previous(&state).unwrap() {
        ReviewPrevious::Previous { previous } => previous,
        ReviewPrevious::Nothing => panic!("a review was just written"),
    };
    assert_eq!(previous.review_event_id, graded.event_id);
    assert_eq!(previous.card_id, format!("anki:{REVIEW_CARD_LEARNED}"));
    assert!(previous.answer_document.contains("book"));
    let corrected = commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: graded.event_id.clone(),
            grade: Some(1),
            guessed: None,
        },
    )
    .unwrap();
    assert_eq!(corrected.kind, "review-correction");
    let json = payload(events(&state).last().unwrap());
    assert_eq!(
        (json["review_event_id"].as_str(), json["grade"].as_u64()),
        (Some(graded.event_id.as_str()), Some(1))
    );
    assert_eq!(json["client"]["name"], "shuhari-app");
}

#[test]
fn abandoning_writes_what_the_core_writes_and_closing_abandons_a_card_left_up() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    assert_eq!(
        commands::review_abandon(
            &state,
            ReviewAbandonRequest {
                answer_shown_ms: None,
                focus_lapses: Vec::new()
            }
        )
        .unwrap(),
        ReviewAbandoned::Nothing
    );
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 100 }).unwrap();
    match commands::review_abandon(
        &state,
        ReviewAbandonRequest {
            answer_shown_ms: None,
            focus_lapses: vec![lapse(150, Some(160))],
        },
    )
    .unwrap()
    {
        ReviewAbandoned::Written { written } => assert_eq!(written.kind, "review-abandoned"),
        ReviewAbandoned::Nothing => panic!("a card was up"),
    }
    let json = payload(events(&state).last().unwrap());
    assert_eq!(json["focus_lapses"][0]["lost_ms"], 150);

    card(commands::review_new(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 200 }).unwrap();
    let before = events(&state).len();
    let closed = commands::close(&state);
    assert!(
        closed.iter().any(|line| line.contains("review-abandoned")),
        "{closed:?}"
    );
    let all = events(&state);
    assert_eq!(all.len(), before + 1);
    assert_eq!(all.last().unwrap().kind, "review-abandoned");
    let closed_again = commands::close(&state);
    assert_eq!(
        events(&state).len(),
        before + 1,
        "nothing is up any more: {closed_again:?}"
    );
}

#[test]
fn closing_and_every_so_many_writes_back_the_log_up() {
    let scene = SessionScene::new();
    let state = state_open(&scene, false, 2);
    import(&state, &scene);
    let backups = scene.scene.data.join("backups");
    let count = || {
        std::fs::read_dir(&backups)
            .map(|entries| entries.count())
            .unwrap_or(0)
    };
    let after_import = count();
    commands::settings_set(
        &state,
        SettingsSetRequest {
            recall_threshold: Some(0.8),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        count(),
        after_import + 1,
        "the second write since the last backup backs up"
    );
    commands::settings_set(
        &state,
        SettingsSetRequest {
            reshow_gap_ms: Some(30_000),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(count(), after_import + 1);
    let closed = commands::close(&state);
    assert_eq!(count(), after_import + 2, "{closed:?}");
}

#[test]
fn errors_cross_as_reports_with_their_kind_and_code() {
    let scene = SessionScene::new();
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    let missing = error_of(commands::import_run(
        &state,
        ImportRunRequest {
            collection_path: scene
                .scene
                .root
                .path()
                .join("nothing.anki2")
                .to_str()
                .unwrap()
                .to_string(),
            replace: None,
        },
    ));
    assert_eq!(
        (missing.kind, missing.code.as_str()),
        (ErrorKind::User, "anki-missing")
    );
    import(&state, &scene);
    let deck = error_of(commands::deck_handover(
        &state,
        DeckHandoverRequest { deck_id: 42 },
    ));
    assert_eq!(
        (deck.kind, deck.code.as_str()),
        (ErrorKind::User, "deck-unknown")
    );
    let settings = error_of(commands::settings_set(
        &state,
        SettingsSetRequest {
            recall_threshold: Some(1.5),
            ..Default::default()
        },
    ));
    assert_eq!(
        (settings.kind, settings.code.as_str()),
        (ErrorKind::User, "settings-invalid")
    );
    let model = error_of(commands::review_next(&state));
    assert_eq!(
        (model.kind, model.code.as_str()),
        (ErrorKind::User, "model-none")
    );
    let transition = error_of(commands::review_shown(
        &state,
        ReviewShownRequest { shown_ms: 1 },
    ));
    assert_eq!(
        (transition.kind, transition.code.as_str()),
        (ErrorKind::Transition, "session-transition")
    );
    let grade = error_of(commands::review_grade(
        &state,
        ReviewGradeRequest {
            grade: 7,
            guessed: false,
            answer_shown_ms: 1,
            answered_ms: 2,
            focus_lapses: Vec::new(),
        },
    ));
    assert_eq!(
        grade.kind,
        ErrorKind::Internal,
        "no honest front end sends grade 7"
    );
    let unknown = error_of(commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: "nope".to_string(),
            grade: Some(2),
            guessed: None,
        },
    ));
    assert_eq!(
        (unknown.kind, unknown.code.as_str()),
        (ErrorKind::User, "review-unknown")
    );
    let empty = error_of(commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: "nope".to_string(),
            grade: None,
            guessed: None,
        },
    ));
    assert_eq!(
        (empty.kind, empty.code.as_str()),
        (ErrorKind::User, "review-unknown"),
        "the review is looked for first"
    );
    for report in [
        missing, deck, settings, model, transition, grade, unknown, empty,
    ] {
        assert!(!report.message.is_empty());
    }
}

#[test]
fn import_runs_again_after_a_failed_one_and_refreshes_the_media_the_scheme_serves() {
    let scene = SessionScene::new();
    scene.scene.media_put("house.jpg", b"jpeg bytes");
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    let base = shuhari_core::template::MediaBase::new(MEDIA_BASE_URL).unwrap();
    let get = |state: &AppState| {
        let resolver = state.media_resolver();
        let request = Request::builder()
            .method(Method::GET)
            .uri(handed_over(
                &base.with_versions(resolver.versions()).url("house.jpg"),
            ))
            .body(Vec::new())
            .unwrap();
        media_respond(&resolver, &base, &request)
    };
    assert_eq!(
        get(&state).status(),
        StatusCode::NOT_FOUND,
        "nothing imported yet"
    );
    error_of(commands::import_run(
        &state,
        ImportRunRequest {
            collection_path: "/nonexistent/collection.anki2".to_string(),
            replace: None,
        },
    ));
    let first = commands::import_run(
        &state,
        ImportRunRequest {
            collection_path: scene.scene.collection.to_str().unwrap().to_string(),
            replace: None,
        },
    )
    .unwrap();
    let first = anki_imported(first);
    assert_eq!(first.snapshot, ImportSnapshot::New);
    assert_eq!(
        (first.summary.media_files, first.summary.media_missing),
        (Some(1), Some(0))
    );
    let response = get(&state);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body().as_slice(), b"jpeg bytes");
    let second = commands::import_run(
        &state,
        ImportRunRequest {
            collection_path: scene.scene.collection.to_str().unwrap().to_string(),
            replace: None,
        },
    )
    .unwrap();
    assert_eq!(anki_imported(second).snapshot, ImportSnapshot::Existing);
}

#[test]
fn sounds_come_with_the_urls_the_media_scheme_serves() {
    let mut fixture = AnkiFixture::review_deck();
    let note = fixture
        .notes
        .iter_mut()
        .find(|note| note.fields[0] == "kitap")
        .unwrap();
    note.fields[0] = "kitap[sound:ki tap.mp3]".to_string();
    note.fields[1] = "book[sound:book.ogg]".to_string();
    let scene = SessionScene::with_fixture(&fixture);
    scene.scene.media_put("ki tap.mp3", b"mp3 bytes");
    let state = state_ready(&scene);
    let card = card(commands::review_next(&state).unwrap());
    assert_eq!(card.question_sounds.len(), 1);
    assert_eq!(card.question_sounds[0].name, "ki tap.mp3");
    let url = &card.question_sounds[0].url;
    assert!(
        url.starts_with(MEDIA_BASE_URL) && url.ends_with("/ki%20tap.mp3"),
        "{url}"
    );
    let request = Request::builder()
        .method(Method::GET)
        .uri(handed_over(url))
        .body(Vec::new())
        .unwrap();
    let base = shuhari_core::template::MediaBase::new(MEDIA_BASE_URL).unwrap();
    let response = media_respond(&state.media_resolver(), &base, &request);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body().as_slice(), b"mp3 bytes");
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    let answer = commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    assert_eq!(
        answer
            .answer_sounds
            .iter()
            .map(|sound| sound.name.as_str())
            .collect::<Vec<_>>(),
        vec!["book.ogg"]
    );
}

#[test]
fn nothing_due_says_when_and_counts_new_cards() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    // Review the learned card and both new cards; then nothing is due until a re-show gap or a crossing.
    for _ in 0..3 {
        card(commands::review_next(&state).unwrap());
        commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
        commands::review_reveal(
            &state,
            ReviewRevealRequest {
                button: RevealButton::Show,
                reveal_ms: 2,
                focus_lapses: Vec::new(),
            },
        )
        .unwrap();
        commands::review_grade(
            &state,
            ReviewGradeRequest {
                grade: 3,
                guessed: false,
                answer_shown_ms: 3,
                answered_ms: 4,
                focus_lapses: Vec::new(),
            },
        )
        .unwrap();
    }
    match commands::review_next(&state).unwrap() {
        ReviewNext::Nothing {
            next_at_ms,
            new_available,
            lapse_returns_pending,
            ..
        } => {
            assert_eq!((new_available, lapse_returns_pending), (0, 0));
            assert!(next_at_ms.is_some_and(|at| at > scene.clock.peek()));
        }
        ReviewNext::Presented { card } => panic!("expected nothing due, got {card:?}"),
    }
}

#[test]
fn undo_says_what_the_previous_review_recorded_and_follows_its_corrections() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Stuck,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let stuck = commands::review_continue(
        &state,
        ReviewContinueRequest {
            answer_shown_ms: 3,
            continued_ms: 4,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let previous = |state: &AppState| match commands::review_previous(state).unwrap() {
        ReviewPrevious::Previous { previous } => previous,
        ReviewPrevious::Nothing => panic!("a review was written"),
    };
    let before = previous(&state);
    assert_eq!(
        (before.reveal_button, before.grade),
        (RevealButton::Stuck, None)
    );
    commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: stuck.event_id.clone(),
            grade: Some(3),
            guessed: None,
        },
    )
    .unwrap();
    let after = previous(&state);
    assert_eq!(
        (after.reveal_button, after.grade),
        (RevealButton::Stuck, Some(3))
    );
}

#[test]
fn closing_twice_does_the_work_once() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    let first = commands::close(&state);
    assert_eq!(first.len(), 2, "abandon and backup: {first:?}");
    let count = events(&state).len();
    assert_eq!(commands::close(&state), Vec::<String>::new());
    assert_eq!(events(&state).len(), count);
}

#[test]
fn a_panic_in_a_command_becomes_an_internal_error_and_a_poisoned_session_is_explained() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let panicked = commands::guarded(&state, |_| -> Result<(), ErrorReport> { panic!("a bug") });
    assert_eq!(panicked.unwrap_err().kind, ErrorKind::Internal);
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    let poisoning = commands::guarded(&state, |state| -> Result<(), ErrorReport> {
        state.with_session(|_| panic!("a bug while holding the session"))
    });
    assert_eq!(poisoning.unwrap_err().kind, ErrorKind::Internal);
    assert!(
        commands::status(&state).is_ok(),
        "reading the status still works"
    );
    let refused = error_of(commands::review_previous(&state));
    assert_eq!(
        (refused.kind, refused.code.as_str()),
        (ErrorKind::Internal, "state-poisoned"),
        "{refused:?}"
    );
    assert!(refused.message.contains("restart"), "{refused:?}");
    let before = events(&state).len();
    let closed = commands::close(&state);
    assert!(
        closed.iter().any(|line| line.contains("review-abandoned")),
        "{closed:?}"
    );
    assert_eq!(
        events(&state).len(),
        before + 1,
        "closing still takes the card down"
    );
}

#[test]
fn two_review_steps_at_once_never_interleave() {
    let scene = SessionScene::new();
    let state = std::sync::Arc::new(state_ready(&scene));
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let before = events(&state).len();
    let threads: Vec<_> = (0..8)
        .map(|index| {
            let state = state.clone();
            std::thread::spawn(move || {
                commands::review_grade(
                    &state,
                    ReviewGradeRequest {
                        grade: 1 + (index % 4) as u8,
                        guessed: index % 2 == 0,
                        answer_shown_ms: 3,
                        answered_ms: 4,
                        focus_lapses: Vec::new(),
                    },
                )
            })
        })
        .collect();
    let outcomes: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(
        outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
        1,
        "{outcomes:?}"
    );
    assert!(
        outcomes
            .iter()
            .filter_map(|outcome| outcome.as_ref().err())
            .all(|error| error.kind == ErrorKind::Transition)
    );
    assert_eq!(events(&state).len(), before + 1);
}

#[test]
fn a_grade_carries_its_guess_mark_and_undo_can_change_the_mark_alone() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let graded = commands::review_grade(
        &state,
        ReviewGradeRequest {
            grade: 3,
            guessed: true,
            answer_shown_ms: 3,
            answered_ms: 4,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    assert_eq!(payload(events(&state).last().unwrap())["guessed"], true);
    let previous = |state: &AppState| match commands::review_previous(state).unwrap() {
        ReviewPrevious::Previous { previous } => previous,
        ReviewPrevious::Nothing => panic!("a review was written"),
    };
    assert!(previous(&state).guessed);
    commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: graded.event_id.clone(),
            grade: None,
            guessed: Some(false),
        },
    )
    .unwrap();
    let mut json = payload(events(&state).last().unwrap());
    json.as_object_mut().unwrap().remove("client");
    assert_eq!(
        json,
        serde_json::json!({"review_event_id": graded.event_id, "guessed": false})
    );
    let after = previous(&state);
    assert_eq!((after.guessed, after.grade), (false, Some(3)));
    let empty = error_of(commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: graded.event_id.clone(),
            grade: None,
            guessed: None,
        },
    ));
    assert_eq!(
        (empty.kind, empty.code.as_str()),
        (ErrorKind::User, "correction-empty")
    );
}

#[test]
fn a_stuck_press_cannot_be_marked_a_guess_until_it_is_graded() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Stuck,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let stuck = commands::review_continue(
        &state,
        ReviewContinueRequest {
            answer_shown_ms: 3,
            continued_ms: 4,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    let refused = error_of(commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: stuck.event_id.clone(),
            grade: None,
            guessed: Some(true),
        },
    ));
    assert_eq!(
        (refused.kind, refused.code.as_str()),
        (ErrorKind::User, "guess-stuck")
    );
    commands::review_correct(
        &state,
        ReviewCorrectRequest {
            review_event_id: stuck.event_id.clone(),
            grade: Some(2),
            guessed: Some(true),
        },
    )
    .unwrap();
}

#[test]
fn every_setting_is_shown_and_can_be_changed_alone() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let before = commands::status(&state).unwrap().settings;
    assert_eq!(
        (
            before.amount_min_minutes,
            before.daily_target_minutes,
            before.scheduler_event_id.clone()
        ),
        (2.0, 20.0, None)
    );
    commands::settings_set(
        &state,
        SettingsSetRequest {
            daily_target_minutes: Some(25.0),
            efficiency_fair: Some(0.6),
            ..Default::default()
        },
    )
    .unwrap();
    let after = commands::status(&state).unwrap().settings;
    assert_eq!(
        (
            after.daily_target_minutes,
            after.efficiency_fair,
            after.recall_threshold,
            after.amount_max_minutes
        ),
        (
            25.0,
            0.6,
            before.recall_threshold,
            before.amount_max_minutes
        )
    );
    let refused = error_of(commands::settings_set(
        &state,
        SettingsSetRequest {
            amount_min_minutes: Some(31.0),
            ..Default::default()
        },
    ));
    assert_eq!(
        (refused.kind, refused.code.as_str()),
        (ErrorKind::User, "settings-invalid")
    );
}

/// Every setting, from the request to the status: a field one mapping drops fails here.
#[test]
fn every_setting_goes_from_the_request_to_the_status() {
    // Each valid on its own and with those before it, and none the default.
    let samples = [
        ("recall_threshold", serde_json::json!(0.8)),
        ("reshow_gap_ms", serde_json::json!(30_000)),
        ("learning_confirm", serde_json::json!("10m")),
        ("amount_min_minutes", serde_json::json!(3.5)),
        ("amount_max_minutes", serde_json::json!(45.0)),
        ("urgent_reference_multiple", serde_json::json!(2.5)),
        ("daily_target_minutes", serde_json::json!(25.0)),
        ("efficiency_good", serde_json::json!(0.95)),
        ("efficiency_fair", serde_json::json!(0.75)),
        ("efficiency_low", serde_json::json!(0.45)),
        ("refit_after_reviews", serde_json::json!(250)),
    ];
    let names: Vec<&str> = samples.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, shuhari_core::settings::SETTINGS_NAMES);
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    for (name, value) in samples {
        let mut request = serde_json::Map::new();
        request.insert(name.to_string(), value.clone());
        let request: SettingsSetRequest = serde_json::from_value(Value::Object(request))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        commands::settings_set(&state, request).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let shown = serde_json::to_value(commands::status(&state).unwrap().settings).unwrap();
        // A number compared as `f32`, the narrowest type a setting has: `to_value` widens it.
        match value.as_f64() {
            Some(value) => assert_eq!(
                shown[name].as_f64().map(|shown| shown as f32),
                Some(value as f32),
                "{name}"
            ),
            None => assert_eq!(shown[name], value, "{name}"),
        }
    }
}

/// Only the learned card in the Turkish deck: once it is reviewed, nothing else is on offer.
fn scene_learned_only() -> SessionScene {
    SessionScene::with_fixture(&{
        let mut fixture = AnkiFixture::review_deck();
        fixture
            .cards
            .retain(|card| card.id == REVIEW_CARD_LEARNED || card.did != FIXTURE_DECK_TURKISH);
        fixture
    })
}

fn grade_up(state: &AppState, grade: u8) {
    commands::review_shown(state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    commands::review_reveal(
        state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    commands::review_grade(
        state,
        ReviewGradeRequest {
            grade,
            guessed: false,
            answer_shown_ms: 3,
            answered_ms: 4,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
}

#[test]
fn a_lapse_return_crosses_with_its_reason_and_nothing_says_when_it_comes() {
    use shuhari_app::dto::ReviewReason;
    let scene = scene_learned_only();
    let state = state_ready(&scene);
    let due = card(commands::review_next(&state).unwrap());
    assert_eq!(
        (due.pick, due.reason, due.user_override),
        (ReviewPick::Review, ReviewReason::Due, false)
    );
    grade_up(&state, 1);
    let first_at_ms = match commands::review_next(&state).unwrap() {
        ReviewNext::Nothing {
            next_at_ms,
            new_available,
            lapse_returns_pending,
            lapse_return_first_at_ms,
            ..
        } => {
            assert_eq!((new_available, lapse_returns_pending), (0, 1));
            let first_at_ms = lapse_return_first_at_ms.expect("when the lapse returns");
            assert_eq!(
                next_at_ms,
                Some(first_at_ms),
                "nothing else comes sooner, so the next card is the lapse return"
            );
            first_at_ms
        }
        ReviewNext::Presented { card } => panic!("expected nothing yet, got {card:?}"),
    };
    match commands::status(&state).unwrap().outlook {
        StatusOutlook::Nothing {
            next_at_ms,
            lapse_returns_pending,
            lapse_return_first_at_ms,
            ..
        } => assert_eq!(
            (next_at_ms, lapse_returns_pending, lapse_return_first_at_ms),
            (Some(first_at_ms), 1, Some(first_at_ms))
        ),
        other => panic!("expected nothing yet, got {other:?}"),
    }
    scene.clock.set(first_at_ms);
    let ready_home = match commands::status(&state).unwrap().outlook {
        StatusOutlook::Ready { ready, .. } => ready,
        other => panic!("expected a card ready, got {other:?}"),
    };
    let back = card(commands::review_next(&state).unwrap());
    assert_eq!(
        (back.pick, back.reason, back.user_override, back.rank),
        (ReviewPick::Review, ReviewReason::LapseReturn, false, None)
    );
    assert_eq!(
        (ready_home, back.ready),
        (1, 1),
        "a lapse return is a card ready, on Home and on the card alike"
    );
}

#[test]
fn a_learner_crosses_with_its_reason_and_nothing_says_how_many_wait_and_when_the_first_comes() {
    use shuhari_app::dto::ReviewReason;
    let scene = SessionScene::with_fixture(&{
        let mut fixture = AnkiFixture::review_deck();
        fixture
            .cards
            .retain(|card| card.id == REVIEW_CARD_NEW_EARLY || card.did != FIXTURE_DECK_TURKISH);
        fixture
    });
    let state = state_ready(&scene);
    let new = card(commands::review_next(&state).unwrap());
    assert_eq!(new.reason, ReviewReason::New);
    grade_up(&state, 1);
    let first_at_ms = match commands::review_next(&state).unwrap() {
        ReviewNext::Nothing {
            next_at_ms,
            learners,
            ..
        } => {
            assert_eq!(learners.waiting, 1);
            let first_at_ms = learners.first_at_ms.expect("when the learner comes back");
            assert_eq!(
                next_at_ms,
                Some(first_at_ms),
                "the screen wakes for the learner"
            );
            first_at_ms
        }
        ReviewNext::Presented { card } => panic!("expected nothing yet, got {card:?}"),
    };
    match commands::status(&state).unwrap().outlook {
        StatusOutlook::Nothing { learners, .. } => assert_eq!(
            (learners.waiting, learners.first_at_ms),
            (1, Some(first_at_ms))
        ),
        other => panic!("expected nothing yet, got {other:?}"),
    }
    scene.clock.set(first_at_ms);
    let ready_home = match commands::status(&state).unwrap().outlook {
        StatusOutlook::Ready { ready, .. } => ready,
        other => panic!("expected a card ready, got {other:?}"),
    };
    let back = card(commands::review_next(&state).unwrap());
    assert_eq!(
        (back.pick, back.reason, back.user_override),
        (ReviewPick::Review, ReviewReason::Learning, false)
    );
    assert_eq!(
        (ready_home, back.ready),
        (1, 1),
        "a learner on offer is a card ready"
    );
    // Passed: its confirmation, after its delay.
    grade_up(&state, 3);
    let confirm_at_ms = match commands::review_next(&state).unwrap() {
        ReviewNext::Nothing { learners, .. } => {
            learners.first_at_ms.expect("the confirmation comes")
        }
        ReviewNext::Presented { card } => panic!("expected nothing yet, got {card:?}"),
    };
    scene.clock.set(confirm_at_ms);
    let confirm = card(commands::review_next(&state).unwrap());
    assert_eq!(confirm.reason, ReviewReason::LearningConfirm);
}

#[test]
fn a_new_card_can_be_asked_for_while_the_day_s_target_holds_new_cards_back() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    commands::settings_set(
        &state,
        SettingsSetRequest {
            daily_target_minutes: Some(0.65),
            ..Default::default()
        },
    )
    .unwrap();
    // The learned card is due, answered over ten seconds; then nothing, the new cards held back by the target (their deck's first day, at about half a minute, does not fit in what is left), but on offer when asked for.
    card(commands::review_next(&state).unwrap());
    commands::review_shown(&state, ReviewShownRequest { shown_ms: 1 }).unwrap();
    scene.clock.advance(10_000);
    commands::review_reveal(
        &state,
        ReviewRevealRequest {
            button: RevealButton::Show,
            reveal_ms: 2,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    commands::review_grade(
        &state,
        ReviewGradeRequest {
            grade: 3,
            guessed: false,
            answer_shown_ms: 3,
            answered_ms: 4,
            focus_lapses: Vec::new(),
        },
    )
    .unwrap();
    match commands::review_next(&state).unwrap() {
        ReviewNext::Nothing {
            new_available,
            intake,
            ..
        } => {
            assert_eq!(new_available, 2);
            // The target is used: new cards come again when the study leaves the window.
            assert!(!intake.admitted);
            assert_eq!(intake.new_fit, 0);
            assert!(intake.admits_at_ms.is_some());
        }
        ReviewNext::Presented { card } => panic!("expected nothing, got {card:?}"),
    }
    match commands::status(&state).unwrap().outlook {
        StatusOutlook::Nothing {
            new_available,
            intake,
            ..
        } => assert_eq!((new_available, intake.admitted), (2, false)),
        other => panic!("expected nothing, got {other:?}"),
    }
    let asked = card(commands::review_new(&state).unwrap());
    assert_eq!(
        (asked.pick, asked.user_override, asked.new_available_other),
        (ReviewPick::New, true, 1)
    );
}

/// The confirmation setting's words cross the boundary as the core spells them, each one.
#[test]
fn the_confirmation_setting_crosses_in_the_core_s_words() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    assert_eq!(
        serde_json::to_value(commands::status(&state).unwrap().settings).unwrap()["learning_confirm"],
        "randomised",
        "the default"
    );
    for word in shuhari_core::event::EventLearningConfirm::WORDS
        .iter()
        .rev()
    {
        let request: SettingsSetRequest =
            serde_json::from_value(serde_json::json!({ "learning_confirm": word })).unwrap();
        commands::settings_set(&state, request).unwrap_or_else(|error| panic!("{word}: {error:?}"));
        let shown = serde_json::to_value(commands::status(&state).unwrap().settings).unwrap();
        assert_eq!(shown["learning_confirm"], *word);
    }
}

/// A target of 0 is allowed and means no new cards by themselves; one between 0 and a first day's minutes is refused.
#[test]
fn the_target_is_zero_or_at_least_a_first_day() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let refused = error_of(commands::settings_set(
        &state,
        SettingsSetRequest {
            daily_target_minutes: Some(0.3),
            ..Default::default()
        },
    ));
    assert_eq!(
        (refused.kind, refused.code.as_str()),
        (ErrorKind::User, "settings-invalid")
    );
    assert!(refused.message.contains("0.65"), "{}", refused.message);
    commands::settings_set(
        &state,
        SettingsSetRequest {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        },
    )
    .unwrap();
    match commands::status(&state).unwrap().outlook {
        StatusOutlook::Ready { intake, .. } | StatusOutlook::Nothing { intake, .. } => {
            assert_eq!(
                (intake.target_minutes, intake.admitted, intake.admits_at_ms),
                (0.0, false, None)
            )
        }
        other => panic!("{other:?}"),
    }
}

/// The indicator read while reviewing as Home's reading would be had it been read against no minimum, with `reason` the reason under no minimum: what a card put up at the same moment carries, when the two agree on the level.
fn as_reviewing(
    home: &shuhari_app::dto::Indicator,
    reason: shuhari_app::dto::IndicatorReason,
) -> shuhari_app::dto::Indicator {
    shuhari_app::dto::Indicator {
        minimum: shuhari_app::dto::IndicatorMinimum::Zero,
        reason,
        ..home.clone()
    }
}

/// What Home reads of the indicator now.
fn home_indicator(state: &AppState) -> shuhari_app::dto::Indicator {
    match commands::status(state).unwrap().outlook {
        StatusOutlook::Ready { indicator, .. } | StatusOutlook::Nothing { indicator, .. } => {
            indicator
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_indicator_crosses_with_the_status_and_each_card_and_agrees_with_the_record() {
    use shuhari_app::dto::{IndicatorLevel, IndicatorReference};
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let state = state_ready(&scene);
    scene.clock.step_set(0);
    let StatusOutlook::Ready {
        indicator: home, ..
    } = commands::status(&state).unwrap().outlook
    else {
        panic!("cards are ready")
    };
    // Years after the deck's reviews: every learned card is due, and urgent.
    assert_eq!(home.level, IndicatorLevel::WorkNow);
    assert!(matches!(
        home.reference,
        IndicatorReference::Known { cards: 41, .. }
    ));
    assert!(home.urgent_minutes >= 1.0 && home.caveat_long_range);
    assert!(matches!(
        home.efficiency,
        shuhari_app::dto::IndicatorEfficiency::NotReady { .. }
    ));
    // Every card urgent: work now, to start and while reviewing alike, for the same reason.
    let up = card(commands::review_next(&state).unwrap());
    assert!(matches!(
        home.reason,
        shuhari_app::dto::IndicatorReason::WorkNow { urgent: true, .. }
    ));
    assert_eq!(up.indicator, as_reviewing(&home, home.reason.clone()));
    grade_up(&state, 3);
    let recorded = review_of(events(&state).last().unwrap())
        .scheduler
        .indicator
        .unwrap();
    assert_eq!(
        recorded.memory_saving_minutes,
        Some(home.memory_saving_minutes)
    );
    let IndicatorReference::Known { u_ref, .. } = home.reference else {
        panic!("the reference is known")
    };
    assert_eq!(recorded.u_ref, Some(u_ref));
    assert!(recorded.u.is_some());
    // After the review: one card fewer.
    let after = home_indicator(&state);
    assert_eq!(after.memory_saving_cards, home.memory_saving_cards - 1);
}

#[test]
fn nothing_due_carries_the_indicator_below_a_good_time_and_a_learner_back_soon_left_unfinished_beside_it()
 {
    use shuhari_app::dto::IndicatorLevel;
    let scene = scene_learned_only();
    let state = state_ready(&scene);
    scene.clock.step_set(0);
    card(commands::review_next(&state).unwrap());
    grade_up(&state, 3);
    let ReviewNext::Nothing { indicator, .. } = commands::review_next(&state).unwrap() else {
        panic!("nothing is due")
    };
    assert_eq!(
        (indicator.level, indicator.unfinished.clone()),
        (IndicatorLevel::BelowGood, None)
    );
    assert_eq!(indicator.memory_saving_minutes, 0.0);
    // The plain review deck: a new card failed comes back within the gap, left unfinished beside the level.
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    scene.clock.step_set(0);
    card(commands::review_new(&state).unwrap());
    grade_up(&state, 1);
    let indicator = home_indicator(&state);
    assert_eq!(indicator.level, IndicatorLevel::BelowGood);
    assert_eq!(
        indicator
            .unfinished
            .map(|unfinished| (unfinished.first_day_cards, unfinished.returns_cards)),
        Some((1, 0))
    );
    assert_eq!(
        indicator.returning_soon.map(|returning| returning.cards),
        Some(1)
    );
}

#[test]
fn below_a_good_time_the_scheduler_s_own_pick_puts_a_card_up_and_says_what_is_on_offer() {
    use shuhari_app::dto::IndicatorLevel;
    // The plain review deck: below a good time, the learned card due and two new cards on offer.
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    scene.clock.step_set(0);
    let home = home_indicator(&state);
    assert_eq!(home.level, IndicatorLevel::BelowGood);
    assert_eq!((home.on_offer_cards, home.not_due_cards), (3, 0));
    // The card put up reads the same cards while reviewing: the due card and the new ones that fit are a good time, under the minimum though they are.
    let up = card(commands::review_next(&state).unwrap());
    let shuhari_app::dto::IndicatorReason::BelowGood {
        short,
        new: shuhari_app::dto::IndicatorReasonNew::Short { minutes },
        ..
    } = &home.reason
    else {
        panic!("{:?}", home.reason)
    };
    assert_eq!(*minutes, home.new_fit_minutes);
    let reviewing = shuhari_app::dto::IndicatorReason::GoodTime {
        minimum: shuhari_app::dto::IndicatorMinimum::Zero,
        minimum_minutes: 0.0,
        due: Some(short.clone()),
        new_minutes: Some(home.new_fit_minutes),
        // Too few cards for a reference rate.
        urgent_judged: false,
        urgent_minutes: 0.0,
        urgent_minutes_min: 1.0,
        due_minutes: home.memory_saving_minutes,
        maximum_minutes: home.amount_max_minutes,
    };
    assert_eq!(
        up.indicator,
        shuhari_app::dto::Indicator {
            level: IndicatorLevel::GoodTime,
            ..as_reviewing(&home, reviewing)
        }
    );
}

#[test]
fn home_reads_the_indicator_to_start_each_card_while_reviewing_and_home_again_once_the_sitting_ends()
 {
    use shuhari_app::dto::{IndicatorLevel, IndicatorMinimum};
    let scene = scene_learned_only();
    let state = state_ready(&scene);
    scene.clock.step_set(0);
    // The learned card alone, due: far under the minimum to start.
    let home = home_indicator(&state);
    assert_eq!(
        (home.level, home.minimum, home.memory_saving_cards),
        (IndicatorLevel::BelowGood, IndicatorMinimum::Setting, 1)
    );
    // Put up, it reads as a good time: while reviewing there is no minimum. The review records that reading.
    let up = card(commands::review_next(&state).unwrap());
    assert_eq!(
        (up.indicator.level, up.indicator.minimum),
        (IndicatorLevel::GoodTime, IndicatorMinimum::Zero)
    );
    // Home meanwhile, should the user leave with the card up, still reads to start.
    assert_eq!(home_indicator(&state), home);
    grade_up(&state, 3);
    assert_eq!(
        review_of(events(&state).last().unwrap())
            .scheduler
            .indicator
            .unwrap()
            .amount_min,
        Some(shuhari_core::event::EventIndicatorMinimum::Zero)
    );
    // Nothing left: the review screen's reading is still the one while reviewing; Home's is the one to start again.
    let ReviewNext::Nothing { indicator, .. } = commands::review_next(&state).unwrap() else {
        panic!("nothing is due")
    };
    assert_eq!(indicator.minimum, IndicatorMinimum::Zero);
    let after = home_indicator(&state);
    assert_eq!(
        (after.level, after.minimum, after.memory_saving_cards),
        (IndicatorLevel::BelowGood, IndicatorMinimum::Setting, 0)
    );
}

#[test]
fn a_card_not_yet_due_is_offered_when_nothing_else_is_and_crosses_with_its_reason() {
    use shuhari_app::dto::ReviewReason;
    let scene = scene_learned_only();
    let state = state_ready(&scene);
    card(commands::review_next(&state).unwrap());
    grade_up(&state, 3);
    // Just passed: nothing until it comes on offer again, not yet due.
    let ReviewNext::Nothing { next_at_ms, .. } = commands::review_next(&state).unwrap() else {
        panic!("just reviewed, nothing else in the deck")
    };
    let early_at_ms = next_at_ms.expect("the card comes on offer before it is due");
    scene.clock.set(early_at_ms);
    scene.clock.step_set(0);
    let StatusOutlook::Ready {
        ready, indicator, ..
    } = commands::status(&state).unwrap().outlook
    else {
        panic!("the card not yet due is on offer")
    };
    assert_eq!(
        (ready, indicator.on_offer_cards, indicator.not_due_cards),
        (0, 0, 1)
    );
    let early = card(commands::review_next(&state).unwrap());
    // No table is built here, so it has no estimate.
    assert_eq!(
        (
            early.pick,
            early.reason,
            early.user_override,
            early.rank,
            early.efficiency
        ),
        (
            ReviewPick::Review,
            ReviewReason::EarlyUnestimated,
            false,
            None,
            None
        )
    );
    // Nothing but a card with no estimate: below a good time, to start and while reviewing alike.
    let reviewing = match &indicator.reason {
        shuhari_app::dto::IndicatorReason::BelowGood { short, new, .. } => {
            shuhari_app::dto::IndicatorReason::BelowGood {
                minimum: shuhari_app::dto::IndicatorMinimum::Zero,
                minimum_minutes: 0.0,
                short: short.clone(),
                new: new.clone(),
            }
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(early.indicator, as_reviewing(&indicator, reviewing));
    grade_up(&state, 3);
    let review = review_of(events(&state).last().unwrap());
    assert_eq!(
        review.scheduler.pick_reason,
        Some(shuhari_core::event::EventSchedulerReason::EarlyUnestimated)
    );
}

/// Where Home reads the efficiency estimate and the building of its table now.
fn home_efficiency(
    state: &AppState,
) -> (
    shuhari_app::dto::IndicatorEfficiency,
    shuhari_app::dto::EfficiencyBuild,
) {
    let status = commands::status(state).unwrap();
    let indicator = match status.outlook {
        StatusOutlook::Ready { indicator, .. } | StatusOutlook::Nothing { indicator, .. } => {
            indicator
        }
        other => panic!("{other:?}"),
    };
    (indicator.efficiency, status.efficiency_build)
}

/// A recipe for a table that takes moments to build.
fn efficiency_recipe_small() -> shuhari_core::efficiency::EfficiencyRecipe {
    shuhari_core::efficiency::EfficiencyRecipe {
        deck_cards: 30,
        deck_days: 20,
        deck_new_per_day: 10,
        deck_new_days: 3,
        deck_seed: 777,
        sample_days: vec![1, 7, 19],
        cell_states_max: 2,
        cell_draw_seed: 6,
        cell_draw_share: 0.5,
        replicates: 1,
        replicate_seed: 11,
        horizon_days: 30,
    }
}

/// Ready to review the wide deck (enough cards for the estimate to take its reference over them), building the efficiency table of the small recipe with `runner`.
fn state_building(scene: &SessionScene, runner: EfficiencyRunner) -> AppState {
    let state = AppState::open(
        &scene.scene.data,
        Box::new(scene.clock.clone()),
        Box::new(RandomFake::new(11)),
        false,
        BACKUP_EVERY_WRITES,
        None,
        Some(runner),
        fit_runner_unused(),
        false,
        shuhari_app::sync_run::SyncAllowance::Allowed(
            shuhari_app::sync_run::sync_remote_open_http(),
        ),
    )
    .unwrap();
    import(&state, scene);
    commands::deck_handover(
        &state,
        DeckHandoverRequest {
            deck_id: FIXTURE_DECK_TURKISH,
        },
    )
    .unwrap();
    state
        .with_session(|session| session.model_load_frozen(&scene.frozen).map(|_| ()))
        .unwrap()
        .unwrap();
    state
        .efficiency_recipe_set(efficiency_recipe_small())
        .unwrap();
    state
}

fn reshow_gap_set(state: &AppState, reshow_gap_ms: i64) {
    commands::settings_set(
        state,
        SettingsSetRequest {
            reshow_gap_ms: Some(reshow_gap_ms),
            ..SettingsSetRequest::default()
        },
    )
    .unwrap();
}

#[test]
fn home_starts_building_the_table_by_itself_and_again_after_a_change_of_settings() {
    use shuhari_app::dto::{EfficiencyBuild, EfficiencyNotReadyWhy, IndicatorEfficiency};
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let state = state_building(&scene, efficiency_runner_default());
    // Reading the status starts the build; it lands, and the estimate is ready.
    let (first, build) = home_efficiency(&state);
    assert!(
        matches!(first, IndicatorEfficiency::NotReady { .. }),
        "{first:?}"
    );
    assert_eq!(build, EfficiencyBuild::Running);
    state.efficiency_build_join();
    let (built, build) = home_efficiency(&state);
    assert_eq!(build, EfficiencyBuild::Idle);
    let IndicatorEfficiency::Ready {
        good, fair, low, ..
    } = built
    else {
        panic!("{built:?}")
    };
    assert!(good.cards <= fair.cards && fair.cards <= low.cards);
    // A change of re-show gap makes it stale: the next read starts a build for the new settings.
    reshow_gap_set(&state, 61_000);
    assert_eq!(home_efficiency(&state).1, EfficiencyBuild::Running);
    state.efficiency_build_join();
    assert!(matches!(
        home_efficiency(&state),
        (IndicatorEfficiency::Ready { .. }, EfficiencyBuild::Idle)
    ));
    // At a threshold no table supports: nothing is built, and the reason is given.
    commands::settings_set(
        &state,
        SettingsSetRequest {
            recall_threshold: Some(0.99),
            ..SettingsSetRequest::default()
        },
    )
    .unwrap();
    let (efficiency, build) = home_efficiency(&state);
    assert_eq!(build, EfficiencyBuild::Idle);
    assert!(
        matches!(&efficiency, IndicatorEfficiency::NotReady { why: EfficiencyNotReadyWhy::Unsupported, detail } if !detail.is_empty()),
        "{efficiency:?}"
    );
}

/// What the scripted runner is told to do with the job it was given.
enum Step {
    Build,
    Fail,
    Panic,
}

/// How long a test waits for the worker thread to reach the runner before it takes the build to have started none: far longer than a build of the small recipe takes.
const RUNNER_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// A runner the test drives: each job's key digest is sent to `jobs`, and the runner then does what the next step sent to `steps` says.
struct RunnerScripted {
    jobs: std::sync::mpsc::Receiver<String>,
    steps: std::sync::mpsc::Sender<Step>,
}

impl RunnerScripted {
    fn new() -> (RunnerScripted, EfficiencyRunner) {
        let (jobs_send, jobs) = std::sync::mpsc::channel();
        let (steps, steps_receive) = std::sync::mpsc::channel::<Step>();
        let steps_receive = std::sync::Mutex::new(steps_receive);
        let build = efficiency_runner_default();
        let runner: EfficiencyRunner = std::sync::Arc::new(move |job| {
            jobs_send.send(job.key.digest().unwrap()).unwrap();
            let step = steps_receive.lock().unwrap().recv().unwrap();
            match step {
                Step::Build => build(job),
                Step::Fail => Err(ErrorReport::internal("the test's runner fails")),
                Step::Panic => panic!("the test's runner panics"),
            }
        });
        (RunnerScripted { jobs, steps }, runner)
    }

    /// The key digest of the job the build has reached the runner with.
    fn job(&self) -> String {
        self.jobs
            .recv_timeout(RUNNER_WAIT)
            .expect("a build reaches the runner")
    }

    fn step(&self, step: Step) {
        self.steps.send(step).unwrap();
    }
}

#[test]
fn a_table_out_of_date_is_built_again_and_a_failure_counts_against_the_settings_it_was_built_for() {
    use shuhari_app::dto::{EfficiencyBuild, IndicatorEfficiency};
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let (script, runner) = RunnerScripted::new();
    let state = state_building(&scene, runner);
    assert_eq!(home_efficiency(&state).1, EfficiencyBuild::Running);
    let first = script.job();
    // The settings change while the first table is built: it comes back out of date, and the build starts again for the new settings, where it fails.
    reshow_gap_set(&state, 61_000);
    assert_eq!(
        home_efficiency(&state).1,
        EfficiencyBuild::Running,
        "one build at a time"
    );
    script.step(Step::Build);
    let second = script.job();
    assert_ne!(second, first);
    script.step(Step::Fail);
    state.efficiency_build_join();
    assert_eq!(
        home_efficiency(&state).1,
        EfficiencyBuild::Failed,
        "failed for the settings in use"
    );
    assert!(
        script.jobs.try_recv().is_err(),
        "not tried again for the same settings"
    );
    // Back to the first settings, for which no build failed: a build starts, and lands.
    reshow_gap_set(&state, 60_000);
    assert_eq!(home_efficiency(&state).1, EfficiencyBuild::Running);
    assert_eq!(script.job(), first);
    script.step(Step::Build);
    state.efficiency_build_join();
    assert!(matches!(
        home_efficiency(&state),
        (IndicatorEfficiency::Ready { .. }, EfficiencyBuild::Idle)
    ));
}

#[test]
fn a_build_that_panics_ends_as_failed_and_leaves_the_session_working() {
    use shuhari_app::dto::EfficiencyBuild;
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let (script, runner) = RunnerScripted::new();
    let state = state_building(&scene, runner);
    assert_eq!(home_efficiency(&state).1, EfficiencyBuild::Running);
    script.job();
    script.step(Step::Panic);
    state.efficiency_build_join();
    assert_eq!(home_efficiency(&state).1, EfficiencyBuild::Failed);
    card(commands::review_next(&state).unwrap());
    grade_up(&state, 3);
    // Other settings get a build of their own.
    reshow_gap_set(&state, 61_000);
    assert_eq!(home_efficiency(&state).1, EfficiencyBuild::Running);
    script.job();
    script.step(Step::Fail);
    state.efficiency_build_join();
}

// Deck import

/// The note of `REVIEW_CARD_SUSPENDED`, which `package_one_out_one_in` leaves out.
const NOTE_LEFT_OUT: i64 = 1_705_000_000_006;
const NOTE_ADDED: i64 = 1_740_000_000_001;
const CARD_ADDED: i64 = 1_741_000_000_001;

/// The review deck's Turkish deck exported to the package `name`, with `REVIEW_CARD_SUSPENDED` (and its note) left out and a new note and card added, `front` its question.
fn package_one_out_one_in(scene: &SessionScene, name: &str, front: &str) -> String {
    let mut export = turkish_export(&AnkiFixture::review_deck());
    export.cards.retain(|card| card.id != REVIEW_CARD_SUSPENDED);
    export.notes.retain(|note| note.id != NOTE_LEFT_OUT);
    export.notes.push(note_basic(NOTE_ADDED, front, "pen"));
    export
        .cards
        .push(card_turkish(CARD_ADDED, NOTE_ADDED, Some(9)));
    let path = scene.scene.root.path().join(name);
    PackageFixture::new(export).write(&path);
    path.to_str().unwrap().to_string()
}

fn preview(
    state: &AppState,
    package: &str,
    remove_missing: bool,
) -> Result<DeckImportPreview, ErrorReport> {
    commands::deck_import_preview(
        state,
        DeckImportPreviewRequest {
            package_path: package.to_string(),
            remove_missing,
        },
    )
}

fn plan_changing(preview: DeckImportPreview) -> DeckImportPlan {
    match preview {
        DeckImportPreview::Changes { plan } => plan,
        DeckImportPreview::Nothing { plan } => panic!("the preview changes nothing: {plan:?}"),
    }
}

/// The run of what `plan` previewed.
fn run_request(plan: &DeckImportPlan) -> DeckImportRunRequest {
    DeckImportRunRequest {
        package_path: plan.package_path.clone(),
        remove_missing: plan.remove_missing,
        package_sha256: plan.package_sha256.clone(),
        base_import_event_id: plan.base_import_event_id.clone(),
    }
}

fn deck_imported(run: DeckImportRun) -> (ImportSummary, DeckImportPlan) {
    match run {
        DeckImportRun::Imported {
            summary,
            plan,
            warnings,
        } => {
            assert_eq!(warnings, Vec::<String>::new());
            (*summary, plan)
        }
        DeckImportRun::Nothing { plan } => panic!("nothing imported: {plan:?}"),
    }
}

/// Every file under `dir`, with its size.
fn files(dir: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, u64> {
    let mut found = std::collections::BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let entry = entry.unwrap();
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                found.insert(entry.path(), metadata.len());
            }
        }
    }
    found
}

fn cards_held(state: &AppState) -> Vec<i64> {
    let mut locked = state.lock().unwrap();
    let cards = locked.session.store().index().unwrap().cards().unwrap();
    cards.iter().map(|card| card.id).collect()
}

#[test]
fn a_deck_import_preview_writes_nothing_and_says_what_the_import_would_do() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    let events_before = events(&state);
    let files_before = files(&scene.scene.data);
    let kept = plan_changing(preview(&state, &package, false).unwrap());
    let removing = plan_changing(preview(&state, &package, true).unwrap());
    assert_eq!(events(&state), events_before);
    assert_eq!(files(&scene.scene.data), files_before);
    let base = commands::status(&state).unwrap().import_latest.unwrap();
    assert_eq!(kept.package_path, package);
    assert_eq!(kept.package_file_name, "deck.apkg");
    assert_eq!(kept.base_import_event_id, Some(base.event_id));
    assert_eq!(kept.decks.len(), 1);
    assert_eq!(
        (kept.decks[0].deck_id, kept.decks[0].state),
        (Some(FIXTURE_DECK_TURKISH), DeckImportDeckState::HandedOver)
    );
    assert_eq!(
        (
            kept.notes_added,
            kept.cards_added,
            kept.notes_removed,
            kept.cards_removed
        ),
        (1, 1, 0, 0)
    );
    assert_eq!(
        kept.cards_missing
            .iter()
            .map(|card| card.card_id.clone())
            .collect::<Vec<_>>(),
        vec![card_id_anki(REVIEW_CARD_SUSPENDED)]
    );
    assert!(!kept.cards_missing[0].question.is_empty());
    assert_eq!(kept.cards_missing_more, 0);
    assert!(!kept.remove_missing && removing.remove_missing);
    assert_eq!((removing.notes_removed, removing.cards_removed), (1, 1));
    assert_eq!(removing.cards_missing, kept.cards_missing);
    // A deck that is not handed over says so.
    let scene = SessionScene::new();
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    import(&state, &scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    assert_eq!(
        plan_changing(preview(&state, &package, false).unwrap()).decks[0].state,
        DeckImportDeckState::NotHandedOver
    );
}

#[test]
fn a_deck_import_run_imports_what_was_previewed_and_then_nothing_is_left_to_change() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    let plan = plan_changing(preview(&state, &package, false).unwrap());
    let before = events(&state).len();
    let (summary, done) =
        deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
    assert_eq!(done, plan);
    assert_eq!(
        events(&state).len(),
        before + 1,
        "the import alone: the deck existed"
    );
    let deck = summary.deck_import.expect("a deck import's part");
    assert_eq!(deck.package_file_name, "deck.apkg");
    assert_eq!(
        (deck.cards_added, deck.cards_removed, deck.decks_created),
        (1, 0, 0)
    );
    assert_eq!(summary.source_path, package);
    let status = commands::status(&state).unwrap();
    assert_eq!(status.import_latest.unwrap().event_id, summary.event_id);
    assert_eq!(
        status.anki_import_path_here.as_deref(),
        scene.scene.collection.to_str(),
        "the Anki collection's path, not the package's"
    );
    assert_eq!(status.deck_imports_stale, Vec::<String>::new());
    assert!(cards_held(&state).contains(&CARD_ADDED));
    assert!(cards_held(&state).contains(&REVIEW_CARD_SUSPENDED), "kept");
    match preview(&state, &package, false).unwrap() {
        DeckImportPreview::Nothing { plan } => assert_eq!(plan.cards_added, 0),
        other => panic!("expected nothing to change, got {other:?}"),
    }
}

#[test]
fn a_deck_import_run_honours_the_removal_chosen_in_the_preview() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    let plan = plan_changing(preview(&state, &package, true).unwrap());
    let (summary, _) =
        deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
    let deck = summary.deck_import.unwrap();
    assert!(deck.remove_missing);
    assert_eq!((deck.cards_removed, deck.notes_removed), (1, 1));
    assert!(!cards_held(&state).contains(&REVIEW_CARD_SUSPENDED));
    assert!(cards_held(&state).contains(&CARD_ADDED));
}

#[test]
fn a_deck_import_run_is_refused_once_the_collection_or_the_file_changed_since_the_preview() {
    let changed = |error: ErrorReport| {
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::User, "deck-import-preview-changed")
        );
    };
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    // Another Anki import in between.
    let plan = plan_changing(preview(&state, &package, false).unwrap());
    import(&state, &scene);
    let before = events(&state);
    changed(error_of(commands::deck_import_run(
        &state,
        run_request(&plan),
    )));
    assert_eq!(events(&state), before);
    // Another deck import in between: the same package, previewed twice.
    let kept = plan_changing(preview(&state, &package, false).unwrap());
    let removing = plan_changing(preview(&state, &package, true).unwrap());
    deck_imported(commands::deck_import_run(&state, run_request(&kept)).unwrap());
    let before = events(&state);
    changed(error_of(commands::deck_import_run(
        &state,
        run_request(&removing),
    )));
    assert_eq!(events(&state), before);
    // The file changed since.
    let plan = plan_changing(preview(&state, &package, true).unwrap());
    package_one_out_one_in(&scene, "deck.apkg", "kitap");
    changed(error_of(commands::deck_import_run(
        &state,
        run_request(&plan),
    )));
    assert_eq!(events(&state), before);
    // What the request claims of a fresh preview is what is checked: a SHA-256 or base of another preview is refused alike.
    let plan = plan_changing(preview(&state, &package, false).unwrap());
    let request = DeckImportRunRequest {
        base_import_event_id: None,
        ..run_request(&plan)
    };
    changed(error_of(commands::deck_import_run(&state, request)));
    let request = DeckImportRunRequest {
        package_sha256: "0".repeat(64),
        ..run_request(&plan)
    };
    changed(error_of(commands::deck_import_run(&state, request)));
    assert_eq!(events(&state), before);
    deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
}

#[test]
fn an_anki_import_over_a_deck_import_is_answered_with_the_count_and_replaces_only_what_that_showed()
{
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    let plan = plan_changing(preview(&state, &package, false).unwrap());
    let (summary, _) =
        deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
    let request = |replace: Option<ImportReplaceShown>| ImportRunRequest {
        collection_path: scene.scene.collection.to_str().unwrap().to_string(),
        replace,
    };
    let before = events(&state);
    let shown = match commands::import_run(&state, request(None)).unwrap() {
        ImportRunOutcome::OverDeckImport {
            import_event_id,
            cards_dropped,
            message,
        } => {
            assert_eq!(import_event_id, summary.event_id);
            // The card the deck import added is the one the collection lacks.
            assert_eq!(cards_dropped, 1);
            assert!(!message.is_empty());
            ImportReplaceShown {
                import_event_id,
                cards_dropped,
            }
        }
        other => panic!("expected the question, got {other:?}"),
    };
    assert_eq!(events(&state), before);
    let changed = |error: ErrorReport| {
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::User, "anki-import-replace-changed")
        );
    };
    // Another count than it would drop.
    changed(error_of(commands::import_run(
        &state,
        request(Some(ImportReplaceShown {
            cards_dropped: 2,
            ..shown.clone()
        })),
    )));
    // Another deck import since the refusal was shown: refused, though the count happens to be alike.
    let other = package_one_out_one_in(&scene, "other.apkg", "kitap");
    let plan = plan_changing(preview(&state, &other, false).unwrap());
    deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
    let before = events(&state);
    changed(error_of(commands::import_run(&state, request(Some(shown)))));
    assert_eq!(events(&state), before);
    let shown = match commands::import_run(&state, request(None)).unwrap() {
        ImportRunOutcome::OverDeckImport {
            import_event_id,
            cards_dropped,
            ..
        } => ImportReplaceShown {
            import_event_id,
            cards_dropped,
        },
        other => panic!("expected the question, got {other:?}"),
    };
    let replaced = anki_imported(commands::import_run(&state, request(Some(shown))).unwrap());
    assert_eq!(replaced.summary.deck_import, None);
    assert!(!cards_held(&state).contains(&CARD_ADDED));
    // An Anki import in force again, the next needs no replacing.
    anki_imported(commands::import_run(&state, request(None)).unwrap());
}

#[test]
fn a_deck_import_serves_the_media_of_the_cards_it_adds_at_once() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let mut export = turkish_export(&AnkiFixture::review_deck());
    export
        .notes
        .push(note_basic(NOTE_ADDED, "<img src=\"kalem.png\">", "pen"));
    export
        .cards
        .push(card_turkish(CARD_ADDED, NOTE_ADDED, Some(9)));
    let package = scene.scene.root.path().join("media.apkg");
    PackageFixture::new(export)
        .with_media("kalem.png", b"png bytes")
        .write(&package);
    let base = shuhari_core::template::MediaBase::new(MEDIA_BASE_URL).unwrap();
    let get = |state: &AppState| {
        let resolver = state.media_resolver();
        let request = Request::builder()
            .method(Method::GET)
            .uri(handed_over(
                &base.with_versions(resolver.versions()).url("kalem.png"),
            ))
            .body(Vec::new())
            .unwrap();
        media_respond(&resolver, &base, &request)
    };
    assert_eq!(get(&state).status(), StatusCode::NOT_FOUND);
    let plan = plan_changing(preview(&state, package.to_str().unwrap(), false).unwrap());
    assert_eq!(plan.media_added, 1);
    deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
    let response = get(&state);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body().as_slice(), b"png bytes");
}

#[test]
fn one_import_of_either_kind_runs_at_a_time_and_a_preview_meanwhile_is_fine() {
    let running = |error: ErrorReport| {
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::User, "import-running")
        );
    };
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    let claim = state.import_claim().unwrap();
    let plan = plan_changing(preview(&state, &package, false).unwrap());
    let before = events(&state);
    running(error_of(commands::deck_import_run(
        &state,
        run_request(&plan),
    )));
    running(error_of(commands::import_run(
        &state,
        ImportRunRequest {
            collection_path: scene.scene.collection.to_str().unwrap().to_string(),
            replace: None,
        },
    )));
    assert_eq!(events(&state), before);
    drop(claim);
    deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
}

#[test]
fn a_deck_package_can_be_the_first_import_and_its_deck_is_created_and_handed_over() {
    let scene = SessionScene::new();
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    let package = package_one_out_one_in(&scene, "deck.apkg", "kalem");
    let plan = plan_changing(preview(&state, &package, false).unwrap());
    assert_eq!(plan.base_import_event_id, None);
    assert!(
        plan.decks
            .iter()
            .all(|deck| deck.state == DeckImportDeckState::Created),
        "{:?}",
        plan.decks
    );
    assert_eq!(plan.cards_missing, Vec::new());
    let before = events(&state).len();
    let (summary, _) =
        deck_imported(commands::deck_import_run(&state, run_request(&plan)).unwrap());
    let deck = summary.deck_import.unwrap();
    assert_eq!(deck.decks_created, plan.decks.len() as u64);
    assert_eq!(events(&state).len(), before + 1 + plan.decks.len());
    let status = commands::status(&state).unwrap();
    assert_eq!(status.anki_import_path_here, None);
    assert!(
        status
            .decks
            .iter()
            .filter(|deck| deck.cards > 0)
            .all(|deck| deck.handed_over_ms.is_some())
    );
}

fn search(
    state: &AppState,
    query: &str,
    limit: u32,
) -> Result<shuhari_app::dto::BrowseFound, ErrorReport> {
    commands::browse_search(
        state,
        BrowseSearchRequest {
            query: query.to_string(),
            limit,
        },
    )
}

#[test]
fn browse_search_lists_the_cards_found_with_their_states_and_the_total() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let found = search(&state, "TÜRKÇE", 2).unwrap();
    assert_eq!(found.total, 5);
    let rows: Vec<(&str, &str, BrowseState, u64)> = found
        .rows
        .iter()
        .map(|row| {
            (
                row.card_id.as_str(),
                row.question.as_str(),
                row.state,
                row.reviews,
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            ("anki:1710000000005", "ekmek", BrowseState::New, 0),
            ("anki:1710000000006", "elma", BrowseState::Suspended, 1),
        ]
    );
    let learned = search(&state, "kitap", 10).unwrap();
    assert_eq!(learned.rows[0].answer, "book");
    assert!(matches!(
        learned.rows[0].state,
        BrowseState::Scheduled { due_at_ms: Some(_) }
    ));
    // Nothing was written.
    let before = events(&state).len();
    search(&state, "", 1_000).unwrap();
    assert_eq!(events(&state).len(), before);
}

#[test]
fn browse_search_before_any_import_lists_nothing() {
    let scene = SessionScene::new();
    let state = state_open(&scene, false, BACKUP_EVERY_WRITES);
    let found = search(&state, "", 10).unwrap();
    assert_eq!(found.total, 0);
    assert!(found.rows.is_empty());
}

#[test]
fn browse_search_refuses_a_limit_out_of_range() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    for limit in [0, shuhari_app::dto::BROWSE_LIMIT_MAX + 1] {
        assert_eq!(
            error_of(search(&state, "", limit)).kind,
            ErrorKind::Internal
        );
    }
    assert_eq!(
        search(&state, "", shuhari_app::dto::BROWSE_LIMIT_MAX)
            .unwrap()
            .total,
        6
    );
}

#[test]
fn browse_card_gives_its_sides_note_and_history() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let card = commands::browse_card(
        &state,
        BrowseCardRequest {
            card_id: card_id_anki(REVIEW_CARD_LEARNED),
        },
    )
    .unwrap();
    assert_eq!(card.notetype.as_deref(), Some("Basic"));
    assert_eq!(card.tags, vec!["turkish", "vocab"]);
    let sides = card.sides.unwrap();
    assert!(sides.question_document.contains("kitap"));
    assert!(sides.answer_document.contains("book"));
    assert_eq!(card.unsupported, None);
    assert_eq!(card.reviews, 2);
    assert!(card.history.iter().all(|review| matches!(
        review,
        BrowseReview::Anki {
            grade: Some(3),
            role: BrowseAnkiRole::Review,
            ..
        }
    )));
    assert!(card.prediction.is_some());
    let cloze = commands::browse_card(
        &state,
        BrowseCardRequest {
            card_id: "anki:1710000000003".to_string(),
        },
    )
    .unwrap();
    assert!(cloze.sides.is_none());
    assert!(cloze.unsupported.is_some());
    assert_eq!(cloze.state, BrowseState::Unsupported);
}

#[test]
fn browse_card_refuses_an_unknown_card_and_a_malformed_id() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let unknown = error_of(commands::browse_card(
        &state,
        BrowseCardRequest {
            card_id: "anki:1".to_string(),
        },
    ));
    assert_eq!(unknown.kind, ErrorKind::User);
    assert_eq!(unknown.code, "card-unknown");
    let malformed = error_of(commands::browse_card(
        &state,
        BrowseCardRequest {
            card_id: "1710000000001".to_string(),
        },
    ));
    assert_eq!(malformed.kind, ErrorKind::Internal);
}

#[test]
fn browse_searches_at_once_after_an_import_build_the_text_index_once() {
    let scene = SessionScene::new();
    let state = std::sync::Arc::new(state_ready(&scene));
    let searches: Vec<_> = (0..4)
        .map(|_| {
            let state = std::sync::Arc::clone(&state);
            std::thread::spawn(move || search(&state, "kitap", 10).unwrap().total)
        })
        .collect();
    for search in searches {
        assert_eq!(search.join().unwrap(), 1);
    }
    assert_eq!(
        state
            .with_session(|session| session.browse_index_builds())
            .unwrap(),
        1
    );
}

#[test]
fn browse_search_refuses_a_query_longer_than_the_cap() {
    let scene = SessionScene::new();
    let state = state_ready(&scene);
    let cap = shuhari_app::dto::BROWSE_QUERY_CHARS_MAX as usize;
    // Counted in characters, not bytes.
    assert_eq!(search(&state, &"ğ".repeat(cap), 10).unwrap().total, 0);
    let refused = error_of(search(&state, &"ğ".repeat(cap + 1), 10));
    assert_eq!(refused.kind, ErrorKind::Internal);
}
