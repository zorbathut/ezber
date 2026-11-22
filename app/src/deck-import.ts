// Home's "Import a deck file" section: where it stands, what it may do, and its wording. The core plans and imports; this decides only what is on screen and when Import may act.

import type {
  DeckImportPlan,
  DeckImportPlanDeck,
  DeckImportPreview,
  DeckImportRun,
  DeckImportRunRequest,
  ImportSummary,
  ImportSummaryDeck,
} from "./generated/ipc";

/** What the section's fields hold: the package's path and whether the cards the file lacks are to be removed. */
export type DeckImportFields = { readonly path: string; readonly removeMissing: boolean };

/** Where the section stands. Each preview and run names the fields it was asked for, which the fields on screen may since have left. */
export type DeckImportState =
  | { readonly kind: "idle" }
  /** A preview asked for; `shown` is the preview on screen meanwhile, if any, which cannot act. */
  | { readonly kind: "previewing"; readonly fields: DeckImportFields; readonly shown: DeckImportPreview | undefined }
  | { readonly kind: "previewed"; readonly fields: DeckImportFields; readonly preview: DeckImportPreview }
  | { readonly kind: "importing"; readonly plan: DeckImportPlan }
  | { readonly kind: "done"; readonly run: DeckImportRun }
  /** A preview or a run failed, with the error as one line. */
  | { readonly kind: "refused"; readonly message: string };

export type DeckImportSection = { readonly fields: DeckImportFields; readonly state: DeckImportState };

export const DECK_IMPORT_INITIAL: DeckImportSection = { fields: { path: "", removeMissing: false }, state: { kind: "idle" } };

/** What the section shows: its state, with a preview whose fields the user has since changed told apart as `stale`. */
export type DeckImportPhase = "idle" | "previewing" | "previewed" | "stale" | "importing" | "done" | "refused";

function fieldsSame(a: DeckImportFields, b: DeckImportFields): boolean {
  return a.path === b.path && a.removeMissing === b.removeMissing;
}

export function deckImportPhase(section: DeckImportSection): DeckImportPhase {
  const { state } = section;
  if (state.kind === "previewed" && !fieldsSame(state.fields, section.fields)) {
    return "stale";
  }
  return state.kind;
}

/** The preview on screen: the one made, or while another is asked for, the one before it; none once it is stale. */
export function deckImportPreviewShown(section: DeckImportSection): DeckImportPreview | undefined {
  const { state } = section;
  switch (state.kind) {
    case "previewed":
      return deckImportPhase(section) === "stale" ? undefined : state.preview;
    case "previewing":
      return state.shown !== undefined && state.shown.plan.package_path === section.fields.path ? state.shown : undefined;
    case "idle":
    case "importing":
    case "done":
    case "refused":
      return undefined;
    default: {
      const unknown: never = state;
      throw new Error(`unknown deck import state ${JSON.stringify(unknown)}`);
    }
  }
}

/** The run Import would send: only for a preview that changes something, made for exactly the fields on screen. Import acts only when there is one, so it never imports what the screen does not show. */
export function deckImportRunRequest(section: DeckImportSection): DeckImportRunRequest | undefined {
  const { state } = section;
  if (state.kind !== "previewed" || state.preview.kind !== "changes" || !fieldsSame(state.fields, section.fields)) {
    return undefined;
  }
  const { plan } = state.preview;
  return {
    package_path: plan.package_path,
    remove_missing: plan.remove_missing,
    package_sha256: plan.package_sha256,
    ...(plan.base_import_event_id === undefined ? {} : { base_import_event_id: plan.base_import_event_id }),
  };
}

/** Whether Preview may be asked for: a path given, and no preview or import under way. */
export function deckImportPreviewOffered(section: DeckImportSection): boolean {
  return section.fields.path.trim() !== "" && section.state.kind !== "previewing" && section.state.kind !== "importing";
}

function countText(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** How many cards the file lacks of the merged decks, listed or not. */
export function deckImportMissingCount(plan: DeckImportPlan): number {
  return plan.cards_missing.length + plan.cards_missing_more;
}

/** One package deck's fate, in a line. */
export function deckImportDeckText(deck: DeckImportPlanDeck): string {
  switch (deck.state) {
    case "created":
      return `${deck.name}: new; it will be created and scheduled by Ezber.`;
    case "handed-over":
      return `${deck.name}: already in the collection, scheduled by Ezber.`;
    case "not-handed-over":
      return `${deck.name}: already in the collection, not handed over; Ezber does not schedule its cards until it is (under Decks).`;
    case "not-created":
      return `${deck.name}: not in the collection, and no card of the file goes into it; it is not created.`;
    default: {
      const unknown: never = deck.state;
      throw new Error(`unknown deck state ${JSON.stringify(unknown)}`);
    }
  }
}

/** The plan's counts, in a line. Cards already in the collection are left as they are; it is their notes the file may change. */
export function deckImportCountsText(plan: DeckImportPlan): string {
  const parts = [countText(plan.cards_added, "card added", "cards added"), countText(plan.notes_changed, "note changed", "notes changed")];
  if (plan.cards_removed > 0) {
    parts.push(countText(plan.cards_removed, "card removed", "cards removed"));
  }
  return `${parts.join(", ")}.`;
}

/** What else the plan does, one line each: note types, cards shown differently because of them, media, and the file's own review log. */
export function deckImportDetailLines(plan: DeckImportPlan): string[] {
  const lines: string[] = [];
  for (const notetype of plan.notetypes_added) {
    lines.push(
      notetype.package_name_unused === undefined
        ? `Note type ${notetype.name} added.`
        : `Note type ${notetype.name} added; it is ${notetype.package_name_unused} in the file, a name another note type has.`,
    );
  }
  for (const notetype of plan.notetypes_changed) {
    lines.push(
      `Note type ${notetype.name} replaced by the file's, which ${countText(notetype.cards_other, "other card", "other cards")} of the collection also use${notetype.package_name_unused === undefined ? "" : `; its name in the file, ${notetype.package_name_unused}, is another note type's, so it keeps its own`}.`,
    );
  }
  if (plan.cards_support_changed > 0) {
    lines.push(
      `${countText(plan.cards_support_changed, "other card changes", "other cards change")} between shown and not shown, because a note type is replaced.`,
    );
  }
  if (plan.media_added > 0) {
    lines.push(`${countText(plan.media_added, "media file", "media files")} added.`);
  }
  if (plan.revlog_not_imported > 0) {
    lines.push(`The file's own review log (${countText(plan.revlog_not_imported, "row", "rows")}) is not imported.`);
  }
  return lines;
}

/** The heading over the cards the file lacks. */
export function deckImportMissingText(plan: DeckImportPlan): string {
  const count = deckImportMissingCount(plan);
  const one = count === 1;
  const fate = plan.remove_missing ? `${one ? "it" : "they"} will be removed, and any note left with no card` : `${one ? "it is" : "they are"} kept`;
  return `${countText(count, "card", "cards")} of ${plan.decks.length === 1 ? "this deck" : "these decks"} ${one ? "is" : "are"} not in the file; ${fate}:`;
}

/** The box that chooses to remove them. */
export function deckImportRemoveLabel(plan: DeckImportPlan): string {
  const count = deckImportMissingCount(plan);
  return count === 1 ? "Remove this card (its review history is kept)" : `Remove these ${count} cards (their review history is kept)`;
}

/** The Import button, saying what it does. */
export function deckImportButtonText(preview: DeckImportPreview): string {
  if (preview.kind === "nothing") {
    return "Import: nothing to change";
  }
  const { plan } = preview;
  const parts: string[] = [];
  const decksCreated = plan.decks.filter((deck) => deck.state === "created").length;
  if (decksCreated > 0) {
    parts.push(`create ${countText(decksCreated, "deck", "decks")}`);
  }
  if (plan.cards_added > 0) {
    parts.push(`add ${countText(plan.cards_added, "card", "cards")}`);
  }
  if (plan.notes_changed > 0) {
    parts.push(`change ${countText(plan.notes_changed, "note", "notes")}`);
  }
  if (plan.cards_removed > 0) {
    parts.push(`remove ${countText(plan.cards_removed, "card", "cards")}`);
  }
  const notetypes = plan.notetypes_added.length + plan.notetypes_changed.length;
  if (notetypes > 0) {
    parts.push(`add or replace ${countText(notetypes, "note type", "note types")}`);
  }
  if (plan.media_added > 0) {
    parts.push(`add ${countText(plan.media_added, "media file", "media files")}`);
  }
  return parts.length === 0 ? "Import" : `Import: ${parts.join(", ")}`;
}

/** Said in place of the plan's counts when the file changes nothing. */
export const DECK_IMPORT_NOTHING_TEXT = "Nothing to change: the collection already holds this file's cards as the file has them.";

/** What a deck import recorded, in a line: for the result and for the last import's summary. */
export function deckImportSummaryText(deck: ImportSummaryDeck): string {
  const parts = [
    countText(deck.cards_added, "card added", "cards added"),
    countText(deck.cards_removed, "card removed", "cards removed"),
    `notes ${deck.notes_added} added, ${deck.notes_changed} changed, ${deck.notes_removed} removed`,
  ];
  if (deck.decks_created > 0) {
    parts.push(countText(deck.decks_created, "deck created", "decks created"));
  }
  if (deck.notetypes_added + deck.notetypes_changed > 0) {
    parts.push(`note types ${deck.notetypes_added} added, ${deck.notetypes_changed} replaced`);
  }
  return parts.join("; ");
}

/** The result of a run, in a line. */
export function deckImportDoneText(run: DeckImportRun): string {
  switch (run.kind) {
    case "imported": {
      const deck = run.summary.deck_import;
      return deck === undefined ? `Imported ${run.plan.package_file_name}.` : `Imported ${deck.package_file_name}: ${deckImportSummaryText(deck)}.`;
    }
    case "nothing":
      return `Nothing was imported: ${run.plan.package_file_name} changes nothing in the collection.`;
    default: {
      const unknown: never = run;
      throw new Error(`unknown deck import run ${JSON.stringify(unknown)}`);
    }
  }
}

/** What the section says of where it stands, when the plan does not say it. */
export function deckImportPhaseText(phase: DeckImportPhase): string | undefined {
  switch (phase) {
    case "previewing":
      return "Reading the file…";
    case "importing":
      return "Importing…";
    case "stale":
      return "The path changed since the preview: preview again.";
    case "idle":
    case "previewed":
    case "done":
    case "refused":
      return undefined;
    default: {
      const unknown: never = phase;
      throw new Error(`unknown deck import phase ${JSON.stringify(unknown)}`);
    }
  }
}

/** The last import's media, in a line: a deck import holds the earlier import's files and the package's, where an Anki import holds its media folder's. */
export function importSummaryMediaText(last: ImportSummary): string {
  const count = (value: number | undefined) => (value === undefined ? "not recorded" : String(value));
  if (last.deck_import !== undefined) {
    return `${count(last.media_files)} files (the earlier import's and the file's, ${count(last.media_stored_new)} new); ${count(last.media_referenced)} referenced, ${count(last.media_missing)} missing`;
  }
  return `${count(last.media_files)} files; ${count(last.media_referenced)} referenced, ${count(last.media_missing)} missing, ${count(last.media_skipped)} skipped`;
}
