//! The intake charges each new card its own deck's first-day figure, from the log (`deck_cost`): a cheap deck's new card is offered while a dear deck's waits, the "New card" request still gives the first in order, the record says what was charged, and the live state keeps the figures as a rebuild does.

mod support;

use shuhari_core::event::{EventRevealButton, EventSchedulerReason, card_id_anki};
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::{SchedulerAsk, SchedulerIntakeCost, SchedulerWait};
use shuhari_core::session::{Session, SessionNext, SessionPresented};
use shuhari_core::settings::SettingsChange;
use support::{
    DECK_COST_DEAR, DECK_COST_DEAR_LEARNED, DECK_COST_DEAR_NEW_FIRST, FIXTURE_DECK_TURKISH,
    REVIEW_CARD_NEW_EARLY, SessionScene, deck_cost_fixture,
};

fn presented(next: SessionNext) -> SessionPresented {
    match next {
        SessionNext::Presented(card) => *card,
        SessionNext::Nothing(nothing) => panic!("expected a card, got {nothing:?}"),
    }
}

/// Answers the card up, after `think_ms`.
fn answer(scene: &SessionScene, session: &mut Session, grade: Grade, think_ms: i64) {
    session.review_shown(1).unwrap();
    scene.clock.advance(think_ms);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let written = session.review_grade(grade, false, 3, 4, vec![]).unwrap();
    assert_eq!(written.refresh_problem, None);
}

/// Both decks handed over, with a target of a minute: room for a Turkish first day, not for a dear one.
fn scene_two_decks() -> (SessionScene, Session) {
    let scene = SessionScene::with_fixture(&deck_cost_fixture());
    let mut session = scene.session();
    session.deck_handover(DECK_COST_DEAR).unwrap();
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(1.0),
            ..Default::default()
        })
        .unwrap();
    (scene, session)
}

/// The figures the fixture gives, worked out by hand: 41 Turkish runs of one 4.321-second row each, and 10 dear runs of three minute-long rows, each shrunk toward 0.65 minutes by three cards.
const TURKISH_MS: i64 = (41 * 4_321 + 3 * 39_000 + 22) / 44;
const DEAR_MS: i64 = (10 * 180_000 + 3 * 39_000 + 6) / 13;

#[test]
fn a_dear_deck_s_new_card_waits_while_a_cheap_deck_s_card_behind_it_is_offered() {
    let (scene, mut session) = scene_two_decks();
    let outlook = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    let cost = &outlook.intake_cost;
    let decks: Vec<(i64, f64, u64, u64)> = cost
        .decks
        .iter()
        .map(|deck| (deck.deck_id, deck.minutes, deck.runs, deck.runs_ended))
        .collect();
    assert_eq!(
        decks,
        vec![
            (FIXTURE_DECK_TURKISH, TURKISH_MS as f64 / 60_000.0, 41, 41),
            (
                DECK_COST_DEAR,
                DEAR_MS as f64 / 60_000.0,
                DECK_COST_DEAR_LEARNED as u64,
                DECK_COST_DEAR_LEARNED as u64
            ),
        ]
    );
    let survey = &outlook.decision.survey;
    assert_eq!(survey.intake.room_ms, 60_000);
    // The dear deck's new cards come first in order, and wait for room; the Turkish ones are offered.
    let dear = card_id_anki(DECK_COST_DEAR_NEW_FIRST);
    let waiting = survey
        .waiting
        .iter()
        .find(|waiting| waiting.card_id == dear)
        .unwrap();
    assert_eq!(waiting.wait, SchedulerWait::Intake);
    assert_eq!(waiting.until_ms, None, "a minute's target never holds it");
    assert_eq!(survey.intake.new_fit, 2);
    assert!((survey.intake.new_fit_minutes - 2.0 * TURKISH_MS as f64 / 60_000.0).abs() < 1e-12);
    let indicator = outlook.indicator.unwrap();
    assert_eq!(indicator.new_fit_cards, 2);
    assert_eq!(
        indicator.amounts.new_fit_minutes,
        survey.intake.new_fit_minutes
    );
    // On offer as new for the scheduler's own choice: the Turkish cards alone, in their order (after the due cards, which the learned cards of both decks are by now).
    assert_eq!(
        new_offered(survey),
        vec![
            card_id_anki(REVIEW_CARD_NEW_EARLY),
            card_id_anki(support::REVIEW_CARD_NEW_LATE)
        ]
    );
    // The scheduler's own pick, a due card, records the same charges, with no new card's figure.
    let card = presented(session.review_next().unwrap());
    assert_eq!(card.scheduler.pick_reason, Some(EventSchedulerReason::Due));
    let recorded = card.scheduler.intake_cost.clone().unwrap();
    assert_eq!(recorded.pick_minutes, None);
    assert_eq!(recorded.decks_count, Some(2));
    answer(&scene, &mut session, Grade::Good, 4_000);
    // Asked for, the first new card in order comes whatever it costs, as the user's request.
    let card = presented(session.review_new().unwrap());
    assert_eq!(card.card_id, dear);
    assert!(card.scheduler.user_override);
    assert_eq!(
        card.scheduler.intake_cost.as_ref().unwrap().pick_minutes,
        Some(DEAR_MS as f64 / 60_000.0)
    );
    // Studied for 50 seconds and failed, it is a dear card in its first day: its deck's figure rises at once, and its rest is charged at that figure.
    answer(&scene, &mut session, Grade::Again, 50_000);
    let outlook = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    let dear_now = outlook
        .indicator
        .as_ref()
        .unwrap()
        .decks
        .iter()
        .find(|deck| deck.deck_id == DECK_COST_DEAR)
        .unwrap()
        .first_day;
    assert_eq!((dear_now.runs, dear_now.runs_ended), (11, 10));
    assert!(dear_now.going_ms > 0);
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // Every record is what the log before it gives.
    let events = session.store().events().unwrap();
    let checked =
        support::records_rebuilt_check(&scene.scene.data, &events, None, &mut Default::default());
    assert_eq!(checked.len(), 2);
}

fn new_offered(survey: &shuhari_core::scheduler::SchedulerSurvey) -> Vec<String> {
    survey
        .offered
        .iter()
        .filter(|offered| offered.offer.reason() == shuhari_core::scheduler::SchedulerReason::New)
        .map(|offered| offered.card_id.clone())
        .collect()
}

#[test]
fn under_the_fixed_charge_every_deck_s_card_costs_the_same() {
    let (_scene, mut session) = scene_two_decks();
    session.intake_cost_set(SchedulerIntakeCost::Fixed);
    let outlook = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    // A minute holds a first day of 0.65 minutes, of any deck: every new card is on offer, in their order, the dear deck's first.
    let offered = new_offered(&outlook.decision.survey);
    assert_eq!(offered.len(), 5);
    assert_eq!(offered[0], card_id_anki(DECK_COST_DEAR_NEW_FIRST));
    assert_eq!(outlook.decision.survey.intake.new_fit, 1);
    assert!(outlook.intake_cost.decks.is_empty());
}

#[test]
fn the_record_lists_the_decks_whose_cards_in_their_first_day_scaled_the_rests() {
    let (scene, mut session) = scene_two_decks();
    // Every dear new card asked for and failed: the deck has no new card left, only cards in their first day.
    for index in 0..support::DECK_COST_DEAR_NEW {
        let card = presented(session.review_new().unwrap());
        assert_eq!(card.card_id, card_id_anki(DECK_COST_DEAR_NEW_FIRST + index));
        answer(&scene, &mut session, Grade::Again, 20_000);
    }
    let outlook = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    assert_eq!(outlook.decision.survey.intake.learning_cards, 3);
    let decks: Vec<i64> = outlook
        .intake_cost
        .decks
        .iter()
        .map(|deck| deck.deck_id)
        .collect();
    assert_eq!(decks, vec![FIXTURE_DECK_TURKISH, DECK_COST_DEAR]);
    assert_eq!(outlook.intake_cost.decks_count, Some(2));
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn cards_of_no_deck_in_the_collection_and_suspended_cards_count_toward_nothing() {
    // The review deck with the revlog of 60 cards deleted from the collection, each learned and reviewed: none is in a deck, so none counts; nor does the Turkish deck's suspended card, which is not eligible.
    let scene = SessionScene::with_fixture(&support::AnkiFixture::trainable());
    let mut session = scene.session();
    let indicator = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    let decks: Vec<(i64, u64)> = indicator
        .decks_all
        .iter()
        .map(|deck| (deck.deck_id, deck.first_day.runs))
        .collect();
    // The Turkish deck's one learned card alone.
    assert_eq!(decks, vec![(FIXTURE_DECK_TURKISH, 1)]);
}
