<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import {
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
} from "./home-model";
import HomePageHeader from "./home-page-header.svelte";

let { app }: { app: AppModel } = $props();
const model = $derived(app.model);
const nowMs = $derived(model.nowMs);
const busy = $derived(model.homeBusy);

// The sync forms' fields are the forms' alone: no password or code enters the app's model, which the self-drive describes and logs. Leaving the page drops them.
let syncServerUrl = $state("");
let syncUser = $state("");
let syncPassword = $state("");
let syncSetupCode = $state("");
let syncPasswordNew = $state("");
let syncPasswordRepeat = $state("");
let syncPasswordMessage = $state<string | undefined>(undefined);
const sync = $derived(model.sync);
const syncFormsDisabled = $derived(busy || (sync !== undefined && syncAccountBusy(sync)));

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
    console.error("[shuhari] the password was entered again with sync not set up");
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
</script>

<HomePageHeader {app} page="sync" held={false} />

<section data-sync={sync === undefined ? "unknown" : sync.config.kind}>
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

<style>
  .sync-password-change {
    margin-top: 0.6em;
  }
  .sync-setup {
    display: flex;
    gap: 0.6em 1em;
    align-items: center;
    flex-wrap: wrap;
  }
</style>
