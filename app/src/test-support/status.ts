// Test data: a status as the core sends it, with the fields a test cares about overridden.

import type { Status, StatusModelFit, StatusSettings } from "../generated/ipc";
import { indicatorFixture } from "./indicator";

/** The owner's settings. */
export function settingsFixture(): StatusSettings {
  return {
    recall_threshold: 0.85,
    reshow_gap_ms: 60_000,
    learning_confirm: "randomised",
    amount_min_minutes: 2,
    amount_max_minutes: 30,
    urgent_reference_multiple: 1.5,
    daily_target_minutes: 20,
    efficiency_good: 0.9,
    efficiency_fair: 0.7,
    efficiency_low: 0.4,
    refit_after_reviews: 500,
  };
}

/** Fitting with nothing under way: the last fit attempt a day ago, 120 reviews since, not due. */
export function modelFitFixture(overrides: Partial<StatusModelFit> = {}): StatusModelFit {
  return {
    run: { kind: "idle" },
    since: { event_id: "e-fit", time_ms: -86_400_000, fit: true },
    reviews_since: 120,
    rows_changed_since: 0,
    refit_after_reviews: 500,
    due: { kind: "not-due" },
    ...overrides,
  };
}

/** A clean status with nothing due now and the indicator at a good time, with the fields a test cares about overridden. */
export function statusFixture(overrides: Partial<Status> = {}): Status {
  return {
    unsupported: [],
    conflicts_kept: 0,
    conflicts_dropped: 0,
    decks: [],
    cards_left: [],
    decks_missing: [],
    deck_imports_stale: [],
    models_unusable: [],
    settings: settingsFixture(),
    settings_unusable: [],
    reviews: 0,
    reviews_scripted: 0,
    cards_excluded: [],
    cards_unreferenced: [],
    notices: [],
    events_unknown: 0,
    events_unreadable: [],
    efficiency_build: { kind: "idle" },
    model_fit: modelFitFixture(),
    outlook: {
      kind: "nothing",
      now_ms: 0,
      eligible: 0,
      new_available: 0,
      lapse_returns_pending: 0,
      learners: { on_offer: 0, waiting: 0 },
      intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
      anomalies: [],
      cards_excluded: 0,
      indicator: indicatorFixture(),
    },
    ...overrides,
  };
}
