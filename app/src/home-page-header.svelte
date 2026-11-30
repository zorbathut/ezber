<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import { HOME_PAGE_TITLES, type HomePageOther } from "./home-model";

// `held`: Back does nothing meanwhile (Settings while it saves), so the button says so.
let { app, page, held }: { app: AppModel; page: HomePageOther; held: boolean } = $props();
</script>

<header class="page-header">
  <button type="button" data-action="page-back" disabled={held} onclick={() => app.homePageBack()}>← Back</button>
  <h1>{HOME_PAGE_TITLES[page]}</h1>
</header>

<style>
  .page-header {
    display: flex;
    align-items: center;
    gap: 1em;
  }
  h1 {
    font-size: 1.4em;
  }
</style>
