//! The paced scheduler, mostly against a fake recall curve whose values and crossings are exact.

#[path = "support/parity.rs"]
mod parity;

use std::collections::BTreeSet;

use ezber_core::history::{Grade, HistoryCard, HistoryEzberReview, HistoryResponse};
use ezber_core::model::{MODEL_DEFAULT_PARAMETERS, Model, ModelCrossing};
use ezber_core::scheduler::{
    SCHEDULER_AHEAD_RECALL_MAX, SCHEDULER_LAPSE_RETURN_MS, SCHEDULER_LAPSE_RETURN_SHOWINGS,
    SCHEDULER_RESHOW_GAP_MAX_MS, SchedulerAnomaly, SchedulerAnomalyKind, SchedulerAsk,
    SchedulerCard, SchedulerChoice, SchedulerDecision, SchedulerError, SchedulerKind,
    SchedulerLapseReturns, SchedulerMemory, SchedulerNothing, SchedulerOffer, SchedulerOffered,
    SchedulerPaced, SchedulerPhase, SchedulerPick, SchedulerReason, SchedulerRecall, SchedulerWait,
    SchedulerWaiting,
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
const ASKS: [SchedulerAsk; 3] = [SchedulerAsk::Next, SchedulerAsk::Ahead, SchedulerAsk::New];

fn paced() -> SchedulerPaced {
    SchedulerPaced::new(0.5, GAP_MS).unwrap()
}

/// A card reviewed (and shown) `elapsed_ms` before `NOW_MS`, whose recall then is `1 - elapsed / length`.
fn reviewed(card_id: &str, length_ms: u64, elapsed_ms: i64) -> SchedulerCard<u64> {
    SchedulerCard {
        card_id: card_id.to_string(),
        memory: Some(SchedulerMemory {
            state: length_ms,
            last_review_ms: NOW_MS - elapsed_ms,
            phase: SchedulerPhase::Review,
        }),
        last_shown_ms: Some(NOW_MS - elapsed_ms),
        new_order: 0,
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
    }
}

fn decide_with(
    recall: &dyn SchedulerRecall<State = u64>,
    cards: &[SchedulerCard<u64>],
    ask: SchedulerAsk,
) -> SchedulerDecision {
    paced().decide(recall, NOW_MS, cards, ask).unwrap()
}

fn decide(cards: &[SchedulerCard<u64>], ask: SchedulerAsk) -> SchedulerDecision {
    let decision = decide_with(&CurveLinear, cards, ask);
    answer_check(cards, ask, &decision);
    decision
}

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

fn nothing_at(next_at_ms: Option<i64>) -> SchedulerNothing {
    SchedulerNothing {
        next_at_ms,
        lapse_returns: SchedulerLapseReturns {
            pending: 0,
            first_at_ms: None,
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

/// Every reading of a decision agrees with its survey: each card stands in exactly one place, the pick is the first card on offer for the ask, `Nothing` comes exactly when nothing is on offer for it and its times are those of the cards waiting, and working ahead only adds cards not yet due after everything else.
fn answer_check(cards: &[SchedulerCard<u64>], ask: SchedulerAsk, decision: &SchedulerDecision) {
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
        let new = cards
            .iter()
            .any(|card| card.card_id == waiting.card_id && card.memory.is_none());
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
    assert!(
        reasons.is_sorted(),
        "offered in priority order: {reasons:?}"
    );
    for offered in &survey.offered {
        match offered.offer {
            SchedulerOffer::Due { predicted_recall } => assert!(predicted_recall < 0.5),
            SchedulerOffer::Ahead {
                predicted_recall, ..
            } => {
                assert_eq!(ask, SchedulerAsk::Ahead, "ahead only on request");
                assert!((0.5..SCHEDULER_AHEAD_RECALL_MAX).contains(&predicted_recall));
            }
            _ => {}
        }
    }
    let first = match ask {
        SchedulerAsk::New => survey
            .offered
            .iter()
            .position(|offered| offered.offer.reason() == SchedulerReason::New),
        SchedulerAsk::Next | SchedulerAsk::Ahead => (!survey.offered.is_empty()).then_some(0),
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
            assert_eq!(
                pick.user_override,
                ask == SchedulerAsk::New || offer.reason() == SchedulerReason::Ahead
            );
        }
        (SchedulerChoice::Nothing(nothing), None) => {
            let next_at_ms = survey
                .waiting
                .iter()
                .filter(|waiting| match ask {
                    SchedulerAsk::New => waiting.kind == SchedulerKind::New,
                    SchedulerAsk::Next | SchedulerAsk::Ahead => {
                        !matches!(waiting.wait, SchedulerWait::LapseReturn { .. })
                    }
                })
                .filter_map(|waiting| waiting.until_ms)
                .min();
            assert_eq!(nothing.next_at_ms, next_at_ms);
            assert_eq!(nothing.lapse_returns, survey.lapse_returns());
            assert_eq!(
                nothing.any_at_ms(),
                [nothing.next_at_ms, nothing.lapse_returns.first_at_ms]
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
    if ask == SchedulerAsk::Ahead {
        let ordinary = decide_with(&CurveLinear, cards, SchedulerAsk::Next).survey;
        assert_eq!(
            survey.offered[..ordinary.offered.len()],
            ordinary.offered[..],
            "working ahead keeps everything else on offer, first"
        );
        assert!(
            survey.offered[ordinary.offered.len()..]
                .iter()
                .all(|offered| offered.offer.reason() == SchedulerReason::Ahead)
        );
    }
    if ask == SchedulerAsk::New {
        // Asked for a new card: everything on offer for the scheduler's own choice is on offer, in the same order, and any card on offer only now is a new one (in this version there is none: every new card out of its gap is on offer either way).
        let ordinary = decide_with(&CurveLinear, cards, SchedulerAsk::Next).survey;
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
    // Recall exactly 0.5 against a threshold of 0.5; one millisecond later it is below.
    let decision = next(&[reviewed("a", 2_000_000, 1_000_000)]);
    assert_eq!(nothing(&decision), nothing_at(Some(NOW_MS + 1)));
    assert_eq!(
        waiting(&decision, "a"),
        &SchedulerWaiting {
            card_id: "a".to_string(),
            wait: SchedulerWait::NotDue,
            until_ms: Some(NOW_MS + 1),
            kind: SchedulerKind::Reviewed {
                predicted_recall: 0.5
            },
        }
    );
    assert_eq!(picked(&next(&[reviewed("a", 2_000_000, 1_000_001)])), "a");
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
    // "above" falls below the threshold 500_001 ms after its review.
    assert_eq!(
        decision.survey.waiting,
        vec![SchedulerWaiting {
            card_id: "above".to_string(),
            wait: SchedulerWait::NotDue,
            until_ms: Some(NOW_MS - 100_000 + 500_001),
            kind: SchedulerKind::Reviewed {
                predicted_recall: recall_of(1_000_000, 100_000)
            },
        }]
    );
}

#[test]
fn lapse_returns_come_first_then_due_then_new_then_ahead_only_on_request() {
    // Its return has come, though the model is all but certain of it.
    let returned = lapsed("returned", 1_000_000_000, SCHEDULER_LAPSE_RETURN_MS, 0);
    let due = reviewed("due", 1_000_000, 600_000);
    let new = new_card("new", 1);
    let ahead = reviewed("ahead", 1_000_000, 100_000);
    let all = [ahead.clone(), new.clone(), due.clone(), returned.clone()];
    let ordinary = next(&all);
    assert_eq!(
        offered(&ordinary),
        [
            ("returned", SchedulerReason::LapseReturn),
            ("due", SchedulerReason::Due),
            ("new", SchedulerReason::New),
        ]
    );
    assert_eq!(waiting(&ordinary, "ahead").wait, SchedulerWait::NotDue);
    assert_eq!(picked(&ordinary), "returned");
    let asked = decide(&all, SchedulerAsk::Ahead);
    assert_eq!(
        offered(&asked),
        [
            ("returned", SchedulerReason::LapseReturn),
            ("due", SchedulerReason::Due),
            ("new", SchedulerReason::New),
            ("ahead", SchedulerReason::Ahead),
        ]
    );
    assert_eq!(
        (picked(&asked), pick(&asked).user_override),
        ("returned", false),
        "asking to work ahead does not skip anything above"
    );
    assert_eq!(
        picked(&next(&[ahead.clone(), new.clone(), due.clone()])),
        "due"
    );
    assert_eq!(picked(&next(&[ahead.clone(), new.clone()])), "new");
    assert_eq!(
        picked(&decide(&[ahead.clone(), new.clone()], SchedulerAsk::Ahead)),
        "new"
    );
    let alone = std::slice::from_ref(&ahead);
    assert!(matches!(next(alone).choice, SchedulerChoice::Nothing(_)));
    let asked = decide(alone, SchedulerAsk::Ahead);
    assert_eq!(
        pick(&asked),
        &SchedulerPick {
            card_id: "ahead".to_string(),
            offer: SchedulerOffer::Ahead {
                predicted_recall: recall_of(1_000_000, 100_000),
                due_at_ms: Some(NOW_MS - 100_000 + 500_001),
            },
            place: 0,
            user_override: true,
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
fn working_ahead_offers_cards_soonest_due_first_never_inside_the_gap_or_near_certain() {
    let mut gap = reviewed("gap", 1_000_000, 400_000);
    gap.last_shown_ms = Some(NOW_MS - 10_000);
    let cards = [
        reviewed("late", 2_000_000, 400_000),
        reviewed("soon", 1_000_000, 400_000),
        reviewed("a-soon", 1_000_000, 400_000),
        // Exactly the limit, and just above it, both out of their re-show gap.
        reviewed("edge", 10_000_000, 300_000),
        reviewed("near", 10_000_000, 290_000),
        gap,
        reviewed("due", 1_000_000, 600_000),
    ];
    let decision = decide(&cards, SchedulerAsk::Ahead);
    assert_eq!(
        offered(&decision),
        [
            ("due", SchedulerReason::Due),
            ("a-soon", SchedulerReason::Ahead),
            ("soon", SchedulerReason::Ahead),
            ("late", SchedulerReason::Ahead),
        ]
    );
    assert_eq!(
        decision.survey.offered[1].offer,
        SchedulerOffer::Ahead {
            predicted_recall: recall_of(1_000_000, 400_000),
            due_at_ms: Some(NOW_MS + 100_001),
        }
    );
    let waits: Vec<(&str, SchedulerWait, Option<i64>)> = decision
        .survey
        .waiting
        .iter()
        .map(|waiting| (waiting.card_id.as_str(), waiting.wait, waiting.until_ms))
        .collect();
    // Their recall falls below 0.97 at 300_001 ms after the review; "gap" is free when its gap ends.
    assert_eq!(
        waits,
        [
            ("edge", SchedulerWait::AheadRecallHigh, Some(NOW_MS + 1)),
            ("gap", SchedulerWait::ReshowGap, Some(NOW_MS + 50_000)),
            (
                "near",
                SchedulerWait::AheadRecallHigh,
                Some(NOW_MS + 10_001)
            ),
        ]
    );
    // Without the request none of them is on offer, and each waits to come due.
    let ordinary = next(&cards);
    assert_eq!(offered(&ordinary), [("due", SchedulerReason::Due)]);
    assert_eq!(
        (
            waiting(&ordinary, "soon").wait,
            waiting(&ordinary, "soon").until_ms
        ),
        (SchedulerWait::NotDue, Some(NOW_MS + 100_001))
    );
    assert_eq!(waiting(&ordinary, "gap").until_ms, Some(NOW_MS + 100_001));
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
    let near = reviewed("near", 10_000_000, 290_000);
    let asked = decide_with(
        &CurveByThreshold,
        std::slice::from_ref(&near),
        SchedulerAsk::Ahead,
    );
    assert_eq!(
        waiting(&asked, "near").until_ms,
        Some(NOW_MS - 290_000 + 300_000)
    );
    let ordinary = decide_with(
        &CurveByThreshold,
        std::slice::from_ref(&near),
        SchedulerAsk::Next,
    );
    assert_eq!(
        waiting(&ordinary, "near").until_ms,
        Some(NOW_MS - 290_000 + 5_000_000)
    );
}

#[test]
fn nothing_now_says_when_and_how_many_lapse_returns_wait() {
    // "crossing" comes due 1000 ms from now, "lapse" returns in 540 s, the new card "gap" is free in 50 s.
    let crossing = reviewed("crossing", 2_000_000, 999_001);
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
            next_at_ms: Some(NOW_MS + 1000),
            lapse_returns: returns,
        }
    );
    assert_eq!(nothing(&decision).any_at_ms(), Some(NOW_MS + 1000));
    let only_lapse = nothing(&next(std::slice::from_ref(&lapse)));
    assert_eq!(
        only_lapse,
        SchedulerNothing {
            next_at_ms: None,
            lapse_returns: returns,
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
    // Comes due in 1000 ms but was shown 1 s ago: on offer only when the gap ends, in 59 s.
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
fn a_card_reviewed_long_ago_and_never_shown_in_ezber_is_on_offer() {
    // The common case right after a handover: Anki's history only.
    let mut card = reviewed("a", 1_000_000, 900_000);
    card.last_shown_ms = None;
    let decision = next(&[card]);
    assert_eq!(offered(&decision), [("a", SchedulerReason::Due)]);
    assert_eq!(picked(&decision), "a");
}

#[test]
fn a_review_counts_as_a_showing() {
    // Reviewed 30 s ago (in Anki, say) and below the threshold, but never shown in Ezber: it waits out the gap from the review.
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
    // A card with history that comes due sooner sets the time instead.
    let soon = reviewed("soon", 2_000_000, 999_001);
    assert_eq!(
        nothing(&next(&[abandoned, soon])),
        nothing_at(Some(NOW_MS + 1000))
    );
}

#[test]
fn a_card_that_never_crosses_gives_no_next_time_and_comes_last_ahead() {
    struct CurveFlat;
    impl SchedulerRecall for CurveFlat {
        type State = u64;
        fn recall(&self, _: &u64, _: u64) -> f32 {
            0.9
        }
    }
    let cards = [reviewed("flat", 1, 100_000), reviewed("a", 1, 100_000)];
    let decision = decide_with(&CurveFlat, &cards, SchedulerAsk::Next);
    assert_eq!(decision.choice, SchedulerChoice::Nothing(nothing_at(None)));
    assert_eq!(waiting(&decision, "flat").until_ms, None);
    let flat_asked = decide_with(&CurveFlat, &cards, SchedulerAsk::Ahead);
    assert_eq!(
        flat_asked.survey.offered,
        vec![
            SchedulerOffered {
                card_id: "a".to_string(),
                offer: SchedulerOffer::Ahead {
                    predicted_recall: 0.9,
                    due_at_ms: None
                },
            },
            SchedulerOffered {
                card_id: "flat".to_string(),
                offer: SchedulerOffer::Ahead {
                    predicted_recall: 0.9,
                    due_at_ms: None
                },
            },
        ]
    );
    let soon_and_never = [
        reviewed("z-soon", 1_000_000, 100_000),
        reviewed("never", 1, 100_000),
    ];
    struct CurveSplit;
    impl SchedulerRecall for CurveSplit {
        type State = u64;
        fn recall(&self, length_ms: &u64, elapsed_ms: u64) -> f32 {
            if *length_ms == 1 {
                0.9
            } else {
                CurveLinear.recall(length_ms, elapsed_ms)
            }
        }
    }
    assert_eq!(
        offered(&decide_with(
            &CurveSplit,
            &soon_and_never,
            SchedulerAsk::Ahead
        )),
        [
            ("z-soon", SchedulerReason::Ahead),
            ("never", SchedulerReason::Ahead)
        ],
        "a card that never comes due comes after every card that does"
    );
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
        nothing(&decide_with(&CurveCached, &[card], SchedulerAsk::Next)),
        nothing_at(Some(NOW_MS - 999_001 + 123_456_789))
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
                ask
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
            state: 1_000,
            last_review_ms: i64::MIN,
            phase: SchedulerPhase::Review,
        }),
        last_shown_ms: None,
        new_order: 0,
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
            SchedulerAsk::Ahead,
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
            )
            .unwrap();
        assert_eq!(decision.survey.anomalies.len(), 3);
        let nothing = nothing(&decision);
        assert_eq!(nothing.any_at_ms(), Some(i64::MAX), "{ask:?}");
    }
}

/// A card with a real model history of `grades` (time, grade), its lapse return pending as the history says.
fn card_real(
    model: &Model,
    card_id: &str,
    grades: &[(i64, Grade)],
    showings_since: u64,
) -> SchedulerCard<ezber_core::model::ModelState> {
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
            phase: match history.failure_since_lapse() {
                Some(_) => SchedulerPhase::LapseReturn { showings_since },
                None => SchedulerPhase::Review,
            },
        }),
        last_shown_ms: Some(instance.last_review_ms()),
        new_order: 0,
    }
}

#[test]
fn the_real_model_schedules_a_failed_new_card_after_the_gap() {
    // Default FSRS-7 parameters: a new card failed on first sight crosses 0.85 after about 10 s, so a 60 s gap binds. A first exposure is no lapse.
    let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
    let scheduler = SchedulerPaced::new(0.85, GAP_MS).unwrap();
    let failed = card_real(&model, "failed", &[(NOW_MS - 5_000, Grade::Again)], 0);
    assert_eq!(
        failed.memory.as_ref().unwrap().phase,
        SchedulerPhase::Review
    );
    let decision = scheduler
        .decide(
            &model,
            NOW_MS,
            std::slice::from_ref(&failed),
            SchedulerAsk::Next,
        )
        .unwrap();
    assert_eq!(
        nothing(&decision),
        nothing_at(Some(NOW_MS - 5_000 + GAP_MS))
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
        )
        .unwrap();
    assert_eq!(offered(&both), [("failed", SchedulerReason::Due)]);
    assert!(3 * 86_400_000 + elapsed_ms as i64 > NOW_MS);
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
    // Passed at its return: the return is over, and it waits to come due.
    let back_ms = lapse_ms + SCHEDULER_LAPSE_RETURN_MS;
    let mut passed = history.to_vec();
    passed.push((back_ms, Grade::Good));
    let passed = card_real(&model, "a", &passed, 0);
    assert_eq!(
        passed.memory.as_ref().unwrap().phase,
        SchedulerPhase::Review
    );
    let after = decide(&passed, back_ms + 2 * GAP_MS);
    assert_eq!(waiting(&after, "a").wait, SchedulerWait::NotDue);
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
    // ...until it is recalled: then the threshold decides.
    let again_ms = back_ms + SCHEDULER_LAPSE_RETURN_MS;
    failed.push((again_ms, Grade::Good));
    let recalled = card_real(&model, "a", &failed, 0);
    assert_eq!(
        recalled.memory.as_ref().unwrap().phase,
        SchedulerPhase::Review
    );
    assert_eq!(
        waiting(&decide(&recalled, again_ms + 2 * GAP_MS), "a").wait,
        SchedulerWait::NotDue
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
        for ask in ASKS {
            decide(cards, ask);
        }
    }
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
                // The snapshot is Anki's alone: no lapse in Ezber.
                phase: SchedulerPhase::Review,
            }),
            last_shown_ms: None,
            new_order: card.card_id,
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
    println!("below 0.85: {}; below 0.90: {}", below(0.85), below(0.90));
    let deciles: Vec<String> = (0..=10)
        .map(|decile| format!("{:.4}", recalls[(recalls.len() - 1) * decile / 10].0))
        .collect();
    println!("predicted recall at deciles 0..=10: {}", deciles.join(" "));
    let decision = SchedulerPaced::new(0.85, 60_000)
        .unwrap()
        .decide(&model, now_ms, &cards, SchedulerAsk::Next)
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
