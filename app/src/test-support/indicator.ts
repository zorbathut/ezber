// Test data: an indicator reading as the core sends it, with the fields a test cares about overridden.

import type { Indicator, IndicatorEfficiency, IndicatorMinimum, IndicatorReason, IndicatorReasonNew } from "../generated/ipc";
import reasonCasesFile from "./indicator-reason-cases.json";

/** The efficiency estimated, the reference minute over the collection: 3.6 minutes of 60 cards at 90% or better, 5 at 70%, 13.8 at 40%, and 3.8 minutes of 67 guessable cards left out. */
export function efficiencyReadyFixture(): Extract<IndicatorEfficiency, { kind: "ready" }> {
  return {
    kind: "ready",
    reference: 17.6,
    reference_states: 775,
    over: { kind: "collection" },
    grid_states: 134,
    good: { cutoff: 0.9, cards: 60, minutes: 3.6 },
    fair: { cutoff: 0.7, cards: 84, minutes: 5 },
    low: { cutoff: 0.4, cards: 235, minutes: 13.8 },
    guessable: { cutoff: 0.4, cards: 67, minutes: 3.8 },
    guessable_common: { share_cards: 1, share_of: 3, deck_answered_min: 10 },
  };
}

/** Why `indicatorFixture` is a good time, under `minimum`: its 3 minutes of due work and 3.6 of early work at the good cut-off reach the minimum; none of it is urgent, and it is under the maximum. */
export function reasonGoodTimeFixture(minimum: IndicatorMinimum): IndicatorReason {
  return {
    kind: "good-time",
    minimum,
    minimum_minutes: minimum === "setting" ? 2 : 0,
    due: { due_minutes: 3, cutoff: 0.9, early_minutes: 3.6, total_minutes: 6.6 },
    urgent_judged: true,
    urgent_minutes: 0,
    urgent_minutes_min: 1,
    due_minutes: 3,
    maximum_minutes: 30,
  };
}

/** A good time to work, read as Home reads it (against the setting's minimum): 3 minutes of memory-saving work, none of it urgent, the reference known, the cards not yet due on offer after it (those the estimate counts and some more), the owner's own answer seconds. */
export function indicatorFixture(overrides: Partial<Indicator> = {}): Indicator {
  return {
    now_ms: 1_800_000_000_000,
    level: "good-time",
    reason: reasonGoodTimeFixture("setting"),
    on_offer_cards: 30,
    not_due_cards: 320,
    memory_saving_minutes: 3,
    memory_saving_cards: 30,
    amount_min_minutes: 2,
    amount_max_minutes: 30,
    minimum: "setting",
    urgent_minutes: 0,
    urgent_cards: 0,
    urgent_minutes_min: 1,
    reference: { kind: "known", u_ref: 1.07, cards: 775, urgent_cutoff: 1.6, over: { kind: "collection" } },
    new_fit_cards: 0,
    new_fit_minutes: 0,
    efficiency: efficiencyReadyFixture(),
    cost_day_card_days: 4.2,
    holdings_cards: 700,
    cost_day_share: 0.006,
    cost_half_cards: 12,
    cost_half_card_ids: ["anki:1", "anki:2"],
    next_on_offer_ms: 1_800_000_600_000,
    decks: [],
    answer: { recalled: 3.09, not_recalled: 5.37, source: "measured", observations_recalled: 32_583, observations_not_recalled: 18_909, observations_min: 200 },
    caveat_long_range: false,
    ...overrides,
  };
}

/** `indicatorFixture` read as a card put up carries it, while reviewing (against no minimum). */
export function indicatorReviewingFixture(overrides: Partial<Indicator> = {}): Indicator {
  return indicatorFixture({ minimum: "zero", reason: reasonGoodTimeFixture("zero"), ...overrides });
}

/** Below a good time with no efficiency estimate, against the setting's minimum: 1.5 minutes of due work, and new cards as `newCards` says. */
export function indicatorReasonFixtureBelowGood(newCards: IndicatorReasonNew): IndicatorReason {
  return {
    kind: "below-good",
    minimum: "setting",
    minimum_minutes: 2,
    short: { due_minutes: 1.5, cutoff: 0.9, early_minutes: 0, total_minutes: 1.5 },
    new: newCards,
  };
}

const REASON_KINDS: ReadonlySet<unknown> = new Set(["work-now", "good-time", "take-it-or-leave-it", "time-to-burn", "stop", "below-good"]);

/** Whether a case's reason is one of the app's: by its kind here; every field is held to the app's own type by the app's test `reason_cases_are_reasons_the_app_sends`. */
function reasonIs(value: unknown): value is IndicatorReason {
  return typeof value === "object" && value !== null && "kind" in value && REASON_KINDS.has(value.kind);
}

/** The reasons the command-line tool and Home both word, with the text each must give; `{time}` stands for the reason's `admits_at_ms` in each one's own time format. */
export function reasonCases(): { name: string; reason: IndicatorReason; text: string }[] {
  return reasonCasesFile.cases.map(({ name, reason, text }) => {
    if (!reasonIs(reason)) {
      throw new Error(`case ${name}: not a reason: ${JSON.stringify(reason)}`);
    }
    return { name, reason, text };
  });
}
