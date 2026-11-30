// The Settings page's form: the user's edits, kept apart from the settings in force, and where saving them stands. Pure transitions; the app model holds the record (`settingsForm`) and runs the commands.

import type { StatusSettings } from "./generated/ipc";
import { SETTINGS_FIELDS, type SettingsKey, type SettingsTexts, settingsFieldValue, settingsParse, settingsTexts } from "./home-model";

/** The user's edits: a field's text while it is not the in-force text, and nothing for a field left as it is. */
export type SettingsEdits = Readonly<Partial<Record<SettingsKey, string>>>;

export type SettingsForm = {
  readonly edits: SettingsEdits;
  /** Why the last Save sent nothing, or the core's refusal of it as the user's; until the next edit or Save. */
  readonly message: string | undefined;
  /** Back was pressed with unsaved changes: the page warns while they are still unsaved. */
  readonly leaveAsked: boolean;
  /** The last Save landed, its settings in force on screen; until the next edit or Save. */
  readonly saved: boolean;
};

/** The form as the page opens it, and as leaving the page leaves it. */
export const SETTINGS_FORM_INITIAL: SettingsForm = { edits: {}, message: undefined, leaveAsked: false, saved: false };

/** What the form says when Save is pressed with nothing to send. */
export const SETTINGS_UNCHANGED_TEXT = "Nothing changed.";

/** What the save bar says once a Save has landed. */
export const SETTINGS_SAVED_TEXT = "Saved.";

/** The text each field shows: the user's where they edited it, the setting in force's elsewhere, so that a change in force (from a sync, say) shows in every field left alone. */
export function settingsFormTexts(form: SettingsForm, current: StatusSettings): SettingsTexts {
  return { ...settingsTexts(current), ...form.edits };
}

/** Whether leaving the form would lose something: an edit to another value than the one in force, or text that does not parse. */
export function settingsFormUnsaved(form: SettingsForm, current: StatusSettings): boolean {
  return settingsParse(settingsFormTexts(form, current), current).kind !== "unchanged";
}

/** The form once the user has typed `text` into `key`'s field: editing on, they are no longer asking to leave, and what the form said of the last Save no longer stands. An edit is dropped when it is the in-force text exactly, so that the field follows the setting in force again; the same value written otherwise ("0.850") is kept, as dropping it would rewrite the field under the user's typing. */
export function settingsFormEdit(form: SettingsForm, key: SettingsKey, text: string, current: StatusSettings): SettingsForm {
  const { [key]: _dropped, ...others } = form.edits;
  return { edits: text === settingsTexts(current)[key] ? others : { ...others, [key]: text }, message: undefined, leaveAsked: false, saved: false };
}

/** The form once the settings in force went from `previous` to `next`: an edit whose value is either was not unsaved, and is dropped so that its field follows the new value. Nothing is dropped while the settings stay as they were, so a refresh never rewrites a field under the user's typing. */
export function settingsFormInForce(form: SettingsForm, previous: StatusSettings, next: StatusSettings): SettingsForm {
  if (SETTINGS_FIELDS.every((field) => previous[field.key] === next[field.key])) {
    return form;
  }
  const edits: Partial<Record<SettingsKey, string>> = {};
  for (const field of SETTINGS_FIELDS) {
    const text = form.edits[field.key];
    if (text === undefined) {
      continue;
    }
    const value = settingsFieldValue(field.key, text, next);
    if (value !== previous[field.key] && value !== next[field.key]) {
      edits[field.key] = text;
    }
  }
  return { ...form, edits };
}

/** The form once a Save has landed and the status after it is read: the edits go once nothing is left unsaved, and the form says it saved. */
export function settingsFormSaved(form: SettingsForm, current: StatusSettings): SettingsForm {
  return settingsFormUnsaved(form, current) ? form : { ...SETTINGS_FORM_INITIAL, saved: true };
}
