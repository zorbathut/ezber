//! The persisted event kinds: each round trips through its typed view, keeps fields and vocabulary values it does not know (at the top and in nested objects) as their exact text, and treats only the fields added later as optional. Rules across fields and ranges of values are the writer's to enforce (`event_write_check`); the reader takes whatever has the right types, so a later writer's data always loads.

use serde_json::{Value, json};
use shuhari_core::event::{
    EventBody, EventDeckHandover, EventImport, EventIndicatorLevel, EventIndicatorMinimum,
    EventIndicatorReference, EventModelFit, EventModelFitKept, EventPayload, EventRevealButton,
    EventReview, EventReviewAbandoned, EventReviewCorrection, EventSchedulerGuessable,
    EventSchedulerReason, EventSettings, EventSyncMerged, card_id_anki, card_id_anki_parse,
    event_payload_parse, event_payload_write, event_write_check,
};

fn scheduler_json() -> Value {
    json!({
        "name": "threshold",
        "recall_threshold": 0.85,
        "reshow_gap_ms": 60000,
        "model_fit_event_id": "m1",
        "decided_ms": 1_800_000_000_000_i64,
        "pick": "review",
        "pick_reason": "due",
        "predicted_recall": 0.8123,
        "rank": 0,
        "candidates": [
            {"card_id": "anki:2", "predicted_recall": 0.8123, "reason": "due"},
            {"card_id": "anki:1", "predicted_recall": 0.5, "reason": "due"}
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
        "guessed": false,
        "focus_lapses": [{"lost_ms": 120, "regained_ms": 130}, {"lost_ms": 290}],
        "scheduler": scheduler_json(),
        "client": {"name": "shuhari-cli", "version": "0.1.0"},
        "scripted": true
    })
}

fn review_stuck_json() -> Value {
    let mut json = review_json();
    let object = json.as_object_mut().unwrap();
    for field in ["answered_ms", "answered_received_ms", "grade", "guessed"] {
        object.remove(field);
    }
    object.insert("reveal_button".to_string(), json!("stuck"));
    object.insert("continued_ms".to_string(), json!(320));
    object.insert("continued_received_ms".to_string(), json!(321));
    // A new card on request, with the new cards it was chosen among.
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.insert("pick".to_string(), json!("new"));
    scheduler.insert("pick_reason".to_string(), json!("new"));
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

/// Settings as this version writes them, every field stated.
fn settings_json() -> Value {
    json!({
        "recall_threshold": 0.9, "reshow_gap_ms": 30000, "learning_confirm": "10m",
        "amount_min_minutes": 2.5, "amount_max_minutes": 30.0, "urgent_reference_multiple": 1.5,
        "daily_target_minutes": 20.0, "efficiency_good": 0.9, "efficiency_fair": 0.7, "efficiency_low": 0.4,
        "refit_after_reviews": 500
    })
}

/// Settings as the first version wrote them: the scheduler's two only.
fn settings_first_json() -> Value {
    json!({"recall_threshold": 0.9, "reshow_gap_ms": 30000})
}

/// A review of the paced scheduler: a lapse return picked, every card on offer counted by reason and the first of each listed in offer order, with every one of the scheduler's constants.
fn review_paced_json() -> Value {
    let mut json = review_json();
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.insert("name".to_string(), json!("paced"));
    scheduler.insert("pick_reason".to_string(), json!("lapse-return"));
    scheduler.insert("predicted_recall".to_string(), json!(0.93));
    scheduler.remove("rank");
    scheduler.insert("place".to_string(), json!(0));
    scheduler.insert(
        "candidates".to_string(),
        json!([
            {"card_id": "anki:2", "predicted_recall": 0.93, "reason": "lapse-return"},
            {"card_id": "anki:1", "predicted_recall": 0.5, "reason": "due"},
            {"card_id": "anki:4", "predicted_recall": 0.6, "reason": "due"},
            {"card_id": "anki:7", "reason": "new"}
        ]),
    );
    scheduler.insert(
        "offered_counts".to_string(),
        paced_counts(json!({"lapse-return": 1, "due": 2, "new": 1})),
    );
    scheduler.insert("new_available".to_string(), json!(1));
    scheduler.insert(
        "new_next".to_string(),
        json!([{"card_id": "anki:7", "order": 3}]),
    );
    for (field, value) in [
        ("lapse_return_ms", json!(600_000)),
        ("lapse_return_showings", json!(30)),
        ("learning_reshow_ms", json!(60_000)),
        ("learning_hold_ms", json!(43_200_000)),
        ("ahead_recall_max", json!(0.97)),
        ("due_order", json!("lowest-first")),
        ("intake_study", json!("except-early")),
        ("guessable", json!("first-sight-common-answer")),
        ("intake_cost", intake_cost_json(false)),
    ] {
        scheduler.insert(field.to_string(), value);
    }
    json["guessed"] = json!(true);
    json
}

/// A paced record's intake costs as this version writes them, for a new-card pick (`pick_minutes` stated) or not.
fn intake_cost_json(new_pick: bool) -> Value {
    let mut json = json!({
        "rule": "deck-first-day", "prior_minutes": 0.65, "shrink_cards": 3, "showing_max_seconds": 60,
        "room_minutes": 4.25, "first_day_rest_minutes": 0.75,
        "decks": [{"deck_id": 11, "minutes": 2.5, "runs": 6, "runs_ended": 4}, {"deck_id": 12, "minutes": 0.4, "runs": 300, "runs_ended": 300}],
        "decks_count": 2
    });
    if new_pick {
        json["pick_minutes"] = json!(2.5);
    }
    json
}

/// A paced record's counts as this version writes them: every reason but `ahead`, each 0 unless `counts`, an object by reason, says otherwise.
fn paced_counts(counts: Value) -> Value {
    let mut all = json!({"lapse-return": 0, "learning": 0, "learning-confirm": 0, "learning-followup": 0, "due": 0, "new": 0, "early": 0, "early-guessable": 0, "early-unestimated": 0});
    for (reason, count) in counts.as_object().unwrap() {
        all[reason] = count.clone();
    }
    all
}

/// A paced record of a pick of `card_id` for `reason`, on the user's request or not, at `place`, with `candidates` listed and `counts` on offer (as `paced_counts` takes them).
fn paced_with(
    card_id: &str,
    reason: &str,
    user_override: bool,
    place: u64,
    candidates: Value,
    counts: Value,
) -> Value {
    let mut json = review_paced_json();
    json["card_id"] = json!(card_id);
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.insert("pick_reason".to_string(), json!(reason));
    scheduler.insert(
        "pick".to_string(),
        json!(if reason == "new" { "new" } else { "review" }),
    );
    scheduler.insert("intake_cost".to_string(), intake_cost_json(reason == "new"));
    scheduler.insert("user_override".to_string(), json!(user_override));
    scheduler.insert("place".to_string(), json!(place));
    let pick = candidates
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["card_id"] == json!(card_id))
        .cloned();
    match pick.as_ref().and_then(|pick| pick.get("predicted_recall")) {
        Some(recall) => {
            scheduler.insert("predicted_recall".to_string(), recall.clone());
        }
        None => {
            scheduler.remove("predicted_recall");
        }
    }
    if reason == "due" {
        let rank = candidates
            .as_array()
            .unwrap()
            .iter()
            .position(|candidate| candidate["card_id"] == json!(card_id))
            .unwrap();
        scheduler.insert("rank".to_string(), json!(rank));
    }
    scheduler.insert("candidates".to_string(), candidates);
    if matches!(
        reason,
        "new" | "learning" | "learning-confirm" | "learning-followup"
    ) {
        scheduler.insert("learning_confirm_ms".to_string(), json!(60_000));
    }
    scheduler.insert("offered_counts".to_string(), paced_counts(counts));
    json
}

/// A paced review of a confirmation picked first among returning cards of every reason (a learner, a lapse return, another confirmation), listed together in offer order, then a due card; the card assigned to a minute's confirmation by its draw.
fn review_confirm_json() -> Value {
    let mut json = review_paced_json();
    json["card_id"] = json!("anki:3");
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.insert("pick_reason".to_string(), json!("learning-confirm"));
    scheduler.insert("predicted_recall".to_string(), json!(0.95));
    scheduler.insert(
        "candidates".to_string(),
        json!([
            {"card_id": "anki:3", "predicted_recall": 0.95, "reason": "learning-confirm"},
            {"card_id": "anki:2", "predicted_recall": 0.93, "reason": "lapse-return"},
            {"card_id": "anki:5", "predicted_recall": 0.4, "reason": "learning"},
            {"card_id": "anki:6", "predicted_recall": 0.97, "reason": "learning-confirm"},
            {"card_id": "anki:1", "predicted_recall": 0.5, "reason": "due"}
        ]),
    );
    scheduler.insert(
        "offered_counts".to_string(),
        paced_counts(json!({"lapse-return": 1, "learning": 1, "learning-confirm": 2, "due": 1})),
    );
    scheduler.insert("learning_confirm_ms".to_string(), json!(60_000));
    scheduler.remove("new_available");
    scheduler.remove("new_next");
    scheduler.insert(
        "assignment".to_string(),
        json!({"experiment": "learning-confirm-delay", "arm": "confirm-1m", "probability": 0.5, "draw": 0.3125}),
    );
    // The confirmation, the learner and the lapse return on offer are left unfinished, beside the level.
    let mut indicator = indicator_json("good-time", None);
    indicator["unfinished_cards"] = json!(3);
    indicator["unfinished_minutes"] = json!(0.9);
    scheduler.insert("indicator".to_string(), indicator);
    json
}

/// What the indicator said: the minimum it was read against, every amount, the reference rate, and the card's own rate if given.
fn indicator_json(level: &str, u: Option<f64>) -> Value {
    let mut indicator = json!({
        "level": level,
        "amount_min": "zero",
        "unfinished_cards": 0,
        "unfinished_minutes": 0.0,
        "memory_saving_minutes": 1.25,
        "urgent_minutes": 0.0,
        "new_fit_minutes": 0.65,
        "u_ref": 0.9258,
        "u_ref_kind": "collection-median",
        "cost_day_card_days": 0.375
    });
    if let Some(u) = u {
        indicator["u"] = json!(u);
    }
    indicator
}

/// The indicator's minutes of cards not yet due, which it states when the efficiency was estimated.
const INDICATOR_EARLY_MINUTES: [&str; 4] = [
    "early_good_minutes",
    "early_fair_minutes",
    "early_low_minutes",
    "early_guessable_minutes",
];

/// An indicator as `indicator_json` makes it, with the minutes of cards not yet due.
fn indicator_estimated_json(level: &str, u: Option<f64>) -> Value {
    let mut indicator = indicator_json(level, u);
    for (field, minutes) in INDICATOR_EARLY_MINUTES
        .into_iter()
        .zip([3.0, 4.5, 6.0, 1.5])
    {
        indicator[field] = json!(minutes);
    }
    indicator
}

const TABLE_KEY_SHA256: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The efficiency record of a decision that read a ready table which gave no reference minute: the table's key digest and version alone.
fn efficiency_table_json() -> Value {
    json!({"table_key_sha256": TABLE_KEY_SHA256, "table_version": 1})
}

/// The efficiency record of a decision that estimated efficiency: the table, its reference minute with what and how many states it was taken over, and the picked card's efficiency if given.
fn efficiency_json(card: Option<f64>) -> Value {
    let mut efficiency = efficiency_table_json();
    efficiency["reference"] = json!(0.0625);
    efficiency["reference_kind"] = json!("collection");
    efficiency["reference_states"] = json!(240);
    if let Some(card) = card {
        efficiency["card"] = json!(card);
    }
    efficiency
}

/// Candidates not yet due for `reason`, numbered from `range`: an early one states its efficiency, highest first; a guessable or unestimated one none.
fn not_due_candidates(reason: &str, range: std::ops::Range<usize>) -> Vec<Value> {
    let base = match reason {
        "early" => 2000,
        "early-guessable" => 3000,
        _ => 4000,
    };
    range
        .map(|index| {
            let mut candidate = json!({"card_id": format!("anki:{}", base + index), "predicted_recall": 0.95, "reason": reason});
            if reason == "early" {
                candidate["efficiency"] = json!(0.9 - index as f64 / 1000.0);
            }
            candidate
        })
        .collect()
}

/// A paced review of an early card, the scheduler's own pick with nothing due, among cards not yet due of each tier (the guessable one with an efficiency): the estimate they were ordered by, the card's own efficiency, and what the indicator said.
fn review_early_json() -> Value {
    let mut candidates = not_due_candidates("early", 0..2);
    candidates.extend(not_due_candidates("early-guessable", 0..1));
    candidates.extend(not_due_candidates("early-unestimated", 0..1));
    candidates[2]["efficiency"] = json!(1.25);
    let mut json = paced_with(
        "anki:2000",
        "early",
        false,
        0,
        Value::Array(candidates),
        json!({"early": 2, "early-guessable": 1, "early-unestimated": 1}),
    );
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.remove("new_available");
    scheduler.remove("new_next");
    scheduler.insert("efficiency".to_string(), efficiency_json(Some(0.9)));
    let mut indicator = indicator_estimated_json("take-it-or-leave-it", None);
    indicator["efficiency"] = json!(0.9);
    scheduler.insert("indicator".to_string(), indicator);
    json
}

/// A paced review of a due card, the scheduler's own pick, with what the indicator said and the card's own rate.
fn review_due_json() -> Value {
    let mut json = paced_with(
        "anki:1",
        "due",
        false,
        0,
        json!([{"card_id": "anki:1", "predicted_recall": 0.5, "reason": "due"}]),
        json!({"due": 1}),
    );
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.remove("new_available");
    scheduler.remove("new_next");
    scheduler.insert(
        "indicator".to_string(),
        indicator_json("work-now", Some(2.5)),
    );
    json
}

fn due_candidates(count: usize) -> Vec<Value> {
    (0..count)
        .map(|index| json!({"card_id": format!("anki:{}", 100 + index), "predicted_recall": 0.1 + index as f64 / 1000.0, "reason": "due"}))
        .collect()
}

fn new_candidates(range: std::ops::Range<usize>) -> Vec<Value> {
    range
        .map(|index| json!({"card_id": format!("anki:{}", 500 + index), "reason": "new"}))
        .collect()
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

/// A fit by this version: the best of several seeds, with its loss.
fn model_fit_fitted_json() -> Value {
    json!({
        "source": "fit",
        "model": "fsrs-7",
        "gaps": "exact-days",
        "fsrs_revision": "47b8a16fd7c670ba25c5a06dfd46609d8d212046",
        "parameters": [0.0001, 2.1714034, 3.673867],
        "seed": 3,
        "seeds_tried": [1, 2, 3, 4],
        "loss": 0.524_330_123_456_789,
        "kind": "recall-keeps-falling",
        "replaced": {
            "model_fit_event_id": "m0",
            "loss": 0.5281,
            "kind": "recall-levels-off",
            "margin_same_kind": 0.001,
            "margin_other_kind": 0.003
        },
        "training_targets": 49825,
        "training_instances": 1667,
        "data_cutoff_ms": 1_794_317_514_386_i64,
        "fallback": false
    })
}

/// A refit that kept the model in use.
fn model_fit_kept_json() -> Value {
    json!({
        "model_fit_event_id": "m1",
        "incumbent_loss": 0.5243,
        "incumbent_kind": "recall-levels-off",
        "margin_same_kind": 0.001,
        "margin_other_kind": 0.003,
        "model": "fsrs-7",
        "gaps": "exact-days",
        "fsrs_revision": "47b8a16fd7c670ba25c5a06dfd46609d8d212046",
        "seeds_tried": [1, 2, 3],
        "best_seed": 2,
        "best_loss": 0.5221,
        "best_kind": "recall-keeps-falling",
        "best_parameters": default_parameters_json(),
        "training_targets": 49830,
        "training_instances": 1668,
        "data_cutoff_ms": 1_794_317_600_000_i64
    })
}

/// The default parameters as JSON numbers that read back as the same `f32`s (each the shortest decimal of its `f32`), as the writer writes them.
fn default_parameters_json() -> Value {
    json!(
        shuhari_core::model::MODEL_DEFAULT_PARAMETERS
            .iter()
            .map(|value| value.to_string().parse::<f64>().unwrap())
            .collect::<Vec<f64>>()
    )
}

fn correction_json() -> Value {
    json!({"review_event_id": "r1", "grade": 1})
}

/// A correction of the guess mark alone.
fn correction_mark_json() -> Value {
    json!({"review_event_id": "r1", "guessed": true})
}

fn sync_merged_json() -> Value {
    json!({"mailbox_id": "m1", "mailbox_through": 12})
}

/// An import of a deck package, every field filled.
fn import_deck_json() -> Value {
    json!({
        "source_path": "/a/deck.apkg",
        "source_path_canonical": "/b/deck.apkg",
        "snapshot_sha256": "00",
        "anki_schema_version": 18,
        "rows_revlog": 1, "rows_cards": 2, "rows_notes": 3, "rows_decks": 4, "rows_notetypes": 5, "rows_graves": 6,
        "revlog_new": 0, "revlog_changed": 0, "revlog_vanished": 0, "revlog_reappeared": 0,
        "media_dir": "/b/deck.apkg", "media_dir_present": true, "media_manifest_sha256": "11",
        "media_files": 3, "media_skipped": 0, "media_referenced": 2, "media_stored_new": 1, "media_missing": 0,
        "cards_unsupported": 0, "conflicts_kept": 0, "conflicts_dropped": 0, "handover_cards_left": 0, "handover_decks_missing": 0,
        "deck_import": {
            "package_file_name": "deck.apkg",
            "package_sha256": "22",
            "package_format": 3,
            "base_import_event_id": "e1",
            "remove_missing": false,
            "decks": [{"package_deck_id": 5, "deck_id": 7, "deck_name": "Türkçe::Words", "created": true}],
            "notes_added": 1, "notes_changed": 2, "notes_removed": 0,
            "cards_added": 1, "cards_removed": 0,
            "notetypes_added": 1, "notetypes_changed": 0
        }
    })
}

/// Every kind this version knows, with a full example payload.
fn every_kind() -> Vec<(&'static str, Value)> {
    vec![
        (EventDeckHandover::KIND, handover_json()),
        (EventSettings::KIND, settings_json()),
        (EventReview::KIND, review_paced_json()),
        (EventReview::KIND, review_confirm_json()),
        (EventReview::KIND, review_due_json()),
        (EventReview::KIND, review_early_json()),
        (EventReviewCorrection::KIND, correction_mark_json()),
        (EventModelFit::KIND, model_fit_json()),
        (EventModelFit::KIND, model_fit_fitted_json()),
        (EventModelFitKept::KIND, model_fit_kept_json()),
        (EventReview::KIND, review_json()),
        (EventReview::KIND, review_stuck_json()),
        (EventReviewCorrection::KIND, correction_json()),
        (EventReviewAbandoned::KIND, abandoned_json()),
        (EventSyncMerged::KIND, sync_merged_json()),
        (EventImport::KIND, import_deck_json()),
    ]
}

/// The typed view's own writing of a parsed payload.
fn rewrite(kind: &str, text: &str) -> String {
    match EventBody::parse(kind, text).unwrap_or_else(|error| panic!("{kind}: {error}")) {
        EventBody::DeckHandover(payload) => event_payload_write(&payload),
        EventBody::Settings(payload) => event_payload_write(&payload),
        EventBody::ModelFit(payload) => event_payload_write(&payload),
        EventBody::ModelFitKept(payload) => event_payload_write(&payload),
        EventBody::Review(payload) => event_payload_write(&payload),
        EventBody::ReviewCorrection(payload) => event_payload_write(&payload),
        EventBody::ReviewAbandoned(payload) => event_payload_write(&payload),
        EventBody::SyncMerged(payload) => event_payload_write(&payload),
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

/// A deck import's own part keeps what a later version adds to it and to its decks; an import without it, as every import before deck imports, reads as one with none; and the first import of a store, merged into nothing, has no base.
#[test]
fn a_deck_import_part_round_trips_and_may_be_absent() {
    let text = import_deck_json()
        .to_string()
        .replacen("\"created\":true", "\"created\":true,\"colour\":\"red\"", 1)
        .replacen(
            "\"remove_missing\":false",
            "\"remove_missing\":false,\"renamed\":[1]",
            1,
        );
    let EventBody::Import(parsed) = EventBody::parse(EventImport::KIND, &text).unwrap() else {
        panic!("an import")
    };
    let deck = parsed.deck_import.as_ref().unwrap();
    assert_eq!(deck.extra.get("renamed"), Some("[1]"));
    assert_eq!(deck.decks[0].extra.get("colour"), Some("\"red\""));
    assert_eq!(deck.base_import_event_id.as_deref(), Some("e1"));
    let written = event_payload_write(&parsed).unwrap();
    assert_eq!(
        event_payload_parse::<EventImport>(&written).unwrap(),
        parsed
    );
    let mut plain = import_deck_json();
    plain.as_object_mut().unwrap().remove("deck_import");
    let EventBody::Import(parsed) =
        EventBody::parse(EventImport::KIND, &plain.to_string()).unwrap()
    else {
        panic!("an import")
    };
    assert_eq!(parsed.deck_import, None);
    assert!(parsed.extra.is_empty());
    let mut first = import_deck_json();
    first["deck_import"]
        .as_object_mut()
        .unwrap()
        .remove("base_import_event_id");
    let EventBody::Import(parsed) =
        EventBody::parse(EventImport::KIND, &first.to_string()).unwrap()
    else {
        panic!("an import")
    };
    assert_eq!(parsed.deck_import.unwrap().base_import_event_id, None);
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
        "seeds_tried",
        "loss",
        "kind",
        "replaced",
        "frozen_added_after_analysis",
        "pick_reason",
        "reason",
        "guessed",
        "assignment",
        "lapse_return_ms",
        "lapse_return_showings",
        "learning_reshow_ms",
        "learning_confirm_ms",
        "learning_hold_ms",
        "ahead_recall_max",
        "due_order",
        "amount_min_minutes",
        "amount_max_minutes",
        "urgent_reference_multiple",
        "daily_target_minutes",
        "efficiency_good",
        "efficiency_fair",
        "efficiency_low",
        "learning_confirm",
        "refit_after_reviews",
        "request",
        "kept_reason",
        "chosen",
        // The import's fields added after the first version, absent from every import made before them.
        "media_dir",
        "media_dir_present",
        "media_manifest_sha256",
        "media_files",
        "media_skipped",
        "media_referenced",
        "media_stored_new",
        "media_missing",
        "cards_unsupported",
        "conflicts_kept",
        "conflicts_dropped",
        "handover_cards_left",
        "handover_decks_missing",
        "deck_import",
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

#[test]
fn a_kept_refit_has_no_optional_field() {
    // A kind added after the first version, with nothing a writer of it ever leaves out.
    let json = model_fit_kept_json();
    for field in json.as_object().unwrap().keys() {
        let mut without = json.clone();
        without.as_object_mut().unwrap().remove(field);
        assert!(
            EventBody::parse(EventModelFitKept::KIND, &without.to_string()).is_err(),
            "model-fit-kept without {field} must be refused"
        );
    }
}

#[test]
fn a_fit_without_the_fields_added_later_reads_as_absent_and_writes_back_without_them() {
    let EventBody::ModelFit(old) =
        EventBody::parse(EventModelFit::KIND, &model_fit_json().to_string()).unwrap()
    else {
        panic!("a fit")
    };
    assert_eq!((&old.seeds_tried, old.loss), (&None, None));
    let EventBody::ModelFit(new) =
        EventBody::parse(EventModelFit::KIND, &model_fit_fitted_json().to_string()).unwrap()
    else {
        panic!("a fit")
    };
    assert_eq!(new.seeds_tried, Some(vec![1, 2, 3, 4]));
    assert_eq!(new.loss, Some(0.524_330_123_456_789));
    assert!(
        event_payload_write(&new)
            .unwrap()
            .contains(r#""loss":0.524330123456789"#),
        "the loss reads back as the same f64"
    );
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
        EventBody::ModelFitKept(payload) => event_write_check(&payload),
        EventBody::Review(payload) => event_write_check(&payload),
        EventBody::ReviewCorrection(payload) => event_write_check(&payload),
        EventBody::ReviewAbandoned(payload) => event_write_check(&payload),
        EventBody::SyncMerged(payload) => event_write_check(&payload),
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
    new_with_rank["scheduler"]["pick_reason"] = json!("new");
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
    // This version's fits state the seeds tried and the chosen one's loss; a frozen file may (a research file of format 2 does); the defaults have neither.
    for field in ["seeds_tried", "loss"] {
        let mut fit_without = model_fit_fitted_json();
        fit_without.as_object_mut().unwrap().remove(field);
        writer_refuses(EventModelFit::KIND, fit_without);
    }
    let mut frozen_with_seeds = model_fit_json();
    frozen_with_seeds["seeds_tried"] = json!([1]);
    frozen_with_seeds["loss"] = json!(0.5);
    assert!(written_ok(EventModelFit::KIND, &frozen_with_seeds));
    let mut frozen_seeds_only = model_fit_json();
    frozen_seeds_only["seeds_tried"] = json!([1]);
    writer_refuses(EventModelFit::KIND, frozen_seeds_only);
    for (seeds, loss) in [
        (json!([1, 2, 4]), json!(0.5)),
        (json!([3, 1, 3]), json!(0.5)),
        (json!([]), json!(0.5)),
        (json!([1, 2, 3]), json!(-0.1)),
    ] {
        let mut fit = model_fit_fitted_json();
        fit["seeds_tried"] = seeds;
        fit["loss"] = loss;
        writer_refuses(EventModelFit::KIND, fit);
    }
    let defaults = json!({
        "source": "default", "model": "fsrs-7", "gaps": "exact-days", "fsrs_revision": "x",
        "parameters": [0.5], "fallback": false, "seeds_tried": [1], "loss": 0.5
    });
    writer_refuses(EventModelFit::KIND, defaults);
    // An adoption over a model in use beat it by the margin for the two kinds, and only a fit replaces one by loss.
    for edit in [
        // 0.0019 lower than a model of the other kind is within its margin of 0.003.
        (|fit: &mut Value| fit["replaced"]["loss"] = json!(0.5262)) as fn(&mut Value),
        |fit| {
            fit.as_object_mut().unwrap().remove("kind");
        },
        |fit| fit["replaced"]["margin_other_kind"] = json!(0.0),
        |fit| fit["kind"] = json!("wobbly"),
    ] {
        let mut fit = model_fit_fitted_json();
        edit(&mut fit);
        writer_refuses(EventModelFit::KIND, fit);
    }
    let mut same_kind = model_fit_fitted_json();
    same_kind["replaced"]["kind"] = json!("recall-keeps-falling");
    same_kind["replaced"]["loss"] = json!(0.5262);
    assert!(
        written_ok(EventModelFit::KIND, &same_kind),
        "0.0018 lower beats the same kind's margin"
    );
    let mut frozen_replacing = model_fit_json();
    frozen_replacing["replaced"] = model_fit_fitted_json()["replaced"].clone();
    writer_refuses(EventModelFit::KIND, frozen_replacing);
    // Only a frozen file can have been added after analysis, and then with its reason.
    let mut post_hoc = model_fit_json();
    post_hoc["frozen_added_after_analysis"] = json!("chosen after looking");
    assert!(written_ok(EventModelFit::KIND, &post_hoc));
    post_hoc["frozen_added_after_analysis"] = json!(" ");
    writer_refuses(EventModelFit::KIND, post_hoc);
    let mut fit_post_hoc = model_fit_fitted_json();
    fit_post_hoc["frozen_added_after_analysis"] = json!("chosen after looking");
    writer_refuses(EventModelFit::KIND, fit_post_hoc);
    // A kept refit names a chosen seed it tried, losses that kept the model in use, and parameters this build runs.
    // Of the other kind, 0.0022 lower is within its margin of 0.003; of the same kind it is not within 0.001.
    let mut same_kind = model_fit_kept_json();
    same_kind["best_kind"] = json!("recall-levels-off");
    writer_refuses(EventModelFitKept::KIND, same_kind);
    for edit in [
        (|kept: &mut Value| kept["best_seed"] = json!(7)) as fn(&mut Value),
        |kept| kept["seeds_tried"] = json!([1, 2, 2]),
        |kept| kept["best_loss"] = json!(0.5),
        |kept| kept["incumbent_loss"] = json!(-1.0),
        |kept| kept["margin_same_kind"] = json!(0.0),
        |kept| kept["margin_other_kind"] = json!(-0.003),
        |kept| kept["best_parameters"] = json!([0.5]),
        |kept| kept["model"] = json!("fsrs-8"),
        |kept| kept["best_kind"] = json!("wobbly"),
        |kept| kept["incumbent_kind"] = json!("wobbly"),
    ] {
        let mut kept = model_fit_kept_json();
        edit(&mut kept);
        writer_refuses(EventModelFitKept::KIND, kept);
    }
    // A settings value out of today's range may be fine for a later version: it loads, and only the writer refuses it.
    for (threshold, gap) in [(1.0, 0), (0.0, 0), (0.5, -1), (0.5, 400 * 86_400_000_i64)] {
        let mut settings = settings_json();
        settings["recall_threshold"] = json!(threshold);
        settings["reshow_gap_ms"] = json!(gap);
        writer_refuses(EventSettings::KIND, settings);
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
    review["scheduler"]["pick_reason"] = json!("probe-due");
    review["scheduler"]["candidates"][1]["reason"] = json!("withheld");
    review["scheduler"]["due_order"] = json!("random");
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
    assert_eq!(
        parsed.scheduler.pick_reason,
        Some(EventSchedulerReason::Other("probe-due".to_string()))
    );
    // Each word alone is enough for our writer to refuse.
    for (field, word) in [("pick_reason", "probe-due"), ("due_order", "random")] {
        let mut one = record_for("due", "review", false);
        one["scheduler"][field] = json!(word);
        writer_refuses(EventReview::KIND, one);
    }
    let mut candidate = review_json();
    candidate["scheduler"]["candidates"][1]["reason"] = json!("withheld");
    writer_refuses(EventReview::KIND, candidate);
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
        r#"{"recall_threshold":0.9,"reshow_gap_ms":30000,"learning_confirm":"10m","amount_min_minutes":2.5,"amount_max_minutes":30.0,"urgent_reference_multiple":1.5,"daily_target_minutes":20.0,"efficiency_good":0.9,"efficiency_fair":0.7,"efficiency_low":0.4,"refit_after_reviews":500}"#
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

#[test]
fn events_written_before_the_reasons_marks_and_new_settings_load_with_them_absent() {
    // As the first versions wrote them: no pick reason, candidates without reasons, no guess mark, a correction with a grade, settings of the scheduler only.
    let mut old_review = review_json();
    old_review.as_object_mut().unwrap().remove("guessed");
    let scheduler = old_review["scheduler"].as_object_mut().unwrap();
    scheduler.remove("pick_reason");
    scheduler.insert(
        "candidates".to_string(),
        json!([{"card_id": "anki:2", "predicted_recall": 0.8123}]),
    );
    let EventBody::Review(review) =
        EventBody::parse(EventReview::KIND, &old_review.to_string()).unwrap()
    else {
        panic!("a review")
    };
    assert_eq!(review.guessed, None);
    assert_eq!(review.scheduler.pick_reason, None);
    assert_eq!(review.scheduler.candidates[0].reason, None);
    assert_eq!(review.scheduler.lapse_return_ms, None);
    assert_eq!(review.scheduler.assignment, None);
    assert!(review.extra.is_empty() && review.scheduler.extra.is_empty());
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &old_review.to_string()))
            .unwrap(),
        old_review,
        "it writes back without them"
    );
    let EventBody::ReviewCorrection(correction) =
        EventBody::parse(EventReviewCorrection::KIND, &correction_json().to_string()).unwrap()
    else {
        panic!("a correction")
    };
    assert_eq!((correction.grade, correction.guessed), (Some(1), None));
    let EventBody::Settings(settings) =
        EventBody::parse(EventSettings::KIND, &settings_first_json().to_string()).unwrap()
    else {
        panic!("settings")
    };
    assert_eq!(
        (settings.amount_min_minutes, settings.efficiency_low),
        (None, None)
    );
    assert!(settings.extra.is_empty());
    assert_eq!(settings.learning_confirm, None);
    // This version's writer states why it picked, why each candidate was on offer, the guess mark and every setting.
    writer_refuses(EventReview::KIND, old_review);
    let mut no_candidate_reason = review_json();
    no_candidate_reason["scheduler"]["candidates"][1]
        .as_object_mut()
        .unwrap()
        .remove("reason");
    writer_refuses(EventReview::KIND, no_candidate_reason);
    let mut unmarked = review_json();
    unmarked.as_object_mut().unwrap().remove("guessed");
    writer_refuses(EventReview::KIND, unmarked);
    writer_refuses(EventSettings::KIND, settings_first_json());
    for field in [
        "learning_confirm",
        "amount_min_minutes",
        "amount_max_minutes",
        "urgent_reference_multiple",
        "daily_target_minutes",
        "efficiency_good",
        "efficiency_fair",
        "efficiency_low",
        "refit_after_reviews",
    ] {
        let mut partial = settings_json();
        partial.as_object_mut().unwrap().remove(field);
        writer_refuses(EventSettings::KIND, partial);
    }
}

/// A scheduler record picking for `reason`, of `pick` kind, on the user's request or not, shaped as the rules want it for a pick of that kind and reason (so only the combination itself can be refused).
fn record_for(reason: &str, pick: &str, user_override: bool) -> Value {
    let mut review = review_json();
    let scheduler = review["scheduler"].as_object_mut().unwrap();
    scheduler.insert("pick".to_string(), json!(pick));
    scheduler.insert("pick_reason".to_string(), json!(reason));
    scheduler.insert("user_override".to_string(), json!(user_override));
    if pick == "new" {
        scheduler.remove("predicted_recall");
        scheduler.remove("rank");
        scheduler.insert("new_available".to_string(), json!(1));
        scheduler.insert(
            "new_next".to_string(),
            json!([{"card_id": "anki:2", "order": 0}]),
        );
    } else if reason != "due" {
        scheduler.remove("rank");
    }
    if reason == "early" {
        scheduler.insert("efficiency".to_string(), efficiency_json(Some(0.5)));
    }
    review
}

#[test]
fn the_pick_reason_agrees_with_the_pick_and_the_override() {
    let reasons = [
        "due",
        "lapse-return",
        "learning",
        "learning-confirm",
        "learning-followup",
        "new",
        "early",
        "early-guessable",
        "early-unestimated",
        "ahead",
    ];
    for reason in reasons {
        for pick in ["review", "new"] {
            for user_override in [false, true] {
                // A new card is new, on request or not; a card ahead of time this version never picks; the rest, cards not yet due included, are the scheduler's own picks of cards with a history.
                let allowed = match reason {
                    "new" => pick == "new",
                    "ahead" => false,
                    _ => pick == "review" && !user_override,
                };
                assert_eq!(
                    written_ok(EventReview::KIND, &record_for(reason, pick, user_override)),
                    allowed,
                    "{reason} × {pick} × override {user_override}"
                );
            }
        }
    }
}

#[test]
fn only_a_due_pick_is_ranked_by_recall_and_every_review_pick_has_a_prediction() {
    for reason in [
        "lapse-return",
        "learning",
        "learning-confirm",
        "learning-followup",
        "early",
        "early-guessable",
        "early-unestimated",
    ] {
        let mut ranked = record_for(reason, "review", false);
        ranked["scheduler"]["rank"] = json!(0);
        writer_refuses(EventReview::KIND, ranked);
        let mut unpredicted = record_for(reason, "review", false);
        unpredicted["scheduler"]
            .as_object_mut()
            .unwrap()
            .remove("predicted_recall");
        writer_refuses(EventReview::KIND, unpredicted);
    }
    let mut unranked = record_for("due", "review", false);
    unranked["scheduler"]
        .as_object_mut()
        .unwrap()
        .remove("rank");
    writer_refuses(EventReview::KIND, unranked);
    // The rank names a candidate, and a due one.
    let mut out_of_range = record_for("due", "review", false);
    out_of_range["scheduler"]["rank"] = json!(2);
    writer_refuses(EventReview::KIND, out_of_range);
    let mut ranked_other = record_for("due", "review", false);
    ranked_other["scheduler"]["candidates"][0]["reason"] = json!("lapse-return");
    writer_refuses(EventReview::KIND, ranked_other);
    // The ranked candidate is the card reviewed, with the recall the pick records.
    let mut second = record_for("due", "review", false);
    second["scheduler"]["rank"] = json!(1);
    writer_refuses(EventReview::KIND, second.clone());
    second["card_id"] = json!("anki:1");
    second["scheduler"]["predicted_recall"] = json!(0.5);
    assert!(written_ok(EventReview::KIND, &second));
    let mut other_recall = record_for("due", "review", false);
    other_recall["scheduler"]["predicted_recall"] = json!(0.8);
    writer_refuses(EventReview::KIND, other_recall);
    let mut abandoned = abandoned_json();
    abandoned["card_id"] = json!("anki:1");
    writer_refuses(EventReviewAbandoned::KIND, abandoned);
}

#[test]
fn the_candidates_can_list_every_card_on_offer_new_ones_without_a_prediction() {
    let mut new_candidate = review_json();
    new_candidate["scheduler"]["candidates"]
        .as_array_mut()
        .unwrap()
        .push(json!({"card_id": "anki:7", "reason": "new"}));
    assert!(written_ok(EventReview::KIND, &new_candidate));
    // A new card has no prediction; every other candidate has one.
    let mut predicted_new = new_candidate.clone();
    predicted_new["scheduler"]["candidates"][2]["predicted_recall"] = json!(0.3);
    writer_refuses(EventReview::KIND, predicted_new);
    let mut unpredicted = review_json();
    unpredicted["scheduler"]["candidates"][1]
        .as_object_mut()
        .unwrap()
        .remove("predicted_recall");
    writer_refuses(EventReview::KIND, unpredicted.clone());
    // The reader takes a candidate without a prediction whatever its reason.
    assert!(EventBody::parse(EventReview::KIND, &unpredicted.to_string()).is_ok());
    // A review pick may list the new cards on offer too.
    let mut with_new_list = review_json();
    with_new_list["scheduler"]["new_available"] = json!(1);
    with_new_list["scheduler"]["new_next"] = json!([{"card_id": "anki:7", "order": 3}]);
    assert!(written_ok(EventReview::KIND, &with_new_list));
}

#[test]
fn an_assignment_states_its_experiment_arm_probability_and_draw_in_range() {
    for field in ["experiment", "arm", "probability", "draw"] {
        let mut partial = review_confirm_json();
        partial["scheduler"]["assignment"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(EventBody::parse(EventReview::KIND, &partial.to_string()).is_ok());
        writer_refuses(EventReview::KIND, partial);
    }
    for (field, value, allowed) in [
        ("probability", json!(0.5), true),
        ("probability", json!(1.0), false),
        ("probability", json!(0.0), false),
        ("probability", json!(1.5), false),
        ("draw", json!(0.0), true),
        ("draw", json!(0.4999), true),
        ("draw", json!(0.5), false),
        ("draw", json!(1.0), false),
        ("draw", json!(-0.1), false),
        ("experiment", json!("hint-timing"), false),
        ("arm", json!("confirm-3m"), false),
        ("arm", json!("confirm-10m"), false),
    ] {
        let mut review = review_confirm_json();
        review["scheduler"]["assignment"][field] = value;
        assert_eq!(
            written_ok(EventReview::KIND, &review),
            allowed,
            "{field}: {review}"
        );
    }
    // Words a later version adds, and fields it adds to the assignment, are kept.
    let mut later = review_confirm_json();
    later["scheduler"]["assignment"]["experiment"] = json!("hint-timing");
    later["scheduler"]["assignment"]["arm"] = json!("hint-late");
    later["scheduler"]["assignment"]["stratum"] = json!("deck-3");
    let text = later.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        later
    );
}

#[test]
fn the_paced_constants_are_in_range() {
    for (field, value) in [
        ("lapse_return_ms", json!(-1)),
        ("lapse_return_showings", json!(0)),
        ("learning_reshow_ms", json!(-1)),
        ("learning_confirm_ms", json!(-60_000)),
        ("learning_hold_ms", json!(-1)),
        ("ahead_recall_max", json!(0.0)),
        ("ahead_recall_max", json!(1.5)),
    ] {
        let mut review = review_paced_json();
        review["scheduler"][field] = value;
        writer_refuses(EventReview::KIND, review);
    }
    let mut zero = review_paced_json();
    zero["scheduler"]["learning_reshow_ms"] = json!(0);
    zero["scheduler"]["ahead_recall_max"] = json!(1.0);
    assert!(written_ok(EventReview::KIND, &zero));
}

#[test]
fn a_guess_marks_a_grade_of_any_value_and_never_a_stuck_press() {
    for grade in 1..=4 {
        let mut review = review_json();
        review["grade"] = json!(grade);
        review["guessed"] = json!(true);
        assert!(written_ok(EventReview::KIND, &review), "grade {grade}");
    }
    for guessed in [true, false] {
        let mut stuck = review_stuck_json();
        stuck["guessed"] = json!(guessed);
        writer_refuses(EventReview::KIND, stuck);
    }
    // A correction changes the grade, the mark or both, and not nothing.
    for correction in [
        json!({"review_event_id": "r", "guessed": false}),
        json!({"review_event_id": "r", "grade": 3, "guessed": true}),
    ] {
        assert!(
            written_ok(EventReviewCorrection::KIND, &correction),
            "{correction}"
        );
    }
    writer_refuses(EventReviewCorrection::KIND, json!({"review_event_id": "r"}));
    writer_refuses(
        EventReviewCorrection::KIND,
        json!({"review_event_id": "r", "grade": 0, "guessed": true}),
    );
}

#[test]
fn settings_out_of_range_load_and_only_the_writer_refuses_them() {
    for (field, value) in [
        ("amount_min_minutes", json!(0.0)),
        ("amount_min_minutes", json!(31.0)),
        ("amount_max_minutes", json!(-1.0)),
        ("amount_max_minutes", json!(1.0)),
        ("urgent_reference_multiple", json!(0.0)),
        ("daily_target_minutes", json!(0.5)),
        ("daily_target_minutes", json!(-1.0)),
        ("efficiency_good", json!(0.7)),
        ("efficiency_fair", json!(0.95)),
        ("efficiency_low", json!(0.0)),
        ("efficiency_low", json!(0.8)),
    ] {
        let mut settings = settings_json();
        settings[field] = value;
        writer_refuses(EventSettings::KIND, settings);
    }
    for field in [
        "amount_min_minutes",
        "amount_max_minutes",
        "daily_target_minutes",
    ] {
        let mut settings = settings_json();
        settings["amount_max_minutes"] = json!(1_440.0);
        settings[field] = json!(1_440.0);
        assert!(
            written_ok(EventSettings::KIND, &settings),
            "{field} at a day"
        );
        settings[field] = json!(1_441.0);
        writer_refuses(EventSettings::KIND, settings);
    }
    // No target at all: no new cards by themselves. And exactly one first day's worth.
    for target in [0.0, 0.65] {
        let mut settings = settings_json();
        settings["daily_target_minutes"] = json!(target);
        assert!(written_ok(EventSettings::KIND, &settings), "{target}");
    }
    let mut equal = settings_json();
    equal["amount_min_minutes"] = json!(30.0);
    assert!(
        written_ok(EventSettings::KIND, &equal),
        "the minimum may equal the maximum"
    );
}

#[test]
fn a_paced_record_counts_every_card_on_offer_and_lists_the_first_of_each_tier() {
    use shuhari_core::event::{EVENT_CANDIDATES_TIER_MAX, EVENT_NEW_NEXT_MAX};
    assert_eq!((EVENT_CANDIDATES_TIER_MAX, EVENT_NEW_NEXT_MAX), (10, 10));
    // 15 due cards on offer: the first 10 listed, the pick first. An 11th could only be the pick appended after them, and a pick of the scheduler's own is the first.
    let due = |listed: usize, count: u64| {
        paced_with(
            "anki:100",
            "due",
            false,
            0,
            Value::Array(due_candidates(listed)),
            json!({"due": count}),
        )
    };
    assert!(written_ok(EventReview::KIND, &due(10, 15)));
    assert!(written_ok(EventReview::KIND, &due(3, 3)));
    for (listed, count) in [(9, 15), (11, 15), (15, 15), (2, 3), (3, 2)] {
        writer_refuses(EventReview::KIND, due(listed, count));
    }
    // A new card asked for with 2 due and 12 new on offer: the due ones, then the first 10 new; the pick is the first new one, at place 2.
    let mut listed = due_candidates(2);
    listed.extend(new_candidates(0..10));
    let new_pick = |card_id: &str, place: u64, listed: Vec<Value>| {
        let mut json = paced_with(
            card_id,
            "new",
            true,
            place,
            Value::Array(listed),
            json!({"due": 2, "new": 12}),
        );
        json["scheduler"]["new_available"] = json!(12);
        json
    };
    assert!(written_ok(
        EventReview::KIND,
        &new_pick("anki:500", 2, listed.clone())
    ));
    writer_refuses(EventReview::KIND, new_pick("anki:500", 3, listed.clone()));
    writer_refuses(EventReview::KIND, new_pick("anki:501", 2, listed.clone()));
    // A pick beyond its tier's first 10 is listed after them, as an 11th, at its true place; an 11th that is not the pick, or a pick among the first 10 with an 11th, is refused.
    let mut appended = listed.clone();
    appended.extend(new_candidates(11..12));
    assert!(written_ok(
        EventReview::KIND,
        &new_pick("anki:511", 13, appended.clone())
    ));
    writer_refuses(
        EventReview::KIND,
        new_pick("anki:511", 14, appended.clone()),
    );
    writer_refuses(EventReview::KIND, new_pick("anki:500", 2, appended));
    let mut eleven = due_candidates(2);
    eleven.extend(new_candidates(0..11));
    writer_refuses(EventReview::KIND, new_pick("anki:500", 2, eleven));
    // 15 cards on offer in each tier not yet due, the pick the first early one: the first 10 of each tier listed, each tier capped on its own.
    let not_due = |listed: [usize; 3]| {
        let mut candidates = Vec::new();
        for (reason, listed) in ["early", "early-guessable", "early-unestimated"]
            .into_iter()
            .zip(listed)
        {
            candidates.extend(not_due_candidates(reason, 0..listed));
        }
        let mut json = paced_with(
            "anki:2000",
            "early",
            false,
            0,
            Value::Array(candidates),
            json!({"early": 15, "early-guessable": 15, "early-unestimated": 15}),
        );
        json["scheduler"]["efficiency"] = efficiency_json(Some(0.9));
        json
    };
    assert!(written_ok(EventReview::KIND, &not_due([10, 10, 10])));
    for tier in 0..3 {
        for count in [9, 11] {
            let mut listed = [10; 3];
            listed[tier] = count;
            writer_refuses(EventReview::KIND, not_due(listed));
        }
    }
    // A guessable or unestimated card is picked first when nothing before its tier is on offer, and its tier lists its first 10 too. It is the scheduler's own pick, never the user's request.
    for reason in ["early-guessable", "early-unestimated"] {
        let alone = |listed: usize| {
            let mut counts = json!({});
            counts[reason] = json!(15);
            let candidates = not_due_candidates(reason, 0..listed);
            let card_id = candidates[0]["card_id"].as_str().unwrap().to_string();
            let mut json = paced_with(&card_id, reason, false, 0, Value::Array(candidates), counts);
            if reason == "early-guessable" {
                json["scheduler"]["efficiency"] = efficiency_json(None);
            }
            json
        };
        assert!(written_ok(EventReview::KIND, &alone(10)), "{reason}");
        for listed in [9, 11] {
            writer_refuses(EventReview::KIND, alone(listed));
        }
        let mut asked = alone(10);
        asked["scheduler"]["user_override"] = json!(true);
        writer_refuses(EventReview::KIND, asked);
    }
    assert!(written_ok(EventReview::KIND, &review_paced_json()));
}

#[test]
fn a_card_ahead_of_time_loads_from_an_earlier_version_and_this_version_neither_picks_nor_counts_one()
 {
    use shuhari_core::event::EVENT_PACED_REASONS;
    // As an earlier version wrote a pick of a card ahead of time on the user's request: 40 counted ahead, the first 10 listed, early cards counted and no count of the tiers not yet due that came after.
    let ahead: Vec<Value> = (0..10)
        .map(|index| json!({"card_id": format!("anki:{}", 700 + index), "predicted_recall": 0.9, "reason": "ahead"}))
        .collect();
    let mut earlier = paced_with("anki:700", "ahead", true, 0, Value::Array(ahead), json!({}));
    let counts = earlier["scheduler"]["offered_counts"]
        .as_object_mut()
        .unwrap();
    for reason in ["early-guessable", "early-unestimated"] {
        counts.remove(reason);
    }
    counts.insert("ahead".to_string(), json!(40));
    let text = earlier.to_string();
    let EventBody::Review(review) = EventBody::parse(EventReview::KIND, &text).unwrap() else {
        panic!("a review")
    };
    assert_eq!(
        review.scheduler.pick_reason,
        Some(EventSchedulerReason::Ahead)
    );
    let counts = review.scheduler.offered_counts.unwrap();
    let read: Vec<u64> = EVENT_PACED_REASONS
        .iter()
        .map(|reason| counts.count(reason).unwrap())
        .collect();
    assert_eq!(read, [0, 0, 0, 0, 0, 0, 0, 0, 0, 40]);
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        earlier
    );
    // This version's writer refuses it; and with every count this version states, still, asked for or not. The pick alone is refused in `the_pick_reason_agrees_with_the_pick_and_the_override`.
    writer_refuses(EventReview::KIND, earlier.clone());
    for reason in ["early-guessable", "early-unestimated"] {
        earlier["scheduler"]["offered_counts"][reason] = json!(0);
    }
    for user_override in [true, false] {
        earlier["scheduler"]["user_override"] = json!(user_override);
        writer_refuses(EventReview::KIND, earlier.clone());
    }
    // A count of cards ahead of time, 0 included, in a record otherwise as this version writes it.
    let mut counted = review_paced_json();
    counted["scheduler"]["offered_counts"]["ahead"] = json!(0);
    writer_refuses(EventReview::KIND, counted);
}

#[test]
fn a_paced_record_refuses_what_the_paced_scheduler_never_writes() {
    type Edit = fn(&mut Value);
    let refused: Vec<(&str, Edit)> = vec![
        ("pick not listed", |json| json["card_id"] = json!("anki:9")),
        ("pick listed with another recall", |json| {
            json["scheduler"]["predicted_recall"] = json!(0.9)
        }),
        ("pick listed with another reason", |json| {
            json["scheduler"]["candidates"][0]["reason"] = json!("due");
            json["scheduler"]["offered_counts"]["lapse-return"] = json!(0);
            json["scheduler"]["offered_counts"]["due"] = json!(3);
        }),
        ("out of priority order", |json| {
            let candidates = json["scheduler"]["candidates"].as_array_mut().unwrap();
            candidates.swap(2, 3);
        }),
        ("due cards not lowest recall first", |json| {
            let candidates = json["scheduler"]["candidates"].as_array_mut().unwrap();
            candidates.swap(1, 2);
        }),
        ("not the first on offer", |json| {
            json["scheduler"]["place"] = json!(1)
        }),
        ("no place", |json| {
            json["scheduler"].as_object_mut().unwrap().remove("place");
        }),
        ("no counts", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("offered_counts");
        }),
        ("a count missing", |json| {
            json["scheduler"]["offered_counts"]
                .as_object_mut()
                .unwrap()
                .remove("due");
        }),
        ("no count of cards not yet due", |json| {
            json["scheduler"]["offered_counts"]
                .as_object_mut()
                .unwrap()
                .remove("early-unestimated");
        }),
        ("a count of cards ahead of time", |json| {
            json["scheduler"]["offered_counts"]["ahead"] = json!(0);
        }),
        ("a learner listed that the counts do not have", |json| {
            json["scheduler"]["candidates"]
                .as_array_mut()
                .unwrap()
                .insert(
                    1,
                    json!({"card_id": "anki:7", "predicted_recall": 0.9, "reason": "learning"}),
                );
        }),
        ("a reason the paced scheduler does not count", |json| {
            json["scheduler"]["candidates"][3] =
                json!({"card_id": "anki:7", "predicted_recall": 0.9, "reason": "probe"});
        }),
        ("no learning count", |json| {
            json["scheduler"]["offered_counts"]
                .as_object_mut()
                .unwrap()
                .remove("learning-confirm");
        }),
        ("no learning re-show", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("learning_reshow_ms");
        }),
        (
            "a confirmation delay on a lapse return, which has none of its own",
            |json| json["scheduler"]["learning_confirm_ms"] = json!(60_000),
        ),
        ("no learning hold", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("learning_hold_ms");
        }),
        ("an assignment on a lapse return", |json| {
            json["scheduler"]["assignment"] = json!({"experiment": "learning-confirm-delay", "arm": "confirm-1m", "probability": 0.5, "draw": 0.3125});
        }),
        ("no due order", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("due_order");
        }),
        ("highest first", |json| {
            json["scheduler"]["due_order"] = json!("highest-first")
        }),
        ("no intake study", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("intake_study");
        }),
        ("an intake study of a later version", |json| {
            json["scheduler"]["intake_study"] = json!("except-weekends")
        }),
        ("no guessable rule", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("guessable");
        }),
        ("a guessable rule of a later version", |json| {
            json["scheduler"]["guessable"] = json!("first-sight-same-note")
        }),
        ("no lapse-return spacing", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("lapse_return_ms");
        }),
        ("no lapse-return showings", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("lapse_return_showings");
        }),
        ("no ahead limit", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("ahead_recall_max");
        }),
    ];
    for (what, edit) in refused {
        let mut json = review_paced_json();
        edit(&mut json);
        assert!(
            EventBody::parse(EventReview::KIND, &json.to_string()).is_ok(),
            "{what}: the reader loads it"
        );
        assert!(!written_ok(EventReview::KIND, &json), "{what}: {json}");
        let mut abandoned = abandoned_json();
        abandoned["card_id"] = json["card_id"].clone();
        abandoned["scheduler"] = json["scheduler"].clone();
        assert!(
            !written_ok(EventReviewAbandoned::KIND, &abandoned),
            "{what}, abandoned"
        );
    }
    let mut abandoned = abandoned_json();
    abandoned["scheduler"] = review_paced_json()["scheduler"].clone();
    assert!(written_ok(EventReviewAbandoned::KIND, &abandoned));
}

#[test]
fn records_written_before_the_counts_load_without_them() {
    let EventBody::Review(review) =
        EventBody::parse(EventReview::KIND, &review_json().to_string()).unwrap()
    else {
        panic!("a review")
    };
    assert_eq!(
        (review.scheduler.offered_counts, review.scheduler.place),
        (None, None)
    );
    // Records written before learners were counted load without their counts.
    let mut before_learners = review_paced_json();
    for reason in ["learning", "learning-confirm"] {
        before_learners["scheduler"]["offered_counts"]
            .as_object_mut()
            .unwrap()
            .remove(reason);
    }
    let EventBody::Review(review) =
        EventBody::parse(EventReview::KIND, &before_learners.to_string()).unwrap()
    else {
        panic!("a review")
    };
    let counts = review.scheduler.offered_counts.unwrap();
    assert_eq!(
        (counts.learning, counts.learning_confirm, counts.due),
        (None, None, Some(2))
    );
    // A count a later version adds is kept.
    let mut later = review_paced_json();
    later["scheduler"]["offered_counts"]["probe"] = json!(4);
    let text = later.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        later
    );
}

#[test]
fn returning_cards_of_every_reason_are_listed_together_and_each_counted() {
    assert!(written_ok(EventReview::KIND, &review_confirm_json()));
    let mut abandoned = abandoned_json();
    abandoned["card_id"] = json!("anki:3");
    abandoned["scheduler"] = review_confirm_json()["scheduler"].clone();
    assert!(written_ok(EventReviewAbandoned::KIND, &abandoned));
    // A learner picked first, with the assignment of its own draw; the confirmation delay is the card's.
    let mut learner = review_confirm_json();
    learner["card_id"] = json!("anki:5");
    learner["scheduler"]["pick_reason"] = json!("learning");
    learner["scheduler"]["predicted_recall"] = json!(0.4);
    learner["scheduler"]["learning_confirm_ms"] = json!(600_000);
    learner["scheduler"]["assignment"]["arm"] = json!("confirm-10m");
    learner["scheduler"]["assignment"]["draw"] = json!(0.75);
    let candidates = learner["scheduler"]["candidates"].as_array_mut().unwrap();
    let pick = candidates.remove(2);
    candidates.insert(0, pick);
    assert!(written_ok(EventReview::KIND, &learner));
    // A follow-up picked first, with the card's assignment: the experiment's outcome.
    let mut follow_up = review_confirm_json();
    follow_up["scheduler"]["pick_reason"] = json!("learning-followup");
    follow_up["scheduler"]["candidates"][0]["reason"] = json!("learning-followup");
    follow_up["scheduler"]["offered_counts"]["learning-confirm"] = json!(1);
    follow_up["scheduler"]["offered_counts"]["learning-followup"] = json!(1);
    assert!(written_ok(EventReview::KIND, &follow_up));
    // With the delay fixed by the setting, no assignment.
    let mut fixed = learner.clone();
    fixed["scheduler"]
        .as_object_mut()
        .unwrap()
        .remove("assignment");
    assert!(written_ok(EventReview::KIND, &fixed));
    type Edit = fn(&mut Value);
    let refused: Vec<(&str, Edit)> = vec![
        ("the pick not first on offer", |json| {
            let candidates = json["scheduler"]["candidates"].as_array_mut().unwrap();
            candidates.swap(0, 1);
        }),
        ("a due card among the returning ones", |json| {
            let candidates = json["scheduler"]["candidates"].as_array_mut().unwrap();
            candidates.swap(3, 4);
        }),
        ("a returning card left out", |json| {
            json["scheduler"]["candidates"]
                .as_array_mut()
                .unwrap()
                .remove(3);
        }),
        ("a count that leaves one out", |json| {
            json["scheduler"]["offered_counts"]["learning-confirm"] = json!(3);
        }),
        ("a confirmation pick of the user's request", |json| {
            json["scheduler"]["user_override"] = json!(true);
        }),
        ("a confirmation pick ranked by recall", |json| {
            json["scheduler"]["rank"] = json!(0);
        }),
        ("no confirmation delay on a confirmation pick", |json| {
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("learning_confirm_ms");
        }),
        ("a confirmation delay that is no arm's", |json| {
            json["scheduler"]["learning_confirm_ms"] = json!(120_000);
            json["scheduler"]
                .as_object_mut()
                .unwrap()
                .remove("assignment");
        }),
        ("no follow-up count", |json| {
            json["scheduler"]["offered_counts"]
                .as_object_mut()
                .unwrap()
                .remove("learning-followup");
        }),
    ];
    for (what, edit) in refused {
        let mut json = review_confirm_json();
        edit(&mut json);
        assert!(
            EventBody::parse(EventReview::KIND, &json.to_string()).is_ok(),
            "{what}: the reader loads it"
        );
        writer_refuses(EventReview::KIND, json);
    }
    // 15 returning cards of every reason on offer: the first 10 in offer order are listed, whatever their reasons, as for any other tier.
    let reasons = [
        "lapse-return",
        "learning",
        "learning-confirm",
        "learning-followup",
    ];
    let returning: Vec<Value> = (0..15)
        .map(|index| json!({"card_id": format!("anki:{}", 1000 + index), "predicted_recall": 0.9, "reason": reasons[index % 4]}))
        .collect();
    let first = |listed: usize| {
        paced_with(
            "anki:1000",
            "lapse-return",
            false,
            0,
            Value::Array(returning[..listed].to_vec()),
            json!({"lapse-return": 4, "learning": 4, "learning-confirm": 4, "learning-followup": 3}),
        )
    };
    assert!(written_ok(EventReview::KIND, &first(10)));
    for listed in [9, 11, 15] {
        writer_refuses(EventReview::KIND, first(listed));
    }
}

#[test]
fn a_new_card_pick_records_the_assignment_its_first_showing_fixes() {
    let mut json = review_stuck_json();
    let scheduler = json["scheduler"].as_object_mut().unwrap();
    scheduler.insert("name".to_string(), json!("paced"));
    scheduler.insert("place".to_string(), json!(0));
    scheduler.insert(
        "candidates".to_string(),
        json!([{"card_id": "anki:7", "reason": "new"}, {"card_id": "anki:8", "reason": "new"}]),
    );
    scheduler.insert(
        "offered_counts".to_string(),
        paced_counts(json!({"new": 2})),
    );
    for (field, value) in [
        ("lapse_return_ms", json!(600_000)),
        ("lapse_return_showings", json!(30)),
        ("learning_reshow_ms", json!(60_000)),
        ("learning_confirm_ms", json!(600_000)),
        ("learning_hold_ms", json!(43_200_000)),
        ("ahead_recall_max", json!(0.97)),
        ("due_order", json!("lowest-first")),
        ("intake_study", json!("except-early")),
        ("guessable", json!("first-sight-common-answer")),
        ("intake_cost", intake_cost_json(true)),
    ] {
        scheduler.insert(field.to_string(), value);
    }
    scheduler.insert(
        "assignment".to_string(),
        json!({"experiment": "learning-confirm-delay", "arm": "confirm-10m", "probability": 0.5, "draw": 0.875}),
    );
    json["card_id"] = json!("anki:7");
    assert!(written_ok(EventReview::KIND, &json));
    // The record's delay is the card's arm.
    json["scheduler"]["learning_confirm_ms"] = json!(60_000);
    writer_refuses(EventReview::KIND, json);
}

#[test]
fn the_confirmation_setting_is_one_of_three_words_absent_meaning_randomised() {
    use shuhari_core::event::EventLearningConfirm;
    assert_eq!(EventLearningConfirm::WORDS, ["randomised", "1m", "10m"]);
    for word in EventLearningConfirm::WORDS {
        let mut settings = settings_json();
        settings["learning_confirm"] = json!(word);
        assert!(written_ok(EventSettings::KIND, &settings), "{word}");
    }
    // A word a later version adds loads and is kept; this version's writer never writes it.
    let mut later = settings_json();
    later["learning_confirm"] = json!("5m");
    let text = later.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventSettings::KIND, &text)).unwrap(),
        later
    );
    writer_refuses(EventSettings::KIND, later);
}

#[test]
fn counts_of_learners_and_cards_not_yet_due_absent_from_a_record_written_before_them_are_zero() {
    use shuhari_core::event::EVENT_PACED_REASONS;
    let absent = [
        "learning",
        "learning-confirm",
        "learning-followup",
        "early",
        "early-guessable",
        "early-unestimated",
    ];
    for reason in absent {
        let mut one = review_paced_json();
        one["scheduler"]["offered_counts"]
            .as_object_mut()
            .unwrap()
            .remove(reason);
        writer_refuses(EventReview::KIND, one);
    }
    let mut before = review_paced_json();
    for reason in absent {
        before["scheduler"]["offered_counts"]
            .as_object_mut()
            .unwrap()
            .remove(reason);
    }
    let EventBody::Review(review) =
        EventBody::parse(EventReview::KIND, &before.to_string()).unwrap()
    else {
        panic!("a review")
    };
    let counts = review.scheduler.offered_counts.unwrap();
    let read: Vec<u64> = EVENT_PACED_REASONS
        .iter()
        .map(|reason| counts.count(reason).unwrap())
        .collect();
    // The count of cards ahead of time, which this version never writes, reads as 0 too.
    assert_eq!(read, [1, 0, 0, 0, 2, 1, 0, 0, 0, 0]);
    // This version's writer states them all.
    writer_refuses(EventReview::KIND, before);
}

#[test]
fn the_indicator_s_record_round_trips_keeping_what_a_later_version_adds() {
    let mut review = review_due_json();
    review["scheduler"]["indicator"]["efficiency_90_minutes"] = json!(4.5);
    review["scheduler"]["indicator"]["level"] = json!("nap-time");
    let text = review.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        review
    );
    let EventBody::Review(parsed) = EventBody::parse(EventReview::KIND, &text).unwrap() else {
        panic!("a review")
    };
    let indicator = parsed.scheduler.indicator.unwrap();
    assert_eq!(
        indicator.level,
        Some(EventIndicatorLevel::Other("nap-time".to_string()))
    );
    assert_eq!(indicator.extra.get("efficiency_90_minutes"), Some("4.5"));
    assert_eq!((indicator.u, indicator.u_ref), (Some(2.5), Some(0.9258)));
    assert_eq!(
        indicator.u_ref_kind,
        Some(EventIndicatorReference::CollectionMedian)
    );
    // A level this version does not write: the writer refuses it.
    writer_refuses(EventReview::KIND, review);
    assert_eq!(
        EventIndicatorLevel::WORDS,
        [
            "work-now",
            "good-time",
            "take-it-or-leave-it",
            "time-to-burn",
            "stop",
            "below-good",
            "finishing"
        ]
    );
    assert_eq!(
        EventIndicatorReference::WORDS,
        ["collection-median", "model-grid-median"]
    );
    // A reference taken over the efficiency table's grid is written and read as such.
    let mut grid = review_due_json();
    grid["scheduler"]["indicator"]["u_ref_kind"] = json!("model-grid-median");
    assert!(written_ok(EventReview::KIND, &grid));
    let EventBody::Review(parsed) = EventBody::parse(EventReview::KIND, &grid.to_string()).unwrap()
    else {
        panic!("a review")
    };
    assert_eq!(
        parsed.scheduler.indicator.unwrap().u_ref_kind,
        Some(EventIndicatorReference::ModelGridMedian)
    );
    // A way of taking the reference this version does not know loads, and is kept.
    let mut later = review_due_json();
    later["scheduler"]["indicator"]["u_ref_kind"] = json!("deck-median");
    let EventBody::Review(parsed) =
        EventBody::parse(EventReview::KIND, &later.to_string()).unwrap()
    else {
        panic!("a review")
    };
    assert_eq!(
        parsed.scheduler.indicator.unwrap().u_ref_kind,
        Some(EventIndicatorReference::Other("deck-median".to_string()))
    );
}

#[test]
fn the_indicator_names_the_minimum_it_was_read_against_and_a_record_without_one_loads() {
    assert_eq!(EventIndicatorMinimum::WORDS, ["setting", "zero"]);
    let parsed_minimum = |json: &Value| {
        let EventBody::Review(parsed) =
            EventBody::parse(EventReview::KIND, &json.to_string()).unwrap()
        else {
            panic!("a review")
        };
        parsed.scheduler.indicator.unwrap().amount_min
    };
    // Each word round trips, and the writer takes it.
    for (word, minimum) in [
        ("setting", EventIndicatorMinimum::Setting),
        ("zero", EventIndicatorMinimum::Zero),
    ] {
        let mut review = review_due_json();
        review["scheduler"]["indicator"]["amount_min"] = json!(word);
        let text = review.to_string();
        assert_eq!(
            serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
            review
        );
        assert_eq!(parsed_minimum(&review), Some(minimum));
        assert!(written_ok(EventReview::KIND, &review), "{word}");
    }
    // Absent, as in records written before it existed: it loads, and is written back absent; this version's writer states it.
    let mut absent = review_due_json();
    absent["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("amount_min");
    let text = absent.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        absent
    );
    assert_eq!(parsed_minimum(&absent), None);
    writer_refuses(EventReview::KIND, absent);
    // A minimum a later version wrote: it loads and is kept as written; the writer refuses it.
    let mut later = review_due_json();
    later["scheduler"]["indicator"]["amount_min"] = json!("half");
    let text = later.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        later
    );
    assert_eq!(
        parsed_minimum(&later),
        Some(EventIndicatorMinimum::Other("half".to_string()))
    );
    writer_refuses(EventReview::KIND, later);
}

#[test]
fn a_paced_record_names_the_rule_of_the_guessable_kind_and_a_record_without_one_loads() {
    assert_eq!(
        EventSchedulerGuessable::WORDS,
        ["first-sight", "first-sight-common-answer"]
    );
    let parsed_rule = |json: &Value| {
        let EventBody::Review(parsed) =
            EventBody::parse(EventReview::KIND, &json.to_string()).unwrap()
        else {
            panic!("a review")
        };
        parsed.scheduler.guessable
    };
    let round_trips = |json: &Value| {
        assert_eq!(
            serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &json.to_string())).unwrap(),
            *json
        );
    };
    // Each word round trips, and the writer takes it.
    for (word, rule) in [
        ("first-sight", EventSchedulerGuessable::FirstSight),
        (
            "first-sight-common-answer",
            EventSchedulerGuessable::FirstSightCommonAnswer,
        ),
    ] {
        let mut review = review_paced_json();
        review["scheduler"]["guessable"] = json!(word);
        round_trips(&review);
        assert_eq!(parsed_rule(&review), Some(rule));
        assert!(written_ok(EventReview::KIND, &review), "{word}");
    }
    // Absent, as in records written before it existed: it loads, and is written back absent; this version's writer states it.
    let mut absent = review_paced_json();
    absent["scheduler"]
        .as_object_mut()
        .unwrap()
        .remove("guessable");
    round_trips(&absent);
    assert_eq!(parsed_rule(&absent), None);
    writer_refuses(EventReview::KIND, absent);
    // A rule a later version wrote: it loads and is kept as written; the writer refuses it.
    let mut later = review_paced_json();
    later["scheduler"]["guessable"] = json!("first-sight-same-note");
    round_trips(&later);
    assert_eq!(
        parsed_rule(&later),
        Some(EventSchedulerGuessable::Other(
            "first-sight-same-note".to_string()
        ))
    );
    writer_refuses(EventReview::KIND, later);
}

#[test]
fn a_paced_record_states_its_intake_costs_and_a_record_without_them_loads_as_the_fixed_charge() {
    use shuhari_core::event::EventSchedulerIntakeCostRule;
    use shuhari_core::scheduler::SchedulerIntakeCost;
    use shuhari_core::session::session_record_intake_cost;
    assert_eq!(
        EventSchedulerIntakeCostRule::WORDS,
        ["fixed", "deck-first-day"]
    );
    let parsed = |json: &Value| {
        let EventBody::Review(parsed) =
            EventBody::parse(EventReview::KIND, &json.to_string()).unwrap()
        else {
            panic!("a review")
        };
        parsed.scheduler
    };
    let round_trips = |json: &Value| {
        assert_eq!(
            serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &json.to_string())).unwrap(),
            *json
        );
    };
    // As this version writes it, with what a later version adds kept, in the part and in each deck.
    let mut review = review_paced_json();
    review["scheduler"]["intake_cost"]["later"] = json!({"a": 1});
    review["scheduler"]["intake_cost"]["decks"][0]["later"] = json!([2]);
    round_trips(&review);
    let record = parsed(&review);
    let cost = record.intake_cost.as_ref().unwrap();
    assert_eq!(cost.rule, EventSchedulerIntakeCostRule::DeckFirstDay);
    assert_eq!((cost.decks.len(), cost.decks[0].runs_ended), (2, 4));
    assert_eq!(cost.room_minutes, Some(4.25));
    assert_eq!(
        session_record_intake_cost(&record),
        Ok(SchedulerIntakeCost::DeckFirstDay)
    );
    assert!(written_ok(EventReview::KIND, &review));
    // Absent, as in records written before it existed: it loads, as the fixed charge, and is written back absent; this version's writer states it.
    let mut absent = review_paced_json();
    absent["scheduler"]
        .as_object_mut()
        .unwrap()
        .remove("intake_cost");
    round_trips(&absent);
    assert_eq!(parsed(&absent).intake_cost, None);
    assert_eq!(
        session_record_intake_cost(&parsed(&absent)),
        Ok(SchedulerIntakeCost::Fixed)
    );
    writer_refuses(EventReview::KIND, absent);
    // The fixed charge stated: no decks, no shrinkage.
    let mut fixed = review_paced_json();
    fixed["scheduler"]["intake_cost"] = json!({"rule": "fixed", "prior_minutes": 0.65, "room_minutes": 1.0, "first_day_rest_minutes": 0.0, "decks_count": 0});
    round_trips(&fixed);
    assert_eq!(
        session_record_intake_cost(&parsed(&fixed)),
        Ok(SchedulerIntakeCost::Fixed)
    );
    assert!(written_ok(EventReview::KIND, &fixed));
    fixed["scheduler"]["intake_cost"]["shrink_cards"] = json!(3);
    assert!(!written_ok(EventReview::KIND, &fixed));
    // A rule a later version wrote: it loads and is kept as written; no decision is worked out again under it, and the writer refuses it.
    let mut later = review_paced_json();
    later["scheduler"]["intake_cost"]["rule"] = json!("deck-first-week");
    round_trips(&later);
    assert!(session_record_intake_cost(&parsed(&later)).is_err());
    writer_refuses(EventReview::KIND, later);
    // What the writer refuses.
    type Change = fn(&mut Value);
    let refused: [(&str, Change); 12] = [
        ("no shrinkage under deck-first-day", |cost| {
            cost.as_object_mut().unwrap().remove("shrink_cards");
        }),
        ("no prior", |cost| {
            cost.as_object_mut().unwrap().remove("prior_minutes");
        }),
        ("a prior of 0", |cost| cost["prior_minutes"] = json!(0.0)),
        ("no cap", |cost| cost["showing_max_seconds"] = json!(0)),
        ("no room", |cost| {
            cost.as_object_mut().unwrap().remove("room_minutes");
        }),
        ("negative rests", |cost| {
            cost["first_day_rest_minutes"] = json!(-0.5)
        }),
        ("a pick's figure on a review pick", |cost| {
            cost["pick_minutes"] = json!(1.0)
        }),
        (
            "decks out of order",
            |cost| cost["decks"] = json!([{"deck_id": 12, "minutes": 2.5, "runs": 6, "runs_ended": 4}, {"deck_id": 11, "minutes": 0.4, "runs": 3, "runs_ended": 3}]),
        ),
        ("a deck twice", |cost| {
            cost["decks"][1]["deck_id"] = json!(11)
        }),
        ("a deck at no cost", |cost| {
            cost["decks"][0]["minutes"] = json!(0.0)
        }),
        ("more ended runs than runs", |cost| {
            cost["decks"][0]["runs_ended"] = json!(7)
        }),
        ("fewer decks counted than listed", |cost| {
            cost["decks_count"] = json!(1)
        }),
    ];
    for (what, change) in refused {
        let mut json = review_paced_json();
        change(&mut json["scheduler"]["intake_cost"]);
        assert!(!written_ok(EventReview::KIND, &json), "{what}");
    }
    // More decks than the cap, though all are counted.
    let mut json = review_paced_json();
    let decks: Vec<Value> = (0..21)
        .map(|id| json!({"deck_id": id, "minutes": 1.0, "runs": 1, "runs_ended": 1}))
        .collect();
    json["scheduler"]["intake_cost"]["decks"] = json!(decks);
    json["scheduler"]["intake_cost"]["decks_count"] = json!(21);
    assert!(!written_ok(EventReview::KIND, &json));
    // A new-card pick states its figure.
    let mut json = paced_with(
        "anki:7",
        "new",
        false,
        0,
        json!([{"card_id": "anki:7", "reason": "new"}]),
        json!({"new": 1}),
    );
    json["scheduler"]["new_available"] = json!(1);
    assert!(written_ok(EventReview::KIND, &json));
    json["scheduler"]["intake_cost"]
        .as_object_mut()
        .unwrap()
        .remove("pick_minutes");
    assert!(!written_ok(EventReview::KIND, &json));
}

#[test]
fn cards_left_unfinished_are_stated_beside_the_level_and_a_record_with_finishing_in_its_place_loads()
 {
    let parsed = |json: &Value| {
        let EventBody::Review(parsed) =
            EventBody::parse(EventReview::KIND, &json.to_string()).unwrap()
        else {
            panic!("a review")
        };
        let indicator = parsed.scheduler.indicator.unwrap();
        (
            indicator.level,
            indicator.unfinished_cards,
            indicator.unfinished_minutes,
        )
    };
    // Beside a level below a good time: round trips, and the writer takes it.
    let mut beside = review_due_json();
    beside["scheduler"]["indicator"]["level"] = json!("below-good");
    beside["scheduler"]["indicator"]["unfinished_cards"] = json!(3);
    beside["scheduler"]["indicator"]["unfinished_minutes"] = json!(0.25);
    let text = beside.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        beside
    );
    assert_eq!(
        parsed(&beside),
        (Some(EventIndicatorLevel::BelowGood), Some(3), Some(0.25))
    );
    assert!(written_ok(EventReview::KIND, &beside));
    // In place of the level, as records written before they were stated beside it have them: it loads, and is written back as it was; this version's writer refuses it.
    let mut in_place = review_due_json();
    in_place["scheduler"]["indicator"]["level"] = json!("finishing");
    let indicator = in_place["scheduler"]["indicator"].as_object_mut().unwrap();
    indicator.remove("unfinished_cards");
    indicator.remove("unfinished_minutes");
    let text = in_place.to_string();
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        in_place
    );
    assert_eq!(
        parsed(&in_place),
        (Some(EventIndicatorLevel::Finishing), None, None)
    );
    writer_refuses(EventReview::KIND, in_place);
    // Both at once is no record any version wrote.
    let mut both = review_due_json();
    both["scheduler"]["indicator"]["level"] = json!("finishing");
    writer_refuses(EventReview::KIND, both);
}

#[test]
fn records_written_before_the_indicator_load_without_it_and_one_missing_fields_loads_too() {
    for json in [review_json(), review_paced_json()] {
        let EventBody::Review(review) =
            EventBody::parse(EventReview::KIND, &json.to_string()).unwrap()
        else {
            panic!("a review")
        };
        assert_eq!(review.scheduler.indicator, None);
        assert!(written_ok(EventReview::KIND, &json));
    }
    let mut abandoned = abandoned_json();
    assert!(written_ok(EventReviewAbandoned::KIND, &abandoned));
    abandoned["scheduler"]["indicator"] = json!({});
    let EventBody::ReviewAbandoned(parsed) =
        EventBody::parse(EventReviewAbandoned::KIND, &abandoned.to_string()).unwrap()
    else {
        panic!("an abandonment")
    };
    assert_eq!(parsed.scheduler.indicator.unwrap().level, None);
    writer_refuses(EventReviewAbandoned::KIND, abandoned);
}

#[test]
fn the_writer_states_every_amount_finite_and_the_minutes_not_negative_and_the_card_s_rate_exactly_on_a_due_pick()
 {
    assert!(written_ok(EventReview::KIND, &review_due_json()));
    for field in [
        "level",
        "unfinished_cards",
        "unfinished_minutes",
        "memory_saving_minutes",
        "urgent_minutes",
        "new_fit_minutes",
        "cost_day_card_days",
    ] {
        let mut review = review_due_json();
        review["scheduler"]["indicator"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        writer_refuses(EventReview::KIND, review);
    }
    // The reference rate may be unknown.
    let mut unknown = review_due_json();
    unknown["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("u_ref");
    writer_refuses(EventReview::KIND, unknown.clone());
    unknown["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("u_ref_kind");
    assert!(written_ok(EventReview::KIND, &unknown));
    // A reference rate states how it was taken; a way this version does not know is refused.
    let mut kindless = review_due_json();
    kindless["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("u_ref_kind");
    writer_refuses(EventReview::KIND, kindless);
    let mut kind_other = review_due_json();
    kind_other["scheduler"]["indicator"]["u_ref_kind"] = json!("deck-median");
    writer_refuses(EventReview::KIND, kind_other);
    for field in [
        "unfinished_minutes",
        "memory_saving_minutes",
        "urgent_minutes",
        "new_fit_minutes",
        "cost_day_card_days",
        "u_ref",
        "u",
    ] {
        let mut negative = review_due_json();
        negative["scheduler"]["indicator"][field] = json!(-0.5);
        // A card whose review would lose memory has a negative rate and cost, which is the truth.
        if matches!(field, "u" | "cost_day_card_days") {
            assert!(written_ok(EventReview::KIND, &negative), "{field} of -0.5");
        } else {
            writer_refuses(EventReview::KIND, negative);
        }
        let mut zero = review_due_json();
        zero["scheduler"]["indicator"][field] = json!(0.0);
        assert!(written_ok(EventReview::KIND, &zero), "{field} of 0");
        // A number JSON cannot hold, made in memory.
        let EventBody::Review(mut review) =
            EventBody::parse(EventReview::KIND, &review_due_json().to_string()).unwrap()
        else {
            panic!("a review")
        };
        for value in [f64::NAN, f64::INFINITY] {
            let indicator = review.scheduler.indicator.as_mut().unwrap();
            let slot = match field {
                "memory_saving_minutes" => &mut indicator.memory_saving_minutes,
                "urgent_minutes" => &mut indicator.urgent_minutes,
                "new_fit_minutes" => &mut indicator.new_fit_minutes,
                "cost_day_card_days" => &mut indicator.cost_day_card_days,
                "u_ref" => &mut indicator.u_ref,
                _ => &mut indicator.u,
            };
            *slot = Some(value);
            assert!(event_write_check(&review).is_err(), "{field} of {value}");
        }
    }
    // The card's own rate: on a due pick, and only there.
    let mut no_u = review_due_json();
    no_u["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("u");
    writer_refuses(EventReview::KIND, no_u);
    let mut confirm_u = review_confirm_json();
    confirm_u["scheduler"]["indicator"]["u"] = json!(1.0);
    writer_refuses(EventReview::KIND, confirm_u);
}

/// Parses `json` as a review, for an edit JSON cannot carry.
fn review_typed(json: &Value) -> EventReview {
    let EventBody::Review(review) = EventBody::parse(EventReview::KIND, &json.to_string()).unwrap()
    else {
        panic!("a review")
    };
    review
}

#[test]
fn an_efficiency_record_names_its_table_and_states_its_reference_whole_or_not_at_all() {
    // A table ready that gave no reference minute: its key and version alone. Or the reference with what and how many states it was taken over.
    let mut table_only = review_paced_json();
    table_only["scheduler"]["efficiency"] = efficiency_table_json();
    assert!(written_ok(EventReview::KIND, &table_only));
    let mut estimated = review_paced_json();
    estimated["scheduler"]["efficiency"] = efficiency_json(None);
    assert!(written_ok(EventReview::KIND, &estimated));
    type Edit = fn(&mut Value);
    let remove = |json: &mut Value, field: &str| {
        json["scheduler"]["efficiency"]
            .as_object_mut()
            .unwrap()
            .remove(field);
    };
    let refused: Vec<(&str, Edit)> = vec![
        ("no key", |json| {
            json["scheduler"]["efficiency"]
                .as_object_mut()
                .unwrap()
                .remove("table_key_sha256");
        }),
        ("a key in upper case", |json| {
            json["scheduler"]["efficiency"]["table_key_sha256"] =
                json!(TABLE_KEY_SHA256.to_uppercase())
        }),
        ("a key too short", |json| {
            json["scheduler"]["efficiency"]["table_key_sha256"] = json!(&TABLE_KEY_SHA256[1..])
        }),
        ("a key not in hex", |json| {
            json["scheduler"]["efficiency"]["table_key_sha256"] =
                json!(format!("g{}", &TABLE_KEY_SHA256[1..]))
        }),
        ("no version", |json| {
            json["scheduler"]["efficiency"]
                .as_object_mut()
                .unwrap()
                .remove("table_version");
        }),
        ("a reference minute of 0", |json| {
            json["scheduler"]["efficiency"]["reference"] = json!(0.0)
        }),
        ("a negative reference minute", |json| {
            json["scheduler"]["efficiency"]["reference"] = json!(-0.5)
        }),
        (
            "a reference pooled over what this version does not know",
            |json| json["scheduler"]["efficiency"]["reference_kind"] = json!("deck"),
        ),
    ];
    for (what, edit) in refused {
        let mut json = estimated.clone();
        edit(&mut json);
        assert!(
            EventBody::parse(EventReview::KIND, &json.to_string()).is_ok(),
            "{what}: the reader loads it"
        );
        assert!(!written_ok(EventReview::KIND, &json), "{what}: {json}");
    }
    // The reference minute, what and how many states it was taken over: all three or none.
    for field in ["reference", "reference_kind", "reference_states"] {
        let mut partial = estimated.clone();
        remove(&mut partial, field);
        writer_refuses(EventReview::KIND, partial);
        let mut alone = table_only.clone();
        alone["scheduler"]["efficiency"][field] =
            estimated["scheduler"]["efficiency"][field].clone();
        writer_refuses(EventReview::KIND, alone);
    }
    for reference in [f64::NAN, f64::INFINITY] {
        let mut review = review_typed(&estimated);
        review.scheduler.efficiency.as_mut().unwrap().reference = Some(reference);
        assert!(event_write_check(&review).is_err(), "{reference}");
    }
    // A record written before efficiency was estimated loads without it; one written with a field this version does not write, as the floor an earlier version stated, loads and keeps it.
    assert_eq!(
        review_typed(&review_paced_json()).scheduler.efficiency,
        None
    );
    let mut floor = review_early_json();
    floor["scheduler"]["efficiency"]["floor"] = json!(0.4);
    let text = floor.to_string();
    let efficiency = review_typed(&floor).scheduler.efficiency.unwrap();
    assert_eq!(efficiency.extra.get("floor"), Some("0.4"));
    assert!(efficiency.estimated());
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventReview::KIND, &text)).unwrap(),
        floor
    );
    assert!(
        !review_typed(&table_only)
            .scheduler
            .efficiency
            .unwrap()
            .estimated()
    );
}

#[test]
fn the_picked_card_s_efficiency_is_stated_on_an_early_pick_allowed_on_a_guessable_one_and_refused_elsewhere()
 {
    assert!(written_ok(EventReview::KIND, &review_early_json()));
    // Required on an early pick.
    let mut no_card = review_early_json();
    no_card["scheduler"]["efficiency"]
        .as_object_mut()
        .unwrap()
        .remove("card");
    no_card["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("efficiency");
    writer_refuses(EventReview::KIND, no_card);
    let mut other_card = review_early_json();
    other_card["scheduler"]["efficiency"]["card"] = json!(0.8);
    other_card["scheduler"]["indicator"]["efficiency"] = json!(0.8);
    writer_refuses(EventReview::KIND, other_card);
    // On a guessable pick, stated as the card is listed with it, or not at all.
    let guessable = |efficiency: Option<f64>| {
        let mut candidates = not_due_candidates("early-guessable", 0..2);
        if let Some(efficiency) = efficiency {
            candidates[0]["efficiency"] = json!(efficiency);
        }
        let mut json = paced_with(
            "anki:3000",
            "early-guessable",
            false,
            0,
            Value::Array(candidates),
            json!({"early-guessable": 2}),
        );
        json["scheduler"]["efficiency"] = efficiency_json(efficiency);
        json
    };
    assert!(written_ok(EventReview::KIND, &guessable(None)));
    assert!(written_ok(EventReview::KIND, &guessable(Some(1.25))));
    let mut unlisted = guessable(Some(1.25));
    unlisted["scheduler"]["candidates"][0]
        .as_object_mut()
        .unwrap()
        .remove("efficiency");
    writer_refuses(EventReview::KIND, unlisted);
    let mut unstated = guessable(Some(1.25));
    unstated["scheduler"]["efficiency"]
        .as_object_mut()
        .unwrap()
        .remove("card");
    writer_refuses(EventReview::KIND, unstated);
    // On any other pick, refused: a due one, a lapse return, an unestimated one.
    let mut due = review_due_json();
    due["scheduler"]["efficiency"] = efficiency_json(None);
    due["scheduler"]["indicator"] = indicator_estimated_json("work-now", Some(2.5));
    assert!(written_ok(EventReview::KIND, &due));
    due["scheduler"]["efficiency"]["card"] = json!(0.5);
    due["scheduler"]["indicator"]["efficiency"] = json!(0.5);
    writer_refuses(EventReview::KIND, due);
    let mut lapse = review_paced_json();
    lapse["scheduler"]["efficiency"] = efficiency_json(Some(0.5));
    writer_refuses(EventReview::KIND, lapse);
    let unestimated = |efficiency: Value| {
        let mut json = paced_with(
            "anki:4000",
            "early-unestimated",
            false,
            0,
            Value::Array(not_due_candidates("early-unestimated", 0..1)),
            json!({"early-unestimated": 1}),
        );
        json["scheduler"]["efficiency"] = efficiency;
        json
    };
    assert!(written_ok(
        EventReview::KIND,
        &unestimated(efficiency_json(None))
    ));
    writer_refuses(EventReview::KIND, unestimated(efficiency_json(Some(0.5))));
    // Only with a reference minute; and an early pick is made by an estimate. A threshold record, which has none of a paced record's other rules, shows each alone.
    let mut threshold = record_for("early-guessable", "review", false);
    threshold["scheduler"]["efficiency"] = efficiency_json(Some(0.5));
    assert!(written_ok(EventReview::KIND, &threshold));
    let mut table_card = efficiency_table_json();
    table_card["card"] = json!(0.5);
    threshold["scheduler"]["efficiency"] = table_card.clone();
    writer_refuses(EventReview::KIND, threshold);
    let early = record_for("early", "review", false);
    assert!(written_ok(EventReview::KIND, &early));
    for efficiency in [Some(table_card), Some(efficiency_table_json()), None] {
        let mut unestimated = early.clone();
        let scheduler = unestimated["scheduler"].as_object_mut().unwrap();
        match efficiency {
            Some(efficiency) => scheduler.insert("efficiency".to_string(), efficiency),
            None => scheduler.remove("efficiency"),
        };
        writer_refuses(EventReview::KIND, unestimated);
    }
    // A number JSON cannot hold, made in memory.
    for card in [f64::NAN, f64::INFINITY] {
        let mut review = review_typed(&review_early_json());
        review.scheduler.indicator = None;
        review.scheduler.efficiency.as_mut().unwrap().card = Some(card);
        review.scheduler.candidates[0].efficiency = Some(card);
        assert!(event_write_check(&review).is_err(), "{card}");
    }
}

#[test]
fn a_candidate_states_its_efficiency_if_early_may_if_guessable_and_otherwise_not() {
    // The early record's candidates: two early, highest efficiency first, a guessable one with an efficiency, an unestimated one.
    let edit = |edit: fn(&mut Vec<Value>)| {
        let mut json = review_early_json();
        edit(json["scheduler"]["candidates"].as_array_mut().unwrap());
        json
    };
    assert!(written_ok(
        EventReview::KIND,
        &edit(|candidates| {
            candidates[2].as_object_mut().unwrap().remove("efficiency");
        })
    ));
    assert!(written_ok(
        EventReview::KIND,
        &edit(|candidates| candidates[1]["efficiency"] = json!(0.9))
    ));
    type Edit = fn(&mut Vec<Value>);
    let refused: Vec<(&str, Edit)> = vec![
        ("an early candidate without one", |candidates| {
            candidates[1].as_object_mut().unwrap().remove("efficiency");
        }),
        ("early candidates not highest first", |candidates| {
            candidates[1]["efficiency"] = json!(0.95)
        }),
        ("an unestimated candidate with one", |candidates| {
            candidates[3]["efficiency"] = json!(0.5)
        }),
    ];
    for (what, edited) in refused {
        let json = edit(edited);
        assert!(
            EventBody::parse(EventReview::KIND, &json.to_string()).is_ok(),
            "{what}: the reader loads it"
        );
        assert!(!written_ok(EventReview::KIND, &json), "{what}: {json}");
    }
    let mut due = review_due_json();
    due["scheduler"]["candidates"][0]["efficiency"] = json!(0.5);
    writer_refuses(EventReview::KIND, due);
    let mut lapse = review_paced_json();
    lapse["scheduler"]["candidates"][0]["efficiency"] = json!(0.5);
    writer_refuses(EventReview::KIND, lapse);
    // A number JSON cannot hold, made in memory, on an early candidate and a guessable one.
    for index in [1, 2] {
        for efficiency in [f64::NAN, f64::INFINITY] {
            let mut review = review_typed(&review_early_json());
            review.scheduler.candidates[index].efficiency = Some(efficiency);
            assert!(event_write_check(&review).is_err(), "{index}: {efficiency}");
        }
    }
}

#[test]
fn cards_not_yet_due_ordered_by_efficiency_are_counted_only_with_the_estimate_they_were_ordered_by()
{
    // A due card picked, one card not yet due on offer after it.
    let with = |reason: &str, efficiency: Option<Value>| {
        let mut candidates = due_candidates(1);
        candidates.extend(not_due_candidates(reason, 0..1));
        let mut counts = json!({"due": 1});
        counts[reason] = json!(1);
        let mut json = paced_with(
            "anki:100",
            "due",
            false,
            0,
            Value::Array(candidates),
            counts,
        );
        if let Some(efficiency) = efficiency {
            json["scheduler"]["efficiency"] = efficiency;
        }
        json
    };
    for reason in ["early", "early-guessable"] {
        assert!(
            written_ok(
                EventReview::KIND,
                &with(reason, Some(efficiency_json(None)))
            ),
            "{reason}"
        );
        writer_refuses(
            EventReview::KIND,
            with(reason, Some(efficiency_table_json())),
        );
        writer_refuses(EventReview::KIND, with(reason, None));
    }
    for efficiency in [
        None,
        Some(efficiency_table_json()),
        Some(efficiency_json(None)),
    ] {
        assert!(written_ok(
            EventReview::KIND,
            &with("early-unestimated", efficiency)
        ));
    }
}

#[test]
fn the_indicator_s_early_minutes_and_lowest_levels_go_with_an_estimate_and_its_card_s_efficiency_with_the_record_s()
 {
    let with_level = |mut json: Value, level: &str| {
        json["scheduler"]["indicator"]["level"] = json!(level);
        json
    };
    // With no estimate, whether no table was ready or the table gave no reference minute: no early minutes, and the levels below a good time not told apart.
    for efficiency in [None, Some(efficiency_table_json())] {
        let base = || {
            let mut json = review_due_json();
            if let Some(efficiency) = &efficiency {
                json["scheduler"]["efficiency"] = efficiency.clone();
            }
            json
        };
        assert!(written_ok(EventReview::KIND, &base()));
        for level in ["below-good", "good-time"] {
            assert!(
                written_ok(EventReview::KIND, &with_level(base(), level)),
                "{level}"
            );
        }
        for level in ["take-it-or-leave-it", "time-to-burn", "stop"] {
            writer_refuses(EventReview::KIND, with_level(base(), level));
        }
        for field in INDICATOR_EARLY_MINUTES {
            let mut stated = base();
            stated["scheduler"]["indicator"][field] = json!(1.0);
            writer_refuses(EventReview::KIND, stated);
        }
    }
    // With an estimate: every early minute, and the levels told apart.
    let estimated = || {
        let mut json = review_due_json();
        json["scheduler"]["efficiency"] = efficiency_json(None);
        json["scheduler"]["indicator"] = indicator_estimated_json("work-now", Some(2.5));
        json
    };
    for level in [
        "work-now",
        "good-time",
        "take-it-or-leave-it",
        "time-to-burn",
        "stop",
    ] {
        assert!(
            written_ok(EventReview::KIND, &with_level(estimated(), level)),
            "{level}"
        );
    }
    writer_refuses(EventReview::KIND, with_level(estimated(), "below-good"));
    for field in INDICATOR_EARLY_MINUTES {
        let mut missing = estimated();
        missing["scheduler"]["indicator"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        writer_refuses(EventReview::KIND, missing);
        let mut negative = estimated();
        negative["scheduler"]["indicator"][field] = json!(-1.0);
        writer_refuses(EventReview::KIND, negative);
        let mut zero = estimated();
        zero["scheduler"]["indicator"][field] = json!(0.0);
        assert!(written_ok(EventReview::KIND, &zero), "{field} of 0");
    }
    // The card's own efficiency: exactly as the record's estimate states it.
    let mut unstated = review_early_json();
    unstated["scheduler"]["indicator"]
        .as_object_mut()
        .unwrap()
        .remove("efficiency");
    writer_refuses(EventReview::KIND, unstated);
    let mut other = review_early_json();
    other["scheduler"]["indicator"]["efficiency"] = json!(0.8);
    writer_refuses(EventReview::KIND, other);
    let mut due = estimated();
    due["scheduler"]["indicator"]["efficiency"] = json!(0.5);
    writer_refuses(EventReview::KIND, due);
}

#[test]
fn a_record_s_decimals_read_back_exactly() {
    // A record is checked again by comparing its numbers exactly with numbers worked out again, so every one must read back as the bits it was written from, not merely as a near decimal.
    let mut bits: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut values = vec![
        0.1 + 0.2,
        1.0 / 3.0,
        f64::MIN_POSITIVE,
        2.225_073_858_507_201e-308,
        1e300,
        5e-324,
    ];
    for _ in 0..2_000 {
        bits ^= bits << 13;
        bits ^= bits >> 7;
        bits ^= bits << 17;
        let value = f64::from_bits(bits);
        if value.is_finite() {
            values.push(value);
        }
    }
    for value in values {
        let text = format!("{{\"u_ref\":{}}}", serde_json::to_string(&value).unwrap());
        let read: shuhari_core::event::EventSchedulerIndicator =
            shuhari_core::event::event_payload_parse(&text).unwrap();
        assert_eq!(
            read.u_ref.map(f64::to_bits),
            Some(value.to_bits()),
            "{text}"
        );
        assert_eq!(
            shuhari_core::event::event_payload_write(&read).unwrap(),
            text
        );
    }
}

#[test]
fn who_asked_for_a_fit_and_why_a_refit_kept_the_model_round_trip_absent_known_and_unknown() {
    use shuhari_core::event::{EventModelFitKept, EventModelFitKeptReason, EventModelFitRequest};
    // Absent: an event written before the fields existed loads, and our writer accepts it.
    let kept = model_fit_kept_json();
    let fitted = model_fit_fitted_json();
    assert!(written_ok(EventModelFitKept::KIND, &kept));
    assert!(written_ok(EventModelFit::KIND, &fitted));
    let EventBody::ModelFitKept(parsed) =
        EventBody::parse(EventModelFitKept::KIND, &kept.to_string()).unwrap()
    else {
        panic!("a kept refit")
    };
    assert_eq!((parsed.request, parsed.kept_reason), (None, None));
    // Each word this version knows, written back unchanged.
    for request in EventModelFitRequest::WORDS {
        let mut with = fitted.clone();
        with["request"] = json!(request);
        assert!(written_ok(EventModelFit::KIND, &with), "{request}");
        assert_eq!(
            serde_json::from_str::<Value>(&rewrite(EventModelFit::KIND, &with.to_string()))
                .unwrap(),
            with
        );
    }
    let mut margin = kept.clone();
    margin["request"] = json!("asked");
    margin["kept_reason"] = json!("margin");
    assert!(written_ok(EventModelFitKept::KIND, &margin));
    // A word a later version wrote loads and is kept as written, and our writer refuses it.
    let mut later = kept.clone();
    later["request"] = json!("scheduled");
    later["kept_reason"] = json!("owner-veto");
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventModelFitKept::KIND, &later.to_string()))
            .unwrap(),
        later
    );
    let EventBody::ModelFitKept(parsed) =
        EventBody::parse(EventModelFitKept::KIND, &later.to_string()).unwrap()
    else {
        panic!("a kept refit")
    };
    assert_eq!(
        parsed.request,
        Some(EventModelFitRequest::Other("scheduled".to_string()))
    );
    assert_eq!(
        parsed.kept_reason,
        Some(EventModelFitKeptReason::Other("owner-veto".to_string()))
    );
    for (field, word) in [("request", "scheduled"), ("kept_reason", "owner-veto")] {
        let mut one = kept.clone();
        one[field] = json!(word);
        writer_refuses(EventModelFitKept::KIND, one);
    }
    let mut fit_later = fitted.clone();
    fit_later["request"] = json!("scheduled");
    writer_refuses(EventModelFit::KIND, fit_later);
    // Only a fit states who asked for it.
    let mut frozen = model_fit_json();
    frozen["request"] = json!("asked");
    writer_refuses(EventModelFit::KIND, frozen);
}

#[test]
fn a_refit_kept_by_the_kind_guard_is_automatic_and_kept_a_levelling_off_fit_from_a_falling_model() {
    use shuhari_core::event::EventModelFitKept;
    // A best fit of the levelling-off kind beating a model in use whose recall keeps falling by the margin for another kind.
    let mut guarded = model_fit_kept_json();
    guarded["incumbent_kind"] = json!("recall-keeps-falling");
    guarded["best_kind"] = json!("recall-levels-off");
    guarded["incumbent_loss"] = json!(0.53);
    guarded["best_loss"] = json!(0.52);
    guarded["request"] = json!("automatic");
    guarded["kept_reason"] = json!("automatic-kind-guard");
    assert!(written_ok(EventModelFitKept::KIND, &guarded));
    // Kept by the margin, the same event is refused: the fit beat it.
    let mut margin = guarded.clone();
    margin["kept_reason"] = json!("margin");
    writer_refuses(EventModelFitKept::KIND, margin.clone());
    margin.as_object_mut().unwrap().remove("kept_reason");
    writer_refuses(EventModelFitKept::KIND, margin);
    for (field, value) in [
        ("request", json!("asked")),
        ("incumbent_kind", json!("recall-levels-off")),
        ("best_kind", json!("recall-keeps-falling")),
        // Not better by the margin: kept by the margin, not the guard.
        ("best_loss", json!(0.529)),
    ] {
        let mut wrong = guarded.clone();
        wrong[field] = value;
        writer_refuses(EventModelFitKept::KIND, wrong);
    }
    let mut no_request = guarded.clone();
    no_request.as_object_mut().unwrap().remove("request");
    writer_refuses(EventModelFitKept::KIND, no_request);
}

#[test]
fn a_fit_chosen_by_kind_is_an_automatic_one_whose_recall_keeps_falling() {
    let fitted = model_fit_fitted_json();
    let mut by_loss = fitted.clone();
    by_loss["chosen"] = json!("loss");
    assert!(written_ok(EventModelFit::KIND, &by_loss));
    let mut by_kind = fitted.clone();
    by_kind["chosen"] = json!("first-kind");
    by_kind["request"] = json!("automatic");
    assert!(written_ok(EventModelFit::KIND, &by_kind));
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventModelFit::KIND, &by_kind.to_string())).unwrap(),
        by_kind
    );
    // Asked for, absent who asked, or of the levelling-off kind: refused.
    for (field, value) in [
        ("request", json!("asked")),
        ("kind", json!("recall-levels-off")),
    ] {
        let mut wrong = by_kind.clone();
        wrong[field] = value;
        writer_refuses(EventModelFit::KIND, wrong);
    }
    let mut unasked = by_kind.clone();
    unasked.as_object_mut().unwrap().remove("request");
    writer_refuses(EventModelFit::KIND, unasked);
    // A word a later version wrote loads as written, and our writer refuses it; only a fit states how it was chosen.
    let mut later = fitted.clone();
    later["chosen"] = json!("owner-pick");
    assert_eq!(
        serde_json::from_str::<Value>(&rewrite(EventModelFit::KIND, &later.to_string())).unwrap(),
        later
    );
    writer_refuses(EventModelFit::KIND, later);
    let mut frozen = model_fit_json();
    frozen["chosen"] = json!("loss");
    writer_refuses(EventModelFit::KIND, frozen);
}

#[test]
fn a_merge_marker_names_its_mailbox_and_how_far_it_holds_it() {
    let marker = sync_merged_json();
    let EventBody::SyncMerged(parsed) =
        EventBody::parse(EventSyncMerged::KIND, &marker.to_string()).unwrap()
    else {
        panic!("expected a merge marker")
    };
    assert_eq!(
        (parsed.mailbox_id.as_str(), parsed.mailbox_through),
        ("m1", 12)
    );
    for field in ["mailbox_id", "mailbox_through"] {
        let mut without = marker.clone();
        without.as_object_mut().unwrap().remove(field);
        assert!(
            EventBody::parse(EventSyncMerged::KIND, &without.to_string()).is_err(),
            "a marker without {field} must be refused"
        );
    }
    // A mailbox numbers from 1, and has an id.
    for (field, value) in [("mailbox_through", json!(0)), ("mailbox_id", json!(""))] {
        let mut wrong = marker.clone();
        wrong[field] = value;
        writer_refuses(EventSyncMerged::KIND, wrong);
    }
}
