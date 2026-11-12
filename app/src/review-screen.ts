// The review screen's logic, without a DOM: the states, which actions each allows (the buttons shown and the keys that work are both derived from that one list), and the controller that turns actions into commands with the times and focus lapses the core records. The Svelte view only renders `ReviewView` and forwards DOM events here.
//
// Decisions this encodes:
// - "New card" is offered on a question that is up (and on the nothing-due screen) when another new card exists; on a question it first abandons the card up, which the log records as a `review-abandoned` with its shown time.
// - "Undo" is offered after a review this screen wrote, while the next card is up (its question shown or its answer loaded) or nothing is due, until the next review is written. It leaves the card up as it is, shows the previous card's answer with what was recorded for it, and writes a chosen grade as a `review-correction` (a stuck press can be graded; the grade then replaces it for scheduling). Correcting or leaving it returns to the same card in the same phase. While the undo view covers a card, that time is a focus lapse of the card, so its think time stays honest.
// - A guess mark: on the answer of "Show answer", `g` (or its button) toggles "that was a guess", which the grade then carries; nothing is sent until the grade. A stuck press is never a guess, so it is not offered there. The undo view of a review with a grade in force toggles the mark the same way: a grade chosen then carries the mark if it was changed, "Change only the mark" writes a correction of the mark alone, and "Leave it as it is" writes nothing, whatever was toggled.
// - On a new card's first showing (the scheduler picked a new card) the stuck button reads "New to me": the same stuck press, worded for a card never seen.
// - A step the core refuses because it is in another state (a `transition` error: the front end out of step) goes to the failed state, whose Retry and Back take down whatever is up first; any other refusal leaves the screen as it was, so the same press can be tried again.
// - Every time sent is the moment of the DOM event (a key or click's `timeStamp`; the frame's load, one animation frame later), not when the handler ran.
// - The scheduler's own pick is asked for with `stop_below_good`: below a good time, and not finishing cards in their first day, the core puts no card up and says so, from the survey it would have picked from, and the screen offers "Keep going" (`review_ahead`: the cards still on offer, then cards ahead of time) or "Done". Once the user keeps going it does not ask again in this sitting until a card comes with the level a good time or better, and meanwhile takes the next card by working ahead. A sitting begun from Home below a good time is kept going from its first card: the owner chose to sit down then.

import { focusLapsesCreate } from "./focus-lapses";
import type {
  EventWritten,
  Indicator,
  MediaSound,
  OutlookIntake,
  OutlookLearners,
  RevealButton,
  ReviewCard,
  ReviewNext,
  ReviewPreviousCard,
  ReviewReason,
} from "./generated/ipc";
import { cardsText, indicatorBelowGood } from "./home-model";
import { type CommandRun, ErrorCommand } from "./ipc";
import type { SoundPlayer } from "./sound-player";

export type Grade = 1 | 2 | 3 | 4;
export const GRADES: readonly Grade[] = [1, 2, 3, 4];

/** A document for the card frame; `generation` tells its load event from a previous document's. */
export type ReviewFrame = { readonly document: string; readonly generation: number };

export type ReviewStateQuestion = { readonly kind: "question"; readonly card: ReviewCard; readonly frame: ReviewFrame; readonly shown: boolean };

export type ReviewStateAnswer = {
  readonly kind: "answer";
  readonly card: ReviewCard;
  readonly button: RevealButton;
  readonly frame: ReviewFrame;
  readonly sounds: readonly MediaSound[];
  /** When the answer frame loaded; until then nothing can be graded, since the grade records it. */
  readonly answerShownMs: number | undefined;
  /** Whether the grade to come is marked as a guess. */
  readonly guessed: boolean;
};

/** Nothing due: `nextAtMs` is when anything comes, a learner or lapse return included, which the screen wakes for; `learners` how many cards in their first day wait and when the first comes; `intake` whether the day's target holds new cards back. */
export type ReviewStateNothing = {
  readonly kind: "nothing";
  readonly nextAtMs: number | undefined;
  readonly newAvailable: number;
  readonly learners: OutlookLearners;
  readonly intake: OutlookIntake;
  readonly indicator: Indicator;
};

/** After a review, below a good time and not finishing a first day: the screen says so and offers to keep going or stop. */
export type ReviewStateBelowGood = { readonly kind: "below-good"; readonly indicator: Indicator };

export type ReviewState =
  | { readonly kind: "loading" }
  /** The front end and the core disagree about what is up; retry or go back, both of which first take down whatever is. */
  | { readonly kind: "failed" }
  | ReviewStateNothing
  | ReviewStateBelowGood
  | ReviewStateQuestion
  | ReviewStateAnswer
  | {
      readonly kind: "undo";
      readonly previous: ReviewPreviousCard;
      readonly frame: ReviewFrame;
      readonly loaded: boolean;
      /** The guess mark as the view now has it: the recorded one until toggled. */
      readonly guessed: boolean;
      /** Where the screen returns to: the card up (still up in the core), the nothing-due screen or the below-good prompt. */
      readonly resume: ReviewStateQuestion | ReviewStateAnswer | ReviewStateNothing | ReviewStateBelowGood;
    };

export type ReviewAction =
  | { readonly kind: "reveal"; readonly button: RevealButton }
  | { readonly kind: "grade"; readonly grade: Grade }
  /** Toggles the guess mark of the answer up, or of the review in the undo view. */
  | { readonly kind: "guess" }
  | { readonly kind: "continue" }
  | { readonly kind: "new" }
  | { readonly kind: "undo" }
  | { readonly kind: "correct"; readonly grade: Grade }
  /** Writes the undo view's changed guess mark alone. */
  | { readonly kind: "correct-mark" }
  | { readonly kind: "undo-leave" }
  | { readonly kind: "replay" }
  | { readonly kind: "retry" }
  /** Below a good time: go on, working ahead. */
  | { readonly kind: "keep-going" }
  /** Below a good time: stop, back to Home. */
  | { readonly kind: "done" }
  | { readonly kind: "back" };

export type ReviewView = {
  readonly state: ReviewState;
  /** A step is running; actions arriving meanwhile are dropped. */
  readonly busy: boolean;
  readonly undoAvailable: boolean;
  readonly actions: readonly ReviewAction[];
};

/** A key press as the DOM reports it. */
export type ReviewKeyEvent = {
  readonly key: string;
  readonly repeat: boolean;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly metaKey: boolean;
  /** The event's `timeStamp`, turned into Unix ms by `ReviewDeps.eventTime`. */
  readonly timeStamp: number;
};

function unreachable(value: never): never {
  throw new Error(`unhandled case ${JSON.stringify(value)}`);
}

/** The sounds of the side on screen. */
export function reviewSounds(state: ReviewState): readonly MediaSound[] {
  switch (state.kind) {
    case "question":
      return state.card.question_sounds;
    case "answer":
      return state.sounds;
    case "undo":
      return state.previous.answer_sounds;
    case "loading":
    case "failed":
    case "nothing":
    case "below-good":
      return [];
    default:
      return unreachable(state);
  }
}

/** The indicator reading the screen shows for `state`: the card's decision's, or the one the state was entered with. */
export function reviewStateIndicator(state: ReviewState): Indicator | undefined {
  switch (state.kind) {
    case "question":
    case "answer":
      return state.card.indicator;
    case "nothing":
    case "below-good":
      return state.indicator;
    case "undo":
      return reviewStateIndicator(state.resume);
    case "loading":
    case "failed":
      return undefined;
    default:
      return unreachable(state);
  }
}

/** The actions `state` allows, in the order the buttons show them. */
export function reviewActions(state: ReviewState, undoAvailable: boolean): readonly ReviewAction[] {
  const replay: readonly ReviewAction[] = reviewSounds(state).length > 0 ? [{ kind: "replay" }] : [];
  const undo: readonly ReviewAction[] = undoAvailable ? [{ kind: "undo" }] : [];
  const back: ReviewAction = { kind: "back" };
  switch (state.kind) {
    case "loading":
      return [];
    case "failed":
      return [{ kind: "retry" }, back];
    case "nothing":
      return [...(state.newAvailable > 0 ? [{ kind: "new" } as const] : []), ...undo, back];
    case "below-good":
      return [{ kind: "keep-going" }, { kind: "done" }, ...undo, back];
    case "question":
      if (!state.shown) {
        return [back];
      }
      return [
        { kind: "reveal", button: "show" },
        { kind: "reveal", button: "stuck" },
        ...(state.card.new_available_other > 0 ? [{ kind: "new" } as const] : []),
        ...undo,
        ...replay,
        back,
      ];
    case "answer":
      if (state.answerShownMs === undefined) {
        return [back];
      }
      return [
        ...(state.button === "show"
          ? [...GRADES.map((grade) => ({ kind: "grade", grade }) as const), { kind: "guess" } as const]
          : [{ kind: "continue" } as const]),
        ...undo,
        ...replay,
        back,
      ];
    case "undo": {
      if (!state.loaded) {
        return [{ kind: "undo-leave" }, back];
      }
      // A stuck press no correction has graded cannot be a guess.
      const markable = state.previous.grade !== undefined;
      return [
        ...GRADES.map((grade) => ({ kind: "correct", grade }) as const),
        ...(markable ? [{ kind: "guess" } as const] : []),
        ...(markable && state.guessed !== state.previous.guessed ? [{ kind: "correct-mark" } as const] : []),
        ...replay,
        { kind: "undo-leave" },
        back,
      ];
    }
    default:
      return unreachable(state);
  }
}

/** The keys that trigger an action. */
export function reviewActionKeys(action: ReviewAction): readonly string[] {
  switch (action.kind) {
    case "reveal":
      return action.button === "show" ? [" "] : ["s"];
    case "grade":
    case "correct":
      return [String(action.grade)];
    case "guess":
      return ["g"];
    case "correct-mark":
      return ["Enter"];
    case "continue":
      return [" ", "Enter"];
    case "new":
      return ["n"];
    case "undo":
      return ["u"];
    case "replay":
      return ["r"];
    case "keep-going":
      return ["k"];
    case "undo-leave":
    case "retry":
    case "done":
    case "back":
      return [];
    default:
      return unreachable(action);
  }
}

/** The action a key press triggers among those allowed, if any. A held key's repeats and a key pressed with Ctrl, Alt or Meta trigger nothing. */
export function reviewKeyEventAction(actions: readonly ReviewAction[], event: ReviewKeyEvent): ReviewAction | undefined {
  if (event.repeat || event.ctrlKey || event.altKey || event.metaKey) {
    return undefined;
  }
  return actions.find((action) => reviewActionKeys(action).includes(event.key));
}

/** A stable name for an action, for the DOM (`data-action`) and for comparing actions. */
export function reviewActionId(action: ReviewAction): string {
  switch (action.kind) {
    case "reveal":
      return `reveal-${action.button}`;
    case "grade":
    case "correct":
      return `${action.kind}-${action.grade}`;
    case "guess":
    case "correct-mark":
    case "continue":
    case "new":
    case "undo":
    case "undo-leave":
    case "replay":
    case "retry":
    case "keep-going":
    case "done":
    case "back":
      return action.kind;
    default:
      return unreachable(action);
  }
}

export const GRADE_LABELS: Readonly<Record<Grade, string>> = { 1: "Again", 2: "Hard", 3: "Good", 4: "Easy" };

/** Whether the grade to give is marked as a guess in `state`. */
function stateGuessed(state: ReviewState): boolean {
  return (state.kind === "answer" || state.kind === "undo") && state.guessed;
}

/** An action's label in `state`, which words the stuck button for a new card and shows the guess mark. */
export function reviewActionLabel(action: ReviewAction, state: ReviewState): string {
  switch (action.kind) {
    case "reveal":
      if (action.button === "show") {
        return "Show answer";
      }
      return state.kind === "question" && state.card.pick === "new" ? "New to me" : "I'm stuck";
    case "grade":
    case "correct":
      return stateGuessed(state) ? `${GRADE_LABELS[action.grade]} (a guess)` : GRADE_LABELS[action.grade];
    case "guess":
      return stateGuessed(state) ? "Marked as a guess" : "That was a guess";
    case "correct-mark":
      return "Change only the mark";
    case "continue":
      return "Continue";
    case "new":
      return "New card";
    case "undo":
      return "Undo";
    case "undo-leave":
      return "Leave it as it is";
    case "replay":
      return "Replay sound";
    case "retry":
      return "Try again";
    case "keep-going":
      return "Keep going";
    case "done":
      return "Done";
    case "back":
      return "Back";
    default:
      return unreachable(action);
  }
}

/** Why the card is up, in words for the header, for a card in its first day; nothing for the other reasons, whose header says enough. */
export function reviewReasonText(reason: ReviewReason): string | undefined {
  switch (reason) {
    case "learning":
      return "learning";
    case "learning-confirm":
      return "confirming";
    case "learning-followup":
      return "follow-up";
    case "lapse-return":
    case "ahead":
    case "due":
    case "new":
      return undefined;
    default: {
      const unknown: never = reason;
      throw new Error(`unknown reason ${unknown}`);
    }
  }
}

/** What the undo view says was recorded for the previous review. */
export function reviewPreviousText(previous: ReviewPreviousCard): string {
  const mark = previous.guessed ? " You marked it as a guess." : "";
  if (previous.reveal_button === "stuck") {
    return previous.grade === undefined
      ? "You pressed I'm stuck. Choosing a grade replaces the stuck press for scheduling."
      : `You pressed I'm stuck, since corrected to ${GRADE_LABELS[previous.grade]}.${mark}`;
  }
  return previous.grade === undefined ? `You showed the answer.${mark}` : `You graded ${GRADE_LABELS[previous.grade]}.${mark}`;
}

/** How long after a "next card at" to look again, so the core's clock has surely passed it. */
const TIMER_MARGIN_MS = 500;
/** The shortest wait, so a time already past cannot make the screen ask in a tight loop. */
const TIMER_DELAY_MIN_MS = 1_000;
/** The longest single wait: after a sleep or a clock change a long timer fires late or early, so the clock is looked at again at least this often. */
const TIMER_CHECK_MAX_MS = 60_000;

export type TimerClock = {
  now(): number;
  /** Calls `fire` after `delayMs`; returns a function that cancels it. */
  timerSet(delayMs: number, fire: () => void): () => void;
};

/** Calls `fire` once the clock has passed `atMs` (by a margin), checking the clock rather than trusting one timer; returns a function that cancels it. */
export function timerDue(clock: TimerClock, atMs: number, fire: () => void): () => void {
  let cancel: () => void = () => undefined;
  const arm = (): void => {
    const delay = Math.min(Math.max(atMs + TIMER_MARGIN_MS - clock.now(), TIMER_DELAY_MIN_MS), TIMER_CHECK_MAX_MS);
    cancel = clock.timerSet(delay, () => {
      if (timerIsDue(clock, atMs)) {
        fire();
      } else {
        arm();
      }
    });
  };
  arm();
  return () => cancel();
}

export function timerIsDue(clock: Pick<TimerClock, "now">, atMs: number): boolean {
  return clock.now() >= atMs + TIMER_MARGIN_MS;
}

export type ReviewDeps = TimerClock & {
  run: CommandRun;
  sounds: SoundPlayer;
  /** Whether the window is away (unfocused or hidden) now. */
  away(): boolean;
  /** A DOM event's `timeStamp` as Unix ms. */
  eventTime(timeStamp: number): number;
  onChange(view: ReviewView): void;
  onError(error: unknown): void;
  onWarnings(warnings: readonly string[]): void;
  /** The user went back; the screen is done. */
  onLeave(): void;
};

/** How a sitting begins: on the scheduler's pick or, with `newCard`, a new card; with `keepGoing` (Home was below a good time), kept going from the start. */
export type ReviewOpening = { readonly newCard: boolean; readonly keepGoing: boolean };

/** The below-good prompt's offer, saying what "Keep going" will show: the cards still on offer, then cards ahead of time. */
export function reviewKeepGoingText(indicator: Indicator): string {
  const cards = indicator.on_offer_cards;
  return cards === 0
    ? "Nothing is left on offer. Stop here, or keep going with cards ahead of time."
    : `Stop here, or keep going: ${cardsText(cards)} ${cards === 1 ? "is" : "are"} still on offer, and after ${cards === 1 ? "it" : "them"}, cards ahead of time.`;
}

export type ReviewController = {
  view(): ReviewView;
  /** Asks for the first card. */
  start(opening: ReviewOpening): Promise<void>;
  key(event: ReviewKeyEvent): Promise<void>;
  /** A button pressed at `timeMs`. */
  act(action: ReviewAction, timeMs: number): Promise<void>;
  /** The card frame finished loading document `generation` (images included) and has been painted, at `timeMs`. */
  frameLoaded(generation: number, timeMs: number): Promise<void>;
  /** The window became away (unfocused or hidden) or came back, at `timeMs`. */
  focusChanged(away: boolean, timeMs: number): void;
  /** The window is closing: takes down the card up, with its focus lapses. Once. */
  close(): Promise<void>;
  /** Resolves once no step is running. */
  idle(): Promise<void>;
};

function isTransition(error: unknown): boolean {
  return error instanceof ErrorCommand && error.report.kind === "transition";
}

export function reviewControllerCreate(deps: ReviewDeps): ReviewController {
  let state: ReviewState = { kind: "loading" };
  let busy = false;
  let undoAvailable = false;
  let generation = 0;
  let running: Promise<void> = Promise.resolve();
  let timerCancel: (() => void) | undefined;
  let finished = false;
  let closing: Promise<void> | undefined;
  /** The user chose to keep going below a good time, or sat down below one; cleared when a step comes with the level a good time or better. */
  let keepGoing = false;
  const lapses = focusLapsesCreate(deps.away());

  function view(): ReviewView {
    return { state, busy, undoAvailable, actions: reviewActions(state, undoAvailable) };
  }

  function notify(): void {
    deps.onChange(view());
  }

  function timerClear(): void {
    timerCancel?.();
    timerCancel = undefined;
  }

  function stateSet(next: ReviewState): void {
    timerClear();
    state = next;
    if (next.kind === "nothing" && next.nextAtMs !== undefined && !finished) {
      timerCancel = timerDue(deps, next.nextAtMs, () => {
        timerCancel = undefined;
        if (state === next) {
          stepRun(() => next_("next")).catch(deps.onError);
        }
      });
    }
    notify();
  }

  function frame(document: string): ReviewFrame {
    generation += 1;
    return { document, generation };
  }

  function warningsReport(written: EventWritten): void {
    if (written.warnings.length > 0) {
      deps.onWarnings(written.warnings);
    }
  }

  /** Runs one step, unless one is running: an action arriving meanwhile (a double press, a key during a slow command) is an expected race and is dropped. */
  function stepRun(work: () => Promise<void>): Promise<void> {
    if (busy || finished) {
      return Promise.resolve();
    }
    busy = true;
    notify();
    running = (async () => {
      try {
        await work();
      } catch (error) {
        deps.onError(error);
      } finally {
        busy = false;
        notify();
      }
    })();
    return running;
  }

  function present(next: ReviewNext): void {
    deps.sounds.stop();
    lapses.stop();
    if (next.kind === "below-good") {
      stateSet({ kind: "below-good", indicator: next.indicator });
      return;
    }
    if (!indicatorBelowGood(next.kind === "nothing" ? next.indicator.level : next.card.indicator.level)) {
      keepGoing = false;
    }
    if (next.kind === "nothing") {
      stateSet({
        kind: "nothing",
        nextAtMs: next.next_at_ms,
        newAvailable: next.new_available,
        learners: next.learners,
        intake: next.intake,
        indicator: next.indicator,
      });
      return;
    }
    stateSet({ kind: "question", card: next.card, frame: frame(next.card.question_document), shown: false });
  }

  type Ask = "next" | "new" | "ahead";

  /** The step for `ask`; the scheduler's own pick asked to stop below a good time unless the user keeps going. */
  function askRun(ask: Ask): Promise<ReviewNext> {
    switch (ask) {
      case "next":
        return deps.run("review_next", { stop_below_good: !keepGoing });
      case "new":
        return deps.run("review_new", null);
      case "ahead":
        return deps.run("review_ahead", null);
      default:
        throw new Error(`unhandled ask ${JSON.stringify(ask satisfies never)}`);
    }
  }

  async function next_(ask: Ask): Promise<void> {
    stateSet({ kind: "loading" });
    try {
      present(await askRun(ask));
    } catch (error) {
      deps.onError(error);
      stateSet({ kind: "failed" });
    }
  }

  /** After a review: working ahead while the user keeps going, otherwise the scheduler's own pick, which the core answers with the prompt below a good time. */
  async function afterReview(): Promise<void> {
    await next_(keepGoing ? "ahead" : "next");
  }

  /** Takes down the card up, sending the lapses since the last step; throws if the core refused. */
  async function abandon(answerShownMs: number | undefined): Promise<void> {
    const sent = lapses.pending();
    const outcome = await deps.run("review_abandon", { answer_shown_ms: answerShownMs, focus_lapses: [...sent.lapses] });
    lapses.commit(sent);
    lapses.stop();
    deps.sounds.stop();
    if (outcome.kind === "written") {
      warningsReport(outcome.written);
    }
  }

  /** After a failure nothing is known about what the core has up, so this claims nothing about it (no lapses, no answer time): it takes down whatever is up, and a refusal because nothing is is reported and otherwise ignored. */
  async function abandonUnknown(): Promise<void> {
    lapses.stop();
    deps.sounds.stop();
    try {
      const outcome = await deps.run("review_abandon", { focus_lapses: [] });
      if (outcome.kind === "written") {
        warningsReport(outcome.written);
      }
    } catch (error) {
      deps.onError(error);
    }
  }

  /** Runs `write`; on failure reports it and puts `resume` back so the user can try the same action again, or, if the core is in another state than the screen thought, goes to the failed state. Returns whether it succeeded. */
  async function attempt(resume: ReviewState, write: () => Promise<void>): Promise<boolean> {
    try {
      await write();
      return true;
    } catch (error) {
      deps.onError(error);
      stateSet(isTransition(error) ? { kind: "failed" } : resume);
      return false;
    }
  }

  function leave(): void {
    finished = true;
    timerClear();
    deps.sounds.stop();
    deps.onLeave();
  }

  /** Back from the undo view to what it covered, at `timeMs`, re-rendering the card's frame. */
  function undoReturn(at: Extract<ReviewState, { kind: "undo" }>, timeMs: number): void {
    const resume = at.resume;
    if (resume.kind === "nothing" || resume.kind === "below-good") {
      stateSet(resume);
      return;
    }
    lapses.coveredSet(false, timeMs);
    stateSet({ ...resume, frame: frame(resume.frame.document) });
  }

  async function perform(action: ReviewAction, timeMs: number): Promise<void> {
    const at = state;
    switch (action.kind) {
      case "reveal": {
        if (at.kind !== "question") {
          return;
        }
        const sent = lapses.pending();
        await attempt(at, async () => {
          const answer = await deps.run("review_reveal", { button: action.button, reveal_ms: timeMs, focus_lapses: [...sent.lapses] });
          lapses.commit(sent);
          deps.sounds.stop();
          stateSet({
            kind: "answer",
            card: at.card,
            button: action.button,
            frame: frame(answer.answer_document),
            sounds: answer.answer_sounds,
            answerShownMs: undefined,
            guessed: false,
          });
        });
        return;
      }
      case "grade":
      case "continue": {
        if (at.kind !== "answer" || at.answerShownMs === undefined) {
          return;
        }
        const answerShownMs = at.answerShownMs;
        const sent = lapses.pending();
        const done = await attempt(at, async () => {
          const written =
            action.kind === "grade"
              ? await deps.run("review_grade", {
                  grade: action.grade,
                  guessed: at.guessed,
                  answer_shown_ms: answerShownMs,
                  answered_ms: timeMs,
                  focus_lapses: [...sent.lapses],
                })
              : await deps.run("review_continue", { answer_shown_ms: answerShownMs, continued_ms: timeMs, focus_lapses: [...sent.lapses] });
          lapses.commit(sent);
          lapses.stop();
          undoAvailable = true;
          warningsReport(written);
        });
        if (done) {
          await afterReview();
        }
        return;
      }
      case "guess":
        if ((at.kind === "answer" && at.answerShownMs !== undefined) || at.kind === "undo") {
          stateSet({ ...at, guessed: !at.guessed });
        }
        return;
      case "new": {
        if (at.kind === "question" && !(await attempt(at, () => abandon(undefined)))) {
          return;
        }
        await next_("new");
        return;
      }
      case "keep-going":
        if (at.kind === "below-good") {
          keepGoing = true;
          await next_("ahead");
        }
        return;
      case "done":
        if (at.kind === "below-good") {
          leave();
        }
        return;
      case "undo": {
        if (at.kind !== "question" && at.kind !== "answer" && at.kind !== "nothing" && at.kind !== "below-good") {
          return;
        }
        let previous: ReviewPreviousCard;
        try {
          const found = await deps.run("review_previous", null);
          if (found.kind === "nothing") {
            throw new Error("there is no earlier review in this session to undo");
          }
          previous = found.previous;
        } catch (error) {
          deps.onError(error);
          return;
        }
        deps.sounds.stop();
        if (at.kind === "question" || at.kind === "answer") {
          lapses.coveredSet(true, timeMs);
        }
        stateSet({ kind: "undo", previous, frame: frame(previous.answer_document), loaded: false, guessed: previous.guessed, resume: at });
        return;
      }
      case "correct": {
        if (at.kind !== "undo") {
          return;
        }
        // The mark goes with the grade only if it was changed, so a grade alone leaves the recorded one.
        const mark = at.guessed === at.previous.guessed ? {} : { guessed: at.guessed };
        const done = await attempt(at, async () => {
          warningsReport(await deps.run("review_correct", { review_event_id: at.previous.review_event_id, grade: action.grade, ...mark }));
        });
        if (done) {
          undoReturn(at, timeMs);
        }
        return;
      }
      case "correct-mark": {
        if (at.kind !== "undo") {
          return;
        }
        const done = await attempt(at, async () => {
          warningsReport(await deps.run("review_correct", { review_event_id: at.previous.review_event_id, guessed: at.guessed }));
        });
        if (done) {
          undoReturn(at, timeMs);
        }
        return;
      }
      case "undo-leave":
        if (at.kind === "undo") {
          undoReturn(at, timeMs);
        }
        return;
      case "replay":
        deps.sounds.play(reviewSounds(at));
        return;
      case "retry":
        await abandonUnknown();
        await next_("next");
        return;
      case "back": {
        if (at.kind === "failed") {
          await abandonUnknown();
          leave();
          return;
        }
        const card = at.kind === "undo" ? at.resume : at;
        if (card.kind === "question" && !(await attempt(at, () => abandon(undefined)))) {
          return;
        }
        if (card.kind === "answer" && !(await attempt(at, () => abandon(card.answerShownMs)))) {
          return;
        }
        leave();
        return;
      }
      default:
        unreachable(action);
    }
  }

  function act(action: ReviewAction, timeMs: number): Promise<void> {
    const id = reviewActionId(action);
    // A press of a button the state no longer offers (it changed under the pointer) is an expected race and is dropped.
    if (!reviewActions(state, undoAvailable).some((allowed) => reviewActionId(allowed) === id)) {
      return Promise.resolve();
    }
    if (action.kind === "replay") {
      deps.sounds.play(reviewSounds(state));
      return Promise.resolve();
    }
    return stepRun(() => perform(action, timeMs));
  }

  async function frameLoaded(loaded: number, timeMs: number): Promise<void> {
    // A load that arrives during a step waits for it; it is never dropped, since the core needs the shown time.
    await running;
    const at = state;
    if (!("frame" in at) || at.frame.generation !== loaded) {
      // The load of a document no longer on screen: expected after a quick change, and dropped.
      return;
    }
    switch (at.kind) {
      case "question":
        // A question returned to after undo was reported shown already.
        if (!at.shown) {
          await stepRun(async () => {
            await attempt({ kind: "failed" }, async () => {
              await deps.run("review_shown", { shown_ms: timeMs });
              lapses.start(timeMs);
              stateSet({ ...at, shown: true });
              deps.sounds.play(at.card.question_sounds);
            });
          });
        }
        return;
      case "answer":
        if (at.answerShownMs === undefined) {
          stateSet({ ...at, answerShownMs: timeMs });
          deps.sounds.play(at.sounds);
        }
        return;
      case "undo":
        if (!at.loaded) {
          stateSet({ ...at, loaded: true });
          deps.sounds.play(at.previous.answer_sounds);
        }
        return;
      default:
        unreachable(at);
    }
  }

  async function closeOnce(): Promise<void> {
    await running;
    finished = true;
    timerClear();
    deps.sounds.stop();
    const at = state;
    if (at.kind === "failed") {
      await abandonUnknown();
      return;
    }
    const card = at.kind === "undo" ? at.resume : at;
    if (card.kind === "question" || card.kind === "answer") {
      try {
        await abandon(card.kind === "answer" ? card.answerShownMs : undefined);
      } catch (error) {
        deps.onError(error);
      }
    }
  }

  return {
    view,
    start: (opening) => {
      keepGoing = opening.keepGoing;
      return stepRun(() => next_(opening.newCard ? "new" : "next"));
    },
    key(event) {
      const action = reviewKeyEventAction(reviewActions(state, undoAvailable), event);
      return action === undefined ? Promise.resolve() : act(action, deps.eventTime(event.timeStamp));
    },
    act,
    frameLoaded,
    focusChanged(away, timeMs) {
      lapses.awaySet(away, timeMs);
      // Coming back after a sleep: the next card may be due although no timer has fired yet.
      if (!away && state.kind === "nothing" && state.nextAtMs !== undefined && timerIsDue(deps, state.nextAtMs)) {
        stepRun(() => next_("next")).catch(deps.onError);
      }
    },
    close() {
      closing ??= closeOnce();
      return closing;
    },
    idle: () => running,
  };
}
