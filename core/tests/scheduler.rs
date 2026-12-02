//! The paced scheduler, mostly against a fake recall curve whose values and crossings are exact.

#[path = "support/parity.rs"]
mod parity;

use std::collections::BTreeSet;

use shuhari_core::history::{Grade, HistoryCard, HistoryResponse, HistoryShuhariReview};
use shuhari_core::model::{MODEL_DEFAULT_PARAMETERS, Model, ModelCrossing};
use shuhari_core::scheduler::{
    SCHEDULER_AHEAD_RECALL_MAX, SCHEDULER_CONFIRM_ARM_PROBABILITY,
    SCHEDULER_FIRST_DAY_REST_CONFIRMING_MINUTES, SCHEDULER_FIRST_DAY_REST_HELD_MINUTES,
    SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES, SCHEDULER_LAPSE_RETURN_MS,
    SCHEDULER_LAPSE_RETURN_SHOWINGS, SCHEDULER_LEARNING_HOLD_MS,
    SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES, SCHEDULER_NEW_CARD_FIRST_DAY_MS,
    SCHEDULER_RESHOW_GAP_MAX_MS, SchedulerAnomaly, SchedulerAnomalyKind, SchedulerAsk,
    SchedulerCard, SchedulerChoice, SchedulerConfirmArm, SchedulerDecision, SchedulerEfficiency,
    SchedulerError, SchedulerIntake, SchedulerIntakeCost, SchedulerIntakeState, SchedulerKind,
    SchedulerLapseReturns, SchedulerLearners, SchedulerMemory, SchedulerNothing, SchedulerOffer,
    SchedulerOffered, SchedulerPaced, SchedulerPhase, SchedulerPick, SchedulerReason,
    SchedulerRecall, SchedulerSurvey, SchedulerTier, SchedulerWait, SchedulerWaiting,
    scheduler_confirm_draw, scheduler_first_day_rest_ms,
};
use shuhari_core::study::{STUDY_WINDOW_MS, StudyCounted, StudyLog, StudyShowing};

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
const ASKS: [SchedulerAsk; 2] = [SchedulerAsk::Next, SchedulerAsk::New];

fn paced() -> SchedulerPaced {
    SchedulerPaced::new(0.5, GAP_MS).unwrap()
}

/// A card reviewed (and shown) `elapsed_ms` before `NOW_MS`, whose recall then is `1 - elapsed / length`.
fn reviewed(card_id: &str, length_ms: u64, elapsed_ms: i64) -> SchedulerCard<u64> {
    SchedulerCard {
        card_id: card_id.to_string(),
        memory: Some(SchedulerMemory {
            guessable: false,
            state: length_ms,
            last_review_ms: NOW_MS - elapsed_ms,
            phase: SchedulerPhase::Review,
        }),
        last_shown_ms: Some(NOW_MS - elapsed_ms),
        new_order: 0,
        first_day_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
    }
}

/// `reviewed`, the review a failure after a lapse whose return is pending, with `showings_since` showings of other cards since.
fn lapsed(
    card_id: &str,
    length_ms: u64,
    elapsed_ms: i64,
    showings_since: u64,
) -> SchedulerCard<u64> {
    let mut card = reviewed(card_id, length_ms, elapsed_ms);
    card.memory.as_mut().unwrap().phase = SchedulerPhase::LapseReturn { showings_since };
    card
}

fn new_card(card_id: &str, new_order: i64) -> SchedulerCard<u64> {
    SchedulerCard {
        card_id: card_id.to_string(),
        memory: None,
        last_shown_ms: None,
        new_order,
        first_day_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
    }
}

/// The owner's target, 20 minutes a day.
const TARGET_MINUTES: f64 = 20.0;

/// No study in the last 24 hours: room for every new card.
fn open() -> SchedulerIntake<'static> {
    static STUDY: StudyLog = StudyLog::EMPTY;
    SchedulerIntake {
        target_minutes: TARGET_MINUTES,
        study: &STUDY,
        counted: StudyCounted::ExceptEarly,
        cost: SchedulerIntakeCost::DeckFirstDay,
    }
}

fn decide_with(
    recall: &dyn SchedulerRecall<State = u64>,
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
) -> SchedulerDecision {
    paced()
        .decide(recall, NOW_MS, cards, ask, open(), None)
        .unwrap()
}

/// A decision on the linear curve made with `efficiency`, checked by `answer_check`.
fn decide_by(
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
    efficiency: Option<&dyn SchedulerEfficiency<State = u64>>,
) -> SchedulerDecision {
    let decision = paced()
        .decide(&CurveLinear, NOW_MS, cards, ask, open(), efficiency)
        .unwrap();
    answer_check(cards, ask, &decision, efficiency);
    decision
}

/// With no efficiency estimate.
fn decide(cards: &[SchedulerCard<u64>], ask: SchedulerAsk) -> SchedulerDecision {
    decide_by(cards, ask, None)
}

/// With the fake estimate `EfficiencyByLength`.
fn decide_estimated(cards: &[SchedulerCard<u64>], ask: SchedulerAsk) -> SchedulerDecision {
    decide_by(cards, ask, Some(&EfficiencyByLength))
}

type Decider = fn(&[SchedulerCard<u64>], SchedulerAsk) -> SchedulerDecision;

/// Both ways of deciding: without an estimate and with one.
const DECIDERS: [Decider; 2] = [decide, decide_estimated];

fn next(cards: &[SchedulerCard<u64>]) -> SchedulerDecision {
    decide(cards, SchedulerAsk::Next)
}

fn pick(decision: &SchedulerDecision) -> &SchedulerPick {
    match &decision.choice {
        SchedulerChoice::Card(pick) => pick,
        SchedulerChoice::Nothing(nothing) => panic!("expected a card, got {nothing:?}"),
    }
}

fn picked(decision: &SchedulerDecision) -> &str {
    &pick(decision).card_id
}

fn nothing(decision: &SchedulerDecision) -> SchedulerNothing {
    match &decision.choice {
        SchedulerChoice::Nothing(nothing) => *nothing,
        SchedulerChoice::Card(pick) => panic!("expected nothing, got {pick:?}"),
    }
}

/// Nothing now, the next at `next_at_ms`, with no lapse return or learner waiting, no study and no new card free to show.
fn nothing_at(next_at_ms: Option<i64>) -> SchedulerNothing {
    SchedulerNothing {
        next_at_ms,
        lapse_returns: SchedulerLapseReturns {
            pending: 0,
            first_at_ms: None,
        },
        learners: SchedulerLearners {
            on_offer: 0,
            waiting: 0,
            first_at_ms: None,
        },
        intake: SchedulerIntakeState {
            study_minutes: 0.0,
            study_counted_minutes: 0.0,
            target_minutes: TARGET_MINUTES,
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
        },
    }
}

fn offered(decision: &SchedulerDecision) -> Vec<(&str, SchedulerReason)> {
    decision
        .survey
        .offered
        .iter()
        .map(|offered| (offered.card_id.as_str(), offered.offer.reason()))
        .collect()
}

fn waiting<'a>(decision: &'a SchedulerDecision, card_id: &str) -> &'a SchedulerWaiting {
    decision
        .survey
        .waiting
        .iter()
        .find(|waiting| waiting.card_id == card_id)
        .unwrap_or_else(|| panic!("{card_id} is not waiting: {decision:?}"))
}

fn recall_of(length_ms: u64, elapsed_ms: u64) -> f32 {
    CurveLinear.recall(&length_ms, elapsed_ms)
}

/// Every reading of a decision agrees with its survey, `efficiency` the estimate it was made with: each card stands in exactly one place, the tiers come in order and each is ranked by its own key, a card not yet due is on offer exactly when the rules allow and in the tier its guessable kind and the estimate put it in, the pick is the first card on offer for the ask, `Nothing` comes exactly when nothing is on offer for it and its times are those of the cards waiting, and an estimate only re-sorts the cards not yet due.
fn answer_check(
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
    decision: &SchedulerDecision,
    efficiency: Option<&dyn SchedulerEfficiency<State = u64>>,
) {
    let redecide = |ask, efficiency: Option<&dyn SchedulerEfficiency<State = u64>>| {
        paced()
            .decide(&CurveLinear, NOW_MS, cards, ask, open(), efficiency)
            .unwrap()
            .survey
    };
    let threshold = paced().recall_threshold();
    let card_of = |card_id: &str| {
        cards
            .iter()
            .find(|card| card.card_id == card_id)
            .unwrap_or_else(|| panic!("{card_id} was not given"))
    };
    let survey = &decision.survey;
    let mut seen: Vec<&str> = survey
        .offered
        .iter()
        .map(|offered| offered.card_id.as_str())
        .chain(
            survey
                .waiting
                .iter()
                .map(|waiting| waiting.card_id.as_str()),
        )
        .collect();
    seen.sort();
    let mut given: Vec<&str> = cards.iter().map(|card| card.card_id.as_str()).collect();
    given.sort();
    assert_eq!(seen, given, "every card stands in exactly one place");
    let waiting_ids: Vec<&str> = survey
        .waiting
        .iter()
        .map(|waiting| waiting.card_id.as_str())
        .collect();
    assert!(
        waiting_ids.is_sorted(),
        "waiting cards are by card id: {waiting_ids:?}"
    );
    for waiting in &survey.waiting {
        if let Some(until_ms) = waiting.until_ms {
            assert!(until_ms > survey.now_ms, "{waiting:?} comes on offer later");
        }
        let new = card_of(&waiting.card_id).memory.is_none();
        assert_eq!(
            new,
            waiting.kind == SchedulerKind::New,
            "{waiting:?}: its kind says whether it is new"
        );
    }
    let reasons: Vec<SchedulerReason> = survey
        .offered
        .iter()
        .map(|offered| offered.offer.reason())
        .collect();
    let tiers: Vec<SchedulerTier> = reasons.iter().map(|reason| reason.tier()).collect();
    assert!(tiers.is_sorted(), "offered in priority order: {reasons:?}");
    // Within a tier, each by its own key, then by card id.
    for pair in survey.offered.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let order = match (&a.offer, &b.offer) {
            (
                SchedulerOffer::Due {
                    predicted_recall: x,
                },
                SchedulerOffer::Due {
                    predicted_recall: y,
                },
            ) => x.total_cmp(y),
            (SchedulerOffer::New { order: x }, SchedulerOffer::New { order: y }) => x.cmp(y),
            (
                SchedulerOffer::Early { efficiency: x, .. },
                SchedulerOffer::Early { efficiency: y, .. },
            ) => y.total_cmp(x),
            (
                SchedulerOffer::EarlyGuessable { due_at_ms: x, .. },
                SchedulerOffer::EarlyGuessable { due_at_ms: y, .. },
            )
            | (
                SchedulerOffer::EarlyUnestimated { due_at_ms: x, .. },
                SchedulerOffer::EarlyUnestimated { due_at_ms: y, .. },
            ) => (x.is_none(), x).cmp(&(y.is_none(), y)),
            _ if a.offer.reason().tier() == SchedulerTier::Returning
                && b.offer.reason().tier() == SchedulerTier::Returning =>
            {
                a.offer.returning_ms().cmp(&b.offer.returning_ms())
            }
            _ => continue,
        };
        assert_eq!(
            order.then(a.card_id.cmp(&b.card_id)),
            std::cmp::Ordering::Less,
            "{a:?} before {b:?}"
        );
    }
    for offered in &survey.offered {
        // A lapse return can come early, by showings; a learner's time has always come.
        if let SchedulerOffer::Learning { due_ms, .. }
        | SchedulerOffer::LearningConfirm { due_ms, .. }
        | SchedulerOffer::LearningFollowup { due_ms, .. } = offered.offer
        {
            assert!(due_ms <= survey.now_ms, "{offered:?}");
        }
    }
    // New cards are on offer for the scheduler's own choice only while the intake admits them; asked for, always.
    if ask != SchedulerAsk::New && !survey.intake.admitted {
        assert_eq!(survey.offered_count(SchedulerReason::New), 0);
    }
    for waiting in &survey.waiting {
        if waiting.wait == SchedulerWait::Intake {
            assert!(ask != SchedulerAsk::New && !survey.intake.admitted);
        }
    }
    let new_free = cards
        .iter()
        .filter(|card| card.memory.is_none())
        .filter(|card| {
            card.last_shown_ms
                .is_none_or(|shown_ms| shown_ms + GAP_MS <= survey.now_ms)
        })
        .count();
    assert!(survey.intake.new_fit <= new_free);
    let learners = survey.learners();
    assert_eq!(
        learners.on_offer + learners.waiting,
        survey
            .offered
            .iter()
            .filter(|offered| matches!(
                offered.offer.reason(),
                SchedulerReason::Learning
                    | SchedulerReason::LearningConfirm
                    | SchedulerReason::LearningFollowup
            ))
            .count()
            + survey
                .waiting
                .iter()
                .filter(|waiting| waiting.wait.learner())
                .count()
    );
    // A reviewed card under the threshold rule, out of its re-show gap: due below the threshold, on offer not yet due below the limit, and waiting for the limit's crossing at or above it.
    let gap_free = |card: &SchedulerCard<u64>| {
        let memory = card.memory.as_ref().unwrap();
        card.last_shown_ms
            .max(Some(memory.last_review_ms))
            .unwrap()
            .saturating_add(GAP_MS)
            <= survey.now_ms
    };
    for offered in &survey.offered {
        let card = card_of(&offered.card_id);
        let reason = offered.offer.reason();
        if reason == SchedulerReason::Due {
            assert!(offered.offer.predicted_recall().unwrap() < threshold);
        }
        if !reason.not_due() {
            continue;
        }
        let memory = card.memory.as_ref().unwrap();
        assert_eq!(
            memory.phase,
            SchedulerPhase::Review,
            "{offered:?}: only a card under the threshold rule is offered before it is due"
        );
        assert!(gap_free(card), "{offered:?} is out of its gap");
        let predicted_recall = offered.offer.predicted_recall().unwrap();
        assert!(
            (threshold..SCHEDULER_AHEAD_RECALL_MAX).contains(&predicted_recall),
            "{offered:?}"
        );
        let due_at_ms = CurveLinear
            .crossing(&memory.state, threshold)
            .moment_ms(memory.last_review_ms);
        let unestimated = SchedulerOffer::EarlyUnestimated {
            predicted_recall,
            due_at_ms,
        };
        let expected = match efficiency {
            None => unestimated,
            Some(efficiency) => {
                let taken = efficiency.efficiency(&memory.state, predicted_recall);
                match (memory.guessable, taken) {
                    (true, efficiency) => SchedulerOffer::EarlyGuessable {
                        predicted_recall,
                        due_at_ms,
                        efficiency,
                    },
                    (false, Some(efficiency)) => SchedulerOffer::Early {
                        predicted_recall,
                        efficiency,
                    },
                    (false, None) => unestimated,
                }
            }
        };
        assert_eq!(offered.offer, expected, "{}", offered.card_id);
        assert_eq!(offered.offer.efficiency(), expected.efficiency());
    }
    for waiting in &survey.waiting {
        let card = card_of(&waiting.card_id);
        let Some(memory) = &card.memory else {
            continue;
        };
        if memory.phase != SchedulerPhase::Review {
            continue;
        }
        let SchedulerKind::Reviewed { predicted_recall } = waiting.kind else {
            panic!("{waiting:?} has a history");
        };
        if gap_free(card) {
            assert_eq!(waiting.wait, SchedulerWait::RecallHigh, "{waiting:?}");
            assert!(
                predicted_recall >= SCHEDULER_AHEAD_RECALL_MAX,
                "{waiting:?}"
            );
            assert_eq!(
                waiting.until_ms,
                CurveLinear
                    .crossing(&memory.state, SCHEDULER_AHEAD_RECALL_MAX)
                    .moment_ms(memory.last_review_ms),
                "{waiting:?} waits for its recall to fall below the limit"
            );
        } else {
            assert_eq!(waiting.wait, SchedulerWait::ReshowGap, "{waiting:?}");
        }
    }
    let first = match ask {
        SchedulerAsk::New => survey
            .offered
            .iter()
            .position(|offered| offered.offer.reason() == SchedulerReason::New),
        SchedulerAsk::Next => (!survey.offered.is_empty()).then_some(0),
    };
    let pending = survey
        .offered
        .iter()
        .filter(|offered| offered.offer.reason() == SchedulerReason::LapseReturn)
        .count()
        + survey
            .waiting
            .iter()
            .filter(|waiting| matches!(waiting.wait, SchedulerWait::LapseReturn { .. }))
            .count();
    assert_eq!(survey.lapse_returns().pending, pending);
    match (&decision.choice, first) {
        (SchedulerChoice::Card(pick), Some(place)) => {
            let SchedulerOffered { card_id, offer } = &survey.offered[place];
            assert_eq!(
                (&pick.card_id, &pick.offer, pick.place),
                (card_id, offer, place)
            );
            assert_eq!(pick.user_override, ask == SchedulerAsk::New);
        }
        (SchedulerChoice::Nothing(nothing), None) => {
            let next_at_ms = survey
                .waiting
                .iter()
                .filter(|waiting| match ask {
                    SchedulerAsk::New => waiting.kind == SchedulerKind::New,
                    SchedulerAsk::Next => {
                        !matches!(waiting.wait, SchedulerWait::LapseReturn { .. })
                            && !waiting.wait.learner()
                    }
                })
                .filter_map(|waiting| waiting.until_ms)
                .min();
            assert_eq!(nothing.next_at_ms, next_at_ms);
            assert_eq!(nothing.lapse_returns, survey.lapse_returns());
            assert_eq!(nothing.learners, learners);
            assert_eq!(nothing.intake, survey.intake);
            assert_eq!(
                nothing.any_at_ms(),
                [
                    nothing.next_at_ms,
                    nothing.lapse_returns.first_at_ms,
                    nothing.learners.first_at_ms
                ]
                .into_iter()
                .flatten()
                .min()
            );
        }
        (choice, first) => panic!("the choice {choice:?} does not follow the survey ({first:?})"),
    }
    assert_eq!(
        survey.offered_count(SchedulerReason::New),
        reasons
            .iter()
            .filter(|reason| **reason == SchedulerReason::New)
            .count()
    );
    if efficiency.is_some() {
        // An estimate only re-sorts the cards not yet due: everything above them is on offer as it was, the same cards are not yet due, and the same wait.
        let plain = redecide(ask, None);
        let above = |survey: &SchedulerSurvey| -> Vec<SchedulerOffered> {
            survey
                .offered
                .iter()
                .filter(|offered| !offered.offer.reason().not_due())
                .cloned()
                .collect()
        };
        let not_due = |survey: &SchedulerSurvey| -> BTreeSet<String> {
            survey
                .offered
                .iter()
                .filter(|offered| offered.offer.reason().not_due())
                .map(|offered| offered.card_id.clone())
                .collect()
        };
        assert_eq!(above(survey), above(&plain));
        assert_eq!(not_due(survey), not_due(&plain));
        assert_eq!(survey.waiting, plain.waiting);
    }
    if ask == SchedulerAsk::New {
        // Asked for a new card: everything on offer for the scheduler's own choice is on offer, in the same order, and any card on offer only now is a new one (one the intake held back).
        let ordinary = redecide(SchedulerAsk::Next, efficiency);
        let mut asked = survey.offered.iter();
        for offered in &ordinary.offered {
            assert!(
                asked.any(|other| other == offered),
                "{offered:?} is on offer, in order, for a new card asked for"
            );
        }
        for offered in &survey.offered {
            if !ordinary.offered.contains(offered) {
                assert_eq!(offered.offer.reason(), SchedulerReason::New);
            }
        }
    }
}

#[test]
fn settings_out_of_range_are_refused() {
    for value in [0.0, 1.0, -0.1, 1.5, f32::NAN] {
        assert!(matches!(
            SchedulerPaced::new(value, GAP_MS),
            Err(SchedulerError::ThresholdInvalid { .. })
        ));
    }
    for value in [-1, SCHEDULER_RESHOW_GAP_MAX_MS + 1, i64::MAX] {
        assert_eq!(
            SchedulerPaced::new(0.5, value),
            Err(SchedulerError::ReshowGapInvalid { value })
        );
    }
    assert!(SchedulerPaced::new(0.5, 0).is_ok());
    assert!(SchedulerPaced::new(0.5, SCHEDULER_RESHOW_GAP_MAX_MS).is_ok());
}

#[test]
fn recall_equal_to_the_threshold_is_not_below_it() {
    // Recall exactly 0.5 against a threshold of 0.5: on offer, but not yet due; one millisecond later it is below, and due.
    let decision = next(&[reviewed("a", 2_000_000, 1_000_000)]);
    assert_eq!(
        decision.survey.offered,
        [SchedulerOffered {
            card_id: "a".to_string(),
            offer: SchedulerOffer::EarlyUnestimated {
                predicted_recall: 0.5,
                due_at_ms: Some(NOW_MS + 1),
            },
        }]
    );
    assert_eq!(
        pick(&next(&[reviewed("a", 2_000_000, 1_000_001)]))
            .offer
            .reason(),
        SchedulerReason::Due
    );
}

#[test]
fn due_cards_are_offered_lowest_recall_first_with_ties_by_card_id() {
    let cards = [
        reviewed("low", 1_000_000, 900_000),
        reviewed("b-tie", 1_000_000, 600_000),
        reviewed("above", 1_000_000, 100_000),
        reviewed("a-tie", 1_000_000, 600_000),
        reviewed("high", 1_000_000, 510_000),
        new_card("new", 0),
    ];
    let decision = next(&cards);
    let due = |card_id: &str, elapsed_ms: u64| SchedulerOffered {
        card_id: card_id.to_string(),
        offer: SchedulerOffer::Due {
            predicted_recall: recall_of(1_000_000, elapsed_ms),
        },
    };
    assert_eq!(
        decision.survey.offered,
        vec![
            due("low", 900_000),
            due("a-tie", 600_000),
            due("b-tie", 600_000),
            due("high", 510_000),
            SchedulerOffered {
                card_id: "new".to_string(),
                offer: SchedulerOffer::New { order: 0 },
            },
            // Not yet due: it falls below the threshold 500_001 ms after its review.
            SchedulerOffered {
                card_id: "above".to_string(),
                offer: SchedulerOffer::EarlyUnestimated {
                    predicted_recall: recall_of(1_000_000, 100_000),
                    due_at_ms: Some(NOW_MS - 100_000 + 500_001),
                },
            },
        ]
    );
    assert_eq!(
        pick(&decision),
        &SchedulerPick {
            card_id: "low".to_string(),
            offer: SchedulerOffer::Due {
                predicted_recall: recall_of(1_000_000, 900_000)
            },
            place: 0,
            user_override: false,
        }
    );
    assert!(decision.survey.waiting.is_empty());
}

#[test]
fn lapse_returns_come_first_then_due_then_new_then_not_due() {
    // Its return has come, though the model is all but certain of it.
    let returned = lapsed("returned", 1_000_000_000, SCHEDULER_LAPSE_RETURN_MS, 0);
    let due = reviewed("due", 1_000_000, 600_000);
    let new = new_card("new", 1);
    let not_due = reviewed("not-due", 1_000_000, 100_000);
    let all = [not_due.clone(), new.clone(), due.clone(), returned.clone()];
    let ordinary = next(&all);
    assert_eq!(
        offered(&ordinary),
        [
            ("returned", SchedulerReason::LapseReturn),
            ("due", SchedulerReason::Due),
            ("new", SchedulerReason::New),
            ("not-due", SchedulerReason::EarlyUnestimated),
        ]
    );
    assert_eq!(picked(&ordinary), "returned");
    assert_eq!(
        picked(&next(&[not_due.clone(), new.clone(), due.clone()])),
        "due"
    );
    assert_eq!(picked(&next(&[not_due.clone(), new.clone()])), "new");
    // Alone, the card not yet due is the scheduler's own pick.
    let alone = next(std::slice::from_ref(&not_due));
    assert_eq!(
        pick(&alone),
        &SchedulerPick {
            card_id: "not-due".to_string(),
            offer: SchedulerOffer::EarlyUnestimated {
                predicted_recall: recall_of(1_000_000, 100_000),
                due_at_ms: Some(NOW_MS - 100_000 + 500_001),
            },
            place: 0,
            user_override: false,
        }
    );
    let new_asked = decide(&all, SchedulerAsk::New);
    assert_eq!(
        (
            picked(&new_asked),
            pick(&new_asked).place,
            pick(&new_asked).user_override
        ),
        ("new", 2, true)
    );
}

#[test]
fn a_lapse_returns_after_ten_minutes_whatever_its_predicted_recall() {
    // Near certain by the model, and not yet ten minutes on.
    let early = lapsed("a", 1_000_000_000, SCHEDULER_LAPSE_RETURN_MS - 1, 0);
    let decision = next(std::slice::from_ref(&early));
    assert_eq!(
        decision.survey.waiting,
        vec![SchedulerWaiting {
            card_id: "a".to_string(),
            wait: SchedulerWait::LapseReturn {
                failed_ms: NOW_MS - SCHEDULER_LAPSE_RETURN_MS + 1,
                showings_since: 0,
            },
            until_ms: Some(NOW_MS + 1),
            kind: SchedulerKind::Reviewed {
                predicted_recall: recall_of(1_000_000_000, SCHEDULER_LAPSE_RETURN_MS as u64 - 1)
            },
        }]
    );
    assert_eq!(
        nothing(&decision),
        SchedulerNothing {
            next_at_ms: None,
            lapse_returns: SchedulerLapseReturns {
                pending: 1,
                first_at_ms: Some(NOW_MS + 1),
            },
            ..nothing_at(None)
        }
    );
    let on_time = lapsed("a", 1_000_000_000, SCHEDULER_LAPSE_RETURN_MS, 0);
    assert_eq!(
        pick(&next(&[on_time])).offer,
        SchedulerOffer::LapseReturn {
            predicted_recall: recall_of(1_000_000_000, SCHEDULER_LAPSE_RETURN_MS as u64),
            failed_ms: NOW_MS - SCHEDULER_LAPSE_RETURN_MS,
        }
    );
    // Below the threshold before its return has come: it waits for the return all the same...
    let due_early = lapsed("a", 1_000_000, 550_000, 0);
    let decision = next(std::slice::from_ref(&due_early));
    assert_eq!(
        (
            waiting(&decision, "a").wait,
            waiting(&decision, "a").until_ms
        ),
        (
            SchedulerWait::LapseReturn {
                failed_ms: NOW_MS - 550_000,
                showings_since: 0
            },
            Some(NOW_MS + 50_000)
        )
    );
    // ...and when the return comes it is a lapse return, not a due card.
    let due_on_time = lapsed("a", 1_000_000, SCHEDULER_LAPSE_RETURN_MS, 0);
    assert_eq!(
        offered(&next(&[due_on_time])),
        [("a", SchedulerReason::LapseReturn)]
    );
}

#[test]
fn a_lapse_returns_after_thirty_other_showings_if_they_come_first() {
    let decision = next(&[lapsed(
        "a",
        1_000_000_000,
        120_000,
        SCHEDULER_LAPSE_RETURN_SHOWINGS - 1,
    )]);
    assert_eq!(
        (
            waiting(&decision, "a").wait,
            waiting(&decision, "a").until_ms
        ),
        (
            SchedulerWait::LapseReturn {
                failed_ms: NOW_MS - 120_000,
                showings_since: SCHEDULER_LAPSE_RETURN_SHOWINGS - 1
            },
            Some(NOW_MS - 120_000 + SCHEDULER_LAPSE_RETURN_MS)
        )
    );
    let returned = next(&[lapsed(
        "a",
        1_000_000_000,
        120_000,
        SCHEDULER_LAPSE_RETURN_SHOWINGS,
    )]);
    assert_eq!(offered(&returned), [("a", SchedulerReason::LapseReturn)]);
    // Never inside the re-show gap: shown 30 s ago, it comes when the gap ends.
    let decision = next(&[lapsed(
        "a",
        1_000_000_000,
        30_000,
        SCHEDULER_LAPSE_RETURN_SHOWINGS,
    )]);
    assert_eq!(waiting(&decision, "a").until_ms, Some(NOW_MS + 30_000));
    assert!(matches!(
        waiting(&decision, "a").wait,
        SchedulerWait::LapseReturn { .. }
    ));
}

#[test]
fn a_lapse_return_stays_pending_however_long_it_waits() {
    // A year after the lapse, with recall long gone: still the lapse return, and first.
    let year = 365 * 86_400_000;
    let cards = [
        lapsed("old", 1_000_000, year, 0),
        reviewed("due", 1_000_000, 900_000),
    ];
    let decision = next(&cards);
    assert_eq!(
        offered(&decision),
        [
            ("old", SchedulerReason::LapseReturn),
            ("due", SchedulerReason::Due)
        ]
    );
    assert_eq!(
        decision.survey.lapse_returns(),
        SchedulerLapseReturns {
            pending: 1,
            first_at_ms: Some(NOW_MS)
        }
    );
}

#[test]
fn lapse_returns_are_offered_oldest_lapse_first_with_ties_by_card_id() {
    let cards = [
        lapsed("recent", 1_000_000_000, 700_000, 0),
        lapsed("b-tie", 1_000_000_000, 800_000, 0),
        lapsed("oldest", 1_000_000_000, 900_000, 0),
        lapsed("a-tie", 1_000_000_000, 800_000, 0),
    ];
    assert_eq!(
        offered(&next(&cards)),
        [
            ("oldest", SchedulerReason::LapseReturn),
            ("a-tie", SchedulerReason::LapseReturn),
            ("b-tie", SchedulerReason::LapseReturn),
            ("recent", SchedulerReason::LapseReturn),
        ]
    );
}

#[test]
fn cards_not_due_are_offered_soonest_due_first_never_inside_the_gap_or_near_certain() {
    let shown = |mut card: SchedulerCard<u64>| {
        card.last_shown_ms = Some(NOW_MS - 10_000);
        card
    };
    let cards = [
        reviewed("late", 2_000_000, 400_000),
        reviewed("soon", 1_000_000, 400_000),
        reviewed("a-soon", 1_000_000, 400_000),
        // Just below the limit, exactly at it, and above it, all out of their re-show gap.
        reviewed("below", 10_000_000, 300_001),
        reviewed("edge", 10_000_000, 300_000),
        reviewed("near", 10_000_000, 290_000),
        // Inside the gap, which ends 50 s from now: below the limit, falling below it before the gap ends, and after.
        shown(reviewed("gap", 1_000_000, 400_000)),
        shown(reviewed("gap-near", 10_000_000, 290_000)),
        shown(reviewed("gap-nearer", 10_000_000, 200_000)),
        reviewed("due", 1_000_000, 600_000),
    ];
    let decision = next(&cards);
    assert_eq!(
        offered(&decision),
        [
            ("due", SchedulerReason::Due),
            ("a-soon", SchedulerReason::EarlyUnestimated),
            ("soon", SchedulerReason::EarlyUnestimated),
            ("late", SchedulerReason::EarlyUnestimated),
            ("below", SchedulerReason::EarlyUnestimated),
        ]
    );
    assert_eq!(
        decision.survey.offered[1].offer,
        SchedulerOffer::EarlyUnestimated {
            predicted_recall: recall_of(1_000_000, 400_000),
            due_at_ms: Some(NOW_MS + 100_001),
        }
    );
    // With an estimate the same cards are on offer, ranked by it.
    let estimated = decide_estimated(&cards, SchedulerAsk::Next);
    assert_eq!(
        offered(&estimated)[1..],
        [
            ("a-soon", SchedulerReason::Early),
            ("below", SchedulerReason::Early),
            ("late", SchedulerReason::Early),
            ("soon", SchedulerReason::Early),
        ]
    );
    // Their recall falls below 0.97 at 300_001 ms after the review; inside the gap, a card waits for the later of that and the gap's end.
    for decision in [decision, estimated] {
        let waits: Vec<(&str, SchedulerWait, Option<i64>)> = decision
            .survey
            .waiting
            .iter()
            .map(|waiting| (waiting.card_id.as_str(), waiting.wait, waiting.until_ms))
            .collect();
        assert_eq!(
            waits,
            [
                ("edge", SchedulerWait::RecallHigh, Some(NOW_MS + 1)),
                ("gap", SchedulerWait::ReshowGap, Some(NOW_MS + 50_000)),
                ("gap-near", SchedulerWait::ReshowGap, Some(NOW_MS + 50_000)),
                (
                    "gap-nearer",
                    SchedulerWait::ReshowGap,
                    Some(NOW_MS + 100_001)
                ),
                ("near", SchedulerWait::RecallHigh, Some(NOW_MS + 10_001)),
            ]
        );
    }
}

#[test]
fn the_ahead_limit_is_timed_by_its_own_crossing_not_the_threshold_s() {
    // Crossings answered per threshold by the seam (one millisecond off the curve's own, so the answer is seen to be the seam's): a scheduler that asked with the wrong threshold gets a different time.
    struct CurveByThreshold;
    impl SchedulerRecall for CurveByThreshold {
        type State = u64;
        fn recall(&self, length_ms: &u64, elapsed_ms: u64) -> f32 {
            CurveLinear.recall(length_ms, elapsed_ms)
        }
        fn crossing(&self, length_ms: &u64, threshold: f32) -> ModelCrossing {
            ModelCrossing::At {
                elapsed_ms: ((1.0 - f64::from(threshold)) * *length_ms as f64).round() as u64,
            }
        }
    }
    // Below 0.97 at 300_000 ms after its review, below the threshold at 5_000_000: it is on offer at the first, and nothing comes sooner.
    let near = reviewed("near", 10_000_000, 290_000);
    let decision = decide_with(
        &CurveByThreshold,
        std::slice::from_ref(&near),
        SchedulerAsk::Next,
    );
    assert_eq!(
        (
            waiting(&decision, "near").wait,
            waiting(&decision, "near").until_ms
        ),
        (SchedulerWait::RecallHigh, Some(NOW_MS - 290_000 + 300_000))
    );
    assert_eq!(
        nothing(&decision),
        nothing_at(Some(NOW_MS - 290_000 + 300_000))
    );
    // Under a threshold above the limit a card comes due before its recall falls below the limit, and waits for that.
    let nearer = reviewed("nearer", 10_000_000, 100_000);
    let decision = SchedulerPaced::new(0.98, GAP_MS)
        .unwrap()
        .decide(
            &CurveByThreshold,
            NOW_MS,
            std::slice::from_ref(&nearer),
            SchedulerAsk::Next,
            open(),
            None,
        )
        .unwrap();
    assert_eq!(
        (
            waiting(&decision, "nearer").wait,
            waiting(&decision, "nearer").until_ms
        ),
        (SchedulerWait::RecallHigh, Some(NOW_MS - 100_000 + 200_000))
    );
}

#[test]
fn nothing_now_says_when_and_how_many_lapse_returns_wait() {
    // "crossing" falls below the limit, and so comes on offer, 1001 ms from now; "lapse" returns in 540 s, the new card "gap" is free in 50 s.
    let crossing = reviewed("crossing", 10_000_000, 299_000);
    let lapse = lapsed("lapse", 1_000_000_000, 60_000, 3);
    let mut gap = new_card("gap", 1);
    gap.last_shown_ms = Some(NOW_MS - 10_000);
    let returns = SchedulerLapseReturns {
        pending: 1,
        first_at_ms: Some(NOW_MS + 540_000),
    };
    let decision = next(&[crossing.clone(), lapse.clone(), gap.clone()]);
    assert_eq!(
        nothing(&decision),
        SchedulerNothing {
            next_at_ms: Some(NOW_MS + 1001),
            lapse_returns: returns,
            ..nothing_at(None)
        }
    );
    assert_eq!(nothing(&decision).any_at_ms(), Some(NOW_MS + 1001));
    let only_lapse = nothing(&next(std::slice::from_ref(&lapse)));
    assert_eq!(
        only_lapse,
        SchedulerNothing {
            next_at_ms: None,
            lapse_returns: returns,
            ..nothing_at(None)
        }
    );
    assert_eq!(only_lapse.any_at_ms(), Some(NOW_MS + 540_000));
    // Asked for a new card: when one can be shown.
    assert_eq!(
        nothing(&decide(&[crossing, lapse, gap], SchedulerAsk::New)).next_at_ms,
        Some(NOW_MS + 50_000)
    );
    for ask in ASKS {
        assert_eq!(nothing(&decide(&[], ask)), nothing_at(None));
    }
}

#[test]
fn a_new_card_on_request_comes_from_the_cards_on_offer() {
    let cards = [
        reviewed("due", 1_000_000, 600_000),
        new_card("new-b", 2),
        new_card("new-a", 1),
    ];
    let decision = decide(&cards, SchedulerAsk::New);
    assert_eq!(
        offered(&decision),
        [
            ("due", SchedulerReason::Due),
            ("new-a", SchedulerReason::New),
            ("new-b", SchedulerReason::New)
        ]
    );
    assert_eq!(
        pick(&decision),
        &SchedulerPick {
            card_id: "new-a".to_string(),
            offer: SchedulerOffer::New { order: 1 },
            place: 1,
            user_override: true,
        }
    );
    assert_eq!(
        nothing(&decide(
            &[reviewed("due", 1_000_000, 600_000)],
            SchedulerAsk::New
        )),
        nothing_at(None)
    );
}

#[test]
fn a_card_shown_within_the_reshow_gap_waits() {
    let mut recent = reviewed("recent", 1_000_000, 900_000);
    recent.last_shown_ms = Some(NOW_MS - GAP_MS + 1);
    let mut expired = reviewed("expired", 1_000_000, 600_000);
    expired.last_shown_ms = Some(NOW_MS - GAP_MS);
    let decision = next(&[recent.clone(), expired]);
    assert_eq!(offered(&decision), [("expired", SchedulerReason::Due)]);
    assert_eq!(
        (
            waiting(&decision, "recent").wait,
            waiting(&decision, "recent").until_ms
        ),
        (SchedulerWait::ReshowGap, Some(NOW_MS + 1))
    );
    assert_eq!(nothing(&next(&[recent])), nothing_at(Some(NOW_MS + 1)));
    // Not due and below the limit, but shown 1 s ago: on offer only when the gap ends, in 59 s.
    let mut binds = reviewed("binds", 2_000_000, 999_001);
    binds.last_shown_ms = Some(NOW_MS - 1_000);
    let decision = next(&[binds]);
    assert_eq!(
        (
            waiting(&decision, "binds").wait,
            waiting(&decision, "binds").until_ms
        ),
        (SchedulerWait::ReshowGap, Some(NOW_MS + 59_000))
    );
}

#[test]
fn a_card_reviewed_long_ago_and_never_shown_in_shuhari_is_on_offer() {
    // The common case right after a handover: Anki's history only.
    let mut card = reviewed("a", 1_000_000, 900_000);
    card.last_shown_ms = None;
    let decision = next(&[card]);
    assert_eq!(offered(&decision), [("a", SchedulerReason::Due)]);
    assert_eq!(picked(&decision), "a");
}

#[test]
fn a_review_counts_as_a_showing() {
    // Reviewed 30 s ago (in Anki, say) and below the threshold, but never shown in Shuhari: it waits out the gap from the review.
    let mut card = reviewed("a", 40_000, 30_000);
    card.last_shown_ms = None;
    assert_eq!(
        nothing(&next(&[card.clone()])),
        nothing_at(Some(NOW_MS + 30_000))
    );
    card.last_shown_ms = Some(NOW_MS - 100_000);
    assert_eq!(nothing(&next(&[card])), nothing_at(Some(NOW_MS + 30_000)));
}

#[test]
fn new_cards_are_offered_in_order_with_ties_by_card_id_and_wait_out_the_gap() {
    let mut abandoned = new_card("abandoned", 0);
    abandoned.last_shown_ms = Some(NOW_MS - 10_000);
    let decision = next(&[
        new_card("b", 1),
        abandoned.clone(),
        new_card("a", 1),
        new_card("first", -3),
    ]);
    assert_eq!(
        offered(&decision),
        [
            ("first", SchedulerReason::New),
            ("a", SchedulerReason::New),
            ("b", SchedulerReason::New)
        ]
    );
    assert_eq!(
        waiting(&decision, "abandoned"),
        &SchedulerWaiting {
            card_id: "abandoned".to_string(),
            wait: SchedulerWait::ReshowGap,
            until_ms: Some(NOW_MS + 50_000),
            kind: SchedulerKind::New,
        }
    );
    // A card with history that comes on offer sooner sets the time instead.
    let soon = reviewed("soon", 10_000_000, 299_000);
    assert_eq!(
        nothing(&next(&[abandoned, soon])),
        nothing_at(Some(NOW_MS + 1001))
    );
}

#[test]
fn a_card_that_never_crosses_gives_no_next_time_and_comes_last_among_those_not_due() {
    // Recall stays at 0.99 for a length of 1, at 0.9 for any other length under 1000 ms; a longer one falls linearly.
    struct CurveSplit;
    impl SchedulerRecall for CurveSplit {
        type State = u64;
        fn recall(&self, length_ms: &u64, elapsed_ms: u64) -> f32 {
            match *length_ms {
                1 => 0.99,
                2..1_000 => 0.9,
                _ => CurveLinear.recall(length_ms, elapsed_ms),
            }
        }
    }
    // Above the limit for good: waiting, with no time.
    let decision = decide_with(
        &CurveSplit,
        &[reviewed("flat", 1, 100_000)],
        SchedulerAsk::Next,
    );
    assert_eq!(decision.choice, SchedulerChoice::Nothing(nothing_at(None)));
    assert_eq!(
        (
            waiting(&decision, "flat").wait,
            waiting(&decision, "flat").until_ms
        ),
        (SchedulerWait::RecallHigh, None)
    );
    // Below the limit for good: on offer, after every card not due that comes due, ties by card id. "g-soon" comes due 100_001 ms from now, "u-soon" 200_500; the fake efficiency has none for a length ending in 999.
    let guessable = |mut card: SchedulerCard<u64>| {
        card.memory.as_mut().unwrap().guessable = true;
        card
    };
    let cards = [
        reviewed("u-never-b", 999, 100_000),
        guessable(reviewed("g-never", 999, 100_000)),
        reviewed("u-never-a", 999, 100_000),
        reviewed("u-soon", 1_000_999, 300_000),
        guessable(reviewed("g-soon", 1_000_000, 400_000)),
    ];
    let unestimated = paced()
        .decide(
            &CurveSplit,
            NOW_MS,
            &cards,
            SchedulerAsk::Next,
            open(),
            None,
        )
        .unwrap();
    assert_eq!(
        offered(&unestimated),
        [
            ("g-soon", SchedulerReason::EarlyUnestimated),
            ("u-soon", SchedulerReason::EarlyUnestimated),
            ("g-never", SchedulerReason::EarlyUnestimated),
            ("u-never-a", SchedulerReason::EarlyUnestimated),
            ("u-never-b", SchedulerReason::EarlyUnestimated),
        ]
    );
    let estimated = paced()
        .decide(
            &CurveSplit,
            NOW_MS,
            &cards,
            SchedulerAsk::Next,
            open(),
            Some(&EfficiencyByLength),
        )
        .unwrap();
    assert_eq!(
        offered(&estimated),
        [
            ("g-soon", SchedulerReason::EarlyGuessable),
            ("g-never", SchedulerReason::EarlyGuessable),
            ("u-soon", SchedulerReason::EarlyUnestimated),
            ("u-never-a", SchedulerReason::EarlyUnestimated),
            ("u-never-b", SchedulerReason::EarlyUnestimated),
        ]
    );
    let due_at = |decision: &SchedulerDecision| -> Vec<Option<i64>> {
        decision
            .survey
            .offered
            .iter()
            .map(|offered| match offered.offer {
                SchedulerOffer::EarlyGuessable { due_at_ms, .. }
                | SchedulerOffer::EarlyUnestimated { due_at_ms, .. } => due_at_ms,
                _ => panic!("{offered:?}"),
            })
            .collect()
    };
    assert_eq!(
        due_at(&estimated),
        [
            Some(NOW_MS + 100_001),
            None,
            Some(NOW_MS + 200_500),
            None,
            None
        ]
    );
}

#[test]
fn next_times_come_from_the_recall_seam_s_crossing() {
    // A caller may answer crossings itself (from a cache); the scheduler must use that answer, for the limit as for the threshold.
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
    let near = reviewed("near", 10_000_000, 1_000);
    assert_eq!(
        nothing(&decide_with(&CurveCached, &[near], SchedulerAsk::Next)),
        nothing_at(Some(NOW_MS - 1_000 + 123_456_789))
    );
    let not_due = reviewed("not-due", 2_000_000, 999_001);
    assert_eq!(
        pick(&decide_with(&CurveCached, &[not_due], SchedulerAsk::Next)).offer,
        SchedulerOffer::EarlyUnestimated {
            predicted_recall: recall_of(2_000_000, 999_001),
            due_at_ms: Some(NOW_MS - 999_001 + 123_456_789),
        }
    );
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
        reviewed("d2", 1_000_000, 100_000),
        new_card("e", 1),
        new_card("f", 1),
        lapsed("i", 1_000_000_000, 900_000, 0),
        lapsed("j", 1_000_000_000, 900_000, 0),
        lapsed("k", 1_000_000_000, 1_000, 2),
        late_review,
        late_shown,
    ];
    for ask in ASKS {
        let expected = decide(&cards, ask);
        assert_eq!(expected.survey.anomalies.len(), 2);
        let mut permutation = cards.to_vec();
        // Every rotation and its reverse: enough orders to catch a dependence on position.
        for _ in 0..cards.len() {
            permutation.rotate_left(1);
            for order in [
                permutation.clone(),
                permutation.iter().rev().cloned().collect(),
            ] {
                assert_eq!(decide(&order, ask), expected, "{ask:?}");
            }
        }
    }
}

#[test]
fn a_card_listed_twice_is_refused() {
    for ask in ASKS {
        assert_eq!(
            paced().decide(
                &CurveLinear,
                NOW_MS,
                &[new_card("a", 1), reviewed("a", 1_000, 10)],
                ask,
                open(),
                None
            ),
            Err(SchedulerError::CardDuplicate {
                card_id: "a".to_string()
            })
        );
    }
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
    let decision = next(&[shown.clone(), due, ahead.clone()]);
    assert_eq!(offered(&decision), [("due", SchedulerReason::Due)]);
    assert_eq!(
        decision.survey.anomalies,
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
    // Alone, each comes on offer normally later: "ahead" when the gap from its review ends, "shown" when the gap from its showing does.
    let alone = next(std::slice::from_ref(&ahead));
    assert_eq!(nothing(&alone), nothing_at(Some(NOW_MS + 5 + GAP_MS)));
    assert_eq!(alone.survey.anomalies.len(), 1);
    assert_eq!(
        nothing(&next(std::slice::from_ref(&shown))),
        nothing_at(Some(NOW_MS + 7 + GAP_MS))
    );
    assert_eq!(
        decide(&[ahead], SchedulerAsk::New).survey.anomalies.len(),
        1
    );
    // A lapse after now counts as just made: ten minutes from it.
    let mut lapse_late = lapsed("lapse", 1_000_000_000, 0, 0);
    lapse_late.memory.as_mut().unwrap().last_review_ms = NOW_MS + 5;
    let decision = next(&[lapse_late]);
    assert_eq!(
        nothing(&decision).lapse_returns.first_at_ms,
        Some(NOW_MS + 5 + SCHEDULER_LAPSE_RETURN_MS)
    );
}

#[test]
fn extreme_times_do_not_overflow() {
    let scheduler = SchedulerPaced::new(0.5, SCHEDULER_RESHOW_GAP_MAX_MS).unwrap();
    // Reviewed at the start of time, decided at its end: recall 0, on offer.
    let ancient = SchedulerCard {
        card_id: "ancient".to_string(),
        memory: Some(SchedulerMemory {
            guessable: false,
            state: 1_000,
            last_review_ms: i64::MIN,
            phase: SchedulerPhase::Review,
        }),
        last_shown_ms: None,
        new_order: 0,
        first_day_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
    };
    let mut ancient_lapse = ancient.clone();
    ancient_lapse.card_id = "ancient-lapse".to_string();
    ancient_lapse.memory.as_mut().unwrap().phase = SchedulerPhase::LapseReturn {
        showings_since: u64::MAX,
    };
    let decision = scheduler
        .decide(
            &CurveLinear,
            i64::MAX,
            &[ancient, ancient_lapse],
            SchedulerAsk::Next,
            open(),
            None,
        )
        .unwrap();
    assert_eq!(
        offered(&decision),
        [
            ("ancient-lapse", SchedulerReason::LapseReturn),
            ("ancient", SchedulerReason::Due)
        ]
    );
    // Shown just before the end of time: every expiry saturates.
    let mut late = new_card("late", i64::MAX);
    late.last_shown_ms = Some(i64::MAX - 10);
    let mut late_reviewed = late.clone();
    late_reviewed.card_id = "late-reviewed".to_string();
    late_reviewed.memory = Some(SchedulerMemory {
        guessable: false,
        state: 1_000,
        last_review_ms: i64::MAX - 10,
        phase: SchedulerPhase::LapseReturn { showings_since: 0 },
    });
    for ask in ASKS {
        let decision = scheduler
            .decide(
                &CurveLinear,
                i64::MAX - 20,
                &[late.clone(), late_reviewed.clone()],
                ask,
                open(),
                None,
            )
            .unwrap();
        assert_eq!(decision.survey.anomalies.len(), 3);
        let nothing = nothing(&decision);
        assert_eq!(nothing.any_at_ms(), Some(i64::MAX), "{ask:?}");
    }
}

/// The phase a history puts its card in, as the session maps it, confirming after ten minutes.
fn phase_of(history: &HistoryCard, showings_since: u64) -> SchedulerPhase {
    use shuhari_core::history::HistoryLearning;
    match (history.failure_since_lapse(), history.learning()) {
        (Some(_), _) => SchedulerPhase::LapseReturn { showings_since },
        (None, Some(HistoryLearning::Unrecalled)) => SchedulerPhase::Learning,
        (None, Some(HistoryLearning::Confirming { recalled_ms })) => {
            SchedulerPhase::LearningConfirm {
                recalled_ms,
                confirm_ms: SchedulerConfirmArm::Minutes10.delay_ms(),
            }
        }
        (None, Some(HistoryLearning::Held { confirmed_ms })) => {
            SchedulerPhase::LearningHold { confirmed_ms }
        }
        (None, None) => SchedulerPhase::Review,
    }
}

/// A card with a real model history of `grades` (time, grade), in the phase the history says.
fn card_real(
    model: &Model,
    card_id: &str,
    grades: &[(i64, Grade)],
    showings_since: u64,
) -> SchedulerCard<shuhari_core::model::ModelState> {
    let reviews: Vec<HistoryShuhariReview> = grades
        .iter()
        .enumerate()
        .map(|(index, &(time_ms, grade))| HistoryShuhariReview {
            review_id: format!("{card_id}-{index}"),
            place: index as i64,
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
            guessable: false,
            state: model.state(instance.run()).unwrap(),
            last_review_ms: instance.last_review_ms(),
            phase: phase_of(&history, showings_since),
        }),
        last_shown_ms: Some(instance.last_review_ms()),
        new_order: 0,
        first_day_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
    }
}

#[test]
fn the_real_model_schedules_a_failed_new_card_after_the_gap() {
    // Default FSRS-7 parameters. A first exposure is no lapse: the card is a learner, back when its gap ends.
    let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
    let scheduler = SchedulerPaced::new(0.85, GAP_MS).unwrap();
    let failed = card_real(&model, "failed", &[(NOW_MS - 5_000, Grade::Again)], 0);
    assert_eq!(
        failed.memory.as_ref().unwrap().phase,
        SchedulerPhase::Learning
    );
    let decision = scheduler
        .decide(
            &model,
            NOW_MS,
            std::slice::from_ref(&failed),
            SchedulerAsk::Next,
            open(),
            None,
        )
        .unwrap();
    assert_eq!(
        nothing(&decision),
        SchedulerNothing {
            learners: SchedulerLearners {
                on_offer: 0,
                waiting: 1,
                first_at_ms: Some(NOW_MS - 5_000 + GAP_MS)
            },
            intake: SchedulerIntakeState {
                learning_cards: 1,
                learning_minutes: 0.5,
                learning_active_cards: 1,
                learning_active_minutes: 0.5,
                room_ms: 20 * 60_000 - 30_000,
                ..nothing_at(None).intake
            },
            ..nothing_at(None)
        }
    );
    let known = card_real(
        &model,
        "known",
        &[(0, Grade::Good), (3 * 86_400_000, Grade::Good)],
        0,
    );
    let ModelCrossing::At { elapsed_ms } =
        model.crossing_time(&known.memory.as_ref().unwrap().state, 0.85)
    else {
        panic!("no crossing");
    };
    let both = scheduler
        .decide(
            &model,
            NOW_MS + 2 * GAP_MS,
            &[known, failed],
            SchedulerAsk::Next,
            open(),
            None,
        )
        .unwrap();
    // "known" is not yet due: on offer after it, as a card not yet due.
    assert_eq!(
        offered(&both),
        [
            ("failed", SchedulerReason::Learning),
            ("known", SchedulerReason::EarlyUnestimated)
        ]
    );
    assert!(3 * 86_400_000 + elapsed_ms as i64 > NOW_MS + 2 * GAP_MS);
}

#[test]
fn the_real_model_brings_a_lapse_back_once_and_then_follows_the_threshold() {
    let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
    let scheduler = SchedulerPaced::new(0.85, GAP_MS).unwrap();
    let day = 86_400_000;
    let lapse_ms = NOW_MS - 60_000;
    let history = [
        (lapse_ms - 63 * day, Grade::Good),
        (lapse_ms - 60 * day, Grade::Good),
        (lapse_ms, Grade::Again),
    ];
    let card = card_real(&model, "a", &history, 0);
    assert_ne!(card.memory.as_ref().unwrap().phase, SchedulerPhase::Review);
    let decide = |card: &SchedulerCard<_>, now_ms: i64| {
        scheduler
            .decide(
                &model,
                now_ms,
                std::slice::from_ref(card),
                SchedulerAsk::Next,
                open(),
                None,
            )
            .unwrap()
    };
    let decision = decide(&card, NOW_MS);
    assert_eq!(
        nothing(&decision).lapse_returns.first_at_ms,
        Some(lapse_ms + SCHEDULER_LAPSE_RETURN_MS)
    );
    let returned = decide(&card, lapse_ms + SCHEDULER_LAPSE_RETURN_MS);
    assert_eq!(offered(&returned), [("a", SchedulerReason::LapseReturn)]);
    // Passed at its return: the return is over, and the threshold rule decides: not yet due, and above the limit.
    let back_ms = lapse_ms + SCHEDULER_LAPSE_RETURN_MS;
    let mut passed = history.to_vec();
    passed.push((back_ms, Grade::Good));
    let passed = card_real(&model, "a", &passed, 0);
    assert_eq!(
        passed.memory.as_ref().unwrap().phase,
        SchedulerPhase::Review
    );
    let after = decide(&passed, back_ms + 2 * GAP_MS);
    assert_eq!(waiting(&after, "a").wait, SchedulerWait::RecallHigh);
    // Failed again at its return: not recalled since the lapse, so it waits for its return again, timed from this failure, though the model has it due once the gap ends...
    let mut failed = history.to_vec();
    failed.push((back_ms, Grade::Again));
    let failed_card = card_real(&model, "a", &failed, 0);
    assert_ne!(
        failed_card.memory.as_ref().unwrap().phase,
        SchedulerPhase::Review
    );
    let after = decide(&failed_card, back_ms + 2 * GAP_MS);
    assert_eq!(
        waiting(&after, "a").until_ms,
        Some(back_ms + SCHEDULER_LAPSE_RETURN_MS)
    );
    assert_eq!(
        offered(&decide(&failed_card, back_ms + SCHEDULER_LAPSE_RETURN_MS)),
        [("a", SchedulerReason::LapseReturn)]
    );
    // ...until it is recalled: then the threshold rule decides, here not yet due and below the limit.
    let again_ms = back_ms + SCHEDULER_LAPSE_RETURN_MS;
    failed.push((again_ms, Grade::Good));
    let recalled = card_real(&model, "a", &failed, 0);
    assert_eq!(
        recalled.memory.as_ref().unwrap().phase,
        SchedulerPhase::Review
    );
    assert_eq!(
        offered(&decide(&recalled, again_ms + 2 * GAP_MS)),
        [("a", SchedulerReason::EarlyUnestimated)]
    );
}

#[test]
fn every_card_stands_in_one_place_whatever_is_asked() {
    // A mixed bag, checked by `answer_check` for each ask: the readings agree with the survey.
    let mut gap_new = new_card("gap-new", 2);
    gap_new.last_shown_ms = Some(NOW_MS - 1);
    let sets: Vec<Vec<SchedulerCard<u64>>> = vec![
        vec![],
        vec![new_card("n", 1)],
        vec![gap_new.clone()],
        vec![
            reviewed("due", 1_000_000, 600_000),
            reviewed("not-due", 1_000_000, 100_000),
            reviewed("near", 1_000_000, 1_000),
            lapsed("waits", 1_000_000_000, 1_000, 0),
            lapsed(
                "back",
                1_000_000_000,
                1_000,
                SCHEDULER_LAPSE_RETURN_SHOWINGS,
            ),
            new_card("n", 1),
            gap_new,
        ],
        vec![lapsed("waits", 1_000_000_000, 1_000, 0)],
    ];
    for cards in &sets {
        let mut ids = BTreeSet::new();
        assert!(cards.iter().all(|card| ids.insert(card.card_id.clone())));
        for decide in DECIDERS {
            for ask in ASKS {
                decide(cards, ask);
            }
        }
    }
}

/// A report, not a check: the scheduler on the owner's snapshot with the frozen parameters, at the last review plus an hour. Run with `SHUHARI_PARITY_DIR=<export dir> cargo test -p shuhari-core --test scheduler -- --ignored --nocapture`.
#[test]
#[ignore = "a report; needs SHUHARI_PARITY_DIR: the private snapshot's export"]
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
                guessable: false,
                state: model.state(instance.run()).unwrap(),
                last_review_ms: instance.last_review_ms(),
                // The snapshot is Anki's alone: no lapse in Shuhari, but a card may be in its first day.
                phase: phase_of(&card.history, 0),
            }),
            last_shown_ms: None,
            new_order: card.card_id,
            first_day_ms: SCHEDULER_NEW_CARD_FIRST_DAY_MS,
        })
        .collect();
    let mut recalls: Vec<(f32, &str)> = cards
        .iter()
        .filter_map(|card| {
            let memory = card.memory.as_ref()?;
            Some((
                model.recall(
                    &memory.state,
                    u64::try_from(now_ms - memory.last_review_ms).unwrap(),
                ),
                card.card_id.as_str(),
            ))
        })
        .collect();
    recalls.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    assert!(!recalls.is_empty());
    assert!(
        recalls
            .iter()
            .all(|&(recall, _)| recall > 0.0 && recall < 1.0)
    );
    let below = |threshold: f32| {
        recalls
            .iter()
            .filter(|&&(recall, _)| recall < threshold)
            .count()
    };
    println!(
        "live cards {}, with a current history {}, without {}",
        cards.len(),
        recalls.len(),
        cards.len() - recalls.len()
    );
    let mut phases: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for card in &cards {
        let phase = match card.memory.as_ref().map(|memory| memory.phase) {
            None => "new".to_string(),
            Some(SchedulerPhase::LearningHold { confirmed_ms })
                if confirmed_ms + SCHEDULER_LEARNING_HOLD_MS <= now_ms =>
            {
                "held, released".to_string()
            }
            Some(phase) => format!("{phase:?}")
                .split([' ', '{'])
                .next()
                .unwrap()
                .to_string(),
        };
        *phases.entry(phase).or_default() += 1;
    }
    println!("phases (by the first-day rule on Anki's rows): {phases:?}");
    println!("below 0.85: {}; below 0.90: {}", below(0.85), below(0.90));
    let deciles: Vec<String> = (0..=10)
        .map(|decile| format!("{:.4}", recalls[(recalls.len() - 1) * decile / 10].0))
        .collect();
    println!("predicted recall at deciles 0..=10: {}", deciles.join(" "));
    let decision = SchedulerPaced::new(0.85, 60_000)
        .unwrap()
        .decide(&model, now_ms, &cards, SchedulerAsk::Next, open(), None)
        .unwrap();
    assert_eq!(decision.survey.anomalies, vec![]);
    let due: Vec<&SchedulerOffered> = decision
        .survey
        .offered
        .iter()
        .filter(|offered| offered.offer.reason() == SchedulerReason::Due)
        .collect();
    assert_eq!(due.len(), below(0.85));
    // The order before this scheduler (highest recall below the threshold first) would have picked the last of these.
    let old_first = recalls
        .iter()
        .filter(|&&(recall, _)| recall < 0.85)
        .max_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.1.cmp(a.1)));
    println!("the old order (highest first) would pick {old_first:?}");
    match &decision.choice {
        SchedulerChoice::Card(pick) => println!(
            "SchedulerPaced(0.85, 60 s) picks {} as {:?} from {} on offer ({} due); first five {:?}",
            pick.card_id,
            pick.offer,
            decision.survey.offered.len(),
            due.len(),
            &decision.survey.offered[..decision.survey.offered.len().min(5)]
        ),
        SchedulerChoice::Nothing(nothing) => {
            println!("SchedulerPaced(0.85, 60 s) has nothing: {nothing:?}")
        }
    }
}

/// A learner `elapsed_ms` after its last review (and showing), not yet recalled.
fn learner(card_id: &str, length_ms: u64, elapsed_ms: i64) -> SchedulerCard<u64> {
    let mut card = reviewed(card_id, length_ms, elapsed_ms);
    card.memory.as_mut().unwrap().phase = SchedulerPhase::Learning;
    card
}

/// A learner recalled at its last review, `elapsed_ms` ago, its confirmation `confirm_ms` after that.
fn confirming(
    card_id: &str,
    length_ms: u64,
    elapsed_ms: i64,
    confirm_ms: i64,
) -> SchedulerCard<u64> {
    let mut card = reviewed(card_id, length_ms, elapsed_ms);
    card.memory.as_mut().unwrap().phase = SchedulerPhase::LearningConfirm {
        recalled_ms: NOW_MS - elapsed_ms,
        confirm_ms,
    };
    card
}

/// A card whose confirmation, its last review, was passed `elapsed_ms` ago.
fn held(card_id: &str, length_ms: u64, elapsed_ms: i64) -> SchedulerCard<u64> {
    let mut card = reviewed(card_id, length_ms, elapsed_ms);
    card.memory.as_mut().unwrap().phase = SchedulerPhase::LearningHold {
        confirmed_ms: NOW_MS - elapsed_ms,
    };
    card
}

#[test]
fn a_learner_comes_back_once_its_reshow_gap_has_passed_whatever_the_model_predicts() {
    // Inside the gap: a learner waiting, back when it ends.
    let decision = next(&[learner("a", 1_000, GAP_MS - 1)]);
    assert_eq!(
        (
            waiting(&decision, "a").wait,
            waiting(&decision, "a").until_ms
        ),
        (SchedulerWait::Learning, Some(NOW_MS + 1))
    );
    // Out of it: on offer as a learner whether the model has its recall high (a card it could not lose) or gone, never as due or not yet due.
    for length_ms in [1_000, 1_000_000_000] {
        for ask in ASKS {
            let decision = decide(&[learner("a", length_ms, GAP_MS)], ask);
            assert_eq!(
                decision.survey.offered,
                [SchedulerOffered {
                    card_id: "a".to_string(),
                    offer: SchedulerOffer::Learning {
                        predicted_recall: recall_of(length_ms, GAP_MS as u64),
                        due_ms: NOW_MS,
                    },
                }],
                "{length_ms} {ask:?}"
            );
        }
    }
    // A showing after its review (abandoned) restarts the gap.
    let mut shown = learner("a", 1_000, 10 * GAP_MS);
    shown.last_shown_ms = Some(NOW_MS - 1_000);
    assert_eq!(
        waiting(&next(&[shown]), "a").until_ms,
        Some(NOW_MS - 1_000 + GAP_MS)
    );
}

#[test]
fn a_confirmation_comes_once_its_delay_after_the_recall_has_passed() {
    for arm in [SchedulerConfirmArm::Minute1, SchedulerConfirmArm::Minutes10] {
        let delay_ms = arm.delay_ms();
        // Not before its delay, though the model may have it due or not yet due, whatever the estimate.
        for (length_ms, decide) in [1_000, 1_000_000_000]
            .into_iter()
            .flat_map(|length_ms| DECIDERS.map(|decide| (length_ms, decide)))
        {
            let decision = decide(
                &[confirming("a", length_ms, delay_ms - 1, delay_ms)],
                SchedulerAsk::Next,
            );
            assert_eq!(
                (
                    waiting(&decision, "a").wait,
                    waiting(&decision, "a").until_ms
                ),
                (
                    SchedulerWait::LearningConfirm {
                        recalled_ms: NOW_MS - delay_ms + 1
                    },
                    Some(NOW_MS + 1)
                ),
                "{arm:?}"
            );
        }
        // Then on offer as the confirmation, ranked by the end of its delay.
        let decision = next(&[confirming("a", 1_000_000_000, delay_ms + 5, delay_ms)]);
        assert_eq!(
            pick(&decision).offer,
            SchedulerOffer::LearningConfirm {
                predicted_recall: recall_of(1_000_000_000, delay_ms as u64 + 5),
                due_ms: NOW_MS - 5,
            },
            "{arm:?}"
        );
        assert!(!pick(&decision).user_override);
        // Never inside its re-show gap: shown and abandoned since, it waits for the gap.
        let mut shown = confirming("a", 1_000_000_000, delay_ms + 5, delay_ms);
        shown.last_shown_ms = Some(NOW_MS - 10);
        let decision = next(&[shown]);
        assert_eq!(
            (
                waiting(&decision, "a").wait,
                waiting(&decision, "a").until_ms
            ),
            (
                SchedulerWait::LearningConfirm {
                    recalled_ms: NOW_MS - delay_ms - 5
                },
                Some(NOW_MS - 10 + GAP_MS)
            )
        );
    }
    assert_eq!(SchedulerConfirmArm::Minute1.delay_ms(), 60_000);
    assert_eq!(SchedulerConfirmArm::Minutes10.delay_ms(), 600_000);
}

#[test]
fn a_held_card_is_off_offer_for_twelve_hours_then_on_offer_for_its_follow_up_whatever_the_model_predicts()
 {
    assert_eq!(SCHEDULER_LEARNING_HOLD_MS, 12 * 3_600_000);
    let hour = 3_600_000;
    // Confirmed an hour ago; the model has its recall long gone. Held, whatever is asked.
    let gone = held("a", 1_000, hour);
    for ask in ASKS {
        let decision = decide(std::slice::from_ref(&gone), ask);
        assert_eq!(
            (
                waiting(&decision, "a").wait,
                waiting(&decision, "a").until_ms
            ),
            (
                SchedulerWait::LearningHold {
                    confirmed_ms: NOW_MS - hour
                },
                Some(NOW_MS - hour + SCHEDULER_LEARNING_HOLD_MS)
            ),
            "{ask:?}"
        );
        assert_eq!(
            nothing(&decision).learners.waiting,
            0,
            "held is not waiting as a learner"
        );
        assert_eq!(
            decision.survey.returning_next_at_ms(),
            Some(NOW_MS - hour + SCHEDULER_LEARNING_HOLD_MS)
        );
        if ask != SchedulerAsk::New {
            assert_eq!(
                nothing(&decision).next_at_ms,
                Some(NOW_MS - hour + SCHEDULER_LEARNING_HOLD_MS)
            );
        }
    }
    // Twelve hours on, on offer for its follow-up whether the model has it due or all but certain, ranked by the end of the hold.
    for length_ms in [1_000, 100 * SCHEDULER_LEARNING_HOLD_MS as u64] {
        let released = held("a", length_ms, SCHEDULER_LEARNING_HOLD_MS + 5);
        let decision = next(std::slice::from_ref(&released));
        assert_eq!(
            pick(&decision).offer,
            SchedulerOffer::LearningFollowup {
                predicted_recall: recall_of(length_ms, SCHEDULER_LEARNING_HOLD_MS as u64 + 5),
                due_ms: NOW_MS - 5,
            }
        );
        assert_eq!(decision.survey.learners().on_offer, 1);
        assert_eq!(decision.survey.ready_count(), 1);
    }
}

#[test]
fn cards_in_their_first_day_count_against_the_target_by_what_their_day_still_costs() {
    assert_eq!(
        [
            SCHEDULER_FIRST_DAY_REST_UNRECALLED_MINUTES,
            SCHEDULER_FIRST_DAY_REST_CONFIRMING_MINUTES,
            SCHEDULER_FIRST_DAY_REST_HELD_MINUTES
        ],
        [0.50, 0.15, 0.10]
    );
    let new = [new_card("n1", 1), new_card("n2", 2), new_card("n3", 3)];
    // Three minutes of target, no study yet: four whole first days fit with no one learning.
    let intake = |extra: &[SchedulerCard<u64>]| {
        let mut cards = new.to_vec();
        cards.extend_from_slice(extra);
        decide_studied(&cards, SchedulerAsk::Next, &StudyLog::default(), 3.0)
            .survey
            .intake
    };
    let alone = intake(&[]);
    assert_eq!(
        (alone.new_fit, alone.learning_cards, alone.learning_minutes),
        (3, 0, 0.0)
    );
    // Four learners unrecalled (2 minutes to come), one confirming and one held (0.25 together): 0.75 left, one first day.
    let learning = [
        learner("l1", 1_000, 1),
        learner("l2", 1_000, 1),
        learner("l3", 1_000, 1),
        learner("l4", 1_000, 1),
        confirming("c1", 1_000, 1, 600_000),
        held("h1", 1_000, 1),
    ];
    let committed = intake(&learning);
    assert_eq!(committed.learning_cards, 6);
    assert!((committed.learning_minutes - 2.25).abs() < 1e-9);
    assert!(committed.admitted);
    assert_eq!(committed.new_fit, 1);
    // One more unrecalled: 0.25 left, no room.
    let mut more = learning.to_vec();
    more.push(learner("l5", 1_000, 1));
    let full = intake(&more);
    assert!(!full.admitted);
    assert_eq!(full.new_fit, 0);
    // Cards past their first day cost nothing here; a follow-up on offer still costs its review.
    let mut released = learning.to_vec();
    released.push(reviewed("r", 1_000, 1));
    released.push(held("f", 1_000, SCHEDULER_LEARNING_HOLD_MS));
    let with_follow_up = intake(&released);
    assert!((with_follow_up.learning_minutes - 2.35).abs() < 1e-9);
}

#[test]
fn cards_in_their_first_day_not_held_are_counted_apart() {
    // Two learners unrecalled (one inside its gap), one confirming, one held, one whose hold has ended (its follow-up on offer), and a card past its first day.
    let cards = [
        learner("l1", 1_000, 1),
        learner("l2", 1_000, GAP_MS + 1),
        confirming("c1", 1_000, 1, 600_000),
        held("h1", 1_000, 1),
        held("f1", 1_000, SCHEDULER_LEARNING_HOLD_MS),
        reviewed("r", 1_000, 1),
    ];
    for ask in ASKS {
        let intake = decide(&cards, ask).survey.intake;
        assert_eq!(intake.learning_cards, 5, "{ask:?}");
        assert_eq!(intake.learning_active_cards, 4, "{ask:?}");
        // 2 × 0.50 + 0.15 + 0.10 for the follow-up on offer; the held card's 0.10 is left out.
        assert!(
            (intake.learning_active_minutes - 1.25).abs() < 1e-9,
            "{ask:?}: {intake:?}"
        );
        assert!(
            (intake.learning_minutes - 1.35).abs() < 1e-9,
            "{ask:?}: {intake:?}"
        );
    }
    let none = decide(&[reviewed("r", 1_000, 1)], SchedulerAsk::Next)
        .survey
        .intake;
    assert_eq!(
        (none.learning_active_cards, none.learning_active_minutes),
        (0, 0.0)
    );
}

#[test]
fn returning_cards_come_first_oldest_due_moment_first_with_ties_by_card_id() {
    // Due moments: "lapse" failed 15 minutes ago (10 minutes later: 5 minutes ago); "relearn" was shown 3 minutes ago (its gap ended 2 minutes ago); "confirm" was recalled 10 minutes ago with a 1-minute delay (9 minutes ago); "b-tie" and "a-tie" at the same moment as "relearn".
    let cards = [
        reviewed("due", 1_000_000, 900_000),
        lapsed("lapse", 1_000_000_000, 15 * 60_000, 0),
        learner("relearn", 1_000_000_000, 3 * 60_000),
        learner("b-tie", 1_000_000_000, 3 * 60_000),
        confirming("confirm", 1_000_000_000, 10 * 60_000, 60_000),
        confirming("a-tie", 1_000_000_000, 5 * 60_000, 3 * 60_000),
        new_card("new", 1),
    ];
    let decision = next(&cards);
    assert_eq!(
        offered(&decision),
        [
            ("confirm", SchedulerReason::LearningConfirm),
            ("lapse", SchedulerReason::LapseReturn),
            ("a-tie", SchedulerReason::LearningConfirm),
            ("b-tie", SchedulerReason::Learning),
            ("relearn", SchedulerReason::Learning),
            ("due", SchedulerReason::Due),
            ("new", SchedulerReason::New),
        ]
    );
    assert_eq!(
        decision.survey.ready_count(),
        6,
        "learners on offer are ready, as due cards are"
    );
    assert_eq!(
        decision.survey.learners(),
        SchedulerLearners {
            on_offer: 4,
            waiting: 0,
            first_at_ms: Some(NOW_MS)
        }
    );
}

#[test]
fn nothing_now_counts_the_learners_waiting_and_when_the_first_returns() {
    let cards = [
        learner("relearn", 1_000, 20_000),
        confirming("confirm", 1_000, 30_000, 600_000),
        held("held", 1_000, 60_000),
        reviewed("later", 1_000_000_000_000, 1_000_000),
    ];
    for decide in DECIDERS {
        let nothing = nothing(&decide(&cards, SchedulerAsk::Next));
        assert_eq!(
            nothing.learners,
            SchedulerLearners {
                on_offer: 0,
                waiting: 2,
                first_at_ms: Some(NOW_MS - 20_000 + GAP_MS)
            }
        );
        // The rest, the held card among them, come later.
        assert_eq!(
            nothing.next_at_ms,
            Some(NOW_MS - 60_000 + SCHEDULER_LEARNING_HOLD_MS)
        );
        assert_eq!(nothing.any_at_ms(), Some(NOW_MS - 20_000 + GAP_MS));
    }
}

/// Study in the last 24 hours of cards not picked as not yet due: for each part, `minutes` of it ended `ago_ms` before now (split into whole-minute showings and a remainder, as no showing counts more than a minute).
fn studied(parts: &[(f64, i64)]) -> StudyLog {
    let parts: Vec<(f64, i64, bool)> = parts
        .iter()
        .map(|&(minutes, ago_ms)| (minutes, ago_ms, false))
        .collect();
    studied_early(&parts)
}

/// `studied`, each part of cards picked as not yet due or not as its flag says.
fn studied_early(parts: &[(f64, i64, bool)]) -> StudyLog {
    let mut log = StudyLog::default();
    let mut ordered = parts.to_vec();
    ordered.sort_by_key(|(_, ago_ms, _)| -ago_ms);
    for (minutes, ago_ms, early) in ordered {
        let mut left_ms = (minutes * 60_000.0).round() as i64;
        while left_ms > 0 {
            let active_ms = left_ms.min(60_000);
            log.push(StudyShowing {
                end_ms: NOW_MS - ago_ms,
                active_ms,
                early,
            });
            left_ms -= active_ms;
        }
    }
    log
}

fn decide_studied(
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
    study: &StudyLog,
    target_minutes: f64,
) -> SchedulerDecision {
    decide_counted(cards, ask, study, target_minutes, StudyCounted::ExceptEarly)
}

/// `decide_studied` with the study counted against the target by `counted`.
fn decide_counted(
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
    study: &StudyLog,
    target_minutes: f64,
    counted: StudyCounted,
) -> SchedulerDecision {
    let intake = SchedulerIntake {
        target_minutes,
        study,
        counted,
        cost: SchedulerIntakeCost::DeckFirstDay,
    };
    let decision = paced()
        .decide(&CurveLinear, NOW_MS, cards, ask, intake, None)
        .unwrap();
    // The readings agree whatever the intake: the checks that do not depend on it.
    answer_check_intake(cards, ask, &decision, intake);
    decision
}

/// `answer_check` for a decision under `intake`: the same checks, against decisions under the same intake.
fn answer_check_intake(
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
    decision: &SchedulerDecision,
    intake: SchedulerIntake,
) {
    let survey = &decision.survey;
    if ask != SchedulerAsk::New && !survey.intake.admitted {
        assert_eq!(survey.offered_count(SchedulerReason::New), 0);
    }
    if ask == SchedulerAsk::New {
        let ordinary = paced()
            .decide(
                &CurveLinear,
                NOW_MS,
                cards,
                SchedulerAsk::Next,
                intake,
                None,
            )
            .unwrap()
            .survey;
        for offered in &survey.offered {
            if !ordinary.offered.contains(offered) {
                assert_eq!(offered.offer.reason(), SchedulerReason::New);
            }
        }
    }
}

#[test]
fn new_cards_are_offered_only_while_the_day_s_study_leaves_room_for_a_first_day() {
    assert_eq!(SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES, 0.65);
    let cards = [new_card("a", 1), new_card("b", 2), new_card("c", 3)];
    // 19.35 minutes studied, an hour ago: 0.65 left, room for exactly one more first day.
    let room = studied(&[(19.35, 3_600_000)]);
    let decision = decide_studied(&cards, SchedulerAsk::Next, &room, TARGET_MINUTES);
    assert_eq!(picked(&decision), "a");
    let intake = decision.survey.intake;
    assert!(intake.admitted);
    assert_eq!((intake.new_fit, intake.admits_at_ms), (1, None));
    assert!((intake.study_minutes - 19.35).abs() < 1e-9);
    // A little more and there is none: the new cards wait, for when the oldest study leaves the window.
    let full = studied(&[(19.36, 3_600_000)]);
    let decision = decide_studied(&cards, SchedulerAsk::Next, &full, TARGET_MINUTES);
    let held_back = nothing(&decision);
    assert!(!held_back.intake.admitted);
    assert_eq!(held_back.intake.new_fit, 0);
    assert_eq!(
        held_back.intake.admits_at_ms,
        Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
    );
    assert_eq!(
        (
            waiting(&decision, "a").wait,
            waiting(&decision, "a").until_ms
        ),
        (
            SchedulerWait::Intake,
            Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
        )
    );
    assert_eq!(
        held_back.next_at_ms,
        Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
    );
    // Past the target altogether: the same.
    let past = studied(&[(25.0, 3_600_000)]);
    assert!(
        !decide_studied(&cards, SchedulerAsk::Next, &past, TARGET_MINUTES)
            .survey
            .intake
            .admitted
    );
    // Asked for, a new card is on offer regardless, as the user's request.
    let decision = decide_studied(&cards, SchedulerAsk::New, &full, TARGET_MINUTES);
    assert_eq!(
        (picked(&decision), pick(&decision).user_override),
        ("a", true)
    );
    assert!(
        !decision.survey.intake.admitted,
        "the intake still says what it would do"
    );
}

#[test]
fn the_new_cards_that_fit_are_the_whole_first_days_in_what_is_left() {
    let cards: Vec<SchedulerCard<u64>> = (0..40)
        .map(|index| new_card(&format!("n{index:02}"), index))
        .collect();
    let fit = |study: &StudyLog, cards: &[SchedulerCard<u64>]| {
        decide_studied(cards, SchedulerAsk::Next, study, TARGET_MINUTES)
            .survey
            .intake
            .new_fit
    };
    // 20 minutes left: 30 whole first days.
    assert_eq!(fit(&StudyLog::default(), &cards), 30);
    // 1.3 left: two; 1.29: one.
    assert_eq!(fit(&studied(&[(18.7, 60_000)]), &cards), 2);
    assert_eq!(fit(&studied(&[(18.71, 60_000)]), &cards), 1);
    // At most the new cards out of their gap.
    let mut few = cards[..3].to_vec();
    few[0].last_shown_ms = Some(NOW_MS - 1);
    assert_eq!(fit(&StudyLog::default(), &few), 2);
}

#[test]
fn the_rolling_window_frees_room_as_study_ages_and_a_target_too_small_never_admits() {
    let cards = [new_card("a", 1)];
    // 15 minutes 23 hours ago and 5 minutes an hour ago: room again once the older study has left the window.
    let study = studied(&[(15.0, 23 * 3_600_000), (5.0, 3_600_000)]);
    let decision = decide_studied(&cards, SchedulerAsk::Next, &study, TARGET_MINUTES);
    let freed_ms = NOW_MS - 23 * 3_600_000 + STUDY_WINDOW_MS;
    assert_eq!(nothing(&decision).intake.admits_at_ms, Some(freed_ms));
    let later = paced()
        .decide(
            &CurveLinear,
            freed_ms,
            &cards,
            SchedulerAsk::Next,
            SchedulerIntake {
                target_minutes: TARGET_MINUTES,
                study: &study,
                counted: StudyCounted::ExceptEarly,
                cost: SchedulerIntakeCost::DeckFirstDay,
            },
            None,
        )
        .unwrap();
    assert!(later.survey.intake.admitted);
    assert_eq!(later.survey.offered_count(SchedulerReason::New), 1);
    // A target below one first day never admits a new card by itself: no time to wait for.
    let decision = decide_studied(&cards, SchedulerAsk::Next, &StudyLog::default(), 0.5);
    assert_eq!(nothing(&decision).intake.admits_at_ms, None);
    assert_eq!(waiting(&decision, "a").until_ms, None);
    assert_eq!(
        picked(&decide_studied(
            &cards,
            SchedulerAsk::New,
            &StudyLog::default(),
            0.5
        )),
        "a"
    );
}

#[test]
fn reviews_of_cards_not_yet_due_leave_the_intake_open_however_long_they_took() {
    let cards = [new_card("a", 1), new_card("b", 2)];
    // Thirty minutes of early reviews in the last hour, more than the whole target: nothing counted, room for every first day.
    let early = studied_early(&[(30.0, 3_600_000, true)]);
    let decision = decide_studied(&cards, SchedulerAsk::Next, &early, TARGET_MINUTES);
    assert_eq!(picked(&decision), "a");
    let intake = decision.survey.intake;
    assert!(intake.admitted);
    assert_eq!((intake.new_fit, intake.admits_at_ms), (2, None));
    // The study shown is every showing; the study counted toward the target leaves them out.
    assert!((intake.study_minutes - 30.0).abs() < 1e-9, "{intake:?}");
    assert_eq!(intake.study_counted_minutes, 0.0);
    // Under the rule of decisions recorded before this one, the same study closes the intake until it leaves the window.
    let before = decide_counted(
        &cards,
        SchedulerAsk::Next,
        &early,
        TARGET_MINUTES,
        StudyCounted::All,
    );
    let held_back = nothing(&before);
    assert!(!held_back.intake.admitted);
    assert!((held_back.intake.study_counted_minutes - 30.0).abs() < 1e-9);
    assert_eq!(
        held_back.intake.admits_at_ms,
        Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
    );
}

#[test]
fn reviews_of_due_cards_still_close_the_intake() {
    let cards = [new_card("a", 1)];
    let due = studied(&[(20.0, 3_600_000)]);
    for counted in [StudyCounted::ExceptEarly, StudyCounted::All] {
        let decision = decide_counted(&cards, SchedulerAsk::Next, &due, TARGET_MINUTES, counted);
        let held_back = nothing(&decision);
        assert!(!held_back.intake.admitted, "{counted:?}");
        assert_eq!(held_back.intake.new_fit, 0);
        assert!((held_back.intake.study_counted_minutes - 20.0).abs() < 1e-9);
        assert_eq!(waiting(&decision, "a").wait, SchedulerWait::Intake);
    }
}

#[test]
fn new_cards_held_back_come_again_when_the_counted_study_leaves_the_window_not_the_early() {
    // Due work two hours ago fills the target; early work an hour ago, which counts nothing, leaves the window later.
    let study = studied_early(&[(19.36, 7_200_000, false), (30.0, 3_600_000, true)]);
    let decision = decide_studied(
        &[new_card("a", 1)],
        SchedulerAsk::Next,
        &study,
        TARGET_MINUTES,
    );
    assert_eq!(
        nothing(&decision).intake.admits_at_ms,
        Some(NOW_MS - 7_200_000 + STUDY_WINDOW_MS)
    );
    assert_eq!(
        waiting(&decision, "a").until_ms,
        Some(NOW_MS - 7_200_000 + STUDY_WINDOW_MS)
    );
}

#[test]
fn due_and_early_study_together_admit_by_the_due_study_alone_at_the_boundary() {
    let cards = [new_card("a", 1), new_card("b", 2), new_card("c", 3)];
    // 19.35 minutes of due work an hour ago and five of early work before it: 0.65 left of the target, exactly one first day.
    let room = studied_early(&[(19.35, 3_600_000, false), (5.0, 7_200_000, true)]);
    let decision = decide_studied(&cards, SchedulerAsk::Next, &room, TARGET_MINUTES);
    assert_eq!(picked(&decision), "a");
    let intake = decision.survey.intake;
    assert!(intake.admitted);
    assert_eq!(intake.new_fit, 1);
    assert!((intake.study_counted_minutes - 19.35).abs() < 1e-9);
    assert!((intake.study_minutes - 24.35).abs() < 1e-9);
    // A hundredth of a minute more of due work and there is none: the new cards wait for the due work, not the early, to leave the window.
    let full = studied_early(&[(19.36, 3_600_000, false), (5.0, 7_200_000, true)]);
    let decision = decide_studied(&cards, SchedulerAsk::Next, &full, TARGET_MINUTES);
    let held_back = nothing(&decision);
    assert!(!held_back.intake.admitted);
    assert_eq!(
        held_back.intake.admits_at_ms,
        Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
    );
    // The rule before this one counts the early work too: no room until it has left the window.
    let decision = decide_counted(
        &cards,
        SchedulerAsk::Next,
        &room,
        TARGET_MINUTES,
        StudyCounted::All,
    );
    assert_eq!(
        nothing(&decision).intake.admits_at_ms,
        Some(NOW_MS - 7_200_000 + STUDY_WINDOW_MS)
    );
    // And what the first days under way still cost counts as before: a learner's half minute takes the one first day there was room for.
    let mut with_learner = cards.to_vec();
    with_learner.push(learner("l", 1_000_000, 10_000));
    let decision = decide_studied(&with_learner, SchedulerAsk::Next, &room, TARGET_MINUTES);
    assert!(!decision.survey.intake.admitted);
}

#[test]
fn the_confirmation_delay_is_drawn_from_the_card_and_the_device_half_each() {
    assert_eq!(SCHEDULER_CONFIRM_ARM_PROBABILITY, 0.5);
    let draw = scheduler_confirm_draw("device-1", "anki:1");
    assert_eq!(
        draw,
        scheduler_confirm_draw("device-1", "anki:1"),
        "reproducible"
    );
    assert!((0.0..1.0).contains(&draw));
    assert_ne!(draw, scheduler_confirm_draw("device-2", "anki:1"));
    assert_ne!(draw, scheduler_confirm_draw("device-1", "anki:2"));
    assert_eq!(
        SchedulerConfirmArm::of_draw(0.0),
        SchedulerConfirmArm::Minute1
    );
    assert_eq!(
        SchedulerConfirmArm::of_draw(0.4999),
        SchedulerConfirmArm::Minute1
    );
    assert_eq!(
        SchedulerConfirmArm::of_draw(0.5),
        SchedulerConfirmArm::Minutes10
    );
    // Over many cards, about half each, and the draws spread evenly.
    let cards = 20_000;
    let draws: Vec<f64> = (0..cards)
        .map(|id| {
            scheduler_confirm_draw(
                "00000000-0000-4007-8000-000000000001",
                &format!("anki:{}", 1_700_000_000_000_i64 + id),
            )
        })
        .collect();
    let short = draws
        .iter()
        .filter(|draw| SchedulerConfirmArm::of_draw(**draw) == SchedulerConfirmArm::Minute1)
        .count();
    // Binomial with p = 0.5: a standard deviation of about 71; five of them.
    assert!(
        (cards as usize / 2).abs_diff(short) < 355,
        "{short} of {cards}"
    );
    for decile in 0..10 {
        let low = f64::from(decile) / 10.0;
        let count = draws
            .iter()
            .filter(|draw| (low..low + 0.1).contains(*draw))
            .count();
        assert!(
            count.abs_diff(cards as usize / 10) < 250,
            "decile {decile}: {count}"
        );
    }
}

#[test]
fn the_decision_does_not_depend_on_input_order_with_learners_and_intake() {
    let cards = [
        learner("l1", 1_000_000, 70_000),
        learner("l2", 1_000_000, 70_000),
        learner("l3", 1_000_000, 10_000),
        confirming("c1", 1_000_000, 700_000, 600_000),
        confirming("c2", 1_000, 100_000, 600_000),
        held("h1", 1_000, 1_000),
        lapsed("x", 1_000_000_000, 900_000, 0),
        new_card("n1", 1),
        new_card("n2", 1),
        reviewed("d", 1_000_000, 700_000),
    ];
    for study in [StudyLog::default(), studied(&[(19.5, 1_000_000)])] {
        for ask in ASKS {
            let expected = decide_studied(&cards, ask, &study, TARGET_MINUTES);
            let mut permutation = cards.to_vec();
            for _ in 0..cards.len() {
                permutation.rotate_left(1);
                for order in [
                    permutation.clone(),
                    permutation.iter().rev().cloned().collect(),
                ] {
                    assert_eq!(
                        decide_studied(&order, ask, &study, TARGET_MINUTES),
                        expected,
                        "{ask:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_card_stands_in_one_place_with_learners_whatever_is_asked() {
    let sets: Vec<Vec<SchedulerCard<u64>>> = vec![
        vec![learner("l", 1_000, 1)],
        vec![
            learner("l", 1_000, GAP_MS),
            confirming("c", 1_000, 1, 60_000),
            held("h", 1_000, 1),
        ],
        vec![
            confirming("c", 1_000_000_000, 600_000, 600_000),
            held("h", 1_000, SCHEDULER_LEARNING_HOLD_MS),
            lapsed("x", 1_000_000_000, 1_000, SCHEDULER_LAPSE_RETURN_SHOWINGS),
            new_card("n", 1),
            reviewed("d", 1_000_000, 600_000),
        ],
    ];
    for cards in &sets {
        for decide in DECIDERS {
            for ask in ASKS {
                decide(cards, ask);
            }
        }
    }
}

/// The fake efficiency: a card's length modulo 1000, in hundredths (`1_000_095` is 0.95); none for a length ending in 999.
struct EfficiencyByLength;

impl SchedulerEfficiency for EfficiencyByLength {
    type State = u64;

    fn efficiency(&self, length_ms: &u64, _predicted_recall: f32) -> Option<f64> {
        let hundredths = length_ms % 1_000;
        (hundredths != 999).then_some(hundredths as f64 / 100.0)
    }
}

/// A card under the threshold rule, not due, out of its gap and below the ahead limit (recall 0.8), whose fake efficiency is `hundredths` / 100 (999 for none). The lower `hundredths`, the sooner it comes due.
fn early(card_id: &str, hundredths: u64, guessable: bool) -> SchedulerCard<u64> {
    let length_ms = 1_000_000 + hundredths;
    let mut card = reviewed(card_id, length_ms, (length_ms / 5) as i64);
    card.memory.as_mut().unwrap().guessable = guessable;
    card
}

/// Returning, due and new cards as in the other tests, and cards not due at several efficiencies.
fn early_scene() -> Vec<SchedulerCard<u64>> {
    vec![
        lapsed("lapse", 1_000_000, 11 * 60_000, 0),
        reviewed("due", 1_000_000, 600_000),
        new_card("new", 1),
        early("e95-c", 95, false),
        early("e99", 99, false),
        early("e95-a", 95, false),
        early("e90", 90, false),
        early("e80", 80, false),
        early("e45", 45, false),
        early("e30", 30, false),
        early("guess", 99, true),
        early("none", 999, false),
    ]
}

#[test]
fn every_tier_comes_in_order_in_one_decision_with_ties_by_card_id() {
    let cards = [
        // Returning: "relearn" and "a-confirm" at the same moment, two minutes ago; "lapse" a minute ago.
        lapsed("lapse", 1_000_000, 11 * 60_000, 0),
        learner("relearn", 1_000_000_000, 3 * 60_000),
        confirming("a-confirm", 1_000_000_000, 3 * 60_000, 60_000),
        reviewed("due-b", 1_000_000, 600_000),
        reviewed("due-low", 1_000_000, 900_000),
        reviewed("due-a", 1_000_000, 600_000),
        new_card("new-b", 1),
        new_card("new-first", 0),
        new_card("new-a", 1),
        early("e95-c", 95, false),
        early("e30", 30, false),
        early("e99", 99, false),
        early("e95-a", 95, false),
        // Of the guessable kind: by when they come due, whatever their efficiency, an efficiency that cannot be taken included.
        early("guess-none", 999, true),
        early("guess-b", 99, true),
        early("guess-sooner", 10, true),
        early("guess-a", 99, true),
        // With no efficiency: by when they come due.
        early("none-b", 999, false),
        reviewed("none-soon", 1_000_999, 400_000),
        early("none-a", 999, false),
        // Above the limit: waiting.
        reviewed("near", 10_000_000, 290_000),
    ];
    let decision = decide_estimated(&cards, SchedulerAsk::Next);
    assert_eq!(
        offered(&decision),
        [
            ("a-confirm", SchedulerReason::LearningConfirm),
            ("relearn", SchedulerReason::Learning),
            ("lapse", SchedulerReason::LapseReturn),
            ("due-low", SchedulerReason::Due),
            ("due-a", SchedulerReason::Due),
            ("due-b", SchedulerReason::Due),
            ("new-first", SchedulerReason::New),
            ("new-a", SchedulerReason::New),
            ("new-b", SchedulerReason::New),
            ("e99", SchedulerReason::Early),
            ("e95-a", SchedulerReason::Early),
            ("e95-c", SchedulerReason::Early),
            ("e30", SchedulerReason::Early),
            ("guess-sooner", SchedulerReason::EarlyGuessable),
            ("guess-a", SchedulerReason::EarlyGuessable),
            ("guess-b", SchedulerReason::EarlyGuessable),
            ("guess-none", SchedulerReason::EarlyGuessable),
            ("none-soon", SchedulerReason::EarlyUnestimated),
            ("none-a", SchedulerReason::EarlyUnestimated),
            ("none-b", SchedulerReason::EarlyUnestimated),
        ]
    );
    let efficiencies: Vec<Option<f64>> = decision
        .survey
        .offered
        .iter()
        .filter(|offered| offered.offer.reason().not_due())
        .map(|offered| offered.offer.efficiency())
        .collect();
    assert_eq!(
        efficiencies,
        [
            Some(0.99),
            Some(0.95),
            Some(0.95),
            Some(0.3),
            Some(0.1),
            Some(0.99),
            Some(0.99),
            None,
            None,
            None,
            None,
        ]
    );
    assert_eq!(
        decision.survey.offered[9].offer,
        SchedulerOffer::Early {
            predicted_recall: recall_of(1_000_099, 200_019),
            efficiency: 0.99,
        }
    );
    assert_eq!(
        decision
            .survey
            .waiting
            .iter()
            .map(|waiting| (waiting.card_id.as_str(), waiting.wait))
            .collect::<Vec<_>>(),
        [("near", SchedulerWait::RecallHigh)]
    );
    assert_eq!(
        (picked(&decision), pick(&decision).user_override),
        ("a-confirm", false)
    );
    // A new card asked for is still the first new card, whatever is on offer after it.
    let asked = decide_estimated(&cards, SchedulerAsk::New);
    assert_eq!(
        (
            picked(&asked),
            pick(&asked).place,
            pick(&asked).user_override
        ),
        ("new-first", 6, true)
    );
    // With only cards not due, the best of them is the scheduler's own pick.
    let alone: Vec<SchedulerCard<u64>> = cards
        .iter()
        .filter(|card| {
            ["e30", "e95-a", "guess-sooner", "none-soon"].contains(&card.card_id.as_str())
        })
        .cloned()
        .collect();
    let decision = decide_estimated(&alone, SchedulerAsk::Next);
    assert_eq!(
        (
            picked(&decision),
            pick(&decision).user_override,
            pick(&decision).place
        ),
        ("e95-a", false, 0)
    );
}

#[test]
fn an_early_card_of_tiny_zero_or_negative_efficiency_is_still_on_offer_last_among_the_early() {
    /// Hundredths as `EfficiencyByLength`, but a length ending in 1 to 4 is a tiny, a zero, a negative and the least efficiency.
    struct EfficiencyLow;
    impl SchedulerEfficiency for EfficiencyLow {
        type State = u64;
        fn efficiency(&self, length_ms: &u64, _: f32) -> Option<f64> {
            Some(match length_ms % 1_000 {
                1 => 1e-12,
                2 => 0.0,
                3 => -0.5,
                4 => f64::MIN,
                hundredths => hundredths as f64 / 100.0,
            })
        }
    }
    let cards = [
        early("least", 4, false),
        early("zero", 2, false),
        early("high", 90, false),
        early("negative", 3, false),
        early("tiny", 1, false),
        early("guess", 50, true),
        reviewed("due", 1_000_000, 600_000),
    ];
    let decision = decide_by(&cards, SchedulerAsk::Next, Some(&EfficiencyLow));
    assert_eq!(
        offered(&decision),
        [
            ("due", SchedulerReason::Due),
            ("high", SchedulerReason::Early),
            ("tiny", SchedulerReason::Early),
            ("zero", SchedulerReason::Early),
            ("negative", SchedulerReason::Early),
            ("least", SchedulerReason::Early),
            ("guess", SchedulerReason::EarlyGuessable),
        ]
    );
}

#[test]
fn no_card_is_offered_early_inside_its_gap_near_certain_in_its_first_day_or_awaiting_its_lapse_return()
 {
    let mut gap = early("gap", 99, false);
    gap.last_shown_ms = Some(NOW_MS - 10_000);
    // Recall 0.99, above the ahead limit.
    let near = reviewed("near", 10_000_000, 100_000);
    let mut held = early("held", 99, false);
    held.memory.as_mut().unwrap().phase = SchedulerPhase::LearningHold {
        confirmed_ms: NOW_MS - 1_000,
    };
    let mut confirm = early("confirm", 99, false);
    confirm.memory.as_mut().unwrap().phase = SchedulerPhase::LearningConfirm {
        recalled_ms: NOW_MS - 1_000,
        confirm_ms: 600_000,
    };
    let mut learner = early("learner", 99, false);
    learner.memory.as_mut().unwrap().phase = SchedulerPhase::Learning;
    learner.last_shown_ms = Some(NOW_MS - 10_000);
    // Recall 0.94, its return a minute after its failure still to come.
    let lapse = lapsed("lapse", 1_000_099, 60_000, 0);
    let cards = [gap, near, held, confirm, learner, lapse];
    for decide in DECIDERS {
        for ask in ASKS {
            let decision = decide(&cards, ask);
            assert!(
                decision.survey.offered.is_empty(),
                "{ask:?}: {:?}",
                decision.survey.offered
            );
            let waits: Vec<(&str, SchedulerWait)> = decision
                .survey
                .waiting
                .iter()
                .map(|waiting| (waiting.card_id.as_str(), waiting.wait))
                .collect();
            assert_eq!(
                waits,
                [
                    (
                        "confirm",
                        SchedulerWait::LearningConfirm {
                            recalled_ms: NOW_MS - 1_000
                        }
                    ),
                    ("gap", SchedulerWait::ReshowGap),
                    (
                        "held",
                        SchedulerWait::LearningHold {
                            confirmed_ms: NOW_MS - 1_000
                        }
                    ),
                    (
                        "lapse",
                        SchedulerWait::LapseReturn {
                            failed_ms: NOW_MS - 60_000,
                            showings_since: 0
                        }
                    ),
                    ("learner", SchedulerWait::Learning),
                    ("near", SchedulerWait::RecallHigh),
                ],
                "{ask:?}"
            );
        }
    }
}

#[test]
fn without_an_estimate_every_card_not_due_is_offered_unestimated_soonest_due_first() {
    let decision = decide(&early_scene(), SchedulerAsk::Next);
    assert_eq!(
        offered(&decision)[3..],
        [
            ("e30", SchedulerReason::EarlyUnestimated),
            ("e45", SchedulerReason::EarlyUnestimated),
            ("e80", SchedulerReason::EarlyUnestimated),
            ("e90", SchedulerReason::EarlyUnestimated),
            ("e95-a", SchedulerReason::EarlyUnestimated),
            ("e95-c", SchedulerReason::EarlyUnestimated),
            ("e99", SchedulerReason::EarlyUnestimated),
            ("guess", SchedulerReason::EarlyUnestimated),
            ("none", SchedulerReason::EarlyUnestimated),
        ]
    );
    assert!(
        decision
            .survey
            .offered
            .iter()
            .all(|offered| offered.offer.efficiency().is_none())
    );
    // With one, the guessable kind is apart, and a card whose own efficiency cannot be taken has none.
    let estimated = decide_estimated(&early_scene(), SchedulerAsk::Next);
    assert_eq!(
        offered(&estimated)[10..],
        [
            ("guess", SchedulerReason::EarlyGuessable),
            ("none", SchedulerReason::EarlyUnestimated),
        ]
    );
}

#[test]
fn early_cards_do_not_depend_on_input_order() {
    for ask in ASKS {
        let cards = early_scene();
        let mut reversed = cards.clone();
        reversed.reverse();
        assert_eq!(
            decide_estimated(&cards, ask),
            decide_estimated(&reversed, ask),
            "{ask:?}"
        );
    }
}

// A first day charged at its deck's own figure (`SchedulerIntakeCost::DeckFirstDay`).

/// `card` of a deck whose new card costs `first_day_ms` on its first day.
fn of_deck(mut card: SchedulerCard<u64>, first_day_ms: i64) -> SchedulerCard<u64> {
    card.first_day_ms = first_day_ms;
    card
}

/// The decision with study counted as in force, under `cost`.
fn decide_costed(
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
    study: &StudyLog,
    target_minutes: f64,
    cost: SchedulerIntakeCost,
) -> SchedulerDecision {
    let intake = SchedulerIntake {
        target_minutes,
        study,
        counted: StudyCounted::ExceptEarly,
        cost,
    };
    let decision = paced()
        .decide(&CurveLinear, NOW_MS, cards, ask, intake, None)
        .unwrap();
    answer_check_intake(cards, ask, &decision, intake);
    decision
}

#[test]
fn a_dear_deck_s_new_card_waits_while_a_cheap_deck_s_card_behind_it_is_offered() {
    // Three minutes left of the target: a 3.5-minute deck's card first in order, a 0.5-minute deck's second.
    let cards = [
        of_deck(new_card("dear", 1), 210_000),
        of_deck(new_card("cheap", 2), 30_000),
    ];
    let study = studied(&[(17.0, 3_600_000)]);
    let decision = decide_costed(
        &cards,
        SchedulerAsk::Next,
        &study,
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    );
    assert_eq!(offered(&decision), vec![("cheap", SchedulerReason::New)]);
    assert_eq!(picked(&decision), "cheap");
    let dear = waiting(&decision, "dear");
    assert_eq!(dear.wait, SchedulerWait::Intake);
    // It fits once the hour-old study leaves the window.
    assert_eq!(dear.until_ms, Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS));
    let intake = decision.survey.intake;
    assert!(intake.admitted);
    assert_eq!(intake.room_ms, 180_000);
    assert_eq!((intake.new_fit, intake.new_fit_minutes), (1, 0.5));
    // The "New card" button still gives the first in order, whatever it costs.
    let decision = decide_costed(
        &cards,
        SchedulerAsk::New,
        &study,
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    );
    assert_eq!(
        (picked(&decision), pick(&decision).user_override),
        ("dear", true)
    );
    // Under the fixed rule both cost 0.65 minutes, so both fit, in their order.
    let decision = decide_costed(
        &cards,
        SchedulerAsk::Next,
        &study,
        TARGET_MINUTES,
        SchedulerIntakeCost::Fixed,
    );
    assert_eq!(picked(&decision), "dear");
    assert_eq!(decision.survey.intake.new_fit, 2);
    // With only the dear deck's cards new, none is admitted, until the room holds the cheapest of them.
    let decision = decide_costed(
        &cards[..1],
        SchedulerAsk::Next,
        &study,
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    );
    let held_back = nothing(&decision);
    assert!(!held_back.intake.admitted);
    assert_eq!(
        held_back.intake.admits_at_ms,
        Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
    );
    // A deck dearer than the whole target never fits.
    let decision = decide_costed(
        &[of_deck(new_card("huge", 1), 21 * 60_000)],
        SchedulerAsk::Next,
        &StudyLog::default(),
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    );
    assert_eq!(nothing(&decision).intake.admits_at_ms, None);
    assert_eq!(waiting(&decision, "huge").until_ms, None);
}

#[test]
fn the_new_cards_that_fit_are_taken_in_order_each_while_its_first_day_fits_in_what_is_left() {
    // 2 minutes of room: 1.5 fits, then 1.0 does not (0.5 left), then 0.5 does, then 0.25 does not.
    let cards = [
        of_deck(new_card("a", 1), 90_000),
        of_deck(new_card("b", 2), 60_000),
        of_deck(new_card("c", 3), 30_000),
        of_deck(new_card("d", 4), 15_000),
    ];
    let intake = decide_costed(
        &cards,
        SchedulerAsk::Next,
        &studied(&[(18.0, 60_000)]),
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    )
    .survey
    .intake;
    assert_eq!((intake.new_fit, intake.new_fit_minutes), (2, 2.0));
    assert_eq!(intake.room_ms, 120_000);
}

#[test]
fn a_card_in_its_first_day_still_costs_its_phase_s_rest_scaled_by_its_deck_s_figure() {
    // A deck at twice the prior: an unrecalled learner still costs a minute, a held card 0.2.
    let dear = 2 * SCHEDULER_NEW_CARD_FIRST_DAY_MS;
    assert_eq!(
        scheduler_first_day_rest_ms(SchedulerPhase::Learning, dear),
        Some(60_000)
    );
    assert_eq!(
        scheduler_first_day_rest_ms(SchedulerPhase::Review, dear),
        None
    );
    let cards = [
        of_deck(learner("l", 1_000, 1), dear),
        of_deck(held("h", 1_000, 1), dear),
        of_deck(new_card("n", 1), SCHEDULER_NEW_CARD_FIRST_DAY_MS),
    ];
    let intake = |cost| {
        decide_costed(&cards, SchedulerAsk::Next, &StudyLog::default(), 2.0, cost)
            .survey
            .intake
    };
    let scaled = intake(SchedulerIntakeCost::DeckFirstDay);
    assert!((scaled.learning_minutes - 1.2).abs() < 1e-12);
    assert!((scaled.learning_active_minutes - 1.0).abs() < 1e-12);
    assert_eq!(scaled.room_ms, 120_000 - 72_000);
    assert_eq!(scaled.new_fit, 1);
    // The fixed rule leaves the rests as they are.
    let fixed = intake(SchedulerIntakeCost::Fixed);
    assert!((fixed.learning_minutes - 0.6).abs() < 1e-12);
    assert_eq!(fixed.room_ms, 120_000 - 36_000);
}

/// The fixed rule ignores what the cards say a first day of their deck costs, and with every deck at the prior the two rules decide alike.
#[test]
fn the_fixed_rule_is_the_deck_rule_with_every_deck_at_the_prior() {
    let base = [
        new_card("n1", 1),
        new_card("n2", 2),
        new_card("n3", 3),
        learner("l1", 1_000, 1),
        confirming("c1", 1_000, 1, 600_000),
        held("h1", 1_000, 1),
        reviewed("r1", 1_000, 900),
    ];
    let dear: Vec<SchedulerCard<u64>> = base
        .iter()
        .cloned()
        .map(|card| of_deck(card, 5 * SCHEDULER_NEW_CARD_FIRST_DAY_MS))
        .collect();
    for minutes in [0.0, 1.0, 2.4, 2.5, 19.0] {
        let study = studied(&[(minutes, 3_600_000)]);
        for ask in [SchedulerAsk::Next, SchedulerAsk::New] {
            let fixed = decide_costed(&dear, ask, &study, 4.0, SchedulerIntakeCost::Fixed);
            let mut at_prior =
                decide_costed(&base, ask, &study, 4.0, SchedulerIntakeCost::DeckFirstDay);
            // The same first days, counted as cards times the prior under the fixed rule.
            assert!(
                (at_prior.survey.intake.new_fit_minutes - fixed.survey.intake.new_fit_minutes)
                    .abs()
                    < 1e-12
            );
            at_prior.survey.intake.new_fit_minutes = fixed.survey.intake.new_fit_minutes;
            if let SchedulerChoice::Nothing(nothing) = &mut at_prior.choice {
                nothing.intake = at_prior.survey.intake;
            }
            assert_eq!(fixed, at_prior, "{minutes} minutes, {ask:?}");
        }
    }
}

#[test]
fn the_intake_admits_by_the_cheapest_new_card_out_of_its_gap_only() {
    // A cheap deck's card just shown, inside its re-show gap, and a dear deck's card free: three minutes left hold only the cheap one, which cannot come yet, so none is admitted.
    let mut cheap = of_deck(new_card("cheap", 1), 30_000);
    cheap.last_shown_ms = Some(NOW_MS - 1);
    let cards = [cheap, of_deck(new_card("dear", 2), 210_000)];
    let study = studied(&[(17.0, 3_600_000)]);
    let decision = decide_costed(
        &cards,
        SchedulerAsk::Next,
        &study,
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    );
    let intake = decision.survey.intake;
    assert!(!intake.admitted, "{intake:?}");
    assert_eq!(intake.new_fit, 0);
    assert_eq!(
        intake.admits_at_ms,
        Some(NOW_MS - 3_600_000 + STUDY_WINDOW_MS)
    );
    // Once out of its gap, it is.
    let mut later = cards.to_vec();
    later[0].last_shown_ms = Some(NOW_MS - GAP_MS);
    let intake = decide_costed(
        &later,
        SchedulerAsk::Next,
        &study,
        TARGET_MINUTES,
        SchedulerIntakeCost::DeckFirstDay,
    )
    .survey
    .intake;
    assert!(intake.admitted);
    assert_eq!(intake.new_fit, 1);
}
