// Test data: a deck import's plan and an import's summary as the core sends them, with the fields a test cares about overridden.

import type { DeckImportPlan, ImportSummary } from "../generated/ipc";

/** One existing, handed-over deck gaining a card, nothing else. */
export function deckImportPlanFixture(overrides: Partial<DeckImportPlan> = {}): DeckImportPlan {
  return {
    package_path: "/home/u/deck.apkg",
    package_file_name: "deck.apkg",
    package_sha256: "a".repeat(64),
    base_import_event_id: "e-base",
    remove_missing: false,
    decks: [{ package_deck_id: 17, deck_id: 17, name: "Türkçe", state: "handed-over" }],
    notetypes_added: [],
    notetypes_changed: [],
    notes_added: 1,
    notes_changed: 0,
    notes_removed: 0,
    cards_added: 1,
    cards_removed: 0,
    cards_missing: [],
    cards_missing_more: 0,
    cards_support_changed: 0,
    media_added: 0,
    revlog_not_imported: 0,
    ...overrides,
  };
}

/** An Anki collection's import made on this device. */
export function importSummaryFixture(overrides: Partial<ImportSummary> = {}): ImportSummary {
  return {
    event_id: "e-import",
    made_here: true,
    time_ms: 0,
    source_path: "/home/u/collection.anki2",
    snapshot_sha256: "s",
    rows_cards: 6,
    rows_notes: 6,
    rows_revlog: 2,
    revlog_new: 0,
    revlog_changed: 0,
    revlog_vanished: 0,
    revlog_reappeared: 0,
    media_files: 0,
    media_referenced: 0,
    media_missing: 0,
    media_skipped: 0,
    media_stored_new: 0,
    ...overrides,
  };
}
