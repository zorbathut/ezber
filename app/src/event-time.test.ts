import { describe, expect, it } from "vitest";
import { eventTime } from "./event-time";

describe("eventTime", () => {
  it("is now less the event's age on the monotonic clock", () => {
    expect(eventTime(1_000, 1_700_000_000_000, 1_250)).toBe(1_700_000_000_000 - 250);
  });

  it("gives the nearest whole millisecond for the sub-millisecond timeStamps Chromium's WebView gives", () => {
    // 250.4 ms ago is 0.6 ms past a whole millisecond: rounded up, where truncating would go down.
    expect(eventTime(1_000, 1_700_000_000_000, 1_250.4)).toBe(1_700_000_000_000 - 250);
    // 250.6 ms ago is 0.4 ms past one: rounded down, where taking the ceiling would go up.
    expect(eventTime(1_000, 1_700_000_000_000, 1_250.6)).toBe(1_700_000_000_000 - 251);
  });

  it("is never later than now, for an event stamped after the monotonic clock was read", () => {
    expect(eventTime(1_300, 1_700_000_000_000, 1_250)).toBe(1_700_000_000_000);
  });
});
