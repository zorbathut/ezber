//! Fixtures written by versions of the store with review events (store format version 1 throughout). Each must load in every future version: never regenerate or edit one, and never weaken its test. A later version that writes something new gets its own fixture beside them.
//!
//! - `tests/fixtures/store-v1-session/` was written by the version that added media, deck handovers, settings, models and review events: a stuck review written at the press, a model-fit without `model` and `gaps`, a first-format media manifest, no `client`. Its writer is not kept; its `events.jsonl` says what it did.
//! - `tests/fixtures/store-v1-session2/` was written, by the version of commit d20e605, with `store_fixture_v1_session2_write` below as it stood then: every media file stored, a fitted model, a focus lapse with no regained time, an abandonment after the reveal, an import with conflicts, a stuck review written when the user moved on.
//! - `tests/fixtures/store-v1-session3/` was written by `store_fixture_v1_session3_write` below, by the version that fits several seeds: an adopted fit with the seeds tried, its loss and kind, and the model it replaced with the margins; a refit that kept it (`model-fit-kept`); a frozen file of research format 2 added after analysis.
//! - `tests/fixtures/store-v1-session4/` was written by `store_fixture_v1_session4_write` below, by the version that records why each card was picked and guess marks: settings with the indicator's fields; reviews with a pick reason and every card on offer as a candidate with its reason (new cards among them, without a prediction); a guessed pass, a guessed first showing of a new card and a guessed fail; a correction of the guess mark alone, clearing it, and a last guessed pass that stays marked, which the model counts as not recalled.
//! - `tests/fixtures/store-v1-session5/` was written by `store_fixture_v1_session5_write` below, by the version whose scheduler is named `paced` and records its constants, how many cards were on offer by reason and the pick's place: a lapse of a review card, a new card shown and abandoned while it waited, its lapse return ten minutes later failed, its second return ten minutes after that passed, and a card reviewed ahead of time on request.
//! - `tests/fixtures/store-v1-session6/` was written by `store_fixture_v1_session6_write` below, by the version that brings new cards through a first day and admits them by the day's study: settings stating the confirmation delay randomised and a small target; two new cards, one in each arm of the confirmation-delay experiment, each shown, failed and passed (one failed twice), confirmed and held, the ten-minute one after a failed confirmation, then each reviewed for its follow-up when its hold ended (one passed, one failed: a lapse); and a new card asked for while the day's study and the first days under way left no room for one, whose confirmation, twelve hours late, ended its first day with no hold.
//!
//! - `tests/fixtures/store-v1-session7/` was written by `store_fixture_v1_session7_write` below, by the version that records what the usefulness indicator said with every review and abandonment: a deck of 41 learned cards long overdue, a due card reviewed while it was time to work now (the reference rate known and how it was taken, the card's own rate recorded); settings raising the minimum and the urgent cut-off; a new card asked for and failed, below a good time; its re-show a minute later picked while finishing it, and abandoned.
//! - `tests/fixtures/store-v1-session8/` was written by `store_fixture_v1_session8_write` below, by the version that estimates efficiency: with the efficiency table built (it lives in the index, which a fixture does not keep), a due card of the 41-card deck reviewed with the reference rate taken over the table's grid (`model-grid-median`); then, the threshold raised so that the table is stale, another due card reviewed with the collection's own median.
//! - `tests/fixtures/store-v1-session9/` was written by `store_fixture_v1_session9_write` below, by the version that offers every card not yet due by itself, in three tiers, and tells the three lowest levels apart: settings with no new cards by themselves; every card of a 13-card deck failed and its return passed but for three passed at once, and two new cards asked for and passed at first sight through their first day (all five of the guessable kind); two days later, settings putting the efficiency cut-offs among the cards' own and a minimum the early work reaches, then one sitting: the early cards highest efficiency first, records with each of the levels 4 to 1 as the early work runs down, the band minutes and the card's efficiency; then, when one comes on offer, a guessable card with its efficiency; then the re-show gap changed, so that the table is stale, and one more card not due, with no estimate.
//! - `tests/fixtures/store-v1-session10/` was written by `store_fixture_v1_session10_write` below, by the version whose intake does not count reviews of cards not yet due toward the day's target, and whose records say so (`intake_study`): settings with no new cards by themselves and nine learned cards long overdue, reviewed; a month on, all nine not yet due, and a target with room for one first day; then one sitting: a new card failed, cards not yet due while it waits out its re-show gap, its re-show passed, and at once a second new card, which the early reviews, had they counted, would have held back.
//! - `tests/fixtures/store-v1-session11/` was written by `store_fixture_v1_session11_write` below, by the version whose reading while reviewing has no minimum, and whose records name the minimum each was read against (`amount_min`): settings with no new cards by themselves and the efficiency table built; every card of a 13-card deck long overdue, all but three failed and their returns passed; two days and more later, as soon as two or more cards are due, efficiency cut-offs between the highest efficiencies of the cards not yet due; then one sitting: the due cards, a good time to the last though far under the minimum the reading to start applies, then the cards not yet due, the level falling a step with each down to stop.
//! - `tests/fixtures/store-v1-session12/` was written by `store_fixture_v1_session12_write` below, by the version that fits as a job off the session and by itself, and records who asked for each fit (`request`), by which rule it was chosen (`chosen`) and why a refit kept the model (`kept_reason`): no model; an automatic first fit of two seeds, one trained (its recall levels off) and one standing in with the research frozen file's parameters (its recall keeps falling, at a higher loss), adopted by kind; an automatic refit whose best fit levels off and beats it, kept by the kind guard; the same fit asked for, adopted by the loss; settings refitting after two reviews; two reviews; an automatic refit kept by the margin.
//! - `tests/fixtures/store-v1-session13/` was written by `store_fixture_v1_session13_write` below, by the version that states the cards left unfinished beside the indicator's level (`unfinished_cards`, `unfinished_minutes`) and never writes `finishing` in its place: settings with no new cards by themselves; the learned card due, reviewed at a good time with none left unfinished, and failed; a new card asked for while its lapse return waits, below a good time with none left unfinished, and failed; a second new card asked for while the first waits out its re-show gap, below a good time with one left unfinished, and passed; past the lapse return's wait, the returning cards, each passed at a good time with cards left unfinished beside it: the first new card's re-show and the second's confirmation with three (the return and both new cards in their first day), then the return with two.
//! - `tests/fixtures/store-v1-session14/` was written by `store_fixture_v1_session14_write` below, by the version that takes a card to be of the guessable kind only when its answer is common in its home deck, and whose records name the rule (`guessable`): the wide deck of 40 learned cards, all passed on first sight in Anki, the first 20 answering alike; settings with no new cards by themselves, the efficiency table built (it lives in the index, which a fixture does not keep); every card due passed; hours later, one sitting of cards not yet due: the cards with an answer of their own, each early, the third up while a second import edits two answers (one alike card given its own, one card of its own given the common answer); then on until a card of the guessable kind is picked.
//! - `tests/fixtures/store-v1-session15/` was written by `store_fixture_v1_session15_write` below, by the version whose intake charges each new card its home deck's own first-day figure, worked out from the log, and whose records say what it charged (`intake_cost`): the deck-cost collection's two decks handed over, the Turkish deck's cards learned in seconds and the dear deck's in minutes; settings with no new cards by themselves, every card due passed; a day later, a target of one minute; the scheduler's own pick, a Turkish new card, while the dear deck's new cards, first in order, wait; it passed; a dear new card asked for, failed after fifty seconds, so that its deck's figure rises at once; its re-show passed.
//!
//! A writer function is kept only as a record of how its fixture was made. The checked-in fixture is the truth: a writer run by a later version writes something different (other APIs, other fields), so it is never rerun to "update" a fixture, and it is not expected to reproduce one.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::path::{Path, PathBuf};

use shuhari_core::event::{EventBody, EventModelSource, EventRevealButton};
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::SchedulerAsk;
use shuhari_core::session::{
    Session, SessionNext, session_record_guessable_rule, session_record_indicator_minimum,
    session_record_intake_cost, session_record_study_counted,
};
use shuhari_core::store::{StoreOpenMode, StorePaths};
use shuhari_core::store_event::event_export_jsonl;
use shuhari_core::template::MediaBase;
use support::{
    FIXTURE_DECK_TURKISH, REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY, SESSION_MEDIA_BASE,
    SessionScene, dir_names, store_open_mode,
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

fn fixture4_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session4")
}

fn fixture5_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session5")
}

fn fixture6_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session6")
}

fn fixture7_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session7")
}

fn fixture9_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session9")
}

fn fixture10_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session10")
}

fn fixture11_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session11")
}

fn fixture12_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session12")
}

fn fixture13_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session13")
}

fn fixture8_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session8")
}

/// The recipe of the efficiency table the eighth fixture was written with: small enough for a debug build.
fn fixture8_recipe() -> shuhari_core::efficiency::EfficiencyRecipe {
    shuhari_core::efficiency::EfficiencyRecipe {
        deck_cards: 40,
        deck_days: 30,
        deck_new_per_day: 10,
        deck_new_days: 4,
        deck_seed: 777,
        sample_days: vec![1, 5, 12, 29],
        cell_states_max: 2,
        cell_draw_seed: 6,
        cell_draw_share: 0.5,
        replicates: 2,
        replicate_seed: 11,
        horizon_days: 40,
    }
}

/// The sixth fixture's extra card: new, last in Anki's order.
const FIXTURE6_CARD_NEW_LAST: i64 = 1_710_000_000_007;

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
            EventBody::SyncMerged(payload) => payload.extra.is_empty(),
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
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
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
    // Written before the rename from Ezber, and kept as written.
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

/// Wrote the second fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session2_write`). Kept as a record of how it was made, updated only to compile; it no longer writes what the fixture holds (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session2_write() {
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let mut fixture = support::AnkiFixture::trainable();
    fixture.notes[0].fields[0] = "kitap <img src=\"gone.png\">".to_string();
    let scene = SessionScene::with_fixture(&fixture);
    scene.scene.media_put("house.jpg", b"house image bytes");
    scene
        .scene
        .media_put("unreferenced.jpg", b"kept all the same");
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let handover_ms = session
        .deck_handover(FIXTURE_DECK_TURKISH)
        .unwrap()
        .event
        .time_ms;
    session
        .settings_set(&support::settings_scheduler(Some(0.9), Some(30_000)))
        .unwrap();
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
            vec![shuhari_core::event::EventFocusLapse {
                lost_ms: 1_800_000_100_500,
                regained_ms: None,
                extra: Default::default(),
            }],
        )
        .unwrap();
    let graded = session
        .review_grade(
            Grade::Good,
            false,
            1_800_000_101_200,
            1_800_000_102_000,
            vec![],
        )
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
        .review_correct(&graded.event_id, Some(Grade::Easy), None)
        .unwrap();
    // Anki reviewed and reset a handed-over card after the handover.
    fixture.revlog.push(support::revlog_kind(
        handover_ms + 50_000,
        REVIEW_CARD_LEARNED,
        2,
        1,
    ));
    fixture.revlog.push(shuhari_core::anki_read::AnkiRevlog {
        factor: 0,
        ..support::revlog_kind(handover_ms + 60_000, REVIEW_CARD_LEARNED, 0, 4)
    });
    fixture.write(&scene.scene.collection);
    scene.clock.advance(100_000);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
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

/// Wrote the third fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session3_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session3_write() {
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::trainable());
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    session.model_default().unwrap();
    let seeds = shuhari_core::model::model_fit_seeds(40).unwrap();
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
        .review_grade(
            Grade::Good,
            false,
            1_800_000_101_200,
            1_800_000_102_000,
            vec![],
        )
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
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session4_loads() {
    use shuhari_core::event::EventSchedulerReason;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture4_dir().join("data"), &data);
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
            "review",
            "review-correction",
            "review",
        ]
    );
    let bodies: Vec<EventBody> = events.iter().map(|event| event.body().unwrap()).collect();
    for body in &bodies {
        let extra_empty = match body {
            EventBody::Settings(payload) => payload.extra.is_empty(),
            EventBody::Review(payload) => {
                payload.extra.is_empty()
                    && payload.scheduler.extra.is_empty()
                    && payload
                        .scheduler
                        .candidates
                        .iter()
                        .all(|candidate| candidate.extra.is_empty())
            }
            EventBody::ReviewCorrection(payload) => payload.extra.is_empty(),
            _ => true,
        };
        assert!(extra_empty, "{body:?}");
    }
    let EventBody::Settings(settings) = &bodies[2] else {
        unreachable!()
    };
    assert_eq!(
        (settings.daily_target_minutes, settings.amount_min_minutes),
        (Some(25.0), Some(3.0))
    );
    assert!(settings.efficiency_low.is_some());
    let review = |index: usize| match &bodies[index] {
        EventBody::Review(review) => review.clone(),
        other => panic!("{other:?}"),
    };
    let later_pass = review(4);
    assert_eq!(
        later_pass.scheduler.pick_reason,
        Some(EventSchedulerReason::Due)
    );
    assert!(!later_pass.scheduler.candidates.is_empty());
    assert!(
        later_pass
            .scheduler
            .candidates
            .iter()
            .all(|candidate| candidate.reason == Some(EventSchedulerReason::Due))
    );
    assert_eq!(
        (later_pass.grade, later_pass.guessed),
        (Some(3), Some(true))
    );
    let first_showing = review(5);
    assert_eq!(
        (
            first_showing.scheduler.pick_reason.clone(),
            first_showing.scheduler.user_override,
            first_showing.guessed
        ),
        (Some(EventSchedulerReason::New), true, Some(true))
    );
    assert!(
        first_showing
            .scheduler
            .candidates
            .iter()
            .any(|candidate| candidate.card_id == first_showing.card_id
                && candidate.reason == Some(EventSchedulerReason::New)
                && candidate.predicted_recall.is_none()),
        "the new card put up is among the candidates, without a prediction"
    );
    let fail = review(6);
    assert_eq!((fail.grade, fail.guessed), (Some(1), Some(true)));
    let EventBody::ReviewCorrection(mark) = &bodies[7] else {
        unreachable!()
    };
    assert_eq!(mark.review_event_id, events[4].event_id);
    assert_eq!((mark.grade, mark.guessed), (None, Some(false)));
    let last_guessed = review(8);
    assert_eq!(
        (last_guessed.grade, last_guessed.guessed),
        (Some(4), Some(true))
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture4_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(status.events_unreadable.is_empty() && status.notices.is_empty());
    assert!(status.settings_unusable.is_empty());
    assert_eq!(
        (
            status.settings.scheduler_event_id.clone(),
            status.settings.indicator_event_id.clone()
        ),
        (
            Some(events[2].event_id.clone()),
            Some(events[2].event_id.clone())
        )
    );
    assert_eq!(status.settings.daily_target_minutes, 25.0);
    assert_eq!(
        status.reviews_guessed, 3,
        "all but the one whose mark was cleared"
    );
    let learned = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!(learned.reviews_guessed, 2);
    assert_eq!(
        learned.lapses, 2,
        "the guessed fail and the last guessed pass, each years after the review before it"
    );
    let collected = shuhari_core::card_history::collection_inputs(session.store()).unwrap();
    let history = collected.inputs.cards[&REVIEW_CARD_LEARNED]
        .history(REVIEW_CARD_LEARNED)
        .unwrap();
    let last = history.current().unwrap().reviews().last().unwrap();
    assert_eq!(
        (last.grade, last_guessed.grade),
        (Grade::Again, Some(4)),
        "the last review was a pass marked as a guess: the model sees Again"
    );
    let new = session.predict(REVIEW_CARD_NEW_EARLY).unwrap();
    assert_eq!((new.first_exposures, new.lapses), (1, 0));
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the fourth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session4_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session4_write() {
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::trainable());
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    session
        .settings_set(&SettingsChange {
            amount_min_minutes: Some(3.0),
            daily_target_minutes: Some(25.0),
            ..Default::default()
        })
        .unwrap();
    session
        .model_fit(&[1], std::num::NonZeroUsize::new(1).unwrap())
        .unwrap();
    let review = |session: &mut Session, new: bool, grade: Grade, guessed: bool| {
        let next = if new {
            session.review_new()
        } else {
            session.review_next()
        };
        let SessionNext::Presented(card) = next.unwrap() else {
            panic!("a card is up")
        };
        session.review_shown(1_800_000_100_000).unwrap();
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        let written = session
            .review_grade(grade, guessed, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap()
            .event;
        (card.card_id, written.event_id)
    };
    let (card, later_pass) = review(&mut session, false, Grade::Good, true);
    assert_eq!(card, shuhari_core::event::card_id_anki(REVIEW_CARD_LEARNED));
    let (card, _) = review(&mut session, true, Grade::Good, true);
    assert_eq!(
        card,
        shuhari_core::event::card_id_anki(REVIEW_CARD_NEW_EARLY)
    );
    scene.clock.advance(3 * 365 * support::DAY_MS);
    let (card, _) = review(&mut session, false, Grade::Again, true);
    assert_eq!(card, shuhari_core::event::card_id_anki(REVIEW_CARD_LEARNED));
    session
        .review_correct(&later_pass, None, Some(false))
        .unwrap();
    scene.clock.advance(3 * 365 * support::DAY_MS);
    let (card, _) = review(&mut session, false, Grade::Easy, true);
    assert_eq!(card, shuhari_core::event::card_id_anki(REVIEW_CARD_LEARNED));
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session5_loads() {
    use shuhari_core::event::{EventSchedulerDueOrder, EventSchedulerReason};
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture5_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "model-fit",
            "review",
            "review-abandoned",
            "review",
            "review",
            "review",
            "review",
            "review",
        ]
    );
    let bodies: Vec<EventBody> = events.iter().map(|event| event.body().unwrap()).collect();
    let reviews: Vec<_> = bodies
        .iter()
        .filter_map(|body| match body {
            EventBody::Review(review) => Some(review.clone()),
            _ => None,
        })
        .collect();
    let picks: Vec<(String, Option<EventSchedulerReason>, bool, Option<u8>)> = reviews
        .iter()
        .map(|review| {
            (
                review.card_id.clone(),
                review.scheduler.pick_reason.clone(),
                review.scheduler.user_override,
                review.grade,
            )
        })
        .collect();
    let learned = shuhari_core::event::card_id_anki(REVIEW_CARD_LEARNED);
    assert_eq!(
        picks[0],
        (
            learned.clone(),
            Some(EventSchedulerReason::Due),
            false,
            Some(1)
        )
    );
    for (index, grade) in [(3, 1), (4, 3)] {
        assert_eq!(
            picks[index],
            (
                learned.clone(),
                Some(EventSchedulerReason::LapseReturn),
                false,
                Some(grade)
            )
        );
    }
    assert_eq!(
        (picks[5].1.clone(), picks[5].2),
        (Some(EventSchedulerReason::Ahead), true)
    );
    for review in &reviews {
        let scheduler = &review.scheduler;
        assert!(review.extra.is_empty() && scheduler.extra.is_empty());
        let counts = scheduler.offered_counts.as_ref().expect("the counts");
        assert!(counts.extra.is_empty());
        // Written before learners were counted: every reason reads, the learners' as 0.
        for reason in &shuhari_core::event::EVENT_PACED_REASONS {
            let count = counts.count(reason).expect("every count reads");
            if matches!(
                reason,
                EventSchedulerReason::Learning
                    | EventSchedulerReason::LearningConfirm
                    | EventSchedulerReason::LearningFollowup
            ) {
                assert_eq!(count, 0);
            }
        }
        assert!(scheduler.place.is_some());
        assert_eq!(scheduler.name, "paced");
        assert_eq!(
            (
                scheduler.lapse_return_ms,
                scheduler.lapse_return_showings,
                scheduler.ahead_recall_max,
                scheduler.due_order.clone()
            ),
            (
                Some(600_000),
                Some(30),
                Some(0.97),
                Some(EventSchedulerDueOrder::LowestFirst)
            )
        );
    }
    let returned = &reviews[3].scheduler;
    assert!(
        returned.candidates[0].card_id == learned
            && returned.candidates[0].reason == Some(EventSchedulerReason::LapseReturn)
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture5_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(status.events_unreadable.is_empty() && status.notices.is_empty());
    let prediction = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!(
        prediction.lapses, 1,
        "the failed return, ten minutes on, is no lapse of its own"
    );
    // Its second return was passed: nothing is pending.
    let outlook = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap();
    assert_eq!(outlook.decision.survey.lapse_returns().pending, 0);
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the fifth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session5_write`). Kept as a record of how it was made, updated only to compile; it no longer writes what the fixture holds (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session5_write() {
    use shuhari_core::event::EventSchedulerReason;
    use shuhari_core::scheduler::SCHEDULER_LAPSE_RETURN_MS;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::new();
    let mut session = scene.session();
    let grade = |session: &mut Session, grade: Grade| {
        session.review_shown(1_800_000_100_000).unwrap();
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        session
            .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap()
            .event
    };
    let presented = |next: SessionNext| match next {
        SessionNext::Presented(card) => card,
        SessionNext::Nothing(nothing) => panic!("expected a card, got {nothing:?}"),
    };
    let card = presented(session.review_next().unwrap());
    assert_eq!(
        card.card_id,
        shuhari_core::event::card_id_anki(REVIEW_CARD_LEARNED)
    );
    let lapse = grade(&mut session, Grade::Again);
    let EventBody::Review(lapse) = lapse.body().unwrap() else {
        panic!("the lapse is a review")
    };
    let lapse_ms = lapse.answered_received_ms.unwrap();
    // While the lapse waits: one new card shown and abandoned, the other learned, then the first.
    let card = presented(session.review_next().unwrap());
    assert_eq!(
        card.card_id,
        shuhari_core::event::card_id_anki(REVIEW_CARD_NEW_EARLY)
    );
    session.review_shown(1_800_000_103_000).unwrap();
    session.review_abandon(None, vec![]).unwrap();
    presented(session.review_next().unwrap());
    grade(&mut session, Grade::Good);
    scene.clock.advance(60_000);
    let card = presented(session.review_next().unwrap());
    assert_eq!(
        card.card_id,
        shuhari_core::event::card_id_anki(REVIEW_CARD_NEW_EARLY)
    );
    grade(&mut session, Grade::Good);
    scene.clock.set(lapse_ms + SCHEDULER_LAPSE_RETURN_MS);
    let card = presented(session.review_next().unwrap());
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::LapseReturn)
    );
    let failed = grade(&mut session, Grade::Again);
    let EventBody::Review(failed) = failed.body().unwrap() else {
        panic!("the failed return is a review")
    };
    scene
        .clock
        .set(failed.answered_received_ms.unwrap() + SCHEDULER_LAPSE_RETURN_MS);
    let card = presented(session.review_next().unwrap());
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::LapseReturn)
    );
    grade(&mut session, Grade::Good);
    // Nothing due and no new card left: a card not yet due once its recall has fallen below the limit (the fixture holds one reviewed ahead of time on request, as the version that wrote it offered).
    let card = match session.review_next().unwrap() {
        SessionNext::Presented(card) => card,
        SessionNext::Nothing(nothing) => {
            scene.clock.set(nothing.nothing.next_at_ms.unwrap());
            presented(session.review_next().unwrap())
        }
    };
    assert_eq!(
        card.scheduler.pick_reason,
        Some(EventSchedulerReason::EarlyUnestimated)
    );
    grade(&mut session, Grade::Good);
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session6_loads() {
    use shuhari_core::event::{
        EventAssignmentArm, EventAssignmentExperiment, EventLearningConfirm, EventSchedulerReason,
        card_id_anki,
    };
    use support::REVIEW_CARD_NEW_LATE;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture6_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "model-fit",
            "settings",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
            "review",
        ]
    );
    let bodies: Vec<EventBody> = events.iter().map(|event| event.body().unwrap()).collect();
    let EventBody::Settings(settings) = &bodies[3] else {
        unreachable!()
    };
    assert_eq!(
        (
            settings.learning_confirm.clone(),
            settings.daily_target_minutes
        ),
        (Some(EventLearningConfirm::Randomised), Some(2.0))
    );
    let reviews: Vec<(usize, shuhari_core::event::EventReview)> = bodies
        .iter()
        .enumerate()
        .filter_map(|(index, body)| match body {
            EventBody::Review(review) => Some((index, review.clone())),
            _ => None,
        })
        .collect();
    let early = card_id_anki(REVIEW_CARD_NEW_EARLY);
    let late = card_id_anki(REVIEW_CARD_NEW_LATE);
    let last = card_id_anki(FIXTURE6_CARD_NEW_LAST);
    let picks: Vec<(String, EventSchedulerReason, bool, Option<u8>)> = reviews
        .iter()
        .map(|(_, review)| {
            (
                review.card_id.clone(),
                review.scheduler.pick_reason.clone().unwrap(),
                review.scheduler.user_override,
                review.grade,
            )
        })
        .collect();
    use EventSchedulerReason::{Due, Learning, LearningConfirm, LearningFollowup, New};
    assert_eq!(
        picks,
        [
            (card_id_anki(REVIEW_CARD_LEARNED), Due, false, Some(3)),
            (early.clone(), New, false, Some(1)),
            (late.clone(), New, false, Some(1)),
            (early.clone(), Learning, false, Some(1)),
            (late.clone(), Learning, false, Some(3)),
            (early.clone(), Learning, false, Some(3)),
            (late.clone(), LearningConfirm, false, Some(3)),
            (early.clone(), LearningConfirm, false, Some(1)),
            (early.clone(), Learning, false, Some(3)),
            (early.clone(), LearningConfirm, false, Some(3)),
            (last.clone(), New, true, Some(1)),
            (last.clone(), Learning, false, Some(3)),
            // Twelve hours late: a recall that late ends the first day, with no hold.
            (last.clone(), LearningConfirm, false, Some(3)),
            (late.clone(), LearningFollowup, false, Some(3)),
            (early.clone(), LearningFollowup, false, Some(1)),
        ]
    );
    for (_, review) in &reviews {
        let scheduler = &review.scheduler;
        assert!(review.extra.is_empty() && scheduler.extra.is_empty());
        let counts = scheduler.offered_counts.as_ref().unwrap();
        assert!(
            counts.extra.is_empty()
                && counts.learning.is_some()
                && counts.learning_confirm.is_some()
        );
        assert_eq!(
            (scheduler.learning_reshow_ms, scheduler.learning_hold_ms),
            (Some(60_000), Some(43_200_000))
        );
        // One card in each arm, recorded with each pick that fixes or uses its delay.
        let arm = match review.card_id.as_str() {
            id if id == late => Some((EventAssignmentArm::Confirm1m, 60_000)),
            id if id == early || id == last => Some((EventAssignmentArm::Confirm10m, 600_000)),
            _ => None,
        };
        match (&scheduler.assignment, arm) {
            (Some(assignment), Some((arm, delay_ms))) => {
                assert_eq!(
                    assignment.experiment,
                    Some(EventAssignmentExperiment::LearningConfirmDelay)
                );
                assert_eq!(assignment.arm, Some(arm));
                assert_eq!(assignment.probability, Some(0.5));
                assert!(assignment.extra.is_empty());
                assert_eq!(scheduler.learning_confirm_ms, Some(delay_ms));
            }
            (None, None) => assert_eq!(scheduler.learning_confirm_ms, None),
            (assignment, arm) => panic!("{}: {assignment:?} for {arm:?}", review.card_id),
        }
    }
    // The new card asked for came while the day's study and the first days under way left no room for one: worked out again from the log before it.
    let (asked_index, asked) = &reviews[10];
    let again = tempfile::tempdir().unwrap();
    support::store_copy_before(&data, events[*asked_index].seq, &again.path().join("data"));
    let clock = support::ClockManual::new(asked.scheduler.decided_ms, 0);
    let mut replay = Session::new(
        support::store_open_clock(&again.path().join("data"), &clock, 9),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    // Under the rule the record states for the study counted against the target.
    replay.study_counted_set(session_record_study_counted(&asked.scheduler).unwrap());
    replay.guessable_rule_set(session_record_guessable_rule(&asked.scheduler).unwrap());
    replay.intake_cost_set(session_record_intake_cost(&asked.scheduler).unwrap());
    let intake = replay
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
        .intake;
    assert!(!intake.admitted, "{intake:?}");
    assert!(intake.learning_cards > 0);
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture6_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);

    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(status.events_unreadable.is_empty() && status.notices.is_empty());
    assert!(status.settings_unusable.is_empty());
    assert_eq!(
        status.settings.learning_confirm,
        EventLearningConfirm::Randomised
    );
    // Learning failures are no lapses; the failed follow-up is, and its return is pending.
    assert_eq!(session.predict(REVIEW_CARD_NEW_LATE).unwrap().lapses, 0);
    assert_eq!(session.predict(REVIEW_CARD_NEW_EARLY).unwrap().lapses, 1);
    assert_eq!(
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .lapse_returns()
            .pending,
        1
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the sixth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session6_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session6_write() {
    use shuhari_core::event::{EventLearningConfirm, EventSchedulerReason};
    use shuhari_core::scheduler::SchedulerConfirmArm;
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let mut fixture = support::AnkiFixture::review_deck();
    fixture
        .notes
        .push(support::note_basic(1_705_000_000_007, "kedi", "cat"));
    fixture.cards.push(support::card_turkish(
        FIXTURE6_CARD_NEW_LAST,
        1_705_000_000_007,
        Some(7),
    ));
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    session
        .settings_set(&SettingsChange {
            learning_confirm: Some(EventLearningConfirm::Randomised),
            daily_target_minutes: Some(2.0),
            ..Default::default()
        })
        .unwrap();
    // A review of the card put up for `ask`, thought about for `think_ms`; its card, reason and answer time.
    let review = |session: &mut Session, ask: SchedulerAsk, grade: Grade, think_ms: i64| {
        let next = match ask {
            SchedulerAsk::New => session.review_new(),
            _ => session.review_next(),
        };
        let SessionNext::Presented(card) = next.unwrap() else {
            panic!("a card is up")
        };
        session.review_shown(1_800_000_100_000).unwrap();
        scene.clock.advance(think_ms);
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        let written = session
            .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap()
            .event;
        let EventBody::Review(review) = written.body().unwrap() else {
            panic!("a review")
        };
        (
            card.card_id,
            card.scheduler.pick_reason.unwrap(),
            review.answered_received_ms.unwrap(),
        )
    };
    let (card, _, _) = review(&mut session, SchedulerAsk::Next, Grade::Good, 20_000);
    assert_eq!(card, shuhari_core::event::card_id_anki(REVIEW_CARD_LEARNED));
    // Both first showings failed (exposures); then the early card failed again and passed, the late one passed.
    let (card, reason, _) = review(&mut session, SchedulerAsk::Next, Grade::Again, 10_000);
    assert_eq!(
        (card, reason),
        (
            shuhari_core::event::card_id_anki(REVIEW_CARD_NEW_EARLY),
            EventSchedulerReason::New
        )
    );
    let (_, reason, _) = review(&mut session, SchedulerAsk::Next, Grade::Again, 10_000);
    assert_eq!(reason, EventSchedulerReason::New);
    scene.clock.advance(60_000);
    let (_, reason, _) = review(&mut session, SchedulerAsk::Next, Grade::Again, 5_000);
    assert_eq!(reason, EventSchedulerReason::Learning);
    let (_, reason, late_recalled_ms) =
        review(&mut session, SchedulerAsk::Next, Grade::Good, 5_000);
    assert_eq!(reason, EventSchedulerReason::Learning);
    scene.clock.advance(60_000);
    let (_, reason, early_recalled_ms) =
        review(&mut session, SchedulerAsk::Next, Grade::Good, 5_000);
    assert_eq!(reason, EventSchedulerReason::Learning);
    // The late card's arm is a minute, the early card's ten: its confirmation comes first, passed and held; the early one's is failed.
    let device_id = session.store().device_id().to_string();
    let arm = |card: i64| {
        SchedulerConfirmArm::of_draw(shuhari_core::scheduler::scheduler_confirm_draw(
            &device_id,
            &shuhari_core::event::card_id_anki(card),
        ))
    };
    assert_eq!(
        (
            arm(support::REVIEW_CARD_NEW_LATE),
            arm(REVIEW_CARD_NEW_EARLY)
        ),
        (SchedulerConfirmArm::Minute1, SchedulerConfirmArm::Minutes10)
    );
    scene.clock.set(late_recalled_ms + 60_000);
    let (_, reason, _) = review(&mut session, SchedulerAsk::Next, Grade::Good, 5_000);
    assert_eq!(reason, EventSchedulerReason::LearningConfirm);
    scene.clock.set(early_recalled_ms + 600_000);
    let (_, reason, failed_ms) = review(&mut session, SchedulerAsk::Next, Grade::Again, 5_000);
    assert_eq!(reason, EventSchedulerReason::LearningConfirm);
    scene.clock.set(failed_ms + 60_000);
    let (_, reason, recalled_ms) = review(&mut session, SchedulerAsk::Next, Grade::Good, 5_000);
    assert_eq!(reason, EventSchedulerReason::Learning);
    scene.clock.set(recalled_ms + 600_000);
    let (_, reason, _) = review(&mut session, SchedulerAsk::Next, Grade::Good, 5_000);
    assert_eq!(reason, EventSchedulerReason::LearningConfirm);
    // The day's study leaves no room for the last new card: it is not offered, but asked for, it comes.
    let intake = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
        .intake;
    assert!(!intake.admitted, "{intake:?}");
    let (card, reason, asked_ms) = review(&mut session, SchedulerAsk::New, Grade::Again, 5_000);
    assert_eq!(
        (card, reason),
        (
            shuhari_core::event::card_id_anki(FIXTURE6_CARD_NEW_LAST),
            EventSchedulerReason::New
        )
    );
    scene.clock.set(asked_ms + 60_000);
    let (_, reason, _) = review(&mut session, SchedulerAsk::Next, Grade::Good, 5_000);
    assert_eq!(reason, EventSchedulerReason::Learning);
    // Twelve hours on: what is on offer, in order; the late card's follow-up passed, the early card's failed (a lapse).
    scene.clock.advance(12 * 3_600_000 + 15 * 60_000);
    let mut follow_ups = Vec::new();
    while let SessionNext::Presented(card) = session.review_next().unwrap() {
        let reason = card.scheduler.pick_reason.clone().unwrap();
        let grade = if reason == EventSchedulerReason::LearningFollowup
            && card.card_id == shuhari_core::event::card_id_anki(REVIEW_CARD_NEW_EARLY)
        {
            Grade::Again
        } else {
            Grade::Good
        };
        session.review_shown(1_800_000_100_000).unwrap();
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        session
            .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap();
        follow_ups.push(reason);
    }
    assert!(follow_ups.contains(&EventSchedulerReason::LearningFollowup));
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session7_loads() {
    use shuhari_core::event::{EventIndicatorLevel, EventSchedulerReason};
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture7_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "model-fit",
            "review",
            "settings",
            "review",
            "review-abandoned"
        ]
    );
    let records: Vec<(usize, shuhari_core::event::EventSchedulerRecord)> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event.body().unwrap() {
            EventBody::Review(review) => Some((index, review.scheduler)),
            EventBody::ReviewAbandoned(abandoned) => Some((index, abandoned.scheduler)),
            _ => None,
        })
        .collect();
    let said: Vec<(EventSchedulerReason, EventIndicatorLevel, bool, bool)> = records
        .iter()
        .map(|(_, record)| {
            let indicator = record.indicator.as_ref().unwrap();
            assert!(indicator.extra.is_empty());
            assert!(
                indicator.memory_saving_minutes.is_some() && indicator.cost_day_card_days.is_some()
            );
            assert_eq!(indicator.u_ref_kind.is_some(), indicator.u_ref.is_some());
            (
                record.pick_reason.clone().unwrap(),
                indicator.level.clone().unwrap(),
                indicator.u_ref.is_some(),
                indicator.u.is_some(),
            )
        })
        .collect();
    use EventIndicatorLevel::{BelowGood, Finishing, WorkNow};
    use EventSchedulerReason::{Due, Learning, New};
    assert_eq!(
        said,
        [
            (Due, WorkNow, true, true),
            (New, BelowGood, true, false),
            (Learning, Finishing, true, false)
        ]
    );
    // What each record says is what the log before it gives, worked out again.
    for (index, record) in &records {
        let again = tempfile::tempdir().unwrap();
        support::store_copy_before(&data, events[*index].seq, &again.path().join("data"));
        let clock = support::ClockManual::new(record.decided_ms, 0);
        let mut session = Session::new(
            support::store_open_clock(&again.path().join("data"), &clock, 9),
            MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
        );
        session.study_counted_set(session_record_study_counted(record).unwrap());
        session.guessable_rule_set(session_record_guessable_rule(record).unwrap());
        session.intake_cost_set(session_record_intake_cost(record).unwrap());
        let ask = if record.user_override {
            SchedulerAsk::New
        } else {
            SchedulerAsk::Next
        };
        let shuhari_core::scheduler::SchedulerChoice::Card(pick) = session
            .peek(ask, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .choice
        else {
            panic!("seq {}: the pick is made again", events[*index].seq)
        };
        // Written before the minimum was recorded: read against the setting's.
        let minimum = session_record_indicator_minimum(record).unwrap();
        assert_eq!(minimum, IndicatorMinimum::Setting);
        let indicator = session
            .peek(SchedulerAsk::Next, minimum)
            .unwrap()
            .indicator
            .unwrap();
        // The new card asked for under a minimum of ten, with forty due cards on offer: below a good time against the setting's minimum, a good time against none, so that the record is found again only under its own rule.
        if record.pick_reason == Some(EventSchedulerReason::New) {
            let reviewing = session
                .peek(SchedulerAsk::Next, IndicatorMinimum::Zero)
                .unwrap()
                .indicator
                .unwrap();
            assert_eq!(
                (indicator.level, reviewing.level),
                (
                    shuhari_core::indicator::IndicatorLevel::BelowGood,
                    shuhari_core::indicator::IndicatorLevel::GoodTime
                )
            );
        }
        let again =
            shuhari_core::session::indicator_record_again(record, &indicator, &pick).unwrap();
        let read = record.indicator.as_ref().unwrap();
        // Worked out again the numbers may differ in their last bits from the build that wrote them; what is read back is compared exactly below.
        let close = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.0),
            (a, b) => a == b,
        };
        let seq = events[*index].seq;
        assert_eq!(
            (
                &read.level,
                &read.amount_min,
                read.unfinished_cards,
                &read.u_ref_kind
            ),
            (
                &again.level,
                &again.amount_min,
                again.unfinished_cards,
                &again.u_ref_kind
            ),
            "seq {seq}"
        );
        for (what, read_value, again_value) in [
            (
                "memory-saving minutes",
                read.memory_saving_minutes,
                again.memory_saving_minutes,
            ),
            ("urgent minutes", read.urgent_minutes, again.urgent_minutes),
            (
                "new-card minutes",
                read.new_fit_minutes,
                again.new_fit_minutes,
            ),
        ] {
            assert!(
                close(read_value, again_value),
                "seq {seq}: {what} {read_value:?} against {again_value:?}"
            );
        }
        for (what, read_value, again_value) in [
            ("reference rate", read.u_ref, again.u_ref),
            ("card's rate", read.u, again.u),
            (
                "cost of waiting",
                read.cost_day_card_days,
                again.cost_day_card_days,
            ),
        ] {
            // The build that wrote them may differ in the last bits (`close`), and another platform's maths by more (`replay_figure_agrees`).
            assert!(
                close(read_value, again_value)
                    || support::replay_figure_agrees(read_value, again_value),
                "seq {seq}: {what} {read_value:?} against {again_value:?}"
            );
        }
    }
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture7_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert!(
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .indicator
            .is_some()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the seventh fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session7_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session7_write() {
    use shuhari_core::event::{EventIndicatorLevel, EventSchedulerReason};
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::review_deck_wide(40));
    let mut session = scene.session();
    let level = |next: &SessionNext| match next {
        SessionNext::Presented(card) => (
            card.scheduler.pick_reason.clone().unwrap(),
            card.scheduler.indicator.clone().unwrap().level.unwrap(),
        ),
        SessionNext::Nothing(nothing) => panic!("a card is up: {nothing:?}"),
    };
    let answer = |session: &mut Session, grade: Grade| {
        session.review_shown(1_800_000_100_000).unwrap();
        scene.clock.advance(5_000);
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        session
            .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap();
    };
    let next = session.review_next().unwrap();
    assert_eq!(
        level(&next),
        (EventSchedulerReason::Due, EventIndicatorLevel::WorkNow)
    );
    answer(&mut session, Grade::Good);
    session
        .settings_set(&SettingsChange {
            amount_min_minutes: Some(10.0),
            urgent_reference_multiple: Some(100.0),
            ..Default::default()
        })
        .unwrap();
    let next = session.review_new().unwrap();
    assert_eq!(
        level(&next),
        (EventSchedulerReason::New, EventIndicatorLevel::BelowGood)
    );
    answer(&mut session, Grade::Again);
    scene.clock.advance(60_000);
    let next = session.review_next().unwrap();
    assert_eq!(
        level(&next),
        (
            EventSchedulerReason::Learning,
            EventIndicatorLevel::Finishing
        )
    );
    session.review_shown(1_800_000_200_000).unwrap();
    session.review_abandon(None, vec![]).unwrap();
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session8_loads() {
    use shuhari_core::event::{EventIndicatorReference, EventSchedulerReason};
    use shuhari_core::indicator::{IndicatorReference, IndicatorReferenceKind};
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture8_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "import",
            "deck-handover",
            "model-fit",
            "review",
            "settings",
            "review"
        ]
    );
    let reviews: Vec<(usize, shuhari_core::event::EventSchedulerRecord)> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event.body().unwrap() {
            EventBody::Review(review) => Some((index, review.scheduler)),
            _ => None,
        })
        .collect();
    let said: Vec<(EventSchedulerReason, Option<EventIndicatorReference>, bool)> = reviews
        .iter()
        .map(|(_, record)| {
            let indicator = record.indicator.as_ref().unwrap();
            assert!(indicator.extra.is_empty());
            (
                record.pick_reason.clone().unwrap(),
                indicator.u_ref_kind.clone(),
                indicator.u_ref.is_some(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                EventSchedulerReason::Due,
                Some(EventIndicatorReference::ModelGridMedian),
                true
            ),
            (
                EventSchedulerReason::Due,
                Some(EventIndicatorReference::CollectionMedian),
                true
            ),
        ]
    );
    // The first record's reference was the grid's: from the log before it, with a table built (the index is not part of the fixture), it is the grid's again.
    let (index, record) = &reviews[0];
    let again = tempfile::tempdir().unwrap();
    support::store_copy_before(&data, events[*index].seq, &again.path().join("data"));
    let clock = support::ClockManual::new(record.decided_ms, 0);
    let mut session = Session::new(
        support::store_open_clock(&again.path().join("data"), &clock, 9),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    session.study_counted_set(session_record_study_counted(record).unwrap());
    session.guessable_rule_set(session_record_guessable_rule(record).unwrap());
    session.intake_cost_set(session_record_intake_cost(record).unwrap());
    session.efficiency_recipe_set(fixture8_recipe());
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let indicator = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    assert!(matches!(
        indicator.reference,
        IndicatorReference::Known {
            kind: IndicatorReferenceKind::ModelGrid {
                collection_cards: 41
            },
            ..
        }
    ));
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture8_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert!(
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .indicator
            .is_some()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the eighth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session8_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session8_write() {
    use shuhari_core::event::{EventIndicatorReference, EventSchedulerReason};
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::review_deck_wide(40));
    let mut session = scene.session();
    session.efficiency_recipe_set(fixture8_recipe());
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let review_due = |session: &mut Session, kind: EventIndicatorReference| {
        let SessionNext::Presented(card) = session.review_next().unwrap() else {
            panic!("a card is up")
        };
        assert_eq!(card.scheduler.pick_reason, Some(EventSchedulerReason::Due));
        assert_eq!(
            card.scheduler.indicator.clone().unwrap().u_ref_kind,
            Some(kind)
        );
        session.review_shown(1_800_000_100_000).unwrap();
        scene.clock.advance(5_000);
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        session
            .review_grade(
                Grade::Good,
                false,
                1_800_000_101_200,
                1_800_000_102_000,
                vec![],
            )
            .unwrap();
    };
    review_due(&mut session, EventIndicatorReference::ModelGridMedian);
    session
        .settings_set(&SettingsChange {
            recall_threshold: Some(0.9),
            ..Default::default()
        })
        .unwrap();
    review_due(&mut session, EventIndicatorReference::CollectionMedian);
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session9_loads() {
    use shuhari_core::event::{EventIndicatorLevel, EventSchedulerReason};
    use shuhari_core::session::SessionRecordEfficiency;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture9_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let records: Vec<shuhari_core::event::EventSchedulerRecord> = events
        .iter()
        .filter_map(|event| match event.body().unwrap() {
            EventBody::Review(review) => Some(review.scheduler),
            _ => None,
        })
        .collect();
    let reasons: Vec<EventSchedulerReason> = records
        .iter()
        .map(|record| record.pick_reason.clone().unwrap())
        .collect();
    for reason in [
        EventSchedulerReason::Early,
        EventSchedulerReason::EarlyGuessable,
        EventSchedulerReason::EarlyUnestimated,
        EventSchedulerReason::LapseReturn,
    ] {
        assert!(reasons.contains(&reason), "{reason:?} in {reasons:?}");
    }
    let levels: Vec<EventIndicatorLevel> = records
        .iter()
        .map(|record| record.indicator.as_ref().unwrap().level.clone().unwrap())
        .collect();
    for level in [
        EventIndicatorLevel::GoodTime,
        EventIndicatorLevel::TakeItOrLeaveIt,
        EventIndicatorLevel::TimeToBurn,
        EventIndicatorLevel::Stop,
        EventIndicatorLevel::BelowGood,
    ] {
        assert!(levels.contains(&level), "{level:?} in {levels:?}");
    }
    for record in &records {
        assert!(record.extra.is_empty());
        if let Some(efficiency) = &record.efficiency {
            assert!(efficiency.extra.is_empty());
        }
        let indicator = record.indicator.as_ref().unwrap();
        assert!(indicator.extra.is_empty());
        assert_eq!(
            indicator.early_low_minutes.is_some(),
            record.efficiency.is_some()
        );
        assert_eq!(
            record.user_override,
            record.pick_reason == Some(EventSchedulerReason::New)
        );
        if record.pick_reason == Some(EventSchedulerReason::Early) {
            let efficiency = record.efficiency.as_ref().unwrap();
            assert!(efficiency.card.is_some());
            assert_eq!(indicator.efficiency, efficiency.card);
        }
    }
    assert!(
        records.iter().any(|record| record.pick_reason
            == Some(EventSchedulerReason::EarlyGuessable)
            && record
                .efficiency
                .as_ref()
                .is_some_and(|efficiency| efficiency.card.is_some())),
        "a guessable card with its efficiency"
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture9_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    drop(store);
    // Every record is worked out again from the log before it, the table built again from its key (the index is not part of the fixture).
    let checked = support::records_rebuilt_check(
        &data,
        &events,
        Some(fixture8_recipe()),
        &mut Default::default(),
    );
    assert!(
        checked
            .iter()
            .any(|checked| checked.efficiency == SessionRecordEfficiency::Same)
    );
    assert!(
        checked
            .iter()
            .any(|checked| checked.efficiency == SessionRecordEfficiency::NotEstimated)
    );
    let mut session = Session::new(
        store_open_mode(&data, StoreOpenMode::Existing).unwrap(),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the ninth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session9_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session9_write() {
    use shuhari_core::event::EventSchedulerReason;
    use shuhari_core::scheduler::SchedulerChoice;
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::review_deck_wide(12));
    let mut session = scene.session();
    session.efficiency_recipe_set(fixture8_recipe());
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let answer = |session: &mut Session, grade: Grade| {
        session.review_shown(1_800_000_100_000).unwrap();
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        session
            .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap();
    };
    for index in 0..13 {
        let SessionNext::Presented(_) = session.review_next().unwrap() else {
            panic!("a due card")
        };
        answer(
            &mut session,
            if index < 3 { Grade::Good } else { Grade::Again },
        );
    }
    let clear = |session: &mut Session| loop {
        let outlook = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        let SchedulerChoice::Card(pick) = &outlook.decision.choice else {
            return;
        };
        if !pick.offer.reason().ready() {
            return;
        }
        session.review_next().unwrap();
        answer(session, Grade::Good);
    };
    // Both new cards asked for and passed at first sight: of the guessable kind, with the short memory of a first day.
    for _ in 0..2 {
        let SessionNext::Presented(_) = session.review_new().unwrap() else {
            panic!("a new card")
        };
        answer(&mut session, Grade::Good);
    }
    let start = scene.clock.peek();
    for at_ms in [11 * 60_000, 12 * 3_600_000 + 15 * 60_000, 48 * 3_600_000] {
        scene.clock.set(start + at_ms);
        clear(&mut session);
    }
    let indicator = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    let mut values: Vec<f64> = indicator
        .efficient()
        .unwrap()
        .cards
        .iter()
        .filter(|card| !card.guessable)
        .filter_map(|card| card.efficiency)
        .collect();
    values.sort_by(|a, b| b.total_cmp(a));
    values.dedup();
    session
        .settings_set(&SettingsChange {
            efficiency_good: Some(values[0]),
            efficiency_fair: Some(values[1]),
            efficiency_low: Some(values[2]),
            ..Default::default()
        })
        .unwrap();
    let good_minutes = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap()
        .amounts
        .early
        .unwrap()
        .good
        .minutes;
    session
        .settings_set(&SettingsChange {
            amount_min_minutes: Some(good_minutes * 0.6),
            ..Default::default()
        })
        .unwrap();
    // One sitting: the early cards, then, waiting for it to come on offer, a guessable one; then the table made stale.
    loop {
        let card = match session.review_next().unwrap() {
            SessionNext::Presented(card) => card,
            SessionNext::Nothing(nothing) => {
                scene.clock.set(nothing.nothing.next_at_ms.unwrap());
                continue;
            }
        };
        let reason = card.scheduler.pick_reason.clone().unwrap();
        answer(&mut session, Grade::Good);
        scene.clock.advance(5_000);
        if reason == EventSchedulerReason::EarlyGuessable {
            break;
        }
    }
    session
        .settings_set(&SettingsChange {
            reshow_gap_ms: Some(61_000),
            ..Default::default()
        })
        .unwrap();
    let card = loop {
        match session.review_next().unwrap() {
            SessionNext::Presented(card) => break card,
            SessionNext::Nothing(nothing) => scene.clock.set(nothing.nothing.next_at_ms.unwrap()),
        }
    };
    assert_eq!(
        (
            card.scheduler.pick_reason.clone(),
            &card.scheduler.efficiency
        ),
        (Some(EventSchedulerReason::EarlyUnestimated), &None)
    );
    answer(&mut session, Grade::Good);
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session10_loads() {
    use shuhari_core::event::{EventSchedulerIntakeStudy, EventSchedulerReason};
    use shuhari_core::study::StudyCounted;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture10_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let reviews: Vec<(usize, shuhari_core::event::EventReview)> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event.body().unwrap() {
            EventBody::Review(review) => Some((index, review)),
            _ => None,
        })
        .collect();
    for (_, review) in &reviews {
        assert!(review.extra.is_empty() && review.scheduler.extra.is_empty());
        assert_eq!(
            review.scheduler.intake_study,
            Some(EventSchedulerIntakeStudy::ExceptEarly)
        );
    }
    use EventSchedulerReason::{Due, EarlyUnestimated, Learning, New};
    let reasons: Vec<EventSchedulerReason> = reviews
        .iter()
        .map(|(_, review)| review.scheduler.pick_reason.clone().unwrap())
        .collect();
    assert!(
        reasons[..9].iter().all(|reason| *reason == Due),
        "{reasons:?}"
    );
    let sitting = &reasons[9..];
    assert_eq!(sitting.first(), Some(&New));
    assert_eq!(&sitting[sitting.len() - 2..], [Learning, New]);
    let early = &sitting[1..sitting.len() - 2];
    assert!(
        early.len() >= 2 && early.iter().all(|reason| *reason == EarlyUnestimated),
        "{sitting:?}"
    );
    assert!(
        reviews
            .iter()
            .all(|(_, review)| !review.scheduler.user_override)
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture10_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    drop(store);
    // Every record is worked out again from the log before it, under the rule it states.
    let checked = support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    assert_eq!(checked.len(), reviews.len());
    assert!(
        checked
            .iter()
            .all(|checked| checked.counted == StudyCounted::ExceptEarly)
    );
    // The second new card: from the log before it, admitted under the rule its record states; under the rule before it, which counted the early reviews, held back.
    let (index, review) = reviews.last().unwrap();
    let again = tempfile::tempdir().unwrap();
    support::store_copy_before(&data, events[*index].seq, &again.path().join("data"));
    let clock = support::ClockManual::new(review.scheduler.decided_ms, 0);
    let mut session = Session::new(
        support::store_open_clock(&again.path().join("data"), &clock, 9),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let intake = |session: &mut Session| {
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .intake
    };
    let new = intake(&mut session);
    assert!(new.admitted, "{new:?}");
    session.study_counted_set(StudyCounted::All);
    let old = intake(&mut session);
    assert!(!old.admitted, "{old:?}");
    assert!(old.study_counted_minutes > new.study_counted_minutes);
    drop(session);
    let mut session = Session::new(
        store_open_mode(&data, StoreOpenMode::Existing).unwrap(),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the tenth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session10_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session10_write() {
    use shuhari_core::event::EventSchedulerReason;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::early_sitting_fixture());
    let mut session = scene.session();
    support::early_sitting_prepare(&scene, &mut session);
    let reasons = support::early_sitting(&scene, &mut session);
    assert_eq!(
        reasons.last(),
        Some(&EventSchedulerReason::New),
        "{reasons:?}"
    );
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session11_loads() {
    use shuhari_core::event::EventPayload;
    use shuhari_core::event::{
        EventIndicatorLevel, EventIndicatorMinimum, EventSchedulerReason, EventSettings,
    };
    use shuhari_core::indicator::IndicatorLevel;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture11_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    for event in &events {
        if let Ok(EventBody::Review(review)) = event.body() {
            assert!(review.extra.is_empty() && review.scheduler.extra.is_empty());
            let indicator = review.scheduler.indicator.unwrap();
            assert!(indicator.extra.is_empty());
            assert_eq!(indicator.amount_min, Some(EventIndicatorMinimum::Zero));
        }
    }
    // The sitting: every review after the last settings, which set the cut-offs.
    let settings_last = events
        .iter()
        .rposition(|event| event.kind == EventSettings::KIND)
        .unwrap();
    let sitting: Vec<(usize, shuhari_core::event::EventReview)> = events
        .iter()
        .enumerate()
        .skip(settings_last)
        .filter_map(|(index, event)| match event.body().unwrap() {
            EventBody::Review(review) => Some((index, review)),
            _ => None,
        })
        .collect();
    let due = sitting
        .iter()
        .take_while(|(_, review)| review.scheduler.pick_reason == Some(EventSchedulerReason::Due))
        .count();
    assert!(due >= 2, "{due}");
    let level = |review: &shuhari_core::event::EventReview| {
        review
            .scheduler
            .indicator
            .as_ref()
            .unwrap()
            .level
            .clone()
            .unwrap()
    };
    use EventIndicatorLevel::{GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    for (_, review) in &sitting[..due] {
        assert_eq!(level(review), GoodTime);
        assert!(
            review
                .scheduler
                .indicator
                .as_ref()
                .unwrap()
                .memory_saving_minutes
                .unwrap()
                < 2.0
        );
    }
    let early: Vec<EventIndicatorLevel> = sitting[due..]
        .iter()
        .map(|(_, review)| level(review))
        .collect();
    assert!(
        sitting[due..]
            .iter()
            .all(|(_, review)| review.scheduler.pick_reason == Some(EventSchedulerReason::Early))
    );
    assert_eq!(early, [GoodTime, TakeItOrLeaveIt, TimeToBurn, Stop]);
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture11_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    drop(store);
    // Every record is worked out again from the log before it, against the minimum it states, the table built again from its key (the index is not part of the fixture).
    let checked = support::records_rebuilt_check(
        &data,
        &events,
        Some(fixture8_recipe()),
        &mut Default::default(),
    );
    assert!(
        checked
            .iter()
            .all(|checked| checked.minimum == IndicatorMinimum::Zero)
    );
    // The last due card: a good time while reviewing, as its record says; read from the log before it to decide whether to start, below it.
    let (index, review) = &sitting[due - 1];
    let again = tempfile::tempdir().unwrap();
    support::store_copy_before(&data, events[*index].seq, &again.path().join("data"));
    let clock = support::ClockManual::new(review.scheduler.decided_ms, 0);
    let mut session = Session::new(
        support::store_open_clock(&again.path().join("data"), &clock, 9),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    session.efficiency_recipe_set(fixture8_recipe());
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let mut read = |minimum| {
        session
            .peek(SchedulerAsk::Next, minimum)
            .unwrap()
            .indicator
            .unwrap()
            .level
    };
    assert_eq!(read(IndicatorMinimum::Zero), IndicatorLevel::GoodTime);
    let starting = read(IndicatorMinimum::Setting);
    assert!(!starting.good_or_better(), "{starting:?}");
    drop(session);
    let mut session = Session::new(
        store_open_mode(&data, StoreOpenMode::Existing).unwrap(),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the eleventh fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session11_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session11_write() {
    use shuhari_core::event::{EventIndicatorLevel, EventSchedulerReason};
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::minimum_sitting_fixture());
    let mut session = scene.session();
    support::minimum_sitting_prepare(&scene, &mut session, fixture8_recipe());
    let picks = support::minimum_sitting(&scene, &mut session);
    let due: Vec<&support::MinimumPick> = picks
        .iter()
        .filter(|pick| pick.card.scheduler.pick_reason == Some(EventSchedulerReason::Due))
        .collect();
    assert!(due.len() >= 2);
    for pick in &due {
        assert_eq!(
            pick.card.scheduler.indicator.as_ref().unwrap().level,
            Some(EventIndicatorLevel::GoodTime)
        );
        assert!(!pick.starting.level.good_or_better());
    }
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

#[test]
fn store_fixture_v1_session12_loads() {
    use shuhari_core::event::{EventModelFitChosen, EventModelFitKeptReason, EventModelFitRequest};
    use shuhari_core::model_source::ModelRefitDue;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture12_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    /// A fit's request and rule of choice, or a kept refit's request and reason.
    #[derive(Debug, PartialEq)]
    enum Fit {
        Adopted(Option<EventModelFitRequest>, Option<EventModelFitChosen>),
        Kept(
            Option<EventModelFitRequest>,
            Option<EventModelFitKeptReason>,
        ),
    }
    let fits: Vec<Fit> = events
        .iter()
        .filter_map(|event| match event.body().unwrap() {
            EventBody::ModelFit(fit) => {
                assert!(fit.extra.is_empty());
                assert_eq!(fit.source, EventModelSource::Fit);
                Some(Fit::Adopted(fit.request, fit.chosen))
            }
            EventBody::ModelFitKept(kept) => {
                assert!(kept.extra.is_empty());
                Some(Fit::Kept(kept.request, kept.kept_reason))
            }
            _ => None,
        })
        .collect();
    use EventModelFitChosen::{FirstKind, Loss};
    use EventModelFitKeptReason::{AutomaticKindGuard, Margin};
    use EventModelFitRequest::{Asked, Automatic};
    assert_eq!(
        fits,
        [
            Fit::Adopted(Some(Automatic), Some(FirstKind)),
            Fit::Kept(Some(Automatic), Some(AutomaticKindGuard)),
            Fit::Adopted(Some(Asked), Some(Loss)),
            Fit::Kept(Some(Automatic), Some(Margin)),
        ]
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture12_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(status.events_unreadable.is_empty() && status.settings_unusable.is_empty());
    assert_eq!(status.settings.refit_after_reviews, 2);
    // The last attempt kept the model after both reviews: nothing it has not seen, and the model in use has not seen the two.
    assert_eq!(status.refit.reviews_since, 0);
    assert_eq!(status.refit.due, ModelRefitDue::NotDue);
    assert_eq!(status.model.unwrap().reviews_after_cutoff, 2);
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
    drop(session);
    // Every review's record worked out again from the log before it.
    let rebuilt = support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    assert_eq!(rebuilt.len(), 2);
}

/// Wrote the twelfth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session12_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session12_write() {
    use shuhari_core::model_source::ModelFitRequest;
    use shuhari_core::session::SessionFitStored;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::AnkiFixture::trainable());
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let threads = std::num::NonZeroUsize::new(2).unwrap();
    let seeds = [1, 2];
    let stored = |session: &mut Session, run| match session.model_fit_store(run).unwrap() {
        SessionFitStored::Written(fitted) => fitted.adopted,
        SessionFitStored::OutOfDate(why) => panic!("out of date: {why:?}"),
    };
    let fit = |session: &mut Session, request| {
        let job = session.model_fit_job(&seeds, request).unwrap();
        stored(session, job.run(threads, &|| {}).unwrap())
    };
    // The first fit: seed 1 trained, seed 2 standing in with the research frozen file's parameters, whose recall keeps falling.
    let frozen: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/frozen/owner-2026-11-10.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let falling: Vec<f32> =
        serde_json::from_value(frozen["conditions"]["C4"]["parameters"].clone()).unwrap();
    let job = session
        .model_fit_job(&seeds, ModelFitRequest::Automatic)
        .unwrap();
    let run = job
        .run_with(threads, |items, seed| match seed {
            1 => shuhari_core::model::model_fit(items, 1),
            _ => Ok(shuhari_core::model::ModelFit {
                parameters: falling.clone(),
                fallback: shuhari_core::model::ModelFallback::None,
            }),
        })
        .unwrap();
    assert!(stored(&mut session, run), "adopted by kind");
    assert!(
        !fit(&mut session, ModelFitRequest::Automatic),
        "kept by the kind guard"
    );
    assert!(
        fit(&mut session, ModelFitRequest::Asked),
        "adopted when asked"
    );
    session
        .settings_set(&shuhari_core::settings::SettingsChange {
            refit_after_reviews: Some(2),
            ..Default::default()
        })
        .unwrap();
    for grade in [Grade::Good, Grade::Again] {
        let SessionNext::Presented(_) = session.review_next().unwrap() else {
            panic!("a card is up")
        };
        session.review_shown(1).unwrap();
        session
            .review_reveal(EventRevealButton::Show, 2, Vec::new())
            .unwrap();
        session
            .review_grade(grade, false, 3, 4, Vec::new())
            .unwrap();
        scene.clock.advance(86_400_000);
    }
    assert!(
        !fit(&mut session, ModelFitRequest::Automatic),
        "kept by the margin"
    );
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

/// What each review of the thirteenth fixture's sitting records of the indicator: why its card was picked, the level, the cards left unfinished.
fn fixture13_said(
    records: &[shuhari_core::event::EventSchedulerRecord],
) -> Vec<(
    shuhari_core::event::EventSchedulerReason,
    shuhari_core::event::EventIndicatorLevel,
    u64,
)> {
    records
        .iter()
        .map(|record| {
            let indicator = record.indicator.as_ref().unwrap();
            (
                record.pick_reason.clone().unwrap(),
                indicator.level.clone().unwrap(),
                indicator.unfinished_cards.unwrap(),
            )
        })
        .collect()
}

/// The thirteenth fixture's sitting as its writer made it (see the module documentation).
fn fixture13_said_expected() -> Vec<(
    shuhari_core::event::EventSchedulerReason,
    shuhari_core::event::EventIndicatorLevel,
    u64,
)> {
    use shuhari_core::event::EventIndicatorLevel::{BelowGood, GoodTime};
    use shuhari_core::event::EventSchedulerReason::{
        Due, LapseReturn, Learning, LearningConfirm, New,
    };
    vec![
        (Due, GoodTime, 0),
        (New, BelowGood, 0),
        (New, BelowGood, 1),
        (Learning, GoodTime, 3),
        (LearningConfirm, GoodTime, 3),
        (LapseReturn, GoodTime, 2),
    ]
}

#[test]
fn store_fixture_v1_session13_loads() {
    use shuhari_core::event::EventIndicatorMinimum;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture13_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let records: Vec<shuhari_core::event::EventSchedulerRecord> = events
        .iter()
        .filter_map(|event| match event.body().unwrap() {
            EventBody::Review(review) => {
                assert!(review.extra.is_empty() && review.scheduler.extra.is_empty());
                Some(review.scheduler)
            }
            _ => None,
        })
        .collect();
    for record in &records {
        let indicator = record.indicator.as_ref().unwrap();
        assert!(indicator.extra.is_empty());
        assert_eq!(indicator.amount_min, Some(EventIndicatorMinimum::Zero));
        // The minutes are stated with the cards: none for none, some for some.
        let minutes = indicator.unfinished_minutes.unwrap();
        assert_eq!(
            minutes > 0.0,
            indicator.unfinished_cards.unwrap() > 0,
            "{indicator:?}"
        );
    }
    assert_eq!(fixture13_said(&records), fixture13_said_expected());
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture13_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    let mut session = Session::new(store, MediaBase::new(SESSION_MEDIA_BASE).unwrap());
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    drop(session);
    // Every record worked out again from the log before it, under the rule it states.
    let rebuilt = support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    assert_eq!(rebuilt.len(), records.len());
}

/// Wrote the thirteenth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session13_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session13_write() {
    use shuhari_core::scheduler::SCHEDULER_LAPSE_RETURN_MS;
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    // The plain review deck: the learned card due and two new cards.
    let scene = SessionScene::new();
    let mut session = scene.session();
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    let mut records = Vec::new();
    let mut review = |session: &mut Session, next: SessionNext, grade: Grade| {
        let SessionNext::Presented(card) = next else {
            panic!("a card is up: {next:?}")
        };
        records.push(card.scheduler.clone());
        session.review_shown(1_800_000_100_000).unwrap();
        scene.clock.advance(5_000);
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        scene.clock.advance(3_000);
        session
            .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
            .unwrap();
        scene.clock.advance(20_000);
    };
    let next = session.review_next().unwrap();
    review(&mut session, next, Grade::Again);
    let next = session.review_new().unwrap();
    review(&mut session, next, Grade::Again);
    let next = session.review_new().unwrap();
    review(&mut session, next, Grade::Good);
    scene.clock.advance(SCHEDULER_LAPSE_RETURN_MS);
    for _ in 0..3 {
        let next = session.review_next().unwrap();
        review(&mut session, next, Grade::Good);
    }
    assert_eq!(fixture13_said(&records), fixture13_said_expected());
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

fn fixture14_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session14")
}

/// The fourteenth fixture's sitting as its writer made it: the cards each review picked, with why.
fn fixture14_reviews(
    events: &[shuhari_core::store_event::EventRecord],
) -> Vec<(usize, shuhari_core::event::EventReview)> {
    events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event.body().unwrap() {
            EventBody::Review(review) => Some((index, review)),
            _ => None,
        })
        .collect()
}

#[test]
fn store_fixture_v1_session14_loads() {
    use shuhari_core::event::{
        EventImport, EventPayload, EventSchedulerGuessable, EventSchedulerReason,
    };
    use shuhari_core::guessable::GuessableRule;
    use std::collections::BTreeSet;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture14_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let reviews = fixture14_reviews(&events);
    for (_, review) in &reviews {
        assert!(review.extra.is_empty() && review.scheduler.extra.is_empty());
        assert_eq!(
            review.scheduler.guessable,
            Some(EventSchedulerGuessable::FirstSightCommonAnswer)
        );
    }
    let reasons: Vec<EventSchedulerReason> = reviews
        .iter()
        .map(|(_, review)| review.scheduler.pick_reason.clone().unwrap())
        .collect();
    use EventSchedulerReason::{Due, Early, EarlyGuessable};
    let sitting: Vec<&EventSchedulerReason> = reasons
        .iter()
        .skip_while(|reason| **reason == Due)
        .collect();
    assert!(sitting.len() >= 4, "{reasons:?}");
    assert_eq!(sitting.last(), Some(&&EarlyGuessable), "{reasons:?}");
    assert!(
        sitting[..sitting.len() - 1]
            .iter()
            .all(|reason| **reason == Early),
        "{reasons:?}"
    );
    // The second import, edits of two notes' answers, came while the sitting's third card was up.
    let imports: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, event)| event.kind == EventImport::KIND)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(imports.len(), 2);
    let due = reasons.len() - sitting.len();
    let (third, _) = &reviews[due + 2];
    assert_eq!(
        imports[1] + 1,
        *third,
        "the import just before the third review"
    );
    // A card the records before the import list as of the guessable kind is picked after it as early: its answer is its own now.
    let listed_guessable: BTreeSet<&str> = reviews
        .iter()
        .filter(|(index, _)| *index < imports[1])
        .flat_map(|(_, review)| &review.scheduler.candidates)
        .filter(|candidate| candidate.reason == Some(EarlyGuessable))
        .map(|candidate| candidate.card_id.as_str())
        .collect();
    assert!(
        reviews.iter().any(|(index, review)| *index > imports[1]
            && review.scheduler.pick_reason == Some(Early)
            && listed_guessable.contains(review.card_id.as_str())),
        "{listed_guessable:?}"
    );
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture14_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    drop(store);
    // Every record worked out again from the log before it, under the rule it states and the answers of the import in force at its decision, the table built again from its key (the index is not part of the fixture).
    let checked = support::records_rebuilt_check(
        &data,
        &events,
        Some(fixture8_recipe()),
        &mut Default::default(),
    );
    assert_eq!(checked.len(), reviews.len());
    assert!(
        checked
            .iter()
            .all(|checked| checked.guessable == GuessableRule::FirstSightCommonAnswer)
    );
    // The first early pick: by the rule before, which read the history alone, it would have been of the guessable kind, and no card early.
    let (index, review) = &reviews[due];
    let again = tempfile::tempdir().unwrap();
    support::store_copy_before(&data, events[*index].seq, &again.path().join("data"));
    let clock = support::ClockManual::new(review.scheduler.decided_ms, 0);
    let mut session = Session::new(
        support::store_open_clock(&again.path().join("data"), &clock, 9),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    session.efficiency_recipe_set(fixture8_recipe());
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let offered = |session: &mut Session, reason| {
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .offered
            .iter()
            .filter(|offered| offered.offer.reason() == reason)
            .map(|offered| offered.card_id.clone())
            .collect::<Vec<String>>()
    };
    use shuhari_core::scheduler::SchedulerReason as Reason;
    let early = offered(&mut session, Reason::Early);
    assert_eq!(early.first(), Some(&review.card_id));
    session.guessable_rule_set(GuessableRule::FirstSight);
    assert!(offered(&mut session, Reason::Early).is_empty());
    assert!(offered(&mut session, Reason::EarlyGuessable).contains(&review.card_id));
    drop(session);
    let mut session = Session::new(
        store_open_mode(&data, StoreOpenMode::Existing).unwrap(),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the fourteenth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session14_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session14_write() {
    use shuhari_core::event::{EventSchedulerReason, card_id_anki_parse};
    use shuhari_core::scheduler::{SchedulerOffer, SchedulerReason};
    use shuhari_core::settings::SettingsChange;
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let mut fixture = support::guessable_alike_fixture();
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    session.efficiency_recipe_set(fixture8_recipe());
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    let answer = |session: &mut Session| {
        session.review_shown(1_800_000_100_000).unwrap();
        session
            .review_reveal(EventRevealButton::Show, 1_800_000_101_000, vec![])
            .unwrap();
        session
            .review_grade(
                Grade::Good,
                false,
                1_800_000_101_200,
                1_800_000_102_000,
                vec![],
            )
            .unwrap();
    };
    // Every card due, passed; then on, six hours at a time, until ten cards or more not yet due are on offer with an estimate.
    while let SessionNext::Presented(_) = session.review_next().unwrap() {
        answer(&mut session);
    }
    let early = |session: &mut Session| -> Vec<(String, SchedulerReason)> {
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .offered
            .iter()
            .filter(|offered| {
                matches!(
                    offered.offer,
                    SchedulerOffer::Early { .. } | SchedulerOffer::EarlyGuessable { .. }
                )
            })
            .map(|offered| (offered.card_id.clone(), offered.offer.reason()))
            .collect()
    };
    while early(&mut session).len() < 10 {
        scene.clock.advance(6 * 3_600_000);
    }
    let on_offer = early(&mut session);
    let of_reason = |reason| -> Vec<String> {
        on_offer
            .iter()
            .filter(|(_, found)| *found == reason)
            .map(|(card_id, _)| card_id.clone())
            .collect()
    };
    let flagged = of_reason(SchedulerReason::EarlyGuessable)[0].clone();
    let released = of_reason(SchedulerReason::Early)[3].clone();
    // The sitting: early cards, released by the answer rule; the third up when Anki's edits are imported, the first guessable card given an answer of its own and the fourth early one the common answer; then on until a guessable card is picked.
    let mut picks = 0;
    loop {
        let card = match session.review_next().unwrap() {
            SessionNext::Presented(card) => card,
            SessionNext::Nothing(nothing) => {
                scene.clock.set(nothing.nothing.next_at_ms.unwrap());
                continue;
            }
        };
        picks += 1;
        if picks == 3 {
            for note in &mut fixture.notes {
                if note.id == support::wide_note_of(card_id_anki_parse(&flagged).unwrap()) {
                    note.fields[1] = "kendi".to_string();
                }
                if note.id == support::wide_note_of(card_id_anki_parse(&released).unwrap()) {
                    note.fields[1] = "<b>EVET</b>".to_string();
                }
            }
            fixture.write(&scene.scene.collection);
            session
                .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
                .unwrap();
        }
        answer(&mut session);
        scene.clock.advance(5_000);
        if card.scheduler.pick_reason == Some(EventSchedulerReason::EarlyGuessable) {
            break;
        }
    }
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}

fn fixture15_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-v1-session15")
}

#[test]
fn store_fixture_v1_session15_loads() {
    use shuhari_core::event::{EventSchedulerIntakeCostRule, EventSchedulerReason, card_id_anki};
    use shuhari_core::scheduler::SchedulerIntakeCost;
    use support::{DECK_COST_DEAR, DECK_COST_DEAR_NEW_FIRST};
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    copy_dir(&fixture15_dir().join("data"), &data);
    let store = store_open_mode(&data, StoreOpenMode::Existing).expect("the fixture loads");
    let events = store.events().unwrap();
    let reviews: Vec<shuhari_core::event::EventReview> = events
        .iter()
        .filter_map(|event| match event.body().unwrap() {
            EventBody::Review(review) => Some(review),
            _ => None,
        })
        .collect();
    for review in &reviews {
        let cost = review.scheduler.intake_cost.as_ref().unwrap();
        assert!(
            review.extra.is_empty() && review.scheduler.extra.is_empty() && cost.extra.is_empty()
        );
        assert_eq!(cost.rule, EventSchedulerIntakeCostRule::DeckFirstDay);
        assert_eq!(
            session_record_intake_cost(&review.scheduler),
            Ok(SchedulerIntakeCost::DeckFirstDay)
        );
    }
    let new_picks: Vec<&shuhari_core::event::EventReview> = reviews
        .iter()
        .filter(|review| review.scheduler.pick_reason == Some(EventSchedulerReason::New))
        .collect();
    assert_eq!(new_picks.len(), 2);
    // The scheduler's own new card, of the Turkish deck, charged its deck's figure, the dear deck's far above it and waiting.
    let own = new_picks[0];
    assert!(!own.scheduler.user_override);
    assert_eq!(own.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    let cost = own.scheduler.intake_cost.as_ref().unwrap();
    let minutes = |deck_id: i64| {
        cost.decks
            .iter()
            .find(|deck| deck.deck_id == deck_id)
            .unwrap()
            .minutes
    };
    assert_eq!(cost.pick_minutes, Some(minutes(FIXTURE_DECK_TURKISH)));
    assert!(minutes(DECK_COST_DEAR) > cost.room_minutes.unwrap());
    assert!(minutes(FIXTURE_DECK_TURKISH) <= cost.room_minutes.unwrap());
    // The dear deck's new card asked for, charged its deck's figure.
    let asked = new_picks[1];
    assert!(asked.scheduler.user_override);
    assert_eq!(asked.card_id, card_id_anki(DECK_COST_DEAR_NEW_FIRST));
    let asked_cost = asked.scheduler.intake_cost.as_ref().unwrap();
    assert_eq!(asked_cost.pick_minutes, Some(minutes(DECK_COST_DEAR)));
    // After it failed, its re-show's record has the dear deck's figure risen with the card under way.
    let last = reviews.last().unwrap();
    assert_eq!(last.card_id, asked.card_id);
    let after: Vec<(i64, f64, u64, u64)> = last
        .scheduler
        .intake_cost
        .as_ref()
        .unwrap()
        .decks
        .iter()
        .map(|deck| (deck.deck_id, deck.minutes, deck.runs, deck.runs_ended))
        .collect();
    let dear_after = after.iter().find(|deck| deck.0 == DECK_COST_DEAR).unwrap();
    assert!(dear_after.1 > minutes(DECK_COST_DEAR), "{after:?}");
    assert_eq!(dear_after.2, dear_after.3 + 1);
    let mut exported = Vec::new();
    event_export_jsonl(&events, &mut exported).unwrap();
    let expected = std::fs::read_to_string(fixture15_dir().join("events.jsonl")).unwrap();
    assert_eq!(String::from_utf8(exported).unwrap(), expected);
    drop(store);
    // Every record worked out again from the log before it, under the rules it states.
    let checked = support::records_rebuilt_check(&data, &events, None, &mut Default::default());
    assert_eq!(checked.len(), reviews.len());
    let mut session = Session::new(
        store_open_mode(&data, StoreOpenMode::Existing).unwrap(),
        MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    let status = session.status().unwrap();
    assert!(
        status.events_unreadable.is_empty()
            && status.notices.is_empty()
            && status.settings_unusable.is_empty()
    );
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    session.review_next().unwrap();
}

/// Wrote the fifteenth fixture, once, by hand (`SHUHARI_FIXTURE_OUT=<dir> cargo test -p shuhari-core --test store_fixture_session -- --ignored store_fixture_v1_session15_write`). Kept as a record of how it was made (see the module documentation).
#[test]
#[ignore]
fn store_fixture_v1_session15_write() {
    use shuhari_core::event::{EventSchedulerReason, card_id_anki};
    use shuhari_core::settings::SettingsChange;
    use support::{DECK_COST_DEAR, DECK_COST_DEAR_NEW_FIRST};
    let out = PathBuf::from(
        std::env::var("SHUHARI_FIXTURE_OUT")
            .expect("set SHUHARI_FIXTURE_OUT to an empty directory"),
    );
    assert!(
        dir_names(&out).is_empty(),
        "SHUHARI_FIXTURE_OUT must be empty or absent"
    );
    let scene = SessionScene::with_fixture(&support::deck_cost_fixture());
    let mut session = scene.session();
    session.deck_handover(DECK_COST_DEAR).unwrap();
    let target = |session: &mut Session, minutes: f64| {
        session
            .settings_set(&SettingsChange {
                daily_target_minutes: Some(minutes),
                ..Default::default()
            })
            .unwrap();
    };
    let answer = |session: &mut Session, grade: Grade, think_ms: i64| {
        session.review_shown(1).unwrap();
        scene.clock.advance(think_ms);
        session
            .review_reveal(EventRevealButton::Show, 2, vec![])
            .unwrap();
        session.review_grade(grade, false, 3, 4, vec![]).unwrap();
    };
    // No new cards by themselves while every card due is passed as easy, a day at a time, until a day on none is due and the study has left the window.
    target(&mut session, 0.0);
    loop {
        let mut passed = 0;
        while session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .offered_count(shuhari_core::scheduler::SchedulerReason::Due)
            > 0
        {
            let SessionNext::Presented(card) = session.review_next().unwrap() else {
                panic!("a due card")
            };
            assert_eq!(card.scheduler.pick_reason, Some(EventSchedulerReason::Due));
            answer(&mut session, Grade::Easy, 3_000);
            passed += 1;
        }
        scene.clock.advance(25 * 3_600_000);
        if passed == 0 {
            break;
        }
    }
    // A minute's target: the scheduler's own new card is the Turkish one.
    target(&mut session, 1.0);
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("a new card")
    };
    assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_NEW_EARLY));
    answer(&mut session, Grade::Good, 4_000);
    // The dear deck's first new card, asked for, failed after fifty seconds; its re-show a minute later, passed.
    let SessionNext::Presented(card) = session.review_new().unwrap() else {
        panic!("a new card asked for")
    };
    assert_eq!(card.card_id, card_id_anki(DECK_COST_DEAR_NEW_FIRST));
    answer(&mut session, Grade::Again, 50_000);
    scene.clock.advance(60_000);
    let SessionNext::Presented(card) = session.review_next().unwrap() else {
        panic!("the re-show")
    };
    assert_eq!(card.card_id, card_id_anki(DECK_COST_DEAR_NEW_FIRST));
    answer(&mut session, Grade::Good, 20_000);
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    let store = session.into_store();
    let mut exported = Vec::new();
    event_export_jsonl(&store.events().unwrap(), &mut exported).unwrap();
    drop(store);
    let paths = StorePaths::new(&scene.scene.data);
    let data_out = out.join("data");
    std::fs::create_dir_all(&data_out).unwrap();
    std::fs::copy(&paths.log, data_out.join("shuhari.db")).unwrap();
    // This collection has no media folder, so the store has no media.
    for dir in ["snapshots", "media-manifests"] {
        copy_dir(&scene.scene.data.join(dir), &data_out.join(dir));
    }
    assert!(!scene.scene.data.join("media").exists());
    std::fs::write(out.join("events.jsonl"), exported).unwrap();
}
