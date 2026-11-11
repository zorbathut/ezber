import type { FocusLapse } from "./generated/ipc";

/** What one step sends: the lapses, and what `commit` needs to know which of them were sent. */
export type FocusLapsesPending = {
  readonly lapses: readonly FocusLapse[];
  readonly closedCount: number;
  readonly openLostMs: number | undefined;
};

/**
 * The times the card on screen could not be seen, front-end clock, kept until a step reports them: each review step carries the lapses since the previous one, as the core expects. The card cannot be seen while the window is away (unfocused or hidden: one state, however many events report it) or while our own view covers it (the undo view). The window's state is followed at all times, so a card that comes up while the window is away starts with a lapse open at its shown time.
 *
 * A lapse still open when a step is sent goes without its regain time, and its regain is then not reported. A step takes `pending()` and, only once the core has accepted it, `commit`s that; a failed step leaves the lapses for the next one.
 */
export type FocusLapses = {
  /** The window became away (unfocused or hidden) or came back. Repeats of the same state change nothing. */
  awaySet(away: boolean, timeMs: number): void;
  /** Our own view covers the card, or stopped covering it. */
  coveredSet(covered: boolean, timeMs: number): void;
  /** The card is on screen from `timeMs` on: record its lapses from then. */
  start(timeMs: number): void;
  /** The card is down: forget its lapses. */
  stop(): void;
  pending(): FocusLapsesPending;
  commit(sent: FocusLapsesPending): void;
};

export function focusLapsesCreate(awayInitially: boolean): FocusLapses {
  let away = awayInitially;
  let covered = false;
  let tracking = false;
  let closed: FocusLapse[] = [];
  let open: { lostMs: number; reported: boolean } | undefined;

  /** Opens or closes the lapse after `away` or `covered` changed at `timeMs`. */
  function follow(timeMs: number): void {
    if (!tracking) {
      return;
    }
    const unseen = away || covered;
    if (unseen && open === undefined) {
      open = { lostMs: timeMs, reported: false };
    } else if (!unseen && open !== undefined) {
      if (!open.reported) {
        closed.push({ lost_ms: open.lostMs, regained_ms: timeMs });
      }
      open = undefined;
    }
  }

  return {
    awaySet(next, timeMs) {
      away = next;
      follow(timeMs);
    },
    coveredSet(next, timeMs) {
      covered = next;
      follow(timeMs);
    },
    start(timeMs) {
      tracking = true;
      closed = [];
      open = undefined;
      follow(timeMs);
    },
    stop() {
      tracking = false;
      covered = false;
      closed = [];
      open = undefined;
    },
    pending() {
      const lapses: FocusLapse[] = [...closed];
      const openLostMs = open !== undefined && !open.reported ? open.lostMs : undefined;
      if (openLostMs !== undefined) {
        lapses.push({ lost_ms: openLostMs });
      }
      return { lapses, closedCount: closed.length, openLostMs };
    },
    commit(sent) {
      closed.splice(0, sent.closedCount);
      if (sent.openLostMs === undefined) {
        return;
      }
      if (open !== undefined && open.lostMs === sent.openLostMs) {
        open.reported = true;
        return;
      }
      // The lapse sent open has closed meanwhile; the core has it as open-ended, so its closed copy is not sent again.
      const index = closed.findIndex((lapse) => lapse.lost_ms === sent.openLostMs);
      if (index >= 0) {
        closed.splice(index, 1);
      }
    },
  };
}
