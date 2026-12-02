<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import HomeCollection from "./home-collection.svelte";
import {
  cardsText,
  HOME_PAGE_TITLES,
  HOME_PAGES,
  homeIntakeText,
  homeNewCardOffered,
  homeNotices,
  homePageEscapeLeaves,
  homePointers,
  INDICATOR_NOTE,
  indicatorEfficiencyLines,
  indicatorEstimating,
  indicatorHeadline,
  indicatorLines,
  indicatorReasonText,
  indicatorUnfinishedText,
  timeLocalText,
} from "./home-model";
import HomeSettings from "./home-settings.svelte";
import HomeSync from "./home-sync.svelte";

let { app }: { app: AppModel } = $props();
const model = $derived(app.model);
const status = $derived(model.status);
const info = $derived(model.info);
const nowMs = $derived(model.nowMs);
const busy = $derived(model.homeBusy);

const notices = $derived(status === undefined ? [] : homeNotices(status));
const pointers = $derived(
  homePointers({
    status,
    info,
    sync: model.sync,
    importing: model.importing,
    ankiRefusal: model.ankiRefusal,
    ankiImportPath: model.ankiImportPath,
    android: __SHUHARI_ANDROID__,
  }),
);

/** Escape on a page goes back, as its Back button does, unless a form field has the focus. */
function keyDown(event: KeyboardEvent): void {
  if (event.key !== "Escape" || model.homePage === "main") {
    return;
  }
  if (!homePageEscapeLeaves(event.target instanceof HTMLElement ? event.target.tagName : undefined)) {
    return;
  }
  event.preventDefault();
  app.homePageBack();
}

function run(task: Promise<void>): void {
  task.catch((error) => console.error(error));
}
</script>

<svelte:window onkeydown={keyDown} />

<main class="home" class:fixed={model.homePage === "settings"} data-home-page={model.homePage}>
  {#if model.homePage === "settings"}
    <HomeSettings {app} />
  {:else if model.homePage === "sync"}
    <HomeSync {app} />
  {:else if model.homePage === "collection"}
    <HomeCollection {app} />
  {:else}
    <header>
      <h1>Shuhari</h1>
      <nav>
        {#each HOME_PAGES as page (page)}
          <button type="button" data-action="page:{page}" onclick={() => app.homePageOpen(page)}>{HOME_PAGE_TITLES[page]}</button>
        {/each}
      </nav>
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
        <p class="muted" data-outlook={outlook.kind}>{cardsText(outlook.eligible)} scheduled by Shuhari.</p>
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

    {#if pointers.length > 0}
      <section data-pointers>
        {#each pointers as pointer (pointer.kind)}
          <p data-pointer={pointer.kind}>{pointer.text} <button type="button" data-action="pointer:{pointer.kind}" onclick={() => app.homePageOpen(pointer.page)}>{HOME_PAGE_TITLES[pointer.page]}</button></p>
        {/each}
      </section>
    {/if}
  {/if}
</main>

<style>
  .home {
    flex: 1;
    min-height: 0;
    padding: 0 1em 2em;
    overflow-y: auto;
  }
  /* A page that keeps its own header and footer in view, scrolling only what is between them. */
  .home.fixed {
    display: flex;
    flex-direction: column;
    overflow: hidden;
    padding-bottom: 0;
  }
  header {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 1em;
  }
  nav {
    display: flex;
    gap: 0.5em;
  }
  h1 {
    font-size: 1.4em;
  }
  /* Shared by Home's pages. */
  .home :global(h2) {
    font-size: 1.1em;
    margin: 1.2em 0 0.4em;
  }
  .home :global(h3) {
    font-size: 1em;
    margin: 0.9em 0 0.3em;
  }
  .home :global(.confirm) {
    max-width: 32em;
    padding: 0.5em;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--panel);
  }
  .home :global(.confirm p) {
    margin: 0 0 0.5em;
  }
  .home :global(.invalid) {
    color: var(--error-fg);
  }
  .home :global(.numbers) {
    margin: 0 0 0.6em;
    padding-left: 1.2em;
  }
  .notices {
    margin-top: 0.6em;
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
</style>
