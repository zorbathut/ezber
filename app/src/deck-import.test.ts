import { describe, expect, it } from "vitest";
import {
  DECK_IMPORT_INITIAL,
  DECK_IMPORT_NOTHING_TEXT,
  type DeckImportSection,
  deckImportButtonText,
  deckImportCountsText,
  deckImportDeckText,
  deckImportDetailLines,
  deckImportDoneText,
  deckImportMissingText,
  deckImportPhase,
  deckImportPhaseText,
  deckImportPreviewOffered,
  deckImportPreviewShown,
  deckImportRemoveLabel,
  deckImportRunRequest,
  importSummaryMediaText,
} from "./deck-import";
import type { DeckImportPlan, DeckImportPreview, ImportSummary } from "./generated/ipc";
import { deckImportPlanFixture, importSummaryFixture } from "./test-support/deck-import";

const PATH = "/home/u/deck.apkg";

function previewed(plan: DeckImportPlan, kind: DeckImportPreview["kind"] = "changes"): DeckImportSection {
  const preview = { kind, plan } as const;
  return {
    fields: { path: plan.package_path, removeMissing: plan.remove_missing },
    state: { kind: "previewed", fields: { path: plan.package_path, removeMissing: plan.remove_missing }, preview },
  };
}

describe("the deck import section's states", () => {
  it("offers Import only for a preview that changes something, made for the fields on screen", () => {
    const plan = deckImportPlanFixture({ package_path: PATH });
    const section = previewed(plan);
    expect(deckImportPhase(section)).toBe("previewed");
    expect(deckImportRunRequest(section)).toEqual({
      package_path: PATH,
      remove_missing: false,
      package_sha256: plan.package_sha256,
      base_import_event_id: plan.base_import_event_id,
    });
    // The path edited since: stale, nothing shown, nothing to run.
    const edited = { ...section, fields: { ...section.fields, path: "/home/u/other.apkg" } };
    expect(deckImportPhase(edited)).toBe("stale");
    expect(deckImportPreviewShown(edited)).toBeUndefined();
    expect(deckImportRunRequest(edited)).toBeUndefined();
    expect(deckImportPhaseText("stale")).toBeTruthy();
    // The box ticked since, before its preview came: likewise.
    const ticked = { ...section, fields: { ...section.fields, removeMissing: true } };
    expect(deckImportPhase(ticked)).toBe("stale");
    expect(deckImportRunRequest(ticked)).toBeUndefined();
    // Nothing to change: shown, never run.
    const nothing = previewed(plan, "nothing");
    expect(deckImportPreviewShown(nothing)?.kind).toBe("nothing");
    expect(deckImportRunRequest(nothing)).toBeUndefined();
  });

  it("leaves the base out of the run for a store with no import", () => {
    const plan = deckImportPlanFixture({ package_path: PATH, base_import_event_id: undefined });
    expect(deckImportRunRequest(previewed(plan))).not.toHaveProperty("base_import_event_id");
  });

  it("keeps the preview on screen, inert, while the next for the same file is read, and offers no preview meanwhile", () => {
    const plan = deckImportPlanFixture({ package_path: PATH });
    const shown = { kind: "changes", plan } as const;
    const section: DeckImportSection = {
      fields: { path: PATH, removeMissing: true },
      state: { kind: "previewing", fields: { path: PATH, removeMissing: true }, shown },
    };
    expect(deckImportPhase(section)).toBe("previewing");
    expect(deckImportPreviewShown(section)).toEqual(shown);
    expect(deckImportRunRequest(section)).toBeUndefined();
    expect(deckImportPreviewOffered(section)).toBe(false);
    expect(deckImportPreviewShown({ ...section, fields: { path: "/other.apkg", removeMissing: true } })).toBeUndefined();
    expect(deckImportPreviewOffered({ ...section, state: { kind: "importing", plan } })).toBe(false);
  });

  it("offers a preview once a path is given and none is under way", () => {
    expect(deckImportPreviewOffered(DECK_IMPORT_INITIAL)).toBe(false);
    expect(deckImportPreviewOffered({ ...DECK_IMPORT_INITIAL, fields: { path: " ", removeMissing: false } })).toBe(false);
    const given = { ...DECK_IMPORT_INITIAL, fields: { path: PATH, removeMissing: false } };
    expect(deckImportPreviewOffered(given)).toBe(true);
    expect(deckImportPreviewOffered({ ...given, state: { kind: "refused", message: "m" } })).toBe(true);
    for (const kind of ["idle", "previewed", "done", "refused"] as const) {
      expect(deckImportPhaseText(kind)).toBeUndefined();
    }
    expect(deckImportPhaseText("previewing")).not.toBe(deckImportPhaseText("importing"));
  });
});

describe("the deck import section's wording", () => {
  it("tells a new deck from one already there, handed over or not, and one not created", () => {
    const texts = (["created", "handed-over", "not-handed-over", "not-created"] as const).map((state) =>
      deckImportDeckText({ package_deck_id: 1, deck_id: 1, name: "Türkçe", state }),
    );
    expect(new Set(texts).size).toBe(4);
    for (const text of texts) {
      expect(text).toContain("Türkçe");
    }
  });

  it("counts what is added, changed and removed, and the button says what Import does", () => {
    const plan = deckImportPlanFixture({ cards_added: 36, notes_changed: 2 });
    expect(deckImportCountsText(plan)).toContain("36");
    expect(deckImportCountsText(plan)).toContain("2");
    const button = deckImportButtonText({ kind: "changes", plan });
    expect(button).toContain("36");
    expect(button).not.toBe(deckImportButtonText({ kind: "changes", plan: { ...plan, cards_added: 1 } }));
    const removing = deckImportPlanFixture({ cards_added: 36, cards_removed: 3, remove_missing: true });
    expect(deckImportCountsText(removing)).not.toBe(deckImportCountsText({ ...removing, cards_removed: 0 }));
    expect(deckImportButtonText({ kind: "changes", plan: removing })).toContain("3");
    // A deck created and nothing else: the button still says it.
    const created = deckImportPlanFixture({ cards_added: 0, decks: [{ package_deck_id: 5, deck_id: 5, name: "Yeni", state: "created" }] });
    expect(deckImportButtonText({ kind: "changes", plan: created })).not.toBe(deckImportButtonText({ kind: "changes", plan: { ...created, decks: [] } }));
  });

  it("says nothing to change apart from any plan", () => {
    const plan = deckImportPlanFixture({ cards_added: 0, notes_changed: 0 });
    expect(deckImportButtonText({ kind: "nothing", plan })).not.toBe(deckImportButtonText({ kind: "changes", plan }));
    expect(DECK_IMPORT_NOTHING_TEXT).not.toBe(deckImportCountsText(plan));
  });

  it("lists the cards the file lacks with the box to remove them, saying whether they go", () => {
    const missing = [{ card_id: "anki:1", question: "ev" }];
    const kept = deckImportPlanFixture({ cards_missing: missing, cards_missing_more: 4 });
    const removed = { ...kept, remove_missing: true };
    expect(deckImportRemoveLabel(kept)).toContain("5");
    expect(deckImportRemoveLabel(removed)).toBe(deckImportRemoveLabel(kept));
    expect(deckImportMissingText(kept)).toContain("5");
    expect(deckImportMissingText(removed)).not.toBe(deckImportMissingText(kept));
  });

  it("says each detail of the plan once, and none for a plain one", () => {
    expect(deckImportDetailLines(deckImportPlanFixture())).toEqual([]);
    const lines = deckImportDetailLines(
      deckImportPlanFixture({
        notetypes_added: [{ id: 1, name: "Basic+", package_name_unused: "Basic", cards_other: 0 }],
        notetypes_changed: [{ id: 2, name: "Cloze", cards_other: 7 }],
        cards_support_changed: 3,
        media_added: 4,
        revlog_not_imported: 9,
      }),
    );
    expect(lines).toHaveLength(5);
    expect(new Set(lines).size).toBe(5);
  });

  it("says what a run did, and words a deck import's media for a package", () => {
    const plan = deckImportPlanFixture();
    const deck = {
      package_file_name: "deck.apkg",
      remove_missing: false,
      decks_created: 0,
      notes_added: 1,
      notes_changed: 0,
      notes_removed: 0,
      cards_added: 1,
      cards_removed: 0,
      notetypes_added: 0,
      notetypes_changed: 0,
    };
    const summary: ImportSummary = importSummaryFixture({ deck_import: deck, media_files: 3 });
    const imported = deckImportDoneText({ kind: "imported", summary, plan, warnings: [] });
    const nothing = deckImportDoneText({ kind: "nothing", plan });
    expect(imported).toContain("deck.apkg");
    expect(imported).not.toBe(nothing);
    const anki = importSummaryFixture({ media_files: 3 });
    expect(importSummaryMediaText(summary)).not.toBe(importSummaryMediaText(anki));
    expect(importSummaryMediaText(summary)).toContain("3");
  });
});
