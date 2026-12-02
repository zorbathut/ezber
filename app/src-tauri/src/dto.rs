//! What crosses the IPC boundary: the request and response type of every command, defined here once. The TypeScript types (ts-rs) and the JSON Schemas (schemars) the front end validates every response against are generated from these (see `generate`), so nothing is listed twice.
//!
//! Conventions, which `generate` relies on: every type rejects unknown fields (the tagged unions, which are only ever responses, through `schemars(deny_unknown_fields)`, since ts-rs does not read serde's on an enum); an `Option` field is left out when absent, never `null` (TypeScript `field?: T`); a response that may be absent is a tagged union, not an `Option`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Whether an error is the user's to act on (`user`), a review step the session was not ready for (`transition`: the front end out of step with the core), or a bug (`internal`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    User,
    Transition,
    Internal,
}

/// A failed command, as the front end receives it. `code` is stable; `message` is for people.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ErrorReport {
    pub kind: ErrorKind,
    pub code: String,
    pub message: String,
}

impl From<&shuhari_core::Error> for ErrorReport {
    fn from(error: &shuhari_core::Error) -> ErrorReport {
        let report = error.report();
        let kind = match report.kind.as_str() {
            "user" => ErrorKind::User,
            "transition" => ErrorKind::Transition,
            "internal" => ErrorKind::Internal,
            other => {
                return ErrorReport {
                    kind: ErrorKind::Internal,
                    code: report.code,
                    message: format!(
                        "{} (the core reported an error kind {other:?} this app does not know)",
                        report.message
                    ),
                };
            }
        };
        ErrorReport {
            kind,
            code: report.code,
            message: report.message,
        }
    }
}

impl From<shuhari_core::Error> for ErrorReport {
    fn from(error: shuhari_core::Error) -> ErrorReport {
        ErrorReport::from(&error)
    }
}

impl ErrorReport {
    /// An error of the app itself (not the core's), with its stable code.
    pub fn app(kind: ErrorKind, code: &str, message: impl Into<String>) -> ErrorReport {
        ErrorReport {
            kind,
            code: code.to_string(),
            message: message.into(),
        }
    }

    /// A bug: a request no honest front end sends, or a broken invariant of the app.
    pub fn internal(message: impl Into<String>) -> ErrorReport {
        ErrorReport::app(ErrorKind::Internal, "internal", message)
    }
}

/// Facts about the running app that the front end needs at start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct AppInfo {
    pub version: String,
    /// The data directory in use.
    pub data_dir: String,
    /// The Anki collection to suggest when nothing has been imported yet: the Flatpak install's first profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection_path_default: Option<String>,
    /// Whether this is a development build.
    pub debug: bool,
    /// The self-drive script to run (development builds only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selfdrive: Option<String>,
    /// Problems found at start that did not stop it.
    pub warnings: Vec<String>,
}

/// A media file to play, by name, with the URL the media scheme serves it at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaSound {
    pub name: String,
    pub url: String,
}

/// An event an action appended. `warnings` are problems after the write (the session's state not following it, a backup that failed): the event stands, but the user is told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventWritten {
    pub event_id: String,
    pub kind: String,
    pub time_ms: i64,
    pub warnings: Vec<String>,
}

// Import

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct ImportRunRequest {
    /// The collection file, e.g. `…/Anki2/User 1/collection.anki2`.
    pub collection_path: String,
    /// Replace everything as an `over-deck-import` answer showed it: the import is then refused (`anki-import-replace-changed`) unless the import in force and the cards it would drop are still those. Absent, an import over a deck import is answered `over-deck-import`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<ImportReplaceShown>,
}

/// What an `over-deck-import` answer showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportReplaceShown {
    pub import_event_id: String,
    pub cards_dropped: u64,
}

/// What importing an Anki collection did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ImportRunOutcome {
    Imported {
        run: Box<ImportRun>,
    },
    /// Not imported: the import in force is the deck import `import_event_id`, and the collection would drop `cards_dropped` cards it brought; `message` is the core's. Importing again with `replace` set to these imports it.
    OverDeckImport {
        import_event_id: String,
        cards_dropped: u64,
        message: String,
    },
}

/// One import as its event recorded it. The media and later fields are absent from imports made by versions that did not record them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct ImportSummary {
    pub event_id: String,
    /// Whether this device made the import; one made on another device names a collection path of that device.
    pub made_here: bool,
    pub time_ms: i64,
    pub source_path: String,
    pub snapshot_sha256: String,
    pub rows_cards: u64,
    pub rows_notes: u64,
    pub rows_revlog: u64,
    pub revlog_new: u64,
    pub revlog_changed: u64,
    pub revlog_vanished: u64,
    pub revlog_reappeared: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_dir_present: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_files: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_referenced: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_missing: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_skipped: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_stored_new: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_unsupported: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts_kept: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts_dropped: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_cards_left: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_decks_missing: Option<u64>,
    /// Present for a deck import: `source_path` is then the package's path, and the media are the earlier import's with the package's added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_import: Option<ImportSummaryDeck>,
}

/// What a deck import recorded beside what every import does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportSummaryDeck {
    pub package_file_name: String,
    pub remove_missing: bool,
    /// Decks it created (and so handed over).
    pub decks_created: u64,
    pub notes_added: u64,
    pub notes_changed: u64,
    pub notes_removed: u64,
    pub cards_added: u64,
    pub cards_removed: u64,
    pub notetypes_added: u64,
    pub notetypes_changed: u64,
}

/// What became of the collection's file: stored as a new snapshot, identical to one already stored, or replacing a damaged copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ImportSnapshot {
    New,
    Existing,
    Replaced,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportRun {
    pub summary: ImportSummary,
    pub snapshot: ImportSnapshot,
    pub warnings: Vec<String>,
}

// Deck import

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeckImportPreviewRequest {
    /// The deck package, an `.apkg` file.
    pub package_path: String,
    /// Remove the cards of the merged decks that the package does not hold.
    pub remove_missing: bool,
}

/// A deck import to run, with what identifies the preview it was shown as: it is refused when the package or the import it merges into is no longer the one previewed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct DeckImportRunRequest {
    pub package_path: String,
    pub remove_missing: bool,
    /// The previewed package's SHA-256.
    pub package_sha256: String,
    /// The import the preview merged into; absent when the store had none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_import_event_id: Option<String>,
}

/// Where a package deck goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DeckImportDeckState {
    /// The collection lacks it: created, and handed over to Shuhari.
    Created,
    /// It exists and Shuhari schedules it.
    HandedOver,
    /// It exists and is not handed over: Shuhari does not schedule its cards until it is.
    NotHandedOver,
    /// The collection lacks it and no card is added to it: not created.
    NotCreated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct DeckImportPlanDeck {
    pub package_deck_id: i64,
    /// The collection's deck it maps to; absent for one not created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_id: Option<i64>,
    pub name: String,
    pub state: DeckImportDeckState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct DeckImportPlanNotetype {
    pub id: i64,
    /// Its name in the merged collection.
    pub name: String,
    /// The package's name for it, when another note type has that name and so it is not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_name_unused: Option<String>,
    /// Cards of the collection outside the package that use it.
    pub cards_other: u64,
}

/// A card of a merged deck that the package does not hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeckImportCardMissing {
    pub card_id: String,
    /// Its question as short plain text.
    pub question: String,
}

/// What a deck import does or would do, as the core planned it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct DeckImportPlan {
    /// The package's path, as the request gave it.
    pub package_path: String,
    pub package_file_name: String,
    pub package_sha256: String,
    /// The import merged into; absent when the store has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_import_event_id: Option<String>,
    pub remove_missing: bool,
    pub decks: Vec<DeckImportPlanDeck>,
    pub notetypes_added: Vec<DeckImportPlanNotetype>,
    pub notetypes_changed: Vec<DeckImportPlanNotetype>,
    pub notes_added: u64,
    pub notes_changed: u64,
    pub notes_removed: u64,
    pub cards_added: u64,
    pub cards_removed: u64,
    /// The first of the cards missing from the package, by id; removed with `remove_missing`, kept otherwise.
    pub cards_missing: Vec<DeckImportCardMissing>,
    /// How many more are missing than listed.
    pub cards_missing_more: u64,
    /// Cards outside the package that change between shown and not shown, because a note type was replaced.
    pub cards_support_changed: u64,
    pub media_added: u64,
    /// The package's own review log rows, which a deck import does not import.
    pub revlog_not_imported: u64,
}

/// A preview of a deck import: nothing was written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum DeckImportPreview {
    /// The import would change what the plan says.
    Changes { plan: DeckImportPlan },
    /// The package changes nothing in the collection.
    Nothing { plan: DeckImportPlan },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum DeckImportRun {
    /// Recorded as an import, with a handover of each deck it created.
    Imported {
        summary: Box<ImportSummary>,
        plan: DeckImportPlan,
        warnings: Vec<String>,
    },
    /// The package changes nothing; nothing was written.
    Nothing { plan: DeckImportPlan },
}

/// The deck package the user picked in the system's file dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum DeckPackageChosen {
    Chosen {
        path: String,
    },
    /// The dialog was closed without a file.
    Cancelled,
}

// Status

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaSkipped {
    pub name: String,
    pub kind: MediaSkipKind,
}

/// Why a media folder entry was not stored. `unknown` is a kind a later version recorded; the manifest reader does not keep its word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MediaSkipKind {
    /// A symbolic link: never followed.
    Symlink,
    Directory,
    /// A socket, pipe, device or anything else that is not a regular file.
    Other,
    NameNotUtf8,
    Unknown,
}

/// The latest import's media, from its manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusMedia {
    pub files: u64,
    pub bytes: u64,
    /// Absent when the manifest does not say (format 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referenced: Option<u64>,
    pub missing: Vec<String>,
    pub skipped: Vec<MediaSkipped>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusUnsupported {
    pub reason: String,
    pub cards: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusDeck {
    pub deck_id: i64,
    /// As Anki shows it, components joined by `::`.
    pub name: String,
    pub filtered: bool,
    pub cards: u64,
    /// Suspended in Anki now.
    pub suspended: u64,
    pub unsupported: u64,
    /// Cards Shuhari schedules; 0 unless handed over.
    pub eligible: u64,
    /// When the deck was first handed over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_over_ms: Option<i64>,
    /// When its suspensions were last refreshed, if they have been since the handover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refreshed_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusCardLeft {
    pub card_id: String,
    pub deck_id: i64,
    /// The deck it is in now; absent when it is no longer in the collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_deck_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusModel {
    pub event_id: String,
    pub time_ms: i64,
    pub source: ModelSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_cutoff_ms: Option<i64>,
    /// Reviews answered after its data cutoff, stuck presses and guesses included.
    pub reviews_after_cutoff: u64,
    /// The training seed; of several tried, the one chosen. Absent for the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// How many seeds were tried, and the chosen fit's mean log loss over the reviews it was trained on; absent where the source does not say (and for the defaults, which were not trained).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub training_targets: Option<u64>,
    /// For a frozen file made after its snapshot had been analysed: the file's reason, so that it is not taken for a pre-registered check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_after_analysis: Option<String>,
    /// For a fit: whether the app started it by itself, and whether, as an automatic first fit, it was chosen as the lowest loss of the kind whose recall keeps falling rather than the lowest of all (`shuhari_core::model_source::model_fit_choose`).
    pub automatic: bool,
    pub chosen_by_kind: bool,
    /// What the model says about fixed histories and the eligible cards; absent, with `fingerprint_problem` saying why, if it gives a fixed history no memory state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<StatusModelFingerprint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint_problem: Option<String>,
    /// The latest refit that kept this model, if one has since it was adopted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<StatusModelKept>,
    /// The model this one replaced, if a usable one was in use before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<StatusModelReplaced>,
}

/// Which of the two kinds of fit a model is, named for what it predicts (see `shuhari_core::model_fingerprint::ModelFitKind`). `other` carries a word a later version wrote in the log; a kind this version works out is never `other`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ModelKind {
    RecallKeepsFalling,
    RecallLevelsOff,
    Other(String),
}

/// When a made-up card's recall falls below a threshold, as time after its last review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ModelDue {
    /// Below it straight after the review.
    AlreadyBelow,
    After {
        elapsed_ms: u64,
    },
    /// Not within `horizon_ms`.
    NotWithin {
        horizon_ms: u64,
    },
}

/// A model's fingerprint (see `shuhari_core::model_fingerprint`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusModelFingerprint {
    /// Predicted recall `recall_after_ms` after the second of two passes `two_passes_gap_ms` apart, and the kind of fit read off it.
    pub recall_after_two_passes: f32,
    pub recall_after_ms: i64,
    pub two_passes_gap_ms: i64,
    pub kind: ModelKind,
    /// When a card passed on first sight falls below the settings' recall threshold.
    pub first_good_due: ModelDue,
    /// When a made-up mature card that lapses falls below `lapse_threshold` after the lapse.
    pub lapse_due: ModelDue,
    pub lapse_threshold: f32,
    /// Reviews a day projected over the next `workload_days` days for the `workload_cards` eligible cards with a history, assuming every review is passed: for comparing models, not a forecast. `workload_cards_unusable` are cards the model gives no memory state; `workload_cards_capped` are counted only up to the cap.
    pub reviews_per_day: f64,
    pub workload_days: u64,
    pub workload_cards: u64,
    pub workload_cards_unusable: u64,
    pub workload_cards_capped: u64,
}

/// Another model's fingerprint over the same cards, and what is large enough to point out in the change between it and the model in use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusModelComparison {
    pub fingerprint: StatusModelFingerprint,
    pub kind_changed: bool,
    pub workload_change_large: bool,
    pub first_good_due_change_large: bool,
    /// Any of the three.
    pub flagged: bool,
}

/// A refit that kept the model in use: no fit beat it, on the same reviews, by the margin for their kinds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusModelKept {
    pub event_id: String,
    pub time_ms: i64,
    pub seed_count: u64,
    pub best_seed: u64,
    pub best_loss: f64,
    pub best_kind: ModelKind,
    pub incumbent_loss: f64,
    pub incumbent_kind: ModelKind,
    pub margin_same_kind: f64,
    pub margin_other_kind: f64,
    pub training_targets: u64,
    /// Whether the app started the refit by itself, and whether it kept the model in use only because an automatic refit never switches from the kind whose recall keeps falling to the one that levels off (`shuhari_core::model_source::model_fit_choose`).
    pub automatic: bool,
    pub kind_guard: bool,
    /// The best fit compared with the model in use (from the model in use to it); absent, with `comparison_problem` saying why, if it cannot be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<StatusModelComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_problem: Option<String>,
}

/// The model the model in use replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusModelReplaced {
    pub event_id: String,
    pub time_ms: i64,
    pub source: ModelSource,
    /// It compared with the model in use (from it to the model in use); absent, with `comparison_problem` saying why, if it cannot be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<StatusModelComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_problem: Option<String>,
}

/// Where the model's parameters came from. `other` carries a word a later version wrote, as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ModelSource {
    /// Fitted by Shuhari to the store's reviews.
    Fit,
    /// A research package frozen file.
    FrozenFile,
    /// The library's default parameters.
    Default,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusSettings {
    pub recall_threshold: f32,
    pub reshow_gap_ms: i64,
    pub learning_confirm: LearningConfirm,
    /// The usefulness indicator's settings (see `shuhari_core::settings::Settings`).
    pub amount_min_minutes: f64,
    pub amount_max_minutes: f64,
    /// A multiple of the indicator's reference rate, not a rate.
    pub urgent_reference_multiple: f64,
    pub daily_target_minutes: f64,
    pub efficiency_good: f64,
    pub efficiency_fair: f64,
    pub efficiency_low: f64,
    /// How many reviews the last fit attempt has not seen make the app refit the model by itself; 0 for no refits, though a first fit is still made while no fitted model is in use.
    pub refit_after_reviews: u64,
    /// The settings events the scheduler's and the indicator's values come from; absent for the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduler_event_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indicator_event_id: Option<String>,
}

/// How a new card's confirmation delay is chosen (`shuhari_core::event::EventLearningConfirm`): randomised per card, or fixed at a minute or ten. A closed set: the settings in force hold only words this version knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
pub enum LearningConfirm {
    #[serde(rename = "randomised")]
    Randomised,
    #[serde(rename = "1m")]
    Fixed1m,
    #[serde(rename = "10m")]
    Fixed10m,
}

/// An event of the log this version skips, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventSkipped {
    pub event_id: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventUnreadable {
    pub seq: i64,
    pub event_id: String,
    pub kind: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CardProblem {
    pub card_id: String,
    pub reason: String,
}

/// A review event left out of the histories.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct CardNotice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    pub event_id: String,
    pub reason: String,
}

/// A card time after the moment of a decision: a clock that stepped back, or a device with a wrong clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SchedulerAnomaly {
    pub card_id: String,
    pub kind: SchedulerAnomalyKind,
    pub time_ms: i64,
    pub now_ms: i64,
}

/// Which card time was after the decision. A closed set: the scheduler computes it now, so no word from the log reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SchedulerAnomalyKind {
    /// The card's last review is after now.
    ReviewAfterNow,
    /// The card was last shown after now.
    ShownAfterNow,
}

/// Learners not yet reviewed (`shuhari_core::scheduler::SchedulerLearners`): re-shows, confirmations and follow-ups on offer, re-shows and confirmations waiting, and the earliest moment one is on offer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct OutlookLearners {
    pub on_offer: u64,
    pub waiting: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_at_ms: Option<i64>,
}

/// The day's target and what holds new cards back (`shuhari_core::scheduler::SchedulerIntakeState`): study minutes in the last 24 hours (every showing, those of cards not yet due included, which the intake does not count: this is not the figure that holds new cards back), the minutes the cards in their first day still cost, whether new cards come by themselves, how many fit, and when they come again if not now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct OutlookIntake {
    pub study_minutes: f64,
    pub target_minutes: f64,
    pub learning_cards: u64,
    pub learning_minutes: f64,
    pub admitted: bool,
    pub new_fit: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admits_at_ms: Option<i64>,
    /// What the cheapest first day among the new cards out of their re-show gap costs; absent with none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cheapest_minutes: Option<f64>,
}

/// The usefulness indicator's level (`shuhari_core::indicator::IndicatorLevel`): the owner's five, and `below-good` while the three lowest cannot be told apart (the efficiency of work not due is not estimated). A closed set: the core computes it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum IndicatorLevel {
    WorkNow,
    GoodTime,
    TakeItOrLeaveIt,
    TimeToBurn,
    Stop,
    BelowGood,
}

/// The minimum amount of work a level below work now was read against (`shuhari_core::indicator::IndicatorMinimum`): the setting's (`Indicator::amount_min_minutes`), to decide whether to start, as Home reads it; or none, while reviewing, as each card and the nothing-due screen carry it. A closed set: the core computes it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum IndicatorMinimum {
    Setting,
    Zero,
}

/// Due work and early work at a cut-off, against the minimum in force (`shuhari_core::indicator::IndicatorReasonSum`): `total_minutes` is the sum the rule read, to be shown beside the minimum. With no efficiency estimate there is no early work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorReasonSum {
    pub due_minutes: f64,
    pub cutoff: f64,
    pub early_minutes: f64,
    pub total_minutes: f64,
}

/// Why new cards do not make a good time, below one (`shuhari_core::indicator::IndicatorReasonNew`): no unseen card on offer, a daily target of 0, the cheapest new card's first day more than the whole target, the target used (new cards again at `admits_at_ms` if no more study comes; absent when the target leaves no room for one even then), or the new cards that fit (perhaps none) falling short of the minimum.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum IndicatorReasonNew {
    NoneUnseen,
    TargetZero,
    TooDear {
        first_day_minutes: f64,
        target_minutes: f64,
    },
    TargetUsed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        admits_at_ms: Option<i64>,
    },
    Short {
        minutes: f64,
    },
}

/// Early work of the guessable kind left out at the cut-off a reason below a good time says fell short (`minutes`), and the level counting the guessable kind would give, when higher (`shuhari_core::indicator::IndicatorReasonGuessable`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct IndicatorReasonGuessable {
    pub minutes: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raise: Option<IndicatorReasonRaise>,
}

/// The level counting the guessable kind would give, the cut-off it would be reached at, and the guessable minutes there (`shuhari_core::indicator::IndicatorReasonRaise`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorReasonRaise {
    pub level: IndicatorLevel,
    pub cutoff: f64,
    pub minutes: f64,
}

/// Why the level is what it is and not the one above (`shuhari_core::indicator::IndicatorReason`), with the numbers the rule read; the core decides every case, and the front end only puts it in words. `minimum_minutes` is the minimum in force (0 while reviewing, as `minimum` says). `guessable` is the early work left out at `short`'s cut-off as it could be answered by guessing, when there is any.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum IndicatorReason {
    /// Urgent work of at least `urgent_minutes_min` (`urgent`), due work over the maximum (`over_maximum`), or both.
    WorkNow {
        urgent: bool,
        urgent_minutes: f64,
        urgent_minutes_min: f64,
        over_maximum: bool,
        due_minutes: f64,
        maximum_minutes: f64,
    },
    /// Due and early work at the good cut-off reach the minimum (`due`), new cards that fit do (`new_minutes`), or both; and why not work now, with whether urgency could be judged (`urgent_judged`: the reference rate is known).
    GoodTime {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<IndicatorReasonSum>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_minutes: Option<f64>,
        urgent_judged: bool,
        urgent_minutes: f64,
        urgent_minutes_min: f64,
        due_minutes: f64,
        maximum_minutes: f64,
    },
    /// `reached` at the fair cut-off reaches the minimum; `short` at the good one does not.
    TakeItOrLeaveIt {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        reached: IndicatorReasonSum,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        guessable: Option<IndicatorReasonGuessable>,
    },
    /// `reached` at the low cut-off reaches the minimum; `short` at the fair one does not.
    TimeToBurn {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        reached: IndicatorReasonSum,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        guessable: Option<IndicatorReasonGuessable>,
    },
    /// `short` at the low cut-off does not reach the minimum.
    Stop {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        guessable: Option<IndicatorReasonGuessable>,
    },
    /// Due work alone (`short`) does not reach the minimum, and with no efficiency estimate the three levels below a good time are not told apart.
    BelowGood {
        minimum: IndicatorMinimum,
        minimum_minutes: f64,
        short: IndicatorReasonSum,
        new: IndicatorReasonNew,
    },
}

/// Cards left unfinished (`shuhari_core::indicator::IndicatorUnfinished`), shown beside the level: lapse returns on offer, failed earlier and due back, and cards in their first day, each with its minutes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorUnfinished {
    pub returns_cards: u64,
    pub returns_minutes: f64,
    pub first_day_cards: u64,
    pub first_day_minutes: f64,
}

/// Returning cards waiting (lapse returns, re-shows, confirmations), and when the first comes back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorReturning {
    pub cards: u64,
    pub first_at_ms: i64,
}

/// What a reference (the reference rate of urgency, or the reference minute of efficiency) was taken over (`shuhari_core::indicator::IndicatorReferenceKind`): the collection's cards, or the efficiency table's grid states, the model's own, when the collection had only `collection_cards` (fewer than `collection_min`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ReferenceOver {
    Collection,
    ModelGrid {
        collection_cards: u64,
        collection_min: u64,
    },
}

/// Why there is no reference rate (`shuhari_core::indicator::IndicatorReferenceUnknown`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ReferenceUnknownWhy {
    /// Fewer than the `cards_min` it needs.
    TooFew,
    /// The median is not positive, as at a threshold so high that a review when due mostly loses memory: a cut-off from it would make every due card urgent.
    NotPositive { median: f64 },
}

/// The reference rate the urgent cut-off is a multiple of: the median over `cards` cards (or grid states, as `over` says), with the cut-off it gives (the rate at or above which a due card is urgent), or unknown and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum IndicatorReference {
    Known {
        u_ref: f64,
        cards: u64,
        urgent_cutoff: f64,
        over: ReferenceOver,
    },
    /// No reference rate, so nothing is judged urgent.
    Unknown {
        cards: u64,
        cards_min: u64,
        over: ReferenceOver,
        why: ReferenceUnknownWhy,
    },
}

/// Cards not due of one kind at or above an efficiency cut-off, and their expected minutes (`shuhari_core::indicator::IndicatorBand`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorBand {
    pub cutoff: f64,
    pub cards: u64,
    pub minutes: f64,
}

/// Why the efficiency table for the model and settings in use is not ready (`shuhari_core::efficiency::EfficiencyNotReady`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EfficiencyNotReadyWhy {
    /// None has been built.
    Absent,
    /// The one there was built for another model or settings.
    Stale,
    /// The one there cannot be read.
    Unreadable,
    /// None can be built for these settings.
    Unsupported,
}

/// The model's estimate of the efficiency of work not due (`shuhari_core::indicator::IndicatorEfficiency`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum IndicatorEfficiency {
    /// Not estimated: the table is not ready; `detail` says why in words.
    NotReady {
        why: EfficiencyNotReadyWhy,
        detail: String,
    },
    /// The table is ready, but what `over` says gives no reference minute; `detail` says why.
    Unreferenced {
        grid_states: u64,
        over: ReferenceOver,
        detail: String,
    },
    /// Estimated, relative to the reference minute (card-days a minute of a review at the threshold, pooled over `reference_states` states as `over` says): the cards not of the guessable kind at the good, fair and low cut-offs (each band holds the ones above it), and those of the guessable kind at the low one, left out as they could be answered by guessing; `guessable_common` says when an answer is common enough in its deck for that.
    Ready {
        reference: f64,
        reference_states: u64,
        over: ReferenceOver,
        grid_states: u64,
        good: IndicatorBand,
        fair: IndicatorBand,
        low: IndicatorBand,
        guessable: IndicatorBand,
        guessable_common: GuessableCommon,
    },
}

/// When a card's answer is common in its deck, one of the conditions of the guessable kind (`shuhari_core::guessable::GuessableShare::common`): on at least `share_cards` in every `share_of` of the deck's cards with an answer, in a deck of at least `deck_answered_min` of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuessableCommon {
    pub share_cards: u64,
    pub share_of: u64,
    pub deck_answered_min: u64,
}

/// A deck's cards not yet seen, how long they last at the last `rate_days` days' intake (absent when none were introduced then), and what its new card costs on its first day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct IndicatorDeck {
    pub deck_id: i64,
    pub name: String,
    pub cards_left: u64,
    pub introduced_recent: u64,
    pub rate_days: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days_left: Option<f64>,
    /// What a new card of the deck costs on its first day, in minutes (`deck_cost::DeckCost`), the first days (learning runs) that rests on (none: the collection's figure), and whether they are few enough that it is a rough estimate.
    pub first_day_minutes: f64,
    pub first_days: u64,
    pub first_day_rough: bool,
    /// Why its new cards out of their re-show gap do not come by themselves, when that is their own first day's cost (`shuhari_core::indicator::IndicatorDeckHeld`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<IndicatorDeckHeld>,
}

/// A deck's first day costing more than the room the target leaves now, or than the whole target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum IndicatorDeckHeld {
    Room {
        first_day_minutes: f64,
        room_minutes: f64,
    },
    Target {
        first_day_minutes: f64,
        target_minutes: f64,
    },
}

/// Where the expected answer seconds come from: the owner's medians, or a default with too few answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AnswerSecondsSource {
    Measured,
    Default,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorAnswerSeconds {
    pub recalled: f64,
    pub not_recalled: f64,
    pub source: AnswerSecondsSource,
    pub observations_recalled: u64,
    pub observations_not_recalled: u64,
    /// Fewer observations than this, and the default is used.
    pub observations_min: u64,
}

/// What the usefulness indicator says for the scheduler's own choice now (`shuhari_core::indicator::Indicator`), with the numbers behind it. Minutes are of work at the expected minutes per card; rates are card-days per minute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct Indicator {
    pub now_ms: i64,
    pub level: IndicatorLevel,
    /// Why the level is what it is and not the one above.
    pub reason: IndicatorReason,
    /// Shown beside the level, whatever it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<IndicatorUnfinished>,
    /// Shown beside whatever level applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returning_soon: Option<IndicatorReturning>,
    /// The cards on offer for the scheduler's own choice that are due, returning or new.
    pub on_offer_cards: u64,
    /// The cards on offer for the scheduler's own choice that are not yet due, which it offers after all of those.
    pub not_due_cards: u64,
    pub memory_saving_minutes: f64,
    pub memory_saving_cards: u64,
    /// The setting's minimum, whatever `minimum` says the level was read against.
    pub amount_min_minutes: f64,
    pub amount_max_minutes: f64,
    pub minimum: IndicatorMinimum,
    pub urgent_minutes: f64,
    pub urgent_cards: u64,
    /// At least this much urgent work makes it time to work now.
    pub urgent_minutes_min: f64,
    pub reference: IndicatorReference,
    /// New cards the day's target admits now, at a new card's first-day minutes each.
    pub new_fit_cards: u64,
    pub new_fit_minutes: f64,
    /// The model's estimate of the efficiency of work not due, which tells the three lowest levels apart; or why there is none.
    pub efficiency: IndicatorEfficiency,
    /// Card-days lost by waiting one more day, and what is held in cards' worth (recall now summed over every card with a memory); the share is absent when nothing is held.
    pub cost_day_card_days: f64,
    pub holdings_cards: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_day_share: Option<f64>,
    /// The fewest cards carrying half of that cost, and the first of them.
    pub cost_half_cards: u64,
    pub cost_half_card_ids: Vec<String>,
    /// When the next reviewed card not on offer now comes on offer, due or not; absent if none waits for a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_on_offer_ms: Option<i64>,
    /// Handed-over decks with cards not yet seen, by deck id.
    pub decks: Vec<IndicatorDeck>,
    pub answer: IndicatorAnswerSeconds,
    /// A due card on offer has been due for more than a week: the cost of the backlog rests on long-range predictions the history cannot confirm.
    pub caveat_long_range: bool,
}

/// What the scheduler would do now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum StatusOutlook {
    /// Nothing can be scheduled: nothing imported, no model, or another failure (in `error`).
    Unavailable { error: ErrorReport },
    /// A card would be put up now: `ready` cards are ready for review (lapse returns, learners and due cards on offer), or, with none, a new card or a card not yet due.
    Ready {
        now_ms: i64,
        eligible: u64,
        ready: u64,
        new_available: u64,
        learners: OutlookLearners,
        intake: OutlookIntake,
        /// When the next returning card not yet on offer comes (a learner, a confirmation, a follow-up, a lapse return): Home reads the status again then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        returning_next_at_ms: Option<i64>,
        anomalies: Vec<SchedulerAnomaly>,
        cards_excluded: u64,
        indicator: Indicator,
    },
    /// Nothing at all to show now, due or not; `next_at_ms` is when there will be, a lapse return and a learner included, absent if never. `lapse_returns_pending` lapsed cards wait to come back, the first at `lapse_return_first_at_ms`; `learners` says how many cards in their first day wait and when the first comes; `intake` whether the day's target holds new cards back. `new_available` new cards can be asked for, whatever the target says.
    Nothing {
        now_ms: i64,
        eligible: u64,
        new_available: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_at_ms: Option<i64>,
        lapse_returns_pending: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lapse_return_first_at_ms: Option<i64>,
        learners: OutlookLearners,
        intake: OutlookIntake,
        anomalies: Vec<SchedulerAnomaly>,
        cards_excluded: u64,
        indicator: Indicator,
    },
}

/// Everything the home screen shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct Status {
    /// The import in force, of either kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_latest: Option<ImportSummary>,
    /// The collection file of the latest import of an Anki collection (not a deck package) this device made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anki_import_path_here: Option<String>,
    /// Deck imports merged into another collection than the one in force just before them, each as the core words it.
    pub deck_imports_stale: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<StatusMedia>,
    /// Cards of the latest import Shuhari cannot render, counted by reason, sorted by reason.
    pub unsupported: Vec<StatusUnsupported>,
    pub conflicts_kept: u64,
    pub conflicts_dropped: u64,
    pub decks: Vec<StatusDeck>,
    pub cards_left: Vec<StatusCardLeft>,
    pub decks_missing: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<StatusModel>,
    pub models_unusable: Vec<EventSkipped>,
    pub settings: StatusSettings,
    pub settings_unusable: Vec<EventSkipped>,
    pub reviews: u64,
    pub reviews_scripted: u64,
    pub cards_excluded: Vec<CardProblem>,
    /// Cards scheduled but left out of the indicator's reference rate: their value when they next come due cannot be worked out.
    pub cards_unreferenced: Vec<CardProblem>,
    pub notices: Vec<CardNotice>,
    pub events_unknown: u64,
    pub events_unreadable: Vec<EventUnreadable>,
    pub outlook: StatusOutlook,
    /// Where the app's building of the efficiency table stands.
    pub efficiency_build: EfficiencyBuild,
    /// Where fitting the model stands: the app's fit under way or last ended, and the rule for fitting by itself.
    pub model_fit: StatusModelFit,
}

/// Fitting the model: what the app's fitting is doing, and where the model stands against the rule for fitting it automatically (`shuhari_core::model_source::model_refit_due`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusModelFit {
    pub run: ModelFitRun,
    /// The last fit attempt, an attempt that kept the model in use included, or the model's load if there was none since; absent when the log has neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<ModelFitSince>,
    /// Reviews it has not seen, and rows of Anki's history imports changed since.
    pub reviews_since: u64,
    pub rows_changed_since: u64,
    pub refit_after_reviews: u64,
    pub due: ModelFitDue,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelFitSince {
    pub event_id: String,
    pub time_ms: i64,
    /// A fit attempt, not a frozen file or the defaults loaded.
    pub fit: bool,
}

/// Whether the app fits the model by itself now, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ModelFitDue {
    /// No fitted model is in use (none, or the library's defaults with no fit attempt since), and the history is enough to fit.
    First,
    /// The reviews the last attempt has not seen reached the setting.
    Reviews,
    /// Imports since the last attempt changed that many rows of Anki's history.
    Imported,
    NotDue,
    /// The setting is 0.
    Off,
    /// A fit would not train; `detail` says why, in words.
    TooLittle {
        detail: String,
    },
}

/// Who asked for a fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ModelFitRunRequest {
    Asked,
    Automatic,
}

/// What a recorded fit did: made a new fit the model in use, or kept it, because no fit was better by the margin, or because an automatic refit does not switch to the kind whose recall levels off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ModelFitOutcome {
    Adopted,
    KeptMargin,
    KeptKindGuard,
}

/// The app's fitting of the model (`model_fit_run`), since it started: in memory only, so after a restart it is idle whatever the last fit did (the log's own record of it is in `StatusModel`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum ModelFitRun {
    Idle,
    /// A fit is under way, or an automatic fit's run waits to be stored at this reading; once its job is taken, how many of its seeds are done.
    Running {
        request: ModelFitRunRequest,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seeds_done: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seeds_total: Option<u64>,
    },
    /// The last fit failed; `message` says why. After an automatic one the app does not fit by itself again until the attempt the refit rule counts from changes or as many more reviews as the setting accrue (`model_fit_run::ModelFitLatch`), or the app restarts; the button fits at any time.
    Failed {
        message: String,
    },
    /// The last fit was recorded at `time_ms`. An adopted fit not in use, because a model held from another store sorts after it, names that model (`in_use_instead`).
    Done {
        outcome: ModelFitOutcome,
        time_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        in_use_instead: Option<ModelFitInUseInstead>,
    },
}

/// The model in use in place of an adopted fit: its event, and when its writer's clock stamped it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ModelFitInUseInstead {
    pub event_id: String,
    pub time_ms: i64,
}

/// The app's building of the efficiency table for the model and settings in use, which it starts by itself whenever the table is missing, stale or unreadable (`efficiency_build`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum EfficiencyBuild {
    Idle,
    /// A build is under way on a worker thread.
    Running,
    /// The last build for these model and settings failed, or reading where their table stands did; the app's log says why. A build is tried again when they change or the app restarts.
    Failed,
}

// Decks and settings

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeckHandoverRequest {
    pub deck_id: i64,
}

/// New settings; a value left out keeps its current one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct SettingsSetRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recall_threshold: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reshow_gap_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learning_confirm: Option<LearningConfirm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_min_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_max_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgent_reference_multiple: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_target_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_good: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_fair: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_low: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refit_after_reviews: Option<u64>,
}

// Review

/// A time the window lost focus (or was hidden) while a card was up, front-end clock; `regained_ms` absent when focus had not come back by the step that reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct FocusLapse {
    pub lost_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regained_ms: Option<i64>,
}

/// "Show answer" (an unaided attempt) or "I'm stuck".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RevealButton {
    Show,
    Stuck,
}

/// Whether the scheduler picked a card to review or a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewPick {
    Review,
    New,
}

/// Why the card was picked. A closed set: the scheduler computes it now, so no word from the log reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewReason {
    /// A card lapsed in Shuhari, back after its spacing.
    LapseReturn,
    /// A card in its first day, back after its re-show gap until its first successful recall.
    Learning,
    /// A card in its first day: its one confirmation, after its delay.
    LearningConfirm,
    /// A card in its first day: its follow-up, when the hold after its confirmation ends.
    LearningFollowup,
    Due,
    New,
    /// Not yet due, its efficiency estimated (the model's estimate), and not of the guessable kind.
    Early,
    /// Not yet due, of the guessable kind (passed at its first showing, never failed on a later day, and with an answer common in its deck: on a third or more of the deck's cards with an answer, in a deck of ten or more of them), offered after every early card.
    EarlyGuessable,
    /// Not yet due, with no efficiency estimate, offered after the guessable ones.
    EarlyUnestimated,
}

/// A card put up: its question side, and what the decision was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct ReviewCard {
    pub card_id: String,
    /// A complete document for the sandboxed card frame's `srcdoc`.
    pub question_document: String,
    pub question_sounds: Vec<MediaSound>,
    pub pick: ReviewPick,
    pub reason: ReviewReason,
    /// Absent for a new card; `rank` is absent too for every card not picked as due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted_recall: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u64>,
    /// Its efficiency, the model's estimate, for a card not yet due that has one: relative to a review at the recall threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<f64>,
    /// Cards ready for review at the decision: lapse returns, learners and due cards on offer, as Home counts them.
    pub ready: u64,
    /// Whether the user's request chose the card: a new card asked for.
    pub user_override: bool,
    /// New cards other than this one that could be shown now.
    pub new_available_other: u64,
    /// What the usefulness indicator said for the scheduler's own choice at the decision.
    pub indicator: Indicator,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum ReviewNext {
    Presented {
        card: ReviewCard,
    },
    /// Nothing at all to show now, due or not: as `StatusOutlook::Nothing` says.
    Nothing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_at_ms: Option<i64>,
        new_available: u64,
        lapse_returns_pending: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lapse_return_first_at_ms: Option<i64>,
        learners: OutlookLearners,
        intake: OutlookIntake,
        indicator: Indicator,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewShownRequest {
    /// When the question frame's load event fired (one animation frame later, so it is on screen), Unix ms. The load event comes after the frame's images, so on an image card the time to think starts when the card is complete; the front end ignores a reveal pressed before it, by design.
    pub shown_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewRevealRequest {
    pub button: RevealButton,
    /// When the button was pressed, Unix ms.
    pub reveal_ms: i64,
    /// Focus lapses since the previous step.
    pub focus_lapses: Vec<FocusLapse>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewAnswer {
    pub answer_document: String,
    /// The answer's sounds, leaving out the question's.
    pub answer_sounds: Vec<MediaSound>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewGradeRequest {
    /// 1 (Again) to 4 (Easy).
    #[ts(type = "1 | 2 | 3 | 4")]
    #[schemars(range(min = 1, max = 4))]
    pub grade: u8,
    /// When the answer frame had loaded, Unix ms.
    pub answer_shown_ms: i64,
    /// When the grade was given, Unix ms.
    pub answered_ms: i64,
    /// Whether the user marked the grade as a guess.
    pub guessed: bool,
    pub focus_lapses: Vec<FocusLapse>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewContinueRequest {
    pub answer_shown_ms: i64,
    /// When the user moved on, Unix ms.
    pub continued_ms: i64,
    pub focus_lapses: Vec<FocusLapse>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct ReviewAbandonRequest {
    /// When the answer frame had loaded, if the answer is up and had loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_shown_ms: Option<i64>,
    pub focus_lapses: Vec<FocusLapse>,
}

/// What abandoning wrote: a `review-abandoned` (or, after a stuck press, the stuck review), or nothing when no card was up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ReviewAbandoned {
    Written { written: EventWritten },
    Nothing,
}

/// The last card this session reviewed, to show again for an undo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct ReviewPreviousCard {
    pub card_id: String,
    pub question_document: String,
    pub question_sounds: Vec<MediaSound>,
    pub answer_document: String,
    pub answer_sounds: Vec<MediaSound>,
    /// The review event a correction refers to.
    pub review_event_id: String,
    /// What was pressed to reveal it.
    pub reveal_button: RevealButton,
    /// The grade in force for it (a correction's, if it has been corrected this session); absent for a stuck press not corrected. Grading a stuck press replaces it for scheduling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "1 | 2 | 3 | 4")]
    #[schemars(range(min = 1, max = 4))]
    pub grade: Option<u8>,
    /// The guess mark in force for it, likewise; a stuck press is never one.
    pub guessed: bool,
}

/// The previous card, or nothing before the session's first review (in particular after a restart).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum ReviewPrevious {
    Previous { previous: ReviewPreviousCard },
    Nothing,
}

/// A new grade, a new guess mark, or both, for a review; what is left out stays as it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct ReviewCorrectRequest {
    pub review_event_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "1 | 2 | 3 | 4")]
    #[schemars(range(min = 1, max = 4))]
    pub grade: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guessed: Option<bool>,
}

// Sync

/// The settings to sync with a server, as the user typed them; checked and used as `shuhari-cli sync-setup` uses them (`shuhari_sync::account::account_join`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct SyncSetupRequest {
    pub server_url: String,
    pub user: String,
    pub password: String,
    /// The account's setup code, which only its first device gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_code: Option<String>,
}

// Never shows the password or the setup code, so that a debug print or a log cannot leak them.
impl std::fmt::Debug for SyncSetupRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncSetupRequest")
            .field("server_url", &self.server_url)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// A new password for the account, as the user typed it (twice, compared on Home); checked as `shuhari-cli sync-password` checks it (`shuhari_sync::account::account_password_change`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncPasswordChangeRequest {
    pub new_password: String,
}

// Never shows the password, so that a debug print or a log cannot leak it.
impl std::fmt::Debug for SyncPasswordChangeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncPasswordChangeRequest")
            .finish_non_exhaustive()
    }
}

/// Where this device's sync stands: its settings (never the password, the setup code, `auth` or the account's key), what is under way, and what the last round did. Not part of `Status`, which can fail on a broken store while sync is the way to repair it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct SyncState {
    pub config: SyncConfigState,
    /// Why this app does not sync, set up or not; absent when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<SyncOff>,
    /// The round under way, and how far it is; absent when none is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<SyncRoundPhase>,
    /// When the round under way started, so that one stuck on a connection that went quiet shows as such.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_since_ms: Option<i64>,
    /// Whether this store's events are being sent on their own (after an answer or another write, or as the app went to the background), not as part of a round.
    pub pushing: bool,
    /// The last round since the app started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<SyncLast>,
    /// When a round last took in everything the server held, since the app started: kept when a later round fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<i64>,
    /// The last sending on its own, if it failed and no round or sending has finished since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_failed: Option<SyncFailed>,
    /// The media the latest import's cards reference, as the last round that fetched them left them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<SyncMediaHere>,
    /// What the last round that exchanged events noticed, and the records the rounds under these settings passed over.
    pub warnings: Vec<SyncWarning>,
    /// Events of kinds this version does not know, as the last round that exchanged events counted them: a later version wrote them on another device.
    pub events_unknown: u64,
    /// Goes up each time a round has taken events in or ended, so that Home reads the status again when it changes.
    pub generation: u64,
    /// Joining the account (setting sync up, or the password entered again) or changing its password: under way, or how the last one ended, since the app started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<SyncAccount>,
    /// The server refused this device's credentials, or its key is no longer the account's (the password was changed or the account set up again elsewhere): no round or sending starts until the password is entered again.
    pub password_needed: bool,
}

/// A step on the account: joining it, or changing its password. `bug`: the failure is a bug, not something the user can act on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum SyncAccount {
    Joining,
    Joined { joined: SyncJoined },
    JoinFailed { message: String, bug: bool },
    PasswordChanging,
    PasswordChanged,
    PasswordChangeFailed { message: String, bug: bool },
}

/// How the device joined the account (`shuhari_sync::account::AccountJoined`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SyncJoined {
    /// It set the account up with the setup code: the first device.
    SetUp,
    SignedIn,
    /// The setup code was not taken (used already), and the password signed in.
    SignedInCodeRefused,
}

/// The device's sync settings (`sync.json` beside the store).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum SyncConfigState {
    None,
    /// `unencrypted`: plain HTTP to another machine (`shuhari_sync::http::server_url_check`).
    SetUp {
        server_url: String,
        user: String,
        unencrypted: bool,
    },
    /// The file is there but cannot be used (edited by hand, say); `message` says why.
    Unusable {
        message: String,
    },
}

/// Why an app does not sync. `development-build`: a development build syncs only when `SHUHARI_SYNC_ALLOW=1` allows it for the run, as its data directory is often a copy of a store set up to sync, with that store's settings and device id; `selfdrive-script`: a self-drive script other than `sync`; `selfdrive-store-set-up`: the `sync` script on a store already set up to sync, where it sets sync up itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SyncOff {
    DevelopmentBuild,
    SelfdriveScript,
    SelfdriveStoreSetUp,
}

/// How far the round under way is: exchanging events, or fetching the media the cards reference once the events are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SyncRoundPhase {
    Exchanging,
    Media,
}

/// How the last round ended. `finished`: the store holds every event the server held (its media may still be coming: `SyncState::round`); `interrupted`: a card went up while it took events in, which is normal, and the next round resumes; `failed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum SyncLast {
    Finished {
        time_ms: i64,
        counts: SyncCounts,
    },
    Interrupted {
        time_ms: i64,
        counts: SyncCounts,
    },
    Failed {
        time_ms: i64,
        message: String,
        /// Receiving stopped at an import whose snapshot or media list neither this device nor the server holds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        import_stopped: Option<SyncImportStopped>,
    },
}

/// What a round moved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncCounts {
    pub sent: u64,
    /// Events new to this store.
    pub received: u64,
    pub files_up: u64,
    pub files_down: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncImportStopped {
    pub event_id: String,
    pub file_kind: SyncFileKind,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncFailed {
    pub time_ms: i64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncMediaHere {
    pub here: u64,
    pub wanted: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SyncFileKind {
    Snapshot,
    Manifest,
    Media,
}

/// Something a round noticed that did not stop it. A file is named by its kind and its name (its SHA-256).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
pub enum SyncWarning {
    /// This device's clock and the server's differ by more than `shuhari_sync::SYNC_CLOCK_SKEW_WARN_MS`.
    ClockSkew { local_ms: i64, server_ms: i64 },
    /// Larger than a server takes, so not sent.
    FileTooLarge {
        file_kind: SyncFileKind,
        name: String,
        bytes: u64,
    },
    /// Damaged on this device (not what its name names), so not sent.
    FileDamaged {
        file_kind: SyncFileKind,
        name: String,
        detail: String,
    },
    FileRefused {
        file_kind: SyncFileKind,
        name: String,
        detail: String,
    },
    /// Needed by an import, and neither here nor on the server.
    FileLacking {
        file_kind: SyncFileKind,
        name: String,
    },
    /// Media files the cards reference that no device has sent.
    MediaAbsent { count: u64 },
    /// Media files here of another size than their list says.
    MediaDamaged { count: u64 },
    /// Fetching the media stopped; the events are in.
    MediaFailed { message: String },
    /// The media of what was received cannot be served until the app restarts.
    MediaUnserved { message: String },
    /// Records on the server no device of this account could have written (damaged, or not sealed under its key), passed over by the rounds since the app started or the settings last changed.
    RecordsUnreadable { count: u64 },
    /// Records written by a newer version of Shuhari, passed over likewise.
    RecordsNewer { count: u64 },
    /// A deck import that the events received left merged into another collection than the one in force before it, as the core words it.
    DeckImportStale { message: String },
}

// Browse

/// The most cards `browse_search` lists at once.
pub const BROWSE_LIMIT_MAX: u32 = 1_000;

/// The longest query `browse_search` takes, in characters; the search box holds no more.
pub const BROWSE_QUERY_CHARS_MAX: u32 = 1_000;

/// The cards to list: those matching every word of `query` (case aside) in their question, answer, fields, tags or deck name; every card for an empty query.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrowseSearchRequest {
    /// At most `BROWSE_QUERY_CHARS_MAX` characters.
    #[schemars(length(max = BROWSE_QUERY_CHARS_MAX))]
    pub query: String,
    /// At most this many, 1 to `BROWSE_LIMIT_MAX`.
    #[schemars(range(min = 1, max = BROWSE_LIMIT_MAX))]
    pub limit: u32,
}

/// A card's state in the listing (`card_browse::CardBrowseState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum BrowseState {
    /// Shuhari cannot show it.
    Unsupported,
    Suspended,
    /// Its deck has not been handed over: Anki schedules it.
    Anki,
    New,
    /// Reviewed before, then reset to new (Anki's "Forget"): it starts over.
    Reset,
    /// In its first day, on the scheduler's timers.
    Learning,
    /// Failed, its return pending.
    Relearning,
    /// Due when its predicted recall falls below the threshold, at `due_at_ms` (at or before now: due now); absent when not within the model's horizon.
    Scheduled {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due_at_ms: Option<i64>,
    },
    /// Reviewed, but no model is in use or its history cannot be used.
    Unscheduled,
}

/// One listed card. The question and answer are plain text, cut to 200 characters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrowseRow {
    pub card_id: String,
    pub deck: String,
    pub question: String,
    pub answer: String,
    /// Its Anki reviews and Shuhari reviews.
    pub reviews: u64,
    pub state: BrowseState,
}

/// The cards listed, and how many match, those beyond the limit included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrowseFound {
    pub rows: Vec<BrowseRow>,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrowseCardRequest {
    /// As `anki:<id>`.
    pub card_id: String,
}

/// A note field, its markup removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct BrowseField {
    /// Absent when the note type is not in the collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub text: String,
}

/// A card's two sides as the review screen shows them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrowseSides {
    /// Complete documents for the sandboxed card frame.
    pub question_document: String,
    pub answer_document: String,
    pub question_sounds: Vec<MediaSound>,
    /// Leaving out the question's.
    pub answer_sounds: Vec<MediaSound>,
}

/// What the history makes of an Anki row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BrowseAnkiRole {
    /// A graded review.
    Review,
    /// A filtered-deck review without rescheduling: not used.
    Cram,
    /// "Forget": starts the card over.
    Reset,
    /// Any other row without a grade (rescheduling): not used.
    Ungraded,
}

/// One entry of a card's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "source", rename_all = "kebab-case")]
#[schemars(deny_unknown_fields)]
#[ts(optional_fields)]
pub enum BrowseReview {
    /// An Anki revlog row: its `type` column and what the history makes of it; a grade only for a review.
    Anki {
        time_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(type = "1 | 2 | 3 | 4")]
        #[schemars(range(min = 1, max = 4))]
        grade: Option<u8>,
        kind: i64,
        role: BrowseAnkiRole,
    },
    /// A Shuhari review, with the grade and guess mark in force; no grade for a stuck press no correction graded.
    Shuhari {
        time_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(type = "1 | 2 | 3 | 4")]
        #[schemars(range(min = 1, max = 4))]
        grade: Option<u8>,
        stuck: bool,
        guessed: bool,
        corrected: bool,
    },
}

/// What the model says of a card now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct BrowsePrediction {
    pub recall_now: f32,
    /// When recall falls below the threshold; absent when not within the model's horizon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at_ms: Option<i64>,
}

/// One card in full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct BrowseCard {
    pub card_id: String,
    pub deck: String,
    /// Absent when the note type is not in the collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notetype: Option<String>,
    pub tags: Vec<String>,
    pub fields: Vec<BrowseField>,
    /// Absent when Shuhari cannot show the card; `unsupported` says why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<BrowseSides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
    pub reviews: u64,
    pub state: BrowseState,
    /// The history the model is given, by time.
    pub history: Vec<BrowseReview>,
    /// Anki rows after the card's handover that are not reviews, left out of the history.
    pub anki_rows_dropped: u64,
    /// Why the card's history cannot be used, if it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Absent with no model in use, or for a card Shuhari does not schedule or has no history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prediction: Option<BrowsePrediction>,
}

// Self-drive (development builds only)

/// The window's inner size, in logical pixels, for a script to see the page as on a phone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelfdriveWindowSizeRequest {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelfdriveSnapshotRequest {
    /// The PNG's file name stem: letters, digits, `-` and `_`.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelfdriveCloseRequest {
    /// Whether the script failed; the app then exits with status 1.
    pub failed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The search box's cap (`app/src/browse.ts`) is the command's, so that the box never holds a query the command refuses.
    #[test]
    fn the_search_box_holds_no_longer_a_query_than_browse_search_takes() {
        let page = include_str!("../../src/browse.ts");
        let line = page
            .lines()
            .find(|line| line.starts_with("export const BROWSE_QUERY_CHARS_MAX = "))
            .expect("browse.ts states its cap");
        let value: u32 = line
            .trim_start_matches("export const BROWSE_QUERY_CHARS_MAX = ")
            .trim_end_matches(';')
            .replace('_', "")
            .parse()
            .expect("the cap is a number");
        assert_eq!(value, BROWSE_QUERY_CHARS_MAX);
    }

    #[test]
    fn reason_cases_are_reasons_the_app_sends() {
        // The cases the command-line tool and Home are both held to (`app/src/test-support/indicator-reason-cases.json`): each reason must be one this type reads, every field and no other, as Home's test takes it on trust.
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../src/test-support/indicator-reason-cases.json"
        ))
        .unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let reason: IndicatorReason = serde_json::from_value(case["reason"].clone())
                .unwrap_or_else(|error| panic!("{}: {error}", case["name"]));
            // Written back, it is the case's reason: no field the type does not read, whole numbers read as numbers.
            fn numbers_as_floats(value: &serde_json::Value) -> serde_json::Value {
                match value {
                    serde_json::Value::Number(number) => {
                        serde_json::json!(number.as_f64().unwrap())
                    }
                    serde_json::Value::Object(object) => object
                        .iter()
                        .map(|(key, value)| (key.clone(), numbers_as_floats(value)))
                        .collect(),
                    other => other.clone(),
                }
            }
            assert_eq!(
                numbers_as_floats(&serde_json::to_value(&reason).unwrap()),
                numbers_as_floats(&case["reason"]),
                "{}",
                case["name"]
            );
        }
    }
}
