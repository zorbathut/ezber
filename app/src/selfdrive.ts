// The self-drive mode of development builds (see `app/src-tauri/src/selfdrive.rs`): runs a script through the app's real handlers, pressing keys by dispatching keyboard events to the window and buttons by clicking them, snapshotting the webview at each step and logging to the console (which the development build sends to stdout). Compiled into development builds only (`__EZBER_SELFDRIVE__`).
//
// Script `stage4[:threshold=<t>][:handover=<deck id>][:hold=yes][:learn=yes][:import=<absolute path>]`: home; with `import=`, import the collection at that path (only then: the self-drive never imports from a path it was not given, and the app suggests none while self-driving); start; show answer; mark it a guess (`g`); Good, then (standing for the window being away, which the script cannot really do) the next card comes up while away and the window comes back after a while; I'm stuck; continue; undo, leave it; undo, correct the stuck press to Good; undo again to see the correction; leave it; show answer, mark a guess, Good; undo to see the mark, toggle it, leave it; if a new card is offered, ask for one to see its "New to me" button; (with `learn=yes`, see below); back; the settings form. With `hold=yes`, the first card stays up for two minutes first, for a signal to interrupt. With `learn=yes`, before going back, fail every card put up until nothing is due, to see the nothing-due screen with learners waiting, then wait (in real time: a minute or more) for a learner or a confirmation to come back on its own, failing any other card that comes first. Then, if given, set the recall threshold and hand over the deck through the home screen, start again, show the answer, and close the window with the card up.
//
// Since the indicator, a review screen that stops below a good time to ask is told to keep going, so the steps follow one another as before.
//
// Script `indicator`: the usefulness indicator's states, on the scene `selfdrive_scene_indicator_write` writes (many cards long overdue). Home at work now; the urgent cut-off raised through the settings form, Home at a good time; a minimum or maximum just past the memory-saving work, Home with the figure kept to its side of it; the minimum just under the work, Home at a good time; start, show the answer, Good, and the review screen's below-good prompt; Keep going (`k`), the next card; back, Home below a good time; start again, Good, and the next card with no prompt (sat down below a good time); back, ask for a new card, fail it, and the next card's header while finishing it in learning; back, Home finishing. Each settings change is written to the store, so run it on a scratch copy.
//
// The scene: the collection `selfdrive_scene_write` writes (`app/src-tauri/tests/selfdrive_scene.rs`), its Turkish deck handed over and a model loaded. Where the script needs the next question at once, after a guessed card, a card never shown must be on offer, since a failed card comes back only after its re-show gap and a lapse later still; the script checks that before it relies on it.

import type { AppModel } from "./app-model.svelte";
import type { CommandRun } from "./ipc";
import type { ReviewState } from "./review-screen";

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
/** How long `learn=yes` waits for a learner or a confirmation to come back: longer than the longer confirmation delay. */
const LEARNER_WAIT_MS = 12 * 60_000;

function log(line: string): void {
  console.log(`[selfdrive] ${line}`);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type SelfdriveScript = {
  readonly name: "stage4" | "indicator";
  readonly threshold: string | undefined;
  readonly handover: string | undefined;
  readonly hold: boolean;
  readonly learn: boolean;
  /** The collection to import, an absolute path; nothing is imported without it. */
  readonly import: string | undefined;
};

export function selfdriveScriptParse(text: string): SelfdriveScript {
  const [name, ...options] = text.split(":");
  if (name !== "stage4" && name !== "indicator") {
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
    return idle() && at?.kind === "question" && at.shown;
  };
  const answerLoaded = (button: "show" | "stuck") => () => {
    const at = review();
    return idle() && at?.kind === "answer" && at.button === button && at.answerShownMs !== undefined;
  };
  const undoLoaded = () => {
    const at = review();
    return idle() && at?.kind === "undo" && at.loaded;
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

  /** `done`, pressing Keep going first if the review screen stops below a good time to ask (in `stage4`, whose scene is mostly below a good time, the script keeps going so that its steps follow one another as before). */
  const orKeepGoing = (done: () => boolean) => (): boolean => {
    if (idle() && review()?.kind === "below-good") {
      log("below a good time after the review: keep going");
      key("k");
      return false;
    }
    return done();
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

  /** Saves one setting through the form and waits for Home to show the level it gives. */
  async function settingSave(field: string, value: string, expected: string): Promise<void> {
    element(`[data-field="${field}"]`).scrollIntoView();
    fill(field, value);
    await click("settings-save");
    await waitFor(`Home at ${expected}`, () => homeReady() && level() === expected);
    element("[data-indicator-level]").scrollIntoView();
  }

  async function indicatorRun(): Promise<void> {
    await waitFor("the home screen at work now", () => homeReady() && level() === "work-now");
    log(`home: ${document.querySelector("[data-indicator]")?.textContent ?? ""}`);
    await snap("home-work-now");
    await settingSave("urgent-reference-multiple", "100", "good-time");
    await snap("home-good-time");
    // A limit just past the memory-saving work, on the side its rounding to a decimal would reach: the figure keeps to its side.
    const minutes = homeMinutes();
    if (Number(minutes.toFixed(1)) > minutes) {
      await settingSave("amount-min-minutes", (minutes + 0.001).toFixed(3), "below-good");
      log(`rounding: ${homeText()}`);
      await snap("home-rounding");
    } else {
      await settingSave("amount-max-minutes", (minutes - 0.001).toFixed(3), "work-now");
      log(`rounding: ${homeText()}`);
      await snap("home-rounding");
      await settingSave("amount-max-minutes", "30", "good-time");
    }
    // A minimum a review falls below: a good time on Home, and after the first review the prompt.
    await settingSave("amount-min-minutes", (homeMinutes() - 0.03).toFixed(3), "good-time");
    await click("start");
    await waitFor("a question on screen", questionShown);
    log(`header: ${compact()}`);
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("3");
    await waitFor("the below-good prompt", () => idle() && review()?.kind === "below-good");
    log(`prompt: ${document.querySelector("[data-below-good]")?.textContent?.trim() ?? ""}; buttons ${buttonTexts()}`);
    await snap("review-below-good");
    key("k");
    await waitFor("a card worked ahead", questionShown);
    log(`kept going: ${describe()}; header ${compact()}`);
    await snap("review-keep-going");
    await click("back");
    await waitFor("the home screen below a good time", () => homeReady() && level() === "below-good");
    log(`home: ${homeText()}`);
    await snap("home-below-good");
    // Sat down below a good time: kept going from the first card, with no prompt after it.
    await click("start");
    await waitFor("a question on screen", questionShown);
    const first = frameGeneration();
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("3");
    await waitFor("the next question, not the prompt", () => (questionShown() && frameGeneration() > first + 1) || (idle() && review()?.kind === "below-good"));
    log(`sat down below a good time, after the first review: ${describe()}; header ${compact()}`);
    await snap("review-sat-down-below-good");
    await click("back");
    await waitFor("the home screen again", homeReady);
    await click("new-card");
    await waitFor("a new card's question", () => {
      const at = review();
      return questionShown() && at?.kind === "question" && at.card.pick === "new";
    });
    const failed = frameGeneration();
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("1");
    await waitFor("the next question, finishing the new card", () => questionShown() && frameGeneration() > failed + 1 && compact().startsWith("Finishing"));
    log(`finishing: ${describe()}; header ${compact()}`);
    await snap("review-finishing");
    await click("back");
    await waitFor("the home screen, finishing", () => homeReady() && level() === "finishing");
    await snap("home-finishing");
  }

  try {
    const script = selfdriveScriptParse(scriptText);
    log(`script ${scriptText}`);
    await waitFor("the home screen", homeReady);
    await snap("home");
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
    await waitFor(
      "the next question",
      orKeepGoing(() => questionShown() && cardId() !== graded),
    );
    await snap("next-question-while-away");
    await sleep(AWAY_MS);
    away(false);
    away(undefined);
    key("s");
    await waitFor("the stuck card's answer", answerLoaded("stuck"));
    await snap("stuck-answer");
    const stuck = cardId();
    key(" ");
    await waitFor(
      "the question after the stuck card",
      orKeepGoing(() => questionShown() && cardId() !== stuck),
    );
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
    await waitFor(
      "the question after the guessed card",
      orKeepGoing(() => questionShown() && frameGeneration() > gradedFrame),
    );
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
        await waitFor(
          "the next screen",
          orKeepGoing(() => (questionShown() && frameGeneration() > failed + 1) || nothing()),
        );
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
