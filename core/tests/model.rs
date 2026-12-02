//! The memory model. The fast tests pin FSRS-7's behaviour on the inputs this crate produces; the ignored parity tests check the whole pipeline against the research package on the owner's snapshot (see `support/parity.rs`).

#[path = "support/parity.rs"]
mod parity;

use shuhari_core::history::{
    ANKI_KIND_LEARNING, ANKI_KIND_REVIEW, Grade, HistoryAnkiRow, HistoryCard, HistoryInstance,
    HistoryResponse, HistoryReview, HistoryShuhariReview,
};
use std::num::NonZeroUsize;

use shuhari_core::model::{
    MODEL_CROSSING_HORIZON_MS, MODEL_DAY_MS, MODEL_DEFAULT_PARAMETERS, MODEL_DIFFICULTY_RANGE,
    MODEL_FIT_SEEDS_MAX, MODEL_FIT_THREADS_MAX, Model, ModelCrossing, ModelError, ModelFallback,
    ModelFit, ModelFitBest, ModelItems, ModelSeedOutcome, ModelState, ModelTarget, model_days,
    model_fit, model_fit_best, model_fit_seeds, model_fit_threads, model_loss,
};
use shuhari_core::model_fingerprint::model_fit_kind;

const SECOND_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = MODEL_DAY_MS;

fn default_model() -> Model {
    Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap()
}

/// An instance built through the history rule from Shuhari reviews at the given times.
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
fn one_more_review_from_a_state_is_the_run_extended_bit_for_bit() {
    let models = [default_model(), Model::new(&frozen_c4()).unwrap()];
    let runs: [&[(i64, Grade)]; 4] = [
        &[(0, Grade::Good)],
        &[
            (0, Grade::Again),
            (MINUTE_MS, Grade::Again),
            (2 * MINUTE_MS, Grade::Good),
        ],
        &[
            (0, Grade::Good),
            (3 * DAY_MS, Grade::Hard),
            (20 * DAY_MS, Grade::Easy),
        ],
        &[(0, Grade::Easy), (40 * DAY_MS + 17, Grade::Again)],
    ];
    for model in &models {
        for run in runs {
            let before = instance(run);
            let state = model.state(before.run()).unwrap();
            for elapsed_ms in [0, 1, 45 * SECOND_MS, 7 * HOUR_MS, 400 * DAY_MS + 3] {
                for grade in [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy] {
                    let extended = before
                        .extended(HistoryReview {
                            time_ms: before.last_review_ms() + elapsed_ms,
                            grade,
                        })
                        .unwrap();
                    assert_eq!(
                        model.state_after(&state, elapsed_ms as u64, grade).unwrap(),
                        model.state(extended.run()).unwrap(),
                        "{run:?} then {grade:?} after {elapsed_ms} ms"
                    );
                }
            }
        }
    }
}

#[test]
fn difficulty_is_held_to_the_range_the_model_states() {
    let model = default_model();
    let step = |difficulty: f32| {
        model
            .state_after(
                &ModelState::new(5.0, difficulty, 5.0),
                DAY_MS as u64,
                Grade::Good,
            )
            .unwrap()
    };
    // A difficulty beyond either end steps as the end itself does, and one just inside does not: the library clamps to exactly this range.
    for (bound, outward) in [
        (MODEL_DIFFICULTY_RANGE[0], -1.0),
        (MODEL_DIFFICULTY_RANGE[1], 1.0),
    ] {
        assert_eq!(step(bound + 0.01 * outward), step(bound), "{bound}");
        assert_eq!(step(bound + 40.0 * outward), step(bound), "{bound}");
        assert_ne!(step(bound - 0.01 * outward), step(bound), "{bound}");
    }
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
fn a_crossing_s_moment_counts_from_the_last_review() {
    assert_eq!(ModelCrossing::AlreadyBelow.moment_ms(-7), Some(-7));
    assert_eq!(
        ModelCrossing::At { elapsed_ms: 1001 }.moment_ms(5_000),
        Some(6_001)
    );
    assert_eq!(
        ModelCrossing::At {
            elapsed_ms: MODEL_CROSSING_HORIZON_MS
        }
        .moment_ms(i64::MAX - 1),
        Some(i64::MAX)
    );
    assert_eq!(
        ModelCrossing::NotWithin {
            horizon_ms: MODEL_CROSSING_HORIZON_MS
        }
        .moment_ms(0),
        None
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
    let items = shuhari_core::model::ModelItems::from_instances(&instances);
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
        &shuhari_core::model::ModelItems::from_instances(&synthetic_instances(3, 5)),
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
            &shuhari_core::model::ModelItems::from_instances(&only_first_reviews),
            1
        ),
        Err(ModelError::FitNothing)
    );
}

#[test]
fn fitting_enough_data_trains_and_is_repeatable() {
    let items = shuhari_core::model::ModelItems::from_instances(&synthetic_instances(60, 12));
    let first = model_fit(&items, 2023).unwrap();
    assert_eq!(first.fallback, ModelFallback::None);
    assert_eq!(first.parameters.len(), 34);
    assert_ne!(first.parameters, MODEL_DEFAULT_PARAMETERS.to_vec());
    assert_eq!(model_fit(&items, 2023).unwrap(), first);
    assert!(Model::new(&first.parameters).is_ok());
}

// The loss and the best of several seeds.

/// The mean log loss over `items`' targets worked out one target at a time, each predicted through `Model::state` and `Model::recall` (the path parity test 2 holds bit-equal to the research driver), with the research package's clip.
fn loss_by_hand(instances: &[HistoryInstance], model: &Model) -> f64 {
    let items = ModelItems::from_instances(instances);
    let losses: Vec<f64> = items
        .targets()
        .iter()
        .map(|target| {
            let instance = &instances[target.instance];
            let state = model
                .state(instance.prefix(target.position).unwrap())
                .unwrap();
            let p = f64::from(model.recall(&state, instance.run().gaps_ms()[target.position]))
                .clamp(1e-6, 1.0 - 1e-6);
            if instance.reviews()[target.position].grade == Grade::Again {
                -(1.0 - p).ln()
            } else {
                -p.ln()
            }
        })
        .collect();
    losses.iter().sum::<f64>() / losses.len() as f64
}

#[test]
fn the_loss_is_the_mean_log_loss_of_every_target_predicted_from_its_history() {
    let instances = [
        instance(&[
            (0, Grade::Good),
            (DAY_MS, Grade::Good),
            (4 * DAY_MS, Grade::Again),
            (4 * DAY_MS + 10 * MINUTE_MS, Grade::Hard),
        ]),
        instance(&[(0, Grade::Again), (MINUTE_MS, Grade::Easy)]),
        instance(&[(5 * DAY_MS, Grade::Good)]),
    ];
    let model = default_model();
    let loss = model_loss(&ModelItems::from_instances(&instances), &model).unwrap();
    assert!(
        (loss - loss_by_hand(&instances, &model)).abs() < 1e-12,
        "{loss}"
    );
    // Four targets; a different model gives a different loss.
    let frozen = Model::new(&frozen_c4()).unwrap();
    let other = model_loss(&ModelItems::from_instances(&instances), &frozen).unwrap();
    assert!((other - loss_by_hand(&instances, &frozen)).abs() < 1e-12);
    assert_ne!(loss, other);
}

#[test]
fn the_loss_of_no_targets_is_refused() {
    let only_first_reviews = [instance(&[(0, Grade::Good)])];
    assert_eq!(
        model_loss(
            &ModelItems::from_instances(&only_first_reviews),
            &default_model()
        ),
        Err(ModelError::LossNothing)
    );
}

#[test]
fn fit_seeds_count_from_one_up_to_a_bound() {
    assert_eq!(model_fit_seeds(3), Ok(vec![1, 2, 3]));
    assert_eq!(model_fit_seeds(1), Ok(vec![1]));
    assert_eq!(
        model_fit_seeds(MODEL_FIT_SEEDS_MAX).unwrap().len() as u64,
        MODEL_FIT_SEEDS_MAX
    );
    assert!(matches!(
        model_fit_seeds(0),
        Err(ModelError::FitSeeds { .. })
    ));
    assert!(matches!(
        model_fit_seeds(MODEL_FIT_SEEDS_MAX + 1),
        Err(ModelError::FitSeeds { .. })
    ));
    assert_eq!(MODEL_FIT_SEEDS_MAX, 1000);
}

#[test]
fn fit_threads_are_the_cores_up_to_a_cap() {
    let n = |count| NonZeroUsize::new(count).unwrap();
    assert_eq!(model_fit_threads(n(3)), n(3));
    assert_eq!(model_fit_threads(n(64)), n(MODEL_FIT_THREADS_MAX));
    assert_eq!(MODEL_FIT_THREADS_MAX, 8);
}

/// Parameter sets for a fake fitter, and the loss of each on `items`.
struct FitVariants {
    items: ModelItems,
    defaults: Vec<f32>,
    fitted: Vec<f32>,
}

impl FitVariants {
    fn new() -> FitVariants {
        let items = ModelItems::from_instances(&synthetic_instances(60, 12));
        let fitted = model_fit(&items, 7).unwrap().parameters;
        FitVariants {
            items,
            defaults: MODEL_DEFAULT_PARAMETERS.to_vec(),
            fitted,
        }
    }

    fn loss(&self, parameters: &[f32]) -> f64 {
        model_loss(&self.items, &Model::new(parameters).unwrap()).unwrap()
    }
}

fn trained(parameters: &[f32]) -> Result<ModelFit, ModelError> {
    Ok(ModelFit {
        parameters: parameters.to_vec(),
        fallback: ModelFallback::None,
    })
}

fn threads(count: usize) -> NonZeroUsize {
    NonZeroUsize::new(count).unwrap()
}

fn loss_of(best: &ModelFitBest, seed: u64) -> Option<f64> {
    best.tried()
        .iter()
        .find(|tried| tried.seed == seed)
        .and_then(|tried| tried.trained())
        .map(|trained| trained.loss)
}

#[test]
fn the_best_of_several_seeds_is_the_lowest_loss_and_each_seed_is_reported() {
    let variants = FitVariants::new();
    assert!(variants.loss(&variants.fitted) < variants.loss(&variants.defaults));
    let best = model_fit_best(
        &variants.items,
        &[1, 2, 3],
        threads(2),
        &|| {},
        |_, seed| {
            trained(if seed == 2 {
                &variants.fitted
            } else {
                &variants.defaults
            })
        },
    )
    .unwrap();
    let chosen = best.chosen().unwrap();
    assert_eq!(chosen.seed, 2);
    let trained = chosen.trained().unwrap();
    assert_eq!(trained.parameters, variants.fitted);
    assert_eq!(trained.loss, variants.loss(&variants.fitted));
    assert_eq!(
        trained.kind,
        model_fit_kind(&Model::new(&variants.fitted).unwrap()).unwrap()
    );
    let order: Vec<u64> = best.tried().iter().map(|tried| tried.seed).collect();
    assert_eq!(order, [1, 2, 3]);
    let defaults = Some(variants.loss(&variants.defaults));
    assert_eq!([loss_of(&best, 1), loss_of(&best, 3)], [defaults, defaults]);
}

#[test]
fn a_tie_goes_to_the_lowest_seed_whatever_order_the_seeds_are_given_in() {
    let variants = FitVariants::new();
    let best = model_fit_best(
        &variants.items,
        &[9, 4, 6, 5],
        threads(3),
        &|| {},
        |_, seed| {
            trained(if seed == 9 {
                &variants.defaults
            } else {
                &variants.fitted
            })
        },
    )
    .unwrap();
    assert_eq!(best.chosen().unwrap().seed, 4);
    let order: Vec<u64> = best.tried().iter().map(|seed| seed.seed).collect();
    assert_eq!(order, [9, 4, 6, 5], "reported in the order given");
}

#[test]
fn the_best_of_one_kind_is_found_among_all_kinds() {
    use shuhari_core::model_fingerprint::ModelFitKind;
    let variants = FitVariants::new();
    // The frozen parameters are of the kind whose long-range recall keeps falling, the library's defaults of the other.
    let frozen = frozen_c4();
    let best = model_fit_best(
        &variants.items,
        &[3, 1, 2],
        threads(2),
        &|| {},
        |_, seed| {
            trained(if seed == 2 {
                &variants.defaults
            } else {
                &frozen
            })
        },
    )
    .unwrap();
    let kind_of = |seed| {
        best.tried()
            .iter()
            .find(|tried| tried.seed == seed)
            .unwrap()
            .trained()
            .unwrap()
            .kind
    };
    assert_eq!(kind_of(1), ModelFitKind::RecallKeepsFalling);
    assert_eq!(kind_of(2), ModelFitKind::RecallLevelsOff);
    let falling = best.chosen_of_kind(|kind| kind == ModelFitKind::RecallKeepsFalling);
    assert_eq!(
        falling.map(|chosen| chosen.seed),
        Some(1),
        "a tie within the kind goes to the lowest seed"
    );
    let levels = best.chosen_of_kind(|kind| kind == ModelFitKind::RecallLevelsOff);
    assert_eq!(levels.map(|chosen| chosen.seed), Some(2));
    assert_eq!(best.chosen_of_kind(|_| false), None);
    assert_eq!(best.chosen_of_kind(|_| true), best.chosen());
}

#[test]
fn a_fit_that_fell_back_is_never_chosen_and_all_falling_back_chooses_nothing() {
    let variants = FitVariants::new();
    // The fallback carries the best parameters, so only its exclusion keeps it from being chosen.
    let best = model_fit_best(&variants.items, &[1, 2], threads(2), &|| {}, |_, seed| {
        Ok(ModelFit {
            parameters: if seed == 1 {
                variants.fitted.clone()
            } else {
                variants.defaults.clone()
            },
            fallback: if seed == 1 {
                ModelFallback::Default
            } else {
                ModelFallback::None
            },
        })
    })
    .unwrap();
    assert_eq!(best.chosen().unwrap().seed, 2);
    assert_eq!(best.tried()[0].outcome, ModelSeedOutcome::FellBack);
    let none = model_fit_best(&variants.items, &[1, 2, 3], threads(2), &|| {}, |_, _| {
        Ok(ModelFit {
            parameters: variants.defaults.clone(),
            fallback: ModelFallback::Default,
        })
    })
    .unwrap();
    assert_eq!(none.chosen(), None);
    assert_eq!(none.tried().len(), 3);
}

#[test]
fn the_best_of_several_seeds_does_not_depend_on_which_fit_finishes_first() {
    let variants = FitVariants::new();
    // Earlier seeds take longer, so on several threads they finish last.
    let fit = |_: &ModelItems, seed: u64| {
        std::thread::sleep(std::time::Duration::from_millis(5 * (8 - seed)));
        trained(if seed.is_multiple_of(3) {
            &variants.fitted
        } else {
            &variants.defaults
        })
    };
    let seeds = model_fit_seeds(7).unwrap();
    let one = model_fit_best(&variants.items, &seeds, threads(1), &|| {}, fit).unwrap();
    let many = model_fit_best(&variants.items, &seeds, threads(7), &|| {}, fit).unwrap();
    assert_eq!(one, many);
    assert_eq!(many.chosen().unwrap().seed, 3);
}

#[test]
fn each_thread_of_a_fit_calls_worker_start_once_on_itself() {
    let variants = FitVariants::new();
    let started = std::sync::Mutex::new(Vec::new());
    let worker_start = || {
        started.lock().unwrap().push(std::thread::current().id());
    };
    model_fit_best(
        &variants.items,
        &[1, 2, 3, 4],
        threads(3),
        &worker_start,
        |_, _| trained(&variants.defaults),
    )
    .unwrap();
    let started = started.into_inner().unwrap();
    assert_eq!(started.len(), 3);
    let distinct: std::collections::HashSet<_> = started.iter().collect();
    assert_eq!(distinct.len(), 3, "each on a thread of its own");
    assert!(!distinct.contains(&std::thread::current().id()));
}

#[test]
fn a_seed_that_fails_is_reported_with_its_reason_and_the_others_still_count() {
    let variants = FitVariants::new();
    let mut unusable = variants.fitted.clone();
    unusable[5] = 99.0;
    let best = model_fit_best(
        &variants.items,
        &[1, 2, 3],
        threads(3),
        &|| {},
        |_, seed| match seed {
            1 => Err(ModelError::FitFailed {
                detail: "test-failure".to_string(),
            }),
            2 => trained(&unusable),
            _ => trained(&variants.defaults),
        },
    )
    .unwrap();
    assert_eq!(best.chosen().unwrap().seed, 3);
    let ModelSeedOutcome::Failed { reason } = &best.tried()[0].outcome else {
        panic!("seed 1 failed: {:?}", best.tried()[0])
    };
    assert!(reason.contains("test-failure"), "{reason}");
    assert!(
        matches!(best.tried()[1].outcome, ModelSeedOutcome::Failed { .. }),
        "parameters the model refuses are a failure"
    );
    let all = model_fit_best(&variants.items, &[1, 2], threads(2), &|| {}, |_, _| {
        Err(ModelError::FitFailed {
            detail: "test-failure".to_string(),
        })
    })
    .unwrap();
    assert_eq!(all.chosen(), None);
}

#[test]
fn bad_seed_lists_and_items_with_no_target_are_refused_before_fitting() {
    let variants = FitVariants::new();
    let never = |_: &ModelItems, _: u64| -> Result<ModelFit, ModelError> {
        panic!("nothing is fitted for a refused seed list")
    };
    for seeds in [
        vec![],
        vec![1, 2, 1],
        (1..=MODEL_FIT_SEEDS_MAX + 1).collect::<Vec<u64>>(),
    ] {
        assert!(matches!(
            model_fit_best(&variants.items, &seeds, threads(1), &|| {}, never),
            Err(ModelError::FitSeeds { .. })
        ));
    }
    let nothing = ModelItems::from_instances(&[instance(&[(0, Grade::Good)])]);
    assert_eq!(
        model_fit_best(&nothing, &[1], threads(1), &|| {}, never),
        Err(ModelError::FitNothing)
    );
}

#[test]
fn the_best_of_real_fits_is_one_of_them() {
    let variants = FitVariants::new();
    let best = model_fit_best(&variants.items, &[7, 8], threads(2), &|| {}, model_fit).unwrap();
    let chosen = best.chosen().unwrap();
    assert_eq!(
        chosen.trained().unwrap().parameters,
        model_fit(&variants.items, chosen.seed).unwrap().parameters,
        "a fit on a worker thread is the fit on this one"
    );
    let losses: Vec<f64> = best
        .tried()
        .iter()
        .map(|seed| seed.trained().unwrap().loss)
        .collect();
    assert_eq!(
        chosen.trained().unwrap().loss,
        losses.iter().copied().fold(f64::INFINITY, f64::min)
    );
}

#[test]
fn anki_and_shuhari_halves_of_one_history_give_one_state() {
    // The model reads only times and grades: the same reviews from either source give the same state.
    let model = default_model();
    let from_anki = HistoryCard::from_reviews(
        &[
            HistoryAnkiRow {
                time_ms: 0,
                kind: ANKI_KIND_LEARNING,
                ease: 3,
                factor: 0,
                ivl: 0,
                taken_ms: 0,
            },
            HistoryAnkiRow {
                time_ms: 2 * DAY_MS,
                kind: ANKI_KIND_REVIEW,
                ease: 1,
                factor: 2500,
                ivl: 2,
                taken_ms: 0,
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
            ivl: 0,
            taken_ms: 0,
        }],
        &[HistoryShuhariReview {
            review_id: "a".to_string(),
            place: 0,
            time_ms: 2 * DAY_MS,
            response: HistoryResponse::Stuck,
            guessed: false,
        }],
        &[],
    )
    .unwrap();
    assert_eq!(
        model.state(from_anki.current().unwrap().run()),
        model.state(mixed.current().unwrap().run())
    );
}

// Parity with the research package on the owner's snapshot (see `support/parity.rs`). Run with `SHUHARI_PARITY_DIR=<export dir> cargo test -p shuhari-core --test model -- --ignored --nocapture`.

fn parity_instances(export: &parity::ParityExport) -> Vec<HistoryInstance> {
    parity::instances(&parity::card_histories(export))
        .into_iter()
        .map(|(_, instance)| instance)
        .collect()
}

#[test]
#[ignore = "needs SHUHARI_PARITY_DIR: the private snapshot's export"]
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
    let items = shuhari_core::model::ModelItems::from_instances(&instances);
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
#[ignore = "needs SHUHARI_PARITY_DIR: the private snapshot's export"]
fn parity_predictions_with_the_frozen_parameters() {
    let export = parity::load();
    let instances = parity_instances(&export);
    let model = Model::new(&export.c4_parameters).unwrap();
    let items = shuhari_core::model::ModelItems::from_instances(&instances);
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
#[ignore = "needs SHUHARI_PARITY_DIR: the private snapshot's export"]
fn parity_fit_reproduces_the_frozen_parameters() {
    let export = parity::load();
    let instances = parity_instances(&export);
    let fit = model_fit(
        &shuhari_core::model::ModelItems::from_instances(&instances),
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

/// The frozen parameters' in-sample log loss on the snapshot: the core's `model_loss`, and the same mean over the research driver's predictions (the export's `p`) with the research package's clip. `research/tests/test_loss_slow.py` holds the research package's own loss to the same figure (`LOSS_FROZEN_C4`).
const PARITY_LOSS_FROZEN_C4: f64 = 0.528_094_515;

#[test]
#[ignore = "needs SHUHARI_PARITY_DIR: the private snapshot's export"]
fn parity_loss_with_the_frozen_parameters() {
    let export = parity::load();
    let instances = parity_instances(&export);
    let items = ModelItems::from_instances(&instances);
    let ours = model_loss(&items, &Model::new(&export.c4_parameters).unwrap()).unwrap();
    let theirs: Vec<f64> = export
        .targets()
        .iter()
        .map(|target| {
            let p = target.p.clamp(1e-6, 1.0 - 1e-6);
            if export.instances[target.instance].ratings[target.position] > 1 {
                -p.ln()
            } else {
                -(1.0 - p).ln()
            }
        })
        .collect();
    let theirs = theirs.iter().sum::<f64>() / theirs.len() as f64;
    println!(
        "parity 4: {} targets; core loss {ours:.9}, from the driver's predictions {theirs:.9}, |difference| {:e}",
        items.targets().len(),
        (ours - theirs).abs()
    );
    assert!((ours - theirs).abs() <= 1e-6);
    assert!((ours - PARITY_LOSS_FROZEN_C4).abs() <= 1e-6, "{ours}");
}

/// Figures for the design: with the frozen parameters, how long after a new card's reviews its predicted recall falls below 0.85. Numbers only; run with `cargo test -p shuhari-core --test model -- --ignored --nocapture report_frozen_crossings`.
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
