// Test data: a listed card, a search's answer and a card in full as the core sends them, with the fields a test cares about overridden.

import type { BrowseCard, BrowseFound, BrowseRow } from "../generated/ipc";

/** A learned card of a handed-over deck, due at a fixed moment. */
export function browseRowFixture(overrides: Partial<BrowseRow> = {}): BrowseRow {
  return {
    card_id: "anki:1",
    deck: "Türkçe",
    question: "kitap",
    answer: "book",
    reviews: 2,
    state: { kind: "scheduled", due_at_ms: 1_800_000_000_000 },
    ...overrides,
  };
}

export function browseFoundFixture(rows: readonly BrowseRow[], total: number = rows.length): BrowseFound {
  return { rows: [...rows], total };
}

/** The same card in full: two sides with a picture's URL, an Anki review and a Shuhari review corrected to a guess. */
export function browseCardFixture(overrides: Partial<BrowseCard> = {}): BrowseCard {
  return {
    card_id: "anki:1",
    deck: "Türkçe",
    notetype: "Basic",
    tags: ["vocab"],
    fields: [
      { name: "Front", text: "kitap" },
      { name: "Back", text: "book" },
    ],
    sides: {
      question_document: "<!doctype html><p>kitap</p>",
      answer_document: '<!doctype html><p>kitap</p><img src="shuharimedia://localhost/abc/book.jpg">',
      question_sounds: [],
      answer_sounds: [],
    },
    reviews: 2,
    state: { kind: "scheduled", due_at_ms: 1_800_000_000_000 },
    history: [
      { source: "anki", time_ms: 1_700_000_000_000, grade: 3, kind: 1, role: "review" },
      { source: "shuhari", time_ms: 1_790_000_000_000, grade: 3, stuck: false, guessed: true, corrected: true },
    ],
    anki_rows_dropped: 0,
    prediction: { recall_now: 0.9, due_at_ms: 1_800_000_000_000 },
    ...overrides,
  };
}
