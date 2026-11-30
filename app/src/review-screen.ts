// The review screen's logic, without a DOM: the states, the buttons each draws and which of them apply (the actions a key or a click can take are derived from those), and the controller that turns actions into commands with the times and focus lapses the core records. The Svelte view only renders `ReviewView` and forwards DOM events here.
//
// Decisions this encodes:
// - The footer has two rows: the responses (Show answer, I'm stuck; the grades or Continue; in the undo view the corrections; Retry; New card on the nothing-due screen) on the bottom one, and above them the toggles and then the requests (Undo, Replay; in the undo view Change only the mark and Leave it as it is), by `reviewActionRole`; Back is in the header. On a question and its answer the row above is always the same five buttons in the same places (New card next, Last card, Guess, Undo, Replay), each disabled where it does not apply, so that it does not change from side to side or from card to card; likewise the undo view's (Guess, Change only the mark, Replay, Leave it as it is). A disabled button's key does nothing either, and Space and Enter are always taken from the browser, so that neither presses a button that kept the focus.
// - What comes after the card up is one choice, `after`: the scheduler's pick, a new card ("New card next", offered when another new card exists) or back to Home ("Last card"), two toggles over the one field, so that turning one on turns the other off. It is carried from the question to its answer, acts only once the card's response (its grade or Continue) is written, and is the pick again on every new card. Nothing is sent for a toggle, and the card up is never abandoned for one; "New card" on the nothing-due screen, a separate action, asks for a new card at once. A new card asked for that no longer exists (gone since it was offered, say by a sync) gives way to the scheduler's pick.
// - "Undo" is offered after a review this screen wrote, while the next card is up (its question shown or its answer loaded) or nothing is due, until the next review is written. It leaves the card up as it is, shows the previous card's answer with what was recorded for it, and writes a chosen grade as a `review-correction` (a stuck press can be graded; the grade then replaces it for scheduling). Correcting or leaving it returns to the same card in the same phase, keeping the times its side was first shown, since the user had seen it then. While the undo view covers a card (from the undo view's going on screen until the card's going on screen again) that time is a focus lapse of the card, so its think time stays honest.
// - A side counts as up for the user only once its frame has reported it on screen (`frameLoaded`): until then the state offers only Back, and in the undo view leaving it, so no key or button acts on a side the user cannot see, such as a card returned to from the undo view while the undo view is still what is on screen. A key pressed meanwhile is dropped, not kept for later.
// - A guess mark: on the question and on the answer of "Show answer", `g` (or its button) toggles "that was a guess", carried from the question to the answer, which the grade then carries; nothing is sent until the grade, and nothing in it says whether the mark was set before the answer was seen. A stuck press is never a guess: it drops a mark set on the question, and the toggle is disabled on its answer. The undo view of a review with a grade in force toggles the mark the same way: a grade chosen then carries the mark if it was changed, "Change only the mark" writes a correction of the mark alone, and "Leave it as it is" writes nothing, whatever was toggled.
// - On a new card's first showing (the scheduler picked a new card) the stuck button reads "New to me": the same stuck press, worded for a card never seen.
// - A step the core refuses because it is in another state (a `transition` error: the front end out of step) goes to the failed state, whose Retry and Back take down whatever is up first; any other refusal leaves the screen as it was, so the same press can be tried again.
// - Every time sent is the moment of the DOM event (a key or click's `timeStamp`; for a card side, the animation frame at which its loaded document went on screen, as `card-frame-swap.ts` describes), not when the handler ran.
// - After each review (unless New card next or Last card is on) the scheduler's own pick is asked for, and whatever the core puts up comes up, due or not yet due, whatever the level: the screen never stops to ask. The level shows compactly in the header and changes there quietly as the reading does. A card not yet due shows its efficiency in the header when the model has estimated one, marked as the estimate.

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
import { INDICATOR_ESTIMATE_MARK } from "./home-model";
import { type CommandRun, ErrorCommand } from "./ipc";
import type { SoundPlayer } from "./sound-player";

export type Grade = 1 | 2 | 3 | 4;
export const GRADES: readonly Grade[] = [1, 2, 3, 4];

/** A document for the card frame; `generation` tells its load event from a previous document's. */
export type ReviewFrame = { readonly document: string; readonly generation: number };

export type ReviewStateQuestion = {
  readonly kind: "question";
  readonly card: ReviewCard;
  readonly frame: ReviewFrame;
  /** Whether the core has the question's shown time: once, at its first showing. */
  readonly shown: boolean;
  /** Whether the frame has reported this state's document on screen; see `reviewStateLive`. */
  readonly onScreen: boolean;
  /** Whether the grade to come is marked as a guess. */
  readonly guessed: boolean;
  readonly after: ReviewAfter;
};

/** What the screen asks the core for: the scheduler's own pick, or a new card. */
export type ReviewAsk = "next" | "new";

/** What comes once the card up has its response written: a card asked for, or back to Home. */
export type ReviewAfter = ReviewAsk | "home";

export type ReviewStateAnswer = {
  readonly kind: "answer";
  readonly card: ReviewCard;
  readonly button: RevealButton;
  readonly frame: ReviewFrame;
  readonly sounds: readonly MediaSound[];
  /** When the answer frame loaded; until then nothing can be graded, since the grade records it. */
  readonly answerShownMs: number | undefined;
  /** Whether the grade to come is marked as a guess; never after a stuck press. */
  readonly guessed: boolean;
  readonly after: ReviewAfter;
  /** Whether the frame has reported this state's document on screen; see `reviewStateLive`. */
  readonly onScreen: boolean;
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

export type ReviewState =
  | { readonly kind: "loading" }
  /** The front end and the core disagree about what is up; retry or go back, both of which first take down whatever is. */
  | { readonly kind: "failed" }
  | ReviewStateNothing
  | ReviewStateQuestion
  | ReviewStateAnswer
  | {
      readonly kind: "undo";
      readonly previous: ReviewPreviousCard;
      readonly frame: ReviewFrame;
      /** Whether the frame has reported the previous card's answer on screen; see `reviewStateLive`. */
      readonly onScreen: boolean;
      /** The guess mark as the view now has it: the recorded one until toggled. */
      readonly guessed: boolean;
      /** Where the screen returns to: the card up (still up in the core) or the nothing-due screen. */
      readonly resume: ReviewStateQuestion | ReviewStateAnswer | ReviewStateNothing;
    };

export type ReviewAction =
  | { readonly kind: "reveal"; readonly button: RevealButton }
  | { readonly kind: "grade"; readonly grade: Grade }
  /** Toggles the guess mark of the card up, or of the review in the undo view. */
  | { readonly kind: "guess" }
  /** Toggles Home as what comes after the card up. */
  | { readonly kind: "last" }
  /** Toggles a new card as what comes after the card up. */
  | { readonly kind: "new-next" }
  | { readonly kind: "continue" }
  /** Asks for a new card at once, from the nothing-due screen. */
  | { readonly kind: "new" }
  | { readonly kind: "undo" }
  | { readonly kind: "correct"; readonly grade: Grade }
  /** Writes the undo view's changed guess mark alone. */
  | { readonly kind: "correct-mark" }
  | { readonly kind: "undo-leave" }
  | { readonly kind: "replay" }
  | { readonly kind: "retry" }
  | { readonly kind: "back" };

/** A button a state draws, and whether its action applies there; one that does not is drawn disabled, and its key does nothing. */
export type ReviewButton = { readonly action: ReviewAction; readonly enabled: boolean };

/** A live state and the buttons it drew then. */
export type ReviewLive = { readonly state: ReviewState; readonly buttons: readonly ReviewButton[] };

export type ReviewView = {
  readonly state: ReviewState;
  /** A step is running; actions arriving meanwhile are dropped. */
  readonly busy: boolean;
  readonly undoAvailable: boolean;
  readonly buttons: readonly ReviewButton[];
  /** The actions of the enabled buttons: what a key or a click can do. */
  readonly actions: readonly ReviewAction[];
  /** The last state that was live (see `reviewStateLive`), with the buttons it drew then: the state up if it is live; nothing before any state was. The screen goes on drawing it until the state up is live. */
  readonly live: ReviewLive | undefined;
};

/** A key press as the DOM reports it. */
export type ReviewKeyEvent = {
  readonly key: string;
  readonly repeat: boolean;
  readonly ctrlKey: boolean;
  readonly shiftKey: boolean;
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

/** Whether `state` is live: its side, if it has one, is on screen and the core has its shown time, so that its actions are offered. A side not yet live offers only Back (and in the undo view, leaving it). */
export function reviewStateLive(state: ReviewState): boolean {
  switch (state.kind) {
    case "question":
      return state.onScreen && state.shown;
    case "answer":
      return state.onScreen && state.answerShownMs !== undefined;
    case "undo":
      return state.onScreen;
    case "loading":
      return false;
    case "failed":
    case "nothing":
      return true;
    default:
      return unreachable(state);
  }
}

/** The buttons `state` draws, Back among them, in the order each row shows them; see `reviewActionRole` for the rows. */
export function reviewButtons(state: ReviewState, undoAvailable: boolean): readonly ReviewButton[] {
  const on = (action: ReviewAction): ReviewButton => ({ action, enabled: true });
  const replay = reviewSounds(state).length > 0;
  const back = on({ kind: "back" });
  switch (state.kind) {
    case "loading":
      return [];
    case "failed":
      return [on({ kind: "retry" }), back];
    case "nothing":
      return [...(state.newAvailable > 0 ? [on({ kind: "new" })] : []), ...(undoAvailable ? [on({ kind: "undo" })] : []), back];
    case "question":
    case "answer": {
      if (!reviewStateLive(state)) {
        return [back];
      }
      const responses: readonly ReviewAction[] =
        state.kind === "question"
          ? [
              { kind: "reveal", button: "show" },
              { kind: "reveal", button: "stuck" },
            ]
          : state.button === "show"
            ? GRADES.map((grade) => ({ kind: "grade", grade }) as const)
            : [{ kind: "continue" }];
      return [
        ...responses.map(on),
        { action: { kind: "new-next" }, enabled: state.card.new_available_other > 0 },
        on({ kind: "last" }),
        // A stuck press is never a guess.
        { action: { kind: "guess" }, enabled: state.kind === "question" || state.button === "show" },
        { action: { kind: "undo" }, enabled: undoAvailable },
        { action: { kind: "replay" }, enabled: replay },
        back,
      ];
    }
    case "undo": {
      if (!reviewStateLive(state)) {
        return [on({ kind: "undo-leave" }), back];
      }
      // A stuck press no correction has graded cannot be a guess.
      const markable = state.previous.grade !== undefined;
      return [
        ...GRADES.map((grade) => on({ kind: "correct", grade })),
        { action: { kind: "guess" }, enabled: markable },
        { action: { kind: "correct-mark" }, enabled: markable && state.guessed !== state.previous.guessed },
        { action: { kind: "replay" }, enabled: replay },
        on({ kind: "undo-leave" }),
        back,
      ];
    }
    default:
      return unreachable(state);
  }
}

/** The actions `state` allows: those of its enabled buttons, in their order. */
export function reviewActions(state: ReviewState, undoAvailable: boolean): readonly ReviewAction[] {
  return reviewButtonsEnabled(reviewButtons(state, undoAvailable));
}

function reviewButtonsEnabled(buttons: readonly ReviewButton[]): readonly ReviewAction[] {
  return buttons.filter((button) => button.enabled).map((button) => button.action);
}

/** Where an action's button goes, by what kind of action it is: a response to the side up on the bottom row; a toggle, then a request, on the row above it; Back in the header. */
export type ReviewActionRole = "response" | "toggle" | "request" | "back";

export function reviewActionRole(action: ReviewAction): ReviewActionRole {
  switch (action.kind) {
    case "reveal":
    case "grade":
    case "continue":
    case "correct":
    case "retry":
    case "new":
      return "response";
    case "guess":
    case "last":
    case "new-next":
      return "toggle";
    case "undo":
    case "replay":
    case "correct-mark":
    case "undo-leave":
      return "request";
    case "back":
      return "back";
    default:
      return unreachable(action);
  }
}

export type ReviewDrawn = {
  /** The state whose header, and without a frame whose message, is drawn. */
  readonly state: ReviewState;
  /** The buttons drawn, Back among them, each enabled if it works now: Back as `backEnabled` says, any other if it applies, is the state up's, and no step is running. */
  readonly buttons: readonly ReviewButton[];
  /** Whether Back works: the state up offers it and no step is running. */
  readonly backEnabled: boolean;
  /** The document the card frame is given: the side up, or between cards the one on screen. */
  readonly frame: ReviewFrame | undefined;
  /** Whether the screen is waiting for a step or for a side to go on screen. */
  readonly waiting: boolean;
};

/** What the screen draws for `view`: the state up once it is live, and until then the last live one, its buttons idle (Back aside, which works whenever the state up offers it), so that the header, the buttons and the card change together when the next side goes on screen, and no button goes and comes back while a document loads. The frame is given the next document at once, to load it beneath the one on screen. */
export function reviewDrawn(view: ReviewView): ReviewDrawn {
  const live = reviewStateLive(view.state);
  const drawn = live ? { state: view.state, buttons: view.buttons } : (view.live ?? { state: view.state, buttons: view.buttons });
  const backEnabled = !view.busy && view.actions.some((action) => action.kind === "back");
  return {
    state: drawn.state,
    buttons: drawn.buttons.map((button) => ({
      action: button.action,
      enabled: button.action.kind === "back" ? backEnabled : button.enabled && live && !view.busy,
    })),
    backEnabled,
    frame: "frame" in view.state ? view.state.frame : "frame" in drawn.state ? drawn.state.frame : undefined,
    waiting: view.busy || !live,
  };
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
    case "last":
      return ["l"];
    case "correct-mark":
      return ["Enter"];
    case "continue":
      return [" ", "Enter"];
    case "new":
    case "new-next":
      return ["n"];
    case "undo":
      return ["u"];
    case "replay":
      return ["r"];
    case "undo-leave":
    case "retry":
    case "back":
      return [];
    default:
      return unreachable(action);
  }
}

/** The action a key press triggers among those allowed (the enabled buttons' actions), if any. A held key's repeats trigger nothing, and neither does a key pressed with Ctrl, Alt or Meta, except Ctrl+Z (Cmd+Z), which is undo where undo is offered. */
export function reviewKeyEventAction(actions: readonly ReviewAction[], event: ReviewKeyEvent): ReviewAction | undefined {
  if (event.repeat || event.altKey) {
    return undefined;
  }
  if (event.ctrlKey || event.metaKey) {
    const undoChord = event.ctrlKey !== event.metaKey && !event.shiftKey && event.key.toLowerCase() === "z";
    return undoChord ? actions.find((action) => action.kind === "undo") : undefined;
  }
  return actions.find((action) => reviewActionKeys(action).includes(event.key));
}

/** Whether the screen takes a key press from the browser: one that triggers an action, and Space and Enter always, which would otherwise press the button that has the focus (a toggle clicked earlier, still the same button on the next side and the next card). */
export function reviewKeyTaken(actions: readonly ReviewAction[], event: ReviewKeyEvent): boolean {
  return event.key === " " || event.key === "Enter" || reviewKeyEventAction(actions, event) !== undefined;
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
    case "last":
    case "new-next":
    case "correct-mark":
    case "continue":
    case "new":
    case "undo":
    case "undo-leave":
    case "replay":
    case "retry":
    case "back":
      return action.kind;
    default:
      return unreachable(action);
  }
}

export const GRADE_LABELS: Readonly<Record<Grade, string>> = { 1: "Again", 2: "Hard", 3: "Good", 4: "Easy" };

/** Whether a toggle's button is drawn pressed in `state`: the toggle is on; nothing for an action that is not a toggle. */
export function reviewActionPressed(action: ReviewAction, state: ReviewState): boolean | undefined {
  if (reviewActionRole(action) !== "toggle") {
    return undefined;
  }
  switch (action.kind) {
    case "guess":
      return (state.kind === "question" || state.kind === "answer" || state.kind === "undo") && state.guessed;
    case "last":
      return (state.kind === "question" || state.kind === "answer") && state.after === "home";
    case "new-next":
      return (state.kind === "question" || state.kind === "answer") && state.after === "new";
    default:
      throw new Error(`the toggle ${action.kind} has no pressed state`);
  }
}

/** An action's label in `state`, which words the stuck button for a new card. A toggle's label is the same on or off, its pressed look (`reviewActionPressed`) telling which, so that no button changes width with it. */
export function reviewActionLabel(action: ReviewAction, state: ReviewState): string {
  switch (action.kind) {
    case "reveal":
      if (action.button === "show") {
        return "Show answer";
      }
      return state.kind === "question" && state.card.pick === "new" ? "New to me" : "I'm stuck";
    case "grade":
    case "correct":
      return GRADE_LABELS[action.grade];
    case "guess":
      return "Guess";
    case "last":
      return "Last card";
    case "new-next":
      return "New card next";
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
    case "back":
      return "Back";
    default:
      return unreachable(action);
  }
}

/** Why the card is up, in words for the header, for a card in its first day or not yet due; nothing for the other reasons, whose header says enough. */
export function reviewReasonText(reason: ReviewReason): string | undefined {
  switch (reason) {
    case "learning":
      return "learning";
    case "learning-confirm":
      return "confirming";
    case "learning-followup":
      return "follow-up";
    case "early":
      return "not yet due";
    case "early-guessable":
      return "not yet due, easy to guess";
    case "early-unestimated":
      return "not yet due, not estimated";
    case "lapse-return":
    case "due":
    case "new":
      return undefined;
    default: {
      const unknown: never = reason;
      throw new Error(`unknown reason ${unknown}`);
    }
  }
}

/** A card's efficiency for the header, marked as the model's estimate; nothing for a card without one. */
export function reviewCardEfficiencyText(card: ReviewCard): string | undefined {
  return card.efficiency === undefined ? undefined : `efficiency ${(100 * card.efficiency).toFixed(0)}%, ${INDICATOR_ESTIMATE_MARK}`;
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

/** How a sitting begins: on the scheduler's pick or, with `newCard`, a new card. */
export type ReviewOpening = { readonly newCard: boolean };

export type ReviewController = {
  view(): ReviewView;
  /** Asks for the first card. */
  start(opening: ReviewOpening): Promise<void>;
  key(event: ReviewKeyEvent): Promise<void>;
  /** A button pressed at `timeMs`. */
  act(action: ReviewAction, timeMs: number): Promise<void>;
  /** The card frame's document `generation` has loaded (images included) and went on screen at the animation frame at `timeMs`. */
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
  /** The last live state and its actions, for `ReviewView.live`: kept here, where every change passes, rather than in the view. */
  let live: ReviewLive | undefined;
  const lapses = focusLapsesCreate(deps.away());

  function view(): ReviewView {
    const buttons = reviewButtons(state, undoAvailable);
    return { state, busy, undoAvailable, buttons, actions: reviewButtonsEnabled(buttons), live: reviewStateLive(state) ? { state, buttons } : live };
  }

  /** Reports the view after every change; the only place `live` moves on. */
  function notify(): void {
    if (reviewStateLive(state)) {
      live = { state, buttons: reviewButtons(state, undoAvailable) };
    }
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
    stateSet({ kind: "question", card: next.card, frame: frame(next.card.question_document), shown: false, onScreen: false, guessed: false, after: "next" });
  }

  /** The step for `ask`: the scheduler's own pick, or a new card. */
  async function askRun(ask: ReviewAsk): Promise<ReviewNext> {
    switch (ask) {
      case "next":
        return deps.run("review_next", null);
      case "new": {
        const found = await deps.run("review_new", null);
        // The new cards offered can be gone by now (a sync merging reviews of them, say): then the scheduler's own pick, so that due cards still come and the nothing-due screen waits for the time it gives.
        return found.kind === "nothing" ? deps.run("review_next", null) : found;
      }
      default:
        throw new Error(`unhandled ask ${JSON.stringify(ask satisfies never)}`);
    }
  }

  async function next_(ask: ReviewAsk): Promise<void> {
    stateSet({ kind: "loading" });
    try {
      present(await askRun(ask));
    } catch (error) {
      deps.onError(error);
      stateSet({ kind: "failed" });
    }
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

  /** Back from the undo view to what it covered, re-rendering the card's frame; the card is live again, and no longer covered, once that frame is on screen. */
  function undoReturn(at: Extract<ReviewState, { kind: "undo" }>): void {
    deps.sounds.stop();
    const resume = at.resume;
    if (resume.kind === "nothing") {
      stateSet(resume);
      return;
    }
    stateSet({ ...resume, frame: frame(resume.frame.document), onScreen: false });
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
            // A stuck press is never a guess, whatever was marked on the question.
            guessed: action.button === "show" && at.guessed,
            after: at.after,
            onScreen: false,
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
        if (!done) {
          return;
        }
        if (at.after === "home") {
          leave();
        } else {
          await next_(at.after);
        }
        return;
      }
      case "last":
      case "new-next": {
        if (at.kind !== "question" && at.kind !== "answer") {
          return;
        }
        const toggled: ReviewAfter = action.kind === "last" ? "home" : "new";
        stateSet({ ...at, after: at.after === toggled ? "next" : toggled });
        return;
      }
      case "guess":
        if (at.kind === "question" || at.kind === "answer" || at.kind === "undo") {
          stateSet({ ...at, guessed: !at.guessed });
        }
        return;
      case "new":
        if (at.kind === "nothing") {
          await next_("new");
        }
        return;
      case "undo": {
        if (at.kind !== "question" && at.kind !== "answer" && at.kind !== "nothing") {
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
        stateSet({ kind: "undo", previous, frame: frame(previous.answer_document), onScreen: false, guessed: previous.guessed, resume: at });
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
          undoReturn(at);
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
          undoReturn(at);
        }
        return;
      }
      case "undo-leave":
        if (at.kind === "undo") {
          undoReturn(at);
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
    // A press of a button the state no longer offers, or offers disabled (it changed under the pointer), is an expected race and is dropped.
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
    if (at.onScreen) {
      // The frame reports each document once; a second report would be a bug in it, and changes nothing.
      return;
    }
    switch (at.kind) {
      case "question":
        if (at.shown) {
          // Back from the undo view: the question keeps its shown time, and the undo view stops covering it now.
          lapses.coveredSet(false, timeMs);
          stateSet({ ...at, onScreen: true });
          return;
        }
        await stepRun(async () => {
          await attempt({ kind: "failed" }, async () => {
            await deps.run("review_shown", { shown_ms: timeMs });
            lapses.start(timeMs);
            stateSet({ ...at, shown: true, onScreen: true });
            deps.sounds.play(at.card.question_sounds);
          });
        });
        return;
      case "answer":
        if (at.answerShownMs !== undefined) {
          // Back from the undo view, likewise.
          lapses.coveredSet(false, timeMs);
          stateSet({ ...at, onScreen: true });
          return;
        }
        stateSet({ ...at, answerShownMs: timeMs, onScreen: true });
        deps.sounds.play(at.sounds);
        return;
      case "undo":
        if (at.resume.kind !== "nothing") {
          lapses.coveredSet(true, timeMs);
        }
        stateSet({ ...at, onScreen: true });
        deps.sounds.play(at.previous.answer_sounds);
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
    start: (opening) => stepRun(() => next_(opening.newCard ? "new" : "next")),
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
