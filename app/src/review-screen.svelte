<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import CardFrame from "./card-frame.svelte";
import { indicatorCompactText, indicatorHeadline, indicatorLines, intakeText, learnersText, timeLocalText } from "./home-model";
import {
  type ReviewAction,
  type ReviewView,
  reviewActionId,
  reviewActionKeys,
  reviewActionLabel,
  reviewKeyEventAction,
  reviewPreviousText,
  reviewReasonText,
  reviewStateIndicator,
} from "./review-screen";

let { app, view }: { app: AppModel; view: ReviewView } = $props();

const state = $derived(view.state);
const back = $derived(view.actions.find((action) => action.kind === "back"));
const actions = $derived(view.actions.filter((action) => action.kind !== "back"));
const indicator = $derived(reviewStateIndicator(state));

function report(error: unknown): void {
  console.error(error);
}

function act(action: ReviewAction, event: Event): void {
  app.reviewController()?.act(action, app.eventTime(event.timeStamp)).catch(report);
}

function keyDown(event: KeyboardEvent): void {
  if (reviewKeyEventAction(view.actions, event) !== undefined) {
    event.preventDefault();
  }
  app.reviewController()?.key(event).catch(report);
}

function keyHint(action: ReviewAction): string {
  return reviewActionKeys(action)
    .map((key) => (key === " " ? "Space" : key))
    .join("/");
}

function frameLoaded(generation: number, timeMs: number): void {
  app.reviewController()?.frameLoaded(generation, timeMs).catch(report);
}
</script>

<svelte:window onkeydown={keyDown} />

<main class="review" data-review-state={state.kind}>
  <header>
    {#if back !== undefined}
      <button type="button" data-action="back" disabled={view.busy} onclick={(event) => act(back, event)}>← Back</button>
    {/if}
    <span class="muted">
      {#if state.kind === "question" || state.kind === "answer"}
        {@const reason = reviewReasonText(state.card.reason)}
        {state.card.card_id}{reason === undefined ? "" : ` · ${reason}`} · {state.card.pick === "new" ? "new card" : `predicted recall ${state.card.predicted_recall?.toFixed(3) ?? "?"}, ${state.card.ready} cards ready`}{state.card.user_override ? " · asked for" : ""}
      {:else if state.kind === "undo"}
        <span data-undo-recorded>Undo for {state.previous.card_id}: {reviewPreviousText(state.previous)} Choose the grade it should have, or leave it as it is.</span>
      {/if}
    </span>
    {#if indicator !== undefined && state.kind !== "undo"}
      <span class="indicator" data-indicator-compact={indicator.finishing === undefined ? indicator.level : "finishing"}>{indicatorCompactText(indicator, app.model.nowMs)}</span>
    {/if}
  </header>

  {#if state.kind === "question" || state.kind === "answer" || state.kind === "undo"}
    <CardFrame frame={state.frame} eventTime={app.eventTime} onLoaded={frameLoaded} />
  {:else if state.kind === "nothing"}
    <div class="message" data-nothing>
      <p>
        <strong>Nothing due</strong>
        {#if state.nextAtMs !== undefined}
          — next card at {timeLocalText(state.nextAtMs, app.model.nowMs)}. This screen will show it then.
        {:else}
          — no card is scheduled to come due.
        {/if}
      </p>
      {#if learnersText(state.learners, app.model.nowMs) !== undefined}<p data-learners-waiting>{learnersText(state.learners, app.model.nowMs)}</p>{/if}
      {#if intakeText(state.intake, state.newAvailable, app.model.nowMs) !== undefined}<p data-intake>{intakeText(state.intake, state.newAvailable, app.model.nowMs)}</p>{/if}
    </div>
  {:else if state.kind === "below-good"}
    <div class="message" data-below-good>
      <p><strong>{indicatorHeadline(state.indicator)}</strong></p>
      <p>Nothing left now is worth sitting down for. Keep going to work ahead, or stop here.</p>
      <ul>
        {#each indicatorLines(state.indicator, app.model.nowMs) as line, index (index)}
          <li>{line}</li>
        {/each}
      </ul>
    </div>
  {:else if state.kind === "failed"}
    <div class="message"><p>That did not work; the message above says why. Try again, or go back.</p></div>
  {:else}
    <div class="message"><p class="muted">Loading…</p></div>
  {/if}

  <footer>
    {#each actions as action (reviewActionId(action))}
      <button
        type="button"
        class:primary={(action.kind === "reveal" && action.button === "show") || action.kind === "done"}
        class:pressed={action.kind === "guess" && "guessed" in state && state.guessed}
        aria-pressed={action.kind === "guess" ? "guessed" in state && state.guessed : undefined}
        data-action={reviewActionId(action)}
        disabled={view.busy}
        onclick={(event) => act(action, event)}
      >
        {reviewActionLabel(action, state)}{#if keyHint(action) !== ""}<kbd>{keyHint(action)}</kbd>{/if}
      </button>
    {/each}
  </footer>
</main>

<style>
  .review {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
    outline: none;
  }
  header,
  footer {
    display: flex;
    gap: 0.6em;
    align-items: center;
    padding: 0.5em 1em;
    background: var(--panel);
    border-color: var(--border);
  }
  header {
    border-bottom: 1px solid var(--border);
  }
  header button {
    flex-shrink: 0;
    white-space: nowrap;
  }
  .indicator {
    margin-left: auto;
    text-align: right;
  }
  footer {
    border-top: 1px solid var(--border);
    justify-content: center;
    min-height: 2.4em;
  }
  .pressed {
    outline: 2px solid var(--border);
    font-weight: bold;
  }
  .message {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
  }
</style>
