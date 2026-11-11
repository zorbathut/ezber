import { describe, expect, it } from "vitest";
import { focusLapsesCreate } from "./focus-lapses";

describe("focus lapses", () => {
  it("records nothing while no card is up", () => {
    const lapses = focusLapsesCreate(false);
    lapses.awaySet(true, 1);
    lapses.awaySet(false, 2);
    expect(lapses.pending().lapses).toEqual([]);
  });

  it("opens a lapse at the card's shown time when the window is already away then", () => {
    const lapses = focusLapsesCreate(false);
    lapses.awaySet(true, 100);
    lapses.start(500);
    lapses.awaySet(false, 9_000);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 500, regained_ms: 9_000 }]);
  });

  it("knows the window was away from the start", () => {
    const lapses = focusLapsesCreate(true);
    lapses.start(500);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 500 }]);
  });

  it("counts blur and a hidden page as one state, so overlapping reports make one lapse", () => {
    const lapses = focusLapsesCreate(false);
    lapses.start(0);
    lapses.awaySet(true, 10);
    lapses.awaySet(true, 11);
    lapses.awaySet(false, 20);
    lapses.awaySet(false, 21);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 10, regained_ms: 20 }]);
  });

  it("counts the card covered by our own view as a lapse, merged with any focus loss meanwhile", () => {
    const lapses = focusLapsesCreate(false);
    lapses.start(0);
    lapses.coveredSet(true, 100);
    lapses.awaySet(true, 150);
    lapses.coveredSet(false, 200);
    expect(lapses.pending().lapses, "still away: the lapse goes on").toEqual([{ lost_ms: 100 }]);
    lapses.awaySet(false, 300);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 100, regained_ms: 300 }]);
  });

  it("gives the lapses since the last step, an open one without its regain, and each only once", () => {
    const lapses = focusLapsesCreate(false);
    lapses.start(0);
    lapses.awaySet(true, 10);
    lapses.awaySet(false, 20);
    lapses.awaySet(true, 30);
    const first = lapses.pending();
    expect(first.lapses).toEqual([{ lost_ms: 10, regained_ms: 20 }, { lost_ms: 30 }]);
    lapses.commit(first);
    expect(lapses.pending().lapses).toEqual([]);
    lapses.awaySet(false, 40);
    expect(lapses.pending().lapses, "the open lapse was reported without a regain; its regain is not reported again").toEqual([]);
    lapses.awaySet(true, 50);
    lapses.awaySet(false, 60);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 50, regained_ms: 60 }]);
  });

  it("keeps what a failed step did not send, and what arrives while a step is in flight", () => {
    const lapses = focusLapsesCreate(false);
    lapses.start(0);
    lapses.awaySet(true, 10);
    lapses.awaySet(false, 20);
    const sent = lapses.pending();
    lapses.awaySet(true, 30);
    lapses.awaySet(false, 40);
    lapses.commit(sent);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 30, regained_ms: 40 }]);
  });

  it("does not report twice a lapse sent open that closes while its step is in flight", () => {
    const lapses = focusLapsesCreate(false);
    lapses.start(0);
    lapses.awaySet(true, 10);
    const sent = lapses.pending();
    expect(sent.lapses).toEqual([{ lost_ms: 10 }]);
    lapses.awaySet(false, 15);
    lapses.commit(sent);
    expect(lapses.pending().lapses).toEqual([]);
  });

  it("forgets the lapses when the card goes down, but not whether the window is away", () => {
    const lapses = focusLapsesCreate(false);
    lapses.start(0);
    lapses.awaySet(true, 10);
    lapses.stop();
    expect(lapses.pending().lapses).toEqual([]);
    lapses.start(50);
    expect(lapses.pending().lapses).toEqual([{ lost_ms: 50 }]);
  });
});
