import { describe, expect, it } from "vitest";
import { type AppDeps, appModelCreate } from "./app-model.svelte";
import type { CommandName, Commands, Status } from "./generated/ipc";
import { indicatorFixture } from "./test-support/indicator";
import { statusFixture } from "./test-support/status";

const MINUTE_MS = 60_000;
const START_MS = 1_800_000_000_000;

type Call = { readonly name: CommandName; readonly request: unknown };

/** The app on a fake core and a fake clock: the core answers `status` with whatever `statusSet` last gave, and timers fire only when the test moves the clock. */
function scene(status: Status = statusFixture()) {
  const calls: Call[] = [];
  let statusNow = status;
  let nowMs = START_MS;
  const timers: { atMs: number; fire: () => void; done: boolean }[] = [];
  const answers: Partial<Record<CommandName, () => unknown>> = {
    app_info: () => ({ version: "test", data_dir: "/data", debug: false, warnings: [] }),
    status: () => statusNow,
    review_next: () => ({ kind: "below-good", indicator: indicatorFixture({ level: "below-good" }) }),
    review_new: () => ({ kind: "below-good", indicator: indicatorFixture({ level: "below-good" }) }),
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
    nowMs: () => nowMs,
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

/** A status whose outlook's indicator is `indicator`, with a returning card due at `returningAtMs` if given. */
function statusWith(level: "good-time" | "below-good", returningAtMs?: number): Status {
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
      indicator: indicatorFixture({ level }),
    },
  };
}

describe("Home's status", () => {
  it("is read again every two minutes while Home is showing", async () => {
    const s = scene(statusWith("good-time"));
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
    const s = scene(statusWith("good-time", START_MS + 20_000));
    await s.app.start();
    await s.advance(21_000);
    expect(s.statuses()).toBe(2);
  });

  it("is read again whenever the window comes back, whatever the timers say", async () => {
    const s = scene(statusWith("good-time"));
    await s.app.start();
    s.app.focusChanged(true, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(1);
    s.app.focusChanged(false, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(2);
  });

  it("is not read while the review screen is up", async () => {
    const s = scene(statusWith("good-time"));
    await s.app.start();
    await s.app.reviewStart(false);
    expect(s.app.model.screen).toBe("review");
    await s.advance(10 * MINUTE_MS);
    s.app.focusChanged(false, s.nowMs());
    await s.settle();
    expect(s.statuses()).toBe(1);
  });
});

describe("a sitting begun from Home", () => {
  const stops = (s: ReturnType<typeof scene>) =>
    s.calls.filter((call) => call.name === "review_next").map((call) => (call.request as { stop_below_good: boolean }).stop_below_good);

  it("is asked to stop below a good time when Home was at a good time or better", async () => {
    const s = scene(statusWith("good-time"));
    await s.app.start();
    await s.app.reviewStart(false);
    expect(stops(s)).toEqual([true]);
  });

  it("keeps going from its first card when Home was below a good time", async () => {
    const s = scene(statusWith("below-good"));
    await s.app.start();
    await s.app.reviewStart(false);
    expect(stops(s)).toEqual([false]);
  });
});
