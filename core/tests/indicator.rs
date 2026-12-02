//! The usefulness indicator: κ and the day's gain against hand-checked values and a finer integration, the reference rate, each level's boundary, what counts and what does not, the cost of waiting and its half, decks, and a week away replayed through the session.

mod support;

use shuhari_core::answer_time::{AnswerSeconds, AnswerSecondsSource};
use shuhari_core::deck_cost::DeckCost;
use shuhari_core::efficiency::{
    EfficiencyKeyPart, EfficiencyNotReady, EfficiencyReference, EfficiencyReferenceNone,
    EfficiencyUnsupported,
};
use shuhari_core::event::EventRevealButton;
use shuhari_core::history::{Grade, HistoryInstance, HistoryReview};
use shuhari_core::indicator::{
    INDICATOR_HALF_LISTED_MAX, INDICATOR_KAPPA_EXPONENT, INDICATOR_LONG_RANGE_DUE_DAYS,
    INDICATOR_PANEL_FIRST_DAYS, INDICATOR_REFERENCE_CARDS_MIN, INDICATOR_URGENT_MINUTES_MIN,
    Indicator, IndicatorAmounts, IndicatorBand, IndicatorCrossing, IndicatorDay, IndicatorDeck,
    IndicatorDeckIntake, IndicatorEarly, IndicatorEfficiency, IndicatorEfficiencyInput,
    IndicatorInput, IndicatorLevel, IndicatorMemory, IndicatorMinimum, IndicatorNewIntake,
    IndicatorReference, IndicatorReferenceKind, IndicatorReferenceUnknown, IndicatorReturning,
    IndicatorSettings, IndicatorUnfinished, indicator_cost_day, indicator_crossing, indicator_day,
    indicator_due, indicator_integrate, indicator_kappa, indicator_level, indicator_read,
    indicator_reference,
};
use shuhari_core::model::{
    MODEL_DAY_MS, MODEL_DEFAULT_PARAMETERS, Model, ModelCrossing, ModelState,
};
use shuhari_core::scheduler::{
    SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES, SCHEDULER_NEW_CARD_FIRST_DAY_MS, SchedulerAsk,
    SchedulerCard, SchedulerChoice, SchedulerIntake, SchedulerIntakeCost, SchedulerIntakeState,
    SchedulerKind, SchedulerMemory, SchedulerOffer, SchedulerOffered, SchedulerPaced,
    SchedulerPhase, SchedulerSurvey, SchedulerWait, SchedulerWaiting,
};
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::study::{StudyCounted, StudyLog};
use support::{AnkiFixture, ClockManual, SessionScene};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = MODEL_DAY_MS;
const NOW_MS: i64 = 1_800_000_000_000;
const GAP_MS: i64 = 60_000;

fn model() -> Model {
    Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap()
}

/// The state after reviews at the given offsets from the first, with their grades.
fn state_of(model: &Model, reviews: &[(i64, Grade)]) -> ModelState {
    let mut instance = HistoryInstance::new(HistoryReview {
        time_ms: 0,
        grade: reviews[0].1,
    });
    for &(time_ms, grade) in &reviews[1..] {
        instance = instance.extended(HistoryReview { time_ms, grade }).unwrap();
    }
    model.state(instance.run()).unwrap()
}

/// Answer seconds of a minute for either outcome: every card is exactly one minute's work.
fn minute_each() -> AnswerSeconds {
    AnswerSeconds {
        recalled: 60.0,
        not_recalled: 60.0,
        source: AnswerSecondsSource::Measured,
        observations_recalled: 1_000,
        observations_not_recalled: 1_000,
    }
}

fn answer(recalled: f64, not_recalled: f64) -> AnswerSeconds {
    AnswerSeconds {
        recalled,
        not_recalled,
        source: AnswerSecondsSource::Measured,
        observations_recalled: 1_000,
        observations_not_recalled: 1_000,
    }
}

fn settings() -> IndicatorSettings {
    IndicatorSettings {
        amount_min_minutes: 2.0,
        amount_max_minutes: 30.0,
        urgent_reference_multiple: 1.5,
        reshow_gap_ms: GAP_MS,
        efficiency_good: 0.9,
        efficiency_fair: 0.7,
        efficiency_low: 0.4,
    }
}

fn intake() -> SchedulerIntakeState {
    SchedulerIntakeState {
        study_minutes: 0.0,
        study_counted_minutes: 0.0,
        target_minutes: 20.0,
        admitted: true,
        new_fit: 0,
        new_fit_minutes: 0.0,
        admits_at_ms: None,
        cheapest_ms: None,
        room_ms: 20 * 60_000,
        learning_cards: 0,
        learning_minutes: 0.0,
        learning_active_cards: 0,
        learning_active_minutes: 0.0,
    }
}

fn survey(offered: Vec<SchedulerOffered>, waiting: Vec<SchedulerWaiting>) -> SchedulerSurvey {
    SchedulerSurvey {
        now_ms: NOW_MS,
        offered,
        waiting,
        anomalies: Vec::new(),
        intake: intake(),
    }
}

fn offer(card_id: &str, offer: SchedulerOffer) -> SchedulerOffered {
    SchedulerOffered {
        card_id: card_id.to_string(),
        offer,
    }
}

fn wait(
    card_id: &str,
    wait: SchedulerWait,
    until_ms: Option<i64>,
    recall: Option<f32>,
) -> SchedulerWaiting {
    SchedulerWaiting {
        card_id: card_id.to_string(),
        wait,
        until_ms,
        kind: match recall {
            Some(predicted_recall) => SchedulerKind::Reviewed { predicted_recall },
            None => SchedulerKind::New,
        },
    }
}

/// A due card: passed once `days` days before now, so its memory and its recall now are the model's.
struct DueCard {
    card_id: String,
    memory: IndicatorMemory,
    recall: f32,
}

fn due_card(model: &Model, card_id: &str, reviews: &[(i64, Grade)], last_ago_ms: i64) -> DueCard {
    let state = state_of(model, reviews);
    let last_review_ms = NOW_MS - last_ago_ms;
    DueCard {
        card_id: card_id.to_string(),
        memory: IndicatorMemory {
            card_id: card_id.to_string(),
            state,
            last_review_ms,
            due_since_ms: model
                .crossing_time(&state, 0.9)
                .moment_ms(last_review_ms)
                .unwrap(),
        },
        recall: model.recall(&state, last_ago_ms as u64),
    }
}

fn due_offer(card: &DueCard) -> SchedulerOffered {
    offer(
        &card.card_id,
        SchedulerOffer::Due {
            predicted_recall: card.recall,
        },
    )
}

fn read(
    model: &Model,
    survey: &SchedulerSurvey,
    memories: &[IndicatorMemory],
    answer: AnswerSeconds,
    reference: IndicatorReference,
) -> Indicator {
    indicator_read(&IndicatorInput {
        survey,
        model,
        memories,
        settings: settings(),
        answer,
        reference,
        decks: &[],
        efficiency: IndicatorEfficiencyInput::NotReady(&EfficiencyNotReady::Absent),
        minimum: IndicatorMinimum::Setting,
    })
    .unwrap()
}

fn unknown(cards: usize) -> IndicatorReference {
    IndicatorReference::Unknown {
        cards,
        kind: IndicatorReferenceKind::Collection,
        why: IndicatorReferenceUnknown::TooFew,
    }
}

fn known(u_ref: f64) -> IndicatorReference {
    IndicatorReference::Known {
        u_ref,
        cards: 100,
        kind: IndicatorReferenceKind::Collection,
    }
}

#[test]
fn kappa_is_the_stability_over_two_days_to_the_minus_0_27_floored_at_a_day() {
    assert_eq!(INDICATOR_KAPPA_EXPONENT, -0.27);
    assert_eq!(indicator_kappa(2.0), 1.0);
    // By hand: 2^0.27 = 1.20580..., 10^-0.27 = 0.53703...
    assert!((indicator_kappa(1.0) - 1.205_807_828).abs() < 1e-8);
    assert!((indicator_kappa(20.0) - 0.537_031_796).abs() < 1e-8);
    // The floor: a card seen minutes ago weighs as one of a day.
    assert_eq!(indicator_kappa(0.01), indicator_kappa(1.0));
    assert_eq!(indicator_kappa(1.0 - 1e-12), indicator_kappa(1.0));
    assert!(indicator_kappa(1.0 + 1e-6) < indicator_kappa(1.0));
}

#[test]
fn the_integral_matches_closed_forms_including_a_steep_power_curve() {
    assert_eq!(INDICATOR_PANEL_FIRST_DAYS, 1e-5);
    assert!((indicator_integrate(|_| 1.0, 1.0) - 1.0).abs() < 1e-15);
    assert_eq!(indicator_integrate(|_| 1.0, 0.0), 0.0);
    assert!((indicator_integrate(|x| x * x, 1.0) - 1.0 / 3.0).abs() < 1e-15);
    assert!((indicator_integrate(|x| x, 1e-6) - 0.5e-12).abs() < 1e-24);
    // A power forgetting curve (1 + x/s)^-d over a day: s/(1-d) * ((1 + 1/s)^(1-d) - 1). With s a minute it falls by half in about three minutes.
    for (s, d) in [
        (1.0 / 1_440.0, 0.5_f64),
        (0.1, 0.5),
        (3.0, 0.2),
        (1e-4, 0.9),
    ] {
        let exact: f64 = s / (1.0 - d) * ((1.0 + 1.0 / s).powf(1.0 - d) - 1.0);
        let got = indicator_integrate(|x: f64| (1.0 + x / s).powf(-d), 1.0);
        assert!(
            (got - exact).abs() < 1e-9 * exact.max(1.0),
            "s {s}, d {d}: {got} against {exact}"
        );
    }
}

/// A different rule for comparison: composite Simpson, eight intervals to a panel, on panels from a thousandth of a second growing by a tenth each: about 1,700 points against the indicator's 144.
fn integrate_fine(f: impl Fn(f64) -> f64, len: f64) -> f64 {
    let (mut total, mut start, mut end) = (0.0, 0.0, 1e-8_f64);
    loop {
        let step = (end - start) / 8.0;
        let mut panel = f(start) + f(end);
        for index in 1..8 {
            panel += if index % 2 == 1 { 4.0 } else { 2.0 } * f(start + step * index as f64);
        }
        total += panel * step / 3.0;
        if end >= len {
            return total;
        }
        start = end;
        end = (end * 1.1).min(len);
    }
}

fn recall_days(model: &Model, state: &ModelState, elapsed_ms: u64, days: f64) -> f64 {
    f64::from(model.recall(state, elapsed_ms + (days * DAY_MS as f64).round() as u64))
}

#[test]
fn a_day_s_gain_is_the_mixture_over_again_and_good_less_no_review_and_its_cost_is_kappa_times_it() {
    let model = model();
    let cases: [(&[(i64, Grade)], i64); 5] = [
        (&[(0, Grade::Good)], 4 * DAY_MS),
        (&[(0, Grade::Again)], MINUTE_MS),
        (&[(0, Grade::Good), (3 * DAY_MS, Grade::Good)], 20 * DAY_MS),
        (
            &[
                (0, Grade::Good),
                (3 * DAY_MS, Grade::Good),
                (20 * DAY_MS, Grade::Again),
            ],
            2 * HOUR_MS,
        ),
        (&[(0, Grade::Good), (3 * DAY_MS, Grade::Good)], 900 * DAY_MS),
    ];
    for (reviews, elapsed_ms) in cases {
        let state = state_of(&model, reviews);
        let elapsed = elapsed_ms as u64;
        let day = indicator_day(&model, &state, elapsed).unwrap();
        let recall = f64::from(model.recall(&state, elapsed));
        let again = model.state_after(&state, elapsed, Grade::Again).unwrap();
        let good = model.state_after(&state, elapsed, Grade::Good).unwrap();
        // The composition, each curve integrated on its own.
        let by_parts = (1.0 - recall)
            * indicator_integrate(|x| recall_days(&model, &again, 0, x), 1.0)
            + recall * indicator_integrate(|x| recall_days(&model, &good, 0, x), 1.0)
            - indicator_integrate(|x| recall_days(&model, &state, elapsed, x), 1.0);
        assert_eq!(day.recall, recall);
        assert!((day.gain_card_days - by_parts).abs() < 1e-12, "{reviews:?}");
        assert_eq!(
            day.cost_card_days,
            indicator_kappa(f64::from(state.stability())) * day.gain_card_days
        );
        // A finer integration agrees within a millionth of a card-day.
        let fine = integrate_fine(
            |x| {
                (1.0 - recall) * recall_days(&model, &again, 0, x)
                    + recall * recall_days(&model, &good, 0, x)
                    - recall_days(&model, &state, elapsed, x)
            },
            1.0,
        );
        assert!(
            (day.gain_card_days - fine).abs() < 1e-6,
            "{reviews:?}: {} against {fine}",
            day.gain_card_days
        );
        assert!(
            day.gain_card_days > 0.0,
            "{reviews:?}: a review never loses recall here"
        );
    }
}

#[test]
fn a_card_s_crossing_value_is_taken_when_it_comes_due_but_not_inside_its_re_show_gap() {
    let model = model();
    let state = state_of(&model, &[(0, Grade::Good)]);
    let last_ms = NOW_MS;
    let crossing = model.crossing_time(&state, 0.85);
    let ModelCrossing::At { elapsed_ms } = crossing else {
        panic!("{crossing:?}")
    };
    let at = indicator_crossing(&model, &state, last_ms, crossing, GAP_MS)
        .unwrap()
        .unwrap();
    assert_eq!(at.at_ms, last_ms + elapsed_ms as i64);
    assert_eq!(at.day, indicator_day(&model, &state, elapsed_ms).unwrap());
    // Below it at once (after a failure): at the end of the gap.
    let failed = state_of(&model, &[(0, Grade::Good), (3 * DAY_MS, Grade::Again)]);
    let at = indicator_crossing(
        &model,
        &failed,
        last_ms,
        ModelCrossing::AlreadyBelow,
        GAP_MS,
    )
    .unwrap()
    .unwrap();
    assert_eq!(at.at_ms, last_ms + GAP_MS);
    assert_eq!(
        at.day,
        indicator_day(&model, &failed, GAP_MS as u64).unwrap()
    );
    // Never within the horizon: no value.
    let never = ModelCrossing::NotWithin { horizon_ms: 1 };
    assert_eq!(
        indicator_crossing(&model, &state, last_ms, never, GAP_MS).unwrap(),
        None
    );
}

fn crossing_with(cost: f64, recall: f64) -> IndicatorCrossing {
    IndicatorCrossing {
        at_ms: 0,
        day: IndicatorDay {
            recall,
            gain_card_days: cost,
            cost_card_days: cost,
        },
    }
}

#[test]
fn the_reference_is_the_median_rate_at_the_crossings_and_unknown_under_thirty_cards() {
    assert_eq!(INDICATOR_REFERENCE_CARDS_MIN, 30);
    let minute = minute_each();
    // 31 cards costing 1, 2, ... 31 card-days at a minute each: the median rate is 16.
    let odd: Vec<IndicatorCrossing> = (1..=31)
        .map(|cost| crossing_with(cost as f64, 0.85))
        .collect();
    assert_eq!(
        indicator_reference(&odd, &minute, IndicatorReferenceKind::Collection),
        IndicatorReference::Known {
            u_ref: 16.0,
            cards: 31,
            kind: IndicatorReferenceKind::Collection
        }
    );
    // Thirty: the mean of the middle two; in any order.
    let mut even: Vec<IndicatorCrossing> = odd[..30].to_vec();
    even.reverse();
    assert_eq!(
        indicator_reference(&even, &minute, IndicatorReferenceKind::Collection),
        IndicatorReference::Known {
            u_ref: 15.5,
            cards: 30,
            kind: IndicatorReferenceKind::Collection
        }
    );
    // Twenty-nine: unknown.
    assert_eq!(
        indicator_reference(&odd[..29], &minute, IndicatorReferenceKind::Collection),
        unknown(29)
    );
    assert_eq!(
        indicator_reference(&[], &minute, IndicatorReferenceKind::Collection),
        unknown(0)
    );
    // The rate divides by each card's expected minutes at its own recall: here all at 0.5 between 30 and 90 seconds, a minute.
    let halves: Vec<IndicatorCrossing> = (1..=31)
        .map(|cost| crossing_with(cost as f64, 0.5))
        .collect();
    assert_eq!(
        indicator_reference(
            &halves,
            &answer(30.0, 90.0),
            IndicatorReferenceKind::Collection
        ),
        IndicatorReference::Known {
            u_ref: 16.0,
            cards: 31,
            kind: IndicatorReferenceKind::Collection
        }
    );
    // Slower answers, a lower rate.
    assert_eq!(
        indicator_reference(
            &odd,
            &answer(120.0, 120.0),
            IndicatorReferenceKind::Collection
        ),
        IndicatorReference::Known {
            u_ref: 8.0,
            cards: 31,
            kind: IndicatorReferenceKind::Collection
        }
    );
}

#[test]
fn each_level_boundary_falls_where_the_rule_says() {
    assert_eq!(INDICATOR_URGENT_MINUTES_MIN, 1.0);
    let level = |memory_saving_minutes, urgent_minutes, new_fit_minutes| {
        indicator_level(
            &IndicatorAmounts {
                memory_saving_minutes,
                urgent_minutes,
                urgent_judged: true,
                new_fit_minutes,
                early: None,
                new_intake: IndicatorNewIntake::Admitted,
            },
            &settings(),
            IndicatorMinimum::Setting,
        )
    };
    // Urgent work: exactly a minute is enough.
    assert_eq!(level(1.0, 1.0, 0.0), IndicatorLevel::WorkNow);
    assert_eq!(
        level(1.5, 1.0_f64.next_down(), 0.0),
        IndicatorLevel::BelowGood
    );
    // Memory-saving work: more than the maximum is work now, exactly the maximum a good time.
    assert_eq!(level(30.0, 0.0, 0.0), IndicatorLevel::GoodTime);
    assert_eq!(level(30.0_f64.next_up(), 0.0, 0.0), IndicatorLevel::WorkNow);
    // Exactly the minimum is a good time; just under is not.
    assert_eq!(level(2.0, 0.0, 0.0), IndicatorLevel::GoodTime);
    assert_eq!(
        level(2.0_f64.next_down(), 0.0, 0.0),
        IndicatorLevel::BelowGood
    );
    // New cards that fit: exactly the minimum.
    assert_eq!(level(0.0, 0.0, 2.0), IndicatorLevel::GoodTime);
    assert_eq!(
        level(0.0, 0.0, 2.0_f64.next_down()),
        IndicatorLevel::BelowGood
    );
    // Not summed: under the minimum each, below good together.
    assert_eq!(level(1.5, 0.0, 1.5), IndicatorLevel::BelowGood);
}

#[test]
fn urgent_minutes_are_the_due_cards_at_or_above_the_cut_off_and_exactly_one_minute_is_work_now() {
    let model = model();
    let card = due_card(&model, "anki:1", &[(0, Grade::Good)], 6 * DAY_MS);
    let survey = survey(vec![due_offer(&card)], vec![]);
    let memories = [card.memory.clone()];
    let base = read(&model, &survey, &memories, minute_each(), unknown(3));
    let u = base.due[0].u;
    assert_eq!(base.due[0].minutes, 1.0);
    assert_eq!(u, base.due[0].day.cost_card_days);
    // With no reference, nothing is urgent, however large U is.
    assert_eq!(
        (base.amounts.urgent_minutes, base.urgent_cutoff()),
        (0.0, None)
    );
    assert_eq!(base.level, IndicatorLevel::BelowGood);
    // The cut-off at exactly U (a multiple of 1 of a reference of U): urgent, a minute of it, work now.
    let with_multiple_one = |reference| {
        indicator_read(&IndicatorInput {
            survey: &survey,
            model: &model,
            memories: &memories,
            settings: IndicatorSettings {
                urgent_reference_multiple: 1.0,
                ..settings()
            },
            answer: minute_each(),
            reference,
            decks: &[],
            efficiency: IndicatorEfficiencyInput::NotReady(&EfficiencyNotReady::Absent),
            minimum: IndicatorMinimum::Setting,
        })
        .unwrap()
    };
    let at = with_multiple_one(known(u));
    assert_eq!(at.urgent_cutoff(), Some(u));
    assert!(at.due[0].urgent);
    assert_eq!((at.amounts.urgent_minutes, at.urgent_cards), (1.0, 1));
    assert_eq!(at.level, IndicatorLevel::WorkNow);
    // Due for under a week: work now, without the caveat.
    assert!(!at.caveat_long_range);
    // Just above U: not urgent.
    let above = with_multiple_one(known(u.next_up()));
    assert!(!above.due[0].urgent);
    assert_eq!(above.amounts.urgent_minutes, 0.0);
    assert_eq!(above.level, IndicatorLevel::BelowGood);
    assert!(!above.caveat_long_range);
    // The setting multiplies the reference.
    assert_eq!(
        read(&model, &survey, &memories, minute_each(), known(2.0)).urgent_cutoff(),
        Some(3.0)
    );
    // Well under: urgent.
    let under = read(&model, &survey, &memories, minute_each(), known(u / 3.0));
    assert_eq!(
        (under.amounts.urgent_minutes, under.level),
        (1.0, IndicatorLevel::WorkNow)
    );
}

#[test]
fn returning_cards_on_offer_count_as_minutes_but_never_as_urgent() {
    let model = model();
    let offered = vec![
        offer(
            "anki:1",
            SchedulerOffer::LapseReturn {
                predicted_recall: 0.2,
                failed_ms: NOW_MS - 11 * MINUTE_MS,
            },
        ),
        offer(
            "anki:2",
            SchedulerOffer::Learning {
                predicted_recall: 0.1,
                due_ms: NOW_MS,
            },
        ),
        offer(
            "anki:3",
            SchedulerOffer::LearningConfirm {
                predicted_recall: 0.5,
                due_ms: NOW_MS,
            },
        ),
        offer(
            "anki:4",
            SchedulerOffer::LearningFollowup {
                predicted_recall: 0.7,
                due_ms: NOW_MS,
            },
        ),
    ];
    let indicator = read(
        &model,
        &survey(offered, vec![]),
        &[],
        answer(6.0, 18.0),
        known(1e-12),
    );
    let minutes = [0.2_f32, 0.1, 0.5, 0.7]
        .map(|recall| (f64::from(recall) * 6.0 + (1.0 - f64::from(recall)) * 18.0) / 60.0);
    assert!((indicator.amounts.memory_saving_minutes - minutes.iter().sum::<f64>()).abs() < 1e-12);
    assert_eq!(indicator.memory_saving_cards, 4);
    assert_eq!(
        (indicator.amounts.urgent_minutes, indicator.urgent_cards),
        (0.0, 0)
    );
    assert!(indicator.due.is_empty());
    assert_eq!(indicator.cost_day_card_days, 0.0);
}

#[test]
fn held_waiting_and_new_cards_count_for_nothing_but_are_held_in_memory() {
    let model = model();
    let waiting = vec![
        wait(
            "anki:1",
            SchedulerWait::LearningHold {
                confirmed_ms: NOW_MS - HOUR_MS,
            },
            Some(NOW_MS + 11 * HOUR_MS),
            Some(0.95),
        ),
        wait(
            "anki:2",
            SchedulerWait::RecallHigh,
            Some(NOW_MS + DAY_MS),
            Some(0.98),
        ),
        wait(
            "anki:3",
            SchedulerWait::ReshowGap,
            Some(NOW_MS + 30_000),
            Some(0.3),
        ),
        wait("anki:4", SchedulerWait::Intake, None, None),
    ];
    let offered = vec![offer("anki:5", SchedulerOffer::New { order: 1 })];
    let indicator = read(
        &model,
        &survey(offered, waiting),
        &[],
        minute_each(),
        known(1e-12),
    );
    assert_eq!(
        indicator.amounts,
        IndicatorAmounts {
            memory_saving_minutes: 0.0,
            urgent_minutes: 0.0,
            urgent_judged: true,
            new_fit_minutes: 0.0,
            early: None,
            new_intake: IndicatorNewIntake::Admitted,
        }
    );
    assert_eq!(indicator.memory_saving_cards, 0);
    assert_eq!(indicator.level, IndicatorLevel::BelowGood);
    assert_eq!(indicator.unfinished, None);
    // The held card is no returning card soon; the cards waiting are held in memory.
    assert_eq!(indicator.returning_soon, None);
    assert!((indicator.holdings_cards - (0.95 + 0.98 + 0.3)).abs() < 1e-6);
    assert_eq!(indicator.next_on_offer_ms, Some(NOW_MS + 30_000));
    assert_eq!(
        indicator.efficiency,
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Absent)
    );
    // The new card the intake holds back is on offer all the same.
    assert_eq!(indicator.on_offer_cards, 1);
}

#[test]
fn the_cards_on_offer_are_the_due_returning_and_new_ones_and_those_not_due_are_counted_apart() {
    let model = model();
    let card = due_card(&model, "anki:1", &[(0, Grade::Good)], 6 * DAY_MS);
    let offered = vec![
        due_offer(&card),
        offer(
            "anki:2",
            SchedulerOffer::LapseReturn {
                predicted_recall: 0.5,
                failed_ms: NOW_MS - HOUR_MS,
            },
        ),
        offer("anki:3", SchedulerOffer::New { order: 1 }),
        offer(
            "anki:5",
            SchedulerOffer::Early {
                predicted_recall: 0.9,
                efficiency: 1.1,
            },
        ),
        offer(
            "anki:6",
            SchedulerOffer::EarlyGuessable {
                predicted_recall: 0.93,
                due_at_ms: Some(NOW_MS + DAY_MS),
                efficiency: None,
            },
        ),
        offer(
            "anki:7",
            SchedulerOffer::EarlyUnestimated {
                predicted_recall: 0.95,
                due_at_ms: None,
            },
        ),
    ];
    let waiting = vec![wait(
        "anki:4",
        SchedulerWait::RecallHigh,
        Some(NOW_MS + DAY_MS),
        Some(0.98),
    )];
    let indicator = read(
        &model,
        &survey(offered, waiting),
        std::slice::from_ref(&card.memory),
        minute_each(),
        known(1.0),
    );
    assert_eq!(
        (
            indicator.on_offer_cards,
            indicator.not_due_cards,
            indicator.memory_saving_cards
        ),
        (3, 3, 2)
    );
    // The cards not due on offer are held in memory, and save none.
    let recalls = [card.recall, 0.5, 0.9, 0.93, 0.95, 0.98];
    let held: f64 = recalls.iter().map(|&recall| f64::from(recall)).sum();
    assert!((indicator.holdings_cards - held).abs() < 1e-6);
    assert_eq!(indicator.amounts.memory_saving_minutes, 2.0);
    let empty = read(&model, &survey_empty(), &[], minute_each(), known(1.0));
    assert_eq!((empty.on_offer_cards, empty.not_due_cards), (0, 0));
}

#[test]
fn the_long_range_caveat_is_set_by_a_due_card_on_offer_due_for_more_than_a_week() {
    assert_eq!(INDICATOR_LONG_RANGE_DUE_DAYS, 7);
    let model = model();
    let caveat = |due_ago_ms: i64| {
        let mut card = due_card(&model, "anki:1", &[(0, Grade::Good)], 30 * DAY_MS);
        card.memory.due_since_ms = NOW_MS - due_ago_ms;
        // An unknown reference: nothing is urgent, so the level is not what sets it.
        let indicator = read(
            &model,
            &survey(vec![due_offer(&card)], vec![]),
            std::slice::from_ref(&card.memory),
            minute_each(),
            unknown(0),
        );
        assert_ne!(indicator.level, IndicatorLevel::WorkNow);
        indicator.caveat_long_range
    };
    assert!(!caveat(7 * DAY_MS));
    assert!(caveat(7 * DAY_MS + 1));
    assert!(!caveat(0));
}

#[test]
fn a_card_whose_review_now_would_lose_memory_is_never_urgent_and_costs_nothing_to_wait() {
    let day = |gain: f64| IndicatorDay {
        recall: 0.8,
        gain_card_days: gain,
        cost_card_days: 2.0 * gain,
    };
    // Any rate is at or above a cut-off of minus infinity; only a positive gain can be urgent.
    let cutoff = Some(f64::NEG_INFINITY);
    let losing = indicator_due("anki:1", 0.5, day(-0.01), cutoff);
    assert_eq!(losing.u, -0.04);
    assert!(!losing.urgent);
    assert!(!indicator_due("anki:2", 0.5, day(0.0), cutoff).urgent);
    let gaining = indicator_due("anki:3", 0.5, day(0.01), cutoff);
    assert!(gaining.urgent);
    assert!(!indicator_due("anki:3", 0.5, day(0.01), None).urgent);
    // Each card's cost of waiting counts at 0 or more: a review that loses memory is never a reason to work.
    assert_eq!(indicator_cost_day(&[losing.clone(), gaining.clone()]), 0.02);
    assert_eq!(indicator_cost_day(&[losing]), 0.0);
    assert_eq!(indicator_cost_day(&[]), 0.0);
    assert!(indicator_cost_day(&[]).is_sign_positive());
}

#[test]
fn new_cards_count_only_when_the_intake_admits_them() {
    let model = model();
    let mut survey = survey(vec![], vec![]);
    survey.intake.new_fit = 4;
    survey.intake.new_fit_minutes = 4.0 * SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES;
    let indicator = read(&model, &survey, &[], minute_each(), known(1.0));
    assert_eq!(indicator.new_fit_cards, 4);
    assert_eq!(
        indicator.amounts.new_fit_minutes,
        4.0 * SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES
    );
    assert_eq!(indicator.level, IndicatorLevel::GoodTime);
    survey.intake.admitted = false;
    let held = read(&model, &survey, &[], minute_each(), known(1.0));
    assert_eq!((held.new_fit_cards, held.amounts.new_fit_minutes), (0, 0.0));
    assert_eq!(held.level, IndicatorLevel::BelowGood);
}

#[test]
fn urgency_is_judged_exactly_when_the_reference_rate_is_known() {
    let model = model();
    let survey = survey(vec![], vec![]);
    let judged = |reference| {
        read(&model, &survey, &[], minute_each(), reference)
            .amounts
            .urgent_judged
    };
    assert!(judged(known(1.0)));
    assert!(!judged(unknown(3)));
}

#[test]
fn the_intake_s_state_for_new_cards_is_none_unseen_a_target_of_0_the_target_used_or_admitted() {
    let model = model();
    let new_offered = vec![offer("anki:1", SchedulerOffer::New { order: 1 })];
    let new_waiting = || {
        vec![wait(
            "anki:1",
            SchedulerWait::Intake,
            Some(NOW_MS + HOUR_MS),
            None,
        )]
    };
    let state = |offered: Vec<SchedulerOffered>,
                 waiting: Vec<SchedulerWaiting>,
                 change: &dyn Fn(&mut SchedulerIntakeState)| {
        let mut survey = survey(offered, waiting);
        change(&mut survey.intake);
        read(&model, &survey, &[], minute_each(), known(1.0))
            .amounts
            .new_intake
    };
    let used = |intake: &mut SchedulerIntakeState| {
        intake.admitted = false;
        intake.admits_at_ms = Some(NOW_MS + HOUR_MS);
    };
    // No card unseen on offer or waiting for the intake, whatever the intake says; one inside its re-show gap is not on offer.
    assert_eq!(
        state(Vec::new(), Vec::new(), &|_| ()),
        IndicatorNewIntake::NoneUnseen
    );
    assert_eq!(
        state(Vec::new(), Vec::new(), &used),
        IndicatorNewIntake::NoneUnseen
    );
    assert_eq!(
        state(
            Vec::new(),
            vec![wait(
                "anki:1",
                SchedulerWait::ReshowGap,
                Some(NOW_MS + GAP_MS),
                None
            )],
            &|_| ()
        ),
        IndicatorNewIntake::NoneUnseen
    );
    assert_eq!(
        state(new_offered.clone(), Vec::new(), &|_| ()),
        IndicatorNewIntake::Admitted
    );
    assert_eq!(
        state(Vec::new(), new_waiting(), &used),
        IndicatorNewIntake::TargetUsed {
            admits_at_ms: Some(NOW_MS + HOUR_MS)
        }
    );
    assert_eq!(
        state(Vec::new(), new_waiting(), &|intake| intake.admitted = false),
        IndicatorNewIntake::TargetUsed { admits_at_ms: None }
    );
    assert_eq!(
        state(Vec::new(), new_waiting(), &|intake| {
            intake.admitted = false;
            intake.target_minutes = 0.0;
        }),
        IndicatorNewIntake::TargetZero
    );
}

#[test]
fn cards_in_their_first_day_on_offer_or_back_within_the_gap_are_left_unfinished_beside_the_level() {
    let model = model();
    let learning_intake = SchedulerIntakeState {
        learning_cards: 3,
        learning_minutes: 1.1,
        learning_active_cards: 2,
        learning_active_minutes: 1.0,
        ..intake()
    };
    let unfinished = Some(IndicatorUnfinished {
        returns_cards: 0,
        returns_minutes: 0.0,
        first_day_cards: 2,
        first_day_minutes: 1.0,
    });
    let with = |offered: Vec<SchedulerOffered>, waiting: Vec<SchedulerWaiting>| {
        let mut survey = survey(offered, waiting);
        survey.intake = learning_intake;
        read(&model, &survey, &[], minute_each(), known(1.0))
    };
    // A learner on offer: the level stands, the cards left unfinished beside it.
    let on_offer = with(
        vec![offer(
            "anki:1",
            SchedulerOffer::Learning {
                predicted_recall: 0.2,
                due_ms: NOW_MS,
            },
        )],
        vec![],
    );
    assert_eq!(
        (on_offer.level, on_offer.unfinished),
        (IndicatorLevel::BelowGood, unfinished)
    );
    // One back exactly at the end of a gap from now, or sooner; not later.
    for (until_ms, expected) in [
        (NOW_MS + GAP_MS, unfinished),
        (NOW_MS + 1, unfinished),
        (NOW_MS + GAP_MS + 1, None),
    ] {
        let waiting = with(
            vec![],
            vec![wait(
                "anki:1",
                SchedulerWait::Learning,
                Some(until_ms),
                Some(0.4),
            )],
        );
        assert_eq!(
            (waiting.level, waiting.unfinished),
            (IndicatorLevel::BelowGood, expected),
            "back at now + {}",
            until_ms - NOW_MS
        );
        assert_eq!(
            waiting.returning_soon,
            Some(IndicatorReturning {
                cards: 1,
                first_at_ms: until_ms
            })
        );
    }
    let confirming = with(
        vec![],
        vec![wait(
            "anki:1",
            SchedulerWait::LearningConfirm {
                recalled_ms: NOW_MS - 30_000,
            },
            Some(NOW_MS + 30_000),
            Some(0.9),
        )],
    );
    assert_eq!(confirming.unfinished, unfinished);
    // A lapse return waiting is no card left unfinished; a held card neither.
    let lapse = with(
        vec![],
        vec![wait(
            "anki:1",
            SchedulerWait::LapseReturn {
                failed_ms: NOW_MS,
                showings_since: 0,
            },
            Some(NOW_MS + 10_000),
            Some(0.4),
        )],
    );
    assert_eq!(lapse.unfinished, None);
    let held = with(
        vec![],
        vec![wait(
            "anki:1",
            SchedulerWait::LearningHold {
                confirmed_ms: NOW_MS,
            },
            Some(NOW_MS + 10_000),
            Some(0.9),
        )],
    );
    assert_eq!(held.unfinished, None);
    // At a good time too: the level and the cards left unfinished both.
    let mut good = survey(
        vec![offer(
            "anki:1",
            SchedulerOffer::Learning {
                predicted_recall: 0.2,
                due_ms: NOW_MS,
            },
        )],
        vec![],
    );
    good.intake = SchedulerIntakeState {
        new_fit: 10,
        new_fit_minutes: 6.5,
        ..learning_intake
    };
    let good = read(&model, &good, &[], minute_each(), known(1.0));
    assert_eq!(
        (good.level, good.unfinished),
        (IndicatorLevel::GoodTime, unfinished)
    );
}

#[test]
fn a_lapse_return_on_offer_is_left_unfinished_apart_from_cards_in_their_first_day_whatever_the_level()
 {
    let model = model();
    let lapse = |card_id: &str, predicted_recall: f32| {
        offer(
            card_id,
            SchedulerOffer::LapseReturn {
                predicted_recall,
                failed_ms: NOW_MS - 11 * MINUTE_MS,
            },
        )
    };
    let slow = answer(6.0, 18.0);
    let reading = |offered: Vec<SchedulerOffered>, intake: SchedulerIntakeState| {
        let mut survey = survey(offered, vec![]);
        survey.intake = intake;
        read(&model, &survey, &[], slow, known(1.0))
    };
    // Alone: the return, its card and its expected minutes.
    let alone = reading(vec![lapse("anki:1", 0.3)], intake());
    let returned = Some(IndicatorUnfinished {
        returns_cards: 1,
        returns_minutes: slow.expected_minutes(f64::from(0.3_f32)),
        first_day_cards: 0,
        first_day_minutes: 0.0,
    });
    assert_eq!(
        (alone.level, alone.unfinished),
        (IndicatorLevel::BelowGood, returned)
    );
    // With cards in their first day: each kind on its own, and the two together.
    let learning = SchedulerIntakeState {
        learning_cards: 3,
        learning_minutes: 1.1,
        learning_active_cards: 2,
        learning_active_minutes: 1.0,
        ..intake()
    };
    let both = reading(vec![lapse("anki:1", 0.3), lapse("anki:2", 0.6)], learning);
    assert_eq!(both.level, IndicatorLevel::BelowGood);
    let unfinished = both.unfinished.unwrap();
    let returns =
        slow.expected_minutes(f64::from(0.3_f32)) + slow.expected_minutes(f64::from(0.6_f32));
    assert_eq!(
        (
            unfinished.returns_cards,
            unfinished.first_day_cards,
            unfinished.first_day_minutes,
            unfinished.cards()
        ),
        (2, 2, 1.0, 4)
    );
    assert!((unfinished.returns_minutes - returns).abs() < 1e-12);
    assert!((unfinished.minutes() - (1.0 + returns)).abs() < 1e-12);
    // At a good time: the level, and the return beside it all the same.
    let good = reading(
        vec![lapse("anki:1", 0.3)],
        SchedulerIntakeState {
            new_fit: 10,
            new_fit_minutes: 6.5,
            ..intake()
        },
    );
    assert_eq!(
        (good.level, good.unfinished),
        (IndicatorLevel::GoodTime, returned)
    );
}

#[test]
fn returning_cards_waiting_are_counted_with_the_first_one_s_time() {
    let model = model();
    let waiting = vec![
        wait(
            "anki:1",
            SchedulerWait::LapseReturn {
                failed_ms: NOW_MS - MINUTE_MS,
                showings_since: 3,
            },
            Some(NOW_MS + 9 * MINUTE_MS),
            Some(0.6),
        ),
        wait(
            "anki:2",
            SchedulerWait::Learning,
            Some(NOW_MS + 40_000),
            Some(0.5),
        ),
        wait(
            "anki:3",
            SchedulerWait::LearningConfirm {
                recalled_ms: NOW_MS,
            },
            Some(NOW_MS + 10 * MINUTE_MS),
            Some(0.9),
        ),
        wait(
            "anki:4",
            SchedulerWait::LearningHold {
                confirmed_ms: NOW_MS,
            },
            Some(NOW_MS + 12 * HOUR_MS),
            Some(0.95),
        ),
        wait(
            "anki:5",
            SchedulerWait::RecallHigh,
            Some(NOW_MS + 20_000),
            Some(0.98),
        ),
    ];
    let indicator = read(
        &model,
        &survey(vec![], waiting),
        &[],
        minute_each(),
        known(1.0),
    );
    assert_eq!(
        indicator.returning_soon,
        Some(IndicatorReturning {
            cards: 3,
            first_at_ms: NOW_MS + 40_000
        })
    );
    // The card not due comes on offer first, at its own time: when its recall falls below the limit on cards not due.
    assert_eq!(indicator.next_on_offer_ms, Some(NOW_MS + 20_000));
    let none = read(
        &model,
        &survey(vec![], vec![]),
        &[],
        minute_each(),
        known(1.0),
    );
    assert_eq!(none.returning_soon, None);
}

#[test]
fn the_cost_of_waiting_is_the_due_cards_cost_and_half_of_it_the_costliest_first_ties_by_card_id() {
    let model = model();
    // Two cards alike (same state, same last review) and a third more urgent.
    let a = due_card(&model, "anki:2", &[(0, Grade::Good)], 6 * DAY_MS);
    let b = due_card(&model, "anki:1", &[(0, Grade::Good)], 6 * DAY_MS);
    let c = due_card(&model, "anki:3", &[(0, Grade::Again)], 2 * DAY_MS);
    let cards = [&a, &b, &c];
    let survey = survey(cards.iter().map(|card| due_offer(card)).collect(), vec![]);
    let memories: Vec<IndicatorMemory> = cards.iter().map(|card| card.memory.clone()).collect();
    let indicator = read(&model, &survey, &memories, minute_each(), known(1.0));
    let costs: Vec<f64> = indicator
        .due
        .iter()
        .map(|due| due.day.cost_card_days)
        .collect();
    assert_eq!(indicator.cost_day_card_days, costs.iter().sum::<f64>());
    assert_eq!(costs[0], costs[1]);
    // In order of cost, ties by card id; as few as reach half.
    let mut order: Vec<(f64, &str)> = indicator
        .due
        .iter()
        .map(|due| (-due.day.cost_card_days, due.card_id.as_str()))
        .collect();
    order.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(y.1)));
    let mut reached = 0;
    let mut sum = 0.0;
    for (cost, _) in &order {
        reached += 1;
        sum -= cost;
        if sum >= indicator.cost_day_card_days / 2.0 {
            break;
        }
    }
    assert_eq!(indicator.cost_half.cards, reached);
    let ids: Vec<&str> = order.iter().take(reached).map(|(_, id)| *id).collect();
    assert_eq!(indicator.cost_half.card_ids, ids);
    // The shares: of what is held, the predicted recall over every card with a memory.
    let held: f64 = cards.iter().map(|card| f64::from(card.recall)).sum();
    assert!((indicator.holdings_cards - held).abs() < 1e-12);
    assert_eq!(
        indicator.cost_day_share(),
        Some(indicator.cost_day_card_days / indicator.holdings_cards)
    );
    // Nothing due: no cost, no cards, no share of nothing.
    let empty = read(&model, &survey_empty(), &[], minute_each(), known(1.0));
    assert_eq!(
        (
            empty.cost_day_card_days,
            empty.cost_half.cards,
            empty.cost_half.card_ids.len()
        ),
        (0.0, 0, 0)
    );
    assert_eq!(empty.cost_day_share(), None);
    // Plus zero, which shows as 0 and not -0.
    assert!(empty.cost_day_card_days.is_sign_positive());
}

fn survey_empty() -> SchedulerSurvey {
    survey(vec![], vec![])
}

#[test]
fn the_half_cost_list_is_capped_and_equal_cards_go_by_card_id() {
    assert_eq!(INDICATOR_HALF_LISTED_MAX, 20);
    let model = model();
    for (count, half) in [(25, 13), (50, 25), (1, 1), (2, 1)] {
        let cards: Vec<DueCard> = (0..count)
            .map(|i| {
                due_card(
                    &model,
                    &format!("anki:{}", 1_000 - i),
                    &[(0, Grade::Good)],
                    6 * DAY_MS,
                )
            })
            .collect();
        let survey = survey(cards.iter().map(due_offer).collect(), vec![]);
        let memories: Vec<IndicatorMemory> = cards.iter().map(|card| card.memory.clone()).collect();
        let indicator = read(&model, &survey, &memories, minute_each(), known(1.0));
        assert_eq!(indicator.cost_half.cards, half, "{count} cards");
        let mut ids: Vec<String> = cards.iter().map(|card| card.card_id.clone()).collect();
        ids.sort();
        ids.truncate(half.min(20));
        assert_eq!(indicator.cost_half.card_ids, ids, "{count} cards");
    }
}

#[test]
fn a_deck_s_days_left_are_its_unseen_cards_at_the_last_week_s_rate_and_unknown_with_no_intake_and_every_deck_carries_its_first_day_figure()
 {
    let model = model();
    let dear = DeckCost {
        cost_ms: 150_000,
        runs: 6,
        runs_ended: 4,
        ended_ms: 700_000,
        going_ms: 400_000,
    };
    let decks = [
        IndicatorDeckIntake {
            deck_id: 9,
            name: "Later".to_string(),
            unseen: 100,
            introduced_recent: 14,
            first_day: dear,
            new_free: 0,
            charged_ms: dear.cost_ms,
        },
        IndicatorDeckIntake {
            deck_id: 3,
            name: "Done".to_string(),
            unseen: 0,
            introduced_recent: 5,
            first_day: DeckCost::PRIOR,
            new_free: 0,
            charged_ms: DeckCost::PRIOR.cost_ms,
        },
        IndicatorDeckIntake {
            deck_id: 5,
            name: "Stalled".to_string(),
            unseen: 40,
            introduced_recent: 0,
            first_day: DeckCost::PRIOR,
            new_free: 0,
            charged_ms: DeckCost::PRIOR.cost_ms,
        },
    ];
    let indicator = indicator_read(&IndicatorInput {
        survey: &survey_empty(),
        model: &model,
        memories: &[],
        settings: settings(),
        answer: minute_each(),
        reference: known(1.0),
        decks: &decks,
        efficiency: IndicatorEfficiencyInput::NotReady(&EfficiencyNotReady::Absent),
        minimum: IndicatorMinimum::Setting,
    })
    .unwrap();
    assert_eq!(
        indicator.decks,
        vec![
            IndicatorDeck {
                deck_id: 5,
                name: "Stalled".to_string(),
                cards_left: 40,
                introduced_recent: 0,
                days_left: None,
                first_day: DeckCost::PRIOR,
                held: None,
            },
            IndicatorDeck {
                deck_id: 9,
                name: "Later".to_string(),
                cards_left: 100,
                introduced_recent: 14,
                days_left: Some(50.0),
                first_day: dear,
                held: None,
            },
        ]
    );
    // Every deck, the one with nothing left unseen too, with its figure.
    let all: Vec<(i64, usize, Option<f64>, DeckCost)> = indicator
        .decks_all
        .iter()
        .map(|deck| {
            (
                deck.deck_id,
                deck.cards_left,
                deck.days_left,
                deck.first_day,
            )
        })
        .collect();
    assert_eq!(
        all,
        vec![
            (3, 0, None, DeckCost::PRIOR),
            (5, 40, None, DeckCost::PRIOR),
            (9, 100, Some(50.0), dear),
        ]
    );
}

#[test]
fn a_due_card_on_offer_without_its_memory_is_an_internal_error() {
    let model = model();
    let survey = survey(
        vec![offer(
            "anki:1",
            SchedulerOffer::Due {
                predicted_recall: 0.5,
            },
        )],
        vec![],
    );
    let error = indicator_read(&IndicatorInput {
        survey: &survey,
        model: &model,
        memories: &[],
        settings: settings(),
        answer: minute_each(),
        reference: known(1.0),
        decks: &[],
        efficiency: IndicatorEfficiencyInput::NotReady(&EfficiencyNotReady::Absent),
        minimum: IndicatorMinimum::Setting,
    })
    .unwrap_err();
    assert!(error.to_string().contains("anki:1"), "{error}");
}

#[test]
fn the_reading_does_not_depend_on_the_order_of_the_cards_or_the_memories() {
    let model = model();
    let scheduler = SchedulerPaced::new(0.85, GAP_MS).unwrap();
    let mut cards: Vec<SchedulerCard<ModelState>> = Vec::new();
    let mut memories = Vec::new();
    for i in 0..40_i64 {
        let reviews: &[(i64, Grade)] = if i % 3 == 0 {
            &[(0, Grade::Again)]
        } else {
            &[(0, Grade::Good), (2 * DAY_MS, Grade::Good)]
        };
        let last_ago_ms = (1 + i % 7) * DAY_MS + i * MINUTE_MS;
        let card = due_card(&model, &format!("anki:{i}"), reviews, last_ago_ms);
        cards.push(SchedulerCard {
            card_id: card.card_id.clone(),
            memory: Some(SchedulerMemory {
                guessable: false,
                state: card.memory.state,
                last_review_ms: card.memory.last_review_ms,
                phase: SchedulerPhase::Review,
            }),
            last_shown_ms: Some(card.memory.last_review_ms),
            new_order: 0,
            first_day_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
        });
        memories.push(card.memory);
    }
    let study = StudyLog::default();
    let reading = |cards: &[SchedulerCard<ModelState>], memories: &[IndicatorMemory]| {
        let decision = scheduler
            .decide(
                &model,
                NOW_MS,
                cards,
                SchedulerAsk::Next,
                SchedulerIntake {
                    target_minutes: 20.0,
                    study: &study,
                    counted: StudyCounted::ExceptEarly,
                    cost: SchedulerIntakeCost::DeckFirstDay,
                },
                None,
            )
            .unwrap();
        read(
            &model,
            &decision.survey,
            memories,
            answer(5.0, 12.0),
            known(0.5),
        )
    };
    let first = reading(&cards, &memories);
    assert!(first.due.len() > 10, "{first:?}");
    cards.reverse();
    memories.rotate_left(17);
    let second = reading(&cards, &memories);
    assert_eq!(first, second);
}

/// A deterministic draw in [0, 1) for the `n`th answer (splitmix64).
fn draw(n: u64) -> f64 {
    let mut z = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// How a sitting ended.
struct SittingEnd {
    /// The level each pick was made at.
    levels: Vec<IndicatorLevel>,
    /// The reading it ended at.
    indicator: Indicator,
    /// Whether a card was still on offer then: the session would have put one up.
    on_offer: bool,
}

/// One sitting by the owner's rule: the scheduler's picks until the reading before one is below a good time with nothing being finished, or nothing is on offer for a while; each answer drawn against the card's predicted recall. The session puts up a card whatever the reading, so the rule is the sitter's, read from `peek` before each pick: before the first, as when deciding whether to start, against the setting's minimum; after it, as while reviewing, against none.
fn sitting(session: &mut Session, clock: &ClockManual, answers: &mut u64) -> SittingEnd {
    let mut levels = Vec::new();
    loop {
        let minimum = if levels.is_empty() {
            IndicatorMinimum::Setting
        } else {
            IndicatorMinimum::Zero
        };
        let outlook = session.peek(SchedulerAsk::Next, minimum).unwrap();
        let indicator = outlook.indicator.unwrap();
        let on_offer = matches!(outlook.decision.choice, SchedulerChoice::Card(_));
        if on_offer && !indicator.level.good_or_better() && indicator.unfinished.is_none() {
            return SittingEnd {
                levels,
                indicator,
                on_offer,
            };
        }
        let card = match session.review_next().unwrap() {
            SessionNext::Presented(card) => card,
            SessionNext::Nothing(nothing) => match nothing.nothing.any_at_ms() {
                Some(at_ms) if at_ms - clock.peek() < 15 * MINUTE_MS => {
                    clock.set(at_ms);
                    continue;
                }
                _ => {
                    return SittingEnd {
                        levels,
                        indicator: nothing.indicator,
                        on_offer: false,
                    };
                }
            },
        };
        // The card comes with the reading while reviewing, which is the sitter's own after the first.
        if minimum == IndicatorMinimum::Zero {
            assert_eq!(card.indicator, indicator);
        }
        assert_eq!(card.indicator.minimum, IndicatorMinimum::Zero);
        levels.push(card.indicator.level);
        *answers += 1;
        // A new card, with no recall to draw against, is passed.
        let recall = card.scheduler.predicted_recall.map_or(1.0, f64::from);
        let grade = if draw(*answers) < recall {
            Grade::Good
        } else {
            Grade::Again
        };
        session.review_shown(1).unwrap();
        clock.advance(4_000);
        session
            .review_reveal(EventRevealButton::Show, 2, Vec::new())
            .unwrap();
        clock.advance(1_000);
        session
            .review_grade(grade, false, 3, 4, Vec::new())
            .unwrap();
        clock.advance(1_000);
    }
}

#[test]
fn a_week_away_from_a_deck_kept_up_daily_reads_work_now_then_a_good_time_then_below_it_and_a_good_time_a_day_later()
 {
    // 500 cards learned in Anki, each answer taking 6 seconds; kept up daily in Shuhari from when they first come due, by the owner's rule.
    let mut fixture = AnkiFixture::review_deck_wide(500);
    for row in &mut fixture.revlog {
        row.time = 6_000;
    }
    let scene = SessionScene::with_fixture(&fixture);
    let first_due_ms = 1_724_900_000_000;
    scene.clock.set(first_due_ms);
    let mut session = scene.session();
    session.scripted_set(true);
    scene.clock.step_set(0);
    let mut answers = 0;
    for day in 0..20 {
        scene.clock.set(first_due_ms + day * DAY_MS);
        let end = sitting(&mut session, &scene.clock, &mut answers);
        assert!(
            !end.indicator.level.good_or_better(),
            "day {day}: {:?}",
            end.indicator.level
        );
    }
    // A week after the last sitting: time to work now.
    let back_ms = first_due_ms + 26 * DAY_MS;
    scene.clock.set(back_ms);
    let back = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    assert_eq!(back.level, IndicatorLevel::WorkNow);
    assert!(back.amounts.urgent_minutes >= 1.0);
    // The sitting works the urgent cards first, is a good time once they are done, and falls below it with cards still on offer.
    let end = sitting(&mut session, &scene.clock, &mut answers);
    assert_eq!(end.levels.first(), Some(&IndicatorLevel::WorkNow));
    let good_from = end
        .levels
        .iter()
        .position(|level| *level == IndicatorLevel::GoodTime)
        .unwrap();
    assert!(
        end.levels[good_from..]
            .iter()
            .all(|level| *level == IndicatorLevel::GoodTime),
        "{:?}",
        end.levels
    );
    assert_eq!(
        (end.indicator.level, end.indicator.unfinished, end.on_offer),
        (IndicatorLevel::BelowGood, None, true)
    );
    // A day later: a good time again.
    scene.clock.set(back_ms + DAY_MS);
    let later = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    assert_eq!(later.level, IndicatorLevel::GoodTime);
}

fn read_efficiency(
    survey: &SchedulerSurvey,
    efficiency: IndicatorEfficiencyInput,
) -> Result<Indicator, shuhari_core::indicator::IndicatorError> {
    let model = model();
    indicator_read(&IndicatorInput {
        survey,
        model: &model,
        memories: &[],
        settings: settings(),
        answer: answer(3.0, 6.0),
        reference: known(1.0),
        decks: &[],
        efficiency,
        minimum: IndicatorMinimum::Setting,
    })
}

/// A card not due on offer at `recall`, its efficiency estimated, not of the guessable kind.
fn early(card_id: &str, recall: f32, efficiency: f64) -> SchedulerOffered {
    offer(
        card_id,
        SchedulerOffer::Early {
            predicted_recall: recall,
            efficiency,
        },
    )
}

/// A card not due on offer at `recall`, of the guessable kind, with `efficiency` its own.
fn guessable(card_id: &str, recall: f32, efficiency: Option<f64>) -> SchedulerOffered {
    offer(
        card_id,
        SchedulerOffer::EarlyGuessable {
            predicted_recall: recall,
            due_at_ms: Some(NOW_MS + DAY_MS),
            efficiency,
        },
    )
}

/// A card not due on offer at `recall`, with no efficiency.
fn unestimated(card_id: &str, recall: f32) -> SchedulerOffered {
    offer(
        card_id,
        SchedulerOffer::EarlyUnestimated {
            predicted_recall: recall,
            due_at_ms: Some(NOW_MS + DAY_MS),
        },
    )
}

fn ready() -> IndicatorEfficiencyInput<'static> {
    IndicatorEfficiencyInput::Ready {
        grid_states: 2,
        reference: EfficiencyReference {
            card_days_per_minute: 10.0,
            states: 3,
        },
        reference_kind: IndicatorReferenceKind::ModelGrid {
            collection_cards: 2,
        },
    }
}

#[test]
fn the_efficiency_cards_are_exactly_the_early_and_guessable_offers() {
    let survey = survey(
        vec![
            early("anki:10", 0.8, 1.2),
            early("anki:1", 0.9, 0.95),
            guessable("anki:3", 0.9699, Some(0.95)),
            guessable("anki:12", 0.9, None),
            unestimated("anki:11", 0.88),
        ],
        vec![
            // Not on offer: at the limit on cards not due, just reviewed, held, returning, learning, new. None counts, whatever its recall.
            wait(
                "anki:2",
                SchedulerWait::RecallHigh,
                Some(NOW_MS + DAY_MS),
                Some(0.97),
            ),
            wait(
                "anki:4",
                SchedulerWait::ReshowGap,
                Some(NOW_MS + 30_000),
                Some(0.85),
            ),
            wait(
                "anki:5",
                SchedulerWait::LearningHold {
                    confirmed_ms: NOW_MS - HOUR_MS,
                },
                Some(NOW_MS + 11 * HOUR_MS),
                Some(0.95),
            ),
            wait(
                "anki:6",
                SchedulerWait::LapseReturn {
                    failed_ms: NOW_MS - MINUTE_MS,
                    showings_since: 0,
                },
                Some(NOW_MS + 9 * MINUTE_MS),
                Some(0.6),
            ),
            wait("anki:7", SchedulerWait::Intake, None, None),
            wait(
                "anki:8",
                SchedulerWait::Learning,
                Some(NOW_MS + 30_000),
                Some(0.5),
            ),
        ],
    );
    let indicator = read_efficiency(&survey, ready()).unwrap();
    let efficient = indicator.efficient().unwrap();
    assert_eq!(efficient.grid_states, 2);
    let cards: Vec<(&str, f32, Option<f64>, bool)> = efficient
        .cards
        .iter()
        .map(|card| {
            (
                card.card_id.as_str(),
                card.predicted_recall,
                card.efficiency,
                card.guessable,
            )
        })
        .collect();
    assert_eq!(
        cards,
        [
            ("anki:1", 0.9, Some(0.95), false),
            ("anki:10", 0.8, Some(1.2), false),
            ("anki:12", 0.9, None, true),
            ("anki:3", 0.9699, Some(0.95), true),
        ]
    );
    for card in &efficient.cards {
        assert_eq!(
            card.minutes,
            answer(3.0, 6.0).expected_minutes(f64::from(card.predicted_recall))
        );
    }
    let minutes = |card_id: &str| efficient.card(card_id).unwrap().minutes;
    let early = indicator.amounts.early.unwrap();
    // The good band is the cards not of the guessable kind at 0.9 or more; the guessable kind is counted apart, at the low cut-off.
    assert_eq!(
        (early.good.cutoff, early.good.cards, early.good.minutes),
        (0.9, 2, minutes("anki:1") + minutes("anki:10"))
    );
    assert_eq!((early.fair.cards, early.low.cards), (2, 2));
    assert_eq!(
        (
            early.guessable.cutoff,
            early.guessable.cards,
            early.guessable.minutes
        ),
        (0.4, 1, minutes("anki:3"))
    );
    // Cards not due on offer save no memory and are counted apart from the cards on offer.
    assert_eq!((indicator.on_offer_cards, indicator.not_due_cards), (0, 5));
    assert_eq!(indicator.amounts.memory_saving_minutes, 0.0);
    // Under a minute of early work at the good cut-off and nothing else: stop, as the fair and low bands hold the same cards.
    assert!(early.low.minutes < 2.0);
    assert_eq!(indicator.level, IndicatorLevel::Stop);
    // Not estimated: the same survey reads below good, with no early work.
    let estimating = read_efficiency(
        &survey,
        IndicatorEfficiencyInput::NotReady(&EfficiencyNotReady::Absent),
    )
    .unwrap();
    assert_eq!(estimating.level, IndicatorLevel::BelowGood);
    assert_eq!(estimating.amounts.early, None);
    assert_eq!(estimating.efficient(), None);
}

#[test]
fn the_guessable_kind_is_counted_apart_at_each_cut_off() {
    // The two kinds differ in cards and in minutes at every cut-off, so a band of one kind read as the other's, or at another cut-off, shows.
    let survey = survey(
        vec![
            guessable("anki:1", 0.8, Some(0.95)),
            guessable("anki:2", 0.8, Some(0.95)),
            guessable("anki:3", 0.8, Some(0.75)),
            guessable("anki:4", 0.8, Some(0.5)),
            guessable("anki:5", 0.8, Some(0.3)),
            guessable("anki:6", 0.8, None),
            early("anki:7", 0.9, 0.95),
            early("anki:8", 0.9, 0.6),
        ],
        Vec::new(),
    );
    let early = read_efficiency(&survey, ready())
        .unwrap()
        .amounts
        .early
        .unwrap();
    let guessed = answer(3.0, 6.0).expected_minutes(f64::from(0.8_f32));
    let known = answer(3.0, 6.0).expected_minutes(f64::from(0.9_f32));
    assert_ne!(guessed, known);
    let counted = |band: IndicatorBand| (band.cutoff, band.cards, band.minutes);
    assert_eq!(counted(early.guessable_good), (0.9, 2, 2.0 * guessed));
    assert_eq!(counted(early.guessable_fair), (0.7, 3, 3.0 * guessed));
    assert_eq!(counted(early.guessable), (0.4, 4, 4.0 * guessed));
    assert_eq!(counted(early.good), (0.9, 1, known));
    assert_eq!(counted(early.fair), (0.7, 1, known));
    assert_eq!(counted(early.low), (0.4, 2, 2.0 * known));
}

fn band(cutoff: f64, minutes: f64) -> IndicatorBand {
    IndicatorBand {
        cutoff,
        cards: 1,
        minutes,
    }
}

/// The level for memory-saving minutes and early minutes at the good, fair and low cut-offs (each band holding the ones above it), and guessable minutes.
fn level_early(
    memory_saving: f64,
    good: f64,
    fair: f64,
    low: f64,
    guessable: f64,
) -> IndicatorLevel {
    indicator_level(
        &IndicatorAmounts {
            memory_saving_minutes: memory_saving,
            urgent_minutes: 0.0,
            urgent_judged: true,
            new_fit_minutes: 0.0,
            early: Some(IndicatorEarly {
                good: band(0.9, good),
                fair: band(0.7, fair),
                low: band(0.4, low),
                guessable: band(0.4, guessable),
                guessable_good: band(0.9, guessable),
                guessable_fair: band(0.7, guessable),
            }),
            new_intake: IndicatorNewIntake::Admitted,
        },
        &settings(),
        IndicatorMinimum::Setting,
    )
}

#[test]
fn each_lower_level_boundary_falls_where_the_rule_says() {
    use IndicatorLevel::{GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    let below = |minutes: f64| minutes.next_down();
    // Early work at the good cut-off alone: exactly the minimum is a good time.
    assert_eq!(level_early(0.0, 2.0, 2.0, 2.0, 0.0), GoodTime);
    assert_eq!(
        level_early(0.0, below(2.0), below(2.0), below(2.0), 0.0),
        Stop
    );
    // Memory-saving work and early work at the good cut-off together: exactly the minimum is a good time, just under it take it or leave it.
    assert_eq!(level_early(1.5, 1.0, 1.0, 1.0, 0.0), GoodTime);
    assert_eq!(level_early(1.0, 1.0, 1.0, 1.0, 0.0), GoodTime);
    assert_eq!(level_early(1.0, 1.0 - 1e-9, 1.0, 1.0, 0.0), TakeItOrLeaveIt);
    assert_eq!(level_early(1.0 - 1e-9, 1.0, 1.0, 1.0, 0.0), Stop);
    // At the fair cut-off with memory-saving work: exactly the minimum.
    assert_eq!(level_early(1.0, 0.0, 1.0, 1.0, 0.0), TakeItOrLeaveIt);
    assert_eq!(level_early(0.0, 0.0, 2.0, 2.0, 0.0), TakeItOrLeaveIt);
    assert_eq!(level_early(1.0, 0.0, 1.0 - 1e-9, 1.0 - 1e-9, 0.0), Stop);
    // At the low cut-off with memory-saving work: exactly the minimum.
    assert_eq!(level_early(1.0, 0.0, 0.5, 1.0, 0.0), TimeToBurn);
    assert_eq!(level_early(0.0, 0.0, 0.0, 2.0, 0.0), TimeToBurn);
    assert_eq!(level_early(1.0, 0.0, 0.5, 1.0 - 1e-9, 0.0), Stop);
    // Memory-saving work alone under the minimum, with no early work: stop, once efficiency is estimated.
    assert_eq!(level_early(below(2.0), 0.0, 0.0, 0.0, 0.0), Stop);
    // The guessable kind never counts.
    assert_eq!(level_early(1.0, 0.0, 0.0, 0.0, 100.0), Stop);
    // Memory-saving work alone: the minimum is a good time, more than the maximum work now.
    assert_eq!(level_early(2.0, 0.0, 0.0, 0.0, 0.0), GoodTime);
    assert_eq!(
        level_early(30.0_f64.next_up(), 0.0, 0.0, 0.0, 0.0),
        IndicatorLevel::WorkNow
    );
}

#[test]
fn the_guessable_kind_and_cards_with_no_efficiency_never_count_towards_a_level_read_from_a_survey()
{
    let reading = |offer: fn(&str) -> SchedulerOffered| {
        let offered = (0..60).map(|n| offer(&format!("anki:{n}"))).collect();
        read_efficiency(&survey(offered, Vec::new()), ready()).unwrap()
    };
    let known = reading(|card_id| early(card_id, 0.8, 2.0));
    assert_eq!(known.level, IndicatorLevel::GoodTime);
    let guessed = reading(|card_id| guessable(card_id, 0.8, Some(2.0)));
    assert_eq!(guessed.level, IndicatorLevel::Stop);
    let early_guessed = guessed.amounts.early.unwrap();
    assert_eq!(
        (early_guessed.good.cards, early_guessed.guessable.cards),
        (0, 60)
    );
    assert_eq!(
        early_guessed.guessable.minutes,
        known.amounts.early.unwrap().good.minutes
    );
    // Cards with no efficiency count nowhere, not even apart.
    let unestimated = reading(|card_id| unestimated(card_id, 0.8));
    assert_eq!(unestimated.level, IndicatorLevel::Stop);
    assert_eq!(unestimated.efficient().unwrap().cards, []);
    let nothing = IndicatorBand {
        cutoff: 0.4,
        cards: 0,
        minutes: 0.0,
    };
    assert_eq!(unestimated.amounts.early.unwrap().guessable, nothing);
    assert_eq!(unestimated.not_due_cards, 60);
}

#[test]
fn memory_saving_work_and_early_work_at_the_good_cut_off_make_a_good_time_together() {
    let model = model();
    let card = due_card(&model, "anki:1", &[(0, Grade::Good)], 6 * DAY_MS);
    let reading = |efficiency: f64| {
        let survey = survey(
            vec![due_offer(&card), early("anki:2", 0.9, efficiency)],
            Vec::new(),
        );
        indicator_read(&IndicatorInput {
            survey: &survey,
            model: &model,
            memories: std::slice::from_ref(&card.memory),
            settings: settings(),
            answer: minute_each(),
            reference: known(1.0),
            decks: &[],
            efficiency: ready(),
            minimum: IndicatorMinimum::Setting,
        })
        .unwrap()
    };
    // A minute due and a minute early at the good cut-off reach the minimum of two.
    let good = reading(0.95);
    assert_eq!(
        (
            good.amounts.memory_saving_minutes,
            good.amounts.urgent_minutes,
            good.amounts.early.unwrap().good.minutes
        ),
        (1.0, 0.0, 1.0)
    );
    assert_eq!(good.level, IndicatorLevel::GoodTime);
    // The early minute only at the fair cut-off: take it or leave it.
    let fair = reading(0.85);
    assert_eq!(fair.amounts.early.unwrap().good.cards, 0);
    assert_eq!(fair.level, IndicatorLevel::TakeItOrLeaveIt);
}

#[test]
fn the_owner_s_numbers_run_from_5_to_1_and_a_good_time_or_better_is_4_or_5() {
    use IndicatorLevel::{BelowGood, GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn, WorkNow};
    let levels = [
        WorkNow,
        GoodTime,
        TakeItOrLeaveIt,
        TimeToBurn,
        Stop,
        BelowGood,
    ];
    let numbers: Vec<Option<u8>> = levels.iter().map(|level| level.number()).collect();
    assert_eq!(numbers, [Some(5), Some(4), Some(3), Some(2), Some(1), None]);
    let good: Vec<bool> = levels.iter().map(|level| level.good_or_better()).collect();
    assert_eq!(good, [true, true, false, false, false, false]);
}

#[test]
fn while_the_table_is_not_ready_or_has_no_reference_efficiency_is_unknown_and_needs_no_memories() {
    let survey = survey(vec![early("anki:1", 0.9, 1.1)], Vec::new());
    for not_ready in [
        EfficiencyNotReady::Absent,
        EfficiencyNotReady::Stale {
            changes: vec![EfficiencyKeyPart::ModelFit],
        },
        EfficiencyNotReady::Unreadable {
            detail: "damaged".to_string(),
        },
        EfficiencyNotReady::Unsupported {
            reason: EfficiencyUnsupported::RecallThreshold { threshold: 0.99 },
        },
    ] {
        let indicator =
            read_efficiency(&survey, IndicatorEfficiencyInput::NotReady(&not_ready)).unwrap();
        assert_eq!(
            indicator.efficiency,
            IndicatorEfficiency::NotReady(not_ready)
        );
    }
    let reason = EfficiencyReferenceNone::NotPositive {
        states: 2,
        slope: -0.5,
    };
    let indicator = read_efficiency(
        &survey,
        IndicatorEfficiencyInput::Unreferenced {
            grid_states: 2,
            kind: IndicatorReferenceKind::Collection,
            reason,
        },
    )
    .unwrap();
    assert_eq!(
        indicator.efficiency,
        IndicatorEfficiency::Unreferenced {
            grid_states: 2,
            kind: IndicatorReferenceKind::Collection,
            reason
        }
    );
}

#[test]
fn a_reference_rate_that_is_not_positive_is_unknown_and_no_card_is_urgent() {
    let minute = minute_each();
    // Most cards would lose memory by a review when they come due, as at a threshold near 1.
    let crossings: Vec<IndicatorCrossing> = (1..=31)
        .map(|cost| crossing_with(if cost <= 20 { -1.0 } else { cost as f64 }, 0.85))
        .collect();
    let reference = indicator_reference(&crossings, &minute, IndicatorReferenceKind::Collection);
    assert_eq!(
        reference,
        IndicatorReference::Unknown {
            cards: 31,
            kind: IndicatorReferenceKind::Collection,
            why: IndicatorReferenceUnknown::NotPositive { median: -1.0 }
        }
    );
    // A median of exactly 0 is no cut-off either.
    let zero: Vec<IndicatorCrossing> = (0..30)
        .map(|index| crossing_with(if index < 15 { -1.0 } else { 1.0 }, 0.85))
        .collect();
    assert_eq!(
        indicator_reference(&zero, &minute, IndicatorReferenceKind::Collection),
        IndicatorReference::Unknown {
            cards: 30,
            kind: IndicatorReferenceKind::Collection,
            why: IndicatorReferenceUnknown::NotPositive { median: 0.0 }
        }
    );
    // A due card with a positive rate, which any negative cut-off would make urgent.
    let model = model();
    let card = due_card(&model, "anki:1", &[(0, Grade::Good)], 6 * DAY_MS);
    let survey = survey(vec![due_offer(&card)], vec![]);
    let indicator = read(
        &model,
        &survey,
        std::slice::from_ref(&card.memory),
        minute,
        reference,
    );
    assert!(indicator.due[0].u > 0.0);
    assert_eq!(indicator.urgent_cutoff(), None);
    assert_eq!(
        (indicator.urgent_cards, indicator.due[0].urgent),
        (0, false)
    );
}

#[test]
fn a_reference_taken_over_the_grid_says_so() {
    let minute = minute_each();
    let crossings: Vec<IndicatorCrossing> = (1..=31)
        .map(|cost| crossing_with(cost as f64, 0.85))
        .collect();
    let kind = IndicatorReferenceKind::ModelGrid {
        collection_cards: 12,
    };
    assert_eq!(
        indicator_reference(&crossings, &minute, kind),
        IndicatorReference::Known {
            u_ref: 16.0,
            cards: 31,
            kind
        }
    );
    // Too few grid states: counted as grid states.
    assert_eq!(
        indicator_reference(&crossings[..3], &minute, kind),
        IndicatorReference::Unknown {
            cards: 3,
            kind,
            why: IndicatorReferenceUnknown::TooFew
        }
    );
}

/// The level for memory-saving, urgent and new-card minutes and, when estimated, early minutes at the good, fair and low cut-offs (each band holding the ones above it), under `minimum`.
fn level_under(
    minimum: IndicatorMinimum,
    memory_saving: f64,
    urgent: f64,
    new_fit: f64,
    early: Option<[f64; 3]>,
) -> IndicatorLevel {
    indicator_level(
        &IndicatorAmounts {
            memory_saving_minutes: memory_saving,
            urgent_minutes: urgent,
            urgent_judged: true,
            new_fit_minutes: new_fit,
            early: early.map(|[good, fair, low]| IndicatorEarly {
                good: band(0.9, good),
                fair: band(0.7, fair),
                low: band(0.4, low),
                guessable: band(0.4, 0.0),
                guessable_good: band(0.9, 0.0),
                guessable_fair: band(0.7, 0.0),
            }),
            new_intake: IndicatorNewIntake::Admitted,
        },
        &settings(),
        minimum,
    )
}

#[test]
fn at_no_minimum_any_work_more_than_none_reaches_its_level_and_none_reaches_none() {
    use IndicatorLevel::{BelowGood, GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    use IndicatorMinimum::Zero;
    let tiny = f64::MIN_POSITIVE;
    // Nothing at all: no level is reached, estimated or not.
    assert_eq!(level_under(Zero, 0.0, 0.0, 0.0, None), BelowGood);
    assert_eq!(level_under(Zero, 0.0, 0.0, 0.0, Some([0.0; 3])), Stop);
    // Any memory-saving work, any early work at the good cut-off, or any new card that fits: a good time.
    assert_eq!(level_under(Zero, tiny, 0.0, 0.0, None), GoodTime);
    assert_eq!(level_under(Zero, tiny, 0.0, 0.0, Some([0.0; 3])), GoodTime);
    assert_eq!(
        level_under(Zero, 0.0, 0.0, 0.0, Some([tiny, tiny, tiny])),
        GoodTime
    );
    assert_eq!(level_under(Zero, 0.0, 0.0, tiny, None), GoodTime);
    // Early work only at the fair or the low cut-off.
    assert_eq!(
        level_under(Zero, 0.0, 0.0, 0.0, Some([0.0, tiny, tiny])),
        TakeItOrLeaveIt
    );
    assert_eq!(
        level_under(Zero, 0.0, 0.0, 0.0, Some([0.0, 0.0, tiny])),
        TimeToBurn
    );
}

#[test]
fn work_now_reads_the_same_under_either_minimum() {
    use IndicatorLevel::{GoodTime, WorkNow};
    for minimum in [IndicatorMinimum::Setting, IndicatorMinimum::Zero] {
        // A minute of urgent work is work now; just under it is not, whatever the minimum.
        assert_eq!(level_under(minimum, 1.0, 1.0, 0.0, None), WorkNow);
        assert_eq!(
            level_under(minimum, 2.0, 1.0_f64.next_down(), 0.0, None),
            GoodTime,
            "{minimum:?}"
        );
        // More memory-saving work than the maximum is work now; exactly the maximum is not.
        assert_eq!(
            level_under(minimum, 30.0_f64.next_up(), 0.0, 0.0, None),
            WorkNow
        );
        assert_eq!(level_under(minimum, 30.0, 0.0, 0.0, None), GoodTime);
    }
}

#[test]
fn the_same_work_under_the_minimum_reads_lower_when_deciding_to_start_than_while_reviewing() {
    use IndicatorLevel::{BelowGood, GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    use IndicatorMinimum::{Setting, Zero};
    let cases = [
        // A minute and a half of memory-saving work, under the minimum of two.
        ((1.5, 0.0, None), (BelowGood, GoodTime)),
        ((1.5, 0.0, Some([0.0; 3])), (Stop, GoodTime)),
        // New cards that fit, under the minimum.
        ((0.0, 1.3, None), (BelowGood, GoodTime)),
        // Early work under the minimum at each cut-off.
        ((0.0, 0.0, Some([0.5, 0.5, 0.5])), (Stop, GoodTime)),
        ((0.0, 0.0, Some([0.0, 0.5, 0.5])), (Stop, TakeItOrLeaveIt)),
        ((0.0, 0.0, Some([0.0, 0.0, 0.5])), (Stop, TimeToBurn)),
    ];
    for ((memory_saving, new_fit, early), expected) in cases {
        let read = |minimum| level_under(minimum, memory_saving, 0.0, new_fit, early);
        assert_eq!(
            (read(Setting), read(Zero)),
            expected,
            "{memory_saving} {new_fit} {early:?}"
        );
    }
    // Each amount at or above the minimum alone: both read alike.
    for minimum in [Setting, Zero] {
        assert_eq!(level_under(minimum, 2.0, 0.0, 0.0, None), GoodTime);
        assert_eq!(
            level_under(minimum, 0.0, 0.0, 0.0, Some([0.0, 2.0, 2.0])),
            TakeItOrLeaveIt
        );
    }
}

/// The reading of `offered`, efficiency estimated, with `new_fit` new cards admitted, under `minimum`.
fn read_one(
    model: &Model,
    offered: Vec<SchedulerOffered>,
    memories: &[IndicatorMemory],
    new_fit: usize,
    minimum: IndicatorMinimum,
) -> Indicator {
    let mut survey = survey(offered, Vec::new());
    survey.intake.new_fit = new_fit;
    survey.intake.new_fit_minutes = new_fit as f64 * SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES;
    indicator_read(&IndicatorInput {
        survey: &survey,
        model,
        memories,
        settings: settings(),
        answer: answer(3.0, 6.0),
        reference: unknown(3),
        decks: &[],
        efficiency: ready(),
        minimum,
    })
    .unwrap()
}

#[test]
fn while_reviewing_exactly_one_card_on_offer_reaches_its_level_where_deciding_to_start_it_does_not()
{
    use IndicatorLevel::{GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    let model = model();
    let due = due_card(&model, "anki:1", &[(0, Grade::Good)], 6 * DAY_MS);
    let lapse = offer(
        "anki:2",
        SchedulerOffer::LapseReturn {
            predicted_recall: 0.4,
            failed_ms: NOW_MS - 11 * MINUTE_MS,
        },
    );
    let new = offer("anki:3", SchedulerOffer::New { order: 1 });
    let memories = std::slice::from_ref(&due.memory);
    let cases: Vec<(&str, Vec<SchedulerOffered>, usize, IndicatorLevel)> = vec![
        ("nothing", vec![], 0, Stop),
        ("a due card", vec![due_offer(&due)], 0, GoodTime),
        ("a lapse return", vec![lapse], 0, GoodTime),
        ("a new card that fits", vec![new.clone()], 1, GoodTime),
        ("a new card the intake holds back", vec![], 0, Stop),
        (
            "an early card at the good cut-off",
            vec![early("anki:4", 0.9, 0.95)],
            0,
            GoodTime,
        ),
        (
            "an early card at the fair cut-off",
            vec![early("anki:4", 0.9, 0.8)],
            0,
            TakeItOrLeaveIt,
        ),
        (
            "an early card at the low cut-off",
            vec![early("anki:4", 0.9, 0.5)],
            0,
            TimeToBurn,
        ),
        (
            "an early card below the low cut-off",
            vec![early("anki:4", 0.9, 0.3)],
            0,
            Stop,
        ),
        (
            "a guessable card",
            vec![guessable("anki:4", 0.9, Some(2.0))],
            0,
            Stop,
        ),
        (
            "a card with no estimate",
            vec![unestimated("anki:4", 0.9)],
            0,
            Stop,
        ),
    ];
    for (what, offered, new_fit, reviewing) in cases {
        let zero = read_one(
            &model,
            offered.clone(),
            memories,
            new_fit,
            IndicatorMinimum::Zero,
        );
        let setting = read_one(
            &model,
            offered,
            memories,
            new_fit,
            IndicatorMinimum::Setting,
        );
        assert_eq!(zero.level, reviewing, "{what}");
        // One card is far under the minimum of two: deciding whether to start, it is time to stop.
        assert_eq!(setting.level, Stop, "{what}");
        // The two readings differ in their level, its reason and the minimum they say they applied, nothing else.
        assert_eq!(
            (
                zero.minimum,
                zero.minimum_minutes(),
                setting.minimum,
                setting.minimum_minutes()
            ),
            (IndicatorMinimum::Zero, 0.0, IndicatorMinimum::Setting, 2.0)
        );
        assert_eq!(
            (zero.amount_min_minutes, setting.amount_min_minutes),
            (2.0, 2.0)
        );
        assert_eq!(
            Indicator {
                level: setting.level,
                reason: setting.reason,
                minimum: setting.minimum,
                ..zero
            },
            setting,
            "{what}"
        );
    }
}

#[test]
fn cards_left_unfinished_read_the_same_to_start_and_while_reviewing_whatever_the_level() {
    let model = model();
    let read = |offered: Vec<SchedulerOffered>, waiting: Vec<SchedulerWaiting>, minimum| {
        let survey = survey(offered, waiting);
        indicator_read(&IndicatorInput {
            survey: &survey,
            model: &model,
            memories: &[],
            settings: settings(),
            answer: answer(3.0, 6.0),
            reference: unknown(3),
            decks: &[],
            efficiency: ready(),
            minimum,
        })
        .unwrap()
    };
    // A lapse return on offer: below a good time to start; while reviewing it is work enough, a good time; left unfinished in both.
    let lapse = || {
        vec![offer(
            "anki:1",
            SchedulerOffer::LapseReturn {
                predicted_recall: 0.4,
                failed_ms: NOW_MS - 11 * MINUTE_MS,
            },
        )]
    };
    let starting = read(lapse(), Vec::new(), IndicatorMinimum::Setting);
    assert_eq!(starting.level, IndicatorLevel::Stop);
    assert!(starting.unfinished.is_some());
    let reviewing = read(lapse(), Vec::new(), IndicatorMinimum::Zero);
    assert_eq!(
        (reviewing.level, reviewing.unfinished),
        (IndicatorLevel::GoodTime, starting.unfinished)
    );
    // A learner back within the gap, with only an early card at the fair cut-off on offer: below a good time while reviewing too, the learner left unfinished.
    let learner = || {
        vec![wait(
            "anki:2",
            SchedulerWait::Learning,
            Some(NOW_MS + 30_000),
            Some(0.4),
        )]
    };
    let reviewing = read(
        vec![early("anki:3", 0.9, 0.8)],
        learner(),
        IndicatorMinimum::Zero,
    );
    assert_eq!(reviewing.level, IndicatorLevel::TakeItOrLeaveIt);
    let learner_unfinished = reviewing.unfinished;
    assert!(learner_unfinished.is_some());
    // With the early card at the good cut-off instead: a good time, the learner left unfinished all the same.
    let reviewing = read(
        vec![early("anki:3", 0.9, 0.95)],
        learner(),
        IndicatorMinimum::Zero,
    );
    assert_eq!(
        (reviewing.level, reviewing.unfinished),
        (IndicatorLevel::GoodTime, learner_unfinished)
    );
}

#[test]
fn a_deck_whose_first_day_does_not_fit_says_so_and_one_dearer_than_the_target_says_that() {
    use shuhari_core::indicator::{IndicatorDeckHeld, IndicatorNewIntake, IndicatorReasonNew};
    let model = model();
    let deck = |deck_id: i64, cost_ms: i64, new_free: usize| IndicatorDeckIntake {
        deck_id,
        name: format!("deck {deck_id}"),
        unseen: 5,
        introduced_recent: 0,
        first_day: DeckCost {
            cost_ms,
            ..DeckCost::PRIOR
        },
        new_free,
        charged_ms: cost_ms,
    };
    let read = |intake: SchedulerIntakeState, decks: &[IndicatorDeckIntake]| {
        let mut survey = survey(
            vec![],
            vec![wait("anki:9", SchedulerWait::Intake, None, None)],
        );
        survey.intake = intake;
        indicator_read(&IndicatorInput {
            survey: &survey,
            model: &model,
            memories: &[],
            settings: settings(),
            answer: minute_each(),
            reference: known(1.0),
            decks,
            efficiency: IndicatorEfficiencyInput::NotReady(&EfficiencyNotReady::Absent),
            minimum: IndicatorMinimum::Setting,
        })
        .unwrap()
    };
    // 1.4 minutes left of a 3-minute target: a 2.3-minute deck's cards are held for the room, a 3.5-minute deck's for the whole target, a cheap deck's fit, and a deck with no new card out of its gap says nothing.
    let room = SchedulerIntakeState {
        target_minutes: 3.0,
        room_ms: 84_000,
        cheapest_ms: Some(20_000),
        ..intake()
    };
    let decks = [
        deck(1, 138_000, 3),
        deck(2, 210_000, 2),
        deck(3, 20_000, 4),
        deck(4, 138_000, 0),
    ];
    let indicator = read(room, &decks);
    let held: Vec<(i64, Option<IndicatorDeckHeld>)> = indicator
        .decks
        .iter()
        .map(|deck| (deck.deck_id, deck.held))
        .collect();
    assert_eq!(
        held,
        vec![
            (
                1,
                Some(IndicatorDeckHeld::Room {
                    first_day_minutes: 2.3,
                    room_minutes: 1.4
                })
            ),
            (
                2,
                Some(IndicatorDeckHeld::Target {
                    first_day_minutes: 3.5,
                    target_minutes: 3.0
                })
            ),
            (3, None),
            (4, None),
        ]
    );
    // Past the target, no deck says it is held for the room: the reading says the target is used.
    let past = SchedulerIntakeState {
        admitted: false,
        room_ms: -5_000,
        admits_at_ms: Some(NOW_MS + 3_600_000),
        ..room
    };
    let indicator = read(past, &decks);
    assert_eq!(indicator.decks[0].held, None);
    assert!(matches!(
        indicator.decks[1].held,
        Some(IndicatorDeckHeld::Target { .. })
    ));
    assert_eq!(
        indicator.amounts.new_intake,
        IndicatorNewIntake::TargetUsed {
            admits_at_ms: Some(NOW_MS + 3_600_000)
        }
    );
    // Nothing studied, and the cheapest new card's first day more than the whole target: said so, not that the target leaves no room.
    let dear = SchedulerIntakeState {
        admitted: false,
        room_ms: 180_000,
        cheapest_ms: Some(210_000),
        ..room
    };
    let indicator = read(dear, &decks[1..2]);
    assert_eq!(
        indicator.amounts.new_intake,
        IndicatorNewIntake::TooDear {
            first_day_minutes: 3.5,
            target_minutes: 3.0
        }
    );
    assert!(matches!(
        indicator.reason,
        shuhari_core::indicator::IndicatorReason::BelowGood {
            new: IndicatorReasonNew::TooDear { .. },
            ..
        }
    ));
}
