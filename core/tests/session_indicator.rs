//! The usefulness indicator in the session: what `peek` and each pick carry, what every review and abandonment records, the reference rate following each of the model, the threshold, the re-show gap and the answer times, and the display states of a sitting.

mod support;

use ezber_core::answer_time::AnswerSecondsSource;
use ezber_core::event::{EventBody, EventIndicatorLevel, EventRevealButton, EventSchedulerReason};
use ezber_core::history::Grade;
use ezber_core::indicator::{Indicator, IndicatorLevel, IndicatorReference};
use ezber_core::scheduler::{SchedulerAsk, SchedulerChoice};
use ezber_core::session::{Session, SessionNext, SessionPhase, SessionPresented, indicator_record};
use ezber_core::settings::SettingsChange;
use support::{AnkiFixture, FIT_FLAT_PARAMETERS, FIXTURE_DECK_TURKISH, SessionScene, revlog_kind};

fn indicator_now(session: &mut Session) -> Indicator {
    session.peek(SchedulerAsk::Next).unwrap().indicator.unwrap()
}

fn presented(next: SessionNext) -> SessionPresented {
    match next {
        SessionNext::Presented(presented) => *presented,
        SessionNext::Nothing(nothing) => panic!("expected a card, got {nothing:?}"),
        SessionNext::BelowGood(below) => panic!("expected a card, got {below:?}"),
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

/// The wide review deck, with answer times that put the recalled median on a knife's edge: as many passes of 2 seconds as of 4 (a median of 3), and failures of 9, so that one more pass makes it 4.
fn fixture_timed() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck_wide(40);
    for row in &mut fixture.revlog {
        row.time = if row.ease == 1 { 9_000 } else { 4_000 };
    }
    // Only review rows are observations.
    let passes = fixture
        .revlog
        .iter()
        .filter(|row| row.ease > 1 && row.kind == 1)
        .count() as i64;
    let half = passes.max(100);
    for index in 0..(2 * half - passes + 1) {
        let (ease, time) = match index {
            0 => (1, 9_000),
            _ if index <= half => (3, 2_000),
            _ => (3, 4_000),
        };
        let mut row = revlog_kind(
            1_650_000_000_000 + index * 1_000,
            1_640_000_000_000 + index,
            ease,
            1,
        );
        row.time = time;
        fixture.revlog.push(row);
    }
    fixture.revlog.sort_by_key(|row| row.id);
    fixture
}

#[test]
fn every_review_and_abandonment_records_what_the_indicator_said_for_the_scheduler_s_own_choice() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = scene.session();
    scene.clock.step_set(0);
    // Years after the deck's reviews, every learned card is due.
    let indicator = indicator_now(&mut session);
    assert!(
        matches!(
            indicator.reference,
            IndicatorReference::Known { cards: 41, .. }
        ),
        "{:?}",
        indicator.reference
    );
    assert_eq!(indicator.due.len(), 41);
    assert_eq!(indicator.answer.source, AnswerSecondsSource::Default);
    // A due pick: the record keeps the presented reading and the card's own rate.
    let card = presented(session.review_next(false).unwrap());
    assert_eq!(card.scheduler.pick_reason, Some(EventSchedulerReason::Due));
    assert_eq!(card.indicator, indicator);
    let SchedulerChoice::Card(pick) = session.peek(SchedulerAsk::Next).unwrap().decision.choice
    else {
        panic!("a card is on offer")
    };
    let record = card.scheduler.indicator.clone().unwrap();
    assert_eq!(record, indicator_record(&card.indicator, &pick).unwrap());
    assert_eq!(
        record.u,
        Some(card.indicator.due_of(&card.card_id).unwrap().u)
    );
    answer(&mut session, Grade::Good);
    // A new card asked for, and a card ahead of time: the reading for the scheduler's own choice at that moment.
    let new = presented(session.review_new().unwrap());
    assert_eq!(new.indicator, indicator_now(&mut session));
    assert_eq!(new.scheduler.indicator.as_ref().unwrap().u, None);
    session.review_abandon(None, Vec::new()).unwrap();
    let ahead = session.review_ahead().unwrap();
    let ahead = presented(ahead);
    assert_eq!(ahead.indicator, indicator_now(&mut session));
    session.review_abandon(None, Vec::new()).unwrap();
    let events = session.store().events().unwrap();
    let mut records = 0;
    for event in &events {
        let scheduler = match event.body().unwrap() {
            EventBody::Review(review) => review.scheduler,
            EventBody::ReviewAbandoned(abandoned) => abandoned.scheduler,
            _ => continue,
        };
        let indicator = scheduler
            .indicator
            .unwrap_or_else(|| panic!("seq {} records the indicator", event.seq));
        assert!(indicator.level.is_some() && indicator.memory_saving_minutes.is_some());
        records += 1;
    }
    assert_eq!(records, 3);
}

#[test]
fn the_reference_rate_follows_the_model_the_threshold_the_gap_and_the_answer_times() {
    let scene = SessionScene::with_fixture(&fixture_timed());
    let mut session = scene.session();
    scene.clock.step_set(0);
    let first = indicator_now(&mut session);
    assert_eq!(first.answer.source, AnswerSecondsSource::Measured);
    assert_eq!(
        (first.answer.recalled, first.answer.not_recalled),
        (3.0, 9.0)
    );
    let reference = |session: &mut Session| indicator_now(session).reference.u_ref().unwrap();
    let base = reference(&mut session);
    // Peeking again changes nothing.
    assert_eq!(reference(&mut session), base);
    // One more pass moves the recalled median to 4 seconds: a lower rate.
    let _ = presented(session.review_next(false).unwrap());
    session.review_shown(1).unwrap();
    scene.clock.advance(30_000);
    session
        .review_reveal(EventRevealButton::Show, 2, Vec::new())
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, Vec::new())
        .unwrap();
    let after = indicator_now(&mut session);
    assert_eq!(after.answer.recalled, 4.0);
    assert!(
        reference(&mut session) < base,
        "{} against {base}",
        reference(&mut session)
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // The threshold, the re-show gap and the model each change it.
    let mut last = reference(&mut session);
    let changes = [
        // A gap longer than the cards take to come due: each is taken at the end of its gap instead.
        SettingsChange {
            reshow_gap_ms: Some(365 * 86_400_000),
            ..SettingsChange::default()
        },
        SettingsChange {
            reshow_gap_ms: Some(60_000),
            recall_threshold: Some(0.9),
            ..SettingsChange::default()
        },
    ];
    for change in changes {
        session.settings_set(&change).unwrap();
        let now = reference(&mut session);
        assert_ne!(now, last, "{change:?}");
        last = now;
    }
    support::frozen_write(&scene.frozen, &FIT_FLAT_PARAMETERS);
    session.model_load_frozen(&scene.frozen).unwrap();
    assert_ne!(reference(&mut session), last);
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
}

#[test]
fn a_first_day_in_a_sitting_reads_as_finishing_and_returning_cards_as_coming_back() {
    // The plain review deck: one learned card due, two new ones; 2 new cards that fit make 1.3 minutes, under the minimum.
    let scene = SessionScene::new();
    let mut session = scene.session();
    scene.clock.step_set(0);
    let before = indicator_now(&mut session);
    assert_eq!(
        (before.level, before.finishing, before.returning_soon),
        (IndicatorLevel::BelowGood, None, None)
    );
    assert_eq!(before.new_fit_cards, 2);
    let _ = presented(session.review_new().unwrap());
    answer(&mut session, Grade::Again);
    // Back within the gap: finishing one card in learning.
    let finishing = indicator_now(&mut session);
    let rest = finishing.finishing.unwrap();
    assert_eq!(rest.cards, 1);
    assert!(rest.minutes > 0.0);
    let soon = finishing.returning_soon.unwrap();
    assert_eq!(soon.cards, 1);
    assert!(soon.first_at_ms > finishing.now_ms);
    // The record says so on a pick made then.
    let next = presented(session.review_next(false).unwrap());
    assert_eq!(
        next.scheduler.indicator.unwrap().level,
        Some(EventIndicatorLevel::Finishing)
    );
    session.review_abandon(None, Vec::new()).unwrap();
    // The deck's intake: one card introduced this week, one left.
    let deck = finishing
        .decks
        .iter()
        .find(|deck| deck.deck_id == FIXTURE_DECK_TURKISH)
        .unwrap();
    assert_eq!(
        (deck.cards_left, deck.introduced_recent, deck.days_left),
        (1, 1, Some(7.0))
    );
    // Named as Anki shows it.
    assert_eq!(deck.name, "a languages::Türkçe");
    let unseen = before
        .decks
        .iter()
        .find(|deck| deck.deck_id == FIXTURE_DECK_TURKISH)
        .unwrap();
    assert_eq!(
        (
            unseen.cards_left,
            unseen.introduced_recent,
            unseen.days_left
        ),
        (2, 0, None)
    );
}

#[test]
fn asked_to_stop_below_a_good_time_the_step_says_so_from_its_own_survey_and_puts_no_card_up() {
    // The plain review deck: below a good time, with the learned card due and two new cards on offer.
    let scene = SessionScene::new();
    let mut session = scene.session();
    scene.clock.step_set(0);
    let before = indicator_now(&mut session);
    assert_eq!(
        (before.level, before.finishing),
        (IndicatorLevel::BelowGood, None)
    );
    let SessionNext::BelowGood(below) = session.review_next(true).unwrap() else {
        panic!("below a good time")
    };
    assert_eq!(below.indicator, before);
    assert_eq!(below.indicator.on_offer_cards, 3);
    assert_eq!(session.phase(), SessionPhase::Idle);
    // Not asked to stop, the same moment puts the scheduler's pick up, with the same reading.
    let card = presented(session.review_next(false).unwrap());
    assert_eq!(card.indicator, before);
    session.review_abandon(None, Vec::new()).unwrap();
    // Finishing a first day is never stopped.
    let _ = presented(session.review_new().unwrap());
    answer(&mut session, Grade::Again);
    let finishing = presented(session.review_next(true).unwrap());
    assert!(finishing.indicator.finishing.is_some());
    session.review_abandon(None, Vec::new()).unwrap();
    // At a good time or better the step puts a card up.
    let wide = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(40));
    let mut session = wide.session();
    wide.clock.step_set(0);
    let level = indicator_now(&mut session).level;
    assert!(
        matches!(level, IndicatorLevel::WorkNow | IndicatorLevel::GoodTime),
        "{level:?}"
    );
    let _ = presented(session.review_next(true).unwrap());
}
