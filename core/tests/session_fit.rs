//! A fit as a job off the session: taken under the session (`Session::model_fit_job`), run on any thread (`SessionFitJob::run`) and stored (`Session::model_fit_store`), which refuses a job out of date; and the rule for fitting automatically (`model_source::model_refit_due`).

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::num::NonZeroUsize;

use shuhari_core::event::{
    EventBody, EventModelFitKeptReason, EventModelFitRequest, EventRevealButton,
};
use shuhari_core::history::Grade;
use shuhari_core::model::{
    MODEL_DEFAULT_PARAMETERS, MODEL_FIT_TARGETS_MIN, ModelError, ModelFallback, ModelFit,
    ModelFitTooLittle, ModelItems,
};
use shuhari_core::model_source::{
    ModelFitRequest, ModelInUse, ModelRefitDue, ModelRefitInput, model_refit_due,
};
use shuhari_core::session::{Session, SessionFitOutOfDate, SessionFitStored, SessionNext};
use shuhari_core::settings::SettingsChange;
use support::{AnkiFixture, FIXTURE_DECK_TURKISH, SessionScene};

fn threads() -> NonZeroUsize {
    NonZeroUsize::new(2).unwrap()
}

/// A stand-in for training: every seed gives `parameters`.
fn fitter(
    parameters: Vec<f32>,
) -> impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync {
    move |_, _| {
        Ok(ModelFit {
            parameters: parameters.clone(),
            fallback: ModelFallback::None,
        })
    }
}

fn in_use_parameters(session: &mut Session) -> Vec<f32> {
    ModelInUse::latest(&session.store().ledger().unwrap())
        .unwrap()
        .entry
        .payload
        .parameters
}

fn written(stored: SessionFitStored) -> Box<shuhari_core::session::SessionFitted> {
    match stored {
        SessionFitStored::Written(fitted) => fitted,
        SessionFitStored::OutOfDate(why) => panic!("out of date: {why:?}"),
    }
}

fn events_count(session: &mut Session) -> usize {
    session.store().events().unwrap().len()
}

#[test]
fn a_job_run_and_stored_writes_what_the_one_call_writes() {
    let one = SessionScene::with_fixture(&AnkiFixture::trainable());
    let parts = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut by_one = one.session();
    let mut by_parts = parts.session();
    let seeds = [3, 1];
    let fitted = by_one.model_fit(&seeds, threads()).unwrap();
    let job = by_parts
        .model_fit_job(&seeds, ModelFitRequest::Asked)
        .unwrap();
    let run = job.run(threads(), &|| {}).unwrap();
    assert_eq!(
        job.seeds_done().load(std::sync::atomic::Ordering::Relaxed),
        2
    );
    let stored = written(by_parts.model_fit_store(run).unwrap());
    assert!(fitted.adopted && stored.adopted);
    assert_eq!(stored.written.event.kind, fitted.written.event.kind);
    assert_eq!(stored.written.event.payload, fitted.written.event.payload);
    assert_eq!(stored.best, fitted.best);
    assert_eq!(stored.change, fitted.change);
    let EventBody::ModelFit(fit) = stored.written.event.body().unwrap() else {
        panic!("a model")
    };
    assert_eq!(fit.request, Some(EventModelFitRequest::Asked));
    // A refit that keeps the model in use is the same either way too.
    let parameters = in_use_parameters(&mut by_parts);
    let job = by_parts
        .model_fit_job(&seeds, ModelFitRequest::Automatic)
        .unwrap();
    let kept = written(
        by_parts
            .model_fit_store(job.run_with(threads(), fitter(parameters)).unwrap())
            .unwrap(),
    );
    assert!(!kept.adopted);
    let EventBody::ModelFitKept(event) = kept.written.event.body().unwrap() else {
        panic!("a kept refit")
    };
    assert_eq!(event.request, Some(EventModelFitRequest::Automatic));
    assert_eq!(event.kept_reason, Some(EventModelFitKeptReason::Margin));
    assert_eq!(by_parts.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn a_job_is_out_of_date_after_a_change_of_model_or_an_import_that_changed_the_history_but_not_after_a_review()
 {
    let mut fixture = AnkiFixture::trainable();
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    let defaults = fitter(MODEL_DEFAULT_PARAMETERS.to_vec());
    // The model in use changes meanwhile.
    let job = session.model_fit_job(&[1], ModelFitRequest::Asked).unwrap();
    let run = job.run_with(threads(), &defaults).unwrap();
    session.model_default().unwrap();
    let count = events_count(&mut session);
    assert_eq!(
        session.model_fit_store(run).unwrap(),
        SessionFitStored::OutOfDate(SessionFitOutOfDate::ModelChanged)
    );
    assert_eq!(events_count(&mut session), count, "nothing is written");
    // An import of the collection unchanged does not make it out of date; one with a new row does.
    let job = session.model_fit_job(&[1], ModelFitRequest::Asked).unwrap();
    let run = job.run_with(threads(), &defaults).unwrap();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let before = job.run_with(threads(), &defaults).unwrap();
    fixture.revlog.push(support::revlog_kind(
        scene.clock.peek() - 1_000,
        support::REVIEW_CARD_LEARNED,
        3,
        1,
    ));
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(
        session.model_fit_store(run).unwrap(),
        SessionFitStored::OutOfDate(SessionFitOutOfDate::HistoryImported)
    );
    assert_eq!(
        session.model_fit_store(before).unwrap(),
        SessionFitStored::OutOfDate(SessionFitOutOfDate::HistoryImported)
    );
    // A review meanwhile does not.
    let job = session.model_fit_job(&[1], ModelFitRequest::Asked).unwrap();
    let run = job.run_with(threads(), &defaults).unwrap();
    review_once(&mut session, Grade::Good);
    written(session.model_fit_store(run).unwrap());
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn an_identical_import_leaves_a_job_in_date() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session();
    let job = session.model_fit_job(&[1], ModelFitRequest::Asked).unwrap();
    let run = job
        .run_with(threads(), fitter(MODEL_DEFAULT_PARAMETERS.to_vec()))
        .unwrap();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    written(session.model_fit_store(run).unwrap());
}

fn review_once(session: &mut Session, grade: Grade) {
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card is due")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, Vec::new())
        .unwrap();
    session
        .review_grade(grade, false, 3, 4, Vec::new())
        .unwrap();
}

#[test]
fn a_fit_that_lands_while_a_card_is_up_leaves_the_card_to_be_finished_under_the_decision_made() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session();
    let before = ModelInUse::latest(&session.store().ledger().unwrap())
        .unwrap()
        .entry
        .event_id;
    let job = session
        .model_fit_job(&[1, 2], ModelFitRequest::Automatic)
        .unwrap();
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a card is due")
    };
    assert_eq!(card.scheduler.model_fit_event_id, before);
    session.review_shown(1).unwrap();
    // Trained for real: far better than the defaults in use.
    let stored = written(
        session
            .model_fit_store(job.run(threads(), &|| {}).unwrap())
            .unwrap(),
    );
    assert!(stored.adopted);
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session
        .review_reveal(EventRevealButton::Show, 2, Vec::new())
        .unwrap();
    let review = session
        .review_grade(Grade::Good, false, 3, 4, Vec::new())
        .unwrap();
    let EventBody::Review(review) = review.event.body().unwrap() else {
        panic!("a review")
    };
    assert_eq!(
        review.scheduler.model_fit_event_id, before,
        "the review records the decision as it was made"
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    let next = session
        .peek(
            shuhari_core::scheduler::SchedulerAsk::Next,
            shuhari_core::indicator::IndicatorMinimum::Zero,
        )
        .unwrap();
    assert_eq!(next.model_fit_event_id, stored.written.event.event_id);
}

fn input(model: bool, reviews_since: u64, rows_changed_since: u64) -> ModelRefitInput {
    ModelRefitInput {
        model,
        enough: Ok(()),
        reviews_since,
        rows_changed_since,
    }
}

#[test]
fn the_refit_rule_at_its_boundaries() {
    let n = 500;
    // No model in use: a first fit whenever the history is enough, whatever the setting.
    for setting in [0, n] {
        assert_eq!(
            model_refit_due(&input(false, 0, 0), setting),
            ModelRefitDue::First
        );
    }
    let little = ModelFitTooLittle::Targets { targets: 3 };
    let too_little = ModelRefitInput {
        enough: Err(little),
        ..input(false, 10_000, 10_000)
    };
    assert_eq!(
        model_refit_due(&too_little, n),
        ModelRefitDue::TooLittle(little)
    );
    assert_eq!(
        model_refit_due(
            &ModelRefitInput {
                model: true,
                ..too_little.clone()
            },
            n
        ),
        ModelRefitDue::TooLittle(little)
    );
    // With a model in use: exactly the setting's worth of new reviews, or of rows an import changed.
    assert_eq!(
        model_refit_due(&input(true, n - 1, n - 1), n),
        ModelRefitDue::NotDue
    );
    assert_eq!(
        model_refit_due(&input(true, n, 0), n),
        ModelRefitDue::Reviews
    );
    assert_eq!(
        model_refit_due(&input(true, 0, n), n),
        ModelRefitDue::Imported
    );
    // 0: never.
    assert_eq!(
        model_refit_due(&input(true, 10_000, 10_000), 0),
        ModelRefitDue::Off
    );
    assert!(
        ModelRefitDue::First.is_due()
            && ModelRefitDue::Reviews.is_due()
            && ModelRefitDue::Imported.is_due()
    );
    assert!(
        !ModelRefitDue::NotDue.is_due()
            && !ModelRefitDue::Off.is_due()
            && !ModelRefitDue::TooLittle(little).is_due()
    );
}

#[test]
fn the_refit_rule_counts_from_the_last_attempt_a_kept_one_included() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session_bare();
    // Nothing imported, no model: too little to fit.
    assert!(matches!(
        session.model_refit().unwrap().due,
        ModelRefitDue::TooLittle(ModelFitTooLittle::Targets { targets: 0 })
    ));
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let refit = session.model_refit().unwrap();
    assert_eq!(
        (refit.due, refit.since.clone()),
        (ModelRefitDue::First, None)
    );
    assert!(refit.rows_changed_since > 0);
    let fitted = session.model_fit(&[1], threads()).unwrap();
    let refit = session.model_refit().unwrap();
    assert_eq!(refit.due, ModelRefitDue::NotDue);
    assert_eq!(refit.reviews_since, 0);
    assert_eq!(refit.rows_changed_since, 0);
    let since = refit.since.unwrap();
    assert_eq!(since.event_id, fitted.written.event.event_id);
    assert!(since.fit);
    // Two reviews against a setting of two: due.
    session
        .settings_set(&SettingsChange {
            refit_after_reviews: Some(2),
            ..Default::default()
        })
        .unwrap();
    review_once(&mut session, Grade::Good);
    assert_eq!(session.model_refit().unwrap().reviews_since, 1);
    assert_eq!(session.model_refit().unwrap().due, ModelRefitDue::NotDue);
    scene.clock.advance(3 * 86_400_000);
    review_once(&mut session, Grade::Again);
    let refit = session.model_refit().unwrap();
    assert_eq!(
        (refit.reviews_since, refit.due),
        (2, ModelRefitDue::Reviews)
    );
    // A refit that keeps the model in use is an attempt: the count starts again from it.
    let parameters = in_use_parameters(&mut session);
    let job = session
        .model_fit_job(&[1], ModelFitRequest::Automatic)
        .unwrap();
    let kept = written(
        session
            .model_fit_store(job.run_with(threads(), fitter(parameters)).unwrap())
            .unwrap(),
    );
    assert!(!kept.adopted);
    let refit = session.model_refit().unwrap();
    assert_eq!((refit.reviews_since, refit.due), (0, ModelRefitDue::NotDue));
    assert_eq!(refit.since.unwrap().event_id, kept.written.event.event_id);
    // The model in use has still not seen them.
    assert_eq!(
        session
            .status()
            .unwrap()
            .model
            .unwrap()
            .reviews_after_cutoff,
        2
    );
    // A setting of 0: never.
    session
        .settings_set(&SettingsChange {
            refit_after_reviews: Some(0),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(session.status().unwrap().refit.due, ModelRefitDue::Off);
}

#[test]
fn an_import_that_changes_enough_rows_of_anki_s_history_makes_a_refit_due() {
    let mut fixture = AnkiFixture::trainable();
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    session.model_fit(&[1], threads()).unwrap();
    session
        .settings_set(&SettingsChange {
            refit_after_reviews: Some(3),
            ..Default::default()
        })
        .unwrap();
    // Three rows answered before the fit's cutoff, which the reviews it has not seen do not count.
    for (index, row) in fixture.revlog.iter_mut().take(3).enumerate() {
        row.ease = if row.ease == 1 { 3 } else { 1 };
        row.time += index as i64;
    }
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let refit = session.model_refit().unwrap();
    assert!(refit.rows_changed_since >= 3, "{refit:?}");
    assert_eq!(refit.due, ModelRefitDue::Imported, "{refit:?}");
}

#[test]
fn a_fit_needs_as_many_targets_as_the_library() {
    // The library's rule itself is pinned in `model`'s unit tests; here the session reads it.
    let scene = SessionScene::new();
    let mut session = scene.session();
    match session.model_refit().unwrap().due {
        ModelRefitDue::TooLittle(ModelFitTooLittle::Targets { targets }) => {
            assert!(targets < MODEL_FIT_TARGETS_MIN)
        }
        other => panic!("too little: {other:?}"),
    }
}

#[test]
fn the_defaults_in_use_are_no_model_for_the_refit_rule_and_a_frozen_file_is_one() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    // The defaults: a first fit is due at once, whatever the setting, though they saw none of the reviews.
    let defaults = session.model_default().unwrap().event.event_id;
    for setting in [0, 100_000] {
        session
            .settings_set(&SettingsChange {
                refit_after_reviews: Some(setting),
                ..Default::default()
            })
            .unwrap();
        let refit = session.model_refit().unwrap();
        assert_eq!(refit.due, ModelRefitDue::First, "setting {setting}");
        let since = refit.since.unwrap();
        assert_eq!(since.event_id, defaults);
        assert!(!since.fit, "loading the defaults is no fit attempt");
    }
    // A refit that kept the defaults is an attempt: the reviews count from it, as for any model.
    let parameters = in_use_parameters(&mut session);
    let job = session.model_fit_job(&[1], ModelFitRequest::Asked).unwrap();
    let kept = written(
        session
            .model_fit_store(job.run_with(threads(), fitter(parameters)).unwrap())
            .unwrap(),
    );
    assert!(!kept.adopted);
    let refit = session.model_refit().unwrap();
    assert_eq!(refit.due, ModelRefitDue::NotDue);
    assert!(refit.since.unwrap().fit);
    // A frozen file is a model: not a first fit, and its load is no fit attempt.
    let loaded = session
        .model_load_frozen(&scene.frozen)
        .unwrap()
        .event
        .event_id;
    let refit = session.model_refit().unwrap();
    assert_eq!(refit.due, ModelRefitDue::NotDue, "{refit:?}");
    let since = refit.since.unwrap();
    assert_eq!(since.event_id, loaded);
    assert!(!since.fit, "loading a frozen file is no fit attempt");
}

/// The research frozen file's parameters, whose recall keeps falling.
fn parameters_falling() -> Vec<f32> {
    let frozen: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../research/frozen/owner-2026-11-10.json"),
        )
        .unwrap(),
    )
    .unwrap();
    serde_json::from_value(frozen["conditions"]["C4"]["parameters"].clone()).unwrap()
}

#[test]
fn an_automatic_first_fit_records_its_choice_by_kind_and_one_asked_for_chooses_by_loss() {
    use shuhari_core::event::{EventModelFitChosen, EventModelKind};
    // Seed 1 trains for real (its recall levels off, at the lower loss); seed 2 stands in with parameters whose recall keeps falling.
    let falling = parameters_falling();
    let mixed = |items: &ModelItems, seed: u64| match seed {
        1 => shuhari_core::model::model_fit(items, 1),
        _ => Ok(ModelFit {
            parameters: falling.clone(),
            fallback: ModelFallback::None,
        }),
    };
    for (request, chosen) in [
        (ModelFitRequest::Asked, EventModelFitChosen::Loss),
        (ModelFitRequest::Automatic, EventModelFitChosen::FirstKind),
    ] {
        let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
        let mut session = scene.session_bare();
        session
            .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
            .unwrap();
        session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
        let job = session.model_fit_job(&[1, 2], request).unwrap();
        let stored = written(
            session
                .model_fit_store(job.run_with(threads(), mixed).unwrap())
                .unwrap(),
        );
        let EventBody::ModelFit(fit) = stored.written.event.body().unwrap() else {
            panic!("a fit adopted: {request:?}")
        };
        assert_eq!(fit.chosen, Some(chosen.clone()), "{request:?}");
        let expected = match chosen {
            EventModelFitChosen::FirstKind => (2, EventModelKind::RecallKeepsFalling),
            _ => (1, EventModelKind::RecallLevelsOff),
        };
        assert_eq!(
            (fit.seed.unwrap(), fit.kind.unwrap()),
            expected,
            "{request:?}"
        );
        assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    }
}
