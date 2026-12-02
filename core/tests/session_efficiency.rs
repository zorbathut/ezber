//! The efficiency table in the session: absent until built, kept in the index, stale after a change of model or settings, built again after the index is deleted; what the indicator estimates from it; and the reference rate a small collection takes from its grid, with what the log records of it.

mod support;

use std::num::NonZeroUsize;

use shuhari_core::efficiency::{
    EfficiencyEntry, EfficiencyKeyPart, EfficiencyNotReady, EfficiencyRecipe,
    EfficiencyReferenceNone, EfficiencyStatus, EfficiencyTable, EfficiencyUnsupported,
};
use shuhari_core::event::{EventBody, EventIndicatorReference, EventRevealButton};
use shuhari_core::history::Grade;
use shuhari_core::indicator::{
    Indicator, IndicatorEfficiency, IndicatorEfficient, IndicatorMinimum, IndicatorReference,
    IndicatorReferenceKind,
};
use shuhari_core::model::{MODEL_DEFAULT_PARAMETERS, Model, ModelState};
use shuhari_core::scheduler::{SCHEDULER_AHEAD_RECALL_MAX, SchedulerAsk};
use shuhari_core::session::{Session, SessionEfficiencyStored, SessionNext};
use shuhari_core::settings::SettingsChange;
use shuhari_core::{Error, ErrorUser};
use support::{AnkiFixture, SessionScene};

/// A recipe small enough for a debug build.
fn recipe_small() -> EfficiencyRecipe {
    EfficiencyRecipe {
        deck_cards: 40,
        deck_days: 30,
        deck_new_per_day: 10,
        deck_new_days: 4,
        deck_seed: 777,
        sample_days: vec![1, 5, 12, 29],
        cell_states_max: 2,
        cell_draw_seed: 6,
        cell_draw_share: 0.5,
        replicates: 2,
        replicate_seed: 11,
        horizon_days: 40,
    }
}

fn threads() -> NonZeroUsize {
    NonZeroUsize::new(4).unwrap()
}

/// The scene's session, looking for tables of the small recipe.
fn session_small(scene: &SessionScene) -> Session {
    let mut session = scene.session();
    session.efficiency_recipe_set(recipe_small());
    session
}

fn indicator_now(session: &mut Session) -> Indicator {
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap()
}

fn efficient(indicator: &Indicator) -> &IndicatorEfficient {
    match &indicator.efficiency {
        IndicatorEfficiency::Ready(efficient) => efficient,
        other => panic!("no estimate: {other:?}"),
    }
}

fn reference_kind(indicator: &Indicator) -> IndicatorReferenceKind {
    match indicator.reference {
        IndicatorReference::Known { kind, .. } => kind,
        IndicatorReference::Unknown { cards, why, .. } => {
            panic!("no reference rate over {cards}: {why:?}")
        }
    }
}

/// Puts up the scheduler's pick and answers it with `grade`; returns its card id.
fn review(session: &mut Session, grade: Grade) -> String {
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a card is on offer")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, Vec::new())
        .unwrap();
    session
        .review_grade(grade, false, 3, 4, Vec::new())
        .unwrap();
    card.card_id
}

/// When a card's predicted recall falls below `threshold`, by the default model the scene runs.
fn falls_below_ms(session: &mut Session, card_id: &str, threshold: f32) -> i64 {
    let card = shuhari_core::event::card_id_anki_parse(card_id).unwrap();
    let memory = session.predict(card).unwrap().memory.unwrap();
    let state = ModelState::new(memory.stability, memory.difficulty, memory.stability_fast);
    Model::new(&MODEL_DEFAULT_PARAMETERS)
        .unwrap()
        .crossing_time(&state, threshold)
        .moment_ms(memory.last_review_ms)
        .unwrap()
}

#[test]
fn efficiency_is_estimating_until_the_table_for_the_model_and_settings_in_use_is_built() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    assert_eq!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Absent)
    );
    assert_eq!(
        session.status().unwrap().efficiency.unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Absent)
    );
    let before = indicator_now(&mut session);
    assert_eq!(
        before.efficiency,
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Absent)
    );
    // 41 cards past their first day: the collection's own reference, as without a table.
    assert!(matches!(
        before.reference,
        IndicatorReference::Known {
            cards: 41,
            kind: IndicatorReferenceKind::Collection,
            ..
        }
    ));
    let built = session.efficiency_build(threads()).unwrap();
    let EfficiencyStatus::Ready { states } = built.status else {
        panic!("{:?}", built.status)
    };
    assert!(states > 0);
    assert_eq!(session.efficiency_status().unwrap(), built);
    assert_eq!(session.status().unwrap().efficiency.unwrap(), built);
    let after = indicator_now(&mut session);
    assert_eq!(efficient(&after).grid_states, states);
    // 41 cards with a memory, fewer than 50: the reference minute is the grid's.
    assert_eq!(
        minute_of(&after),
        (
            IndicatorReferenceKind::ModelGrid {
                collection_cards: 41
            },
            states
        )
    );
    assert_eq!(
        after.amounts.memory_saving_minutes,
        before.amounts.memory_saving_minutes
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // Another threshold: the table is stale, and nothing is estimated; the old table is kept, so going back makes it ready again.
    let threshold = |session: &mut Session, value: f32| {
        session
            .settings_set(&SettingsChange {
                recall_threshold: Some(value),
                ..Default::default()
            })
            .unwrap();
    };
    threshold(&mut session, 0.9);
    assert_eq!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Stale {
            changes: vec![EfficiencyKeyPart::RecallThreshold]
        })
    );
    assert!(matches!(
        indicator_now(&mut session).efficiency,
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Stale { .. })
    ));
    threshold(&mut session, 0.85);
    assert_eq!(session.efficiency_status().unwrap(), built);
    // Another re-show gap, and another model.
    session
        .settings_set(&SettingsChange {
            reshow_gap_ms: Some(90_000),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Stale { .. })
    ));
    session
        .settings_set(&SettingsChange {
            reshow_gap_ms: Some(60_000),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(session.efficiency_status().unwrap(), built);
    session.model_default().unwrap();
    assert_eq!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Stale {
            changes: vec![EfficiencyKeyPart::ModelFit]
        })
    );
    assert!(matches!(
        indicator_now(&mut session).efficiency,
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Stale { .. })
    ));
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn a_small_collection_takes_its_reference_rate_from_the_grid_and_the_log_says_so() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    session.efficiency_build(threads()).unwrap();
    let indicator = indicator_now(&mut session);
    assert_eq!(
        reference_kind(&indicator),
        IndicatorReferenceKind::ModelGrid {
            collection_cards: 41
        }
    );
    let IndicatorReference::Known { u_ref, cards, .. } = indicator.reference else {
        panic!("known")
    };
    assert_eq!(cards, efficient(&indicator).grid_states);
    review(&mut session, Grade::Good);
    let events = session.store().events().unwrap();
    let EventBody::Review(written) = events.last().unwrap().body().unwrap() else {
        panic!("a review")
    };
    let record = written.scheduler.indicator.unwrap();
    assert_eq!(
        record.u_ref_kind,
        Some(EventIndicatorReference::ModelGridMedian)
    );
    assert_eq!(record.u_ref, Some(u_ref));
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // Enough cards of its own, and the collection's median stands.
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(60));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    session.efficiency_build(threads()).unwrap();
    let indicator = indicator_now(&mut session);
    assert_eq!(
        reference_kind(&indicator),
        IndicatorReferenceKind::Collection
    );
    assert!(matches!(
        indicator.efficiency,
        IndicatorEfficiency::Ready(_)
    ));
}

#[test]
fn only_cards_not_due_out_of_their_gap_and_below_the_ahead_limit_are_estimated() {
    // Every card answering alike, so that a card's history alone says whether it is of the guessable kind.
    let scene =
        SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40).answers_alike("evet"));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    session.efficiency_build(threads()).unwrap();
    let estimated = |session: &mut Session, card_id: &str| {
        let indicator = indicator_now(session);
        efficient(&indicator)
            .cards
            .iter()
            .find(|card| card.card_id == card_id)
            .cloned()
    };
    // Every card is due: none is estimated, every one has its rate.
    let indicator = indicator_now(&mut session);
    assert!(efficient(&indicator).cards.is_empty());
    assert_eq!(indicator.due.len(), 41);
    // Passed on a later day than its first showing, never failed: of the guessable kind.
    let passed = review(&mut session, Grade::Good);
    // Failed on a later day, then passed at its return.
    let failed = review(&mut session, Grade::Again);
    // Just reviewed: inside its re-show gap.
    assert_eq!(estimated(&mut session, &passed), None);
    let start_ms = scene.clock.peek();
    scene.clock.set(start_ms + 11 * 60_000);
    assert_eq!(review(&mut session, Grade::Good), failed);
    for (card_id, guessable) in [(passed.as_str(), true), (failed.as_str(), false)] {
        let below_limit_ms = falls_below_ms(&mut session, card_id, SCHEDULER_AHEAD_RECALL_MAX);
        let due_ms = falls_below_ms(&mut session, card_id, 0.85);
        assert!(due_ms > below_limit_ms, "{card_id}");
        let gap_end_ms = scene.clock.peek() + 60_000;
        // Out of its gap but near-certain: no estimate.
        assert!(below_limit_ms > gap_end_ms, "{card_id}");
        scene.clock.set(below_limit_ms - 1);
        assert_eq!(
            estimated(&mut session, card_id),
            None,
            "{card_id} near-certain"
        );
        scene.clock.set(below_limit_ms);
        let card =
            estimated(&mut session, card_id).unwrap_or_else(|| panic!("{card_id} estimated"));
        assert!(card.efficiency.is_some() && card.minutes > 0.0, "{card:?}");
        assert!(
            card.predicted_recall < SCHEDULER_AHEAD_RECALL_MAX && card.predicted_recall >= 0.85
        );
        assert_eq!(card.guessable, guessable, "{card_id}");
        // Due: no estimate, a rate.
        scene.clock.set(due_ms);
        assert_eq!(estimated(&mut session, card_id), None, "{card_id} due");
        assert!(indicator_now(&mut session).due_of(card_id).is_some());
        scene.clock.set(gap_end_ms);
    }
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn deleting_the_index_costs_only_building_the_table_again() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = session_small(&scene);
    let built = session.efficiency_build(threads()).unwrap();
    let stored = session
        .store()
        .index()
        .unwrap()
        .efficiency_table_read()
        .unwrap()
        .unwrap();
    drop(session);
    std::fs::remove_file(scene.scene.data.join("index.db")).unwrap();
    let mut session = scene.session_bare();
    session.efficiency_recipe_set(recipe_small());
    assert_eq!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Absent)
    );
    assert!(matches!(
        indicator_now(&mut session).efficiency,
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Absent)
    ));
    assert_eq!(
        session
            .efficiency_build(NonZeroUsize::new(1).unwrap())
            .unwrap(),
        built
    );
    assert_eq!(
        session
            .store()
            .index()
            .unwrap()
            .efficiency_table_read()
            .unwrap()
            .unwrap(),
        stored
    );
}

#[test]
fn a_damaged_table_in_the_index_leaves_efficiency_unknown_and_says_why() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = session_small(&scene);
    session.efficiency_build(threads()).unwrap();
    let mut stored = session
        .store()
        .index()
        .unwrap()
        .efficiency_table_read()
        .unwrap()
        .unwrap();
    stored.entries = "[{\"damaged\": true}]".to_string();
    session
        .store()
        .index()
        .unwrap()
        .efficiency_table_write(&stored)
        .unwrap();
    // A fresh session reads the index again.
    drop(session);
    let mut session = scene.session_bare();
    session.efficiency_recipe_set(recipe_small());
    assert!(matches!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Unreadable { .. })
    ));
    assert!(matches!(
        indicator_now(&mut session).efficiency,
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Unreadable { .. })
    ));
}

#[test]
fn a_refit_that_replaces_the_model_leaves_the_table_stale() {
    // The model in use is the research frozen file's, which the fit to the trainable fixture beats by far: the fit is adopted.
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../research/frozen/owner-2026-11-10.json"),
        &scene.frozen,
    )
    .unwrap();
    let mut session = session_small(&scene);
    let built = session.efficiency_build(threads()).unwrap();
    let fitted = session
        .model_fit(&[1], NonZeroUsize::new(1).unwrap())
        .unwrap();
    assert!(fitted.adopted);
    assert_ne!(fitted.written.event.event_id, built.key.model_fit_event_id);
    assert_eq!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(EfficiencyNotReady::Stale {
            changes: vec![EfficiencyKeyPart::ModelFit]
        })
    );
}

#[test]
fn a_table_built_for_settings_no_longer_in_use_is_not_kept() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = session_small(&scene);
    let old = session.efficiency_job().unwrap();
    session
        .settings_set(&SettingsChange {
            recall_threshold: Some(0.9),
            ..Default::default()
        })
        .unwrap();
    let built = session.efficiency_build(threads()).unwrap();
    assert!(matches!(built.status, EfficiencyStatus::Ready { .. }));
    // The job taken at 0.85 finishes after the threshold changed: its table is out of date and is not kept.
    let table = old.run(threads(), &|| {}).unwrap();
    assert_eq!(
        session.efficiency_store(&table).unwrap(),
        SessionEfficiencyStored::OutOfDate
    );
    assert_eq!(session.efficiency_status().unwrap(), built);
    // A job taken now is kept.
    let job = session.efficiency_job().unwrap();
    let table = job.run(threads(), &|| {}).unwrap();
    assert_eq!(
        session.efficiency_store(&table).unwrap(),
        SessionEfficiencyStored::Kept
    );
    assert_eq!(session.efficiency_status().unwrap(), built);
}

#[test]
fn above_the_table_s_range_of_thresholds_there_is_no_estimate_and_no_build() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = session_small(&scene);
    session.efficiency_build(threads()).unwrap();
    session
        .settings_set(&SettingsChange {
            recall_threshold: Some(0.99),
            ..Default::default()
        })
        .unwrap();
    let unsupported = EfficiencyNotReady::Unsupported {
        reason: EfficiencyUnsupported::RecallThreshold { threshold: 0.99 },
    };
    assert_eq!(
        session.efficiency_status().unwrap().status,
        EfficiencyStatus::NotReady(unsupported.clone())
    );
    assert_eq!(
        session.status().unwrap().efficiency.unwrap().status,
        EfficiencyStatus::NotReady(unsupported.clone())
    );
    assert_eq!(
        indicator_now(&mut session).efficiency,
        IndicatorEfficiency::NotReady(unsupported)
    );
    for refused in [
        session.efficiency_build(threads()).map(|_| ()),
        session.efficiency_job().map(|_| ()),
    ] {
        assert!(matches!(
            refused,
            Err(Error::User(ErrorUser::EfficiencyUnsupported { .. }))
        ));
    }
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn a_table_whose_reference_minute_is_not_positive_leaves_efficiency_unreferenced() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(60));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    // A table for the key in use whose knowledge falls as review rises.
    let key = session.efficiency_status().unwrap().key;
    let losing = EfficiencyTable::new(
        key,
        vec![EfficiencyEntry {
            state: ModelState::new(5.0, 5.0, 5.0),
            knowledge: std::array::from_fn(|i| 100.0 - i as f64),
            minutes: std::array::from_fn(|i| i as f64),
        }],
    )
    .unwrap();
    assert_eq!(
        session.efficiency_store(&losing).unwrap(),
        SessionEfficiencyStored::Kept
    );
    let indicator = indicator_now(&mut session);
    assert!(
        matches!(
            indicator.efficiency,
            IndicatorEfficiency::Unreferenced {
                grid_states: 1,
                kind: IndicatorReferenceKind::Collection,
                reason: EfficiencyReferenceNone::NotPositive { states: 61, .. },
            }
        ),
        "{:?}",
        indicator.efficiency
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

/// The cards with a memory the reference minute is taken over, when it is the collection's.
fn minute_of(indicator: &Indicator) -> (IndicatorReferenceKind, usize) {
    let efficient = efficient(indicator);
    (efficient.reference_kind, efficient.reference.states)
}

#[test]
fn under_fifty_cards_both_references_are_the_grid_s_and_at_fifty_the_collection_s() {
    // 49 cards past their first day, each with a memory, and new cards.
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(48));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    let built = session.efficiency_build(threads()).unwrap();
    let EfficiencyStatus::Ready { states } = built.status else {
        panic!("{:?}", built.status)
    };
    let indicator = indicator_now(&mut session);
    let grid = IndicatorReferenceKind::ModelGrid {
        collection_cards: 49,
    };
    assert_eq!(reference_kind(&indicator), grid);
    assert_eq!(minute_of(&indicator), (grid, states));
    // A new card shown: 50 cards with a memory, so the reference minute is the collection's; the reference rate still counts 49 past their first day.
    let SessionNext::Presented(_) = session.review_new().unwrap() else {
        panic!("a new card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, Vec::new())
        .unwrap();
    session
        .review_grade(Grade::Again, false, 3, 4, Vec::new())
        .unwrap();
    let indicator = indicator_now(&mut session);
    assert_eq!(reference_kind(&indicator), grid);
    assert_eq!(
        minute_of(&indicator),
        (IndicatorReferenceKind::Collection, 50)
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // 50 past their first day: the reference rate is the collection's too.
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(49));
    let mut session = session_small(&scene);
    scene.clock.step_set(0);
    session.efficiency_build(threads()).unwrap();
    let indicator = indicator_now(&mut session);
    assert_eq!(
        reference_kind(&indicator),
        IndicatorReferenceKind::Collection
    );
    assert_eq!(
        minute_of(&indicator),
        (IndicatorReferenceKind::Collection, 50)
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

/// A recipe whose grid has too few states that come due for a reference rate.
fn recipe_tiny() -> EfficiencyRecipe {
    EfficiencyRecipe {
        deck_cards: 10,
        deck_days: 10,
        deck_new_per_day: 5,
        deck_new_days: 2,
        sample_days: vec![9],
        cell_states_max: 1,
        ..recipe_small()
    }
}

#[test]
fn a_grid_too_small_for_a_reference_rate_leaves_the_collection_s_own() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = scene.session();
    session.efficiency_recipe_set(recipe_tiny());
    scene.clock.step_set(0);
    let built = session.efficiency_build(threads()).unwrap();
    let EfficiencyStatus::Ready { states } = built.status else {
        panic!("{:?}", built.status)
    };
    assert!(states < 30, "{states}");
    let indicator = indicator_now(&mut session);
    assert!(
        matches!(
            indicator.reference,
            IndicatorReference::Known {
                cards: 41,
                kind: IndicatorReferenceKind::Collection,
                ..
            }
        ),
        "{:?}",
        indicator.reference
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}
