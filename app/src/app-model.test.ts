import { describe, expect, it } from "vitest";
import { type AppDeps, appModelCreate } from "./app-model.svelte";
import type { CommandName, Commands, ReviewNext, Status, SyncState } from "./generated/ipc";
import { reviewStateIndicator } from "./review-screen";
import { indicatorReviewingFixture } from "./test-support/indicator";
import { statusFixture } from "./test-support/status";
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
