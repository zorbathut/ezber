//! A model's fingerprint: what a set of parameters says about a few fixed histories and about the collection's workload, worked out from the parameters on read; the kind of fit it is; and when a change of model is large enough to point out.

mod support;

use shuhari_core::history::{
    Grade, HistoryCard, HistoryInstance, HistoryResponse, HistoryReview, HistoryShuhariReview,
};
use shuhari_core::model::{MODEL_DAY_MS, MODEL_DEFAULT_PARAMETERS, Model, ModelCrossing};
use shuhari_core::model_fingerprint::{
    MODEL_FINGERPRINT_LAPSE_THRESHOLD, MODEL_FINGERPRINT_RECALL_AFTER_MS,
    MODEL_FINGERPRINT_TWO_PASSES_GAP_MS, MODEL_FIT_KIND_LEVELS_OFF_FROM, MODEL_WORKLOAD_DAYS,
    MODEL_WORKLOAD_DUE_PER_CARD_MAX, ModelChange, ModelFitKind, model_change, model_fingerprint,
    model_fingerprint_first_good, model_fingerprint_mature_lapse, model_fingerprint_two_passes,
    model_fit_kind, model_workload, model_workload_change_large,
};
use support::FIT_FLAT_PARAMETERS;

const DAY_MS: i64 = MODEL_DAY_MS;
const NOW_MS: i64 = 1_800_000_000_000;

fn instance(entries: &[(i64, Grade)]) -> HistoryInstance {
    let shuhari: Vec<HistoryShuhariReview> = entries
        .iter()
        .enumerate()
        .map(|(index, &(time_ms, grade))| HistoryShuhariReview {
            review_id: format!("r{index}"),
            place: index as i64,
            time_ms,
            response: HistoryResponse::Graded(grade),
            guessed: false,
        })
        .collect();
    let card = HistoryCard::from_reviews(&[], &shuhari, &[]).unwrap();
    card.instances()[0].clone()
}

fn frozen_c4() -> Vec<f32> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../research/frozen/owner-2026-11-10.json");
    let frozen: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    frozen["conditions"]["C4"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_f64().unwrap() as f32)
        .collect()
}

fn shape(history: &HistoryInstance) -> Vec<(i64, Grade)> {
    history
        .reviews()
        .iter()
        .map(|review| (review.time_ms, review.grade))
        .collect()
}

#[test]
fn the_fixed_histories_are_the_documented_ones() {
    assert_eq!(
        shape(&model_fingerprint_two_passes()),
        [
            (0, Grade::Good),
            (MODEL_FINGERPRINT_TWO_PASSES_GAP_MS, Grade::Good)
        ]
    );
    assert_eq!(MODEL_FINGERPRINT_TWO_PASSES_GAP_MS, 3 * DAY_MS);
    assert_eq!(shape(&model_fingerprint_first_good()), [(0, Grade::Good)]);
    let mut time_ms = 0;
    let mut mature = vec![(0, Grade::Good)];
    for gap_days in [1, 3, 7, 16, 35, 75] {
        time_ms += gap_days * DAY_MS;
        mature.push((time_ms, Grade::Good));
    }
    mature.push((time_ms + 150 * DAY_MS, Grade::Again));
    assert_eq!(shape(&model_fingerprint_mature_lapse()), mature);
    assert_eq!(MODEL_FINGERPRINT_RECALL_AFTER_MS, 365 * DAY_MS);
    assert_eq!(MODEL_FINGERPRINT_LAPSE_THRESHOLD, 0.90);
}

#[test]
fn the_fingerprint_reads_the_fixed_histories_through_the_model() {
    for parameters in [MODEL_DEFAULT_PARAMETERS.to_vec(), frozen_c4()] {
        let model = Model::new(&parameters).unwrap();
        let fingerprint = model_fingerprint(&model, 0.85, &[], NOW_MS).unwrap();
        let two = model.state(model_fingerprint_two_passes().run()).unwrap();
        assert_eq!(
            fingerprint.recall_after_two_passes,
            model.recall(&two, MODEL_FINGERPRINT_RECALL_AFTER_MS as u64)
        );
        let first = model.state(model_fingerprint_first_good().run()).unwrap();
        assert_eq!(
            fingerprint.first_good_due,
            model.crossing_time(&first, 0.85)
        );
        let lapsed = model.state(model_fingerprint_mature_lapse().run()).unwrap();
        assert_eq!(
            fingerprint.lapse_due,
            model.crossing_time(&lapsed, MODEL_FINGERPRINT_LAPSE_THRESHOLD)
        );
        assert_eq!(fingerprint.workload.cards, 0);
        assert_eq!(fingerprint.workload.reviews_per_day, 0.0);
    }
}

fn due_days(crossing: ModelCrossing) -> f64 {
    match crossing {
        ModelCrossing::At { elapsed_ms } => elapsed_ms as f64 / DAY_MS as f64,
        other => panic!("expected a crossing, got {other:?}"),
    }
}

#[test]
fn the_fingerprints_of_the_default_and_the_frozen_parameters() {
    // Pinned from this implementation on the two known parameter sets, so that a change in what the fingerprint reports is seen.
    let default = model_fingerprint(
        &Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap(),
        0.85,
        &[],
        NOW_MS,
    )
    .unwrap();
    let frozen = model_fingerprint(&Model::new(&frozen_c4()).unwrap(), 0.85, &[], NOW_MS).unwrap();
    println!("default {default:?}\nfrozen {frozen:?}");
    for (fingerprint, recall, first_good_days, lapse_days) in [
        (
            &default,
            PINNED_DEFAULT.0,
            PINNED_DEFAULT.1,
            PINNED_DEFAULT.2,
        ),
        (&frozen, PINNED_FROZEN.0, PINNED_FROZEN.1, PINNED_FROZEN.2),
    ] {
        assert!(
            (f64::from(fingerprint.recall_after_two_passes) - recall).abs() < 1e-4,
            "{fingerprint:?}"
        );
        assert!(
            (due_days(fingerprint.first_good_due) - first_good_days).abs() < 1e-4,
            "{fingerprint:?}"
        );
        assert!(
            (due_days(fingerprint.lapse_due) - lapse_days).abs() < 1e-4,
            "{fingerprint:?}"
        );
    }
}

/// Recall a year after two passes, days until a first-sight Good is due at 0.85, days until the lapsed mature card is below 0.90.
const PINNED_DEFAULT: (f64, f64, f64) = (0.744_265_8, 15.017_436_5, 4.492_687_9);
const PINNED_FROZEN: (f64, f64, f64) = (0.541_445_6, 3.993_013_3, 3.400_965_3);

/// `history` moved so that its last review is at `last_ms`.
fn moved(history: &[(i64, Grade)], last_ms: i64) -> HistoryInstance {
    let shift = last_ms - history.last().unwrap().0;
    instance(
        &history
            .iter()
            .map(|&(time_ms, grade)| (time_ms + shift, grade))
            .collect::<Vec<_>>(),
    )
}

/// The due moments of one card within the window, walked by hand: due when it crosses `threshold` (now, if that is past), passed with Good, and so on.
fn due_moments(model: &Model, threshold: f32, history: &HistoryInstance, now_ms: i64) -> usize {
    let window_end_ms = now_ms + MODEL_WORKLOAD_DAYS * DAY_MS;
    let mut history = history.clone();
    let mut count = 0;
    loop {
        let state = model.state(history.run()).unwrap();
        let due_ms = match model.crossing_time(&state, threshold) {
            ModelCrossing::AlreadyBelow => history.last_review_ms(),
            ModelCrossing::At { elapsed_ms } => history.last_review_ms() + elapsed_ms as i64,
            ModelCrossing::NotWithin { .. } => return count,
        }
        .max(now_ms);
        if due_ms >= window_end_ms {
            return count;
        }
        count += 1;
        history = history
            .extended(HistoryReview {
                time_ms: due_ms,
                grade: Grade::Good,
            })
            .unwrap();
    }
}

#[test]
fn the_workload_counts_every_due_moment_in_the_window_passing_each_review() {
    // Under the frozen parameters a first-sight Good is due after about four days and, once passed, not again within the window; under the other kind of fit it is due within hours, and again and again.
    for (parameters, repeats) in [(frozen_c4(), false), (FIT_FLAT_PARAMETERS.to_vec(), true)] {
        let model = Model::new(&parameters).unwrap();
        let threshold = 0.85;
        let first_good = [(0, Grade::Good)];
        let ModelCrossing::At { elapsed_ms } = model.crossing_time(
            &model.state(instance(&first_good).run()).unwrap(),
            threshold,
        ) else {
            panic!("a first-sight Good is due within the horizon")
        };
        let elapsed_ms = elapsed_ms as i64;
        let window_end_ms = NOW_MS + MODEL_WORKLOAD_DAYS * DAY_MS;
        let sturdy: Vec<(i64, Grade)> = (0..8).map(|k| (k * 60 * DAY_MS, Grade::Easy)).collect();
        let cards = [
            // Long overdue: due now, then again whenever a pass comes due.
            moved(&first_good, NOW_MS - 400 * DAY_MS),
            moved(&first_good, NOW_MS),
            // First due one millisecond before the window ends, and exactly at its end (the window is half-open).
            moved(&first_good, window_end_ms - elapsed_ms - 1),
            moved(&first_good, window_end_ms - elapsed_ms),
            // Due long after the window.
            moved(&sturdy, NOW_MS),
        ];
        let expected: Vec<usize> = cards
            .iter()
            .map(|card| due_moments(&model, threshold, card, NOW_MS))
            .collect();
        assert_eq!(expected[1] > 1, repeats, "{expected:?}");
        assert!(expected[0] >= 1);
        assert_eq!(&expected[2..4], &[1, 0], "{expected:?}");
        let workload = model_workload(&model, threshold, &cards, NOW_MS);
        assert_eq!(workload.cards, 5);
        assert_eq!((workload.cards_unusable, workload.cards_capped), (0, 0));
        assert_eq!(
            workload.reviews_per_day,
            expected.iter().sum::<usize>() as f64 / MODEL_WORKLOAD_DAYS as f64
        );
        let fingerprint = model_fingerprint(&model, threshold, &cards, NOW_MS).unwrap();
        assert_eq!(fingerprint.workload, workload);
    }
}

#[test]
fn a_card_that_is_due_again_at_once_after_a_pass_stops_at_the_cap_and_is_reported() {
    // A threshold no state reaches even straight after a review: every pass is due again at once.
    let model = Model::new(&frozen_c4()).unwrap();
    let workload = model_workload(
        &model,
        0.999_999_9,
        &[instance(&[(NOW_MS, Grade::Good)])],
        NOW_MS,
    );
    assert_eq!(workload.cards_capped, 1);
    assert_eq!(
        workload.reviews_per_day,
        MODEL_WORKLOAD_DUE_PER_CARD_MAX as f64 / MODEL_WORKLOAD_DAYS as f64
    );
}

#[test]
fn the_two_kinds_of_fit_are_told_apart_by_recall_after_two_passes() {
    assert_eq!(MODEL_FIT_KIND_LEVELS_OFF_FROM, 0.67);
    let steep = Model::new(&frozen_c4()).unwrap();
    let flat = Model::new(&FIT_FLAT_PARAMETERS).unwrap();
    assert_eq!(
        model_fit_kind(&steep).unwrap(),
        ModelFitKind::RecallKeepsFalling
    );
    assert_eq!(
        model_fit_kind(&flat).unwrap(),
        ModelFitKind::RecallLevelsOff
    );
    for model in [&steep, &flat] {
        let fingerprint = model_fingerprint(model, 0.85, &[], NOW_MS).unwrap();
        assert_eq!(fingerprint.kind, model_fit_kind(model).unwrap());
        assert_eq!(
            fingerprint.kind == ModelFitKind::RecallLevelsOff,
            fingerprint.recall_after_two_passes >= MODEL_FIT_KIND_LEVELS_OFF_FROM
        );
    }
}

#[test]
fn a_switch_between_the_kinds_is_flagged_and_so_is_a_large_change_of_first_due_or_workload() {
    let steep = Model::new(&frozen_c4()).unwrap();
    let flat = Model::new(&FIT_FLAT_PARAMETERS).unwrap();
    let cards: Vec<HistoryInstance> = (0..20)
        .map(|k| {
            moved(
                &[(0, Grade::Good), (k * DAY_MS, Grade::Good)],
                NOW_MS - k * DAY_MS / 3,
            )
        })
        .collect();
    let a = model_fingerprint(&steep, 0.85, &cards, NOW_MS).unwrap();
    let b = model_fingerprint(&flat, 0.85, &cards, NOW_MS).unwrap();
    let change = model_change(&a, &b);
    assert!(change.kind_changed && change.flagged(), "{change:?}");
    let same = model_change(&a, &a);
    assert_eq!(
        same,
        ModelChange {
            kind_changed: false,
            workload_change_large: false,
            first_good_due_change_large: false
        }
    );
    assert!(!same.flagged());
    // The first-sight Good's due time alone, by more than a factor of two either way.
    let mut later = a.clone();
    let ModelCrossing::At { elapsed_ms } = a.first_good_due else {
        panic!("due within the horizon")
    };
    later.first_good_due = ModelCrossing::At {
        elapsed_ms: 2 * elapsed_ms + 1,
    };
    assert!(model_change(&a, &later).first_good_due_change_large);
    assert!(model_change(&later, &a).first_good_due_change_large);
    later.first_good_due = ModelCrossing::At {
        elapsed_ms: 2 * elapsed_ms,
    };
    assert!(!model_change(&a, &later).flagged());
    later.first_good_due = ModelCrossing::NotWithin {
        horizon_ms: shuhari_core::model::MODEL_CROSSING_HORIZON_MS,
    };
    assert!(model_change(&a, &later).first_good_due_change_large);
    // The workload alone.
    let mut busier = a.clone();
    busier.workload.reviews_per_day = 2.0 * a.workload.reviews_per_day + 2.0;
    let busier_change = model_change(&a, &busier);
    assert!(busier_change.workload_change_large && busier_change.flagged());
}

#[test]
fn a_change_of_workload_is_large_beyond_a_quarter_either_way_and_at_least_a_review_a_day() {
    assert!(!model_workload_change_large(40.0, 50.0));
    assert!(model_workload_change_large(40.0, 50.1));
    assert!(!model_workload_change_large(40.0, 30.0));
    assert!(model_workload_change_large(40.0, 29.9));
    assert!(!model_workload_change_large(40.0, 40.0));
    assert!(!model_workload_change_large(0.0, 0.0));
    // A near-empty collection: a change of less than a review a day is never large.
    assert!(!model_workload_change_large(0.0, 0.5));
    assert!(!model_workload_change_large(1.0, 1.9));
    assert!(model_workload_change_large(0.0, 1.5));
    assert!(model_workload_change_large(2.0, 0.5));
}
