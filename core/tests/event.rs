//! The persisted event kinds: each round trips through its typed view, keeps fields and vocabulary values it does not know (at the top and in nested objects) as their exact text, and treats only the fields added later as optional. Rules across fields and ranges of values are the writer's to enforce (`event_write_check`); the reader takes whatever has the right types, so a later writer's data always loads.

use ezber_core::event::{
    EventBody, EventDeckHandover, EventModelFit, EventPayload, EventRevealButton, EventReview,
    EventReviewAbandoned, EventReviewCorrection, EventSettings, card_id_anki, card_id_anki_parse,
    event_payload_parse, event_payload_write, event_write_check,
};
use serde_json::{Value, json};

fn scheduler_json() -> Value {
    json!({
        "name": "threshold",
        "recall_threshold": 0.85,
        "reshow_gap_ms": 60000,
        "model_fit_event_id": "m1",
        "decided_ms": 1_800_000_000_000_i64,
        "pick": "review",
        "predicted_recall": 0.8123,
        "rank": 0,
        "candidates": [
            {"card_id": "anki:2", "predicted_recall": 0.8123},
            {"card_id": "anki:1", "predicted_recall": 0.5}
        ],
        "randomised": false,
        "user_override": false,
        "cards_excluded": [{"card_id": "anki:9", "reason": "its history cannot be used"}],
        "anomalies": [
            {"card_id": "anki:1", "kind": "shown-after-now", "time_ms": 5, "now_ms": 4}
        ]
    })
}

fn content_json() -> Value {
    json!({
        "import_event_id": "i1",
        "note_id": 10,
        "note_mod_secs": 11,
        "notetype_id": 12,
        "notetype_mtime_secs": 13,
        "card_ord": 0
    })
}

fn review_json() -> Value {
    json!({
        "card_id": "anki:2",
        "content": content_json(),
        "response_mode": "self-graded",
        "shown_ms": 100,
        "shown_received_ms": 101,
        "reveal_button": "show",
        "reveal_ms": 200,
        "reveal_received_ms": 201,
        "answer_shown_ms": 250,
        "answered_ms": 300,
        "answered_received_ms": 301,
        "grade": 3,
        "focus_lapses": [{"lost_ms": 120, "regained_ms": 130}, {"lost_ms": 290}],
        "scheduler": scheduler_json(),
        "client": {"name": "ezber-cli", "version": "0.1.0"},
        "scripted": true
    })
}

fn review_stuck_json() -> Value {
    let mut json = review_json();
    let object = json.as_object_mut().unwrap();
    for field in ["answered_ms", "answered_received_ms", "grade"] {
        object.remove(field);
    }
    object.insert("reveal_button".to_string(), json!("stuck"));
    object.insert("continued_ms".to_string(), json!(320));
    object.insert("continued_received_ms".to_string(), json!(321));
    // A new card on request, with the new cards it was chosen among.
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.insert("pick".to_string(), json!("new"));
    scheduler.insert("user_override".to_string(), json!(true));
    scheduler.remove("predicted_recall");
    scheduler.remove("rank");
    scheduler.insert("new_available".to_string(), json!(2));
    scheduler.insert(
        "new_next".to_string(),
        json!([{"card_id": "anki:7", "order": 3}, {"card_id": "anki:8", "order": 5}]),
    );
    json
}

fn abandoned_json() -> Value {
    json!({
        "card_id": "anki:2",
        "content": content_json(),
        "shown_ms": 100,
        "shown_received_ms": 101,
        "answer_shown": true,
        "reveal_ms": 200,
        "reveal_received_ms": 201,
        "answer_shown_ms": 250,
        "abandoned_received_ms": 400,
        "focus_lapses": [],
        "scheduler": scheduler_json()
    })
}

fn handover_json() -> Value {
    json!({
        "deck_id": 1_700_000_000_001_i64,
        "deck_name": "a languages::Türkçe",
        "import_event_id": "i1",
        "cards": [
            {"card_id": "anki:1", "suspended": false},
            {"card_id": "anki:2", "suspended": true}
        ]
    })
}

fn settings_json() -> Value {
    json!({"recall_threshold": 0.9, "reshow_gap_ms": 30000})
}

fn model_fit_json() -> Value {
    json!({
        "source": "frozen-file",
        "frozen_sha256": "ab",
        "frozen_path": "/r/frozen.json",
        "frozen_condition": "C4",
        "model": "fsrs-7",
        "gaps": "exact-days",
        "fsrs_revision": "47b8a16fd7c670ba25c5a06dfd46609d8d212046",
        "parameters": [0.0001, 2.1714034, 3.673867],
        "seed": 1,
        "training_targets": 49825,
        "data_cutoff_ms": 1_794_317_514_386_i64,
        "fallback": false
    })
}

fn correction_json() -> Value {
    json!({"review_event_id": "r1", "grade": 1})
}

/// Every kind this version knows, with a full example payload.
fn every_kind() -> Vec<(&'static str, Value)> {
    vec![
        (EventDeckHandover::KIND, handover_json()),
        (EventSettings::KIND, settings_json()),
        (EventModelFit::KIND, model_fit_json()),
        (EventReview::KIND, review_json()),
        (EventReview::KIND, review_stuck_json()),
        (EventReviewCorrection::KIND, correction_json()),
        (EventReviewAbandoned::KIND, abandoned_json()),
    ]
}

/// The typed view's own writing of a parsed payload.
fn rewrite(kind: &str, text: &str) -> String {
    match EventBody::parse(kind, text).unwrap_or_else(|error| panic!("{kind}: {error}")) {
        EventBody::DeckHandover(payload) => event_payload_write(&payload),
        EventBody::Settings(payload) => event_payload_write(&payload),
        EventBody::ModelFit(payload) => event_payload_write(&payload),
        EventBody::Review(payload) => event_payload_write(&payload),
        EventBody::ReviewCorrection(payload) => event_payload_write(&payload),
        EventBody::ReviewAbandoned(payload) => event_payload_write(&payload),
        EventBody::Import(payload) => event_payload_write(&payload),
        EventBody::Unknown { kind, .. } => panic!("{kind} is not a known kind"),
    }
    .unwrap()
}

#[test]
fn every_kind_round_trips_through_its_typed_view() {
    for (kind, json) in every_kind() {
        let written = rewrite(kind, &json.to_string());
        assert_eq!(
            serde_json::from_str::<Value>(&written).unwrap(),
            json,
            "{kind}"
        );
    }
}

/// Adds an unknown field to an object's text, after its known ones.
fn with_unknown(text: &str, field: &str) -> String {
    format!("{},{field}}}", &text[..text.len() - 1])
}

const UNKNOWN: &str =
    r#""later":{"x":[1e400,0.1000000000000000055511151231257827,18446744073709551616]}"#;

#[test]
fn every_kind_keeps_unknown_top_level_fields_as_exact_text() {
    for (kind, json) in every_kind() {
        let text = with_unknown(&json.to_string(), UNKNOWN);
        let written = rewrite(kind, &text);
        assert!(
            written.ends_with(&format!(",{UNKNOWN}}}")),
            "{kind}: {written}"
        );
        assert_eq!(rewrite(kind, &written), written, "{kind}");
    }
}

#[test]
fn nested_objects_keep_unknown_fields_as_exact_text() {
    let mut review = review_json().to_string();
    for (anchor, field) in [
        ("\"card_ord\":0", r#""template_hash":1e400"#),
        ("\"regained_ms\":130", r#""cause":"blur""#),
        (
            "\"predicted_recall\":0.5",
            r#""score":-0.10000000000000000555"#,
        ),
        ("\"now_ms\":4", r#""device":"phone""#),
        ("\"user_override\":false", r#""policy":{"a":[1]}"#),
    ] {
        assert!(review.contains(anchor), "{anchor}");
        review = review.replacen(anchor, &format!("{anchor},{field}"), 1);
    }
    let EventBody::Review(parsed) = EventBody::parse(EventReview::KIND, &review).unwrap() else {
        panic!("a review")
    };
    assert_eq!(parsed.content.extra.get("template_hash"), Some("1e400"));
    assert_eq!(parsed.focus_lapses[0].extra.get("cause"), Some("\"blur\""));
    assert_eq!(
        parsed.scheduler.candidates[1].extra.get("score"),
        Some("-0.10000000000000000555")
    );
    assert_eq!(
        parsed.scheduler.anomalies[0].extra.get("device"),
        Some("\"phone\"")
    );
    assert_eq!(parsed.scheduler.extra.get("policy"), Some("{\"a\":[1]}"));
    assert!(parsed.extra.is_empty());
    let written = event_payload_write(&parsed).unwrap();
    for field in [
        r#""template_hash":1e400"#,
        r#""cause":"blur""#,
        r#""score":-0.10000000000000000555"#,
        r#""device":"phone""#,
        r#""policy":{"a":[1]}"#,
    ] {
        assert!(written.contains(field), "{field} in {written}");
    }
    assert_eq!(
        event_payload_parse::<EventReview>(&written).unwrap(),
        parsed
    );
}

#[test]
fn nested_duplicate_keys_are_refused() {
    let review =
        review_json()
            .to_string()
            .replacen("\"card_ord\":0", "\"card_ord\":0,\"note_id\":3", 1);
    assert!(EventBody::parse(EventReview::KIND, &review).is_err());
}

#[test]
fn every_field_of_the_first_version_is_required_unless_absence_means_something() {
    // Fields that may be absent: their absence carries meaning (a new-card pick has no rank, a stuck press no grade).
    let optional = [
        "regained_ms",
        "client",
        "scripted",
        "new_available",
        "new_next",
        "cards_excluded",
        "continued_ms",
        "continued_received_ms",
        "model",
        "gaps",
        "seed",
        "data_cutoff_ms",
        "predicted_recall",
        "rank",
        "answer_shown_ms",
        "answered_ms",
        "answered_received_ms",
        "grade",
        "shown_ms",
        "shown_received_ms",
        "reveal_ms",
        "reveal_received_ms",
        "frozen_sha256",
        "frozen_path",
        "frozen_condition",
        "training_targets",
        "training_instances",
    ];
    for (kind, json) in every_kind() {
        for field in json.as_object().unwrap().keys() {
            if optional.contains(&field.as_str()) {
                continue;
            }
            let mut without = json.clone();
            without.as_object_mut().unwrap().remove(field);
            assert!(
                EventBody::parse(kind, &without.to_string()).is_err(),
                "{kind} without {field} must be refused"
            );
        }
    }
}

/// Reads `json` as `kind` (which must succeed: the reader enforces only types) and returns the writer's verdict on it.
fn written_ok(kind: &str, json: &Value) -> bool {
    let text = json.to_string();
    let body = EventBody::parse(kind, &text)
        .unwrap_or_else(|error| panic!("{kind} must load whatever its rules say: {error}: {json}"));
    match body {
        EventBody::DeckHandover(payload) => event_write_check(&payload),
        EventBody::Settings(payload) => event_write_check(&payload),
        EventBody::ModelFit(payload) => event_write_check(&payload),
        EventBody::Review(payload) => event_write_check(&payload),
        EventBody::ReviewCorrection(payload) => event_write_check(&payload),
        EventBody::ReviewAbandoned(payload) => event_write_check(&payload),
        EventBody::Import(payload) => event_write_check(&payload),
        EventBody::Unknown { kind, .. } => panic!("{kind} is not a known kind"),
    }
    .is_ok()
}

fn writer_refuses(kind: &str, json: Value) {
    assert!(
        !written_ok(kind, &json),
        "the writer must refuse {kind}: {json}"
    );
}

#[test]
fn the_writer_accepts_every_example() {
    for (kind, json) in every_kind() {
        assert!(written_ok(kind, &json), "{kind}: {json}");
    }
}

#[test]
fn review_rules_are_the_writers_and_the_reader_loads_what_breaks_them() {
    let mut no_grade = review_json();
    no_grade.as_object_mut().unwrap().remove("grade");
    writer_refuses(EventReview::KIND, no_grade);
    let mut stuck_graded = review_stuck_json();
    stuck_graded["grade"] = json!(2);
    writer_refuses(EventReview::KIND, stuck_graded);
    let mut stuck_answered = review_stuck_json();
    stuck_answered["answered_ms"] = json!(5);
    writer_refuses(EventReview::KIND, stuck_answered);
    let mut continued_half = review_stuck_json();
    continued_half
        .as_object_mut()
        .unwrap()
        .remove("continued_ms");
    writer_refuses(EventReview::KIND, continued_half);
    let mut shown_continued = review_json();
    shown_continued["continued_ms"] = json!(5);
    writer_refuses(EventReview::KIND, shown_continued);
    for grade in [0, 5] {
        let mut out_of_range = review_json();
        out_of_range["grade"] = json!(grade);
        writer_refuses(EventReview::KIND, out_of_range);
    }
    let mut bad_card = review_json();
    bad_card["card_id"] = json!("anki:007");
    writer_refuses(EventReview::KIND, bad_card);
    let mut new_with_rank = review_json();
    new_with_rank["scheduler"]["pick"] = json!("new");
    writer_refuses(EventReview::KIND, new_with_rank.clone());
    let object = new_with_rank["scheduler"].as_object_mut().unwrap();
    object.remove("rank");
    object.remove("predicted_recall");
    writer_refuses(EventReview::KIND, new_with_rank.clone());
    let object = new_with_rank["scheduler"].as_object_mut().unwrap();
    object.insert("new_available".to_string(), json!(1));
    object.insert(
        "new_next".to_string(),
        json!([{"card_id": "anki:2", "order": 0}]),
    );
    assert!(written_ok(EventReview::KIND, &new_with_rank));
    let mut randomised = review_json();
    randomised["scheduler"]["randomised"] = json!(true);
    writer_refuses(EventReview::KIND, randomised.clone());
    randomised["scheduler"]["randomisation_probability"] = json!(0.25);
    assert!(written_ok(EventReview::KIND, &randomised));
}

#[test]
fn other_rules_are_the_writers_and_the_reader_loads_what_breaks_them() {
    let mut fit_with_file = model_fit_json();
    fit_with_file["source"] = json!("fit");
    writer_refuses(EventModelFit::KIND, fit_with_file);
    let mut frozen_without_path = model_fit_json();
    frozen_without_path
        .as_object_mut()
        .unwrap()
        .remove("frozen_path");
    writer_refuses(EventModelFit::KIND, frozen_without_path);
    let mut without_model = model_fit_json();
    without_model.as_object_mut().unwrap().remove("model");
    writer_refuses(EventModelFit::KIND, without_model);
    // A settings value out of today's range may be fine for a later version: it loads, and only the writer refuses it.
    for (threshold, gap) in [(1.0, 0), (0.0, 0), (0.5, -1), (0.5, 400 * 86_400_000_i64)] {
        writer_refuses(
            EventSettings::KIND,
            json!({"recall_threshold": threshold, "reshow_gap_ms": gap}),
        );
    }
    writer_refuses(
        EventReviewCorrection::KIND,
        json!({"review_event_id": "r", "grade": 9}),
    );
    let mut twice = handover_json();
    twice["cards"][1]["card_id"] = json!("anki:1");
    writer_refuses(EventDeckHandover::KIND, twice);
    let mut revealed_without_times = abandoned_json();
    revealed_without_times
        .as_object_mut()
        .unwrap()
        .remove("reveal_ms");
    writer_refuses(EventReviewAbandoned::KIND, revealed_without_times);
    let mut never_shown = abandoned_json();
    let object = never_shown.as_object_mut().unwrap();
    for field in [
        "shown_ms",
        "shown_received_ms",
        "reveal_ms",
        "reveal_received_ms",
        "answer_shown_ms",
    ] {
        object.remove(field);
    }
    object.insert("answer_shown".to_string(), json!(false));
    assert!(written_ok(EventReviewAbandoned::KIND, &never_shown));
}

#[test]
fn vocabulary_a_later_version_adds_loads_and_is_written_back_unchanged() {
    let mut review = review_json();
    review["response_mode"] = json!("typed");
    review["reveal_button"] = json!("hint");
    review["scheduler"]["pick"] = json!("probe");
    review["scheduler"]["anomalies"][0]["kind"] = json!("device-clock-skew");
    let mut fit = model_fit_json();
    fit["source"] = json!("remote");
    fit["model"] = json!("fsrs-8");
    fit["gaps"] = json!("anki-days");
    for (kind, json) in [
        (EventReview::KIND, review.clone()),
        (EventModelFit::KIND, fit),
    ] {
        let written = rewrite(kind, &json.to_string());
        assert_eq!(
            serde_json::from_str::<Value>(&written).unwrap(),
            json,
            "{kind}"
        );
        assert!(
            !written_ok(kind, &json),
            "our writer never writes values it does not know: {kind}"
        );
    }
    let EventBody::Review(parsed) =
        EventBody::parse(EventReview::KIND, &review.to_string()).unwrap()
    else {
        panic!("a review")
    };
    assert_eq!(
        parsed.reveal_button,
        EventRevealButton::Other("hint".to_string())
    );
}

#[test]
fn settings_numbers_read_back_as_the_same_f32() {
    let EventBody::Settings(settings) =
        EventBody::parse(EventSettings::KIND, &settings_json().to_string()).unwrap()
    else {
        panic!("settings")
    };
    assert_eq!(settings.recall_threshold, 0.9f32);
    assert_eq!(
        event_payload_write(&settings).unwrap(),
        r#"{"recall_threshold":0.9,"reshow_gap_ms":30000}"#
    );
    // Typed numbers are checked by type only: a gap no version would write still loads.
    assert!(
        EventBody::parse(
            EventSettings::KIND,
            r#"{"recall_threshold":7.5,"reshow_gap_ms":-3}"#
        )
        .is_ok()
    );
}

#[test]
fn anki_card_ids_round_trip_only_in_canonical_form() {
    for id in [0, 1, 1_710_000_000_001, -5, i64::MAX] {
        assert_eq!(card_id_anki_parse(&card_id_anki(id)), Ok(id));
    }
    for text in [
        "1", "anki:", "anki:+1", "anki:01", "anki: 1", "ANKI:1", "anki:1.0",
    ] {
        assert!(card_id_anki_parse(text).is_err(), "{text}");
    }
}
