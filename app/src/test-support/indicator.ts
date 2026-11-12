// Test data: an indicator reading as the core sends it, with the fields a test cares about overridden.

import type { Indicator } from "../generated/ipc";

/** A good time to work: 3 minutes of memory-saving work, none of it urgent, the reference known, the owner's own answer seconds. */
export function indicatorFixture(overrides: Partial<Indicator> = {}): Indicator {
  return {
    now_ms: 1_800_000_000_000,
    level: "good-time",
    on_offer_cards: 30,
    memory_saving_minutes: 3,
    memory_saving_cards: 30,
    amount_min_minutes: 2,
    amount_max_minutes: 30,
    urgent_minutes: 0,
    urgent_cards: 0,
    urgent_minutes_min: 1,
    reference: { kind: "known", u_ref: 1.07, cards: 775, urgent_cutoff: 1.6 },
    new_fit_cards: 0,
    new_fit_minutes: 0,
    efficiency_estimated: false,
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
