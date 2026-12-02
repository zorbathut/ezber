//! Why the indicator's level is what it is: each case of the rule at its boundary, under both minimums, with and without the efficiency estimate; why new cards do not make a good time; the guessable kind that would and would not have raised the level; and the level the reason gives against the rule as written before the reason existed, over a grid of amounts.

use shuhari_core::indicator::{
    INDICATOR_URGENT_MINUTES_MIN, IndicatorAmounts, IndicatorBand, IndicatorEarly, IndicatorLevel,
    IndicatorMinimum, IndicatorNewIntake, IndicatorReason, IndicatorReasonGuessable,
    IndicatorReasonNew, IndicatorReasonRaise, IndicatorReasonSum, IndicatorSettings,
    indicator_level, indicator_reason,
};

const MINIMUM: f64 = 2.0;
const MAXIMUM: f64 = 30.0;

fn settings() -> IndicatorSettings {
    IndicatorSettings {
        amount_min_minutes: MINIMUM,
        amount_max_minutes: MAXIMUM,
        urgent_reference_multiple: 1.5,
        reshow_gap_ms: 60_000,
        efficiency_good: 0.9,
        efficiency_fair: 0.7,
        efficiency_low: 0.4,
    }
}

fn band(cutoff: f64, minutes: f64) -> IndicatorBand {
    IndicatorBand {
        cutoff,
        cards: usize::from(minutes > 0.0),
        minutes,
    }
}

/// Early minutes at the good, fair and low cut-offs (each holding the ones above it), and the guessable kind's at each.
#[derive(Clone, Copy, Debug)]
struct Early {
    good: f64,
    fair: f64,
    low: f64,
    guessable: [f64; 3],
}

fn early(good: f64, fair: f64, low: f64) -> Early {
    Early {
        good,
        fair,
        low,
        guessable: [0.0; 3],
    }
}

impl Early {
    fn guessable(self, good: f64, fair: f64, low: f64) -> Early {
        Early {
            guessable: [good, fair, low],
            ..self
        }
    }
}

fn amounts(
    due: f64,
    urgent: f64,
    new_fit: f64,
    early: Option<Early>,
    new_intake: IndicatorNewIntake,
) -> IndicatorAmounts {
    IndicatorAmounts {
        memory_saving_minutes: due,
        urgent_minutes: urgent,
        urgent_judged: true,
        new_fit_minutes: new_fit,
        early: early.map(|early| IndicatorEarly {
            good: band(0.9, early.good),
            fair: band(0.7, early.fair),
            low: band(0.4, early.low),
            guessable_good: band(0.9, early.guessable[0]),
            guessable_fair: band(0.7, early.guessable[1]),
            guessable: band(0.4, early.guessable[2]),
        }),
        new_intake,
    }
}

fn reason(
    minimum: IndicatorMinimum,
    due: f64,
    urgent: f64,
    new_fit: f64,
    early: Option<Early>,
) -> IndicatorReason {
    indicator_reason(
        &amounts(due, urgent, new_fit, early, IndicatorNewIntake::NoneUnseen),
        &settings(),
        minimum,
    )
}

fn setting(due: f64, urgent: f64, new_fit: f64, early: Option<Early>) -> IndicatorReason {
    reason(IndicatorMinimum::Setting, due, urgent, new_fit, early)
}

fn sum(due: f64, cutoff: f64, early: f64) -> IndicatorReasonSum {
    IndicatorReasonSum {
        due_minutes: due,
        cutoff,
        early_minutes: early,
        total_minutes: due + early,
    }
}

/// Short of a minute by enough that added to a minute it falls short of two.
const SHORT: f64 = 1.0 - 1e-9;

fn below(minutes: f64) -> f64 {
    minutes.next_down()
}

#[test]
fn work_now_is_urgent_work_from_a_minute_due_work_over_the_maximum_or_both() {
    assert_eq!(INDICATOR_URGENT_MINUTES_MIN, 1.0);
    let work_now = |urgent, over_maximum, urgent_minutes, due_minutes| IndicatorReason::WorkNow {
        urgent,
        urgent_minutes,
        urgent_minutes_min: 1.0,
        over_maximum,
        due_minutes,
        maximum_minutes: MAXIMUM,
    };
    for minimum in [IndicatorMinimum::Setting, IndicatorMinimum::Zero] {
        assert_eq!(
            reason(minimum, 1.0, 1.0, 0.0, None),
            work_now(true, false, 1.0, 1.0)
        );
        assert_eq!(
            reason(minimum, MAXIMUM.next_up(), 0.0, 0.0, None),
            work_now(false, true, 0.0, MAXIMUM.next_up())
        );
        // Both at once: both are said.
        assert_eq!(
            reason(minimum, 31.0, 2.0, 0.0, Some(early(5.0, 5.0, 5.0))),
            work_now(true, true, 2.0, 31.0)
        );
        // Just under each: a good time, saying how far under.
        let good = reason(minimum, MAXIMUM, below(1.0), 0.0, None);
        assert_eq!(good.level(), IndicatorLevel::GoodTime);
        let IndicatorReason::GoodTime {
            urgent_minutes,
            urgent_minutes_min,
            due_minutes,
            maximum_minutes,
            ..
        } = good
        else {
            unreachable!()
        };
        assert_eq!(
            (
                urgent_minutes,
                urgent_minutes_min,
                due_minutes,
                maximum_minutes
            ),
            (below(1.0), 1.0, MAXIMUM, MAXIMUM)
        );
    }
}

fn good_time(
    minimum: IndicatorMinimum,
    due: Option<IndicatorReasonSum>,
    new_minutes: Option<f64>,
    due_minutes: f64,
) -> IndicatorReason {
    IndicatorReason::GoodTime {
        minimum,
        minimum_minutes: minimum.minutes(MINIMUM),
        due,
        new_minutes,
        urgent_judged: true,
        urgent_minutes: 0.0,
        urgent_minutes_min: 1.0,
        due_minutes,
        maximum_minutes: MAXIMUM,
    }
}

#[test]
fn a_good_time_says_whether_urgency_could_be_judged() {
    let judged = |urgent_judged: bool| {
        let reason = indicator_reason(
            &IndicatorAmounts {
                urgent_judged,
                ..amounts(2.0, 0.0, 0.0, None, IndicatorNewIntake::NoneUnseen)
            },
            &settings(),
            IndicatorMinimum::Setting,
        );
        match reason {
            IndicatorReason::GoodTime { urgent_judged, .. } => urgent_judged,
            other => panic!("{other:?}"),
        }
    };
    assert!(judged(true));
    assert!(!judged(false));
}

#[test]
fn a_good_time_comes_through_due_and_early_work_or_through_new_cards_or_both() {
    use IndicatorMinimum::Setting;
    // Due work alone, no estimate: exactly the minimum.
    assert_eq!(
        setting(MINIMUM, 0.0, 0.0, None),
        good_time(Setting, Some(sum(MINIMUM, 0.9, 0.0)), None, MINIMUM)
    );
    // Due work and early work at the good cut-off together.
    assert_eq!(
        setting(1.0, 0.0, 0.0, Some(early(1.0, 1.5, 3.0))),
        good_time(Setting, Some(sum(1.0, 0.9, 1.0)), None, 1.0)
    );
    // New cards alone, exactly the minimum.
    assert_eq!(
        setting(0.5, 0.0, MINIMUM, None),
        good_time(Setting, None, Some(MINIMUM), 0.5)
    );
    // Both doors.
    assert_eq!(
        setting(3.0, 0.0, 2.5, Some(early(0.0, 0.0, 0.0))),
        good_time(Setting, Some(sum(3.0, 0.9, 0.0)), Some(2.5), 3.0)
    );
    // Just under each: below a good time.
    assert_eq!(
        setting(1.0, 0.0, below(MINIMUM), Some(early(SHORT, 5.0, 5.0))).level(),
        IndicatorLevel::TakeItOrLeaveIt
    );
    assert_eq!(
        setting(below(MINIMUM), 0.0, below(MINIMUM), None).level(),
        IndicatorLevel::BelowGood
    );
}

fn new_of(reason: IndicatorReason) -> IndicatorReasonNew {
    match reason {
        IndicatorReason::TakeItOrLeaveIt { new, .. }
        | IndicatorReason::TimeToBurn { new, .. }
        | IndicatorReason::Stop { new, .. }
        | IndicatorReason::BelowGood { new, .. } => new,
        IndicatorReason::WorkNow { .. } | IndicatorReason::GoodTime { .. } => {
            panic!("{reason:?} says nothing of new cards")
        }
    }
}

#[test]
fn below_a_good_time_the_cut_off_carrying_the_level_and_the_one_above_it_are_said() {
    use IndicatorMinimum::Setting;
    // Take it or leave it: exactly the minimum at the fair cut-off; the good one short.
    assert_eq!(
        setting(1.0, 0.0, 0.0, Some(early(0.5, 1.0, 1.0))),
        IndicatorReason::TakeItOrLeaveIt {
            minimum: Setting,
            minimum_minutes: MINIMUM,
            reached: sum(1.0, 0.7, 1.0),
            short: sum(1.0, 0.9, 0.5),
            new: IndicatorReasonNew::NoneUnseen,
            guessable: None,
        }
    );
    // Time to burn: exactly the minimum at the low cut-off; the fair one just short.
    assert_eq!(
        setting(1.0, 0.0, 0.0, Some(early(0.0, SHORT, 1.0))),
        IndicatorReason::TimeToBurn {
            minimum: Setting,
            minimum_minutes: MINIMUM,
            reached: sum(1.0, 0.4, 1.0),
            short: sum(1.0, 0.7, SHORT),
            new: IndicatorReasonNew::NoneUnseen,
            guessable: None,
        }
    );
    // Stop: the low cut-off just short.
    assert_eq!(
        setting(1.0, 0.0, 0.0, Some(early(0.0, 0.0, SHORT))),
        IndicatorReason::Stop {
            minimum: Setting,
            minimum_minutes: MINIMUM,
            short: sum(1.0, 0.4, SHORT),
            new: IndicatorReasonNew::NoneUnseen,
            guessable: None,
        }
    );
    // No work at all.
    assert_eq!(
        setting(0.0, 0.0, 0.0, Some(early(0.0, 0.0, 0.0))),
        IndicatorReason::Stop {
            minimum: Setting,
            minimum_minutes: MINIMUM,
            short: sum(0.0, 0.4, 0.0),
            new: IndicatorReasonNew::NoneUnseen,
            guessable: None,
        }
    );
    // With no estimate: due work short, the three not told apart.
    assert_eq!(
        setting(1.5, 0.0, 1.5, None),
        IndicatorReason::BelowGood {
            minimum: Setting,
            minimum_minutes: MINIMUM,
            short: sum(1.5, 0.9, 0.0),
            new: IndicatorReasonNew::Short { minutes: 1.5 },
        }
    );
}

#[test]
fn new_cards_are_said_not_to_make_a_good_time_by_the_intake_s_state_or_their_minutes() {
    let new = |new_fit: f64, intake: IndicatorNewIntake, estimated: bool| {
        new_of(indicator_reason(
            &amounts(
                0.5,
                0.0,
                new_fit,
                estimated.then(|| early(0.0, 0.0, 0.0)),
                intake,
            ),
            &settings(),
            IndicatorMinimum::Setting,
        ))
    };
    for estimated in [false, true] {
        let cases = [
            (
                IndicatorNewIntake::NoneUnseen,
                IndicatorReasonNew::NoneUnseen,
            ),
            // Admitted with none said to fit, as only amounts made by hand can be: none fit, short of the minimum.
            (
                IndicatorNewIntake::Admitted,
                IndicatorReasonNew::Short { minutes: 0.0 },
            ),
            (
                IndicatorNewIntake::TargetZero,
                IndicatorReasonNew::TargetZero,
            ),
            (
                IndicatorNewIntake::TargetUsed {
                    admits_at_ms: Some(1_800_000_000_000),
                },
                IndicatorReasonNew::TargetUsed {
                    admits_at_ms: Some(1_800_000_000_000),
                },
            ),
            (
                IndicatorNewIntake::TargetUsed { admits_at_ms: None },
                IndicatorReasonNew::TargetUsed { admits_at_ms: None },
            ),
        ];
        for (intake, expected) in cases {
            assert_eq!(new(0.0, intake, estimated), expected, "{intake:?}");
        }
        // New cards that fit, just under the minimum.
        assert_eq!(
            new(below(MINIMUM), IndicatorNewIntake::Admitted, estimated),
            IndicatorReasonNew::Short {
                minutes: below(MINIMUM)
            }
        );
    }
}

#[test]
fn while_reviewing_any_work_reaches_and_the_reason_says_there_is_no_minimum() {
    use IndicatorMinimum::Zero;
    let tiny = f64::MIN_POSITIVE;
    assert_eq!(
        reason(Zero, tiny, 0.0, 0.0, None),
        good_time(Zero, Some(sum(tiny, 0.9, 0.0)), None, tiny)
    );
    assert_eq!(
        reason(Zero, 0.0, 0.0, tiny, None),
        good_time(Zero, None, Some(tiny), 0.0)
    );
    assert_eq!(
        reason(Zero, 0.0, 0.0, 0.0, Some(early(0.0, 0.0, tiny))),
        IndicatorReason::TimeToBurn {
            minimum: Zero,
            minimum_minutes: 0.0,
            reached: sum(0.0, 0.4, tiny),
            short: sum(0.0, 0.7, 0.0),
            new: IndicatorReasonNew::NoneUnseen,
            guessable: None,
        }
    );
    assert_eq!(
        reason(Zero, 0.0, 0.0, 0.0, None),
        IndicatorReason::BelowGood {
            minimum: Zero,
            minimum_minutes: 0.0,
            short: sum(0.0, 0.9, 0.0),
            new: IndicatorReasonNew::NoneUnseen,
        }
    );
}

fn guessable_of(reason: IndicatorReason) -> Option<IndicatorReasonGuessable> {
    match reason {
        IndicatorReason::TakeItOrLeaveIt { guessable, .. }
        | IndicatorReason::TimeToBurn { guessable, .. }
        | IndicatorReason::Stop { guessable, .. } => guessable,
        IndicatorReason::WorkNow { .. }
        | IndicatorReason::GoodTime { .. }
        | IndicatorReason::BelowGood { .. } => None,
    }
}

fn raise(level: IndicatorLevel, cutoff: f64, minutes: f64) -> Option<IndicatorReasonRaise> {
    Some(IndicatorReasonRaise {
        level,
        cutoff,
        minutes,
    })
}

fn left_out(minutes: f64, raise: Option<IndicatorReasonRaise>) -> Option<IndicatorReasonGuessable> {
    Some(IndicatorReasonGuessable { minutes, raise })
}

#[test]
fn the_guessable_kind_left_out_at_the_cut_off_that_fell_short_is_said_with_the_level_it_would_give()
{
    use IndicatorLevel::{GoodTime, Stop, TakeItOrLeaveIt, TimeToBurn};
    let read = |due: f64, early: Early| {
        let reason = setting(due, 0.0, 0.0, Some(early));
        (reason.level(), guessable_of(reason))
    };
    let none = early(0.0, 0.0, 0.0);
    // Exactly enough at each cut-off: the level, the cut-off it is reached at and the guessable minutes there.
    assert_eq!(
        read(1.0, none.guessable(1.0, 1.0, 1.0)),
        (Stop, left_out(1.0, raise(GoodTime, 0.9, 1.0)))
    );
    assert_eq!(
        read(1.0, none.guessable(0.0, 1.0, 1.0)),
        (Stop, left_out(1.0, raise(TakeItOrLeaveIt, 0.7, 1.0)))
    );
    assert_eq!(
        read(1.0, none.guessable(0.0, 0.0, 1.0)),
        (Stop, left_out(1.0, raise(TimeToBurn, 0.4, 1.0)))
    );
    // Reached at a cut-off above the one that fell short: the minutes at each.
    assert_eq!(
        read(1.0, none.guessable(0.6, 1.2, 2.0)),
        (Stop, left_out(2.0, raise(TakeItOrLeaveIt, 0.7, 1.2)))
    );
    // Just short: left out all the same, with no higher level.
    assert_eq!(
        read(1.0, none.guessable(0.0, 0.0, SHORT)),
        (Stop, left_out(SHORT, None))
    );
    // Added to the cards not of the guessable kind at the same cut-off.
    assert_eq!(
        read(1.0, early(0.0, 0.5, 1.0).guessable(0.0, 0.5, 0.5)),
        (TimeToBurn, left_out(0.5, raise(TakeItOrLeaveIt, 0.7, 0.5)))
    );
    // Guessable cards only below the cut-off that fell short: nothing is said of them.
    assert_eq!(
        read(1.0, early(0.0, 0.0, 1.0).guessable(0.0, 0.0, 5.0)),
        (TimeToBurn, None)
    );
    assert_eq!(
        read(1.0, early(0.0, 1.0, 1.0).guessable(0.5, 0.5, 0.5)),
        (TakeItOrLeaveIt, left_out(0.5, None))
    );
    assert_eq!(read(1.0, none), (Stop, None));
    // A good time or work now says nothing of them; nor does a reading with no estimate, which has none.
    assert_eq!(
        guessable_of(setting(2.0, 0.0, 0.0, Some(none.guessable(9.0, 9.0, 9.0)))),
        None
    );
    assert_eq!(
        setting(1.0, 0.0, 0.0, None).level(),
        IndicatorLevel::BelowGood
    );
}

/// The rule as written before the reason existed: the oracle the reason's level is held to.
fn level_oracle(
    amounts: &IndicatorAmounts,
    settings: &IndicatorSettings,
    minimum: IndicatorMinimum,
) -> IndicatorLevel {
    let minimum_minutes = minimum.minutes(settings.amount_min_minutes);
    let reach = |minutes: f64| minutes > 0.0 && minutes >= minimum_minutes;
    if amounts.urgent_minutes >= INDICATOR_URGENT_MINUTES_MIN
        || amounts.memory_saving_minutes > settings.amount_max_minutes
    {
        IndicatorLevel::WorkNow
    } else if reach(
        amounts.memory_saving_minutes + amounts.early.map_or(0.0, |early| early.good.minutes),
    ) || reach(amounts.new_fit_minutes)
    {
        IndicatorLevel::GoodTime
    } else if let Some(early) = amounts.early {
        let reach = |band: IndicatorBand| reach(amounts.memory_saving_minutes + band.minutes);
        if reach(early.fair) {
            IndicatorLevel::TakeItOrLeaveIt
        } else if reach(early.low) {
            IndicatorLevel::TimeToBurn
        } else {
            IndicatorLevel::Stop
        }
    } else {
        IndicatorLevel::BelowGood
    }
}

#[test]
fn the_level_from_the_reason_is_the_rule_s_over_a_grid_of_amounts() {
    let minutes = [
        0.0,
        f64::MIN_POSITIVE,
        0.3,
        1.0 - 1e-9,
        1.0,
        1.7,
        below(MINIMUM),
        MINIMUM,
        MINIMUM.next_up(),
        MAXIMUM,
        MAXIMUM.next_up(),
    ];
    let urgent = [0.0, 0.5, below(1.0), 1.0];
    let new_fit = [0.0, 0.5, below(MINIMUM), MINIMUM];
    let mut earlies = vec![None];
    for good in minutes {
        for fair in minutes.iter().copied().filter(|&fair| fair >= good) {
            for low in minutes.iter().copied().filter(|&low| low >= fair) {
                for guessable in [[0.0; 3], [0.0, 0.0, 1.0], [1.0, 1.0, 1.0]] {
                    earlies.push(Some(Early {
                        good,
                        fair,
                        low,
                        guessable,
                    }));
                }
            }
        }
    }
    let mut checked = 0;
    let mut raised = 0;
    for minimum in [IndicatorMinimum::Setting, IndicatorMinimum::Zero] {
        for due in minutes {
            for urgent in urgent {
                for new_fit in new_fit {
                    for early in &earlies {
                        let amounts =
                            amounts(due, urgent, new_fit, *early, IndicatorNewIntake::Admitted);
                        let oracle = level_oracle(&amounts, &settings(), minimum);
                        let reason = indicator_reason(&amounts, &settings(), minimum);
                        assert_eq!(reason.level(), oracle, "{amounts:?} {minimum:?}");
                        assert_eq!(
                            indicator_level(&amounts, &settings(), minimum),
                            oracle,
                            "{amounts:?} {minimum:?}"
                        );
                        // The guessable kind's level is the rule's with it counted, said exactly when higher.
                        let with_guessable = early.map(|early| Early {
                            good: early.good + early.guessable[0],
                            fair: early.fair + early.guessable[1],
                            low: early.low + early.guessable[2],
                            guessable: [0.0; 3],
                        });
                        let counted = level_oracle(
                            &self::amounts(
                                due,
                                urgent,
                                new_fit,
                                with_guessable,
                                IndicatorNewIntake::Admitted,
                            ),
                            &settings(),
                            minimum,
                        );
                        let expected = (counted.number() > oracle.number()).then_some(counted);
                        let said = guessable_of(reason);
                        assert_eq!(
                            said.and_then(|guessable| guessable.raise)
                                .map(|raise| raise.level),
                            expected,
                            "{amounts:?} {minimum:?}"
                        );
                        // The minutes left out are those at the cut-off that fell short, and include those where the higher level is reached.
                        if let Some(guessable) = said {
                            let short_cutoff = match reason {
                                IndicatorReason::TakeItOrLeaveIt { short, .. }
                                | IndicatorReason::TimeToBurn { short, .. }
                                | IndicatorReason::Stop { short, .. } => short.cutoff,
                                other => panic!("{other:?}"),
                            };
                            let at = |cutoff: f64| {
                                let early = early.unwrap();
                                [
                                    (0.9, early.guessable[0]),
                                    (0.7, early.guessable[1]),
                                    (0.4, early.guessable[2]),
                                ]
                                .into_iter()
                                .find(|(at, _)| *at == cutoff)
                                .unwrap()
                                .1
                            };
                            assert_eq!(guessable.minutes, at(short_cutoff));
                            if let Some(raise) = guessable.raise {
                                assert_eq!(raise.minutes, at(raise.cutoff));
                                assert!(raise.cutoff >= short_cutoff);
                            }
                        }
                        raised += usize::from(expected.is_some());
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 100_000, "{checked}");
    assert!(raised > 1_000, "{raised}");
}
