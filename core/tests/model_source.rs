//! The model in use: loaded from a research frozen file or fitted to the store's reviews, recorded as `model-fit` events, the latest of which counts.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::num::NonZeroUsize;
use std::path::Path;

use shuhari_core::ErrorUser;
use shuhari_core::event::{
    EventBody, EventModelFit, EventModelFitKept, EventModelGaps, EventModelName, EventModelSource,
};
use shuhari_core::model::{
    MODEL_DEFAULT_PARAMETERS, MODEL_FSRS_REVISION, ModelFitBest, ModelSeedFit, ModelSeedOutcome,
    ModelSeedTrained, model_fit_seeds,
};
use shuhari_core::model_fingerprint::ModelFitKind;
use shuhari_core::model_source::{
    MODEL_FIT_MARGIN_OTHER_KIND, MODEL_FIT_MARGIN_SAME_KIND, ModelFitChoice, ModelFitChosen,
    ModelFitKeptReason, ModelFitRequest, ModelFitScore, ModelInUse, model_fit_choose,
};
use support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SessionScene, error_user, frozen_write, sha256_hex,
};

fn model_fit_of(event: &shuhari_core::store_event::EventRecord) -> EventModelFit {
    match event.body().unwrap() {
        EventBody::ModelFit(fit) => fit,
        other => panic!("expected a model fit, got {other:?}"),
    }
}

fn model_fit_kept_of(event: &shuhari_core::store_event::EventRecord) -> EventModelFitKept {
    match event.body().unwrap() {
        EventBody::ModelFitKept(kept) => kept,
        other => panic!("expected a kept refit, got {other:?}"),
    }
}

fn threads() -> NonZeroUsize {
    NonZeroUsize::new(3).unwrap()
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
        dunce::canonicalize(&path).unwrap().to_str()
    );
    assert_eq!(fit.frozen_condition.as_deref(), Some("C4"));
    assert_eq!(fit.fsrs_revision, MODEL_FSRS_REVISION);
    assert_eq!(fit.seed, Some(1));
    assert_eq!(fit.data_cutoff_ms, frozen["cutoff_ms"].as_i64());
    assert_eq!(fit.model, Some(EventModelName::Fsrs7));
    assert_eq!(fit.gaps, Some(EventModelGaps::ExactDays));
    assert_eq!(fit.training_targets, Some(49_825));
    assert_eq!(fit.training_instances, None);
    // A file of format 1 records neither the seeds tried nor a loss.
    assert_eq!((fit.seeds_tried, fit.loss), (None, None));
    assert!(!fit.fallback);
}

/// The test frozen file rewritten in format 2: per-condition seeds, the seeds tried and the training loss, and whether it was added after analysis.
fn frozen_v2(path: &Path, edit: impl FnOnce(&mut serde_json::Value)) {
    let mut frozen: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let object = frozen.as_object_mut().unwrap();
    object.remove("seed");
    object.insert("format_version".to_string(), 2.into());
    object.insert("added_after_analysis".to_string(), true.into());
    object.insert(
        "added_after_analysis_reason".to_string(),
        "chosen after looking".into(),
    );
    frozen["conditions"]["C1"]["seed"] = 1.into();
    frozen["conditions"]["C1"]["seeds_tried"] = serde_json::json!([1]);
    frozen["conditions"]["C1"]["training_loss"] = 0.61.into();
    frozen["conditions"]["C4"]["seed"] = 30.into();
    frozen["conditions"]["C4"]["seeds_tried"] = serde_json::json!((1..=40).collect::<Vec<u64>>());
    frozen["conditions"]["C4"]["training_loss"] = 0.524_33.into();
    edit(&mut frozen);
    std::fs::write(path, frozen.to_string()).unwrap();
}

#[test]
fn a_frozen_file_of_format_2_records_its_chosen_seed_the_seeds_tried_and_the_loss() {
    let scene = SessionScene::new();
    frozen_v2(&scene.frozen, |_| {});
    let mut session = scene.session_bare();
    let fit = model_fit_of(&session.model_load_frozen(&scene.frozen).unwrap().event);
    assert_eq!(fit.source, EventModelSource::FrozenFile);
    assert_eq!(fit.seed, Some(30));
    assert_eq!(fit.seeds_tried, Some((1..=40).collect()));
    assert_eq!(fit.loss, Some(0.524_33));
    assert_eq!(fit.parameters, MODEL_DEFAULT_PARAMETERS);
    assert_eq!(
        fit.frozen_added_after_analysis.as_deref(),
        Some("chosen after looking")
    );
}

fn research_data(name: &str) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../research/tests/data")
        .join(name);
    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
}

#[test]
fn the_shared_format_2_sample_loads_with_its_mark_and_each_listed_change_is_refused() {
    // The research package's `frozen_validate` checks the same sample and changes (research/tests/test_forward.py).
    let sample = research_data("frozen-format-2-sample.json");
    let scene = SessionScene::new();
    std::fs::write(&scene.frozen, sample.to_string()).unwrap();
    let mut session = scene.session_bare();
    let fit = model_fit_of(&session.model_load_frozen(&scene.frozen).unwrap().event);
    assert_eq!(fit.seed, Some(1));
    assert_eq!(fit.seeds_tried, Some(vec![1]));
    assert_eq!(fit.loss, Some(0.528_094_515));
    assert_eq!(
        fit.frozen_added_after_analysis.as_deref(),
        sample["added_after_analysis_reason"].as_str()
    );
    assert_eq!(
        fit.kind,
        Some(shuhari_core::event::EventModelKind::RecallKeepsFalling)
    );
    let changes = research_data("frozen-format-2-refused.json");
    let changes = changes["refused"].as_array().unwrap();
    assert!(!changes.is_empty());
    for change in changes {
        let mut broken = sample.clone();
        let path: Vec<&str> = change["path"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key.as_str().unwrap())
            .collect();
        let (last, parents) = path.split_last().unwrap();
        let mut target = &mut broken;
        for key in parents {
            target = &mut target[*key];
        }
        if change["delete"] == true {
            target.as_object_mut().unwrap().remove(*last);
        } else {
            target[*last] = change["value"].clone();
        }
        let scene = SessionScene::new();
        std::fs::write(&scene.frozen, broken.to_string()).unwrap();
        let mut session = scene.session_bare();
        assert!(
            matches!(
                session.model_load_frozen(&scene.frozen),
                Err(shuhari_core::Error::User(ErrorUser::FrozenInvalid { .. }))
            ),
            "{}",
            change["name"]
        );
    }
}

#[test]
fn frozen_files_of_format_2_missing_what_it_states_are_refused() {
    for edit in [
        (|frozen: &mut serde_json::Value| {
            frozen["conditions"]["C4"]
                .as_object_mut()
                .unwrap()
                .remove("seed");
        }) as fn(&mut serde_json::Value),
        |frozen| {
            frozen["conditions"]["C4"]
                .as_object_mut()
                .unwrap()
                .remove("seeds_tried");
        },
        |frozen| {
            frozen["conditions"]["C4"]
                .as_object_mut()
                .unwrap()
                .remove("training_loss");
        },
        |frozen| frozen["format_version"] = 3.into(),
        |frozen| frozen["conditions"]["C4"]["seeds_tried"] = serde_json::json!([1, 2]),
        |frozen| frozen["conditions"]["C4"]["training_loss"] = (-0.5).into(),
    ] {
        let scene = SessionScene::new();
        frozen_v2(&scene.frozen, edit);
        let mut session = scene.session_bare();
        assert!(matches!(
            error_user(session.model_load_frozen(&scene.frozen)),
            ErrorUser::FrozenInvalid { .. }
        ));
    }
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
    frozen_refused(|frozen| frozen["format_version"] = 3.into());
    frozen_refused(|frozen| {
        frozen.as_object_mut().unwrap().remove("seed");
    });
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
    let incumbent_id = ModelInUse::latest(&session.store().ledger().unwrap())
        .unwrap()
        .entry
        .event_id;
    let fitted = session
        .model_fit(&model_fit_seeds(3).unwrap(), threads())
        .unwrap();
    assert!(fitted.cards_excluded.is_empty());
    assert!(fitted.adopted);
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
    // The chosen seed is the tried one with the lowest loss, and the event says which seeds were tried.
    let chosen = fitted.best.chosen().unwrap();
    let trained = chosen.trained().unwrap();
    assert_eq!(fit.seed, Some(chosen.seed));
    assert_eq!(fit.seeds_tried, Some(vec![1, 2, 3]));
    assert_eq!(fit.loss, Some(trained.loss));
    assert_eq!(fit.parameters, trained.parameters);
    assert_eq!(
        fit.kind,
        Some(shuhari_core::model_source::model_fit_kind_event(
            trained.kind
        ))
    );
    for tried in fitted.best.tried() {
        assert!(tried.trained().unwrap().loss >= trained.loss);
    }
    assert_eq!(fit.fsrs_revision, MODEL_FSRS_REVISION);
    // The review deck's learned card (one target) and suspended card, and 60 cards of 12 reviews.
    assert_eq!(fit.training_targets, Some(1 + 60 * 11));
    assert_eq!(fit.training_instances, Some(2 + 60));
    assert!(!fit.fallback);
    assert_ne!(fit.parameters, MODEL_DEFAULT_PARAMETERS);
    // The model it replaced (the scene's frozen file of the default parameters) was a candidate, worse by more than the margin, and the event records it and the rule.
    let incumbent = fitted.incumbent.unwrap();
    assert_eq!(incumbent.event_id, incumbent_id);
    let score = incumbent.score.unwrap();
    let replaced = fit.replaced.unwrap();
    assert_eq!(replaced.model_fit_event_id, incumbent_id);
    assert_eq!(replaced.loss, score.loss);
    assert_eq!(
        (replaced.margin_same_kind, replaced.margin_other_kind),
        (MODEL_FIT_MARGIN_SAME_KIND, MODEL_FIT_MARGIN_OTHER_KIND)
    );
    assert!(score.loss - fit.loss.unwrap() > MODEL_FIT_MARGIN_OTHER_KIND);
    // Fingerprints of both over the one eligible card with a history, and their comparison.
    assert_eq!(fitted.fingerprint_fit.workload.cards, 1);
    let before = fitted.fingerprint_in_use.unwrap().unwrap();
    assert_eq!(before.workload.cards, 1);
    assert_eq!(
        fitted.change,
        Some(shuhari_core::model_fingerprint::model_change(
            &before,
            &fitted.fingerprint_fit
        ))
    );
    let ledger = session.store().ledger().unwrap();
    assert_eq!(
        ModelInUse::latest(&ledger).unwrap().entry.event_id,
        event.event_id
    );
    let status = session.status().unwrap();
    let model = status.model.unwrap();
    assert_eq!(model.reviews_after_cutoff, 0);
    assert_eq!(model.kept, None);
    // Status compares the fit with the model it replaced.
    let replaced = model.replaced.unwrap();
    assert_eq!(replaced.entry.event_id, incumbent_id);
    assert_eq!(replaced.comparison.unwrap().change, fitted.change.unwrap());
}

#[test]
fn a_refit_no_better_than_the_model_in_use_keeps_it_and_records_the_attempt() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session();
    let first = session.model_fit(&[4, 5], threads()).unwrap();
    assert!(first.adopted);
    let first_id = first.written.event.event_id.clone();
    let first_loss = model_fit_of(&first.written.event).loss.unwrap();
    // The same data and seeds give the same best fit: no better than the model in use.
    let again = session.model_fit(&[5, 4], threads()).unwrap();
    assert!(!again.adopted);
    assert!(
        !again.change.unwrap().flagged(),
        "the same fit again changes nothing"
    );
    let kept = model_fit_kept_of(&again.written.event);
    assert_eq!(kept.model_fit_event_id, first_id);
    assert_eq!(kept.incumbent_loss, first_loss);
    assert_eq!(kept.best_loss, first_loss);
    assert_eq!(
        kept.best_seed,
        model_fit_of(&first.written.event).seed.unwrap()
    );
    assert_eq!(kept.seeds_tried, vec![5, 4]);
    assert_eq!(
        (kept.margin_same_kind, kept.margin_other_kind),
        (MODEL_FIT_MARGIN_SAME_KIND, MODEL_FIT_MARGIN_OTHER_KIND)
    );
    assert_eq!(kept.incumbent_kind, kept.best_kind);
    assert_eq!(kept.training_targets, 1 + 60 * 11);
    let ledger = session.store().ledger().unwrap();
    assert_eq!(
        ModelInUse::latest(&ledger).unwrap().entry.event_id,
        first_id
    );
    let status = session.status().unwrap();
    let model = status.model.unwrap();
    assert_eq!(model.entry.event_id, first_id);
    let kept_status = model.kept.unwrap();
    assert_eq!(
        kept_status.entry.event_id, again.written.event.event_id,
        "status names the attempt that kept the model in use"
    );
    assert!(!kept_status.comparison.unwrap().change.flagged());
    assert_eq!(status.events_unknown, 0);
    // A model adopted later is not described by an earlier kept attempt.
    session.model_default().unwrap();
    assert_eq!(session.status().unwrap().model.unwrap().kept, None);
}

/// Stand-in fits: each seed's loss and kind.
fn fits(scores: &[(u64, f64, ModelFitKind)]) -> ModelFitBest {
    ModelFitBest::new(
        scores
            .iter()
            .map(|&(seed, loss, kind)| ModelSeedFit {
                seed,
                outcome: ModelSeedOutcome::Trained(ModelSeedTrained {
                    parameters: MODEL_DEFAULT_PARAMETERS.to_vec(),
                    loss,
                    kind,
                }),
            })
            .collect(),
    )
}

fn chosen_seed(best: &ModelFitBest, incumbent: Option<(f64, ModelFitKind)>) -> Option<u64> {
    choice(best, incumbent, ModelFitRequest::Asked).ok()
}

/// The seed adopted, or why the model in use was kept.
fn choice(
    best: &ModelFitBest,
    incumbent: Option<(f64, ModelFitKind)>,
    request: ModelFitRequest,
) -> Result<u64, ModelFitKeptReason> {
    match model_fit_choose(
        best,
        incumbent.map(|(loss, kind)| ModelFitScore {
            loss,
            kind,
            fitted: true,
        }),
        request,
    ) {
        ModelFitChoice::Adopt { fit, .. } => Ok(fit.seed),
        ModelFitChoice::Keep(reason) => Err(reason),
    }
}

const FALLING: ModelFitKind = ModelFitKind::RecallKeepsFalling;
const LEVELS: ModelFitKind = ModelFitKind::RecallLevelsOff;

#[test]
fn with_no_model_in_use_the_lowest_loss_is_adopted_whatever_its_kind() {
    let best = fits(&[(1, 0.53, FALLING), (2, 0.52, LEVELS), (3, 0.52, FALLING)]);
    assert_eq!(chosen_seed(&best, None), Some(2));
}

#[test]
fn a_fit_of_the_same_kind_replaces_the_model_in_use_only_when_lower_by_more_than_its_margin() {
    let incumbent = 0.5;
    assert_eq!(MODEL_FIT_MARGIN_SAME_KIND, 0.001);
    for (loss, adopted) in [
        (incumbent, false),
        (incumbent - MODEL_FIT_MARGIN_SAME_KIND / 2.0, false),
        (incumbent - MODEL_FIT_MARGIN_SAME_KIND, false),
        (incumbent - 2.0 * MODEL_FIT_MARGIN_SAME_KIND, true),
        (incumbent + 0.1, false),
    ] {
        let best = fits(&[(1, loss, FALLING)]);
        assert_eq!(
            chosen_seed(&best, Some((incumbent, FALLING))),
            adopted.then_some(1),
            "{loss}"
        );
    }
}

#[test]
fn a_fit_of_the_other_kind_needs_the_larger_margin() {
    assert_eq!(MODEL_FIT_MARGIN_OTHER_KIND, 0.003);
    // The reviewer's sequence: a model in use of the kind whose recall levels off, and a best fit of the other kind lower by 0.0024 (the gap measured between the kinds in sample) and then by 0.004.
    let incumbent = (0.526_692, LEVELS);
    assert_eq!(
        chosen_seed(&fits(&[(30, 0.526_692 - 0.0024, FALLING)]), Some(incumbent)),
        None
    );
    assert_eq!(
        chosen_seed(&fits(&[(30, 0.526_692 - 0.004, FALLING)]), Some(incumbent)),
        Some(30)
    );
    // Lower by 0.002 would replace it if it were of the same kind.
    assert_eq!(
        chosen_seed(&fits(&[(30, 0.526_692 - 0.002, LEVELS)]), Some(incumbent)),
        Some(30)
    );
}

#[test]
fn the_best_of_each_kind_is_judged_by_its_own_margin_and_the_lower_qualifying_one_wins() {
    let incumbent = Some((0.53, FALLING));
    // The best of all is of the other kind but within its margin; the best of the same kind is beyond its own.
    let best = fits(&[(1, 0.5275, LEVELS), (2, 0.5285, FALLING)]);
    assert_eq!(chosen_seed(&best, incumbent), Some(2));
    // Both qualify: the lower loss.
    let best = fits(&[(1, 0.52, LEVELS), (2, 0.5285, FALLING)]);
    assert_eq!(chosen_seed(&best, incumbent), Some(1));
    let best = fits(&[(1, 0.5265, LEVELS), (2, 0.526, FALLING)]);
    assert_eq!(chosen_seed(&best, incumbent), Some(2));
    // Both qualify with the same loss: the same kind as the model in use, the smaller change.
    let best = fits(&[(1, 0.52, LEVELS), (2, 0.52, FALLING)]);
    assert_eq!(chosen_seed(&best, incumbent), Some(2));
    // Neither qualifies.
    let best = fits(&[(1, 0.528, LEVELS), (2, 0.5295, FALLING)]);
    assert_eq!(chosen_seed(&best, incumbent), None);
}

#[test]
fn a_switch_of_kind_is_flagged_by_a_fit_and_shown_by_status() {
    // A model in use of the kind whose recall keeps falling (the research frozen file's); the fit to the trainable fixture, of the other kind, beats it by far.
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    std::fs::copy(research_frozen(), &scene.frozen).unwrap();
    let mut session = scene.session();
    let fitted = session.model_fit(&[1, 2], threads()).unwrap();
    assert!(fitted.adopted);
    let change = fitted.change.unwrap();
    assert!(change.flagged(), "{change:?}");
    assert!(change.kind_changed);
    assert_eq!(
        fitted.fingerprint_in_use.unwrap().unwrap().kind,
        ModelFitKind::RecallKeepsFalling
    );
    assert_eq!(fitted.fingerprint_fit.kind, ModelFitKind::RecallLevelsOff);
    let status = session.status().unwrap();
    let comparison = status.model.unwrap().replaced.unwrap().comparison.unwrap();
    assert_eq!(comparison.change, change);
    assert_eq!(
        comparison.fingerprint.kind,
        ModelFitKind::RecallKeepsFalling
    );
}

#[test]
fn a_fit_with_too_many_seeds_is_refused_before_fitting() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session();
    let seeds: Vec<u64> = (1..=shuhari_core::model::MODEL_FIT_SEEDS_MAX + 1).collect();
    assert!(matches!(
        error_user(session.model_fit(&seeds, threads())),
        ErrorUser::FitSeeds { .. }
    ));
}

#[test]
fn a_fit_with_no_model_in_use_is_adopted_without_comparison() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let fitted = session.model_fit(&[1], threads()).unwrap();
    assert!(fitted.adopted);
    assert!(fitted.incumbent.is_none() && fitted.fingerprint_in_use.is_none());
    assert!(fitted.change.is_none());
    assert_eq!(model_fit_of(&fitted.written.event).replaced, None);
    assert_eq!(
        model_fit_of(&fitted.written.event).seeds_tried,
        Some(vec![1])
    );
}

#[test]
fn the_status_of_the_model_carries_its_fingerprint() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let status = session.status().unwrap();
    let model = status.model.unwrap();
    let fingerprint = model.fingerprint.unwrap();
    let parameters = shuhari_core::model::Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
    let expected = shuhari_core::model_fingerprint::model_fingerprint(
        &parameters,
        status.settings.recall_threshold,
        &[],
        0,
    )
    .unwrap();
    assert_eq!(
        fingerprint.recall_after_two_passes,
        expected.recall_after_two_passes
    );
    assert_eq!(fingerprint.first_good_due, expected.first_good_due);
    assert_eq!(fingerprint.lapse_due, expected.lapse_due);
    // The review deck's eligible card with a history; the two new cards have none.
    assert_eq!(fingerprint.workload.cards, 1);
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
        error_user(session.model_fit(&model_fit_seeds(2).unwrap(), threads())),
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
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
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
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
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
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert!(matches!(
        error_user(session.model_fit(&[1], threads())),
        ErrorUser::FitNothing
    ));
}

#[test]
fn an_automatic_refit_never_replaces_a_model_whose_recall_keeps_falling_with_one_that_levels_off() {
    use ModelFitRequest::{Asked, Automatic};
    let falling = Some((0.53, FALLING));
    // A levelling-off fit better by more than the margin for another kind: asked for, it is adopted; automatic, the model in use is kept, for that reason.
    let best = fits(&[(1, 0.525, LEVELS), (2, 0.5295, FALLING)]);
    assert_eq!(choice(&best, falling, Asked), Ok(1));
    assert_eq!(
        choice(&best, falling, Automatic),
        Err(ModelFitKeptReason::AutomaticKindGuard)
    );
    // Both beat it: automatic adopts the one of the same kind, though the other is lower.
    let best = fits(&[(1, 0.52, LEVELS), (2, 0.528, FALLING)]);
    assert_eq!(choice(&best, falling, Asked), Ok(1));
    assert_eq!(choice(&best, falling, Automatic), Ok(2));
    // Neither beats it: kept by the margin, whichever asked.
    let best = fits(&[(1, 0.528, LEVELS), (2, 0.5295, FALLING)]);
    for request in [Asked, Automatic] {
        assert_eq!(
            choice(&best, falling, request),
            Err(ModelFitKeptReason::Margin)
        );
    }
    // The other way round is not guarded: a falling fit replaces a levelling-off model by the larger margin, automatic or not.
    let levels = Some((0.53, LEVELS));
    let best = fits(&[(1, 0.526, FALLING)]);
    for request in [Asked, Automatic] {
        assert_eq!(choice(&best, levels, request), Ok(1));
    }
}

/// The choice an automatic first fit makes, and the rule it records.
fn chosen_by(
    best: &ModelFitBest,
    incumbent: Option<ModelFitScore>,
    request: ModelFitRequest,
) -> Result<(u64, ModelFitChosen), ModelFitKeptReason> {
    match model_fit_choose(best, incumbent, request) {
        ModelFitChoice::Adopt { fit, chosen } => Ok((fit.seed, chosen)),
        ModelFitChoice::Keep(reason) => Err(reason),
    }
}

#[test]
fn an_automatic_first_fit_takes_the_lowest_loss_whose_recall_keeps_falling_and_a_fit_asked_for_the_lowest_loss()
 {
    use ModelFitChosen::{FirstKind, Loss};
    use ModelFitRequest::{Asked, Automatic};
    let defaults = |loss| ModelFitScore {
        loss,
        kind: FALLING,
        fitted: false,
    };
    let mixed = fits(&[(1, 0.52, LEVELS), (2, 0.53, FALLING), (3, 0.54, FALLING)]);
    // No model in use, or the defaults: automatic chooses by kind, asked by loss.
    assert_eq!(chosen_by(&mixed, None, Automatic), Ok((2, FirstKind)));
    assert_eq!(chosen_by(&mixed, None, Asked), Ok((1, Loss)));
    assert_eq!(
        chosen_by(&mixed, Some(defaults(0.6)), Automatic),
        Ok((2, FirstKind))
    );
    assert_eq!(chosen_by(&mixed, Some(defaults(0.6)), Asked), Ok((1, Loss)));
    // Over the defaults the fit chosen by kind must still beat them by its margin.
    assert_eq!(
        chosen_by(&mixed, Some(defaults(0.531)), Automatic),
        Err(ModelFitKeptReason::Margin)
    );
    // The lowest loss is of that kind already, or none trained to it: chosen by the loss.
    let falling_lowest = fits(&[(1, 0.52, FALLING), (2, 0.51, LEVELS), (3, 0.50, FALLING)]);
    assert_eq!(chosen_by(&falling_lowest, None, Automatic), Ok((3, Loss)));
    let levels_only = fits(&[(1, 0.52, LEVELS), (2, 0.51, LEVELS)]);
    assert_eq!(chosen_by(&levels_only, None, Automatic), Ok((2, Loss)));
    // A fitted model in use, a frozen file's included: the margins, never the first fit's rule.
    let fitted = Some(ModelFitScore {
        loss: 0.6,
        kind: LEVELS,
        fitted: true,
    });
    assert_eq!(chosen_by(&mixed, fitted, Automatic), Ok((1, Loss)));
}
