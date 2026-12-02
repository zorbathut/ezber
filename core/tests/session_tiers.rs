//! Cards not yet due in the session: one sitting offers every tier in order with no question asked, whatever the level says; what the records say of the efficiency estimate, and that they are worked out again.

mod support;

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use shuhari_core::efficiency::EfficiencyRecipe;
use shuhari_core::event::{EventRevealButton, EventSchedulerReason};
use shuhari_core::history::Grade;
use shuhari_core::indicator::{IndicatorLevel, IndicatorMinimum};
use shuhari_core::scheduler::SchedulerAsk;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::settings::SettingsChange;
use support::{AnkiFixture, SessionScene};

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

fn answer(session: &mut Session, grade: Grade) {
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, Vec::new())
        .unwrap();
    session
        .review_grade(grade, false, 3, 4, Vec::new())
        .unwrap();
}

/// Reviews, passing them, every card on offer for memory's sake (returning and due), stopping before any card not due.
fn clear_due(session: &mut Session) {
    loop {
        let outlook = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        let shuhari_core::scheduler::SchedulerChoice::Card(pick) = &outlook.decision.choice else {
            return;
        };
        if !pick.offer.reason().ready() {
            return;
        }
        let SessionNext::Presented(_) = session.review_next().unwrap() else {
            panic!("the card peeked at is put up")
        };
        answer(session, Grade::Good);
    }
}

/// The wide deck with the small table built and no new cards by themselves: every due card failed and its return passed, but for the first `passed` cards put up, passed at once (and so of the guessable kind); then a day later, the cards due by then reviewed. Returns the guessable cards.
fn scene_failed_and_returned(
    scene: &SessionScene,
    session: &mut Session,
    passed: usize,
) -> Vec<String> {
    session.efficiency_recipe_set(recipe_small());
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    session
        .efficiency_build(NonZeroUsize::new(4).unwrap())
        .unwrap();
    let mut guessable = Vec::new();
    for index in 0..41 {
        let SessionNext::Presented(card) = session.review_next().unwrap() else {
            panic!("a due card")
        };
        if index < passed {
            guessable.push(card.card_id.clone());
            answer(session, Grade::Good);
        } else {
            answer(session, Grade::Again);
        }
    }
    let start = scene.clock.peek();
    scene.clock.set(start + 11 * 60_000);
    clear_due(session);
    scene.clock.set(start + 24 * 3_600_000);
    clear_due(session);
    guessable
}

/// The wide deck with `extra_new` more new cards, every card answering alike, so that a card's history alone says whether it is of the guessable kind.
fn fixture_tiers(extra_new: i64) -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck_wide(40);
    for index in 0..extra_new {
        let note_id = 1_730_200_000_000 + index;
        fixture.notes.push(support::note_basic(
            note_id,
            &format!("yeni {index}"),
            &format!("new {index}"),
        ));
        fixture.cards.push(support::card_turkish(
            1_730_300_000_000 + index,
            note_id,
            Some(10 + index),
        ));
    }
    fixture.answers_alike("evet")
}

/// Reviews, passing them, every card the scheduler puts up for as long as it puts up a returning one (lapse returns, learners, confirmations, follow-ups), advancing the clock to each one's time.
fn clear_returning(scene: &SessionScene, session: &mut Session) {
    loop {
        let outlook = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        match &outlook.decision.choice {
            shuhari_core::scheduler::SchedulerChoice::Card(pick)
                if pick.offer.reason().tier()
                    == shuhari_core::scheduler::SchedulerTier::Returning =>
            {
                session.review_next().unwrap();
                answer(session, Grade::Good);
            }
            _ => {
                let survey = &outlook.decision.survey;
                let Some(at_ms) = survey.returning_next_at_ms() else {
                    return;
                };
                scene.clock.set(at_ms);
            }
        }
    }
}

/// The tiers' scene: the wide deck and eight more new cards, the small table built and no new cards by themselves; every learned card failed and its return passed, and six new cards asked for and passed at first sight (so of the guessable kind) through their first day. Thirty-six hours later, 20 cards are due, 21 not due with an estimate and the 6 guessable not due.
fn scene_tiers() -> (SessionScene, Session) {
    let scene = SessionScene::with_fixture(&fixture_tiers(8));
    let mut session = scene.session();
    session.efficiency_recipe_set(recipe_small());
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    session
        .efficiency_build(NonZeroUsize::new(4).unwrap())
        .unwrap();
    for _ in 0..41 {
        let SessionNext::Presented(_) = session.review_next().unwrap() else {
            panic!("a due card")
        };
        answer(&mut session, Grade::Again);
    }
    for _ in 0..6 {
        let SessionNext::Presented(_) = session.review_new().unwrap() else {
            panic!("a new card")
        };
        answer(&mut session, Grade::Good);
    }
    clear_returning(&scene, &mut session);
    scene.clock.advance(36 * 3_600_000);
    (scene, session)
}

#[test]
fn one_sitting_offers_every_tier_in_order_and_every_review_it_makes_is_saved_and_worked_out_again()
{
    use shuhari_core::scheduler::SchedulerTier;
    let (scene, mut session) = scene_tiers();
    let survey = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey;
    let count = |reason| survey.offered_count(reason);
    use shuhari_core::scheduler::SchedulerReason as Reason;
    assert_eq!(
        (
            count(Reason::Due),
            count(Reason::Early),
            count(Reason::EarlyGuessable)
        ),
        (20, 21, 6)
    );
    // New cards by themselves from here on, and the first due card failed, so that its return comes back during the sitting.
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(20.0),
            ..Default::default()
        })
        .unwrap();
    let mut picks: Vec<(EventSchedulerReason, IndicatorLevel)> = Vec::new();
    let mut stale = false;
    loop {
        let next = session.review_next().unwrap();
        let SessionNext::Presented(card) = next else {
            break;
        };
        let reason = card.scheduler.pick_reason.clone().unwrap();
        let first_due = reason == EventSchedulerReason::Due
            && !picks
                .iter()
                .any(|(reason, _)| *reason == EventSchedulerReason::Due);
        picks.push((reason.clone(), card.indicator.level));
        answer(
            &mut session,
            if first_due { Grade::Again } else { Grade::Good },
        );
        scene.clock.advance(8_000);
        // After the first guessable card, a change of re-show gap leaves the table stale: the rest of the cards not due have no estimate.
        if reason == EventSchedulerReason::EarlyGuessable && !stale {
            stale = true;
            session
                .settings_set(&SettingsChange {
                    reshow_gap_ms: Some(61_000),
                    ..Default::default()
                })
                .unwrap();
        }
    }
    let reasons: Vec<&EventSchedulerReason> = picks.iter().map(|(reason, _)| reason).collect();
    for reason in [
        EventSchedulerReason::LapseReturn,
        EventSchedulerReason::LearningConfirm,
        EventSchedulerReason::Due,
        EventSchedulerReason::New,
        EventSchedulerReason::Early,
        EventSchedulerReason::EarlyGuessable,
        EventSchedulerReason::EarlyUnestimated,
    ] {
        assert!(reasons.contains(&&reason), "{reason:?} in {reasons:?}");
    }
    // Returning cards come as their time comes; the other tiers follow one another in order.
    let tier =
        |reason: &EventSchedulerReason| shuhari_core::event::event_paced_tier(reason).unwrap();
    let others: Vec<usize> = reasons
        .iter()
        .map(|reason| tier(reason))
        .filter(|tier| *tier != 0)
        .collect();
    assert!(others.is_sorted(), "{reasons:?}");
    assert_eq!(
        picks
            .iter()
            .filter(|(reason, _)| *reason == EventSchedulerReason::EarlyGuessable)
            .count(),
        1
    );
    assert_eq!(
        picks
            .iter()
            .filter(|(reason, _)| *reason == EventSchedulerReason::EarlyUnestimated)
            .count(),
        5
    );
    // The level changed along the way, and no step asked anything.
    let levels: BTreeSet<Option<u8>> = picks.iter().map(|(_, level)| level.number()).collect();
    assert!(levels.len() > 1, "{levels:?}");
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    let events = session.store().events().unwrap();
    let reviews = events
        .iter()
        .filter(|event| {
            event.kind
                == <shuhari_core::event::EventReview as shuhari_core::event::EventPayload>::KIND
        })
        .count();
    let sitting = picks.len();
    drop(session);
    let checked = support::records_rebuilt_check(
        &scene.scene.data,
        &events,
        Some(recipe_small()),
        &mut Default::default(),
    );
    assert_eq!(checked.len(), reviews);
    use shuhari_core::session::SessionRecordEfficiency;
    let last: Vec<&SessionRecordEfficiency> = checked[checked.len() - sitting..]
        .iter()
        .map(|checked| &checked.efficiency)
        .collect();
    assert!(last.contains(&&SessionRecordEfficiency::Same));
    assert!(last.contains(&&SessionRecordEfficiency::NotEstimated));
    let _ = SchedulerTier::Returning;
}

#[test]
fn a_record_naming_another_table_says_its_efficiencies_cannot_be_checked() {
    use shuhari_core::session::{SessionRecordEfficiency, session_record_efficiency};
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = scene.session();
    scene_failed_and_returned(&scene, &mut session, 0);
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a card")
    };
    let mut record = card.scheduler.clone();
    let status = session.efficiency_status().unwrap();
    assert_eq!(
        session_record_efficiency(&record, &status).unwrap(),
        SessionRecordEfficiency::Same
    );
    let digest = record
        .efficiency
        .as_ref()
        .unwrap()
        .table_key_sha256
        .clone()
        .unwrap();
    assert_eq!(digest, status.key.digest().unwrap());
    record.efficiency.as_mut().unwrap().table_key_sha256 = Some("0".repeat(64));
    assert_eq!(
        session_record_efficiency(&record, &status).unwrap(),
        SessionRecordEfficiency::Other {
            recorded: "0".repeat(64),
            here: digest
        }
    );
    record.efficiency = None;
    assert_eq!(
        session_record_efficiency(&record, &status).unwrap(),
        SessionRecordEfficiency::NotEstimated
    );
}

/// A real record of an early pick, with two early candidates or more.
fn early_record() -> shuhari_core::event::EventSchedulerRecord {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = scene.session();
    scene_failed_and_returned(&scene, &mut session, 0);
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("an early card")
    };
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::Early)
    );
    card.scheduler
}

#[test]
fn an_early_pick_s_record_states_its_estimate_and_the_writer_refuses_one_that_does_not() {
    use shuhari_core::event::{EventIndicatorLevel, EventSchedulerRecord, event_write_check};
    let record = early_record();
    assert_eq!(event_write_check(&record), Ok(()));
    let early_candidates = record
        .candidates
        .iter()
        .filter(|candidate| candidate.reason == Some(EventSchedulerReason::Early))
        .count();
    assert!(early_candidates >= 2, "{early_candidates}");
    let efficiency = record.efficiency.clone().unwrap();
    assert_eq!(efficiency.table_key_sha256.as_ref().unwrap().len(), 64);
    type Change = Box<dyn Fn(&mut EventSchedulerRecord)>;
    let refused: Vec<(&str, Change)> = vec![
        ("no estimate", Box::new(|record| record.efficiency = None)),
        (
            "no card efficiency",
            Box::new(|record| record.efficiency.as_mut().unwrap().card = None),
        ),
        (
            "a digest that is not one",
            Box::new(|record| {
                record.efficiency.as_mut().unwrap().table_key_sha256 = Some("ABC".to_string())
            }),
        ),
        (
            "no reference",
            Box::new(|record| record.efficiency.as_mut().unwrap().reference = None),
        ),
        (
            "a reference of 0",
            Box::new(|record| record.efficiency.as_mut().unwrap().reference = Some(0.0)),
        ),
        (
            "an unknown reference kind",
            Box::new(|record| {
                record.efficiency.as_mut().unwrap().reference_kind = Some(
                    shuhari_core::event::EventEfficiencyReference::Other("guessed".to_string()),
                )
            }),
        ),
        (
            "the user's request",
            Box::new(|record| record.user_override = true),
        ),
        (
            "no early count",
            Box::new(|record| record.offered_counts.as_mut().unwrap().early = None),
        ),
        (
            "an early candidate without its efficiency",
            Box::new(|record| {
                let candidate = record
                    .candidates
                    .iter_mut()
                    .rfind(|candidate| candidate.reason == Some(EventSchedulerReason::Early))
                    .unwrap();
                candidate.efficiency = None;
            }),
        ),
        (
            "early candidates out of order",
            Box::new(|record| {
                let candidate = record
                    .candidates
                    .iter_mut()
                    .rfind(|candidate| candidate.reason == Some(EventSchedulerReason::Early))
                    .unwrap();
                candidate.efficiency = Some(1e9);
            }),
        ),
        (
            "a due candidate with an efficiency",
            Box::new(|record| {
                record
                    .candidates
                    .push(shuhari_core::event::EventSchedulerCandidate {
                        card_id: "anki:1".to_string(),
                        predicted_recall: Some(0.5),
                        reason: Some(EventSchedulerReason::Due),
                        efficiency: Some(1.0),
                        extra: Default::default(),
                    })
            }),
        ),
        (
            "the indicator without its early minutes",
            Box::new(|record| record.indicator.as_mut().unwrap().early_low_minutes = None),
        ),
        (
            "the indicator's own efficiency not the record's",
            Box::new(|record| record.indicator.as_mut().unwrap().efficiency = Some(-1.0)),
        ),
        (
            "below good with the efficiency estimated",
            Box::new(|record| {
                record.indicator.as_mut().unwrap().level = Some(EventIndicatorLevel::BelowGood)
            }),
        ),
    ];
    for (what, change) in refused {
        let mut changed = record.clone();
        change(&mut changed);
        assert!(event_write_check(&changed).is_err(), "{what}: {changed:?}");
    }
    // A level below good stated with no estimate is refused; the early minutes without one too.
    let mut unestimated = record.clone();
    unestimated.efficiency = None;
    unestimated.pick_reason = Some(EventSchedulerReason::Due);
    let indicator = unestimated.indicator.as_mut().unwrap();
    indicator.level = Some(EventIndicatorLevel::Stop);
    assert!(event_write_check(&unestimated).is_err());
}

#[test]
fn an_early_record_round_trips_and_words_and_fields_of_a_later_version_load() {
    use shuhari_core::event::{
        EventEfficiencyReference, EventSchedulerRecord, event_payload_parse, event_payload_write,
        event_write_check,
    };
    let record = early_record();
    let text = event_payload_write(&record).unwrap();
    let parsed: EventSchedulerRecord = event_payload_parse(&text).unwrap();
    assert_eq!(parsed, record, "every new field reads back exactly");
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["efficiency"]["probe"] = serde_json::json!({"later": true});
    json["efficiency"]["reference_kind"] = serde_json::json!("collection-trimmed");
    json["pick_reason"] = serde_json::json!("sooner");
    json["indicator"]["level"] = serde_json::json!("nap-time");
    json["offered_counts"]["sooner"] = serde_json::json!(3);
    let later = json.to_string();
    let parsed: EventSchedulerRecord = event_payload_parse(&later).unwrap();
    let efficiency = parsed.efficiency.as_ref().unwrap();
    assert_eq!(efficiency.extra.get("probe"), Some(r#"{"later":true}"#));
    assert_eq!(
        efficiency.reference_kind,
        Some(EventEfficiencyReference::Other(
            "collection-trimmed".to_string()
        ))
    );
    assert_eq!(
        parsed.pick_reason,
        Some(EventSchedulerReason::Other("sooner".to_string()))
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&event_payload_write(&parsed).unwrap()).unwrap(),
        json,
        "written back unchanged"
    );
    assert!(
        event_write_check(&parsed).is_err(),
        "our writer writes none of them"
    );
}

#[test]
fn a_record_states_which_study_its_intake_counted_and_one_without_or_with_a_later_word_loads() {
    use shuhari_core::event::{
        EventSchedulerIntakeStudy, EventSchedulerRecord, event_payload_parse, event_payload_write,
        event_write_check,
    };
    use shuhari_core::session::session_record_study_counted;
    use shuhari_core::study::StudyCounted;
    let record = early_record();
    assert_eq!(
        record.intake_study,
        Some(EventSchedulerIntakeStudy::ExceptEarly)
    );
    assert_eq!(
        session_record_study_counted(&record),
        Ok(StudyCounted::ExceptEarly)
    );
    let text = event_payload_write(&record).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["intake_study"], "except-early");
    // Written before the field existed: every showing counted.
    json.as_object_mut().unwrap().remove("intake_study");
    let before: EventSchedulerRecord = event_payload_parse(&json.to_string()).unwrap();
    assert_eq!(before.intake_study, None);
    assert_eq!(session_record_study_counted(&before), Ok(StudyCounted::All));
    assert!(
        event_write_check(&before).is_err(),
        "our writer states the rule in every paced record"
    );
    // Stated as every showing, as the session writes under the earlier rule.
    json["intake_study"] = serde_json::json!("all");
    let all: EventSchedulerRecord = event_payload_parse(&json.to_string()).unwrap();
    assert_eq!(all.intake_study, Some(EventSchedulerIntakeStudy::All));
    assert_eq!(session_record_study_counted(&all), Ok(StudyCounted::All));
    assert_eq!(event_write_check(&all), Ok(()));
    // A later version's rule loads and is written back unchanged, but cannot be worked out again here, and our writer writes none.
    json["intake_study"] = serde_json::json!("except-weekends");
    let later: EventSchedulerRecord = event_payload_parse(&json.to_string()).unwrap();
    assert_eq!(
        later.intake_study,
        Some(EventSchedulerIntakeStudy::Other(
            "except-weekends".to_string()
        ))
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&event_payload_write(&later).unwrap()).unwrap(),
        json
    );
    assert!(session_record_study_counted(&later).is_err());
    assert!(event_write_check(&later).is_err());
}
