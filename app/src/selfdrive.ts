// The self-drive mode of development builds (see `app/src-tauri/src/selfdrive.rs`): runs a script through the app's real handlers, pressing keys by dispatching keyboard events to the window and buttons by clicking them, snapshotting the webview at each step and logging to the console (which the development build sends to stdout). Compiled into development builds only (`__SHUHARI_SELFDRIVE__`).
//
// Script `stage4[:threshold=<t>][:handover=<deck id>][:hold=yes][:learn=yes][:import=<absolute path>]`: home; with `import=`, import the collection at that path on the Collection page (only then: the self-drive never imports from a path it was not given, and the app suggests none while self-driving); start; show answer; mark it a guess (`g`); Good, then (standing for the window being away, which the script cannot really do) the next card comes up while away and the window comes back after a while; I'm stuck; continue; undo, leave it; undo, correct the stuck press to Good; undo again to see the correction; leave it; show answer, mark a guess, Good; undo to see the mark, toggle it, leave it; if another new card is offered, toggle New card next, show answer and Good, and the card after it, which must be a new card, to see its "New to me" button, unless none was still on offer after the grade (the nothing-due screen then says so: one on offer there fails the script); (with `learn=yes`, see below); back; the Settings page. With `hold=yes`, the first card stays up for two minutes first, for a signal to interrupt. With `learn=yes`, before going back, fail every card put up until nothing at all is on offer (cards not yet due included), to see the nothing-due screen with learners waiting, then wait (in real time: a minute or more) for a learner or a confirmation to come back on its own, failing any other card that comes first. Then, if given, set the recall threshold on the Settings page and hand over the deck on the Collection page, start again from Home, show the answer, and close the window with the card up.
//
// Script `efficiency`: the levels below a good time and the efficiency estimate, on a scratch copy of a store with a model and at least 2.5 minutes of memory-saving work, such as `stage9/fresh` (any copy of the owner's store with cards due). Home estimating while the app builds the table, or, if the table for the model and settings is already in the index, Home with it at once; Home with the estimate; the urgent cut-off raised out of reach, so that no card is urgent however long it has waited; the maximum set under the memory-saving work, Home at work now; back to 30, a good time; the minimum set past the work above each of the three lowest levels, Home at take it or leave it, time to burn and stop; the minimum just under the memory-saving work and the early work at the good cut-off, start, Good, and the next card, the header at a good time (read while reviewing, against no minimum) though Home's would now be below it. Each settings change is made on the Settings page and read back on Home, and is written to the store, so run it on a scratch copy. It is the one script under which the app builds the table by itself (`efficiency_builds_on` in `app/src-tauri/src/lib.rs`), and it waits for the build; under the others what is offered does not depend on when a build lands.
//
// Script `indicator`: the usefulness indicator's states read from the memory-saving work alone, on a scratch copy of a store with a model and cards due: the scene `selfdrive_scene_indicator_write` writes (many cards long overdue), or a copy of the owner's store such as `stage9/fresh`. What it reads is set through the Settings page, each change read back on Home, not found in the data: the efficiency cut-offs out of reach of any card, so that no card not yet due counts whether or not a table is in the index (below a good time, Home then reads stop with a table and below good without one, and the script takes either); the urgent cut-off far under every due card's rate, Home at work now; far over it, Home at a good time. Then a minimum or maximum just past the memory-saving work, Home with the figure kept to its side of it; the minimum just under the work, Home at a good time; start, show the answer, Good, and the next card, the header at a good time (read while reviewing, against no minimum); back, Home below a good time (read to start, against the minimum); then, if a new card can be asked for (the scene has some; the owner's store may have none, and the script says so and ends), ask for one, fail it, and the next card, the header at a good time while due cards are on offer, the failed card left unfinished beside it; back, Home at its level with the failed card left unfinished on the line under it. Each settings change is written to the store, so run it on a scratch copy.
//
// Script `frame[:cards=<n>]`: whether the card frame ever goes blank or moves, on a scratch copy of a store with cards due, such as `stage9/fresh` (whose cards include large pictures; the log says which documents had images). Start; for each of up to `n` cards (default 10): an unhandled key, show the answer, mark it a guess and unmark it, Good; after the first card, undo, toggle the mark there, and leave it. Every animation frame from the first card's question on is sampled: whether the frame on show (the topmost at the box's centre, as the browser's hit testing finds it) has loaded its document, whether a frame kept out of reach is painted over it, and the sizes of the frame's box, the header and the footer. Each step logs how many frames were put in, the most at once, the samples without a loaded frame on show, and the sizes seen; it fails the script if any sample had no loaded frame on show, if the sizes changed while the same frame stayed on show (they may change when the next document goes on show, its header with it), or if frames were put in where the document did not change (more than one where it did, or more than two at once). Each review is written to the store, so run it on a scratch copy.
//
// Script `fit`: the button that fits the model, on a scratch copy of a store with the library's defaults in use and a history enough to fit, such as the scene `selfdrive_scene_fit_write` writes (imported, its Turkish deck handed over and `shuhari-cli model-default` run). Home; the Settings page, where the model is; press "Fit the model"; fitting, with the seeds done; when it has ended, which must be with a new fit adopted (one trained on the history beats the defaults by far); then the model's lines. The fit is written to the store, so run it on a scratch copy. The app does not fit by itself under it.
//
// Script `autofit`: the app's first fit by itself, on a scratch copy of a store with that history imported and no model (the same scene, imported and handed over, no model loaded). Home, then the Settings page saying the model is being fitted for the first time (on the scene's small history the fit may land before Home's first reading, and the script says so); the page once it has landed, with a model and the outcome; a failed first fit fails the script at once, as the app does not try it again by itself. That an automatic fit lands only at Home's reading, never in a sitting, is not shown here: only a reading of the status can tell, and that reading is what stores it; `app/src-tauri/tests/model_fit.rs` checks it. It is the one script under which the app fits by itself (`fits_automatic_on` in `app/src-tauri/src/lib.rs`).
//
// Script `sync:port=<p>:code=<setup code>`: the Sync page in each state, against a server on 127.0.0.1:<p>, run by `scripts/selfdrive-sync.sh`, which starts that server with a user of its own whose setup code it passes (never logged: the script is logged with it hidden), and changes the server as the script goes on, on a fresh store: not set up; set up through the form with the code (no password or code typed is logged) and synced; after the shell script has put a record no device could have written on the server, the warning that records could not be read; after the shell script has changed the password from a device of its own, the request to enter it again; signed in again with the new password and synced; the password changed through the page's form; after the shell script has stopped the server, a failed round. Each state that needs a round is reached by pressing Sync now until it shows.
//
// Script `deck:package=<absolute path>:import=<absolute path>`: the deck import on the Collection page, on a scratch store with the collection `import=` names imported and its Turkish deck handed over, run by `scripts/selfdrive-deck.sh` on the scene `selfdrive_scene_deck_write` writes: the package's path typed in (the script never opens the file dialog); Preview, the plan with the cards the file lacks and the box to remove them; the box ticked, the plan previewed again with them removed; Import, the result; then an Anki import of the collection, which the core refuses over the deck import, the refusal with the button that replaces everything; that button, the Anki import in force again. Each import is written to the store, so run it on a scratch store.
//
// Script `browse`: the Browse screen, run by `scripts/selfdrive-browse.sh` on the scene `selfdrive_scene_browse_write` writes (the stage4 scene, its learned card with a picture on its back and the only card due, and 30 more cards in the Default deck, not handed over), imported, its Turkish deck handed over and the library's defaults in use. Start, which must put up the learned card, and answer it Good, so that it has Shuhari's history beside Anki's; back to Home; Browse cards, every card listed; a search typed; the learned card chosen, in full with its picture and history; Escape back to the listing, Escape in the search box clearing it, Escape back to Home; the window made phone-width, Browse cards again, the listing, the learned card in its place, and back. The review is written to the store, so run it on a scratch store.

// Script `home`: Home as the store has it, and nothing else: the script waits for Home, snapshots it, logs its level, why it is that level, the cards left unfinished and the lines pointing to its pages, snapshots each of its pages; then, on Settings, edits a setting and presses Back, the warning of unsaved changes, Keep editing, Back again, Discard, and checks that the settings in force are as they were; then Escape on Collection with the focus outside any field, back on main; and closes the window. Opening the app may still write to the store (a backup at close, say), so run it on a scratch copy all the same.
//
// The scene: the collection `selfdrive_scene_write` writes (`app/src-tauri/tests/selfdrive_scene.rs`), its Turkish deck handed over and a model loaded. Where the script needs the next question at once, after a guessed card, a card never shown must be on offer, since a failed card comes back only after its re-show gap and a lapse later still; the script checks that before it relies on it.

import type { AppModel } from "./app-model.svelte";
import type { Status, StatusSettings, SyncState } from "./generated/ipc";
import { HOME_PAGES, type HomePage, type HomePageOther, SETTINGS_FIELDS, syncAccountBusy } from "./home-model";
import type { CommandRun } from "./ipc";
import { type ReviewState, reviewStateLive } from "./review-screen";
import { settingsFormUnsaved } from "./settings-form";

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
/** How long the `fit` and `autofit` scripts wait for a fit of 40 seeds to land. */
const FIT_WAIT_MS = 20 * 60_000;
/** How long `learn=yes` waits for a learner or a confirmation to come back: longer than the longer confirmation delay. */
const LEARNER_WAIT_MS = 12 * 60_000;

/** The user the `sync` script signs in as, which `scripts/selfdrive-sync.sh` adds on its server. */
export const SELFDRIVE_SYNC_USER = "selfdrive";

/** The throwaway passwords of that user on a throwaway server on loopback, made from its port as the shell script makes them: the first, the one the shell script changes it to from a device of its own, and the one the page changes it to. */
export function selfdriveSyncPassword(port: number, which: "first" | "changed" | "page"): string {
  return `selfdrive-sync-password-${port}-${which}`;
}

/** The script as the log shows it: the setup code hidden. */
export function selfdriveScriptLogged(text: string): string {
  return text.replace(/(^|:)code=[^:]*/g, "$1code=(not logged)");
}

function log(line: string): void {
  console.log(`[selfdrive] ${line}`);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type SelfdriveScript = {
  readonly name: "stage4" | "indicator" | "efficiency" | "frame" | "fit" | "autofit" | "home" | "sync" | "deck" | "browse";
  readonly threshold: string | undefined;
  readonly handover: string | undefined;
  readonly hold: boolean;
  readonly learn: boolean;
  /** The collection to import, an absolute path; nothing is imported without it. */
  readonly import: string | undefined;
  /** The deck package the `deck` script imports, an absolute path. */
  readonly package: string | undefined;
  /** How many cards the `frame` script reviews at most. */
  readonly cards: number;
  /** The loopback port of the server the `sync` script sets sync up with. */
  readonly port: number | undefined;
  /** The setup code of the user the `sync` script sets the account up as. */
  readonly code: string | undefined;
};

const FRAME_CARDS_DEFAULT = 10;

export function selfdriveScriptParse(text: string): SelfdriveScript {
  const [name, ...options] = text.split(":");
  if (
    name !== "stage4" &&
    name !== "indicator" &&
    name !== "efficiency" &&
    name !== "frame" &&
    name !== "fit" &&
    name !== "autofit" &&
    name !== "home" &&
    name !== "sync" &&
    name !== "deck" &&
    name !== "browse"
  ) {
    throw new Error(`unknown self-drive script ${name}`);
  }
  const values = new Map<string, string>();
  for (const option of options) {
    const equals = option.indexOf("=");
    if (equals < 0) {
      throw new Error(`self-drive option ${option} is not name=value`);
    }
    const key = option.slice(0, equals);
    if (
      key !== "threshold" &&
      key !== "handover" &&
      key !== "hold" &&
      key !== "learn" &&
      key !== "import" &&
      key !== "cards" &&
      key !== "port" &&
      key !== "code" &&
      key !== "package"
    ) {
      throw new Error(`unknown self-drive option ${key}`);
    }
    values.set(key, option.slice(equals + 1));
  }
  const importPath = values.get("import");
  if (importPath !== undefined && !importPath.startsWith("/")) {
    throw new Error(`self-drive option import=${importPath}: give the collection's absolute path`);
  }
  const packagePath = values.get("package");
  if (packagePath !== undefined && !packagePath.startsWith("/")) {
    throw new Error(`self-drive option package=${packagePath}: give the package's absolute path`);
  }
  if (name === "deck" && (packagePath === undefined || importPath === undefined)) {
    throw new Error("the deck script needs package=<the deck package> and import=<the collection imported into the store>");
  }
  const cardsText = values.get("cards");
  const cards = cardsText === undefined ? FRAME_CARDS_DEFAULT : Number(cardsText);
  if (!Number.isInteger(cards) || cards < 1) {
    throw new Error(`self-drive option cards=${cardsText}: give a whole number of cards, at least 1`);
  }
  const portText = values.get("port");
  const port = portText === undefined ? undefined : Number(portText);
  if (port !== undefined && (!Number.isInteger(port) || port < 1 || port > 65_535)) {
    throw new Error(`self-drive option port=${portText}: give a port number`);
  }
  if (name === "sync" && port === undefined) {
    throw new Error("the sync script needs port=<the server's loopback port>");
  }
  const code = values.get("code");
  if (name === "sync" && (code === undefined || code === "")) {
    throw new Error("the sync script needs code=<the user's setup code>");
  }
  return {
    name,
    port,
    code,
    threshold: values.get("threshold"),
    handover: values.get("handover"),
    hold: values.get("hold") === "yes",
    learn: values.get("learn") === "yes",
    import: importPath,
    package: packagePath,
    cards,
  };
}

/** What the `frame` script saw of the card frame during one step. */
type FrameStep = {
  readonly name: string;
  /** Whether the step changes the document on show, so that frames may be put in. */
  readonly changes: boolean;
  inserted: number;
  mostAtOnce: number;
  samples: number;
  /** Samples in which no frame on show had loaded its document. */
  blank: number;
  /** Each distinct size of the frame's box, the header and the footer seen, as `box w×h, header h, footer h`. */
  readonly layouts: Set<string>;
  /** Times the layout changed between two samples with the same frame on show: the card on screen moved or was resized. */
  moves: number;
  /** The most frames hit testing found at the box's centre at once. */
  hitMost: number;
  /** Samples in which the frame painted last was not the one hit testing found on top: a frame out of reach covering the one on show. */
  coveredBy: number;
};

/** The `frame` script's sampler: watches every iframe put into the page (its load seen from outside, independent of the card frame's own bookkeeping) and samples the review screen at each animation frame. */
function frameWatchCreate() {
  const loaded = new WeakSet<HTMLIFrameElement>();
  let step: FrameStep | undefined;
  let running = true;
  let previous: { readonly frame: HTMLIFrameElement | undefined; readonly layout: string } | undefined;
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (node instanceof HTMLIFrameElement) {
          node.addEventListener("load", () => loaded.add(node), { once: true });
          if (step !== undefined) {
            step.inserted += 1;
          }
        }
      }
    }
  });
  observer.observe(document.body, { childList: true, subtree: true });
  const height = (selector: string) => document.querySelector(selector)?.getBoundingClientRect().height.toFixed(1) ?? "none";
  const sample = () => {
    if (!running) {
      return;
    }
    if (step !== undefined) {
      const host = document.querySelector("[data-card-host]");
      const frames = host === null ? [] : [...host.querySelectorAll("iframe")];
      step.samples += 1;
      step.mostAtOnce = Math.max(step.mostAtOnce, frames.length);
      // The frame on show is the topmost at the box's centre as the browser's own hit testing finds it, not as the card frame marks it; it must have loaded, and must not be one kept out of reach (an inert frame on top would be one still loading).
      const box = host?.getBoundingClientRect();
      const hit =
        box === undefined
          ? []
          : document.elementsFromPoint(box.left + box.width / 2, box.top + box.height / 2).filter((element) => element instanceof HTMLIFrameElement);
      step.hitMost = Math.max(step.hitMost, hit.length);
      const top = hit[0];
      const onShow = top !== undefined && loaded.has(top) && !top.inert ? top : undefined;
      if (onShow === undefined) {
        step.blank += 1;
      }
      // Hit testing passes over inert frames, so a frame still loading put on top by mistake would not be found above; the frames share one box and stack by z-index, then by order, so the one painted last is found that way too, and must be the one hit.
      // `auto` stacks at level 0.
      const level = (frame: HTMLIFrameElement) => Number.parseInt(getComputedStyle(frame).zIndex, 10) || 0;
      const paintedLast = frames.reduce<HTMLIFrameElement | undefined>(
        (last, frame) => (last === undefined || level(frame) >= level(last) ? frame : last),
        undefined,
      );
      if (paintedLast !== undefined && paintedLast !== top) {
        step.coveredBy += 1;
      }
      const layout = `box ${box === undefined ? "none" : `${box.width.toFixed(1)}×${box.height.toFixed(1)}`}, header ${height("main.review > header")}, footer ${height("main.review > footer")}`;
      step.layouts.add(layout);
      if (previous !== undefined && previous.frame === onShow && previous.layout !== layout) {
        step.moves += 1;
      }
      previous = { frame: onShow, layout };
    }
    requestAnimationFrame(sample);
  };
  requestAnimationFrame(sample);
  const steps: FrameStep[] = [];
  return {
    /** Starts sampling into a new step. */
    begin(name: string, changes: boolean): void {
      step = { name, changes, inserted: 0, mostAtOnce: 0, samples: 0, blank: 0, layouts: new Set(), moves: 0, hitMost: 0, coveredBy: 0 };
      steps.push(step);
    },
    stop(): readonly FrameStep[] {
      running = false;
      step = undefined;
      observer.disconnect();
      return steps;
    },
  };
}

/** What is wrong with a step of the `frame` script, if anything. */
function frameStepProblems(step: FrameStep): readonly string[] {
  const problems: string[] = [];
  if (step.samples === 0) {
    problems.push("no animation frame was sampled");
  }
  if (step.blank > 0) {
    problems.push(`${step.blank} of ${step.samples} samples had no loaded frame on show`);
  }
  if (step.coveredBy > 0) {
    problems.push(`in ${step.coveredBy} samples a frame out of reach was painted over the one on show`);
  }
  if (step.moves > 0) {
    problems.push(`the layout changed ${step.moves} times under the same frame on show`);
  }
  if (!step.changes && step.inserted > 0) {
    problems.push(`${step.inserted} frames were put in although the document did not change`);
  }
  if (step.changes && step.inserted > 1) {
    problems.push(`${step.inserted} frames were put in for one document`);
  }
  if (step.mostAtOnce > 2) {
    problems.push(`${step.mostAtOnce} frames were in the host at once`);
  }
  return problems;
}

/** Resolves after `count` animation frames. */
async function framesWait(count: number): Promise<void> {
  for (let i = 0; i < count; i += 1) {
    await new Promise((resolve) => requestAnimationFrame(resolve));
  }
}

/** How many animation frames each step of the `frame` script goes on sampling after what it waits for, to catch what follows it. */
const FRAME_SETTLE_FRAMES = 20;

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
    const browse = app.model.browse;
    if (app.model.screen === "browse" && browse !== undefined) {
      return `browse; query ${JSON.stringify(browse.query)}; listing ${browse.list.kind}; card ${browse.detail === undefined ? "none" : browse.detail.kind}`;
    }
    const at = review();
    if (app.model.screen === "home" || at === undefined) {
      return `home ${app.model.homePage}; outlook ${app.model.status?.outlook.kind ?? "none"}; notices ${app.model.notices.length}`;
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

  /** `fill` for a field whose value is not logged. */
  function fillQuiet(field: string, value: string): void {
    const input = element(`[data-field="${field}"]`);
    if (!(input instanceof HTMLInputElement)) {
      throw new Error(`${field} is not an input`);
    }
    log(`fill ${field} (not logged)`);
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

  /** Whether Home's page `page` is on screen. */
  const pageShown = (page: HomePage) => document.querySelector(`[data-home-page="${page}"]`) !== null;

  /** From Home's main page, opens one of its pages. */
  async function pageOpen(page: HomePageOther): Promise<void> {
    await click(`page:${page}`);
    await waitFor(`the ${page} page`, () => pageShown(page));
  }

  /** Back from one of Home's pages to main; fails on the warning of unsaved settings rather than waiting it out. */
  async function pageBack(): Promise<void> {
    await click("page-back");
    await waitFor("Home's main page", () => {
      if (app.model.settingsForm.leaveAsked) {
        throw new Error("Back from Settings warned of unsaved changes");
      }
      return pageShown("main");
    });
  }

  /** On Settings: Save, and wait until the status after it is read and the form says it saved; fails on what the form says and on a notice. A form with nothing unsaved (a value already in force, a script run again on its own scratch copy) is not saved, and is no failure. */
  async function settingsSaveClick(): Promise<void> {
    const status = app.model.status;
    if (status === undefined || !settingsFormUnsaved(app.model.settingsForm, status.settings)) {
      log("nothing unsaved: the setting was in force already");
      return;
    }
    const notices = app.model.notices.length;
    await click("settings-save");
    await waitFor("the settings saved", () => {
      const message = app.model.settingsForm.message;
      if (message !== undefined) {
        throw new Error(`the settings form says: ${message}`);
      }
      if (app.model.notices.length > notices) {
        throw new Error(`a notice came while saving: ${app.model.notices.at(-1)?.text}`);
      }
      return homeReady() && app.model.settingsForm.saved;
    });
  }

  /** The settings in force, every one and the events they come from, compared by name. */
  const settingsSame = (before: StatusSettings, after: StatusSettings) =>
    SETTINGS_FIELDS.every((field) => before[field.key] === after[field.key]) &&
    before.scheduler_event_id === after.scheduler_event_id &&
    before.indicator_event_id === after.indicator_event_id;

  /** The `home` script's checks of leaving a page: the warning on Settings, then Escape. */
  async function homeLeaveRun(): Promise<void> {
    const before = app.model.status?.settings;
    if (before === undefined) {
      throw new Error("Home has no status");
    }
    await pageOpen("settings");
    fill("amount-min-minutes", String(before.amount_min_minutes + 1));
    const warned = () => app.model.settingsForm.leaveAsked && document.querySelector("[data-settings-leave]") !== null;
    await click("page-back");
    await waitFor("the warning of unsaved changes", warned);
    await snap("settings-unsaved");
    await click("settings-keep");
    await waitFor("the warning gone, the page kept", () => !warned() && pageShown("settings"));
    await click("page-back");
    await waitFor("the warning again", warned);
    await click("settings-discard");
    await waitFor("Home's main page", () => pageShown("main"));
    await app.statusLoad();
    const after = app.model.status?.settings;
    if (after === undefined || !settingsSame(before, after)) {
      throw new Error(`discarding changed the settings in force: ${JSON.stringify(before)} then ${JSON.stringify(after)}`);
    }
    log("discarded: the settings in force are as they were");
    await pageOpen("collection");
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
    log('key "Escape" on the page, no field focused');
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await waitFor("Home's main page after Escape", () => pageShown("main"));
  }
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
  /** The level the review screen's header shows. */
  const compactLevel = () => document.querySelector("[data-indicator-compact]")?.getAttribute("data-indicator-compact") ?? "none";
  /** Which case of the rule Home says gave its level; `none` when it says nothing of it. */
  const reason = () => document.querySelector("[data-indicator-reason]")?.getAttribute("data-indicator-reason") ?? "none";
  const reasonText = () => document.querySelector("[data-indicator-reason]")?.textContent?.trim() ?? "(no reason)";
  /** How many cards Home, or the review screen's header, says are left unfinished; `none` when it says nothing of them. */
  const unfinished = () => document.querySelector("[data-indicator-unfinished]")?.getAttribute("data-indicator-unfinished") ?? "none";
  const unfinishedText = () => document.querySelector("[data-indicator-unfinished]")?.textContent?.trim() ?? "(no line of cards left unfinished)";

  /** A level Home can show for a reading below a good time: the three lowest when the efficiency is estimated, or the three as one when it is not. The scripts do not depend on whether a table happens to be in the index. */
  const BELOW_GOOD: readonly string[] = ["take-it-or-leave-it", "time-to-burn", "stop", "below-good"];
  const belowGood = { what: "below a good time", is: (shown: string) => BELOW_GOOD.includes(shown) };
  const exactly = (expected: string) => ({ what: expected, is: (shown: string) => shown === expected });

  /** From Home's main page, saves one setting on the Settings page, goes back, and waits for Home to show a level `expected` takes (a level's name, or a test on it). */
  async function settingSave(field: string, value: string, expected: string | { what: string; is: (shown: string) => boolean }): Promise<void> {
    const want = typeof expected === "string" ? exactly(expected) : expected;
    await pageOpen("settings");
    element(`[data-field="${field}"]`).scrollIntoView();
    fill(field, value);
    await settingsSaveClick();
    await pageBack();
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

  /** Where syncing stands, as Home shows it. */
  const syncText = () => document.querySelector("[data-sync]")?.textContent?.replace(/\s+/g, " ").trim() ?? "(no Sync block)";
  const syncIdle = () => {
    const sync = app.model.sync;
    return homeReady() && sync !== undefined && sync.round === undefined && !sync.pushing && !syncAccountBusy(sync);
  };

  /** Presses Sync now until a round has ended with `done` true of where syncing stands, for the shell script outside to change the server meanwhile. */
  async function syncUntil(what: string, done: (sync: SyncState) => boolean): Promise<void> {
    const start = deps.now();
    for (;;) {
      await waitFor("syncing to be idle", syncIdle);
      const sync = app.model.sync;
      if (sync !== undefined && done(sync)) {
        return;
      }
      if (deps.now() - start > WAIT_TIMEOUT_MS) {
        throw new Error(`timed out waiting for ${what}; Sync shows: ${syncText()}`);
      }
      await sleep(500);
      await click("sync-now");
      await waitFor("the round to start or end", () => app.model.sync?.round !== undefined || syncIdle());
    }
  }

  async function syncScriptRun(port: number, code: string): Promise<void> {
    await pageOpen("sync");
    await waitFor("the Sync page", () => homeReady() && app.model.sync !== undefined);
    element("[data-sync]").scrollIntoView();
    log(`sync: ${syncText()}`);
    if (app.model.sync?.config.kind !== "none") {
      throw new Error("the sync script needs a store with sync not set up");
    }
    await snap("sync-not-set-up");
    fill("sync-server-url", `http://127.0.0.1:${port}`);
    fill("sync-user", SELFDRIVE_SYNC_USER);
    fillQuiet("sync-password", selfdriveSyncPassword(port, "first"));
    fillQuiet("sync-setup-code", code);
    await click("sync-setup");
    await syncUntil("a finished round", (sync) => sync.last?.kind === "finished");
    if (app.model.sync?.account?.kind !== "joined" || app.model.sync.account.joined !== "set-up") {
      throw new Error(`setting up did not set the account up; Sync shows: ${syncText()}`);
    }
    log(`sync: ${syncText()}`);
    await snap("sync-synced");
    // The shell script now puts a record no device could have written on the server.
    await syncUntil("the warning of records that could not be read", (sync) => sync.warnings.some((warning) => warning.kind === "records-unreadable"));
    log(`sync: ${syncText()}`);
    await snap("sync-records-unreadable");
    // The shell script now changes the password from a device of its own.
    await syncUntil("the request to enter the password again", (sync) => sync.password_needed);
    log(`sync: ${syncText()}`);
    await snap("sync-password-needed");
    fillQuiet("sync-password", selfdriveSyncPassword(port, "changed"));
    await click("sync-password-again");
    await syncUntil("a finished round after signing in again", (sync) => !sync.password_needed && sync.last?.kind === "finished");
    log(`sync: ${syncText()}`);
    await snap("sync-signed-in-again");
    element(".sync-password-change summary").click();
    fillQuiet("sync-password-new", selfdriveSyncPassword(port, "page"));
    fillQuiet("sync-password-repeat", selfdriveSyncPassword(port, "page"));
    await click("sync-password-change");
    await syncUntil("the password changed and a round after", (sync) => sync.account?.kind === "password-changed" && sync.last?.kind === "finished");
    log(`sync: ${syncText()}`);
    await snap("sync-password-changed");
    // The shell script now stops the server.
    await syncUntil("a failed round", (sync) => sync.last?.kind === "failed");
    log(`sync: ${syncText()}`);
    await snap("sync-failed");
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
    // The due cards still on offer make it a good time while reviewing, which the header shows with the failed card left unfinished beside it.
    await waitFor(
      "the next question after the failed new card, the header at a good time with a card left unfinished",
      () => questionShown() && frameGeneration() > failed + 1 && compactLevel() === "good-time" && unfinished() !== "none",
    );
    log(`after the failure: ${describe()}; header ${compact()}`);
    await snap("review-after-failure");
    await click("back");
    // Home at its level, whatever it is, with the failed card left unfinished on the line under it.
    await waitFor("the home screen at a level with a card left unfinished", () => homeReady() && level() !== "none" && unfinished() !== "none");
    log(`home: ${level()}; ${unfinishedText()}`);
    element("[data-indicator-level]").scrollIntoView();
    await snap("home-unfinished");
  }

  /** The number of images a document refers to. */
  const imageCount = (html: string) => html.match(/<img\b/gi)?.length ?? 0;

  async function frameRun(cards: number): Promise<void> {
    await waitFor("the home screen", homeReady);
    // Watching from before the first frame is put in, so that its load is seen.
    const watch = frameWatchCreate();
    await click("start");
    await waitFor("a question on screen", questionShown);
    const nothing = () => idle() && review()?.kind === "nothing";
    /** Runs one step: `act`, then waits for `done` and a little longer, sampling all the while. */
    const step = async (name: string, changes: boolean, act: () => Promise<void> | void, done: () => boolean): Promise<void> => {
      watch.begin(name, changes);
      await act();
      await waitFor(name, done);
      await framesWait(FRAME_SETTLE_FRAMES);
    };
    let imageShot = false;
    // A step that fails still has its samples reported, before its error.
    let stepError: unknown;
    try {
      for (let index = 1; index <= cards; index += 1) {
        const at = review();
        if (at?.kind !== "question") {
          throw new Error(`expected a question, not ${at?.kind}`);
        }
        log(`card ${index}: ${at.card.card_id}, question with ${imageCount(at.frame.document)} images`);
        await step(
          `card ${index}: an unhandled key`,
          false,
          () => key("x"),
          () => true,
        );
        await step(`card ${index}: show answer`, true, () => key(" "), answerLoaded("show"));
        const answer = review();
        const images = answer?.kind === "answer" ? imageCount(answer.frame.document) : 0;
        log(`card ${index}: answer with ${images} images`);
        if (index === 1 || (images > 0 && !imageShot)) {
          imageShot ||= images > 0;
          await snap(`frame-answer-${index}`);
        }
        await step(`card ${index}: mark a guess`, false, () => key("g"), guessMarked);
        await step(
          `card ${index}: unmark it`,
          false,
          () => key("g"),
          () => idle() && !guessMarked(),
        );
        const graded = frameGeneration();
        await step(
          `card ${index}: Good`,
          true,
          () => key("3"),
          () => (questionShown() && frameGeneration() > graded) || nothing(),
        );
        if (nothing()) {
          log("nothing more is due");
          break;
        }
        if (index === 1) {
          await step("undo", true, () => key("u"), undoLoaded);
          await snap("frame-undo");
          await step(
            "undo: toggle the mark",
            false,
            () => key("g"),
            () => idle() && guessMarked(),
          );
          await snap("frame-undo-toggled");
          await step("undo: leave it", true, () => click("undo-leave"), questionShown);
        }
      }
    } catch (error) {
      stepError = error;
    }
    const steps = watch.stop();
    let failed = 0;
    for (const done of steps) {
      const problems = frameStepProblems(done);
      failed += problems.length > 0 ? 1 : 0;
      log(
        `frame ${done.name}: ${done.inserted} put in, at most ${done.mostAtOnce} at once (${done.hitMost} under the centre), ${done.blank}/${done.samples} samples blank, layout ${[...done.layouts].join(" / ")}${problems.length > 0 ? `; PROBLEM: ${problems.join("; ")}` : ""}`,
      );
    }
    if (stepError !== undefined) {
      throw stepError;
    }
    if (failed > 0) {
      throw new Error(`${failed} of ${steps.length} steps showed the frame blank, moved or rebuilt; see the lines above`);
    }
    log(`frame: all ${steps.length} steps kept a loaded frame on show, in place`);
    await click("back");
    await waitFor("the home screen again", homeReady);
  }

  const fitRun = () => app.model.status?.model_fit.run;
  const fitText = () => document.querySelector("[data-model-fit]")?.textContent?.trim() ?? "(no fit line)";
  const modelLines = () => document.querySelector("[data-model-fit-lines]")?.textContent?.trim() ?? "(no fit lines)";

  async function fitRunScript(): Promise<void> {
    await waitFor("the home screen", homeReady);
    const model = app.model.status?.model;
    if (model === undefined) {
      throw new Error("the fit script needs a store with a model in use; see the scene at the top of this file");
    }
    const before = model.event_id;
    await pageOpen("settings");
    log(`model ${before}; ${modelLines()}`);
    element('[data-action="model-fit"]').scrollIntoView();
    await click("model-fit");
    // A small history fits in less time than the window takes to read the status after the press: the fit may have ended by then.
    await waitFor("the fit running or ended", () => {
      const kind = fitRun()?.kind;
      return kind !== undefined && kind !== "idle";
    });
    if (fitRun()?.kind === "running") {
      await waitFor("the fit's seeds counted, or the fit ended", () => {
        const run = fitRun();
        return run?.kind !== "running" || run.seeds_total !== undefined;
      });
      log(`fitting: ${fitText()}`);
      element('[data-action="model-fit"]').scrollIntoView();
      await snap("fitting");
    } else {
      log("the fit ended before Home's first reading after the press");
    }
    await waitUntil("the fit to end", () => homeReady() && fitRun()?.kind !== "running", FIT_WAIT_MS);
    const run = fitRun();
    // The scene's model is the library's defaults, which a fit trained on its history beats by far.
    if (run?.kind !== "done" || run.outcome !== "adopted") {
      throw new Error(`the fit did not end adopted: ${JSON.stringify(run)}`);
    }
    if (app.model.status?.model?.event_id === before) {
      throw new Error("the fit ended adopted, but the model in use is the one before it");
    }
    log(`ended: ${fitText()}; model ${app.model.status?.model?.event_id}; ${modelLines()}`);
    element('[data-action="model-fit"]').scrollIntoView();
    await snap(`fit-${run.outcome}`);
  }

  async function autofitRun(): Promise<void> {
    await waitFor("the home screen", homeReady);
    await pageOpen("settings");
    if (app.model.status?.model === undefined) {
      log(`no model: ${document.querySelector('[data-model="none"]')?.textContent?.trim() ?? "(no line)"}; ${fitText()}`);
      element('[data-model="none"]').scrollIntoView();
      await snap("no-model-fitting");
    } else {
      // A small history fits in less time than the window takes to read the status first: the fit has landed, or is landing, already. That it was this run's own, by itself, is checked below: the script presses nothing.
      log("the first fit landed before Home's first reading");
    }
    await waitUntil(
      "the first fit to land",
      () => {
        const run = fitRun();
        // A failed first fit is not tried again by itself: no point waiting for it.
        if (run?.kind === "failed") {
          throw new Error(`the first fit failed: ${run.message}`);
        }
        return homeReady() && app.model.status?.model !== undefined && run?.kind !== "running";
      },
      FIT_WAIT_MS,
    );
    const run = fitRun();
    if (run?.kind !== "done" || run.outcome !== "adopted") {
      throw new Error(`the first fit did not end adopted: ${JSON.stringify(run)}`);
    }
    const landed = (): Status | undefined => app.model.status;
    log(`landed: ${fitText()}; model ${landed()?.model?.event_id}; ${modelLines()}; outlook ${landed()?.outlook.kind}`);
    element("[data-model]").scrollIntoView();
    await snap("first-fit-landed");
  }

  /** The `deck` script: a package previewed, with and without the cards it lacks, imported; then the Anki import refused over it, and everything replaced. */
  async function deckRun(packagePath: string, collectionPath: string): Promise<void> {
    const section = () => app.model.deckImport;
    const planShown = (removing: boolean) => () =>
      homeReady() &&
      section().state.kind === "previewed" &&
      document.querySelector(`[data-deck-plan][data-deck-plan="changes"]`) !== null &&
      section().fields.removeMissing === removing;
    const planText = () => document.querySelector("[data-deck-plan]")?.textContent?.replace(/\s+/g, " ").trim() ?? "(no plan)";
    await pageOpen("collection");
    element('[data-field="deck-package-path"]').scrollIntoView();
    fill("deck-package-path", packagePath);
    await click("deck-preview");
    await waitFor("the deck file's plan", planShown(false));
    const missing = document.querySelector("[data-deck-plan-missing]")?.getAttribute("data-deck-plan-missing");
    if (missing === undefined || missing === null) {
      throw new Error(`the plan lists no card the file lacks: ${planText()}`);
    }
    log(`plan: ${planText()}`);
    element("[data-deck-import]").scrollIntoView();
    await snap("deck-preview");
    const box = element('[data-field="deck-remove-missing"]');
    log("click deck-remove-missing");
    box.click();
    await waitFor("the plan previewed again with the cards removed", planShown(true));
    log(`plan: ${planText()}; import button ${JSON.stringify(element('[data-action="deck-import"]').textContent?.trim())}`);
    element("[data-deck-import]").scrollIntoView();
    await snap("deck-preview-removing");
    await click("deck-import");
    await waitFor(
      "the deck import's result",
      () => homeReady() && section().state.kind === "done" && app.model.status?.import_latest?.deck_import !== undefined,
    );
    log(`result: ${document.querySelector("[data-deck-import-done]")?.textContent?.trim() ?? "(none)"}`);
    element('[data-field="deck-package-path"]').scrollIntoView();
    await snap("deck-imported");
    (element("[data-import-summary]").closest("section") ?? element("[data-import-summary]")).scrollIntoView();
    await snap("deck-import-summary");
    element('[data-field="collection-path"]').scrollIntoView();
    fill("collection-path", collectionPath);
    await click("import");
    await waitFor("the Anki import's refusal", () => homeReady() && document.querySelector("[data-anki-refusal]") !== null);
    log(`refused: ${document.querySelector("[data-anki-refusal]")?.textContent?.replace(/\s+/g, " ").trim()}`);
    element("[data-anki-refusal]").scrollIntoView();
    await snap("anki-refusal");
    await click("anki-replace-everything");
    await waitFor(
      "the Anki import in force again",
      () => homeReady() && app.model.status?.import_latest !== undefined && app.model.status.import_latest.deck_import === undefined,
    );
    (element("[data-import-summary]").closest("section") ?? element("[data-import-summary]")).scrollIntoView();
    await snap("anki-replaced");
  }

  /** The `browse` script (see the top of this file). */
  async function browseRun(): Promise<void> {
    const learned = "anki:1710000000001";
    const browse = () => app.model.browse;
    const listed = (query: string) => () => {
      const list = browse()?.list;
      return app.model.screen === "browse" && list?.kind === "ready" && list.query === query;
    };
    const cardShown = (cardId: string) => () => {
      const detail = browse()?.detail;
      return detail?.kind === "ready" && detail.card.card_id === cardId && document.querySelectorAll("[data-browse-card] iframe").length === 2;
    };
    const countText = () => document.querySelector("[data-browse-count]")?.textContent?.trim() ?? "(no count)";
    const rows = () => document.querySelectorAll("[data-browse-row]").length;
    /** Fails unless Back and the whole search box are on screen with the listing scrolled to its end: they stay above the listing, which scrolls on its own. */
    const headerKept = async (where: string) => {
      const scroller = element("[data-browse-rows]");
      scroller.scrollTop = scroller.scrollHeight;
      await sleep(100);
      if (scroller.scrollTop === 0) {
        throw new Error(`${where}: the listing does not scroll on its own (${scroller.scrollHeight} px in ${scroller.clientHeight} px)`);
      }
      for (const selector of ["[data-browse-query]", '[data-action="browse-back"]']) {
        const box = element(selector).getBoundingClientRect();
        if (box.top < 0 || box.left < 0 || box.right > document.documentElement.clientWidth || box.bottom > window.innerHeight) {
          throw new Error(
            `${where}: ${selector} is not wholly on screen with the listing scrolled (${JSON.stringify(box)}, window ${document.documentElement.clientWidth} px wide)`,
          );
        }
      }
      log(`${where}: Back and the search box on screen with the listing scrolled ${scroller.scrollTop} px`);
      scroller.scrollTop = 0;
      await sleep(100);
    };
    await click("start");
    await waitFor("a question on screen", questionShown);
    if (cardId() !== learned) {
      throw new Error(`the first card up is ${cardId()}, not the learned card ${learned}`);
    }
    key(" ");
    await waitFor("the answer on screen", answerLoaded("show"));
    key("3");
    await waitFor("the review written", () => idle() && review()?.kind !== "answer");
    await click("back");
    await waitFor("the home screen", homeReady);
    element('[data-action="browse"]').scrollIntoView();
    await click("browse");
    await waitFor("every card listed", listed(""));
    if (document.activeElement !== element("[data-browse-query]")) {
      throw new Error("the search box does not have the focus");
    }
    log(`listing: ${countText()}; ${rows()} rows`);
    await snap("browse-list");
    await headerKept("desktop");
    const query = element("[data-browse-query]");
    if (!(query instanceof HTMLInputElement)) {
      throw new Error("the search box is not an input");
    }
    log("type kitap");
    query.value = "kitap";
    query.dispatchEvent(new Event("input", { bubbles: true }));
    await waitFor("the search's listing", listed("kitap"));
    log(`search kitap: ${countText()}; ${rows()} rows`);
    await snap("browse-search");
    log(`choose ${learned}`);
    element(`[data-browse-row="${learned}"]`).click();
    await waitFor("the learned card in full", cardShown(learned));
    // Time for the frames to load the picture and paint.
    await sleep(1_500);
    log(
      `detail: state ${document.querySelector("[data-browse-state]")?.textContent?.trim()}; history ${document.querySelector("[data-browse-history]")?.getAttribute("data-browse-history")} entries`,
    );
    await snap("browse-detail");
    key("Escape");
    await waitFor("the listing without a card", () => browse()?.detail === undefined && listed("kitap")());
    log('key "Escape" in the search box');
    query.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await waitFor("the search box cleared and every card listed", () => query.value === "" && listed("")());
    key("Escape");
    await waitFor("the home screen", homeReady);
    log("window 400 x 800");
    await deps.run("selfdrive_window_size", { width: 400, height: 800 });
    await waitFor("the window at phone width", () => window.innerWidth <= 420);
    await click("browse");
    await waitFor("every card listed", listed(""));
    await snap("browse-phone-list");
    await headerKept("phone");
    element(`[data-browse-row="${learned}"]`).click();
    await waitFor("the learned card in full", cardShown(learned));
    await sleep(1_500);
    if (document.querySelector("[data-browse-row]")?.checkVisibility() !== false) {
      throw new Error("at phone width the listing is still on screen beside the card");
    }
    await snap("browse-phone-detail");
    await click("browse-list");
    await waitFor("the listing without a card", () => browse()?.detail === undefined && listed("")());
    await click("browse-back");
    await waitFor("the home screen", homeReady);
  }

  // The app exits with a failure status when the script failed, so that whoever ran it can tell without reading the log.
  let failed = false;
  try {
    const script = selfdriveScriptParse(scriptText);
    log(`script ${selfdriveScriptLogged(scriptText)}`);
    await waitFor("the home screen", homeReady);
    await snap("home");
    if (script.name === "home") {
      log(`home: ${level()}; why (${reason()}): ${reasonText()}; left unfinished: ${unfinished() === "none" ? "none" : unfinishedText()}`);
      log(`pointers: ${[...document.querySelectorAll("[data-pointer]")].map((line) => line.getAttribute("data-pointer")).join(", ") || "none"}`);
      for (const page of HOME_PAGES) {
        await pageOpen(page);
        await snap(`home-${page}`);
        await pageBack();
      }
      await homeLeaveRun();
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "deck" && script.package !== undefined && script.import !== undefined) {
      await deckRun(script.package, script.import);
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "browse") {
      await browseRun();
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "frame") {
      await frameRun(script.cards);
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "efficiency") {
      await efficiencyRun();
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "fit" || script.name === "autofit") {
      await (script.name === "fit" ? fitRunScript() : autofitRun());
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "sync" && script.port !== undefined && script.code !== undefined) {
      await syncScriptRun(script.port, script.code);
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }
    if (script.name === "indicator") {
      await indicatorRun();
      log(`done; closing the window with ${describe()}`);
      await deps.run("selfdrive_close", { failed: false });
      return;
    }

    if (script.import !== undefined) {
      await pageOpen("collection");
      fill("collection-path", script.import);
      await click("import");
      await waitFor("the import to start", () => app.model.importing);
      await waitFor("the import to finish", homeReady);
      await snap("imported");
      await pageBack();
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
    if (app.model.review?.actions.some((action) => action.kind === "new-next") === true) {
      key("n");
      await waitFor("New card next on", () => {
        const at = review();
        return idle() && at?.kind === "question" && at.after === "new";
      });
      log(`new card next: buttons ${buttonTexts()}`);
      await snap("new-card-next");
      const toggled = frameGeneration();
      key(" ");
      await waitFor("the answer on screen", answerLoaded("show"));
      key("3");
      // The answer's frame comes after the question's, and the next question's after that: a card up already new is not taken for the one asked for.
      await waitFor("the screen after the grade", () => (questionShown() && frameGeneration() > toggled + 1) || (idle() && review()?.kind === "nothing"));
      const at = review();
      if (at?.kind === "nothing") {
        if (at.newAvailable > 0) {
          throw new Error(`a new card was asked for after the grade and ${at.newAvailable} are on offer, but none came`);
        }
        log("no new card was on offer after the grade, so the New to me button is not shown");
      } else if (at?.kind !== "question" || at.card.pick !== "new") {
        throw new Error(`New card next was on, but after the grade came ${describe()}`);
      } else {
        log(`new card: buttons ${buttonTexts()}`);
        await snap("new-card");
      }
    } else {
      log("no other new card is offered here, so the New to me button is not shown");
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
    await pageOpen("settings");
    await snap("settings-form");

    if (script.threshold !== undefined) {
      fill("recall-threshold", script.threshold);
      await settingsSaveClick();
      await waitFor("the settings to be saved", () => homeReady() && String(app.model.status?.settings.recall_threshold) === script.threshold);
      await snap("settings");
    }
    await pageBack();
    if (script.handover !== undefined) {
      await pageOpen("collection");
      await click(`handover:${script.handover}`);
      await waitFor("the confirmation", () => document.querySelector("[data-confirm]") !== null);
      await snap("handover-confirm");
      await click("handover-confirm");
      await waitFor(
        "the handover",
        () => homeReady() && app.model.status?.decks.some((deck) => String(deck.deck_id) === script.handover && deck.handed_over_ms !== undefined) === true,
      );
      await snap("handed-over");
      await pageBack();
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
    failed = true;
    console.error(`[selfdrive] failed: ${error instanceof Error ? error.message : String(error)}`);
    await snap("failure").catch((snapError) => console.error("[selfdrive] the failure snapshot failed too", snapError));
  }
  await deps.run("selfdrive_close", { failed });
}
