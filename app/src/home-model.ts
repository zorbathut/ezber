import type {
  AppInfo,
  MediaSkipKind,
  ModelDue,
  ModelKind,
  ModelSource,
  SchedulerAnomalyKind,
  SettingsSetRequest,
  Status,
  StatusModel,
  StatusModelComparison,
  StatusModelFingerprint,
  StatusSettings,
} from "./generated/ipc";

export type SettingsParsed = { readonly ok: true; readonly request: SettingsSetRequest } | { readonly ok: false; readonly message: string };

const NUMBER = /^\s*\d+(\.\d+)?\s*$|^\s*\.\d+\s*$/;

/** The settings form's text as a request carrying only what changed. The form checks the shape; the core checks the range of what it accepts (and its refusal is shown). */
export function settingsParse(thresholdText: string, reshowGapSecondsText: string, current: StatusSettings): SettingsParsed {
  if (!NUMBER.test(thresholdText)) {
    return { ok: false, message: "The recall threshold must be a number between 0 and 1, such as 0.85." };
  }
  const threshold = Number(thresholdText);
  if (!(threshold > 0 && threshold < 1)) {
    return { ok: false, message: "The recall threshold must be between 0 and 1, both left out." };
  }
  if (!NUMBER.test(reshowGapSecondsText)) {
    return { ok: false, message: "The re-show gap must be a number of seconds, such as 60." };
  }
  const reshowGapMs = Math.round(Number(reshowGapSecondsText) * 1000);
  const request: SettingsSetRequest = {};
  if (threshold !== current.recall_threshold) {
    request.recall_threshold = threshold;
  }
  if (reshowGapMs !== current.reshow_gap_ms) {
    request.reshow_gap_ms = reshowGapMs;
  }
  if (request.recall_threshold === undefined && request.reshow_gap_ms === undefined) {
    return { ok: false, message: "Nothing changed." };
  }
  return { ok: true, request };
}

/** What the import field starts with: the collection imported last, or the default install's. */
export function importPathInitial(status: Status | undefined, info: AppInfo | undefined): string {
  return status?.import_latest?.source_path ?? info?.collection_path_default ?? "";
}

/** A moment as local time: the time alone if it is today, else with the date. */
export function timeLocalText(timeMs: number, nowMs: number): string {
  const time = new Date(timeMs);
  const sameDay = time.toDateString() === new Date(nowMs).toDateString();
  return sameDay ? time.toLocaleTimeString() : time.toLocaleString();
}

/** Everything in the status the user should know about beyond the main figures, one line each. */
export function homeNotices(status: Status): string[] {
  const lines: string[] = [];
  for (const problem of status.cards_excluded) {
    lines.push(`Card ${problem.card_id} is left out of scheduling: ${problem.reason}`);
  }
  if (status.outlook.kind !== "unavailable") {
    for (const anomaly of status.outlook.anomalies) {
      lines.push(`Card ${anomaly.card_id}: ${anomalyText(anomaly.kind)} after now; a clock may have stepped back.`);
    }
  }
  for (const notice of status.notices) {
    lines.push(
      `Review event ${notice.event_id}${notice.card_id === undefined ? "" : ` (card ${notice.card_id})`} is left out of the history: ${notice.reason}`,
    );
  }
  for (const unreadable of status.events_unreadable) {
    lines.push(`Event ${unreadable.seq} (${unreadable.kind}) cannot be read by this version: ${unreadable.reason}`);
  }
  if (status.events_unknown > 0) {
    lines.push(`${status.events_unknown} events are of kinds this version does not know (kept, not used).`);
  }
  for (const skipped of status.settings_unusable) {
    lines.push(`Settings event ${skipped.event_id} is skipped: ${skipped.reason}`);
  }
  for (const skipped of status.models_unusable) {
    lines.push(`Model event ${skipped.event_id} is skipped: ${skipped.reason}`);
  }
  for (const left of status.cards_left) {
    lines.push(`Card ${left.card_id} left handed-over deck ${left.deck_id}${left.to_deck_id === undefined ? " (deleted)" : ` for deck ${left.to_deck_id}`}.`);
  }
  for (const deckId of status.decks_missing) {
    lines.push(`Handed-over deck ${deckId} is no longer in the collection.`);
  }
  for (const name of status.media?.missing ?? []) {
    lines.push(`Media file ${name} is referenced by a card but missing.`);
  }
  for (const skipped of status.media?.skipped ?? []) {
    lines.push(`Media folder entry ${skipped.name} was skipped: ${skipKindText(skipped.kind)}.`);
  }
  return lines;
}

function unreachable(value: never): never {
  throw new Error(`unhandled case ${JSON.stringify(value)}`);
}

export function anomalyText(kind: SchedulerAnomalyKind): string {
  switch (kind) {
    case "review-after-now":
      return "its last review is";
    case "shown-after-now":
      return "it was last shown";
    default:
      return unreachable(kind);
  }
}

export function skipKindText(kind: MediaSkipKind): string {
  switch (kind) {
    case "symlink":
      return "a symbolic link (never followed)";
    case "directory":
      return "a directory";
    case "other":
      return "not a regular file";
    case "name-not-utf8":
      return "its name is not UTF-8";
    case "unknown":
      return "for a reason a later version recorded";
    default:
      return unreachable(kind);
  }
}

/** Where the model's parameters came from, in words. */
export function modelSourceText(source: ModelSource): string {
  if (typeof source === "object") {
    return `From a source this version does not know (${source.other})`;
  }
  switch (source) {
    case "fit":
      return "Fitted to your reviews";
    case "frozen-file":
      return "Frozen parameters";
    case "default":
      return "The library's default parameters";
    default:
      return unreachable(source);
  }
}

const MINUTE_MS = 60_000;
const DAY_MS = 86_400_000;

/** A duration in the largest unit that keeps it readable. */
export function durationText(ms: number): string {
  const minutes = ms / MINUTE_MS;
  if (minutes < 60) {
    return `${minutes.toFixed(0)} minutes`;
  }
  if (minutes < 24 * 60) {
    return `${(minutes / 60).toFixed(1)} hours`;
  }
  return `${(ms / DAY_MS).toFixed(1)} days`;
}

/** When a made-up card falls below a threshold, in words. */
export function modelDueText(due: ModelDue): string {
  switch (due.kind) {
    case "already-below":
      return "at once";
    case "after":
      return `after ${durationText(due.elapsed_ms)}`;
    case "not-within":
      return `not within ${durationText(due.horizon_ms)}`;
    default:
      return unreachable(due);
  }
}

/** The two kinds of fit, by what they predict. */
export function modelKindText(kind: ModelKind): string {
  if (typeof kind === "object") {
    return `a kind this version does not know (${kind.other})`;
  }
  switch (kind) {
    case "recall-keeps-falling":
      return "long-range recall keeps falling";
    case "recall-levels-off":
      return "long-range recall levels off";
    default:
      return unreachable(kind);
  }
}

/** A loss and its difference from another, with enough digits that two close losses never read as one. */
export function lossAgainstText(loss: number, other: number): string {
  const difference = loss - other;
  return `${loss.toFixed(6)} (${difference >= 0 ? "+" : ""}${difference.toExponential(2)} against ${other.toFixed(6)})`;
}

/** How the model in use was chosen, as far as its record says. */
export function modelChoiceText(model: StatusModel): string {
  if (model.source === "default") {
    return "Nothing was trained: these are the library's parameters, not a fit to your reviews.";
  }
  if (model.seed_count === undefined || model.loss === undefined) {
    return `Seed ${model.seed ?? "none"}; how many seeds were tried, and the fit's loss, are not recorded.`;
  }
  const over = model.training_targets === undefined ? "" : ` over ${model.training_targets} reviews`;
  return `Chosen from ${model.seed_count} seeds tried (seed ${model.seed ?? "?"}): log loss ${model.loss.toFixed(6)}${over}.`;
}

/** What the model says about fixed histories and the collection, ending with what the history cannot confirm. */
export function modelFingerprintLines(fingerprint: StatusModelFingerprint, threshold: number): string[] {
  const leftOut = [
    fingerprint.workload_cards_unusable > 0 ? `${fingerprint.workload_cards_unusable} are left out, as this model gives them no memory state` : "",
    fingerprint.workload_cards_capped > 0 ? `${fingerprint.workload_cards_capped} are counted only up to a cap, as they come due again at once` : "",
  ].filter((text) => text.length > 0);
  return [
    `Kind of fit: ${modelKindText(fingerprint.kind)}. Recall ${durationText(fingerprint.recall_after_ms)} after two passes ${durationText(fingerprint.two_passes_gap_ms)} apart: ${(100 * fingerprint.recall_after_two_passes).toFixed(0)}%.`,
    `A card passed on first sight comes due ${modelDueText(fingerprint.first_good_due)} (recall threshold ${threshold}); a mature card that lapses falls below ${(100 * fingerprint.lapse_threshold).toFixed(0)}% ${modelDueText(fingerprint.lapse_due)}.`,
    `About ${fingerprint.reviews_per_day.toFixed(1)} reviews a day over the next ${fingerprint.workload_days} days for the ${fingerprint.workload_cards} cards with a history, assuming every review is passed: a figure for comparing models, not a forecast${leftOut.length > 0 ? `; ${leftOut.join("; ")}` : ""}.`,
    "Predictions months or years ahead cannot be confirmed by your review history: fits that match it about equally well disagree about them.",
  ];
}

/** What is large enough to point out in the change between two models; empty when nothing is. */
export function modelChangeTexts(comparison: StatusModelComparison): string[] {
  return [
    comparison.kind_changed ? "it is the other kind of fit" : "",
    comparison.workload_change_large ? "the projected workload changes by more than a quarter" : "",
    comparison.first_good_due_change_large ? "a card passed on first sight comes due more than twice as soon or as late" : "",
  ].filter((text) => text.length > 0);
}

/** One line on another model compared with the model in use. */
export function modelComparisonText(what: string, comparison: StatusModelComparison | undefined, problem: string | undefined): string {
  if (comparison === undefined) {
    return `${what} cannot be compared with it: ${problem ?? "no reason given"}.`;
  }
  const changes = modelChangeTexts(comparison);
  const figures = `${modelKindText(comparison.fingerprint.kind)}; about ${comparison.fingerprint.reviews_per_day.toFixed(1)} reviews a day; a first-sight Good due ${modelDueText(comparison.fingerprint.first_good_due)}`;
  return changes.length > 0 ? `${what}: ${figures}. Note: ${changes.join("; ")}.` : `${what}: ${figures}.`;
}

/** A path quoted for a POSIX shell, so a command shown with it can be pasted as is. */
export function shellQuote(text: string): string {
  return `'${text.replaceAll("'", "'\\''")}'`;
}

/** Numbers overlapping requests, so that only the answer to the latest one is used and an earlier one arriving late cannot overwrite it. */
export function latestOnly() {
  let latest = 0;
  return {
    begin(): number {
      latest += 1;
      return latest;
    },
    isLatest(ticket: number): boolean {
      return ticket === latest;
    },
  };
}
