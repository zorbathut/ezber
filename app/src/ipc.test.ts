import { describe, expect, it } from "vitest";
import { COMMAND_NAMES, type CommandName, type ReviewCard, type Status } from "./generated/ipc";
import { ErrorBoundary, ErrorCommand, type Invoke, ipcCreate } from "./ipc";
import { browseCardFixture, browseFoundFixture, browseRowFixture } from "./test-support/browse";
import { deckImportPlanFixture, importSummaryFixture } from "./test-support/deck-import";
import { efficiencyReadyFixture, indicatorFixture } from "./test-support/indicator";

function invokeReturning(value: unknown): Invoke {
  return async () => value;
}

function invokeRejecting(value: unknown): Invoke {
  return async () => {
    throw value;
  };
}

const CARD: ReviewCard = {
  card_id: "anki:1",
  question_document: "<!doctype html>",
  question_sounds: [{ name: "a.mp3", url: "ezbermedia://localhost/a.mp3" }],
  pick: "review",
  reason: "due",
  predicted_recall: 0.8,
  rank: 0,
  ready: 3,
  user_override: false,
  new_available_other: 0,
  indicator: indicatorFixture(),
};

const STATUS: Status = {
  efficiency_build: { kind: "idle" },
  unsupported: [],
  conflicts_kept: 0,
  conflicts_dropped: 0,
  decks: [{ deck_id: 17, name: "D", filtered: false, cards: 2, suspended: 0, unsupported: 0, eligible: 2, handed_over_ms: 1 }],
  cards_left: [],
  decks_missing: [],
  deck_imports_stale: [],
  models_unusable: [],
  settings: {
    recall_threshold: 0.85,
    reshow_gap_ms: 60000,
    learning_confirm: "randomised",
    amount_min_minutes: 2,
    amount_max_minutes: 30,
    urgent_reference_multiple: 1.5,
    daily_target_minutes: 20,
    efficiency_good: 0.9,
    efficiency_fair: 0.7,
    efficiency_low: 0.4,
    refit_after_reviews: 500,
  },
  model_fit: { run: { kind: "idle" }, reviews_since: 0, rows_changed_since: 0, refit_after_reviews: 500, due: { kind: "too-little", detail: "none" } },
  settings_unusable: [],
  reviews: 0,
  reviews_scripted: 0,
  cards_excluded: [],
  cards_unreferenced: [],
  notices: [],
  events_unknown: 0,
  events_unreadable: [],
  outlook: { kind: "unavailable", error: { kind: "user", code: "model-none", message: "no model" } },
};

describe("the IPC boundary", () => {
  it("rejects a malformed response from every command", async () => {
    for (const name of COMMAND_NAMES) {
      for (const malformed of [{ unexpected: 1 }, "text", 42, [], undefined]) {
        const run = ipcCreate(invokeReturning(malformed));
        await expect(run(name as CommandName, null as never), `${name} returning ${JSON.stringify(malformed)}`).rejects.toBeInstanceOf(ErrorBoundary);
      }
    }
  });

  it("checks the fitting's state: each kind with its fields, and nothing else", async () => {
    const runs = [
      { kind: "idle" },
      { kind: "running", request: "automatic" },
      { kind: "running", request: "asked", seeds_done: 3, seeds_total: 40 },
      { kind: "failed", message: "m" },
      { kind: "done", outcome: "kept-kind-guard", time_ms: 1 },
    ];
    for (const run of runs) {
      const value = { ...STATUS, model_fit: { ...STATUS.model_fit, run } };
      await expect(ipcCreate(invokeReturning(value))("status", null), JSON.stringify(run)).resolves.toEqual(value);
    }
    for (const run of [{ kind: "running" }, { kind: "done", outcome: "kept", time_ms: 1 }, { kind: "failed" }, { kind: "idle", message: "m" }]) {
      const value = { ...STATUS, model_fit: { ...STATUS.model_fit, run } };
      await expect(ipcCreate(invokeReturning(value))("status", null), JSON.stringify(run)).rejects.toBeInstanceOf(ErrorBoundary);
    }
    await expect(
      ipcCreate(invokeReturning({ ...STATUS, model_fit: { ...STATUS.model_fit, due: { kind: "too-little" } } }))("status", null),
    ).rejects.toBeInstanceOf(ErrorBoundary);
    await expect(ipcCreate(invokeReturning({ kind: "running", request: "asked" }))("model_fit_start", null)).resolves.toEqual({
      kind: "running",
      request: "asked",
    });
  });

  it("passes a well-formed response through, typed", async () => {
    const run = ipcCreate(invokeReturning({ kind: "presented", card: CARD }));
    await expect(run("review_next", null)).resolves.toEqual({ kind: "presented", card: CARD });
    await expect(ipcCreate(invokeReturning(STATUS))("status", null)).resolves.toEqual(STATUS);
    await expect(ipcCreate(invokeReturning(null))("review_shown", { shown_ms: 1 })).resolves.toBeNull();
  });

  it("rejects an extra field, a missing one, a null for an absent value, a wrong type and a variant outside the union", async () => {
    const { rank: _rank, ...withoutRank } = CARD;
    const { card_id: _cardId, ...withoutId } = CARD;
    const accepted = [{ kind: "presented", card: withoutRank }];
    const rejected = [
      { kind: "presented", card: { ...CARD, extra: true } },
      { kind: "presented", card: withoutId },
      { kind: "presented", card: { ...CARD, rank: null } },
      { kind: "presented", card: { ...CARD, ready: "3" } },
      { kind: "presented", card: { ...CARD, pick: "random" } },
      { kind: "elsewhere" },
      {
        kind: "nothing",
        new_available: 0,
        lapse_returns_pending: 0,
        learners: { on_offer: 0, waiting: 0 },
        intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
        next_at_ms: null,
      },
    ];
    for (const value of accepted) {
      await expect(ipcCreate(invokeReturning(value))("review_next", null)).resolves.toEqual(value);
    }
    for (const value of rejected) {
      await expect(ipcCreate(invokeReturning(value))("review_next", null), JSON.stringify(value)).rejects.toBeInstanceOf(ErrorBoundary);
    }
    await expect(ipcCreate(invokeReturning({ ...STATUS, outlook: { kind: "ready" } }))("status", null)).rejects.toBeInstanceOf(ErrorBoundary);
  });

  it("requires why a card was picked, from the closed set of reasons, and the lapse returns waiting when there is nothing", async () => {
    const { reason: _reason, ...withoutReason } = CARD;
    for (const reason of ["lapse-return", "learning", "learning-confirm", "learning-followup", "due", "new", "early", "early-guessable", "early-unestimated"]) {
      const value = { kind: "presented", card: { ...CARD, reason } };
      await expect(ipcCreate(invokeReturning(value))("review_next", null)).resolves.toEqual(value);
    }
    const nothing = {
      kind: "nothing",
      new_available: 0,
      next_at_ms: 5,
      lapse_returns_pending: 1,
      lapse_return_first_at_ms: 5,
      learners: { on_offer: 0, waiting: 2, first_at_ms: 7 },
      intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
      indicator: indicatorFixture(),
    };
    await expect(ipcCreate(invokeReturning(nothing))("review_next", null)).resolves.toEqual(nothing);
    const { lapse_returns_pending: _pending, ...withoutPending } = nothing;
    const { learners: _learners, ...withoutLearners } = nothing;
    const { intake: _intake, ...withoutIntake } = nothing;
    for (const value of [
      { kind: "presented", card: withoutReason },
      { kind: "presented", card: { ...CARD, reason: "relearning" } },
      { kind: "presented", card: { ...CARD, reason: "ahead" } },
      withoutPending,
      withoutLearners,
      { ...nothing, lapse_return_first_at_ms: null },
      { ...nothing, learners: { on_offer: 0, waiting: 2, first_at_ms: null } },
      withoutIntake,
      { ...nothing, intake: { ...nothing.intake, admitted: "no" } },
    ]) {
      await expect(ipcCreate(invokeReturning(value))("review_next", null), JSON.stringify(value)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("requires the guess mark on the previous card and the indicator's settings in the status", async () => {
    const previous = {
      card_id: "anki:1",
      question_document: "q",
      question_sounds: [],
      answer_document: "a",
      answer_sounds: [],
      review_event_id: "r",
      reveal_button: "show",
      grade: 3,
      guessed: true,
    };
    await expect(ipcCreate(invokeReturning({ kind: "previous", previous }))("review_previous", null)).resolves.toEqual({ kind: "previous", previous });
    const { guessed: _guessed, ...unmarked } = previous;
    await expect(ipcCreate(invokeReturning({ kind: "previous", previous: unmarked }))("review_previous", null)).rejects.toBeInstanceOf(ErrorBoundary);
    const { efficiency_low: _low, ...settings } = STATUS.settings;
    await expect(ipcCreate(invokeReturning({ ...STATUS, settings }))("status", null)).rejects.toBeInstanceOf(ErrorBoundary);
  });

  it("requires the confirmation setting, as one of its three words", async () => {
    for (const word of ["randomised", "1m", "10m"]) {
      const value = { ...STATUS, settings: { ...STATUS.settings, learning_confirm: word } };
      await expect(ipcCreate(invokeReturning(value))("status", null)).resolves.toEqual(value);
    }
    const { learning_confirm: _confirm, ...without } = STATUS.settings;
    for (const settings of [without, { ...STATUS.settings, learning_confirm: "5m" }]) {
      await expect(ipcCreate(invokeReturning({ ...STATUS, settings }))("status", null), JSON.stringify(settings)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("checks the indicator reading: its level, the reference's two shapes, and every number it states", async () => {
    const indicator = indicatorFixture();
    // Carried by the review step's answer when nothing can be shown, as by every outlook.
    const run = async (value: unknown) => {
      const next = await ipcCreate(
        invokeReturning({
          kind: "nothing",
          new_available: 0,
          lapse_returns_pending: 0,
          learners: { on_offer: 0, waiting: 0 },
          intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
          indicator: value,
        }),
      )("review_next", null);
      if (next.kind !== "nothing") {
        throw new Error(`expected nothing to show, got ${next.kind}`);
      }
      return next.indicator;
    };
    const accepted = [
      indicator,
      indicatorFixture({ level: "work-now", caveat_long_range: true }),
      indicatorFixture({ reference: { kind: "unknown", cards: 3, cards_min: 30, over: { kind: "collection" }, why: { kind: "too-few" } } }),
      indicatorFixture({
        reference: {
          kind: "unknown",
          cards: 40,
          cards_min: 30,
          over: { kind: "model-grid", collection_cards: 12, collection_min: 50 },
          why: { kind: "not-positive", median: -0.2 },
        },
      }),
      indicatorFixture({ level: "take-it-or-leave-it" }),
      indicatorFixture({ level: "stop", efficiency: { kind: "not-ready", why: "stale", detail: "the table was built for another model" } }),
      indicatorFixture({ level: "below-good", efficiency: { kind: "unreferenced", grid_states: 3, over: { kind: "collection" }, detail: "x" } }),
      indicatorFixture({
        unfinished: { returns_cards: 1, returns_minutes: 0.1, first_day_cards: 2, first_day_minutes: 0.6 },
        returning_soon: { cards: 2, first_at_ms: 5 },
      }),
      indicatorFixture({ cost_day_share: undefined, next_on_offer_ms: undefined }),
      indicatorFixture({
        decks: [
          { deck_id: 1, name: "D", cards_left: 3, introduced_recent: 0, rate_days: 7, first_day_minutes: 2.5, first_day_cards: 6, first_day_rough: true },
        ],
      }),
    ];
    for (const value of accepted) {
      await expect(run(value), JSON.stringify(value)).resolves.toEqual(value);
    }
    const { cost_day_card_days: _cost, ...withoutCost } = indicator;
    const { not_due_cards: _notDue, ...withoutNotDue } = indicator;
    const rejected = [
      { ...indicator, level: "level-6" },
      withoutCost,
      withoutNotDue,
      { ...indicator, extra: 1 },
      { ...indicator, reference: { kind: "known", u_ref: 1, cards: 3 } },
      { ...indicator, reference: { kind: "unknown", cards: 3, cards_min: 30, u_ref: 1 } },
      { ...indicator, cost_day_share: null },
      { ...indicator, answer: { ...indicator.answer, source: "guessed" } },
      { ...indicator, unfinished: { returns_cards: 2, returns_minutes: 0.1, first_day_cards: 0 } },
      { ...indicator, finishing: { cards: 2, minutes: 0.6 } },
      // A deck without its first-day figure, or with it not a number.
      { ...indicator, decks: [{ deck_id: 1, name: "D", cards_left: 3, introduced_recent: 0, rate_days: 7, first_day_cards: 6, first_day_rough: true }] },
      {
        ...indicator,
        decks: [
          { deck_id: 1, name: "D", cards_left: 3, introduced_recent: 0, rate_days: 7, first_day_minutes: "2.5", first_day_cards: 6, first_day_rough: true },
        ],
      },
      { ...indicator, reference: { kind: "unknown", cards: 3, cards_min: 30, over: { kind: "collection" } } },
      { ...indicator, reference: { kind: "unknown", cards: 3, cards_min: 30, over: { kind: "collection" }, why: { kind: "median-zero" } } },
      { ...indicator, reference: { kind: "known", u_ref: 1, cards: 3, urgent_cutoff: 1.5, over: { kind: "grid" } } },
      { ...indicator, efficiency: { kind: "not-ready", why: "building", detail: "x" } },
      {
        ...indicator,
        efficiency: {
          kind: "ready",
          reference: 1,
          reference_states: 3,
          over: { kind: "collection" },
          grid_states: 2,
          good: { cutoff: 0.9, cards: 1, minutes: 0.1 },
        },
      },
      { ...indicator, efficiency: { ...efficiencyReadyFixture(), guessable: { cutoff: 0.4, cards: 1 } } },
      { ...indicator, efficiency_estimated: true },
    ];
    for (const value of rejected) {
      await expect(run(value), JSON.stringify(value)).rejects.toBeInstanceOf(ErrorBoundary);
    }
    // Every outlook that can schedule carries one.
    const { indicator: _indicator, ...nothingWithout } = {
      kind: "nothing",
      now_ms: 0,
      eligible: 0,
      new_available: 0,
      lapse_returns_pending: 0,
      learners: { on_offer: 0, waiting: 0 },
      intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
      anomalies: [],
      cards_excluded: 0,
      indicator,
    };
    await expect(ipcCreate(invokeReturning({ ...STATUS, outlook: { ...nothingWithout, indicator } }))("status", null)).resolves.toBeDefined();
    await expect(ipcCreate(invokeReturning({ ...STATUS, outlook: nothingWithout }))("status", null)).rejects.toBeInstanceOf(ErrorBoundary);
  });

  it("checks a deck import's preview and run: each kind with its plan, the plan's fields and nothing else", async () => {
    const plan = deckImportPlanFixture({ cards_missing: [{ card_id: "anki:3", question: "ev" }], cards_missing_more: 2 });
    for (const preview of [
      { kind: "changes", plan },
      { kind: "nothing", plan },
      { kind: "changes", plan: { ...plan, base_import_event_id: undefined } },
      { kind: "changes", plan: { ...plan, decks: [{ package_deck_id: 5, name: "Yeni", state: "not-created" }] } },
    ]) {
      await expect(
        ipcCreate(invokeReturning(preview))("deck_import_preview", { package_path: "/d.apkg", remove_missing: false }),
        JSON.stringify(preview),
      ).resolves.toEqual(preview);
    }
    const { cards_missing_more: _more, ...withoutMore } = plan;
    for (const preview of [
      { kind: "changes", plan: { ...plan, extra: 1 } },
      { kind: "changes", plan: withoutMore },
      { kind: "changes", plan: { ...plan, base_import_event_id: null } },
      { kind: "changes", plan: { ...plan, decks: [{ ...plan.decks[0], state: "adopted" }] } },
      { kind: "changes", plan: { ...plan, cards_missing: [{ card_id: "anki:3" }] } },
      { kind: "changes" },
      { kind: "maybe", plan },
      { kind: "nothing", plan, extra: 1 },
    ]) {
      await expect(
        ipcCreate(invokeReturning(preview))("deck_import_preview", { package_path: "/d.apkg", remove_missing: false }),
        JSON.stringify(preview),
      ).rejects.toBeInstanceOf(ErrorBoundary);
    }
    const request = { package_path: "/d.apkg", remove_missing: false, package_sha256: plan.package_sha256 };
    const summary = importSummaryFixture({
      deck_import: {
        package_file_name: "d.apkg",
        remove_missing: false,
        decks_created: 0,
        notes_added: 1,
        notes_changed: 0,
        notes_removed: 0,
        cards_added: 1,
        cards_removed: 0,
        notetypes_added: 0,
        notetypes_changed: 0,
      },
    });
    for (const run of [
      { kind: "imported", summary, plan, warnings: [] },
      { kind: "nothing", plan },
    ]) {
      await expect(ipcCreate(invokeReturning(run))("deck_import_run", request)).resolves.toEqual(run);
    }
    for (const run of [
      { kind: "imported", summary, plan },
      { kind: "imported", summary: { ...summary, deck_import: { ...summary.deck_import, cards_added: "1" } }, plan, warnings: [] },
      { kind: "nothing" },
    ]) {
      await expect(ipcCreate(invokeReturning(run))("deck_import_run", request), JSON.stringify(run)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("checks a search's answer and a card in full: each state and history entry with its fields, and nothing else", async () => {
    const row = browseRowFixture();
    for (const found of [
      browseFoundFixture([row], 3),
      browseFoundFixture([]),
      browseFoundFixture([
        { ...row, state: { kind: "scheduled" } },
        { ...row, state: { kind: "new" } },
        { ...row, state: { kind: "anki" } },
      ]),
    ]) {
      await expect(ipcCreate(invokeReturning(found))("browse_search", { query: "", limit: 10 }), JSON.stringify(found)).resolves.toEqual(found);
    }
    const malformed = (rows: readonly unknown[]) => ({ rows, total: rows.length });
    for (const found of [
      { rows: [row] },
      malformed([{ ...row, state: { kind: "due" } }]),
      malformed([{ ...row, state: { kind: "new", due_at_ms: 1 } }]),
      malformed([{ ...row, state: { kind: "scheduled", due_at_ms: null } }]),
      malformed([{ ...row, reviews: "2" }]),
      { ...browseFoundFixture([row]), extra: 1 },
    ]) {
      await expect(ipcCreate(invokeReturning(found))("browse_search", { query: "", limit: 10 }), JSON.stringify(found)).rejects.toBeInstanceOf(ErrorBoundary);
    }
    const card = browseCardFixture();
    const { sides: _sides, ...withoutSides } = card;
    for (const shown of [card, { ...withoutSides, unsupported: "cloze" }, { ...card, prediction: undefined, notetype: undefined }]) {
      await expect(ipcCreate(invokeReturning(shown))("browse_card", { card_id: "anki:1" }), JSON.stringify(shown)).resolves.toEqual(shown);
    }
    for (const shown of [
      { ...card, history: [{ source: "anki", time_ms: 1, grade: 5, kind: 1, role: "review" }] },
      { ...card, history: [{ source: "anki", time_ms: 1, kind: 1, role: "guess" }] },
      { ...card, history: [{ source: "ezber", time_ms: 1, grade: 3, stuck: false, guessed: false }] },
      { ...card, history: [{ source: "other", time_ms: 1 }] },
      { ...card, sides: { ...card.sides, question_sounds: undefined } },
      { ...card, fields: [{ name: "Front" }] },
      { ...card, extra: 1 },
    ]) {
      await expect(ipcCreate(invokeReturning(shown))("browse_card", { card_id: "anki:1" }), JSON.stringify(shown)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("checks an Anki import's answer: imported, or the question over a deck import with what it showed", async () => {
    const run = { summary: importSummaryFixture(), snapshot: "new", warnings: [] };
    const question = { kind: "over-deck-import", import_event_id: "e", cards_dropped: 2, message: "m" };
    for (const outcome of [{ kind: "imported", run }, question]) {
      await expect(ipcCreate(invokeReturning(outcome))("import_run", { collection_path: "/c" })).resolves.toEqual(outcome);
    }
    const { cards_dropped: _dropped, ...withoutCount } = question;
    for (const outcome of [run, { kind: "imported" }, withoutCount, { ...question, import_event_id: 3 }, { ...question, extra: 1 }]) {
      await expect(ipcCreate(invokeReturning(outcome))("import_run", { collection_path: "/c" }), JSON.stringify(outcome)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("checks the file dialog's answer", async () => {
    for (const chosen of [{ kind: "chosen", path: "/d.apkg" }, { kind: "cancelled" }]) {
      await expect(ipcCreate(invokeReturning(chosen))("deck_package_choose", null)).resolves.toEqual(chosen);
    }
    for (const chosen of [{ kind: "chosen" }, { kind: "cancelled", path: "/d.apkg" }, { kind: "chosen", path: 3 }]) {
      await expect(ipcCreate(invokeReturning(chosen))("deck_package_choose", null), JSON.stringify(chosen)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("checks the status's deck import parts", async () => {
    const withStale = { ...STATUS, deck_imports_stale: ["deck import d is stale"], anki_import_path_here: "/c.anki2" };
    await expect(ipcCreate(invokeReturning(withStale))("status", null)).resolves.toEqual(withStale);
    const { deck_imports_stale: _stale, ...withoutStale } = STATUS;
    for (const status of [withoutStale, { ...STATUS, deck_imports_stale: [1] }, { ...STATUS, anki_import_path_here: null }]) {
      await expect(ipcCreate(invokeReturning(status))("status", null)).rejects.toBeInstanceOf(ErrorBoundary);
    }
  });

  it("turns an error report into a typed error and anything else into a boundary error", async () => {
    const report = { kind: "user", code: "anki-open", message: "close Anki and retry" };
    const refused = ipcCreate(invokeRejecting(report))("import_run", { collection_path: "/c" });
    await expect(refused).rejects.toBeInstanceOf(ErrorCommand);
    await expect(refused).rejects.toMatchObject({ report, command: "import_run" });
    await expect(ipcCreate(invokeRejecting("command import_run not found"))("import_run", { collection_path: "/c" })).rejects.toBeInstanceOf(ErrorBoundary);
    await expect(ipcCreate(invokeRejecting({ ...report, kind: "fatal" }))("import_run", { collection_path: "/c" })).rejects.toBeInstanceOf(ErrorBoundary);
  });

  it("sends the request as the one argument named request", async () => {
    const calls: [string, unknown][] = [];
    const run = ipcCreate(async (command, args) => {
      calls.push([command, args]);
      return null;
    });
    await run("review_shown", { shown_ms: 5 });
    expect(calls).toEqual([["review_shown", { request: { shown_ms: 5 } }]]);
  });
});
