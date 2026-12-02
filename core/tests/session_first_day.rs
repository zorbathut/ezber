//! A new card's first day through the session, with the real model: the steps from its first showing to the threshold rule, the confirmation delay of each arm and its assignment, a card Anki handed over mid-learning, and new cards admitted by the day's study against the target.

mod support;

use shuhari_core::event::{
    EventAssignmentArm, EventAssignmentExperiment, EventBody, EventLearningConfirm,
    EventRevealButton, EventReview, EventSchedulerReason, card_id_anki,
};
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::{
    SCHEDULER_LEARNING_HOLD_MS, SchedulerAsk, SchedulerConfirmArm, SchedulerKind, SchedulerWait,
    scheduler_confirm_draw,
};
use shuhari_core::session::{Session, SessionNext, SessionPresented};
use shuhari_core::settings::SettingsChange;
use shuhari_core::store_event::EventRecord;
use support::{
    AnkiFixture, DAY_MS, FIXTURE_DECK_TURKISH, REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY,
    REVIEW_CARD_NEW_LATE, SESSION_MEDIA_BASE, SessionScene,
};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

fn presented(next: SessionNext) -> SessionPresented {
    match next {
        SessionNext::Presented(presented) => *presented,
        SessionNext::Nothing(nothing) => panic!("expected a card, got {nothing:?}"),
    }
}

fn review_of(event: &EventRecord) -> EventReview {
    match event.body().unwrap() {
        EventBody::Review(review) => review,
        other => panic!("expected a review, got {other:?}"),
    }
}

/// The review deck with only its first new card in the Turkish deck.
fn one_new_card() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .cards
        .retain(|card| card.id == REVIEW_CARD_NEW_EARLY || card.did != FIXTURE_DECK_TURKISH);
    fixture
}

/// The next card the scheduler puts up, reported shown; graded `grade` (guessed or not) after `think_ms`. Returns its record and its review.
fn review(
    scene: &SessionScene,
    session: &mut Session,
    grade: Grade,
    guessed: bool,
    think_ms: i64,
) -> (SessionPresented, EventReview) {
    let card = presented(session.review_next().unwrap());
    session.review_shown(1).unwrap();
    scene.clock.advance(think_ms);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let written = session.review_grade(grade, guessed, 3, 4, vec![]).unwrap();
    assert_eq!(written.refresh_problem, None);
    (card, review_of(&written.event))
}

/// How one card stands now for the scheduler's own choice: on offer with a reason, or waiting with why and until when.
fn standing(
    session: &mut Session,
    card_id: i64,
) -> Result<EventSchedulerReason, (SchedulerWait, Option<i64>, SchedulerKind)> {
    let survey = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey;
    let card_id = card_id_anki(card_id);
    if let Some(offered) = survey
        .offered
        .iter()
        .find(|offered| offered.card_id == card_id)
    {
        return Ok(offered.offer.reason().into());
    }
    let waiting = survey
        .waiting
        .iter()
        .find(|waiting| waiting.card_id == card_id)
        .expect("the card is eligible");
    Err((waiting.wait, waiting.until_ms, waiting.kind))
}

fn confirm_set(session: &mut Session, setting: EventLearningConfirm) {
    session
        .settings_set(&SettingsChange {
            learning_confirm: Some(setting),
            ..Default::default()
        })
        .unwrap();
}

#[test]
fn a_new_card_s_first_day_runs_to_its_hold_and_follow_up_on_each_arm() {
    for (setting, arm) in [
        (EventLearningConfirm::Fixed1m, SchedulerConfirmArm::Minute1),
        (
            EventLearningConfirm::Fixed10m,
            SchedulerConfirmArm::Minutes10,
        ),
    ] {
        let scene = SessionScene::with_fixture(&one_new_card());
        let mut session = scene.session();
        confirm_set(&mut session, setting.clone());
        // A threshold the model's prediction falls below within the hold.
        session
            .settings_set(&support::settings_scheduler(Some(0.95), None))
            .unwrap();
        let delay_ms = arm.delay_ms();
        // The first showing, a new card's; failed.
        let (card, first) = review(&scene, &mut session, Grade::Again, false, 5_000);
        assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
        assert_eq!(card.scheduler.pick_reason, Some(EventSchedulerReason::New));
        assert_eq!(card.scheduler.learning_confirm_ms, Some(delay_ms));
        assert_eq!(
            card.scheduler.assignment, None,
            "the delay is fixed, so no assignment"
        );
        // Back after the re-show gap from its showing, whatever the model says; failed again, back again.
        let first_ms = first.answered_received_ms.unwrap();
        match standing(&mut session, REVIEW_CARD_NEW_EARLY) {
            Err((SchedulerWait::Learning, Some(until_ms), _)) => {
                assert!(until_ms > first_ms && until_ms <= first_ms + MINUTE_MS)
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            session.review_next().unwrap(),
            SessionNext::Nothing(_)
        ));
        scene.clock.advance(MINUTE_MS);
        let (card, _) = review(&scene, &mut session, Grade::Again, false, 5_000);
        assert_eq!(
            card.scheduler.pick_reason,
            Some(EventSchedulerReason::Learning)
        );
        scene.clock.advance(MINUTE_MS);
        // The first successful recall: its confirmation comes once the delay has passed since it, not before.
        let (card, recalled) = review(&scene, &mut session, Grade::Good, false, 5_000);
        assert_eq!(
            card.scheduler.pick_reason,
            Some(EventSchedulerReason::Learning)
        );
        let recalled_ms = recalled.answered_received_ms.unwrap();
        assert_eq!(
            standing(&mut session, REVIEW_CARD_NEW_EARLY).map_err(|(wait, until, _)| (wait, until)),
            Err((
                SchedulerWait::LearningConfirm { recalled_ms },
                Some(recalled_ms + delay_ms)
            ))
        );
        scene.clock.set(recalled_ms + delay_ms - 1_000);
        assert!(matches!(
            session.review_next().unwrap(),
            SessionNext::Nothing(_)
        ));
        scene.clock.set(recalled_ms + delay_ms);
        let (card, confirmed) = review(&scene, &mut session, Grade::Good, false, 5_000);
        assert_eq!(
            card.scheduler.pick_reason,
            Some(EventSchedulerReason::LearningConfirm)
        );
        assert_eq!(card.scheduler.learning_confirm_ms, Some(delay_ms));
        // Held for twelve hours though the model has it below the threshold well before then.
        let confirmed_ms = confirmed.answered_received_ms.unwrap();
        scene
            .clock
            .set(confirmed_ms + SCHEDULER_LEARNING_HOLD_MS - MINUTE_MS);
        match standing(&mut session, REVIEW_CARD_NEW_EARLY) {
            Err((
                SchedulerWait::LearningHold { confirmed_ms: at },
                Some(until_ms),
                SchedulerKind::Reviewed { predicted_recall },
            )) => {
                assert_eq!(at, confirmed_ms);
                assert_eq!(until_ms, confirmed_ms + SCHEDULER_LEARNING_HOLD_MS);
                assert!(
                    predicted_recall < 0.95,
                    "the hold overrides a prediction of {predicted_recall}"
                );
            }
            other => panic!("{other:?}"),
        }
        let outlook = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        assert!(
            outlook.decision.survey.offered.is_empty(),
            "not even as a card not yet due"
        );
        // Then its follow-up, at the end of the hold whatever the model predicts; after it, the threshold rule.
        scene.clock.set(confirmed_ms + SCHEDULER_LEARNING_HOLD_MS);
        let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
        assert_eq!(
            card.scheduler.pick_reason,
            Some(EventSchedulerReason::LearningFollowup)
        );
        assert!(matches!(
            standing(&mut session, REVIEW_CARD_NEW_EARLY),
            Err((SchedulerWait::RecallHigh | SchedulerWait::ReshowGap, _, _))
        ));
        // Recalled before and past its first day, a failure hours later is a lapse, with its return.
        scene.clock.advance(5 * DAY_MS);
        review(&scene, &mut session, Grade::Again, false, 5_000);
        assert!(matches!(
            standing(&mut session, REVIEW_CARD_NEW_EARLY),
            Err((SchedulerWait::LapseReturn { .. }, _, _))
        ));
        assert_eq!(session.predict(REVIEW_CARD_NEW_EARLY).unwrap().lapses, 1);
        assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    }
}

#[test]
fn a_failed_confirmation_goes_back_to_learning_and_confirms_again_after_the_same_delay() {
    let scene = SessionScene::with_fixture(&one_new_card());
    let mut session = scene.session();
    confirm_set(&mut session, EventLearningConfirm::Fixed10m);
    review(&scene, &mut session, Grade::Good, false, 5_000);
    scene.clock.advance(10 * MINUTE_MS);
    let (card, failed) = review(&scene, &mut session, Grade::Again, false, 5_000);
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::LearningConfirm)
    );
    // Back to the first step: a learner, back after the gap.
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::Learning, _, _))
    ));
    assert_eq!(
        session.predict(REVIEW_CARD_NEW_EARLY).unwrap().lapses,
        0,
        "a failed confirmation is no lapse"
    );
    scene
        .clock
        .set(failed.answered_received_ms.unwrap() + MINUTE_MS);
    let (card, recalled) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::Learning)
    );
    let recalled_ms = recalled.answered_received_ms.unwrap();
    assert_eq!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY).map_err(|(wait, until, _)| (wait, until)),
        Err((
            SchedulerWait::LearningConfirm { recalled_ms },
            Some(recalled_ms + 10 * MINUTE_MS)
        ))
    );
}

#[test]
fn a_card_passed_on_its_first_showing_goes_straight_to_its_confirmation() {
    let scene = SessionScene::with_fixture(&one_new_card());
    let mut session = scene.session();
    confirm_set(&mut session, EventLearningConfirm::Fixed1m);
    let (_, passed) = review(&scene, &mut session, Grade::Easy, false, 5_000);
    let recalled_ms = passed.answered_received_ms.unwrap();
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::LearningConfirm { recalled_ms: at }, _, _)) if at == recalled_ms
    ));
}

#[test]
fn a_guessed_pass_or_a_stuck_press_is_no_recall_in_the_first_day() {
    let scene = SessionScene::with_fixture(&one_new_card());
    let mut session = scene.session();
    review(&scene, &mut session, Grade::Good, true, 5_000);
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::Learning, _, _))
    ));
    scene.clock.advance(MINUTE_MS);
    presented(session.review_next().unwrap());
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Stuck, 2, vec![])
        .unwrap();
    session.review_continue(3, 4, vec![]).unwrap();
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::Learning, _, _))
    ));
    // Clearing the first guess's mark makes it the first recall, and the stuck press after it a failed confirmation: still learning.
    let first = session.store().ledger().unwrap().reviews[0]
        .event_id
        .clone();
    session.review_correct(&first, None, Some(false)).unwrap();
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::Learning, _, _))
    ));
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn a_learner_left_for_days_is_on_offer_first_when_its_time_has_long_come() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    confirm_set(&mut session, EventLearningConfirm::Fixed10m);
    // The learned card is due; take it first, then pass the early new card, then stop for three days.
    let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    let (card, recalled) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    let (card, _) = review(&scene, &mut session, Grade::Again, false, 5_000);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_LATE));
    let outlook = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    let SessionNext::Nothing(nothing) = session.review_next().unwrap() else {
        panic!("nothing yet")
    };
    assert_eq!(nothing.nothing.learners.waiting, 2);
    assert_eq!(nothing.nothing.learners, outlook.decision.survey.learners());
    let first_at_ms = nothing.nothing.learners.first_at_ms.unwrap();
    assert_eq!(nothing.nothing.any_at_ms(), Some(first_at_ms));
    // Days later both are on offer, oldest due moment first: the late card's re-show, then the early card's confirmation.
    scene
        .clock
        .set(recalled.answered_received_ms.unwrap() + 3 * DAY_MS);
    scene.clock.step_set(0);
    let survey = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey;
    let offered: Vec<(String, EventSchedulerReason)> = survey
        .offered
        .iter()
        .map(|offered| (offered.card_id.clone(), offered.offer.reason().into()))
        .collect();
    assert_eq!(
        offered[..2],
        [
            (
                card_id_anki(REVIEW_CARD_NEW_LATE),
                EventSchedulerReason::Learning
            ),
            (
                card_id_anki(REVIEW_CARD_NEW_EARLY),
                EventSchedulerReason::LearningConfirm
            ),
        ]
    );
    // A fresh session agrees.
    let mut fresh = Session::new(
        session.into_store(),
        shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    assert_eq!(
        fresh
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey,
        survey
    );
}

#[test]
fn a_card_anki_handed_over_mid_learning_carries_on_where_anki_left_it() {
    // A card Anki had shown and passed once in learning (a learning step, not a graduation) twenty minutes before the session: its confirmation is due, and passed it is held.
    let handed_over = |passed_ms: i64| {
        let mut fixture = one_new_card();
        let mut row = support::revlog_kind(passed_ms, REVIEW_CARD_NEW_EARLY, 3, 0);
        row.ivl = -600;
        fixture.revlog.push(row);
        fixture
    };
    let scene =
        SessionScene::with_fixture(&handed_over(support::SESSION_START_MS - 20 * MINUTE_MS));
    let mut session = scene.session();
    let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::LearningConfirm)
    );
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::LearningHold { .. }, _, _))
    ));
    // Passed a week before: its confirmation, passed now, comes days late, which ends its first day with no hold.
    let scene = SessionScene::with_fixture(&handed_over(support::SESSION_START_MS - 7 * DAY_MS));
    let mut session = scene.session();
    let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::LearningConfirm)
    );
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::RecallHigh | SchedulerWait::ReshowGap, _, _))
    ));
    // A graduated Anki card is no learner.
    let scene = SessionScene::new();
    let mut session = scene.session();
    assert_eq!(
        standing(&mut session, REVIEW_CARD_LEARNED),
        Ok(EventSchedulerReason::Due)
    );
}

#[test]
fn each_card_s_confirmation_delay_is_its_own_draw_recorded_with_every_learning_pick() {
    let scene = SessionScene::with_fixture(&one_new_card());
    let mut session = scene.session();
    let device_id = session.store().device_id().to_string();
    let card_id = card_id_anki(REVIEW_CARD_NEW_EARLY);
    let draw = scheduler_confirm_draw(&device_id, &card_id);
    let arm = SchedulerConfirmArm::of_draw(draw);
    let expected = shuhari_core::event::EventSchedulerAssignment {
        experiment: Some(EventAssignmentExperiment::LearningConfirmDelay),
        arm: Some(EventAssignmentArm::from(arm)),
        probability: Some(0.5),
        draw: Some(draw),
        extra: Default::default(),
    };
    // The new pick fixes it, and every learning pick repeats it.
    let mut picks = Vec::new();
    let (card, _) = review(&scene, &mut session, Grade::Again, false, 5_000);
    picks.push(card.scheduler);
    scene.clock.advance(MINUTE_MS);
    let (card, recalled) = review(&scene, &mut session, Grade::Good, false, 5_000);
    picks.push(card.scheduler);
    scene
        .clock
        .set(recalled.answered_received_ms.unwrap() + arm.delay_ms());
    let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
    picks.push(card.scheduler);
    let reasons: Vec<_> = picks
        .iter()
        .map(|record| record.pick_reason.clone().unwrap())
        .collect();
    assert_eq!(
        reasons,
        [
            EventSchedulerReason::New,
            EventSchedulerReason::Learning,
            EventSchedulerReason::LearningConfirm
        ]
    );
    for record in &picks {
        assert_eq!(record.assignment.as_ref(), Some(&expected));
        assert_eq!(record.learning_confirm_ms, Some(arm.delay_ms()));
    }
    // The follow-up repeats it: it is the experiment's outcome.
    let SessionNext::Nothing(nothing) = session.review_next().unwrap() else {
        panic!("held")
    };
    scene.clock.set(nothing.nothing.next_at_ms.unwrap());
    let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::LearningFollowup)
    );
    assert_eq!(card.scheduler.assignment.as_ref(), Some(&expected));
    // A pick past its first day (here, with no efficiency table, a card not yet due) carries no assignment and no delay: the delay is the card's, for its first day.
    let SessionNext::Nothing(nothing) = session.review_next().unwrap() else {
        panic!("not on offer yet")
    };
    scene.clock.set(nothing.nothing.next_at_ms.unwrap());
    let (card, _) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::EarlyUnestimated)
    );
    assert_eq!(card.scheduler.assignment, None);
    assert_eq!(card.scheduler.learning_confirm_ms, None);
    // Fixed by the setting to the other arm, the delay is the setting's and nothing is assigned.
    let (setting, fixed) = match arm {
        SchedulerConfirmArm::Minute1 => (
            EventLearningConfirm::Fixed10m,
            SchedulerConfirmArm::Minutes10,
        ),
        SchedulerConfirmArm::Minutes10 => {
            (EventLearningConfirm::Fixed1m, SchedulerConfirmArm::Minute1)
        }
    };
    let scene = SessionScene::with_fixture(&one_new_card());
    let mut session = scene.session();
    confirm_set(&mut session, setting);
    let (card, recalled) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(card.scheduler.learning_confirm_ms, Some(fixed.delay_ms()));
    assert_eq!(card.scheduler.assignment, None);
    let recalled_ms = recalled.answered_received_ms.unwrap();
    assert_eq!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY).map_err(|(wait, until, _)| (wait, until)),
        Err((
            SchedulerWait::LearningConfirm { recalled_ms },
            Some(recalled_ms + fixed.delay_ms())
        ))
    );
    // Back to randomised, the card's delay is its draw again.
    confirm_set(&mut session, EventLearningConfirm::Randomised);
    assert_eq!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY).map_err(|(wait, until, _)| (wait, until)),
        Err((
            SchedulerWait::LearningConfirm { recalled_ms },
            Some(recalled_ms + arm.delay_ms())
        ))
    );
}

#[test]
fn new_cards_wait_once_the_day_s_study_leaves_no_room_and_come_back_as_the_window_frees() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    // A target of one minute: room for one first day, not two.
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(1.0),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .intake
            .new_fit,
        1
    );
    // The learned card, studied for 30 seconds: half a minute left, less than a first day.
    let (card, studied) = review(&scene, &mut session, Grade::Good, false, 30_000);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    let studied_ms = studied.answered_received_ms.unwrap() - studied.shown_received_ms;
    let intake = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
        .intake;
    assert_eq!(intake.study_minutes, studied_ms as f64 / 60_000.0);
    assert!(!intake.admitted);
    assert_eq!(intake.new_fit, 0);
    let freed_ms = studied.answered_received_ms.unwrap() + 24 * HOUR_MS;
    assert_eq!(intake.admits_at_ms, Some(freed_ms));
    let SessionNext::Nothing(nothing) = session.review_next().unwrap() else {
        panic!("the new cards wait")
    };
    assert_eq!(nothing.nothing.intake, intake);
    assert_eq!(
        nothing.nothing.next_at_ms.map(|at| at <= freed_ms),
        Some(true)
    );
    assert!(matches!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY),
        Err((SchedulerWait::Intake, Some(_), _))
    ));
    // Asked for, a new card comes regardless, as the user's request.
    let asked = presented(session.review_new().unwrap());
    assert_eq!(
        (
            asked.scheduler.pick_reason.clone(),
            asked.scheduler.user_override
        ),
        (Some(EventSchedulerReason::New), true)
    );
    session.review_abandon(None, vec![]).unwrap();
    // Once the study has left the window, they are on offer again; a fresh session agrees on all of it.
    scene.clock.set(freed_ms);
    let mut fresh = Session::new(
        session.into_store(),
        shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let intake = fresh
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
        .intake;
    assert!(intake.admitted);
    assert_eq!(intake.study_minutes, 0.0);
}

#[test]
fn a_script_s_reviews_are_no_study() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    session.scripted_set(true);
    review(&scene, &mut session, Grade::Good, false, 30_000);
    assert_eq!(
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .intake
            .study_minutes,
        0.0
    );
    session.scripted_set(false);
    review(&scene, &mut session, Grade::Again, false, 30_000);
    let study = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
        .intake
        .study_minutes;
    assert!(study > 0.4 && study <= 0.6, "{study}");
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

/// A first day of ten new cards, with real study against a five-minute target, the clock moved as the scheduler asks: each confirmation comes no earlier than its arm's delay after its recall, both arms appear, a passed confirmation holds its card twelve hours, and the intake stops taking new cards once the day's study leaves no room for one. Prints the timeline (`--nocapture`).
#[test]
fn a_first_day_of_ten_new_cards_follows_its_timeline() {
    use std::collections::BTreeMap;
    let mut fixture = AnkiFixture::review_deck();
    for index in 0..8_i64 {
        fixture.notes.push(support::note_basic(
            1_705_000_000_100 + index,
            &format!("kelime{index}"),
            &format!("word{index}"),
        ));
        fixture.cards.push(support::card_turkish(
            1_710_000_000_100 + index,
            1_705_000_000_100 + index,
            Some(10 + index),
        ));
    }
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(5.0),
            ..Default::default()
        })
        .unwrap();
    let start_ms = scene.clock.peek();
    let device_id = session.store().device_id().to_string();
    let mut shown: Vec<String> = Vec::new();
    let mut confirms: BTreeMap<String, usize> = BTreeMap::new();
    // Per card: its latest recall that started a confirmation, and its latest passed confirmation.
    let mut recalled: BTreeMap<String, i64> = BTreeMap::new();
    let mut confirmed: BTreeMap<String, i64> = BTreeMap::new();
    let mut arms_confirmed = std::collections::BTreeSet::new();
    let mut intake_stopped_with_new_left = false;
    let mut first_day_study: f64 = 0.0;
    let mut follow_ups: Vec<(usize, i64)> = Vec::new();
    for _ in 0..200 {
        let outlook = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        let survey = &outlook.decision.survey;
        let intake = survey.intake;
        let held_back = survey
            .waiting
            .iter()
            .filter(|waiting| waiting.wait == SchedulerWait::Intake)
            .count();
        if outlook.now_ms - start_ms < SCHEDULER_LEARNING_HOLD_MS {
            first_day_study = first_day_study.max(intake.study_minutes);
        }
        if held_back > 0 && !intake_stopped_with_new_left {
            intake_stopped_with_new_left = true;
            assert!(intake.target_minutes - intake.study_minutes - intake.learning_minutes < 0.65);
            eprintln!(
                "+{:>8.1}s intake stops: {:.2} of {} minutes studied and {:.2} still to come for {} cards in their first day, {} new cards left, admitted again at +{:.1}s",
                (outlook.now_ms - start_ms) as f64 / 1000.0,
                intake.study_minutes,
                intake.target_minutes,
                intake.learning_minutes,
                intake.learning_cards,
                held_back,
                intake
                    .admits_at_ms
                    .map_or(f64::NAN, |at| (at - start_ms) as f64 / 1000.0)
            );
        }
        let next = session.review_next().unwrap();
        let card = match next {
            SessionNext::Nothing(nothing) => {
                let at_ms = nothing.nothing.any_at_ms().unwrap();
                if at_ms - start_ms > 14 * HOUR_MS {
                    break;
                }
                scene.clock.set(at_ms);
                continue;
            }
            SessionNext::Presented(card) => *card,
        };
        let reason = card.scheduler.pick_reason.clone().unwrap();
        let decided_ms = card.scheduler.decided_ms;
        let arm = SchedulerConfirmArm::of_draw(scheduler_confirm_draw(&device_id, &card.card_id));
        let grade = match reason {
            EventSchedulerReason::New => {
                shown.push(card.card_id.clone());
                if shown.len() <= 5 {
                    Grade::Again
                } else {
                    Grade::Good
                }
            }
            EventSchedulerReason::LearningConfirm => {
                let seen = confirms.entry(card.card_id.clone()).or_default();
                *seen += 1;
                let recall_ms = recalled[&card.card_id];
                assert!(
                    decided_ms >= recall_ms + arm.delay_ms(),
                    "{} confirmed before its delay",
                    card.card_id
                );
                if *seen == 1 && shown.iter().position(|id| *id == card.card_id) == Some(2) {
                    Grade::Again
                } else {
                    arms_confirmed.insert(arm.delay_ms());
                    Grade::Good
                }
            }
            EventSchedulerReason::LearningFollowup => {
                let confirmed_ms = confirmed[&card.card_id];
                assert!(
                    decided_ms >= confirmed_ms + SCHEDULER_LEARNING_HOLD_MS,
                    "{} back before its hold ended",
                    card.card_id
                );
                let first_sight = shown.iter().position(|id| *id == card.card_id).unwrap();
                follow_ups.push((first_sight, decided_ms - confirmed_ms));
                // The first card shown, failed on first sight, fails its follow-up too: a lapse.
                if first_sight == 0 {
                    Grade::Again
                } else {
                    Grade::Good
                }
            }
            _ => Grade::Good,
        };
        session.review_shown(1).unwrap();
        scene.clock.advance(15_000);
        session
            .review_reveal(EventRevealButton::Show, 2, vec![])
            .unwrap();
        let review = review_of(
            &session
                .review_grade(grade, false, 3, 4, vec![])
                .unwrap()
                .event,
        );
        let answered_ms = review.answered_received_ms.unwrap();
        match (&reason, grade) {
            (EventSchedulerReason::New | EventSchedulerReason::Learning, Grade::Good) => {
                recalled.insert(card.card_id.clone(), answered_ms);
            }
            (EventSchedulerReason::LearningConfirm, Grade::Good) => {
                confirmed.insert(card.card_id.clone(), answered_ms);
            }
            _ => {}
        }
        let study = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .intake;
        eprintln!(
            "+{:>8.1}s {} {:<16} {:?} confirm {:>3}s{} study {:.2}/{} min",
            (decided_ms - start_ms) as f64 / 1000.0,
            card.card_id,
            reason.as_str(),
            grade,
            card.scheduler.learning_confirm_ms.map_or(0, |ms| ms / 1000),
            if card.scheduler.assignment.is_some() {
                " (assigned)"
            } else {
                ""
            },
            study.study_minutes,
            study.target_minutes
        );
    }
    eprintln!("most study counted in the first twelve hours: {first_day_study:.2} minutes");
    assert!(
        first_day_study <= 5.0 + 1.0,
        "the intake counts what the first days under way will cost"
    );
    // Every confirmed card had its follow-up when its hold ended (within the few minutes the other cards up then took), those failed on first sight (the first five) and those passed on it alike.
    assert_eq!(follow_ups.len(), confirmed.len());
    assert!(follow_ups.iter().any(|(first_sight, _)| *first_sight < 5));
    assert!(follow_ups.iter().any(|(first_sight, _)| *first_sight >= 5));
    for (_, after_ms) in &follow_ups {
        assert!(
            *after_ms - SCHEDULER_LEARNING_HOLD_MS < 10 * MINUTE_MS,
            "{after_ms}"
        );
    }
    let first = shuhari_core::event::card_id_anki_parse(&shown[0]).unwrap();
    assert_eq!(
        session.predict(first).unwrap().lapses,
        1,
        "a failed follow-up is a lapse"
    );
    assert!(
        intake_stopped_with_new_left,
        "the intake stopped while new cards were left"
    );
    assert_eq!(
        arms_confirmed.len(),
        2,
        "both arms confirmed: {arms_confirmed:?}"
    );
    assert!(!confirmed.is_empty());
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

/// A card's arm is the one its first recorded assignment gave it, when the log has one: as a log merged from another device would have it, whose own draw differs.
#[test]
fn a_card_keeps_the_arm_of_its_first_recorded_assignment() {
    use shuhari_core::event::{
        EventCardContent, EventReviewAbandoned, EventSchedulerAssignment, event_payload_write,
    };
    let scene = SessionScene::with_fixture(&one_new_card());
    let card_id = card_id_anki(REVIEW_CARD_NEW_EARLY);
    let (record, device_id, import_event_id) = {
        let mut session = scene.session();
        let device_id = session.store().device_id().to_string();
        let import_event_id = session.store().ledger().unwrap().imports[0]
            .event_id
            .clone();
        (
            presented(session.review_next().unwrap()).scheduler,
            device_id,
            import_event_id,
        )
    };
    // The arm this device's draw would give, and the other one, which another device applied first.
    let own = SchedulerConfirmArm::of_draw(scheduler_confirm_draw(&device_id, &card_id));
    let (other, other_draw) = match own {
        SchedulerConfirmArm::Minute1 => (SchedulerConfirmArm::Minutes10, 0.75),
        SchedulerConfirmArm::Minutes10 => (SchedulerConfirmArm::Minute1, 0.25),
    };
    let mut scheduler = record;
    scheduler.learning_confirm_ms = Some(other.delay_ms());
    scheduler.assignment = Some(EventSchedulerAssignment {
        experiment: Some(EventAssignmentExperiment::LearningConfirmDelay),
        arm: Some(other.into()),
        probability: Some(0.5),
        draw: Some(other_draw),
        extra: Default::default(),
    });
    let abandoned = EventReviewAbandoned {
        card_id: card_id.clone(),
        content: EventCardContent {
            import_event_id,
            note_id: 1_705_000_000_005,
            note_mod_secs: 1_705_000_100,
            notetype_id: support::FIXTURE_NOTETYPE_BASIC,
            notetype_mtime_secs: 0,
            card_ord: 0,
            extra: Default::default(),
        },
        shown_ms: None,
        shown_received_ms: None,
        answer_shown: false,
        reveal_ms: None,
        reveal_received_ms: None,
        answer_shown_ms: None,
        abandoned_received_ms: scheduler.decided_ms,
        focus_lapses: vec![],
        scheduler,
        scripted: None,
        client: None,
        extra: Default::default(),
    };
    shuhari_core::event::event_write_check(&abandoned).unwrap();
    let connection = rusqlite::Connection::open(scene.scene.data.join("shuhari.db")).unwrap();
    connection
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES ('merged-1', 'another-device', 1, ?1, 0, 'review-abandoned', ?2)",
            rusqlite::params![
                support::SESSION_START_MS,
                event_payload_write(&abandoned).unwrap()
            ],
        )
        .unwrap();
    drop(connection);
    // This device's session keeps the arm the other device applied.
    let mut session = Session::new(
        support::store_open_clock(&scene.scene.data, &scene.clock, 7),
        shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let (card, recalled) = review(&scene, &mut session, Grade::Good, false, 5_000);
    assert_eq!(card.scheduler.learning_confirm_ms, Some(other.delay_ms()));
    let assignment = card.scheduler.assignment.unwrap();
    assert_eq!(
        (assignment.arm, assignment.draw),
        (Some(other.into()), Some(other_draw))
    );
    let recalled_ms = recalled.answered_received_ms.unwrap();
    assert_eq!(
        standing(&mut session, REVIEW_CARD_NEW_EARLY).map_err(|(wait, until, _)| (wait, until)),
        Err((
            SchedulerWait::LearningConfirm { recalled_ms },
            Some(recalled_ms + other.delay_ms())
        ))
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn reviews_of_cards_not_yet_due_leave_room_for_the_next_new_card_and_the_old_rule_s_records_are_worked_out_under_it()
 {
    use EventSchedulerReason::{EarlyUnestimated, Learning, New};
    use shuhari_core::study::StudyCounted;
    use support::{early_sitting, early_sitting_fixture, early_sitting_prepare};
    let mut runs = Vec::new();
    for counted in [StudyCounted::ExceptEarly, StudyCounted::All] {
        let scene = SessionScene::with_fixture(&early_sitting_fixture());
        let mut session = scene.session();
        early_sitting_prepare(&scene, &mut session);
        let sitting_from = session.store().events().unwrap().len();
        session.study_counted_set(counted);
        // The sitting's room is set for the fixed charge of a first day, which this test is not about.
        session.intake_cost_set(shuhari_core::scheduler::SchedulerIntakeCost::Fixed);
        let reasons = early_sitting(&scene, &mut session);
        let early = reasons
            .iter()
            .filter(|reason| **reason == EarlyUnestimated)
            .count();
        assert!(early >= 2, "{counted:?}: {reasons:?}");
        let reshow = reasons
            .iter()
            .position(|reason| *reason == Learning)
            .unwrap();
        assert!(
            reasons[1..reshow]
                .iter()
                .all(|reason| *reason == EarlyUnestimated),
            "{reasons:?}"
        );
        let after: Vec<&EventSchedulerReason> = reasons[reshow + 1..].iter().collect();
        let intake = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .intake;
        assert!(
            intake.study_minutes > intake.study_counted_minutes || counted == StudyCounted::All,
            "{intake:?}"
        );
        match counted {
            // The early reviews counted nothing: the re-show's recall left room for a second first day at once.
            StudyCounted::ExceptEarly => assert_eq!(after, [&New]),
            // Counted, they leave none: the sitting goes on with cards not yet due.
            StudyCounted::All => assert_eq!(after, [&EarlyUnestimated, &EarlyUnestimated]),
        }
        assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
        let events = session.store().events().unwrap();
        // Each rule's records say which it is.
        for event in &events[sitting_from..] {
            let EventBody::Review(review) = event.body().unwrap() else {
                continue;
            };
            assert_eq!(
                review.scheduler.intake_study,
                Some(match counted {
                    StudyCounted::All => shuhari_core::event::EventSchedulerIntakeStudy::All,
                    StudyCounted::ExceptEarly => {
                        shuhari_core::event::EventSchedulerIntakeStudy::ExceptEarly
                    }
                })
            );
        }
        drop(session);
        let checked = support::records_rebuilt_check(
            &scene.scene.data,
            &events,
            None,
            &mut Default::default(),
        );
        let sitting: Vec<StudyCounted> = checked[checked.len() - reasons.len()..]
            .iter()
            .map(|checked| checked.counted)
            .collect();
        assert_eq!(sitting, vec![counted; reasons.len()]);
        runs.push((scene, events, reasons));
    }
    // The old rule's records with the rule left out, as records written before the field existed: worked out again under the old rule, and found again.
    let (scene, _, reasons) = &runs[1];
    let unstated = tempfile::tempdir().unwrap();
    let unstated_data = unstated.path().join("data");
    support::store_copy_before(&scene.scene.data, i64::MAX, &unstated_data);
    let connection = rusqlite::Connection::open(unstated_data.join("shuhari.db")).unwrap();
    connection
        .execute_batch(
            "DROP TRIGGER event_append_only_update;
             UPDATE event SET payload = json_remove(payload, '$.scheduler.intake_study') WHERE kind IN ('review', 'review-abandoned');",
        )
        .unwrap();
    drop(connection);
    let events = support::store_open(&unstated_data).events().unwrap();
    for event in &events {
        if let Ok(EventBody::Review(review)) = event.body() {
            assert_eq!(review.scheduler.intake_study, None);
        }
    }
    let checked =
        support::records_rebuilt_check(&unstated_data, &events, None, &mut Default::default());
    assert!(
        checked[checked.len() - reasons.len()..]
            .iter()
            .all(|checked| checked.counted == StudyCounted::All)
    );
    // A record is worked out only under its own rule: the second new card's, under the old rule, is not what that rule would have picked.
    let (scene, events, _) = &runs[0];
    let event = events
        .iter()
        .rev()
        .find(|event| matches!(event.body(), Ok(EventBody::Review(review)) if review.scheduler.pick_reason == Some(New)))
        .unwrap();
    let review = review_of(event);
    let before = tempfile::tempdir().unwrap();
    support::store_copy_before(&scene.scene.data, event.seq, &before.path().join("data"));
    let clock = support::ClockManual::new(review.scheduler.decided_ms, 0);
    let mut again = Session::new(
        support::store_open_clock(&before.path().join("data"), &clock, 9),
        shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let intake = |again: &mut Session| {
        again
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .intake
    };
    let new = intake(&mut again);
    assert!(new.admitted, "{new:?}");
    again.study_counted_set(StudyCounted::All);
    let old = intake(&mut again);
    assert!(!old.admitted, "{old:?}");
    assert!(old.study_counted_minutes > new.study_counted_minutes);
    assert_eq!(old.study_minutes, new.study_minutes);
}
