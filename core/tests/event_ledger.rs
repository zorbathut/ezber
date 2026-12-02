//! The fold order: by the time each event's writer stamped it, then device, then the event's number in its writer's log; the same on every store holding the same events, whatever order they arrived in.

mod support;

use shuhari_core::event_ledger::{EventLedger, events_fold_order};
use shuhari_core::store_event::EventRecord;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
const NOW_MS: i64 = 1_800_000_000_000;

/// An event `id` (a correction, a kind the ledger lists with little to it), written by `device`, arrived here at `seq`; `origin_seq` is its writer's number for it when it was received from another store.
fn event(id: &str, device: &str, seq: i64, origin_seq: Option<i64>, time_ms: i64) -> EventRecord {
    EventRecord {
        seq,
        event_id: id.to_string(),
        device_id: device.to_string(),
        format_version: 1,
        time_ms,
        utc_offset_minutes: 0,
        kind: "review-correction".to_string(),
        payload: r#"{"review_event_id":"r","grade":3}"#.to_string(),
        origin_seq,
    }
}

fn order(events: &[EventRecord]) -> Vec<&str> {
    events_fold_order(events)
        .into_iter()
        .map(|event| event.event_id.as_str())
        .collect()
}

/// The ledger's entries, in its list's order, with their places.
fn ledger_places(events: &[EventRecord]) -> Vec<(String, i64)> {
    EventLedger::read(events)
        .corrections
        .iter()
        .map(|entry| (entry.event_id.clone(), entry.place))
        .collect()
}

fn places(expected: &[(&str, i64)]) -> Vec<(String, i64)> {
    expected
        .iter()
        .map(|(id, place)| (id.to_string(), *place))
        .collect()
}

#[test]
fn one_store_s_own_events_fold_by_time_and_by_write_order_at_one_time() {
    // The clock stepped back an hour for b, and stood still for a, c and e.
    let events = [
        event("a", "d", 1, None, NOW_MS),
        event("b", "d", 2, None, NOW_MS - HOUR_MS),
        event("c", "d", 3, None, NOW_MS),
        event("e", "d", 4, None, NOW_MS),
        event("f", "d", 5, None, NOW_MS + 1),
    ];
    assert_eq!(order(&events), ["b", "a", "c", "e", "f"]);
    assert_eq!(
        ledger_places(&events),
        places(&[("b", 0), ("a", 1), ("c", 2), ("e", 3), ("f", 4)])
    );
    // A clock that never stepped back folds in `seq` order.
    let forward = [
        event("a", "d", 1, None, NOW_MS),
        event("b", "d", 2, None, NOW_MS),
        event("c", "d", 3, None, NOW_MS + 1),
    ];
    assert_eq!(order(&forward), ["a", "b", "c"]);
}

#[test]
fn a_device_s_events_are_placed_by_its_clock_among_another_s() {
    // The second device's clock stood between the first's readings.
    let events = [
        event("a1", "a", 1, None, NOW_MS),
        event("a2", "a", 2, None, NOW_MS + 2 * HOUR_MS),
        event("b1", "b", 3, Some(1), NOW_MS + HOUR_MS),
        event("b2", "b", 4, Some(2), NOW_MS + 3 * HOUR_MS),
    ];
    assert_eq!(order(&events), ["a1", "b1", "a2", "b2"]);
}

#[test]
fn a_clock_stepping_back_puts_its_later_events_where_its_clock_said() {
    // The first device stepped back an hour after a2: a3 comes before a2, and the second device's event between them by time.
    let events = [
        event("a1", "a", 1, None, NOW_MS - 2 * HOUR_MS),
        event("a2", "a", 2, None, NOW_MS),
        event("a3", "a", 3, None, NOW_MS - HOUR_MS),
        event("b1", "b", 4, Some(1), NOW_MS - HOUR_MS / 2),
    ];
    assert_eq!(order(&events), ["a1", "a3", "b1", "a2"]);
}

#[test]
fn a_clock_far_ahead_puts_what_it_wrote_then_last_until_real_time_passes_it() {
    let year_ms = 365 * DAY_MS;
    let events = [
        event("a1", "a", 1, None, NOW_MS + year_ms),
        event("a2", "a", 2, None, NOW_MS + year_ms + 1),
        // Put right.
        event("a3", "a", 3, None, NOW_MS),
        event("b1", "b", 4, Some(1), NOW_MS + 10),
        event("a4", "a", 5, None, NOW_MS + 20),
        event("b2", "b", 6, Some(2), NOW_MS + year_ms + 2),
    ];
    assert_eq!(order(&events), ["a3", "b1", "a4", "a1", "a2", "b2"]);
    assert_eq!(
        ledger_places(&events),
        places(&[
            ("a3", 0),
            ("b1", 1),
            ("a4", 2),
            ("a1", 3),
            ("a2", 4),
            ("b2", 5)
        ])
    );
}

#[test]
fn equal_times_go_by_device_then_by_the_writer_s_number() {
    let events = [
        event("z", "b", 1, None, NOW_MS),
        event("y", "a", 2, Some(2), NOW_MS),
        event("x", "a", 3, Some(1), NOW_MS),
    ];
    assert_eq!(order(&events), ["x", "y", "z"]);
}

#[test]
fn at_one_time_a_device_s_events_go_by_its_number_not_by_where_they_arrived() {
    // Written at one clock reading on a; received on b in the reverse order, so that b's own `seq` says the opposite of a's.
    let on_a = [
        event("first", "a", 1, None, NOW_MS),
        event("second", "a", 2, None, NOW_MS),
        event("third", "a", 3, None, NOW_MS),
    ];
    let on_b = [
        event("third", "a", 1, Some(3), NOW_MS),
        event("second", "a", 2, Some(2), NOW_MS),
        event("first", "a", 3, Some(1), NOW_MS),
    ];
    assert_eq!(order(&on_a), ["first", "second", "third"]);
    assert_eq!(order(&on_b), order(&on_a));
    // And the number of one device is never weighed against another's.
    let mixed = [
        event("b-late-number", "b", 1, Some(900), NOW_MS),
        event("a-early-number", "a", 2, Some(5), NOW_MS + 1),
    ];
    assert_eq!(order(&mixed), ["b-late-number", "a-early-number"]);
}

#[test]
fn a_received_event_is_numbered_by_its_writer_whatever_order_it_arrived_in() {
    // Two stores holding the same events, each its own and the other's, received in another order.
    let on_a = [
        event("a1", "a", 1, None, NOW_MS),
        event("a2", "a", 2, None, NOW_MS),
        event("b2", "b", 3, Some(2), NOW_MS - 2 * HOUR_MS),
        event("a3", "a", 4, None, NOW_MS),
        event("b1", "b", 5, Some(1), NOW_MS - 2 * HOUR_MS),
    ];
    let on_b = [
        event("b1", "b", 1, None, NOW_MS - 2 * HOUR_MS),
        event("a3", "a", 2, Some(4), NOW_MS),
        event("b2", "b", 3, None, NOW_MS - 2 * HOUR_MS),
        event("a1", "a", 4, Some(1), NOW_MS),
        event("a2", "a", 5, Some(2), NOW_MS),
    ];
    assert_eq!(order(&on_a), ["b1", "b2", "a1", "a2", "a3"]);
    assert_eq!(order(&on_a), order(&on_b));
    assert_eq!(ledger_places(&on_a), ledger_places(&on_b));
    assert_eq!(
        ledger_places(&on_a),
        places(&[("b1", 0), ("b2", 1), ("a1", 2), ("a2", 3), ("a3", 4)])
    );
}

#[test]
fn an_event_appended_takes_the_next_place_only_when_it_sorts_after_everything_held() {
    let held = [
        event("a1", "a", 1, None, NOW_MS),
        event("b1", "b", 2, Some(1), NOW_MS + HOUR_MS),
    ];
    let ledger = EventLedger::read(&held);
    // After everything: the next place.
    let mut order = ledger.order.clone();
    assert_eq!(
        order.append(&event("a2", "a", 3, None, NOW_MS + 2 * HOUR_MS)),
        Some(2)
    );
    assert_eq!(
        order.append(&event("a3", "a", 4, None, NOW_MS + 3 * HOUR_MS)),
        Some(3)
    );
    // At the time of the last held, of a device that sorts after it: last.
    let mut order = ledger.order.clone();
    assert_eq!(
        order.append(&event("c1", "c", 3, None, NOW_MS + HOUR_MS)),
        Some(2)
    );
    // At that time, of a device that sorts before it: not last.
    let mut order = ledger.order.clone();
    assert_eq!(
        order.append(&event("a2", "a", 3, None, NOW_MS + HOUR_MS)),
        None
    );
    // Before b1, stamped later by the other device's clock: not last.
    let mut order = ledger.order.clone();
    assert_eq!(
        order.append(&event("a2", "a", 3, None, NOW_MS + HOUR_MS / 2)),
        None
    );
    // Its own clock put back: not last.
    let mut order = ledger.order.clone();
    assert_eq!(
        order.append(&event("b2", "b", 3, None, NOW_MS - DAY_MS)),
        None
    );
}

fn dir_copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            dir_copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn every_committed_fixture_folds_in_seq_order_but_where_its_clock_stepped_back() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut checked = 0;
    for entry in std::fs::read_dir(&fixtures).unwrap() {
        let path = entry.unwrap().path();
        let data = path.join("data");
        // The stores of format 1, one device's each; a sync fixture's own test checks its fold.
        let v1 = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("store-v1"));
        if !v1 || !data.is_dir() {
            continue;
        }
        // On a copy: even a read-only open takes the directory's lock file.
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("data");
        dir_copy(&data, &copy);
        let store =
            support::store_open_mode(&copy, shuhari_core::store::StoreOpenMode::ReadOnly).unwrap();
        let events = store.events().unwrap();
        let seqs: Vec<i64> = events_fold_order(&events)
            .iter()
            .map(|event| event.seq)
            .collect();
        // One fixture's clock stepped back: its review at seq 11 was stamped two seconds before the one at seq 10, so the two fold the other way round. Every other fixture's clock only went forward.
        let mut expected: Vec<i64> = events.iter().map(|event| event.seq).collect();
        if data.ends_with("store-v1-session6/data") {
            assert_eq!(events[10].time_ms + 2_000, events[9].time_ms);
            expected.swap(9, 10);
        }
        assert_eq!(seqs, expected, "{}", data.display());
        checked += 1;
    }
    assert_eq!(checked, 16, "every fixture with a store");
}
