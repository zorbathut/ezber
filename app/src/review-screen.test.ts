import { describe, expect, it } from "vitest";
import type { CommandName, Commands, MediaSound, ReviewCard, ReviewNext, ReviewPreviousCard } from "./generated/ipc";
import { INDICATOR_ESTIMATE_MARK } from "./home-model";
import { ErrorCommand } from "./ipc";
import {
  type ReviewController,
  type ReviewKeyEvent,
  type ReviewLive,
  type ReviewState,
  type ReviewStateQuestion,
  type ReviewView,
  reviewActionId,
  reviewActionLabel,
  reviewActions,
  reviewCardEfficiencyText,
  reviewControllerCreate,
  reviewDrawn,
  reviewKeyEventAction,
  reviewPreviousText,
  reviewReasonText,
  reviewStateIndicator,
  timerDue,
} from "./review-screen";
import { indicatorReviewingFixture } from "./test-support/indicator";

type Call = { readonly name: CommandName; readonly request: unknown };

const NOTHING_LEARNERS = { on_offer: 0, waiting: 0 };
const NOTHING_INTAKE = { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 };
const NOTHING_INDICATOR = indicatorReviewingFixture({ level: "below-good", memory_saving_minutes: 0, memory_saving_cards: 0 });
type Responder = (request: unknown) => unknown;

/** A fake core: answers each command from a queue the test fills (or a default), and records every call. */
function fakeCore() {
  const calls: Call[] = [];
  const queues = new Map<CommandName, Responder[]>();
  const defaults = new Map<CommandName, Responder>([
    ["review_shown", () => null],
    ["review_abandon", () => ({ kind: "written", written: written("review-abandoned") })],
    ["review_grade", () => written("review")],
    ["review_continue", () => written("review")],
    ["review_correct", () => written("review-correction")],
  ]);
  return {
    calls,
    named: (name: CommandName) => calls.filter((call) => call.name === name).map((call) => call.request),
    names: () => calls.map((call) => call.name),
    queue(name: CommandName, ...responders: Responder[]) {
      queues.set(name, [...(queues.get(name) ?? []), ...responders]);
    },
    run: async <K extends CommandName>(name: K, request: Commands[K]["request"]): Promise<Commands[K]["response"]> => {
      calls.push({ name, request });
      const responder = queues.get(name)?.shift() ?? defaults.get(name);
      if (responder === undefined) {
        throw new Error(`the fake core has no answer for ${name}`);
      }
      // The test's answers are written to the command's response type.
      return responder(request) as Commands[K]["response"];
    },
  };
}

function written(kind: string) {
  return { event_id: `event-${kind}`, kind, time_ms: 1, warnings: [] };
}

function sound(name: string): MediaSound {
  return { name, url: `ezbermedia://localhost/${name}` };
}

function card(id: number, newOther = 0): ReviewCard {
  return {
    card_id: `anki:${id}`,
    question_document: `question ${id}`,
    question_sounds: [sound(`q${id}.mp3`)],
    pick: "review",
    reason: "due",
    predicted_recall: 0.8,
    rank: 0,
    ready: 2,
    user_override: false,
    new_available_other: newOther,
    indicator: indicatorReviewingFixture(),
  };
}

function presented(id: number, newOther = 0): Responder {
  return (): ReviewNext => ({ kind: "presented", card: card(id, newOther) });
}

function nothing(nextAtMs: number): Responder {
  return (): ReviewNext => ({
    kind: "nothing",
    next_at_ms: nextAtMs,
    new_available: 0,
    lapse_returns_pending: 0,
    learners: { on_offer: 0, waiting: 0 },
    intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
    indicator: NOTHING_INDICATOR,
  });
}

const ANSWER: Responder = () => ({ answer_document: "the answer", answer_sounds: [sound("a.mp3")] });

const PREVIOUS: ReviewPreviousCard = {
  card_id: "anki:1",
  question_document: "question 1",
  question_sounds: [],
  answer_document: "answer 1",
  answer_sounds: [sound("p.mp3")],
  review_event_id: "event-review",
  reveal_button: "stuck",
  guessed: false,
};
const PREVIOUS_ANSWER: Responder = () => ({ kind: "previous", previous: PREVIOUS });

function refused(kind: "user" | "transition"): Responder {
  return () => {
    throw new ErrorCommand("review_grade", { kind, code: kind === "user" ? "storage" : "session-transition", message: "refused" });
  };
}

function scene(awayInitially = false) {
  const core = fakeCore();
  const played: (readonly MediaSound[])[] = [];
  let stops = 0;
  const errors: unknown[] = [];
  const timers: { delayMs: number; fire: () => void; cancelled: boolean }[] = [];
  let left = false;
  let nowMs = 1_000_000;
  const controller = reviewControllerCreate({
    run: core.run,
    sounds: {
      play: (sounds) => played.push(sounds),
      stop: () => {
        stops += 1;
      },
    },
    now: () => nowMs,
    away: () => awayInitially,
    eventTime: (timeStamp) => timeStamp,
    timerSet(delayMs, fire) {
      const timer = { delayMs, fire, cancelled: false };
      timers.push(timer);
      return () => {
        timer.cancelled = true;
      };
    },
    onChange: () => undefined,
    onError: (error) => errors.push(error),
    onWarnings: () => undefined,
    onLeave: () => {
      left = true;
    },
  });
  return {
    core,
    controller,
    played,
    stops: () => stops,
    errors,
    timers,
    live: () => timers.filter((timer) => !timer.cancelled),
    left: () => left,
    clockSet: (ms: number) => {
      nowMs = ms;
    },
  };
}

type Scene = ReturnType<typeof scene>;

function key(key: string, timeStamp: number, extra: Partial<ReviewKeyEvent> = {}): ReviewKeyEvent {
  return { key, timeStamp, repeat: false, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...extra };
}

function state(controller: ReviewController): ReviewState {
  return controller.view().state;
}

function frameGeneration(controller: ReviewController): number {
  const at = state(controller);
  if (!("frame" in at)) {
    throw new Error(`no frame in ${at.kind}`);
  }
  return at.frame.generation;
}

async function loaded(s: Scene, timeMs: number): Promise<void> {
  await s.controller.frameLoaded(frameGeneration(s.controller), timeMs);
}

/** Starts and shows the first card at `shownMs`. */
async function questionShown(s: Scene, shownMs: number, newOther = 0): Promise<void> {
  s.core.queue("review_next", presented(1, newOther));
  await s.controller.start({ newCard: false });
  await loaded(s, shownMs);
}

/** Reviews the card up with I'm stuck then Continue, and shows the next one. */
async function stuckThenNext(s: Scene, at: number, next: Responder): Promise<void> {
  s.core.queue("review_reveal", ANSWER);
  await s.controller.key(key("s", at));
  await loaded(s, at + 100);
  s.core.queue("review_next", next);
  await s.controller.key(key(" ", at + 200));
}

describe("what the review screen draws", () => {
  const frame = (generation: number) => ({ document: `document ${generation}`, generation });
  const liveOf = (state: ReviewState): ReviewLive => ({ state, actions: reviewActions(state, false) });
  const viewOf = (state: ReviewState, live: ReviewLive | undefined, busy = false): ReviewView => ({
    state,
    busy,
    undoAvailable: false,
    actions: reviewActions(state, false),
    live,
  });
  const question = (generation: number, shown: boolean, onScreen: boolean): ReviewStateQuestion => ({
    kind: "question",
    card: card(1),
    frame: frame(generation),
    shown,
    onScreen,
  });
  const answer = (generation: number, answerShownMs: number | undefined, onScreen: boolean): ReviewState => ({
    kind: "answer",
    card: card(1),
    button: "show",
    frame: frame(generation),
    sounds: [],
    answerShownMs,
    guessed: false,
    last: false,
    onScreen,
  });

  it("draws a live view as it is, its buttons working unless a step runs", () => {
    const up = question(1, true, true);
    const drawn = reviewDrawn(viewOf(up, liveOf(up)));
    expect(drawn).toEqual({ state: up, actions: reviewActions(up, false), enabled: true, backEnabled: true, frame: frame(1), waiting: false });
    expect(reviewDrawn(viewOf(up, liveOf(up), true))).toMatchObject({ state: up, enabled: false, backEnabled: false, waiting: true });
  });

  it("goes on drawing the last live state and its buttons, idle, until the next side is live, while the frame is given the next document", () => {
    const before = question(1, true, true);
    for (const next of [answer(2, undefined, false), answer(2, 2_000, false)]) {
      const drawn = reviewDrawn(viewOf(next, liveOf(before)));
      expect(drawn).toEqual({ state: before, actions: reviewActions(before, false), enabled: false, backEnabled: true, frame: frame(2), waiting: true });
    }
  });

  it("draws the undo view, not the card returned to, until that card is on screen again", () => {
    const undo: ReviewState = { kind: "undo", previous: PREVIOUS, frame: frame(3), onScreen: true, guessed: false, resume: question(1, true, true) };
    const returned = question(4, true, false);
    expect(reviewDrawn(viewOf(returned, liveOf(undo)))).toMatchObject({ state: undo, enabled: false, frame: frame(4) });
  });

  it("keeps the side on screen in the frame between cards, and has no frame between cards with none before", () => {
    const graded = answer(2, 1_000, true);
    const loading: ReviewState = { kind: "loading" };
    expect(reviewDrawn(viewOf(loading, liveOf(graded), true))).toMatchObject({
      state: graded,
      frame: frame(2),
      enabled: false,
      backEnabled: false,
      waiting: true,
    });
    expect(reviewDrawn(viewOf(loading, undefined, true))).toMatchObject({ state: loading, frame: undefined });
    const nothing: ReviewState = {
      kind: "nothing",
      nextAtMs: undefined,
      newAvailable: 0,
      learners: NOTHING_LEARNERS,
      intake: NOTHING_INTAKE,
      indicator: NOTHING_INDICATOR,
    };
    expect(reviewDrawn(viewOf(loading, liveOf(nothing), true)), "the nothing-due screen has no frame to keep").toMatchObject({
      state: nothing,
      frame: undefined,
    });
    expect(reviewDrawn(viewOf(nothing, liveOf(nothing))), "nor once it is up").toMatchObject({ frame: undefined, waiting: false });
  });

  it("draws the first question of a sitting as it is while it loads, with Back working", () => {
    const first = question(1, false, false);
    expect(reviewDrawn(viewOf(first, undefined))).toEqual({
      state: first,
      actions: [{ kind: "back" }],
      enabled: false,
      backEnabled: true,
      frame: frame(1),
      waiting: true,
    });
  });
});

describe("review actions", () => {
  it("derive the keys from the actions allowed, so a key does nothing a button could not", () => {
    const question: ReviewState = { kind: "question", card: card(1), frame: { document: "", generation: 1 }, shown: true, onScreen: true };
    const allowed = (at: ReviewState, undo: boolean) => reviewActions(at, undo);
    expect(reviewKeyEventAction(allowed(question, false), key(" ", 0))).toEqual({ kind: "reveal", button: "show" });
    expect(reviewKeyEventAction(allowed(question, false), key("s", 0))).toEqual({ kind: "reveal", button: "stuck" });
    expect(reviewKeyEventAction(allowed(question, false), key("u", 0)), "no undo before a review").toBeUndefined();
    expect(reviewKeyEventAction(allowed(question, true), key("u", 0))).toEqual({ kind: "undo" });
    expect(reviewKeyEventAction(allowed(question, false), key("n", 0)), "no new card when none exists").toBeUndefined();
    expect(reviewKeyEventAction(allowed({ ...question, card: card(1, 2) }, false), key("n", 0))).toEqual({ kind: "new" });
    expect(reviewKeyEventAction(allowed({ ...question, shown: false }, true), key(" ", 0)), "nothing before the frame has loaded").toBeUndefined();
    const answer: ReviewState = {
      kind: "answer",
      card: card(1),
      button: "show",
      frame: { document: "", generation: 2 },
      sounds: [],
      answerShownMs: undefined,
      guessed: false,
      last: false,
      onScreen: false,
    };
    expect(allowed(answer, false).map(reviewActionId)).toEqual(["back"]);
    const answerUp: ReviewState = { ...answer, answerShownMs: 5, onScreen: true };
    expect(allowed(answerUp, true).map(reviewActionId)).toEqual(["grade-1", "grade-2", "grade-3", "grade-4", "guess", "last", "undo", "back"]);
    expect(reviewKeyEventAction(allowed(answerUp, false), key("g", 0))).toEqual({ kind: "guess" });
    expect(reviewKeyEventAction(allowed(answerUp, false), key(" ", 0)), "space does not grade").toBeUndefined();
    expect(allowed({ ...answerUp, onScreen: false }, true).map(reviewActionId), "an answer shown before but not on screen now: back from undo").toEqual([
      "back",
    ]);
    expect(allowed({ ...question, onScreen: false }, true).map(reviewActionId), "likewise a question").toEqual(["back"]);
    const stuck: ReviewState = { ...answer, button: "stuck", answerShownMs: 5, onScreen: true, sounds: [sound("a.mp3")] };
    expect(allowed(stuck, false).map(reviewActionId), "a stuck press cannot be a guess").toEqual(["continue", "last", "replay", "back"]);
    expect(reviewKeyEventAction(allowed(stuck, false), key("Enter", 0))).toEqual({ kind: "continue" });
    expect(
      allowed(
        { kind: "nothing", nextAtMs: undefined, newAvailable: 0, learners: NOTHING_LEARNERS, intake: NOTHING_INTAKE, indicator: indicatorReviewingFixture() },
        true,
      ).map(reviewActionId),
    ).toEqual(["undo", "back"]);
  });

  it("ignore a held key's repeats and a key pressed with a modifier", () => {
    const question: ReviewState = { kind: "question", card: card(1), frame: { document: "", generation: 1 }, shown: true, onScreen: true };
    const actions = reviewActions(question, true);
    expect(reviewKeyEventAction(actions, key(" ", 0, { repeat: true }))).toBeUndefined();
    for (const modifier of ["ctrlKey", "altKey", "metaKey"] as const) {
      expect(reviewKeyEventAction(actions, key("u", 0, { [modifier]: true })), modifier).toBeUndefined();
    }
  });

  it("take Ctrl+Z, and Cmd+Z, as undo where undo is offered", () => {
    const question: ReviewState = { kind: "question", card: card(1), frame: { document: "", generation: 1 }, shown: true, onScreen: true };
    const offered = reviewActions(question, true);
    expect(reviewKeyEventAction(offered, key("z", 0, { ctrlKey: true }))).toEqual({ kind: "undo" });
    expect(reviewKeyEventAction(offered, key("Z", 0, { ctrlKey: true })), "caps lock").toEqual({ kind: "undo" });
    expect(reviewKeyEventAction(offered, key("z", 0, { metaKey: true }))).toEqual({ kind: "undo" });
    expect(reviewKeyEventAction(reviewActions(question, false), key("z", 0, { ctrlKey: true })), "nothing to undo").toBeUndefined();
    expect(reviewKeyEventAction(offered, key("z", 0)), "a bare z").toBeUndefined();
    expect(reviewKeyEventAction(offered, key("z", 0, { ctrlKey: true, shiftKey: true })), "redo's chord").toBeUndefined();
    expect(reviewKeyEventAction(offered, key("z", 0, { ctrlKey: true, altKey: true })), "with Alt").toBeUndefined();
    expect(reviewKeyEventAction(offered, key("z", 0, { ctrlKey: true, metaKey: true })), "both").toBeUndefined();
    expect(reviewKeyEventAction(offered, key("z", 0, { ctrlKey: true, repeat: true })), "held").toBeUndefined();
  });
});

describe("guesses and new cards", () => {
  const question: ReviewState = { kind: "question", card: card(1), frame: { document: "", generation: 1 }, shown: true, onScreen: true };
  const answer: ReviewState = {
    kind: "answer",
    card: card(1),
    button: "show",
    frame: { document: "", generation: 2 },
    sounds: [],
    answerShownMs: 5,
    guessed: false,
    last: false,
    onScreen: true,
  };

  it("call the second reveal button New to me on a new card's first showing, the same stuck press by the same key", () => {
    const newCard: ReviewState = { ...question, card: { ...card(1), pick: "new", predicted_recall: undefined, rank: undefined } };
    const stuck = { kind: "reveal", button: "stuck" } as const;
    expect(reviewActions(newCard, false)).toContainEqual(stuck);
    expect(reviewKeyEventAction(reviewActions(newCard, false), key("s", 0))).toEqual(stuck);
    const label = reviewActionLabel(stuck, newCard);
    expect(label).not.toBe(reviewActionLabel(stuck, question));
    expect(label.length).toBeGreaterThan(0);
    expect(reviewActionLabel({ kind: "reveal", button: "show" }, newCard)).toBe(reviewActionLabel({ kind: "reveal", button: "show" }, question));
  });

  it("show the mark once, on the toggle, so the grade buttons keep their width when it changes", () => {
    const marked: ReviewState = { ...answer, guessed: true };
    for (const grade of [1, 2, 3, 4] as const) {
      for (const kind of ["grade", "correct"] as const) {
        const action = { kind, grade } as const;
        expect(reviewActionLabel(action, marked)).toBe(reviewActionLabel(action, answer));
      }
    }
    expect(reviewActionLabel({ kind: "guess" }, marked)).not.toBe(reviewActionLabel({ kind: "guess" }, answer));
  });

  it("say in the undo view when the review was marked as a guess", () => {
    const graded: ReviewPreviousCard = { ...PREVIOUS, reveal_button: "show", grade: 3 };
    expect(reviewPreviousText({ ...graded, guessed: true })).not.toBe(reviewPreviousText(graded));
  });
});

describe("waiting for a time", () => {
  function clock() {
    let nowMs = 0;
    const timers: { delayMs: number; fire: () => void; cancelled: boolean }[] = [];
    return {
      now: () => nowMs,
      set: (ms: number) => {
        nowMs = ms;
      },
      timers,
      timerSet(delayMs: number, fire: () => void) {
        const timer = { delayMs, fire, cancelled: false };
        timers.push(timer);
        return () => {
          timer.cancelled = true;
        };
      },
      fireLast() {
        const timer = timers.at(-1);
        if (timer === undefined || timer.cancelled) {
          throw new Error("no live timer");
        }
        timer.fire();
      },
    };
  }

  it("never trusts one long timer: checks the clock at least every minute and fires once it has passed", () => {
    const c = clock();
    let fired = 0;
    timerDue(c, 3_600_000, () => {
      fired += 1;
    });
    expect(c.timers.at(-1)?.delayMs).toBe(60_000);
    c.set(60_000);
    c.fireLast();
    expect(fired).toBe(0);
    expect(c.timers).toHaveLength(2);
    // The machine slept: the clock jumps past the time while a timer is still waiting.
    c.set(7_200_000);
    c.fireLast();
    expect(fired).toBe(1);
    expect(c.timers).toHaveLength(2);
  });

  it("waits until a little after the time, at least a second, and can be cancelled", () => {
    const c = clock();
    let fired = 0;
    const cancel = timerDue(c, 10_000, () => {
      fired += 1;
    });
    expect(c.timers.at(-1)?.delayMs).toBe(10_500);
    cancel();
    expect(c.timers.at(-1)?.cancelled).toBe(true);
    timerDue(c, 0, () => {
      fired += 1;
    });
    expect(c.timers.at(-1)?.delayMs).toBe(1_000);
    expect(fired).toBe(0);
  });
});

describe("the review controller", () => {
  it("reports the question shown when its frame has loaded, then plays its sounds", async () => {
    const s = scene();
    s.core.queue("review_next", presented(1));
    await s.controller.start({ newCard: false });
    expect(state(s.controller).kind).toBe("question");
    expect(s.controller.view().actions.map(reviewActionId)).toEqual(["back"]);
    await s.controller.frameLoaded(frameGeneration(s.controller) - 1, 999);
    expect(s.core.named("review_shown"), "a stale load is ignored").toEqual([]);
    await loaded(s, 1_234);
    expect(s.core.named("review_shown")).toEqual([{ shown_ms: 1_234 }]);
    expect(s.played).toEqual([[sound("q1.mp3")]]);
    expect(s.controller.view().actions.map(reviewActionId)).toContain("reveal-show");
  });

  it("show answer then grade sends the press times, the answer's load time and the focus lapses of each step", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.controller.focusChanged(true, 1_500);
    s.controller.focusChanged(false, 1_600);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    expect(s.core.named("review_reveal")).toEqual([{ button: "show", reveal_ms: 2_000, focus_lapses: [{ lost_ms: 1_500, regained_ms: 1_600 }] }]);
    await s.controller.key(key("3", 2_100));
    expect(s.core.named("review_grade"), "no grade before the answer has loaded").toEqual([]);
    await loaded(s, 2_500);
    expect(s.played.at(-1)).toEqual([sound("a.mp3")]);
    s.controller.focusChanged(true, 2_700);
    s.core.queue("review_next", presented(2));
    await s.controller.key(key("3", 3_000));
    expect(s.core.named("review_grade")).toEqual([
      { grade: 3, guessed: false, answer_shown_ms: 2_500, answered_ms: 3_000, focus_lapses: [{ lost_ms: 2_700 }] },
    ]);
    expect(s.core.calls.at(-1)?.name).toBe("review_next");
    expect(s.controller.view().undoAvailable).toBe(true);
    const next = state(s.controller);
    expect(next.kind === "question" && next.card.card_id).toBe("anki:2");
  });

  it("a card that comes up while the window is away starts with a lapse at its shown time", async () => {
    const s = scene();
    s.core.queue("review_next", nothing(1_010_000));
    await s.controller.start({ newCard: false });
    s.controller.focusChanged(true, 1_002_000);
    s.core.queue("review_next", presented(5));
    s.clockSet(1_011_000);
    s.live().at(-1)?.fire();
    await s.controller.idle();
    await loaded(s, 1_011_100);
    s.controller.focusChanged(false, 1_551_100);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 1_552_000));
    expect(s.core.named("review_reveal")).toEqual([{ button: "show", reveal_ms: 1_552_000, focus_lapses: [{ lost_ms: 1_011_100, regained_ms: 1_551_100 }] }]);
  });

  it("a switch away in the gap after a grade is a lapse of the next card from its shown time", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await loaded(s, 2_100);
    s.core.queue("review_next", presented(2));
    const grading = s.controller.key(key("3", 3_000));
    s.controller.focusChanged(true, 3_001);
    await grading;
    await loaded(s, 3_050);
    s.controller.focusChanged(false, 9_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 9_500));
    expect(s.core.named("review_reveal").at(-1)).toEqual({ button: "show", reveal_ms: 9_500, focus_lapses: [{ lost_ms: 3_050, regained_ms: 9_000 }] });
  });

  it("a window away from the start counts from the first card's shown time", async () => {
    const s = scene(true);
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    expect(s.core.named("review_reveal")).toEqual([{ button: "show", reveal_ms: 2_000, focus_lapses: [{ lost_ms: 1_000 }] }]);
  });

  it("I'm stuck then continue sends the continue time, by space or enter", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key("s", 2_000));
    expect(s.core.named("review_reveal")).toEqual([{ button: "stuck", reveal_ms: 2_000, focus_lapses: [] }]);
    await loaded(s, 2_200);
    await s.controller.key(key("1", 2_300));
    expect(s.core.named("review_grade"), "a stuck card is not graded").toEqual([]);
    s.core.queue("review_next", presented(2));
    await s.controller.key(key("Enter", 3_000));
    expect(s.core.named("review_continue")).toEqual([{ answer_shown_ms: 2_200, continued_ms: 3_000, focus_lapses: [] }]);
  });

  it("drops a second press while the first one's step is running", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER, ANSWER);
    await Promise.all([s.controller.key(key(" ", 2_000)), s.controller.key(key(" ", 2_001))]);
    expect(s.core.named("review_reveal")).toHaveLength(1);
  });

  it("keeps the card and the lapses when a step is refused for a reason the user can fix, so the same press can be retried", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await loaded(s, 2_500);
    s.controller.focusChanged(true, 2_600);
    s.controller.focusChanged(false, 2_650);
    s.core.queue("review_grade", refused("user"));
    await s.controller.key(key("4", 3_000));
    expect(s.errors).toHaveLength(1);
    expect(state(s.controller).kind).toBe("answer");
    s.core.queue("review_next", presented(2));
    await s.controller.key(key("4", 3_500));
    expect(s.core.named("review_grade")).toEqual([
      { grade: 4, guessed: false, answer_shown_ms: 2_500, answered_ms: 3_000, focus_lapses: [{ lost_ms: 2_600, regained_ms: 2_650 }] },
      { grade: 4, guessed: false, answer_shown_ms: 2_500, answered_ms: 3_500, focus_lapses: [{ lost_ms: 2_600, regained_ms: 2_650 }] },
    ]);
  });

  it("a step refused because the core is in another state goes to the failed state, from which back leaves", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await loaded(s, 2_500);
    s.controller.focusChanged(true, 2_600);
    s.core.queue("review_grade", refused("transition"), refused("transition"));
    await s.controller.key(key("3", 3_000));
    expect(state(s.controller).kind).toBe("failed");
    await s.controller.key(key("3", 3_100));
    expect(s.core.named("review_grade"), "a failed state offers no grade").toHaveLength(1);
    s.core.queue("review_abandon", () => ({ kind: "nothing" }));
    await s.controller.act({ kind: "back" }, 4_000);
    expect(s.core.named("review_abandon"), "the core's state is unknown, so nothing is claimed about the card").toEqual([{ focus_lapses: [] }]);
    expect(s.left()).toBe(true);
  });

  it("retry from the failed state takes down whatever is up and asks again, even when the core says nothing is up", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", refused("transition"));
    await s.controller.key(key(" ", 2_000));
    expect(state(s.controller).kind).toBe("failed");
    s.core.queue("review_abandon", () => {
      throw new ErrorCommand("review_abandon", { kind: "transition", code: "session-transition", message: "no card is up" });
    });
    s.core.queue("review_next", presented(2));
    await s.controller.act({ kind: "retry" }, 3_000);
    const at = state(s.controller);
    expect(at.kind === "question" && at.card.card_id).toBe("anki:2");
  });

  it("undo leaves the card up, shows what was recorded, and leaving it writes nothing but returns to the same card", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_previous", PREVIOUS_ANSWER, PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    const undo = state(s.controller);
    expect(undo.kind === "undo" && undo.previous.reveal_button).toBe("stuck");
    expect(undo.kind === "undo" && undo.frame.document).toBe("answer 1");
    expect(s.controller.view().actions.map(reviewActionId)).toEqual(["undo-leave", "back"]);
    await loaded(s, 4_100);
    expect(s.played.at(-1)).toEqual([sound("p.mp3")]);
    expect(s.controller.view().actions.map(reviewActionId)).toEqual(["correct-1", "correct-2", "correct-3", "correct-4", "replay", "undo-leave", "back"]);
    await s.controller.act({ kind: "undo-leave" }, 5_000);
    const back = state(s.controller);
    expect(back.kind === "question" && back.card.card_id && back.shown).toBe(true);
    expect(back.kind === "question" && back.card.card_id).toBe("anki:2");
    expect(s.controller.view().undoAvailable, "undo stays available for the same review").toBe(true);
    await loaded(s, 5_100);
    await s.controller.key(key("u", 6_000));
    await loaded(s, 6_100);
    await s.controller.key(key("3", 7_000));
    expect(s.core.named("review_correct")).toEqual([{ review_event_id: "event-review", grade: 3 }]);
    expect(s.core.named("review_abandon"), "undo takes nothing down").toEqual([]);
    expect(s.core.named("review_next"), "the card that was up is still the one up").toHaveLength(2);
    const after = state(s.controller);
    expect(after.kind === "question" && after.card.card_id).toBe("anki:2");
    await loaded(s, 7_100);
    expect(s.core.named("review_shown"), "returning to the question does not report it shown again").toHaveLength(2);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 8_000));
    expect(s.core.named("review_reveal").at(-1)).toEqual({
      button: "show",
      reveal_ms: 8_000,
      focus_lapses: [
        { lost_ms: 4_100, regained_ms: 5_100 },
        { lost_ms: 6_100, regained_ms: 7_100 },
      ],
    });
  });

  it("leaving the undo view, or correcting from it, stops its sounds", async () => {
    for (const leave of [{ kind: "undo-leave" } as const, { kind: "correct", grade: 3 } as const]) {
      const s = scene();
      await questionShown(s, 1_000);
      await stuckThenNext(s, 2_000, presented(2));
      await loaded(s, 3_000);
      s.core.queue("review_previous", PREVIOUS_ANSWER);
      await s.controller.key(key("u", 4_000));
      await loaded(s, 4_100);
      expect(s.played.at(-1)).toEqual([sound("p.mp3")]);
      const before = s.stops();
      await s.controller.act(leave, 5_000);
      expect(s.stops(), leave.kind).toBeGreaterThan(before);
    }
  });

  it("keeps the last live state with the actions it offered then, for the screen to go on drawing", async () => {
    const s = scene();
    s.core.queue("review_next", presented(1));
    await s.controller.start({ newCard: false });
    expect(s.controller.view().live, "nothing live yet").toBeUndefined();
    await loaded(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    expect(s.controller.view().live?.state.kind).toBe("question");
    await loaded(s, 2_100);
    const answered = s.controller.view().live;
    expect(answered?.state).toBe(state(s.controller));
    let release: () => void = () => undefined;
    s.core.queue("review_next", () => new Promise((resolve) => (release = () => resolve(presented(2)(null)))));
    const grading = s.controller.key(key("3", 3_000));
    await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(state(s.controller).kind).toBe("loading");
    expect(s.controller.view().undoAvailable).toBe(true);
    expect(s.controller.view().live, "the answer as it was offered, without the undo that came with its grade").toEqual(answered);
    release();
    await grading;
  });

  it("drops every key while a side is up but not yet on screen, and acts on none of them once it is", async () => {
    const keys = [" ", "s", "1", "2", "3", "4", "g", "n", "u", "r", "Enter"];
    const s = scene();
    /** Presses every key at `timeMs` and checks that none did anything. */
    const lag = async (what: string, timeMs: number): Promise<void> => {
      const calls = s.core.calls.length;
      const played = s.played.length;
      const before = state(s.controller);
      for (const pressed of keys) {
        await s.controller.key(key(pressed, timeMs));
      }
      expect(s.core.calls.length, what).toBe(calls);
      expect(s.played.length, what).toBe(played);
      expect(state(s.controller), what).toBe(before);
    };
    /** Loads the side up and checks that only the load's own work followed: no key pressed before it acts now. */
    const show = async (what: string, timeMs: number, commands: readonly string[]): Promise<void> => {
      const calls = s.core.calls.length;
      await loaded(s, timeMs);
      expect(s.core.names().slice(calls), what).toEqual(commands);
    };
    s.core.queue("review_next", presented(1, 1));
    await s.controller.start({ newCard: false });
    await lag("a question not yet on screen", 500);
    await show("the question", 1_000, ["review_shown"]);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await lag("an answer not yet on screen", 2_050);
    await show("the answer", 2_100, []);
    s.core.queue("review_next", presented(2, 1));
    await s.controller.key(key("3", 3_000));
    await lag("the next question not yet on screen", 3_050);
    await show("the next question", 3_100, ["review_shown"]);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    await lag("the undo view not yet on screen", 4_050);
    await show("the undo view", 4_100, []);
    await s.controller.act({ kind: "undo-leave" }, 5_000);
    await lag("the question returned to, not yet on screen again", 5_050);
    await show("the question returned to", 5_100, []);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 6_000));
    await show("its answer", 6_100, []);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 7_000));
    await show("the undo view over the answer", 7_100, []);
    await s.controller.key(key("2", 7_500));
    await lag("the answer returned to after a correction, not yet on screen again", 7_550);
    await show("the answer returned to", 7_600, []);
    expect(s.controller.view().actions.map(reviewActionId)).toContain("grade-3");
  });

  it("a grade key pressed right after a correction is dropped until the answer is on screen again", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 3_500));
    await loaded(s, 3_600);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    await s.controller.key(key("1", 4_500));
    await s.controller.key(key("4", 4_520));
    expect(s.core.named("review_correct")).toEqual([{ review_event_id: "event-review", grade: 1 }]);
    expect(s.core.named("review_grade"), "the undo view is still on screen").toEqual([]);
    await loaded(s, 4_600);
    s.core.queue("review_next", presented(3));
    await s.controller.key(key("4", 5_000));
    expect(s.core.named("review_grade"), "the answer keeps the time it was first shown; the undo view's cover is a lapse").toEqual([
      { grade: 4, guessed: false, answer_shown_ms: 3_600, answered_ms: 5_000, focus_lapses: [{ lost_ms: 4_100, regained_ms: 4_600 }] },
    ]);
  });

  it("space right after leaving the undo view is dropped until the question is on screen again", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    await s.controller.act({ kind: "undo-leave" }, 5_000);
    await s.controller.key(key(" ", 5_010));
    expect(s.core.named("review_reveal")).toEqual([{ button: "stuck", reveal_ms: 2_000, focus_lapses: [] }]);
    await loaded(s, 5_100);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 6_000));
    expect(s.core.named("review_reveal").at(-1)).toEqual({ button: "show", reveal_ms: 6_000, focus_lapses: [{ lost_ms: 4_100, regained_ms: 5_100 }] });
  });

  it("the undo view covers the card only while it is on screen: left before it was, it leaves no lapse", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    expect(s.controller.view().actions.map(reviewActionId)).toEqual(["undo-leave", "back"]);
    await s.controller.act({ kind: "undo-leave" }, 4_050);
    await loaded(s, 4_200);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 5_000));
    expect(s.core.named("review_reveal").at(-1)).toEqual({ button: "show", reveal_ms: 5_000, focus_lapses: [] });
    expect(s.played.at(-1), "the undo view's sound never started").not.toEqual([sound("p.mp3")]);
  });

  it("undo on an answer returns to the same answer, its load time kept", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 3_500));
    await loaded(s, 3_600);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    await s.controller.key(key("1", 4_500));
    const back = state(s.controller);
    expect(back.kind === "answer" && back.answerShownMs).toBe(3_600);
    await loaded(s, 4_600);
    s.core.queue("review_next", presented(3));
    await s.controller.key(key("4", 5_000));
    expect(s.core.named("review_grade")).toEqual([
      { grade: 4, guessed: false, answer_shown_ms: 3_600, answered_ms: 5_000, focus_lapses: [{ lost_ms: 4_100, regained_ms: 4_600 }] },
    ]);
  });

  it("undo from the nothing-due screen returns to it, with no lapse and its timer again", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, nothing(1_100_000));
    expect(state(s.controller).kind).toBe("nothing");
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    expect(s.live(), "no timer while the undo view is up").toHaveLength(0);
    await loaded(s, 4_100);
    await s.controller.key(key("2", 4_500));
    expect(state(s.controller)).toEqual({
      kind: "nothing",
      nextAtMs: 1_100_000,
      newAvailable: 0,
      learners: NOTHING_LEARNERS,
      intake: NOTHING_INTAKE,
      indicator: NOTHING_INDICATOR,
    });
    expect(s.live()).toHaveLength(1);
    expect(s.core.named("review_correct")).toEqual([{ review_event_id: "event-review", grade: 2 }]);
  });

  it("new card abandons the card up and asks for a new one", async () => {
    const s = scene();
    await questionShown(s, 1_000, 1);
    s.core.queue("review_new", presented(9));
    await s.controller.key(key("n", 2_000));
    expect(s.core.names()).toEqual(["review_next", "review_shown", "review_abandon", "review_new"]);
  });

  it("when nothing is due, asks again once the time has come, checking the clock rather than trusting the timer", async () => {
    const s = scene();
    s.core.queue("review_next", nothing(1_010_000));
    await s.controller.start({ newCard: false });
    expect(state(s.controller)).toEqual({
      kind: "nothing",
      nextAtMs: 1_010_000,
      newAvailable: 0,
      learners: NOTHING_LEARNERS,
      intake: NOTHING_INTAKE,
      indicator: NOTHING_INDICATOR,
    });
    s.live().at(-1)?.fire();
    await s.controller.idle();
    expect(s.core.named("review_next"), "the clock has not reached it: wait more").toHaveLength(1);
    s.core.queue("review_next", presented(4));
    s.clockSet(1_020_000);
    s.controller.focusChanged(false, 1_020_000);
    await s.controller.idle();
    expect(state(s.controller).kind, "coming back to the window checks the clock").toBe("question");
    expect(s.core.named("review_next")).toHaveLength(2);
  });

  it("back takes the card down, with the answer's load time, and leaves, clearing its timers", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await loaded(s, 2_400);
    await s.controller.act({ kind: "back" }, 3_000);
    expect(s.core.named("review_abandon")).toEqual([{ answer_shown_ms: 2_400, focus_lapses: [] }]);
    expect(s.left()).toBe(true);
    await s.controller.key(key("3", 3_100));
    expect(s.core.named("review_grade"), "a finished screen does nothing more").toEqual([]);
    const t = scene();
    t.core.queue("review_next", nothing(1_010_000));
    await t.controller.start({ newCard: false });
    await t.controller.act({ kind: "back" }, 2_000);
    expect(t.live()).toHaveLength(0);
  });

  it("closing the window abandons the card up with the lapses so far, once, after any step in flight", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    const revealing = s.controller.key(key(" ", 1_400));
    // Arrives while the reveal is in flight, after it took its lapses: the abandon at close carries it.
    s.controller.focusChanged(true, 1_500);
    const closing = s.controller.close();
    const again = s.controller.close();
    await Promise.all([revealing, closing, again]);
    expect(s.core.names()).toEqual(["review_next", "review_shown", "review_reveal", "review_abandon"]);
    expect(s.core.named("review_abandon")).toEqual([{ answer_shown_ms: undefined, focus_lapses: [{ lost_ms: 1_500 }] }]);
    await s.controller.close();
    expect(s.core.named("review_abandon")).toHaveLength(1);
  });

  it("closing during undo takes down the card that was up, its undo lapse still open", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    await s.controller.close();
    expect(s.core.named("review_abandon")).toEqual([{ answer_shown_ms: undefined, focus_lapses: [{ lost_ms: 4_100 }] }]);
  });

  it("g marks the grade as a guess before grading, toggles, and grading sends the mark", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await s.controller.key(key("g", 2_050));
    const loading = state(s.controller);
    expect(loading.kind === "answer" && loading.guessed, "nothing before the answer has loaded").toBe(false);
    await loaded(s, 2_100);
    await s.controller.key(key("g", 2_200));
    const marked = state(s.controller);
    expect(marked.kind === "answer" && marked.guessed).toBe(true);
    await s.controller.key(key("g", 2_300));
    await s.controller.act({ kind: "guess" }, 2_400);
    expect(
      s.core.calls.map((call) => call.name),
      "the mark is the screen's until the grade",
    ).toEqual(["review_next", "review_shown", "review_reveal"]);
    s.core.queue("review_next", presented(2));
    await s.controller.key(key("4", 3_000));
    expect(s.core.named("review_grade")).toEqual([{ grade: 4, guessed: true, answer_shown_ms: 2_100, answered_ms: 3_000, focus_lapses: [] }]);
    // The next card starts unmarked.
    await loaded(s, 3_100);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 3_500));
    await loaded(s, 3_600);
    const next = state(s.controller);
    expect(next.kind === "answer" && next.guessed).toBe(false);
  });

  it("no guess after a stuck press", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key("s", 2_000));
    await loaded(s, 2_100);
    await s.controller.key(key("g", 2_200));
    const at = state(s.controller);
    expect(at.kind === "answer" && at.guessed).toBe(false);
  });

  it("l marks the answer as the last card: the grade is written and the screen goes back to Home without asking for another", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await s.controller.key(key("l", 2_050));
    const loading = state(s.controller);
    expect(loading.kind === "answer" && loading.last, "nothing before the answer has loaded").toBe(false);
    await loaded(s, 2_100);
    await s.controller.key(key("l", 2_200));
    const marked = state(s.controller);
    expect(marked.kind === "answer" && marked.last).toBe(true);
    expect(reviewActionLabel({ kind: "last" }, marked)).toBe("Last card: Home next");
    await s.controller.key(key("l", 2_300));
    const unmarked = state(s.controller);
    expect(unmarked.kind === "answer" && unmarked.last, "it toggles").toBe(false);
    expect(reviewActionLabel({ kind: "last" }, unmarked)).toBe("This is my last card");
    await s.controller.act({ kind: "last" }, 2_400);
    expect(
      s.core.calls.map((call) => call.name),
      "the toggle sends nothing",
    ).toEqual(["review_next", "review_shown", "review_reveal"]);
    await s.controller.key(key("3", 3_000));
    expect(s.core.named("review_grade")).toEqual([{ grade: 3, guessed: false, answer_shown_ms: 2_100, answered_ms: 3_000, focus_lapses: [] }]);
    expect(
      s.core.calls.map((call) => call.name),
      "no next card is asked for",
    ).toEqual(["review_next", "review_shown", "review_reveal", "review_grade"]);
    expect(s.left()).toBe(true);
  });

  it("the last-card mark works after a stuck press too, and a refused grade keeps it and stays", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key("s", 2_000));
    await loaded(s, 2_100);
    await s.controller.key(key("l", 2_200));
    await s.controller.key(key(" ", 3_000));
    expect(s.core.named("review_continue")).toEqual([{ answer_shown_ms: 2_100, continued_ms: 3_000, focus_lapses: [] }]);
    expect(s.core.named("review_next")).toHaveLength(1);
    expect(s.left()).toBe(true);
    const t = scene();
    await questionShown(t, 1_000);
    t.core.queue("review_reveal", ANSWER);
    await t.controller.key(key(" ", 2_000));
    await loaded(t, 2_100);
    await t.controller.key(key("l", 2_200));
    t.core.queue("review_grade", refused("user"));
    await t.controller.key(key("3", 3_000));
    const kept = state(t.controller);
    expect(kept.kind === "answer" && kept.last, "the same press can be tried again, still the last").toBe(true);
    expect(t.left()).toBe(false);
  });

  it("the next card starts without the last-card mark, and one not marked goes on to the next card", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 2_000));
    await loaded(s, 2_100);
    s.core.queue("review_next", presented(2));
    await s.controller.key(key("3", 3_000));
    expect(s.left()).toBe(false);
    await loaded(s, 3_100);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", 3_500));
    await loaded(s, 3_600);
    const next = state(s.controller);
    expect(next.kind === "answer" && next.last).toBe(false);
  });

  it("undo shows the mark, can change it alone, and leaving it writes nothing", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    const graded: ReviewPreviousCard = { ...PREVIOUS, reveal_button: "show", grade: 3, guessed: true };
    s.core.queue(
      "review_previous",
      () => ({ kind: "previous", previous: graded }),
      () => ({ kind: "previous", previous: graded }),
    );
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    const ids = () => s.controller.view().actions.map(reviewActionId);
    expect(ids()).toEqual(["correct-1", "correct-2", "correct-3", "correct-4", "guess", "replay", "undo-leave", "back"]);
    await s.controller.key(key("g", 4_200));
    expect(ids(), "a changed mark can be written alone").toContain("correct-mark");
    await s.controller.key(key("g", 4_300));
    expect(ids(), "back as it was: nothing to write").not.toContain("correct-mark");
    await s.controller.key(key("g", 4_400));
    await s.controller.act({ kind: "undo-leave" }, 4_500);
    expect(s.core.named("review_correct"), "leaving it writes nothing, the mark changed or not").toEqual([]);
    await loaded(s, 4_600);
    await s.controller.key(key("u", 5_000));
    await loaded(s, 5_100);
    await s.controller.key(key("g", 5_200));
    await s.controller.key(key("Enter", 5_300));
    expect(s.core.named("review_correct")).toEqual([{ review_event_id: "event-review", guessed: false }]);
    const back = state(s.controller);
    expect(back.kind === "question" && back.card.card_id).toBe("anki:2");
  });

  it("a grade chosen in the undo view carries the mark only when it was changed", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    const graded: ReviewPreviousCard = { ...PREVIOUS, reveal_button: "show", grade: 3 };
    s.core.queue(
      "review_previous",
      () => ({ kind: "previous", previous: graded }),
      () => ({ kind: "previous", previous: graded }),
    );
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    await s.controller.key(key("2", 4_200));
    await loaded(s, 4_300);
    await s.controller.key(key("u", 5_000));
    await loaded(s, 5_100);
    await s.controller.key(key("g", 5_200));
    await s.controller.key(key("1", 5_300));
    expect(s.core.named("review_correct")).toEqual([
      { review_event_id: "event-review", grade: 2 },
      { review_event_id: "event-review", grade: 1, guessed: true },
    ]);
  });

  it("a stuck press not graded offers no mark in the undo view", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await stuckThenNext(s, 2_000, presented(2));
    await loaded(s, 3_000);
    s.core.queue("review_previous", PREVIOUS_ANSWER);
    await s.controller.key(key("u", 4_000));
    await loaded(s, 4_100);
    await s.controller.key(key("g", 4_200));
    expect(s.controller.view().actions.map(reviewActionId)).not.toContain("guess");
    expect(s.controller.view().actions.map(reviewActionId)).not.toContain("correct-mark");
  });

  it("a button the state no longer offers is dropped", async () => {
    const s = scene();
    await questionShown(s, 1_000);
    await s.controller.act({ kind: "grade", grade: 3 }, 2_000);
    expect(s.core.named("review_grade")).toEqual([]);
  });
});

describe("the review screen's words for why a card is up", () => {
  it("names learners and confirmations apart, and adds nothing for a due or new card", () => {
    const learning = reviewReasonText("learning");
    const confirming = reviewReasonText("learning-confirm");
    expect(learning).not.toBe("");
    expect(confirming).not.toBe("");
    expect(learning).not.toBe(confirming);
    expect(reviewReasonText("learning-followup")).not.toBe("");
    expect(new Set([learning, confirming, reviewReasonText("learning-followup")]).size).toBe(3);
    expect(reviewReasonText("due")).toBeUndefined();
    expect(reviewReasonText("new")).toBeUndefined();
  });

  it("names the three kinds of card not yet due apart from each other and from the learners", () => {
    const texts = (["learning", "learning-confirm", "learning-followup", "early", "early-guessable", "early-unestimated"] as const).map(reviewReasonText);
    expect(texts.every((text) => text !== undefined && text.length > 0)).toBe(true);
    expect(new Set(texts).size).toBe(texts.length);
  });

  it("shows a card's efficiency only when it has one, marked as the model's estimate", () => {
    expect(reviewCardEfficiencyText(card(1))).toBeUndefined();
    const high = reviewCardEfficiencyText({ ...card(1), reason: "early", efficiency: 1.3 });
    const low = reviewCardEfficiencyText({ ...card(1), reason: "early", efficiency: 0.45 });
    expect(high).toContain(INDICATOR_ESTIMATE_MARK);
    expect(low).toContain(INDICATOR_ESTIMATE_MARK);
    expect(high).not.toBe(low);
  });

  it("says on the nothing-due screen how many learners wait and when the first comes, and wakes for it", async () => {
    const s = scene();
    s.core.queue("review_next", () => ({
      kind: "nothing",
      next_at_ms: 1_060_000,
      new_available: 0,
      lapse_returns_pending: 0,
      learners: { on_offer: 0, waiting: 2, first_at_ms: 1_060_000 },
      intake: { study_minutes: 0, target_minutes: 20, learning_cards: 0, learning_minutes: 0, admitted: true, new_fit: 0 },
      indicator: NOTHING_INDICATOR,
    }));
    await s.controller.start({ newCard: false });
    expect(state(s.controller)).toEqual({
      kind: "nothing",
      nextAtMs: 1_060_000,
      newAvailable: 0,
      learners: { on_offer: 0, waiting: 2, first_at_ms: 1_060_000 },
      intake: NOTHING_INTAKE,
      indicator: NOTHING_INDICATOR,
    });
    expect(s.live(), "a timer for the first learner").toHaveLength(1);
    s.core.queue("review_next", presented(4));
    s.clockSet(1_061_000);
    s.live().at(-1)?.fire();
    await s.controller.idle();
    expect(state(s.controller).kind).toBe("question");
  });
});

describe("after a review", () => {
  const presentedWith =
    (id: number, indicator: ReturnType<typeof indicatorReviewingFixture>): Responder =>
    (): ReviewNext => ({ kind: "presented", card: { ...card(id), indicator } });

  /** Reviews the card up (shown at `at`) Good, with the core answering the next step by `next`. */
  async function graded(s: Scene, at: number, next: Responder): Promise<void> {
    await loaded(s, at);
    s.core.queue("review_reveal", ANSWER);
    await s.controller.key(key(" ", at + 10));
    await loaded(s, at + 20);
    s.core.queue("review_next", next);
    await s.controller.key(key("3", at + 30));
  }

  it("asks for the scheduler's own pick and puts up whatever comes, at any level, the reading changing with it", async () => {
    const s = scene();
    s.core.queue("review_next", presented(1));
    await s.controller.start({ newCard: false });
    const stop = indicatorReviewingFixture({ level: "stop", memory_saving_minutes: 0, memory_saving_cards: 0, on_offer_cards: 0 });
    await graded(s, 10, presentedWith(2, stop));
    expect(state(s.controller).kind).toBe("question");
    expect(reviewStateIndicator(state(s.controller))).toEqual(stop);
    const untold = indicatorReviewingFixture({ level: "below-good", memory_saving_minutes: 0.4, memory_saving_cards: 4, on_offer_cards: 4 });
    await graded(s, 100, presentedWith(3, untold));
    expect(reviewStateIndicator(state(s.controller))).toEqual(untold);
    expect(s.core.named("review_next")).toEqual([null, null, null]);
    expect(s.controller.view().actions.map(reviewActionId)).toEqual(["back"]);
  });

  it("goes to the failed state when the next step fails, from which the user can retry", async () => {
    const s = scene();
    s.core.queue("review_next", presented(1));
    await s.controller.start({ newCard: false });
    await graded(s, 10, () => {
      throw new Error("the core is gone");
    });
    expect(state(s.controller).kind).toBe("failed");
    expect(s.errors).toHaveLength(1);
    expect(s.controller.view().actions.map(reviewActionId)).toContain("retry");
  });

  it("carries the indicator of what is on screen, for the compact line", async () => {
    const s = scene();
    s.core.queue("review_next", presented(1));
    await s.controller.start({ newCard: false });
    expect(reviewStateIndicator(state(s.controller))).toEqual(card(1).indicator);
    await graded(s, 10, nothing(5_000_000));
    expect(reviewStateIndicator(state(s.controller))).toEqual(NOTHING_INDICATOR);
    expect(reviewStateIndicator({ kind: "loading" })).toBeUndefined();
  });
});
