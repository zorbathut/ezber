//! The efficiency table: its lookup, its key and stored form, the simulation's determinism, and (slow, ignored) its agreement with the table stage 0 measured for the frozen parameters.

use std::num::NonZeroUsize;
use std::path::Path;

use ezber_core::efficiency::{
    EFFICIENCY_BINS_DIFFICULTY_EDGES, EFFICIENCY_BINS_STABILITY, EFFICIENCY_BINS_STABILITY_DAYS,
    EFFICIENCY_DISTANCE_LN_STABILITY, EFFICIENCY_MINUTES_DIFFERENCE_MIN, EFFICIENCY_RECALL_GRID,
    EFFICIENCY_RECALL_THRESHOLD_RANGE, EFFICIENCY_TABLE_VERSION, EFFICIENCY_WEIGHT_OFFSET,
    EfficiencyEntry, EfficiencyError, EfficiencyKey, EfficiencyKeyPart, EfficiencyNotReady,
    EfficiencyRecipe, EfficiencyReferenceNone, EfficiencyStatus, EfficiencyStored, EfficiencyTable,
    EfficiencyUnsupported, efficiency_bracket, efficiency_draw, efficiency_grid,
    efficiency_guessable, efficiency_of, efficiency_policy, efficiency_recipe,
    efficiency_reference, efficiency_table_build,
};
use ezber_core::history::{Grade, HistoryInstance, HistoryReview};
use ezber_core::indicator::indicator_integrate;
use ezber_core::model::{MODEL_DAY_MS, MODEL_FSRS_REVISION, Model, ModelState};

/// The frozen seed-1 parameters: condition C4 of the pre-registered frozen file.
fn model_frozen() -> Model {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/frozen/owner-2026-11-10.json");
    let frozen: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let parameters: Vec<f32> = frozen["conditions"]["C4"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_f64().unwrap() as f32)
        .collect();
    Model::new(&parameters).unwrap()
}

/// A recipe small enough for a debug build: a deck of 40 learned for a month, a few replicates over 40 days.
fn recipe_small() -> EfficiencyRecipe {
    EfficiencyRecipe {
        deck_cards: 40,
        deck_days: 30,
        deck_new_per_day: 10,
        deck_new_days: 4,
        deck_seed: 777,
        sample_days: vec![1, 5, 12, 29],
        cell_states_max: 2,
        cell_draw_seed: 6,
        cell_draw_share: 0.5,
        replicates: 3,
        replicate_seed: 11,
        horizon_days: 40,
    }
}

fn key_small() -> EfficiencyKey {
    EfficiencyKey::new("test-model-fit", 0.85, 60_000, recipe_small())
}

fn threads(count: usize) -> NonZeroUsize {
    NonZeroUsize::new(count).unwrap()
}

/// An entry at stability `stability` days and difficulty `difficulty` whose knowledge and minutes along the recall grid are `knowledge(i)` and `minutes(i)`.
fn entry(
    stability: f32,
    difficulty: f32,
    knowledge: impl Fn(usize) -> f64,
    minutes: impl Fn(usize) -> f64,
) -> EfficiencyEntry {
    EfficiencyEntry {
        state: ModelState::new(stability, difficulty, stability),
        knowledge: std::array::from_fn(knowledge),
        minutes: std::array::from_fn(minutes),
    }
}

fn state(stability: f32, difficulty: f32) -> ModelState {
    ModelState::new(stability, difficulty, stability)
}

#[test]
fn the_draws_are_the_measurement_s_hash_of_their_seed_item_review_and_stream() {
    // Worked out independently from the scratch program's `crn`.
    assert_eq!(efficiency_draw(11, 3, 5, 0), 0.29042828906081986);
    assert_eq!(efficiency_draw(777, 1499, 0, 0), 0.04566061730452331);
    assert_eq!(efficiency_draw(6, 12345, 0, 3), 0.9447123137831296);
    assert_eq!(
        efficiency_draw(11u64.wrapping_mul(1_000_003).wrapping_add(63), 207, 40, 0),
        0.4495893429811836
    );
}

#[test]
fn the_bracket_runs_from_two_grid_steps_below_to_one_above_within_the_grid() {
    assert_eq!(EFFICIENCY_RECALL_GRID[8], 0.85);
    // The threshold as the settings hold it, an f32, is the grid's 0.85.
    assert_eq!(efficiency_bracket(0.85), (6, 9));
    assert_eq!(efficiency_bracket(0.851), (7, 10));
    assert_eq!(efficiency_bracket(0.9), (9, 12));
    // At and beyond the ends.
    assert_eq!(efficiency_bracket(0.3), (0, 1));
    assert_eq!(efficiency_bracket(0.1), (0, 1));
    assert_eq!(efficiency_bracket(0.45), (0, 2));
    assert_eq!(efficiency_bracket(0.97), (12, 15));
    assert_eq!(efficiency_bracket(0.99), (13, 15));
    assert_eq!(efficiency_bracket(1.0), (13, 15));
}

#[test]
fn the_slope_is_the_weighted_pooled_difference_of_the_eight_nearest_states() {
    // Every state the same curve: the slope is the curve's, whatever the weights.
    let square = |i: usize| (i * i) as f64;
    let linear = |i: usize| i as f64;
    let same: Vec<EfficiencyEntry> = (0..10)
        .map(|i| entry(1.0 + i as f32, 5.0, square, linear))
        .collect();
    let table = EfficiencyTable::new(key_small(), same).unwrap();
    let parts = table.slope_parts(&state(3.0, 5.0), 0.85);
    assert_eq!(parts.slope(), Some((81.0 - 36.0) / 3.0));
    // Two kinds of state: the card sits on one, and the other is weighed by its distance.
    let near = entry(1.0, 5.0, |i| 2.0 * i as f64, linear);
    let far = entry(1.0, 7.0, |i| 4.0 * i as f64, linear);
    // A ninth state, further than the eight nearest, that would change the slope were it counted.
    let ignored = entry(1.0, 9.9, |i| 1000.0 * i as f64, |_| 0.0);
    let mut entries = vec![near.clone(); 4];
    entries.extend(vec![far.clone(); 4]);
    entries.push(ignored);
    let table = EfficiencyTable::new(key_small(), entries).unwrap();
    let parts = table.slope_parts(&state(1.0, 5.0), 0.85);
    let (w_near, w_far) = (
        1.0 / EFFICIENCY_WEIGHT_OFFSET,
        1.0 / (2.0 + EFFICIENCY_WEIGHT_OFFSET),
    );
    let span = 9.0 - 6.0;
    assert!((parts.knowledge - 4.0 * (w_near * 2.0 + w_far * 4.0) * span).abs() < 1e-9);
    assert!((parts.minutes - 4.0 * (w_near + w_far) * span).abs() < 1e-9);
    // Distance in stability is in ln days over its scale.
    let along = entry(1.0f32.exp(), 5.0, |i| 4.0 * i as f64, linear);
    let table = EfficiencyTable::new(key_small(), vec![near, along]).unwrap();
    let parts = table.slope_parts(&state(1.0, 5.0), 0.85);
    let w_along = 1.0 / (1.0 / EFFICIENCY_DISTANCE_LN_STABILITY + EFFICIENCY_WEIGHT_OFFSET);
    assert!(
        ((parts.knowledge / parts.minutes) - (w_near * 2.0 + w_along * 4.0) / (w_near + w_along))
            .abs()
            < 1e-6
    );
}

#[test]
fn a_card_beyond_the_grid_takes_the_states_at_its_edge() {
    let linear = |i: usize| i as f64;
    // Eight states at the long end, with slope 3, and one at the short end, with slope 1.
    let mut entries = vec![entry(100.0, 5.0, |i| 3.0 * i as f64, linear); 8];
    entries.push(entry(0.1, 5.0, |i| i as f64, linear));
    let table = EfficiencyTable::new(key_small(), entries).unwrap();
    // Far beyond the long end, the eight nearest are the long end's.
    for card in [state(1e6, 5.0), state(1e6, 20.0), state(150.0, 0.0)] {
        let slope = table.slope_parts(&card, 0.9).slope().unwrap();
        assert!((slope - 3.0).abs() < 1e-12, "{card:?}: {slope}");
    }
    // Beyond the short end: the short state and seven long ones, each weighed by its distance, the stability floored before its log is taken.
    let floor = 1e-4f64.ln();
    let w_short = 1.0
        / ((floor - 0.1f64.ln()).abs() / EFFICIENCY_DISTANCE_LN_STABILITY
            + EFFICIENCY_WEIGHT_OFFSET);
    let w_long = 1.0
        / ((floor - 100f64.ln()).abs() / EFFICIENCY_DISTANCE_LN_STABILITY
            + EFFICIENCY_WEIGHT_OFFSET);
    let expected = (w_short + 7.0 * w_long * 3.0) / (w_short + 7.0 * w_long);
    for card in [state(1e-9, 5.0), state(0.0, 5.0)] {
        let got = table.slope_parts(&card, 0.9).slope().unwrap();
        assert!(
            (got - expected).abs() < 1e-6,
            "{card:?}: {got} against {expected}"
        );
    }
    assert_eq!(
        table.slope_parts(&state(1e-9, 5.0), 0.9),
        table.slope_parts(&state(0.0, 5.0), 0.9)
    );
}

#[test]
fn a_bracket_with_no_minutes_has_no_slope_and_no_efficiency() {
    let table =
        EfficiencyTable::new(key_small(), vec![entry(5.0, 5.0, |i| i as f64, |_| 3.0)]).unwrap();
    assert_eq!(table.slope_parts(&state(5.0, 5.0), 0.9).slope(), None);
    let working = EfficiencyTable::new(
        key_small(),
        vec![entry(5.0, 5.0, |i| i as f64, |i| i as f64)],
    )
    .unwrap();
    let reference = efficiency_reference(&working, [&state(5.0, 5.0)], 0.85).unwrap();
    assert_eq!(
        efficiency_of(&table, &reference, &state(5.0, 5.0), 0.9),
        None
    );
    assert_eq!(
        efficiency_of(&working, &reference, &state(5.0, 5.0), 0.9),
        Some(1.0)
    );
}

#[test]
fn the_reference_minute_pools_over_the_states_and_must_be_positive() {
    let table = EfficiencyTable::new(
        key_small(),
        vec![
            entry(1.0, 5.0, |i| 2.0 * i as f64, |i| i as f64),
            entry(50.0, 5.0, |i| 6.0 * i as f64, |i| 3.0 * i as f64),
        ],
    )
    .unwrap();
    let states = [state(1.0, 5.0), state(50.0, 5.0), state(50.0, 5.0)];
    let reference = efficiency_reference(&table, &states, 0.85).unwrap();
    assert_eq!(reference.states, 3);
    let parts: Vec<_> = states
        .iter()
        .map(|card| table.slope_parts(card, 0.85))
        .collect();
    let pooled = parts.iter().map(|p| p.knowledge).sum::<f64>()
        / parts.iter().map(|p| p.minutes).sum::<f64>();
    assert!((reference.card_days_per_minute - pooled).abs() < 1e-12);
    assert_eq!(
        efficiency_reference(&table, &[], 0.85),
        Err(EfficiencyReferenceNone::Empty)
    );
    // More review, less knowledge.
    let losing = EfficiencyTable::new(
        key_small(),
        vec![entry(1.0, 5.0, |i| 100.0 - i as f64, |i| i as f64)],
    )
    .unwrap();
    assert!(matches!(
        efficiency_reference(&losing, &states, 0.85),
        Err(EfficiencyReferenceNone::NotPositive { states: 3, slope }) if slope < 0.0
    ));
}

#[test]
fn a_table_needs_a_state_and_finite_numbers() {
    assert_eq!(
        EfficiencyTable::new(key_small(), Vec::new()),
        Err(EfficiencyError::Empty)
    );
    let bad = entry(1.0, 5.0, |i| if i == 3 { f64::NAN } else { 0.0 }, |_| 0.0);
    assert_eq!(
        EfficiencyTable::new(key_small(), vec![entry(1.0, 5.0, |_| 0.0, |_| 0.0), bad]),
        Err(EfficiencyError::EntryInvalid { index: 1 })
    );
    let infinite = EfficiencyEntry {
        state: ModelState::new(f32::INFINITY, 5.0, 1.0),
        ..entry(1.0, 5.0, |_| 0.0, |_| 0.0)
    };
    assert_eq!(
        EfficiencyTable::new(key_small(), vec![infinite]),
        Err(EfficiencyError::EntryInvalid { index: 0 })
    );
}

#[test]
fn a_table_refuses_a_state_outside_the_model_s_range_and_negative_amounts() {
    let fine = entry(1.0, 5.0, |i| i as f64, |i| i as f64);
    let at = |stability: f32, difficulty: f32, stability_fast: f32| EfficiencyEntry {
        state: ModelState::new(stability, difficulty, stability_fast),
        ..fine.clone()
    };
    let negative_minutes = EfficiencyEntry {
        minutes: std::array::from_fn(|i| i as f64 - 1.0),
        ..fine.clone()
    };
    let negative_knowledge = EfficiencyEntry {
        knowledge: std::array::from_fn(|i| i as f64 - 1.0),
        ..fine.clone()
    };
    for bad in [
        at(0.0, 5.0, 1.0),
        at(-1.0, 5.0, 1.0),
        at(1.0, 5.0, 0.0),
        at(1.0, 0.99, 1.0),
        at(1.0, 10.01, 1.0),
        negative_minutes,
        negative_knowledge,
    ] {
        assert_eq!(
            EfficiencyTable::new(key_small(), vec![fine.clone(), bad.clone()]),
            Err(EfficiencyError::EntryInvalid { index: 1 }),
            "{bad:?}"
        );
    }
    // The model's own bounds are in range.
    for good in [at(1e-4, 1.0, 1e-4), at(36500.0, 10.0, 36500.0)] {
        assert!(EfficiencyTable::new(key_small(), vec![good]).is_ok());
    }
}

#[test]
fn a_slope_needs_a_fraction_of_a_review_s_minutes_between_its_ends() {
    // A minute difference far below a review's minutes: no slope, whatever the knowledge.
    let tiny = EfficiencyTable::new(
        key_small(),
        vec![entry(5.0, 5.0, |i| i as f64, |i| 1e-6 * i as f64)],
    )
    .unwrap();
    assert_eq!(tiny.slope_parts(&state(5.0, 5.0), 0.9).slope(), None);
    // Fewer minutes for more frequent review, with less knowledge: the quotient is positive, but it is no slope.
    let falling = EfficiencyTable::new(
        key_small(),
        vec![entry(5.0, 5.0, |i| 100.0 - i as f64, |i| 100.0 - i as f64)],
    )
    .unwrap();
    assert_eq!(falling.slope_parts(&state(5.0, 5.0), 0.9).slope(), None);
    for table in [&falling, &tiny] {
        assert!(matches!(
            efficiency_reference(table, [&state(5.0, 5.0)], 0.85),
            Err(EfficiencyReferenceNone::MinutesTooFew { states: 1, .. })
        ));
    }
    // Just above the least average minute difference: a slope.
    let enough = EfficiencyTable::new(
        key_small(),
        vec![entry(
            5.0,
            5.0,
            |i| i as f64,
            |i| 1.01 * EFFICIENCY_MINUTES_DIFFERENCE_MIN * i as f64 / 3.0,
        )],
    )
    .unwrap();
    assert!(enough.slope_parts(&state(5.0, 5.0), 0.9).slope().is_some());
}

#[test]
fn the_stored_table_reads_back_exactly_and_a_damaged_one_is_refused() {
    let table = efficiency_table_build(&model_frozen(), key_small(), threads(4)).unwrap();
    let stored = table.stored().unwrap();
    assert_eq!(
        EfficiencyTable::from_stored(&stored, &key_small()).unwrap(),
        table
    );
    let mut other = key_small();
    other.reshow_gap_ms += 1;
    assert_eq!(
        EfficiencyTable::from_stored(&stored, &other),
        Err(EfficiencyError::StoredKeyOther {
            changes: vec![EfficiencyKeyPart::ReshowGap]
        })
    );
    for damaged in [
        "not json".to_string(),
        "{}".to_string(),
        stored
            .entries
            .replacen("\"knowledge\":[", "\"knowledge\":[1,", 1),
        stored.entries.replacen("\"minutes\":[", "\"seconds\":[", 1),
        stored.entries.replacen('{', "{\"more\":1,", 1),
    ] {
        let damaged = EfficiencyStored {
            entries: damaged,
            ..stored.clone()
        };
        assert!(
            matches!(
                EfficiencyTable::from_stored(&damaged, &key_small()),
                Err(EfficiencyError::StoredUnreadable { .. })
            ),
            "{:.80}",
            damaged.entries
        );
    }
    let empty = EfficiencyStored {
        entries: "[]".to_string(),
        ..stored.clone()
    };
    assert_eq!(
        EfficiencyTable::from_stored(&empty, &key_small()),
        Err(EfficiencyError::Empty)
    );
    // A number that is not finite, stored as its bits.
    let mut entries: serde_json::Value = serde_json::from_str(&stored.entries).unwrap();
    entries[0]["knowledge"][0] = serde_json::json!(f64::NAN.to_bits());
    let nan = EfficiencyStored {
        entries: entries.to_string(),
        ..stored.clone()
    };
    assert_eq!(
        EfficiencyTable::from_stored(&nan, &key_small()),
        Err(EfficiencyError::EntryInvalid { index: 0 })
    );
}

#[test]
fn a_stored_table_is_ready_only_for_every_part_of_its_key() {
    let key = key_small();
    let table = EfficiencyTable::new(
        key.clone(),
        vec![entry(1.0, 5.0, |i| i as f64, |i| i as f64)],
    )
    .unwrap();
    let stored = table.stored().unwrap();
    assert_eq!(
        EfficiencyTable::read(None, &key),
        Err(EfficiencyNotReady::Absent)
    );
    let read = EfficiencyTable::read(Some(&stored), &key);
    assert_eq!(read, Ok(table.clone()));
    assert_eq!(
        EfficiencyStatus::of(&read),
        EfficiencyStatus::Ready { states: 1 }
    );
    for damaged in [
        EfficiencyStored {
            entries: "{".to_string(),
            ..stored.clone()
        },
        EfficiencyStored {
            key: "{".to_string(),
            ..stored.clone()
        },
    ] {
        assert!(matches!(
            EfficiencyTable::read(Some(&damaged), &key),
            Err(EfficiencyNotReady::Unreadable { .. })
        ));
    }
    assert_eq!(key.version, EFFICIENCY_TABLE_VERSION);
    assert_eq!(key.fsrs_revision, MODEL_FSRS_REVISION);
    type KeyChange = Box<dyn Fn(&mut EfficiencyKey)>;
    let changes: Vec<(EfficiencyKeyPart, KeyChange)> = vec![
        (
            EfficiencyKeyPart::ModelFit,
            Box::new(|key| key.model_fit_event_id.push('x')),
        ),
        (
            EfficiencyKeyPart::FsrsRevision,
            Box::new(|key| key.fsrs_revision.push('x')),
        ),
        (
            EfficiencyKeyPart::RecallThreshold,
            Box::new(|key| key.recall_threshold = 0.9),
        ),
        (
            EfficiencyKeyPart::ReshowGap,
            Box::new(|key| key.reshow_gap_ms += 1),
        ),
        (
            EfficiencyKeyPart::Seconds,
            Box::new(|key| key.seconds.review[2] += 0.1),
        ),
        (
            EfficiencyKeyPart::Seconds,
            Box::new(|key| key.seconds.same_day[0] += 0.1),
        ),
        (
            EfficiencyKeyPart::Seconds,
            Box::new(|key| key.seconds.first_sight[1] += 0.1),
        ),
        (EfficiencyKeyPart::Version, Box::new(|key| key.version += 1)),
        (
            EfficiencyKeyPart::Recipe,
            Box::new(|key| key.recipe.replicates += 1),
        ),
        (
            EfficiencyKeyPart::Recipe,
            Box::new(|key| key.recipe.sample_days.push(31)),
        ),
    ];
    for (part, change) in changes {
        let mut other = key.clone();
        change(&mut other);
        let read = EfficiencyTable::read(Some(&stored), &other);
        assert_eq!(
            read,
            Err(EfficiencyNotReady::Stale {
                changes: vec![part.clone()]
            }),
            "{part:?}"
        );
    }
    // Two parts at once, in the order of their names.
    let mut other = key.clone();
    other.reshow_gap_ms += 1;
    other.model_fit_event_id.push('x');
    assert_eq!(
        EfficiencyTable::read(Some(&stored), &other),
        Err(EfficiencyNotReady::Stale {
            changes: vec![EfficiencyKeyPart::ModelFit, EfficiencyKeyPart::ReshowGap]
        })
    );
}

#[test]
fn every_field_of_the_key_is_a_part_it_names_and_one_it_does_not_have_is_unknown() {
    use serde_json::value::RawValue;
    type Fields = std::collections::BTreeMap<String, Box<RawValue>>;
    let key = key_small();
    // Each field's text as the key wrote it: read back through a JSON value, its decimals would not be exact.
    let fields: Fields = serde_json::from_str(&key.stored().unwrap()).unwrap();
    let text = |fields: &Fields| serde_json::to_string(fields).unwrap();
    assert_eq!(key.changes_from(&text(&fields)), Ok(Vec::new()));
    for name in fields.keys() {
        let mut changed = fields.clone();
        changed.insert(
            name.clone(),
            RawValue::from_string("null".to_string()).unwrap(),
        );
        let changes = key.changes_from(&text(&changed)).unwrap();
        assert!(
            matches!(changes.as_slice(), [part] if !matches!(part, EfficiencyKeyPart::Unknown(_))),
            "{name}: {changes:?}"
        );
    }
    // A key from a version with a field more, or one less.
    let mut more = fields.clone();
    more.insert(
        "deck_hour".to_string(),
        RawValue::from_string("9".to_string()).unwrap(),
    );
    assert_eq!(
        key.changes_from(&text(&more)),
        Ok(vec![EfficiencyKeyPart::Unknown("deck_hour".to_string())])
    );
    let mut fewer = fields.clone();
    fewer.remove("fsrs_revision");
    assert_eq!(
        key.changes_from(&text(&fewer)),
        Ok(vec![EfficiencyKeyPart::FsrsRevision])
    );
}

#[test]
fn a_table_is_built_only_for_a_threshold_within_the_recall_grid_s_range() {
    assert_eq!(EFFICIENCY_RECALL_THRESHOLD_RANGE, [0.30, 0.97]);
    let model = model_frozen();
    let at = |threshold: f32| EfficiencyKey {
        recall_threshold: threshold,
        ..key_small()
    };
    for threshold in [0.3, 0.97] {
        assert_eq!(at(threshold).unsupported(), None, "{threshold}");
        assert!(
            efficiency_grid(&model, &at(threshold)).is_ok(),
            "{threshold}"
        );
    }
    for threshold in [0.29, 0.971, 0.99, 0.999] {
        let reason = EfficiencyUnsupported::RecallThreshold { threshold };
        assert_eq!(at(threshold).unsupported(), Some(reason), "{threshold}");
        assert_eq!(
            efficiency_table_build(&model, at(threshold), threads(2)),
            Err(EfficiencyError::Unsupported(reason))
        );
        // Whatever the index holds, there is no table at that threshold.
        let stored = EfficiencyTable::new(
            at(threshold),
            vec![entry(1.0, 5.0, |i| i as f64, |i| i as f64)],
        )
        .unwrap()
        .stored()
        .unwrap();
        for held in [None, Some(&stored)] {
            assert_eq!(
                EfficiencyTable::read(held, &at(threshold)),
                Err(EfficiencyNotReady::Unsupported { reason })
            );
        }
    }
}

#[test]
fn the_table_is_the_same_built_twice_and_on_any_number_of_threads() {
    let model = model_frozen();
    let one = efficiency_table_build(&model, key_small(), threads(1)).unwrap();
    assert!(one.entries().len() > 4, "{}", one.entries().len());
    for count in [1, 3, 8] {
        assert_eq!(
            efficiency_table_build(&model, key_small(), threads(count)).unwrap(),
            one,
            "{count} threads"
        );
    }
    // And the grid is what the table was built over, in order.
    let grid = efficiency_grid(&model, &key_small()).unwrap();
    assert_eq!(
        grid,
        one.entries()
            .iter()
            .map(|entry| entry.state)
            .collect::<Vec<_>>()
    );
    // Other seeds draw another table.
    let mut reseeded = key_small();
    reseeded.recipe.replicate_seed = 12;
    assert_ne!(
        efficiency_table_build(&model, reseeded, threads(2)).unwrap(),
        one
    );
}

#[test]
fn the_grid_keeps_at_most_its_share_of_each_cell() {
    let model = model_frozen();
    let key = key_small();
    let grid = efficiency_grid(&model, &key).unwrap();
    let [low, high] = EFFICIENCY_BINS_STABILITY_DAYS;
    let mut cells = std::collections::BTreeMap::new();
    for state in &grid {
        let stability = f64::from(state.stability()).max(low).ln();
        let bin = ((stability - low.ln()) / (high.ln() - low.ln())
            * EFFICIENCY_BINS_STABILITY as f64)
            .floor()
            .clamp(0.0, (EFFICIENCY_BINS_STABILITY - 1) as f64) as usize;
        let row = EFFICIENCY_BINS_DIFFICULTY_EDGES
            .iter()
            .position(|&edge| f64::from(state.difficulty()) < edge)
            .unwrap_or(EFFICIENCY_BINS_DIFFICULTY_EDGES.len());
        *cells.entry((bin, row)).or_insert(0) += 1;
    }
    assert!(
        cells
            .values()
            .all(|&count| count <= key.recipe.cell_states_max),
        "{cells:?}"
    );
    // Young and older states both: the pool spans the deck's month.
    assert!(cells.len() >= 3, "{cells:?}");
}

#[test]
fn a_policy_that_never_reviews_spends_nothing_and_keeps_the_curve() {
    let model = model_frozen();
    let key = key_small();
    let card = model
        .state(
            HistoryInstance::new(HistoryReview {
                time_ms: 0,
                grade: Grade::Good,
            })
            .run(),
        )
        .unwrap();
    let (knowledge, minutes) = efficiency_policy(&model, &key, 0, &card, 0.0).unwrap();
    assert_eq!(minutes, 0.0);
    let day = MODEL_DAY_MS as f64;
    let curve = indicator_integrate(
        |days| f64::from(model.recall(&card, (days * day).round() as u64)),
        key.recipe.horizon_days as f64,
    );
    assert!((knowledge - curve).abs() < 1e-9, "{knowledge} {curve}");
    // Reviewing more often costs more and holds more.
    let (low_knowledge, low_minutes) = efficiency_policy(&model, &key, 0, &card, 0.5).unwrap();
    let (high_knowledge, high_minutes) = efficiency_policy(&model, &key, 0, &card, 0.95).unwrap();
    assert!(high_minutes > low_minutes && high_knowledge > low_knowledge);
}

#[test]
fn a_card_passed_on_first_sight_and_never_failed_on_a_later_day_is_of_the_guessable_kind() {
    let run = |reviews: &[(i64, Grade)]| {
        let mut instance = HistoryInstance::new(HistoryReview {
            time_ms: reviews[0].0,
            grade: reviews[0].1,
        });
        for &(time_ms, grade) in &reviews[1..] {
            instance = instance.extended(HistoryReview { time_ms, grade }).unwrap();
        }
        instance
    };
    let day = MODEL_DAY_MS;
    assert!(efficiency_guessable(&run(&[(0, Grade::Good)])));
    assert!(efficiency_guessable(&run(&[
        (0, Grade::Hard),
        (3 * day, Grade::Good),
        (20 * day, Grade::Easy)
    ])));
    // A failure within the day of the review before is not on a later day.
    assert!(efficiency_guessable(&run(&[
        (0, Grade::Good),
        (3 * day, Grade::Good),
        (3 * day + 600_000, Grade::Again),
        (3 * day + 1_200_000, Grade::Good)
    ])));
    assert!(efficiency_guessable(&run(&[
        (0, Grade::Good),
        (day - 1, Grade::Again)
    ])));
    assert!(!efficiency_guessable(&run(&[
        (0, Grade::Good),
        (day, Grade::Again)
    ])));
    assert!(!efficiency_guessable(&run(&[
        (0, Grade::Good),
        (3 * day, Grade::Good),
        (30 * day, Grade::Again),
        (31 * day, Grade::Good)
    ])));
    // A first exposure is not a pass on first sight.
    assert!(!efficiency_guessable(&run(&[
        (0, Grade::Again),
        (60_000, Grade::Good)
    ])));
}

/// The reference numbers of `tests/fixtures/efficiency-frozen-seed1.json` (see its `about`).
#[derive(serde::Deserialize)]
struct FrozenReference {
    grid_states: usize,
    points: Vec<[f64; 2]>,
    pooled: Vec<FrozenPooled>,
    efficiency: Vec<FrozenEfficiency>,
}

#[derive(serde::Deserialize)]
struct FrozenPooled {
    recall: f64,
    slope: f64,
}

#[derive(serde::Deserialize)]
struct FrozenEfficiency {
    recall: f64,
    values: Vec<f64>,
}

/// Slow (about 5 seconds on 32 threads in a release build; run with `cargo test --release -p ezber-core --test efficiency -- --ignored`): the table built by the program's recipe for the frozen seed-1 parameters against the one stage 0 measured with the scratch program.
///
/// The grids differ in detail (the scratch deck drew each answer's seconds from the owner's log, this one takes their mean), and each table carries the noise of its 64 replicates, which stage 0 measured at a median of 8 to 16% in efficiency between independent builds. So the aggregates are held tightly and single states loosely: the grid's size within 10%; the slope pooled over the scratch grid's places within 6% at every recall checked (2026-11-12: within 4%); each place's efficiency within a median of 25% at each recall checked (2026-11-12: 8 to 17%).
#[test]
#[ignore]
fn the_table_for_the_frozen_parameters_matches_the_one_stage_0_measured() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/efficiency-frozen-seed1.json");
    let reference: FrozenReference =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let available = std::thread::available_parallelism().unwrap();
    let key = EfficiencyKey::new("frozen-seed-1", 0.85, 60_000, efficiency_recipe());
    let table = efficiency_table_build(&model_frozen(), key, available).unwrap();
    let states = table.entries().len();
    let grid_ratio = states as f64 / reference.grid_states as f64;
    assert!(
        (0.9..=1.1).contains(&grid_ratio),
        "{states} grid states against {}",
        reference.grid_states
    );
    let places: Vec<ModelState> = reference
        .points
        .iter()
        .map(|&[ln_stability, difficulty]| state(ln_stability.exp() as f32, difficulty as f32))
        .collect();
    let pooled = |recall: f32| {
        let parts: Vec<_> = places
            .iter()
            .map(|place| table.slope_parts(place, recall))
            .collect();
        parts.iter().map(|p| p.knowledge).sum::<f64>()
            / parts.iter().map(|p| p.minutes).sum::<f64>()
    };
    for frozen in &reference.pooled {
        let ours = pooled(frozen.recall as f32);
        let ratio = ours / frozen.slope;
        eprintln!(
            "pooled slope at {}: {ours:.3} against {:.3} ({ratio:.3})",
            frozen.recall, frozen.slope
        );
        assert!(
            (0.94..=1.06).contains(&ratio),
            "pooled slope at {}: {ours} against {}",
            frozen.recall,
            frozen.slope
        );
    }
    let reference_minute = pooled(0.85);
    for frozen in &reference.efficiency {
        let mut differences: Vec<f64> = places
            .iter()
            .zip(&frozen.values)
            .map(|(place, &theirs)| {
                let ours = table
                    .slope_parts(place, frozen.recall as f32)
                    .slope()
                    .unwrap()
                    / reference_minute;
                ((ours - theirs) / theirs).abs()
            })
            .collect();
        differences.sort_by(f64::total_cmp);
        let median = differences[differences.len() / 2];
        eprintln!(
            "efficiency at {}: median relative difference {median:.3}",
            frozen.recall
        );
        assert!(
            median <= 0.25,
            "efficiency at {}: median relative difference {median}",
            frozen.recall
        );
    }
}
