import { describe, expect, it } from "vitest";
import {
  BROWSE_DEBOUNCE_MS,
  BROWSE_LIMIT,
  type BrowseView,
  browseControllerCreate,
  browseCountText,
  browseReviewText,
  browseStateDetailText,
  browseStateText,
} from "./browse";
import type { BrowseCard, BrowseFound, BrowseReview, BrowseState, CommandName } from "./generated/ipc";
import { browseCardFixture, browseFoundFixture, browseRowFixture } from "./test-support/browse";

const NOW_MS = 1_800_000_000_000;

type Pending = { readonly name: CommandName; readonly request: unknown; resolve(value: unknown): void; reject(error: unknown): void };

/** The controller on a fake core whose answers the test gives one by one, in any order, and a fake clock whose timers fire only when the test moves it. */
function scene() {
  const pending: Pending[] = [];
  const views: BrowseView[] = [];
  const errors: unknown[] = [];
  let left = 0;
  let nowMs = 0;
  const timers: { atMs: number; fire: () => void; done: boolean }[] = [];
  const controller = browseControllerCreate({
    run: (name, request) =>
      new Promise((resolve, reject) => {
        // The test answers with the command's response type.
        pending.push({ name, request, resolve: resolve as (value: unknown) => void, reject });
      }),
    timerSet(delayMs, fire) {
      const timer = { atMs: nowMs + delayMs, fire, done: false };
      timers.push(timer);
      return () => {
        timer.done = true;
      };
    },
    onChange: (view) => views.push(view),
    onLeave: () => {
      left += 1;
    },
    onError: (error) => errors.push(error),
  });
  const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
  const call = (index: number): Pending => {
    const found = pending[index];
    if (found === undefined) {
      throw new Error(`no command ${index} was sent`);
    }
    return found;
  };
  return {
    controller,
    pending,
    errors,
    left: () => left,
    view: (): BrowseView => {
      const last = views[views.length - 1];
      if (last === undefined) {
        throw new Error("no view was reported");
      }
      return last;
    },
    /** The requests sent of command `name`, in order. */
    sent: (name: CommandName) => pending.filter((call) => call.name === name).map((call) => call.request),
    answer: async (index: number, value: BrowseFound | BrowseCard) => {
      call(index).resolve(value);
      await settle();
    },
    fail: async (index: number, error: unknown) => {
      call(index).reject(error);
      await settle();
    },
    advance: (ms: number) => {
      nowMs += ms;
      for (const timer of timers) {
        if (!timer.done && timer.atMs <= nowMs) {
          timer.done = true;
          timer.fire();
        }
      }
    },
  };
}

const KITAP = browseFoundFixture([browseRowFixture()]);
const EVERY = browseFoundFixture([browseRowFixture(), browseRowFixture({ card_id: "anki:2", question: "su" })], 2);

describe("the Browse screen", () => {
  it("lists every card on opening, then the search typed once typing pauses", async () => {
    const s = scene();
    const started = s.controller.start();
    expect(s.sent("browse_search")).toEqual([{ query: "", limit: BROWSE_LIMIT }]);
    expect(s.view().list.kind).toBe("loading");
    await s.answer(0, EVERY);
    await started;
    expect(s.view().list).toEqual({ kind: "ready", query: "", found: EVERY });
    s.controller.queryChanged("k");
    s.controller.queryChanged("ki");
    s.controller.queryChanged("kitap");
    expect(s.view().query).toBe("kitap");
    s.advance(BROWSE_DEBOUNCE_MS - 1);
    expect(s.sent("browse_search")).toHaveLength(1);
    s.advance(1);
    expect(s.sent("browse_search")).toEqual([
      { query: "", limit: BROWSE_LIMIT },
      { query: "kitap", limit: BROWSE_LIMIT },
    ]);
    // The previous listing stays on screen while the search runs.
    expect(s.view().list).toEqual({ kind: "loading", query: "kitap", shown: { query: "", found: EVERY } });
    await s.answer(1, KITAP);
    expect(s.view().list).toEqual({ kind: "ready", query: "kitap", found: KITAP });
  });

  it("never lets the answer to an older search replace a newer one's", async () => {
    const s = scene();
    s.controller.queryChanged("e");
    s.advance(BROWSE_DEBOUNCE_MS);
    s.controller.queryChanged("ev");
    s.advance(BROWSE_DEBOUNCE_MS);
    const newer = browseFoundFixture([browseRowFixture({ question: "ev" })]);
    await s.answer(1, newer);
    await s.answer(0, EVERY);
    expect(s.view().list).toEqual({ kind: "ready", query: "ev", found: newer });
    // Nor a failure of the older one.
    s.controller.queryChanged("evet");
    s.advance(BROWSE_DEBOUNCE_MS);
    s.controller.queryChanged("evler");
    s.advance(BROWSE_DEBOUNCE_MS);
    await s.answer(3, newer);
    await s.fail(2, new Error("late"));
    expect(s.view().list.kind).toBe("ready");
    expect(s.errors).toEqual([]);
  });

  it("shows a failed search and searches again when the query changes", async () => {
    const s = scene();
    const started = s.controller.start();
    await s.fail(0, new Error("broke"));
    await started;
    expect(s.view().list.kind).toBe("failed");
    expect(s.errors).toHaveLength(1);
    s.controller.queryChanged("kitap");
    s.advance(BROWSE_DEBOUNCE_MS);
    await s.answer(1, KITAP);
    expect(s.view().list.kind).toBe("ready");
  });

  it("shows a card chosen, keeps the listing behind it, and goes back from card to listing to Home", async () => {
    const s = scene();
    const started = s.controller.start();
    await s.answer(0, EVERY);
    await started;
    const chosen = s.controller.choose("anki:1");
    expect(s.sent("browse_card")).toEqual([{ card_id: "anki:1" }]);
    expect(s.view().detail).toEqual({ kind: "loading", cardId: "anki:1" });
    const card = browseCardFixture();
    await s.answer(1, card);
    await chosen;
    expect(s.view().detail).toMatchObject({ kind: "ready", card });
    expect(s.view().list).toEqual({ kind: "ready", query: "", found: EVERY });
    s.controller.back();
    expect(s.view().detail).toBeUndefined();
    expect(s.view().list).toEqual({ kind: "ready", query: "", found: EVERY });
    expect(s.left()).toBe(0);
    s.controller.back();
    expect(s.left()).toBe(1);
    // Left: nothing more happens.
    s.controller.back();
    s.controller.queryChanged("x");
    s.advance(BROWSE_DEBOUNCE_MS);
    expect(s.left()).toBe(1);
    expect(s.sent("browse_search")).toHaveLength(1);
  });

  it("drops a card's answer once another card is chosen or back is pressed", async () => {
    const s = scene();
    const first = s.controller.choose("anki:1");
    const second = s.controller.choose("anki:2");
    const two = browseCardFixture({ card_id: "anki:2" });
    await s.answer(1, two);
    await s.answer(0, browseCardFixture());
    await Promise.all([first, second]);
    expect(s.view().detail).toMatchObject({ kind: "ready", card: two });
    // Each card shown anew gets a frame generation of its own.
    const generationOf = (view: BrowseView) => (view.detail?.kind === "ready" ? view.detail.generation : undefined);
    const generation = generationOf(s.view());
    expect(generation).toBeDefined();
    const third = s.controller.choose("anki:3");
    s.controller.back();
    await s.answer(2, browseCardFixture({ card_id: "anki:3" }));
    await third;
    expect(s.view().detail).toBeUndefined();
    const again = s.controller.choose("anki:1");
    await s.answer(3, browseCardFixture());
    await again;
    expect(generationOf(s.view())).toBeDefined();
    expect(generationOf(s.view())).not.toBe(generation);
  });

  it("takes Escape in a search box with text as clearing it, and anywhere else as back", async () => {
    const s = scene();
    s.controller.queryChanged("kitap");
    s.advance(BROWSE_DEBOUNCE_MS);
    s.controller.escape(true);
    expect(s.view().query).toBe("");
    s.advance(BROWSE_DEBOUNCE_MS);
    expect(s.sent("browse_search")).toEqual([
      { query: "kitap", limit: BROWSE_LIMIT },
      { query: "", limit: BROWSE_LIMIT },
    ]);
    expect(s.left()).toBe(0);
    // Outside the box, with text in it: back, from the card to the listing, the text kept.
    s.controller.queryChanged("su");
    const chosen = s.controller.choose("anki:1");
    await s.answer(2, browseCardFixture());
    await chosen;
    s.controller.escape(false);
    expect(s.view().detail).toBeUndefined();
    expect(s.view().query).toBe("su");
    // In the box, empty: back to Home.
    s.controller.queryChanged("");
    s.controller.escape(true);
    expect(s.left()).toBe(1);
  });

  it("leaves no timer behind once destroyed", async () => {
    const s = scene();
    s.controller.queryChanged("kitap");
    s.controller.destroy();
    s.advance(BROWSE_DEBOUNCE_MS);
    expect(s.sent("browse_search")).toHaveLength(0);
  });
});

describe("the Browse screen's wording", () => {
  it("says how many cards are listed of how many match", () => {
    const one = browseFoundFixture([browseRowFixture()]);
    const capped = browseFoundFixture([browseRowFixture()], 40);
    const texts = [
      browseCountText(one, "kitap"),
      browseCountText(capped, "kitap"),
      browseCountText(browseFoundFixture([]), "zzz"),
      browseCountText(browseFoundFixture([]), "  "),
    ];
    expect(new Set(texts).size).toBe(texts.length);
    for (const text of texts) {
      expect(text).not.toBe("");
    }
    expect(browseCountText(capped, "")).toContain("40");
    expect(browseCountText(capped, "")).toContain("1");
    // Uncapped, the count is the same whatever the query.
    expect(browseCountText(one, "")).toBe(browseCountText(one, "kitap"));
  });

  it("names every state differently, due now or later", () => {
    const states: BrowseState[] = [
      { kind: "unsupported" },
      { kind: "suspended" },
      { kind: "anki" },
      { kind: "new" },
      { kind: "reset" },
      { kind: "learning" },
      { kind: "relearning" },
      { kind: "scheduled", due_at_ms: NOW_MS - 1 },
      { kind: "scheduled", due_at_ms: NOW_MS + 3 * 3_600_000 },
      { kind: "scheduled", due_at_ms: NOW_MS + 5 * 86_400_000 },
      { kind: "scheduled" },
      { kind: "unscheduled" },
    ];
    for (const text of [browseStateText, browseStateDetailText]) {
      const texts = states.map((state) => text(state, NOW_MS));
      expect(new Set(texts).size).toBe(states.length);
      for (const one of texts) {
        expect(one).not.toBe("");
      }
    }
    expect(browseStateText({ kind: "scheduled", due_at_ms: NOW_MS + 5 * 86_400_000 }, NOW_MS)).toContain("5");
    // Due at this very moment is due now.
    expect(browseStateText({ kind: "scheduled", due_at_ms: NOW_MS }, NOW_MS)).toBe(browseStateText({ kind: "scheduled", due_at_ms: NOW_MS - 1 }, NOW_MS));
  });

  it("tells every kind of history entry apart", () => {
    const reviews: BrowseReview[] = [
      { source: "anki", time_ms: 1, grade: 3, kind: 1, role: "review" },
      { source: "anki", time_ms: 1, grade: 1, kind: 1, role: "review" },
      { source: "anki", time_ms: 1, kind: 3, role: "cram" },
      { source: "anki", time_ms: 1, kind: 4, role: "reset" },
      { source: "anki", time_ms: 1, kind: 4, role: "ungraded" },
      { source: "shuhari", time_ms: 1, grade: 3, stuck: false, guessed: false, corrected: false },
      { source: "shuhari", time_ms: 1, grade: 3, stuck: false, guessed: true, corrected: true },
      { source: "shuhari", time_ms: 1, stuck: true, guessed: false, corrected: false },
      { source: "shuhari", time_ms: 1, grade: 2, stuck: true, guessed: false, corrected: true },
    ];
    const texts = reviews.map(browseReviewText);
    expect(new Set(texts).size).toBe(reviews.length);
  });
});
