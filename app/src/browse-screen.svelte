<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import {
  BROWSE_QUERY_CHARS_MAX,
  type BrowseView,
  browseCountText,
  browseRecallText,
  browseReviewsText,
  browseReviewText,
  browseStateDetailText,
  browseStateText,
} from "./browse";
import CardFrame from "./card-frame.svelte";
import { timeLocalText } from "./home-model";

let { app, view }: { app: AppModel; view: BrowseView } = $props();

const nowMs = $derived(app.model.nowMs);
const list = $derived(view.list);
/** The listing on screen: the one found, or while a search runs, the one before it. */
const shown = $derived(list.kind === "ready" ? { query: list.query, found: list.found } : list.kind === "loading" ? list.shown : undefined);
const detail = $derived(view.detail);

function back(): void {
  app.browseController()?.back();
}

function keyDown(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.preventDefault();
    app.browseController()?.escape(event.target instanceof HTMLElement && event.target.hasAttribute("data-browse-query"));
  }
}

function report(error: unknown): void {
  console.error(error);
}

function choose(cardId: string): void {
  app.browseController()?.choose(cardId).catch(report);
}

// The card frame reports when a document is on screen; browsing times nothing, so there is nothing to do with it.
function frameLoaded(): void {
  return;
}

function focusOnMount(element: HTMLInputElement): void {
  element.focus();
}
</script>

<svelte:window onkeydown={keyDown} />

<main class="browse" class:with-detail={detail !== undefined} data-browse-list={list.kind} data-browse-detail={detail?.kind ?? "none"}>
  <section class="list">
    <header>
      <button type="button" data-action="browse-back" onclick={back}>← Back</button>
      <input
        type="search"
        placeholder="Search cards"
        aria-label="Search cards"
        maxlength={BROWSE_QUERY_CHARS_MAX}
        data-browse-query
        value={view.query}
        oninput={(event) => app.browseController()?.queryChanged(event.currentTarget.value)}
        use:focusOnMount
      />
    </header>
    {#if list.kind === "failed"}
      <p class="error" data-browse-failed>{list.message}</p>
    {:else if shown === undefined}
      <p class="muted">Searching…</p>
    {:else}
      <p class="muted count" data-browse-count={shown.found.total}>{browseCountText(shown.found, shown.query)}{list.kind === "loading" ? " · searching…" : ""}</p>
      <ul class="rows" class:stale={list.kind === "loading"} data-browse-rows>
        {#each shown.found.rows as row (row.card_id)}
          <li>
            <button
              type="button"
              class="row"
              class:chosen={detail !== undefined && (detail.kind === "ready" ? detail.card.card_id : detail.cardId) === row.card_id}
              data-browse-row={row.card_id}
              onclick={() => choose(row.card_id)}
            >
              <span class="question">{row.question}</span>
              <span class="answer">{row.answer}</span>
              <span class="meta"><span class="deck">{row.deck}</span> · {browseStateText(row.state, nowMs)} · {browseReviewsText(row.reviews)}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  {#if detail !== undefined}
    <section class="detail" data-browse-card={detail.kind === "ready" ? detail.card.card_id : detail.cardId}>
      <header>
        <button type="button" class="list-back" data-action="browse-list" onclick={back}>← Back to list</button>
      </header>
      <div class="detail-body">
        {#if detail.kind === "loading"}
          <p class="muted">Loading…</p>
        {:else if detail.kind === "failed"}
          <p class="error">{detail.message}</p>
        {:else}
          {@const card = detail.card}
          {#if card.sides !== undefined}
            <h3>Question</h3>
            <div class="frame"><CardFrame frame={{ document: card.sides.question_document, generation: detail.generation }} eventTime={app.eventTime} onLoaded={frameLoaded} /></div>
            <h3>Answer</h3>
            <div class="frame"><CardFrame frame={{ document: card.sides.answer_document, generation: detail.generation }} eventTime={app.eventTime} onLoaded={frameLoaded} /></div>
            {#if card.sides.question_sounds.length + card.sides.answer_sounds.length > 0}
              <p class="muted">Sounds: {[...card.sides.question_sounds, ...card.sides.answer_sounds].map((sound) => sound.name).join(", ")}</p>
            {/if}
          {:else}
            <p class="error">Shuhari can't show this card: {card.unsupported}</p>
          {/if}
          <dl>
            <dt>State</dt>
            <dd data-browse-state={card.state.kind}>{browseStateDetailText(card.state, nowMs)}{card.prediction !== undefined ? ` ${browseRecallText(card.prediction.recall_now)}.` : ""}</dd>
            <dt>Deck</dt>
            <dd>{card.deck}</dd>
            <dt>Note type</dt>
            <dd>{card.notetype ?? "Not in the collection"}</dd>
            {#if card.tags.length > 0}
              <dt>Tags</dt>
              <dd>{card.tags.join(" ")}</dd>
            {/if}
            {#each card.fields as field, index (index)}
              <dt>{field.name ?? `Field ${index + 1}`}</dt>
              <dd>{field.text}</dd>
            {/each}
          </dl>
          {#if card.problem !== undefined}
            <p class="error">Its history can't be used: {card.problem}</p>
          {/if}
          <h3>History</h3>
          {#if card.history.length === 0}
            <p class="muted">Never reviewed.</p>
          {:else}
            <ul class="history" data-browse-history={card.history.length}>
              {#each card.history as review, index (index)}
                <li><span class="muted">{timeLocalText(review.time_ms, nowMs)}</span> {browseReviewText(review)}</li>
              {/each}
            </ul>
          {/if}
          {#if card.anki_rows_dropped > 0}
            <p class="muted">{card.anki_rows_dropped} Anki {card.anki_rows_dropped === 1 ? "row" : "rows"} after the handover that {card.anki_rows_dropped === 1 ? "isn't a review" : "aren't reviews"}, not used.</p>
          {/if}
        {/if}
      </div>
    </section>
  {/if}
</main>

<style>
  .browse {
    display: flex;
    gap: 1em;
    flex: 1;
    min-height: 0;
    padding: 0 1em;
  }
  /* Each column keeps its header on screen and scrolls only what is under it. */
  .list,
  .detail {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .rows,
  .detail-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-bottom: 1em;
  }
  header {
    flex: none;
  }
  .list {
    flex: 1 1 24em;
    min-width: 0;
  }
  .detail {
    flex: 1.4 1 28em;
    min-width: 0;
  }
  header {
    display: flex;
    gap: 0.5em;
    align-items: center;
    padding: 0.6em 0;
  }
  input[type="search"] {
    flex: 1;
    min-width: 0;
    font-size: 1.05em;
    padding: 0.35em 0.5em;
  }
  .count {
    margin: 0 0 0.4em;
  }
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .rows.stale {
    opacity: 0.6;
  }
  .row {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    width: 100%;
    text-align: start;
    gap: 0.1em;
    margin: 0 0 0.3em;
    padding: 0.4em 0.6em;
  }
  .row.chosen {
    outline: 2px solid var(--muted);
  }
  .question,
  .answer,
  .meta {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .question {
    font-weight: 600;
  }
  .answer,
  .meta {
    font-size: 0.85em;
    color: var(--muted);
  }
  .frame {
    display: flex;
    height: 14em;
    flex: none;
    border: 1px solid var(--border);
    border-radius: 6px;
    overflow: hidden;
  }
  h3 {
    font-size: 0.95em;
    margin: 0.8em 0 0.3em;
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 0.25em 1em;
    margin: 1em 0 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .history {
    margin: 0;
    padding-left: 1.2em;
  }
  .error {
    color: var(--error-fg);
  }
  /* Wide: the listing and the card side by side, the card's own back button not needed. Narrow (a phone): the card in place of the listing. */
  @media (min-width: 800px) {
    .list-back {
      display: none;
    }
  }
  @media (max-width: 799px) {
    .browse {
      padding: 0 0.6em;
    }
    .with-detail .list {
      display: none;
    }
  }
</style>
