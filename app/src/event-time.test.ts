import { describe, expect, it } from "vitest";
import { eventTime } from "./event-time";

describe("eventTime", () => {
  it("is now less the event's age on the monotonic clock", () => {
    expect(eventTime(1_000, 1_700_000_000_000, 1_250)).toBe(1_700_000_000_000 - 250);
  });

  it("gives whole milliseconds for the sub-millisecond timeStamps Chromium's WebView gives", () => {
    const time = eventTime(1_000.4567, 1_700_000_000_000, 1_250.0123);
    expect(Number.isInteger(time)).toBe(true);
    expect(time).toBe(1_700_000_000_000 - 250);
  });

  it("is never later than now, for an event stamped after the monotonic clock was read", () => {
    expect(eventTime(1_300, 1_700_000_000_000, 1_250)).toBe(1_700_000_000_000);
  });
});
