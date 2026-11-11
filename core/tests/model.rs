//! The memory model. The fast tests pin FSRS-7's behaviour on the inputs this crate produces; the ignored parity tests check the whole pipeline against the research package on the owner's snapshot (see `support/parity.rs`).

#[path = "support/parity.rs"]
mod parity;

use ezber_core::history::{
    ANKI_KIND_LEARNING, ANKI_KIND_REVIEW, Grade, HistoryAnkiRow, HistoryCard, HistoryEzberReview,
    HistoryInstance, HistoryResponse, HistoryReview,
};
use ezber_core::model::{
    MODEL_CROSSING_HORIZON_MS, MODEL_DAY_MS, MODEL_DEFAULT_PARAMETERS, Model, ModelCrossing,
    ModelError, ModelFallback, ModelTarget, model_days, model_fit,
};

const SECOND_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = MODEL_DAY_MS;

fn default_model() -> Model {
    Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap()
}

/// An instance built through the history rule from Ezber reviews at the given times.
fn instance(entries: &[(i64, Grade)]) -> HistoryInstance {
    let ezber: Vec<HistoryEzberReview> = entries
        .iter()
        .enumerate()
        .map(|(index, &(time_ms, grade))| HistoryEzberReview {
            review_id: format!("r{index}"),
            seq: index as i64,
            time_ms,
            response: HistoryResponse::Graded(grade),
        })
        .collect();
    let card = HistoryCard::from_reviews(&[], &ezber, &[]).unwrap();
    assert_eq!(card.instances().len(), 1);
    card.instances()[0].clone()
}

#[test]
fn days_are_milliseconds_over_a_day() {
    assert_eq!(model_days(0), 0.0);
    assert_eq!(model_days(DAY_MS as u64), 1.0);
    assert_eq!(model_days(DAY_MS as u64 / 2), 0.5);
    assert_eq!(model_days(1), (1.0f64 / 86_400_000.0) as f32);
}

#[test]
fn recall_starts_near_one_and_falls() {
    let model = default_model();
    let state = model
        .state(instance(&[(0, Grade::Good), (DAY_MS, Grade::Good)]).run())
        .unwrap();
    let at_zero = model.recall(&state, 0);
    assert!(at_zero > 0.9999 && at_zero < 1.0, "{at_zero}");
    let elapsed = [
        0,
        SECOND_MS,
        MINUTE_MS,
        HOUR_MS,
        DAY_MS,
        10 * DAY_MS,
        100 * DAY_MS,
        1000 * DAY_MS,
    ];
    let curve: Vec<f32> = elapsed
        .iter()
        .map(|&ms| model.recall(&state, ms as u64))
        .collect();
    for pair in curve.windows(2) {
        assert!(pair[1] <= pair[0], "{curve:?}");
    }
    assert!(curve[4] < curve[2] && curve[7] < curve[5], "{curve:?}");
}

#[test]
fn a_new_card_failed_on_first_sight_matches_the_plan_figures() {
    // With default parameters: 0.95 after a second, 0.78 after a minute (plan, "Facts established").
    let model = default_model();
    let state = model.state(instance(&[(0, Grade::Again)]).run()).unwrap();
    let after_second = model.recall(&state, SECOND_MS as u64);
    let after_minute = model.recall(&state, MINUTE_MS as u64);
    assert!((after_second - 0.95).abs() < 0.01, "{after_second}");
    assert!((after_minute - 0.78).abs() < 0.01, "{after_minute}");
}

#[test]
fn a_gap_of_zero_is_a_review_like_any_other() {
    // FSRS-7 steps the state at a zero gap (recall 1, so the success raises stability); it neither skips the review nor fails.
    let model = default_model();
    let once = model.state(instance(&[(0, Grade::Good)]).run()).unwrap();
    let twice = model
        .state(instance(&[(0, Grade::Good), (0, Grade::Good)]).run())
        .unwrap();
    assert_ne!(once, twice);
    for value in [
        twice.stability(),
        twice.difficulty(),
        twice.stability_fast(),
    ] {
        assert!(value.is_finite());
    }
}

#[test]
fn fractional_gaps_are_used_as_they_are() {
    // FSRS-6 rounds gaps to whole days; FSRS-7 must not, or same-day reviews would all look like gaps of 0.
    let model = default_model();
    let after = |gap_ms: i64| {
        model
            .state(instance(&[(0, Grade::Good), (gap_ms, Grade::Good)]).run())
            .unwrap()
    };
    assert_ne!(after(HOUR_MS), after(5 * HOUR_MS));
    assert_ne!(after(DAY_MS / 10), after(0));
    let state = after(DAY_MS);
    let at = |days: f64| model.recall(&state, (days * DAY_MS as f64) as u64);
    assert!(at(0.1) > at(0.49));
    assert!(at(0.49) > at(0.51));
    assert!(at(0.51) > at(1.0));
}

#[test]
fn a_state_after_a_hypothetical_next_review() {
    let model = default_model();
    let history = instance(&[(0, Grade::Good), (DAY_MS, Grade::Good)]);
    let failed = history
        .extended(HistoryReview {
            time_ms: 3 * DAY_MS,
            grade: Grade::Again,
        })
        .unwrap();
    let passed = history
        .extended(HistoryReview {
            time_ms: 3 * DAY_MS,
            grade: Grade::Good,
        })
        .unwrap();
    let failed = model.state(failed.run()).unwrap();
    let passed = model.state(passed.run()).unwrap();
    assert!(failed.stability() < passed.stability());
    assert_eq!(
        model.state(history.prefix(2).unwrap()),
        model.state(history.run())
    );
}

#[test]
fn only_fsrs7_parameters_are_accepted() {
    assert!(Model::new(&MODEL_DEFAULT_PARAMETERS).is_ok());
    assert_eq!(
        Model::new(&[]).unwrap_err(),
        ModelError::ParameterCount {
            expected: 34,
            found: 0
        }
    );
    assert_eq!(
        Model::new(&[0.5; 21]).unwrap_err(),
        ModelError::ParameterCount {
            expected: 34,
            found: 21
        }
    );
    let mut bad = MODEL_DEFAULT_PARAMETERS;
    bad[3] = f32::NAN;
    assert!(matches!(
        Model::new(&bad),
        Err(ModelError::ParameterInvalid { .. })
    ));
}

#[test]
fn parameters_the_library_would_clip_are_refused() {
    // The library clamps w5 to [0.001, 4] and w1 to at least w0, silently; the model that runs must be the one recorded.
    let mut above = MODEL_DEFAULT_PARAMETERS;
    above[5] = 4.5;
    assert_eq!(
        Model::new(&above).unwrap_err(),
        ModelError::ParameterClipped {
            index: 5,
            given: 4.5,
            clipped: 4.0
        }
    );
    let mut unordered = MODEL_DEFAULT_PARAMETERS;
    unordered[1] = unordered[0] / 2.0;
    assert!(matches!(
        Model::new(&unordered),
        Err(ModelError::ParameterClipped { index: 1, .. })
    ));
}

/// The frozen C4 parameters, from the committed frozen file.
fn frozen_c4() -> Vec<f32> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../research/frozen/owner-2026-11-10.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let frozen: serde_json::Value = serde_json::from_str(&text).unwrap();
    frozen["conditions"]["C4"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_f64().unwrap() as f32)
        .collect()
}

#[test]
fn the_frozen_parameters_load_unclipped() {
    assert!(Model::new(&frozen_c4()).is_ok());
}

// Crossings.

fn linear(length_ms: u64) -> impl Fn(u64) -> f32 {
    move |elapsed_ms| (1.0 - elapsed_ms as f64 / length_ms as f64).max(0.0) as f32
}

#[test]
fn crossing_is_the_first_millisecond_below_the_threshold() {
    // Recall is exactly 0.5 at 1000 ms, which is not below 0.5.
    assert_eq!(
        ModelCrossing::find(linear(2000), 0.5),
        ModelCrossing::At { elapsed_ms: 1001 }
    );
    assert_eq!(
        ModelCrossing::find(linear(2000), 1.0),
        ModelCrossing::At { elapsed_ms: 1 }
    );
}

#[test]
fn crossing_already_below_and_never_within_the_horizon() {
    assert_eq!(
        ModelCrossing::find(|_| 0.8, 0.9),
        ModelCrossing::AlreadyBelow
    );
    assert_eq!(
        ModelCrossing::find(|_| 0.9, 0.9),
        ModelCrossing::NotWithin {
            horizon_ms: MODEL_CROSSING_HORIZON_MS
        }
    );
    let at_horizon = |elapsed_ms| {
        if elapsed_ms < MODEL_CROSSING_HORIZON_MS {
            1.0
        } else {
            0.0
        }
    };
    assert_eq!(
        ModelCrossing::find(at_horizon, 0.5),
        ModelCrossing::At {
            elapsed_ms: MODEL_CROSSING_HORIZON_MS
        }
    );
}

#[test]
fn model_crossing_brackets_the_threshold() {
    let model = default_model();
    let state = model
        .state(instance(&[(0, Grade::Good), (3 * DAY_MS, Grade::Good)]).run())
        .unwrap();
    // FSRS-7's curve is heavy-tailed: this state is still above 0.5 after 100 years.
    assert!(matches!(
        model.crossing_time(&state, 0.5),
        ModelCrossing::NotWithin { .. }
    ));
    for threshold in [0.99, 0.9, 0.85, 0.7] {
        let ModelCrossing::At { elapsed_ms } = model.crossing_time(&state, threshold) else {
            panic!("no crossing at {threshold}");
        };
        assert!(model.recall(&state, elapsed_ms) < threshold);
        assert!(model.recall(&state, elapsed_ms - 1) >= threshold);
    }
    assert_eq!(
        model.crossing_time(&state, 0.999999),
        ModelCrossing::AlreadyBelow
    );
    assert_eq!(
        model.crossing_time(&state, 1e-6),
        ModelCrossing::NotWithin {
            horizon_ms: MODEL_CROSSING_HORIZON_MS
        }
    );
}

// Items and fitting.

#[test]
fn items_are_every_review_after_the_first_in_time_order() {
    let instances = [
        instance(&[
            (0, Grade::Good),
            (3 * DAY_MS, Grade::Good),
            (9 * DAY_MS, Grade::Good),
        ]),
        instance(&[(5 * DAY_MS, Grade::Good)]),
        instance(&[(DAY_MS, Grade::Good), (3 * DAY_MS, Grade::Again)]),
    ];
    let items = ezber_core::model::ModelItems::from_instances(&instances);
    let target = |instance, position| ModelTarget { instance, position };
    // Ties in time go to the lower instance.
    assert_eq!(items.targets(), &[target(0, 1), target(2, 1), target(0, 2)]);
}

/// A deterministic synthetic collection like the research driver's `synthetic_items`: `cards` cards of `reviews` reviews, failing on a fixed pattern, with whole-day gaps.
fn synthetic_instances(cards: i64, reviews: i64) -> Vec<HistoryInstance> {
    (0..cards)
        .map(|card| {
            let mut time_ms = card * 1000;
            let entries: Vec<(i64, Grade)> = (0..reviews)
                .map(|review| {
                    if review > 0 {
                        time_ms += (1 + (card + review) % 6) * DAY_MS;
                    }
                    let grade = if (card * 7 + review * 13) % 5 == 0 {
                        Grade::Again
                    } else {
                        Grade::Good
                    };
                    (time_ms, grade)
                })
                .collect();
            instance(&entries)
        })
        .collect()
}

#[test]
fn fitting_too_little_data_reports_the_fallback() {
    let fit = model_fit(
        &ezber_core::model::ModelItems::from_instances(&synthetic_instances(3, 5)),
        1,
    )
    .unwrap();
    assert_eq!(fit.fallback, ModelFallback::Default);
    assert_eq!(fit.parameters, MODEL_DEFAULT_PARAMETERS.to_vec());
}

#[test]
fn fitting_nothing_is_refused() {
    let only_first_reviews = [instance(&[(0, Grade::Good)])];
    assert_eq!(
        model_fit(
            &ezber_core::model::ModelItems::from_instances(&only_first_reviews),
            1
        ),
        Err(ModelError::FitNothing)
    );
}

#[test]
fn fitting_enough_data_trains_and_is_repeatable() {
    let items = ezber_core::model::ModelItems::from_instances(&synthetic_instances(60, 12));
    let first = model_fit(&items, 2023).unwrap();
    assert_eq!(first.fallback, ModelFallback::None);
    assert_eq!(first.parameters.len(), 34);
    assert_ne!(first.parameters, MODEL_DEFAULT_PARAMETERS.to_vec());
    assert_eq!(model_fit(&items, 2023).unwrap(), first);
    assert!(Model::new(&first.parameters).is_ok());
}

#[test]
fn anki_and_ezber_halves_of_one_history_give_one_state() {
    // The model reads only times and grades: the same reviews from either source give the same state.
    let model = default_model();
    let from_anki = HistoryCard::from_reviews(
        &[
            HistoryAnkiRow {
                time_ms: 0,
                kind: ANKI_KIND_LEARNING,
                ease: 3,
                factor: 0,
            },
            HistoryAnkiRow {
                time_ms: 2 * DAY_MS,
                kind: ANKI_KIND_REVIEW,
                ease: 1,
                factor: 2500,
            },
        ],
        &[],
        &[],
    )
    .unwrap();
    let mixed = HistoryCard::from_reviews(
        &[HistoryAnkiRow {
            time_ms: 0,
            kind: ANKI_KIND_LEARNING,
            ease: 3,
            factor: 0,
        }],
        &[HistoryEzberReview {
            review_id: "a".to_string(),
            seq: 0,
            time_ms: 2 * DAY_MS,
            response: HistoryResponse::Stuck,
        }],
        &[],
    )
    .unwrap();
    assert_eq!(
        model.state(from_anki.current().unwrap().run()),
        model.state(mixed.current().unwrap().run())
    );
}

// Parity with the research package on the owner's snapshot (see `support/parity.rs`). Run with `EZBER_PARITY_DIR=<export dir> cargo test -p ezber-core --test model -- --ignored --nocapture`.

fn parity_instances(export: &parity::ParityExport) -> Vec<HistoryInstance> {
    parity::instances(&parity::card_histories(export))
        .into_iter()
        .map(|(_, instance)| instance)
        .collect()
}

#[test]
#[ignore = "needs EZBER_PARITY_DIR: the private snapshot's export"]
fn parity_instances_positions_and_gaps() {
    let export = parity::load();
    let ours = parity::instances(&parity::card_histories(&export));
    assert_eq!(ours.len(), export.instances.len(), "instance count");
    for (index, ((card_id, instance), theirs)) in ours.iter().zip(&export.instances).enumerate() {
        let times: Vec<i64> = instance
            .reviews()
            .iter()
            .map(|review| review.time_ms)
            .collect();
        let ratings: Vec<u32> = instance
            .reviews()
            .iter()
            .map(|review| review.grade.rating())
            .collect();
        assert_eq!(*card_id, theirs.card_id, "instance {index}: card");
        assert_eq!(times, theirs.times_ms, "instance {index}: times");
        assert_eq!(ratings, theirs.ratings, "instance {index}: ratings");
    }
    let instances: Vec<HistoryInstance> = ours.into_iter().map(|(_, instance)| instance).collect();
    let gaps: Vec<Vec<u64>> = instances
        .iter()
        .map(|instance| instance.run().gaps_ms())
        .collect();
    let items = ezber_core::model::ModelItems::from_instances(&instances);
    let theirs = export.targets();
    assert_eq!(items.targets().len(), theirs.len(), "target count");
    let mut max_days_difference = 0.0f64;
    for (index, (ours, theirs)) in items.targets().iter().zip(&theirs).enumerate() {
        assert_eq!(
            (ours.instance, ours.position),
            (theirs.instance, theirs.position),
            "target {index}"
        );
        let instance = &instances[ours.instance];
        assert_eq!(
            instance.reviews()[ours.position].time_ms,
            theirs.time_ms,
            "target {index}: time"
        );
        let previous_ms = export.instances[theirs.instance].times_ms[theirs.position - 1];
        assert_eq!(
            gaps[ours.instance][ours.position],
            u64::try_from(theirs.time_ms - previous_ms).unwrap(),
            "target {index}: gap"
        );
        let days = gaps[ours.instance][ours.position] as f64 / DAY_MS as f64;
        max_days_difference = max_days_difference.max((days - theirs.exact_days).abs());
    }
    println!(
        "parity 1: {} instances and {} targets equal in membership, position and gap; max |exact days - research exact days| = {max_days_difference:e}",
        instances.len(),
        theirs.len()
    );
    // The research value went through a JSON round trip; allow for one ulp of the parse.
    assert!(max_days_difference <= 1e-12, "{max_days_difference:e}");
}

#[test]
#[ignore = "needs EZBER_PARITY_DIR: the private snapshot's export"]
fn parity_predictions_with_the_frozen_parameters() {
    let export = parity::load();
    let instances = parity_instances(&export);
    let model = Model::new(&export.c4_parameters).unwrap();
    let items = ezber_core::model::ModelItems::from_instances(&instances);
    let theirs = export.targets();
    assert_eq!(items.targets().len(), theirs.len(), "target count");
    let mut max_difference = 0.0f64;
    let mut bit_equal = 0usize;
    for (target, theirs) in items.targets().iter().zip(&theirs) {
        let instance = &instances[target.instance];
        let state = model
            .state(instance.prefix(target.position).unwrap())
            .unwrap();
        let elapsed_ms = instance.run().gaps_ms()[target.position];
        let p = model.recall(&state, elapsed_ms);
        max_difference = max_difference.max((f64::from(p) - theirs.p).abs());
        bit_equal += usize::from(p == theirs.p as f32);
    }
    println!(
        "parity 2: {} predictions; max |core - driver| = {max_difference:e}; {bit_equal} identical as f32",
        theirs.len()
    );
    assert_eq!(
        bit_equal,
        theirs.len(),
        "predictions that differ from the driver's"
    );
}

#[test]
#[ignore = "needs EZBER_PARITY_DIR: the private snapshot's export"]
fn parity_fit_reproduces_the_frozen_parameters() {
    let export = parity::load();
    let instances = parity_instances(&export);
    let fit = model_fit(
        &ezber_core::model::ModelItems::from_instances(&instances),
        1,
    )
    .unwrap();
    assert_eq!(fit.fallback, ModelFallback::None);
    assert_eq!(fit.parameters.len(), export.c4_parameters.len());
    let differences: Vec<f32> = fit
        .parameters
        .iter()
        .zip(&export.c4_parameters)
        .map(|(ours, theirs)| (ours - theirs).abs())
        .collect();
    let max_difference = differences.iter().copied().fold(0.0f32, f32::max);
    let identical = fit.parameters == export.c4_parameters;
    println!("parity 3: max |core fit - frozen| = {max_difference:e}; identical: {identical}");
    assert!(max_difference <= 1e-6, "{differences:?}");
}

/// Figures for the design: with the frozen parameters, how long after a new card's reviews its predicted recall falls below 0.85. Numbers only; run with `cargo test -p ezber-core --test model -- --ignored --nocapture report_frozen_crossings`.
#[test]
#[ignore = "a report, not a check"]
fn report_frozen_crossings() {
    let model = Model::new(&frozen_c4()).unwrap();
    let report = |label: &str, history: &HistoryInstance| {
        let state = model.state(history.run()).unwrap();
        println!(
            "{label}: crossing 0.85 {:?}; recall at 1 s {:.3}, 60 s {:.3}, 10 min {:.3}, 1 h {:.3}, 1 day {:.3}",
            model.crossing_time(&state, 0.85),
            model.recall(&state, 1_000),
            model.recall(&state, 60_000),
            model.recall(&state, 600_000),
            model.recall(&state, 3_600_000),
            model.recall(&state, 86_400_000)
        );
        assert!(model.recall(&state, 0) > 0.85);
    };
    for grade in [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy] {
        report(&format!("first sight {grade:?}"), &instance(&[(0, grade)]));
    }
    for goods in 1..=6 {
        let entries: Vec<(i64, Grade)> = std::iter::once((0, Grade::Again))
            .chain((1..=goods).map(|k| (k * MINUTE_MS, Grade::Good)))
            .collect();
        report(
            &format!("Again then {goods} Good 1 min apart"),
            &instance(&entries),
        );
    }
}
