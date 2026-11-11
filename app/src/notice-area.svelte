<script lang="ts">
import type { Notice } from "./app-model.svelte";

let { notices, onDismiss, onClear }: { notices: readonly Notice[]; onDismiss: (id: number) => void; onClear: () => void } = $props();
</script>

{#if notices.length > 0}
  <section class="notices" aria-live="polite">
    {#each notices as notice (notice.id)}
      <div class="notice {notice.level}">
        <span>{notice.text}</span>
        <button type="button" onclick={() => onDismiss(notice.id)} aria-label="Dismiss">×</button>
      </div>
    {/each}
    {#if notices.length > 1}
      <button type="button" class="clear" onclick={onClear}>Dismiss all</button>
    {/if}
  </section>
{/if}

<style>
  .notices {
    display: flex;
    flex-direction: column;
    gap: 0.3em;
    margin: 0.5em 1em;
  }
  .notice {
    display: flex;
    justify-content: space-between;
    gap: 1em;
    padding: 0.4em 0.7em;
    border-radius: 6px;
    white-space: pre-wrap;
  }
  .notice.error {
    background: var(--error-bg);
    color: var(--error-fg);
  }
  .notice.warning {
    background: var(--warning-bg);
    color: var(--warning-fg);
  }
  .notice button {
    padding: 0 0.5em;
    background: transparent;
    border: none;
    color: inherit;
  }
  .clear {
    align-self: flex-end;
  }
</style>
