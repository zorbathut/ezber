import { describe, expect, it } from "vitest";
import type {
  EfficiencyBuild,
  IndicatorDeck,
  IndicatorEfficiency,
  IndicatorLevel,
  IndicatorReason,
  Status,
  StatusModel,
  StatusModelComparison,
  StatusModelFingerprint,
  StatusSettings,
  SyncAccount,
  SyncState,
  SyncWarning,
} from "./generated/ipc";
import {
  ANKI_REPLACE_LINES,
  ankiReplaceButtonText,
  ankiReplaceHeading,
  ankiReplaceOffered,
  cardsText,
  deckFirstDayText,
  durationText,
  figureBeside,
  HOME_BUILD_POLL_MS,
  HOME_PAGE_TITLES,
  HOME_PAGES,
  homeBuildWakeAtMs,
  homeFitWakeAtMs,
  homeIntakeText,
  homeNewCardOffered,
  homeNotices,
  homePageEscapeLeaves,
  homePointers,
  homeWakeAtMs,
  INDICATOR_ESTIMATE_MARK,
  INDICATOR_NOTE,
  INDICATOR_REVIEW_BELOW_GOOD,
  importPathInitial,
  indicatorCompactText,
  indicatorEfficiencyLines,
  indicatorEstimating,
  indicatorHeadline,
  indicatorLevelText,
  indicatorLines,
  indicatorMinimumMinutes,
  indicatorOfferText,
  indicatorReasonText,
  indicatorReturningText,
  indicatorUnfinishedText,
  intakeText,
  latestOnly,
  learnersText,
  lossAgainstText,
  modelChangeTexts,
  modelChoiceText,
  modelDueText,
  modelFingerprintLines,
  modelFitLines,
  modelFitOffered,
  modelFitRunText,
  modelKindText,
  modelNoneText,
  modelSourceText,
  SETTINGS_FIELDS,
  type SettingsKey,
  settingsParse,
  settingsTexts,
  shellQuote,
  syncAccountBusy,
  syncAccountText,
  syncLastText,
  syncOffText,
  syncPasswordAgainTake,
  syncPasswordChangeTake,
  syncPasswordNeededText,
  syncRunning,
  syncSetUpText,
  syncSetupTake,
  syncWarningLines,
  timeLocalText,
} from "./home-model";
import { importSummaryFixture } from "./test-support/deck-import";
import {
  efficiencyReadyFixture,
  indicatorFixture,
  indicatorReasonFixtureBelowGood,
  indicatorReviewingFixture,
  reasonCases,
  reasonGoodTimeFixture,
} from "./test-support/indicator";
import { modelFitFixture, settingsFixture, statusFixture } from "./test-support/status";
import { syncStateFixture, syncStateNone } from "./test-support/sync";

const SETTINGS: StatusSettings = settingsFixture();

const STATUS: Status = statusFixture();

/** The fixture's outlook: nothing on offer now. */
function nothingOutlook(): Extract<Status["outlook"], { kind: "nothing" }> {
  const outlook = statusFixture().outlook;
  if (outlook.kind !== "nothing") {
    throw new Error("the fixture's outlook is nothing now");
  }
  return outlook;
}

describe("the settings form", () => {
  const texts = settingsTexts(SETTINGS);
  const changed = (key: SettingsKey, text: string) => settingsParse({ ...texts, [key]: text }, SETTINGS);

  it("has a field for every setting the status shows", () => {
    const ids = ["scheduler_event_id", "indicator_event_id"];
    const keys = Object.keys({ ...SETTINGS, scheduler_event_id: "e", indicator_event_id: "e" } satisfies Required<StatusSettings>).filter(
      (key) => !ids.includes(key),
    );
    expect(SETTINGS_FIELDS.map((field) => field.key).sort()).toEqual(keys.sort());
    expect(new Set(SETTINGS_FIELDS.map((field) => field.label)).size).toBe(SETTINGS_FIELDS.length);
  });

  it("offers the confirmation delay as a choice of the core's words, and sends it only when changed", () => {
    const field = SETTINGS_FIELDS.find((candidate) => candidate.key === "learning_confirm");
    expect(field?.kind).toBe("choice");
    const choices = field?.kind === "choice" ? field.choices.map((choice) => choice.value) : [];
    expect([...choices].sort()).toEqual(["10m", "1m", "randomised"]);
    expect(field?.kind === "choice" && new Set(field.choices.map((choice) => choice.label)).size).toBe(choices.length);
    expect(texts.learning_confirm).toBe("randomised");
    expect(changed("learning_confirm", "10m")).toEqual({ kind: "changed", request: { learning_confirm: "10m" } });
    const refused = changed("learning_confirm", "5m");
    expect(refused.kind).toBe("invalid");
  });

  it("sends only what changed, each in the unit the core keeps it in", () => {
    expect(changed("recall_threshold", "0.9")).toEqual({ kind: "changed", request: { recall_threshold: 0.9 } });
    expect(changed("reshow_gap_ms", "90.5")).toEqual({ kind: "changed", request: { reshow_gap_ms: 90_500 } });
    expect(changed("daily_target_minutes", " 25 ")).toEqual({ kind: "changed", request: { daily_target_minutes: 25 } });
    expect(settingsParse({ ...texts, recall_threshold: " .8 ", reshow_gap_ms: "0", efficiency_low: "0.3" }, SETTINGS)).toEqual({
      kind: "changed",
      request: { recall_threshold: 0.8, reshow_gap_ms: 0, efficiency_low: 0.3 },
    });
  });

  it("refuses what is not a number of the field's kind, and tells a form that changes nothing apart from both", () => {
    for (const [key, text] of [
      ["recall_threshold", "1"],
      ["recall_threshold", "0"],
      ["recall_threshold", "high"],
      ["recall_threshold", ""],
      ["reshow_gap_ms", "-5"],
      ["reshow_gap_ms", "a minute"],
      ["amount_min_minutes", "0"],
      ["amount_max_minutes", "-1"],
      ["urgent_reference_multiple", "0"],
      ["daily_target_minutes", "twenty"],
      ["daily_target_minutes", "-1"],
      ["efficiency_good", "0"],
      ["efficiency_fair", "x"],
    ] as const) {
      const parsed = changed(key, text);
      expect(parsed.kind, `${key} = ${text}`).toBe("invalid");
      expect(parsed.kind === "invalid" && parsed.message.length > 0).toBe(true);
    }
    expect(settingsParse(texts, SETTINGS)).toEqual({ kind: "unchanged" });
    // The same values written otherwise change nothing either.
    expect(changed("recall_threshold", " 0.850 ")).toEqual({ kind: "unchanged" });
    expect(changed("reshow_gap_ms", "60.0")).toEqual({ kind: "unchanged" });
  });
});

describe("Home's pages", () => {
  it("leave on Escape except while a form field has the focus", () => {
    for (const tag of ["INPUT", "SELECT", "TEXTAREA"]) {
      expect(homePageEscapeLeaves(tag), tag).toBe(false);
    }
    for (const tag of ["BUTTON", "BODY", "SUMMARY", undefined]) {
      expect(homePageEscapeLeaves(tag), String(tag)).toBe(true);
    }
  });

  it("are each offered once, with a title of their own", () => {
    expect([...HOME_PAGES].sort()).toEqual(["collection", "settings", "sync"]);
    const titles = HOME_PAGES.map((page) => HOME_PAGE_TITLES[page]);
    expect(new Set(titles).size).toBe(HOME_PAGES.length);
  });
});

describe("main's pointers to Home's pages", () => {
  const imported = statusFixture({ import_latest: importSummaryFixture({ event_id: "e-deck" }) });
  const quiet: Parameters<typeof homePointers>[0] = {
    status: imported,
    info: undefined,
    sync: syncStateFixture(),
    importing: false,
    ankiRefusal: undefined,
    ankiImportPath: undefined,
    android: false,
  };
  /** The pointers' kinds and the page each names. */
  const pages = (input: Parameters<typeof homePointers>[0]) => homePointers(input).map((pointer) => [pointer.kind, pointer.page]);
  const refusal = { path: "/home/u/collection.anki2", message: "m", importEventId: "e-deck", cardsDropped: 3 };
  const failed = { kind: "failed", time_ms: 0, message: "test-failure" } as const;

  it("say nothing when nothing needs a page", () => {
    expect(homePointers(quiet)).toEqual([]);
    // Nothing read yet: nothing to say.
    expect(homePointers({ ...quiet, status: undefined, sync: undefined })).toEqual([]);
  });

  it("point to Sync when it is off, not set up, cannot be used or needs the password, the most pressing alone", () => {
    expect(pages({ ...quiet, sync: syncStateFixture({ off: "development-build" }) })).toEqual([["sync-off", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateFixture({ off: "development-build", config: { kind: "none" } }) })).toEqual([["sync-off", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateNone() })).toEqual([["sync-none", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateFixture({ config: { kind: "unusable", message: "m" } }) })).toEqual([["sync-unusable", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateFixture({ password_needed: true, last: failed }) })).toEqual([["sync-password", "sync"]]);
  });

  it("point to Sync when the last round failed, a sending failed, or it has warnings", () => {
    expect(pages({ ...quiet, sync: syncStateFixture({ last: failed, push_failed: { time_ms: 0, message: "m" } }) })).toEqual([["sync-failed", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateFixture({ push_failed: { time_ms: 0, message: "m" } }) })).toEqual([["sync-send-failed", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateFixture({ warnings: [{ kind: "records-unreadable", count: 2 }] }) })).toEqual([["sync-warnings", "sync"]]);
    expect(pages({ ...quiet, sync: syncStateFixture({ media: { here: 2, wanted: 3 } }) })).toEqual([["sync-warnings", "sync"]]);
    // A round that ended well, or one running, says nothing.
    expect(pages({ ...quiet, sync: syncStateFixture({ round: "exchanging", pushing: true }) })).toEqual([]);
  });

  it("point to Collection when nothing is imported, an import runs, or the Anki import's question shows there", () => {
    expect(pages({ ...quiet, status: statusFixture() })).toEqual([["import-none", "collection"]]);
    // The first import running: that it runs, not that nothing is imported.
    expect(pages({ ...quiet, status: statusFixture(), importing: true })).toEqual([["importing", "collection"]]);
    expect(pages({ ...quiet, importing: true })).toEqual([["importing", "collection"]]);
    expect(pages({ ...quiet, ankiRefusal: refusal, ankiImportPath: refusal.path })).toEqual([["anki-question", "collection"]]);
    // Only while Collection shows it: the field names the collection refused, and the import in force is the one it was worked out against.
    expect(pages({ ...quiet, ankiRefusal: refusal, ankiImportPath: "/home/u/other.anki2" })).toEqual([]);
    expect(pages({ ...quiet, ankiRefusal: refusal, ankiImportPath: undefined, status: { ...imported, anki_import_path_here: refusal.path } })).toEqual([
      ["anki-question", "collection"],
    ]);
    expect(pages({ ...quiet, ankiRefusal: { ...refusal, importEventId: "e-other" }, ankiImportPath: refusal.path })).toEqual([]);
  });

  it("do not point to Collection on Android for nothing imported, as a phone gets its cards by sync", () => {
    expect(pages({ ...quiet, status: statusFixture(), android: true })).toEqual([]);
    expect(pages({ ...quiet, status: statusFixture(), android: true, importing: true })).toEqual([["importing", "collection"]]);
  });

  it("point to Settings when no model is in use and the history is too little to fit one", () => {
    const tooLittle = modelFitFixture({ due: { kind: "too-little", detail: "d" } });
    expect(pages({ ...quiet, status: { ...imported, model_fit: tooLittle } })).toEqual([["model-too-little", "settings"]]);
    expect(pages({ ...quiet, status: { ...imported, model_fit: modelFitFixture({ due: { kind: "first" } }) } })).toEqual([]);
  });

  it("say each state in a line of its own, distinct from every other", () => {
    const tooLittle = modelFitFixture({ due: { kind: "too-little", detail: "d" } });
    const all = [
      ...homePointers({ ...quiet, status: { ...statusFixture(), model_fit: tooLittle }, sync: syncStateFixture({ off: "development-build" }) }),
      ...homePointers({ ...quiet, sync: syncStateFixture({ password_needed: true }), importing: true }),
      ...homePointers({ ...quiet, sync: syncStateNone(), ankiRefusal: refusal, ankiImportPath: refusal.path }),
      ...homePointers({ ...quiet, sync: syncStateFixture({ config: { kind: "unusable", message: "m" } }) }),
      ...homePointers({ ...quiet, sync: syncStateFixture({ last: failed }) }),
      ...homePointers({ ...quiet, sync: syncStateFixture({ push_failed: { time_ms: 0, message: "m" } }) }),
      ...homePointers({ ...quiet, sync: syncStateFixture({ events_unknown: 1 }) }),
    ];
    expect(all.map((pointer) => pointer.kind).sort()).toEqual(
      [
        "anki-question",
        "import-none",
        "importing",
        "model-too-little",
        "sync-failed",
        "sync-none",
        "sync-off",
        "sync-password",
        "sync-send-failed",
        "sync-unusable",
        "sync-warnings",
      ].sort(),
    );
    expect(all.every((pointer) => pointer.text.length > 0)).toBe(true);
    expect(new Set(all.map((pointer) => pointer.text)).size).toBe(all.length);
  });
});

describe("the home screen's figures", () => {
  it("suggests the Anki collection imported last on this device, never a deck file, else the default one", () => {
    const info = { version: "0", data_dir: "/d", debug: true, warnings: [], collection_path_default: "/home/u/collection.anki2" };
    expect(importPathInitial(undefined, info)).toBe("/home/u/collection.anki2");
    const withImport = { ...STATUS, anki_import_path_here: "/elsewhere/c.anki2" };
    expect(importPathInitial(withImport, info)).toBe("/elsewhere/c.anki2");
    // A deck import in force, made here: its package is not the field's.
    const deckLatest = {
      ...withImport,
      import_latest: importSummaryFixture({
        source_path: "/home/u/deck.apkg",
        deck_import: {
          package_file_name: "deck.apkg",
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
      }),
    };
    expect(importPathInitial(deckLatest, info)).toBe("/elsewhere/c.anki2");
    // No Anki import made here (another device's, or none): the default.
    const noneHere = { ...STATUS, import_latest: importSummaryFixture({ made_here: false, source_path: "/elsewhere/c.anki2" }) };
    expect(importPathInitial(noneHere, info)).toBe("/home/u/collection.anki2");
    expect(importPathInitial(noneHere, { ...info, collection_path_default: undefined })).toBe("");
    expect(importPathInitial(undefined, { ...info, collection_path_default: undefined })).toBe("");
  });

  it("offers replacing everything only for the collection the field still names, while the import it was worked out against is in force", () => {
    const refusal = { path: "/home/u/collection.anki2", message: "m", importEventId: "e-deck", cardsDropped: 3 };
    const inForce = { ...STATUS, import_latest: importSummaryFixture({ event_id: "e-deck" }) };
    expect(ankiReplaceOffered(refusal, "/home/u/collection.anki2", inForce)).toEqual(refusal);
    expect(ankiReplaceOffered(refusal, "/home/u/other.anki2", inForce)).toBeUndefined();
    expect(
      ankiReplaceOffered(refusal, "/home/u/collection.anki2", { ...STATUS, import_latest: importSummaryFixture({ event_id: "e-other" }) }),
    ).toBeUndefined();
    expect(ankiReplaceOffered(refusal, "/home/u/collection.anki2", undefined)).toBeUndefined();
    expect(ankiReplaceOffered(undefined, "/home/u/collection.anki2", inForce)).toBeUndefined();
  });

  it("says in the warning and on its button how many cards replacing everything removes", () => {
    for (const count of [1, 3]) {
      expect(ankiReplaceHeading(count)).toContain(String(count));
      expect(ankiReplaceButtonText(count)).toContain(String(count));
    }
    expect(ankiReplaceHeading(1)).not.toBe(ankiReplaceHeading(3).replace("3", "1"));
    expect(ankiReplaceButtonText(0)).not.toContain("0");
    expect(ankiReplaceHeading(0)).not.toContain("0");
    expect(new Set(ANKI_REPLACE_LINES).size).toBe(3);
  });

  it("shows a time today without its date and another day's with it", () => {
    const now = new Date(2026, 10, 11, 12, 0, 0).getTime();
    const later = timeLocalText(now + 3_600_000, now);
    const tomorrow = timeLocalText(now + 86_400_000, now);
    expect(later.length).toBeGreaterThan(0);
    expect(tomorrow.length).toBeGreaterThan(later.length);
  });

  it("lists every kind of notice, one line each, and nothing for a clean status", () => {
    expect(homeNotices(STATUS)).toEqual([]);
    const noisy: Status = {
      ...STATUS,
      cards_excluded: [{ card_id: "anki:1", reason: "r" }],
      cards_unreferenced: [{ card_id: "anki:9", reason: "r" }],
      notices: [{ event_id: "e1", reason: "r" }],
      events_unreadable: [{ seq: 4, event_id: "e4", kind: "review", reason: "r" }],
      events_unknown: 2,
      settings_unusable: [{ event_id: "e5", reason: "r" }],
      models_unusable: [{ event_id: "e6", reason: "r" }],
      cards_left: [{ card_id: "anki:2", deck_id: 7 }],
      decks_missing: [8],
      deck_imports_stale: ["deck import d was merged into an older collection"],
      media: { files: 1, bytes: 1, missing: ["m.png"], skipped: [{ name: "link", kind: "symlink" }] },
      outlook: {
        kind: "nothing",
        now_ms: 0,
        eligible: 0,
        new_available: 0,
        lapse_returns_pending: 0,
        learners: { on_offer: 0, waiting: 0 },
        intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
        cards_excluded: 0,
        anomalies: [{ card_id: "anki:3", kind: "review-after-now", time_ms: 2, now_ms: 1 }],
        indicator: indicatorFixture(),
      },
    };
    const lines = homeNotices(noisy);
    expect(lines).toHaveLength(13);
    expect(new Set(lines).size).toBe(13);
  });
});

describe("the home screen's helpers", () => {
  it("quote a path for a shell so it can be pasted as one argument", () => {
    expect(shellQuote("/home/u/data")).toBe("'/home/u/data'");
    expect(shellQuote("/home/u/my data")).toBe("'/home/u/my data'");
    expect(shellQuote("/x/it's")).toBe("'/x/it'\\''s'");
  });

  it("name every model source, an unknown one by its word", () => {
    const texts = [modelSourceText("fit"), modelSourceText("frozen-file"), modelSourceText("default"), modelSourceText({ other: "dreamed" })];
    expect(new Set(texts).size).toBe(4);
    expect(texts[3]).toContain("dreamed");
  });

  it("keep only the latest of overlapping requests", async () => {
    const latest = latestOnly();
    const first = latest.begin();
    const second = latest.begin();
    expect(latest.isLatest(first)).toBe(false);
    expect(latest.isLatest(second)).toBe(true);
  });
});

const FINGERPRINT: StatusModelFingerprint = {
  recall_after_two_passes: 0.42,
  recall_after_ms: 365 * 86_400_000,
  two_passes_gap_ms: 3 * 86_400_000,
  kind: "recall-keeps-falling",
  first_good_due: { kind: "after", elapsed_ms: 1.7 * 86_400_000 },
  lapse_due: { kind: "after", elapsed_ms: 2.6 * 86_400_000 },
  lapse_threshold: 0.9,
  reviews_per_day: 27.3,
  workload_days: 14,
  workload_cards: 775,
  workload_cards_unusable: 0,
  workload_cards_capped: 0,
};

const MODEL: StatusModel = {
  event_id: "m",
  time_ms: 0,
  source: "fit",
  reviews_after_cutoff: 0,
  automatic: false,
  chosen_by_kind: false,
  fingerprint: FINGERPRINT,
};

const COMPARISON: StatusModelComparison = {
  fingerprint: { ...FINGERPRINT, kind: "recall-levels-off", recall_after_two_passes: 0.8, reviews_per_day: 40 },
  kind_changed: true,
  workload_change_large: true,
  first_good_due_change_large: false,
  flagged: true,
};

describe("the model's description", () => {
  it("shows a duration in the largest readable unit", () => {
    expect(durationText(12 * 60_000)).toBe("12 minutes");
    expect(durationText(90 * 60_000)).toBe("1.5 hours");
    expect(durationText(36 * 3_600_000)).toBe("1.5 days");
  });

  it("says differently when a made-up card is due at once, after a time, or not within the horizon", () => {
    const texts = [
      modelDueText({ kind: "already-below" }),
      modelDueText({ kind: "after", elapsed_ms: 60_000 }),
      modelDueText({ kind: "not-within", horizon_ms: 3_153_600_000_000 }),
    ];
    expect(new Set(texts).size).toBe(3);
    expect(texts.every((text) => text.length > 0)).toBe(true);
  });

  it("names each kind of fit differently, an unknown one by its word", () => {
    const texts = [modelKindText("recall-keeps-falling"), modelKindText("recall-levels-off"), modelKindText({ other: "wobbly" })];
    expect(new Set(texts).size).toBe(3);
    expect(texts[2]).toContain("wobbly");
  });

  it("states how the model was chosen when the log says, that it does not when it does not, and that the defaults were not trained", () => {
    const chosen = modelChoiceText({ ...MODEL, seed: 30, seed_count: 40, loss: 0.524332, training_targets: 49825 });
    const unknown = modelChoiceText(MODEL);
    const defaults = modelChoiceText({ ...MODEL, source: "default" });
    const automatic = modelChoiceText({ ...MODEL, seed: 30, seed_count: 40, loss: 0.524332, training_targets: 49825, automatic: true });
    const byKind = modelChoiceText({ ...MODEL, seed: 30, seed_count: 40, loss: 0.524332, training_targets: 49825, automatic: true, chosen_by_kind: true });
    expect(new Set([chosen, unknown, defaults, automatic, byKind]).size).toBe(5);
    expect(chosen).toContain("40");
    expect(chosen).toContain("0.524332");
  });

  it("never shows two close losses as one number", () => {
    const text = lossAgainstText(0.5243321, 0.5243324);
    expect(text).not.toBe(lossAgainstText(0.5243324, 0.5243321));
    expect(text).toContain("e-7");
  });

  it("describes the fingerprint in several lines, the last a caveat that does not depend on the figures", () => {
    const lines = modelFingerprintLines(FINGERPRINT, 0.85);
    const other = modelFingerprintLines({ ...FINGERPRINT, recall_after_two_passes: 0.78, kind: "recall-levels-off", reviews_per_day: 40 }, 0.85);
    expect(lines.length).toBeGreaterThanOrEqual(4);
    expect(lines.every((line) => line.length > 0)).toBe(true);
    expect(lines.slice(0, -1)).not.toEqual(other.slice(0, -1));
    expect(lines.at(-1)).toBe(other.at(-1));
    expect(lines.join(" ")).toContain("42%");
    // The periods come from the figures given, not from fixed words.
    const shorter = modelFingerprintLines({ ...FINGERPRINT, recall_after_ms: 30 * 86_400_000 }, 0.85);
    expect(shorter[0]).not.toBe(lines[0]);
  });

  it("mentions cards the model cannot place or had to cap only when there are some", () => {
    const clean = modelFingerprintLines(FINGERPRINT, 0.85).join(" ");
    const unusable = modelFingerprintLines({ ...FINGERPRINT, workload_cards_unusable: 3 }, 0.85).join(" ");
    const capped = modelFingerprintLines({ ...FINGERPRINT, workload_cards_capped: 2 }, 0.85).join(" ");
    expect(new Set([clean, unusable, capped]).size).toBe(3);
    expect(unusable).toContain("3");
  });

  it("lists what changes between two models, and nothing when nothing is large", () => {
    expect(modelChangeTexts(COMPARISON)).toHaveLength(2);
    expect(modelChangeTexts({ ...COMPARISON, kind_changed: false, workload_change_large: false, flagged: false })).toEqual([]);
    expect(modelChangeTexts({ ...COMPARISON, first_good_due_change_large: true })).toHaveLength(3);
  });
});

describe("what the outlook says about learners and the day's target", () => {
  const intake = { study_minutes: 3, target_minutes: 20, learning_cards: 2, learning_minutes: 0.6, admitted: true, new_fit: 5 };
  const now = Date.UTC(2026, 10, 11, 12);

  it("says how many learners wait and when the first comes, and nothing when none waits", () => {
    expect(learnersText({ on_offer: 0, waiting: 0 }, now)).toBeUndefined();
    const one = learnersText({ on_offer: 0, waiting: 1, first_at_ms: now + 60_000 }, now);
    const two = learnersText({ on_offer: 1, waiting: 2, first_at_ms: now }, now);
    expect(one).toBeDefined();
    expect(two).toBeDefined();
    expect(one).not.toBe(two);
  });

  it("says why new cards do not come by themselves, and nothing when they do or none is left", () => {
    expect(intakeText(intake, 3, now)).toBeUndefined();
    const used = intakeText({ ...intake, admitted: false, new_fit: 0, admits_at_ms: now + 3_600_000 }, 3, now);
    const small = intakeText({ ...intake, admitted: false, new_fit: 0, target_minutes: 0.65, study_minutes: 0.1 }, 3, now);
    const none = intakeText({ ...intake, admitted: false, new_fit: 0, target_minutes: 0 }, 3, now);
    for (const text of [used, small, none]) {
      expect(text).toBeDefined();
    }
    // Nothing studied, and the cheapest new card's first day more than the whole target: said so, not that the target leaves no room.
    const dear = intakeText({ ...intake, admitted: false, new_fit: 0, target_minutes: 2, study_minutes: 0, cheapest_minutes: 3.5 }, 3, now);
    expect(dear).toBeDefined();
    expect(new Set([used, small, none, dear]).size).toBe(4);
    expect(dear).toContain("3.5");
    expect(intakeText({ ...intake, admitted: false, new_fit: 0, admits_at_ms: now + 1 }, 0, now), "no new card left to hold back").toBeUndefined();
  });

  it("says on a deck's line when its own first day does not fit, against the room left or the whole target", () => {
    const deck = (held: IndicatorDeck["held"]): IndicatorDeck => ({
      deck_id: 1,
      name: "Summaries",
      cards_left: 30,
      introduced_recent: 6,
      rate_days: 7,
      days_left: 35,
      first_day_minutes: 2.31,
      first_days: 6,
      first_day_rough: true,
      ...(held === undefined ? {} : { held }),
    });
    const free = deckFirstDayText(deck(undefined));
    const room = deckFirstDayText(deck({ kind: "room", first_day_minutes: 2.31, room_minutes: 1.4 }));
    const target = deckFirstDayText(deck({ kind: "target", first_day_minutes: 2.31, target_minutes: 2 }));
    expect(new Set([free, room, target]).size).toBe(3);
    expect(room).toContain("1.4");
    expect(target).toContain("New card");
  });

  it("wakes Home when the next card comes, whether something is ready now or nothing is", () => {
    const base = {
      now_ms: now,
      eligible: 3,
      new_available: 0,
      anomalies: [],
      cards_excluded: 0,
      learners: { on_offer: 0, waiting: 1 },
      intake,
      indicator: indicatorFixture(),
    };
    expect(homeWakeAtMs({ ...base, kind: "ready", ready: 1, returning_next_at_ms: now + 60_000 })).toBe(now + 60_000);
    expect(homeWakeAtMs({ ...base, kind: "ready", ready: 1 })).toBeUndefined();
    expect(homeWakeAtMs({ ...base, kind: "nothing", lapse_returns_pending: 0, next_at_ms: now + 5 })).toBe(now + 5);
    expect(homeWakeAtMs({ kind: "unavailable", error: { kind: "user", code: "model-none", message: "m" } })).toBeUndefined();
  });

  it("lets the target daily work be 0, which the core takes as no new cards by themselves", () => {
    expect(changedTarget("0")).toEqual({ kind: "changed", request: { daily_target_minutes: 0 } });
  });
});

function changedTarget(text: string) {
  const current = { ...STATUS.settings };
  return settingsParse({ ...settingsTexts(current), daily_target_minutes: text }, current);
}

describe("what Home says of the indicator", () => {
  const now = 1_800_000_000_000;
  const LEVELS: readonly IndicatorLevel[] = ["work-now", "good-time", "take-it-or-leave-it", "time-to-burn", "stop", "below-good"];

  it("names every level differently", () => {
    const names = LEVELS.map(indicatorLevelText);
    expect(new Set(names).size).toBe(LEVELS.length);
    expect(names.every((name) => name.length > 0)).toBe(true);
  });

  it("leads with the level whatever is left unfinished, and says what is on a line of its own", () => {
    const returns = { returns_cards: 3, returns_minutes: 0.2, first_day_cards: 0, first_day_minutes: 0 };
    for (const level of LEVELS) {
      const plain = indicatorFixture({ level });
      const unfinished = indicatorFixture({ level, unfinished: returns });
      expect(indicatorHeadline(plain)).toBe(indicatorLevelText(level));
      expect(indicatorHeadline(unfinished)).toBe(indicatorLevelText(level));
      expect(indicatorUnfinishedText(plain)).toBeUndefined();
      const line = indicatorUnfinishedText(unfinished);
      expect(line).toContain("3");
      expect(line).not.toContain(indicatorLevelText(level));
    }
  });

  it("tells the cards left unfinished apart by kind", () => {
    const texts = [
      { returns_cards: 3, returns_minutes: 0.2, first_day_cards: 0, first_day_minutes: 0 },
      { returns_cards: 0, returns_minutes: 0, first_day_cards: 3, first_day_minutes: 0.2 },
      { returns_cards: 3, returns_minutes: 0.2, first_day_cards: 2, first_day_minutes: 1 },
    ].map((unfinished) => indicatorUnfinishedText(indicatorFixture({ unfinished })));
    expect(texts.every((text) => text !== undefined && text.length > 0)).toBe(true);
    expect(new Set(texts).size).toBe(texts.length);
    // Both kinds: the whole and each part.
    expect(texts[2]).toContain("5");
    expect(texts[2]).toContain("2");
  });

  it("gives the numbers behind each state, differently for each", () => {
    const states = {
      good: indicatorFixture(),
      workNow: indicatorFixture({ level: "work-now", urgent_minutes: 2.5, urgent_cards: 25, caveat_long_range: true }),
      belowGood: indicatorFixture({ level: "below-good", memory_saving_minutes: 0.6, memory_saving_cards: 6 }),
      returning: indicatorFixture({ level: "below-good", returning_soon: { cards: 2, first_at_ms: now + 40_000 } }),
      unknown: indicatorFixture({ reference: { kind: "unknown", cards: 4, cards_min: 30, over: { kind: "collection" }, why: { kind: "too-few" } } }),
      notPositive: indicatorFixture({
        reference: { kind: "unknown", cards: 400, cards_min: 30, over: { kind: "collection" }, why: { kind: "not-positive", median: -0.3 } },
      }),
      grid: indicatorFixture({
        reference: { kind: "known", u_ref: 1.07, cards: 130, urgent_cutoff: 1.6, over: { kind: "model-grid", collection_cards: 12, collection_min: 50 } },
      }),
      newCards: indicatorFixture({
        new_fit_cards: 4,
        new_fit_minutes: 2.6,
        decks: [
          {
            deck_id: 1,
            name: "Faces",
            cards_left: 40,
            introduced_recent: 14,
            rate_days: 7,
            days_left: 20,
            first_day_minutes: 0.63,
            first_days: 451,
            first_day_rough: false,
          },
        ],
      }),
      defaultSeconds: indicatorFixture({
        answer: { recalled: 6, not_recalled: 6, source: "default", observations_recalled: 3, observations_not_recalled: 1, observations_min: 200 },
      }),
    };
    const texts = Object.values(states).map((indicator) => indicatorLines(indicator, now).join("\n"));
    expect(new Set(texts).size).toBe(texts.length);
    for (const text of texts) {
      expect(text.length).toBeGreaterThan(0);
    }
    // What is on offer, in every state, in the one wording of it.
    for (const indicator of Object.values(states)) {
      expect(indicatorLines(indicator, now)).toContain(indicatorOfferText(indicator, now));
    }
    // The caveat only when behind; the default answer seconds only when in use; a deck's days left.
    const lineCount = (indicator: (typeof states)[keyof typeof states]) => indicatorLines(indicator, now).length;
    expect(lineCount(states.workNow)).toBe(lineCount(states.good) + 1);
    expect(lineCount(states.defaultSeconds)).toBe(lineCount(states.good) + 1);
    expect(lineCount(states.newCards)).toBe(lineCount(states.good) + 2);
    // Nothing held: no share of it to give.
    expect(lineCount(indicatorFixture({ cost_day_share: undefined }))).toBe(lineCount(states.good) - 1);
  });

  it("gives each deck's first-day figure on its line, differently with none to go on, few cards and enough", () => {
    const deck = (minutes: number, cards: number, rough: boolean): IndicatorDeck => ({
      deck_id: 1,
      name: "Summaries",
      cards_left: 30,
      introduced_recent: 6,
      rate_days: 7,
      days_left: 35,
      first_day_minutes: minutes,
      first_days: cards,
      first_day_rough: rough,
    });
    const none = deckFirstDayText(deck(0.65, 0, true));
    const rough = deckFirstDayText(deck(2.2, 6, true));
    const settled = deckFirstDayText(deck(2.2, 40, false));
    expect(new Set([none, rough, settled]).size).toBe(3);
    expect(rough).toContain("2.2");
    expect(rough).toContain("6");
    // On the deck's own line.
    const lines = indicatorLines(indicatorFixture({ decks: [deck(2.2, 6, true)] }), now);
    expect(lines.some((line) => line.startsWith("Summaries") && line.includes(rough))).toBe(true);
  });

  it("says how many cards due, returning or new and how many not yet due are on offer, and when the next one not yet on offer comes only as that", () => {
    const at = now + 10 * 60_000;
    const offer = (cards: number, notDue: number, nextMs: number | undefined) =>
      indicatorOfferText(indicatorFixture({ on_offer_cards: cards, not_due_cards: notDue, next_on_offer_ms: nextMs }), now);
    const counts = [
      [41, 0],
      [41, 7],
      [0, 7],
      [0, 0],
    ] as const;
    const texts = counts.flatMap(([cards, notDue]) => [offer(cards, notDue, at), offer(cards, notDue, undefined)]);
    expect(new Set(texts).size).toBe(texts.length);
    for (const [cards, notDue] of counts) {
      for (const text of [offer(cards, notDue, at), offer(cards, notDue, undefined)]) {
        if (cards > 0) {
          expect(text).toContain(cardsText(cards));
        }
        if (notDue > 0) {
          expect(text).toContain(cardsText(notDue));
        }
        expect(text).not.toContain(cardsText(0));
      }
      expect(offer(cards, notDue, at)).toContain(timeLocalText(at, now));
    }
    // Cards not yet due on offer never read as nothing on offer.
    expect(offer(0, 7, at)).not.toBe(offer(0, 0, at));
  });

  it("never rounds a figure across or onto a limit it is beside", () => {
    expect(figureBeside(1.94, 1, [2])).toBe("1.9");
    expect(figureBeside(2, 1, [2])).toBe("2.0");
    expect(figureBeside(2.06, 1, [2, 30])).toBe("2.1");
    expect(figureBeside(1.96, 1, [])).toBe("2.0");
    expect(figureBeside(1.96, 1, [2])).toBe("1.96");
    expect(Number(figureBeside(1.95, 1, [2]))).toBeLessThan(2);
    expect(figureBeside(2.04, 1, [2])).toBe("2.04");
    expect(figureBeside(29.97, 1, [2, 30])).toBe("29.97");
    expect(figureBeside(1.9999999, 1, [2])).toBe("1.9999");
    expect(figureBeside(2.0000001, 1, [2])).toBe("2.0001");
    // A half is rounded up, as in the command-line tool.
    expect(figureBeside(3.25, 1, [])).toBe("3.3");
    expect(figureBeside(0.125, 2, [])).toBe("0.13");
    // Beside the minimum, memory-saving work just short of it does not read as reaching it.
    const short = indicatorLines(indicatorFixture({ level: "below-good", memory_saving_minutes: 1.96, memory_saving_cards: 20 }), now);
    expect(short[0]).toContain("1.96");
    expect(short[0]).not.toContain("2.0 minutes");
  });

  it("counts cards in the singular for one", () => {
    expect(cardsText(1)).toBe("1 card");
    expect(cardsText(0)).toBe("0 cards");
    expect(cardsText(41)).toBe("41 cards");
  });

  it("says how many cards come back and how soon, and nothing when none waits", () => {
    expect(indicatorReturningText(indicatorFixture(), now)).toBeUndefined();
    const soon = indicatorReturningText(indicatorFixture({ returning_soon: { cards: 2, first_at_ms: now + 30_000 } }), now);
    const later = indicatorReturningText(indicatorFixture({ returning_soon: { cards: 2, first_at_ms: now + 9 * 60_000 } }), now);
    const one = indicatorReturningText(indicatorFixture({ returning_soon: { cards: 1, first_at_ms: now + 9 * 60_000 } }), now);
    expect(new Set([soon, later, one]).size).toBe(3);
    expect(later).toContain(durationText(9 * 60_000));
  });

  it("reads the review screen's line against the minimum in force, which while reviewing is none, and names no minimum", () => {
    const reviewing = indicatorReviewingFixture({ memory_saving_minutes: 0.02, memory_saving_cards: 1 });
    expect(indicatorMinimumMinutes(reviewing)).toBe(0);
    expect(indicatorMinimumMinutes(indicatorFixture())).toBe(2);
    // Any work left never reads as none.
    expect(indicatorCompactText(reviewing, now)).toContain("0.02");
    expect(indicatorCompactText(indicatorReviewingFixture({ memory_saving_minutes: 0, memory_saving_cards: 0 }), now)).toContain("0.0");
    expect(indicatorCompactText(reviewing, now)).not.toContain("minimum");
  });

  it("says below a good time differently to someone already reviewing than Home does", () => {
    const untold = indicatorReviewingFixture({ level: "below-good", memory_saving_minutes: 0, memory_saving_cards: 0 });
    const compact = indicatorCompactText(untold, now);
    expect(compact).not.toContain(indicatorHeadline(untold));
    expect(compact).toContain(INDICATOR_REVIEW_BELOW_GOOD);
    // Every other level reads as on Home.
    for (const level of ["work-now", "good-time", "take-it-or-leave-it", "time-to-burn", "stop"] as const) {
      expect(indicatorCompactText(indicatorReviewingFixture({ level }), now)).toContain(indicatorLevelText(level));
    }
    // With cards left unfinished, so does below a good time.
    const unfinished = indicatorReviewingFixture({
      level: "below-good",
      unfinished: { returns_cards: 0, returns_minutes: 0, first_day_cards: 1, first_day_minutes: 0.5 },
    });
    expect(indicatorCompactText(unfinished, now)).toContain(INDICATOR_REVIEW_BELOW_GOOD);
  });

  it("puts the level, the work left and the cards coming back on one compact line", () => {
    const plain = indicatorCompactText(indicatorFixture(), now);
    const returning = indicatorCompactText(indicatorFixture({ returning_soon: { cards: 2, first_at_ms: now + 9 * 60_000 } }), now);
    const leftIndicator = indicatorFixture({ unfinished: { returns_cards: 3, returns_minutes: 0.2, first_day_cards: 0, first_day_minutes: 0 } });
    const left = indicatorCompactText(leftIndicator, now);
    expect(plain).toContain(indicatorLevelText("good-time"));
    expect(returning.startsWith(plain)).toBe(true);
    expect(returning.length).toBeGreaterThan(plain.length);
    // The cards left unfinished come right after the level, which still leads.
    const unfinishedText = indicatorUnfinishedText(leftIndicator)?.replace(/\.$/, "") ?? "";
    expect(unfinishedText.length).toBeGreaterThan(0);
    expect(left.startsWith(indicatorLevelText("good-time"))).toBe(true);
    expect(left).toContain(unfinishedText);
    expect(left.indexOf(unfinishedText)).toBeLessThan(left.indexOf(plain.slice(indicatorLevelText("good-time").length)));
    expect(plain).not.toContain(unfinishedText);
    expect(plain.includes("\n")).toBe(false);
  });
});

describe("what Home says of the efficiency of work not yet due", () => {
  const ready = efficiencyReadyFixture();
  const idle: EfficiencyBuild = { kind: "idle" };
  const pair = (efficiency: IndicatorEfficiency, build: EfficiencyBuild): [IndicatorEfficiency, EfficiencyBuild] => [efficiency, build];
  const states = {
    ready: pair(ready, idle),
    building: pair({ kind: "not-ready", why: "absent", detail: "no table has been built for the model in use" }, { kind: "running" }),
    absent: pair({ kind: "not-ready", why: "absent", detail: "no table has been built for the model in use" }, idle),
    stale: pair({ kind: "not-ready", why: "stale", detail: "the model changed since the last estimate" }, idle),
    unreadable: pair({ kind: "not-ready", why: "unreadable", detail: "the table cannot be read: damaged" }, idle),
    unsupported: pair({ kind: "not-ready", why: "unsupported", detail: "the efficiency table is built only for a recall threshold from 0.30 to 0.97" }, idle),
    unreferenced: pair({ kind: "unreferenced", grid_states: 134, over: { kind: "collection" }, detail: "it comes to -0.100 card-days a minute" }, idle),
    failed: pair({ kind: "not-ready", why: "stale", detail: "the model changed since the last estimate" }, { kind: "failed" }),
    grid: pair({ ...ready, over: { kind: "model-grid", collection_cards: 12, collection_min: 50 } }, idle),
  };

  it("reads differently in each state, and the estimate's every band and the cards left out are shown, marked as the model's estimate", () => {
    const texts = Object.values(states).map(([efficiency, build]) => indicatorEfficiencyLines(efficiency, build, 2).join("\n"));
    expect(new Set(texts).size).toBe(texts.length);
    const lines = indicatorEfficiencyLines(ready, idle, 2);
    for (const band of [ready.good, ready.fair, ready.low, ready.guessable]) {
      expect(
        lines.some(
          (line) => line.includes(`${(100 * band.cutoff).toFixed(0)}%`) && line.includes(cardsText(band.cards)) && line.includes(INDICATOR_ESTIMATE_MARK),
        ),
      ).toBe(true);
    }
  });

  it("says when an answer is common in its deck as the core sends it", () => {
    const leftOut = (efficiency: typeof ready) =>
      indicatorEfficiencyLines(efficiency, idle, 2).filter(
        (line) =>
          !indicatorEfficiencyLines({ ...efficiency, guessable_common: { share_cards: 7, share_of: 8, deck_answered_min: 99 } }, idle, 2).includes(line),
      );
    const line = leftOut(ready);
    expect(line).toHaveLength(1);
    for (const figure of [ready.guessable_common.share_cards, ready.guessable_common.share_of, ready.guessable_common.deck_answered_min]) {
      expect(line[0]).toContain(String(figure));
    }
  });

  it("shows estimating while a build runs or is about to, never for a threshold no table supports, and reads the status again soon meanwhile", () => {
    const estimating = Object.entries(states)
      .filter(([, [efficiency, build]]) => indicatorEstimating(efficiency, build))
      .map(([name]) => name);
    expect(estimating).toEqual(["building", "absent", "stale", "unreadable"]);
    const now = 1_000;
    const status = (efficiency: IndicatorEfficiency, build: EfficiencyBuild) =>
      statusFixture({ efficiency_build: build, outlook: { ...nothingOutlook(), indicator: indicatorFixture({ efficiency }) } });
    expect(homeBuildWakeAtMs(status(...states.building), now)).toBe(now + HOME_BUILD_POLL_MS);
    expect(homeBuildWakeAtMs(status(...states.ready), now)).toBeUndefined();
    expect(homeBuildWakeAtMs(status(...states.failed), now)).toBeUndefined();
    expect(homeBuildWakeAtMs(status(...states.unsupported), now)).toBeUndefined();
  });

  it("states the estimate's weaknesses in words, quoting no figures", () => {
    expect(INDICATOR_NOTE.length).toBeGreaterThan(0);
    expect(INDICATOR_NOTE).not.toMatch(/\d/);
  });

  it("offers New card whenever one can be asked for, unless Start would put one up itself", () => {
    const nothing = nothingOutlook();
    const ready = (readyCards: number, onOffer: number, newAvailable: number) =>
      homeNewCardOffered({
        ...nothing,
        kind: "ready",
        ready: readyCards,
        new_available: newAvailable,
        indicator: indicatorFixture({ on_offer_cards: onOffer }),
      });
    expect(ready(3, 5, 2), "cards ready come first").toBe(true);
    expect(ready(0, 2, 2), "Start puts up a new card").toBe(false);
    expect(ready(0, 0, 2), "only cards not yet due are on offer, the new ones held back").toBe(true);
    expect(ready(3, 3, 0), "no new card to ask for").toBe(false);
    expect(homeNewCardOffered({ ...nothing, new_available: 2, indicator: indicatorFixture({ on_offer_cards: 0, not_due_cards: 0 }) })).toBe(true);
    expect(homeNewCardOffered({ ...nothing, new_available: 0 })).toBe(false);
  });
});

describe("fitting the model", () => {
  const running = modelFitFixture({ run: { kind: "running", request: "asked", seeds_done: 7, seeds_total: 40 } });
  const starting = modelFitFixture({ run: { kind: "running", request: "automatic" } });
  const failed = modelFitFixture({ run: { kind: "failed", message: "test-failure" } });
  const done = (outcome: "adopted" | "kept-margin" | "kept-kind-guard") => modelFitFixture({ run: { kind: "done", outcome, time_ms: 0 } });
  const tooLittle = modelFitFixture({ due: { kind: "too-little", detail: "test-detail" }, since: undefined });

  it("says nothing of a fit when none has run, and something different for each state of one", () => {
    expect(modelFitRunText(modelFitFixture(), 0)).toBeUndefined();
    const texts = [running, starting, failed, done("adopted"), done("kept-margin"), done("kept-kind-guard")].map((fit) => modelFitRunText(fit, 0));
    for (const text of texts) {
      expect(text?.length ?? 0).toBeGreaterThan(0);
    }
    expect(new Set(texts).size).toBe(texts.length);
    expect(modelFitRunText(running, 0)).toContain("7");
    expect(modelFitRunText(running, 0)).toContain("40");
    expect(modelFitRunText(failed, 0)).toContain("test-failure");
  });

  it("does not call an adopted fit in use when another model held from another device is", () => {
    const notInUse = modelFitFixture({
      run: { kind: "done", outcome: "adopted", time_ms: 0, in_use_instead: { event_id: "test-model-in-use", time_ms: 3_600_000 } },
    });
    const text = modelFitRunText(notInUse, 0);
    expect(text?.length ?? 0).toBeGreaterThan(0);
    expect(text).not.toBe(modelFitRunText(done("adopted"), 0));
    expect(text).not.toContain("Adopted");
  });

  it("offers the button except while a fit runs or when one could not train", () => {
    expect(modelFitOffered(modelFitFixture())).toBe(true);
    expect(modelFitOffered(done("adopted"))).toBe(true);
    expect(modelFitOffered(failed)).toBe(true);
    expect(modelFitOffered(running)).toBe(false);
    expect(modelFitOffered(starting)).toBe(false);
    expect(modelFitOffered(tooLittle)).toBe(false);
  });

  it("says when the model was last fitted and how many reviews ago, and reads each due state differently", () => {
    const fitted = { ...MODEL, event_id: "e-fit" };
    const dues = (["first", "reviews", "imported", "not-due", "off"] as const).map((kind) =>
      modelFitLines(modelFitFixture({ due: { kind } }), fitted, 0).join(" "),
    );
    dues.push(modelFitLines(tooLittle, undefined, 0).join(" "));
    expect(new Set(dues).size).toBe(dues.length);
    expect(modelFitLines(modelFitFixture(), fitted, 0)[0]).toContain("120");
    expect(modelFitLines(tooLittle, undefined, 0).join(" ")).toContain("test-detail");
    // Loaded, a fit, or an attempt that kept a model of another time: three readings.
    const loaded = modelFitLines(modelFitFixture({ since: { event_id: "m", time_ms: 0, fit: false } }), MODEL, 0)[0];
    const last = modelFitLines(modelFitFixture(), fitted, 0)[0];
    const kept = modelFitLines(modelFitFixture(), { ...MODEL, event_id: "e-older" }, 0)[0];
    expect(new Set([loaded, last, kept]).size).toBe(3);
    // Due with a loaded model, or after a fit attempt: told apart; after a failure, the due line changes too.
    const dueLoaded = modelFitLines(modelFitFixture({ due: { kind: "reviews" }, since: { event_id: "m", time_ms: 0, fit: false } }), MODEL, 0)[1];
    const dueFitted = modelFitLines(modelFitFixture({ due: { kind: "reviews" } }), fitted, 0)[1];
    expect(dueLoaded).not.toBe(dueFitted);
    expect(modelFitLines(modelFitFixture({ due: { kind: "first" }, run: failed.run }), undefined, 0).join(" ")).not.toBe(
      modelFitLines(modelFitFixture({ due: { kind: "first" } }), undefined, 0).join(" "),
    );
    expect(modelFitLines(modelFitFixture({ rows_changed_since: 3 }), fitted, 0).length).toBe(modelFitLines(modelFitFixture(), fitted, 0).length + 1);
  });

  it("with no model, says it is being fitted only while it is, and otherwise why not", () => {
    const first = modelFitFixture({ due: { kind: "first" }, since: undefined });
    expect(modelNoneText({ ...first, run: running.run })).toBe(modelNoneText({ ...first, run: starting.run }));
    const others = [
      modelNoneText(first),
      modelNoneText({ ...first, run: running.run }),
      modelNoneText({ ...first, run: failed.run }),
      modelNoneText(tooLittle),
    ];
    expect(new Set(others).size).toBe(others.length);
    expect(modelNoneText(tooLittle)).toContain("test-detail");
  });

  it("reads the status again soon only while a fit runs", () => {
    expect(homeFitWakeAtMs(statusFixture({ model_fit: running }), 1_000)).toBe(1_000 + HOME_BUILD_POLL_MS);
    expect(homeFitWakeAtMs(statusFixture({ model_fit: done("adopted") }), 1_000)).toBeUndefined();
    expect(homeFitWakeAtMs(statusFixture(), 1_000)).toBeUndefined();
  });
});

describe("the refit setting", () => {
  it("takes the refit setting as a whole number of reviews", () => {
    const texts = settingsTexts(SETTINGS);
    expect(texts.refit_after_reviews).toBe("500");
    expect(settingsParse({ ...texts, refit_after_reviews: "0" }, SETTINGS)).toEqual({ kind: "changed", request: { refit_after_reviews: 0 } });
    expect(settingsParse({ ...texts, refit_after_reviews: "250" }, SETTINGS)).toEqual({ kind: "changed", request: { refit_after_reviews: 250 } });
    expect(settingsParse({ ...texts, refit_after_reviews: "2.5" }, SETTINGS).kind).toBe("invalid");
  });
});

const NOW_MS = 1_800_000_000_000;

describe("why the indicator's level is what it is", () => {
  it("reads as the cases shared with the command-line tool say", () => {
    const kinds = new Set<string>();
    for (const { name, reason, text } of reasonCases()) {
      kinds.add(reason.kind);
      const atMs = "new" in reason && reason.new.kind === "target-used" ? reason.new.admits_at_ms : undefined;
      const expected = atMs === undefined ? text : text.replace("{time}", timeLocalText(atMs, NOW_MS));
      expect(indicatorReasonText(reason, NOW_MS), name).toBe(expected);
    }
    expect(kinds.size).toBe(6);
  });

  it("says when new cards come again in Home's own time format", () => {
    const at = NOW_MS + 3_600_000;
    const reason = indicatorReasonFixtureBelowGood({ kind: "target-used", admits_at_ms: at });
    expect(indicatorReasonText(reason, NOW_MS)).toContain(timeLocalText(at, NOW_MS));
  });

  it("fails loudly on a good time reached through neither due work nor new cards", () => {
    const neither: IndicatorReason = {
      kind: "good-time",
      minimum: "setting",
      minimum_minutes: 2,
      urgent_judged: true,
      urgent_minutes: 0,
      urgent_minutes_min: 1,
      due_minutes: 0,
      maximum_minutes: 30,
    };
    expect(() => indicatorReasonText(neither, NOW_MS)).toThrow();
  });

  it("says why new cards are held back once on Home: in the reason, with only the way to ask for one on the intake's line", () => {
    const held = { ...statusFixture().outlook };
    if (held.kind === "unavailable") {
      throw new Error("the fixture's outlook is available");
    }
    const intake = { ...held.intake, admitted: false, new_fit: 0, admits_at_ms: NOW_MS + 3_600_000 };
    const below = {
      ...held,
      intake,
      new_available: 3,
      indicator: {
        ...held.indicator,
        level: "below-good" as const,
        reason: indicatorReasonFixtureBelowGood({ kind: "target-used", admits_at_ms: NOW_MS + 3_600_000 }),
      },
    };
    const reasonText = indicatorReasonText(below.indicator.reason, NOW_MS);
    const line = homeIntakeText(below, NOW_MS);
    expect(line).toBeDefined();
    expect(intakeText(intake, 3, NOW_MS)).toContain(timeLocalText(NOW_MS + 3_600_000, NOW_MS));
    expect(line).not.toContain(timeLocalText(NOW_MS + 3_600_000, NOW_MS));
    expect(reasonText).toContain(timeLocalText(NOW_MS + 3_600_000, NOW_MS));
    // With a good time the reason says nothing of new cards, and the intake's line says it all.
    const good = { ...below, indicator: { ...below.indicator, level: "good-time" as const, reason: reasonGoodTimeFixture("setting") } };
    expect(homeIntakeText(good, NOW_MS)).toBe(intakeText(intake, 3, NOW_MS));
  });
});

describe("Home's Sync block", () => {
  const NOW = 1_800_000_000_000;
  const counts = { sent: 3, received: 12, files_up: 0, files_down: 2 };

  it("says nothing of a server when sync is not set up, and names the server and user when it is", () => {
    expect(syncSetUpText(syncStateNone())).toBeUndefined();
    const text = syncSetUpText(syncStateFixture());
    expect(text).toContain("https://sync.example.org");
    expect(text).toContain("owner");
    const unusable = syncSetUpText(syncStateFixture({ config: { kind: "unusable", message: "test-unusable" } }));
    expect(unusable).toContain("test-unusable");
  });

  it("says why sync is off, differently for each reason, and nothing when it is on", () => {
    expect(syncOffText(syncStateFixture())).toBeUndefined();
    const texts = (["development-build", "selfdrive-script", "selfdrive-store-set-up"] as const).map((off) => syncOffText(syncStateFixture({ off })));
    for (const text of texts) {
      expect(text).toBeTruthy();
    }
    expect(new Set(texts).size).toBe(texts.length);
  });

  it("sends what the setup form holds, and clears the password and the code from it", () => {
    const taken = syncSetupTake({ serverUrl: " https://sync.example.org ", user: "owner ", password: " test password ", setupCode: "" });
    expect(taken.request).toEqual({ server_url: "https://sync.example.org", user: "owner", password: " test password " });
    expect(taken.fields.password).toBe("");
    expect(taken.fields.serverUrl).toBe(" https://sync.example.org ");
    const withCode = syncSetupTake({ serverUrl: "https://sync.example.org", user: "owner", password: "test password", setupCode: " test-code " });
    expect(withCode.request.setup_code).toBe("test-code");
    expect(withCode.fields.setupCode).toBe("");
    expect(withCode.fields.password).toBe("");
  });

  it("gives the password again for the server and user set up, and only when set up", () => {
    const taken = syncPasswordAgainTake(syncStateFixture({ password_needed: true }), "test password", " ");
    expect(taken?.request).toEqual({ server_url: "https://sync.example.org", user: "owner", password: "test password" });
    expect(taken?.password).toBe("");
    // After a reset, the device that sets the account up again gives the new code too.
    const withCode = syncPasswordAgainTake(syncStateFixture({ password_needed: true }), "test password", " test-code ");
    expect(withCode?.request.setup_code).toBe("test-code");
    expect(withCode?.setupCode).toBe("");
    expect(syncPasswordAgainTake(syncStateNone(), "test password", "")).toBeUndefined();
  });

  it("changes the password only when it is typed the same twice, and clears both fields", () => {
    const refused = syncPasswordChangeTake({ password: "test password", repeat: "test passwore" });
    expect(refused.ok).toBe(false);
    if (!refused.ok) {
      expect(refused.message).toBeTruthy();
    }
    const taken = syncPasswordChangeTake({ password: "test password", repeat: "test password" });
    expect(taken).toEqual({ ok: true, request: { new_password: "test password" }, fields: { password: "", repeat: "" } });
  });

  it("says how each step on the account stands or ended, differently for each, with a failure's own words", () => {
    const accounts: SyncAccount[] = [
      { kind: "joining" },
      { kind: "joined", joined: "set-up" },
      { kind: "joined", joined: "signed-in" },
      { kind: "joined", joined: "signed-in-code-refused" },
      { kind: "join-failed", message: "test-join", bug: false },
      { kind: "join-failed", message: "test-join", bug: true },
      { kind: "password-changing" },
      { kind: "password-changed" },
      { kind: "password-change-failed", message: "test-change", bug: false },
    ];
    const texts = accounts.map((account) => syncAccountText(syncStateFixture({ account })));
    for (const text of texts) {
      expect(text).toBeTruthy();
    }
    expect(new Set(texts).size).toBe(texts.length);
    expect(texts[4]).toContain("test-join");
    expect(texts[8]).toContain("test-change");
    expect(syncAccountText(syncStateFixture())).toBeUndefined();
  });

  it("asks for the password again only while the server no longer takes this device", () => {
    expect(syncPasswordNeededText(syncStateFixture())).toBeUndefined();
    expect(syncPasswordNeededText(syncStateFixture({ password_needed: true }))).toBeTruthy();
    // How an earlier step succeeded no longer stands; how one failed does.
    expect(syncAccountText(syncStateFixture({ password_needed: true, account: { kind: "joined", joined: "set-up" } }))).toBeUndefined();
    expect(syncAccountText(syncStateFixture({ password_needed: true, account: { kind: "password-changed" } }))).toBeUndefined();
    expect(syncAccountText(syncStateFixture({ password_needed: true, account: { kind: "join-failed", message: "test-join", bug: false } }))).toContain(
      "test-join",
    );
  });

  it("ends a failure's own words as a sentence before what follows", () => {
    const failed = syncLastText(
      syncStateFixture({ last: { kind: "failed", time_ms: NOW, message: "test-failure (os error 111)" }, finished_ms: NOW - 1 }),
      NOW,
    );
    expect(failed).toContain("test-failure (os error 111). ");
  });

  it("reads differently for each way a round stands or ended", () => {
    const states: SyncState[] = [
      syncStateFixture({ round: "exchanging", round_since_ms: NOW }),
      syncStateFixture({ pushing: true }),
      syncStateFixture({ last: { kind: "finished", time_ms: NOW, counts } }),
      syncStateFixture({ last: { kind: "finished", time_ms: NOW, counts }, round: "media" }),
      syncStateFixture({ last: { kind: "interrupted", time_ms: NOW, counts } }),
      syncStateFixture({ last: { kind: "failed", time_ms: NOW, message: "test-failure" } }),
      syncStateFixture({ last: { kind: "failed", time_ms: NOW, message: "test-failure" }, finished_ms: NOW - 3_600_000 }),
      syncStateFixture({
        last: { kind: "failed", time_ms: NOW, message: "test-failure", import_stopped: { event_id: "e-import", file_kind: "snapshot", name: "a".repeat(64) } },
      }),
    ];
    const texts = states.map((state) => syncLastText(state, NOW));
    for (const text of texts) {
      expect(text).toBeTruthy();
    }
    expect(new Set(texts).size).toBe(texts.length);
    expect(syncLastText(syncStateFixture(), NOW)).toBeUndefined();
    expect(texts[5]).toContain("test-failure");
  });

  it("says a sending under way after a round too, beside how the round ended", () => {
    for (const last of [
      { kind: "finished", time_ms: NOW, counts },
      { kind: "failed", time_ms: NOW, message: "test-failure" },
    ] as const) {
      const without = syncLastText(syncStateFixture({ last }), NOW) ?? "";
      const sending = syncLastText(syncStateFixture({ last, pushing: true }), NOW) ?? "";
      expect(sending.startsWith(without)).toBe(true);
      expect(sending.length).toBeGreaterThan(without.length);
      expect(sending.endsWith(syncLastText(syncStateFixture({ pushing: true }), NOW) ?? "(none)")).toBe(true);
    }
  });

  it("follows a round or a sending only while one runs", () => {
    expect(syncRunning(syncStateFixture())).toBe(false);
    expect(syncRunning(syncStateFixture({ round: "media" }))).toBe(true);
    expect(syncRunning(syncStateFixture({ pushing: true }))).toBe(true);
    // A step on the account is followed too, while it runs, and its form waits for it.
    for (const account of [{ kind: "joining" }, { kind: "password-changing" }] as const) {
      expect(syncRunning(syncStateNone())).toBe(false);
      expect(syncRunning(syncStateFixture({ config: { kind: "none" }, account }))).toBe(true);
      expect(syncAccountBusy(syncStateFixture({ account }))).toBe(true);
    }
    expect(syncAccountBusy(syncStateFixture({ account: { kind: "password-changed" } }))).toBe(false);
    expect(syncRunning(syncStateFixture({ account: { kind: "joined", joined: "signed-in" } }))).toBe(false);
  });

  it("gives each warning a line of its own, distinct from every other", () => {
    const file = { file_kind: "media" as const, name: "b".repeat(64) };
    const warnings: SyncWarning[] = [
      { kind: "clock-skew", local_ms: NOW, server_ms: NOW + 600_000 },
      { kind: "file-too-large", ...file, bytes: 300_000_000 },
      { kind: "file-damaged", ...file, detail: "test-damaged" },
      { kind: "file-refused", ...file, detail: "test-refused" },
      { kind: "file-lacking", ...file },
      { kind: "media-absent", count: 2 },
      { kind: "media-damaged", count: 1 },
      { kind: "media-failed", message: "test-media" },
      { kind: "media-unserved", message: "test-unserved" },
      { kind: "records-unreadable", count: 2 },
      { kind: "records-newer", count: 1 },
      { kind: "deck-import-stale", message: "deck import d was merged into an older collection" },
    ];
    const lines = syncWarningLines(syncStateFixture({ warnings }), NOW);
    expect(lines).toHaveLength(warnings.length);
    expect(new Set(lines).size).toBe(lines.length);
    expect(syncWarningLines(syncStateFixture(), NOW)).toEqual([]);
    // Each of the others adds one line more, of its own.
    const others = [
      syncStateFixture({ config: { kind: "set-up", server_url: "http://192.0.2.1", user: "owner", unencrypted: true } }),
      syncStateFixture({ push_failed: { time_ms: NOW, message: "test-push" } }),
      syncStateFixture({ events_unknown: 3 }),
      syncStateFixture({ media: { here: 2, wanted: 3 } }),
    ];
    const otherLines = others.map((state) => syncWarningLines(state, NOW));
    for (const other of otherLines) {
      expect(other).toHaveLength(1);
      expect(lines).not.toContain(other[0]);
    }
    expect(new Set(otherLines.map((other) => other[0])).size).toBe(others.length);
    // All media here: nothing to say.
    expect(syncWarningLines(syncStateFixture({ media: { here: 3, wanted: 3 } }), NOW)).toEqual([]);
  });
});
