import type { AppInfo, MediaSkipKind, ModelSource, SchedulerAnomalyKind, SettingsSetRequest, Status, StatusSettings } from "./generated/ipc";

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
