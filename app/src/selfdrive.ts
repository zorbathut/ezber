// The self-drive mode of development builds (see `app/src-tauri/src/selfdrive.rs`): runs a script through the app's real handlers, pressing keys by dispatching keyboard events to the window and buttons by clicking them, snapshotting the webview at each step and logging to the console (which the development build sends to stdout). Compiled into development builds only (`__EZBER_SELFDRIVE__`).
//
// Script `stage4[:threshold=<t>][:handover=<deck id>][:hold=yes][:learn=yes][:import=<absolute path>]`: home; with `import=`, import the collection at that path (only then: the self-drive never imports from a path it was not given, and the app suggests none while self-driving); start; show answer; mark it a guess (`g`); Good, then (standing for the window being away, which the script cannot really do) the next card comes up while away and the window comes back after a while; I'm stuck; continue; undo, leave it; undo, correct the stuck press to Good; undo again to see the correction; leave it; show answer, mark a guess, Good; undo to see the mark, toggle it, leave it; if a new card is offered, ask for one to see its "New to me" button; (with `learn=yes`, see below); back; the settings form. With `hold=yes`, the first card stays up for two minutes first, for a signal to interrupt. With `learn=yes`, before going back, fail every card put up until nothing at all is on offer (cards not yet due included), to see the nothing-due screen with learners waiting, then wait (in real time: a minute or more) for a learner or a confirmation to come back on its own, failing any other card that comes first. Then, if given, set the recall threshold and hand over the deck through the home screen, start again, show the answer, and close the window with the card up.
//
// Script `efficiency`: the levels below a good time and the efficiency estimate, on a scratch copy of a store with a model and at least 2.5 minutes of memory-saving work, such as `stage9/fresh` (any copy of the owner's store with cards due). Home estimating while the app builds the table, or, if the table for the model and settings is already in the index, Home with it at once; Home with the estimate; the urgent cut-off raised out of reach, so that no card is urgent however long it has waited; the maximum set under the memory-saving work, Home at work now; back to 30, a good time; the minimum set past the work above each of the three lowest levels, Home at take it or leave it, time to burn and stop; the minimum just under the memory-saving work and the early work at the good cut-off, start, Good, and the next card, the header at a good time (read while reviewing, against no minimum) though Home's would now be below it. Each settings change is written to the store, so run it on a scratch copy. It is the one script under which the app builds the table by itself (`efficiency_builds_on` in `app/src-tauri/src/lib.rs`), and it waits for the build; under the others what is offered does not depend on when a build lands.
//
// Script `indicator`: the usefulness indicator's states read from the memory-saving work alone, on a scratch copy of a store with a model and cards due: the scene `selfdrive_scene_indicator_write` writes (many cards long overdue), or a copy of the owner's store such as `stage9/fresh`. What it reads is set through the settings form, not found in the data: the efficiency cut-offs out of reach of any card, so that no card not yet due counts whether or not a table is in the index (below a good time, Home then reads stop with a table and below good without one, and the script takes either); the urgent cut-off far under every due card's rate, Home at work now; far over it, Home at a good time. Then a minimum or maximum just past the memory-saving work, Home with the figure kept to its side of it; the minimum just under the work, Home at a good time; start, show the answer, Good, and the next card, the header at a good time (read while reviewing, against no minimum); back, Home below a good time (read to start, against the minimum); then, if a new card can be asked for (the scene has some; the owner's store may have none, and the script says so and ends), ask for one, fail it, and the next card, the header at a good time while due cards are on offer; back, Home finishing the new card in learning. Each settings change is written to the store, so run it on a scratch copy.
//
// The scene: the collection `selfdrive_scene_write` writes (`app/src-tauri/tests/selfdrive_scene.rs`), its Turkish deck handed over and a model loaded. Where the script needs the next question at once, after a guessed card, a card never shown must be on offer, since a failed card comes back only after its re-show gap and a lapse later still; the script checks that before it relies on it.

import type { AppModel } from "./app-model.svelte";
import type { CommandRun } from "./ipc";
import { type ReviewState, reviewStateLive } from "./review-screen";

export type SelfdriveDeps = {
  app: AppModel;
  run: CommandRun;
  now(): number;
};

const WAIT_TIMEOUT_MS = 60_000;
/** After a frame has loaded and been painted, a little longer for the snapshot to be sure of it. */
const PAINT_SETTLE_MS = 400;
/** How long the window "stays away" in the script. */
const AWAY_MS = 1_500;
/** How long `hold=yes` keeps the first card up, waiting for a signal. */
const HOLD_MS = 120_000;
/** How long the `efficiency` script waits for the app to build the efficiency table, which a development build does slowly. */
const EFFICIENCY_BUILD_WAIT_MS = 20 * 60_000;
/** How long `learn=yes` waits for a learner or a confirmation to come back: longer than the longer confirmation delay. */
const LEARNER_WAIT_MS = 12 * 60_000;

function log(line: string): void {
  console.log(`[selfdrive] ${line}`);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type SelfdriveScript = {
  readonly name: "stage4" | "indicator" | "efficiency";
  readonly threshold: string | undefined;
  readonly handover: string | undefined;
  readonly hold: boolean;
  readonly learn: boolean;
  /** The collection to import, an absolute path; nothing is imported without it. */
  readonly import: string | undefined;
};

export function selfdriveScriptParse(text: string): SelfdriveScript {
  const [name, ...options] = text.split(":");
  if (name !== "stage4" && name !== "indicator" && name !== "efficiency") {
    throw new Error(`unknown self-drive script ${name}`);
  }
  const values = new Map<string, string>();
  for (const option of options) {
    const equals = option.indexOf("=");
    if (equals < 0) {
      throw new Error(`self-drive option ${option} is not name=value`);
    }
    const key = option.slice(0, equals);
    if (key !== "threshold" && key !== "handover" && key !== "hold" && key !== "learn" && key !== "import") {
      throw new Error(`unknown self-drive option ${key}`);
    }
    values.set(key, option.slice(equals + 1));
  }
  const importPath = values.get("import");
  if (importPath !== undefined && !importPath.startsWith("/")) {
    throw new Error(`self-drive option import=${importPath}: give the collection's absolute path`);
  }
  return {
    name,
    threshold: values.get("threshold"),
    handover: values.get("handover"),
    hold: values.get("hold") === "yes",
    learn: values.get("learn") === "yes",
    import: importPath,
  };
}

export async function selfdriveRun(scriptText: string, deps: SelfdriveDeps): Promise<void> {
  const { app } = deps;
  let shot = 0;

  async function waitUntil(what: string, done: () => boolean, timeoutMs: number): Promise<void> {
    const start = deps.now();
    while (!done()) {
      if (deps.now() - start > timeoutMs) {
        throw new Error(`timed out waiting for ${what}`);
      }
      await sleep(50);
    }
  }

  function waitFor(what: string, done: () => boolean): Promise<void> {
    return waitUntil(what, done, WAIT_TIMEOUT_MS);
  }

  async function snap(name: string): Promise<void> {
    shot += 1;
    await sleep(PAINT_SETTLE_MS);
    const full = `${String(shot).padStart(2, "0")}-${name}`;
    log(`snapshot ${full}: ${describe()}`);
    await deps.run("selfdrive_snapshot", { name: full });
  }

  function review(): ReviewState | undefined {
    return app.model.review?.state;
  }

  function describe(): string {
    const at = review();
    if (app.model.screen === "home" || at === undefined) {
      return `home; outlook ${app.model.status?.outlook.kind ?? "none"}; notices ${app.model.notices.length}`;
    }
    const card = at.kind === "question" || at.kind === "answer" ? ` ${at.card.card_id}` : at.kind === "undo" ? ` previous ${at.previous.card_id}` : "";
    return `review ${at.kind}${card}; actions ${app.model.review?.actions.map((action) => action.kind).join(",")}`;
  }

  function element(selector: string): HTMLElement {
    const found = document.querySelector(selector);
    if (!(found instanceof HTMLElement)) {
      throw new Error(`nothing on screen matches ${selector}`);
    }
    return found;
  }

  async function click(action: string): Promise<void> {
    const selector = `[data-action="${action}"]`;
    await waitFor(`${selector} enabled`, () => {
      const found = document.querySelector(selector);
      return found instanceof HTMLButtonElement && !found.disabled;
    });
    log(`click ${action}`);
    element(selector).click();
  }

  function key(key: string): void {
    log(`key ${JSON.stringify(key)}`);
    window.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
  }

  function fill(field: string, value: string): void {
    const input = element(`[data-field="${field}"]`);
    if (!(input instanceof HTMLInputElement)) {
      throw new Error(`${field} is not an input`);
    }
    log(`fill ${field} = ${value}`);
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function away(simulated: boolean | undefined): void {
    log(`window ${simulated === undefined ? "real again" : simulated ? "away (simulated)" : "back (simulated)"}`);
    app.awaySimulate(simulated, deps.now());
  }

  const idle = () => app.model.review?.busy === false;
  const questionShown = () => {
    const at = review();
    return idle() && at?.kind === "question" && reviewStateLive(at);
  };
  const answerLoaded = (button: "show" | "stuck") => () => {
    const at = review();
    return idle() && at?.kind === "answer" && at.button === button && reviewStateLive(at);
  };
  const undoLoaded = () => {
    const at = review();
    return idle() && at?.kind === "undo" && reviewStateLive(at);
  };
  const homeReady = () => app.model.screen === "home" && app.model.status !== undefined && !app.model.statusLoading && !app.model.homeBusy;
  const cardId = () => {
    const at = review();
    return at?.kind === "question" || at?.kind === "answer" ? at.card.card_id : undefined;
  };
  const frameGeneration = () => {
    const at = review();
    return at !== undefined && "frame" in at ? at.frame.generation : 0;
  };
  const undoText = () => document.querySelector("[data-undo-recorded]")?.textContent ?? "(no undo text)";
  const buttonTexts = () => [...document.querySelectorAll("footer button")].map((button) => JSON.stringify(button.textContent?.trim())).join(", ");
  const guessMarked = () => {
    const at = review();
    return idle() && (at?.kind === "answer" || at?.kind === "undo") && at.guessed;
  };

  const level = () => document.querySelector("[data-indicator-level]")?.getAttribute("data-indicator-level") ?? "none";
  const homeText = () => document.querySelector("[data-indicator]")?.textContent ?? "";
  /** The memory-saving minutes Home shows the indicator for. */
  const homeMinutes = (): number => {
    const outlook = app.model.status?.outlook;
    if (outlook === undefined || outlook.kind === "unavailable") {
      throw new Error("Home has no indicator");
    }
    return outlook.indicator.memory_saving_minutes;
  };
  const compact = () => document.querySelector("[data-indicator-compact]")?.textContent?.trim() ?? "(no compact line)";
  /** The level (or `finishing`) the review screen's header shows. */
  const compactLevel = () => document.querySelector("[data-indicator-compact]")?.getAttribute("data-indicator-compact") ?? "none";

  /** A level Home can show for a reading below a good time: the three lowest when the efficiency is estimated, or the three as one when it is not. The scripts do not depend on whether a table happens to be in the index. */
  const BELOW_GOOD: readonly string[] = ["take-it-or-leave-it", "time-to-burn", "stop", "below-good"];
  const belowGood = { what: "below a good time", is: (shown: string) => BELOW_GOOD.includes(shown) };
  const exactly = (expected: string) => ({ what: expected, is: (shown: string) => shown === expected });

  /** Saves one setting through the form and waits for Home to show a level `expected` takes (a level's name, or a test on it). */
  async function settingSave(field: string, value: string, expected: string | { what: string; is: (shown: string) => boolean }): Promise<void> {
    const want = typeof expected === "string" ? exactly(expected) : expected;
    element(`[data-field="${field}"]`).scrollIntoView();
    fill(field, value);
    await click("settings-save");
    await waitFor(`Home at ${want.what}`, () => homeReady() && want.is(level()));
    element("[data-indicator-level]").scrollIntoView();
  }

  const efficiencyState = () => document.querySelector("[data-indicator-efficiency]")?.getAttribute("data-indicator-efficiency") ?? "none";
  const efficiencyText = () => document.querySelector("[data-indicator-efficiency]")?.textContent ?? "";

  /** From Home: start, show the answer, Good, and wait for the next question with the header at `header`, logging the header before and after. */
  async function reviewOneGood(header: string): Promise<void> {
    await click("start");
    await waitFor("a question on screen", questionShown);
    log(`header: ${compact()}`);
    const first = frameGeneration();
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("3");
    await waitFor(`the next question, the header at ${header}`, () => questionShown() && frameGeneration() > first + 1 && compactLevel() === header);
    log(`after the review: ${describe()}; header ${compact()}`);
  }

  /** Sets the urgent cut-off far above any card's rate, so that no card is urgent however long it has waited: what a script reads then does not drift with the clock. */
  async function urgencyOff(expected: string | { what: string; is: (shown: string) => boolean }): Promise<void> {
    await settingSave("urgent-reference-multiple", "100", expected);
  }

  async function efficiencyRun(): Promise<void> {
    await waitFor(
      "the home screen, estimating or with the estimate",
      () => homeReady() && (efficiencyState() === "estimating" || efficiencyState() === "ready"),
    );
    if (efficiencyState() === "estimating") {
      log(`home: ${level()}; ${efficiencyText()}`);
      element("[data-indicator-level]").scrollIntoView();
      await snap("home-estimating");
    } else {
      log("the estimate was already in the index: no build to wait for");
    }
    await waitUntil("the estimate", () => homeReady() && efficiencyState() === "ready", EFFICIENCY_BUILD_WAIT_MS);
    log(`home: ${level()}; ${homeText()}; ${efficiencyText()}`);
    element("[data-indicator-level]").scrollIntoView();
    await snap(`home-${level()}`);
    await urgencyOff({ what: "anything but work now", is: (shown) => shown !== "work-now" });
    // The levels by the minimum and maximum, around the memory-saving work and the early work at each cut-off as they stand now.
    const minutes = homeMinutes();
    if (minutes - 0.5 < 2) {
      throw new Error(`the script needs at least 2.5 minutes of memory-saving work, to set a maximum under it above the minimum of 2; there are ${minutes}`);
    }
    await settingSave("amount-max-minutes", (minutes - 0.5).toFixed(2), "work-now");
    await snap("home-work-now");
    await settingSave("amount-max-minutes", "30", "good-time");
    for (const target of ["take-it-or-leave-it", "time-to-burn", "stop"] as const) {
      const minimum = efficiencyMinimum(target);
      await settingSave("amount-min-minutes", minimum.toFixed(2), target);
      log(`home: ${level()}; ${homeText()}; ${efficiencyText()}`);
      await snap(`home-${target}`);
    }
    // A minimum just under the memory-saving work and the early work at the good cut-off together: a good time, and after one review the next card, the level in the header still a good time, as it is read while reviewing.
    await settingSave("amount-min-minutes", (homeMinutes() + efficiencyGoodMinutes() - 0.03).toFixed(2), "good-time");
    await reviewOneGood("good-time");
    await snap("review-good-time-under-the-minimum");
    await click("back");
    await waitFor("the home screen again", homeReady);
  }

  /** The early work at the good cut-off as Home has it. */
  function efficiencyGoodMinutes(): number {
    const outlook = app.model.status?.outlook;
    if (outlook === undefined || outlook.kind === "unavailable" || outlook.indicator.efficiency.kind !== "ready") {
      throw new Error("Home has no estimate");
    }
    return outlook.indicator.efficiency.good.minutes;
  }

  /** A minimum that puts Home at `target` as the work stands: just past the work that would put it a level higher, and within reach of the work that puts it there. */
  function efficiencyMinimum(target: "take-it-or-leave-it" | "time-to-burn" | "stop"): number {
    const outlook = app.model.status?.outlook;
    if (outlook === undefined || outlook.kind === "unavailable" || outlook.indicator.efficiency.kind !== "ready") {
      throw new Error("Home has no estimate");
    }
    const { good, fair, low } = outlook.indicator.efficiency;
    const saving = outlook.indicator.memory_saving_minutes;
    switch (target) {
      // A good time takes memory-saving work and early work at the good cut-off together.
      case "take-it-or-leave-it":
        return saving + good.minutes + Math.min(0.5, (fair.minutes - good.minutes) / 2);
      case "time-to-burn":
        return saving + fair.minutes + Math.min(0.5, (low.minutes - fair.minutes) / 2);
      case "stop":
        return saving + low.minutes + 0.5;
      default:
        throw new Error(`unhandled level ${JSON.stringify(target satisfies never)}`);
    }
  }

  async function indicatorRun(): Promise<void> {
    await waitFor("the home screen", homeReady);
    log(`home: ${level()}; ${homeText()}`);
    // The script reads the memory-saving work alone: cut-offs out of reach of any card's efficiency, so that no card not yet due counts toward a level whether or not a table is in the index. Set from the top down, each step keeping them in order.
    const anyLevel = { what: "any level", is: () => true };
    await settingSave("efficiency-good", "1000", anyLevel);
    await settingSave("efficiency-fair", "999", anyLevel);
    await settingSave("efficiency-low", "998", anyLevel);
    // Urgency is set rather than found, as it drifts with the clock: a cut-off far under every due card's rate, work now; far over it, a good time.
    await settingSave("urgent-reference-multiple", "0.001", "work-now");
    log(`home: ${homeText()}`);
    await snap("home-work-now");
    await urgencyOff("good-time");
    await snap("home-good-time");
    // A limit just past the memory-saving work, on the side its rounding to a decimal would reach: the figure keeps to its side.
    const minutes = homeMinutes();
    if (Number(minutes.toFixed(1)) > minutes) {
      await settingSave("amount-min-minutes", (minutes + 0.001).toFixed(3), belowGood);
      log(`rounding: ${homeText()}`);
      await snap("home-rounding");
    } else {
      await settingSave("amount-max-minutes", (minutes - 0.001).toFixed(3), "work-now");
      log(`rounding: ${homeText()}`);
      await snap("home-rounding");
      await settingSave("amount-max-minutes", "30", "good-time");
    }
    // A minimum a review falls below: a good time on Home, and after the first review the next card, the level in the header still a good time, as it is read while reviewing; Home, read to start, below it.
    await settingSave("amount-min-minutes", (homeMinutes() - 0.03).toFixed(3), "good-time");
    await reviewOneGood("good-time");
    await snap("review-good-time-under-the-minimum");
    await click("back");
    await waitFor("the home screen below a good time", () => homeReady() && belowGood.is(level()));
    log(`home: ${level()}; ${homeText()}`);
    await snap("home-below-good");
    const outlook = app.model.status?.outlook;
    if (outlook === undefined || outlook.kind === "unavailable" || outlook.new_available === 0) {
      log("no new card can be asked for: the script ends without one");
      return;
    }
    await click("new-card");
    await waitFor("a new card's question", () => {
      const at = review();
      return questionShown() && at?.kind === "question" && at.card.pick === "new";
    });
    const failed = frameGeneration();
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("1");
    // The due cards still on offer make it a good time while reviewing, which the header shows in place of finishing.
    await waitFor(
      "the next question after the failed new card, the header at a good time",
      () => questionShown() && frameGeneration() > failed + 1 && compactLevel() === "good-time",
    );
    log(`after the failure: ${describe()}; header ${compact()}`);
    await snap("review-after-failure");
    await click("back");
    await waitFor("the home screen, finishing", () => homeReady() && level() === "finishing");
    await snap("home-finishing");
  }

  try {
    const script = selfdriveScriptParse(scriptText);
    log(`script ${scriptText}`);
    await waitFor("the home screen", homeReady);
    await snap("home");
    if (script.name === "efficiency") {
      await efficiencyRun();
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", null);
      return;
    }
    if (script.name === "indicator") {
      await indicatorRun();
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", null);
      return;
    }

    if (script.import !== undefined) {
      fill("collection-path", script.import);
      await click("import");
      await waitFor("the import to start", () => app.model.importing);
      await waitFor("the import to finish", homeReady);
      await snap("imported");
    }

    await click("start");
    await waitFor("a question on screen", questionShown);
    await snap("question");
    if (script.hold) {
      // For checking what a signal does: the card stays up until the process is told to stop.
      log(`holding with ${describe()}`);
      await sleep(HOLD_MS);
    }
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("g");
    await waitFor("the guess mark", guessMarked);
    await snap("answer-guessed");
    const graded = cardId();
    key("3");
    away(true);
    await waitFor("the next question", () => questionShown() && cardId() !== graded);
    await snap("next-question-while-away");
    await sleep(AWAY_MS);
    away(false);
    away(undefined);
    key("s");
    await waitFor("the stuck card's answer", answerLoaded("stuck"));
    await snap("stuck-answer");
    const stuck = cardId();
    key(" ");
    await waitFor("the question after the stuck card", () => questionShown() && cardId() !== stuck);
    const up = cardId();
    await snap("after-continue");
    key("u");
    await waitFor("the undo view", undoLoaded);
    log(`undo says: ${undoText()}`);
    await snap("undo-stuck");
    await click("undo-leave");
    await waitFor("the same card again", () => questionShown() && cardId() === up);
    await snap("after-leave");
    key("u");
    await waitFor("the undo view", undoLoaded);
    key("3");
    await waitFor("the same card after the correction", () => questionShown() && cardId() === up);
    await snap("after-correction");
    key("u");
    await waitFor("the undo view", undoLoaded);
    log(`undo says: ${undoText()}`);
    await snap("undo-corrected");
    await click("undo-leave");
    await waitFor("the same card again", () => questionShown() && cardId() === up);
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("g");
    await waitFor("the guess mark", guessMarked);
    const before = review();
    if (before?.kind !== "answer" || before.card.new_available_other === 0) {
      throw new Error(
        "the scene has no card left that was never shown, so no question would follow the guessed card at once; see the scene at the top of this file",
      );
    }
    const gradedFrame = frameGeneration();
    key("3");
    // A guessed pass is a failure, so the card itself comes back only after its gap: the next question is the card never shown.
    await waitFor("the question after the guessed card", () => questionShown() && frameGeneration() > gradedFrame);
    key("u");
    await waitFor("the undo view", undoLoaded);
    log(`undo says: ${undoText()}; buttons ${buttonTexts()}`);
    await snap("undo-guessed");
    key("g");
    await waitFor("the mark toggled", () => !guessMarked());
    log(`toggled: buttons ${buttonTexts()}`);
    await snap("undo-guess-toggled");
    await click("undo-leave");
    await waitFor("the card up again", questionShown);
    if (app.model.review?.actions.some((action) => action.kind === "new") === true) {
      key("n");
      await waitFor("a new card's question", () => {
        const at = review();
        return questionShown() && at?.kind === "question" && at.card.pick === "new";
      });
      log(`new card: buttons ${buttonTexts()}`);
      await snap("new-card");
    } else {
      log("no new card is offered here, so the New to me button is not shown");
    }
    if (script.learn) {
      const nothing = () => idle() && review()?.kind === "nothing";
      const learnerUp = () => {
        const at = review();
        return questionShown() && at?.kind === "question" && (at.card.reason === "learning" || at.card.reason === "learning-confirm");
      };
      const failUp = async (): Promise<void> => {
        const failed = frameGeneration();
        key(" ");
        await waitFor("the answer on screen", answerLoaded("show"));
        key("1");
        await waitFor("the next screen", () => (questionShown() && frameGeneration() > failed + 1) || nothing());
      };
      while (!nothing()) {
        log(`failing ${describe()}`);
        await failUp();
      }
      log(`nothing due: ${document.querySelector("[data-learners-waiting]")?.textContent ?? "(no learners line)"}`);
      element("[data-learners-waiting]");
      await snap("nothing-learners-waiting");
      const waitStart = deps.now();
      while (!learnerUp()) {
        await waitUntil("a card to come back", () => questionShown(), LEARNER_WAIT_MS - (deps.now() - waitStart));
        if (!learnerUp()) {
          log(`failing ${describe()} while waiting for a learner`);
          await failUp();
          await waitUntil("a question or nothing due", () => questionShown() || nothing(), WAIT_TIMEOUT_MS);
        }
      }
      log(`learner back: ${describe()}; header ${document.querySelector("header")?.textContent?.trim() ?? ""}`);
      await snap("learning-card");
    }
    await click("back");
    await waitFor("the home screen again", homeReady);
    await snap("home-after");
    element('[data-action="settings-save"]').scrollIntoView();
    await snap("settings-form");

    if (script.threshold !== undefined) {
      fill("recall-threshold", script.threshold);
      await click("settings-save");
      await waitFor("the settings to be saved", () => homeReady() && String(app.model.status?.settings.recall_threshold) === script.threshold);
      await snap("settings");
    }
    if (script.handover !== undefined) {
      await click(`handover:${script.handover}`);
      await waitFor("the confirmation", () => document.querySelector("[data-confirm]") !== null);
      await snap("handover-confirm");
      await click("handover-confirm");
      await waitFor(
        "the handover",
        () => homeReady() && app.model.status?.decks.some((deck) => String(deck.deck_id) === script.handover && deck.handed_over_ms !== undefined) === true,
      );
      await snap("handed-over");
    }
    if (script.threshold !== undefined || script.handover !== undefined) {
      await click("start");
      await waitFor("a question on screen", questionShown);
      await snap("second-question");
      key(" ");
      await waitFor("the answer on screen", answerLoaded("show"));
      // Time for the answer's sounds, if any, to be fetched.
      await sleep(1_500);
      await snap("second-answer");
    }
    log(`done; closing the window with ${describe()}`);
  } catch (error) {
    console.error(`[selfdrive] failed: ${error instanceof Error ? error.message : String(error)}`);
    await snap("failure").catch((snapError) => console.error("[selfdrive] the failure snapshot failed too", snapError));
  }
  await deps.run("selfdrive_close", null);
}
