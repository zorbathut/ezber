//! The model in use: loaded from a research frozen file or fitted to the store's reviews, recorded as `model-fit` events, the latest of which counts.

mod support;

use std::path::Path;

use ezber_core::ErrorUser;
use ezber_core::event::{
    EventBody, EventModelFit, EventModelGaps, EventModelName, EventModelSource,
};
use ezber_core::model::{MODEL_DEFAULT_PARAMETERS, MODEL_FSRS_REVISION};
use ezber_core::model_source::ModelInUse;
use support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SessionScene, error_user, frozen_write, sha256_hex,
};

fn model_fit_of(event: &ezber_core::store_event::EventRecord) -> EventModelFit {
    match event.body().unwrap() {
        EventBody::ModelFit(fit) => fit,
        other => panic!("expected a model fit, got {other:?}"),
    }
}

fn research_frozen() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/frozen/owner-2026-11-10.json")
}

#[test]
fn the_fsrs_revision_recorded_is_the_one_cargo_pins() {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let line = manifest
        .lines()
        .find(|line| line.starts_with("fsrs ="))
        .unwrap();
    assert!(
        line.contains(&format!("rev = \"{MODEL_FSRS_REVISION}\"")),
        "{line}"
    );
}

#[test]
fn loading_the_research_frozen_file_records_its_c4_parameters() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    let path = research_frozen();
    let event = session.model_load_frozen(&path).unwrap().event;
    let fit = model_fit_of(&event);
    let frozen: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let parameters: Vec<f32> = frozen["conditions"]["C4"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_f64().unwrap() as f32)
        .collect();
    assert_eq!(fit.source, EventModelSource::FrozenFile);
    assert_eq!(fit.parameters, parameters);
    assert_eq!(
        fit.frozen_sha256,
        Some(sha256_hex(&std::fs::read(&path).unwrap()))
    );
    assert_eq!(
        fit.frozen_path.as_deref(),
        path.canonicalize().unwrap().to_str()
    );
    assert_eq!(fit.frozen_condition.as_deref(), Some("C4"));
    assert_eq!(fit.fsrs_revision, MODEL_FSRS_REVISION);
    assert_eq!(fit.seed, Some(1));
    assert_eq!(fit.data_cutoff_ms, frozen["cutoff_ms"].as_i64());
    assert_eq!(fit.model, Some(EventModelName::Fsrs7));
    assert_eq!(fit.gaps, Some(EventModelGaps::ExactDays));
    assert_eq!(fit.training_targets, Some(49_825));
    assert_eq!(fit.training_instances, None);
    assert!(!fit.fallback);
}

fn frozen_refused(edit: impl FnOnce(&mut serde_json::Value)) {
    let scene = SessionScene::new();
    let mut frozen: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&scene.frozen).unwrap()).unwrap();
    edit(&mut frozen);
    std::fs::write(&scene.frozen, frozen.to_string()).unwrap();
    let mut session = scene.session_bare();
    let count = session.store().events().unwrap().len();
    assert!(matches!(
        error_user(session.model_load_frozen(&scene.frozen)),
        ErrorUser::FrozenInvalid { .. }
    ));
    assert_eq!(session.store().events().unwrap().len(), count);
}

#[test]
fn frozen_files_that_do_not_fit_this_build_are_refused() {
    frozen_refused(|frozen| frozen["fsrs_revision"] = "0000".into());
    frozen_refused(|frozen| frozen["format_version"] = 2.into());
    frozen_refused(|frozen| {
        frozen["conditions"].as_object_mut().unwrap().remove("C4");
    });
    frozen_refused(|frozen| frozen["conditions"]["C4"]["model"] = 6.into());
    frozen_refused(|frozen| frozen["conditions"]["C4"]["gap_kind"] = "anki".into());
    frozen_refused(|frozen| frozen["conditions"]["C4"]["parameters"][1] = 1e6.into());
    frozen_refused(|frozen| {
        frozen["conditions"]["C4"]["parameters"]
            .as_array_mut()
            .unwrap()
            .pop();
    });
    frozen_refused(|frozen| *frozen = serde_json::json!([]));
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    assert!(matches!(
        error_user(session.model_load_frozen(&scene.scene.root.path().join("absent.json"))),
        ErrorUser::FrozenInvalid { .. }
    ));
}

#[test]
fn a_fit_records_what_it_trained_on_and_becomes_the_model_in_use() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session();
    let fitted = session.model_fit(1).unwrap();
    assert!(fitted.cards_excluded.is_empty());
    let event = fitted.written.event;
    let fit = model_fit_of(&event);
    assert_eq!(fit.source, EventModelSource::Fit);
    assert_eq!(
        (&fit.frozen_sha256, &fit.frozen_path, &fit.frozen_condition),
        (&None, &None, &None)
    );
    assert_eq!(
        (fit.model, fit.gaps),
        (Some(EventModelName::Fsrs7), Some(EventModelGaps::ExactDays))
    );
    assert_eq!(fit.seed, Some(1));
    assert_eq!(fit.fsrs_revision, MODEL_FSRS_REVISION);
    // The review deck's learned card (one target) and suspended card, and 60 cards of 12 reviews.
    assert_eq!(fit.training_targets, Some(1 + 60 * 11));
    assert_eq!(fit.training_instances, Some(2 + 60));
    assert!(!fit.fallback);
    assert_ne!(fit.parameters, MODEL_DEFAULT_PARAMETERS);
    let ledger = session.store().ledger().unwrap();
    assert_eq!(
        ModelInUse::latest(&ledger).unwrap().entry.event_id,
        event.event_id
    );
    let status = session.status().unwrap();
    assert_eq!(status.model.unwrap().reviews_after_cutoff, 0);
}

#[test]
fn a_fit_that_falls_back_to_the_defaults_is_refused_and_writes_nothing() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let count = session.store().events().unwrap().len();
    let before = ModelInUse::latest(&session.store().ledger().unwrap())
        .unwrap()
        .entry
        .event_id;
    assert!(matches!(
        error_user(session.model_fit(1)),
        ErrorUser::FitFallback
    ));
    assert_eq!(session.store().events().unwrap().len(), count);
    assert_eq!(
        ModelInUse::latest(&session.store().ledger().unwrap())
            .unwrap()
            .entry
            .event_id,
        before
    );
}

#[test]
fn the_defaults_are_adopted_only_on_purpose() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    session.anki_import(&scene.scene.collection).unwrap();
    let event = session.model_default().unwrap().event;
    let fit = model_fit_of(&event);
    assert_eq!(fit.source, EventModelSource::Default);
    assert_eq!(fit.parameters, MODEL_DEFAULT_PARAMETERS);
    assert_eq!((fit.seed, fit.data_cutoff_ms), (None, None));
    assert_eq!((fit.training_targets, fit.training_instances), (None, None));
    assert_eq!(fit.model, Some(EventModelName::Fsrs7));
    let status = session.status().unwrap();
    // With no cutoff, every graded review is one the model has not seen.
    assert_eq!(status.model.unwrap().reviews_after_cutoff, 8);
}

#[test]
fn reviews_after_the_cutoff_are_counted() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    session.anki_import(&scene.scene.collection).unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    // The test frozen file's cutoff is before every fixture row with a grade.
    frozen_write(&scene.frozen, &MODEL_DEFAULT_PARAMETERS);
    session.model_load_frozen(&scene.frozen).unwrap();
    let status = session.status().unwrap();
    // Graded current rows: the review deck's three learning-card rows plus the standard fixture's five others.
    assert_eq!(status.model.unwrap().reviews_after_cutoff, 8);
}

#[test]
fn fitting_nothing_is_a_user_error() {
    let scene = SessionScene::with_fixture(&AnkiFixture::standard());
    let mut session = scene.session_bare();
    session.anki_import(&scene.scene.collection).unwrap();
    assert!(matches!(
        error_user(session.model_fit(1)),
        ErrorUser::FitNothing
    ));
}
