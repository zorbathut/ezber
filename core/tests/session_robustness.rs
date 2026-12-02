//! What one event this version cannot read or use does to a session: it is reported, and everything else carries on. Events are inserted as another writer (a later version, another device) might, bypassing our writer.

mod support;

use std::path::Path;

use rusqlite::Connection;
use serde_json::{Value, json};
use shuhari_core::ErrorUser;
use shuhari_core::event::{EventRevealButton, card_id_anki};
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::model_source::ModelInUse;
use shuhari_core::scheduler::SchedulerAsk;
use shuhari_core::session::SessionNext;
use support::{REVIEW_CARD_LEARNED, SessionScene};

/// Appends a row as another writer might, with the store closed.
fn foreign_insert(data: &Path, kind: &str, payload: &str) -> i64 {
    let connection = Connection::open(data.join("shuhari.db")).unwrap();
    connection
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES (lower(hex(randomblob(16))), 'other-device', 1, 1800000500000, 0, ?1, ?2)",
            [kind, payload],
        )
        .unwrap();
    connection.last_insert_rowid()
}

fn event_id_of(data: &Path, seq: i64) -> String {
    Connection::open(data.join("shuhari.db"))
        .unwrap()
        .query_row("SELECT event_id FROM event WHERE seq = ?1", [seq], |row| {
            row.get(0)
        })
        .unwrap()
}

/// The payload of the first event of `kind`.
fn payload_of(data: &Path, kind: &str) -> Value {
    let connection = Connection::open(data.join("shuhari.db")).unwrap();
    let text: String = connection
        .query_row(
            "SELECT payload FROM event WHERE kind = ?1 ORDER BY seq LIMIT 1",
            [kind],
            |row| row.get(0),
        )
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A session with one graded review of the learned card, closed again.
fn scene_reviewed() -> SessionScene {
    let scene = SessionScene::new();
    let mut session = scene.session();
    session.review_next().unwrap();
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    scene
}

/// Everything a session does still works, and `check` sees the status.
fn still_works(scene: &SessionScene, check: impl FnOnce(&shuhari_core::session::SessionStatus)) {
    let mut session = scene.session_bare();
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .expect("peek");
    session.predict(REVIEW_CARD_LEARNED).expect("predict");
    match session.model_fit(&[1], std::num::NonZeroUsize::new(1).unwrap()) {
        Ok(_) => {}
        Err(shuhari_core::Error::User(ErrorUser::FitFallback)) => {}
        Err(other) => panic!("fitting failed for another card's event: {other:?}"),
    }
    let status = session.status().expect("status");
    check(&status);
    let SessionNext::Presented(_) = session.review_next().expect("next") else {
        panic!("a card is due")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .expect("reviewing");
    assert_eq!(session.live_verify().unwrap(), Vec::<String>::new());
    drop(session);
    // Every command of the CLI that reads works too.
    let mut session = scene.session_bare();
    let ledger = session.store().ledger().unwrap();
    shuhari_core::deck_handover::decks_summary(
        session.store().index().expect("the index builds"),
        &ledger,
    )
    .expect("decks");
}

#[test]
fn an_unreadable_event_of_each_kind_is_reported_and_nothing_else_stops() {
    for (kind, payload) in [
        ("import", json!({"source_path": 1})),
        ("deck-handover", json!({"deck_id": "x"})),
        ("settings", json!({"recall_threshold": "high"})),
        ("model-fit", json!({"source": 1})),
        ("review", json!({"card_id": 5})),
        (
            "review",
            json!({"card_id": format!("anki:{REVIEW_CARD_LEARNED}"), "grade": "three"}),
        ),
        ("review-correction", json!({"grade": "x"})),
        ("review-abandoned", json!({"card_id": []})),
    ] {
        let scene = scene_reviewed();
        let seq = foreign_insert(&scene.scene.data, kind, &payload.to_string());
        still_works(&scene, |status| {
            let unreadable: Vec<(i64, &str)> = status
                .events_unreadable
                .iter()
                .map(|event| (event.seq, event.kind.as_str()))
                .collect();
            assert_eq!(unreadable, [(seq, kind)], "{payload}");
            assert!(!status.events_unreadable[0].reason.is_empty());
        });
    }
}

#[test]
fn readable_events_this_version_cannot_use_are_reported_and_left_out() {
    let scene = scene_reviewed();
    let data = scene.scene.data.clone();
    let model_before = {
        let mut session = scene.session_bare();
        ModelInUse::latest(&session.store().ledger().unwrap())
            .unwrap()
            .entry
            .event_id
    };
    let mut later_model = payload_of(&data, "model-fit");
    later_model["model"] = json!("fsrs-8");
    let mut short = payload_of(&data, "model-fit");
    short["parameters"] = json!([0.5, 0.5]);
    let review = payload_of(&data, "review");
    let mut typed = review.clone();
    typed["response_mode"] = json!("typed");
    let mut hinted = review.clone();
    hinted["reveal_button"] = json!("hint");
    hinted.as_object_mut().unwrap().remove("grade");
    let mut other_source = review.clone();
    other_source["card_id"] = json!("shuhari:note-7");
    let seqs = [
        foreign_insert(
            &data,
            "settings",
            r#"{"recall_threshold":7.5,"reshow_gap_ms":-3}"#,
        ),
        foreign_insert(&data, "model-fit", &later_model.to_string()),
        foreign_insert(&data, "model-fit", &short.to_string()),
        foreign_insert(&data, "review", &typed.to_string()),
        foreign_insert(&data, "review", &hinted.to_string()),
        foreign_insert(&data, "review", &other_source.to_string()),
        foreign_insert(
            &data,
            "review-correction",
            r#"{"review_event_id":"nowhere","grade":2}"#,
        ),
        foreign_insert(&data, "kind-from-the-future", r#"{"a":1}"#),
    ];
    still_works(&scene, |status| {
        assert!(status.events_unreadable.is_empty());
        assert_eq!(status.events_unknown, 1);
        assert_eq!(status.settings_unusable.len(), 1);
        assert_eq!(
            (
                status.settings.scheduler_event_id.clone(),
                status.settings.indicator_event_id.clone()
            ),
            (None, Some(event_id_of(&data, seqs[0]))),
            "the scheduler's defaults stay in use; the indicator's values, which the event leaves out, are this version's defaults, taken from it"
        );
        assert_eq!(status.models_unusable.len(), 2);
        assert_eq!(status.model.as_ref().unwrap().entry.event_id, model_before);
        // The typed review with a grade is used; the hint without a grade, the other source's card and the stray correction are reported.
        let noticed: Vec<&str> = status
            .notices
            .iter()
            .map(|notice| notice.event_id.as_str())
            .collect();
        let expected: Vec<String> = [seqs[4], seqs[5], seqs[6]]
            .iter()
            .map(|&seq| event_id_of(&data, seq))
            .collect();
        assert_eq!(noticed, expected, "{:?}", status.notices);
    });
    let mut session = scene.session_bare();
    let prediction = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!(
        prediction.memory.unwrap().reviews,
        4,
        "two Anki rows, our review and the typed one"
    );
}

#[test]
fn a_card_whose_history_cannot_be_used_is_left_out_and_reported_alone() {
    // An Anki ease no version writes makes the learned card's history unusable.
    let mut fixture = support::AnkiFixture::review_deck();
    fixture.revlog.push(support::revlog_kind(
        1_720_500_000_000,
        REVIEW_CARD_LEARNED,
        9,
        1,
    ));
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    let card = match session.review_next().unwrap() {
        SessionNext::Presented(card) => card,
        other => panic!("{other:?}"),
    };
    assert_ne!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
    let excluded: Vec<&str> = card
        .scheduler
        .cards_excluded
        .iter()
        .map(|excluded| excluded.card_id.as_str())
        .collect();
    assert_eq!(excluded, [card_id_anki(REVIEW_CARD_LEARNED)]);
    let status = session.status().unwrap();
    assert_eq!(status.cards_excluded.len(), 1);
    assert_eq!(status.cards_excluded[0].card_id, REVIEW_CARD_LEARNED);
    let prediction = session.predict(REVIEW_CARD_LEARNED).unwrap();
    assert!(prediction.problem.is_some());
    assert!(prediction.memory.is_none());
}

#[test]
fn a_settings_event_another_writer_made_unusable_keeps_the_previous_values_of_that_group_only() {
    let scene = scene_reviewed();
    let data = scene.scene.data.clone();
    // A later writer's field this version does not know is kept and does not stop it.
    let usable = foreign_insert(
        &data,
        "settings",
        r#"{"recall_threshold":0.8,"reshow_gap_ms":60000,"amount_min_minutes":5.0,"later":1}"#,
    );
    // Usable scheduler values with indicator values this version refuses (a minimum above the default maximum it leaves out).
    let bad_indicator = foreign_insert(
        &data,
        "settings",
        r#"{"recall_threshold":0.7,"reshow_gap_ms":30000,"amount_min_minutes":40.0}"#,
    );
    // Usable indicator values with a scheduler value this version refuses.
    let bad_scheduler = foreign_insert(
        &data,
        "settings",
        r#"{"recall_threshold":7.5,"reshow_gap_ms":30000,"daily_target_minutes":25.0}"#,
    );
    // Values only this version's writer refuses: a reader takes them.
    let large = foreign_insert(
        &data,
        "settings",
        r#"{"recall_threshold":0.7,"reshow_gap_ms":30000,"daily_target_minutes":2000.0}"#,
    );
    still_works(&scene, |status| {
        let skipped: Vec<(String, bool)> = status
            .settings_unusable
            .iter()
            .map(|skipped| {
                (
                    skipped.event_id.clone(),
                    skipped.reason.contains("indicator"),
                )
            })
            .collect();
        assert_eq!(
            skipped,
            [
                (event_id_of(&data, bad_indicator), true),
                (event_id_of(&data, bad_scheduler), false),
            ]
        );
        let settings = &status.settings;
        assert_eq!(
            (settings.recall_threshold, settings.reshow_gap_ms),
            (0.7, 30000),
            "the refused indicator values did not discard the scheduler's"
        );
        assert_eq!(settings.scheduler_event_id, Some(event_id_of(&data, large)));
        assert_eq!(settings.daily_target_minutes, 2000.0);
        assert_eq!(settings.indicator_event_id, Some(event_id_of(&data, large)));
    });
    // Before the last event, the indicator's values came from the event before the refused one.
    let mut session = scene.session_bare();
    let ledger = session.store().ledger().unwrap();
    let mut earlier = (*ledger).clone();
    earlier.settings.pop();
    let settings = shuhari_core::settings::Settings::current(&earlier);
    assert_eq!(
        settings.indicator_event_id,
        Some(event_id_of(&data, bad_scheduler))
    );
    assert_eq!(settings.daily_target_minutes, 25.0);
    assert_eq!(
        settings.scheduler_event_id,
        Some(event_id_of(&data, bad_indicator))
    );
    assert_eq!(settings.recall_threshold, 0.7);
    earlier.settings.pop();
    let settings = shuhari_core::settings::Settings::current(&earlier);
    assert_eq!(
        settings.indicator_event_id,
        Some(event_id_of(&data, usable))
    );
    assert_eq!(settings.amount_min_minutes, 5.0);
}
