import { describe, expect, it } from "vitest";
import type { StatusSettings } from "./generated/ipc";
import { settingsTexts } from "./home-model";
import {
  SETTINGS_FORM_INITIAL,
  type SettingsForm,
  settingsFormEdit,
  settingsFormInForce,
  settingsFormSaved,
  settingsFormTexts,
  settingsFormUnsaved,
} from "./settings-form";
import { settingsFixture } from "./test-support/status";

const inForce = settingsFixture();
const later: StatusSettings = { ...inForce, recall_threshold: 0.9, amount_min_minutes: 3 };

describe("the settings form's edits", () => {
  it("shows the setting in force in an untouched field, following a change in force", () => {
    const form = settingsFormEdit(SETTINGS_FORM_INITIAL, "amount_min_minutes", "4", inForce);
    expect(settingsFormTexts(form, inForce).recall_threshold).toBe(settingsTexts(inForce).recall_threshold);
    expect(settingsFormTexts(form, later).recall_threshold).toBe(settingsTexts(later).recall_threshold);
    expect(settingsFormTexts(form, later).recall_threshold).not.toBe(settingsTexts(inForce).recall_threshold);
  });

  it("keeps the user's text in an edited field, whatever comes into force", () => {
    const form = settingsFormEdit(SETTINGS_FORM_INITIAL, "amount_min_minutes", "4", inForce);
    expect(settingsFormTexts(form, inForce).amount_min_minutes).toBe("4");
    expect(settingsFormTexts(settingsFormInForce(form, inForce, later), later).amount_min_minutes).toBe("4");
    // Text that does not parse is kept too, for the user to finish.
    const unfinished = settingsFormEdit(SETTINGS_FORM_INITIAL, "recall_threshold", "0.", inForce);
    expect(settingsFormTexts(settingsFormInForce(unfinished, inForce, later), later).recall_threshold).toBe("0.");
  });

  it("drops an edit typed back to the text in force, which then follows a later change in force", () => {
    const edited = settingsFormEdit(SETTINGS_FORM_INITIAL, "recall_threshold", "0.8", inForce);
    const back = settingsFormEdit(edited, "recall_threshold", settingsTexts(inForce).recall_threshold, inForce);
    expect(back.edits).toEqual({});
    expect(settingsFormTexts(back, later).recall_threshold).toBe(settingsTexts(later).recall_threshold);
  });

  it("keeps an edit of the same value written otherwise, so that the field never changes under the user's typing", () => {
    // On the way from 0.85 to 0.855: "0.850" is 0.85, and dropping it would put "0.85" back in the field mid-word.
    const form = settingsFormEdit(SETTINGS_FORM_INITIAL, "recall_threshold", "0.850", inForce);
    expect(settingsFormTexts(form, inForce).recall_threshold).toBe("0.850");
    expect(settingsFormUnsaved(form, inForce)).toBe(false);
    // A refresh that leaves the settings in force as they were keeps it.
    expect(settingsFormInForce(form, inForce, { ...inForce })).toBe(form);
  });

  it("follows a change in force in a field whose edit was the value in force, before or after", () => {
    const form = settingsFormEdit(SETTINGS_FORM_INITIAL, "recall_threshold", "0.850", inForce);
    const synced = settingsFormInForce(form, inForce, later);
    expect(settingsFormTexts(synced, later).recall_threshold).toBe(settingsTexts(later).recall_threshold);
    expect(settingsFormUnsaved(synced, later)).toBe(false);
    // An edit to the value that came into force goes too; one to another value stays.
    const toLater = settingsFormEdit(settingsFormEdit(SETTINGS_FORM_INITIAL, "amount_min_minutes", "3.0", inForce), "daily_target_minutes", "25", inForce);
    expect(settingsFormInForce(toLater, inForce, later).edits).toEqual({ daily_target_minutes: "25" });
  });

  it("is unsaved while an edit differs from the setting in force or does not parse, and not once it is in force", () => {
    expect(settingsFormUnsaved(SETTINGS_FORM_INITIAL, inForce)).toBe(false);
    const form = settingsFormEdit(SETTINGS_FORM_INITIAL, "amount_min_minutes", "3", inForce);
    expect(settingsFormUnsaved(form, inForce)).toBe(true);
    expect(settingsFormUnsaved(form, later)).toBe(false);
    expect(settingsFormUnsaved(settingsFormEdit(SETTINGS_FORM_INITIAL, "recall_threshold", "high", inForce), inForce)).toBe(true);
  });
});

describe("the settings form's state", () => {
  const said: SettingsForm = { edits: { amount_min_minutes: "3" }, message: "test message", leaveAsked: true, saved: true };

  it("drops what it said, and the request to leave, on any edit", () => {
    const form = settingsFormEdit(said, "daily_target_minutes", "25", inForce);
    expect(form).toEqual({ edits: { amount_min_minutes: "3", daily_target_minutes: "25" }, message: undefined, leaveAsked: false, saved: false });
  });

  it("says it saved once a Save has landed with nothing left unsaved, and keeps what is still unsaved otherwise", () => {
    const form = settingsFormEdit(SETTINGS_FORM_INITIAL, "amount_min_minutes", "3", inForce);
    expect(settingsFormSaved(form, later)).toEqual({ ...SETTINGS_FORM_INITIAL, saved: true });
    expect(settingsFormSaved(form, inForce)).toBe(form);
  });
});
