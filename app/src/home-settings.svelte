<script lang="ts">
import type { AppModel } from "./app-model.svelte";
import {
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
  shellQuote,
  timeLocalText,
} from "./home-model";
import HomePageHeader from "./home-page-header.svelte";
import { SETTINGS_SAVED_TEXT, settingsFormTexts, settingsFormUnsaved } from "./settings-form";

let { app }: { app: AppModel } = $props();
const model = $derived(app.model);
const status = $derived(model.status);
const info = $derived(model.info);
const nowMs = $derived(model.nowMs);
const busy = $derived(model.homeBusy);
const dataDirQuoted = $derived(info === undefined ? "<data dir>" : shellQuote(info.data_dir));
const form = $derived(model.settingsForm);
const unsaved = $derived(status !== undefined && settingsFormUnsaved(form, status.settings));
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
    heading: "Refitting",
    note: "The app refits by itself once the last fit attempt has not seen this many reviews, or imports changed this many rows of Anki's history; a refit that ends during a sitting is put in use when Home is next shown. At 0 it still makes a first fit while there is none, or only the library's defaults.",
  },
];

function run(task: Promise<void>): void {
  task.catch((error) => console.error(error));
}
</script>

<HomePageHeader {app} page="settings" held={busy} />

<div class="page-body">
  {#if status === undefined}
    <p class="muted">{model.statusLoading ? "Loading…" : "No status."}</p>
  {:else}
    {@const fieldTexts = settingsFormTexts(form, status.settings)}
    <section>
      <form
        id="settings-form"
        onsubmit={(event) => {
          event.preventDefault();
          run(app.settingsSave());
        }}
      >
        {#each SETTINGS_GROUPS as group (group.group)}
          {#if group.heading !== undefined}<h3>{group.heading}</h3>{/if}
          {#if group.note !== undefined}<p class="muted">{group.note}</p>{/if}
          <div class="settings">
            {#each SETTINGS_FIELDS.filter((field) => field.group === group.group) as field (field.key)}
              {#if field.kind === "choice"}
                <label
                  >{field.label}
                  <select data-field={field.key.replaceAll("_", "-")} bind:value={() => fieldTexts[field.key], (text) => app.settingsEdit(field.key, text)}>
                    {#each field.choices as choice (choice.value)}
                      <option value={choice.value}>{choice.label}</option>
                    {/each}
                  </select></label
                >
              {:else}
                <label
                  >{field.label}
                  <input data-field={field.key.replaceAll("_", "-")} bind:value={() => fieldTexts[field.key], (text) => app.settingsEdit(field.key, text)} size="6" /></label
                >
              {/if}
            {/each}
          </div>
        {/each}
      </form>
    </section>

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
            With the command-line tool (close the app first): <code>shuhari-cli model-default --data-dir {dataDirQuoted}</code> puts the library's default parameters in use for a collection too small to fit, so that reviewing can start; they are no fit of your reviews, and the app fits the model by itself as soon as the history is enough. Or
            <code>shuhari-cli model-load --data-dir {dataDirQuoted} --frozen &lt;frozen file&gt;</code> loads a frozen file.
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
  {/if}

  {#if info !== undefined}
    <p class="muted" data-app-info>{info.version}{info.debug ? " (development build)" : ""} · data in <code>{info.data_dir}</code></p>
  {/if}
</div>

{#if status !== undefined}
  <!-- Kept in view below the page, which scrolls on its own: an edit is never far from its Save, nor a warning from sight. -->
  <div class="save-bar" data-settings-unsaved={unsaved}>
    {#if form.message !== undefined}<p class="invalid" data-settings-message>{form.message}</p>{/if}
    {#if form.leaveAsked && unsaved}
      <div class="confirm" data-settings-leave>
        <p>The settings have unsaved changes.</p>
        <button type="button" class="primary" data-action="settings-save-leave" disabled={busy} onclick={() => run(app.settingsSaveLeave())}>Save and go back</button>
        <button type="button" data-action="settings-discard" disabled={busy} onclick={() => app.settingsDiscard()}>Discard changes</button>
        <button type="button" data-action="settings-keep" onclick={() => app.settingsLeaveCancel()}>Keep editing</button>
      </div>
    {/if}
    <p class="settings">
      <button type="submit" form="settings-form" data-action="settings-save" disabled={busy}>Save</button>
      {#if form.saved}<span data-settings-saved>{SETTINGS_SAVED_TEXT}</span>{/if}
      <span class="muted">{unsaved ? "Unsaved changes." : status.settings.scheduler_event_id === undefined && status.settings.indicator_event_id === undefined ? "(the defaults)" : ""}</span>
    </p>
  </div>
{/if}

<style>
  .page-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-bottom: 1em;
  }
  .save-bar {
    flex: none;
    border-top: 1px solid var(--border);
  }
  .save-bar p {
    margin: 0.5em 0;
  }
  .settings {
    display: flex;
    gap: 1em;
    align-items: center;
    flex-wrap: wrap;
  }
</style>
