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
import { ANKI_REPLACE_LINES, ankiReplaceButtonText, ankiReplaceHeading, ankiReplaceOffered, importPathShown, timeLocalText } from "./home-model";
import HomePageHeader from "./home-page-header.svelte";

let { app }: { app: AppModel } = $props();
const model = $derived(app.model);
const status = $derived(model.status);
const collectionPath = $derived(importPathShown(model.ankiImportPath, status, model.info));
const nowMs = $derived(model.nowMs);
const busy = $derived(model.homeBusy);

let confirmingDeck = $state<number | undefined>(undefined);

// There is no way yet to get a file to the Android app.
const deckImportOffered = !__SHUHARI_ANDROID__;
const deckImport = $derived(model.deckImport);
const deckPhase = $derived(deckImportPhase(deckImport));
const deckPreview = $derived(deckImportPreviewShown(deckImport));
const deckPhaseText = $derived(deckImportPhaseText(deckPhase));
const deckRunnable = $derived(deckImportRunRequest(deckImport) !== undefined);
const ankiRefusal = $derived(ankiReplaceOffered(model.ankiRefusal, collectionPath, status));

function run(task: Promise<void>): void {
  task.catch((error) => console.error(error));
}

function count(value: number | undefined): string {
  return value === undefined ? "not recorded" : String(value);
}
</script>

<HomePageHeader {app} page="collection" held={false} />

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
      bind:value={() => collectionPath, (path) => app.ankiImportPathSet(path)}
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
        <tr><th>Deck</th><th>Cards</th><th>Shuhari</th><th></th></tr>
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
                  <p>Handing a deck over is <strong>one-way</strong> in this version: Shuhari will schedule its cards from now on, and nothing goes back to Anki. Suspend the deck in Anki afterwards, so Anki stops scheduling it too.</p>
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

<style>
  .path {
    width: min(60em, 80%);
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
</style>
