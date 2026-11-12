//! The threshold scheduler, mostly against a fake recall curve whose values and crossings are exact.

#[path = "support/parity.rs"]
mod parity;

use ezber_core::history::{Grade, HistoryCard, HistoryEzberReview, HistoryResponse};
use ezber_core::model::{MODEL_DEFAULT_PARAMETERS, Model, ModelCrossing};
use ezber_core::scheduler::{
    SCHEDULER_RESHOW_GAP_MAX_MS, Scheduler, SchedulerAnomaly, SchedulerAnomalyKind,
    SchedulerCandidate, SchedulerCard, SchedulerChoice, SchedulerDecision, SchedulerError,
    SchedulerMemory, SchedulerPick, SchedulerPickKind, SchedulerRecall, SchedulerThreshold,
};

/// Recall falls linearly from 1 at the review to 0 after the state's length in milliseconds.
struct CurveLinear;

impl SchedulerRecall for CurveLinear {
    type State = u64;

    fn recall(&self, length_ms: &u64, elapsed_ms: u64) -> f32 {
        (1.0 - elapsed_ms as f64 / *length_ms as f64).max(0.0) as f32
    }
}

const GAP_MS: i64 = 60_000;
const NOW_MS: i64 = 1_000_000_000;

fn threshold() -> SchedulerThreshold {
    SchedulerThreshold::new(0.5, GAP_MS).unwrap()
}

/// A card reviewed (and shown) `elapsed_ms` before `NOW_MS`, whose recall then is `1 - elapsed / length`.
fn reviewed(card_id: &str, length_ms: u64, elapsed_ms: i64) -> SchedulerCard<u64> {
    SchedulerCard {
        card_id: card_id.to_string(),
        memory: Some(SchedulerMemory {
            state: length_ms,
            last_review_ms: NOW_MS - elapsed_ms,
        }),
        last_shown_ms: Some(NOW_MS - elapsed_ms),
        new_order: 0,
    }
}

fn new_card(card_id: &str, new_order: i64) -> SchedulerCard<u64> {
    SchedulerCard {
        card_id: card_id.to_string(),
        memory: None,
        last_shown_ms: None,
        new_order,
    }
}

fn decide(cards: &[SchedulerCard<u64>]) -> SchedulerDecision {
    threshold().choose(&CurveLinear, NOW_MS, cards).unwrap()
}

fn choose(cards: &[SchedulerCard<u64>]) -> SchedulerChoice {
    let decision = decide(cards);
    assert_eq!(decision.anomalies, vec![]);
    decision.choice
}

fn choose_new(cards: &[SchedulerCard<u64>]) -> SchedulerChoice {
    threshold()
        .choose_new(&CurveLinear, NOW_MS, cards)
        .unwrap()
        .choice
}

fn nothing(next_at_ms: Option<i64>) -> SchedulerChoice {
    SchedulerChoice::Nothing { next_at_ms }
}

fn picked(choice: &SchedulerChoice) -> &str {
    match choice {
        SchedulerChoice::Card(pick) => &pick.card_id,
        SchedulerChoice::Nothing { .. } => panic!("expected a card, got {choice:?}"),
    }
}

fn candidate(card_id: &str, predicted_recall: f32) -> SchedulerCandidate {
    SchedulerCandidate {
        card_id: card_id.to_string(),
        predicted_recall,
    }
}

#[test]
fn settings_out_of_range_are_refused() {
    for value in [0.0, 1.0, -0.1, 1.5, f32::NAN] {
        assert!(matches!(
            SchedulerThreshold::new(value, GAP_MS),
            Err(SchedulerError::ThresholdInvalid { .. })
        ));
    }
    for value in [-1, SCHEDULER_RESHOW_GAP_MAX_MS + 1, i64::MAX] {
        assert_eq!(
            SchedulerThreshold::new(0.5, value),
            Err(SchedulerError::ReshowGapInvalid { value })
        );
    }
    assert!(SchedulerThreshold::new(0.5, 0).is_ok());
    assert!(SchedulerThreshold::new(0.5, SCHEDULER_RESHOW_GAP_MAX_MS).is_ok());
}

#[test]
fn recall_equal_to_the_threshold_is_not_below_it() {
    // Recall exactly 0.5 against a threshold of 0.5; one millisecond later it is below.
    let decision = decide(&[reviewed("a", 2_000_000, 1_000_000)]);
    assert_eq!(decision.choice, nothing(Some(NOW_MS + 1)));
    assert_eq!(decision.next_review_at_ms, Some(NOW_MS + 1));
    assert_eq!(picked(&choose(&[reviewed("a", 2_000_000, 1_000_001)])), "a");
}

#[test]
fn candidates_are_ranked_highest_recall_first_with_ties_by_card_id() {
    let cards = [
        reviewed("low", 1_000_000, 900_000),
        reviewed("b-tie", 1_000_000, 600_000),
        reviewed("above", 1_000_000, 100_000),
        reviewed("a-tie", 1_000_000, 600_000),
        reviewed("high", 1_000_000, 510_000),
        new_card("new", 0),
    ];
    let expected = SchedulerChoice::Card(SchedulerPick {
        card_id: "high".to_string(),
        kind: SchedulerPickKind::Review {
            predicted_recall: CurveLinear.recall(&1_000_000, 510_000),
            rank: 0,
        },
        candidates: vec![
            candidate("high", CurveLinear.recall(&1_000_000, 510_000)),
            candidate("a-tie", CurveLinear.recall(&1_000_000, 600_000)),
            candidate("b-tie", CurveLinear.recall(&1_000_000, 600_000)),
            candidate("low", CurveLinear.recall(&1_000_000, 900_000)),
        ],
    });
    let decision = decide(&cards);
    assert_eq!(decision.choice, expected);
    // "low" crossed first: 500_001 ms after its review 900_000 ms ago.
    assert_eq!(decision.next_review_at_ms, Some(NOW_MS - 399_999));
}

#[test]
fn a_card_shown_within_the_reshow_gap_waits() {
    let mut recent = reviewed("recent", 1_000_000, 900_000);
    recent.last_shown_ms = Some(NOW_MS - GAP_MS + 1);
    let mut expired = reviewed("expired", 1_000_000, 600_000);
    expired.last_shown_ms = Some(NOW_MS - GAP_MS);
    let SchedulerChoice::Card(pick) = choose(&[recent.clone(), expired]) else {
        panic!("expected a card");
    };
    assert_eq!(pick.card_id, "expired");
    assert_eq!(pick.candidates.len(), 1);
    assert_eq!(choose(&[recent]), nothing(Some(NOW_MS + 1)));
}

#[test]
fn a_review_counts_as_a_showing() {
    // Reviewed 30 s ago (in Anki, say) and below the threshold, but never shown in Ezber: it waits out the gap from the review.
    let mut card = reviewed("a", 40_000, 30_000);
    card.last_shown_ms = None;
    assert_eq!(choose(&[card.clone()]), nothing(Some(NOW_MS + 30_000)));
    card.last_shown_ms = Some(NOW_MS - 100_000);
    assert_eq!(choose(&[card]), nothing(Some(NOW_MS + 30_000)));
}

#[test]
fn a_card_reviewed_long_ago_and_never_shown_in_ezber_is_a_candidate() {
    let mut card = reviewed("a", 1_000_000, 900_000);
    card.last_shown_ms = None;
    assert_eq!(picked(&choose(&[card])), "a");
}

#[test]
fn a_new_card_is_offered_only_when_nothing_is_below_the_threshold() {
    let cards = [
        reviewed("above", 1_000_000, 100_000),
        new_card("new-late", 7),
        new_card("new-first", 3),
        new_card("new-mid", 5),
    ];
    let decision = decide(&cards);
    assert_eq!(
        decision.choice,
        SchedulerChoice::Card(SchedulerPick {
            card_id: "new-first".to_string(),
            kind: SchedulerPickKind::New,
            candidates: vec![],
        })
    );
    // The next review time comes with a new-card offer too: "above" crosses 500_001 ms after its review.
    assert_eq!(decision.next_review_at_ms, Some(NOW_MS + 400_001));
    let mut with_candidate = cards.to_vec();
    with_candidate.push(reviewed("due", 1_000_000, 600_000));
    assert_eq!(picked(&choose(&with_candidate)), "due");
}

#[test]
fn new_cards_tie_on_order_by_card_id() {
    assert_eq!(picked(&choose(&[new_card("b", 1), new_card("a", 1)])), "a");
}

#[test]
fn a_new_card_shown_within_the_reshow_gap_waits() {
    // "abandoned" was shown 10 s ago and not answered; it must not come straight back.
    let mut abandoned = new_card("abandoned", 1);
    abandoned.last_shown_ms = Some(NOW_MS - 10_000);
    assert_eq!(
        picked(&choose(&[abandoned.clone(), new_card("next", 2)])),
        "next"
    );
    let decision = decide(&[abandoned.clone()]);
    assert_eq!(decision.choice, nothing(Some(NOW_MS + 50_000)));
    assert_eq!(decision.next_review_at_ms, None);
    // A card with history that crosses sooner sets the time instead.
    let soon = reviewed("soon", 2_000_000, 999_001);
    assert_eq!(
        choose(&[abandoned.clone(), soon]),
        nothing(Some(NOW_MS + 1000))
    );
    assert_eq!(choose_new(&[abandoned]), nothing(Some(NOW_MS + 50_000)));
}

#[test]
fn a_new_card_on_demand_comes_with_the_candidates_it_overrides() {
    let cards = [
        reviewed("due", 1_000_000, 600_000),
        new_card("new-b", 2),
        new_card("new-a", 1),
    ];
    assert_eq!(
        choose_new(&cards),
        SchedulerChoice::Card(SchedulerPick {
            card_id: "new-a".to_string(),
            kind: SchedulerPickKind::New,
            candidates: vec![candidate("due", CurveLinear.recall(&1_000_000, 600_000))],
        })
    );
    assert_eq!(
        choose_new(&[reviewed("due", 1_000_000, 600_000)]),
        nothing(None)
    );
}

#[test]
fn nothing_now_names_the_earliest_moment_a_card_becomes_a_candidate() {
    // "crossing": below the threshold 1000 ms from now; never blocked by the gap.
    let crossing = reviewed("crossing", 2_000_000, 999_001);
    // "gap": below the threshold already, shown 58 s ago, so free in 2 s.
    let mut gap = reviewed("gap", 1_000_000, 900_000);
    gap.last_shown_ms = Some(NOW_MS - 58_000);
    // "both": crosses in 5000 ms, after its gap expires in 10 ms; the crossing binds.
    let mut both = reviewed("both", 2_000_000, 995_001);
    both.last_shown_ms = Some(NOW_MS - GAP_MS + 10);
    assert_eq!(
        choose(&[gap.clone(), both.clone()]),
        nothing(Some(NOW_MS + 2000))
    );
    assert_eq!(
        choose(&[gap.clone(), both.clone(), crossing]),
        nothing(Some(NOW_MS + 1000))
    );
    assert_eq!(choose(&[both]), nothing(Some(NOW_MS + 5000)));
    assert_eq!(choose(&[gap]), nothing(Some(NOW_MS + 2000)));
}

#[test]
fn a_card_whose_gap_binds_after_its_crossing() {
    // Crosses in 1000 ms, but was shown 1 s ago, so it is free only when the gap expires in 59 s.
    let mut card = reviewed("a", 2_000_000, 999_001);
    card.last_shown_ms = Some(NOW_MS - 1_000);
    assert_eq!(choose(&[card.clone()]), nothing(Some(NOW_MS + 59_000)));
    assert_eq!(
        threshold().candidate_at_ms(&CurveLinear, &card),
        Some(NOW_MS + 59_000)
    );
    assert_eq!(
        threshold().candidate_at_ms(&CurveLinear, &new_card("n", 1)),
        None
    );
}

#[test]
fn a_card_that_never_crosses_gives_no_next_time() {
    struct CurveFlat;
    impl SchedulerRecall for CurveFlat {
        type State = u64;
        fn recall(&self, _: &u64, _: u64) -> f32 {
            0.9
        }
    }
    let decision = threshold()
        .choose(&CurveFlat, NOW_MS, &[reviewed("a", 1, 1)])
        .unwrap();
    assert_eq!(decision.choice, nothing(None));
    assert_eq!(decision.next_review_at_ms, None);
}

#[test]
fn next_times_come_from_the_recall_seam_s_crossing() {
    // A caller may answer crossings itself (from a cache); the scheduler must use that answer.
    struct CurveCached;
    impl SchedulerRecall for CurveCached {
        type State = u64;
        fn recall(&self, length_ms: &u64, elapsed_ms: u64) -> f32 {
            CurveLinear.recall(length_ms, elapsed_ms)
        }
        fn crossing(&self, _: &u64, _: f32) -> ModelCrossing {
            ModelCrossing::At {
                elapsed_ms: 123_456_789,
            }
        }
    }
    let card = reviewed("a", 2_000_000, 999_001);
    assert_eq!(
        threshold()
            .choose(&CurveCached, NOW_MS, &[card])
            .unwrap()
            .choice,
        nothing(Some(NOW_MS - 999_001 + 123_456_789))
    );
}

#[test]
fn no_cards_means_nothing_ever() {
    let decision = decide(&[]);
    assert_eq!(decision.choice, nothing(None));
    assert_eq!(decision.next_review_at_ms, None);
    assert_eq!(choose_new(&[]), nothing(None));
}

#[test]
fn the_decision_does_not_depend_on_input_order() {
    let mut late_review = reviewed("g", 1_000, 0);
    late_review.memory.as_mut().unwrap().last_review_ms = NOW_MS + 9;
    let mut late_shown = reviewed("h", 1_000_000, 700_000);
    late_shown.last_shown_ms = Some(NOW_MS + 3);
    let cards = [
        reviewed("c", 1_000_000, 700_000),
        reviewed("a", 1_000_000, 700_000),
        reviewed("b", 1_000_000, 800_000),
        reviewed("d", 1_000_000, 100_000),
        new_card("e", 1),
        new_card("f", 1),
        late_review,
        late_shown,
    ];
    let expected = decide(&cards);
    let expected_new = threshold()
        .choose_new(&CurveLinear, NOW_MS, &cards)
        .unwrap();
    assert_eq!(expected.anomalies.len(), 2);
    let mut permutation = cards.to_vec();
    // Every rotation and its reverse: enough orders to catch a dependence on position.
    for _ in 0..cards.len() {
        permutation.rotate_left(1);
        for order in [
            permutation.clone(),
            permutation.iter().rev().cloned().collect(),
        ] {
            assert_eq!(decide(&order), expected);
            assert_eq!(
                threshold()
                    .choose_new(&CurveLinear, NOW_MS, &order)
                    .unwrap(),
                expected_new
            );
        }
    }
    let nothing_now = [
        reviewed("x", 1_000_000, 100_000),
        reviewed("y", 1_000_000, 200_000),
    ];
    let reversed: Vec<_> = nothing_now.iter().rev().cloned().collect();
    assert_eq!(decide(&nothing_now), decide(&reversed));
}

#[test]
fn a_card_listed_twice_is_refused() {
    assert_eq!(
        threshold().choose(
            &CurveLinear,
            NOW_MS,
            &[new_card("a", 1), reviewed("a", 1_000, 10)]
        ),
        Err(SchedulerError::CardDuplicate {
            card_id: "a".to_string()
        })
    );
}

#[test]
fn times_after_now_are_anomalies_that_do_not_stop_scheduling() {
    // "ahead" was reviewed 5 ms in the future (a device with a fast clock): it counts as just reviewed and is reported.
    let mut ahead = reviewed("ahead", 1_000, 0);
    ahead.memory.as_mut().unwrap().last_review_ms = NOW_MS + 5;
    ahead.last_shown_ms = None;
    // "shown" was shown 7 ms in the future.
    let mut shown = reviewed("shown", 1_000_000, 900_000);
    shown.last_shown_ms = Some(NOW_MS + 7);
    let due = reviewed("due", 1_000_000, 600_000);
    let decision = decide(&[shown.clone(), due, ahead.clone()]);
    assert_eq!(picked(&decision.choice), "due");
    let SchedulerChoice::Card(pick) = &decision.choice else {
        unreachable!()
    };
    assert_eq!(pick.candidates.len(), 1);
    assert_eq!(
        decision.anomalies,
        vec![
            SchedulerAnomaly {
                card_id: "ahead".to_string(),
                kind: SchedulerAnomalyKind::ReviewAfterNow,
                time_ms: NOW_MS + 5,
                now_ms: NOW_MS,
            },
            SchedulerAnomaly {
                card_id: "shown".to_string(),
                kind: SchedulerAnomalyKind::ShownAfterNow,
                time_ms: NOW_MS + 7,
                now_ms: NOW_MS,
            },
        ]
    );
    // Alone, each becomes a candidate normally later: "ahead" when the gap from its review ends, "shown" when the gap from its showing does.
    let alone = decide(&[ahead.clone()]);
    assert_eq!(alone.choice, nothing(Some(NOW_MS + 5 + GAP_MS)));
    assert_eq!(alone.anomalies.len(), 1);
    assert_eq!(choose_new(&[shown.clone()]), nothing(None));
    assert_eq!(decide(&[shown]).choice, nothing(Some(NOW_MS + 7 + GAP_MS)));
    assert_eq!(
        threshold()
            .choose_new(&CurveLinear, NOW_MS, &[ahead])
            .unwrap()
            .anomalies
            .len(),
        1
    );
}

#[test]
fn extreme_times_do_not_overflow() {
    let scheduler = SchedulerThreshold::new(0.5, SCHEDULER_RESHOW_GAP_MAX_MS).unwrap();
    // Reviewed at the start of time, decided at its end: recall 0, a candidate.
    let ancient = SchedulerCard {
        card_id: "ancient".to_string(),
        memory: Some(SchedulerMemory {
            state: 1_000,
            last_review_ms: i64::MIN,
        }),
        last_shown_ms: None,
        new_order: 0,
    };
    assert_eq!(
        picked(
            &scheduler
                .choose(&CurveLinear, i64::MAX, &[ancient])
                .unwrap()
                .choice
        ),
        "ancient"
    );
    // Shown just before the end of time: its gap expiry saturates.
    let mut late = new_card("late", i64::MAX);
    late.last_shown_ms = Some(i64::MAX - 10);
    let mut late_reviewed = late.clone();
    late_reviewed.card_id = "late-reviewed".to_string();
    late_reviewed.memory = Some(SchedulerMemory {
        state: 1_000,
        last_review_ms: i64::MAX - 10,
    });
    let decision = scheduler
        .choose(&CurveLinear, i64::MAX - 20, &[late, late_reviewed])
        .unwrap();
    assert_eq!(decision.choice, nothing(Some(i64::MAX)));
    assert_eq!(decision.next_review_at_ms, Some(i64::MAX));
    assert_eq!(decision.anomalies.len(), 3);
}

#[test]
fn the_real_model_schedules_a_failed_card_after_the_gap() {
    // Default FSRS-7 parameters: a new card failed on first sight crosses 0.85 after about 10 s, so a 60 s gap binds.
    let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
    let scheduler = SchedulerThreshold::new(0.85, GAP_MS).unwrap();
    let card = |card_id: &str, grades: &[(i64, Grade)]| {
        let reviews: Vec<HistoryEzberReview> = grades
            .iter()
            .enumerate()
            .map(|(index, &(time_ms, grade))| HistoryEzberReview {
                review_id: format!("{card_id}-{index}"),
                seq: index as i64,
                time_ms,
                response: HistoryResponse::Graded(grade),
                guessed: false,
            })
            .collect();
        let history = HistoryCard::from_reviews(&[], &reviews, &[]).unwrap();
        let instance = history.current().unwrap();
        SchedulerCard {
            card_id: card_id.to_string(),
            memory: Some(SchedulerMemory {
                state: model.state(instance.run()).unwrap(),
                last_review_ms: instance.last_review_ms(),
            }),
            last_shown_ms: Some(instance.last_review_ms()),
            new_order: 0,
        }
    };
    let failed = card("failed", &[(NOW_MS - 5_000, Grade::Again)]);
    let decision = scheduler
        .choose(&model, NOW_MS, std::slice::from_ref(&failed))
        .unwrap();
    assert_eq!(decision.choice, nothing(Some(NOW_MS - 5_000 + GAP_MS)));
    let later = scheduler
        .choose(&model, NOW_MS + 2 * GAP_MS, std::slice::from_ref(&failed))
        .unwrap();
    assert_eq!(picked(&later.choice), "failed");
    let known = card("known", &[(0, Grade::Good), (3 * 86_400_000, Grade::Good)]);
    let ModelCrossing::At { elapsed_ms } =
        model.crossing_time(&known.memory.as_ref().unwrap().state, 0.85)
    else {
        panic!("no crossing");
    };
    let both = scheduler
        .choose(&model, NOW_MS + 2 * GAP_MS, &[known, failed])
        .unwrap();
    assert_eq!(picked(&both.choice), "failed");
    assert_eq!(both.next_review_at_ms, Some(NOW_MS - 5_000 + GAP_MS));
    assert!(3 * 86_400_000 + elapsed_ms as i64 > NOW_MS);
}

/// A report, not a check: the scheduler on the owner's snapshot with the frozen parameters, at the last review plus an hour. Run with `EZBER_PARITY_DIR=<export dir> cargo test -p ezber-core --test scheduler -- --ignored --nocapture`.
#[test]
#[ignore = "a report; needs EZBER_PARITY_DIR: the private snapshot's export"]
fn report_snapshot_scheduler() {
    let export = parity::load();
    let model = Model::new(&export.c4_parameters).unwrap();
    let now_ms = export.last_review_ms + 3_600_000;
    let histories = parity::card_histories(&export);
    let live: Vec<&parity::ParityCardHistory> = histories.iter().filter(|card| card.live).collect();
    let cards: Vec<SchedulerCard<_>> = live
        .iter()
        .map(|card| SchedulerCard {
            card_id: format!("anki:{}", card.card_id),
            memory: card.history.current().map(|instance| SchedulerMemory {
                state: model.state(instance.run()).unwrap(),
                last_review_ms: instance.last_review_ms(),
            }),
            last_shown_ms: None,
            new_order: card.card_id,
        })
        .collect();
    let mut recalls: Vec<f32> = cards
        .iter()
        .filter_map(|card| card.memory.as_ref())
        .map(|memory| {
            model.recall(
                &memory.state,
                u64::try_from(now_ms - memory.last_review_ms).unwrap(),
            )
        })
        .collect();
    recalls.sort_by(f32::total_cmp);
    assert!(!recalls.is_empty());
    assert!(recalls.iter().all(|&recall| recall > 0.0 && recall < 1.0));
    let below = |threshold: f32| recalls.iter().filter(|&&recall| recall < threshold).count();
    println!(
        "live cards {}, with a current history {}, without {}",
        cards.len(),
        recalls.len(),
        cards.len() - recalls.len()
    );
    println!("below 0.85: {}; below 0.90: {}", below(0.85), below(0.90));
    let deciles: Vec<String> = (0..=10)
        .map(|decile| format!("{:.4}", recalls[(recalls.len() - 1) * decile / 10]))
        .collect();
    println!("predicted recall at deciles 0..=10: {}", deciles.join(" "));
    let decision = SchedulerThreshold::new(0.85, 60_000)
        .unwrap()
        .choose(&model, now_ms, &cards)
        .unwrap();
    assert_eq!(decision.anomalies, vec![]);
    match &decision.choice {
        SchedulerChoice::Card(pick) => {
            if let SchedulerPickKind::Review { .. } = pick.kind {
                assert_eq!(pick.candidates.len(), below(0.85));
            }
            println!(
                "SchedulerThreshold(0.85, 60 s) picks {} as {:?} from {} candidates; first five {:?}",
                pick.card_id,
                pick.kind,
                pick.candidates.len(),
                &pick.candidates[..pick.candidates.len().min(5)]
            )
        }
        SchedulerChoice::Nothing { next_at_ms } => {
            println!("SchedulerThreshold(0.85, 60 s) has nothing until {next_at_ms:?}")
        }
    }
    println!(
        "next review at {:?} (now {now_ms})",
        decision.next_review_at_ms
    );
}
