// The app's state for the views: which screen is up, the home screen's data, the review and Browse screens' controllers, and the notices shown to the user. Glue between the commands and the views; the logic worth testing lives in `review-screen.ts`, `browse.ts`, `home-model.ts`, `deck-import.ts` and `ipc.ts`.

import { type BrowseController, type BrowseView, browseControllerCreate } from "./browse";
import { DECK_IMPORT_INITIAL, type DeckImportFields, type DeckImportSection, deckImportRunRequest } from "./deck-import";
import type {
  AppInfo,
  DeckHandoverRequest,
  ImportReplaceShown,
  ImportRun,
  Status,
  SyncPasswordChangeRequest,
  SyncSetupRequest,
  SyncState,
} from "./generated/ipc";
import {
  type AnkiImportRefusal,
  ankiRefusalCurrent,
  HOME_SYNC_POLL_MS,
  type HomePage,
  type HomePageOther,
  homeBuildWakeAtMs,
  homeFitWakeAtMs,
  homeWakeAtMs,
  latestOnly,
  type SettingsKey,
  settingsParse,
  syncRunning,
} from "./home-model";
import { type CommandRun, ErrorCommand, errorText } from "./ipc";
import { type ReviewController, type ReviewView, reviewControllerCreate, reviewDrawn, timerDue } from "./review-screen";
import {
  SETTINGS_FORM_INITIAL,
  SETTINGS_UNCHANGED_TEXT,
  type SettingsForm,
  settingsFormEdit,
  settingsFormInForce,
  settingsFormSaved,
  settingsFormTexts,
  settingsFormUnsaved,
} from "./settings-form";
import type { SoundPlayer } from "./sound-player";

export type Notice = { readonly id: number; readonly level: "error" | "warning"; readonly text: string };

export type AppDeps = {
  run: CommandRun;
  /** The sound player, reporting its failures through `onError`. */
  soundsCreate(onError: (error: unknown) => void): SoundPlayer;
  now(): number;
  timerSet(delayMs: number, fire: () => void): () => void;
  /** Whether the window is away (unfocused or hidden) now. */
  away(): boolean;
  /** A DOM event's `timeStamp` as Unix ms. */
  eventTime(timeStamp: number): number;
  /** The platform's back key, where it has one (Android): calls `onBack` at each press until the function returned is called, the key doing nothing else meanwhile. */
  backButtonListen?(onBack: () => void): () => void;
};

type AppModelState = {
  info?: AppInfo;
  /** Why the app cannot go on (it could not start, or a bug left its state untrustworthy); nothing else is shown then. */
  fatal?: string;
  screen: "home" | "review" | "browse";
  /** Which of Home's pages is up while `screen` is Home. The pages share Home's status, its refreshing and its following of sync; the app always starts on main. */
  homePage: HomePage;
  /** The Settings page's form: the user's edits and where saving them stands. */
  settingsForm: SettingsForm;
  status?: Status;
  statusLoading: boolean;
  /** Where syncing stands: read apart from the status, which can fail while sync works. */
  sync?: SyncState;
  importing: boolean;
  /** A home-screen command is running; its buttons are disabled meanwhile, so a double click sends it once. */
  homeBusy: boolean;
  importLast?: ImportRun;
  /** The last Anki import, refused because the import in force is a deck import; Home then offers to replace everything. */
  ankiRefusal?: AnkiImportRefusal;
  /** What the user typed into the Anki import's field; undefined while they have typed nothing, when the field follows the store (`importPathShown`). Kept in the model, as the deck import's path is, so that it outlasts Collection's page and main can tell whether the question of replacing everything shows there. */
  ankiImportPath?: string;
  /** The "Import a deck file" section: its fields and where it stands. */
  deckImport: DeckImportSection;
  notices: Notice[];
  review?: ReviewView;
  browse?: BrowseView;
  /** The time the views render times against, updated each minute (so "today" stays right past midnight). */
  nowMs: number;
};

const MINUTE_MS = 60_000;

/** While Home is showing it reads the status again at least this often, so the indicator and what is on offer never go stale by more. */
const HOME_REFRESH_MS = 2 * MINUTE_MS;

/** How a reading of the status ended: in the model, failed (and shown), or overtaken by a later reading, whose answer is used instead. */
type StatusRead = "landed" | "failed" | "superseded";

export type AppModel = ReturnType<typeof appModelCreate>;

export function appModelCreate(deps: AppDeps) {
  const model = $state<AppModelState>({
    screen: "home",
    homePage: "main",
    settingsForm: SETTINGS_FORM_INITIAL,
    statusLoading: false,
    importing: false,
    homeBusy: false,
    deckImport: DECK_IMPORT_INITIAL,
    notices: [],
    nowMs: deps.now(),
  });
  let noticeNext = 1;
  let controller: ReviewController | undefined;
  let browseController: BrowseController | undefined;
  let outlookTimerCancel: (() => void) | undefined;
  let syncTimerCancel: (() => void) | undefined;
  /** The sync state's generation Home last acted on: a round that took events in or ended since makes Home read the status again. */
  let syncGenerationSeen: number | undefined;
  const syncLatest = latestOnly();
  /** Stops listening to the back key, while the review screen listens to it. */
  let backKeyStop: (() => void) | undefined;
  const statusLatest = latestOnly();
  /** The latest reading of the status, for a caller whose own was overtaken to wait for. */
  let statusLatestRead: Promise<StatusRead> = Promise.resolve("landed");
  const deckPreviewLatest = latestOnly();
  /** Set by the self-drive to stand for a window it cannot really unfocus; undefined otherwise. */
  let awaySimulated: boolean | undefined;
  const sounds = deps.soundsCreate((error) => errorShow(error));
  const away = () => awaySimulated ?? deps.away();

  function notice(level: Notice["level"], text: string): void {
    // Every notice also goes to the console, the app's log.
    if (level === "error") {
      console.error(`[shuhari] ${text}`);
    } else {
      console.warn(`[shuhari] ${text}`);
    }
    model.notices.push({ id: noticeNext, level, text });
    noticeNext += 1;
  }

  function errorShow(error: unknown): void {
    if (error instanceof ErrorCommand && error.report.code === "state-poisoned") {
      model.fatal = error.report.message;
    }
    notice("error", errorText(error));
  }

  function warningsShow(warnings: readonly string[]): void {
    for (const warning of warnings) {
      notice("warning", warning);
    }
  }

  function minuteTick(): void {
    model.nowMs = deps.now();
    deps.timerSet(MINUTE_MS - (model.nowMs % MINUTE_MS), minuteTick);
  }

  function outlookTimerClear(): void {
    outlookTimerCancel?.();
    outlookTimerCancel = undefined;
  }

  /** Refreshes the home screen's status and, while Home is showing, reads it again in `HOME_REFRESH_MS` or when the next card comes, whichever is sooner. Only the latest request's answer is used. */
  function statusLoad(): Promise<StatusRead> {
    const read = statusRead();
    statusLatestRead = read;
    return read;
  }

  async function statusRead(): Promise<StatusRead> {
    const ticket = statusLatest.begin();
    outlookTimerClear();
    model.statusLoading = true;
    try {
      const status = await deps.run("status", null);
      if (!statusLatest.isLatest(ticket)) {
        return "superseded";
      }
      const previous = model.status;
      model.status = status;
      if (previous !== undefined) {
        model.settingsForm = settingsFormInForce(model.settingsForm, previous.settings, status.settings);
      }
      // A refusal worked out against another import in force than now's (a deck import run, an import a sync brought) says what replacing would no longer do.
      if (model.ankiRefusal !== undefined && !ankiRefusalCurrent(model.ankiRefusal, status)) {
        model.ankiRefusal = undefined;
      }
      const outlook = status.outlook;
      const wakeAtMs = Math.min(
        homeWakeAtMs(outlook) ?? Number.POSITIVE_INFINITY,
        homeBuildWakeAtMs(status, deps.now()) ?? Number.POSITIVE_INFINITY,
        homeFitWakeAtMs(status, deps.now()) ?? Number.POSITIVE_INFINITY,
        deps.now() + HOME_REFRESH_MS,
      );
      if (model.screen === "home") {
        outlookTimerCancel = timerDue(deps, wakeAtMs, () => {
          outlookTimerCancel = undefined;
          if (model.screen === "home") {
            statusLoad().catch(errorShow);
          }
        });
      }
      return "landed";
    } catch (error) {
      errorShow(error);
      return statusLatest.isLatest(ticket) ? "failed" : "superseded";
    } finally {
      if (statusLatest.isLatest(ticket)) {
        model.statusLoading = false;
      }
    }
  }

  /** Reads the status and waits for a reading begun since to end: one overtaken is followed by the later reading, which is as fresh. Whether a reading landed. */
  async function statusLoadAfter(): Promise<boolean> {
    let read = await statusLoad();
    while (read === "superseded") {
      read = await statusLatestRead;
    }
    return read === "landed";
  }

  /** After a Home write, where syncing stands, so that the sending the write asked the app for, and its failure, show. */
  function syncReadAfterWrite(): Promise<void> {
    return syncRun("sync_state").catch(errorShow);
  }

  /** After a Home write: the status, then where syncing stands. */
  async function homeWritten(): Promise<void> {
    await statusLoad();
    await syncReadAfterWrite();
  }

  function syncTimerClear(): void {
    syncTimerCancel?.();
    syncTimerCancel = undefined;
  }

  /** Takes where syncing stands from any sync command's answer: while Home is showing, reads the status again when a round has taken events in or ended since, and follows a round or a sending under way. */
  function syncApply(state: SyncState): void {
    model.sync = state;
    const changed = syncGenerationSeen !== undefined && state.generation !== syncGenerationSeen;
    syncGenerationSeen = state.generation;
    syncTimerClear();
    if (model.screen !== "home") {
      return;
    }
    if (changed) {
      statusLoad().catch(errorShow);
    }
    if (syncRunning(state)) {
      syncTimerCancel = deps.timerSet(HOME_SYNC_POLL_MS, () => {
        syncTimerCancel = undefined;
        if (model.screen === "home") {
          syncRun("sync_state").catch(errorShow);
        }
      });
    }
  }

  /** Runs a sync command that takes no input; only the latest answer is used. */
  async function syncRun(name: "sync_state" | "sync_now" | "sync_push" | "sync_forget"): Promise<void> {
    const ticket = syncLatest.begin();
    const state = await deps.run(name, null);
    if (syncLatest.isLatest(ticket)) {
      syncApply(state);
    }
  }

  /** The back key on the review and Browse screens and on Home's pages does what their Back button does; Home's main page leaves the key to the platform. Called wherever the screen or Home's page changes. */
  function backKeyFollowScreen(): void {
    const listening = model.screen === "review" || model.screen === "browse" || (model.screen === "home" && model.homePage !== "main");
    if (listening && backKeyStop === undefined) {
      backKeyStop = deps.backButtonListen?.(backKeyPressed);
    } else if (!listening && backKeyStop !== undefined) {
      backKeyStop();
      backKeyStop = undefined;
    }
  }

  function backKeyPressed(): void {
    if (model.screen === "home") {
      homePageBack();
      return;
    }
    if (model.screen === "browse") {
      browseController?.back();
      return;
    }
    // A press while Back is disabled (a step running, a card loading) is dropped, as a tap on the disabled button would be.
    if (model.review === undefined || !reviewDrawn(model.review).backEnabled) {
      return;
    }
    controller?.act({ kind: "back" }, deps.now()).catch(errorShow);
  }

  function settingsUnsavedNow(): boolean {
    return model.status !== undefined && settingsFormUnsaved(model.settingsForm, model.status.settings);
  }

  /** Whether Settings is up with a command of its running (a save and the status read after it, or a fit's start): leaving is held back meanwhile, as a double click is dropped. */
  function settingsBusy(): boolean {
    return model.screen === "home" && model.homePage === "settings" && model.homeBusy;
  }

  /** Back to main from any page, leaving nothing of the settings form behind. */
  function homePageLeave(): void {
    model.homePage = "main";
    model.settingsForm = SETTINGS_FORM_INITIAL;
    backKeyFollowScreen();
  }

  /** Back from a page (its Back button, Escape, the back key): to main, unless Settings has unsaved changes, where the page stays and warns. */
  function homePageBack(): void {
    // An expected race: a second press landing after the page went. While Settings saves, a press is dropped as a double click is: the warning would offer to discard what is being saved.
    if (model.screen !== "home" || model.homePage === "main" || settingsBusy()) {
      return;
    }
    if (model.homePage === "settings" && settingsUnsavedNow()) {
      model.settingsForm = { ...model.settingsForm, leaveAsked: true };
      return;
    }
    homePageLeave();
  }

  /** Saves the settings form's edits, and drops them once the status read after the save has them in force. Whether nothing is left unsaved. */
  async function settingsSaveRun(): Promise<boolean> {
    const status = model.status;
    if (status === undefined) {
      console.error("[shuhari] the settings were saved with no status, which the form is never shown without");
      return false;
    }
    const parsed = settingsParse(settingsFormTexts(model.settingsForm, status.settings), status.settings);
    switch (parsed.kind) {
      case "invalid":
        model.settingsForm = { ...model.settingsForm, message: parsed.message, saved: false };
        return false;
      case "unchanged":
        model.settingsForm = { ...model.settingsForm, message: SETTINGS_UNCHANGED_TEXT, saved: false };
        return true;
      case "changed":
        break;
      default: {
        const unknown: never = parsed;
        throw new Error(`unknown settings parse ${JSON.stringify(unknown)}`);
      }
    }
    model.settingsForm = { ...model.settingsForm, message: undefined, saved: false };
    try {
      warningsShow((await deps.run("settings_set", parsed.request)).warnings);
    } catch (error) {
      // A refusal of the user's settings is said in the form, where the edits it refused still are.
      if (error instanceof ErrorCommand && error.report.kind === "user") {
        model.settingsForm = { ...model.settingsForm, message: errorText(error) };
      } else {
        errorShow(error);
      }
      return false;
    }
    // The edits go only once the settings they made are on screen: dropped on the save's answer, the fields would show the old values until the status came, or for good if it failed.
    if ((await statusLoadAfter()) && model.status !== undefined) {
      model.settingsForm = settingsFormSaved(model.settingsForm, model.status.settings);
    }
    await syncReadAfterWrite();
    return model.settingsForm.saved;
  }

  /** Runs a home-screen command with the home buttons disabled; a second press meanwhile is an expected double click and is dropped. */
  async function homeRun(work: () => Promise<void>): Promise<void> {
    if (model.homeBusy) {
      return;
    }
    model.homeBusy = true;
    try {
      await work();
    } finally {
      model.homeBusy = false;
    }
  }

  /** A deck import's preview or run failed: said in the section, as the core words it; a failure that is not the user's to act on is also a notice. */
  function deckImportRefused(error: unknown): void {
    if (!(error instanceof ErrorCommand && error.report.kind === "user")) {
      errorShow(error);
    }
    model.deckImport = { fields: model.deckImport.fields, state: { kind: "refused", message: errorText(error) } };
  }

  function deckImportFieldsSet(fields: DeckImportFields): void {
    model.deckImport = { fields, state: model.deckImport.state };
  }

  /** Another file starts with its cards kept: the box is ticked for one file's plan, never carried to the next. */
  function deckImportPathSet(path: string): void {
    if (path !== model.deckImport.fields.path) {
      deckImportFieldsSet({ path, removeMissing: false });
    }
  }

  async function importRunWith(collectionPath: string, replace: ImportReplaceShown | undefined): Promise<void> {
    model.importing = true;
    model.ankiRefusal = undefined;
    try {
      const outcome = await deps.run("import_run", replace === undefined ? { collection_path: collectionPath } : { collection_path: collectionPath, replace });
      switch (outcome.kind) {
        case "imported":
          model.importLast = outcome.run;
          warningsShow(outcome.run.warnings);
          break;
        case "over-deck-import":
          model.ankiRefusal = { path: collectionPath, message: outcome.message, importEventId: outcome.import_event_id, cardsDropped: outcome.cards_dropped };
          return;
        default: {
          const unknown: never = outcome;
          throw new Error(`unknown import outcome ${JSON.stringify(unknown)}`);
        }
      }
    } catch (error) {
      errorShow(error);
      return;
    } finally {
      model.importing = false;
    }
    await homeWritten();
  }

  /** Asks for a preview of the fields as they are; only the latest preview's answer is used. */
  async function deckImportPreview(): Promise<void> {
    const ticket = deckPreviewLatest.begin();
    const { fields } = model.deckImport;
    model.deckImport = { fields, state: { kind: "previewing", fields } };
    try {
      const preview = await deps.run("deck_import_preview", { package_path: fields.path, remove_missing: fields.removeMissing });
      if (deckPreviewLatest.isLatest(ticket)) {
        model.deckImport = { fields: model.deckImport.fields, state: { kind: "previewed", fields, preview } };
      }
    } catch (error) {
      if (deckPreviewLatest.isLatest(ticket)) {
        deckImportRefused(error);
      }
    }
  }

  async function writeThenRefresh(write: () => Promise<readonly string[]>): Promise<void> {
    try {
      warningsShow(await write());
    } catch (error) {
      errorShow(error);
      return;
    }
    await homeWritten();
  }

  return {
    model,

    async start(): Promise<void> {
      minuteTick();
      try {
        model.info = await deps.run("app_info", null);
      } catch (error) {
        model.fatal = errorText(error);
        console.error(`[shuhari] cannot start: ${model.fatal}`);
        return;
      }
      warningsShow(model.info.warnings);
      // The round at start-up is the app's own; Home only follows it.
      await Promise.all([statusLoad(), syncRun("sync_state").catch(errorShow)]);
    },

    statusLoad,

    /** Imports the Anki collection at `collectionPath`. Answered that the import in force is a deck import, the answer is held for Home to offer replacing everything (`importReplaceEverything`). */
    importRun(collectionPath: string): Promise<void> {
      return homeRun(() => importRunWith(collectionPath, undefined));
    },

    /** Imports the collection a refusal named, replacing everything as that refusal showed it; the core refuses if the import in force or the cards it would drop are no longer those. */
    importReplaceEverything(): Promise<void> {
      return homeRun(async () => {
        const refusal = model.ankiRefusal;
        if (refusal === undefined) {
          // An expected race: a click landing after the block went.
          return;
        }
        await importRunWith(refusal.path, { import_event_id: refusal.importEventId, cards_dropped: refusal.cardsDropped });
      });
    },

    /** Leaves the refused Anki import as it is. */
    ankiRefusalDismiss(): void {
      model.ankiRefusal = undefined;
    },

    deckImportPathSet,

    /** The user typed `path` into the Anki import's field. */
    ankiImportPathSet(path: string): void {
      model.ankiImportPath = path;
    },

    /** Ticks or unticks the box that removes the cards the file lacks, and previews again with it. */
    deckImportRemoveSet(removeMissing: boolean): Promise<void> {
      deckImportFieldsSet({ ...model.deckImport.fields, removeMissing });
      return deckImportPreview();
    },

    deckImportPreview,

    /** Picks the deck file in the system's file dialog, which then names it in the path field. */
    deckImportBrowse(): Promise<void> {
      return homeRun(async () => {
        try {
          const chosen = await deps.run("deck_package_choose", null);
          if (chosen.kind === "chosen") {
            deckImportPathSet(chosen.path);
          }
        } catch (error) {
          errorShow(error);
        }
      });
    },

    /** Imports what the preview on screen shows. */
    deckImportRun(): Promise<void> {
      return homeRun(async () => {
        const request = deckImportRunRequest(model.deckImport);
        const { state } = model.deckImport;
        if (request === undefined || state.kind !== "previewed") {
          // An expected race: a click landing after the fields changed, which disabled Import.
          return;
        }
        model.deckImport = { fields: model.deckImport.fields, state: { kind: "importing", plan: state.preview.plan } };
        try {
          const run = await deps.run("deck_import_run", request);
          // The box goes back off: a run's choice is never carried to the next preview.
          model.deckImport = { fields: { ...model.deckImport.fields, removeMissing: false }, state: { kind: "done", run } };
          if (run.kind === "imported") {
            model.ankiRefusal = undefined;
            warningsShow(run.warnings);
          }
        } catch (error) {
          deckImportRefused(error);
          return;
        }
        await homeWritten();
      });
    },

    deckHandover(request: DeckHandoverRequest): Promise<void> {
      return homeRun(() => writeThenRefresh(async () => (await deps.run("deck_handover", request)).warnings));
    },

    /** Starts fitting the model on the app's worker; Home follows it by reading the status. Nothing is written until the fit is stored, so there is no sending to read of. */
    modelFitStart(): Promise<void> {
      return homeRun(async () => {
        try {
          await deps.run("model_fit_start", null);
        } catch (error) {
          errorShow(error);
          return;
        }
        await statusLoad();
      });
    },

    /** Opens one of Home's pages, from main only; opening Sync reads where syncing stands. */
    homePageOpen(page: HomePageOther): void {
      if (model.screen !== "home" || model.homePage !== "main") {
        // An expected race: a press landing after another page or screen came up.
        return;
      }
      model.homePage = page;
      backKeyFollowScreen();
      if (page === "sync") {
        syncRun("sync_state").catch(errorShow);
      }
    },

    homePageBack,

    /** The user typed `text` into the settings form's `key` field. */
    settingsEdit(key: SettingsKey, text: string): void {
      if (model.status === undefined) {
        console.error("[shuhari] a setting was edited with no status, which the form is never shown without");
        return;
      }
      model.settingsForm = settingsFormEdit(model.settingsForm, key, text, model.status.settings);
    },

    /** Saves what the settings form changes, staying on the page. */
    settingsSave(): Promise<void> {
      return homeRun(async () => {
        await settingsSaveRun();
      });
    },

    /** Saves what the settings form changes and goes back to main once it is saved and in force on screen; a refusal stays, in the form. */
    settingsSaveLeave(): Promise<void> {
      return homeRun(async () => {
        // The page cannot have been left meanwhile: leaving is held back while it saves (`settingsBusy`).
        if (await settingsSaveRun()) {
          homePageLeave();
        }
      });
    },

    /** Goes back to main from Settings, dropping the edits unsaved. */
    settingsDiscard(): void {
      // While it saves, a press is dropped, as Back is.
      if (model.screen === "home" && model.homePage === "settings" && !settingsBusy()) {
        homePageLeave();
      }
    },

    /** Stays on Settings with the edits, the warning gone. */
    settingsLeaveCancel(): void {
      model.settingsForm = { ...model.settingsForm, leaveAsked: false };
    },

    /** Opens the review screen, from Home's main page only; with `newCard`, on a new card rather than the scheduler's pick. */
    reviewStart(newCard: boolean): Promise<void> {
      if (model.screen !== "home" || model.homePage !== "main") {
        // An expected race: a press landing after a page or screen came up.
        return Promise.resolve();
      }
      return homeRun(async () => {
        outlookTimerClear();
        syncTimerClear();
        const created = reviewControllerCreate({
          run: deps.run,
          sounds,
          now: deps.now,
          timerSet: deps.timerSet,
          away,
          eventTime: deps.eventTime,
          onChange: (view) => {
            model.review = view;
          },
          onError: errorShow,
          onWarnings: warningsShow,
          onLeave: () => {
            controller = undefined;
            model.review = undefined;
            model.screen = "home";
            backKeyFollowScreen();
            statusLoad().catch(errorShow);
            // Home shown again: a round, which takes in what other devices did and sends what this sitting did.
            syncRun("sync_now").catch(errorShow);
          },
        });
        controller = created;
        model.screen = "review";
        backKeyFollowScreen();
        await created.start({ newCard });
      });
    },

    /** Opens the Browse screen, from Home's main page only, and lists every card; a press while a home command runs is an expected double click and is dropped. */
    browseOpen(): Promise<void> {
      if (model.screen !== "home" || model.homePage !== "main" || model.homeBusy) {
        return Promise.resolve();
      }
      outlookTimerClear();
      syncTimerClear();
      const created = browseControllerCreate({
        run: deps.run,
        timerSet: deps.timerSet,
        onChange: (view) => {
          model.browse = view;
        },
        onLeave: () => {
          browseController = undefined;
          model.browse = undefined;
          model.screen = "home";
          backKeyFollowScreen();
          statusLoad().catch(errorShow);
          // Home shown again: a round, as after a sitting.
          syncRun("sync_now").catch(errorShow);
        },
        onError: (error) => {
          console.error(`[shuhari] ${errorText(error)}`);
        },
      });
      browseController = created;
      model.screen = "browse";
      backKeyFollowScreen();
      return created.start();
    },

    browseController(): BrowseController | undefined {
      return browseController;
    },

    reviewController(): ReviewController | undefined {
      return controller;
    },

    eventTime: deps.eventTime,

    /** The window became away or came back (from the view's focus, blur and visibility events). */
    focusChanged(windowAway: boolean, timeMs: number): void {
      const effective = awaySimulated ?? windowAway;
      controller?.focusChanged(effective, timeMs);
      // Back after a sleep or from another window: what Home shows may be stale although no timer has fired yet.
      if (!effective && model.screen === "home") {
        statusLoad().catch(errorShow);
      }
      model.nowMs = deps.now();
    },

    /** The page became hidden (the app went to the background, or the window was minimised) or visible again. Hidden, this store's events are sent at once, as Android may freeze the app soon after; visible again on Home, a round. */
    visibilityChanged(hidden: boolean): void {
      if (hidden) {
        syncRun("sync_push").catch(errorShow);
      } else if (model.screen === "home") {
        syncRun("sync_now").catch(errorShow);
      }
    },

    /** Joins the account with what the user typed (setting sync up, or the password entered again), which the app does on a thread of its own and Home follows; the password and the code go no further than the command. */
    syncSetup(request: SyncSetupRequest): Promise<void> {
      return homeRun(async () => {
        try {
          syncApply(await deps.run("sync_setup", request));
        } catch (error) {
          errorShow(error);
        }
      });
    },

    /** Gives the account a new password, as `syncSetup` does a join. */
    syncPasswordChange(request: SyncPasswordChangeRequest): Promise<void> {
      return homeRun(async () => {
        try {
          syncApply(await deps.run("sync_password_change", request));
        } catch (error) {
          errorShow(error);
        }
      });
    },

    syncForget(): Promise<void> {
      return homeRun(() => syncRun("sync_forget").catch(errorShow));
    },

    syncNow(): Promise<void> {
      return homeRun(() => syncRun("sync_now").catch(errorShow));
    },

    /** For the self-drive: stands for the window being away (true) or back (false), or hands back to the real window (undefined). */
    awaySimulate(simulated: boolean | undefined, timeMs: number): void {
      awaySimulated = simulated;
      controller?.focusChanged(away(), timeMs);
    },

    noticeDismiss(id: number): void {
      model.notices = model.notices.filter((entry) => entry.id !== id);
    },

    noticesClear(): void {
      model.notices = [];
    },

    /** The window is closing: takes down a card left up, with its focus lapses. */
    async close(): Promise<void> {
      outlookTimerClear();
      syncTimerClear();
      browseController?.destroy();
      await controller?.close();
    },
  };
}
