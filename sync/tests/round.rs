//! A round of sync against a server in memory: stores that start apart end with the same events in the same order and the same state, the files the events need with them, whatever operation fails along the way.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeSet;

use shuhari_core::event::EventRevealButton;
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::settings::SettingsChange;
use shuhari_core::store_event::EventWire;
use shuhari_core::store_file::{FileKind, files_held};
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SESSION_START_MS, SessionScene, SyncDevice,
};
use shuhari_sync::crypt::{event_associated, record_seal};
use shuhari_sync::transport::RecordSealed;
use shuhari_sync::{
    SYNC_CLOCK_SKEW_WARN_MS, SyncEnd, SyncError, SyncMedia, SyncRound, SyncWarning, sync_push,
    sync_round,
};
use support::{FaultAt, Faults, LocalFaulty, MemoryServer, remote as remote_over};

const HOUR_MS: i64 = 3_600_000;

/// The review deck with media its cards reference (`AnkiFixture::media_referenced`) and the files in the media folder; a first device that imported it, handed the Turkish deck over, loaded a model and reviewed a card; a second, new, with no store yet; and a server holding nothing.
struct World {
    scene: SessionScene,
    remote: MemoryServer,
    a: SyncDevice,
    b: SyncDevice,
}

fn world() -> World {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck().media_referenced());
    scene.scene.media_files_put();
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    review(&mut a.session, Grade::Good);
    let b = device(&scene, "b", SESSION_START_MS + HOUR_MS, 8);
    World {
        remote: MemoryServer::new("mailbox-test", SESSION_START_MS),
        scene,
        a,
        b,
    }
}

fn device(scene: &SessionScene, name: &str, start_ms: i64, seed: u64) -> SyncDevice {
    SyncDevice::open(&scene.scene.root.path().join(name), start_ms, seed)
}

/// Puts the scheduler's next card up and grades it.
fn review(session: &mut Session, grade: Grade) {
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card is up")
    };
    review_up(session, grade);
}

/// Grades the card up.
fn review_up(session: &mut Session, grade: Grade) {
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session.review_grade(grade, false, 3, 4, vec![]).unwrap();
}

/// One round with no fault.
fn round(remote: &mut MemoryServer, device: &mut SyncDevice) -> SyncRound {
    let faults = Faults::default();
    sync_round(
        &mut remote_over(remote, &faults.clone()),
        &mut LocalFaulty {
            session: &mut device.session,
            faults,
        },
    )
    .unwrap()
}

fn media(round: &SyncRound) -> &SyncMedia {
    match &round.end {
        SyncEnd::Finished { media } => media.as_ref().unwrap(),
        SyncEnd::Interrupted => panic!("the round was interrupted"),
    }
}

/// Rounds on each device in turn, enough for every event and every marker of a merge to reach every device.
fn settle(remote: &mut MemoryServer, devices: &mut [&mut SyncDevice]) {
    for _ in 0..3 {
        for device in devices.iter_mut() {
            round(remote, device);
        }
    }
}

/// Every device holds the same events in the same order as the server, none twice, and folds them alike, each as a fresh build from its own log would; each holds the media its cards reference.
fn assert_alike(remote: &MemoryServer, devices: &mut [&mut SyncDevice]) {
    let held: BTreeSet<String> = remote.event_ids().into_iter().collect();
    assert_eq!(
        held.len(),
        remote.event_ids().len(),
        "the server holds each event once"
    );
    let (first, rest) = devices.split_first_mut().unwrap();
    let ids = first.fold_ids();
    assert_eq!(
        ids.iter().cloned().collect::<BTreeSet<_>>(),
        held,
        "the server holds what the stores hold"
    );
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

#[test]
fn a_new_store_without_the_anki_files_receives_an_import_and_shows_its_cards_with_their_media() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    let first = round(&mut remote, &mut a);
    assert_eq!(first.pushed.sent, a.session.store().events().unwrap().len());
    let kinds: Vec<FileKind> = first.pushed.files.up.iter().map(|file| file.kind).collect();
    assert_eq!(
        kinds,
        [
            FileKind::Snapshot,
            FileKind::Manifest,
            FileKind::Media,
            FileKind::Media,
            FileKind::Media
        ],
        "the snapshot, the manifest and the three media files referenced and present; not the one no card references"
    );
    let joined = round(&mut remote, &mut b);
    assert_eq!(joined.pushed.sent, 0, "a new store has nothing to send");
    assert_eq!(joined.files_down.len(), 2);
    assert_eq!(
        media(&joined),
        &SyncMedia {
            fetched: 3,
            here: 3,
            wanted: 3,
            absent: Vec::new(),
            damaged: Vec::new()
        }
    );
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_alike(&remote, &mut [&mut a, &mut b]);
    // The new store schedules and shows a card, and finds the media the cards name.
    let resolver = b.session.media_resolver().unwrap();
    let house = resolver.resolve("house.jpg").expect("house.jpg is known");
    assert_eq!(
        std::fs::read(house).unwrap(),
        shuhari_core::test_support::MEDIA_HOUSE
    );
    assert!(
        resolver
            .resolve("unreferenced.jpg")
            .is_some_and(|path| !path.exists()),
        "not fetched"
    );
    review(&mut b.session, Grade::Good);
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_alike(&remote, &mut [&mut a, &mut b]);
}

/// The scenario run under a fault: rounds on both devices in turn, with a review between. A device whose round failed is closed and opened again, as after a crash.
fn scenario_faulted(world: World, faults: &Faults) -> World {
    let World {
        scene,
        mut remote,
        a,
        b,
    } = world;
    let mut devices = vec![a, b];
    let mut seed = 100;
    for step in 0..5 {
        let index = step % 2;
        // Unless a fault kept the import or the model from it: a cut between pages can leave either behind.
        if step == 3 {
            match devices[1].session.review_next() {
                Ok(SessionNext::Presented(_)) => review_up(&mut devices[1].session, Grade::Hard),
                Ok(SessionNext::Nothing(_))
                | Err(shuhari_core::Error::User(
                    shuhari_core::ErrorUser::ImportNone | shuhari_core::ErrorUser::ModelNone,
                )) => {}
                Err(error) => panic!("{error}"),
            }
        }
        let device = &mut devices[index];
        let outcome = sync_round(
            &mut remote_over(&mut remote, &faults.clone()),
            &mut LocalFaulty {
                session: &mut device.session,
                faults: faults.clone(),
            },
        );
        let failed = match outcome {
            Err(error) => {
                assert!(error.to_string().contains("test-fault"), "{error}");
                true
            }
            Ok(SyncRound {
                end: SyncEnd::Finished { media: Err(error) },
                ..
            }) => {
                assert!(error.to_string().contains("test-fault"), "{error}");
                true
            }
            Ok(_) => false,
        };
        assert_eq!(device.session.live_verify().unwrap(), Vec::<String>::new());
        if failed {
            seed += 1;
            let crashed = devices.remove(index);
            devices.insert(index, crashed.reopen(seed));
        }
    }
    let b = devices.pop().unwrap();
    let a = devices.pop().unwrap();
    World {
        scene,
        remote,
        a,
        b,
    }
}

#[test]
fn a_round_cut_off_at_any_operation_loses_and_duplicates_nothing_and_later_rounds_converge() {
    for after in [false, true] {
        let mut index = 0;
        loop {
            let faults = Faults::default();
            faults.set(FaultAt::Index(index), after);
            let mut world = world();
            // Pages of two events, so that faults fall between pages too.
            world.remote.page_max = 2;
            let world = scenario_faulted(world, &faults);
            let hit = faults.hit();
            let World {
                scene: _scene,
                mut remote,
                mut a,
                mut b,
            } = world;
            settle(&mut remote, &mut [&mut a, &mut b]);
            assert_alike(&remote, &mut [&mut a, &mut b]);
            let joined_media = media(&round(&mut remote, &mut b)).clone();
            assert_eq!(
                joined_media.here, joined_media.wanted,
                "fault {index}, after {after}"
            );
            if !hit {
                // Past the last operation: every one has been cut off once.
                assert!(index > 90, "only {index} operations");
                break;
            }
            index += 1;
        }
    }
}

#[test]
fn events_the_server_took_whose_reply_was_lost_are_sent_again_harmlessly() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    let faults = Faults::default();
    faults.set(FaultAt::Named("records_append", 0), true);
    let result = sync_round(
        &mut remote_over(&mut remote, &faults.clone()),
        &mut LocalFaulty {
            session: &mut a.session,
            faults,
        },
    );
    assert!(matches!(result, Err(SyncError::Remote { .. })));
    let held = remote.count();
    assert_eq!(
        held,
        a.session.store().events().unwrap().len(),
        "the server took them"
    );
    assert_eq!(
        a.session
            .store()
            .mailbox_cursors(&remote.mailbox_id)
            .unwrap()
            .sent_through,
        0,
        "not recorded sent"
    );
    let again = round(&mut remote, &mut a);
    assert_eq!(again.pushed.sent, held, "sent again");
    assert_eq!(remote.count(), held, "and passed over");
    round(&mut remote, &mut b);
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_alike(&remote, &mut [&mut a, &mut b]);
}

/// A store sending a mailbox it never exchanged with sends every event it holds, in pages; it records them sent only once the server holds them all, so a send cut off between pages is made good by the next round, other stores' events in the later pages included.
#[test]
fn a_first_send_cut_off_between_pages_is_sent_again_whole() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    // More events from elsewhere than one page holds, of a kind this version passes over.
    let crafted: Vec<(i64, EventWire)> = (1..=600)
        .map(|number| {
            (
                number,
                EventWire {
                    number,
                    event_id: format!("crafted-{number:04}"),
                    device_id: "crafted-device".to_string(),
                    format_version: 1,
                    time_ms: SESSION_START_MS - HOUR_MS + number,
                    utc_offset_minutes: 0,
                    kind: "test-crafted".to_string(),
                    payload: "{}".to_string(),
                },
            )
        })
        .collect();
    a.session
        .events_merge(&crafted, &[], "mailbox-elsewhere", 600)
        .unwrap();
    let held = a.session.store().events().unwrap().len();
    let faults = Faults::default();
    faults.set(FaultAt::Named("records_append", 1), false);
    let result = sync_round(
        &mut remote_over(&mut remote, &faults.clone()),
        &mut a.session,
    );
    assert!(faults.hit());
    assert!(matches!(result, Err(SyncError::Remote { .. })));
    assert!(
        remote.count() > 0 && remote.count() < held,
        "one page taken"
    );
    assert_eq!(
        a.session
            .store()
            .mailbox_cursors(&remote.mailbox_id)
            .unwrap()
            .sent_through,
        0,
        "not recorded sent"
    );
    round(&mut remote, &mut a);
    let on_server: BTreeSet<String> = remote.event_ids().into_iter().collect();
    let here: BTreeSet<String> = a.fold_ids().into_iter().collect();
    assert!(
        here.is_subset(&on_server),
        "every event the store held reached the server"
    );
}

#[test]
fn a_file_neither_here_nor_on_the_server_is_reported_and_the_events_still_go() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    let needed = a.session.store().files_needed().unwrap();
    let paths = a.session.store().paths().clone();
    for file in &needed.required {
        std::fs::remove_file(shuhari_core::store_file::file_path(
            &paths, file.kind, &file.name,
        ))
        .unwrap();
    }
    let pushed = sync_push(
        &mut remote_over(&mut remote, &Faults::default()),
        &mut a.session,
    )
    .unwrap();
    assert_eq!(
        pushed.files.lacking,
        needed.required.into_iter().collect::<Vec<_>>()
    );
    assert!(pushed.files.up.is_empty());
    assert_eq!(pushed.sent, a.session.store().events().unwrap().len());
}

/// Records the device cannot use, in pages of nothing else and among events: damaged, injected by someone without the account's key, from a newer version (a field or a version byte this one does not know), naming another event than the id beside them, or holding a payload no store can hold. Each is passed over and counted as unreadable or as newer, the cursor moves past them, and the events after them arrive.
#[test]
fn records_a_device_cannot_use_are_passed_over_and_counted_and_the_round_goes_on() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    let keys = support::key_test().keys();
    let seal = |id: &str, plaintext: &[u8]| RecordSealed {
        event_id: id.to_string(),
        sealed: record_seal(&keys.record, &event_associated(id), plaintext),
    };
    let wire = |id: &str, payload: &str| {
        let mut json = serde_json::to_vec(&EventWire {
            number: 1,
            event_id: id.to_string(),
            device_id: "crafted-device".to_string(),
            format_version: 1,
            time_ms: SESSION_START_MS,
            utc_offset_minutes: 0,
            kind: "test-crafted".to_string(),
            payload: payload.to_string(),
        })
        .unwrap();
        json.insert(0, 1);
        json
    };
    let newer_field = {
        let mut event: serde_json::Value =
            serde_json::from_slice(&wire("crafted-newer-field", "{}")[1..]).unwrap();
        event["test_later_field"] = serde_json::json!(1);
        [vec![1], serde_json::to_vec(&event).unwrap()].concat()
    };
    let newer_version = [vec![2], wire("crafted-newer-version", "{}")[1..].to_vec()].concat();
    let other_key = shuhari_sync::crypt::MasterKey::from_bytes([9; 32]).keys();
    let unusable = [
        RecordSealed {
            event_id: "crafted-damaged".to_string(),
            sealed: vec![0x55; 300],
        },
        RecordSealed {
            event_id: "crafted-injected".to_string(),
            sealed: record_seal(
                &other_key.record,
                &event_associated("crafted-injected"),
                &wire("crafted-injected", "{}"),
            ),
        },
        seal(
            "crafted-not-an-object",
            &wire("crafted-not-an-object", "[]"),
        ),
        seal("crafted-not-json", b"\x01not json"),
        seal("crafted-renamed", &wire("crafted-other", "{}")),
        seal("crafted-newer-field", &newer_field),
        seal("crafted-newer-version", &newer_version),
    ];
    for record in unusable {
        remote.record_put(record);
    }
    remote.record_put(seal("crafted-fine", &wire("crafted-fine", "{}")));
    // Pages of two: some of nothing but records passed over.
    remote.page_max = 2;
    round(&mut remote, &mut a);
    let joined = round(&mut remote, &mut b);
    assert_eq!((joined.skipped_unreadable, joined.skipped_newer), (5, 2));
    media(&joined);
    assert_eq!(
        b.session
            .store()
            .mailbox_cursors(&remote.mailbox_id)
            .unwrap()
            .received_through,
        remote.count() as i64
    );
    let held = b.fold_ids();
    assert!(held.contains(&"crafted-fine".to_string()));
    assert!(
        !held
            .iter()
            .any(|id| id.starts_with("crafted-") && id != "crafted-fine"),
        "{held:?}"
    );
    // Offered no more under this mailbox id.
    let again = round(&mut remote, &mut b);
    assert_eq!((again.skipped_unreadable, again.skipped_newer), (0, 0));
    review(&mut b.session, Grade::Good);
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_eq!(a.fold_ids(), b.fold_ids());
}

/// A server restored from a backup and started again (a new mailbox id, the backup's events): every device sends everything it holds and takes in everything, so no event is lost, those only one device still holds included.
/// An import whose snapshot was lost on the device that made it, before it synced: that device still syncs whole (its own import is held, and needs no file to merge); another device takes in everything up to the import and stops there, naming the import and the file.
#[test]
fn an_import_whose_files_exist_nowhere_stops_receiving_at_it_and_says_so() {
    let World {
        scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    settle(&mut remote, &mut [&mut a, &mut b]);
    let mut fixture = AnkiFixture::review_deck().media_referenced();
    fixture.cards[0].queue = -1;
    fixture.write(&scene.scene.collection);
    let imported = a
        .session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let snapshot = imported.summary.snapshot_sha256.clone();
    std::fs::remove_file(shuhari_core::store_file::file_path(
        a.session.store().paths(),
        FileKind::Snapshot,
        &snapshot,
    ))
    .unwrap();
    let own = round(&mut remote, &mut a);
    assert_eq!(own.pushed.files.lacking.len(), 1);
    media(&own);
    let error = sync_round(
        &mut remote_over(&mut remote, &Faults::default()),
        &mut b.session,
    )
    .unwrap_err();
    assert!(
        matches!(&error, SyncError::ImportFileAbsent { event_id, kind: FileKind::Snapshot, name } if *event_id == imported.event.event_id && *name == snapshot),
        "{error:?}"
    );
    let text = error.to_string();
    assert!(
        text.contains(&imported.event.event_id) && text.contains(&snapshot),
        "{text}"
    );
}

/// A file the store holds damaged, or too large for a server, is not uploaded and is reported; the events are sent all the same.
#[test]
fn a_file_that_cannot_be_uploaded_is_reported_and_the_events_still_go() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    let paths = a.session.store().paths().clone();
    let needed = a.session.store().files_needed().unwrap();
    let damaged = media_wanted_first(&paths, &needed);
    std::fs::write(
        shuhari_core::store_file::file_path(&paths, FileKind::Media, &damaged),
        b"bit rot",
    )
    .unwrap();
    let snapshot = needed
        .required
        .iter()
        .find(|file| file.kind == FileKind::Snapshot)
        .unwrap()
        .clone();
    let large = shuhari_core::store_file::FILE_SNAPSHOT_SIZE_MAX + 1;
    std::fs::File::options()
        .write(true)
        .open(shuhari_core::store_file::file_path(
            &paths,
            FileKind::Snapshot,
            &snapshot.name,
        ))
        .unwrap()
        .set_len(large)
        .unwrap();
    let done = round(&mut remote, &mut a);
    // Not of its manifest's size, so not counted as here.
    assert_eq!(media(&done).damaged, std::slice::from_ref(&damaged));
    assert_eq!((media(&done).here, media(&done).wanted), (2, 3));
    let pushed = done.pushed;
    assert_eq!(pushed.sent, a.session.store().events().unwrap().len());
    assert_eq!(pushed.files.too_large, [(snapshot, large)]);
    assert_eq!(pushed.files.damaged.len(), 1);
    assert_eq!(pushed.files.damaged[0].0.name, damaged);
    assert_eq!(
        pushed.files.up.len(),
        3,
        "the manifest and the two media files that are sound"
    );
    assert_eq!(remote.count(), pushed.sent);
}

/// A server, or a proxy in front of it, refusing every upload (a body limit too small): the files are reported, and the events go all the same.
#[test]
fn files_the_server_refuses_are_reported_and_the_events_still_go() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    remote.puts_refused = true;
    let pushed = round(&mut remote, &mut a).pushed;
    assert!(pushed.files.up.is_empty());
    assert_eq!(
        pushed.files.refused.len(),
        5,
        "the snapshot, the manifest and three media files"
    );
    assert_eq!(pushed.sent, a.session.store().events().unwrap().len());
    assert_eq!(remote.count(), pushed.sent);
}

/// A media file the latest import wants, by name.
fn media_wanted_first(
    paths: &shuhari_core::store::StorePaths,
    needed: &shuhari_core::store::FilesNeeded,
) -> String {
    let manifest = needed.manifest_latest.as_ref().unwrap();
    shuhari_core::store_file::media_wanted(paths, manifest)
        .unwrap()
        .into_keys()
        .next()
        .unwrap()
}

#[test]
fn a_server_restored_from_a_backup_and_started_again_loses_nothing() {
    let World {
        scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    let mut c = device(&scene, "c", SESSION_START_MS + 2 * HOUR_MS, 9);
    let mut d = device(&scene, "d", SESSION_START_MS + 3 * HOUR_MS, 10);
    settle(&mut remote, &mut [&mut a, &mut b, &mut c, &mut d]);
    let backup = remote.clone();
    // After the backup: the first reviews and syncs, and the second takes that in; the fourth reviews, syncs and is never seen again, and only the third takes its review in.
    review(&mut a.session, Grade::Good);
    round(&mut remote, &mut a);
    round(&mut remote, &mut b);
    review(&mut d.session, Grade::Good);
    round(&mut remote, &mut d);
    round(&mut remote, &mut c);
    // Its review, and what else it sent, the third device holds alone of those left.
    let d_events: BTreeSet<String> = d.fold_ids().into_iter().collect();
    let c_held: BTreeSet<String> = c.fold_ids().into_iter().collect();
    let d_events: BTreeSet<String> = d_events.intersection(&c_held).cloned().collect();
    assert!(!d_events.is_subset(&a.fold_ids().into_iter().collect()));
    drop(d);
    let before: BTreeSet<String> = [&mut a, &mut b, &mut c]
        .into_iter()
        .flat_map(|device| device.fold_ids())
        .collect();
    // Restored and started again: a new mailbox id. The third device writes and syncs first.
    remote = backup;
    remote.mailbox_id = "mailbox-started-again".to_string();
    review(&mut c.session, Grade::Hard);
    round(&mut remote, &mut c);
    settle(&mut remote, &mut [&mut a, &mut b, &mut c]);
    assert_alike(&remote, &mut [&mut a, &mut b, &mut c]);
    let held: BTreeSet<String> = a.fold_ids().into_iter().collect();
    assert!(before.is_subset(&held), "nothing any device held is lost");
    assert!(
        d_events.is_subset(&held),
        "the gone device's events reached every device through the one that held them"
    );
}

/// A server whose data was replaced while it ran (the same mailbox id, fewer events): a device that has seen more stops, saying so.
#[test]
fn a_server_holding_fewer_events_under_the_same_mailbox_id_is_refused() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    round(&mut remote, &mut a);
    let backup = remote.clone();
    review(&mut a.session, Grade::Good);
    round(&mut remote, &mut a);
    round(&mut remote, &mut a);
    remote = backup;
    let error = sync_round(
        &mut remote_over(&mut remote, &Faults::default()),
        &mut a.session,
    )
    .unwrap_err();
    assert!(matches!(error, SyncError::ServerBehind { .. }), "{error}");
}

#[test]
fn sending_runs_with_a_card_up_and_a_round_with_a_card_up_stops_short_then_resumes() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    settle(&mut remote, &mut [&mut a, &mut b]);
    review(&mut a.session, Grade::Good);
    round(&mut remote, &mut a);
    // A card up on the second device: sending works; taking in does not.
    review(&mut b.session, Grade::Good);
    assert!(matches!(
        b.session.review_next().unwrap(),
        SessionNext::Presented(_)
    ));
    let pushed = sync_push(
        &mut remote_over(&mut remote, &Faults::default()),
        &mut b.session,
    )
    .unwrap();
    assert!(pushed.sent >= 1);
    let interrupted = round(&mut remote, &mut b);
    assert!(matches!(interrupted.end, SyncEnd::Interrupted));
    assert!(interrupted.merged.is_empty());
    b.session.review_abandon(None, vec![]).unwrap();
    let resumed = round(&mut remote, &mut b);
    assert!(!resumed.merged.is_empty());
    media(&resumed);
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_alike(&remote, &mut [&mut a, &mut b]);
}

#[test]
fn media_cut_off_resumes_with_the_next_file() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    round(&mut remote, &mut a);
    let held = |b: &mut SyncDevice| {
        files_held(b.session.store().paths(), FileKind::Media)
            .unwrap()
            .len()
    };
    // The snapshot and the manifest are fetched first, then the media one by one; the fault cuts the round off after one more file each time.
    for (round_index, nth) in [(0, 3), (1, 1)] {
        let faults = Faults::default();
        faults.set(FaultAt::Named("blob_get", nth), false);
        let outcome = sync_round(
            &mut remote_over(&mut remote, &faults.clone()),
            &mut LocalFaulty {
                session: &mut b.session,
                faults: Faults::default(),
            },
        )
        .unwrap();
        assert!(faults.hit());
        assert!(
            matches!(
                &outcome.end,
                SyncEnd::Finished {
                    media: Err(SyncError::Remote { .. })
                }
            ),
            "{:?}",
            outcome.end
        );
        assert_eq!(held(&mut b), round_index + 1, "each file fetched is kept");
    }
    let gets = remote.gets;
    let last = round(&mut remote, &mut b);
    assert_eq!(
        remote.gets - gets,
        1,
        "only the file not yet here is fetched"
    );
    assert_eq!(media(&last).here, 3);
    assert_eq!(media(&last).fetched, 1);
}

#[test]
fn a_server_clock_far_from_the_device_s_is_warned_of() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    assert!(round(&mut remote, &mut a).pushed.warnings.is_empty());
    remote.unencrypted = true;
    assert_eq!(
        round(&mut remote, &mut a).pushed.warnings,
        [SyncWarning::Unencrypted]
    );
    remote.unencrypted = false;
    remote.time_ms = a.clock.peek() + SYNC_CLOCK_SKEW_WARN_MS + 60_000;
    let warned = round(&mut remote, &mut a);
    assert!(matches!(
        warned.pushed.warnings[..],
        [SyncWarning::ClockSkew { server_ms, .. }] if server_ms == remote.time_ms
    ));
}

#[test]
fn a_store_joining_page_by_page_has_no_refit_due_for_what_the_last_fit_saw() {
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
    a.session.model_load_frozen(&scene.frozen).unwrap();
    for _ in 0..3 {
        review(&mut a.session, Grade::Good);
        a.clock.advance(HOUR_MS);
    }
    fit_automatic(&mut a.session);
    assert!(!a.session.model_refit().unwrap().due.is_due());
    let mut remote = MemoryServer::new("mailbox-test", SESSION_START_MS);
    round(&mut remote, &mut a);
    let mut b = device(&scene, "b", SESSION_START_MS + 10 * HOUR_MS, 8);
    remote.page_max = 2;
    let joined = round(&mut remote, &mut b);
    assert!(joined.merged.len() > 3, "in pages");
    let refit = b.session.model_refit().unwrap();
    assert_eq!(refit.reviews_since, 0, "{refit:?}");
    assert!(!refit.due.is_due(), "{refit:?}");
}

/// Fits as an automatic refit does, with made-up parameters in place of the library's fit.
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

/// A blob gone from the server (expired, or the server restored without it) leaves its link naming nothing: the file reads as absent there, and the next round of a device holding it sends the blob again.
#[test]
fn a_file_whose_blob_is_gone_from_the_server_is_sent_again_by_the_next_round() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    round(&mut remote, &mut a);
    let links = remote.links.len();
    let gone = remote.blobs.keys().next().unwrap().clone();
    remote.blobs.remove(&gone);
    let again = round(&mut remote, &mut a);
    assert_eq!(again.pushed.files.up.len(), 1, "{:?}", again.pushed.files);
    assert!(remote.blobs.contains_key(&gone));
    assert_eq!(remote.links.len(), links, "the link stands");
    round(&mut remote, &mut b);
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_alike(&remote, &mut [&mut a, &mut b]);
}

/// A round cut off between a blob and its link, or before the blob: no link ever names a blob not sent, and the next round completes what was cut off.
#[test]
fn a_blob_is_sent_before_its_link_and_a_round_cut_off_between_them_is_completed_later() {
    for (at, after) in [("blob_put", false), ("blob_put", true), ("link_put", false)] {
        let World {
            scene: _scene,
            mut remote,
            mut a,
            mut b,
        } = world();
        let faults = Faults::default();
        faults.set(FaultAt::Named(at, 0), after);
        assert!(sync_round(&mut remote_over(&mut remote, &faults), &mut a.session).is_err());
        assert!(faults.hit());
        assert!(remote.links.is_empty(), "{at}, after {after}: no link yet");
        assert_eq!(remote.blobs.len(), usize::from(after || at == "link_put"));
        let done = round(&mut remote, &mut a);
        assert_eq!(done.pushed.files.up.len(), 5);
        assert_eq!((remote.blobs.len(), remote.links.len()), (5, 5));
        round(&mut remote, &mut b);
        settle(&mut remote, &mut [&mut a, &mut b]);
        assert_alike(&remote, &mut [&mut a, &mut b]);
    }
}

/// A device whose key is not the account's (the account set up again with another key, under the same password) neither sends nor receives.
#[test]
fn a_device_with_another_key_neither_sends_nor_receives() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    remote.key_check = shuhari_sync::crypt::MasterKey::from_bytes([9; 32])
        .keys()
        .check
        .to_vec();
    let error = sync_round(
        &mut remote_over(&mut remote, &Faults::default()),
        &mut a.session,
    )
    .unwrap_err();
    assert!(matches!(error, SyncError::KeyMismatch), "{error}");
    assert_eq!(
        (remote.count(), remote.blobs.len(), remote.links.len()),
        (0, 0, 0)
    );
    assert_eq!(
        a.session
            .store()
            .mailbox_cursors(&remote.mailbox_id)
            .unwrap(),
        Default::default()
    );
}

/// A link damaged on the server leaves its file reading as absent there; the next round of a device holding the file puts a sound link over it, and another device then fetches the file.
#[test]
fn a_damaged_link_is_replaced_by_the_next_round_of_a_device_holding_the_file() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    round(&mut remote, &mut a);
    let blobs = remote.blobs.len();
    let damaged = remote.links.keys().next().unwrap().clone();
    remote.links.insert(damaged.clone(), vec![0x55; 300]);
    let again = round(&mut remote, &mut a);
    assert_eq!(again.pushed.files.up.len(), 1, "{:?}", again.pushed.files);
    assert_eq!(
        remote.blobs.len(),
        blobs,
        "the blob was held: not sent again"
    );
    assert_ne!(remote.links[&damaged], vec![0x55; 300]);
    round(&mut remote, &mut b);
    settle(&mut remote, &mut [&mut a, &mut b]);
    assert_alike(&remote, &mut [&mut a, &mut b]);
}

/// A server giving the same first page again however far the device has come: the round stops, saying so, rather than ask again for ever.
#[test]
fn a_server_replaying_a_page_already_taken_in_stops_the_round() {
    struct Replaying<'a>(support::TransportFaulty<'a>);
    impl shuhari_sync::transport::SyncTransport for Replaying<'_> {
        fn info(&mut self) -> Result<shuhari_sync::transport::TransportInfo, SyncError> {
            self.0.info()
        }
        fn records_after(
            &mut self,
            _after: i64,
            limit: usize,
        ) -> Result<Vec<(i64, RecordSealed)>, SyncError> {
            self.0.records_after(0, limit)
        }
        fn records_append(
            &mut self,
            mailbox_id: &str,
            records: &[RecordSealed],
        ) -> Result<(), SyncError> {
            self.0.records_append(mailbox_id, records)
        }
        fn blobs_held(&mut self, ids: &[String]) -> Result<BTreeSet<String>, SyncError> {
            self.0.blobs_held(ids)
        }
        fn blob_get(&mut self, id: &str) -> Result<Option<Vec<u8>>, SyncError> {
            self.0.blob_get(id)
        }
        fn blob_put(&mut self, id: &str, sealed: &[u8]) -> Result<(), SyncError> {
            self.0.blob_put(id, sealed)
        }
        fn links(&mut self) -> Result<Vec<shuhari_sync::transport::LinkSealed>, SyncError> {
            self.0.links()
        }
        fn link_put(
            &mut self,
            mailbox_id: &str,
            link: &shuhari_sync::transport::LinkSealed,
        ) -> Result<(), SyncError> {
            self.0.link_put(mailbox_id, link)
        }
    }
    let World {
        scene: _scene,
        mut remote,
        mut a,
        ..
    } = world();
    round(&mut remote, &mut a);
    round(&mut remote, &mut a);
    let mut replaying = shuhari_sync::encrypted::EncryptedRemote::new(
        Replaying(support::TransportFaulty {
            server: &mut remote,
            faults: Faults::default(),
        }),
        &support::key_test(),
    );
    let error = sync_round(&mut replaying, &mut a.session).unwrap_err();
    assert!(matches!(error, SyncError::Remote { .. }), "{error}");
}

/// A server withholding a record from the middle of the mailbox (a hole in the numbers): the round stops with the store's refusal, and the device takes in nothing past the hole.
#[test]
fn a_hole_in_the_mailbox_stops_the_round_and_is_not_passed_over() {
    let World {
        scene: _scene,
        mut remote,
        mut a,
        mut b,
    } = world();
    round(&mut remote, &mut a);
    remote.records.remove(1);
    let error = sync_round(
        &mut remote_over(&mut remote, &Faults::default()),
        &mut b.session,
    )
    .unwrap_err();
    assert!(
        matches!(
            &error,
            SyncError::Core(shuhari_core::Error::User(
                shuhari_core::ErrorUser::SyncMailboxNumbers { .. }
            ))
        ),
        "{error:?}"
    );
    assert_eq!(
        b.session
            .store()
            .mailbox_cursors(&remote.mailbox_id)
            .unwrap()
            .received_through,
        0
    );
}
