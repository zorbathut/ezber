<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import CardFrame from "./card-frame.svelte";
import { cardsText, indicatorCompactText, intakeText, learnersText, timeLocalText } from "./home-model";
import {
  type ReviewAction,
  type ReviewActionRole,
  type ReviewButton,
  type ReviewView,
  reviewActionId,
  reviewActionKeys,
  reviewActionLabel,
  reviewActionPressed,
  reviewActionRole,
  reviewCardEfficiencyText,
  reviewDrawn,
  reviewKeyTaken,
  reviewPreviousText,
  reviewReasonText,
  reviewStateIndicator,
} from "./review-screen";

let { app, view }: { app: AppModel; view: ReviewView } = $props();

const drawn = $derived(reviewDrawn(view));
const drawnState = $derived(drawn.state);
const back = $derived(drawn.buttons.find((button) => button.action.kind === "back"));
const roled = (role: ReviewActionRole) => drawn.buttons.filter((button) => reviewActionRole(button.action) === role);
const toggles = $derived(roled("toggle"));
const requests = $derived(roled("request"));
const responses = $derived(roled("response"));
const indicator = $derived(reviewStateIndicator(drawnState));

function report(error: unknown): void {
  console.error(error);
}

function act(action: ReviewAction, event: Event): void {
  app.reviewController()?.act(action, app.eventTime(event.timeStamp)).catch(report);
}

function keyDown(event: KeyboardEvent): void {
  if (reviewKeyTaken(view.actions, event)) {
    event.preventDefault();
  }
  app.reviewController()?.key(event).catch(report);
}

function keyHint(action: ReviewAction): string {
  const keys = reviewActionKeys(action).map((key) => (key === " " ? "Space" : key));
  return (action.kind === "undo" ? [...keys, "Ctrl+Z"] : keys).join("/");
}

function frameLoaded(generation: number, timeMs: number): void {
  app.reviewController()?.frameLoaded(generation, timeMs).catch(report);
}
</script>

<svelte:window onkeydown={keyDown} />

<main class="review" data-review-state={view.state.kind}>
  <header>
    {#if back !== undefined}
      <button type="button" data-action="back" disabled={!back.enabled} onclick={(event) => act(back.action, event)}>← Back</button>
    {/if}
    <span class="muted">
      {#if drawnState.kind === "question" || drawnState.kind === "answer"}
        {@const reason = reviewReasonText(drawnState.card.reason)}
        {@const efficiency = reviewCardEfficiencyText(drawnState.card)}
        {drawnState.card.card_id}{reason === undefined ? "" : ` · ${reason}`} · {drawnState.card.pick === "new" ? "new card" : `predicted recall ${drawnState.card.predicted_recall?.toFixed(3) ?? "?"}, ${cardsText(drawnState.card.ready)} ready`}{#if efficiency !== undefined}{" · "}<span data-card-efficiency>{efficiency}</span>{/if}{drawnState.card.user_override ? " · asked for" : ""}
      {:else if drawnState.kind === "undo"}
        <span data-undo-recorded>Undo for {drawnState.previous.card_id}: {reviewPreviousText(drawnState.previous)} Choose the grade it should have, or leave it as it is.</span>
      {/if}
    </span>
    {#if indicator !== undefined && drawnState.kind !== "undo"}
      <span class="indicator" data-indicator-compact={indicator.level} data-indicator-unfinished={indicator.unfinished === undefined ? undefined : indicator.unfinished.returns_cards + indicator.unfinished.first_day_cards}>{indicatorCompactText(indicator, app.model.nowMs)}</span>
    {/if}
    {#if drawn.waiting}
      <div class="waiting" role="progressbar" aria-label="Waiting for the card"></div>
    {/if}
  </header>

  {#if drawn.frame !== undefined}
    <CardFrame frame={drawn.frame} eventTime={app.eventTime} onLoaded={frameLoaded} />
  {:else if drawnState.kind === "nothing"}
    <div class="message" data-nothing>
      <p>
        <strong>Nothing to review now</strong>
        {#if drawnState.nextAtMs !== undefined}
          — next card at {timeLocalText(drawnState.nextAtMs, app.model.nowMs)}. This screen will show it then.
        {:else}
          — no card is waiting for a time to come up.
        {/if}
      </p>
      {#if learnersText(drawnState.learners, app.model.nowMs) !== undefined}<p data-learners-waiting>{learnersText(drawnState.learners, app.model.nowMs)}</p>{/if}
      {#if intakeText(drawnState.intake, drawnState.newAvailable, app.model.nowMs) !== undefined}<p data-intake>{intakeText(drawnState.intake, drawnState.newAvailable, app.model.nowMs)}</p>{/if}
    </div>
  {:else if drawnState.kind === "failed"}
    <div class="message"><p>That did not work; the message above says why. Try again, or go back.</p></div>
  {:else}
    <div class="message"><p class="muted">Loading…</p></div>
  {/if}

  <!-- A footer button never takes the focus from a click (its mousedown is not let through; the click still comes), so that a key the screen does not bind is never taken by the browser as a press of it. -->
  {#snippet actionButton(button: ReviewButton)}
    {@const action = button.action}
    {@const pressed = reviewActionPressed(action, drawnState)}
    <button
      type="button"
      class:primary={action.kind === "reveal" && action.button === "show"}
      class:pressed={pressed === true}
      aria-pressed={pressed}
      data-action={reviewActionId(action)}
      disabled={!button.enabled}
      onmousedown={(event) => event.preventDefault()}
      onclick={(event) => act(action, event)}
    >
      {reviewActionLabel(action, drawnState)}{#if keyHint(action) !== ""}<kbd>{keyHint(action)}</kbd>{/if}
    </button>
  {/snippet}

  <footer>
    <div class="row upper">
      {#each [toggles, requests].filter((group) => group.length > 0) as group}
        <div class="group">
          {#each group as button (reviewActionId(button.action))}{@render actionButton(button)}{/each}
        </div>
      {/each}
    </div>
    <div class="row">
      {#each responses as button (reviewActionId(button.action))}{@render actionButton(button)}{/each}
    </div>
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
  /* The header and the footer keep one height whatever they hold (Back or not, one line of text or two, a row of buttons that would not fit), so the card's box never moves under the card. */
  header,
  footer {
    display: flex;
    gap: 0.6em;
    align-items: center;
    flex-shrink: 0;
    box-sizing: border-box;
    padding: 0.5em 1em;
    background: var(--panel);
    border-color: var(--border);
  }
  header {
    position: relative;
    height: calc(2 * 1.4em + 1em + 1px);
    border-bottom: 1px solid var(--border);
  }
  header button {
    flex-shrink: 0;
    white-space: nowrap;
  }
  header > span {
    min-width: 0;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  .indicator {
    margin-left: auto;
    text-align: right;
  }
  /* Two rows of one line each, the responses on the bottom one and the toggles and requests above, each row as tall as a button whatever it holds. */
  footer {
    height: calc(2 * 2.3em + 0.4em + 1em + 1px);
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    gap: 0.4em;
    border-top: 1px solid var(--border);
    overflow-x: auto;
    overflow-y: hidden;
  }
  /* Centred while it fits, scrolled from its start when it does not. */
  .row,
  .group {
    display: flex;
    gap: 0.6em;
    align-items: center;
  }
  .row {
    flex-shrink: 0;
    height: 2.3em;
    width: max-content;
    margin-inline: auto;
  }
  /* The toggles apart from the requests. */
  .upper {
    gap: 2em;
  }
  .row button {
    white-space: nowrap;
  }
  /* Buttons dim only for a step that takes a while, not for each quick one. */
  button:disabled {
    transition: opacity 0s linear 150ms;
  }
  /* A toggle that is on; drawn inside the border, so that the button keeps its size. */
  .pressed {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  /* A thin moving line along the header's foot, shown only once the wait has lasted a moment; placed over the header, so it moves nothing. */
  .waiting {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    background: linear-gradient(90deg, transparent, var(--accent), transparent) no-repeat;
    background-size: 30% 100%;
    opacity: 0;
    animation:
      waiting-appear 0s linear 300ms forwards,
      waiting-sweep 1.2s linear infinite;
  }
  @keyframes waiting-appear {
    to {
      opacity: 1;
    }
  }
  @keyframes waiting-sweep {
    from {
      background-position: -40% 0;
    }
    to {
      background-position: 140% 0;
    }
  }
  /* Touch screens: the header's text is smaller, the card's line beside Back and the indicator's on two lines of its own below, the header keeping the height of four lines; each row of buttons fills the width as large targets, the upper row's (up to five) in smaller text that wraps inside each button, up to three lines, and the footer keeps the height of both rows whatever they hold. */
  @media (pointer: coarse) {
    header {
      height: calc(4 * 1.3em + 0.3em + 1em + 1px);
      font-size: 0.9em;
      line-height: 1.3;
      flex-wrap: wrap;
      align-content: center;
      row-gap: 0.3em;
    }
    header > span {
      flex: 1 1 0;
      overflow-wrap: anywhere;
    }
    .indicator {
      flex: 1 0 100%;
      margin-left: 0;
      text-align: left;
    }
    footer {
      height: calc(3.5rem + 0.4rem + 3rem + 1em + 1px);
      padding: 0.5em;
      gap: 0.4rem;
      overflow: hidden;
    }
    .row {
      height: 3rem;
      width: 100%;
      gap: 0.4rem;
    }
    .upper {
      height: 3.5rem;
    }
    .upper .group {
      display: contents;
    }
    .row button {
      flex: 1 1 0;
      min-width: 0;
      min-height: 0;
      height: 100%;
      white-space: normal;
      overflow-wrap: break-word;
    }
    .upper button {
      padding: 0.2em 0.25em;
      font-size: 0.8em;
      line-height: 1.15;
    }
  }
  .message {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
  }
</style>
