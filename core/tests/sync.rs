//! Stores exchanging events through a mailbox: a merge stores what a store does not hold, verbatim, and the fold puts every store's events in one order, so that stores holding the same events fold them alike, whatever their clocks said and whatever order the events arrived in. Alike on one platform's floating-point maths, as every store here is: on another the figures worked out from the model may differ (`shuhari_core::efficiency` module documentation, "Determinism").

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::{Path, PathBuf};

use shuhari_core::ErrorUser;
use shuhari_core::event::{
    EventBody, EventPayload, EventRevealButton, EventSyncMerged, card_id_anki,
};
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::settings::SettingsChange;
use shuhari_core::store_event::{EventRecord, EventWire, event_export_jsonl};
use shuhari_core::store_file::{FileKind, file_read, file_write};
use support::{
    AnkiFixture, DAY_MS, FIXTURE_DECK_TURKISH, Mailbox, REVIEW_CARD_LEARNED, SESSION_START_MS,
    SessionScene, SyncDevice, mailbox_receive, mailbox_send,
};

const HOUR_MS: i64 = 3_600_000;

/// A first device that imported the review deck, handed the Turkish deck over and loaded a model, and a second, new, that has received all of it through the mailbox, files included; both hold the same events. Both stores live in the scene's directory, removed when it is dropped.
struct World {
    scene: SessionScene,
    mailbox: Mailbox,
    a: SyncDevice,
    b: SyncDevice,
}

fn world() -> World {
    world_of(&AnkiFixture::review_deck())
}

fn world_of(fixture: &AnkiFixture) -> World {
    let scene = SessionScene::with_fixture(fixture);
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    let mut mailbox = Mailbox::new("mailbox-test");
    a.exchange(&mut mailbox, &[]);
    // Its clock two hours behind, so that its events sort before the first's unless a test sets it.
    let mut b = device(&scene, "b", SESSION_START_MS - 2 * HOUR_MS, 8);
    b.exchange(&mut mailbox, &[&a.data]);
    a.exchange(&mut mailbox, &[]);
    World {
        scene,
        mailbox,
        a,
        b,
    }
}

fn device(scene: &SessionScene, name: &str, start_ms: i64, seed: u64) -> SyncDevice {
    SyncDevice::open(&scene.scene.root.path().join(name), start_ms, seed)
}

/// Puts the scheduler's next card up and grades it; the review written, and its card.
fn review(device: &mut SyncDevice, grade: Grade) -> (EventRecord, String) {
    let SessionNext::Presented(card) = device.session.review_next().unwrap() else {
        panic!("a card is up")
    };
    device.session.review_shown(1).unwrap();
    device
        .session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    let event = device
        .session
        .review_grade(grade, false, 3, 4, vec![])
        .unwrap()
        .event;
    (event, card.card_id)
}

/// The devices exchange with the mailbox in turn until a round moves nothing: then each holds everything any of them wrote, the markers of the merges included.
fn exchange_all(mailbox: &mut Mailbox, devices: &mut [&mut SyncDevice], files_from: &[&Path]) {
    for _ in 0..support::SYNC_EXCHANGE_ROUNDS_MAX {
        let mut moved = 0;
        for device in devices.iter_mut() {
            moved += device.exchange(mailbox, files_from);
        }
        if moved == 0 {
            return;
        }
    }
    panic!("the devices' exchanges did not settle");
}

/// Every pair folds alike, each equals a fresh build from its own log, and the logs hold the same events in the same order.
fn assert_alike(devices: &mut [&mut SyncDevice]) {
    let (first, rest) = devices.split_first_mut().unwrap();
    let ids = first.fold_ids();
    // The fold is in time order: every event keeps the time its writer stamped.
    let events = first.session.store().events().unwrap();
    let times: Vec<i64> = shuhari_core::event_ledger::events_fold_order(&events)
        .iter()
        .map(|event| event.time_ms)
        .collect();
    assert!(times.is_sorted());
    assert_eq!(first.session.live_verify().unwrap(), Vec::<String>::new());
    for other in rest.iter_mut() {
        assert_eq!(other.fold_ids(), ids, "the same events in the same order");
        assert_eq!(
            first.session.live_compare(&mut other.session).unwrap(),
            Vec::<String>::new(),
            "folded alike"
        );
        assert_eq!(other.session.live_verify().unwrap(), Vec::<String>::new());
    }
}

/// Every review each store made is worked out again on that store, from its log as it had arrived there.
fn assert_records_rebuilt(devices: Vec<SyncDevice>) {
    for device in devices {
        let SyncDevice { data, session, .. } = device;
        let events = session.into_store().events().unwrap();
        support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    }
}

fn card_reviews(session: &mut Session, card_id: i64) -> usize {
    session.predict(card_id).unwrap().memory.unwrap().reviews
}

#[test]
fn a_new_store_receives_a_collection_and_can_show_its_cards() {
    let World {
        scene: _scene,
        mut a,
        mut b,
        ..
    } = world();
    assert_alike(&mut [&mut a, &mut b]);
    assert_ne!(a.session.store().device_id(), b.session.store().device_id());
    let received: Vec<EventRecord> = b
        .session
        .store()
        .events()
        .unwrap()
        .into_iter()
        .filter(|event| event.device_id != b.session.store().device_id())
        .collect();
    assert!(received.iter().all(|event| event.origin_seq.is_some()));
    assert_eq!(
        received
            .iter()
            .map(|event| event.origin_seq.unwrap())
            .collect::<Vec<_>>(),
        a.session
            .store()
            .events()
            .unwrap()
            .iter()
            .take(received.len())
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        "each numbered by its writer"
    );
    let (event, _) = review(&mut b, Grade::Good);
    assert_eq!(event.origin_seq, None);
    assert_records_rebuilt(vec![a, b]);
}

#[test]
fn the_same_card_reviewed_on_two_stores_between_merges_keeps_both_reviews_on_both() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    let before = card_reviews(&mut a.session, REVIEW_CARD_LEARNED);
    a.clock.advance(3 * 365 * DAY_MS);
    b.clock.advance(3 * 365 * DAY_MS + 60_000);
    let (_, on_a) = review(&mut a, Grade::Good);
    let (_, on_b) = review(&mut b, Grade::Again);
    assert_eq!(on_a, card_id_anki(REVIEW_CARD_LEARNED));
    assert_eq!(on_b, on_a);
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
    for device in [&mut a, &mut b] {
        assert_eq!(
            card_reviews(&mut device.session, REVIEW_CARD_LEARNED),
            before + 2
        );
        assert!(device.session.status().unwrap().cards_excluded.is_empty());
    }
    assert_records_rebuilt(vec![a, b]);
}

#[test]
fn a_correction_stamped_before_its_review_applies_on_every_store() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world();
    let (reviewed, _) = review(&mut a, Grade::Again);
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    // The second store's clock an hour behind the review it corrects.
    b.clock.set(reviewed.time_ms - HOUR_MS);
    let correction = b
        .session
        .review_correct(&reviewed.event_id, Some(Grade::Easy), None)
        .unwrap()
        .event;
    let mut c = device(&scene, "c", SESSION_START_MS, 9);
    exchange_all(
        &mut mailbox,
        &mut [&mut a, &mut b, &mut c],
        &[&scene.scene.data],
    );
    assert_alike(&mut [&mut a, &mut b, &mut c]);
    for device in [&mut a, &mut b, &mut c] {
        let ledger = device.session.store().ledger().unwrap();
        let place = |id: &str| {
            ledger
                .reviews
                .iter()
                .map(|entry| (&entry.event_id, entry.place))
                .chain(
                    ledger
                        .corrections
                        .iter()
                        .map(|entry| (&entry.event_id, entry.place)),
                )
                .find(|(event_id, _)| *event_id == id)
                .unwrap()
                .1
        };
        assert!(place(&correction.event_id) < place(&reviewed.event_id));
        let status = device.session.status().unwrap();
        assert!(status.notices.is_empty(), "{:?}", status.notices);
        assert!(status.cards_excluded.is_empty());
    }
    // The correction is in force: the card is scheduled as if passed Easy, as on a store that graded it so.
    let easy = a.session.predict(REVIEW_CARD_LEARNED).unwrap();
    let scene_easy = SessionScene::new();
    let mut graded = SyncDevice::open(&scene_easy.scene.data, SESSION_START_MS, 7);
    graded
        .session
        .anki_import(
            &scene_easy.scene.collection,
            AnkiImportReplace::IfNoDeckImport,
        )
        .unwrap();
    graded.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    graded
        .session
        .model_load_frozen(&scene_easy.frozen)
        .unwrap();
    review(&mut graded, Grade::Easy);
    assert_eq!(
        easy.memory.unwrap().stability,
        graded
            .session
            .predict(REVIEW_CARD_LEARNED)
            .unwrap()
            .memory
            .unwrap()
            .stability
    );
    assert_records_rebuilt(vec![a, b, c]);
}

#[test]
fn clocks_an_hour_ahead_and_behind_fold_alike_everywhere() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world();
    let mut c = device(&scene, "c", SESSION_START_MS, 9);
    c.exchange(&mut mailbox, &[&scene.scene.data]);
    b.clock.set(a.clock.peek() + HOUR_MS);
    c.clock.set(a.clock.peek() - HOUR_MS);
    for round in 0..3 {
        for device in [&mut a, &mut b, &mut c] {
            review(device, [Grade::Good, Grade::Again, Grade::Hard][round]);
            device.clock.advance(10 * 60_000);
        }
        if round == 1 {
            exchange_all(&mut mailbox, &mut [&mut a, &mut b, &mut c], &[]);
        }
    }
    exchange_all(&mut mailbox, &mut [&mut a, &mut b, &mut c], &[]);
    assert_alike(&mut [&mut a, &mut b, &mut c]);
    for device in [&mut a, &mut b, &mut c] {
        let status = device.session.status().unwrap();
        assert!(
            status.cards_excluded.is_empty(),
            "{:?}",
            status.cards_excluded
        );
        assert_eq!(status.reviews, 9);
    }
    assert_records_rebuilt(vec![a, b, c]);
}

#[test]
fn a_clock_a_year_ahead_puts_what_it_wrote_then_last_on_every_store_until_real_time_passes_it() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    let now_ms = a.clock.peek();
    // A year ahead, the second device reviews and changes a setting.
    b.clock.set(now_ms + 365 * DAY_MS);
    let (ahead, _) = review(&mut b, Grade::Good);
    b.session
        .settings_set(&support::settings_scheduler(Some(0.7), None))
        .unwrap();
    // Put right, it changes the setting again; then the first device changes it, later still.
    b.clock.set(now_ms + 60_000);
    b.session
        .settings_set(&support::settings_scheduler(Some(0.9), None))
        .unwrap();
    a.clock.set(now_ms + 120_000);
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    a.session
        .settings_set(&support::settings_scheduler(Some(0.8), None))
        .unwrap();
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
    for device in [&mut a, &mut b] {
        // The change stamped a year ahead stays in force on both stores, whatever was changed since by the clock.
        assert_eq!(device.session.settings().unwrap().recall_threshold, 0.7);
        let ledger = device.session.store().ledger().unwrap();
        assert_eq!(ledger.reviews.last().unwrap().event_id, ahead.event_id);
        let status = device.session.status().unwrap();
        assert!(
            status.cards_excluded.is_empty(),
            "{:?}",
            status.cards_excluded
        );
        assert!(device.session.review_next().is_ok());
        device.session.review_abandon(None, vec![]).unwrap();
    }
    // Once real time passes it, a change takes effect again.
    a.clock.set(now_ms + 366 * DAY_MS);
    a.session
        .settings_set(&support::settings_scheduler(Some(0.85), None))
        .unwrap();
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
    assert_eq!(b.session.settings().unwrap().recall_threshold, 0.85);
    assert_records_rebuilt(vec![a, b]);
}

#[test]
fn reviews_lost_by_a_restore_and_a_later_one_on_the_restored_store_end_on_the_later_one() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    let backup = a.session.store().backup_if_grown().unwrap().unwrap();
    a.clock.advance(3 * 365 * DAY_MS);
    let mut failed = Vec::new();
    for _ in 0..3 {
        failed.push(review(&mut a, Grade::Again).1);
    }
    assert_eq!(failed[0], card_id_anki(REVIEW_CARD_LEARNED));
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    // Restored from the backup, which knew none of the three; a day later, before it syncs, the card is passed.
    let SyncDevice {
        data,
        clock,
        session,
    } = a;
    drop(session);
    std::fs::copy(&backup, data.join("shuhari.db")).unwrap();
    let mut a = SyncDevice::open(&data, clock.peek() + DAY_MS, 57);
    let (good, card) = review(&mut a, Grade::Good);
    assert_eq!(card, card_id_anki(REVIEW_CARD_LEARNED));
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
    for device in [&mut a, &mut b] {
        let collected =
            shuhari_core::card_history::collection_inputs(device.session.store()).unwrap();
        let inputs = &collected.inputs.cards[&REVIEW_CARD_LEARNED];
        assert_eq!(inputs.reviews.last().unwrap().review_id, good.event_id);
        let history = inputs.history(REVIEW_CARD_LEARNED).unwrap();
        let last = *history.current().unwrap().reviews().last().unwrap();
        assert_eq!(last.grade, Grade::Good, "the card ends on the Good");
    }
    assert_records_rebuilt(vec![a, b]);
}

#[test]
fn a_review_written_before_a_held_event_stamped_later_is_folded_where_it_sorts() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    b.clock.set(a.clock.peek() + HOUR_MS);
    let (later, _) = review(&mut b, Grade::Good);
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    // The first store's next review sorts before the second's, which it holds: its live state, built to put the card up, cannot take it in place.
    let (earlier, _) = review(&mut a, Grade::Again);
    assert!(earlier.time_ms < later.time_ms);
    assert_eq!(a.session.live_verify().unwrap(), Vec::<String>::new());
    a.session
        .peek(
            shuhari_core::scheduler::SchedulerAsk::Next,
            shuhari_core::indicator::IndicatorMinimum::Setting,
        )
        .unwrap();
    assert_eq!(a.session.live_verify().unwrap(), Vec::<String>::new());
    let ledger = a.session.store().ledger().unwrap();
    let place = |id: &str| {
        ledger
            .reviews
            .iter()
            .find(|entry| entry.event_id == id)
            .unwrap()
            .place
    };
    assert!(place(&earlier.event_id) < place(&later.event_id));
    review(&mut a, Grade::Good);
    assert_eq!(a.session.live_verify().unwrap(), Vec::<String>::new());
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
    assert_records_rebuilt(vec![a, b]);
}

/// Copies a store's directory whole, as a user copying it to another machine would.
fn dir_copy(from: &Path, to: &Path) {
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
fn a_copied_store_and_its_original_diverge_and_merge_alike_with_a_third() {
    let World {
        scene,
        mut mailbox,
        a,
        mut b,
    } = world();
    let copy_dir: PathBuf = scene.scene.root.path().join("a copy");
    let SyncDevice {
        data,
        clock,
        session,
    } = a;
    drop(session);
    dir_copy(&data, &copy_dir);
    // Each reopened with a seed of its own: reopened with the first's, either would issue ids already in its log again.
    // The original reviews a day on; the copy later, though its clock says a day earlier and its numbers continue the original's from where they were copied.
    let mut a = SyncDevice::open(&data, clock.peek() + DAY_MS, 27);
    let mut copy = SyncDevice::open(&copy_dir, clock.peek(), 37);
    assert_eq!(
        a.session.store().device_id(),
        copy.session.store().device_id()
    );
    let mut original = Vec::new();
    for grade in [Grade::Good, Grade::Again] {
        original.push(review(&mut a, grade).0);
        b.clock.set(a.clock.peek());
        review(&mut b, grade);
    }
    for grade in [Grade::Good, Grade::Again] {
        review(&mut copy, grade);
    }
    exchange_all(&mut mailbox, &mut [&mut a, &mut copy, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut copy, &mut b]);
    assert_eq!(a.session.status().unwrap().reviews, 6);
    // The original's reviews keep their own times: they sort after the copy's, not dragged anywhere by them.
    let ledger = a.session.store().ledger().unwrap();
    let places: Vec<i64> = ledger.reviews.iter().map(|review| review.place).collect();
    let originals: Vec<i64> = ledger
        .reviews
        .iter()
        .filter(|review| {
            original
                .iter()
                .any(|event| event.event_id == review.event_id)
        })
        .map(|review| review.time_ms)
        .collect();
    assert_eq!(
        originals,
        original
            .iter()
            .map(|event| event.time_ms)
            .collect::<Vec<_>>()
    );
    assert!(places.is_sorted());
    drop(ledger);
    assert_records_rebuilt(vec![a, copy, b]);
}

#[test]
fn a_store_restored_from_a_backup_takes_its_own_later_events_back_and_sends_only_what_it_wrote_since()
 {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    let backup = a
        .session
        .store()
        .backup_if_grown()
        .unwrap()
        .expect("the log grew since the backup made at open");
    review(&mut a, Grade::Good);
    review(&mut a, Grade::Again);
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    let held = mailbox.count();
    // Restored: the log as it was at the backup.
    let SyncDevice {
        data,
        clock,
        session,
    } = a;
    drop(session);
    std::fs::copy(&backup, data.join("shuhari.db")).unwrap();
    let mut a = SyncDevice::open(&data, clock.peek(), 47);
    assert!(
        a.session
            .store()
            .events_unsent(&mailbox.id)
            .unwrap()
            .is_empty()
    );
    let merged = mailbox_receive(&mut a.session, &mailbox, usize::MAX).unwrap();
    assert!(
        merged
            .arrived
            .iter()
            .any(|event| event.device_id == a.session.store().device_id())
    );
    assert!(
        merged
            .arrived
            .iter()
            .all(|event| event.origin_seq.is_some())
    );
    // Only its marker of that merge is its own to send.
    let unsent = a.session.store().events_unsent(&mailbox.id).unwrap();
    assert_eq!(
        unsent
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        [EventSyncMerged::KIND]
    );
    review(&mut a, Grade::Hard);
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_eq!(
        mailbox.count(),
        held + 3,
        "the marker, the review and b's marker"
    );
    assert_alike(&mut [&mut a, &mut b]);
    assert_eq!(a.session.status().unwrap().reviews, 3);
    assert_records_rebuilt(vec![a, b]);
}

#[test]
fn merging_a_batch_again_changes_nothing() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    review(&mut a, Grade::Good);
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let after = b
        .session
        .store()
        .mailbox_cursors(&mailbox.id)
        .unwrap()
        .received_through;
    let batch = mailbox.after(after);
    let through = mailbox.count() as i64;
    let first = b
        .session
        .events_merge(&batch, &[], &mailbox.id, through)
        .unwrap();
    assert_eq!(first.arrived.len(), 1);
    assert!(first.marker.is_some());
    let events = b.session.store().events().unwrap();
    let again = b
        .session
        .events_merge(&batch, &[], &mailbox.id, through)
        .unwrap();
    assert!(again.arrived.is_empty() && again.marker.is_none());
    assert_eq!(b.session.store().events().unwrap(), events);
    assert_eq!(
        b.session
            .store()
            .mailbox_cursors(&mailbox.id)
            .unwrap()
            .received_through,
        through
    );
    // A batch fetched before, merged after: the cursor stays where it is.
    let stale = mailbox.after(after - 1);
    b.session
        .events_merge(&stale[..1], &[], &mailbox.id, after)
        .unwrap();
    assert_eq!(
        b.session
            .store()
            .mailbox_cursors(&mailbox.id)
            .unwrap()
            .received_through,
        through
    );
}

#[test]
fn a_batch_of_only_merge_markers_writes_no_marker() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    review(&mut b, Grade::Good);
    mailbox_send(&mut b.session, &mut mailbox, usize::MAX);
    // The first store takes the review in, writing a marker, and sends that.
    let merged = mailbox_receive(&mut a.session, &mailbox, usize::MAX).unwrap();
    assert!(merged.marker.is_some());
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let merged = mailbox_receive(&mut b.session, &mailbox, usize::MAX).unwrap();
    assert_eq!(
        merged
            .arrived
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        [EventSyncMerged::KIND]
    );
    assert!(merged.marker.is_none(), "no marker of a marker");
    assert_eq!(mailbox_send(&mut b.session, &mut mailbox, usize::MAX), 0);
    let EventBody::SyncMerged(marker) = merged.arrived[0].body().unwrap() else {
        panic!("a merge marker")
    };
    assert_eq!(marker.mailbox_id, mailbox.id);
    assert_eq!(marker.mailbox_through, mailbox.count() as i64 - 1);
}

#[test]
fn an_event_held_arriving_with_other_content_refuses_the_batch() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    review(&mut a, Grade::Good);
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let mut batch = mailbox.after(0);
    // The event held, altered, in the batch before the new one.
    let held = batch.len() - 2;
    batch[held].1.time_ms += 1;
    let batch = &batch[held..];
    let events = b.session.store().events().unwrap();
    let cursors = b.session.store().mailbox_cursors(&mailbox.id).unwrap();
    let result = b
        .session
        .events_merge(batch, &[], &mailbox.id, mailbox.count() as i64);
    assert!(matches!(
        support::error_user(result),
        ErrorUser::SyncEventConflict { .. }
    ));
    assert_eq!(
        b.session.store().events().unwrap(),
        events,
        "nothing merged"
    );
    assert_eq!(
        b.session.store().mailbox_cursors(&mailbox.id).unwrap(),
        cursors
    );
}

/// A batch the mailbox numbered with a gap inside it, starting past what the store holds, or ending elsewhere than it says, is refused whole: nothing merged, the cursor where it was.
#[test]
fn a_batch_numbered_out_of_step_with_the_mailbox_is_refused() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    review(&mut a, Grade::Good);
    review(&mut a, Grade::Good);
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let received = b
        .session
        .store()
        .mailbox_cursors(&mailbox.id)
        .unwrap()
        .received_through;
    let fresh = mailbox.after(received);
    assert_eq!(fresh.len(), 2);
    let events = b.session.store().events().unwrap();
    let cursors = b.session.store().mailbox_cursors(&mailbox.id).unwrap();
    let mut gapped = fresh.clone();
    gapped[1].0 += 1;
    let refused = [
        // A gap inside the batch.
        (gapped.clone(), gapped[1].0),
        // The first number past the one after the last merged: events in between are missing.
        (fresh[1..].to_vec(), fresh[1].0),
        // Said to end elsewhere than its last number.
        (fresh.clone(), fresh[1].0 + 1),
        (fresh.clone(), fresh[0].0),
    ];
    for (batch, through) in refused {
        assert!(
            matches!(
                support::error_user(b.session.events_merge(&batch, &[], &mailbox.id, through)),
                ErrorUser::SyncMailboxNumbers { .. }
            ),
            "{:?} through {through}",
            batch.iter().map(|(number, _)| *number).collect::<Vec<_>>()
        );
        assert_eq!(
            b.session.store().events().unwrap(),
            events,
            "nothing merged"
        );
        assert_eq!(
            b.session.store().mailbox_cursors(&mailbox.id).unwrap(),
            cursors
        );
    }
    // A stale repeat that runs on into what is new is taken: the part held is passed over.
    let overlapping = mailbox.after(received - 1);
    let merged = b
        .session
        .events_merge(&overlapping, &[], &mailbox.id, mailbox.count() as i64)
        .unwrap();
    assert_eq!(merged.arrived.len(), 2);
}

/// An event no store can hold (its payload not a JSON object) refuses the batch with a reason, merging nothing; a payload with whitespace around it is a JSON object, and is kept byte for byte.
#[test]
fn an_event_whose_payload_is_not_an_object_refuses_the_batch() {
    let World {
        mailbox: _mailbox,
        mut a,
        scene: _scene,
        ..
    } = world();
    let crafted = |id: &str, payload: &str| EventWire {
        number: 1,
        event_id: id.to_string(),
        device_id: "crafted-device".to_string(),
        format_version: 1,
        time_ms: SESSION_START_MS,
        utc_offset_minutes: 0,
        kind: "test-crafted".to_string(),
        payload: payload.to_string(),
    };
    let events = a.session.store().events().unwrap();
    for payload in ["[]", "\"text\"", "not json"] {
        let batch = [
            (1, crafted("crafted-fine", "{}")),
            (2, crafted("crafted-bad", payload)),
        ];
        let error = support::error_user(a.session.events_merge(&batch, &[], "crafted-mailbox", 2));
        assert!(
            matches!(&error, ErrorUser::SyncEventInvalid { event_id, .. } if event_id == "crafted-bad"),
            "{error:?}"
        );
        assert_eq!(
            a.session.store().events().unwrap(),
            events,
            "nothing merged"
        );
    }
    let padded = " \n {\"a\": 1}\t ";
    a.session
        .events_merge(
            &[(1, crafted("crafted-padded", padded))],
            &[],
            "crafted-mailbox",
            1,
        )
        .unwrap();
    let held = a.session.store().events().unwrap();
    assert!(
        held.iter()
            .any(|event| event.event_id == "crafted-padded" && event.payload == padded)
    );
}

/// A mailbox numbers its events from 1: a batch numbered from 0 is refused.
#[test]
fn a_batch_numbered_from_0_is_refused() {
    let World {
        mut a,
        scene: _scene,
        ..
    } = world();
    let event = EventWire {
        number: 1,
        event_id: "crafted-zero".to_string(),
        device_id: "crafted-device".to_string(),
        format_version: 1,
        time_ms: SESSION_START_MS,
        utc_offset_minutes: 0,
        kind: "test-crafted".to_string(),
        payload: "{}".to_string(),
    };
    assert!(matches!(
        support::error_user(
            a.session
                .events_merge(&[(0, event)], &[], "crafted-mailbox", 0)
        ),
        ErrorUser::SyncMailboxNumbers { .. }
    ));
}

/// Records a device could not use are passed over by number: with the events beside them they must still run on without a gap, and the cursor moves past them even when nothing in the batch is usable.
#[test]
fn skipped_numbers_close_the_gaps_between_events_and_a_batch_of_only_skipped_moves_the_cursor() {
    let World {
        mut a,
        scene: _scene,
        ..
    } = world();
    let crafted = |id: &str| EventWire {
        number: 1,
        event_id: id.to_string(),
        device_id: "crafted-device".to_string(),
        format_version: 1,
        time_ms: SESSION_START_MS,
        utc_offset_minutes: 0,
        kind: "test-crafted".to_string(),
        payload: "{}".to_string(),
    };
    let mailbox = "crafted-mailbox";
    let cursor = |a: &mut SyncDevice| {
        a.session
            .store()
            .mailbox_cursors(mailbox)
            .unwrap()
            .received_through
    };
    // Only skipped: the cursor moves, and no marker is written, as nothing arrived.
    let events = a.session.store().events().unwrap();
    let merged = a.session.events_merge(&[], &[1, 2], mailbox, 2).unwrap();
    assert!(merged.arrived.is_empty() && merged.marker.is_none());
    assert_eq!(cursor(&mut a), 2);
    assert_eq!(a.session.store().events().unwrap(), events);
    // Events with skipped numbers between and after them.
    let batch = [(3, crafted("crafted-three")), (5, crafted("crafted-five"))];
    let merged = a.session.events_merge(&batch, &[4, 6], mailbox, 6).unwrap();
    assert_eq!(merged.arrived.len(), 2);
    assert!(merged.marker.is_some());
    assert_eq!(cursor(&mut a), 6);
    // A gap the skipped numbers do not close is still refused, and so is a number given twice.
    let events = a.session.store().events().unwrap();
    for (batch, skipped, through) in [
        (vec![(7, crafted("crafted-seven"))], vec![9], 9),
        (vec![], vec![8], 8),
        (vec![(7, crafted("crafted-seven"))], vec![7, 8], 8),
    ] {
        assert!(
            matches!(
                support::error_user(a.session.events_merge(&batch, &skipped, mailbox, through)),
                ErrorUser::SyncMailboxNumbers { .. }
            ),
            "{skipped:?}"
        );
        assert_eq!(a.session.store().events().unwrap(), events);
        assert_eq!(cursor(&mut a), 6);
    }
}

#[test]
fn merging_is_refused_while_a_card_is_up() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    review(&mut a, Grade::Good);
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let batch = mailbox.after(0);
    assert!(matches!(
        b.session.review_next().unwrap(),
        SessionNext::Presented(_)
    ));
    let events = b.session.store().events().unwrap();
    assert!(matches!(
        b.session
            .events_merge(&batch, &[], &mailbox.id, mailbox.count() as i64),
        Err(shuhari_core::Error::SessionTransition { .. })
    ));
    assert_eq!(b.session.store().events().unwrap(), events);
    b.session.review_abandon(None, vec![]).unwrap();
    assert!(
        b.session
            .events_merge(&batch, &[], &mailbox.id, mailbox.count() as i64)
            .is_ok()
    );
}

#[test]
fn an_import_arriving_by_merge_is_applied_by_the_index() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world();
    // The collection changed in Anki and imported again on the first store: a card suspended.
    let mut fixture = AnkiFixture::review_deck();
    for card in &mut fixture.cards {
        if card.id == REVIEW_CARD_LEARNED {
            card.queue = -1;
        }
    }
    let eligible = |session: &mut Session| -> u64 {
        session
            .status()
            .unwrap()
            .decks
            .iter()
            .find(|deck| deck.deck.id == FIXTURE_DECK_TURKISH)
            .unwrap()
            .eligible
    };
    let before = eligible(&mut b.session);
    fixture.write(&scene.scene.collection);
    let imported = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[&scene.scene.data]);
    assert_eq!(
        b.session
            .store()
            .index()
            .unwrap()
            .import_latest()
            .unwrap()
            .unwrap()
            .event_id,
        imported.event.event_id
    );
    assert_alike(&mut [&mut a, &mut b]);
    assert_eq!(eligible(&mut b.session), before - 1);
    assert!(matches!(
        b.session.review_next().unwrap(),
        SessionNext::Presented(_)
    ));
    b.session.review_abandon(None, vec![]).unwrap();
}

/// An import is merged only once the store holds the files it names: a batch bringing one before its snapshot is refused whole, and taken once the snapshot is there.
#[test]
fn an_import_is_merged_only_after_its_snapshot() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world();
    let mut fixture = AnkiFixture::review_deck();
    fixture.cards[0].queue = -1;
    fixture.write(&scene.scene.collection);
    let imported = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    review(&mut a, Grade::Good);
    mailbox_send(&mut a.session, &mut mailbox, usize::MAX);
    let received = b
        .session
        .store()
        .mailbox_cursors(&mailbox.id)
        .unwrap()
        .received_through;
    let batch = mailbox.after(received);
    let events = b.session.store().events().unwrap();
    let snapshot = imported.summary.snapshot_sha256.clone();
    let error = support::error_user(b.session.events_merge(
        &batch,
        &[],
        &mailbox.id,
        mailbox.count() as i64,
    ));
    assert!(
        matches!(&error, ErrorUser::SyncFileMissing { event_id, kind: FileKind::Snapshot, name } if *event_id == imported.event.event_id && *name == snapshot),
        "{error:?}"
    );
    assert!(error.to_string().contains(&snapshot), "{error}");
    assert_eq!(
        b.session.store().events().unwrap(),
        events,
        "nothing merged"
    );
    let a_paths = a.session.store().paths().clone();
    let b_paths = b.session.store().paths().clone();
    file_write(
        &b_paths,
        FileKind::Snapshot,
        &snapshot,
        &file_read(&a_paths, FileKind::Snapshot, &snapshot).unwrap(),
    )
    .unwrap();
    let merged = b
        .session
        .events_merge(&batch, &[], &mailbox.id, mailbox.count() as i64)
        .unwrap();
    assert_eq!(merged.arrived.len(), batch.len());
    assert_eq!(
        b.session
            .store()
            .index()
            .unwrap()
            .import_latest()
            .unwrap()
            .unwrap()
            .event_id,
        imported.event.event_id
    );
}

#[test]
fn an_export_states_the_writer_s_number_of_each_event_received() {
    let World {
        scene: _scene,
        mut a,
        mut b,
        ..
    } = world();
    let written_on_a: std::collections::BTreeMap<String, i64> = a
        .session
        .store()
        .events()
        .unwrap()
        .into_iter()
        .filter(|event| event.origin_seq.is_none())
        .map(|event| (event.event_id, event.seq))
        .collect();
    let on_b = b.session.store().events().unwrap();
    let mut text = Vec::new();
    event_export_jsonl(&on_b, &mut text).unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8(text)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), on_b.len());
    let mut from_a = 0;
    for line in &lines {
        let event_id = line["event_id"].as_str().unwrap();
        match written_on_a.get(event_id) {
            Some(seq) => {
                assert_eq!(line["origin_seq"], *seq);
                from_a += 1;
            }
            // Its own, written there, states none.
            None => assert!(line.get("origin_seq").is_none(), "{line}"),
        }
    }
    assert_eq!(from_a, written_on_a.len());
}

#[test]
fn settings_changed_offline_on_two_stores_take_the_later_whole() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world();
    a.session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(30.0),
            ..support::settings_scheduler(Some(0.9), None)
        })
        .unwrap();
    b.clock.set(a.clock.peek() + 60_000);
    b.session
        .settings_set(&support::settings_scheduler(Some(0.8), None))
        .unwrap();
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
    let settings = a.session.settings().unwrap();
    assert_eq!(settings.recall_threshold, 0.8);
    assert_ne!(
        settings.daily_target_minutes, 30.0,
        "the later change wins whole"
    );
}

#[test]
fn a_local_import_sorting_before_one_held_leaves_the_held_one_latest() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world();
    // The second device, its clock an hour ahead, imports; the first holds that, then imports with its own clock.
    b.clock.set(a.clock.peek() + HOUR_MS);
    let held = b
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[]);
    let latest = |session: &mut Session| {
        session
            .store()
            .index()
            .unwrap()
            .import_latest()
            .unwrap()
            .unwrap()
            .event_id
    };
    assert_eq!(latest(&mut a.session), held.event.event_id);
    let local = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert!(local.event.time_ms < held.event.time_ms);
    assert_eq!(
        latest(&mut a.session),
        held.event.event_id,
        "the index applies imports in the fold's order"
    );
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    assert_alike(&mut [&mut a, &mut b]);
}

#[test]
fn a_change_written_while_a_later_stamped_one_of_its_kind_is_held_says_it_is_not_in_force() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world();
    // The second device, its clock an hour ahead, changes the settings, loads a model, hands the deck over again and imports.
    b.clock.set(a.clock.peek() + HOUR_MS);
    let settings = b
        .session
        .settings_set(&support::settings_scheduler(Some(0.8), None))
        .unwrap();
    let model = b.session.model_default().unwrap();
    let handover = b.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let import = b
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    for written in [&settings, &model, &handover] {
        assert!(
            written.not_in_force.is_empty(),
            "in force where it was written"
        );
    }
    assert!(import.not_in_force.is_none());
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[]);
    let later = |written: &shuhari_core::session::SessionWritten| {
        assert_eq!(written.not_in_force.len(), 1, "{:?}", written.not_in_force);
        written.not_in_force[0].in_force.clone()
    };
    let mine = a
        .session
        .settings_set(&support::settings_scheduler(Some(0.9), None))
        .unwrap();
    // The other store's settings are in force, for both groups: the scheduler's, which this one changed, and the indicator's, which it stated as they were.
    assert_eq!(mine.not_in_force.len(), 2);
    for part in &mine.not_in_force {
        assert_eq!(part.in_force.event_id, settings.event.event_id);
        assert_eq!(part.in_force.device_id, b.session.store().device_id());
        assert_eq!(part.in_force.time_ms, settings.event.time_ms);
        assert!(part.to_string().contains("not in force"));
    }
    assert_ne!(mine.not_in_force[0].part, mine.not_in_force[1].part);
    assert_eq!(a.session.settings().unwrap().recall_threshold, 0.8);
    let mine = a.session.model_load_frozen(&scene.frozen).unwrap();
    assert_eq!(later(&mine).event_id, model.event.event_id);
    let mine = a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    assert_eq!(later(&mine).event_id, handover.event.event_id);
    let mine = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(
        mine.not_in_force.unwrap().in_force.event_id,
        import.event.event_id
    );
}

/// An event of `kind` and `payload` from another device, stamped `time_ms`, merged into `device` as its mailbox would give it.
fn merge_crafted(device: &mut SyncDevice, kind: &str, payload: serde_json::Value, time_ms: i64) {
    let event = EventWire {
        number: 1,
        event_id: format!("crafted-{kind}-{time_ms}"),
        device_id: "crafted-device".to_string(),
        format_version: 1,
        time_ms,
        utc_offset_minutes: 0,
        kind: kind.to_string(),
        payload: payload.to_string(),
    };
    let number = device
        .session
        .store()
        .mailbox_cursors("crafted-mailbox")
        .unwrap()
        .received_through
        + 1;
    device
        .session
        .events_merge(&[(number, event)], &[], "crafted-mailbox", number)
        .unwrap();
}

/// The payload of the latest event of `kind` in `device`'s log.
fn payload_latest(device: &mut SyncDevice, kind: &str) -> serde_json::Value {
    let event = device
        .session
        .store()
        .events()
        .unwrap()
        .into_iter()
        .rev()
        .find(|event| event.kind == kind)
        .unwrap();
    serde_json::from_str(&event.payload).unwrap()
}

#[test]
fn a_write_is_in_force_unless_what_is_in_force_is_another_event() {
    let World {
        mut a,
        scene: _scene,
        ..
    } = world();
    let later_ms = a.clock.peek() + HOUR_MS;
    // A model-fit stamped later that this build cannot run: the model a loads now is the one in use, and is not reported otherwise.
    let mut unusable = payload_latest(&mut a, "model-fit");
    unusable["model"] = "fsrs-99".into();
    merge_crafted(&mut a, "model-fit", unusable, later_ms);
    let loaded = a.session.model_default().unwrap();
    assert!(loaded.not_in_force.is_empty(), "{:?}", loaded.not_in_force);
    assert_eq!(
        a.session.status().unwrap().model.unwrap().entry.event_id,
        loaded.event.event_id
    );
    // Settings stamped later whose indicator values this build cannot use: only the scheduler's group of a's change is not in force, and the report says so.
    let mut settings = support::settings_scheduler(Some(0.9), None);
    a.session.settings_set(&settings).unwrap();
    let mut half = payload_latest(&mut a, "settings");
    half["recall_threshold"] = 0.7.into();
    half["daily_target_minutes"] = (-5.0).into();
    merge_crafted(&mut a, "settings", half, later_ms + 1);
    settings.daily_target_minutes = Some(25.0);
    let written = a.session.settings_set(&settings).unwrap();
    assert_eq!(written.not_in_force.len(), 1, "{:?}", written.not_in_force);
    assert!(written.not_in_force[0].part.contains("scheduler"));
    assert_eq!(
        written.not_in_force[0].in_force.event_id,
        format!("crafted-settings-{}", later_ms + 1)
    );
    let in_force = a.session.settings().unwrap();
    assert_eq!(
        (in_force.recall_threshold, in_force.daily_target_minutes),
        (0.7, 25.0)
    );
}

#[test]
fn a_kept_fit_is_not_reported_out_of_force() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world_of(&AnkiFixture::trainable());
    // A fit kept by the other store, an hour ahead, is held; a fit this store keeps changes nothing in force either way.
    b.clock.set(a.clock.peek() + HOUR_MS);
    fit_automatic(&mut b.session);
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[]);
    let job = a
        .session
        .model_fit_job(&[1], shuhari_core::model_source::ModelFitRequest::Asked)
        .unwrap();
    // Parameters equal to the model in use's cannot beat it: the fit is kept.
    let in_use = a
        .session
        .status()
        .unwrap()
        .model
        .unwrap()
        .entry
        .payload
        .parameters
        .clone();
    let run = job
        .run_with(std::num::NonZeroUsize::new(1).unwrap(), |_, _| {
            Ok(shuhari_core::model::ModelFit {
                parameters: in_use.clone(),
                fallback: shuhari_core::model::ModelFallback::None,
            })
        })
        .unwrap();
    let shuhari_core::session::SessionFitStored::Written(fitted) =
        a.session.model_fit_store(run).unwrap()
    else {
        panic!("stored")
    };
    assert!(!fitted.adopted);
    assert!(fitted.written.not_in_force.is_empty());
}

#[test]
fn the_automatic_refit_rule_is_satisfied_by_one_fit_while_a_later_stamped_model_load_is_held() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world_of(&AnkiFixture::trainable());
    b.clock.set(a.clock.peek() + HOUR_MS);
    b.session.model_default().unwrap();
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[]);
    let fits = fits_while_due(&mut a.session, 5);
    assert_eq!(fits, 1, "one fit, and then the rule is satisfied");
    let refit = a.session.model_refit().unwrap();
    assert!(refit.since.unwrap().fit);
}

/// Fits as the app's automatic check does, with a stand-in for the library's training: a job, run and stored.
fn fit_automatic(session: &mut Session) {
    let job = session
        .model_fit_job(
            &[1, 2],
            shuhari_core::model_source::ModelFitRequest::Automatic,
        )
        .unwrap();
    let run = job
        .run_with(std::num::NonZeroUsize::new(2).unwrap(), |_, seed| {
            let mut parameters = shuhari_core::model::MODEL_DEFAULT_PARAMETERS.to_vec();
            parameters[0] *= 1.3 + seed as f32 / 10.0;
            Ok(shuhari_core::model::ModelFit {
                parameters,
                fallback: shuhari_core::model::ModelFallback::None,
            })
        })
        .unwrap();
    session.model_fit_store(run).unwrap();
}

/// Runs the automatic check `rounds` times, fitting whenever it says a fit is due; how many fits it made.
fn fits_while_due(session: &mut Session, rounds: usize) -> usize {
    let mut fits = 0;
    for _ in 0..rounds {
        if session.model_refit().unwrap().due.is_due() {
            fit_automatic(session);
            fits += 1;
        }
    }
    fits
}

/// The trainable collection with `rows` more Anki reviews of its first card, a day apart from `from_ms`: an import of it changes that many rows.
fn trainable_with_rows(from_ms: i64, rows: i64) -> AnkiFixture {
    let mut fixture = AnkiFixture::trainable();
    let card_id = fixture.cards[0].id;
    for index in 0..rows {
        fixture.revlog.push(support::revlog_kind(
            from_ms + index * DAY_MS,
            card_id,
            3,
            1,
        ));
    }
    fixture.revlog.sort_by_key(|row| row.id);
    fixture
}

#[test]
fn an_import_stamped_after_the_last_fit_is_counted_once_on_a_single_store() {
    let scene = SessionScene::with_fixture(&AnkiFixture::trainable());
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session
        .settings_set(&SettingsChange {
            refit_after_reviews: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(fits_while_due(&mut a.session, 3), 1, "the first fit");
    // Anki's history changes and is imported; then the clock steps back an hour.
    trainable_with_rows(1_799_000_000_000, 3).write(&scene.scene.collection);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.clock.advance(-HOUR_MS);
    assert_eq!(
        fits_while_due(&mut a.session, 5),
        1,
        "one refit for the import"
    );
}

#[test]
fn an_import_from_a_store_whose_clock_is_ahead_is_counted_once() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world_of(&AnkiFixture::trainable());
    a.session
        .settings_set(&SettingsChange {
            refit_after_reviews: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(fits_while_due(&mut a.session, 3), 1, "the first fit");
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    b.clock.set(a.clock.peek() + HOUR_MS);
    trainable_with_rows(1_799_000_000_000, 3).write(&scene.scene.collection);
    b.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let b_data = b.data.clone();
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[&b_data]);
    assert_eq!(
        fits_while_due(&mut a.session, 5),
        1,
        "one refit for the import"
    );
}

#[test]
fn reviews_a_fit_never_saw_count_toward_a_refit_wherever_their_clock_put_them() {
    let World {
        mut mailbox,
        mut a,
        mut b,
        scene: _scene,
    } = world_of(&wide_trainable());
    a.session
        .settings_set(&SettingsChange {
            refit_after_reviews: Some(3),
            ..Default::default()
        })
        .unwrap();
    exchange_all(&mut mailbox, &mut [&mut a, &mut b], &[]);
    // Offline, with its clock a day behind, the second store reviews four cards; the first reviews one, fits, and only then hears of them.
    a.clock.advance(3 * 365 * DAY_MS);
    b.clock.set(a.clock.peek() - DAY_MS);
    for _ in 0..4 {
        review(&mut b, Grade::Good);
    }
    review(&mut a, Grade::Good);
    fit_automatic(&mut a.session);
    let before = a.session.model_refit().unwrap();
    assert_eq!(before.reviews_since, 0);
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[]);
    let after = a.session.model_refit().unwrap();
    assert_eq!(
        after.reviews_since, 4,
        "stamped before the fit's cutoff, never seen by it"
    );
    assert!(after.due.is_due(), "{:?}", after.due);
    // On a store that only went forward the count is that of the reviews answered after the cutoff, as it always was.
    review(&mut a, Grade::Good);
    fit_automatic(&mut a.session);
    review(&mut a, Grade::Good);
    let refit = a.session.model_refit().unwrap();
    let collected = shuhari_core::card_history::collection_inputs(a.session.store()).unwrap();
    assert_eq!(
        refit.reviews_since,
        shuhari_core::model_source::reviews_after(
            &collected.inputs.cards,
            refit.since.unwrap().data_cutoff_ms
        )
    );
    assert_eq!(refit.reviews_since, 1);
}

#[test]
fn another_store_s_fit_arriving_after_a_later_stamped_load_does_not_stand_for_this_store_s() {
    let World {
        scene,
        mut mailbox,
        mut a,
        mut b,
    } = world_of(&AnkiFixture::trainable());
    let mut c = device(&scene, "c", SESSION_START_MS, 9);
    exchange_all(
        &mut mailbox,
        &mut [&mut a, &mut b, &mut c],
        &[&scene.scene.data],
    );
    // The second store, an hour ahead, loads the defaults; the third fits with its own clock, before that load by time, and the first hears of the load before the fit.
    b.clock.set(a.clock.peek() + HOUR_MS);
    b.session.model_default().unwrap();
    c.clock.set(a.clock.peek());
    fit_automatic(&mut c.session);
    exchange_all(&mut mailbox, &mut [&mut b, &mut a], &[]);
    exchange_all(&mut mailbox, &mut [&mut c, &mut a], &[]);
    let refit = a.session.model_refit().unwrap();
    assert!(
        !refit.since.as_ref().unwrap().fit,
        "the load, not the third store's fit"
    );
    assert!(refit.due.is_due(), "{:?}", refit.due);
}

/// Twelve more learned cards, and the trainable collection's deleted cards' history: enough to fit, and cards enough to review.
fn wide_trainable() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck_wide(12);
    let known: std::collections::BTreeSet<i64> = fixture.revlog.iter().map(|row| row.id).collect();
    fixture.revlog.extend(
        AnkiFixture::trainable()
            .revlog
            .into_iter()
            .filter(|row| !known.contains(&row.id)),
    );
    fixture.revlog.sort_by_key(|row| row.id);
    fixture
}
