//! The guessable kind in the session: which cards not yet due the scheduler offers after the rest and the indicator leaves out, by their history and by how their answer stands in their deck; what each record says of the rule, and that a record is worked out again under its own rule and the import in force at its decision, whatever a later import changes.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use shuhari_core::efficiency::EfficiencyRecipe;
use shuhari_core::event::{EventRevealButton, EventSchedulerGuessable, EventSchedulerReason};
use shuhari_core::guessable::GuessableRule;
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::{SchedulerAsk, SchedulerOffer, SchedulerReason, SchedulerSurvey};
use shuhari_core::session::{Session, SessionNext, session_record_guessable_rule};
use shuhari_core::settings::SettingsChange;
use support::{
    AnkiFixture, GUESSABLE_ALIKE as ALIKE, SessionScene, WIDE_CARD_FIRST, guessable_alike_fixture,
    wide_note_of,
};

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

fn card_alike(index: i64) -> String {
    shuhari_core::event::card_id_anki(WIDE_CARD_FIRST + index)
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

fn survey(session: &mut Session) -> SchedulerSurvey {
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
}

/// The reason each card not yet due with an estimate is on offer for, by card id.
fn early_reasons(survey: &SchedulerSurvey) -> Vec<(String, SchedulerReason)> {
    survey
        .offered
        .iter()
        .filter(|offered| {
            matches!(
                offered.offer,
                SchedulerOffer::Early { .. } | SchedulerOffer::EarlyGuessable { .. }
            )
        })
        .map(|offered| (offered.card_id.clone(), offered.offer.reason()))
        .collect()
}

/// The scene: `fixture` with the small table built and no new cards by themselves; every card due passed; then, hours at a time, on until at least ten cards not yet due are on offer with an estimate.
fn scene_early(fixture: &AnkiFixture) -> (SessionScene, Session) {
    let scene = SessionScene::with_fixture(fixture);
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
    while let SessionNext::Presented(_) = session.review_next().unwrap() {
        answer(&mut session, Grade::Good);
    }
    for _ in 0..400 {
        if early_reasons(&survey(&mut session)).len() >= 10 {
            return (scene, session);
        }
        scene.clock.advance(6 * 3_600_000);
    }
    panic!("no cards not yet due came on offer");
}

#[test]
fn a_card_passed_on_first_sight_is_of_the_guessable_kind_only_when_its_answer_is_common_in_its_deck()
 {
    let (_scene, mut session) = scene_early(&guessable_alike_fixture());
    let alike: BTreeSet<String> = (0..ALIKE).map(card_alike).collect();
    let survey_new = survey(&mut session);
    let reasons = early_reasons(&survey_new);
    // Every one passed on first sight and never failed: the answer alone decides.
    for (card_id, reason) in &reasons {
        let expected = if alike.contains(card_id) {
            SchedulerReason::EarlyGuessable
        } else {
            SchedulerReason::Early
        };
        assert_eq!(*reason, expected, "{card_id}");
    }
    let released = reasons
        .iter()
        .filter(|(_, reason)| *reason == SchedulerReason::Early)
        .count();
    let flagged = reasons.len() - released;
    assert!(released > 0 && flagged > 0, "{reasons:?}");
    // The indicator reads the same flag: the released cards count in its bands, the flagged ones only among those left out. The low cut-off at the lowest efficiency on offer, so that every card counts somewhere.
    let lowest = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap()
        .efficient()
        .unwrap()
        .cards
        .iter()
        .filter_map(|card| card.efficiency)
        .fold(f64::INFINITY, f64::min)
        .max(1e-6);
    session
        .settings_set(&SettingsChange {
            efficiency_low: Some(lowest),
            efficiency_fair: Some(lowest * 1e3),
            efficiency_good: Some(lowest * 1e6),
            ..Default::default()
        })
        .unwrap();
    let indicator = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    let efficient = indicator.efficient().unwrap();
    for card in &efficient.cards {
        assert_eq!(card.guessable, alike.contains(&card.card_id), "{card:?}");
    }
    let settings = session.settings().unwrap();
    let at_low = |guessable: bool| {
        efficient
            .cards
            .iter()
            .filter(|card| {
                card.guessable == guessable
                    && card
                        .efficiency
                        .is_some_and(|efficiency| efficiency >= settings.efficiency_low)
            })
            .count()
    };
    let early = indicator.amounts.early.unwrap();
    assert_eq!(early.low.cards, at_low(false));
    assert_eq!(early.guessable.cards, at_low(true));
    assert!(
        early.low.cards > 0 && early.guessable.cards > 0,
        "{early:?}"
    );
    // So they count toward the level: with a minimum the due work reaches only with them, the level is one they make.
    session
        .settings_set(&SettingsChange {
            amount_min_minutes: Some(
                indicator.amounts.memory_saving_minutes + early.low.minutes / 2.0,
            ),
            ..Default::default()
        })
        .unwrap();
    let level = |session: &mut Session| {
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .indicator
            .unwrap()
            .level
    };
    let level_new = level(&mut session);
    assert_eq!(
        level_new,
        shuhari_core::indicator::IndicatorLevel::TimeToBurn
    );
    // The scheduler offers the released ones first, as early, and puts the first of them up.
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a card not yet due")
    };
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::Early)
    );
    assert!(!alike.contains(&card.card_id));
    session.review_abandon(None, Vec::new()).unwrap();
    // Under the rule before, every one of them is of the guessable kind, and none counts.
    session.guessable_rule_set(GuessableRule::FirstSight);
    let survey_old = survey(&mut session);
    let old = early_reasons(&survey_old);
    assert_eq!(old.len(), reasons.len());
    assert!(
        old.iter()
            .all(|(_, reason)| *reason == SchedulerReason::EarlyGuessable),
        "{old:?}"
    );
    let early = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap()
        .amounts
        .early
        .unwrap();
    assert_eq!(early.low.cards, 0);
    let level_old = level(&mut session);
    assert!(
        level_old.number() < level_new.number(),
        "{level_old:?} under the rule before, {level_new:?} under the answer rule"
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn a_card_whose_answer_is_its_own_is_never_of_the_guessable_kind() {
    // Every wide card answering its own way: no answer is common, so the cards passed on first sight are all early.
    let (_scene, mut session) = scene_early(&AnkiFixture::review_deck_wide(40));
    let reasons = early_reasons(&survey(&mut session));
    assert!(
        reasons
            .iter()
            .all(|(_, reason)| *reason == SchedulerReason::Early),
        "{reasons:?}"
    );
}

#[test]
fn a_record_states_the_rule_of_the_guessable_kind_and_one_without_or_with_a_later_word_loads() {
    use shuhari_core::event::{
        EventSchedulerRecord, event_payload_parse, event_payload_write, event_write_check,
    };
    let (_scene, mut session) = scene_early(&guessable_alike_fixture());
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a card not yet due")
    };
    let record = card.scheduler.clone();
    assert_eq!(
        record.guessable,
        Some(EventSchedulerGuessable::FirstSightCommonAnswer)
    );
    assert_eq!(
        session_record_guessable_rule(&record),
        Ok(GuessableRule::FirstSightCommonAnswer)
    );
    assert_eq!(event_write_check(&record), Ok(()));
    let text = event_payload_write(&record).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["guessable"], "first-sight-common-answer");
    // Written before the field existed: passed on first sight alone.
    json.as_object_mut().unwrap().remove("guessable");
    let before: EventSchedulerRecord = event_payload_parse(&json.to_string()).unwrap();
    assert_eq!(before.guessable, None);
    assert_eq!(
        session_record_guessable_rule(&before),
        Ok(GuessableRule::FirstSight)
    );
    assert!(
        event_write_check(&before).is_err(),
        "our writer states the rule in every paced record"
    );
    // A later version's rule loads and is written back unchanged, but cannot be worked out again here.
    json["guessable"] = serde_json::json!("first-sight-same-note");
    let later: EventSchedulerRecord = event_payload_parse(&json.to_string()).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&event_payload_write(&later).unwrap()).unwrap(),
        json
    );
    assert!(session_record_guessable_rule(&later).is_err());
    // Under the rule before, the session says so in what it writes.
    session.review_abandon(None, Vec::new()).unwrap();
    session.guessable_rule_set(GuessableRule::FirstSight);
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a card not yet due")
    };
    assert_eq!(
        card.scheduler.guessable,
        Some(EventSchedulerGuessable::FirstSight)
    );
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::EarlyGuessable)
    );
    assert_eq!(event_write_check(&card.scheduler), Ok(()));
}

#[test]
fn a_record_is_worked_out_again_from_the_answers_of_its_own_import_after_a_later_one_changes_them()
{
    let mut fixture = guessable_alike_fixture();
    let (scene, mut session) = scene_early(&fixture);
    let reasons = early_reasons(&survey(&mut session));
    let of_reason = |reason: SchedulerReason| -> Vec<String> {
        reasons
            .iter()
            .filter(|(_, found)| *found == reason)
            .map(|(card_id, _)| card_id.clone())
            .collect()
    };
    let early = of_reason(SchedulerReason::Early);
    let guessable = of_reason(SchedulerReason::EarlyGuessable);
    assert!(early.len() >= 3 && !guessable.is_empty(), "{reasons:?}");
    // The import below gives the first card of the guessable kind an answer of its own, and the third early card the common answer; the first two early cards are the two picks before it.
    let flagged = guessable[0].clone();
    let released = early[2].clone();
    let note_of =
        |card_id: &str| wide_note_of(shuhari_core::event::card_id_anki_parse(card_id).unwrap());
    let SessionNext::Presented(first) = session.review_next().unwrap() else {
        panic!("an early card")
    };
    assert_eq!(first.card_id, early[0]);
    answer(&mut session, Grade::Good);
    // Both are among the first record's candidates, each with its reason then.
    let record = session
        .store()
        .events()
        .unwrap()
        .into_iter()
        .rev()
        .find_map(|event| match event.body() {
            Ok(shuhari_core::event::EventBody::Review(review)) => Some(review.scheduler),
            _ => None,
        })
        .unwrap();
    let listed = |card_id: &str| {
        record
            .candidates
            .iter()
            .find(|candidate| candidate.card_id == card_id)
            .and_then(|candidate| candidate.reason.clone())
    };
    assert_eq!(listed(&flagged), Some(EventSchedulerReason::EarlyGuessable));
    assert_eq!(listed(&released), Some(EventSchedulerReason::Early));
    // The second pick is up when Anki's edits are imported: its record states what its decision saw, before them.
    scene.clock.advance(5_000);
    let SessionNext::Presented(second) = session.review_next().unwrap() else {
        panic!("an early card")
    };
    assert_eq!(second.card_id, early[1]);
    for note in &mut fixture.notes {
        if note.id == note_of(&flagged) {
            note.fields[1] = "kendi".to_string();
        }
        if note.id == note_of(&released) {
            note.fields[1] = "<b>EVET</b>".to_string();
        }
    }
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    answer(&mut session, Grade::Good);
    assert_eq!(
        second.scheduler.pick_reason,
        Some(EventSchedulerReason::Early)
    );
    // From the import on, the two have changed places, for the scheduler and the indicator alike.
    scene.clock.advance(5_000);
    let now = early_reasons(&survey(&mut session));
    let reason_now = |card_id: &str| {
        now.iter()
            .find(|(found, _)| found == card_id)
            .map(|(_, reason)| *reason)
    };
    assert_eq!(reason_now(&flagged), Some(SchedulerReason::Early));
    assert_eq!(reason_now(&released), Some(SchedulerReason::EarlyGuessable));
    let indicator = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    let guessable_now = |card_id: &str| {
        indicator
            .efficient()
            .unwrap()
            .cards
            .iter()
            .find(|card| card.card_id == card_id)
            .map(|card| card.guessable)
    };
    assert_eq!(guessable_now(&flagged), Some(false));
    assert_eq!(guessable_now(&released), Some(true));
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // One more pick under the new answers; then every record is worked out again from the log before it, those before the import by the answers of the import in force at their decision.
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card")
    };
    answer(&mut session, Grade::Good);
    let events = session.store().events().unwrap();
    drop(session);
    let checked = support::records_rebuilt_check(
        &scene.scene.data,
        &events,
        Some(recipe_small()),
        &mut Default::default(),
    );
    let sitting = &checked[checked.len() - 3..];
    assert!(
        sitting
            .iter()
            .all(|checked| checked.guessable == GuessableRule::FirstSightCommonAnswer)
    );
}
