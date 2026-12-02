//! Expected answer seconds: medians by outcome over Anki's review rows and a person's Shuhari reviews of cards past their first day, the default when there are too few, the floor, and the live additions agreeing with a rebuild.

use std::collections::BTreeMap;

use shuhari_core::anki_read::AnkiRevlog;
use shuhari_core::answer_time::{
    ANSWER_TIME_CAP_MS, ANSWER_TIME_DEFAULT_SECONDS, ANSWER_TIME_FLOOR_SECONDS,
    ANSWER_TIME_OBSERVATIONS_MIN, AnswerSeconds, AnswerSecondsSource, AnswerTimes,
};
use shuhari_core::card_history::{CardInputs, cards_inputs};
use shuhari_core::event::{EventReview, EventReviewCorrection, event_payload_parse};
use shuhari_core::event_ledger::{EventLedger, LedgerEntry};

const T0: i64 = 1_800_000_000_000;

/// A review row (Anki's kind 1) of card 1.
fn row(id: i64, ease: i64, time: i64) -> AnkiRevlog {
    row_of_kind(id, 1, ease, time)
}

fn row_of_kind(id: i64, kind: i64, ease: i64, time: i64) -> AnkiRevlog {
    AnkiRevlog {
        id,
        cid: 1,
        usn: 0,
        ease,
        ivl: 1,
        last_ivl: 0,
        factor: 2500,
        time,
        kind,
    }
}

/// A Learning row that graduates card 1 at the start of time, so that its Shuhari reviews are past its first day; itself no observation.
fn graduated() -> AnkiRevlog {
    row_of_kind(0, 0, 3, 5_000)
}

/// `count` rows of `ease`, the `i`th taking `time(i)` ms.
fn rows(start_id: i64, count: i64, ease: i64, time: impl Fn(i64) -> i64) -> Vec<AnkiRevlog> {
    (0..count)
        .map(|i| row(start_id + i, ease, time(i)))
        .collect()
}

fn review_json(
    seq: i64,
    active_ms: i64,
    grade: Option<u8>,
    guessed: bool,
    scripted: bool,
) -> serde_json::Value {
    let shown = T0 + seq * 100_000;
    let mut review = serde_json::json!({
        "card_id": "anki:1",
        "content": {"import_event_id": "i", "note_id": 1, "note_mod_secs": 1, "notetype_id": 1, "notetype_mtime_secs": 1, "card_ord": 0},
        "response_mode": "self-graded",
        "shown_ms": shown, "shown_received_ms": shown,
        "reveal_button": if grade.is_some() { "show" } else { "stuck" },
        "reveal_ms": shown + active_ms, "reveal_received_ms": shown + active_ms,
        "answer_shown_ms": shown + active_ms,
        "focus_lapses": [],
        "scheduler": {
            "name": "paced", "recall_threshold": 0.85, "reshow_gap_ms": 60000,
            "model_fit_event_id": "m", "decided_ms": shown, "pick": "new", "pick_reason": "new",
            "candidates": [], "randomised": false, "user_override": false, "anomalies": []
        }
    });
    match grade {
        Some(grade) => {
            review["answered_ms"] = (shown + active_ms).into();
            review["answered_received_ms"] = (shown + active_ms).into();
            review["grade"] = grade.into();
            review["guessed"] = guessed.into();
        }
        None => {
            review["continued_ms"] = (shown + active_ms).into();
            review["continued_received_ms"] = (shown + active_ms).into();
        }
    }
    if scripted {
        review["scripted"] = true.into();
    }
    review
}

fn review(
    seq: i64,
    active_ms: i64,
    grade: Option<u8>,
    guessed: bool,
    scripted: bool,
) -> LedgerEntry<EventReview> {
    LedgerEntry {
        seq,
        place: seq,
        device_id: "d".to_string(),
        event_id: format!("e{seq}"),
        time_ms: T0 + seq * 100_000 + active_ms,
        payload: event_payload_parse(
            &review_json(seq, active_ms, grade, guessed, scripted).to_string(),
        )
        .unwrap(),
    }
}

fn correction(
    seq: i64,
    of: i64,
    grade: Option<u8>,
    guessed: Option<bool>,
) -> LedgerEntry<EventReviewCorrection> {
    let mut json = serde_json::json!({"review_event_id": format!("e{of}")});
    if let Some(grade) = grade {
        json["grade"] = grade.into();
    }
    if let Some(guessed) = guessed {
        json["guessed"] = guessed.into();
    }
    LedgerEntry {
        seq,
        place: seq,
        device_id: "d".to_string(),
        event_id: format!("e{seq}"),
        time_ms: T0,
        payload: event_payload_parse(&json.to_string()).unwrap(),
    }
}

fn ledger(
    reviews: Vec<LedgerEntry<EventReview>>,
    corrections: Vec<LedgerEntry<EventReviewCorrection>>,
) -> EventLedger {
    EventLedger {
        reviews,
        corrections,
        ..EventLedger::default()
    }
}

fn inputs(revlog: &[AnkiRevlog], ledger: &EventLedger) -> BTreeMap<i64, CardInputs> {
    cards_inputs(revlog, &[], ledger).cards
}

fn times(revlog: &[AnkiRevlog], ledger: &EventLedger) -> AnswerTimes {
    AnswerTimes::from_log(revlog, ledger, &inputs(revlog, ledger))
}

fn seconds(revlog: &[AnkiRevlog], ledger: &EventLedger) -> AnswerSeconds {
    times(revlog, ledger).seconds()
}

/// 150 recalled rows of 1, 2, ... 150 seconds and 51 failed rows of 10, 11, ... 60 seconds: 201 observations.
fn enough() -> Vec<AnkiRevlog> {
    let mut revlog = rows(1, 150, 3, |i| (i + 1) * 1_000);
    revlog.extend(rows(1_000, 51, 1, |i| (i + 10) * 1_000));
    revlog
}

#[test]
fn the_medians_are_by_outcome_over_anki_s_review_rows_capped_at_a_minute() {
    assert_eq!(ANSWER_TIME_CAP_MS, 60_000);
    assert_eq!(ANSWER_TIME_OBSERVATIONS_MIN, 200);
    let answer = seconds(&enough(), &EventLedger::default());
    // Recalled: 150 values, 1 to 60 then 60 capped ninety times: the middle two are both 60. Not recalled: 51 values 10..=60, the middle one 35.
    assert_eq!(
        answer,
        AnswerSeconds {
            recalled: 60.0,
            not_recalled: 35.0,
            source: AnswerSecondsSource::Measured,
            observations_recalled: 150,
            observations_not_recalled: 51,
        }
    );
    // An even count takes the mean of the middle two; Hard and Easy are recalled; ungraded rows are no observation.
    let mut revlog = rows(1, 100, 2, |i| 1_000 + i * 10);
    revlog.extend(rows(200, 100, 4, |i| 1_000 + i * 10));
    revlog.extend(rows(400, 3, 1, |i| 5_000 + i));
    revlog.extend(rows(500, 7, 0, |_| 1));
    let answer = seconds(&revlog, &EventLedger::default());
    assert_eq!(
        (
            answer.observations_recalled,
            answer.observations_not_recalled
        ),
        (200, 3)
    );
    assert_eq!(answer.recalled, 1.495);
    assert_eq!(answer.not_recalled, 5.001);
}

#[test]
fn only_anki_s_review_rows_count_not_learning_relearning_filtered_or_manual_ones() {
    let base = seconds(&enough(), &EventLedger::default());
    let mut revlog = enough();
    for (offset, kind) in [0, 2, 3, 4].into_iter().enumerate() {
        for ease in 1..=4 {
            revlog.push(row_of_kind(
                5_000 + 10 * offset as i64 + ease,
                kind,
                ease,
                1_000,
            ));
        }
    }
    assert_eq!(seconds(&revlog, &EventLedger::default()), base);
    // Rows of a card no longer in the collection are review rows like any other.
    let mut deleted = row(6_000, 1, 1_000);
    deleted.cid = 999;
    revlog.push(deleted);
    assert_eq!(
        seconds(&revlog, &EventLedger::default()).observations_not_recalled,
        base.observations_not_recalled + 1
    );
}

#[test]
fn each_median_is_floored_so_that_no_review_takes_no_time() {
    assert_eq!(ANSWER_TIME_FLOOR_SECONDS, 0.5);
    let mut revlog = rows(1, 150, 3, |_| 0);
    revlog.extend(rows(1_000, 51, 1, |_| 200));
    let answer = seconds(&revlog, &EventLedger::default());
    assert_eq!(answer.source, AnswerSecondsSource::Measured);
    assert_eq!((answer.recalled, answer.not_recalled), (0.5, 0.5));
    assert!(answer.expected_minutes(1.0) > 0.0);
}

#[test]
fn a_row_with_a_negative_time_is_left_out_and_counted() {
    let mut revlog = enough();
    revlog.push(row(9_000, 3, -5));
    let times = times(&revlog, &EventLedger::default());
    assert_eq!(times.anki_excluded, 1);
    assert_eq!(times.seconds().observations_recalled, 150);
}

#[test]
fn too_few_observations_or_none_of_one_outcome_use_the_default() {
    assert_eq!(ANSWER_TIME_DEFAULT_SECONDS, 6.0);
    let default = |recalled, not_recalled| AnswerSeconds {
        recalled: 6.0,
        not_recalled: 6.0,
        source: AnswerSecondsSource::Default,
        observations_recalled: recalled,
        observations_not_recalled: not_recalled,
    };
    let mut few = rows(1, 150, 3, |_| 2_000);
    few.extend(rows(1_000, 49, 1, |_| 9_000));
    assert_eq!(seconds(&few, &EventLedger::default()), default(150, 49));
    assert_eq!(
        seconds(&rows(1, 500, 3, |_| 2_000), &EventLedger::default()),
        default(500, 0)
    );
    assert_eq!(seconds(&[], &EventLedger::default()), default(0, 0));
    // One more makes 200.
    few.push(row(5_000, 1, 9_000));
    assert_eq!(
        seconds(&few, &EventLedger::default()).source,
        AnswerSecondsSource::Measured
    );
}

#[test]
fn shuhari_reviews_count_as_study_times_them_and_scripted_ones_not_at_all() {
    let mut revlog = rows(1, 150, 3, |_| 1_000);
    revlog.push(graduated());
    revlog.extend(rows(1_000, 49, 1, |_| 1_000));
    // One person's review of 90 seconds, capped at a minute, makes the 200th observation; a scripted one is no observation.
    let log = ledger(
        vec![
            review(1, 90_000, Some(1), false, false),
            review(2, 5_000, Some(1), false, true),
        ],
        vec![],
    );
    let answer = seconds(&revlog, &log);
    assert_eq!(
        (
            answer.observations_recalled,
            answer.observations_not_recalled
        ),
        (150, 50)
    );
    assert_eq!(answer.source, AnswerSecondsSource::Measured);
    // 49 of 1 second and one of 60: the middle two are 1 second.
    assert_eq!(answer.not_recalled, 1.0);
}

#[test]
fn stuck_presses_and_guesses_are_not_recalled_and_corrections_move_a_review() {
    let mut revlog = enough();
    revlog.push(graduated());
    let log = |corrections| {
        ledger(
            vec![
                review(1, 1_000, None, false, false),
                review(2, 1_000, Some(3), true, false),
                review(3, 1_000, Some(3), false, false),
                review(4, 1_000, Some(9), false, false),
            ],
            corrections,
        )
    };
    let base = seconds(&revlog, &EventLedger::default());
    let answer = seconds(&revlog, &log(vec![]));
    // The stuck press and the guess are not recalled, the Good recalled; a grade of 9 is no observation.
    assert_eq!(
        answer.observations_not_recalled,
        base.observations_not_recalled + 2
    );
    assert_eq!(answer.observations_recalled, base.observations_recalled + 1);
    // Corrections: the stuck press graded Good, the guess mark cleared, then the Good corrected to Again; the latest wins for each field.
    let corrected = seconds(
        &revlog,
        &log(vec![
            correction(5, 1, Some(3), None),
            correction(6, 2, None, Some(false)),
            correction(7, 3, Some(1), None),
            correction(8, 1, None, Some(true)),
            correction(9, 1, None, Some(false)),
            correction(10, 3, Some(9), None),
        ]),
    );
    assert_eq!(
        corrected.observations_recalled,
        base.observations_recalled + 2
    );
    assert_eq!(
        corrected.observations_not_recalled,
        base.observations_not_recalled + 1
    );
}

#[test]
fn a_correction_counts_wherever_it_sorts_against_its_review() {
    let mut revlog = enough();
    revlog.push(graduated());
    let reviews = || {
        vec![
            review(1, 1_000, None, false, false),
            review(2, 1_000, Some(3), true, false),
            review(3, 1_000, Some(3), false, false),
        ]
    };
    let corrections = || {
        vec![
            correction(5, 1, Some(3), None),
            correction(6, 2, None, Some(false)),
            correction(7, 3, Some(1), None),
        ]
    };
    let after = seconds(&revlog, &ledger(reviews(), corrections()));
    // The same corrections placed before the reviews they correct, as another device's would be with its clock behind.
    let mut late = reviews();
    for review in &mut late {
        review.place += 100;
    }
    assert_eq!(seconds(&revlog, &ledger(late, corrections())), after);
    assert_ne!(after, seconds(&revlog, &ledger(reviews(), vec![])));
}

#[test]
fn shuhari_reviews_count_only_past_the_card_s_first_day_never_a_first_exposure() {
    // Card 1 has no Learning row, so its Shuhari reviews open a run: shown (Again), recalled, confirmed, held, and the fourth review ends the first day; only the fifth is past it.
    let revlog = enough();
    let base = seconds(&revlog, &EventLedger::default());
    let reviews: Vec<_> = [1, 3, 3, 3, 1]
        .into_iter()
        .enumerate()
        .map(|(index, grade)| review(index as i64 + 1, 2_000, Some(grade), false, false))
        .collect();
    let answer = seconds(&revlog, &ledger(reviews, vec![]));
    assert_eq!(
        (
            answer.observations_recalled,
            answer.observations_not_recalled
        ),
        (
            base.observations_recalled,
            base.observations_not_recalled + 1
        )
    );
    // A card whose history cannot be built has no review known to be past its first day.
    let mut broken = enough();
    broken.push(graduated());
    broken.push(row_of_kind(0, 1, 3, 1_000));
    let one = vec![review(1, 2_000, Some(1), false, false)];
    assert_eq!(
        seconds(&broken, &ledger(one, vec![])).observations_not_recalled,
        base.observations_not_recalled
    );
}

#[test]
fn added_one_by_one_the_observations_equal_those_read_from_the_log() {
    let revlog = enough();
    // Each grade decides where the next review falls in the card's first day; the guess mark on the first makes it a failure, moving every later one a step back.
    let reviews = vec![
        review(1, 4_000, Some(3), false, false),
        review(2, 7_000, None, false, false),
        review(4, 2_000, Some(3), false, false),
        review(6, 3_000, Some(3), false, false),
        review(7, 5_000, Some(3), false, false),
        review(8, 2_000, Some(1), false, true),
        review(9, 6_000, Some(1), false, false),
        review(10, 8_000, Some(3), false, false),
    ];
    let corrections = vec![
        correction(3, 1, None, Some(true)),
        correction(5, 2, Some(2), None),
    ];
    let mut live = times(&revlog, &EventLedger::default());
    let mut so_far = (Vec::new(), Vec::new());
    let card_update = |live: &mut AnswerTimes, so_far: &(Vec<_>, Vec<_>)| {
        let ledger = ledger(so_far.0.clone(), so_far.1.clone());
        live.card_update(1, &inputs(&revlog, &ledger)[&1]);
    };
    for seq in 1..=10 {
        if let Some(entry) = reviews.iter().find(|entry| entry.seq == seq) {
            live.review_add(entry);
            so_far.0.push(entry.clone());
        } else {
            let entry = corrections.iter().find(|entry| entry.seq == seq).unwrap();
            live.correction_add(&entry.payload);
            so_far.1.push(entry.clone());
        }
        card_update(&mut live, &so_far);
    }
    let rebuilt = times(&revlog, &ledger(reviews, corrections));
    assert_eq!(live, rebuilt);
    assert_eq!(live.seconds(), rebuilt.seconds());
    assert!(
        live.seconds().observations_recalled
            > seconds(&revlog, &EventLedger::default()).observations_recalled
    );
}

#[test]
fn a_card_s_expected_minutes_weight_each_outcome_by_its_probability() {
    let answer = AnswerSeconds {
        recalled: 6.0,
        not_recalled: 18.0,
        source: AnswerSecondsSource::Measured,
        observations_recalled: 1,
        observations_not_recalled: 1,
    };
    assert_eq!(answer.expected_minutes(1.0), 0.1);
    assert_eq!(answer.expected_minutes(0.0), 0.3);
    assert_eq!(
        answer.expected_minutes(0.75),
        (0.75 * 6.0 + 0.25 * 18.0) / 60.0
    );
}
