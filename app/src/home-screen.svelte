<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import {
  DECK_IMPORT_NOTHING_TEXT,
  deckImportButtonText,
  deckImportCountsText,
  deckImportDeckText,
  deckImportDetailLines,
  deckImportDoneText,
  deckImportMissingCount,
  deckImportMissingText,
  deckImportPhase,
  deckImportPhaseText,
  deckImportPreviewOffered,
  deckImportPreviewShown,
  deckImportRemoveLabel,
  deckImportRunRequest,
  deckImportSummaryText,
  importSummaryMediaText,
} from "./deck-import";
import {
  ANKI_REPLACE_LINES,
  ankiReplaceButtonText,
  ankiReplaceHeading,
  ankiReplaceOffered,
  cardsText,
  homeIntakeText,
  homeNewCardOffered,
  homeNotices,
  INDICATOR_NOTE,
  importPathInitial,
  indicatorEfficiencyLines,
  indicatorEstimating,
  indicatorHeadline,
  indicatorLines,
  indicatorReasonText,
  indicatorUnfinishedText,
  lossAgainstText,
  modelChoiceText,
  modelComparisonText,
  modelFingerprintLines,
  modelFitLines,
  modelFitOffered,
  modelFitRunText,
  modelNoneText,
  modelSourceText,
  SETTINGS_FIELDS,
  type SettingsGroup,
  type SettingsKey,
  settingsParse,
  settingsTexts,
  shellQuote,
  syncAccountBusy,
  syncAccountText,
  syncLastText,
  syncOffText,
  syncPasswordAgainTake,
  syncPasswordChangeTake,
  syncPasswordNeededText,
  syncSetUpText,
  syncSetupTake,
  syncWarningLines,
  timeLocalText,
} from "./home-model";

let { app }: { app: AppModel } = $props();
const model = $derived(app.model);
const status = $derived(model.status);
const info = $derived(model.info);
const nowMs = $derived(model.nowMs);
const busy = $derived(model.homeBusy);
const dataDirQuoted = $derived(info === undefined ? "<data dir>" : shellQuote(info.data_dir));

let collectionPath = $state("");
let collectionPathTouched = false;
let texts = $state<Record<SettingsKey, string> | undefined>(undefined);
let settingsShownFor: string | undefined;
let settingsMessage = $state<string | undefined>(undefined);
let confirmingDeck = $state<number | undefined>(undefined);
// The sync forms' fields are the forms' alone: no password or code enters the app's model, which the self-drive describes and logs.
let syncServerUrl = $state("");
let syncUser = $state("");
let syncPassword = $state("");
let syncSetupCode = $state("");
let syncPasswordNew = $state("");
let syncPasswordRepeat = $state("");
let syncPasswordMessage = $state<string | undefined>(undefined);
const sync = $derived(model.sync);
const syncFormsDisabled = $derived(busy || (sync !== undefined && syncAccountBusy(sync)));

// The fields follow the store until the user edits them.
$effect(() => {
  const initial = importPathInitial(status, info);
  if (!collectionPathTouched) {
    collectionPath = initial;
  }
});
$effect(() => {
  if (status === undefined) {
    return;
  }
  const key = JSON.stringify(status.settings);
  if (key !== settingsShownFor) {
    settingsShownFor = key;
    texts = { ...settingsTexts(status.settings) };
  }
});

const notices = $derived(status === undefined ? [] : homeNotices(status));
// There is no way yet to get a file to the Android app.
const deckImportOffered = !__EZBER_ANDROID__;
const deckImport = $derived(model.deckImport);
const deckPhase = $derived(deckImportPhase(deckImport));
const deckPreview = $derived(deckImportPreviewShown(deckImport));
const deckPhaseText = $derived(deckImportPhaseText(deckPhase));
const deckRunnable = $derived(deckImportRunRequest(deckImport) !== undefined);
const ankiRefusal = $derived(ankiReplaceOffered(model.ankiRefusal, collectionPath, status));
const fitRunText = $derived(status === undefined ? undefined : modelFitRunText(status.model_fit, nowMs));

const SETTINGS_GROUPS: readonly { readonly group: SettingsGroup; readonly heading: string | undefined; readonly note: string | undefined }[] = [
  { group: "scheduler", heading: undefined, note: undefined },
  {
    group: "indicator",
    heading: "When to work",
    note: "The usefulness indicator's minimum, maximum and urgent cut-off; the target daily work also bounds how many new cards come by themselves.",
  },
  {
    group: "efficiency",
    heading: "Efficiency cut-offs (the model's estimate, relative to a review at the threshold)",
    note: "Once the model's estimate is ready, they tell the three levels below a good time apart.",
  },
  {
    group: "model",
    heading: "Model",
    note: "The app refits by itself once the last fit attempt has not seen this many reviews, or imports changed this many rows of Anki's history; a refit that ends during a sitting is put in use when Home is next shown. At 0 it still makes a first fit while there is none, or only the library's defaults.",
  },
];

function settingsSave(): void {
  if (status === undefined || texts === undefined) {
    return;
  }
  const parsed = settingsParse(texts, status.settings);
  if (!parsed.ok) {
    settingsMessage = parsed.message;
    return;
  }
  settingsMessage = undefined;
  app.settingsSave(parsed.request).catch((error) => console.error(error));
}

function syncSetup(): void {
  const taken = syncSetupTake({ serverUrl: syncServerUrl, user: syncUser, password: syncPassword, setupCode: syncSetupCode });
  syncPassword = taken.fields.password;
  syncSetupCode = taken.fields.setupCode;
  run(app.syncSetup(taken.request));
}

function syncPasswordAgain(): void {
  // The form is shown only while sync is set up.
  const taken = sync === undefined ? undefined : syncPasswordAgainTake(sync, syncPassword, syncSetupCode);
  if (taken === undefined) {
    console.error("[ezber] the password was entered again with sync not set up");
    return;
  }
  syncPassword = taken.password;
  syncSetupCode = taken.setupCode;
  run(app.syncSetup(taken.request));
}

function syncPasswordChange(): void {
  const taken = syncPasswordChangeTake({ password: syncPasswordNew, repeat: syncPasswordRepeat });
  if (!taken.ok) {
    syncPasswordMessage = taken.message;
    return;
  }
  syncPasswordMessage = undefined;
  syncPasswordNew = taken.fields.password;
  syncPasswordRepeat = taken.fields.repeat;
  run(app.syncPasswordChange(taken.request));
}

function run(task: Promise<void>): void {
  task.catch((error) => console.error(error));
}

function count(value: number | undefined): string {
  return value === undefined ? "not recorded" : String(value);
}
</script>

<main class="home">
  <header>
    <h1>Ezber</h1>
    {#if info !== undefined}
      <span class="muted">{info.version}{info.debug ? " (development build)" : ""} · data in <code>{info.data_dir}</code></span>
    {/if}
  </header>

  <section>
    <h2>Review</h2>
    {#if status === undefined}
      <p class="muted">{model.statusLoading ? "Loading…" : "No status."}</p>
    {:else if status.outlook.kind === "unavailable"}
      <p data-outlook="unavailable">{status.outlook.error.message}</p>
    {:else}
      {@const outlook = status.outlook}
      {@const indicator = outlook.indicator}
      {@const intake = homeIntakeText(outlook, nowMs)}
      <p class="level" data-indicator-level={indicator.level}><strong>{indicatorHeadline(indicator)}</strong></p>
      <p class="reason" data-indicator-reason={indicator.reason.kind}>{indicatorReasonText(indicator.reason, nowMs)}</p>
      {#if indicator.unfinished !== undefined}
        <p class="unfinished" data-indicator-unfinished={indicator.unfinished.returns_cards + indicator.unfinished.first_day_cards}>{indicatorUnfinishedText(indicator)}</p>
      {/if}
      <p class="muted" data-indicator-as-of>As of {timeLocalText(indicator.now_ms, nowMs)}.</p>
      <ul class="numbers" data-indicator>
        {#each indicatorLines(indicator, nowMs) as line, index (index)}
          <li>{line}</li>
        {/each}
      </ul>
      <ul class="numbers" data-indicator-efficiency={indicatorEstimating(indicator.efficiency, status.efficiency_build) ? "estimating" : indicator.efficiency.kind}>
        {#each indicatorEfficiencyLines(indicator.efficiency, status.efficiency_build, indicator.amount_min_minutes) as line, index (index)}
          <li>{line}</li>
        {/each}
      </ul>
      {#if intake !== undefined}<p data-intake>{intake}</p>{/if}
      <p class="muted" data-outlook={outlook.kind}>{cardsText(outlook.eligible)} scheduled by Ezber.</p>
      {#if outlook.kind === "ready"}
        <button type="button" class="primary" data-action="start" disabled={busy} onclick={() => run(app.reviewStart(false))}>Start</button>
      {/if}
      {#if homeNewCardOffered(outlook)}
        <button type="button" data-action="new-card" disabled={busy} onclick={() => run(app.reviewStart(true))}>New card ({outlook.new_available} available)</button>
      {/if}
      <p class="muted" data-indicator-note>{INDICATOR_NOTE}</p>
    {/if}
    {#if status?.import_latest !== undefined}
      <p><button type="button" data-action="browse" disabled={busy} onclick={() => run(app.browseOpen())}>Browse cards</button></p>
    {/if}
    {#if notices.length > 0}
      <details class="notices">
        <summary>{notices.length} {notices.length === 1 ? "notice" : "notices"}</summary>
        <ul>
          {#each notices as line, index (index)}
            <li>{line}</li>
          {/each}
        </ul>
      </details>
    {/if}
  </section>

  <section data-sync={sync === undefined ? "unknown" : sync.config.kind}>
    <h2>Sync</h2>
    {#if sync !== undefined && sync.off !== undefined}<p data-sync-off={sync.off}>{syncOffText(sync)}</p>{/if}
    {#if sync === undefined}
      <p class="muted">Loading…</p>
    {:else if sync.config.kind === "none"}
      <form
        class="sync-setup"
        onsubmit={(event) => {
          event.preventDefault();
          syncSetup();
        }}
      >
        <label>Server <input data-field="sync-server-url" bind:value={syncServerUrl} placeholder="https://sync.example.org" autocomplete="url" autocapitalize="none" spellcheck="false" /></label>
        <label>User name <input data-field="sync-user" bind:value={syncUser} autocomplete="username" autocapitalize="none" spellcheck="false" /></label>
        <label>Password <input data-field="sync-password" type="password" bind:value={syncPassword} autocomplete="current-password" /></label>
        <label>Setup code (first device only) <input data-field="sync-setup-code" bind:value={syncSetupCode} autocomplete="one-time-code" autocapitalize="none" spellcheck="false" /></label>
        <button type="submit" data-action="sync-setup" disabled={syncFormsDisabled || syncServerUrl.trim() === "" || syncUser.trim() === "" || syncPassword === ""}>Set up sync</button>
      </form>
      {@const accountText = syncAccountText(sync)}
      {#if accountText !== undefined}<p data-sync-account={sync.account?.kind}>{accountText}</p>{/if}
      <p class="muted">Every device of yours syncs with the same server, user name and password. The first sets the account up with the setup code the server's operator gives, and chooses the password; this device's history and the server's are merged.</p>
    {:else}
      <p data-sync-config>{syncSetUpText(sync)}</p>
      {@const neededText = syncPasswordNeededText(sync)}
      {#if neededText !== undefined}
        <p data-sync-password-needed>{neededText}</p>
        <form
          class="sync-setup"
          onsubmit={(event) => {
            event.preventDefault();
            syncPasswordAgain();
          }}
        >
          <label>Password <input data-field="sync-password" type="password" bind:value={syncPassword} autocomplete="current-password" /></label>
          <label>Setup code (only if the account was reset) <input data-field="sync-setup-code" bind:value={syncSetupCode} autocomplete="one-time-code" autocapitalize="none" spellcheck="false" /></label>
          <button type="submit" data-action="sync-password-again" disabled={syncFormsDisabled || syncPassword === ""}>Sign in</button>
        </form>
      {/if}
      {@const accountText = syncAccountText(sync)}
      {#if accountText !== undefined}<p data-sync-account={sync.account?.kind}>{accountText}</p>{/if}
      {@const lastText = syncLastText(sync, nowMs)}
      {#if lastText !== undefined}<p data-sync-last={sync.round ?? sync.last?.kind ?? "none"}>{lastText}</p>{/if}
      {@const warnings = syncWarningLines(sync, nowMs)}
      {#if warnings.length > 0}
        <ul class="numbers" data-sync-warnings={warnings.length}>
          {#each warnings as line, index (index)}
            <li>{line}</li>
          {/each}
        </ul>
      {/if}
      <button type="button" data-action="sync-now" disabled={busy || sync.round !== undefined || sync.password_needed} onclick={() => run(app.syncNow())}>Sync now</button>
      <button type="button" data-action="sync-forget" disabled={syncFormsDisabled} onclick={() => run(app.syncForget())}>Forget this server</button>
      {#if sync.config.kind === "set-up" && !sync.password_needed}
        <details class="sync-password-change">
          <summary>Change the password</summary>
          <form
            class="sync-setup"
            onsubmit={(event) => {
              event.preventDefault();
              syncPasswordChange();
            }}
          >
            <label>New password <input data-field="sync-password-new" type="password" bind:value={syncPasswordNew} autocomplete="new-password" /></label>
            <label>Again <input data-field="sync-password-repeat" type="password" bind:value={syncPasswordRepeat} autocomplete="new-password" /></label>
            <button type="submit" data-action="sync-password-change" disabled={syncFormsDisabled || syncPasswordNew === "" || syncPasswordRepeat === ""}>Change the password</button>
          </form>
          {#if syncPasswordMessage !== undefined}<p class="invalid">{syncPasswordMessage}</p>{/if}
        </details>
      {/if}
    {/if}
  </section>

  {#if status?.import_latest !== undefined}
    {@const last = status.import_latest}
    <section>
      <h2>Last import</h2>
      <table class="summary" data-import-summary={last.deck_import === undefined ? "anki" : "deck"}>
        <tbody>
          <tr><th>When</th><td>{timeLocalText(last.time_ms, nowMs)}{model.importLast?.summary.event_id === last.event_id ? ` (${model.importLast.snapshot === "existing" ? "collection unchanged since an earlier import" : "new snapshot stored"})` : ""}</td></tr>
          {#if last.deck_import !== undefined}
            <tr><th>Deck file</th><td>{last.deck_import.package_file_name} (<code>{last.source_path}</code>)</td></tr>
            <tr><th>What it changed</th><td>{deckImportSummaryText(last.deck_import)}{last.deck_import.remove_missing ? "; cards the file lacked were removed" : ""}</td></tr>
            <tr><th>Cards in the collection now</th><td>{last.rows_cards} ({last.rows_notes} notes)</td></tr>
          {:else}
            <tr><th>Anki collection</th><td><code>{last.source_path}</code></td></tr>
            <tr><th>Cards</th><td>{last.rows_cards} ({last.rows_notes} notes, {last.rows_revlog} reviews in Anki's log)</td></tr>
          {/if}
          <tr><th>Media</th><td>{importSummaryMediaText(last)}</td></tr>
          <tr><th>Unsupported cards</th><td>{count(last.cards_unsupported)}</td></tr>
          {#if last.deck_import === undefined}
            <tr><th>Anki reviews after a handover</th><td>{count(last.conflicts_kept)} kept, {count(last.conflicts_dropped)} left out of the model</td></tr>
            <tr><th>Review log rows</th><td>{last.revlog_new} new, {last.revlog_changed} changed, {last.revlog_vanished} vanished since the previous import</td></tr>
          {/if}
          <tr><th>Cards that left a handed-over deck</th><td>{count(last.handover_cards_left)}</td></tr>
        </tbody>
      </table>
      {#if status.unsupported.length > 0}
        <details>
          <summary>Unsupported cards by reason</summary>
          <ul>
            {#each status.unsupported as entry (entry.reason)}
              <li>{entry.cards} × {entry.reason}</li>
            {/each}
          </ul>
        </details>
      {/if}
    </section>
  {/if}

  <section>
    <h2>Import from Anki</h2>
    <form
      onsubmit={(event) => {
        event.preventDefault();
        run(app.importRun(collectionPath));
      }}
    >
      <input
        class="path"
        data-field="collection-path"
        bind:value={collectionPath}
        oninput={() => {
          collectionPathTouched = true;
        }}
        placeholder="…/Anki2/User 1/collection.anki2"
      />
      <button type="submit" data-action="import" disabled={busy || collectionPath.trim() === ""}>Import</button>
      {#if model.importing}<span data-importing>Importing…</span>{/if}
    </form>
    <p class="muted">Anki must be closed. The collection and its media folder are only read.</p>
    {#if ankiRefusal !== undefined}
      <div class="danger" data-anki-refusal={ankiRefusal.cardsDropped}>
        <h3>{ankiReplaceHeading(ankiRefusal.cardsDropped)}</h3>
        {#each ANKI_REPLACE_LINES as line, index (index)}
          <p>{line}</p>
        {/each}
        <p class="small">{ankiRefusal.message}</p>
        <button type="button" class="danger" data-action="anki-replace-everything" disabled={busy} onclick={() => run(app.importReplaceEverything())}>{ankiReplaceButtonText(ankiRefusal.cardsDropped)}</button>
        <button type="button" data-action="anki-replace-cancel" disabled={busy} onclick={() => app.ankiRefusalDismiss()}>Cancel</button>
      </div>
    {/if}
  </section>

  {#if deckImportOffered}
    <section data-deck-import={deckPhase}>
      <h2>Import a deck file</h2>
      <form
        onsubmit={(event) => {
          event.preventDefault();
          run(app.deckImportPreview());
        }}
      >
        <input
          class="path"
          data-field="deck-package-path"
          value={deckImport.fields.path}
          oninput={(event) => app.deckImportPathSet(event.currentTarget.value)}
          placeholder="…/deck.apkg"
        />
        <button type="button" data-action="deck-browse" disabled={busy} onclick={() => run(app.deckImportBrowse())}>Browse…</button>
        <button type="submit" data-action="deck-preview" disabled={busy || !deckImportPreviewOffered(deckImport)}>Preview</button>
      </form>
      <p class="muted">An Anki deck package (<code>.apkg</code>, as Anki's Export writes it), merged into the collection. The file is only read; nothing is written until Import.</p>
      {#if deckPhaseText !== undefined}<p data-deck-import-phase>{deckPhaseText}</p>{/if}
      {#if deckImport.state.kind === "refused"}<p class="invalid" data-deck-import-refused>{deckImport.state.message}</p>{/if}
      {#if deckImport.state.kind === "done"}<p data-deck-import-done={deckImport.state.run.kind}>{deckImportDoneText(deckImport.state.run)}</p>{/if}
      {#if deckPreview !== undefined}
        {@const plan = deckPreview.plan}
        {@const details = deckImportDetailLines(plan)}
        <div class="deck-plan" data-deck-plan={deckPreview.kind}>
          <ul class="numbers" data-deck-plan-decks>
            {#each plan.decks as deck (deck.package_deck_id)}
              <li data-deck-state={deck.state}>{deckImportDeckText(deck)}</li>
            {/each}
          </ul>
          <p data-deck-plan-counts>{deckPreview.kind === "nothing" ? DECK_IMPORT_NOTHING_TEXT : deckImportCountsText(plan)}</p>
          {#if details.length > 0}
            <ul class="numbers">
              {#each details as line, index (index)}
                <li>{line}</li>
              {/each}
            </ul>
          {/if}
          {#if deckImportMissingCount(plan) > 0}
            <p data-deck-plan-missing={deckImportMissingCount(plan)}>{deckImportMissingText(plan)}</p>
            <ul class="numbers">
              {#each plan.cards_missing as card (card.card_id)}
                <li><code>{card.card_id}</code> {card.question}</li>
              {/each}
              {#if plan.cards_missing_more > 0}<li>and {plan.cards_missing_more} more</li>{/if}
            </ul>
            <label
              ><input
                type="checkbox"
                data-field="deck-remove-missing"
                checked={deckImport.fields.removeMissing}
                disabled={busy || deckPhase === "previewing"}
                onchange={(event) => run(app.deckImportRemoveSet(event.currentTarget.checked))}
              />
              {deckImportRemoveLabel(plan)}</label
            >
          {/if}
          <p>
            <button type="button" class="primary" data-action="deck-import" disabled={busy || !deckRunnable} onclick={() => run(app.deckImportRun())}>{deckImportButtonText(deckPreview)}</button>
          </p>
        </div>
      {/if}
    </section>
  {/if}

  {#if status !== undefined && status.decks.length > 0}
    <section>
      <h2>Decks</h2>
      <table class="decks">
        <thead>
          <tr><th>Deck</th><th>Cards</th><th>Ezber</th><th></th></tr>
        </thead>
        <tbody>
          {#each status.decks as deck (deck.deck_id)}
            <tr>
              <td>{deck.name}{deck.filtered ? " (filtered)" : ""}</td>
              <td>{deck.cards}{deck.suspended > 0 ? `, ${deck.suspended} suspended in Anki` : ""}{deck.unsupported > 0 ? `, ${deck.unsupported} unsupported` : ""}</td>
              <td>
                {#if deck.handed_over_ms !== undefined}
                  handed over {timeLocalText(deck.handed_over_ms, nowMs)}; {deck.eligible} scheduled{deck.refreshed_ms !== undefined ? `; suspensions refreshed ${timeLocalText(deck.refreshed_ms, nowMs)}` : ""}
                {:else}
                  <span class="muted">not handed over</span>
                {/if}
              </td>
              <td>
                {#if deck.filtered}
                  <span class="muted">hand over the decks its cards come from</span>
                {:else if deck.cards === 0}
                  <span class="muted">no cards</span>
                {:else if deck.handed_over_ms !== undefined}
                  <button type="button" data-action="refresh:{deck.deck_id}" disabled={busy} onclick={() => run(app.deckHandover({ deck_id: deck.deck_id }))}>Refresh suspension state</button>
                {:else if confirmingDeck === deck.deck_id}
                  <div class="confirm" data-confirm>
                    <p>Handing a deck over is <strong>one-way</strong> in this version: Ezber will schedule its cards from now on, and nothing goes back to Anki. Suspend the deck in Anki afterwards, so Anki stops scheduling it too.</p>
                    <button
                      type="button"
                      class="primary"
                      data-action="handover-confirm"
                      disabled={busy}
                      onclick={() => {
                        confirmingDeck = undefined;
                        run(app.deckHandover({ deck_id: deck.deck_id }));
                      }}>Hand over</button
                    >
                    <button type="button" data-action="handover-cancel" onclick={() => (confirmingDeck = undefined)}>Cancel</button>
                  </div>
                {:else}
                  <button type="button" data-action="handover:{deck.deck_id}" onclick={() => (confirmingDeck = deck.deck_id)}>Hand over…</button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </section>
  {/if}

  {#if status !== undefined}
    <section>
      <h2>Model</h2>
      {#if status.model !== undefined}
        <p data-model>
          {modelSourceText(status.model.source)}{status.model.frozen_path !== undefined ? ` (${status.model.frozen_condition ?? "?"} from ${status.model.frozen_path})` : ""},
          loaded {timeLocalText(status.model.time_ms, nowMs)}{status.model.data_cutoff_ms !== undefined ? `; data up to ${timeLocalText(status.model.data_cutoff_ms, nowMs)}` : ""};
          {status.model.reviews_after_cutoff} reviews since.
        </p>
        <p data-model-choice>{modelChoiceText(status.model)}</p>
        {#if status.model.added_after_analysis !== undefined}
          <p data-model-post-hoc>
            Added after analysis: this frozen file was made after its snapshot had been analysed, so it is not a pre-registered check. {status.model.added_after_analysis}
          </p>
        {/if}
        {#if status.model.replaced !== undefined}
          <p data-model-replaced>
            {modelComparisonText(
              `It replaced the model in use since ${timeLocalText(status.model.replaced.time_ms, nowMs)}, which`,
              status.model.replaced.comparison,
              status.model.replaced.comparison_problem,
            )}
          </p>
        {/if}
        {#if status.model.kept !== undefined}
          <p data-model-kept>
            {status.model.kept.automatic ? "An automatic refit" : "A refit"} {timeLocalText(status.model.kept.time_ms, nowMs)} kept this model: the best of {status.model.kept.seed_count} seeds (seed {status.model.kept.best_seed}) scored
            {lossAgainstText(status.model.kept.best_loss, status.model.kept.incumbent_loss)} on the same {status.model.kept.training_targets} reviews,
            {status.model.kept.kind_guard
              ? "better by the margin, but of the kind whose long-range recall levels off, which an automatic refit never switches to."
              : `not lower by more than ${status.model.kept.margin_same_kind} for a fit of the same kind or ${status.model.kept.margin_other_kind} for the other.`}
            {modelComparisonText("Its best fit", status.model.kept.comparison, status.model.kept.comparison_problem)}
          </p>
        {/if}
        {#if status.model.fingerprint !== undefined}
          <ul data-model-fingerprint>
            {#each modelFingerprintLines(status.model.fingerprint, status.settings.recall_threshold) as line}
              <li>{line}</li>
            {/each}
          </ul>
        {:else}
          <p data-model-fingerprint="none">No fingerprint: {status.model.fingerprint_problem}</p>
        {/if}
      {:else}
        <p data-model="none">{modelNoneText(status.model_fit)}</p>
        {#if status.model_fit.due.kind === "too-little"}
          <p class="muted">
            With the command-line tool (close the app first): <code>ezber-cli model-default --data-dir {dataDirQuoted}</code> puts the library's default parameters in use for a collection too small to fit, so that reviewing can start; they are no fit of your reviews, and the app fits the model by itself as soon as the history is enough. Or
            <code>ezber-cli model-load --data-dir {dataDirQuoted} --frozen &lt;frozen file&gt;</code> loads a frozen file.
          </p>
        {/if}
      {/if}
      <ul class="numbers" data-model-fit-lines>
        {#each modelFitLines(status.model_fit, status.model, nowMs) as line, index (index)}
          <li>{line}</li>
        {/each}
      </ul>
      {#if fitRunText !== undefined}<p data-model-fit={status.model_fit.run.kind === "done" ? status.model_fit.run.outcome : status.model_fit.run.kind}>{fitRunText}</p>{/if}
      <button type="button" data-action="model-fit" disabled={busy || !modelFitOffered(status.model_fit)} onclick={() => run(app.modelFitStart())}>Fit the model</button>
      <span class="muted">Tries 40 seeds on every review; reviewing works meanwhile.</span>
    </section>

    <section>
      <h2>Settings</h2>
      <form
        onsubmit={(event) => {
          event.preventDefault();
          settingsSave();
        }}
      >
        {#if texts !== undefined}
          {@const fieldTexts = texts}
          {#each SETTINGS_GROUPS as group (group.group)}
            {#if group.heading !== undefined}<h3>{group.heading}</h3>{/if}
            {#if group.note !== undefined}<p class="muted">{group.note}</p>{/if}
            <div class="settings">
              {#each SETTINGS_FIELDS.filter((field) => field.group === group.group) as field (field.key)}
                {#if field.kind === "choice"}
                  <label
                    >{field.label}
                    <select data-field={field.key.replaceAll("_", "-")} bind:value={fieldTexts[field.key]}>
                      {#each field.choices as choice (choice.value)}
                        <option value={choice.value}>{choice.label}</option>
                      {/each}
                    </select></label
                  >
                {:else}
                  <label>{field.label} <input data-field={field.key.replaceAll("_", "-")} bind:value={fieldTexts[field.key]} size="6" /></label>
                {/if}
              {/each}
            </div>
          {/each}
        {/if}
        <p class="settings">
          <button type="submit" data-action="settings-save" disabled={busy}>Save</button>
          <span class="muted">{status.settings.scheduler_event_id === undefined && status.settings.indicator_event_id === undefined ? "(the defaults)" : ""}</span>
        </p>
      </form>
      {#if settingsMessage !== undefined}<p class="invalid">{settingsMessage}</p>{/if}
    </section>
  {/if}
</main>

<style>
  .home {
    padding: 0 1em 2em;
    overflow-y: auto;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 1em;
  }
  h1 {
    font-size: 1.4em;
  }
  h2 {
    font-size: 1.1em;
    margin: 1.2em 0 0.4em;
  }
  h3 {
    font-size: 1em;
    margin: 0.9em 0 0.3em;
  }
  .path {
    width: min(60em, 80%);
  }
  .confirm {
    max-width: 32em;
    padding: 0.5em;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--panel);
  }
  .confirm p {
    margin: 0 0 0.5em;
  }
  .settings {
    display: flex;
    gap: 1em;
    align-items: center;
    flex-wrap: wrap;
  }
  .invalid {
    color: var(--error-fg);
  }
  /* Used only where an action removes what cannot be had back by itself: replacing everything with an Anki collection. */
  div.danger {
    max-width: 44em;
    margin: 0.8em 0;
    padding: 0.8em 1em;
    border: 3px solid var(--error-fg);
    border-radius: 8px;
    background: var(--error-bg);
    color: var(--error-fg);
  }
  div.danger h3 {
    font-size: 1.6em;
    margin: 0 0 0.4em;
  }
  div.danger p {
    margin: 0 0 0.5em;
    font-weight: 600;
  }
  div.danger p.small {
    font-size: 0.85em;
    font-weight: normal;
  }
  button.danger {
    background: var(--error-fg);
    color: var(--error-bg);
    border-color: var(--error-fg);
    font-weight: 700;
  }
  .deck-plan {
    max-width: 48em;
  }
  .notices {
    margin-top: 0.6em;
  }
  .sync-password-change {
    margin-top: 0.6em;
  }
  .sync-setup {
    display: flex;
    gap: 0.6em 1em;
    align-items: center;
    flex-wrap: wrap;
  }
  .level {
    font-size: 1.15em;
    margin-bottom: 0.3em;
  }
  .reason {
    margin-top: 0;
    margin-bottom: 0.3em;
  }
  .unfinished {
    font-weight: 600;
    margin-top: 0;
    margin-bottom: 0.3em;
  }
  .numbers {
    margin: 0 0 0.6em;
    padding-left: 1.2em;
  }
</style>
