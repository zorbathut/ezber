<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import BrowseScreen from "./browse-screen.svelte";
import HomeScreen from "./home-screen.svelte";
import NoticeArea from "./notice-area.svelte";
import ReviewScreen from "./review-screen.svelte";

let { app }: { app: AppModel } = $props();
const model = $derived(app.model);

function windowAway(): boolean {
  return !document.hasFocus() || document.visibilityState === "hidden";
}

// Focus moving into the card frame (a click on the card) blurs the page too; that is not a lapse, and focus is taken back so the keys keep working.
function blurred(event: FocusEvent): void {
  const timeMs = app.eventTime(event.timeStamp);
  setTimeout(() => {
    if (document.activeElement instanceof HTMLIFrameElement) {
      document.activeElement.blur();
      window.focus();
      return;
    }
    app.focusChanged(windowAway(), timeMs);
  }, 0);
}

function changed(event: Event): void {
  app.focusChanged(windowAway(), app.eventTime(event.timeStamp));
}

function visibilityChanged(event: Event): void {
  changed(event);
  app.visibilityChanged(document.visibilityState === "hidden");
}
</script>

<svelte:window onblur={blurred} onfocus={changed} />
<svelte:document onvisibilitychange={visibilityChanged} />

<div class="shell">
  {#if model.fatal !== undefined}
    <main class="fatal">
      <h1>Shuhari cannot go on</h1>
      <p data-fatal>{model.fatal}</p>
    </main>
  {:else}
    <NoticeArea notices={model.notices} onDismiss={(id) => app.noticeDismiss(id)} onClear={() => app.noticesClear()} />
    {#if model.screen === "review" && model.review !== undefined}
      <ReviewScreen {app} view={model.review} />
    {:else if model.screen === "browse" && model.browse !== undefined}
      <BrowseScreen {app} view={model.browse} />
    {:else if model.screen === "home"}
      <HomeScreen {app} />
    {/if}
  {/if}
</div>

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .fatal {
    margin: 2em;
  }
</style>
