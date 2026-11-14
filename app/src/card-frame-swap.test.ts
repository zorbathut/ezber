import { describe, expect, it } from "vitest";
import { type CardFrameDom, cardFrameSwapCreate } from "./card-frame-swap";

type FakeFrame = { readonly document: string; hidden: boolean; inHost: boolean; readonly loaded: () => void };

/** The card frame over a fake host and a fake animation-frame clock: `load` fires a frame's load event, `tick` runs the animation frame at a time. */
function scene() {
  const frames: FakeFrame[] = [];
  let callbacks: { run: (timeStamp: number) => void; cancelled: boolean }[] = [];
  const shown: { generation: number; timeStamp: number }[] = [];
  const dom: CardFrameDom<FakeFrame> = {
    insert(document, hidden, loaded) {
      const frame = { document, hidden, inHost: true, loaded };
      frames.push(frame);
      return frame;
    },
    reveal(frame) {
      frame.hidden = false;
    },
    remove(frame) {
      frame.inHost = false;
    },
    frameNext(run) {
      const callback = { run, cancelled: false };
      callbacks.push(callback);
      return () => {
        callback.cancelled = true;
      };
    },
  };
  const swap = cardFrameSwapCreate(dom, (generation, timeStamp) => shown.push({ generation, timeStamp }));
  const inHost = () => frames.filter((frame) => frame.inHost);
  return {
    swap,
    shown,
    inHost,
    /** The documents of the frames in the host, the hidden ones marked. */
    host: () => inHost().map((frame) => (frame.hidden ? `(${frame.document})` : frame.document)),
    load(document: string) {
      const frame = frames.find((candidate) => candidate.document === document);
      if (frame === undefined) {
        throw new Error(`no frame was made for ${document}`);
      }
      frame.loaded();
    },
    tick(timeStamp: number) {
      const due = callbacks;
      callbacks = [];
      for (const callback of due) {
        if (!callback.cancelled) {
          callback.run(timeStamp);
        }
      }
    },
    created: () => frames.length,
    pendingCallbacks: () => callbacks.filter((callback) => !callback.cancelled).length,
  };
}

describe("the card frame", () => {
  it("shows the first document at once and reports it at the animation frame after its load", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    expect(s.host()).toEqual(["q1"]);
    s.tick(5);
    expect(s.shown, "nothing is reported before the load").toEqual([]);
    s.load("q1");
    s.tick(16);
    expect(s.shown).toEqual([{ generation: 1, timeStamp: 16 }]);
  });

  it("makes no new frame for the document it already has, however often the view renders it", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.tick(16);
    s.swap.show({ document: "q1", generation: 1 });
    s.swap.show({ document: "q1", generation: 1 });
    expect(s.created()).toBe(1);
    s.swap.show({ document: "a1", generation: 2 });
    s.swap.show({ document: "a1", generation: 2 });
    expect(s.created(), "nor for the one it is loading").toBe(2);
  });

  it("keeps the frame on show while the next loads beneath it, and swaps them the animation frame after the next one was first painted", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.tick(16);
    s.swap.show({ document: "a1", generation: 2 });
    expect(s.host()).toEqual(["q1", "(a1)"]);
    s.tick(33);
    expect(s.host(), "still loading").toEqual(["q1", "(a1)"]);
    s.load("a1");
    s.tick(50);
    expect(s.host(), "painted beneath the question in this frame").toEqual(["q1", "(a1)"]);
    expect(s.shown).toHaveLength(1);
    s.tick(66);
    expect(s.host()).toEqual(["a1"]);
    expect(s.shown.at(-1), "the moment the answer went on show, not its load").toEqual({ generation: 2, timeStamp: 66 });
    expect(s.pendingCallbacks()).toBe(0);
  });

  it("drops a document superseded before it went on show: at most one frame on show and one loading, and the dropped one never reports", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.tick(16);
    s.swap.show({ document: "a1", generation: 2 });
    s.swap.show({ document: "u1", generation: 3 });
    expect(s.host()).toEqual(["q1", "(u1)"]);
    s.load("a1");
    s.tick(33);
    s.tick(50);
    expect(s.shown, "the late load of a dropped frame").toHaveLength(1);
    // Superseded after its load, between the paint beneath and the swap.
    s.load("u1");
    s.tick(66);
    s.swap.show({ document: "q2", generation: 4 });
    s.tick(83);
    expect(s.host()).toEqual(["q1", "(q2)"]);
    expect(s.shown).toHaveLength(1);
    s.load("q2");
    s.tick(100);
    s.tick(116);
    expect(s.host()).toEqual(["q2"]);
    expect(s.shown.map((report) => report.generation)).toEqual([1, 4]);
  });

  it("replaces a first document still loading rather than keeping a blank frame over the next", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.swap.show({ document: "u1", generation: 2 });
    expect(s.host()).toEqual(["u1"]);
    s.load("q1");
    s.load("u1");
    s.tick(16);
    expect(s.shown).toEqual([{ generation: 2, timeStamp: 16 }]);
  });

  it("reports each document once, though its frame load again (a link followed inside the card)", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.tick(16);
    s.load("q1");
    s.tick(33);
    s.swap.show({ document: "a1", generation: 2 });
    s.load("a1");
    s.tick(50);
    s.tick(66);
    s.load("a1");
    s.tick(83);
    s.tick(100);
    expect(s.shown.map((report) => report.generation)).toEqual([1, 2]);
  });

  it("reports a first document once though its frame load twice before the next animation frame, and leaves nothing waiting once destroyed", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.load("q1");
    expect(s.pendingCallbacks()).toBe(1);
    s.tick(16);
    expect(s.shown).toEqual([{ generation: 1, timeStamp: 16 }]);
    const t = scene();
    t.swap.show({ document: "q1", generation: 1 });
    t.load("q1");
    t.load("q1");
    t.swap.destroy();
    expect(t.pendingCallbacks(), "every animation frame asked for is cancelled").toBe(0);
  });

  it("swaps once though the next frame load twice before it goes on show", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.tick(16);
    s.swap.show({ document: "a1", generation: 2 });
    s.load("a1");
    s.tick(33);
    s.load("a1");
    s.tick(50);
    s.tick(66);
    s.tick(83);
    expect(s.host()).toEqual(["a1"]);
    expect(s.shown.map((report) => report.generation)).toEqual([1, 2]);
  });

  it("takes every frame down when destroyed, and nothing reports after", () => {
    const s = scene();
    s.swap.show({ document: "q1", generation: 1 });
    s.load("q1");
    s.tick(16);
    s.swap.show({ document: "a1", generation: 2 });
    s.load("a1");
    s.swap.destroy();
    expect(s.inHost()).toEqual([]);
    s.tick(33);
    s.tick(50);
    expect(s.shown).toHaveLength(1);
    expect(() => s.swap.show({ document: "q2", generation: 3 })).toThrow();
  });
});
