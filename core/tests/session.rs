//! The review session: what each path through a review appends, which steps are refused, how the session's state follows what it appended, and that no sequence of steps can leave the log unschedulable.

mod support;

use ezber_core::event::{
    EventBody, EventFocusLapse, EventResponseMode, EventRevealButton, EventReview,
    EventReviewAbandoned, EventSchedulerAnomalyKind, EventSchedulerPick, EventSchedulerReason,
    card_id_anki,
};
use ezber_core::history::Grade;
use ezber_core::model_source::ModelInUse;
use ezber_core::scheduler::SchedulerAsk;
use ezber_core::session::{Session, SessionNext, SessionPhase, SessionPresented};
use ezber_core::settings::{SETTINGS_RECALL_THRESHOLD_DEFAULT, SETTINGS_RESHOW_GAP_MS_DEFAULT};
use ezber_core::store_event::EventRecord;
use ezber_core::{Error, ErrorUser};
use support::{
    FIXTURE_DECK_DEFAULT, FIXTURE_DECK_TURKISH, REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY,
    REVIEW_CARD_NEW_LATE, SESSION_MEDIA_BASE, SessionScene, error_user,
};

fn presented(next: SessionNext) -> SessionPresented {
    match next {
        SessionNext::BelowGood(below) => {
            panic!("not asked to stop below a good time, got {below:?}")
        }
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

fn lapse(lost_ms: i64, regained_ms: Option<i64>) -> EventFocusLapse {
    EventFocusLapse {
        lost_ms,
        regained_ms,
        extra: Default::default(),
    }
}

fn events_count(session: &mut Session) -> usize {
    session.store().events().unwrap().len()
}

fn transition<T: std::fmt::Debug>(result: Result<T, Error>) {
    match result {
        Err(Error::SessionTransition { .. }) => {}
        other => panic!("expected a refused transition, got {other:?}"),
    }
}

/// The model-fit event the session uses and the latest import's id.
fn ids(session: &mut Session) -> (String, String) {
    let ledger = session.store().ledger().unwrap();
    (
        ModelInUse::latest(&ledger).unwrap().entry.event_id,
        ledger.imports.last().unwrap().event_id.clone(),
    )
}

/// A fresh session over the same store schedules, and agrees with the live one.
fn assert_schedulable(session: &mut Session) {
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session
        .peek(SchedulerAsk::Next)
        .expect("the log can be scheduled");
}

#[test]
fn session_without_an_import_or_a_model_refuses_clearly() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    assert!(matches!(
        error_user(session.review_next(false)),
        ErrorUser::ImportNone
    ));
    session.anki_import(&scene.scene.collection).unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    for result in [
        session.review_next(false).map(|_| ()),
        session.review_new().map(|_| ()),
        session.peek(SchedulerAsk::Next).map(|_| ()),
    ] {
        assert!(matches!(error_user(result), ErrorUser::ModelNone));
    }
    assert_eq!(session.phase(), SessionPhase::Idle);
}

/// The outlook counts the new cards that could be shown now, whatever it would pick; a new card just shown is not among them until its re-show gap has passed.
#[test]
fn peek_counts_the_new_cards_available_now() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let outlook = session.peek(SchedulerAsk::Next).unwrap();
    assert!(matches!(
        outlook.decision.choice,
        ezber_core::scheduler::SchedulerChoice::Card(_)
    ));
    assert_eq!(
        outlook
            .decision
            .survey
            .offered_count(ezber_core::scheduler::SchedulerReason::New),
        2
    );
    let card = presented(session.review_new().unwrap());
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    session.review_shown(5_000).unwrap();
    session.review_abandon(None, Vec::new()).unwrap();
    assert_eq!(
        session
            .peek(SchedulerAsk::Next)
            .unwrap()
            .decision
            .survey
            .offered_count(ezber_core::scheduler::SchedulerReason::New),
        1
    );
}

#[test]
fn show_then_grade_appends_one_complete_review() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let (model_id, import_id) = ids(&mut session);
    let before = events_count(&mut session);
    let decided_ms = scene.clock.peek();
    let card = presented(session.review_next(false).unwrap());
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    assert!(card.question_document.contains("kitap"));
    assert!(card.question_document.starts_with("<!doctype html>"));
    assert_eq!(session.phase(), SessionPhase::Presented);
    let shown_received_ms = scene.clock.peek();
    session.review_shown(5_000).unwrap();
    let reveal_received_ms = scene.clock.peek();
    let answer = session
        .review_reveal(
            EventRevealButton::Show,
            6_000,
            vec![lapse(5_100, Some(5_200))],
        )
        .unwrap();
    assert!(answer.answer_document.contains("book"));
    assert_eq!(
        events_count(&mut session),
        before,
        "revealing writes nothing"
    );
    assert_eq!(session.phase(), SessionPhase::Revealed);
    let answered_received_ms = scene.clock.peek();
    let written = session
        .review_grade(Grade::Good, false, 6_500, 7_000, vec![lapse(6_600, None)])
        .unwrap();
    assert_eq!(written.refresh_problem, None);
    let event = written.event;
    assert_eq!(session.phase(), SessionPhase::Idle);
    assert_eq!(events_count(&mut session), before + 1);
    assert_eq!(session.review_last(), Some(event.event_id.as_str()));
    assert!(event.time_ms > answered_received_ms);

    let review = review_of(&event);
    assert_eq!(review.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    assert_eq!(review.content.import_event_id, import_id);
    assert_eq!(review.content.note_id, 1_705_000_000_001);
    assert_eq!(review.content.note_mod_secs, 1_705_000_001);
    assert_eq!(review.content.notetype_id, support::FIXTURE_NOTETYPE_BASIC);
    assert_eq!(review.content.notetype_mtime_secs, 1_600_000_100);
    assert_eq!(review.content.card_ord, 0);
    assert_eq!(review.response_mode, EventResponseMode::SelfGraded);
    assert_eq!(
        (review.shown_ms, review.shown_received_ms),
        (5_000, shown_received_ms)
    );
    assert_eq!(review.reveal_button, EventRevealButton::Show);
    assert_eq!(
        (review.reveal_ms, review.reveal_received_ms),
        (6_000, reveal_received_ms)
    );
    assert_eq!(review.answer_shown_ms, Some(6_500));
    assert_eq!(review.answered_ms, Some(7_000));
    assert_eq!(review.answered_received_ms, Some(answered_received_ms));
    assert_eq!(review.grade, Some(3));
    assert_eq!(
        (review.continued_ms, review.continued_received_ms),
        (None, None)
    );
    assert_eq!(review.scripted, None);
    assert_eq!(review.client.as_ref().unwrap().name, "ezber-test");
    assert_eq!(
        review.focus_lapses,
        vec![lapse(5_100, Some(5_200)), lapse(6_600, None)]
    );
    let scheduler = &review.scheduler;
    assert_eq!(scheduler, &card.scheduler);
    assert_eq!(scheduler.name, "paced");
    assert_eq!(
        scheduler.recall_threshold,
        SETTINGS_RECALL_THRESHOLD_DEFAULT
    );
    assert_eq!(scheduler.reshow_gap_ms, SETTINGS_RESHOW_GAP_MS_DEFAULT);
    assert_eq!(scheduler.model_fit_event_id, model_id);
    assert_eq!(scheduler.decided_ms, decided_ms);
    assert_eq!(scheduler.pick, EventSchedulerPick::Review);
    assert_eq!(scheduler.rank, Some(0));
    // The due card, then the new cards on offer after it.
    let offered: Vec<&str> = scheduler
        .candidates
        .iter()
        .map(|candidate| candidate.card_id.as_str())
        .collect();
    assert_eq!(
        offered,
        [
            card_id_anki(REVIEW_CARD_LEARNED),
            card_id_anki(REVIEW_CARD_NEW_EARLY),
            card_id_anki(REVIEW_CARD_NEW_LATE)
        ]
    );
    assert_eq!(
        scheduler.predicted_recall,
        scheduler.candidates[0].predicted_recall
    );
    assert!(!scheduler.randomised);
    assert_eq!(scheduler.randomisation_probability, None);
    assert!(!scheduler.user_override);
    assert!(scheduler.anomalies.is_empty());
    assert!(scheduler.cards_excluded.is_empty());
    assert_eq!(
        (scheduler.new_available, scheduler.new_next.len()),
        (None, 0)
    );

    // Just reviewed Good, the card is no longer a candidate: the first new card in Anki's order comes next.
    let next = presented(session.review_next(false).unwrap());
    assert_eq!(next.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    assert_eq!(next.scheduler.pick, EventSchedulerPick::New);
    let offered: Vec<&str> = next
        .scheduler
        .candidates
        .iter()
        .map(|candidate| candidate.card_id.as_str())
        .collect();
    assert_eq!(
        offered,
        [
            card_id_anki(REVIEW_CARD_NEW_EARLY),
            card_id_anki(REVIEW_CARD_NEW_LATE)
        ],
        "nothing due: the candidates are the new cards on offer"
    );
    assert_eq!(next.scheduler.predicted_recall, None);
    assert_schedulable(&mut session);
}

#[test]
fn every_event_names_the_program_that_wrote_it() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    for event in session.store().events().unwrap() {
        let client: serde_json::Value =
            serde_json::from_str::<serde_json::Value>(&event.payload).unwrap()["client"].clone();
        assert_eq!(client["name"], "ezber-test", "{}", event.kind);
        assert_eq!(client["version"], "0.0.0-test", "{}", event.kind);
    }
}

#[test]
fn a_new_card_pick_records_the_new_cards_it_chose_among() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let card = presented(session.review_new().unwrap());
    let scheduler = &card.scheduler;
    assert_eq!(scheduler.new_available, Some(2));
    let next: Vec<(String, i64)> = scheduler
        .new_next
        .iter()
        .map(|new| (new.card_id.clone(), new.order))
        .collect();
    assert_eq!(
        next,
        vec![
            (card_id_anki(REVIEW_CARD_NEW_EARLY), 3),
            (card_id_anki(REVIEW_CARD_NEW_LATE), 5)
        ]
    );
}

/// The paced scheduler's constants, all recorded, with the picked card's confirmation delay; an assignment exactly on a pick that fixes or uses that delay (the delay being randomised, as it is by default).
fn assert_constants_recorded(scheduler: &ezber_core::event::EventSchedulerRecord) {
    use ezber_core::event::EventSchedulerDueOrder;
    use ezber_core::scheduler::{
        SCHEDULER_AHEAD_RECALL_MAX, SCHEDULER_LAPSE_RETURN_MS, SCHEDULER_LAPSE_RETURN_SHOWINGS,
        SCHEDULER_LEARNING_HOLD_MS,
    };
    assert_eq!(scheduler.name, "paced");
    assert_eq!(
        (
            scheduler.lapse_return_ms,
            scheduler.lapse_return_showings,
            scheduler.ahead_recall_max,
            &scheduler.due_order,
        ),
        (
            Some(SCHEDULER_LAPSE_RETURN_MS),
            Some(SCHEDULER_LAPSE_RETURN_SHOWINGS),
            Some(SCHEDULER_AHEAD_RECALL_MAX),
            &Some(EventSchedulerDueOrder::LowestFirst)
        )
    );
    assert_eq!(
        (scheduler.learning_reshow_ms, scheduler.learning_hold_ms),
        (
            Some(scheduler.reshow_gap_ms),
            Some(SCHEDULER_LEARNING_HOLD_MS)
        )
    );
    let first_day = matches!(
        scheduler.pick_reason,
        Some(
            EventSchedulerReason::New
                | EventSchedulerReason::Learning
                | EventSchedulerReason::LearningConfirm
                | EventSchedulerReason::LearningFollowup
        )
    );
    // The confirmation delay is the card's own, so only a card in its first day states one.
    assert_eq!(
        scheduler.learning_confirm_ms.is_some(),
        first_day,
        "{scheduler:?}"
    );
    if first_day {
        assert!(matches!(
            scheduler.learning_confirm_ms,
            Some(60_000 | 600_000)
        ));
    }
    assert_eq!(scheduler.assignment.is_some(), first_day, "{scheduler:?}");
}

/// Puts the scheduler's next card up and reports it shown.
fn up(session: &mut Session) -> SessionPresented {
    let card = presented(session.review_next(false).unwrap());
    session.review_shown(1).unwrap();
    card
}

#[test]
fn stuck_is_recorded_when_the_user_moves_on_with_everything_that_happened() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    let count = events_count(&mut session);
    let reveal_received_ms = scene.clock.peek();
    let answer = session
        .review_reveal(EventRevealButton::Stuck, 2, vec![lapse(1, Some(2))])
        .unwrap();
    assert!(answer.answer_document.contains("book"));
    assert_eq!(session.phase(), SessionPhase::Stuck);
    assert_eq!(
        events_count(&mut session),
        count,
        "nothing is written at the press"
    );
    transition(session.review_next(false));
    transition(session.review_grade(Grade::Good, false, 3, 4, vec![]));
    let continued_received_ms = scene.clock.peek();
    let written = session.review_continue(3, 9, vec![lapse(5, None)]).unwrap();
    assert_eq!(session.phase(), SessionPhase::Idle);
    let review = review_of(&written.event);
    assert_eq!(review.reveal_button, EventRevealButton::Stuck);
    assert_eq!(
        (review.reveal_ms, review.reveal_received_ms),
        (2, reveal_received_ms)
    );
    assert_eq!(review.answer_shown_ms, Some(3));
    assert_eq!(
        (review.continued_ms, review.continued_received_ms),
        (Some(9), Some(continued_received_ms))
    );
    assert_eq!(
        (
            review.grade,
            review.answered_ms,
            review.answered_received_ms
        ),
        (None, None, None)
    );
    assert_eq!(review.focus_lapses, vec![lapse(1, Some(2)), lapse(5, None)]);
    assert_eq!(session.review_last(), Some(written.event.event_id.as_str()));
    assert_eq!(events_count(&mut session), count + 1);
}

#[test]
fn abandoning_after_a_stuck_press_records_the_review_without_a_continue() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Stuck, 2, vec![lapse(1, Some(2))])
        .unwrap();
    let written = session
        .review_abandon(Some(3), vec![lapse(4, None)])
        .unwrap()
        .expect("the stuck press is recorded");
    let review = review_of(&written.event);
    assert_eq!(review.reveal_button, EventRevealButton::Stuck);
    assert_eq!(review.answer_shown_ms, Some(3));
    assert_eq!(
        (review.continued_ms, review.continued_received_ms),
        (None, None)
    );
    assert_eq!(
        review.focus_lapses,
        vec![lapse(1, Some(2)), lapse(4, None)],
        "nothing passed to a step is dropped"
    );
    assert_eq!(session.phase(), SessionPhase::Idle);
}

#[test]
fn a_failed_new_card_returns_after_the_reshow_gap() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    let new = up(&mut session);
    assert_eq!(new.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    let failed_at_ms = scene.clock.peek();
    session
        .review_reveal(EventRevealButton::Stuck, 5, vec![])
        .unwrap();
    session.review_continue(6, 7, vec![]).unwrap();
    let other = presented(session.review_next(false).unwrap());
    assert_eq!(other.card_id, card_id_anki(REVIEW_CARD_NEW_LATE));
    session.review_abandon(None, vec![]).unwrap();
    // FSRS-7's defaults predict about 0.78 a minute after a first-sight failure: below the threshold once the gap has passed.
    scene
        .clock
        .set(failed_at_ms + SETTINGS_RESHOW_GAP_MS_DEFAULT + 1_000);
    let back = presented(session.review_next(false).unwrap());
    assert_eq!(back.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    assert_eq!(back.scheduler.pick, EventSchedulerPick::Review);
    assert_schedulable(&mut session);
}

fn abandoned_of(event: &EventRecord) -> EventReviewAbandoned {
    match event.body().unwrap() {
        EventBody::ReviewAbandoned(abandoned) => abandoned,
        other => panic!("expected an abandonment, got {other:?}"),
    }
}

#[test]
fn abandoning_before_the_reveal_records_a_showing() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let card = presented(session.review_next(false).unwrap());
    let shown_received_ms = scene.clock.peek();
    session.review_shown(10).unwrap();
    let written = session
        .review_abandon(None, vec![lapse(11, Some(12))])
        .unwrap()
        .unwrap();
    let abandoned = abandoned_of(&written.event);
    assert_eq!(abandoned.card_id, card.card_id);
    assert_eq!(abandoned.shown_ms, Some(10));
    assert_eq!(abandoned.shown_received_ms, Some(shown_received_ms));
    assert!(!abandoned.answer_shown);
    assert_eq!(
        (abandoned.reveal_ms, abandoned.reveal_received_ms),
        (None, None)
    );
    assert_eq!(abandoned.focus_lapses, vec![lapse(11, Some(12))]);
    assert_eq!(abandoned.scheduler, card.scheduler);
    let next = presented(session.review_next(false).unwrap());
    assert_eq!(next.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
}

#[test]
fn abandoning_after_show_answer_records_the_reveal() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    let reveal_received_ms = scene.clock.peek();
    session
        .review_reveal(EventRevealButton::Show, 20, vec![])
        .unwrap();
    let written = session.review_abandon(Some(25), vec![]).unwrap().unwrap();
    let abandoned = abandoned_of(&written.event);
    assert!(abandoned.answer_shown);
    assert_eq!(abandoned.reveal_ms, Some(20));
    assert_eq!(abandoned.reveal_received_ms, Some(reveal_received_ms));
    assert_eq!(abandoned.answer_shown_ms, Some(25));
}

#[test]
fn abandoning_before_shown_is_no_showing() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let card = presented(session.review_next(false).unwrap());
    let written = session.review_abandon(None, vec![]).unwrap().unwrap();
    let abandoned = abandoned_of(&written.event);
    assert_eq!(
        (abandoned.shown_ms, abandoned.shown_received_ms),
        (None, None)
    );
    assert_eq!(
        presented(session.review_next(false).unwrap()).card_id,
        card.card_id
    );
}

#[test]
fn abandoning_with_nothing_up_writes_nothing_and_refuses_lapses_it_would_drop() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let count = events_count(&mut session);
    assert!(session.review_abandon(None, vec![]).unwrap().is_none());
    transition(session.review_abandon(None, vec![lapse(1, None)]));
    transition(session.review_abandon(Some(1), vec![]));
    assert_eq!(events_count(&mut session), count);
}

#[test]
fn a_correction_replaces_the_grade_the_card_is_scheduled_by() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = session
        .review_grade(Grade::Again, false, 3, 4, vec![])
        .unwrap()
        .event;
    let after_again = session.predict(REVIEW_CARD_LEARNED).unwrap();
    let correction_event = session
        .review_correct(&review.event_id, Some(Grade::Easy), None)
        .unwrap()
        .event;
    let EventBody::ReviewCorrection(correction) = correction_event.body().unwrap() else {
        panic!("expected a correction")
    };
    assert_eq!(correction.review_event_id, review.event_id);
    assert_eq!(correction.grade, Some(4));
    let after_easy = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert!(
        after_easy.memory.as_ref().unwrap().stability
            > after_again.memory.as_ref().unwrap().stability
    );
    assert_schedulable(&mut session);
    assert!(matches!(
        error_user(session.review_correct("no-such-review", Some(Grade::Good), None)),
        ErrorUser::ReviewUnknown { .. }
    ));
}

#[test]
fn corrections_at_one_clock_reading_or_after_a_step_back_never_stop_scheduling() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = session
        .review_grade(Grade::Again, false, 3, 4, vec![])
        .unwrap()
        .event;
    scene.clock.step_set(0);
    session
        .review_correct(&review.event_id, Some(Grade::Hard), None)
        .unwrap();
    session
        .review_correct(&review.event_id, Some(Grade::Easy), None)
        .unwrap();
    scene.clock.advance(-3_600_000);
    session
        .review_correct(&review.event_id, Some(Grade::Good), None)
        .unwrap();
    scene.clock.step_set(1_000);
    assert_schedulable(&mut session);
    let mut fresh = Session::new(
        session.into_store(),
        ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    fresh.peek(SchedulerAsk::Next).unwrap();
    // The last correction in the log counts, though the clock said it came first.
    let review_good = fresh.predict(REVIEW_CARD_LEARNED).unwrap();
    let scene_good = SessionScene::new();
    let mut graded_good = scene_good.session();
    up(&mut graded_good);
    graded_good
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    graded_good
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    assert_eq!(
        review_good.memory.unwrap().stability,
        graded_good
            .predict(REVIEW_CARD_LEARNED)
            .unwrap()
            .memory
            .unwrap()
            .stability
    );
}

#[test]
fn a_clock_stepping_back_between_reviews_of_one_card_keeps_it_schedulable() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    session
        .settings_set(&support::settings_scheduler(Some(0.99), Some(0)))
        .unwrap();
    let start = scene.clock.peek();
    for step in 0..4 {
        let card = up(&mut session);
        assert_eq!(
            card.card_id,
            card_id_anki(REVIEW_CARD_LEARNED),
            "step {step}"
        );
        session
            .review_reveal(EventRevealButton::Show, 2, vec![])
            .unwrap();
        session
            .review_grade(Grade::Again, false, 3, 4, vec![])
            .unwrap();
        // Back before the previous review, then far enough on for the card to be due again at 0.99.
        scene.clock.set(start - 86_400_000 * (step + 1));
        session.peek(SchedulerAsk::Next).unwrap();
        scene.clock.set(start + 86_400_000 * (step + 1));
    }
    assert_schedulable(&mut session);
}

#[test]
fn review_previous_shows_the_last_reviewed_card_again_until_a_restart() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    assert!(session.review_previous().is_none());
    let card = up(&mut session);
    let answer = session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let written = session
        .review_grade(Grade::Hard, false, 3, 4, vec![])
        .unwrap();
    up(&mut session);
    let previous = session.review_previous().expect("a review was made");
    assert_eq!(previous.card_id, card.card_id);
    assert_eq!(previous.question_document, card.question_document);
    assert_eq!(previous.answer_document, answer.answer_document);
    assert_eq!(previous.review_event_id, written.event.event_id);
    drop(session);
    assert!(scene.session_bare().review_previous().is_none());
}

/// The previous review says what was recorded for it: the reveal button, and the grade in force, a correction's included; correcting another review leaves it alone.
#[test]
fn review_previous_says_what_was_recorded_and_follows_corrections() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let graded = session
        .review_grade(Grade::Hard, false, 3, 4, vec![])
        .unwrap();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Stuck, 6, vec![])
        .unwrap();
    let stuck = session.review_continue(7, 8, vec![]).unwrap();
    let previous = session.review_previous().unwrap();
    assert_eq!(previous.review_event_id, stuck.event.event_id);
    assert_eq!(previous.reveal_button, EventRevealButton::Stuck);
    assert_eq!(previous.grade, None);
    session
        .review_correct(&stuck.event.event_id, Some(Grade::Good), None)
        .unwrap();
    assert_eq!(session.review_previous().unwrap().grade, Some(Grade::Good));
    session
        .review_correct(&graded.event.event_id, Some(Grade::Easy), None)
        .unwrap();
    let previous = session.review_previous().unwrap();
    assert_eq!(
        (previous.reveal_button.clone(), previous.grade),
        (EventRevealButton::Stuck, Some(Grade::Good))
    );
}

#[test]
fn a_new_card_on_request_overrides_the_candidates() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let card = presented(session.review_new().unwrap());
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    let scheduler = &card.scheduler;
    assert_eq!(scheduler.pick, EventSchedulerPick::New);
    assert!(scheduler.user_override);
    assert_eq!((scheduler.predicted_recall, scheduler.rank), (None, None));
    // The due card it overrode, then the new cards on offer, in the order they are offered.
    let listed: Vec<(String, Option<EventSchedulerReason>, bool)> = scheduler
        .candidates
        .iter()
        .map(|candidate| {
            (
                candidate.card_id.clone(),
                candidate.reason.clone(),
                candidate.predicted_recall.is_some(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (
                card_id_anki(REVIEW_CARD_LEARNED),
                Some(EventSchedulerReason::Due),
                true
            ),
            (
                card_id_anki(REVIEW_CARD_NEW_EARLY),
                Some(EventSchedulerReason::New),
                false
            ),
            (
                card_id_anki(REVIEW_CARD_NEW_LATE),
                Some(EventSchedulerReason::New),
                false
            ),
        ]
    );
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = review_of(
        &session
            .review_grade(Grade::Again, false, 3, 4, vec![])
            .unwrap()
            .event,
    );
    assert!(review.scheduler.user_override);
}

#[test]
fn steps_out_of_order_are_refused_and_write_nothing() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let count = events_count(&mut session);
    transition(session.review_shown(1));
    transition(session.review_reveal(EventRevealButton::Show, 1, vec![]));
    transition(session.review_grade(Grade::Good, false, 1, 1, vec![]));
    transition(session.review_continue(1, 1, vec![]));
    presented(session.review_next(false).unwrap());
    transition(session.review_next(false));
    transition(session.review_new());
    transition(session.review_reveal(EventRevealButton::Stuck, 1, vec![]));
    transition(session.review_grade(Grade::Good, false, 1, 1, vec![]));
    session.review_shown(1).unwrap();
    transition(session.review_shown(1));
    transition(session.review_grade(Grade::Good, false, 1, 1, vec![]));
    transition(session.review_continue(1, 1, vec![]));
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    transition(session.review_reveal(EventRevealButton::Show, 2, vec![]));
    transition(session.review_continue(1, 1, vec![]));
    assert_eq!(events_count(&mut session), count);
    assert_eq!(session.phase(), SessionPhase::Revealed);
}

#[test]
fn a_settings_event_changes_the_next_decision_and_is_recorded_in_the_review() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let recall = session
        .predict(REVIEW_CARD_LEARNED)
        .unwrap()
        .memory
        .unwrap()
        .recall_now;
    let threshold = recall / 2.0;
    session
        .settings_set(&support::settings_scheduler(Some(threshold), None))
        .unwrap();
    let settings = session.settings().unwrap();
    assert_eq!(settings.recall_threshold, threshold);
    assert_eq!(settings.reshow_gap_ms, SETTINGS_RESHOW_GAP_MS_DEFAULT);
    let card = up(&mut session);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = review_of(
        &session
            .review_grade(Grade::Good, false, 3, 4, vec![])
            .unwrap()
            .event,
    );
    assert_eq!(review.scheduler.recall_threshold, threshold);
    for (threshold, gap) in [(Some(1.0), None), (None, Some(-1)), (None, None)] {
        assert!(matches!(
            error_user(session.settings_set(&support::settings_scheduler(threshold, gap))),
            ErrorUser::SettingsInvalid { .. }
        ));
    }
}

#[test]
fn anomalies_of_the_decision_are_recorded() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let reviewed_at = scene.clock.peek();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    scene.clock.set(reviewed_at - 60_000);
    let card = presented(session.review_next(false).unwrap());
    let kinds: Vec<(String, EventSchedulerAnomalyKind)> = card
        .scheduler
        .anomalies
        .iter()
        .map(|anomaly| (anomaly.card_id.clone(), anomaly.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (
                card_id_anki(REVIEW_CARD_LEARNED),
                EventSchedulerAnomalyKind::ReviewAfterNow
            ),
            (
                card_id_anki(REVIEW_CARD_LEARNED),
                EventSchedulerAnomalyKind::ShownAfterNow
            ),
        ]
    );
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = review_of(
        &session
            .review_grade(Grade::Good, false, 3, 4, vec![])
            .unwrap()
            .event,
    );
    assert_eq!(review.scheduler.anomalies, card.scheduler.anomalies);
}

#[test]
fn nothing_to_show_names_when_there_will_be() {
    let scene = SessionScene::with_fixture(&{
        let mut fixture = support::AnkiFixture::review_deck();
        fixture
            .cards
            .retain(|card| card.id == REVIEW_CARD_LEARNED || card.did != FIXTURE_DECK_TURKISH);
        fixture
    });
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    let count = events_count(&mut session);
    match session.review_next(false).unwrap() {
        SessionNext::BelowGood(below) => {
            panic!("not asked to stop below a good time, got {below:?}")
        }
        SessionNext::Nothing(nothing) => {
            let at = nothing
                .nothing
                .next_at_ms
                .expect("the card will cross again");
            assert!(at > scene.clock.peek());
            assert_eq!(nothing.nothing.any_at_ms(), Some(at));
            assert_eq!(nothing.nothing.lapse_returns.pending, 0);
        }
        SessionNext::Presented(card) => panic!("nothing should be due, got {}", card.card_id),
    }
    assert_eq!(session.phase(), SessionPhase::Idle);
    assert_eq!(events_count(&mut session), count);
}

#[test]
fn a_restart_with_a_card_up_writes_nothing() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let count = events_count(&mut session);
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Stuck, 2, vec![])
        .unwrap();
    drop(session);
    let mut session = scene.session_bare();
    assert_eq!(events_count(&mut session), count);
    assert_eq!(session.phase(), SessionPhase::Idle);
    assert_eq!(
        presented(session.review_next(false).unwrap()).card_id,
        card_id_anki(REVIEW_CARD_LEARNED)
    );
}

/// Changes to what the session is built from while a card is up: the card stays up and can be finished; its review records the decision as it was made and the content as it was shown; the next decision uses the change.
#[test]
fn changes_while_a_card_is_up_leave_the_card_finishable() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let (model_before, import_before) = ids(&mut session);
    let card = up(&mut session);
    session
        .settings_set(&support::settings_scheduler(Some(0.5), Some(1_000)))
        .unwrap();
    session.deck_handover(FIXTURE_DECK_DEFAULT).unwrap();
    session.anki_import(&scene.scene.collection).unwrap();
    session.model_load_frozen(&scene.frozen).unwrap();
    assert_eq!(session.phase(), SessionPhase::Shown);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = review_of(
        &session
            .review_grade(Grade::Good, false, 3, 4, vec![])
            .unwrap()
            .event,
    );
    assert_eq!(review.scheduler, card.scheduler);
    assert_eq!(
        review.scheduler.recall_threshold,
        SETTINGS_RECALL_THRESHOLD_DEFAULT
    );
    assert_eq!(review.scheduler.model_fit_event_id, model_before);
    assert_eq!(review.content.import_event_id, import_before);
    let next = presented(session.review_next(false).unwrap());
    assert_eq!(next.scheduler.recall_threshold, 0.5);
    assert_ne!(next.scheduler.model_fit_event_id, model_before);
    assert_schedulable(&mut session);
}

#[test]
fn a_failed_append_changes_nothing_and_the_step_can_be_retried() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![lapse(1, None)])
        .unwrap();
    let count = events_count(&mut session);
    support::log_append_fail(&scene.scene.data, true);
    assert!(
        session
            .review_grade(Grade::Good, false, 3, 4, vec![lapse(2, None)])
            .is_err()
    );
    assert_eq!(session.phase(), SessionPhase::Revealed);
    support::log_append_fail(&scene.scene.data, false);
    let written = session
        .review_grade(Grade::Good, false, 3, 4, vec![lapse(2, None)])
        .unwrap();
    assert_eq!(events_count(&mut session), count + 1);
    assert_eq!(
        review_of(&written.event).focus_lapses,
        vec![lapse(1, None), lapse(2, None)],
        "the failed attempt left nothing behind"
    );
    assert_schedulable(&mut session);
}

#[test]
fn a_failed_refresh_after_a_written_review_is_reported_not_an_error() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session.fault_refresh_next();
    let written = session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    assert!(written.refresh_problem.is_some());
    assert_eq!(session.phase(), SessionPhase::Idle);
    assert_eq!(session.review_last(), Some(written.event.event_id.as_str()));
    // The session rebuilt from the log: the reviewed card is not offered again.
    assert_eq!(
        presented(session.review_next(false).unwrap()).card_id,
        card_id_anki(REVIEW_CARD_NEW_EARLY)
    );
    assert_schedulable(&mut session);
}

#[test]
fn scripted_reviews_are_marked_and_counted_apart() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    session.scripted_set(true);
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = review_of(
        &session
            .review_grade(Grade::Good, false, 3, 4, vec![])
            .unwrap()
            .event,
    );
    assert_eq!(review.scripted, Some(true));
    session.scripted_set(false);
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    let status = session.status().unwrap();
    assert_eq!((status.reviews, status.reviews_scripted), (2, 1));
}

#[test]
fn session_errors_have_stable_codes_and_serialise() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    let report = session.review_next(false).unwrap_err().report();
    assert_eq!(
        (report.kind.as_str(), report.code.as_str()),
        ("user", "import-none")
    );
    assert!(!report.message.is_empty());
    session.anki_import(&scene.scene.collection).unwrap();
    let report = session.review_shown(1).unwrap_err().report();
    assert_eq!(
        (report.kind.as_str(), report.code.as_str()),
        ("transition", "session-transition")
    );
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["code"], "session-transition");
}

#[test]
fn the_media_resolver_is_shared_across_threads_and_follows_imports() {
    let scene = SessionScene::new();
    scene.scene.media_put("house.jpg", b"one");
    let mut session = scene.session();
    let resolver = session.media_resolver().unwrap();
    let base = ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap();
    let on_another_thread = {
        let resolver = resolver.clone();
        std::thread::spawn(move || resolver.resolve("house.jpg").map(|path| path.to_path_buf()))
    };
    let path = on_another_thread
        .join()
        .unwrap()
        .expect("house.jpg is stored");
    assert_eq!(std::fs::read(&path).unwrap(), b"one");
    assert_eq!(
        resolver.resolve_url(&base, &base.url("house.jpg")),
        Some(path.as_path())
    );
    assert_eq!(
        resolver.resolve_url(&base, "https://example.com/house.jpg"),
        None
    );
    assert_eq!(resolver.resolve("gone.png"), None);
    scene.scene.media_put("house.jpg", b"two");
    session.anki_import(&scene.scene.collection).unwrap();
    let after = session.media_resolver().unwrap();
    assert_eq!(
        std::fs::read(after.resolve("house.jpg").unwrap()).unwrap(),
        b"two"
    );
    assert_eq!(
        resolver.resolve("house.jpg"),
        Some(path.as_path()),
        "a resolver is a snapshot"
    );
}

#[test]
fn an_import_prepared_on_another_thread_commits_while_reviews_go_on() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let paths = session.store().paths().clone();
    let collection = scene.scene.collection.clone();
    std::thread::scope(|scope| {
        let preparing = scope.spawn(|| ezber_core::store::anki_import_prepare(&paths, &collection));
        up(&mut session);
        session
            .review_reveal(EventRevealButton::Show, 2, vec![])
            .unwrap();
        session
            .review_grade(Grade::Good, false, 3, 4, vec![])
            .unwrap();
        let prepared = preparing.join().unwrap().unwrap();
        session.anki_import_commit(prepared).unwrap();
    });
    assert_eq!(session.store().ledger().unwrap().imports.len(), 2);
    assert_schedulable(&mut session);
}

#[test]
fn the_record_says_why_the_card_was_picked_and_why_each_candidate_was_on_offer() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let card = up(&mut session);
    let scheduler = &card.scheduler;
    assert_eq!(scheduler.pick_reason, Some(EventSchedulerReason::Due));
    assert_eq!(scheduler.rank, Some(0));
    let reasons: Vec<Option<EventSchedulerReason>> = scheduler
        .candidates
        .iter()
        .map(|candidate| candidate.reason.clone())
        .collect();
    assert_eq!(
        reasons,
        [
            Some(EventSchedulerReason::Due),
            Some(EventSchedulerReason::New),
            Some(EventSchedulerReason::New)
        ],
        "every card on offer, new cards after the due one"
    );
    assert_constants_recorded(scheduler);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = review_of(
        &session
            .review_grade(Grade::Good, false, 3, 4, vec![])
            .unwrap()
            .event,
    );
    assert_eq!(&review.scheduler, scheduler);
    let asked = presented(session.review_new().unwrap());
    assert_eq!(
        (
            asked.scheduler.pick_reason.clone(),
            asked.scheduler.user_override
        ),
        (Some(EventSchedulerReason::New), true)
    );
    session.review_abandon(None, vec![]).unwrap();
    // With nothing due, the scheduler picks a new card of its own.
    scene.clock.advance(60_000);
    let own = presented(session.review_next(false).unwrap());
    assert_eq!(
        (
            own.scheduler.pick_reason.clone(),
            own.scheduler.user_override
        ),
        (Some(EventSchedulerReason::New), false)
    );
    assert!(
        !own.scheduler.candidates.is_empty()
            && own
                .scheduler
                .candidates
                .iter()
                .all(
                    |candidate| candidate.reason == Some(EventSchedulerReason::New)
                        && candidate.predicted_recall.is_none()
                )
    );
}

#[test]
fn a_grade_records_its_guess_mark_and_a_stuck_press_has_none() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut marks = Vec::new();
    for (button, guessed) in [
        (EventRevealButton::Show, true),
        (EventRevealButton::Show, false),
        (EventRevealButton::Stuck, false),
    ] {
        scene.clock.advance(3 * 365 * support::DAY_MS);
        up(&mut session);
        session.review_reveal(button.clone(), 2, vec![]).unwrap();
        let written = if button == EventRevealButton::Show {
            session.review_grade(Grade::Good, guessed, 3, 4, vec![])
        } else {
            session.review_continue(3, 4, vec![])
        }
        .unwrap();
        marks.push((
            review_of(&written.event).guessed,
            session.review_previous().unwrap().guessed,
        ));
    }
    assert_eq!(
        marks,
        [(Some(true), true), (Some(false), false), (None, false)]
    );
}

/// A scene whose learned card has just been reviewed with `grade`, marked as a guess or not; the review's event id.
fn learned_reviewed(grade: Grade, guessed: bool) -> (SessionScene, Session, String) {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let card = up(&mut session);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let review = session
        .review_grade(grade, guessed, 3, 4, vec![])
        .unwrap()
        .event;
    (scene, session, review.event_id)
}

fn memory_bits(session: &mut Session) -> (usize, i64, u32, u32, u32) {
    let memory = session
        .predict(REVIEW_CARD_LEARNED)
        .unwrap()
        .memory
        .unwrap();
    (
        memory.reviews,
        memory.last_review_ms,
        memory.stability.to_bits(),
        memory.stability_fast.to_bits(),
        memory.difficulty.to_bits(),
    )
}

#[test]
fn a_guessed_pass_counts_as_not_recalled_and_clearing_the_mark_restores_the_pass() {
    let (_scene, mut guessed, review_id) = learned_reviewed(Grade::Good, true);
    let (_failed_scene, mut failed, _) = learned_reviewed(Grade::Again, false);
    let (_passed_scene, mut passed, _) = learned_reviewed(Grade::Good, false);
    assert_eq!(
        memory_bits(&mut guessed),
        memory_bits(&mut failed),
        "the model sees a failure, bit for bit"
    );
    let prediction = guessed.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!((prediction.reviews_guessed, prediction.lapses), (1, 1));
    assert_eq!(guessed.status().unwrap().reviews_guessed, 1);
    assert_schedulable(&mut guessed);
    // Clearing the mark alone writes just that, and the pressed grade counts.
    let cleared = guessed
        .review_correct(&review_id, None, Some(false))
        .unwrap()
        .event;
    let mut payload: serde_json::Value = serde_json::from_str(&cleared.payload).unwrap();
    payload.as_object_mut().unwrap().remove("client");
    assert_eq!(
        payload,
        serde_json::json!({"review_event_id": review_id, "guessed": false})
    );
    assert!(!guessed.review_previous().unwrap().guessed);
    assert_eq!(memory_bits(&mut guessed), memory_bits(&mut passed));
    assert_eq!(guessed.predict(REVIEW_CARD_LEARNED).unwrap().lapses, 0);
    assert_schedulable(&mut guessed);
}

#[test]
fn a_correction_changes_something_and_never_marks_a_stuck_press_as_a_guess() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let graded = session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap()
        .event;
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Stuck, 2, vec![])
        .unwrap();
    let stuck = session.review_continue(3, 4, vec![]).unwrap().event;
    let count = events_count(&mut session);
    assert!(matches!(
        error_user(session.review_correct(&graded.event_id, None, None)),
        ErrorUser::CorrectionEmpty
    ));
    // A stuck press has no mark to set, nor one to clear.
    for mark in [true, false] {
        assert!(matches!(
            error_user(session.review_correct(&stuck.event_id, None, Some(mark))),
            ErrorUser::GuessStuck { .. }
        ));
    }
    assert_eq!(events_count(&mut session), count, "nothing was written");
    session
        .review_correct(&graded.event_id, None, Some(true))
        .unwrap();
    // Graded, a stuck press can be a guess; clearing a mark is always possible.
    session
        .review_correct(&stuck.event_id, Some(Grade::Hard), Some(true))
        .unwrap();
    assert!(session.review_previous().unwrap().guessed);
    session
        .review_correct(&stuck.event_id, None, Some(false))
        .unwrap();
    assert_schedulable(&mut session);
}

#[test]
fn every_setting_is_stated_in_force_and_checked_before_it_is_written() {
    use ezber_core::settings::{SETTINGS_AMOUNT_MAX_MINUTES_DEFAULT, SettingsChange};
    let scene = SessionScene::new();
    let mut session = scene.session();
    let written = session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(25.0),
            efficiency_low: Some(0.3),
            ..Default::default()
        })
        .unwrap()
        .event;
    let settings = session.settings().unwrap();
    assert_eq!(
        (settings.daily_target_minutes, settings.efficiency_low),
        (25.0, 0.3)
    );
    assert_eq!(
        settings.amount_max_minutes,
        SETTINGS_AMOUNT_MAX_MINUTES_DEFAULT
    );
    assert_eq!(
        (
            settings.scheduler_event_id.clone(),
            settings.indicator_event_id.clone()
        ),
        (
            Some(written.event_id.clone()),
            Some(written.event_id.clone())
        )
    );
    let payload: serde_json::Value = serde_json::from_str(&written.payload).unwrap();
    for field in [
        "recall_threshold",
        "reshow_gap_ms",
        "amount_min_minutes",
        "amount_max_minutes",
        "urgent_reference_multiple",
        "daily_target_minutes",
        "efficiency_good",
        "efficiency_fair",
        "efficiency_low",
    ] {
        assert!(payload.get(field).is_some(), "{field} in {payload}");
    }
    let count = events_count(&mut session);
    for change in [
        SettingsChange {
            amount_min_minutes: Some(40.0),
            ..Default::default()
        },
        SettingsChange {
            efficiency_fair: Some(0.95),
            ..Default::default()
        },
        SettingsChange {
            urgent_reference_multiple: Some(-1.0),
            ..Default::default()
        },
        // Larger than any day: refused by this writer, though a reader takes it.
        SettingsChange {
            daily_target_minutes: Some(1_441.0),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            error_user(session.settings_set(&change)),
            ErrorUser::SettingsInvalid { .. }
        ));
    }
    assert_eq!(events_count(&mut session), count);
    assert_schedulable(&mut session);
}

#[test]
fn a_prediction_counts_lapses_without_first_exposures() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    // The learned card's Anki run opened with a pass, so it has no first exposure; a stuck press now is its first lapse.
    let before = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!((before.lapses, before.first_exposures), (0, 0));
    up(&mut session);
    session
        .review_reveal(EventRevealButton::Stuck, 2, vec![])
        .unwrap();
    session.review_continue(3, 4, vec![]).unwrap();
    let after = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!((after.lapses, after.first_exposures), (1, 0));
    // A new card's first showing, stuck, is an exposure, not a lapse.
    let card = presented(session.review_new().unwrap());
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Stuck, 2, vec![])
        .unwrap();
    session.review_continue(3, 4, vec![]).unwrap();
    let new = session
        .predict(ezber_core::event::card_id_anki_parse(&card.card_id).unwrap())
        .unwrap();
    assert_eq!((new.lapses, new.first_exposures), (0, 1));
}

/// Reveals the card up and grades it; the review written.
fn answer(session: &mut Session, grade: Grade) -> EventRecord {
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(grade, false, 3, 4, vec![])
        .unwrap()
        .event
}

fn lapse_returns(session: &mut Session) -> ezber_core::scheduler::SchedulerLapseReturns {
    session
        .peek(SchedulerAsk::Next)
        .unwrap()
        .decision
        .survey
        .lapse_returns()
}

/// How the learned card stands now: on offer with a reason, or waiting with why.
fn learned_standing(
    session: &mut Session,
) -> Result<ezber_core::scheduler::SchedulerReason, ezber_core::scheduler::SchedulerWait> {
    let survey = session.peek(SchedulerAsk::Next).unwrap().decision.survey;
    let card_id = card_id_anki(REVIEW_CARD_LEARNED);
    if let Some(offered) = survey
        .offered
        .iter()
        .find(|offered| offered.card_id == card_id)
    {
        return Ok(offered.offer.reason());
    }
    Err(survey
        .waiting
        .iter()
        .find(|waiting| waiting.card_id == card_id)
        .expect("the learned card is eligible")
        .wait)
}

/// Fails the learned card, years after its last review: a lapse. Returns when it was answered.
fn learned_lapse(session: &mut Session) -> i64 {
    let card = up(session);
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    let lapse = review_of(&answer(session, Grade::Again));
    lapse.answered_received_ms.unwrap()
}

#[test]
fn a_lapse_in_ezber_returns_ten_minutes_later_once_with_every_card_on_offer_recorded() {
    use ezber_core::scheduler::{SCHEDULER_LAPSE_RETURN_MS, SchedulerLapseReturns};
    let scene = SessionScene::new();
    let mut session = scene.session();
    let lapse_ms = learned_lapse(&mut session);
    assert_eq!(
        lapse_returns(&mut session),
        SchedulerLapseReturns {
            pending: 1,
            first_at_ms: Some(lapse_ms + SCHEDULER_LAPSE_RETURN_MS)
        }
    );
    // Meanwhile the new cards come.
    let meanwhile = presented(session.review_next(false).unwrap());
    assert_eq!(meanwhile.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    session.review_abandon(None, vec![]).unwrap();
    scene.clock.set(lapse_ms + SCHEDULER_LAPSE_RETURN_MS);
    let back = up(&mut session);
    assert_eq!(back.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    let scheduler = &back.scheduler;
    assert_eq!(
        (
            scheduler.pick.clone(),
            scheduler.pick_reason.clone(),
            scheduler.rank,
            scheduler.user_override
        ),
        (
            EventSchedulerPick::Review,
            Some(EventSchedulerReason::LapseReturn),
            None,
            false
        )
    );
    let listed: Vec<(String, Option<EventSchedulerReason>, bool)> = scheduler
        .candidates
        .iter()
        .map(|candidate| {
            (
                candidate.card_id.clone(),
                candidate.reason.clone(),
                candidate.predicted_recall.is_some(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (
                card_id_anki(REVIEW_CARD_LEARNED),
                Some(EventSchedulerReason::LapseReturn),
                true
            ),
            (
                card_id_anki(REVIEW_CARD_NEW_EARLY),
                Some(EventSchedulerReason::New),
                false
            ),
            (
                card_id_anki(REVIEW_CARD_NEW_LATE),
                Some(EventSchedulerReason::New),
                false
            ),
        ]
    );
    assert_eq!(
        scheduler.predicted_recall,
        scheduler.candidates[0].predicted_recall
    );
    assert_constants_recorded(scheduler);
    // Written, so the writer's checks passed; and the return is over once it is answered.
    let review = review_of(&answer(&mut session, Grade::Good));
    assert_eq!(&review.scheduler, scheduler);
    assert_eq!(lapse_returns(&mut session).pending, 0);
    assert_eq!(
        learned_standing(&mut session),
        Err(ezber_core::scheduler::SchedulerWait::ReshowGap)
    );
    assert_schedulable(&mut session);
}

#[test]
fn a_lapse_returns_after_thirty_showings_of_other_cards_when_they_come_sooner() {
    use ezber_core::scheduler::{
        SCHEDULER_LAPSE_RETURN_MS, SCHEDULER_LAPSE_RETURN_SHOWINGS, SchedulerWait,
    };
    let scene = SessionScene::new();
    let mut session = scene.session();
    // No re-show gap, so the two new cards can be shown again and again.
    session
        .settings_set(&support::settings_scheduler(None, Some(0)))
        .unwrap();
    let lapse_ms = learned_lapse(&mut session);
    for showings in 0..SCHEDULER_LAPSE_RETURN_SHOWINGS {
        let survey = session.peek(SchedulerAsk::Next).unwrap().decision.survey;
        let waiting = survey
            .waiting
            .iter()
            .find(|waiting| waiting.card_id == card_id_anki(REVIEW_CARD_LEARNED))
            .expect("the lapse waits");
        assert!(
            matches!(waiting.wait, SchedulerWait::LapseReturn { showings_since, .. } if showings_since == showings),
            "{waiting:?} after {showings} showings"
        );
        if showings == 3 {
            // A card taken down before it was shown is no showing.
            presented(session.review_next(false).unwrap());
            session.review_abandon(None, vec![]).unwrap();
        }
        let other = presented(session.review_next(false).unwrap());
        assert_ne!(other.card_id, card_id_anki(REVIEW_CARD_LEARNED));
        session.review_shown(1).unwrap();
        session.review_abandon(None, vec![]).unwrap();
        assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    }
    assert!(scene.clock.peek() < lapse_ms + SCHEDULER_LAPSE_RETURN_MS);
    let back = presented(session.review_next(false).unwrap());
    assert_eq!(
        (back.card_id, back.scheduler.pick_reason),
        (
            card_id_anki(REVIEW_CARD_LEARNED),
            Some(EventSchedulerReason::LapseReturn)
        )
    );
}

/// The learned card's lapse return, if one is waiting: the showings of other cards since its lapse.
fn learned_lapse_showings(session: &mut Session) -> Option<u64> {
    use ezber_core::scheduler::SchedulerWait;
    let survey = session.peek(SchedulerAsk::Next).unwrap().decision.survey;
    survey
        .waiting
        .iter()
        .find(|waiting| waiting.card_id == card_id_anki(REVIEW_CARD_LEARNED))
        .and_then(|waiting| match waiting.wait {
            SchedulerWait::LapseReturn { showings_since, .. } => Some(showings_since),
            _ => None,
        })
}

#[test]
fn a_correction_that_makes_or_unmakes_a_lapse_starts_or_ends_its_return() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    up(&mut session);
    let review = answer(&mut session, Grade::Good).event_id;
    assert_eq!(lapse_returns(&mut session).pending, 0);
    // Two showings of other cards after the review.
    for _ in 0..2 {
        presented(session.review_next(false).unwrap());
        session.review_shown(1).unwrap();
        session.review_abandon(None, vec![]).unwrap();
    }
    // A lapse made by a correction is the review's, so it counts the showings since the review's place in the log, not the correction's.
    for (grade, guessed, showings) in [
        (Some(Grade::Again), None, Some(2)),
        (Some(Grade::Good), None, None),
        (None, Some(true), Some(2)),
        (None, Some(false), None),
    ] {
        session.review_correct(&review, grade, guessed).unwrap();
        assert_eq!(
            learned_lapse_showings(&mut session),
            showings,
            "{grade:?} {guessed:?}"
        );
        assert_eq!(
            lapse_returns(&mut session).pending,
            usize::from(showings.is_some())
        );
        assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    }
    // And a fresh session agrees.
    session
        .review_correct(&review, Some(Grade::Again), None)
        .unwrap();
    let mut fresh = Session::new(
        session.into_store(),
        ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    assert_eq!(learned_lapse_showings(&mut fresh), Some(2));
}

#[test]
fn a_pending_lapse_return_outlasts_a_restart_and_waits_however_long() {
    use ezber_core::scheduler::SCHEDULER_LAPSE_RETURN_MS;
    let scene = SessionScene::new();
    let mut session = scene.session();
    let lapse_ms = learned_lapse(&mut session);
    let mut fresh = Session::new(
        session.into_store(),
        ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    assert_eq!(
        lapse_returns(&mut fresh).first_at_ms,
        Some(lapse_ms + SCHEDULER_LAPSE_RETURN_MS)
    );
    // The owner stopped for three days: it is the first card when he is back, still as its lapse return.
    scene.clock.set(lapse_ms + 3 * support::DAY_MS);
    let back = presented(fresh.review_next(false).unwrap());
    assert_eq!(
        (back.card_id, back.scheduler.pick_reason),
        (
            card_id_anki(REVIEW_CARD_LEARNED),
            Some(EventSchedulerReason::LapseReturn)
        )
    );
}

#[test]
fn working_ahead_puts_up_a_card_not_yet_due_as_the_user_s_request() {
    use ezber_core::model::{MODEL_DEFAULT_PARAMETERS, Model};
    use ezber_core::scheduler::SCHEDULER_AHEAD_RECALL_MAX;
    let scene = SessionScene::with_fixture(&{
        let mut fixture = support::AnkiFixture::review_deck();
        fixture
            .cards
            .retain(|card| card.id == REVIEW_CARD_LEARNED || card.did != FIXTURE_DECK_TURKISH);
        fixture
    });
    let mut session = scene.session();
    up(&mut session);
    answer(&mut session, Grade::Good);
    // When the card's recall falls below the ahead limit, and below the threshold, by the model in use (the frozen file holds the defaults).
    let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
    let inputs = ezber_core::card_history::collection_inputs(session.store()).unwrap();
    let history = inputs.inputs.cards[&REVIEW_CARD_LEARNED]
        .history(REVIEW_CARD_LEARNED)
        .unwrap();
    let run = history.current().unwrap();
    let state = model.state(run.run()).unwrap();
    let crossing_ms = |threshold: f32| {
        model
            .crossing_time(&state, threshold)
            .moment_ms(run.last_review_ms())
            .unwrap()
    };
    let (ahead_at_ms, due_at_ms) = (
        crossing_ms(SCHEDULER_AHEAD_RECALL_MAX),
        crossing_ms(SETTINGS_RECALL_THRESHOLD_DEFAULT),
    );
    assert!(ahead_at_ms > run.last_review_ms() + SETTINGS_RESHOW_GAP_MS_DEFAULT);
    assert!(ahead_at_ms < due_at_ms);
    let nothing_at = |next: SessionNext| match next {
        SessionNext::BelowGood(below) => {
            panic!("not asked to stop below a good time, got {below:?}")
        }
        SessionNext::Nothing(nothing) => nothing.nothing.next_at_ms,
        SessionNext::Presented(card) => panic!("nothing should be up, got {card:?}"),
    };
    assert_eq!(
        nothing_at(session.review_next(false).unwrap()),
        Some(due_at_ms)
    );
    assert_eq!(
        nothing_at(session.review_ahead().unwrap()),
        Some(ahead_at_ms)
    );
    scene.clock.set(ahead_at_ms);
    assert_eq!(
        nothing_at(session.review_next(false).unwrap()),
        Some(due_at_ms)
    );
    let ahead = presented(session.review_ahead().unwrap());
    let scheduler = &ahead.scheduler;
    assert_eq!(ahead.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    assert_eq!(
        (
            scheduler.pick.clone(),
            scheduler.pick_reason.clone(),
            scheduler.rank,
            scheduler.user_override
        ),
        (
            EventSchedulerPick::Review,
            Some(EventSchedulerReason::Ahead),
            None,
            true
        )
    );
    let recall = scheduler.predicted_recall.unwrap();
    assert!(
        (SETTINGS_RECALL_THRESHOLD_DEFAULT..SCHEDULER_AHEAD_RECALL_MAX).contains(&recall),
        "{recall}"
    );
    assert_eq!(scheduler.candidates.len(), 1);
    assert_eq!(
        scheduler.candidates[0].reason,
        Some(EventSchedulerReason::Ahead)
    );
    assert_constants_recorded(scheduler);
    session.review_shown(1).unwrap();
    let review = review_of(&answer(&mut session, Grade::Good));
    assert_eq!(&review.scheduler, scheduler);
    assert_schedulable(&mut session);
}

#[test]
fn a_failed_lapse_return_waits_for_the_spacing_again_and_a_pass_ends_it() {
    use ezber_core::scheduler::{SCHEDULER_LAPSE_RETURN_MS, SchedulerWait};
    let scene = SessionScene::with_fixture(&{
        let mut fixture = support::AnkiFixture::review_deck();
        fixture
            .cards
            .retain(|card| card.id == REVIEW_CARD_LEARNED || card.did != FIXTURE_DECK_TURKISH);
        fixture
    });
    let mut session = scene.session();
    let lapse_ms = learned_lapse(&mut session);
    scene.clock.set(lapse_ms + SCHEDULER_LAPSE_RETURN_MS);
    let back = up(&mut session);
    assert_eq!(
        back.scheduler.pick_reason,
        Some(EventSchedulerReason::LapseReturn)
    );
    let failed_ms = review_of(&answer(&mut session, Grade::Again))
        .answered_received_ms
        .unwrap();
    // Well past the re-show gap, and due by the model: still waiting, for the spacing from the failed return.
    scene.clock.set(failed_ms + 5 * 60_000);
    assert!(matches!(
        learned_standing(&mut session),
        Err(SchedulerWait::LapseReturn { failed_ms: at, .. }) if at == failed_ms
    ));
    assert!(matches!(
        session.review_next(false).unwrap(),
        SessionNext::Nothing(_)
    ));
    scene.clock.set(failed_ms + SCHEDULER_LAPSE_RETURN_MS);
    let again = up(&mut session);
    assert_eq!(
        again.scheduler.pick_reason,
        Some(EventSchedulerReason::LapseReturn)
    );
    answer(&mut session, Grade::Good);
    assert_eq!(lapse_returns(&mut session).pending, 0);
    assert_schedulable(&mut session);
}

#[test]
fn a_record_s_full_survey_is_worked_out_again_from_the_log_before_it() {
    use ezber_core::event::{EVENT_PACED_REASONS, EventSchedulerReason};
    use ezber_core::scheduler::SchedulerChoice;
    let scene = SessionScene::new();
    let mut session = scene.session();
    // A due pick that lapses; a new card the scheduler picks with study already counted against the day's target, failed; one asked for, passed; then the learner, the confirmation and the lapse's return as they come, and a card ahead of time.
    let lapse_ms = learned_lapse(&mut session);
    let own = up(&mut session);
    assert_eq!(own.scheduler.pick_reason, Some(EventSchedulerReason::New));
    assert!(
        session
            .peek(SchedulerAsk::Next)
            .unwrap()
            .decision
            .survey
            .intake
            .study_minutes
            > 0.0
    );
    answer(&mut session, Grade::Again);
    presented(session.review_new().unwrap());
    session.review_shown(1).unwrap();
    answer(&mut session, Grade::Good);
    scene.clock.set(lapse_ms + 11 * 60_000);
    let mut ahead_done = false;
    for _ in 0..20 {
        match session.review_next(false).unwrap() {
            SessionNext::BelowGood(below) => {
                panic!("not asked to stop below a good time, got {below:?}")
            }
            SessionNext::Presented(_) => {
                session.review_shown(1).unwrap();
                answer(&mut session, Grade::Good);
            }
            SessionNext::Nothing(nothing) => {
                let nothing = nothing.nothing;
                if nothing.learners.waiting > 0 || nothing.lapse_returns.pending > 0 {
                    scene.clock.set(
                        [
                            nothing.learners.first_at_ms,
                            nothing.lapse_returns.first_at_ms,
                        ]
                        .into_iter()
                        .flatten()
                        .min()
                        .unwrap(),
                    );
                    continue;
                }
                match session.review_ahead().unwrap() {
                    SessionNext::BelowGood(below) => {
                        panic!("not asked to stop below a good time, got {below:?}")
                    }
                    SessionNext::Presented(card) => {
                        assert_eq!(
                            card.scheduler.pick_reason,
                            Some(EventSchedulerReason::Ahead)
                        );
                        session.review_shown(1).unwrap();
                        answer(&mut session, Grade::Good);
                        ahead_done = true;
                        break;
                    }
                    SessionNext::Nothing(nothing) => {
                        scene.clock.set(nothing.nothing.next_at_ms.unwrap())
                    }
                }
            }
        }
    }
    assert!(ahead_done);
    let events = session.store().events().unwrap();
    drop(session);
    let mut reasons = Vec::new();
    for event in &events {
        let Ok(EventBody::Review(review)) = event.body() else {
            continue;
        };
        let record = &review.scheduler;
        let reason = record.pick_reason.clone().unwrap();
        reasons.push((reason.clone(), record.user_override));
        let root = tempfile::tempdir().unwrap();
        support::store_copy_before(&scene.scene.data, event.seq, &root.path().join("data"));
        let clock = support::ClockManual::new(record.decided_ms, 1_000);
        let mut again = Session::new(
            support::store_open_clock(&root.path().join("data"), &clock, 9),
            ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
        );
        let ask = match reason {
            EventSchedulerReason::New if record.user_override => SchedulerAsk::New,
            EventSchedulerReason::Ahead => SchedulerAsk::Ahead,
            _ => SchedulerAsk::Next,
        };
        clock.set(record.decided_ms);
        let decision = again.peek(ask).unwrap().decision;
        let survey = &decision.survey;
        assert_eq!(survey.now_ms, record.decided_ms);
        // The record's confirmation delay and assignment are the picked card's, as the rebuilt store works them out.
        let (arm, draw) = {
            let device_id = again.store().device_id().to_string();
            let draw = ezber_core::scheduler::scheduler_confirm_draw(&device_id, &review.card_id);
            (
                ezber_core::scheduler::SchedulerConfirmArm::of_draw(draw),
                draw,
            )
        };
        if let Some(confirm_ms) = record.learning_confirm_ms {
            assert_eq!(confirm_ms, arm.delay_ms(), "seq {}", event.seq);
        }
        if let Some(assignment) = &record.assignment {
            assert_eq!(assignment.draw, Some(draw));
        }
        let SchedulerChoice::Card(pick) = &decision.choice else {
            panic!("seq {}: the pick is made again", event.seq)
        };
        assert_eq!(
            (
                pick.card_id.as_str(),
                pick.place as u64,
                pick.offer.predicted_recall()
            ),
            (
                review.card_id.as_str(),
                record.place.unwrap(),
                record.predicted_recall
            ),
            "seq {}",
            event.seq
        );
        // What the indicator said, for the scheduler's own choice at that moment whatever was asked.
        clock.set(record.decided_ms);
        let indicator = again.peek(SchedulerAsk::Next).unwrap().indicator.unwrap();
        assert_eq!(indicator.now_ms, record.decided_ms);
        assert_eq!(
            record.indicator,
            Some(ezber_core::session::indicator_record(&indicator, pick).unwrap()),
            "seq {}",
            event.seq
        );
        let counts = record.offered_counts.as_ref().unwrap();
        for reason in &EVENT_PACED_REASONS {
            let offered: Vec<(&str, Option<f32>)> = survey
                .offered
                .iter()
                .filter(|offered| EventSchedulerReason::from(offered.offer.reason()) == *reason)
                .map(|offered| (offered.card_id.as_str(), offered.offer.predicted_recall()))
                .collect();
            assert_eq!(counts.count(reason).unwrap(), offered.len() as u64);
            let listed: Vec<(&str, Option<f32>)> = record
                .candidates
                .iter()
                .filter(|candidate| candidate.reason.as_ref() == Some(reason))
                .map(|candidate| (candidate.card_id.as_str(), candidate.predicted_recall))
                .collect();
            assert_eq!(
                listed[..],
                offered[..listed.len()],
                "seq {}: the record lists the first cards on offer for {:?}",
                event.seq,
                reason.as_str()
            );
        }
    }
    for reason in [
        (EventSchedulerReason::Due, false),
        (EventSchedulerReason::New, false),
        (EventSchedulerReason::New, true),
        (EventSchedulerReason::Learning, false),
        (EventSchedulerReason::LearningConfirm, false),
        (EventSchedulerReason::LapseReturn, false),
        (EventSchedulerReason::Ahead, true),
    ] {
        assert!(reasons.contains(&reason), "{reason:?} among {reasons:?}");
    }
}
