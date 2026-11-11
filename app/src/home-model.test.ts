import { describe, expect, it } from "vitest";
import type { Status } from "./generated/ipc";
import { homeNotices, importPathInitial, latestOnly, modelSourceText, settingsParse, shellQuote, timeLocalText } from "./home-model";

const SETTINGS = { recall_threshold: 0.85, reshow_gap_ms: 60_000 };

const STATUS: Status = {
  unsupported: [],
  conflicts_kept: 0,
  conflicts_dropped: 0,
  decks: [],
  cards_left: [],
  decks_missing: [],
  models_unusable: [],
  settings: SETTINGS,
  settings_unusable: [],
  reviews: 0,
  reviews_scripted: 0,
  cards_excluded: [],
  notices: [],
  events_unknown: 0,
  events_unreadable: [],
  outlook: { kind: "nothing", now_ms: 0, eligible: 0, new_available: 0, anomalies: [], cards_excluded: 0 },
};

describe("the settings form", () => {
  it("sends only what changed, the gap in milliseconds", () => {
    expect(settingsParse("0.9", "60", SETTINGS)).toEqual({ ok: true, request: { recall_threshold: 0.9 } });
    expect(settingsParse("0.85", "90.5", SETTINGS)).toEqual({ ok: true, request: { reshow_gap_ms: 90_500 } });
    expect(settingsParse(" .8 ", "0", SETTINGS)).toEqual({ ok: true, request: { recall_threshold: 0.8, reshow_gap_ms: 0 } });
  });

  it("refuses what is not a threshold strictly between 0 and 1 or a number of seconds, and a form that changes nothing", () => {
    for (const [threshold, gap] of [
      ["1", "60"],
      ["0", "60"],
      ["high", "60"],
      ["0.9", "-5"],
      ["0.9", "a minute"],
      ["", "60"],
      ["0.85", "60"],
    ] as const) {
      const parsed = settingsParse(threshold, gap, SETTINGS);
      expect(parsed.ok, `${threshold} / ${gap}`).toBe(false);
      expect(!parsed.ok && parsed.message.length > 0).toBe(true);
    }
  });
});

describe("the home screen's figures", () => {
  it("suggests the collection imported last, else the default one", () => {
    const info = { version: "0", data_dir: "/d", debug: true, warnings: [], collection_path_default: "/home/u/collection.anki2" };
    expect(importPathInitial(undefined, info)).toBe("/home/u/collection.anki2");
    const imported = { event_id: "e", time_ms: 0, source_path: "/elsewhere/c.anki2", snapshot_sha256: "s", rows_cards: 0, rows_notes: 0, rows_revlog: 0 };
    const withImport = { ...STATUS, import_latest: { ...imported, revlog_new: 0, revlog_changed: 0, revlog_vanished: 0, revlog_reappeared: 0 } };
    expect(importPathInitial(withImport, info)).toBe("/elsewhere/c.anki2");
    expect(importPathInitial(undefined, { ...info, collection_path_default: undefined })).toBe("");
  });

  it("shows a time today without its date and another day's with it", () => {
    const now = new Date(2026, 10, 11, 12, 0, 0).getTime();
    const later = timeLocalText(now + 3_600_000, now);
    const tomorrow = timeLocalText(now + 86_400_000, now);
    expect(later.length).toBeGreaterThan(0);
    expect(tomorrow.length).toBeGreaterThan(later.length);
  });

  it("lists every kind of notice, one line each, and nothing for a clean status", () => {
    expect(homeNotices(STATUS)).toEqual([]);
    const noisy: Status = {
      ...STATUS,
      cards_excluded: [{ card_id: "anki:1", reason: "r" }],
      notices: [{ event_id: "e1", reason: "r" }],
      events_unreadable: [{ seq: 4, event_id: "e4", kind: "review", reason: "r" }],
      events_unknown: 2,
      settings_unusable: [{ event_id: "e5", reason: "r" }],
      models_unusable: [{ event_id: "e6", reason: "r" }],
      cards_left: [{ card_id: "anki:2", deck_id: 7 }],
      decks_missing: [8],
      media: { files: 1, bytes: 1, missing: ["m.png"], skipped: [{ name: "link", kind: "symlink" }] },
      outlook: {
        kind: "nothing",
        now_ms: 0,
        eligible: 0,
        new_available: 0,
        cards_excluded: 0,
        anomalies: [{ card_id: "anki:3", kind: "review-after-now", time_ms: 2, now_ms: 1 }],
      },
    };
    const lines = homeNotices(noisy);
    expect(lines).toHaveLength(11);
    expect(new Set(lines).size).toBe(11);
  });
});

describe("the home screen's helpers", () => {
  it("quote a path for a shell so it can be pasted as one argument", () => {
    expect(shellQuote("/home/u/data")).toBe("'/home/u/data'");
    expect(shellQuote("/home/u/my data")).toBe("'/home/u/my data'");
    expect(shellQuote("/x/it's")).toBe("'/x/it'\\''s'");
  });

  it("name every model source, an unknown one by its word", () => {
    const texts = [modelSourceText("fit"), modelSourceText("frozen-file"), modelSourceText("default"), modelSourceText({ other: "dreamed" })];
    expect(new Set(texts).size).toBe(4);
    expect(texts[3]).toContain("dreamed");
  });

  it("keep only the latest of overlapping requests", async () => {
    const latest = latestOnly();
    const first = latest.begin();
    const second = latest.begin();
    expect(latest.isLatest(first)).toBe(false);
    expect(latest.isLatest(second)).toBe(true);
  });
});
