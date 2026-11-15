import { describe, expect, it } from "vitest";
import { type BackButtonListener, backButtonListen } from "./back-button";

/** A registration the test resolves or rejects when it chooses, as the platform's does in its own time. */
function registration() {
  const events: string[] = [];
  let resolve: (listener: BackButtonListener) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  const register = (handler: () => void) => {
    events.push("register");
    handlers.push(handler);
    return new Promise<BackButtonListener>((resolveNow, rejectNow) => {
      resolve = resolveNow;
      reject = rejectNow;
    });
  };
  const handlers: (() => void)[] = [];
  const listener: BackButtonListener = {
    unregister: async () => {
      events.push("unregister");
    },
  };
  return { events, handlers, register, resolve: () => resolve(listener), reject: (error: unknown) => reject(error) };
}

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("backButtonListen", () => {
  it("calls back on each press and unregisters when stopped", async () => {
    const r = registration();
    let presses = 0;
    const stop = backButtonListen(
      r.register,
      () => (presses += 1),
      (error) => expect.fail(String(error)),
    );
    r.resolve();
    await settle();
    r.handlers[0]?.();
    r.handlers[0]?.();
    expect(presses).toBe(2);
    stop();
    await settle();
    expect(r.events).toEqual(["register", "unregister"]);
  });

  it("unregisters a registration that completes only after it was stopped", async () => {
    const r = registration();
    const stop = backButtonListen(
      r.register,
      () => expect.fail("pressed"),
      (error) => expect.fail(String(error)),
    );
    stop();
    await settle();
    expect(r.events).toEqual(["register"]);
    r.resolve();
    await settle();
    expect(r.events).toEqual(["register", "unregister"]);
  });

  it("reports a registration that fails, and stopping then does nothing", async () => {
    const r = registration();
    const errors: unknown[] = [];
    const stop = backButtonListen(
      r.register,
      () => undefined,
      (error) => errors.push(error),
    );
    r.reject(new Error("test-refused"));
    await settle();
    expect(errors).toHaveLength(1);
    stop();
    await settle();
    expect(r.events).toEqual(["register"]);
  });
});
