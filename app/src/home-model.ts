import type {
  AppInfo,
  EfficiencyBuild,
  Indicator,
  IndicatorBand,
  IndicatorDeck,
  IndicatorDeckHeld,
  IndicatorEfficiency,
  IndicatorLevel,
  IndicatorMinimum,
  IndicatorReason,
  IndicatorReasonGuessable,
  IndicatorReasonNew,
  IndicatorReasonSum,
  LearningConfirm,
  MediaSkipKind,
  ModelDue,
  ModelKind,
  ModelSource,
  OutlookIntake,
  OutlookLearners,
  ReferenceOver,
  SchedulerAnomalyKind,
  SettingsSetRequest,
  Status,
  StatusModel,
  StatusModelComparison,
  StatusModelFingerprint,
  StatusModelFit,
  StatusOutlook,
  StatusSettings,
  SyncFileKind,
  SyncPasswordChangeRequest,
  SyncSetupRequest,
  SyncState,
  SyncWarning,
} from "./generated/ipc";

/** The settings form read against the settings in force: what to send, nothing to send, or why it cannot be sent. */
export type SettingsParsed =
  | { readonly kind: "changed"; readonly request: SettingsSetRequest }
  | { readonly kind: "unchanged" }
  | { readonly kind: "invalid"; readonly message: string };

/** A setting the form edits: every value in `StatusSettings`. */
export type SettingsKey = Exclude<keyof StatusSettings, "scheduler_event_id" | "indicator_event_id">;

/** The settings that are a choice among words; the rest are numbers. */
type SettingsKeyChoice = "learning_confirm";
type SettingsKeyNumber = Exclude<SettingsKey, SettingsKeyChoice>;

/** Where Home shows a setting: with the scheduler's, with the usefulness indicator's, with the efficiency cut-offs, which wait for the model's estimate of efficiency, or with the model's. */
export type SettingsGroup = "scheduler" | "indicator" | "efficiency" | "model";

export type SettingsField =
  | {
      readonly kind: "number";
      readonly key: SettingsKeyNumber;
      readonly group: SettingsGroup;
      readonly label: string;
      /** The form shows the stored value divided by this: seconds for a gap the core keeps in milliseconds. */
      readonly formDivisor: number;
      /** Why a value (already a non-negative number) is not one of this field's, if it is not; the core checks the rules across fields. */
      readonly refuse: (value: number) => string | undefined;
    }
  | {
      readonly kind: "choice";
      readonly key: SettingsKeyChoice;
      readonly group: SettingsGroup;
      readonly label: string;
      readonly choices: readonly { readonly value: LearningConfirm; readonly label: string }[];
    };

/** Every confirmation delay the core offers, with its label: a record, so the compiler requires every word of the generated type. */
const LEARNING_CONFIRM_LABELS: Readonly<Record<LearningConfirm, string>> = {
  randomised: "Randomised: a minute or ten, each card its own",
  "1m": "One minute",
  "10m": "Ten minutes",
};

function positive(what: string): (value: number) => string | undefined {
  return (value) => (value > 0 ? undefined : `${what} must be more than 0.`);
}

/** Every setting, in the order Home shows them. */
export const SETTINGS_FIELDS: readonly SettingsField[] = [
  {
    kind: "number",
    key: "recall_threshold",
    group: "scheduler",
    label: "Recall threshold",
    formDivisor: 1,
    refuse: (value) => (value > 0 && value < 1 ? undefined : "The recall threshold must be between 0 and 1, both left out."),
  },
  { kind: "number", key: "reshow_gap_ms", group: "scheduler", label: "Re-show gap (seconds)", formDivisor: 1000, refuse: () => undefined },
  {
    kind: "choice",
    key: "learning_confirm",
    group: "scheduler",
    label: "A new card's confirmation after",
    choices: Object.entries(LEARNING_CONFIRM_LABELS).map(([value, label]) => ({ value: value as LearningConfirm, label })),
  },
  {
    kind: "number",
    key: "amount_min_minutes",
    group: "indicator",
    label: "Minimum amount worth sitting down for (minutes)",
    formDivisor: 1,
    refuse: positive("The minimum amount"),
  },
  {
    kind: "number",
    key: "amount_max_minutes",
    group: "indicator",
    label: "More than this waiting means work now (minutes)",
    formDivisor: 1,
    refuse: positive("The amount that means work now"),
  },
  {
    kind: "number",
    key: "urgent_reference_multiple",
    group: "indicator",
    label: "Urgent cut-off (times the reference rate)",
    formDivisor: 1,
    refuse: positive("The urgent cut-off"),
  },
  {
    kind: "number",
    key: "daily_target_minutes",
    group: "indicator",
    label: "Target daily work (minutes; 0 for no new cards by themselves)",
    formDivisor: 1,
    // 0 is allowed; the core refuses a target too small for a new card's first day, and says so.
    refuse: () => undefined,
  },
  { kind: "number", key: "efficiency_good", group: "efficiency", label: "Good: at or above", formDivisor: 1, refuse: positive("The good cut-off") },
  { kind: "number", key: "efficiency_fair", group: "efficiency", label: "Fair: at or above", formDivisor: 1, refuse: positive("The fair cut-off") },
  { kind: "number", key: "efficiency_low", group: "efficiency", label: "Low: at or above", formDivisor: 1, refuse: positive("The low cut-off") },
  {
    kind: "number",
    key: "refit_after_reviews",
    group: "model",
    label: "Refit the model by itself after this many new reviews (0 for never; a first fit is still made)",
    formDivisor: 1,
    refuse: (value) => (Number.isInteger(value) ? undefined : "The number of reviews must be a whole number."),
  },
];

export type SettingsTexts = Readonly<Record<SettingsKey, string>>;

const NUMBER = /^\s*\d+(\.\d+)?\s*$|^\s*\.\d+\s*$/;

/** The form's text for each setting, in the field's unit. */
export function settingsTexts(current: StatusSettings): SettingsTexts {
  const texts: Partial<Record<SettingsKey, string>> = {};
  for (const field of SETTINGS_FIELDS) {
    texts[field.key] = field.kind === "number" ? String(current[field.key] / field.formDivisor) : current[field.key];
  }
  // Every key was set above: SETTINGS_FIELDS has a field for each (pinned by a test).
  return texts as SettingsTexts;
}

type SettingsFieldParsed<T> = { readonly kind: "value"; readonly value: T } | { readonly kind: "invalid"; readonly message: string };

function settingsChoiceParse(field: Extract<SettingsField, { kind: "choice" }>, text: string): SettingsFieldParsed<LearningConfirm> {
  const choice = field.choices.find((candidate) => candidate.value === text);
  return choice === undefined ? { kind: "invalid", message: `${field.label}: choose one of the choices offered.` } : { kind: "value", value: choice.value };
}

function settingsNumberParse(field: Extract<SettingsField, { kind: "number" }>, text: string, current: StatusSettings): SettingsFieldParsed<number> {
  if (!NUMBER.test(text)) {
    return { kind: "invalid", message: `${field.label}: give a number, such as ${current[field.key] / field.formDivisor}.` };
  }
  const shown = Number(text);
  const refused = field.refuse(shown);
  if (refused !== undefined) {
    return { kind: "invalid", message: refused };
  }
  // A divided field is kept in whole units of the core's.
  return { kind: "value", value: field.formDivisor === 1 ? shown : Math.round(shown * field.formDivisor) };
}

/** The settings form's text as a request carrying only what changed. The form checks each value's shape; the core checks the ranges and the rules across settings (and its refusal is shown). */
export function settingsParse(texts: SettingsTexts, current: StatusSettings): SettingsParsed {
  const request: { -readonly [K in SettingsKeyNumber]?: number } & { learning_confirm?: LearningConfirm } = {};
  for (const field of SETTINGS_FIELDS) {
    const text = texts[field.key];
    if (field.kind === "choice") {
      const parsed = settingsChoiceParse(field, text);
      if (parsed.kind === "invalid") {
        return parsed;
      }
      if (parsed.value !== current[field.key]) {
        request[field.key] = parsed.value;
      }
      continue;
    }
    const parsed = settingsNumberParse(field, text, current);
    if (parsed.kind === "invalid") {
      return parsed;
    }
    if (parsed.value !== current[field.key]) {
      request[field.key] = parsed.value;
    }
  }
  return Object.keys(request).length === 0 ? { kind: "unchanged" } : { kind: "changed", request };
}

/** One field's text as the value the core keeps, in the core's unit; undefined when it is none of the field's. */
export function settingsFieldValue(key: SettingsKey, text: string, current: StatusSettings): number | LearningConfirm | undefined {
  const field = SETTINGS_FIELDS.find((candidate) => candidate.key === key);
  if (field === undefined) {
    throw new Error(`no settings field for ${key}`);
  }
  const parsed = field.kind === "choice" ? settingsChoiceParse(field, text) : settingsNumberParse(field, text, current);
  return parsed.kind === "value" ? parsed.value : undefined;
}

/** How many cards in their first day wait and when the first comes back; nothing when none waits. */
export function learnersText(learners: OutlookLearners, nowMs: number): string | undefined {
  if (learners.waiting === 0 || learners.first_at_ms === undefined) {
    return undefined;
  }
  return `${learners.waiting} ${learners.waiting === 1 ? "card" : "cards"} in learning waiting; the first comes back at ${timeLocalText(learners.first_at_ms, nowMs)}.`;
}

/** How a new card can be had while they do not come by themselves. */
const INTAKE_ASK_TEXT = "Ask for one with New card.";

/** Why new cards do not come by themselves, when they do not and some are left: no target, the target used for now, or a target that leaves no room for a new card's first day; in the words the indicator's reason uses. */
export function intakeText(intake: OutlookIntake, newAvailable: number, nowMs: number): string | undefined {
  if (intake.admitted || newAvailable === 0) {
    return undefined;
  }
  const cheapest = intake.cheapest_minutes;
  const held: IndicatorReasonNew =
    intake.target_minutes === 0
      ? { kind: "target-zero" }
      : cheapest !== undefined && cheapest > intake.target_minutes
        ? { kind: "too-dear", first_day_minutes: cheapest, target_minutes: intake.target_minutes }
        : { kind: "target-used", ...(intake.admits_at_ms === undefined ? {} : { admits_at_ms: intake.admits_at_ms }) };
  return `No new cards come by themselves: ${intakeHeldText(held, nowMs)}. ${INTAKE_ASK_TEXT}`;
}

/** The owner's names for the levels, and what is said below a good time while the three lowest cannot be told apart. */
export function indicatorLevelText(level: IndicatorLevel): string {
  switch (level) {
    case "work-now":
      return "You should absolutely work right now";
    case "good-time":
      return "This is a good time to work";
    case "take-it-or-leave-it":
      return "Take it or leave it";
    case "time-to-burn":
      return "If you have time to burn";
    case "stop":
      return "Seriously, stop";
    case "below-good":
      return "Nothing worth sitting down for yet";
    default:
      return unreachable(level);
  }
}

/** Whether Home offers "New card" beside Start: whenever a new card can be asked for, unless Start would put one up itself, as it does when nothing is ready and new cards are on offer. */
export function homeNewCardOffered(outlook: Exclude<StatusOutlook, { kind: "unavailable" }>): boolean {
  const startPutsUpNew = outlook.kind === "ready" && outlook.ready === 0 && outlook.indicator.on_offer_cards > 0;
  return outlook.new_available > 0 && !startPutsUpNew;
}

/** At most this many decimals more than asked are added to keep a figure on its side of a limit (`figureBeside`). */
const FIGURE_EXTRA_DECIMALS_MAX = 3;

/** `value` to `places` decimals, a half rounded up: `value` times ten to the `places` is rounded to the nearest whole number, half up, in floating point. The command-line tool's `figure_fixed` is the same rule, so both print the same figure. */
export function figureFixed(value: number, places: number): string {
  const scale = 10 ** places;
  return (Math.round(value * scale) / scale).toFixed(places);
}

/** `value` to `decimals` places, for showing beside the limits it is read against: never on another side of a limit than it lies, so 1.96 beside a minimum of 2 reads 1.96, not 2.0. A decimal is added while rounding would put it across or onto a limit; past `FIGURE_EXTRA_DECIMALS_MAX` more, it is rounded towards its side of the nearest such limit. */
export function figureBeside(value: number, decimals: number, limits: readonly number[]): string {
  const honest = (text: string) => limits.every((limit) => Math.sign(Number(text) - limit) === Math.sign(value - limit));
  for (let places = decimals; places <= decimals + FIGURE_EXTRA_DECIMALS_MAX; places++) {
    const text = figureFixed(value, places);
    if (honest(text)) {
      return text;
    }
  }
  const places = decimals + FIGURE_EXTRA_DECIMALS_MAX;
  const scale = 10 ** places;
  const others = limits.filter((limit) => limit !== value);
  const nearest = others.reduce<number | undefined>(
    (best, limit) => (best === undefined || Math.abs(limit - value) < Math.abs(best - value) ? limit : best),
    undefined,
  );
  const rounded = nearest === undefined ? value : value < nearest ? Math.floor(value * scale) / scale : Math.ceil(value * scale) / scale;
  return rounded.toFixed(places);
}

/** Minutes beside the limits they are read against (`figureBeside`), singular for exactly one shown. */
function minutesText(minutes: number, limits: readonly number[] = []): string {
  const shown = figureBeside(minutes, 1, limits);
  return `${shown} ${Number(shown) === 1 ? "minute" : "minutes"}`;
}

/** What a deck's new card costs on its first day, as the intake charges it: the collection's figure while none of the deck's cards has been studied, marked as a rough estimate while it rests on few. */
export function deckFirstDayText(deck: IndicatorDeck): string {
  const figure =
    deck.first_days === 0
      ? `${deck.first_day_minutes} minutes per new card on its first day until some are studied (the collection's figure)`
      : `about ${firstDayMinutesText(deck.first_day_minutes)} per new card on its first day${deck.first_day_rough ? ` (a rough estimate, from ${deck.first_days === 1 ? "1 first day" : `${deck.first_days} first days`})` : ""}`;
  return deck.held === undefined ? figure : `${figure}; ${deckHeldText(deck.held)}`;
}

/** A first day's minutes as the wording gives them, about: two decimals below a minute, one above, as the command-line tool gives them. */
function firstDayMinutesText(minutes: number): string {
  return `${minutes < 1 ? minutes.toFixed(2) : minutes.toFixed(1)} minutes`;
}

/** Why a deck's new cards are held by their own first day's cost. */
function deckHeldText(held: IndicatorDeckHeld): string {
  switch (held.kind) {
    case "room":
      return `new cards held: a first day costs about ${firstDayMinutesText(held.first_day_minutes)}, more than the ${firstDayMinutesText(held.room_minutes)} left of today's target`;
    case "target":
      return `new cards held: a first day costs about ${firstDayMinutesText(held.first_day_minutes)}, more than the whole daily target; use New card to take one`;
    default:
      return unreachable(held);
  }
}

/** What is on offer now, the cards due, returning or new apart from those not yet due (which come after them), and when the next card not yet on offer comes: the one wording of it, so that the time is never read as that of the cards already on offer. */
export function indicatorOfferText(indicator: Indicator, nowMs: number): string {
  const cards = indicator.on_offer_cards;
  const notDue = indicator.not_due_cards;
  const at = indicator.next_on_offer_ms;
  if (cards === 0 && notDue === 0) {
    return at === undefined
      ? "Nothing is on offer, and no reviewed card is waiting for a time to come on offer."
      : `Nothing is on offer; the next card comes on offer at ${timeLocalText(at, nowMs)}.`;
  }
  const isAre = (count: number) => (count === 1 ? "is" : "are");
  const now =
    notDue === 0
      ? `${cardsText(cards)} due, returning or new ${isAre(cards)} on offer`
      : cards === 0
        ? `No card due, returning or new is on offer, but ${cardsText(notDue)} not yet due ${isAre(notDue)}`
        : `${cardsText(cards)} due, returning or new ${isAre(cards)} on offer, and after them ${cardsText(notDue)} not yet due`;
  return at === undefined ? `${now}.` : `${now}; the next card not yet on offer comes at ${timeLocalText(at, nowMs)}.`;
}

/** A count of cards, singular for one. */
export function cardsText(cards: number): string {
  return `${cards} ${cards === 1 ? "card" : "cards"}`;
}

/** The headline: the level, whatever is left unfinished, which `indicatorUnfinishedText` says beside it. */
export function indicatorHeadline(indicator: Indicator): string {
  return indicatorLevelText(indicator.level);
}

/** The cards left unfinished, of each kind there is, and what they still cost; undefined when there are none. */
export function indicatorUnfinishedText(indicator: Indicator): string | undefined {
  const unfinished = indicator.unfinished;
  if (unfinished === undefined) {
    return undefined;
  }
  const returns = unfinished.returns_cards;
  const firstDay = unfinished.first_day_cards;
  const returnsText = "failed earlier and due back";
  const firstDayText = `in ${firstDay === 1 ? "its" : "their"} first day`;
  const kinds =
    returns > 0 && firstDay > 0
      ? ` (${returns} ${returnsText}, ${firstDay} ${firstDayText})`
      : returns > 0
        ? ` (${returnsText})`
        : firstDay > 0
          ? ` (${firstDayText})`
          : "";
  return `${cardsText(returns + firstDay)} left unfinished${kinds}, about ${minutesText(unfinished.returns_minutes + unfinished.first_day_minutes)}.`;
}

/** Minutes beside none and the limit they are read against, so that work there is never reads as none or across the limit. */
function minutesBesideText(minutes: number, limit: number): string {
  return minutesText(minutes, [0, limit]);
}

/** An efficiency cut-off as a percentage, with as many decimals as it takes (up to two) to say it exactly, and otherwise cut down, never rounded up past its value: 0.9 is 90%, 0.895 is 89.5%. The command-line tool's `cutoff_percent_text` is the same rule. */
function cutoffPercentText(cutoff: number): string {
  const percent = 100 * cutoff;
  for (let places = 0; places <= 2; places++) {
    const text = figureFixed(percent, places);
    if (Math.abs(Number(text) - percent) < 1e-9) {
      return `${text}%`;
    }
  }
  return `${(Math.floor(percent * 1000) / 1000).toFixed(3)}%`;
}

/** What an efficiency cut-off means, in plain words. */
function worthText(cutoff: number): string {
  return `worth at least ${cutoffPercentText(cutoff)} of a normal review`;
}

/** Why new cards come by themselves no more: the one wording of each state of the intake that holds them back, which Home's line on the intake and the indicator's reason share; undefined for a state that does not hold them back. */
function intakeHeldText(held: IndicatorReasonNew, nowMs: number): string | undefined {
  switch (held.kind) {
    case "target-zero":
      return "your daily target is 0";
    case "too-dear":
      return `a new card's first day costs about ${firstDayMinutesText(held.first_day_minutes)}, more than your whole daily target of ${held.target_minutes} ${held.target_minutes === 1 ? "minute" : "minutes"}`;
    case "target-used":
      return held.admits_at_ms === undefined
        ? "today's target leaves no room for one"
        : `today's target is used until ${timeLocalText(held.admits_at_ms, nowMs)}`;
    case "none-unseen":
    case "short":
      return undefined;
    default:
      return unreachable(held);
  }
}

/** The sentence on new cards below a good time: why they do not make one. */
function reasonNewText(newCards: IndicatorReasonNew, minimum: IndicatorMinimum, minimumMinutes: number, nowMs: number): string {
  const held = intakeHeldText(newCards, nowMs);
  if (held !== undefined) {
    return `No new cards come by themselves: ${held}.`;
  }
  switch (newCards.kind) {
    case "short":
      if (newCards.minutes === 0) {
        return "No new card fits today's target.";
      }
      return minimum === "setting"
        ? `New cards that fit today's target come to only ${minutesBesideText(newCards.minutes, minimumMinutes)}, short of your ${minimumMinutes}-minute minimum.`
        : `New cards that fit today's target come to ${minutesBesideText(newCards.minutes, minimumMinutes)}.`;
    case "none-unseen":
      return "No new cards: no unseen card is on offer.";
    default:
      throw new Error(`the intake's state ${JSON.stringify(newCards)} holds new cards back but has no words`);
  }
}

/** The sentence on the guessable kind left out at `shortCutoff`, and the level counting it would give, when higher; undefined when none is left out. */
function reasonGuessableText(guessable: IndicatorReasonGuessable | undefined, shortCutoff: number): string | undefined {
  if (guessable === undefined) {
    return undefined;
  }
  const leftOut = `Not counted: ${minutesBesideText(guessable.minutes, 0)} of early reviews ${worthText(shortCutoff)} on cards that could be answered by guessing their deck's common answer`;
  const raise = guessable.raise;
  if (raise === undefined) {
    return `${leftOut}.`;
  }
  if (raise.cutoff === shortCutoff) {
    return `${leftOut}; with them this would be "${indicatorLevelText(raise.level)}".`;
  }
  return `${leftOut}; ${minutesBesideText(raise.minutes, 0)} of them are worth at least ${cutoffPercentText(raise.cutoff)}, and with those this would be "${indicatorLevelText(raise.level)}".`;
}

/** The early work below a good time: what the cut-off carrying the level brings the due work to (`reached`, for 3 and 2), and what the cut-off above it does (`short`). */
function reasonEarlyText(reached: IndicatorReasonSum | undefined, short: IndicatorReasonSum, minimumMinutes: number): string {
  const at = (minutes: number) => minutesBesideText(minutes, minimumMinutes);
  const due = short.due_minutes > 0;
  if (reached !== undefined) {
    const reachedText = `Early reviews ${worthText(reached.cutoff)} ${due ? "bring it to" : "come to"} ${at(reached.total_minutes)}`;
    const cutoff = cutoffPercentText(short.cutoff);
    const shortText =
      short.early_minutes === 0
        ? due
          ? `at ${cutoff} it stays at ${at(short.due_minutes)}`
          : `at ${cutoff} none count`
        : `at ${cutoff} ${due ? "it comes" : "they come"} only to ${at(short.total_minutes)}`;
    return `${reachedText}; ${shortText}.`;
  }
  if (short.early_minutes === 0) {
    return `No early review ${worthText(short.cutoff)} counts.`;
  }
  return `Early reviews ${worthText(short.cutoff)} ${due ? "bring it only to" : "come only to"} ${at(short.total_minutes)}.`;
}

/** A whole number of minutes, or not, as the setting is written, with its unit. */
function minimumText(minutes: number): string {
  return `${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
}

/** Below a good time, a sentence each: the due work against the minimum; the early work; the guessable kind left out, when there is any; new cards. */
function reasonBelowText(
  minimum: IndicatorMinimum,
  minimumMinutes: number,
  short: IndicatorReasonSum,
  early: string,
  guessable: IndicatorReasonGuessable | undefined,
  newCards: IndicatorReasonNew,
  nowMs: number,
): string {
  const due =
    minimum === "zero"
      ? "No due work is left."
      : short.due_minutes === 0
        ? `No due work is waiting; your minimum is ${minimumText(minimumMinutes)}.`
        : `Only ${minutesBesideText(short.due_minutes, minimumMinutes)} of due work is waiting; your minimum is ${minimumText(minimumMinutes)}.`;
  return [due, early, reasonGuessableText(guessable, short.cutoff), reasonNewText(newCards, minimum, minimumMinutes, nowMs)]
    .filter((sentence) => sentence !== undefined)
    .join(" ");
}

/** Why the level is what it is, and what kept it from the next one up: the core decides every case, this only puts it in words, as the command-line tool's `indicator_reason_text` does (the two are held to the same cases, `test-support/indicator-reason-cases.json`). */
export function indicatorReasonText(reason: IndicatorReason, nowMs: number): string {
  switch (reason.kind) {
    case "work-now": {
      const urgent = `${minutesBesideText(reason.urgent_minutes, reason.urgent_minutes_min)} of due work is urgent`;
      const due = minutesBesideText(reason.due_minutes, reason.maximum_minutes);
      const over = `over your ${reason.maximum_minutes}-minute maximum`;
      if (reason.urgent && reason.over_maximum) {
        return `Because ${urgent} and ${due} is waiting, ${over}.`;
      }
      return reason.urgent ? `Because ${urgent}.` : `Because ${due} of due work is waiting, ${over}.`;
    }
    case "good-time": {
      const verb = reason.minimum === "setting" ? "waiting" : "left";
      const at = (minutes: number) => minutesBesideText(minutes, reason.minimum_minutes);
      const sum = reason.due;
      const dueDoor =
        sum === undefined
          ? undefined
          : sum.early_minutes === 0
            ? `${at(sum.due_minutes)} of due work is ${verb}`
            : sum.due_minutes === 0
              ? `${at(sum.early_minutes)} of early reviews ${worthText(sum.cutoff)} are ${verb}`
              : `${at(sum.due_minutes)} of due work and ${at(sum.early_minutes)} of early reviews ${worthText(sum.cutoff)} are ${verb}, ${at(sum.total_minutes)} together`;
      const newDoor = reason.new_minutes === undefined ? undefined : `new cards worth ${at(reason.new_minutes)} fit today's target`;
      const doors = [dueDoor, newDoor].filter((door) => door !== undefined);
      if (doors.length === 0) {
        throw new Error(`a good time reached through neither due work nor new cards: ${JSON.stringify(reason)}`);
      }
      const enough = reason.minimum === "setting" ? `, ${doors.length > 1 ? "each " : ""}enough for your ${reason.minimum_minutes}-minute minimum` : "";
      const because = `Because ${doors.join(", and ")}${enough}.`;
      if (reason.due_minutes === 0) {
        return `${because} Not higher: there is no due work.`;
      }
      const urgent = !reason.urgent_judged
        ? "urgency cannot be judged yet"
        : reason.urgent_minutes === 0
          ? "no due work counts as urgent"
          : `only ${minutesBesideText(reason.urgent_minutes, reason.urgent_minutes_min)} of due work is urgent`;
      return `${because} Not higher: ${urgent}, and the ${minutesBesideText(reason.due_minutes, reason.maximum_minutes)} ${verb} is not over your ${reason.maximum_minutes}-minute maximum.`;
    }
    case "take-it-or-leave-it":
    case "time-to-burn":
      return reasonBelowText(
        reason.minimum,
        reason.minimum_minutes,
        reason.short,
        reasonEarlyText(reason.reached, reason.short, reason.minimum_minutes),
        reason.guessable,
        reason.new,
        nowMs,
      );
    case "stop":
      return reasonBelowText(
        reason.minimum,
        reason.minimum_minutes,
        reason.short,
        reasonEarlyText(undefined, reason.short, reason.minimum_minutes),
        reason.guessable,
        reason.new,
        nowMs,
      );
    case "below-good":
      return reasonBelowText(
        reason.minimum,
        reason.minimum_minutes,
        reason.short,
        "Which of the three lower levels this is cannot be told until the efficiency estimate is ready.",
        undefined,
        reason.new,
        nowMs,
      );
    default:
      return unreachable(reason);
  }
}

/** Home's line on the intake: `intakeText`, but when the indicator's reason already says why new cards are held back, only what it does not say (that one can be asked for). */
export function homeIntakeText(outlook: Exclude<StatusOutlook, { kind: "unavailable" }>, nowMs: number): string | undefined {
  const text = intakeText(outlook.intake, outlook.new_available, nowMs);
  const reason = outlook.indicator.reason;
  const said = "new" in reason && intakeHeldText(reason.new, nowMs) !== undefined;
  return text !== undefined && said ? INTAKE_ASK_TEXT : text;
}

/** "N cards come back in M": the returning cards waiting, with how long until the first. */
export function indicatorReturningText(indicator: Indicator, nowMs: number): string | undefined {
  const returning = indicator.returning_soon;
  if (returning === undefined) {
    return undefined;
  }
  const wait = Math.max(0, returning.first_at_ms - nowMs);
  const minutes = Math.round(wait / MINUTE_MS);
  const when = wait < MINUTE_MS ? "within a minute" : minutes < 60 ? `in ${minutes} ${minutes === 1 ? "minute" : "minutes"}` : `in ${durationText(wait)}`;
  return `${cardsText(returning.cards)} ${returning.cards === 1 ? "comes" : "come"} back ${when}.`;
}

/** The minimum in force for the reading's level, in minutes: the setting's to decide whether to start, as Home reads it; none while reviewing, as the review screen reads it. */
export function indicatorMinimumMinutes(indicator: Indicator): number {
  switch (indicator.minimum) {
    case "setting":
      return indicator.amount_min_minutes;
    case "zero":
      return 0;
    default:
      return unreachable(indicator.minimum);
  }
}

/** The numbers behind the level, one line each, for Home: its reading is the one to decide whether to start, read against the setting's minimum. */
export function indicatorLines(indicator: Indicator, nowMs: number): string[] {
  const lines = [
    `${minutesText(indicator.memory_saving_minutes, [indicator.amount_min_minutes, indicator.amount_max_minutes])} of memory-saving work (${cardsText(indicator.memory_saving_cards)}), against your minimum of ${indicator.amount_min_minutes} and maximum of ${indicator.amount_max_minutes}.`,
  ];
  const reference = indicator.reference;
  if (reference.kind === "known") {
    lines.push(
      `${minutesText(indicator.urgent_minutes, [indicator.urgent_minutes_min])} of it urgent: ${cardsText(indicator.urgent_cards)} saving at least ${reference.urgent_cutoff.toFixed(2)} card-days a minute, where a typical card saves ${reference.u_ref.toFixed(2)} when it comes due.`,
    );
  } else if (reference.why.kind === "too-few") {
    lines.push(`Urgency is not judged yet: it needs ${reference.cards_min} cards past their first day that come due, and there are ${reference.cards}.`);
  } else {
    lines.push(
      `Urgency is not judged: at this recall threshold a typical card loses memory by a review when it comes due (${reference.why.median.toFixed(2)} card-days a minute), so there is no cut-off to judge it by.`,
    );
  }
  if (reference.over.kind === "model-grid") {
    lines.push(
      `The typical card is the model's own, as your collection has only ${reference.over.collection_cards} cards to take it over (fewer than ${reference.over.collection_min}).`,
    );
  }
  const returning = indicatorReturningText(indicator, nowMs);
  if (returning !== undefined) {
    lines.push(returning);
  }
  if (indicator.new_fit_cards > 0) {
    lines.push(
      `${indicator.new_fit_cards} new ${indicator.new_fit_cards === 1 ? "card fits" : "cards fit"} today's target: ${minutesText(indicator.new_fit_minutes, [indicator.amount_min_minutes])}.`,
    );
  }
  if (indicator.cost_day_share !== undefined) {
    lines.push(
      `Waiting another day costs ${indicator.cost_day_card_days.toFixed(2)} card-days, ${(100 * indicator.cost_day_share).toFixed(2)}% of about ${indicator.holdings_cards.toFixed(0)} cards' worth held${indicator.cost_half_cards > 0 ? `; half of it is ${cardsText(indicator.cost_half_cards)}` : ""}.`,
    );
  }
  lines.push(indicatorOfferText(indicator, nowMs));
  for (const deck of indicator.decks) {
    lines.push(
      deck.days_left === undefined
        ? `${deck.name}: ${cardsText(deck.cards_left)} not yet seen; none introduced in the last ${deck.rate_days} days; ${deckFirstDayText(deck)}.`
        : `${deck.name}: ${cardsText(deck.cards_left)} not yet seen, about ${deck.days_left.toFixed(0)} days at the last ${deck.rate_days} days' rate; ${deckFirstDayText(deck)}.`,
    );
  }
  if (indicator.answer.source === "default") {
    lines.push(`Minutes are reckoned at ${indicator.answer.recalled} seconds a card until ${indicator.answer.observations_min} of your answers are on record.`);
  }
  if (indicator.caveat_long_range) {
    lines.push("The cost of a backlog rests on the model's predictions over long gaps, which your history cannot confirm.");
  }
  return lines;
}

/** How every efficiency figure is marked as the estimate it is. */
export const INDICATOR_ESTIMATE_MARK = "the model's estimate";

/** One band of work not yet due, marked as the estimate it is. */
function bandText(band: IndicatorBand, minimum: number): string {
  return `${minutesText(band.minutes, [minimum])} of work not yet due at ${(100 * band.cutoff).toFixed(0)}% efficiency or better (${cardsText(band.cards)}), ${INDICATOR_ESTIMATE_MARK}.`;
}

function referenceOverText(over: ReferenceOver): string {
  return over.kind === "collection"
    ? "your collection's cards"
    : `the model's own grid of cards, as your collection has only ${over.collection_cards} (fewer than ${over.collection_min})`;
}

/** What Home says of the fit under way or last ended, if anything: progress while it runs, the outcome in words when it ended, and why it failed. */
export function modelFitRunText(fit: StatusModelFit, nowMs: number): string | undefined {
  const run = fit.run;
  switch (run.kind) {
    case "idle":
      return undefined;
    case "running": {
      const who = run.request === "automatic" ? " (by itself)" : "";
      return run.seeds_total === undefined ? `Fitting${who}…` : `Fitting${who}… ${run.seeds_done ?? 0} of ${run.seeds_total}`;
    }
    case "failed":
      return `Fitting the model failed: ${run.message}`;
    case "done": {
      const when = timeLocalText(run.time_ms, nowMs);
      switch (run.outcome) {
        case "adopted":
          return run.in_use_instead === undefined
            ? `Adopted a new fit at ${when}.`
            : `Recorded a new fit at ${when}, but it is not in use: a model from another device, stamped ${timeLocalText(run.in_use_instead.time_ms, nowMs)}, sorts after it and stays in use.`;
        case "kept-margin":
          return `Kept the fit in use at ${when}: the new one was not better by enough.`;
        case "kept-kind-guard":
          return `Kept the fit in use at ${when}: the new one was better, but it is of the kind whose long-range recall levels off, which a refit the app starts by itself never switches to (that kind did worse on held-out reviews). Fitting with the button applies only the usual margin.`;
        default:
          return unreachable(run.outcome);
      }
    }
    default:
      return unreachable(run);
  }
}

/** When the model in use (`model`) was fitted or loaded, or the last attempt that kept it, and how many reviews ago; and whether the app will fit it by itself. */
export function modelFitLines(fit: StatusModelFit, model: StatusModel | undefined, nowMs: number): string[] {
  const since = fit.since;
  const reviews = `${fit.reviews_since} ${fit.reviews_since === 1 ? "review" : "reviews"}`;
  const modelWhen = model === undefined ? undefined : timeLocalText(model.time_ms, nowMs);
  let first: string;
  if (since === undefined) {
    first = `Never fitted; ${reviews} to fit.`;
  } else if (!since.fit) {
    first = `Loaded ${timeLocalText(since.time_ms, nowMs)} and not fitted since; ${reviews} after its data.`;
  } else if (model !== undefined && since.event_id !== model.event_id) {
    first = `The last fit attempt, ${timeLocalText(since.time_ms, nowMs)}, ${reviews} ago, kept the model from ${modelWhen}.`;
  } else {
    first = `Last fitted ${timeLocalText(since.time_ms, nowMs)}, ${reviews} ago.`;
  }
  const lines = [first];
  if (fit.rows_changed_since > 0) {
    lines.push(`Imports since then changed ${fit.rows_changed_since} rows of Anki's review history.`);
  }
  const unseen = since?.fit === false ? "the model loaded has not seen" : "the last fit attempt has not seen";
  const due = fit.due;
  const failed = fit.run.kind === "failed";
  const byItself = failed
    ? "The last fit failed (why is below); press Fit the model to try again."
    : "The app fits by itself; one that ends during a sitting is put in use when Home is next shown.";
  switch (due.kind) {
    case "first":
      lines.push(`There is no fitted model yet, and the history is enough to fit one. ${byItself}`);
      break;
    case "reviews":
      lines.push(`A refit is due: ${unseen} ${fit.refit_after_reviews} or more reviews. ${byItself}`);
      break;
    case "imported":
      lines.push(`A refit is due: imports changed ${fit.refit_after_reviews} or more rows of Anki's history. ${byItself}`);
      break;
    case "not-due":
      lines.push(`The app refits by itself at ${fit.refit_after_reviews} new reviews or changed rows.`);
      break;
    case "off":
      lines.push("The app does not refit by itself (the setting is 0).");
      break;
    case "too-little":
      lines.push(`No fit is possible yet: ${due.detail}.`);
      break;
    default:
      return unreachable(due);
  }
  return lines;
}

/** Whether Home offers fitting: not while a fit runs, nor when a fit could not train. */
export function modelFitOffered(fit: StatusModelFit): boolean {
  return fit.run.kind !== "running" && fit.due.kind !== "too-little";
}

/** What Home says with no model in use: that it is being fitted, or why not, and what works meanwhile (nothing is scheduled without a model). */
export function modelNoneText(fit: StatusModelFit): string {
  const meanwhile = "Shuhari schedules nothing without a model, so reviewing waits for it; importing, handing decks over and the settings work meanwhile.";
  if (fit.run.kind === "running") {
    return `The model is being fitted for the first time. ${meanwhile}`;
  }
  if (fit.run.kind === "failed") {
    return `The first fit of the model failed (why is below); press Fit the model to try again. ${meanwhile}`;
  }
  if (fit.due.kind === "first") {
    return `No memory model is in use; a first fit is due: press Fit the model. ${meanwhile}`;
  }
  if (fit.due.kind === "too-little") {
    return `No memory model is in use, and there is too little history to fit one: ${fit.due.detail}. ${meanwhile}`;
  }
  return `No memory model is in use. ${meanwhile}`;
}

/** When Home reads the status again for a fit under way: soon, to show its progress and see it land. */
export function homeFitWakeAtMs(status: Status, nowMs: number): number | undefined {
  return status.model_fit.run.kind === "running" ? nowMs + HOME_BUILD_POLL_MS : undefined;
}

/** What Home says of the efficiency of work not yet due, and of the building of its estimate: the minutes at each cut-off and the cards left out, or why there is no estimate. */
export function indicatorEfficiencyLines(efficiency: IndicatorEfficiency, build: EfficiencyBuild, minimum: number): string[] {
  const untold = "so the three levels below a good time are not told apart.";
  if (build.kind === "failed") {
    return [
      `Estimating the efficiency of work not yet due failed; the app's log says why. Restarting the app, or changing the model or settings, tries again; meanwhile the three levels below a good time are not told apart.`,
    ];
  }
  switch (efficiency.kind) {
    case "ready":
      return [
        bandText(efficiency.good, minimum),
        bandText(efficiency.fair, minimum),
        bandText(efficiency.low, minimum),
        `Left out of the level: ${cardsText(efficiency.guessable.cards)} (${minutesText(efficiency.guessable.minutes)}) not yet due at ${(100 * efficiency.guessable.cutoff).toFixed(0)}% efficiency or better, ${INDICATOR_ESTIMATE_MARK}, that could be answered by guessing: their answer is on ${efficiency.guessable_common.share_cards} in ${efficiency.guessable_common.share_of} or more of their deck's cards with an answer, in a deck of ${efficiency.guessable_common.deck_answered_min} or more such cards, and they were passed on first sight and never failed later. They are offered after the rest.`,
        `Efficiency is a minute's worth against a review at the recall threshold, taken over ${referenceOverText(efficiency.over)}.`,
      ];
    case "not-ready":
      if (build.kind === "running") {
        return [`Estimating the efficiency of work not yet due…`];
      }
      return efficiency.why === "unsupported"
        ? [`No estimate of the efficiency of work not yet due: ${efficiency.detail}; ${untold}`]
        : [`Estimating the efficiency of work not yet due (${efficiency.detail}); ${untold}`];
    case "unreferenced":
      return [`No estimate of the efficiency of work not yet due: over ${referenceOverText(efficiency.over)}, ${efficiency.detail}; ${untold}`];
    default:
      return unreachable(efficiency);
  }
}

/** Whether Home shows the estimating state: a build under way, or one to start. */
export function indicatorEstimating(efficiency: IndicatorEfficiency, build: EfficiencyBuild): boolean {
  return build.kind === "running" || (build.kind === "idle" && efficiency.kind === "not-ready" && efficiency.why !== "unsupported");
}

/** The known weaknesses of the efficiency estimate, stated on Home. */
export const INDICATOR_NOTE =
  "The efficiency figures are the model's estimate, and a rough one. They depend on which of two kinds of fit the model landed on, which your history cannot tell apart, and the two disagree about them. Cards that can be answered by guessing look efficient when they are not, which is why those whose answer is common in their deck, passed on first sight and never failed later, are left out.";

/** While Home's estimate is being built, how soon it reads the status again to see it land. */
export const HOME_BUILD_POLL_MS = 2_000;

/** When Home reads the status again for the building of the estimate: soon while a build runs or is about to start. */
export function homeBuildWakeAtMs(status: Status, nowMs: number): number | undefined {
  const outlook = status.outlook;
  if (outlook.kind === "unavailable") {
    return undefined;
  }
  return indicatorEstimating(outlook.indicator.efficiency, status.efficiency_build) ? nowMs + HOME_BUILD_POLL_MS : undefined;
}

/** What the review screen says below a good time while the three lowest levels cannot be told apart: to someone already reviewing, that how far below needs the estimate, not that nothing is worth sitting down for. */
export const INDICATOR_REVIEW_BELOW_GOOD = "Below a good time; how far needs the efficiency estimate";

/** The review screen's compact line: the level, the cards left unfinished, the memory-saving work left (beside the minimum in force, so that any work left never reads as none) and the cards coming back. */
export function indicatorCompactText(indicator: Indicator, nowMs: number): string {
  const returning = indicatorReturningText(indicator, nowMs);
  const unfinished = indicatorUnfinishedText(indicator);
  return [
    indicator.level === "below-good" ? INDICATOR_REVIEW_BELOW_GOOD : indicatorHeadline(indicator),
    ...(unfinished === undefined ? [] : [unfinished.replace(/\.$/, "")]),
    `${minutesText(indicator.memory_saving_minutes, [indicatorMinimumMinutes(indicator)])} of memory-saving work left`,
    ...(returning === undefined ? [] : [returning.replace(/\.$/, "")]),
  ].join(" · ");
}

/** When Home reads the status again by itself: when the next card comes, if nothing is ready, or when the next returning card (a learner, a confirmation, a follow-up, a lapse return) comes, if something is. */
export function homeWakeAtMs(outlook: StatusOutlook): number | undefined {
  switch (outlook.kind) {
    case "nothing":
      return outlook.next_at_ms;
    case "ready":
      return outlook.returning_next_at_ms;
    case "unavailable":
      return undefined;
    default: {
      const unknown: never = outlook;
      throw new Error(`unknown outlook ${JSON.stringify(unknown)}`);
    }
  }
}

/** What the Anki import's field starts with: the Anki collection this device imported last (never a deck file), or the default install's. */
export function importPathInitial(status: Status | undefined, info: AppInfo | undefined): string {
  return status?.anki_import_path_here ?? info?.collection_path_default ?? "";
}

/** What the Anki import's field shows: what the user typed, or while they have typed nothing, `importPathInitial`, which follows the store. */
export function importPathShown(typed: string | undefined, status: Status | undefined, info: AppInfo | undefined): string {
  return typed ?? importPathInitial(status, info);
}

/** An Anki import the core answered `over-deck-import`: the collection at `path` would drop `cardsDropped` cards that the deck import `importEventId`, in force then, brought. */
export type AnkiImportRefusal = { readonly path: string; readonly message: string; readonly importEventId: string; readonly cardsDropped: number };

/** The refusal to offer replacing everything for: only while the field still names the collection refused and the import in force is still the one it was worked out against, so the button never does other than it says. */
export function ankiReplaceOffered(refusal: AnkiImportRefusal | undefined, path: string, status: Status | undefined): AnkiImportRefusal | undefined {
  return refusal !== undefined && refusal.path === path && ankiRefusalCurrent(refusal, status) ? refusal : undefined;
}

/** Whether `status` still has in force the import a refusal was worked out against. */
export function ankiRefusalCurrent(refusal: AnkiImportRefusal, status: Status | undefined): boolean {
  return status?.import_latest?.event_id === refusal.importEventId;
}

/** The warning's heading: what replacing everything does, in the owner's terms. */
export function ankiReplaceHeading(cardsDropped: number): string {
  if (cardsDropped === 0) {
    return "This will undo what deck files changed in Shuhari";
  }
  return `This will remove ${cardsText(cardsDropped)} from Shuhari`;
}

/** The warning's sentences, one each: which cards go, what else is undone, what is kept. */
export const ANKI_REPLACE_LINES: readonly string[] = [
  "The cards removed are those that deck files brought and this Anki collection does not hold.",
  "Changes that deck files made to other cards are undone: those cards become as this Anki collection has them.",
  "Review history is kept: every review made in Shuhari stays in its log.",
];

/** The button that replaces everything, saying what it removes. */
export function ankiReplaceButtonText(cardsDropped: number): string {
  return cardsDropped === 0
    ? "Replace everything with the Anki collection"
    : `Remove ${cardsText(cardsDropped)} and replace everything with the Anki collection`;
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
  for (const stale of status.deck_imports_stale) {
    lines.push(`Warning: ${sentenceEnded(stale)}`);
  }
  for (const problem of status.cards_excluded) {
    lines.push(`Card ${problem.card_id} is left out of scheduling: ${problem.reason}`);
  }
  for (const problem of status.cards_unreferenced) {
    lines.push(`Card ${problem.card_id} is scheduled, but left out of the indicator's typical card: ${problem.reason}`);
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
    lines.push(
      `${status.events_unknown} ${status.events_unknown === 1 ? "event is of a kind" : "events are of kinds"} this version does not know (kept, not used).`,
    );
  }
  for (const skipped of status.settings_unusable) {
    lines.push(`Settings event ${skipped.event_id}: ${skipped.reason}`);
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
  const by = model.chosen_by_kind
    ? " by the app's first fit by itself, as the lowest loss of the kind whose long-range recall keeps falling rather than the lowest of all"
    : model.automatic
      ? " by a fit the app started by itself"
      : "";
  return `Chosen from ${model.seed_count} seeds tried${by} (seed ${model.seed ?? "?"}): log loss ${model.loss.toFixed(6)}${over}.`;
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

/** `text` ending as a sentence does, so that another may follow it. */
function sentenceEnded(text: string): string {
  return /[.!?]$/.test(text) ? text : `${text}.`;
}

/** The setup form's fields; the setup code is given by the account's first device only. */
export type SyncSetupFields = { readonly serverUrl: string; readonly user: string; readonly password: string; readonly setupCode: string };

/** The request the setup form sends, and the fields as they stand once it is sent: the password and the code cleared, so that they stay no longer than they must. */
export function syncSetupTake(fields: SyncSetupFields): { readonly request: SyncSetupRequest; readonly fields: SyncSetupFields } {
  const setupCode = fields.setupCode.trim();
  return {
    request: {
      server_url: fields.serverUrl.trim(),
      user: fields.user.trim(),
      password: fields.password,
      ...(setupCode === "" ? {} : { setup_code: setupCode }),
    },
    fields: { ...fields, password: "", setupCode: "" },
  };
}

/** The request that gives the password again to the server and user sync is set up with (with the setup code, when the account was reset and this device sets it up again), and the fields cleared; undefined when sync is not set up. */
export function syncPasswordAgainTake(
  state: SyncState,
  password: string,
  setupCode: string,
): { readonly request: SyncSetupRequest; readonly password: string; readonly setupCode: string } | undefined {
  if (state.config.kind !== "set-up") {
    return undefined;
  }
  const code = setupCode.trim();
  return {
    request: { server_url: state.config.server_url, user: state.config.user, password, ...(code === "" ? {} : { setup_code: code }) },
    password: "",
    setupCode: "",
  };
}

/** The password-change form's fields: the new password, twice. */
export type SyncPasswordChangeFields = { readonly password: string; readonly repeat: string };

/** The request the password-change form sends and its fields cleared, or why it sends none. */
export function syncPasswordChangeTake(
  fields: SyncPasswordChangeFields,
):
  | { readonly ok: true; readonly request: SyncPasswordChangeRequest; readonly fields: SyncPasswordChangeFields }
  | { readonly ok: false; readonly message: string } {
  if (fields.password !== fields.repeat) {
    return { ok: false, message: "The two passwords differ." };
  }
  return { ok: true, request: { new_password: fields.password }, fields: { password: "", repeat: "" } };
}

/** While a round, a sending or a step on the account runs, Home reads where syncing stands this often, to follow it. */
export const HOME_SYNC_POLL_MS = 2_000;

/** Whether a join or a password change runs: their forms wait for it. */
export function syncAccountBusy(state: SyncState): boolean {
  return state.account?.kind === "joining" || state.account?.kind === "password-changing";
}

/** Whether Home follows something under way. */
export function syncRunning(state: SyncState): boolean {
  return state.round !== undefined || state.pushing || syncAccountBusy(state);
}

/** A failure on the account, with its kind when it is a bug. */
function syncAccountFailureText(what: string, message: string, bug: boolean): string {
  return `${what}: ${sentenceEnded(message)}${bug ? " This is a bug." : ""}`;
}

/** Joining the account or changing its password, under way or how it ended, in a line; undefined when neither has run, and for one that succeeded once the server has stopped taking this device since. */
export function syncAccountText(state: SyncState): string | undefined {
  const account = state.account;
  if (account === undefined || (state.password_needed && (account.kind === "joined" || account.kind === "password-changed"))) {
    return undefined;
  }
  switch (account.kind) {
    case "joining":
      return "Signing in…";
    case "joined":
      switch (account.joined) {
        case "set-up":
          return "Set the account up, with this device as its first.";
        case "signed-in":
          return "Signed in.";
        case "signed-in-code-refused":
          return "The setup code was not taken (it was used already); signed in with the password.";
        default:
          return unreachable(account.joined);
      }
    case "join-failed":
      return syncAccountFailureText("Could not sign in", account.message, account.bug);
    case "password-changing":
      return "Changing the password…";
    case "password-changed":
      return "Password changed. Give the new one to your other devices: each asks for it at its next sync.";
    case "password-change-failed":
      return syncAccountFailureText("The password was not changed", account.message, account.bug);
    default:
      return unreachable(account);
  }
}

/** What Home says while the server no longer takes this device; undefined while it does. */
export function syncPasswordNeededText(state: SyncState): string | undefined {
  return state.password_needed
    ? "Sync stopped: the password was changed, or the account set up again, on another device. Enter the password again."
    : undefined;
}

function syncFileText(kind: SyncFileKind, name: string): string {
  switch (kind) {
    case "snapshot":
      return `Anki snapshot ${name}`;
    case "manifest":
      return `media list ${name}`;
    case "media":
      return `media file ${name}`;
    default:
      return unreachable(kind);
  }
}

function syncCountsText(counts: { sent: number; received: number; files_up: number; files_down: number }): string {
  const files = [counts.files_up > 0 ? `${counts.files_up} files up` : "", counts.files_down > 0 ? `${counts.files_down} files down` : ""].filter(
    (text) => text.length > 0,
  );
  return `sent ${counts.sent}, received ${counts.received}${files.length > 0 ? `, ${files.join(", ")}` : ""}`;
}

/** Why this app does not sync, in a line; undefined when it does. */
export function syncOffText(state: SyncState): string | undefined {
  switch (state.off) {
    case undefined:
      return undefined;
    case "development-build":
      return "Sync is off in this development build: its data is often a copy of a store set up to sync, which would sync as the original. Start it with SHUHARI_SYNC_ALLOW=1 to sync.";
    case "selfdrive-script":
      return "Sync is off while self-driving a script other than sync.";
    case "selfdrive-store-set-up":
      return "Sync is off: the sync self-drive script runs only on a store not yet set up to sync.";
    default:
      return unreachable(state.off);
  }
}

/** The server and user sync is set up with, in a line; undefined when it is not set up. */
export function syncSetUpText(state: SyncState): string | undefined {
  switch (state.config.kind) {
    case "none":
      return undefined;
    case "set-up":
      return `Syncing with ${state.config.server_url} as ${state.config.user}.`;
    case "unusable":
      return `The sync settings cannot be used: ${state.config.message}`;
    default:
      return unreachable(state.config);
  }
}

/** What is under way, or how the last round ended, in a line; undefined before any round. */
export function syncLastText(state: SyncState, nowMs: number): string | undefined {
  const last = syncRoundText(state, nowMs);
  if (!state.pushing || state.round === "exchanging") {
    return last;
  }
  return last === undefined ? "Sending…" : `${last} Sending…`;
}

function syncRoundText(state: SyncState, nowMs: number): string | undefined {
  if (state.round === "exchanging") {
    return `Syncing… (since ${timeLocalText(state.round_since_ms ?? nowMs, nowMs)})`;
  }
  const last = state.last;
  const media = state.round === "media" ? " Fetching media files…" : "";
  if (last === undefined) {
    return undefined;
  }
  switch (last.kind) {
    case "finished":
      return `Synced at ${timeLocalText(last.time_ms, nowMs)}: ${syncCountsText(last.counts)}.${media}`;
    case "interrupted":
      return `Interrupted at ${timeLocalText(last.time_ms, nowMs)} as a card went up; will resume (${syncCountsText(last.counts)}).`;
    case "failed": {
      const before = state.finished_ms === undefined ? "" : ` Last synced at ${timeLocalText(state.finished_ms, nowMs)}.`;
      if (last.import_stopped !== undefined) {
        const stopped = last.import_stopped;
        return `Receiving stopped at ${timeLocalText(last.time_ms, nowMs)}: an import needs the ${syncFileText(stopped.file_kind, stopped.name)}, which no device has sent; it goes on once the device that made the import syncs.${before}`;
      }
      return `Sync failed at ${timeLocalText(last.time_ms, nowMs)}: ${sentenceEnded(last.message)}${before}`;
    }
    default:
      return unreachable(last);
  }
}

function syncWarningText(warning: SyncWarning, nowMs: number): string {
  switch (warning.kind) {
    case "clock-skew":
      return `This device's clock reads ${timeLocalText(warning.local_ms, nowMs)}, the server's ${timeLocalText(warning.server_ms, nowMs)}: what you do here is put where this device's clock says.`;
    case "file-too-large":
      return `Not sent, larger than a server takes (${warning.bytes} bytes): ${syncFileText(warning.file_kind, warning.name)}.`;
    case "file-damaged":
      return `Not sent, damaged on this device (${warning.detail}): ${syncFileText(warning.file_kind, warning.name)}.`;
    case "file-refused":
      return `The server refused the ${syncFileText(warning.file_kind, warning.name)}: ${warning.detail}`;
    case "file-lacking":
      return `An import needs the ${syncFileText(warning.file_kind, warning.name)}, which is neither here nor on the server.`;
    case "media-absent":
      return `${warning.count} media ${warning.count === 1 ? "file is" : "files are"} not on the server; ${warning.count === 1 ? "it comes" : "they come"} once a device that has them syncs.`;
    case "media-damaged":
      return `${warning.count} media ${warning.count === 1 ? "file here is" : "files here are"} damaged (not of the size their list says).`;
    case "media-failed":
      return `Fetching media files stopped: ${warning.message}`;
    case "media-unserved":
      return `The media received cannot be shown until the app restarts: ${warning.message}`;
    case "records-unreadable":
      return `${warning.count} ${warning.count === 1 ? "record" : "records"} on the server could not be read (damaged, or not written by a device of this account), and ${warning.count === 1 ? "was" : "were"} passed over.`;
    case "deck-import-stale":
      return `Warning: ${sentenceEnded(warning.message)}`;
    case "records-newer":
      return `${warning.count} ${warning.count === 1 ? "record was" : "records were"} written by a newer version of Shuhari and passed over; this device does not have what they hold.`;
    default:
      return unreachable(warning);
  }
}

/** Everything about syncing the user should know beyond the last round, one plain line each. */
export function syncWarningLines(state: SyncState, nowMs: number): string[] {
  const lines: string[] = [];
  if (state.config.kind === "set-up" && state.config.unencrypted) {
    lines.push("The connection is not encrypted: the password and your data are sent in the clear. Use an https:// address.");
  }
  if (state.push_failed !== undefined) {
    lines.push(
      `Sending at ${timeLocalText(state.push_failed.time_ms, nowMs)} failed: ${sentenceEnded(state.push_failed.message)} It is tried again at the next sync; nothing is lost.`,
    );
  }
  if (state.events_unknown > 0) {
    lines.push("A newer version of Shuhari wrote some of this history: update this device.");
  }
  for (const warning of state.warnings) {
    lines.push(syncWarningText(warning, nowMs));
  }
  if (state.media !== undefined && state.media.here < state.media.wanted) {
    lines.push(`${state.media.here} of ${state.media.wanted} media files here.`);
  }
  return lines;
}

/** The pages Home's main page opens, in the order its header offers them. */
export const HOME_PAGES = ["collection", "settings", "sync"] as const;

export type HomePageOther = (typeof HOME_PAGES)[number];

/** Home's own pages: main, what to do now, and the pages it opens. */
export type HomePage = "main" | HomePageOther;

/** Each page's title, which is also the name of the button that opens it. */
export const HOME_PAGE_TITLES: Readonly<Record<HomePageOther, string>> = { collection: "Collection", settings: "Settings", sync: "Sync" };

/** Whether Escape leaves a page, given the tag of the element the key went to: not while a form field has the focus, where Escape is the field's own. */
export function homePageEscapeLeaves(tagName: string | undefined): boolean {
  return tagName !== "INPUT" && tagName !== "SELECT" && tagName !== "TEXTAREA";
}

export type HomePointerKind =
  | "import-none"
  | "importing"
  | "anki-question"
  | "model-too-little"
  | "sync-off"
  | "sync-none"
  | "sync-unusable"
  | "sync-password"
  | "sync-failed"
  | "sync-send-failed"
  | "sync-warnings";

/** A line on main saying that something on another page wants the user. */
export type HomePointer = { readonly kind: HomePointerKind; readonly page: HomePageOther; readonly text: string };

/** What main points to on the other pages, from what the app model holds: at most a line for each page, Collection, Settings, then Sync. On Android, where cards come by sync, nothing imported is no matter for Collection. */
export function homePointers(input: {
  readonly status: Status | undefined;
  readonly info: AppInfo | undefined;
  readonly sync: SyncState | undefined;
  readonly importing: boolean;
  readonly ankiRefusal: AnkiImportRefusal | undefined;
  /** What the user typed into the Anki import's field, if anything. */
  readonly ankiImportPath: string | undefined;
  readonly android: boolean;
}): HomePointer[] {
  const { status, sync } = input;
  const pointers: HomePointer[] = [];
  const ankiQuestion = ankiReplaceOffered(input.ankiRefusal, importPathShown(input.ankiImportPath, status, input.info), status) !== undefined;
  if (input.importing) {
    pointers.push({ kind: "importing", page: "collection", text: "An import is running." });
  } else if (ankiQuestion) {
    pointers.push({ kind: "anki-question", page: "collection", text: "The Anki import waits for your answer." });
  } else if (status !== undefined && status.import_latest === undefined && !input.android) {
    pointers.push({ kind: "import-none", page: "collection", text: "Nothing is imported yet." });
  }
  if (status !== undefined && status.model === undefined && status.model_fit.due.kind === "too-little") {
    pointers.push({ kind: "model-too-little", page: "settings", text: "No model is in use, and the history is too little to fit one." });
  }
  const syncPointer = sync === undefined ? undefined : homeSyncPointer(sync);
  if (syncPointer !== undefined) {
    pointers.push(syncPointer);
  }
  return pointers;
}

/** The most pressing of what the Sync page has to say, if anything wants the user there. */
function homeSyncPointer(sync: SyncState): HomePointer | undefined {
  const pointer = (kind: HomePointerKind, text: string): HomePointer => ({ kind, page: "sync", text });
  if (sync.off !== undefined) {
    return pointer("sync-off", "Sync is off.");
  }
  switch (sync.config.kind) {
    case "none":
      return pointer("sync-none", "Sync is not set up.");
    case "unusable":
      return pointer("sync-unusable", "The sync settings cannot be used.");
    case "set-up":
      break;
    default:
      return unreachable(sync.config);
  }
  if (sync.password_needed) {
    return pointer("sync-password", "Sync stopped: enter the password again.");
  }
  if (sync.last?.kind === "failed") {
    return pointer("sync-failed", "The last sync failed.");
  }
  if (sync.push_failed !== undefined) {
    return pointer("sync-send-failed", "Sending to the server failed; it is tried again at the next sync.");
  }
  // The lines' number does not depend on the time they are worded against.
  if (syncWarningLines(sync, 0).length > 0) {
    return pointer("sync-warnings", "Sync has warnings.");
  }
  return undefined;
}
