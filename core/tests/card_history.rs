//! The adapter from the log to model histories: Ezber's own events in log order whatever the clock said, and every event the log may hold (from this writer or a later one) either used or reported, never a failure.

use ezber_core::card_history::cards_inputs;
use ezber_core::event_ledger::EventLedger;
use ezber_core::history::{Grade, HistoryAnkiRow};
use ezber_core::store_event::EventRecord;
use serde_json::{Value, json};

const CARD: i64 = 1_710_000_000_001;

fn record(seq: i64, kind: &str, time_ms: i64, payload: Value) -> EventRecord {
    EventRecord {
        seq,
        event_id: format!("e{seq}"),
        device_id: "d".to_string(),
        format_version: 1,
        time_ms,
        utc_offset_minutes: 0,
        kind: kind.to_string(),
        payload: payload.to_string(),
    }
}

fn scheduler() -> Value {
    json!({
        "name": "threshold", "recall_threshold": 0.85, "reshow_gap_ms": 60000,
        "model_fit_event_id": "m", "decided_ms": 0, "pick": "review", "predicted_recall": 0.5,
        "rank": 0, "candidates": [], "randomised": false, "user_override": false, "anomalies": []
    })
}

/// A graded review of `CARD` answered, by the core's clock, at `received_ms`.
fn graded(seq: i64, received_ms: i64, grade: u8) -> EventRecord {
    record(
        seq,
        "review",
        received_ms,
        json!({
            "card_id": format!("anki:{CARD}"),
            "content": {"import_event_id": "i", "note_id": 1, "note_mod_secs": 1, "notetype_id": 1, "notetype_mtime_secs": 1, "card_ord": 0},
            "response_mode": "self-graded",
            "shown_ms": received_ms, "shown_received_ms": received_ms,
            "reveal_button": "show", "reveal_ms": received_ms, "reveal_received_ms": received_ms,
            "answer_shown_ms": received_ms, "answered_ms": received_ms, "answered_received_ms": received_ms,
            "grade": grade, "focus_lapses": [], "scheduler": scheduler()
        }),
    )
}

fn correction(seq: i64, time_ms: i64, review_seq: i64, grade: u8) -> EventRecord {
    record(
        seq,
        "review-correction",
        time_ms,
        json!({"review_event_id": format!("e{review_seq}"), "grade": grade}),
    )
}

fn learned() -> Vec<ezber_core::anki_read::AnkiRevlog> {
    vec![ezber_core::anki_read::AnkiRevlog {
        id: 1_000,
        cid: CARD,
        usn: 0,
        ease: 3,
        ivl: 0,
        last_ivl: 0,
        factor: 0,
        time: 0,
        kind: 0,
    }]
}

/// The times and grades of `CARD`'s one learning run.
fn run(events: &[EventRecord]) -> Vec<(i64, Grade)> {
    let ledger = EventLedger::read(events);
    let inputs = cards_inputs(&learned(), &[], &ledger);
    let history = inputs.cards[&CARD].history(CARD).unwrap();
    assert_eq!(history.instances().len(), 1);
    history.instances()[0]
        .reviews()
        .iter()
        .map(|review| (review.time_ms, review.grade))
        .collect()
}

#[test]
fn a_clock_stepping_back_neither_reorders_nor_invalidates_the_history() {
    // The second review reached the core with the clock an hour behind the first.
    let events = [
        graded(1, 10_000_000, 3),
        graded(2, 10_000_000 - 3_600_000, 1),
    ];
    assert_eq!(
        run(&events),
        vec![
            (1_000, Grade::Good),
            (10_000_000, Grade::Good),
            (10_000_000, Grade::Again)
        ],
        "log order is kept, and the late review takes the latest time before it"
    );
}

#[test]
fn corrections_at_one_clock_reading_or_after_a_step_back_go_by_log_order() {
    let events = [
        graded(1, 10_000, 1),
        correction(2, 20_000, 1, 4),
        correction(3, 20_000, 1, 2),
        correction(4, 5_000, 1, 3),
    ];
    assert_eq!(run(&events)[1], (10_000, Grade::Good));
}

#[test]
fn reviews_this_version_cannot_interpret_are_reported_and_left_out() {
    let mut unknown_button = graded(2, 20_000, 3);
    unknown_button.payload = unknown_button
        .payload
        .replace("\"show\"", "\"hint\"")
        .replace(",\"grade\":3", "")
        .replace(",\"answered_ms\":20000,\"answered_received_ms\":20000", "");
    let mut typed = graded(3, 30_000, 2);
    typed.payload = typed.payload.replace("self-graded", "typed");
    let out_of_range = graded(4, 40_000, 7);
    let events = [
        graded(1, 10_000, 3),
        unknown_button,
        typed,
        out_of_range,
        correction(5, 50_000, 99, 3),
        correction(6, 60_000, 1, 9),
    ];
    // A typed answer with a grade is still a graded review; the rest are not used.
    assert_eq!(
        run(&events),
        vec![
            (1_000, Grade::Good),
            (10_000, Grade::Good),
            (30_000, Grade::Hard)
        ]
    );
    let ledger = EventLedger::read(&events);
    let notices = cards_inputs(&learned(), &[], &ledger).notices;
    let noticed: Vec<&str> = notices
        .iter()
        .map(|notice| notice.event_id.as_str())
        .collect();
    assert_eq!(noticed, ["e2", "e4", "e5", "e6"]);
    assert!(notices.iter().all(|notice| !notice.reason.is_empty()));
}

#[test]
fn an_unreadable_event_is_collected_not_fatal() {
    let mut broken = graded(2, 20_000, 3);
    broken.payload = broken.payload.replace("\"grade\":3", "\"grade\":\"three\"");
    let ledger = EventLedger::read(&[graded(1, 10_000, 3), broken]);
    assert_eq!(ledger.reviews.len(), 1);
    assert_eq!(ledger.unreadable.len(), 1);
    assert_eq!(ledger.unreadable[0].seq, 2);
    assert_eq!(ledger.unreadable[0].kind, "review");
}

#[test]
fn a_card_whose_anki_rows_break_the_rule_is_one_problem_not_everyones() {
    let mut rows = learned();
    rows.push(ezber_core::anki_read::AnkiRevlog {
        ease: 9,
        id: 2_000,
        ..rows[0].clone()
    });
    let ledger = EventLedger::read(&[]);
    let inputs = cards_inputs(&rows, &[], &ledger);
    assert!(inputs.cards[&CARD].history(CARD).is_err());
    let _: &HistoryAnkiRow = &inputs.cards[&CARD].anki_rows[0];
}
