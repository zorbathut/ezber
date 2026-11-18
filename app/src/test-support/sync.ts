// Test data: where syncing stands as the app sends it, with the fields a test cares about overridden.

import type { SyncState } from "../generated/ipc";

/** Set up with a server over HTTPS, nothing under way, no round yet. */
export function syncStateFixture(overrides: Partial<SyncState> = {}): SyncState {
  return {
    config: { kind: "set-up", server_url: "https://sync.example.org", user: "owner", unencrypted: false },
    pushing: false,
    warnings: [],
    events_unknown: 0,
    generation: 0,
    password_needed: false,
    ...overrides,
  };
}

/** Not set up. */
export function syncStateNone(): SyncState {
  return syncStateFixture({ config: { kind: "none" } });
}
