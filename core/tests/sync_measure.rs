//! What folding a merged log of about 100,000 events costs: reading the ledger (with the fold's sort), building the live state, and answering a card while the store holds an event stamped later than its clock, when every answer drops the live state and the next decision builds it again. A measurement, not a check: `cargo test --release -p shuhari-core --test sync_measure -- --ignored --nocapture`.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::time::Instant;

use shuhari_core::event::EventRevealButton;
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::SchedulerAsk;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::store_event::EventWire;
use support::{
    AnkiFixture, DAY_MS, FIXTURE_DECK_TURKISH, Mailbox, SESSION_START_MS, SessionScene, SyncDevice,
    WIDE_CARD_FIRST,
};

const EVENTS: usize = 100_000;
const CARDS: i64 = 1_000;
const ANSWERS: usize = 20;

fn answer(session: &mut Session) {
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
}

/// Milliseconds per answer over `ANSWERS` answers.
fn answers_ms(session: &mut Session) -> f64 {
    let start = Instant::now();
    for _ in 0..ANSWERS {
        answer(session);
    }
    start.elapsed().as_secs_f64() * 1_000.0 / ANSWERS as f64
}

#[test]
#[ignore]
fn sync_measure_a_merged_log_of_100k_events() {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck_wide(CARDS));
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    answer(&mut a.session);
    let template = a.session.store().events().unwrap().pop().unwrap();
    let template: serde_json::Value = serde_json::from_str(&template.payload).unwrap();
    // Another device's reviews of the deck's cards, a minute apart, ending a day before the first device's clock.
    let start_ms = SESSION_START_MS - DAY_MS - EVENTS as i64 * 60_000;
    let batch: Vec<EventWire> = (0..EVENTS)
        .map(|index| {
            let time_ms = start_ms + index as i64 * 60_000;
            let mut payload = template.clone();
            payload["card_id"] = format!("anki:{}", WIDE_CARD_FIRST + index as i64 % CARDS).into();
            for field in [
                "shown_ms",
                "shown_received_ms",
                "reveal_ms",
                "reveal_received_ms",
                "answer_shown_ms",
                "answered_ms",
                "answered_received_ms",
            ] {
                payload[field] = time_ms.into();
            }
            payload["grade"] = [1, 3, 3, 4][index % 4].into();
            EventWire {
                number: index as i64 + 1,
                event_id: format!("synthetic-{index:06}"),
                device_id: "synthetic-device".to_string(),
                format_version: 1,
                time_ms,
                utc_offset_minutes: 0,
                kind: "review".to_string(),
                payload: payload.to_string(),
            }
        })
        .collect();
    let mailbox = Mailbox::new("measure");
    let start = Instant::now();
    let numbered: Vec<(i64, EventWire)> = (1..).zip(batch.iter().cloned()).collect();
    a.session
        .events_merge(&numbered, &[], &mailbox.id, EVENTS as i64)
        .unwrap();
    let merge_ms = start.elapsed().as_millis();
    let events_count = a.session.store().events().unwrap().len();

    let start = Instant::now();
    let events = a.session.store().events().unwrap();
    let read_ms = start.elapsed().as_millis();
    let start = Instant::now();
    let ledger = shuhari_core::event_ledger::EventLedger::read(&events);
    let ledger_ms = start.elapsed().as_millis();
    assert_eq!(ledger.reviews.len(), EVENTS + 1);
    let start = Instant::now();
    shuhari_core::event_ledger::events_fold_order(&events);
    let sort_ms = start.elapsed().as_millis();

    // The live state built from the log, then a decision on it.
    let peek = |session: &mut Session| {
        let start = Instant::now();
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        start.elapsed().as_millis()
    };
    let build_ms = peek(&mut a.session);
    let decide_ms = peek(&mut a.session);

    // Answers taken in place: every event held sorts before the first device's clock.
    let in_place_ms = answers_ms(&mut a.session);
    // One event of another device stamped a day ahead: from now on no answer sorts last.
    let mut ahead = batch[0].clone();
    ahead.event_id = "synthetic-ahead".to_string();
    ahead.number = EVENTS as i64 + 1;
    ahead.time_ms = a.clock.peek() + DAY_MS;
    a.session
        .events_merge(
            &[(EVENTS as i64 + 1, ahead)],
            &[],
            &mailbox.id,
            EVENTS as i64 + 1,
        )
        .unwrap();
    peek(&mut a.session);
    let rebuilt_ms = answers_ms(&mut a.session);
    assert_eq!(a.session.live_verify().unwrap(), Vec::<String>::new());

    eprintln!(
        "{} build; {events_count} events, {} cards",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        CARDS
    );
    eprintln!("merge of {EVENTS} events: {merge_ms} ms");
    eprintln!(
        "events read: {read_ms} ms; ledger read (with the fold's sort): {ledger_ms} ms; the fold's sort alone: {sort_ms} ms"
    );
    eprintln!(
        "first decision (live state built, ledger read again): {build_ms} ms; next decision: {decide_ms} ms"
    );
    eprintln!(
        "per answer (put up, shown, revealed, graded): {in_place_ms:.1} ms taken in place, {rebuilt_ms:.1} ms with the live state built again each time"
    );
}
