//! Study time, derived from the review events: each showing from its question shown to its end, by the core's receipt times, less the time the window was unfocused, capped per card; scripted showings left out; placed on a running-maximum clock; summed over a rolling 24 hours.

use shuhari_core::event::{EventReview, EventReviewAbandoned, event_payload_parse};
use shuhari_core::event_ledger::LedgerEntry;
use shuhari_core::study::{
    STUDY_SHOWING_MAX_MS, STUDY_WINDOW_MS, StudyCounted, StudyLog, StudyShowing,
};

const SECOND_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const T0: i64 = 1_800_000_000_000;

fn scheduler_json() -> serde_json::Value {
    serde_json::json!({
        "name": "paced", "recall_threshold": 0.85, "reshow_gap_ms": 60000,
        "model_fit_event_id": "m", "decided_ms": T0, "pick": "new", "pick_reason": "new",
        "candidates": [], "randomised": false, "user_override": false, "anomalies": []
    })
}

fn content_json() -> serde_json::Value {
    serde_json::json!({
        "import_event_id": "i", "note_id": 1, "note_mod_secs": 1, "notetype_id": 1,
        "notetype_mtime_secs": 1, "card_ord": 0
    })
}

/// A graded review shown at `shown_ms` (core receipt; the front end's stamp `front_offset_ms` off it) and answered at `answered_ms`, with focus lapses on the front end's clock.
fn graded(
    shown_ms: i64,
    answered_ms: i64,
    front_offset_ms: i64,
    lapses: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "card_id": "anki:1", "content": content_json(), "response_mode": "self-graded",
        "shown_ms": shown_ms + front_offset_ms, "shown_received_ms": shown_ms,
        "reveal_button": "show", "reveal_ms": answered_ms + front_offset_ms, "reveal_received_ms": answered_ms,
        "answer_shown_ms": answered_ms + front_offset_ms,
        "answered_ms": answered_ms + front_offset_ms, "answered_received_ms": answered_ms,
        "grade": 3, "guessed": false, "focus_lapses": lapses, "scheduler": scheduler_json()
    })
}

fn review(payload: serde_json::Value, seq: i64, time_ms: i64) -> LedgerEntry<EventReview> {
    LedgerEntry {
        seq,
        place: seq,
        device_id: "d".to_string(),
        event_id: format!("e{seq}"),
        time_ms,
        payload: event_payload_parse(&payload.to_string()).unwrap(),
    }
}

fn abandoned(payload: serde_json::Value, seq: i64) -> LedgerEntry<EventReviewAbandoned> {
    LedgerEntry {
        seq,
        place: seq,
        device_id: "d".to_string(),
        event_id: format!("e{seq}"),
        time_ms: payload["abandoned_received_ms"].as_i64().unwrap(),
        payload: event_payload_parse(&payload.to_string()).unwrap(),
    }
}

fn active_of(payload: serde_json::Value) -> Option<i64> {
    let time_ms = payload["answered_received_ms"].as_i64().unwrap_or(T0);
    StudyShowing::of_review(&review(payload, 1, time_ms)).map(|showing| showing.active_ms)
}

#[test]
fn a_showing_counts_from_shown_to_its_end_capped_at_a_minute() {
    assert_eq!(STUDY_SHOWING_MAX_MS, MINUTE_MS);
    assert_eq!(
        active_of(graded(T0, T0 + 30 * SECOND_MS, 0, serde_json::json!([]))),
        Some(30 * SECOND_MS)
    );
    // The front end's own stamps do not time it; the core's receipts do.
    assert_eq!(
        active_of(graded(
            T0,
            T0 + 30 * SECOND_MS,
            -5 * HOUR_MS,
            serde_json::json!([])
        )),
        Some(30 * SECOND_MS)
    );
    // A card left open an hour counts a minute.
    assert_eq!(
        active_of(graded(T0, T0 + HOUR_MS, 0, serde_json::json!([]))),
        Some(MINUTE_MS)
    );
    let showing = StudyShowing::of_review(&review(
        graded(T0, T0 + 30 * SECOND_MS, 0, serde_json::json!([])),
        1,
        T0 + 31 * SECOND_MS,
    ))
    .unwrap();
    assert_eq!(
        showing.end_ms,
        T0 + 30 * SECOND_MS,
        "it ends at the grade's receipt"
    );
}

#[test]
fn time_the_window_was_unfocused_is_not_study() {
    let offset = -7 * SECOND_MS;
    let front = |ms: i64| T0 + offset + ms;
    let with =
        |lapses: serde_json::Value| active_of(graded(T0, T0 + 40 * SECOND_MS, offset, lapses));
    // Away for ten seconds, back.
    assert_eq!(
        with(serde_json::json!([{"lost_ms": front(5_000), "regained_ms": front(15_000)}])),
        Some(30 * SECOND_MS)
    );
    // Away from 30 s and not back by the end: the rest is unfocused.
    assert_eq!(
        with(serde_json::json!([{"lost_ms": front(30_000)}])),
        Some(30 * SECOND_MS)
    );
    // Two lapses add up; a lapse's part outside the showing does not count.
    assert_eq!(
        with(serde_json::json!([
            {"lost_ms": front(-20_000), "regained_ms": front(5_000)},
            {"lost_ms": front(10_000), "regained_ms": front(20_000)},
            {"lost_ms": front(35_000), "regained_ms": front(90_000)}
        ])),
        Some(20 * SECOND_MS)
    );
    // Unfocused the whole time: nothing.
    assert_eq!(with(serde_json::json!([{"lost_ms": front(0)}])), Some(0));
    // A card left open an hour, unfocused for all but 45 seconds of it: the unfocused time comes off before the cap.
    assert_eq!(
        active_of(graded(
            T0,
            T0 + HOUR_MS,
            0,
            serde_json::json!([{"lost_ms": T0 + 45 * SECOND_MS, "regained_ms": T0 + HOUR_MS}])
        )),
        Some(45 * SECOND_MS)
    );
}

#[test]
fn stuck_presses_and_abandoned_showings_count_and_scripted_ones_do_not() {
    let mut stuck = graded(T0, T0 + 20 * SECOND_MS, 0, serde_json::json!([]));
    for field in ["answered_ms", "answered_received_ms", "grade", "guessed"] {
        stuck.as_object_mut().unwrap().remove(field);
    }
    stuck["reveal_button"] = "stuck".into();
    // Continued from: it ends at the continue.
    let mut continued = stuck.clone();
    continued["continued_ms"] = (T0 + 25 * SECOND_MS).into();
    continued["continued_received_ms"] = (T0 + 25 * SECOND_MS).into();
    let showing = StudyShowing::of_review(&review(continued, 1, T0 + 26 * SECOND_MS)).unwrap();
    assert_eq!(
        (showing.end_ms, showing.active_ms),
        (T0 + 25 * SECOND_MS, 25 * SECOND_MS)
    );
    // Abandoned after the stuck press: the review carries no end of its own, so it ends when it was written.
    let showing = StudyShowing::of_review(&review(stuck, 1, T0 + 28 * SECOND_MS)).unwrap();
    assert_eq!(
        (showing.end_ms, showing.active_ms),
        (T0 + 28 * SECOND_MS, 28 * SECOND_MS)
    );
    // A card shown and abandoned counts to the abandonment; one taken down before it was shown is no showing.
    let shown = serde_json::json!({
        "card_id": "anki:1", "content": content_json(), "shown_ms": T0, "shown_received_ms": T0,
        "answer_shown": false, "abandoned_received_ms": T0 + 12 * SECOND_MS, "focus_lapses": [],
        "scheduler": scheduler_json()
    });
    let showing = StudyShowing::of_abandoned(&abandoned(shown.clone(), 2)).unwrap();
    assert_eq!(
        (showing.end_ms, showing.active_ms),
        (T0 + 12 * SECOND_MS, 12 * SECOND_MS)
    );
    let mut unshown = shown.clone();
    for field in ["shown_ms", "shown_received_ms"] {
        unshown.as_object_mut().unwrap().remove(field);
    }
    assert_eq!(StudyShowing::of_abandoned(&abandoned(unshown, 2)), None);
    // A script's showings are no one's study.
    let mut scripted = shown;
    scripted["scripted"] = true.into();
    assert_eq!(StudyShowing::of_abandoned(&abandoned(scripted, 2)), None);
    let mut scripted = graded(T0, T0 + 20 * SECOND_MS, 0, serde_json::json!([]));
    scripted["scripted"] = true.into();
    assert_eq!(active_of(scripted), None);
}

fn showing(end_ms: i64, active_ms: i64) -> StudyShowing {
    StudyShowing {
        end_ms,
        active_ms,
        early: false,
    }
}

#[test]
fn study_minutes_are_summed_over_the_last_rolling_24_hours() {
    assert_eq!(STUDY_WINDOW_MS, 24 * HOUR_MS);
    let mut log = StudyLog::default();
    assert_eq!(log.minutes(T0, StudyCounted::All), 0.0);
    log.push(showing(T0, 30 * SECOND_MS));
    log.push(showing(T0 + HOUR_MS, 60 * SECOND_MS));
    log.push(showing(T0 + 2 * HOUR_MS, 15 * SECOND_MS));
    assert_eq!(log.minutes(T0 + 2 * HOUR_MS, StudyCounted::All), 1.75);
    assert_eq!(
        log.milliseconds(T0 + 2 * HOUR_MS, StudyCounted::All),
        105 * SECOND_MS
    );
    // A showing leaves the window 24 hours after it ended: the window is the 24 hours before now, now included.
    assert_eq!(
        log.minutes(T0 + STUDY_WINDOW_MS - 1, StudyCounted::All),
        1.75
    );
    assert_eq!(log.minutes(T0 + STUDY_WINDOW_MS, StudyCounted::All), 1.25);
    assert_eq!(
        log.minutes(T0 + 2 * HOUR_MS + STUDY_WINDOW_MS, StudyCounted::All),
        0.0
    );
    // When the minutes first fall to a level, if no more study comes: now if they already have.
    let at_most = |minutes: f64| move |study_ms: i64| study_ms as f64 <= minutes * 60_000.0;
    let now = T0 + 3 * HOUR_MS;
    assert_eq!(
        log.first_at(now, StudyCounted::All, at_most(2.0)),
        Some(now)
    );
    assert_eq!(
        log.first_at(now, StudyCounted::All, at_most(1.25)),
        Some(T0 + STUDY_WINDOW_MS)
    );
    assert_eq!(
        log.first_at(now, StudyCounted::All, at_most(1.0)),
        Some(T0 + HOUR_MS + STUDY_WINDOW_MS)
    );
    assert_eq!(
        log.first_at(now, StudyCounted::All, at_most(0.0)),
        Some(T0 + 2 * HOUR_MS + STUDY_WINDOW_MS)
    );
    assert_eq!(
        log.first_at(now, StudyCounted::All, |_| false),
        None,
        "never"
    );
}

#[test]
fn each_showing_counts_at_its_own_end_so_a_wrong_clock_affects_only_what_it_timed() {
    // The reviewer's sequence: a showing written under a clock a year fast, then ordinary study.
    let year = 365 * 24 * HOUR_MS;
    let mut log = StudyLog::default();
    log.push(showing(T0, 30 * SECOND_MS));
    log.push(showing(T0 + year, 60 * SECOND_MS));
    log.push(showing(T0 + HOUR_MS, 20 * SECOND_MS));
    // Now the study of the day is what was studied today: the year-ahead showing counts only within a day of its own time.
    assert_eq!(
        log.milliseconds(T0 + HOUR_MS, StudyCounted::All),
        50 * SECOND_MS
    );
    assert_eq!(
        log.milliseconds(T0 + HOUR_MS + STUDY_WINDOW_MS, StudyCounted::All),
        0
    );
    assert_eq!(
        log.milliseconds(T0 + year, StudyCounted::All),
        60 * SECOND_MS
    );
    // And it never holds the window open: the minutes fall as today's study ages.
    assert_eq!(
        log.first_at(T0 + 2 * HOUR_MS, StudyCounted::All, |study_ms| study_ms
            <= 20 * SECOND_MS),
        Some(T0 + STUDY_WINDOW_MS)
    );
    assert_eq!(
        log.first_at(T0 + 2 * HOUR_MS, StudyCounted::All, |study_ms| study_ms
            == 0),
        Some(T0 + HOUR_MS + STUDY_WINDOW_MS)
    );
    // A clock a few hours slow: what it timed counts, at its own time, for the next day from there.
    let mut slow = StudyLog::default();
    slow.push(showing(T0, 30 * SECOND_MS));
    slow.push(showing(T0 - 2 * HOUR_MS, 20 * SECOND_MS));
    assert_eq!(slow.milliseconds(T0, StudyCounted::All), 50 * SECOND_MS);
    assert_eq!(
        slow.milliseconds(T0 + STUDY_WINDOW_MS - 2 * HOUR_MS, StudyCounted::All),
        30 * SECOND_MS
    );
    // Study up to a day after now counts too, as written under a clock somewhat fast.
    assert_eq!(
        slow.milliseconds(T0 - STUDY_WINDOW_MS, StudyCounted::All),
        50 * SECOND_MS
    );
    assert_eq!(
        slow.milliseconds(T0 - STUDY_WINDOW_MS - 1, StudyCounted::All),
        20 * SECOND_MS
    );
    // A showing whose end the core received before its start (the clock stepped back while it was up) has no measurable time.
    let mut payload = graded(T0, T0 - MINUTE_MS, 0, serde_json::json!([]));
    payload["answered_ms"] = T0.into();
    assert_eq!(active_of(payload), Some(0));
}

#[test]
fn the_log_is_the_same_however_it_was_built() {
    let showings = [
        showing(T0 + HOUR_MS, 20 * SECOND_MS),
        showing(T0, 10 * SECOND_MS),
        showing(T0 + HOUR_MS, 15 * SECOND_MS),
    ];
    let mut one = StudyLog::default();
    let mut two = StudyLog::default();
    for item in showings {
        one.push(item);
    }
    for item in showings {
        two.push(item);
    }
    assert_eq!(one, two);
    assert_eq!(
        one.milliseconds(T0 + HOUR_MS, StudyCounted::All),
        45 * SECOND_MS
    );
}

/// A graded review of 20 seconds picked for `reason` (absent: a record written before reasons were recorded).
fn picked_for(reason: Option<&str>) -> StudyShowing {
    let mut payload = graded(T0, T0 + 20 * SECOND_MS, 0, serde_json::json!([]));
    match reason {
        Some(reason) => payload["scheduler"]["pick_reason"] = reason.into(),
        None => {
            payload["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("pick_reason");
        }
    }
    StudyShowing::of_review(&review(payload, 1, T0 + 20 * SECOND_MS)).unwrap()
}

#[test]
fn a_showing_is_early_by_the_reason_its_card_was_picked_for() {
    use shuhari_core::event::EventSchedulerReason;
    use shuhari_core::scheduler::{SchedulerReason, SchedulerTier};
    use shuhari_core::study::study_reason_early;
    for reason in ["early", "early-guessable", "early-unestimated", "ahead"] {
        assert!(picked_for(Some(reason)).early, "{reason}");
    }
    // A later version's word, and a record with no reason, count as every showing did before.
    for reason in [
        Some("due"),
        Some("new"),
        Some("lapse-return"),
        Some("learning"),
        Some("learning-confirm"),
        Some("learning-followup"),
        Some("sooner"),
        None,
    ] {
        assert!(!picked_for(reason).early, "{reason:?}");
    }
    // Of the reasons the scheduler picks for, exactly those of the tiers not yet due are early.
    for reason in SchedulerReason::ALL {
        assert_eq!(
            study_reason_early(&EventSchedulerReason::from(reason)),
            reason.tier() >= SchedulerTier::Early,
            "{reason:?}"
        );
    }
    // An abandoned showing too.
    let mut shown = serde_json::json!({
        "card_id": "anki:1", "content": content_json(), "shown_ms": T0, "shown_received_ms": T0,
        "answer_shown": false, "abandoned_received_ms": T0 + 12 * SECOND_MS, "focus_lapses": [],
        "scheduler": scheduler_json()
    });
    assert!(
        !StudyShowing::of_abandoned(&abandoned(shown.clone(), 2))
            .unwrap()
            .early
    );
    shown["scheduler"]["pick_reason"] = "early".into();
    assert!(
        StudyShowing::of_abandoned(&abandoned(shown, 2))
            .unwrap()
            .early
    );
}

#[test]
fn the_study_counted_toward_the_target_leaves_out_early_showings_and_the_total_keeps_them() {
    let early = |end_ms: i64, active_ms: i64| StudyShowing {
        early: true,
        ..showing(end_ms, active_ms)
    };
    let mut log = StudyLog::default();
    log.push(showing(T0, 30 * SECOND_MS));
    log.push(early(T0 + HOUR_MS, 60 * SECOND_MS));
    log.push(early(T0 + 2 * HOUR_MS, 45 * SECOND_MS));
    log.push(showing(T0 + 3 * HOUR_MS, 10 * SECOND_MS));
    let now = T0 + 4 * HOUR_MS;
    assert_eq!(log.milliseconds(now, StudyCounted::All), 145 * SECOND_MS);
    assert_eq!(
        log.milliseconds(now, StudyCounted::ExceptEarly),
        40 * SECOND_MS
    );
    assert_eq!(log.minutes(now, StudyCounted::ExceptEarly), 40.0 / 60.0);
    // When the counted study falls to a level: only the counted showings leaving the window move it.
    let at_most = |seconds: i64| move |study_ms: i64| study_ms <= seconds * SECOND_MS;
    assert_eq!(
        log.first_at(now, StudyCounted::ExceptEarly, at_most(40)),
        Some(now)
    );
    assert_eq!(
        log.first_at(now, StudyCounted::ExceptEarly, at_most(10)),
        Some(T0 + STUDY_WINDOW_MS)
    );
    assert_eq!(
        log.first_at(now, StudyCounted::All, at_most(10)),
        Some(T0 + 2 * HOUR_MS + STUDY_WINDOW_MS)
    );
}
