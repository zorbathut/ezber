import type { ReviewFrame } from "./review-screen";

/** What the card frame needs of the page, over frames of type `E`. */
export type CardFrameDom<E> = {
  /** Makes a frame for `document`, puts it into the host and calls `loaded` on its load event; a `hidden` one goes beneath the frame on show, inert. */
  insert(document: string, hidden: boolean, loaded: () => void): E;
  /** Makes a frame the one on show: on top, reachable. */
  reveal(frame: E): void;
  /** Takes a frame out of the host, with its load listener. */
  remove(frame: E): void;
  /** Calls `run` at the next animation frame with its time; returns a function that cancels it. */
  frameNext(run: (timeStamp: number) => void): () => void;
};

export type CardFrameSwap = {
  /** Puts `frame`'s document on show, unless it is already on show or on its way. */
  show(frame: ReviewFrame): void;
  /** Takes every frame down; nothing reports after. */
  destroy(): void;
};

type Slot<E> = {
  readonly frame: E;
  readonly generation: number;
  /** Whether the document has been reported on show; a frame reports once, though it load again (a link followed inside the card). */
  reported: boolean;
  /** Cancels the animation frame the slot waits for, if any. */
  cancel: (() => void) | undefined;
};

/**
 * The card frame's documents: one frame on show and at most one loading. The first document goes on show at once and is reported at the animation frame after its load, when it is first painted. Each later one loads in a frame of its own beneath the one on show (painted there, not hidden from rendering, so that its layout and its images' decoding happen while it is covered) and replaces it at the second animation frame after its load, the first having painted it beneath; it is reported at that second frame, the moment it went on show. A document that comes before the one loading went on show replaces it, which never reports.
 */
export function cardFrameSwapCreate<E>(dom: CardFrameDom<E>, onShown: (generation: number, timeStamp: number) => void): CardFrameSwap {
  let shown: Slot<E> | undefined;
  let pending: Slot<E> | undefined;
  let destroyed = false;

  function drop(slot: Slot<E>): void {
    slot.cancel?.();
    slot.cancel = undefined;
    dom.remove(slot.frame);
  }

  function slotCreate(document: string, generation: number, hidden: boolean, loaded: (slot: Slot<E>) => void): Slot<E> {
    let created: Slot<E> | undefined;
    const frame = dom.insert(document, hidden, () => {
      if (created === undefined) {
        throw new Error("bug: a card frame loaded before it was put in");
      }
      loaded(created);
    });
    created = { frame, generation, reported: false, cancel: undefined };
    return created;
  }

  function shownFirst(slot: Slot<E>): void {
    if (slot !== shown || slot.reported || slot.cancel !== undefined) {
      return;
    }
    slot.cancel = dom.frameNext((timeStamp) => {
      slot.cancel = undefined;
      slot.reported = true;
      dom.reveal(slot.frame);
      onShown(slot.generation, timeStamp);
    });
  }

  function pendingLoaded(slot: Slot<E>): void {
    if (slot !== pending || slot.cancel !== undefined) {
      return;
    }
    slot.cancel = dom.frameNext(() => {
      slot.cancel = dom.frameNext((timeStamp) => {
        slot.cancel = undefined;
        if (shown !== undefined) {
          drop(shown);
        }
        shown = slot;
        pending = undefined;
        slot.reported = true;
        dom.reveal(slot.frame);
        onShown(slot.generation, timeStamp);
      });
    });
  }

  return {
    show({ document, generation }) {
      if (destroyed) {
        throw new Error("bug: a document was given to a card frame already taken down");
      }
      if ((pending ?? shown)?.generation === generation) {
        // The view rendered again for something other than the document: a guess mark, a busy flag.
        return;
      }
      if (pending !== undefined) {
        drop(pending);
        pending = undefined;
      }
      if (shown === undefined || !shown.reported) {
        // Nothing has been on show yet to keep up meanwhile.
        if (shown !== undefined) {
          drop(shown);
        }
        shown = slotCreate(document, generation, false, shownFirst);
        return;
      }
      pending = slotCreate(document, generation, true, pendingLoaded);
    },
    destroy() {
      destroyed = true;
      for (const slot of [pending, shown]) {
        if (slot !== undefined) {
          drop(slot);
        }
      }
      pending = undefined;
      shown = undefined;
    },
  };
}
