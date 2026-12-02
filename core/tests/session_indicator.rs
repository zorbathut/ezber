//! The usefulness indicator in the session: what `peek` and each pick carry, under the reading for deciding whether to start and the one while reviewing, what every review and abandonment records, the reference rate following each of the model, the threshold, the re-show gap and the answer times, and the display states of a sitting.

mod support;

use shuhari_core::answer_time::AnswerSecondsSource;
use shuhari_core::event::{
    EventBody, EventIndicatorLevel, EventIndicatorMinimum, EventRevealButton, EventSchedulerReason,
};
use shuhari_core::history::Grade;
use shuhari_core::indicator::{
    Indicator, IndicatorLevel, IndicatorMinimum, IndicatorReference, IndicatorUnfinished,
};
use shuhari_core::scheduler::{SchedulerAsk, SchedulerChoice};
use shuhari_core::session::{
    Session, SessionNext, SessionPhase, SessionPresented, indicator_record, indicator_record_again,
};
use shuhari_core::settings::SettingsChange;
use support::{AnkiFixture, FIT_FLAT_PARAMETERS, FIXTURE_DECK_TURKISH, SessionScene, revlog_kind};

/// The reading for deciding whether to start, as Home and `status` show it.
fn indicator_now(session: &mut Session) -> Indicator {
    indicator_under(session, IndicatorMinimum::Setting)
}

/// The reading while reviewing, as each pick carries it.
fn indicator_reviewing(session: &mut Session) -> Indicator {
    indicator_under(session, IndicatorMinimum::Zero)
}

fn indicator_under(session: &mut Session, minimum: IndicatorMinimum) -> Indicator {
    session
        .peek(SchedulerAsk::Next, minimum)
        .unwrap()
        .indicator
        .unwrap()
}

fn presented(next: SessionNext) -> SessionPresented {
    match next {
        SessionNext::Presented(presented) => *presented,
        SessionNext::Nothing(nothing) => panic!("expected a card, got {nothing:?}"),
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
    // A due pick: the record keeps the presented reading, the one while reviewing, and the card's own rate. Here every card is urgent, so both readings say work now.
    let reviewing = indicator_reviewing(&mut session);
    assert_eq!(
        (indicator.level, reviewing.level),
        (IndicatorLevel::WorkNow, IndicatorLevel::WorkNow)
    );
    let card = presented(session.review_next().unwrap());
    assert_eq!(card.scheduler.pick_reason, Some(EventSchedulerReason::Due));
    assert_eq!(card.indicator, reviewing);
    let SchedulerChoice::Card(pick) = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .choice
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
    // A new card asked for: the reading for the scheduler's own choice at that moment.
    let new = presented(session.review_new().unwrap());
    assert_eq!(new.indicator, indicator_reviewing(&mut session));
    assert_eq!(new.scheduler.indicator.as_ref().unwrap().u, None);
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
        assert_eq!(indicator.amount_min, Some(EventIndicatorMinimum::Zero));
        records += 1;
    }
    assert_eq!(records, 2);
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
    let _ = presented(session.review_next().unwrap());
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
fn a_first_day_in_a_sitting_is_left_unfinished_beside_the_level_and_returning_cards_come_back() {
    // The plain review deck: one learned card due, two new ones; 2 new cards that fit make 1.3 minutes, under the minimum.
    let scene = SessionScene::new();
    let mut session = scene.session();
    scene.clock.step_set(0);
    let before = indicator_now(&mut session);
    assert_eq!(
        (before.level, before.unfinished, before.returning_soon),
        (IndicatorLevel::BelowGood, None, None)
    );
    assert_eq!(before.new_fit_cards, 2);
    let _ = presented(session.review_new().unwrap());
    answer(&mut session, Grade::Again);
    // Back within the gap: one card in its first day left unfinished, beside the level.
    let after_failure = indicator_now(&mut session);
    assert_eq!(after_failure.level, IndicatorLevel::BelowGood);
    let rest = after_failure.unfinished.unwrap();
    assert_eq!((rest.first_day_cards, rest.returns_cards), (1, 0));
    assert!(rest.minutes() > 0.0);
    let soon = after_failure.returning_soon.unwrap();
    assert_eq!(soon.cards, 1);
    assert!(soon.first_at_ms > after_failure.now_ms);
    // While reviewing, the learned card due and the other new card are work enough, however little: a good time, with the same card left unfinished, which the record says on a pick made then.
    let reviewing = indicator_reviewing(&mut session);
    assert_eq!(
        (reviewing.level, reviewing.unfinished),
        (IndicatorLevel::GoodTime, Some(rest))
    );
    let next = presented(session.review_next().unwrap());
    let recorded = next.scheduler.indicator.unwrap();
    assert_eq!(
        (
            recorded.level,
            recorded.unfinished_cards,
            recorded.unfinished_minutes
        ),
        (
            Some(EventIndicatorLevel::GoodTime),
            Some(1),
            Some(rest.minutes())
        )
    );
    session.review_abandon(None, Vec::new()).unwrap();
    // The deck's intake: one card introduced this week, one left.
    let deck = after_failure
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
fn below_a_good_time_to_start_the_step_still_puts_the_scheduler_s_pick_up_with_the_reading_of_its_own_survey_while_reviewing()
 {
    // The plain review deck: below a good time to start, with the learned card due and two new cards on offer.
    let scene = SessionScene::new();
    let mut session = scene.session();
    scene.clock.step_set(0);
    let before = indicator_now(&mut session);
    assert_eq!(
        (before.level, before.unfinished, before.on_offer_cards),
        (IndicatorLevel::BelowGood, None, 3)
    );
    let shuhari_core::scheduler::SchedulerChoice::Card(pick) = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .choice
    else {
        panic!("a card is on offer")
    };
    let reviewing = indicator_reviewing(&mut session);
    let card = presented(session.review_next().unwrap());
    assert_eq!(
        (card.card_id.as_str(), &card.indicator),
        (pick.card_id.as_str(), &reviewing)
    );
    // The same cards on offer, read while reviewing: a good time.
    assert_eq!(card.indicator.level, IndicatorLevel::GoodTime);
    assert_eq!(
        (card.indicator.amounts, card.indicator.on_offer_cards),
        (before.amounts, before.on_offer_cards)
    );
    assert_eq!(session.phase(), SessionPhase::Presented);
}

#[test]
fn a_record_is_written_again_by_the_rule_it_states_and_one_without_cards_left_unfinished_had_finishing_in_place_of_a_level_below_a_good_time()
 {
    // A real pick and its record; the readings below are that pick's, with the level and the cards left unfinished set, which is all the rule reads.
    let scene = SessionScene::new();
    let mut session = scene.session();
    scene.clock.step_set(0);
    let SchedulerChoice::Card(pick) = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Zero)
        .unwrap()
        .decision
        .choice
    else {
        panic!("a card is on offer")
    };
    let card = presented(session.review_next().unwrap());
    let reading = |level: IndicatorLevel, unfinished: Option<IndicatorUnfinished>| Indicator {
        level,
        unfinished,
        ..card.indicator.clone()
    };
    let returns_only = Some(IndicatorUnfinished {
        returns_cards: 2,
        returns_minutes: 0.3,
        first_day_cards: 0,
        first_day_minutes: 0.0,
    });
    let first_day_only = Some(IndicatorUnfinished {
        returns_cards: 0,
        returns_minutes: 0.0,
        first_day_cards: 1,
        first_day_minutes: 0.5,
    });
    let new = card.scheduler.clone();
    assert!(new.indicator.as_ref().unwrap().unfinished_cards.is_some());
    // Written before cards left unfinished were stated beside the level, and before the minimum was: states neither.
    let mut old = new.clone();
    let recorded = old.indicator.as_mut().unwrap();
    recorded.unfinished_cards = None;
    recorded.unfinished_minutes = None;
    recorded.amount_min = None;
    let again = |record, level, unfinished| {
        let again = indicator_record_again(record, &reading(level, unfinished), &pick).unwrap();
        (
            again.level.unwrap(),
            again.unfinished_cards,
            again.amount_min,
        )
    };
    use EventIndicatorLevel::{BelowGood, Finishing, GoodTime, Stop, WorkNow};
    // The old rule: below a good time, lapse returns on offer alone take the level's place, as cards in their first day do; at a good time or better, or with nothing left unfinished, the level stands.
    for (level, unfinished, expected) in [
        (IndicatorLevel::Stop, returns_only, Finishing),
        (IndicatorLevel::BelowGood, returns_only, Finishing),
        (IndicatorLevel::Stop, first_day_only, Finishing),
        (IndicatorLevel::GoodTime, returns_only, GoodTime),
        (IndicatorLevel::WorkNow, first_day_only, WorkNow),
        (IndicatorLevel::Stop, None, Stop),
        (IndicatorLevel::BelowGood, None, BelowGood),
    ] {
        assert_eq!(
            again(&old, level, unfinished),
            (expected, None, None),
            "{level:?} {unfinished:?}"
        );
    }
    // A record that states them is this version's: the level, the cards left unfinished beside it, the minimum.
    for (level, unfinished) in [
        (IndicatorLevel::Stop, returns_only),
        (IndicatorLevel::BelowGood, first_day_only),
        (IndicatorLevel::GoodTime, returns_only),
        (IndicatorLevel::Stop, None),
    ] {
        let reading = reading(level, unfinished);
        assert_eq!(
            indicator_record_again(&new, &reading, &pick).unwrap(),
            indicator_record(&reading, &pick).unwrap(),
            "{level:?} {unfinished:?}"
        );
    }
    assert_eq!(
        again(&new, IndicatorLevel::Stop, returns_only),
        (Stop, Some(2), Some(EventIndicatorMinimum::Zero))
    );
    // Each rule on its own: a record stating the minimum but not the cards left unfinished keeps the minimum.
    let mut between = new.clone();
    let recorded = between.indicator.as_mut().unwrap();
    recorded.unfinished_cards = None;
    recorded.unfinished_minutes = None;
    assert_eq!(
        again(&between, IndicatorLevel::Stop, returns_only),
        (Finishing, None, Some(EventIndicatorMinimum::Zero))
    );
}

fn recipe_small() -> shuhari_core::efficiency::EfficiencyRecipe {
    shuhari_core::efficiency::EfficiencyRecipe {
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

/// The level the early work alone gives while reviewing: a good time with any card at the good cut-off on offer, and so on down.
fn level_of_early(indicator: &Indicator) -> IndicatorLevel {
    let early = indicator.amounts.early.unwrap();
    if early.good.cards > 0 {
        IndicatorLevel::GoodTime
    } else if early.fair.cards > 0 {
        IndicatorLevel::TakeItOrLeaveIt
    } else if early.low.cards > 0 {
        IndicatorLevel::TimeToBurn
    } else {
        IndicatorLevel::Stop
    }
}

/// The record's level as the indicator's.
fn level_recorded(card: &SessionPresented) -> EventIndicatorLevel {
    card.scheduler
        .indicator
        .as_ref()
        .unwrap()
        .level
        .clone()
        .unwrap()
}

#[test]
fn a_sitting_reads_a_good_time_through_its_last_due_card_under_the_minimum_then_drops_by_the_early_cards_efficiency()
 {
    use shuhari_core::event::EventIndicatorLevel::{GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    let scene = SessionScene::with_fixture(&support::minimum_sitting_fixture());
    let mut session = scene.session();
    support::minimum_sitting_prepare(&scene, &mut session, recipe_small());
    let sitting_from = session.store().events().unwrap().len();
    let picks = support::minimum_sitting(&scene, &mut session);
    let due = picks
        .iter()
        .take_while(|pick| pick.card.scheduler.pick_reason == Some(EventSchedulerReason::Due))
        .count();
    assert!(due >= 2, "{due}");
    for (place, pick) in picks.iter().enumerate() {
        let card = &pick.card;
        // Each card carries the reading while reviewing, and its record says so.
        assert_eq!(card.indicator.minimum, IndicatorMinimum::Zero);
        assert_eq!(
            card.scheduler.indicator.as_ref().unwrap().amount_min,
            Some(EventIndicatorMinimum::Zero)
        );
        // Deciding whether to start, every moment of the sitting is under the minimum of two minutes: below a good time.
        assert_eq!(pick.starting.minimum, IndicatorMinimum::Setting);
        assert!(
            !pick.starting.level.good_or_better(),
            "{place}: {:?}",
            pick.starting.level
        );
        if place < due {
            // A due card on offer, however little, is a good time while reviewing, down to the last.
            assert!(card.indicator.amounts.memory_saving_minutes > 0.0);
            assert!(card.indicator.amounts.memory_saving_minutes < 2.0);
            assert_eq!(level_recorded(card), GoodTime, "{place}");
        } else {
            // Then only cards not yet due: the level is the best of them, by efficiency.
            assert_eq!(
                card.scheduler.pick_reason,
                Some(EventSchedulerReason::Early),
                "{place}"
            );
            assert_eq!(card.indicator.amounts.memory_saving_minutes, 0.0);
            assert_eq!(
                card.indicator.level,
                level_of_early(&card.indicator),
                "{place}"
            );
        }
    }
    let levels: Vec<EventIndicatorLevel> = picks[due..]
        .iter()
        .map(|pick| level_recorded(&pick.card))
        .collect();
    assert_eq!(levels.first(), Some(&GoodTime), "{levels:?}");
    assert_eq!(levels.last(), Some(&Stop), "{levels:?}");
    for level in [TakeItOrLeaveIt, TimeToBurn] {
        assert!(levels.contains(&level), "{level:?} in {levels:?}");
    }
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    // Every record is worked out again, its reading under the minimum it states.
    let events = session.store().events().unwrap();
    drop(session);
    let checked = support::records_rebuilt_check(
        &scene.scene.data,
        &events,
        Some(recipe_small()),
        &mut Default::default(),
    );
    assert!(
        checked
            .iter()
            .all(|checked| checked.minimum == IndicatorMinimum::Zero)
    );
    // The last due card's record, read again to decide whether to start: below a good time.
    let last_due = events[sitting_from..]
        .iter()
        .rfind(|event| matches!(event.body(), Ok(EventBody::Review(review)) if review.scheduler.pick_reason == Some(EventSchedulerReason::Due)))
        .unwrap();
    let EventBody::Review(review) = last_due.body().unwrap() else {
        panic!("a review")
    };
    let before = tempfile::tempdir().unwrap();
    support::store_copy_before(&scene.scene.data, last_due.seq, &before.path().join("data"));
    let clock = support::ClockManual::new(review.scheduler.decided_ms, 0);
    let mut again = Session::new(
        support::store_open_clock(&before.path().join("data"), &clock, 9),
        shuhari_core::template::MediaBase::new(support::SESSION_MEDIA_BASE).unwrap(),
    );
    again.efficiency_recipe_set(recipe_small());
    again
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let reviewing = indicator_reviewing(&mut again);
    let starting = indicator_now(&mut again);
    assert_eq!(reviewing.level, IndicatorLevel::GoodTime);
    assert!(!starting.level.good_or_better(), "{:?}", starting.level);
}

#[test]
fn records_of_the_rule_before_read_against_the_setting_s_minimum_and_without_it_stated_are_worked_out_under_it()
 {
    let mut runs = Vec::new();
    for minimum in [IndicatorMinimum::Zero, IndicatorMinimum::Setting] {
        let scene = SessionScene::with_fixture(&support::minimum_sitting_fixture());
        let mut session = scene.session();
        session.review_minimum_set(minimum);
        support::minimum_sitting_prepare(&scene, &mut session, recipe_small());
        let picks = support::minimum_sitting(&scene, &mut session);
        let words = match minimum {
            IndicatorMinimum::Zero => EventIndicatorMinimum::Zero,
            IndicatorMinimum::Setting => EventIndicatorMinimum::Setting,
        };
        for pick in &picks {
            assert_eq!(pick.card.indicator.minimum, minimum);
        }
        let events = session.store().events().unwrap();
        // Each rule's records say which it is.
        for event in &events {
            let EventBody::Review(review) = event.body().unwrap() else {
                continue;
            };
            assert_eq!(
                review.scheduler.indicator.unwrap().amount_min,
                Some(words.clone())
            );
        }
        drop(session);
        let checked = support::records_rebuilt_check(
            &scene.scene.data,
            &events,
            Some(recipe_small()),
            &mut Default::default(),
        );
        assert!(checked.iter().all(|checked| checked.minimum == minimum));
        let levels: Vec<EventIndicatorLevel> = picks
            .iter()
            .map(|pick| level_recorded(&pick.card))
            .collect();
        runs.push((scene, levels));
    }
    // The same picks, read differently: the due cards a good time while reviewing, below it under the setting's minimum.
    assert_eq!(runs[0].1.len(), runs[1].1.len());
    assert_ne!(runs[0].1, runs[1].1);
    assert_eq!(runs[0].1.first(), Some(&EventIndicatorLevel::GoodTime));
    assert_eq!(runs[1].1.first(), Some(&EventIndicatorLevel::Stop));
    // The rule before with the minimum left out, as records written before the field existed: worked out again against the setting's, and found again.
    let (scene, _) = &runs[1];
    let unstated = tempfile::tempdir().unwrap();
    let unstated_data = unstated.path().join("data");
    support::store_copy_before(&scene.scene.data, i64::MAX, &unstated_data);
    let connection = rusqlite::Connection::open(unstated_data.join("shuhari.db")).unwrap();
    connection
        .execute_batch(
            "DROP TRIGGER event_append_only_update;
             UPDATE event SET payload = json_remove(payload, '$.scheduler.indicator.amount_min') WHERE kind IN ('review', 'review-abandoned');",
        )
        .unwrap();
    drop(connection);
    let events = support::store_open(&unstated_data).events().unwrap();
    let mut reviews = 0;
    for event in &events {
        if let Ok(EventBody::Review(review)) = event.body() {
            assert_eq!(review.scheduler.indicator.unwrap().amount_min, None);
            reviews += 1;
        }
    }
    let checked = support::records_rebuilt_check(
        &unstated_data,
        &events,
        Some(recipe_small()),
        &mut Default::default(),
    );
    assert_eq!(checked.len(), reviews);
    assert!(
        checked
            .iter()
            .all(|checked| checked.minimum == IndicatorMinimum::Setting)
    );
}
