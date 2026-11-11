//! Fixtures written by versions of the store with review events (store format version 1 throughout). Each must load in every future version: never regenerate or edit one, and never weaken its test. A later version that writes something new gets its own fixture beside them.
//!
//! - `tests/fixtures/store-v1-session/` was written by the version that added media, deck handovers, settings, models and review events: a stuck review written at the press, a model-fit without `model` and `gaps`, a first-format media manifest, no `client`. Its writer is not kept; its `events.jsonl` says what it did.
//! - `tests/fixtures/store-v1-session2/` was written, by the version of commit d20e605, with `store_fixture_v1_session2_write` below as it stood then: every media file stored, a fitted model, a focus lapse with no regained time, an abandonment after the reveal, an import with conflicts, a stuck review written when the user moved on.
//! - `tests/fixtures/store-v1-session3/` was written by `store_fixture_v1_session3_write` below, by the version that fits several seeds: an adopted fit with the seeds tried, its loss and kind, and the model it replaced with the margins; a refit that kept it (`model-fit-kept`); a frozen file of research format 2 added after analysis.
//!
//! A writer function is kept only as a record of how its fixture was made. The checked-in fixture is the truth: a writer run by a later version writes something different (other APIs, other fields), so it is never rerun to "update" a fixture, and it is not expected to reproduce one.

mod support;

use std::path::{Path, PathBuf};

use ezber_core::event::{EventBody, EventModelSource, EventRevealButton};
use ezber_core::history::Grade;
use ezber_core::session::{Session, SessionNext};
use ezber_core::store::{StoreOpenMode, StorePaths};
use ezber_core::store_event::event_export_jsonl;
use ezber_core::template::MediaBase;
use support::{
    FIXTURE_DECK_TURKISH, REVIEW_CARD_LEARNED, SESSION_MEDIA_BASE, SessionScene, dir_names,
    store_open_mode,
};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session")
}

fn fixture2_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session2")
}

fn fixture3_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session3")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn store_fixture_v1_session_loads() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    // The store writes backups and the index on open, so work on a copy.
    copy_dir(&fixture_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "settings",
            "model-fit",
            "review",
            "review",
            "review-correction",
            "review-abandoned"
        ]
    );
    for event in &events {
        let extra_empty = match event.body().unwrap() {
            EventBody::Import(payload) => payload.extra.is_empty(),
            EventBody::DeckHandover(payload) => payload.extra.is_empty(),
            EventBody::Settings(payload) => payload.extra.is_empty(),
            EventBody::ModelFit(payload) => payload.extra.is_empty(),
            EventBody::ModelFitKept(payload) => payload.extra.is_empty(),
            EventBody::Review(payload) => payload.extra.is_empty(),
            EventBody::ReviewCorrection(payload) => payload.extra.is_empty(),
            EventBody::ReviewAbandoned(payload) => payload.extra.is_empty(),
            EventBody::Unknown { kind, .. } => panic!("unknown kind {kind}"),
        };
        assert!(
            extra_empty,
            "event {} has fields this version does not know",
            event.seq
        );
    }
    let EventBody::Import(import) = events[0].body().unwrap() else {
        unreachable!()
    };
    assert_eq!(
        (
            import.media_referenced,
            import.media_stored_new,
            import.media_missing,
            import.cards_unsupported,
            import.media_dir_present
        ),
        (Some(2), Some(1), Some(1), Some(1), Some(true))
    );
    let EventBody::Review(graded) = events[4].body().unwrap() else {
        unreachable!()
    };
    assert_eq!(graded.grade, Some(3));
    assert_eq!(graded.scheduler.recall_threshold, 0.9);
    let EventBody::Review(stuck) = events[5].body().unwrap() else {
        unreachable!()
    };
    assert_eq!(stuck.reveal_button, EventRevealButton::Stuck);
    assert!(stuck.scheduler.user_override);

    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    // The index is not part of the fixture; it is rebuilt from the snapshot and the manifest, and the session builds on it.
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(session.store().index_rebuilt().is_some());
    assert_eq!(status.media.as_ref().unwrap().missing, vec!["gone.png"]);
    assert_eq!(status.unsupported.len(), 1);
    assert_eq!(status.settings.recall_threshold, 0.9);
    assert!(status.model.is_some());
    assert!(session.store().media_path("house.jpg").unwrap().is_some());
    assert!(session.store().index_inconsistencies().unwrap().is_empty());
    let prediction = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!(prediction.memory.unwrap().reviews, 3);
    session.peek().unwrap();
}

#[test]
fn store_fixture_v1_session2_loads() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture2_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "settings",
            "model-fit",
            "review",
            "review",
            "review-abandoned",
            "review-correction",
            "import"
        ]
    );
    let bodies: Vec<EventBody> = events.iter().map(|event| event.body().unwrap()).collect();
    let EventBody::ModelFit(fit) = &bodies[3] else {
        unreachable!()
    };
    assert_eq!(fit.source, EventModelSource::Fit);
    assert!(!fit.fallback);
    let EventBody::Review(graded) = &bodies[4] else {
        unreachable!()
    };
    assert!(
        graded
            .focus_lapses
            .iter()
            .any(|lapse| lapse.regained_ms.is_none())
    );
    assert_eq!(graded.client.as_ref().unwrap().name, "ezber-test");
    let EventBody::Review(stuck) = &bodies[5] else {
        unreachable!()
    };
    assert_eq!(stuck.reveal_button, EventRevealButton::Stuck);
    assert!(stuck.continued_ms.is_some() && stuck.answer_shown_ms.is_some());
    let EventBody::ReviewAbandoned(abandoned) = &bodies[6] else {
        unreachable!()
    };
    assert!(abandoned.answer_shown);
    let EventBody::Import(second) = &bodies[8] else {
        unreachable!()
    };
    assert_eq!(
        (second.conflicts_kept, second.conflicts_dropped),
        (Some(1), Some(1))
    );
    assert_eq!(second.media_files, Some(2));
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture2_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert_eq!(status.conflicts.len(), 2);
    assert_eq!(status.media.as_ref().unwrap().missing, vec!["gone.png"]);
    assert_eq!(
        status.model.as_ref().unwrap().entry.payload.source,
        EventModelSource::Fit
    );
    assert!(status.events_unreadable.is_empty() && status.notices.is_empty());
    assert!(
        session
            .media_resolver()
            .unwrap()
            .resolve("unreferenced.jpg")
            .is_some()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the second fixture, once, by hand (`EZBER_FIXTURE_OUT=<dir> cargo test -p ezber-core --test store_fixture_session -- --ignored store_fixture_v1_session2_write`). Kept as a record of how it was made, updated only to compile; it no longer writes what the fixture holds (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session2_write() {
    let out = PathBuf::from(
        std::env::var("EZBER_FIXTURE_OUT").expect("set EZBER_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "EZBER_FIXTURE_OUT must be empty or absent"
    );
    let mut fixture = support::AnkiFixture::trainable();
    fixture.notes[0].fields[0] = "kitap <img src=\"gone.png\">".to_string();
    let scene = SessionScene::with_fixture(&fixture);
    scene.scene.media_put("house.jpg", b"house image bytes");
    scene
        .scene
        .media_put("unreferenced.jpg", b"kept all the same");
    let mut session = scene.session_bare();
    session.anki_import(&scene.scene.collection).unwrap();
    let handover_ms = session
        .deck_handover(FIXTURE_DECK_TURKISH)
        .unwrap()
        .event
        .time_ms;
    session.settings_set(Some(0.9), Some(30_000)).unwrap();
    session
        .model_fit(&[1], std::num::NonZeroUsize::new(1).unwrap())
        .unwrap();
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("the learned card is due")
    };
    session.review_shown(1_800_000_100_000).unwrap();
    session
        .review_reveal(
            EventRevealButton::Show,
            1_800_000_101_000,
            vec![ezber_core::event::EventFocusLapse {
                lost_ms: 1_800_000_100_500,
                regained_ms: None,
                extra: Default::default(),
            }],
        )
        .unwrap();
    let graded = session
        .review_grade(Grade::Good, 1_800_000_101_200, 1_800_000_102_000, vec![])
        .unwrap()
        .event;
    session.review_new().unwrap();
    session.review_shown(1_800_000_103_000).unwrap();
    session
        .review_reveal(EventRevealButton::Stuck, 1_800_000_104_000, vec![])
        .unwrap();
    session
        .review_continue(1_800_000_104_300, 1_800_000_106_000, vec![])
        .unwrap();
    session.review_new().unwrap();
    session.review_shown(1_800_000_107_000).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 1_800_000_108_000, vec![])
        .unwrap();
    session
        .review_abandon(Some(1_800_000_108_200), vec![])
        .unwrap();
    session
        .review_correct(&graded.event_id, Grade::Easy)
        .unwrap();
    // Anki reviewed and reset a handed-over card after the handover.
    fixture.revlog.push(support::revlog_kind(
        handover_ms + 50_000,
        REVIEW_CARD_LEARNED,
        2,
        1,
    ));
    fixture.revlog.push(ezber_core::anki_read::AnkiRevlog {
        factor: 0,
        ..support::revlog_kind(handover_ms + 60_000, REVIEW_CARD_LEARNED, 0, 4)
    });
    fixture.write(&scene.scene.collection);
    scene.clock.advance(100_000);
    session.anki_import(&scene.scene.collection).unwrap();
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("ezber.db")).unwrap();
    for dir in ["snapshots", "media", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session3_loads() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture3_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "model-fit",
            "model-fit",
            "model-fit-kept",
            "review",
            "model-fit",
        ]
    );
    let bodies: Vec<EventBody> = events.iter().map(|event| event.body().unwrap()).collect();
    for body in &bodies {
        let extra_empty = match body {
            EventBody::ModelFit(payload) => payload.extra.is_empty(),
            EventBody::ModelFitKept(payload) => payload.extra.is_empty(),
            _ => true,
        };
        assert!(extra_empty, "{body:?}");
    }
    let EventBody::ModelFit(default) = &bodies[2] else {
        unreachable!()
    };
    assert_eq!(default.source, EventModelSource::Default);
    assert!(default.kind.is_some());
    let EventBody::ModelFit(fit) = &bodies[3] else {
        unreachable!()
    };
    assert_eq!(fit.source, EventModelSource::Fit);
    assert_eq!(fit.seeds_tried.as_ref().map(Vec::len), Some(40));
    assert!(fit.loss.is_some() && fit.kind.is_some());
    let replaced = fit.replaced.as_ref().expect("the defaults it replaced");
    assert_eq!(replaced.model_fit_event_id, events[2].event_id);
    assert!(replaced.margin_same_kind > 0.0 && replaced.margin_other_kind > 0.0);
    let EventBody::ModelFitKept(kept) = &bodies[4] else {
        unreachable!()
    };
    assert_eq!(kept.model_fit_event_id, events[3].event_id);
    assert_eq!(kept.seeds_tried.len(), 40);
    assert_eq!(kept.best_parameters.len(), 34);
    let EventBody::ModelFit(frozen) = &bodies[6] else {
        unreachable!()
    };
    assert_eq!(frozen.source, EventModelSource::FrozenFile);
    assert!(frozen.frozen_added_after_analysis.is_some());
    assert_eq!(frozen.seeds_tried, Some(vec![1]));
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture3_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert_eq!(status.events_unknown, 0);
    assert!(status.events_unreadable.is_empty() && status.notices.is_empty());
    let model = status.model.unwrap();
    assert_eq!(model.entry.event_id, events[6].event_id);
    assert_eq!(model.replaced.unwrap().entry.event_id, events[3].event_id);
    assert_eq!(model.kept, None, "the refit kept a model no longer in use");
    assert!(model.fingerprint.is_ok());
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the third fixture, once, by hand (`EZBER_FIXTURE_OUT=<dir> cargo test -p ezber-core --test store_fixture_session -- --ignored store_fixture_v1_session3_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session3_write() {
    let out = PathBuf::from(
        std::env::var("EZBER_FIXTURE_OUT").expect("set EZBER_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "EZBER_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::trainable());
    let mut session = scene.session_bare();
    session.anki_import(&scene.scene.collection).unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    session.model_default().unwrap();
    let seeds = ezber_core::model::model_fit_seeds(40).unwrap();
    let threads = std::num::NonZeroUsize::new(4).unwrap();
    assert!(session.model_fit(&seeds, threads).unwrap().adopted);
    assert!(!session.model_fit(&seeds, threads).unwrap().adopted);
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("the learned card is due")
    };
    session.review_shown(1_800_000_100_000).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, 1_800_000_101_200, 1_800_000_102_000, vec![])
        .unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../research/tests/data/frozen-format-2-sample.json");
    std::fs::copy(sample, &scene.frozen).unwrap();
    session.model_load_frozen(&scene.frozen).unwrap();
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("ezber.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}
