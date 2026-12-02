//! The adapter from the log to model histories: Shuhari's own events in fold order (by time, at one clock reading by write order), and every event the log may hold (from this writer or a later one) either used or reported, never a failure.

mod support;

use serde_json::{Value, json};
use shuhari_core::card_history::{cards_inputs, collection_inputs};
use shuhari_core::event_ledger::EventLedger;
use shuhari_core::history::{Grade, HistoryAnkiRow};
use shuhari_core::store_event::EventRecord;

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
        origin_seq: None,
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

fn learned() -> Vec<shuhari_core::anki_read::AnkiRevlog> {
    vec![shuhari_core::anki_read::AnkiRevlog {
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
fn a_clock_stepping_back_puts_the_late_review_where_its_clock_said_and_the_history_stays_valid() {
    // The second review reached the core with the clock an hour behind the first: it is taken an hour before it.
    let events = [
        graded(1, 10_000_000, 3),
        graded(2, 10_000_000 - 3_600_000, 1),
    ];
    assert_eq!(
        run(&events),
        vec![
            (1_000, Grade::Good),
            (10_000_000 - 3_600_000, Grade::Again),
            (10_000_000, Grade::Good)
        ],
    );
}

#[test]
fn a_card_s_reviews_at_one_clock_reading_go_by_write_order() {
    let events = [graded(1, 10_000_000, 1), graded(2, 10_000_000, 3)];
    assert_eq!(
        run(&events),
        vec![
            (1_000, Grade::Good),
            (10_000_000, Grade::Again),
            (10_000_000, Grade::Good)
        ],
    );
}

#[test]
fn corrections_go_by_time_and_at_one_clock_reading_by_write_order() {
    let events = [
        graded(1, 10_000, 1),
        correction(2, 20_000, 1, 4),
        correction(3, 20_000, 1, 2),
        correction(4, 5_000, 1, 3),
    ];
    // The Good at 5 000 sorts first; of the Easy and the Hard at 20 000, the Hard was written later.
    assert_eq!(run(&events)[1], (10_000, Grade::Hard));
}

#[test]
fn a_correction_sorting_before_its_review_still_applies() {
    // Another device's correction, its clock far behind: it sorts before the review it corrects.
    let review = graded(1, 10_000_000, 1);
    let mut correction = correction(2, 1_000, 1, 4);
    correction.device_id = "other".to_string();
    correction.origin_seq = Some(1);
    let events = [review, correction];
    let ledger = EventLedger::read(&events);
    assert!(ledger.corrections[0].place < ledger.reviews[0].place);
    assert!(cards_inputs(&learned(), &[], &ledger).notices.is_empty());
    assert_eq!(run(&events)[1], (10_000_000, Grade::Easy));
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
    rows.push(shuhari_core::anki_read::AnkiRevlog {
        ease: 9,
        id: 2_000,
        ..rows[0].clone()
    });
    let ledger = EventLedger::read(&[]);
    let inputs = cards_inputs(&rows, &[], &ledger);
    assert!(inputs.cards[&CARD].history(CARD).is_err());
    let _: &HistoryAnkiRow = &inputs.cards[&CARD].anki_rows[0];
}

/// A graded review marked as a guess.
fn graded_guessed(seq: i64, received_ms: i64, grade: u8) -> EventRecord {
    let mut event = graded(seq, received_ms, grade);
    let mut payload: Value = serde_json::from_str(&event.payload).unwrap();
    payload["guessed"] = json!(true);
    event.payload = payload.to_string();
    event
}

fn correction_mark(seq: i64, review_seq: i64, guessed: bool) -> EventRecord {
    record(
        seq,
        "review-correction",
        0,
        json!({"review_event_id": format!("e{review_seq}"), "guessed": guessed}),
    )
}

#[test]
fn a_guessed_answer_is_read_as_not_recalled_and_corrections_of_the_mark_follow() {
    assert_eq!(
        run(&[graded(1, 10_000, 3), graded_guessed(2, 20_000, 4)]).last(),
        Some(&(20_000, Grade::Again))
    );
    let marked = [
        graded(1, 10_000, 3),
        graded(2, 20_000, 4),
        correction_mark(3, 2, true),
    ];
    assert_eq!(run(&marked).last(), Some(&(20_000, Grade::Again)));
    let cleared = [
        graded(1, 10_000, 3),
        graded(2, 20_000, 4),
        correction_mark(3, 2, true),
        correction_mark(4, 2, false),
    ];
    assert_eq!(run(&cleared).last(), Some(&(20_000, Grade::Easy)));
    let inputs = cards_inputs(&learned(), &[], &EventLedger::read(&marked));
    assert_eq!(inputs.cards[&CARD].reviews_guessed().unwrap(), 1);
    assert!(inputs.notices.is_empty());
}

#[test]
fn a_guess_on_a_new_cards_first_showing_is_an_exposure() {
    let ledger = EventLedger::read(&[graded_guessed(1, 10_000, 3)]);
    let history = cards_inputs(&[], &[], &ledger).cards[&CARD]
        .history(CARD)
        .unwrap();
    assert_eq!(
        history.instances()[0].reviews()[0].grade,
        Grade::Again,
        "no Anki rows: the guess opens the card's first run"
    );
    assert!(history.instances()[0].first_exposure());
    assert_eq!(history.lapses(), 0);
}

#[test]
fn marks_another_writer_put_on_a_stuck_press_and_an_empty_correction_are_reported() {
    // A stuck press marked as a guess is a stuck press.
    let mut stuck = graded(1, 10_000, 3);
    let mut payload: Value = serde_json::from_str(&stuck.payload).unwrap();
    let object = payload.as_object_mut().unwrap();
    for field in ["grade", "answered_ms", "answered_received_ms"] {
        object.remove(field);
    }
    object.insert("reveal_button".to_string(), json!("stuck"));
    object.insert("guessed".to_string(), json!(true));
    stuck.payload = payload.to_string();
    assert_eq!(
        run(std::slice::from_ref(&stuck)).last(),
        Some(&(10_000, Grade::Again))
    );
    let notices = cards_inputs(&learned(), &[], &EventLedger::read(&[stuck])).notices;
    assert_eq!(
        notices.len(),
        1,
        "the mark is reported, not silently ignored"
    );
    assert_eq!(notices[0].event_id, "e1");
    // So is one a correction puts on a stuck press.
    let mut stuck_plain = graded(1, 10_000, 3);
    let mut payload: Value = serde_json::from_str(&stuck_plain.payload).unwrap();
    let object = payload.as_object_mut().unwrap();
    for field in ["grade", "answered_ms", "answered_received_ms"] {
        object.remove(field);
    }
    object.insert("reveal_button".to_string(), json!("stuck"));
    stuck_plain.payload = payload.to_string();
    let notices = cards_inputs(
        &learned(),
        &[],
        &EventLedger::read(&[stuck_plain, correction_mark(2, 1, true)]),
    )
    .notices;
    assert_eq!(notices.len(), 1);
    // A correction carrying neither a grade nor a mark changes nothing and says so.
    let events = [
        graded(1, 10_000, 3),
        record(2, "review-correction", 0, json!({"review_event_id": "e1"})),
    ];
    assert_eq!(run(&events).last(), Some(&(10_000, Grade::Good)));
    let notices = cards_inputs(&learned(), &[], &EventLedger::read(&events)).notices;
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].event_id, "e2");
}

/// Prints, for a store (`SHUHARI_LAPSES_DATA_DIR`, opened read only), the history's lapse count against the `lapses` column Anki keeps for each card of the latest import. Anki's column counts only Anki's reviews, so cards with Shuhari reviews are shown apart. A check by eye, for real data: `SHUHARI_LAPSES_DATA_DIR=<data dir> cargo test -p shuhari-core --test card_history -- --ignored --nocapture report_lapses_against_anki`.
#[test]
#[ignore]
fn report_lapses_against_anki() {
    let dir = std::env::var("SHUHARI_LAPSES_DATA_DIR")
        .expect("set SHUHARI_LAPSES_DATA_DIR to a data directory");
    let mut store = support::store_open_mode(
        std::path::Path::new(&dir),
        shuhari_core::store::StoreOpenMode::ReadOnly,
    )
    .expect("the store opens");
    let collected = collection_inputs(&mut store).unwrap();
    let (mut ours_total, mut anki_total, mut matching, mut compared) = (0, 0, 0, 0);
    let mut mismatches = Vec::new();
    let mut with_shuhari = Vec::new();
    for card in &collected.cards {
        let inputs = collected
            .inputs
            .cards
            .get(&card.id)
            .cloned()
            .unwrap_or_default();
        let ours = match inputs.history(card.id) {
            Ok(history) => history.lapses() as i64,
            Err(problem) => {
                println!("card {}: history unusable: {}", card.id, problem.reason);
                continue;
            }
        };
        if !inputs.reviews.is_empty() {
            with_shuhari.push((card.id, ours, card.lapses, inputs.reviews.len()));
            continue;
        }
        compared += 1;
        ours_total += ours;
        anki_total += card.lapses;
        if ours == card.lapses {
            matching += 1;
        } else {
            mismatches.push((card.id, ours, card.lapses));
        }
    }
    println!(
        "cards with Anki reviews only: {compared}; lapse counts equal on {matching}; total {ours_total} here against Anki's {anki_total}"
    );
    mismatches.sort_by_key(|(_, ours, anki)| std::cmp::Reverse((ours - anki).abs()));
    for (card_id, ours, anki) in mismatches.iter().take(15) {
        println!("  card {card_id}: {ours} here, {anki} in Anki");
    }
    println!(
        "cards with Shuhari reviews (Anki's column cannot count those): {}",
        with_shuhari.len()
    );
    for (card_id, ours, anki, reviews) in &with_shuhari {
        println!("  card {card_id}: {ours} here, {anki} in Anki, {reviews} Shuhari reviews");
    }
}
