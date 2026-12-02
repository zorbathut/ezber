// The Browse screen's controller and wording: the search box's query, the listing it found, the card chosen, and the way back. The core searches and renders; this decides what is on screen, sends at most one search per pause in typing, and never lets an older answer replace a newer one.

import type { BrowseCard, BrowseFound, BrowseReview, BrowseState } from "./generated/ipc";
import { cardsText, latestOnly, timeLocalText } from "./home-model";
import { type CommandRun, errorText } from "./ipc";

/** How long typing must pause before the query is searched. */
export const BROWSE_DEBOUNCE_MS = 200;

/** The longest query the search box holds, in characters: what `browse_search` takes (`BROWSE_QUERY_CHARS_MAX` in `dto.rs`). */
export const BROWSE_QUERY_CHARS_MAX = 1_000;

/** How many cards a search lists at most; the count line says how many more match. */
export const BROWSE_LIMIT = 300;

/** The listing for the query last searched; while a search runs, the previous listing stays on screen beside it. */
export type BrowseList =
  | { readonly kind: "loading"; readonly query: string; readonly shown?: { readonly query: string; readonly found: BrowseFound } }
  | { readonly kind: "ready"; readonly query: string; readonly found: BrowseFound }
  | { readonly kind: "failed"; readonly query: string; readonly message: string };

/** The card chosen, if one is. */
export type BrowseDetail =
  | { readonly kind: "loading"; readonly cardId: string }
  | { readonly kind: "ready"; readonly card: BrowseCard; readonly generation: number }
  | { readonly kind: "failed"; readonly cardId: string; readonly message: string };

export type BrowseView = {
  /** What the search box holds, which the listing may not have caught up with yet. */
  readonly query: string;
  readonly list: BrowseList;
  readonly detail?: BrowseDetail;
};

export type BrowseDeps = {
  run: CommandRun;
  timerSet(delayMs: number, fire: () => void): () => void;
  onChange(view: BrowseView): void;
  /** Back from the listing: the screen is done. */
  onLeave(): void;
  /** A failure, after it is on screen; for the log. */
  onError(error: unknown): void;
};

export type BrowseController = {
  /** Lists every card. */
  start(): Promise<void>;
  /** The search box changed: searched once typing pauses. */
  queryChanged(query: string): void;
  /** Shows a card in full. */
  choose(cardId: string): Promise<void>;
  /** From a card back to the listing, from the listing back to Home. */
  back(): void;
  /** Escape: in the search box (`inSearchBox`) with text in it, clears it; otherwise `back`. */
  escape(inSearchBox: boolean): void;
  /** Stops the pending search's timer; answers still coming are dropped. */
  destroy(): void;
};

export function browseControllerCreate(deps: BrowseDeps): BrowseController {
  let view: BrowseView = { query: "", list: { kind: "loading", query: "" } };
  let timerCancel: (() => void) | undefined;
  let destroyed = false;
  let generation = 0;
  const searchLatest = latestOnly();
  const detailLatest = latestOnly();

  function set(next: BrowseView): void {
    view = next;
    deps.onChange(view);
  }

  function timerClear(): void {
    timerCancel?.();
    timerCancel = undefined;
  }

  function shownOf(list: BrowseList): { readonly query: string; readonly found: BrowseFound } | undefined {
    switch (list.kind) {
      case "ready":
        return { query: list.query, found: list.found };
      case "loading":
        return list.shown;
      case "failed":
        return undefined;
      default:
        return unreachable(list);
    }
  }

  async function search(query: string): Promise<void> {
    const ticket = searchLatest.begin();
    set({ ...view, list: { kind: "loading", query, shown: shownOf(view.list) } });
    try {
      const found = await deps.run("browse_search", { query, limit: BROWSE_LIMIT });
      // A newer search was sent meanwhile, or the screen was left: an expected race, the answer is dropped.
      if (destroyed || !searchLatest.isLatest(ticket)) {
        return;
      }
      set({ ...view, list: { kind: "ready", query, found } });
    } catch (error) {
      if (destroyed || !searchLatest.isLatest(ticket)) {
        return;
      }
      set({ ...view, list: { kind: "failed", query, message: errorText(error) } });
      deps.onError(error);
    }
  }

  function queryChanged(query: string): void {
    if (destroyed) {
      return;
    }
    set({ ...view, query });
    timerClear();
    timerCancel = deps.timerSet(BROWSE_DEBOUNCE_MS, () => {
      timerCancel = undefined;
      search(query).catch(deps.onError);
    });
  }

  function back(): void {
    if (destroyed) {
      return;
    }
    if (view.detail !== undefined) {
      // Any answer still coming for it is dropped.
      detailLatest.begin();
      set({ ...view, detail: undefined });
      return;
    }
    destroyed = true;
    timerClear();
    deps.onLeave();
  }

  return {
    start(): Promise<void> {
      return search(view.query);
    },

    queryChanged,

    async choose(cardId: string): Promise<void> {
      if (destroyed) {
        return;
      }
      const ticket = detailLatest.begin();
      set({ ...view, detail: { kind: "loading", cardId } });
      try {
        const card = await deps.run("browse_card", { card_id: cardId });
        // Another card chosen meanwhile, back pressed, or the screen left: an expected race, the answer is dropped.
        if (destroyed || !detailLatest.isLatest(ticket) || view.detail === undefined) {
          return;
        }
        generation += 1;
        set({ ...view, detail: { kind: "ready", card, generation } });
      } catch (error) {
        if (destroyed || !detailLatest.isLatest(ticket) || view.detail === undefined) {
          return;
        }
        set({ ...view, detail: { kind: "failed", cardId, message: errorText(error) } });
        deps.onError(error);
      }
    },

    back,

    escape(inSearchBox: boolean): void {
      if (inSearchBox && view.query !== "") {
        queryChanged("");
      } else {
        back();
      }
    },

    destroy(): void {
      destroyed = true;
      timerClear();
    },
  };
}

function unreachable(value: never): never {
  throw new Error(`unhandled case ${JSON.stringify(value)}`);
}

/** The line over the listing: how many cards it shows of how many match. */
export function browseCountText(found: BrowseFound, query: string): string {
  if (found.total === 0) {
    return query.trim() === "" ? "No cards" : "No cards match";
  }
  if (found.rows.length < found.total) {
    return `Showing ${found.rows.length} of ${cardsText(found.total)}`;
  }
  return cardsText(found.total);
}

const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

/** How long until `atMs`, in the largest whole unit: "5 minutes", "3 hours", "2 days". */
function untilText(atMs: number, nowMs: number): string {
  const ms = atMs - nowMs;
  const count = (unit: number, name: string) => {
    const n = Math.max(1, Math.round(ms / unit));
    return `${n} ${name}${n === 1 ? "" : "s"}`;
  };
  if (ms < HOUR_MS) {
    return count(60_000, "minute");
  }
  if (ms < DAY_MS) {
    return count(HOUR_MS, "hour");
  }
  return count(DAY_MS, "day");
}

/** A card's state in a few words, against the moment `nowMs`. */
export function browseStateText(state: BrowseState, nowMs: number): string {
  switch (state.kind) {
    case "unsupported":
      return "Can't be shown";
    case "suspended":
      return "Suspended";
    case "anki":
      return "In Anki";
    case "new":
      return "New";
    case "reset":
      return "Reset";
    case "learning":
      return "Learning";
    case "relearning":
      return "Relearning";
    case "scheduled":
      if (state.due_at_ms === undefined) {
        return "Not due for a century";
      }
      return state.due_at_ms <= nowMs ? "Due" : `Due in ${untilText(state.due_at_ms, nowMs)}`;
    case "unscheduled":
      return "Reviewed";
    default:
      return unreachable(state);
  }
}

/** A count of reviews, singular for one. */
export function browseReviewsText(reviews: number): string {
  return `${reviews} ${reviews === 1 ? "review" : "reviews"}`;
}

/** What a state means, for the detail. */
export function browseStateDetailText(state: BrowseState, nowMs: number): string {
  switch (state.kind) {
    case "unsupported":
      return "Shuhari can't show this card.";
    case "suspended":
      return "Suspended: Shuhari doesn't show it.";
    case "anki":
      return "Its deck hasn't been handed over: Anki schedules it, not Shuhari.";
    case "new":
      return "New: never reviewed.";
    case "reset":
      return "Reset to new: reviewed before, starts over.";
    case "learning":
      return "Learning: in its first day.";
    case "relearning":
      return "Relearning: failed, coming back soon.";
    case "scheduled":
      if (state.due_at_ms === undefined) {
        return "Not due for a century.";
      }
      return state.due_at_ms <= nowMs ? "Due now." : `Due ${timeLocalText(state.due_at_ms, nowMs)}.`;
    case "unscheduled":
      return "Reviewed, but not scheduled: no model is in use, or its history can't be used.";
    default:
      return unreachable(state);
  }
}

const GRADE_NAMES = ["Again", "Hard", "Good", "Easy"] as const;

/** One history entry: where it came from and how it was answered. */
export function browseReviewText(review: BrowseReview): string {
  const grade = review.grade === undefined ? undefined : GRADE_NAMES[review.grade - 1];
  switch (review.source) {
    case "anki":
      switch (review.role) {
        case "review":
          return `Anki: ${grade ?? "no grade"}`;
        case "cram":
          return "Anki: filtered-deck review, not used";
        case "reset":
          return "Anki: reset";
        case "ungraded":
          return "Anki: rescheduled, not used";
        default:
          return unreachable(review.role);
      }
    case "shuhari": {
      const marks = [
        review.stuck && grade !== undefined ? "stuck" : undefined,
        review.guessed ? "guess" : undefined,
        review.corrected ? "corrected" : undefined,
      ].filter((mark) => mark !== undefined);
      const answer = grade ?? (review.stuck ? "I'm stuck" : "no grade");
      return marks.length === 0 ? `Shuhari: ${answer}` : `Shuhari: ${answer} (${marks.join(", ")})`;
    }
    default:
      return unreachable(review);
  }
}

/** The predicted recall now, as a percentage. */
export function browseRecallText(recall: number): string {
  return `${Math.round(recall * 100)}% recall now`;
}
