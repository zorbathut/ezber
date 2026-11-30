import { describe, expect, it } from "vitest";
import { type AppDeps, appModelCreate } from "./app-model.svelte";
import { deckImportPhase, deckImportPreviewShown, deckImportRunRequest } from "./deck-import";
import type { CommandName, Commands, DeckImportPreview, ReviewNext, Status, SyncState } from "./generated/ipc";
import { importPathShown } from "./home-model";
import { ErrorCommand } from "./ipc";
import { reviewStateIndicator } from "./review-screen";
import { settingsFormTexts, settingsFormUnsaved } from "./settings-form";
import { browseCardFixture, browseFoundFixture, browseRowFixture } from "./test-support/browse";
import { deckImportPlanFixture, importSummaryFixture } from "./test-support/deck-import";
import { indicatorReviewingFixture } from "./test-support/indicator";
import { settingsFixture, statusFixture } from "./test-support/status";
import { syncStateFixture, syncStateNone } from "./test-support/sync";

const MINUTE_MS = 60_000;
const START_MS = 1_800_000_000_000;

type Call = { readonly name: CommandName; readonly request: unknown };

/** The app on a fake core and a fake clock: the core answers `status` with whatever `statusSet` last gave, and timers fire only when the test moves the clock. With `backKey`, the platform has a back key, whose listener the scene holds while one is registered. */
function scene(status: Status = statusFixture(), backKey = false) {
  const calls: Call[] = [];
  let statusNow = status;
  let syncNow: SyncState = syncStateNone();
  let nowMs = START_MS;
  const timers: { atMs: number; fire: () => void; done: boolean }[] = [];
  const answers: Partial<Record<CommandName, () => unknown>> = {
    app_info: () => ({ version: "test", data_dir: "/data", debug: false, warnings: [] }),
    status: () => statusNow,
    review_next: () => nothingNow(),
    review_new: () => nothingNow(),
    sync_state: () => syncNow,
    sync_now: () => syncNow,
    sync_push: () => syncNow,
    sync_forget: () => syncNow,
    sync_setup: () => syncNow,
    sync_password_change: () => syncNow,
  };
  const deps: AppDeps = {
    run: async <K extends CommandName>(name: K, request: Commands[K]["request"]): Promise<Commands[K]["response"]> => {
      calls.push({ name, request });
      const answer = answers[name];
      if (answer === undefined) {
        throw new Error(`the fake core has no answer for ${name}`);
      }
      // The test's answers are written to the command's response type.
      return answer() as Commands[K]["response"];
    },
    soundsCreate: () => ({ play: () => undefined, stop: () => undefined }),
    now: () => nowMs,
    timerSet(delayMs, fire) {
      const timer = { atMs: nowMs + delayMs, fire, done: false };
      timers.push(timer);
      return () => {
        timer.done = true;
      };
    },
    away: () => false,
    eventTime: (timeStamp) => timeStamp,
  };
  let backListener: (() => void) | undefined;
  if (backKey) {
    deps.backButtonListen = (onBack) => {
      if (backListener !== undefined) {
        throw new Error("the back key is listened to twice");
      }
      backListener = onBack;
      return () => {
        backListener = undefined;
      };
    };
  }
  const app = appModelCreate(deps);
  /** Lets every pending promise settle. */
  const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
  return {
    app,
    calls,
    statuses: () => calls.filter((call) => call.name === "status").length,
    statusSet: (next: Status) => {
      statusNow = next;
    },
    syncSet: (next: SyncState) => {
      syncNow = next;
    },
    count: (name: CommandName) => calls.filter((call) => call.name === name).length,
    nowMs: () => nowMs,
    /** Answers `name` with `answer` from now on. */
    answer<K extends CommandName>(name: K, answer: () => unknown): void {
      answers[name] = answer;
    },
    /** The back key's listener while one is registered. */
    backListener: () => backListener,
    /** Moves the clock on by `ms`, firing each timer that comes due on the way, in order. */
    async advance(ms: number): Promise<void> {
      const targetMs = nowMs + ms;
      for (;;) {
        const next = timers.filter((timer) => !timer.done && timer.atMs <= targetMs).sort((a, b) => a.atMs - b.atMs)[0];
        if (next === undefined) {
          break;
        }
        next.done = true;
        nowMs = Math.max(nowMs, next.atMs);
        next.fire();
        await settle();
      }
      nowMs = targetMs;
    },
    settle,
  };
}

/** The review step's answer when nothing can be shown. */
function nothingNow(): ReviewNext {
  return {
    kind: "nothing",
    new_available: 0,
    lapse_returns_pending: 0,
    learners: { on_offer: 0, waiting: 0 },
    intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
    indicator: indicatorReviewingFixture({ level: "below-good" }),
  };
}

/** A status with cards ready, and a returning card due at `returningAtMs` if given. */
function statusReady(returningAtMs?: number): Status {
  const base = statusFixture();
  if (base.outlook.kind !== "nothing") {
    throw new Error("the fixture's outlook is nothing due");
  }
  return {
    ...base,
    outlook: {
      ...base.outlook,
      kind: "ready",
      ready: 3,
      returning_next_at_ms: returningAtMs,
    },
  };
}

describe("Home's status", () => {
  it("is read again every two minutes while Home is showing", async () => {
    const s = scene(statusReady());
    await s.app.start();
    expect(s.statuses()).toBe(1);
    await s.advance(MINUTE_MS);
    expect(s.statuses()).toBe(1);
    await s.advance(MINUTE_MS + 1_000);
    expect(s.statuses()).toBe(2);
    await s.advance(2 * MINUTE_MS + 1_000);
    expect(s.statuses()).toBe(3);
  });

  it("is read again when the next returning card comes, if that is sooner", async () => {
    const s = scene(statusReady(START_MS + 20_000));
    await s.app.start();
    await s.advance(21_000);
    expect(s.statuses()).toBe(2);
  });

  it("is read again whenever the window comes back, whatever the timers say", async () => {
    const s = scene(statusReady());
    await s.app.start();
    s.app.focusChanged(true, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(1);
    s.app.focusChanged(false, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(2);
  });

  it("is not read while the review screen is up", async () => {
    const s = scene(statusReady());
    await s.app.start();
    await s.app.reviewStart(false);
    expect(s.app.model.screen).toBe("review");
    await s.advance(10 * MINUTE_MS);
    s.app.focusChanged(false, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(1);
  });
});

describe("the indicator's readings", () => {
  /** The reading Home shows. */
  const homeIndicator = (status: Status | undefined) => (status === undefined || status.outlook.kind === "unavailable" ? undefined : status.outlook.indicator);

  it("are the review screen's own while it is up, and Home's from a status read afresh once the sitting ends", async () => {
    const s = scene(statusReady());
    await s.app.start();
    // The review screen shows what the review step sent: here nothing due, read while reviewing.
    await s.app.reviewStart(false);
    const review = s.app.model.review;
    const reviewing = review === undefined ? undefined : reviewStateIndicator(review.state);
    expect(reviewing?.minimum).toBe("zero");
    // Meanwhile the core's reading to start has changed; Home, back, shows it, not the review screen's nor its own from before.
    const before = homeIndicator(s.app.model.status);
    const after = statusReady();
    if (after.outlook.kind === "unavailable") {
      throw new Error("the fixture has an outlook");
    }
    after.outlook.indicator = { ...after.outlook.indicator, level: "stop", memory_saving_minutes: 0.3 };
    s.statusSet(after);
    await s.app.reviewController()?.act({ kind: "back" }, s.nowMs());
    await s.settle();
    expect(s.app.model.screen).toBe("home");
    const home = homeIndicator(s.app.model.status);
    expect(home).toEqual(after.outlook.indicator);
    expect(home?.minimum).toBe("setting");
    expect(home).not.toEqual(before);
    expect(home).not.toEqual(reviewing);
  });
});

describe("the back key", () => {
  it("is listened to only while the review screen is up, and goes back from it as the Back button does", async () => {
    const s = scene(statusReady(), true);
    await s.app.start();
    expect(s.backListener()).toBeUndefined();
    await s.app.reviewStart(false);
    expect(s.app.model.screen).toBe("review");
    const press = s.backListener();
    expect(press).toBeDefined();
    press?.();
    await s.settle();
    expect(s.app.model.screen).toBe("home");
    expect(s.backListener()).toBeUndefined();
    // Home leaves the key to the platform; another sitting listens again.
    await s.app.reviewStart(false);
    expect(s.backListener()).toBeDefined();
  });

  it("does nothing while Back is disabled, as while a step is running", async () => {
    const s = scene(statusReady(), true);
    await s.app.start();
    s.answer("review_next", () => ({ ...nothingNow(), new_available: 1 }));
    await s.app.reviewStart(false);
    let arrive: (next: ReviewNext) => void = () => undefined;
    s.answer("review_new", () => new Promise<ReviewNext>((resolve) => (arrive = resolve)));
    const asking = s.app.reviewController()?.act({ kind: "new" }, s.nowMs());
    await s.settle();
    expect(s.app.model.review?.busy).toBe(true);
    s.backListener()?.();
    await s.settle();
    expect(s.app.model.screen).toBe("review");
    arrive(nothingNow());
    await asking;
    await s.settle();
    // Dropped, not put off until the step ended.
    expect(s.app.model.screen).toBe("review");
    s.backListener()?.();
    await s.settle();
    expect(s.app.model.screen).toBe("home");
  });
});

describe("the Browse screen", () => {
  it("opens from Home only, lists every card, and goes back card, listing, Home on the back key, reading the status again", async () => {
    const s = scene(statusReady(), true);
    s.answer("browse_search", () => browseFoundFixture([browseRowFixture()]));
    s.answer("browse_card", () => browseCardFixture());
    await s.app.start();
    const statuses = s.statuses();
    await s.app.browseOpen();
    expect(s.app.model.screen).toBe("browse");
    expect(s.app.model.browse?.list.kind).toBe("ready");
    expect(s.backListener()).toBeDefined();
    await s.app.browseController()?.choose("anki:1");
    expect(s.app.model.browse?.detail?.kind).toBe("ready");
    s.backListener()?.();
    expect(s.app.model.screen).toBe("browse");
    expect(s.app.model.browse?.detail).toBeUndefined();
    s.backListener()?.();
    await s.settle();
    expect(s.app.model.screen).toBe("home");
    expect(s.app.model.browse).toBeUndefined();
    expect(s.backListener()).toBeUndefined();
    expect(s.statuses()).toBe(statuses + 1);
    expect(s.count("sync_now")).toBe(1);
  });

  it("does not open over the review screen", async () => {
    const s = scene(statusReady());
    s.answer("browse_search", () => browseFoundFixture([]));
    await s.app.start();
    await s.app.reviewStart(false);
    expect(s.app.model.screen).toBe("review");
    await s.app.browseOpen();
    expect(s.app.model.screen).toBe("review");
    expect(s.count("browse_search")).toBe(0);
  });
});

describe("syncing", () => {
  it("is read at start, and a round is asked for each time Home is shown again, not at start (the app makes that round itself)", async () => {
    const s = scene(statusReady());
    await s.app.start();
    expect(s.count("sync_state")).toBe(1);
    expect(s.count("sync_now")).toBe(0);
    await s.app.reviewStart(false);
    await s.app.reviewController()?.act({ kind: "back" }, s.nowMs());
    await s.settle();
    expect(s.app.model.screen).toBe("home");
    expect(s.count("sync_now")).toBe(1);
  });

  it("sends as the page goes hidden, wherever it is, and asks for a round as it comes back on Home only", async () => {
    const s = scene(statusReady());
    await s.app.start();
    s.app.visibilityChanged(true);
    await s.settle();
    expect(s.count("sync_push")).toBe(1);
    s.app.visibilityChanged(false);
    await s.settle();
    expect(s.count("sync_now")).toBe(1);
    await s.app.reviewStart(false);
    s.app.visibilityChanged(true);
    s.app.visibilityChanged(false);
    await s.settle();
    expect(s.count("sync_push")).toBe(2);
    expect(s.count("sync_now")).toBe(1);
  });

  it("is followed while a round runs on Home, and Home's status is read again once the round has taken events in", async () => {
    const s = scene(statusReady());
    s.syncSet(syncStateFixture({ round: "exchanging", generation: 4 }));
    await s.app.start();
    expect(s.statuses()).toBe(1);
    await s.advance(2_000);
    expect(s.count("sync_state")).toBe(2);
    expect(s.statuses()).toBe(1);
    s.syncSet(
      syncStateFixture({
        round: "media",
        generation: 5,
        last: { kind: "finished", time_ms: START_MS, counts: { sent: 0, received: 3, files_up: 0, files_down: 0 } },
      }),
    );
    await s.advance(2_000);
    expect(s.statuses()).toBe(2);
    s.syncSet(syncStateFixture({ generation: 6 }));
    await s.advance(2_000);
    expect(s.statuses()).toBe(3);
    // Nothing runs: no more reading.
    await s.advance(10_000);
    expect(s.count("sync_state")).toBe(4);
  });

  it("neither follows a round nor reads the status while the review screen is up", async () => {
    const s = scene(statusReady());
    s.syncSet(syncStateFixture({ round: "exchanging", generation: 1 }));
    await s.app.start();
    await s.app.reviewStart(false);
    s.syncSet(syncStateFixture({ generation: 2 }));
    s.app.visibilityChanged(true);
    await s.advance(10_000);
    expect(s.count("sync_state")).toBe(1);
    expect(s.statuses()).toBe(1);
  });

  it("keeps the passwords and the code typed out of the app's state", async () => {
    const s = scene(statusReady());
    await s.app.start();
    s.syncSet(syncStateFixture());
    await s.app.syncSetup({ server_url: "https://sync.example.org", user: "owner", password: "test-secret-password", setup_code: "test-secret-code" });
    await s.app.syncPasswordChange({ new_password: "test-secret-new-password" });
    expect(s.app.model.sync?.config.kind).toBe("set-up");
    for (const secret of ["test-secret-password", "test-secret-code", "test-secret-new-password"]) {
      expect(JSON.stringify(s.app.model)).not.toContain(secret);
    }
  });

  it("follows a join on Home until it ends", async () => {
    const s = scene(statusReady());
    await s.app.start();
    s.syncSet(syncStateFixture({ config: { kind: "none" }, account: { kind: "joining" } }));
    await s.app.syncSetup({ server_url: "https://sync.example.org", user: "owner", password: "test-password" });
    const read = s.count("sync_state");
    await s.advance(2_000);
    expect(s.count("sync_state")).toBe(read + 1);
    s.syncSet(syncStateFixture({ account: { kind: "joined", joined: "signed-in" } }));
    await s.advance(2_000);
    expect(s.app.model.sync?.account?.kind).toBe("joined");
    // Nothing runs: no more reading.
    await s.advance(10_000);
    expect(s.count("sync_state")).toBe(read + 2);
  });
});

/** A promise the test settles when it chooses. */
function deferred<T>() {
  let resolve: (value: T) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  const promise = new Promise<T>((settleWith, failWith) => {
    resolve = settleWith;
    reject = failWith;
  });
  return { promise, resolve, reject };
}

const PACKAGE = "/home/u/deck.apkg";

function previewOf(path: string, removeMissing: boolean): DeckImportPreview {
  return {
    kind: "changes",
    plan: deckImportPlanFixture({ package_path: path, remove_missing: removeMissing, cards_missing: [{ card_id: "anki:6", question: "ev" }] }),
  };
}

describe("Home's deck import", () => {
  it("previews, shows the plan, and imports exactly what was previewed", async () => {
    const s = scene();
    await s.app.start();
    expect(deckImportPhase(s.app.model.deckImport)).toBe("idle");
    s.app.deckImportPathSet(PACKAGE);
    const pending = deferred<DeckImportPreview>();
    s.answer("deck_import_preview", () => pending.promise);
    const previewing = s.app.deckImportPreview();
    expect(deckImportPhase(s.app.model.deckImport)).toBe("previewing");
    expect(deckImportRunRequest(s.app.model.deckImport)).toBeUndefined();
    pending.resolve(previewOf(PACKAGE, false));
    await previewing;
    expect(deckImportPhase(s.app.model.deckImport)).toBe("previewed");
    const preview = previewOf(PACKAGE, false);
    s.answer("deck_import_run", () => ({ kind: "imported", summary: importSummaryFixture(), plan: preview.plan, warnings: [] }));
    const statusesBefore = s.statuses();
    await s.app.deckImportRun();
    expect(s.calls.filter((call) => call.name === "deck_import_run").map((call) => call.request)).toEqual([
      { package_path: PACKAGE, remove_missing: false, package_sha256: preview.plan.package_sha256, base_import_event_id: preview.plan.base_import_event_id },
    ]);
    expect(deckImportPhase(s.app.model.deckImport)).toBe("done");
    expect(s.statuses()).toBe(statusesBefore + 1);
  });

  it("goes stale when the path is edited, and ticking the box previews again with it", async () => {
    const s = scene();
    await s.app.start();
    s.app.deckImportPathSet(PACKAGE);
    s.answer("deck_import_preview", () => previewOf(PACKAGE, false));
    await s.app.deckImportPreview();
    s.app.deckImportPathSet("/home/u/other.apkg");
    expect(deckImportPhase(s.app.model.deckImport)).toBe("stale");
    // Import pressed anyway (a click under lag): nothing is run.
    await s.app.deckImportRun();
    expect(s.count("deck_import_run")).toBe(0);
    s.app.deckImportPathSet(PACKAGE);
    expect(deckImportPhase(s.app.model.deckImport)).toBe("previewed");
    const pending = deferred<DeckImportPreview>();
    s.answer("deck_import_preview", () => pending.promise);
    const ticked = s.app.deckImportRemoveSet(true);
    // No plan on screen meanwhile: the old one's sentences would stand beside the new choice.
    expect(deckImportPhase(s.app.model.deckImport)).toBe("previewing");
    expect(deckImportPreviewShown(s.app.model.deckImport)).toBeUndefined();
    expect(deckImportRunRequest(s.app.model.deckImport)).toBeUndefined();
    pending.resolve(previewOf(PACKAGE, true));
    await ticked;
    expect(s.calls.filter((call) => call.name === "deck_import_preview").at(-1)?.request).toEqual({ package_path: PACKAGE, remove_missing: true });
    expect(deckImportRunRequest(s.app.model.deckImport)?.remove_missing).toBe(true);
  });

  it("leaves a preview answered after the path was edited stale, with nothing to run", async () => {
    const s = scene();
    await s.app.start();
    s.app.deckImportPathSet(PACKAGE);
    const pending = deferred<DeckImportPreview>();
    s.answer("deck_import_preview", () => pending.promise);
    const previewing = s.app.deckImportPreview();
    s.app.deckImportPathSet("/home/u/other.apkg");
    pending.resolve(previewOf(PACKAGE, false));
    await previewing;
    expect(deckImportPhase(s.app.model.deckImport)).toBe("stale");
    expect(deckImportPreviewShown(s.app.model.deckImport)).toBeUndefined();
    expect(deckImportRunRequest(s.app.model.deckImport)).toBeUndefined();
  });

  it("turns the removal box off for another file, typed or browsed, and after a run", async () => {
    const s = scene();
    await s.app.start();
    s.app.deckImportPathSet(PACKAGE);
    s.answer("deck_import_preview", () => previewOf(PACKAGE, true));
    await s.app.deckImportRemoveSet(true);
    expect(s.app.model.deckImport.fields.removeMissing).toBe(true);
    // The same path again changes nothing.
    s.app.deckImportPathSet(PACKAGE);
    expect(s.app.model.deckImport.fields.removeMissing).toBe(true);
    s.app.deckImportPathSet("/home/u/b.apkg");
    expect(s.app.model.deckImport.fields).toEqual({ path: "/home/u/b.apkg", removeMissing: false });
    s.answer("deck_import_preview", () => previewOf("/home/u/b.apkg", false));
    await s.app.deckImportPreview();
    expect(s.calls.filter((call) => call.name === "deck_import_preview").at(-1)?.request).toEqual({ package_path: "/home/u/b.apkg", remove_missing: false });
    s.answer("deck_import_preview", () => previewOf("/home/u/b.apkg", true));
    await s.app.deckImportRemoveSet(true);
    s.answer("deck_package_choose", () => ({ kind: "chosen", path: PACKAGE }));
    await s.app.deckImportBrowse();
    expect(s.app.model.deckImport.fields).toEqual({ path: PACKAGE, removeMissing: false });
    s.answer("deck_import_preview", () => previewOf(PACKAGE, true));
    await s.app.deckImportRemoveSet(true);
    s.answer("deck_import_run", () => ({ kind: "imported", summary: importSummaryFixture(), plan: previewOf(PACKAGE, true).plan, warnings: [] }));
    await s.app.deckImportRun();
    expect(s.app.model.deckImport.fields).toEqual({ path: PACKAGE, removeMissing: false });
  });

  it("uses only the latest preview's answer", async () => {
    const s = scene();
    await s.app.start();
    s.app.deckImportPathSet(PACKAGE);
    const first = deferred<DeckImportPreview>();
    const second = deferred<DeckImportPreview>();
    const answers = [first, second];
    s.answer("deck_import_preview", () => answers.shift()?.promise);
    const one = s.app.deckImportPreview();
    const two = s.app.deckImportRemoveSet(true);
    second.resolve(previewOf(PACKAGE, true));
    await two;
    first.resolve(previewOf(PACKAGE, false));
    await one;
    expect(deckImportRunRequest(s.app.model.deckImport)?.remove_missing).toBe(true);
  });

  it("says a refused preview or run as the core words it, and nothing changes meanwhile", async () => {
    const s = scene();
    await s.app.start();
    s.app.deckImportPathSet(PACKAGE);
    const refusal = { kind: "user", code: "package-invalid", message: "the package is no deck package" } as const;
    s.answer("deck_import_preview", () => {
      throw new ErrorCommand("deck_import_preview", refusal);
    });
    await s.app.deckImportPreview();
    expect(deckImportPhase(s.app.model.deckImport)).toBe("refused");
    expect(s.app.model.deckImport.state).toEqual({ kind: "refused", message: refusal.message });
    expect(s.app.model.notices).toEqual([]);
    s.answer("deck_import_preview", () => previewOf(PACKAGE, false));
    await s.app.deckImportPreview();
    const changed = { kind: "user", code: "deck-import-preview-changed", message: "the collection or the file changed since the preview; look again" } as const;
    s.answer("deck_import_run", () => {
      throw new ErrorCommand("deck_import_run", changed);
    });
    await s.app.deckImportRun();
    expect(s.app.model.deckImport.state).toEqual({ kind: "refused", message: changed.message });
  });

  it("puts the file picked in the dialog in the path field, and a cancelled dialog changes nothing", async () => {
    const s = scene();
    await s.app.start();
    s.answer("deck_package_choose", () => ({ kind: "chosen", path: PACKAGE }));
    await s.app.deckImportBrowse();
    expect(s.app.model.deckImport.fields.path).toBe(PACKAGE);
    s.answer("deck_package_choose", () => ({ kind: "cancelled" }));
    await s.app.deckImportBrowse();
    expect(s.app.model.deckImport.fields.path).toBe(PACKAGE);
  });
});

describe("Home's Anki import over a deck import", () => {
  const COLLECTION = "/home/u/collection.anki2";
  const question = { kind: "over-deck-import", import_event_id: "e-deck", cards_dropped: 3, message: "the import in force is a deck import: 3 cards" } as const;
  const deckInForce = statusFixture({ import_latest: importSummaryFixture({ event_id: "e-deck" }) });

  it("holds the question for the collection asked about, and replaces exactly what it showed only when asked again", async () => {
    const s = scene(deckInForce);
    await s.app.start();
    s.answer("import_run", () => question);
    await s.app.importRun(COLLECTION);
    expect(s.app.model.ankiRefusal).toEqual({ path: COLLECTION, message: question.message, importEventId: "e-deck", cardsDropped: 3 });
    expect(s.app.model.notices).toEqual([]);
    s.answer("import_run", () => ({ kind: "imported", run: { summary: importSummaryFixture(), snapshot: "existing", warnings: [] } }));
    await s.app.importReplaceEverything();
    expect(s.calls.filter((call) => call.name === "import_run").map((call) => call.request)).toEqual([
      { collection_path: COLLECTION },
      { collection_path: COLLECTION, replace: { import_event_id: "e-deck", cards_dropped: 3 } },
    ]);
    expect(s.app.model.ankiRefusal).toBeUndefined();
    // Nothing held: replacing does nothing.
    await s.app.importReplaceEverything();
    expect(s.count("import_run")).toBe(2);
  });

  it("drops the question once another import is in force, however it came", async () => {
    const s = scene(deckInForce);
    await s.app.start();
    s.answer("import_run", () => question);
    await s.app.importRun(COLLECTION);
    await s.app.statusLoad();
    expect(s.app.model.ankiRefusal).toBeDefined();
    // A sync brought another import, or another device's deck import: the next reading of the status drops it.
    s.statusSet(statusFixture({ import_latest: importSummaryFixture({ event_id: "e-other" }) }));
    await s.app.statusLoad();
    expect(s.app.model.ankiRefusal).toBeUndefined();
    // A deck import run here drops it at once.
    s.statusSet(deckInForce);
    await s.app.statusLoad();
    await s.app.importRun(COLLECTION);
    expect(s.app.model.ankiRefusal).toBeDefined();
    s.app.deckImportPathSet(PACKAGE);
    s.answer("deck_import_preview", () => previewOf(PACKAGE, false));
    await s.app.deckImportPreview();
    const pending = deferred<unknown>();
    s.answer("deck_import_run", () => pending.promise);
    const running = s.app.deckImportRun();
    pending.resolve({ kind: "imported", summary: importSummaryFixture({ event_id: "e-deck-2" }), plan: previewOf(PACKAGE, false).plan, warnings: [] });
    await running;
    expect(s.app.model.ankiRefusal).toBeUndefined();
  });

  it("shows any other failure as a notice", async () => {
    const s = scene();
    await s.app.start();
    s.answer("import_run", () => {
      throw new ErrorCommand("import_run", { kind: "user", code: "anki-missing", message: "no collection there" });
    });
    await s.app.importRun("/nowhere.anki2");
    expect(s.app.model.ankiRefusal).toBeUndefined();
    expect(s.app.model.notices.map((notice) => notice.text)).toEqual(["no collection there"]);
  });
});

describe("Home's pages", () => {
  const PAGES = ["settings", "sync", "collection"] as const;

  it("each open from main, and Back returns to main", async () => {
    const s = scene(statusReady());
    await s.app.start();
    expect(s.app.model.homePage).toBe("main");
    for (const page of PAGES) {
      s.app.homePageOpen(page);
      expect(s.app.model.homePage).toBe(page);
      // Only from main: another page does not open over this one.
      s.app.homePageOpen(page === "sync" ? "settings" : "sync");
      expect(s.app.model.homePage).toBe(page);
      s.app.homePageBack();
      expect(s.app.model.homePage).toBe("main");
    }
  });

  it("do not open over the review screen", async () => {
    const s = scene(statusReady());
    await s.app.start();
    await s.app.reviewStart(false);
    s.app.homePageOpen("settings");
    expect(s.app.model.homePage).toBe("main");
  });

  it("listen to the back key, which returns to main, where the key is the platform's again", async () => {
    const s = scene(statusReady(), true);
    await s.app.start();
    expect(s.backListener()).toBeUndefined();
    for (const page of PAGES) {
      s.app.homePageOpen(page);
      expect(s.backListener()).toBeDefined();
      s.backListener()?.();
      expect(s.app.model.homePage).toBe("main");
      expect(s.backListener()).toBeUndefined();
    }
  });

  it("keep Home's status read again and its sync followed while one is up", async () => {
    const s = scene(statusReady());
    s.syncSet(syncStateFixture({ round: "exchanging", generation: 1 }));
    await s.app.start();
    s.app.homePageOpen("settings");
    const syncReads = s.count("sync_state");
    await s.advance(2_000);
    expect(s.count("sync_state")).toBe(syncReads + 1);
    s.syncSet(syncStateFixture({ generation: 2 }));
    await s.advance(2_000);
    const statuses = s.statuses();
    expect(statuses).toBeGreaterThan(1);
    await s.advance(2 * MINUTE_MS + 1_000);
    expect(s.statuses()).toBe(statuses + 1);
    s.app.focusChanged(false, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(statuses + 2);
    s.app.visibilityChanged(false);
    await s.settle();
    expect(s.count("sync_now")).toBe(1);
  });

  it("return to main without asking for a round: that is not Home shown again", async () => {
    const s = scene(statusReady());
    await s.app.start();
    for (const page of PAGES) {
      s.app.homePageOpen(page);
      s.app.homePageBack();
    }
    await s.settle();
    expect(s.count("sync_now")).toBe(0);
  });

  it("read where syncing stands on opening Sync, so that a sending under way shows", async () => {
    const s = scene(statusReady());
    await s.app.start();
    const reads = s.count("sync_state");
    s.app.homePageOpen("settings");
    s.app.homePageBack();
    s.app.homePageOpen("collection");
    s.app.homePageBack();
    await s.settle();
    expect(s.count("sync_state")).toBe(reads);
    s.app.homePageOpen("sync");
    await s.settle();
    expect(s.count("sync_state")).toBe(reads + 1);
  });

  it("hold Start, New card and Browse back while one other than main is up", async () => {
    const s = scene(statusReady());
    s.answer("browse_search", () => browseFoundFixture([]));
    await s.app.start();
    s.app.homePageOpen("collection");
    await s.app.reviewStart(false);
    await s.app.reviewStart(true);
    await s.app.browseOpen();
    expect(s.app.model.screen).toBe("home");
    expect(s.count("review_next") + s.count("review_new") + s.count("browse_search")).toBe(0);
  });
});

describe("a Home write", () => {
  it("reads where syncing stands once the status after it is read, so that the sending it starts shows", async () => {
    const s = scene(statusFixture({ decks: [] }));
    await s.app.start();
    const written = { event_id: "e-w", kind: "k", time_ms: START_MS, warnings: [] };
    s.answer("deck_handover", () => written);
    s.answer("settings_set", () => written);
    s.answer("import_run", () => ({ kind: "imported", run: { summary: importSummaryFixture(), snapshot: "new", warnings: [] } }));
    s.answer("deck_import_preview", () => previewOf(PACKAGE, false));
    s.answer("deck_import_run", () => ({ kind: "imported", summary: importSummaryFixture(), plan: previewOf(PACKAGE, false).plan, warnings: [] }));
    const writes: [CommandName, () => Promise<void>][] = [
      ["deck_handover", () => s.app.deckHandover({ deck_id: 1 })],
      [
        "settings_set",
        async () => {
          s.app.homePageOpen("settings");
          s.app.settingsEdit("amount_min_minutes", "3");
          await s.app.settingsSave();
          s.app.settingsDiscard();
        },
      ],
      ["import_run", () => s.app.importRun("/home/u/collection.anki2")],
      [
        "deck_import_run",
        async () => {
          s.app.deckImportPathSet(PACKAGE);
          await s.app.deckImportPreview();
          await s.app.deckImportRun();
        },
      ],
    ];
    for (const [name, write] of writes) {
      const reads = s.count("sync_state");
      await write();
      await s.settle();
      expect(s.count(name), name).toBe(1);
      expect(s.count("sync_state"), name).toBe(reads + 1);
      // After the status read the write made: the sync state read is the last call.
      expect(s.calls.at(-1)?.name, name).toBe("sync_state");
    }
  });

  it("is not starting a fit, which writes nothing until the fit is stored: the status alone is read", async () => {
    const s = scene();
    await s.app.start();
    s.answer("model_fit_start", () => ({ kind: "idle" }));
    const reads = s.count("sync_state");
    const statuses = s.statuses();
    await s.app.modelFitStart();
    expect(s.statuses()).toBe(statuses + 1);
    expect(s.count("sync_state")).toBe(reads);
  });

  it("refused reads nothing more", async () => {
    const s = scene();
    await s.app.start();
    s.answer("deck_handover", () => {
      throw new ErrorCommand("deck_handover", { kind: "user", code: "deck-unknown", message: "no such deck" });
    });
    const reads = s.count("sync_state");
    await s.app.deckHandover({ deck_id: 1 });
    expect(s.count("sync_state")).toBe(reads);
  });
});

describe("the Settings page", () => {
  const written = { event_id: "e-settings", kind: "settings", time_ms: START_MS, warnings: [] };
  /** The fixture's settings with the minimum amount at `minutes`. */
  const withMinimum = (minutes: number) => statusFixture({ settings: { ...settingsFixture(), amount_min_minutes: minutes } });

  async function editing() {
    const s = scene(withMinimum(2), true);
    await s.app.start();
    s.app.homePageOpen("settings");
    s.app.settingsEdit("amount_min_minutes", "3");
    return s;
  }

  it("keeps the user's edits apart from the settings in force, which an untouched field follows", async () => {
    const s = await editing();
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    s.statusSet(statusFixture({ settings: { ...settingsFixture(), recall_threshold: 0.9 } }));
    await s.app.statusLoad();
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    // Typed back to the text in force, the edit goes.
    s.app.settingsEdit("amount_min_minutes", "2");
    expect(s.app.model.settingsForm.edits).toEqual({});
  });

  it("stays on Back with unsaved changes and warns, and a second Back keeps the warning", async () => {
    const s = await editing();
    s.app.homePageBack();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.leaveAsked).toBe(true);
    s.backListener()?.();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.leaveAsked).toBe(true);
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    // Keep editing: the warning goes, the edits stay.
    s.app.settingsLeaveCancel();
    expect(s.app.model.settingsForm.leaveAsked).toBe(false);
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
  });

  it("drops the warning on an edit, so that it shows again only on another Back", async () => {
    const s = await editing();
    s.app.homePageBack();
    s.app.settingsEdit("amount_min_minutes", "2");
    s.app.settingsEdit("amount_min_minutes", "4");
    expect(s.app.model.settingsForm.leaveAsked).toBe(false);
    s.app.homePageBack();
    expect(s.app.model.settingsForm.leaveAsked).toBe(true);
  });

  it("warns on Back for text that does not parse too, and leaves at once with nothing unsaved", async () => {
    const s = await editing();
    s.app.settingsEdit("amount_min_minutes", "two");
    s.app.homePageBack();
    expect(s.app.model.homePage).toBe("settings");
    s.app.settingsEdit("amount_min_minutes", "2");
    s.app.homePageBack();
    expect(s.app.model.homePage).toBe("main");
    expect(s.app.model.settingsForm.leaveAsked).toBe(false);
  });

  it("leaves and drops the edits on Discard, writing nothing", async () => {
    const s = await editing();
    s.app.homePageBack();
    s.app.settingsDiscard();
    expect(s.app.model.homePage).toBe("main");
    expect(s.app.model.settingsForm.edits).toEqual({});
    expect(s.app.model.settingsForm.leaveAsked).toBe(false);
    expect(s.count("settings_set")).toBe(0);
  });

  it("on Save and go back saves what changed, reads the status, and only then leaves and drops the edits", async () => {
    const s = await editing();
    s.app.homePageBack();
    const read = deferred<Status>();
    s.answer("settings_set", () => written);
    s.answer("status", () => read.promise);
    const saving = s.app.settingsSaveLeave();
    await s.settle();
    expect(s.calls.filter((call) => call.name === "settings_set").map((call) => call.request)).toEqual([{ amount_min_minutes: 3 }]);
    // Saved, the status not read yet: still on the page, the edits shown.
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    read.resolve(withMinimum(3));
    await saving;
    expect(s.app.model.homePage).toBe("main");
    expect(s.app.model.settingsForm.edits).toEqual({});
    expect(s.app.model.settingsForm.leaveAsked).toBe(false);
  });

  it("on Save and go back stays, with the edits, when the status cannot be read after the save", async () => {
    const s = await editing();
    s.app.homePageBack();
    s.answer("settings_set", () => written);
    s.answer("status", () => {
      throw new Error("test status failure");
    });
    await s.app.settingsSaveLeave();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    expect(s.app.model.notices).toHaveLength(1);
  });

  it("on Save and go back waits for a later status read when another overtakes the one after the save", async () => {
    const s = await editing();
    s.app.homePageBack();
    const first = deferred<Status>();
    const second = deferred<Status>();
    const reads = [first, second];
    s.answer("settings_set", () => written);
    s.answer("status", () => reads.shift()?.promise);
    const saving = s.app.settingsSaveLeave();
    await s.settle();
    // A read of its own (a timer, the window back) overtakes the one after the save.
    const other = s.app.statusLoad();
    first.resolve(withMinimum(2));
    await s.settle();
    expect(s.app.model.homePage).toBe("settings");
    second.resolve(withMinimum(3));
    await Promise.all([saving, other]);
    expect(s.app.model.homePage).toBe("main");
    expect(s.app.model.settingsForm.edits).toEqual({});
  });

  it("on Save drops the edits once the status after it is read, and stays", async () => {
    const s = await editing();
    s.answer("settings_set", () => written);
    s.statusSet(withMinimum(3));
    await s.app.settingsSave();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.edits).toEqual({});
    expect(s.app.model.settingsForm.message).toBeUndefined();
  });

  it("shows a refusal of the user's settings in the form, keeping the edits, and anything else as a notice", async () => {
    const s = await editing();
    s.app.homePageBack();
    s.answer("settings_set", () => {
      throw new ErrorCommand("settings_set", { kind: "user", code: "settings-invalid", message: "the minimum is over the maximum" });
    });
    await s.app.settingsSaveLeave();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.message).toBe("the minimum is over the maximum");
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    expect(s.app.model.notices).toEqual([]);
    s.answer("settings_set", () => {
      throw new ErrorCommand("settings_set", { kind: "internal", code: "store-io", message: "the disk is full" });
    });
    await s.app.settingsSave();
    expect(s.app.model.notices).toHaveLength(1);
    expect(s.app.model.settingsForm.message).toBeUndefined();
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
  });

  it("drops Back, the back key and Discard while a save is in flight, and on Save and go back leaves once it lands", async () => {
    const s = await editing();
    s.app.homePageBack();
    const answer = deferred<unknown>();
    s.answer("settings_set", () => answer.promise);
    s.statusSet(withMinimum(3));
    const saving = s.app.settingsSaveLeave();
    await s.settle();
    s.app.homePageBack();
    s.backListener()?.();
    s.app.settingsDiscard();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.edits).toEqual({ amount_min_minutes: "3" });
    answer.resolve(written);
    await saving;
    expect(s.app.model.homePage).toBe("main");
  });

  it("drops Back while a plain Save is in flight, without warning, and leaves on Back once it has landed", async () => {
    const s = await editing();
    const answer = deferred<unknown>();
    s.answer("settings_set", () => answer.promise);
    s.statusSet(withMinimum(3));
    const saving = s.app.settingsSave();
    await s.settle();
    s.app.homePageBack();
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.leaveAsked).toBe(false);
    answer.resolve(written);
    await saving;
    expect(s.app.model.homePage).toBe("settings");
    expect(s.app.model.settingsForm.saved).toBe(true);
    s.app.homePageBack();
    expect(s.app.model.homePage).toBe("main");
    expect(s.app.model.settingsForm.saved).toBe(false);
  });

  it("says it saved until the next edit, which also drops what the form said", async () => {
    const s = await editing();
    s.answer("settings_set", () => written);
    s.statusSet(withMinimum(3));
    await s.app.settingsSave();
    expect(s.app.model.settingsForm.saved).toBe(true);
    s.app.settingsEdit("amount_min_minutes", "two");
    expect(s.app.model.settingsForm.saved).toBe(false);
    await s.app.settingsSave();
    expect(s.app.model.settingsForm.message).toBeTruthy();
    s.app.settingsEdit("amount_min_minutes", "4");
    expect(s.app.model.settingsForm.message).toBeUndefined();
  });

  it("lets a field whose edit was the value in force follow a change in force, and a refresh with the same settings keep it", async () => {
    const s = scene(statusFixture(), true);
    await s.app.start();
    s.app.homePageOpen("settings");
    s.app.settingsEdit("recall_threshold", "0.850");
    await s.app.statusLoad();
    expect(s.app.model.settingsForm.edits).toEqual({ recall_threshold: "0.850" });
    // A sync brings 0.9.
    const synced = statusFixture({ settings: { ...settingsFixture(), recall_threshold: 0.9 } });
    s.statusSet(synced);
    await s.app.statusLoad();
    expect(s.app.model.settingsForm.edits).toEqual({});
    expect(settingsFormTexts(s.app.model.settingsForm, synced.settings).recall_threshold).toBe("0.9");
    expect(settingsFormUnsaved(s.app.model.settingsForm, synced.settings)).toBe(false);
  });

  it("shows the form's own refusal, and a Save that changes nothing, in the form, writing nothing", async () => {
    const s = await editing();
    s.app.settingsEdit("amount_min_minutes", "two");
    await s.app.settingsSave();
    const invalid = s.app.model.settingsForm.message;
    expect(invalid).toBeTruthy();
    s.app.settingsEdit("amount_min_minutes", "2");
    await s.app.settingsSave();
    expect(s.app.model.settingsForm.message).toBeTruthy();
    expect(s.app.model.settingsForm.message).not.toBe(invalid);
    expect(s.count("settings_set")).toBe(0);
    expect(s.app.model.notices).toEqual([]);
  });
});

describe("the Anki import's field", () => {
  it("follows the store until the user types in it, and keeps what they typed across Collection's openings", async () => {
    const s = scene(statusFixture({ anki_import_path_here: "/home/u/first.anki2" }));
    await s.app.start();
    const shown = () => importPathShown(s.app.model.ankiImportPath, s.app.model.status, s.app.model.info);
    expect(shown()).toBe("/home/u/first.anki2");
    s.statusSet(statusFixture({ anki_import_path_here: "/home/u/second.anki2" }));
    await s.app.statusLoad();
    expect(shown()).toBe("/home/u/second.anki2");
    s.app.homePageOpen("collection");
    s.app.ankiImportPathSet("/home/u/typed.anki2");
    s.app.homePageBack();
    s.app.homePageOpen("collection");
    s.statusSet(statusFixture({ anki_import_path_here: "/home/u/third.anki2" }));
    await s.app.statusLoad();
    expect(shown()).toBe("/home/u/typed.anki2");
  });
});
