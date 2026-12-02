//! Stores exchanging through a mailbox fold alike: after any interleaving of reviews (the same card on several stores among them), corrections, abandonments, settings changes and model loads on two or three stores, each with its own clock, and exchanges in any order and in partial batches, once all have exchanged everything they hold the same events in the same order, their live states are equal, each equals a fresh build from its own log, and every review re-derives on the store that made it.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::collections::{BTreeMap, BTreeSet};

use shuhari_core::event::{EventBody, EventRevealButton};
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext, SessionPhase};
use shuhari_core::{Error, ErrorUser};
use support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, Mailbox, SESSION_START_MS, SessionScene, SyncDevice,
    mailbox_receive, mailbox_send,
};

/// xorshift64*: deterministic, so a failing seed can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn grade(rng: &mut Rng) -> Grade {
    [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy][rng.below(4) as usize]
}

/// Whether a step's outcome is one a well-behaved caller may see: success, or a step refused as out of order (a merge while a card is up among them).
fn acceptable<T>(result: Result<T, Error>, step: &str) {
    match result {
        Ok(_) | Err(Error::SessionTransition { .. }) => {}
        Err(other) => panic!("{step}: {other:?}"),
    }
}

/// What the runs did, to show the steps reached what the test is about.
#[derive(Default, Debug)]
struct Reached {
    /// Cards reviewed on more than one store.
    cards_shared: u64,
    /// Corrections that sort before the review they correct.
    corrections_before: u64,
    /// Events a store wrote that sort before an event it already held, so that its live state could not take them in place.
    written_not_last: u64,
    /// Merges refused while a card was up, and partial batches merged.
    merges_refused: u64,
    partial: u64,
}

/// The devices exchange with the mailbox in turn until a round moves nothing.
fn exchange_all(mailbox: &mut Mailbox, devices: &mut [SyncDevice]) {
    for _ in 0..support::SYNC_EXCHANGE_ROUNDS_MAX {
        let mut moved = 0;
        for device in devices.iter_mut() {
            acceptable(device.session.review_abandon(None, Vec::new()), "the end");
            moved += device.exchange(mailbox, &[]);
        }
        if moved == 0 {
            return;
        }
    }
    panic!("the devices' exchanges did not settle");
}

/// `steps` random steps from `seed` on `stores` stores of the review deck.
fn run(seed: u64, stores: usize, steps: usize, fixture: &AnkiFixture) -> Reached {
    let scene = SessionScene::with_fixture(fixture);
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut mailbox = Mailbox::new(&format!("mailbox-{seed}"));
    let mut devices = vec![SyncDevice::open(
        &scene.scene.data,
        SESSION_START_MS,
        100 + seed,
    )];
    devices[0]
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    devices[0]
        .session
        .deck_handover(FIXTURE_DECK_TURKISH)
        .unwrap();
    devices[0].session.model_load_frozen(&scene.frozen).unwrap();
    devices[0].exchange(&mut mailbox, &[]);
    for index in 1..stores {
        // Each its own seed, and its clock up to three hours either side of the first's.
        let offset_ms = rng.below(6 * 3_600_000) as i64 - 3 * 3_600_000;
        let mut device = SyncDevice::open(
            &scene.scene.root.path().join(format!("store {index}")),
            SESSION_START_MS + offset_ms,
            100 * (index as u64 + 1) + seed,
        );
        device.exchange(&mut mailbox, &[&scene.scene.data]);
        devices.push(device);
    }
    let mut reached = Reached::default();
    for step in 0..steps {
        let at = rng.below(stores as u64) as usize;
        let action = rng.below(17);
        let label =
            format!("seed {seed}, {stores} stores, step {step}, store {at}, action {action}");
        let device = &mut devices[at];
        match action {
            // A whole review, of the scheduler's pick or a new card; any card left up taken down first.
            0..=4 => {
                acceptable(device.session.review_abandon(None, Vec::new()), &label);
                let next = if rng.below(4) == 0 {
                    device.session.review_new()
                } else {
                    device.session.review_next()
                };
                if let Ok(SessionNext::Presented(_)) = next {
                    device.session.review_shown(1).unwrap();
                    device.clock.advance(1_000 * rng.below(30) as i64);
                    let button = if rng.below(6) == 0 {
                        EventRevealButton::Stuck
                    } else {
                        EventRevealButton::Show
                    };
                    device
                        .session
                        .review_reveal(button.clone(), 2, Vec::new())
                        .unwrap();
                    if button == EventRevealButton::Stuck {
                        device.session.review_continue(3, 4, Vec::new()).unwrap();
                    } else {
                        device
                            .session
                            .review_grade(grade(&mut rng), rng.below(5) == 0, 3, 4, Vec::new())
                            .unwrap();
                    }
                } else {
                    acceptable(next, &label);
                }
            }
            // A card put up and left up, or taken down at once.
            5 => {
                if device.session.phase() == SessionPhase::Idle {
                    acceptable(device.session.review_next(), &label);
                }
                if rng.below(2) == 0 {
                    acceptable(device.session.review_shown(1), &label);
                    acceptable(device.session.review_abandon(None, Vec::new()), &label);
                }
            }
            // A correction of any review this store holds, from whichever store wrote it.
            6 => {
                let reviews: Vec<String> = device
                    .session
                    .store()
                    .ledger()
                    .unwrap()
                    .reviews
                    .iter()
                    .map(|review| review.event_id.clone())
                    .collect();
                if !reviews.is_empty() {
                    let review = &reviews[rng.below(reviews.len() as u64) as usize];
                    let (grade, guessed) = match rng.below(3) {
                        0 => (Some(grade(&mut rng)), None),
                        1 => (None, Some(rng.below(2) == 0)),
                        _ => (Some(grade(&mut rng)), Some(rng.below(2) == 0)),
                    };
                    match device.session.review_correct(review, grade, guessed) {
                        Ok(_) | Err(Error::User(ErrorUser::GuessStuck { .. })) => {}
                        Err(other) => panic!("{label}: {other:?}"),
                    }
                }
            }
            7 => {
                let threshold = [0.5, 0.85, 0.95][rng.below(3) as usize];
                let gap = [0, 60_000, 3_600_000][rng.below(3) as usize];
                device
                    .session
                    .settings_set(&support::settings_scheduler(Some(threshold), Some(gap)))
                    .unwrap();
            }
            8 => {
                if rng.below(2) == 0 {
                    device.session.model_load_frozen(&scene.frozen).unwrap();
                } else {
                    device.session.model_default().unwrap();
                }
            }
            // Minutes, hours or days on; now and then back by up to two hours.
            9 => device.clock.advance(60_000 * (1 + rng.below(30) as i64)),
            10 => device.clock.advance(3_600_000 * (1 + rng.below(12) as i64)),
            11 if rng.below(3) == 0 => device.clock.advance(86_400_000 * (1 + rng.below(5) as i64)),
            11 => device
                .clock
                .advance(-1_000 * (1 + rng.below(2 * 3_600) as i64)),
            // The clock standing still, so that events share a stamp and their device's numbers order them; or moving again.
            16 => device
                .clock
                .step_set(if rng.below(2) == 0 { 0 } else { 1_000 }),
            // Part of what it has not sent, or of what it has not received; or everything both ways.
            12 => {
                mailbox_send(&mut device.session, &mut mailbox, 1 + rng.below(4) as usize);
            }
            13 | 14 => {
                let limit = 1 + rng.below(4) as usize;
                let up = device.session.phase() != SessionPhase::Idle;
                let after = device
                    .session
                    .store()
                    .mailbox_cursors(&mailbox.id)
                    .unwrap()
                    .received_through;
                let batch: Vec<_> = mailbox.after(after).into_iter().take(limit).collect();
                if let Some(&(through, _)) = batch.last() {
                    let result = device
                        .session
                        .events_merge(&batch, &[], &mailbox.id, through);
                    if up {
                        assert!(
                            matches!(result, Err(Error::SessionTransition { .. })),
                            "{label}: a merge with a card up is refused"
                        );
                        reached.merges_refused += 1;
                    } else {
                        result.unwrap();
                        reached.partial += u64::from((through as usize) < mailbox.count());
                    }
                }
            }
            _ => {
                acceptable(device.session.review_abandon(None, Vec::new()), &label);
                device.exchange(&mut mailbox, &[]);
                // A whole receive goes through `mailbox_receive` too.
                assert!(mailbox_receive(&mut device.session, &mailbox, usize::MAX).is_none());
            }
        }
        assert_eq!(
            device.session.live_verify().unwrap(),
            Vec::<String>::new(),
            "{label}: the live state drifted from the log"
        );
    }
    exchange_all(&mut mailbox, &mut devices);
    let ids = devices[0].fold_ids();
    for index in 0..stores {
        assert_eq!(
            devices[index].fold_ids(),
            ids,
            "seed {seed}: store {index} holds other events or folds them in another order"
        );
        assert_eq!(
            devices[index].session.live_verify().unwrap(),
            Vec::<String>::new()
        );
        for other in index + 1..stores {
            let (left, right) = devices.split_at_mut(other);
            assert_eq!(
                left[index]
                    .session
                    .live_compare(&mut right[0].session)
                    .unwrap(),
                Vec::<String>::new(),
                "seed {seed}: stores {index} and {other} fold alike"
            );
        }
        // Every store can schedule after it all.
        acceptable(devices[index].session.review_next(), "the end");
        acceptable(
            devices[index].session.review_abandon(None, Vec::new()),
            "the end",
        );
    }
    reached_count(&mut devices[0].session, &mut reached);
    for device in devices.iter_mut() {
        reached.written_not_last += written_not_last(&mut device.session);
    }
    for device in devices {
        let SyncDevice { data, session, .. } = device;
        let events = session.into_store().events().unwrap();
        support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    }
    reached
}

fn reached_count(session: &mut Session, reached: &mut Reached) {
    let ledger = session.store().ledger().unwrap();
    let mut devices_of: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut place_of = BTreeMap::new();
    for review in &ledger.reviews {
        devices_of
            .entry(review.payload.card_id.clone())
            .or_default()
            .insert(review.device_id.clone());
        place_of.insert(review.event_id.clone(), review.place);
    }
    reached.cards_shared += devices_of
        .values()
        .filter(|devices| devices.len() > 1)
        .count() as u64;
    reached.corrections_before += ledger
        .corrections
        .iter()
        .filter(|correction| {
            place_of
                .get(&correction.payload.review_event_id)
                .is_some_and(|&place| correction.place < place)
        })
        .count() as u64;
}

/// Events the store wrote that sort before an event that arrived before them.
fn written_not_last(session: &mut Session) -> u64 {
    let events = session.store().events().unwrap();
    let mut place_of = BTreeMap::new();
    for (place, event) in shuhari_core::event_ledger::events_fold_order(&events)
        .into_iter()
        .enumerate()
    {
        place_of.insert(event.event_id.clone(), place);
    }
    let mut highest = None;
    let mut count = 0;
    for event in &events {
        let place = place_of[&event.event_id];
        if event.origin_seq.is_none()
            && matches!(
                event.body(),
                Ok(EventBody::Review(_)
                    | EventBody::ReviewCorrection(_)
                    | EventBody::ReviewAbandoned(_))
            )
            && highest.is_some_and(|highest| place < highest)
        {
            count += 1;
        }
        highest = highest.max(Some(place));
    }
    count
}

#[test]
fn two_stores_exchanging_in_any_order_fold_alike() {
    let mut total = Reached::default();
    for seed in 1..=12 {
        let reached = run(seed, 2, 120, &AnkiFixture::review_deck());
        total.cards_shared += reached.cards_shared;
        total.corrections_before += reached.corrections_before;
        total.written_not_last += reached.written_not_last;
        total.merges_refused += reached.merges_refused;
        total.partial += reached.partial;
    }
    eprintln!("reached: {total:?}");
    assert!(total.cards_shared > 0, "cards were reviewed on both stores");
    assert!(
        total.corrections_before > 0,
        "corrections sorted before their reviews"
    );
    assert!(
        total.written_not_last > 0,
        "stores wrote events sorting before ones they held"
    );
    assert!(
        total.merges_refused > 0,
        "merges were refused with a card up"
    );
    assert!(total.partial > 0, "partial batches were merged");
}

#[test]
fn three_stores_exchanging_in_any_order_fold_alike() {
    let mut total = Reached::default();
    for seed in 1..=8 {
        let reached = run(seed, 3, 150, &AnkiFixture::review_deck_wide(6));
        total.cards_shared += reached.cards_shared;
        total.corrections_before += reached.corrections_before;
        total.written_not_last += reached.written_not_last;
        total.partial += reached.partial;
    }
    eprintln!("reached: {total:?}");
    assert!(
        total.cards_shared > 0,
        "cards were reviewed on several stores"
    );
    assert!(
        total.corrections_before > 0,
        "corrections sorted before their reviews"
    );
    assert!(
        total.written_not_last > 0,
        "stores wrote events sorting before ones they held"
    );
    assert!(total.partial > 0, "partial batches were merged");
}
