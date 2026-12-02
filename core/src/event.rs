//! The shapes of persisted events. A persisted format: fields are keyed by name, a field added later must be optional (`Option` with `#[serde(default)]`, or `#[serde(default)]`), and fields this version does not know are kept in `extra`, as their exact JSON text, so a typed view drops and alters nothing a newer writer put there. The same holds inside a payload: every nested object (`EventFields`, carried with `#[serde(with = "event_part")]`, `event_part_option` or `event_parts`) keeps its own unknown fields. Closed sets of words (`event_vocabulary!` types) keep a word this version does not know in their `Other` variant.
//!
//! **The reader takes anything of the right types; the rules are the writer's.** A rule across fields (a stuck press has no grade) or a range of values (a grade is 1 to 4, a threshold below 1) is checked by `EventFields::write_check` when an event is appended (`store_event::event_append`), never when one is read: a later version may relax a rule or widen a range, and its events must still load here. Whoever interprets a typed view decides what to do with a payload our writer would not have produced (see `card_history`). The one exception is a duplicate key, refused on read because which value counts would be a guess; our writer cannot produce one, nor a lone UTF-16 surrogate, which a typed `String` field refuses but `extra` keeps as text.
//!
//! **Times.** Every field named `…_ms` is a moment in Unix epoch milliseconds (UTC), except the durations `reshow_gap_ms`, the scheduler record's `lapse_return_ms`, `learning_reshow_ms`, `learning_confirm_ms` and `learning_hold_ms`, and those spelled as such. Which clock made it: a `…_received_ms` field, `decided_ms`, `abandoned_received_ms`, and the event envelope's `time_ms` are the core's injected clock when the step reached it; every other moment in a review event (`shown_ms`, `reveal_ms`, `answer_shown_ms`, `answered_ms`, `continued_ms`, the focus lapses) is the front end's own stamp of when the user saw or did the thing; a revlog-derived or `data_cutoff_ms` time is Anki's (the device that reviewed). Shuhari orders events by the envelope's `time_ms`, at one reading by the order their writer wrote them (`event_ledger::events_fold_order`), never by the other times (see `card_history`).
//!
//! The stored payload text is the truth; a typed view is a reading of it. Rows are append-only, so a typed view is never written back over a row; `event_payload_write` exists for new rows and to show that a view reproduces what it read.
//!
//! To add a kind: a payload struct with an `#[serde(skip)] extra: EventExtra` field and an optional `client`, an `EventFields` impl and an `event_payload!` line naming its kind, and a variant in `EventBody` matched in `EventBody::parse`. A nested object type gets the `extra` field and an `EventFields` impl too.

use std::collections::{BTreeSet, HashSet};
use std::fmt;

use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

use crate::scheduler::{
    SCHEDULER_CONFIRM_ARM_PROBABILITY, SCHEDULER_PACED_NAME, SchedulerConfirmArm,
};
use crate::settings::Settings;

/// Fields an object carries that this version does not know: each name with its value's JSON text exactly as stored, in stored order.
#[derive(Clone, Debug, Default)]
pub struct EventExtra {
    entries: Vec<(String, Box<RawValue>)>,
}

impl EventExtra {
    /// The JSON text of the named field, as stored.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.get())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

impl PartialEq for EventExtra {
    fn eq(&self, other: &EventExtra) -> bool {
        self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .zip(&other.entries)
                .all(|((a, x), (b, y))| a == b && x.get() == y.get())
    }
}

/// A JSON object of a persisted event, at the top of a payload or nested in one, that keeps the fields this version does not know.
pub trait EventFields: Serialize + DeserializeOwned {
    fn extra(&self) -> &EventExtra;
    fn extra_mut(&mut self) -> &mut EventExtra;

    /// What our writer refuses to write: rules across fields and ranges of values. Never applied on reading. A parent checks its nested objects.
    fn write_check(&self) -> Result<(), String> {
        Ok(())
    }
}

/// A known event payload. `KIND` is the text stored in the event's `kind` column.
pub trait EventPayload: EventFields + Clone {
    const KIND: &'static str;

    /// The program that wrote the event; the store fills it in on append.
    fn client_mut(&mut self) -> &mut Option<EventClient>;
}

/// The writer's verdict on a payload: what `store_event::event_append` refuses.
pub fn event_write_check<P: EventFields>(payload: &P) -> Result<(), String> {
    payload.write_check()
}

macro_rules! event_fields_plain {
    ($($type:ty),* $(,)?) => {$(
        impl EventFields for $type {
            fn extra(&self) -> &EventExtra {
                &self.extra
            }

            fn extra_mut(&mut self) -> &mut EventExtra {
                &mut self.extra
            }
        }
    )*};
}

macro_rules! event_fields_checked {
    ($type:ty, $check:expr) => {
        impl EventFields for $type {
            fn extra(&self) -> &EventExtra {
                &self.extra
            }

            fn extra_mut(&mut self) -> &mut EventExtra {
                &mut self.extra
            }

            fn write_check(&self) -> Result<(), String> {
                let check: fn(&$type) -> Result<(), String> = $check;
                check(self)
            }
        }
    };
}

macro_rules! event_payload {
    ($type:ty, $kind:literal) => {
        impl EventPayload for $type {
            const KIND: &'static str = $kind;

            fn client_mut(&mut self) -> &mut Option<EventClient> {
                &mut self.client
            }
        }
    };
}

/// A closed set of words stored as a JSON string. A word this version does not know is read into `Other`, kept as written and written back unchanged; our writer never writes `Other` (`vocabulary_known`).
macro_rules! event_vocabulary {
    ($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident = $text:literal,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        pub enum $name {
            $($(#[$variant_meta])* $variant,)*
            /// A word a later version wrote.
            Other(String),
        }

        impl $name {
            /// Every word this version knows, in declaration order.
            pub const WORDS: &'static [&'static str] = &[$($text,)*];

            pub fn as_str(&self) -> &str {
                match self {
                    $($name::$variant => $text,)*
                    $name::Other(text) => text,
                }
            }

            pub(crate) fn known(&self) -> Result<(), String> {
                match self {
                    $name::Other(text) => Err(format!("{} {text:?} is not one this version writes", stringify!($name))),
                    _ => Ok(()),
                }
            }
        }

        impl From<String> for $name {
            fn from(text: String) -> $name {
                match text.as_str() {
                    $($text => $name::$variant,)*
                    _ => $name::Other(text),
                }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> String {
                value.as_str().to_string()
            }
        }
    };
}

/// Card ids in events are namespaced by where the card comes from; an Anki card is `anki:` and its numeric id.
pub const CARD_ID_ANKI_PREFIX: &str = "anki:";

pub fn card_id_anki(id: i64) -> String {
    format!("{CARD_ID_ANKI_PREFIX}{id}")
}

/// The Anki id of an `anki:` card id; only the exact text `card_id_anki` writes is accepted.
pub fn card_id_anki_parse(text: &str) -> Result<i64, String> {
    let id = text
        .strip_prefix(CARD_ID_ANKI_PREFIX)
        .and_then(|number| number.parse::<i64>().ok())
        .ok_or_else(|| format!("{text:?} is not an Anki card id (anki:<number>)"))?;
    if card_id_anki(id) != text {
        return Err(format!("{text:?} is not an Anki card id in canonical form"));
    }
    Ok(id)
}

fn grade_check(grade: u8) -> Result<(), String> {
    if (1..=4).contains(&grade) {
        Ok(())
    } else {
        Err(format!("grade {grade} is not 1 to 4"))
    }
}

fn present_together(what: &str, fields: &[bool]) -> Result<(), String> {
    if fields.iter().all(|&present| present) || fields.iter().all(|&present| !present) {
        Ok(())
    } else {
        Err(format!("{what} are present together or not at all"))
    }
}

/// The program that wrote an event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventClient {
    /// The program's crate name, such as `shuhari-cli`.
    pub name: String,
    pub version: String,
    /// A build identifier, where the build provides one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(skip)]
    pub extra: EventExtra,
}

impl EventClient {
    /// The core library itself, for a writer that names no client of its own.
    pub fn core() -> EventClient {
        EventClient {
            name: env!("CARGO_PKG_NAME").to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            build: option_env!("SHUHARI_BUILD_ID").map(str::to_string),
            extra: EventExtra::default(),
        }
    }
}

/// One import of an Anki collection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventImport {
    /// The collection path the user gave, made absolute.
    pub source_path: String,
    /// The same with symbolic links resolved: the file actually read.
    pub source_path_canonical: String,
    /// Names the snapshot file in the store, `snapshots/<sha256>.anki2.zst`.
    pub snapshot_sha256: String,
    /// `col.ver` of the collection.
    pub anki_schema_version: i64,
    pub rows_revlog: u64,
    pub rows_cards: u64,
    pub rows_notes: u64,
    pub rows_decks: u64,
    pub rows_notetypes: u64,
    pub rows_graves: u64,
    /// Revlog rows whose id no earlier import had seen.
    pub revlog_new: u64,
    /// Revlog rows seen before whose content, ignoring `usn`, differs from the last version seen.
    pub revlog_changed: u64,
    /// Revlog rows present at the previous import and absent from this one.
    pub revlog_vanished: u64,
    /// Revlog rows absent from the previous import, seen in an earlier one, and present again in this one.
    pub revlog_reappeared: u64,
    /// The media folder looked in: Anki's, `<collection file stem>.media` beside the collection file read. Absent from imports made before media was imported, as are all the media fields below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_dir: Option<String>,
    /// Whether that folder existed (as a directory, not a symbolic link). When it did not, every referenced name counts as missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_dir_present: Option<bool>,
    /// Names the media manifest, `media-manifests/<sha256>.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_manifest_sha256: Option<String>,
    /// Regular files in the media folder, every one of which is stored; absent from imports that stored only referenced files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_files: Option<u64>,
    /// Entries of the media folder not stored: symbolic links (never followed), directories, other special files and names that are not UTF-8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_skipped: Option<u64>,
    /// Distinct local media names the renderable cards reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_referenced: Option<u64>,
    /// Media files whose content the store did not hold yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_stored_new: Option<u64>,
    /// Referenced names with no file in the media folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_missing: Option<u64>,
    /// Cards Shuhari cannot render, and so never schedules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_unsupported: Option<u64>,
    /// Anki revlog rows of handed-over cards dated after they came under Shuhari, which the history rule uses (graded reviews): kept and reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts_kept: Option<u64>,
    /// The other such rows (Anki's own scheduling actions, cram reviews): left out of the model history and reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts_dropped: Option<u64>,
    /// Cards of handed-over decks that are no longer in their deck (moved or deleted in Anki).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_cards_left: Option<u64>,
    /// Handed-over decks no longer in the collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_decks_missing: Option<u64>,
    /// Present when the import is a deck package merged into the collection in force, not a collection read whole: what was merged into what, and what that did. The snapshot is then the merged collection, whole, and every other field describes it as for any import, so a build that does not know this field reads the import as an ordinary one and gets the same cards; `source_path` is the package, as is `media_dir`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub deck_import: Option<EventDeckImport>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// What a deck import merged: an Anki deck package (`anki_package`) into the collection of the import in force then (`deck_import`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventDeckImport {
    /// The package's file name.
    pub package_file_name: String,
    /// Of the package file's bytes.
    pub package_sha256: String,
    /// Anki's package version (`PackageMetadata.version`).
    pub package_format: i64,
    /// The import whose collection the package was merged into; absent when there was none, and the package's own collection, emptied, was the base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_import_event_id: Option<String>,
    /// Whether the collection's cards of the merged decks that the package does not hold were removed.
    pub remove_missing: bool,
    /// Each deck of the package its cards were merged into, by package deck id.
    #[serde(with = "event_parts")]
    pub decks: Vec<EventDeckImportDeck>,
    pub notes_added: u64,
    pub notes_changed: u64,
    pub notes_removed: u64,
    pub cards_added: u64,
    pub cards_removed: u64,
    pub notetypes_added: u64,
    pub notetypes_changed: u64,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// One deck of a package, as a deck import merged it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventDeckImportDeck {
    pub package_deck_id: i64,
    /// The deck of the collection it was merged into.
    pub deck_id: i64,
    /// Its name in the collection, as Anki shows it.
    pub deck_name: String,
    /// Whether the import created it in the collection.
    pub created: bool,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// Shuhari takes over the scheduling of one Anki deck's cards, or, for a deck already handed over, refreshes the record of which of its cards Anki has suspended. Per deck id: a parent deck's handover does not cover its children. The deck is Shuhari's from its first handover on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventDeckHandover {
    /// The Anki deck id.
    pub deck_id: i64,
    /// The deck's name then, as Anki shows it (components joined by `::`).
    pub deck_name: String,
    /// The import whose snapshot the card list below was taken from.
    pub import_event_id: String,
    /// Every card whose home deck was this deck in that snapshot, in numeric id order.
    #[serde(with = "event_parts")]
    pub cards: Vec<EventHandoverCard>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventDeckHandover, |handover| {
    let mut seen = HashSet::new();
    for card in &handover.cards {
        if !seen.insert(card_id_anki_parse(&card.card_id)?) {
            return Err(format!("card {} is listed twice", card.card_id));
        }
    }
    Ok(())
});

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventHandoverCard {
    pub card_id: String,
    /// Whether Anki had the card suspended (`queue = -1`) then.
    pub suspended: bool,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_vocabulary!(
    /// How a new card's confirmation delay is chosen (`scheduler::SchedulerConfirmArm`).
    EventLearningConfirm {
        /// Each card's own draw assigns it a minute or ten, half each, recorded with every learning pick of it.
        Randomised = "randomised",
        /// Every card a minute.
        Fixed1m = "1m",
        /// Every card ten minutes.
        Fixed10m = "10m",
    }
);

impl fmt::Display for EventLearningConfirm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The settings from now on, stated in full. The fields after `reshow_gap_ms` were added later: absent from events written before them, where absence means this version's default (`settings`); this version's writer states every one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSettings {
    pub recall_threshold: f32,
    /// A duration in milliseconds.
    pub reshow_gap_ms: i64,
    /// How a new card's confirmation delay is chosen; one of the scheduler's values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learning_confirm: Option<EventLearningConfirm>,
    /// The least amount of work, in minutes, worth sitting down for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_min_minutes: Option<f64>,
    /// More memory-saving work than this, in minutes, waiting means work now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_max_minutes: Option<f64>,
    /// The urgent cut-off for memory saved per minute, as a multiple of the indicator's reference rate: a ratio, not a rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgent_reference_multiple: Option<f64>,
    /// Study minutes per rolling 24 hours that automatic new cards stop at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_target_minutes: Option<f64>,
    /// The three cut-offs of the model's estimate of work efficiency (relative to a review at the threshold), highest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_good: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_fair: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_low: Option<f64>,
    /// How many new reviews the model must not have seen before the app refits it by itself; 0 for no refits, though a first fit is still made while no fitted model is in use (`model_source::model_refit_due`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refit_after_reviews: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventSettings, |settings| {
    // Stated in full: exactly what the settings it states would write, which leaves nothing to a default.
    let mut full = Settings::from_event_written(settings)?.event();
    full.client.clone_from(&settings.client);
    full.extra = settings.extra.clone();
    if full != *settings {
        return Err("settings are stated in full".to_string());
    }
    Ok(())
});

event_vocabulary!(
    EventModelSource {
        /// Fitted by Shuhari to the store's reviews.
        Fit = "fit",
        /// Taken from a research package frozen file.
        FrozenFile = "frozen-file",
        /// The library's default parameters, adopted on purpose for a collection with too little data to fit.
        Default = "default",
    }
);

event_vocabulary!(
    /// Which memory model the parameters are for.
    EventModelName {
        Fsrs7 = "fsrs-7",
    }
);

event_vocabulary!(
    /// How the model measures the time between reviews.
    EventModelGaps {
        /// Exact elapsed time, in days as a fraction.
        ExactDays = "exact-days",
    }
);

event_vocabulary!(
    /// Which of the two kinds of fit a model's parameters are (`model_fingerprint::ModelFitKind`), as the writer classified them.
    EventModelKind {
        RecallKeepsFalling = "recall-keeps-falling",
        RecallLevelsOff = "recall-levels-off",
    }
);

event_vocabulary!(
    /// Who asked for a fit: the person, by the app's button or the command-line tool, or the app by itself when the refit rule found one due (`model_source::model_refit_due`). Absent from events written before the field existed, which were all asked for.
    EventModelFitRequest {
        Asked = "asked",
        Automatic = "automatic",
    }
);

event_vocabulary!(
    /// Why a refit kept the model in use (`model_source::model_fit_choose`). Absent from events written before the field existed, which were all kept by the margin.
    EventModelFitKeptReason {
        /// No fit was better on the same reviews by the margin for its kind.
        Margin = "margin",
        /// A fit of the kind whose recall levels off beat a model in use of the kind whose recall keeps falling by the margin, but an automatic refit never makes that change (`model_source::model_fit_choose`).
        AutomaticKindGuard = "automatic-kind-guard",
    }
);

event_vocabulary!(
    /// By which rule a fit was chosen among its seeds (`model_source::model_fit_choose`). Absent from events written before the field existed, which were all chosen by the loss.
    EventModelFitChosen {
        /// The lowest loss, or, against a model in use, the lower loss of the fits that beat it by the margin for their kinds.
        Loss = "loss",
        /// An automatic first fit (no fitted model in use): the lowest loss of the kind whose recall keeps falling, over a fit of lower loss whose recall levels off.
        FirstKind = "first-kind",
    }
);

/// The model in use that a fit replaced, and the rule it was replaced by: the fit's loss on the same reviews was lower than `loss` by more than `margin_same_kind` if both are of one kind, by more than `margin_other_kind` if not (`model_source::model_fit_choose`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventModelFitReplaced {
    pub model_fit_event_id: String,
    /// Its mean log loss over the reviews the fit was trained on.
    pub loss: f64,
    pub kind: EventModelKind,
    pub margin_same_kind: f64,
    pub margin_other_kind: f64,
    #[serde(skip)]
    pub extra: EventExtra,
}

fn margins_check(same_kind: f64, other_kind: f64) -> Result<(), String> {
    for margin in [same_kind, other_kind] {
        if !(margin.is_finite() && margin > 0.0) {
            return Err(format!("a margin of {margin} is not a positive amount"));
        }
    }
    Ok(())
}

/// Whether a fit of `kind` with `loss` beats a model in use of `incumbent_kind` with `incumbent_loss` by the margin for the two kinds.
fn margin_beaten(
    loss: f64,
    kind: &EventModelKind,
    incumbent_loss: f64,
    incumbent_kind: &EventModelKind,
    margin_same_kind: f64,
    margin_other_kind: f64,
) -> bool {
    let margin = if kind == incumbent_kind {
        margin_same_kind
    } else {
        margin_other_kind
    };
    crate::model_source::model_fit_beats(loss, incumbent_loss, margin)
}

/// A memory model's parameters, from now on the model in use, unless this build cannot run them (see `model_source`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventModelFit {
    pub source: EventModelSource,
    /// Absent from events written before the field existed, whose writer ran only FSRS-7 on exact gaps, which is what absence means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<EventModelName>,
    /// Absent from events written before the field existed; absence means exact days, as for `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaps: Option<EventModelGaps>,
    /// For a frozen file: the SHA-256 of its bytes. Absent otherwise, as are the other `frozen_` fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_sha256: Option<String>,
    /// For a frozen file: its absolute path when it was loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_path: Option<String>,
    /// For a frozen file: the condition whose parameters were taken, such as `C4`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_condition: Option<String>,
    /// The fsrs-rs git revision the parameters were fitted with or, for the defaults, taken from.
    pub fsrs_revision: String,
    /// The model's parameters, as JSON numbers that read back as the same `f32`s.
    pub parameters: Vec<f32>,
    /// The training seed; absent for the defaults. Of several seeds tried, the one chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Every seed fitted, in the order given, including any that fell back or failed; the parameters are the fit of `seed`, the one chosen (see `model_source::model_fit_choose`). A list, not a count, so the record does not rest on a convention for which seeds a count means. Absent from fits written before the field existed (one seed, `seed`), from frozen files that do not say, and for the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seeds_tried: Option<Vec<u64>>,
    /// The chosen fit's mean log loss over the reviews it was trained on (`model::model_loss`), present with `seeds_tried`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<f64>,
    /// Which kind of fit the parameters are, as the writer classified them; absent from events written before the field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<EventModelKind>,
    /// For a fit (`source` `fit`): who asked for it; absent means asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<EventModelFitRequest>,
    /// For a fit: by which rule it was chosen among its seeds; absent means by the loss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<EventModelFitChosen>,
    /// For a fit adopted over a model in use that was scored on the same reviews: that model and the rule it lost by. Absent when there was none.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub replaced: Option<EventModelFitReplaced>,
    /// For a frozen file made after its snapshot had been analysed (research format 2 on): the file's reason, so that it is not mistaken for a pre-registered check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_added_after_analysis: Option<String>,
    /// The reviews trained on (every review after the first of each learning run); absent when the source does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub training_targets: Option<u64>,
    /// The learning runs the targets came from, single-review runs included; absent when the source does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub training_instances: Option<u64>,
    /// The time of the latest review the parameters were fitted on; absent for the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_cutoff_ms: Option<i64>,
    /// Whether the library judged the data too small and returned its default parameters. This version refuses to record such a fit (it would replace a usable model), but earlier events may say so.
    pub fallback: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// A list of seeds tried names each seed once and includes the chosen one.
fn seeds_check(seeds: &[u64], chosen: Option<u64>) -> Result<(), String> {
    let mut seen = HashSet::new();
    if let Some(seed) = seeds.iter().find(|&&seed| !seen.insert(seed)) {
        return Err(format!("seed {seed} is listed twice among the seeds tried"));
    }
    match chosen {
        Some(chosen) if seen.contains(&chosen) => Ok(()),
        Some(chosen) => Err(format!(
            "the chosen seed {chosen} is not among the seeds tried"
        )),
        None => Err("seeds tried name a chosen seed".to_string()),
    }
}

fn loss_check(loss: f64) -> Result<(), String> {
    if loss.is_finite() && loss >= 0.0 {
        Ok(())
    } else {
        Err(format!("a loss of {loss} is not a mean log loss"))
    }
}

event_fields_checked!(EventModelFit, |fit| {
    fit.source.known()?;
    fit.model.as_ref().ok_or("the model is named")?.known()?;
    fit.gaps.as_ref().ok_or("the gaps are named")?.known()?;
    let frozen = [
        fit.frozen_sha256.is_some(),
        fit.frozen_path.is_some(),
        fit.frozen_condition.is_some(),
    ];
    let trained = [fit.seed.is_some(), fit.data_cutoff_ms.is_some()];
    if fit.fallback {
        return Err("a fallback fit is not recorded".to_string());
    }
    match (&fit.seeds_tried, fit.loss) {
        (None, None) => {}
        (Some(seeds), Some(loss)) => {
            seeds_check(seeds, fit.seed)?;
            loss_check(loss)?;
        }
        _ => return Err("the seeds tried and the loss are present together".to_string()),
    }
    if let Some(kind) = &fit.kind {
        kind.known()?;
    }
    if let Some(request) = &fit.request {
        request.known()?;
        if fit.source != EventModelSource::Fit {
            return Err("only a fit states who asked for it".to_string());
        }
    }
    match &fit.chosen {
        None | Some(EventModelFitChosen::Loss) => {}
        Some(EventModelFitChosen::FirstKind) => {
            if fit.request != Some(EventModelFitRequest::Automatic)
                || fit.kind != Some(EventModelKind::RecallKeepsFalling)
            {
                return Err(
                    "only an automatic fit whose recall keeps falling is chosen by kind"
                        .to_string(),
                );
            }
        }
        Some(chosen @ EventModelFitChosen::Other(_)) => chosen.known()?,
    }
    if fit.chosen.is_some() && fit.source != EventModelSource::Fit {
        return Err("only a fit states how it was chosen".to_string());
    }
    if let Some(replaced) = &fit.replaced {
        replaced.kind.known()?;
        loss_check(replaced.loss)?;
        margins_check(replaced.margin_same_kind, replaced.margin_other_kind)?;
        let (Some(loss), Some(kind), EventModelSource::Fit) = (fit.loss, &fit.kind, &fit.source)
        else {
            return Err("only a fit, with its loss and kind, replaces a model by loss".to_string());
        };
        if !margin_beaten(
            loss,
            kind,
            replaced.loss,
            &replaced.kind,
            replaced.margin_same_kind,
            replaced.margin_other_kind,
        ) {
            return Err(
                "a fit replacing a model beat it by the margin for their kinds".to_string(),
            );
        }
    }
    if let Some(reason) = &fit.frozen_added_after_analysis
        && (fit.source != EventModelSource::FrozenFile || reason.trim().is_empty())
    {
        return Err("only a frozen file is added after analysis, with its reason".to_string());
    }
    match fit.source {
        EventModelSource::Fit
            if frozen.iter().any(|&present| present)
                || !trained.iter().all(|&present| present)
                || fit.training_targets.is_none()
                || fit.training_instances.is_none()
                || fit.seeds_tried.is_none() =>
        {
            Err("a fit names no frozen file and states its seed, the seeds tried, its loss, cutoff, targets and instances".to_string())
        }
        EventModelSource::FrozenFile
            if !frozen.iter().all(|&present| present) || !trained.iter().all(|&present| present) =>
        {
            Err("a frozen-file model names the file's hash, path and condition, its seed and cutoff".to_string())
        }
        EventModelSource::Default
            if frozen.iter().any(|&present| present)
                || trained.iter().any(|&present| present)
                || fit.training_targets.is_some()
                || fit.training_instances.is_some()
                || fit.seeds_tried.is_some() =>
        {
            Err("the defaults come from no file, seed, cutoff or training".to_string())
        }
        _ => Ok(()),
    }
});

/// A refit that left the model in use in place: no fit beat it, on the same reviews, by the margin for their kinds (see `model_source::model_fit_choose`). Nothing changes with it; it puts the attempt on record, with the best fit that lost. The model in use stays the latest usable `model-fit`, and a version that does not know this kind skips it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventModelFitKept {
    /// The `model-fit` event of the model kept.
    pub model_fit_event_id: String,
    /// The kept model's mean log loss over the reviews below, and its kind.
    pub incumbent_loss: f64,
    pub incumbent_kind: EventModelKind,
    /// How much lower a fit's loss had to be to replace the model: of its kind, and of the other kind.
    pub margin_same_kind: f64,
    pub margin_other_kind: f64,
    /// The model and gaps the new fits were made for.
    pub model: EventModelName,
    pub gaps: EventModelGaps,
    pub fsrs_revision: String,
    /// Every seed fitted, in the order given, including any that fell back or failed.
    pub seeds_tried: Vec<u64>,
    /// The best of them by loss alone (a tie going to the lowest seed), its loss, kind and parameters.
    pub best_seed: u64,
    pub best_loss: f64,
    pub best_kind: EventModelKind,
    pub best_parameters: Vec<f32>,
    /// The reviews both losses are over, as for `EventModelFit`.
    pub training_targets: u64,
    pub training_instances: u64,
    pub data_cutoff_ms: i64,
    /// Who asked for the refit; absent means asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<EventModelFitRequest>,
    /// Why the model in use was kept; absent means by the margin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_reason: Option<EventModelFitKeptReason>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventModelFitKept, |kept| {
    kept.model.known()?;
    kept.gaps.known()?;
    kept.incumbent_kind.known()?;
    kept.best_kind.known()?;
    seeds_check(&kept.seeds_tried, Some(kept.best_seed))?;
    loss_check(kept.incumbent_loss)?;
    loss_check(kept.best_loss)?;
    margins_check(kept.margin_same_kind, kept.margin_other_kind)?;
    if let Some(request) = &kept.request {
        request.known()?;
    }
    let beaten = margin_beaten(
        kept.best_loss,
        &kept.best_kind,
        kept.incumbent_loss,
        &kept.incumbent_kind,
        kept.margin_same_kind,
        kept.margin_other_kind,
    );
    match &kept.kept_reason {
        None | Some(EventModelFitKeptReason::Margin) if beaten => {
            return Err(
                "a fit better by the margin for its kind replaces the model; it is not kept"
                    .to_string(),
            );
        }
        None | Some(EventModelFitKeptReason::Margin) => {}
        Some(EventModelFitKeptReason::AutomaticKindGuard) => {
            if kept.request != Some(EventModelFitRequest::Automatic)
                || kept.incumbent_kind != EventModelKind::RecallKeepsFalling
                || kept.best_kind != EventModelKind::RecallLevelsOff
                || !beaten
            {
                return Err("only an automatic refit whose best fit levels off and beat a model in use whose recall keeps falling by the margin is kept by the kind guard".to_string());
            }
        }
        Some(reason @ EventModelFitKeptReason::Other(_)) => reason.known()?,
    }
    crate::model::Model::new(&kept.best_parameters)
        .map(|_| ())
        .map_err(|error| error.to_string())
});

/// Which version of a card's content was shown: the content is recoverable from the import's snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventCardContent {
    /// The import whose snapshot the card was rendered from.
    pub import_event_id: String,
    pub note_id: i64,
    /// The note's `mod` (seconds) in that snapshot.
    pub note_mod_secs: i64,
    pub notetype_id: i64,
    /// The note type's `mtime_secs` in that snapshot: its templates and CSS change it, not the note's `mod`.
    pub notetype_mtime_secs: i64,
    /// The card's template ordinal.
    pub card_ord: i64,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_vocabulary!(
    EventResponseMode {
        /// The user saw the answer and graded themselves.
        SelfGraded = "self-graded",
    }
);

event_vocabulary!(
    EventRevealButton {
        /// "Show answer": the user attempted it unaided.
        Show = "show",
        /// "I'm stuck": the user gave up; a failure with no grade.
        Stuck = "stuck",
    }
);

/// A time the app lost focus while the card was up, front-end clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventFocusLapse {
    pub lost_ms: i64,
    /// Absent when focus had not come back by the end of the step that reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regained_ms: Option<i64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_vocabulary!(
    EventSchedulerPick {
        Review = "review",
        New = "new",
    }
);

event_vocabulary!(
    /// Why a card was on offer, or picked.
    EventSchedulerReason {
        /// Its predicted recall is below the threshold: the one reason ranked by recall.
        Due = "due",
        /// A review card that lapsed in Shuhari, back after its lapse-return spacing.
        LapseReturn = "lapse-return",
        /// A card in its first day, back after the re-show gap until its first successful recall.
        Learning = "learning",
        /// A learning card's one confirmation after a delay.
        LearningConfirm = "learning-confirm",
        /// A new card's follow-up when the hold after its confirmation ends.
        LearningFollowup = "learning-followup",
        /// A card with no model history.
        New = "new",
        /// A card not yet due, its efficiency estimated, not of the guessable kind.
        Early = "early",
        /// A card not yet due of the guessable kind, offered after every early one.
        EarlyGuessable = "early-guessable",
        /// A card not yet due with no efficiency estimate, offered after the guessable ones.
        EarlyUnestimated = "early-unestimated",
        /// A card not yet due, reviewed ahead of time on the user's request: written by versions that offered cards not due only when asked, never by this one.
        Ahead = "ahead",
    }
);

event_vocabulary!(
    /// The order due cards are offered in, by predicted recall.
    EventSchedulerDueOrder {
        HighestFirst = "highest-first",
        LowestFirst = "lowest-first",
    }
);

event_vocabulary!(
    /// Which study in the last 24 hours the intake counted against the day's target (`study::StudyCounted`). A record without one counted every showing, as `all` says.
    EventSchedulerIntakeStudy {
        /// Every showing: the rule of records written before this field existed, which leave it out.
        All = "all",
        /// Every showing but those of cards picked for exactly these four reasons: `early`, `early-guessable`, `early-unestimated` and `ahead`. The set is part of the word's meaning: a new reason for a card not yet due needs a new word, so that records of this one are still worked out again with these four.
        ExceptEarly = "except-early",
    }
);

event_vocabulary!(
    /// Which cards not yet due were of the guessable kind (`guessable::GuessableRule`), so offered as `early-guessable` and left out of the indicator's levels. A record without one decided by `first-sight`.
    EventSchedulerGuessable {
        /// Passed at its first showing with no failure on a later day in its open run: the rule of records written before this field existed, which leave it out.
        FirstSight = "first-sight",
        /// As `first-sight`, and its answer common in its home deck: on at least a third of the deck's cards with an answer, in a deck of at least ten of them, the answer being the text of the fields the answer template shows and the question template does not (`template::card_answer_key`). The share, the deck size and the definition of the answer are part of the word's meaning: a change to any of them needs a new word, so that records of this one are still worked out again by it.
        FirstSightCommonAnswer = "first-sight-common-answer",
    }
);

event_vocabulary!(
    /// What the intake charged for a new card's first day (`scheduler::SchedulerIntakeCost`). A record without `intake_cost` charged every new card 0.65 minutes, with the rests of the cards in their first day as they are.
    EventSchedulerIntakeCostRule {
        /// Every new card `prior_minutes` (0.65), and the rests of the cards in their first day as they are: the charge of records written before this field existed, which leave it out. Such a record lists no decks.
        Fixed = "fixed",
        /// Each new card its home deck's own figure (`deck_cost`): the deck's first-day study time per learning run, from its eligible cards' histories, shrunk toward `prior_minutes` by `shrink_cards`, a card in its first day counting what it cost so far plus its phase's rest scaled by the figure of the deck's ended runs and never less than that figure, each showing capped at `showing_max_seconds`; and the rests of the cards in their first day scaled by their deck's figure over the prior. The definition of a first day and of its study time is part of the word's meaning: a change to either needs a new word.
        DeckFirstDay = "deck-first-day",
    }
);

/// What the intake charged for new cards' first days at a decision, by the rule it names (`EventSchedulerRecord::intake_cost`). In minutes throughout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerIntakeCost {
    pub rule: EventSchedulerIntakeCostRule,
    /// The collection's figure each deck's is shrunk toward, and how many cards' worth it weighs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shrink_cards: Option<u64>,
    /// The most one showing counts, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub showing_max_seconds: Option<u64>,
    /// What the target left for new cards' first days: the target less the study counted against it and the rests; negative past it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_minutes: Option<f64>,
    /// What the cards in their first day still cost, scaled by their decks' figures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_day_rest_minutes: Option<f64>,
    /// The picked card's deck's figure, on a new-card pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick_minutes: Option<f64>,
    /// The figure of each deck with a new card out of its re-show gap then or a card in its first day (whose rest its figure scaled), by deck id, the first `EVENT_INTAKE_DECKS_MAX`; `decks_count` counts them all.
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "event_parts")]
    pub decks: Vec<EventSchedulerIntakeDeck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decks_count: Option<u64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// A deck's first-day figure at a decision, and the learning runs it rests on (`deck_cost::DeckCost`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerIntakeDeck {
    pub deck_id: i64,
    pub minutes: f64,
    /// Runs counted, and of them those whose first day had ended.
    pub runs: u64,
    pub runs_ended: u64,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// At most this many decks are listed in a record's `intake_cost`, lowest id first.
pub const EVENT_INTAKE_DECKS_MAX: usize = 20;

/// A record's intake costs: a rule this version knows; the prior positive; under `deck-first-day` the shrinkage and the cap stated, the cap positive, and under `fixed` neither, nor any deck; the minutes finite, and none negative but the room; `pick_minutes` positive, stated exactly on a new-card pick; the decks strictly by id, at most `EVENT_INTAKE_DECKS_MAX`, each positive with no more ended runs than runs, and counted at least as many as listed.
fn scheduler_intake_cost_check(
    record: &EventSchedulerRecord,
    cost: &EventSchedulerIntakeCost,
) -> Result<(), String> {
    cost.rule.known()?;
    let (Some(prior), Some(room), Some(rest), Some(count)) = (
        cost.prior_minutes,
        cost.room_minutes,
        cost.first_day_rest_minutes,
        cost.decks_count,
    ) else {
        return Err(
            "intake costs state the prior, the room, the rests and how many decks".to_string(),
        );
    };
    if !(prior.is_finite() && prior > 0.0) {
        return Err(format!(
            "intake costs' prior of {prior} minutes is not positive"
        ));
    }
    match (&cost.rule, cost.shrink_cards, cost.showing_max_seconds) {
        (EventSchedulerIntakeCostRule::DeckFirstDay, Some(_), Some(showing_max))
            if showing_max > 0 => {}
        (EventSchedulerIntakeCostRule::Fixed, None, None) if count == 0 => {}
        (rule, _, _) => {
            return Err(format!(
                "intake costs by the rule {:?} state a positive cap and the shrinkage under deck-first-day, and neither nor any deck under fixed",
                rule.as_str()
            ));
        }
    }
    if !(room.is_finite() && rest.is_finite() && rest >= 0.0) {
        return Err(format!(
            "intake costs' room of {room} and rests of {rest} minutes are not finite, or the rests negative"
        ));
    }
    let new_pick = record.pick == EventSchedulerPick::New;
    match cost.pick_minutes {
        Some(minutes) if !(new_pick && minutes.is_finite() && minutes > 0.0) => {
            return Err(format!(
                "intake costs state the pick's figure, {minutes} minutes, only on a new-card pick and only positive"
            ));
        }
        None if new_pick => {
            return Err("intake costs state a new-card pick's figure".to_string());
        }
        _ => {}
    }
    if cost.decks.len() > EVENT_INTAKE_DECKS_MAX || (cost.decks.len() as u64) > count {
        return Err(format!(
            "intake costs list {} decks, more than {EVENT_INTAKE_DECKS_MAX} or than the {count} they count",
            cost.decks.len()
        ));
    }
    for pair in cost.decks.windows(2) {
        if pair[0].deck_id >= pair[1].deck_id {
            return Err("intake costs list their decks by id, each once".to_string());
        }
    }
    for deck in &cost.decks {
        if !(deck.minutes.is_finite() && deck.minutes > 0.0) || deck.runs_ended > deck.runs {
            return Err(format!(
                "deck {}'s figure of {} minutes is not positive, or it has more ended runs than runs",
                deck.deck_id, deck.minutes
            ));
        }
    }
    Ok(())
}

/// A candidate of a decision: a card on offer, with why. A paced record lists only the first cards of each reason (see `EventSchedulerRecord`); a candidate is about 80 bytes, so listing them all would make every event of a large collection tens of kilobytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerCandidate {
    pub card_id: String,
    /// Absent for a new card, which has no history to predict from; present in every candidate written before new cards were listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted_recall: Option<f32>,
    /// Why it was on offer; absent from events written before the field existed, whose candidates were all due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<EventSchedulerReason>,
    /// Its estimated efficiency (`EventSchedulerEfficiency`): stated on every early candidate, and on a guessable one that has one; absent from events written before the field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<f64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// A new card available at a decision, with its place in the new-card order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerNewCard {
    pub card_id: String,
    /// Its order key: lower comes first (Anki's new-card position), ties by card id.
    pub order: i64,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// An eligible card the decision could not consider, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerExcluded {
    pub card_id: String,
    pub reason: String,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_vocabulary!(
    EventSchedulerAnomalyKind {
        ReviewAfterNow = "review-after-now",
        ShownAfterNow = "shown-after-now",
    }
);

/// A card time after the moment of the decision (see `scheduler::SchedulerAnomaly`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerAnomaly {
    pub card_id: String,
    pub kind: EventSchedulerAnomalyKind,
    pub time_ms: i64,
    pub now_ms: i64,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_vocabulary!(
    /// An experiment a card can be assigned to an arm of.
    EventAssignmentExperiment {
        /// How long after a new card's first successful recall its confirmation comes.
        LearningConfirmDelay = "learning-confirm-delay",
    }
);

event_vocabulary!(
    /// An arm of an experiment.
    EventAssignmentArm {
        /// Of `learning-confirm-delay`: the confirmation a minute later.
        Confirm1m = "confirm-1m",
        /// Of `learning-confirm-delay`: the confirmation ten minutes later.
        Confirm10m = "confirm-10m",
    }
);

/// A card's assignment to an arm of an experiment by a random draw: the draw, uniform in [0, 1), and the probability with which it put the card in this arm. All four fields are stated together; each is optional only so that a record missing one still loads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerAssignment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<EventAssignmentExperiment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<EventAssignmentArm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probability: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw: Option<f64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// The new cards a new-card pick chose among: at most this many, first in order, are recorded.
pub const EVENT_NEW_NEXT_MAX: usize = 10;

/// At most this many cards of each tier (`event_paced_tier`) are listed among the candidates, the first in offer order. Records written before this cap list every returning card and up to 100 due cards; they are read the same way, as a list of the first cards of each tier.
pub const EVENT_CANDIDATES_TIER_MAX: usize = 10;

/// How many cards were on offer at a decision, by why. Each field is optional only so that a record missing one still loads; this version's writer states every one but `ahead`. Records written before learners, or cards not yet due, were counted have no `learning`, `learning-confirm`, `learning-followup`, `early`, `early-guessable` or `early-unestimated`: none were on offer then, so their absence reads as 0 (`count`); and this version, which offers no card ahead of time, writes no `ahead`, which reads as 0 too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerOfferedCounts {
    #[serde(
        rename = "lapse-return",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub lapse_return: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learning: Option<u64>,
    #[serde(
        rename = "learning-confirm",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub learning_confirm: Option<u64>,
    #[serde(
        rename = "learning-followup",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub learning_followup: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early: Option<u64>,
    #[serde(
        rename = "early-guessable",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub early_guessable: Option<u64>,
    #[serde(
        rename = "early-unestimated",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub early_unestimated: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_vocabulary!(
    /// What the usefulness indicator said at a decision: its level, or, in records written before cards left unfinished were stated beside it, the display state that took its place.
    EventIndicatorLevel {
        /// "You should absolutely work right now".
        WorkNow = "work-now",
        /// "This is a good time to work".
        GoodTime = "good-time",
        /// "Take it or leave it".
        TakeItOrLeaveIt = "take-it-or-leave-it",
        /// "If you have time to burn".
        TimeToBurn = "time-to-burn",
        /// "Seriously, stop".
        Stop = "stop",
        /// Below a good time, with the efficiency of work not due not estimated, so the three lowest levels were not told apart.
        BelowGood = "below-good",
        /// Below a good time, with cards left unfinished in a sitting, which took the level's place: written only by versions before the indicator stated them beside the level (`EventSchedulerIndicator::unfinished_cards`), and never with them.
        Finishing = "finishing",
    }
);

event_vocabulary!(
    /// The minimum amount of work an indicator's levels below work now were read against (`indicator::IndicatorMinimum`). A record without one was read against the setting's, as `setting` says.
    EventIndicatorMinimum {
        /// The setting's `amount_min_minutes` in force at the decision: the reading for deciding whether to start, and the rule of records written before this field existed, which leave it out.
        Setting = "setting",
        /// None: the reading while reviewing, where any work more than none reaches it.
        Zero = "zero",
    }
);

event_vocabulary!(
    /// How an indicator's reference rate was taken.
    EventIndicatorReference {
        /// The median over the collection's cards past their first day of the rate at the moment each comes due (`indicator::indicator_reference`).
        CollectionMedian = "collection-median",
        /// The same median over the efficiency table's grid states, for a collection with too few cards to take it over (`indicator::IndicatorReferenceKind::ModelGrid`).
        ModelGridMedian = "model-grid-median",
    }
);

event_vocabulary!(
    /// What the reference minute of efficiency was pooled over (`indicator::IndicatorReferenceKind`).
    EventEfficiencyReference {
        /// The collection's cards with a memory.
        Collection = "collection",
        /// The efficiency table's grid states, for a collection with too few cards to take it over.
        ModelGrid = "model-grid",
    }
);

/// What the usefulness indicator said at a decision, so that what the user was told is on record (`indicator::Indicator`). Amounts are in minutes at the expected minutes per card; rates in card-days per minute. Each field is optional only so that a record missing one still loads; this version's writer states every one but `u_ref` and `u_ref_kind`, absent when the reference rate was unknown, `u`, stated exactly on a pick of a due card, the early minutes, stated exactly when the efficiency of work not due was estimated (the record's `efficiency`), and `efficiency`, stated exactly when the record's states the picked card's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerIndicator {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<EventIndicatorLevel>,
    /// The minimum the level was read against, as `EventIndicatorMinimum` says; required in a record this version writes. Absent from records written before it existed, read against the setting's (`setting`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_min: Option<EventIndicatorMinimum>,
    /// The cards left unfinished, shown beside the level (`indicator::IndicatorUnfinished::cards`): 0 when none were; required in a record this version writes. Absent from records written before they were stated, where cards left unfinished took the place of a level below a good time (`EventIndicatorLevel::Finishing`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished_cards: Option<u64>,
    /// What the cards left unfinished still cost (`indicator::IndicatorUnfinished::minutes`): 0 when none were; stated exactly with `unfinished_cards`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished_minutes: Option<f64>,
    /// Due cards and returning cards on offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_saving_minutes: Option<f64>,
    /// Due cards on offer at or above the urgent cut-off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgent_minutes: Option<f64>,
    /// New cards the intake admitted, at a new card's first-day minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_fit_minutes: Option<f64>,
    /// The reference rate the urgent cut-off is a multiple of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u_ref: Option<f64>,
    /// How `u_ref` was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u_ref_kind: Option<EventIndicatorReference>,
    /// The picked card's own rate, for a due pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u: Option<f64>,
    /// Card-days lost by waiting one more day: the due cards on offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_day_card_days: Option<f64>,
    /// Cards not due, not of the guessable kind, at or above the good, fair and low efficiency cut-offs; and those of the guessable kind at or above the low one, left out (`indicator::IndicatorEarly`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early_good_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early_fair_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early_low_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early_guessable_minutes: Option<f64>,
    /// The picked card's own estimated efficiency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<f64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// The efficiency table a decision read, and the estimate it ordered the cards not yet due by, so that it can be checked again (`EventSchedulerRecord`). The table's digest and version are stated whenever the table was ready, as its grid may have given the indicator's reference rate; the reference minute, with what and how many states it was taken over, when there was one, as the estimate needs it; `card` on a pick of an early card, and of a guessable one that has an efficiency. Each is optional only so that a record missing one still loads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerEfficiency {
    /// The SHA-256, in lower-case hex, of the key of the table read (`efficiency::EfficiencyKey::digest`). A table is a pure function of its key, the same on any number of threads and on any machine of the same floating-point maths, so a table of the same digest gives the same efficiencies there (`efficiency` module documentation, "Determinism").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_key_sha256: Option<String>,
    /// The table's version (`efficiency::EFFICIENCY_TABLE_VERSION`), part of the key, stated for a reader without the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_version: Option<u32>,
    /// The reference minute, card-days per minute of a review at the threshold, what it was pooled over, and over how many card states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_kind: Option<EventEfficiencyReference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_states: Option<u64>,
    /// The picked card's efficiency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<f64>,
    #[serde(skip)]
    pub extra: EventExtra,
}

impl EventSchedulerEfficiency {
    /// Whether the decision estimated efficiency: the table was ready and gave a reference minute.
    pub fn estimated(&self) -> bool {
        self.reference.is_some()
    }
}

/// Whether a record's decision estimated efficiency (`EventSchedulerEfficiency::estimated`).
fn scheduler_estimated(record: &EventSchedulerRecord) -> bool {
    record
        .efficiency
        .as_ref()
        .is_some_and(EventSchedulerEfficiency::estimated)
}

/// A record's efficiency: the table's digest a SHA-256 and its version stated; the reference minute, what and how many states it was taken over stated together and the minute positive; the picked card's efficiency finite, stated on an early pick, allowed on a guessable one, and only with an estimate.
fn scheduler_efficiency_check(
    record: &EventSchedulerRecord,
    efficiency: &EventSchedulerEfficiency,
) -> Result<(), String> {
    let digest = efficiency
        .table_key_sha256
        .as_deref()
        .ok_or("an efficiency record names its table's key")?;
    if !(digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
    {
        return Err(format!(
            "an efficiency table's key digest {digest:?} is not a SHA-256 in lower-case hex"
        ));
    }
    if efficiency.table_version.is_none() {
        return Err("an efficiency record states its table's version".to_string());
    }
    match (
        efficiency.reference,
        &efficiency.reference_kind,
        efficiency.reference_states,
    ) {
        (None, None, None) => {}
        (Some(reference), Some(kind), Some(_)) => {
            kind.known()?;
            if !(reference.is_finite() && reference > 0.0) {
                return Err(format!(
                    "an efficiency reference minute of {reference} is not a positive number"
                ));
            }
        }
        _ => {
            return Err(
                "an efficiency record states its reference minute with what and how many states it was taken over, or none of them"
                    .to_string(),
            );
        }
    }
    match (&record.pick_reason, efficiency.card) {
        (_, Some(_)) if !efficiency.estimated() => {
            Err("a card's efficiency is stated only with a reference minute".to_string())
        }
        (Some(EventSchedulerReason::Early), None) => {
            Err("an early pick states the card's efficiency".to_string())
        }
        (Some(EventSchedulerReason::Early | EventSchedulerReason::EarlyGuessable), Some(card))
            if !card.is_finite() =>
        {
            Err(format!(
                "a card's efficiency of {card} is not a finite number"
            ))
        }
        (Some(EventSchedulerReason::Early | EventSchedulerReason::EarlyGuessable), _)
        | (_, None) => Ok(()),
        (Some(_) | None, Some(_)) => {
            Err("only an early pick or a guessable one states the card's efficiency".to_string())
        }
    }
}

/// A record's indicator: a level this version knows and writes, the minimum it was read against stated and known, the cards left unfinished stated, every amount stated, every number finite, minutes and the reference rate not negative, the reference rate's kind known and stated exactly with it, and the card's own rate exactly on a due pick.
fn scheduler_indicator_check(
    record: &EventSchedulerRecord,
    indicator: &EventSchedulerIndicator,
) -> Result<(), String> {
    indicator
        .level
        .as_ref()
        .ok_or("an indicator states its level")?
        .known()?;
    indicator
        .amount_min
        .as_ref()
        .ok_or("an indicator states the minimum its level was read against")?
        .known()?;
    if indicator.unfinished_cards.is_none() {
        return Err("an indicator states its cards left unfinished".to_string());
    }
    if indicator.level == Some(EventIndicatorLevel::Finishing) {
        return Err(
            "an indicator states cards left unfinished beside its level, not in its place"
                .to_string(),
        );
    }
    let stated = [
        ("memory-saving minutes", indicator.memory_saving_minutes),
        ("urgent minutes", indicator.urgent_minutes),
        ("new-card minutes", indicator.new_fit_minutes),
        ("minutes left unfinished", indicator.unfinished_minutes),
        ("cost of waiting a day", indicator.cost_day_card_days),
    ];
    for (what, value) in stated {
        if value.is_none() {
            return Err(format!("an indicator states its {what}"));
        }
    }
    // A card whose review now would leave less recalled over the day than none has a negative rate and cost of waiting; only minutes and the reference rate cannot be negative.
    let not_negative = [
        ("memory-saving minutes", indicator.memory_saving_minutes),
        ("urgent minutes", indicator.urgent_minutes),
        ("new-card minutes", indicator.new_fit_minutes),
        ("minutes left unfinished", indicator.unfinished_minutes),
        ("reference rate", indicator.u_ref),
    ];
    for (what, value) in not_negative {
        if let Some(value) = value
            && !(value.is_finite() && value >= 0.0)
        {
            return Err(format!(
                "an indicator's {what} of {value} is not a finite number of 0 or more"
            ));
        }
    }
    let signed = [
        ("cost of waiting a day", indicator.cost_day_card_days),
        ("card's rate", indicator.u),
    ];
    for (what, value) in signed {
        if let Some(value) = value
            && !value.is_finite()
        {
            return Err(format!(
                "an indicator's {what} of {value} is not a finite number"
            ));
        }
    }
    if let Some(kind) = &indicator.u_ref_kind {
        kind.known()?;
    }
    if indicator.u_ref.is_some() != indicator.u_ref_kind.is_some() {
        return Err(
            "an indicator states how its reference rate was taken exactly when it states one"
                .to_string(),
        );
    }
    let due = record.pick_reason == Some(EventSchedulerReason::Due);
    if indicator.u.is_some() != due {
        return Err("an indicator states the card's own rate exactly on a due pick".to_string());
    }
    let early = [
        (
            "early minutes at the good cut-off",
            indicator.early_good_minutes,
        ),
        (
            "early minutes at the fair cut-off",
            indicator.early_fair_minutes,
        ),
        (
            "early minutes at the low cut-off",
            indicator.early_low_minutes,
        ),
        (
            "guessable minutes left out",
            indicator.early_guessable_minutes,
        ),
    ];
    let estimated = scheduler_estimated(record);
    for (what, value) in early {
        match value {
            None if estimated => {
                return Err(format!(
                    "an indicator states its {what} when the efficiency was estimated"
                ));
            }
            Some(_) if !estimated => {
                return Err(format!(
                    "an indicator states {what} only when the efficiency was estimated"
                ));
            }
            Some(value) if !(value.is_finite() && value >= 0.0) => {
                return Err(format!(
                    "an indicator's {what} of {value} is not a finite number of 0 or more"
                ));
            }
            _ => {}
        }
    }
    let level = indicator
        .level
        .as_ref()
        .ok_or("an indicator states its level")?;
    match level {
        EventIndicatorLevel::TakeItOrLeaveIt
        | EventIndicatorLevel::TimeToBurn
        | EventIndicatorLevel::Stop
            if !estimated =>
        {
            return Err(format!(
                "an indicator reads {:?} only when the efficiency was estimated",
                level.as_str()
            ));
        }
        EventIndicatorLevel::BelowGood if estimated => {
            return Err(
                "an indicator with the efficiency estimated tells the levels below a good time apart"
                    .to_string(),
            );
        }
        _ => {}
    }
    let card = record
        .efficiency
        .as_ref()
        .and_then(|efficiency| efficiency.card);
    if indicator.efficiency != card {
        return Err(
            "an indicator states the card's own efficiency exactly as the record's estimate does"
                .to_string(),
        );
    }
    Ok(())
}

/// What the scheduler did to put a card in front of the user.
///
/// **What a paced record holds, and why that is enough.** How many cards were on offer for each reason (`offered_counts`), and the first `EVENT_CANDIDATES_TIER_MAX` in offer order of each tier (`event_paced_tier`): returning cards (lapse returns, learners, confirmations and follow-ups, which share one tier and are listed together in offer order), due cards, new cards, and the three tiers of cards not yet due; the pick is among them, listed after the first ones of its tier should it lie beyond them, and `place` says where it stood among every card on offer. The rest is not lost: the scheduler is a pure function of the log as it stood at the decision (every event before this one in the log, less any appended while the card was up: corrections, imports, handovers, settings or a model, which the session allows then and the decision did not see; the cards, their decks, suspensions and answers are those of the latest import in it, from the snapshot it names, so that no later import changes what the decision saw), of `decided_ms`, of the model and settings in use, which the record names, of the rule its intake counted study by (`intake_study`; a verifier decides again under the same rule), of the rule by which cards were of the guessable kind (`guessable`, likewise), of the rule by which its intake charged new cards' first days (`intake_cost`, likewise; the figures it states are worked out again from the log), and of the efficiency table, which lives in the index and not the log: `efficiency` names it by its key's digest, or is absent when there was none ready. All of this holds on one platform's floating-point maths: on another the figures worked out from the model may differ (`efficiency` module documentation, "Determinism"). A table is a pure function of its key, so a verifier on the same platform builds the table of that key and must find the same decision; one whose key digest differs (another version of the table's code or of the model library) cannot check the efficiencies, and a record without `efficiency` is checked with no table (`session::session_record_efficiency`; `session` tests do so).
///
/// **Records of the `threshold` scheduler**, written before this one: `due_order` is absent and means highest recall first; the candidates are the due cards in that order and, from the version that recorded reasons, for a new-card pick the new cards on offer after them; `offered_counts` and `place` are absent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerRecord {
    /// The scheduler's name: `paced`, or `threshold` in records written before it (highest recall first, no lapse returns, no working ahead).
    pub name: String,
    /// The settings used for the decision, whether from a settings event or the defaults.
    pub recall_threshold: f32,
    pub reshow_gap_ms: i64,
    /// The `model-fit` event whose parameters predicted recall.
    pub model_fit_event_id: String,
    /// The core clock at the decision.
    pub decided_ms: i64,
    pub pick: EventSchedulerPick,
    /// Why the card was picked; absent from events written before the field existed (whose picks were due cards and new ones, as `pick` says).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick_reason: Option<EventSchedulerReason>,
    /// The picked card's predicted recall; absent for a new card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted_recall: Option<f32>,
    /// The picked card's 0-based place among the candidates, counted in this record's own list, which a due pick is ranked by recall among; absent for a new card and for a pick not ranked by recall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u64>,
    /// Cards on offer, in the scheduler's order, each with why: every one, or (in a paced record) the first of each reason, as the record's documentation says. Records written before the reasons existed list only the cards due, ranked by recall.
    #[serde(with = "event_parts")]
    pub candidates: Vec<EventSchedulerCandidate>,
    /// How many cards were on offer, by why; absent from records written before it existed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub offered_counts: Option<EventSchedulerOfferedCounts>,
    /// The picked card's 0-based place among every card on offer, in offer order; absent from records written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<u64>,
    /// Whether this pick, the choice of which card to put up, was randomised. A card's assignment to an arm of an experiment is not this: it is in `assignment`.
    pub randomised: bool,
    /// The probability with which the randomised pick chose this card; absent when the pick was not randomised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub randomisation_probability: Option<f64>,
    /// The card's assignment to an arm of an experiment, written when the card is assigned and repeated on each later pick of it; absent for a card in no experiment. The one experiment so far is the confirmation delay: recorded on every new-card, learning, confirmation and follow-up pick of a card while the delay is randomised (the follow-up is the experiment's outcome), the arm agreeing with `learning_confirm_ms`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub assignment: Option<EventSchedulerAssignment>,
    /// Whether the card came from the user's request (for a new card; in earlier versions' records also to work ahead) rather than the scheduler's own choice.
    pub user_override: bool,
    /// The paced scheduler's constants, each absent from a record whose scheduler had no such rule. Durations in milliseconds: how long after a lapse in Shuhari (or a failure since, before it is recalled again) a review card returns, or after how many showings of other cards, whichever comes first; how long a learning card waits before it is shown again (the re-show gap), the picked card's own delay before its confirmation (stated only on a pick of a card in or entering its first day, and then the delay that applies to it), and how long a card is held after a passed confirmation before its follow-up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lapse_return_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lapse_return_showings: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learning_reshow_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learning_confirm_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learning_hold_ms: Option<i64>,
    /// No card not yet due is offered until its predicted recall has fallen below this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead_recall_max: Option<f32>,
    /// The order due cards are offered in; required in a paced record. Absent from records of the `threshold` scheduler, whose order was highest recall first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_order: Option<EventSchedulerDueOrder>,
    /// Which study the intake counted against the day's target, as `EventSchedulerIntakeStudy` says; required in a paced record. Absent from records written before it existed, whose intake counted every showing (`all`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intake_study: Option<EventSchedulerIntakeStudy>,
    /// Which cards not yet due were of the guessable kind, as `EventSchedulerGuessable` says; required in a paced record. Absent from records written before it existed, which decided by `first-sight`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guessable: Option<EventSchedulerGuessable>,
    /// What the intake charged for new cards' first days, by the rule it names; required in a paced record. Absent from records written before it existed, whose intake charged every new card 0.65 minutes and left the rests of the cards in their first day as they are.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub intake_cost: Option<EventSchedulerIntakeCost>,
    /// How many new cards could be shown then, and the first of them in order (at most `EVENT_NEW_NEXT_MAX`); stated for every new-card pick (the pick first), and allowed on any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_available: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "event_parts")]
    pub new_next: Vec<EventSchedulerNewCard>,
    /// Ordered by card id, then kind.
    #[serde(with = "event_parts")]
    pub anomalies: Vec<EventSchedulerAnomaly>,
    /// Eligible cards left out of the decision because their history cannot be used, by card id.
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "event_parts")]
    pub cards_excluded: Vec<EventSchedulerExcluded>,
    /// What the usefulness indicator said then, for the scheduler's own choice at that moment whatever was asked; absent from records written before it existed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub indicator: Option<EventSchedulerIndicator>,
    /// The efficiency table the decision read and the estimate it made with it; absent when no table for the model and settings in use was ready, and from records written before it existed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub efficiency: Option<EventSchedulerEfficiency>,
    #[serde(skip)]
    pub extra: EventExtra,
}

fn duration_check(what: &str, duration_ms: Option<i64>) -> Result<(), String> {
    match duration_ms {
        Some(duration_ms) if duration_ms < 0 => {
            Err(format!("{what} of {duration_ms} ms is not a duration"))
        }
        _ => Ok(()),
    }
}

fn assignment_check(assignment: &EventSchedulerAssignment) -> Result<(), String> {
    let (Some(experiment), Some(arm), Some(probability), Some(draw)) = (
        &assignment.experiment,
        &assignment.arm,
        assignment.probability,
        assignment.draw,
    ) else {
        return Err("an assignment states its experiment, arm, probability and draw".to_string());
    };
    experiment.known()?;
    arm.known()?;
    if !(probability > 0.0 && probability <= 1.0) {
        return Err(format!(
            "an assignment's probability of {probability} is not above 0 and at most 1"
        ));
    }
    if !(0.0..1.0).contains(&draw) {
        return Err(format!(
            "an assignment's draw of {draw} is not from 0 up to 1"
        ));
    }
    Ok(())
}

/// A pick ranked by recall names, at its rank, the card it put up with the recall it records; a paced record's pick is among its candidates where its place says (`scheduler_paced_pick_check`).
fn scheduler_ranked_check(record: &EventSchedulerRecord, card_id: &str) -> Result<(), String> {
    if record.name == SCHEDULER_PACED_NAME {
        scheduler_paced_pick_check(record, card_id)?;
    }
    if let (Some(EventSchedulerReason::Due), Some(rank)) = (&record.pick_reason, record.rank) {
        let ranked = usize::try_from(rank)
            .ok()
            .and_then(|rank| record.candidates.get(rank))
            .ok_or_else(|| format!("rank {rank} is not a candidate's place"))?;
        if ranked.card_id != card_id || ranked.predicted_recall != record.predicted_recall {
            return Err(format!(
                "the candidate at rank {rank} is the card put up, {card_id}, with the predicted recall the pick records"
            ));
        }
    }
    Ok(())
}

/// The reasons a paced record counts, in the order cards are offered: by tier (`event_paced_tier`), the returning reasons sharing the first. `Ahead`, which only earlier versions' records count, is last.
pub const EVENT_PACED_REASONS: [EventSchedulerReason; 10] = [
    EventSchedulerReason::LapseReturn,
    EventSchedulerReason::Learning,
    EventSchedulerReason::LearningConfirm,
    EventSchedulerReason::LearningFollowup,
    EventSchedulerReason::Due,
    EventSchedulerReason::New,
    EventSchedulerReason::Early,
    EventSchedulerReason::EarlyGuessable,
    EventSchedulerReason::EarlyUnestimated,
    EventSchedulerReason::Ahead,
];

/// The tier a reason's cards are offered in, 0 first: returning cards (lapse returns, learners and confirmations, ranked together by the moment their time came), then due cards, new cards, early cards, guessable ones and those with no estimate; cards ahead of time, which earlier versions offered after everything else and never with cards not due of the other kinds, last. An error for a reason the paced scheduler does not count.
pub fn event_paced_tier(reason: &EventSchedulerReason) -> Result<usize, String> {
    match reason {
        EventSchedulerReason::LapseReturn
        | EventSchedulerReason::Learning
        | EventSchedulerReason::LearningConfirm
        | EventSchedulerReason::LearningFollowup => Ok(0),
        EventSchedulerReason::Due => Ok(1),
        EventSchedulerReason::New => Ok(2),
        EventSchedulerReason::Early => Ok(3),
        EventSchedulerReason::EarlyGuessable => Ok(4),
        EventSchedulerReason::EarlyUnestimated => Ok(5),
        EventSchedulerReason::Ahead => Ok(6),
        other => Err(format!(
            "the paced scheduler counts no cards on offer for {:?}",
            other.as_str()
        )),
    }
}

impl EventSchedulerOfferedCounts {
    /// The count for one of `EVENT_PACED_REASONS`; a count of learners, of cards not yet due or of cards ahead of time that a record leaves out is 0 (see the type's documentation).
    pub fn count(&self, reason: &EventSchedulerReason) -> Result<u64, String> {
        let count = match reason {
            EventSchedulerReason::LapseReturn => self.lapse_return,
            // Absent from records written before learners were counted, when none were on offer.
            EventSchedulerReason::Learning => Some(self.learning.unwrap_or(0)),
            EventSchedulerReason::LearningConfirm => Some(self.learning_confirm.unwrap_or(0)),
            EventSchedulerReason::LearningFollowup => Some(self.learning_followup.unwrap_or(0)),
            EventSchedulerReason::Due => self.due,
            EventSchedulerReason::New => self.new,
            EventSchedulerReason::Early => Some(self.early.unwrap_or(0)),
            EventSchedulerReason::EarlyGuessable => Some(self.early_guessable.unwrap_or(0)),
            EventSchedulerReason::EarlyUnestimated => Some(self.early_unestimated.unwrap_or(0)),
            EventSchedulerReason::Ahead => Some(self.ahead.unwrap_or(0)),
            other => {
                return Err(format!(
                    "the paced scheduler counts no cards on offer for {:?}",
                    other.as_str()
                ));
            }
        };
        count.ok_or_else(|| {
            format!(
                "the count of cards on offer for {:?} is stated",
                reason.as_str()
            )
        })
    }
}

/// Of a paced record's candidates in `tier`: how many cards were on offer in it, how many it lists at most without an appended pick (the count, or `EVENT_CANDIDATES_TIER_MAX` if that is smaller), and where its place among every card on offer starts.
fn paced_tier_span(
    counts: &EventSchedulerOfferedCounts,
    tier: usize,
) -> Result<(u64, u64, u64), String> {
    let (mut count, mut offset) = (0, 0);
    for reason in &EVENT_PACED_REASONS {
        let reason_tier = event_paced_tier(reason)?;
        if reason_tier < tier {
            offset += counts.count(reason)?;
        } else if reason_tier == tier {
            count += counts.count(reason)?;
        }
    }
    Ok((count, count.min(EVENT_CANDIDATES_TIER_MAX as u64), offset))
}

/// A paced record states its constants, the cards on offer by reason, and the pick's place; it lists, in offer order, the first cards of each tier up to the cap (the pick appended after them if it lies beyond), and a pick of the scheduler's own is the first card on offer. Its confirmation delay is one of the arms', and an assignment, which only a new-card, learning or confirmation pick carries, agrees with it.
fn scheduler_paced_check(record: &EventSchedulerRecord) -> Result<(), String> {
    if record.due_order != Some(EventSchedulerDueOrder::LowestFirst) {
        return Err("a paced record offers due cards lowest recall first, and says so".to_string());
    }
    if record.lapse_return_ms.is_none()
        || record.lapse_return_showings.is_none()
        || record.ahead_recall_max.is_none()
        || record.learning_reshow_ms.is_none()
        || record.learning_hold_ms.is_none()
    {
        return Err("a paced record states its lapse-return spacing and showings, its ahead-of-time limit and its learning re-show and hold".to_string());
    }
    if record.intake_study.is_none() {
        return Err(
            "a paced record states which study its intake counted against the day's target"
                .to_string(),
        );
    }
    if record.guessable.is_none() {
        return Err(
            "a paced record states by which rule cards were of the guessable kind".to_string(),
        );
    }
    if record.intake_cost.is_none() {
        return Err(
            "a paced record states what its intake charged for new cards' first days".to_string(),
        );
    }
    scheduler_confirm_check(record)?;
    let counts = record
        .offered_counts
        .as_ref()
        .ok_or("a paced record counts the cards on offer")?;
    if counts.learning.is_none()
        || counts.learning_confirm.is_none()
        || counts.learning_followup.is_none()
        || counts.early.is_none()
        || counts.early_guessable.is_none()
        || counts.early_unestimated.is_none()
    {
        return Err(
            "a paced record counts every reason, learners and cards not yet due included"
                .to_string(),
        );
    }
    if counts.ahead.is_some() {
        return Err("only earlier versions' records count cards ahead of time".to_string());
    }
    let place = record
        .place
        .ok_or("a paced record states the pick's place")?;
    if !record.user_override && place != 0 {
        return Err("a pick of the scheduler's own is the first card on offer".to_string());
    }
    let mut tier_last = 0;
    let mut due_recall_last = f32::NEG_INFINITY;
    let mut early_last = f64::INFINITY;
    for candidate in &record.candidates {
        let reason = candidate
            .reason
            .as_ref()
            .ok_or("every candidate states its reason")?;
        let tier = event_paced_tier(reason)?;
        if tier < tier_last {
            return Err("the candidates are listed by tier in offer order".to_string());
        }
        tier_last = tier;
        if *reason == EventSchedulerReason::Due {
            let recall = candidate
                .predicted_recall
                .ok_or("a due candidate has a predicted recall")?;
            if recall < due_recall_last {
                return Err("due candidates are listed lowest recall first".to_string());
            }
            due_recall_last = recall;
        }
        if *reason == EventSchedulerReason::Early {
            let efficiency = candidate
                .efficiency
                .ok_or("an early candidate states its efficiency")?;
            if efficiency > early_last {
                return Err("early candidates are listed highest efficiency first".to_string());
            }
            early_last = efficiency;
        }
    }
    let estimated_offered = counts.count(&EventSchedulerReason::Early)? > 0
        || counts.count(&EventSchedulerReason::EarlyGuessable)? > 0;
    if estimated_offered && !scheduler_estimated(record) {
        return Err(
            "a record with early or guessable cards on offer states the efficiency estimate they were ordered by"
                .to_string(),
        );
    }
    let pick_reason = record
        .pick_reason
        .as_ref()
        .ok_or("the pick states its reason")?;
    let pick_tier = event_paced_tier(pick_reason)?;
    let tiers: BTreeSet<usize> = EVENT_PACED_REASONS
        .iter()
        .map(event_paced_tier)
        .collect::<Result<_, _>>()?;
    for tier in tiers {
        let (count, listed_max, _) = paced_tier_span(counts, tier)?;
        let listed = record
            .candidates
            .iter()
            .filter(|candidate| {
                candidate
                    .reason
                    .as_ref()
                    .is_some_and(|reason| event_paced_tier(reason) == Ok(tier))
            })
            .count() as u64;
        let appended = tier == pick_tier && listed == listed_max + 1 && listed_max < count;
        if listed != listed_max && !appended {
            return Err(format!(
                "{listed} candidates listed for tier {tier} where {count} are on offer and at most {listed_max} are listed"
            ));
        }
    }
    Ok(())
}

/// The card a paced record's review or abandonment put up is among its candidates, with the reason and recall its pick records, at the place the pick records.
fn scheduler_paced_pick_check(record: &EventSchedulerRecord, card_id: &str) -> Result<(), String> {
    let (Some(counts), Some(place), Some(reason)) = (
        record.offered_counts.as_ref(),
        record.place,
        record.pick_reason.as_ref(),
    ) else {
        return Err(
            "a paced record counts the cards on offer and states the pick, its reason and place"
                .to_string(),
        );
    };
    let index = record
        .candidates
        .iter()
        .position(|candidate| candidate.card_id == card_id)
        .ok_or_else(|| format!("the card put up, {card_id}, is among the candidates"))?;
    let listed = &record.candidates[index];
    if listed.reason.as_ref() != Some(reason) || listed.predicted_recall != record.predicted_recall
    {
        return Err(format!(
            "the card put up, {card_id}, is listed with the reason and recall its pick records"
        ));
    }
    let card_efficiency = record
        .efficiency
        .as_ref()
        .and_then(|efficiency| efficiency.card);
    if matches!(
        reason,
        EventSchedulerReason::Early | EventSchedulerReason::EarlyGuessable
    ) && listed.efficiency != card_efficiency
    {
        return Err(format!(
            "the card put up, {card_id}, is listed with the efficiency its pick records"
        ));
    }
    let tier = event_paced_tier(reason)?;
    let in_tier = |candidate: &EventSchedulerCandidate| {
        candidate
            .reason
            .as_ref()
            .is_some_and(|other| event_paced_tier(other) == Ok(tier))
    };
    let within = record.candidates[..index]
        .iter()
        .filter(|candidate| in_tier(candidate))
        .count() as u64;
    let (count, listed_max, offset) = paced_tier_span(counts, tier)?;
    let listed_in_tier = record
        .candidates
        .iter()
        .filter(|candidate| in_tier(candidate))
        .count() as u64;
    if listed_in_tier > listed_max && within != listed_max {
        return Err(
            "only the pick is listed beyond its reason's first cards, after them".to_string(),
        );
    }
    let place_ok = if within < listed_max {
        place == offset + within
    } else {
        // Appended after the first ones listed: its place is beyond them.
        (offset + listed_max..offset + count).contains(&place)
    };
    if !place_ok {
        return Err(format!(
            "the card put up is listed where its place {place} among the cards on offer says"
        ));
    }
    Ok(())
}

/// A paced record's confirmation delay and assignment: the delay, one of the experiment's arms, is stated exactly on a pick of a card in or entering its first day (a new card, a learner, a confirmation, a follow-up), as it is the card's own and not the scheduler's; an assignment only on such a pick, to the confirmation-delay experiment's arm of that delay, drawn as `scheduler::SchedulerConfirmArm::of_draw` draws, with its probability.
fn scheduler_confirm_check(record: &EventSchedulerRecord) -> Result<(), String> {
    let first_day = matches!(
        record.pick_reason,
        Some(
            EventSchedulerReason::New
                | EventSchedulerReason::Learning
                | EventSchedulerReason::LearningConfirm
                | EventSchedulerReason::LearningFollowup
        )
    );
    let Some(confirm_ms) = record.learning_confirm_ms else {
        return if first_day {
            Err(
                "a pick of a card in its first day states the card's confirmation delay"
                    .to_string(),
            )
        } else if record.assignment.is_some() {
            Err("only a pick of a card in its first day records an assignment".to_string())
        } else {
            Ok(())
        };
    };
    if !first_day {
        return Err(
            "only a pick of a card in its first day states a confirmation delay".to_string(),
        );
    }
    let arm = SchedulerConfirmArm::ALL
        .into_iter()
        .find(|arm| arm.delay_ms() == confirm_ms)
        .ok_or_else(|| {
            format!("a confirmation delay of {confirm_ms} ms is not one of the experiment's arms")
        })?;
    let Some(assignment) = &record.assignment else {
        return Ok(());
    };
    if assignment.experiment != Some(EventAssignmentExperiment::LearningConfirmDelay) {
        return Err(
            "a paced record's assignment is to the confirmation-delay experiment".to_string(),
        );
    }
    if assignment.arm != Some(arm.into()) {
        return Err("the assignment's arm is the record's confirmation delay".to_string());
    }
    if assignment.probability != Some(SCHEDULER_CONFIRM_ARM_PROBABILITY) {
        return Err(format!(
            "each arm of the confirmation-delay experiment has probability {SCHEDULER_CONFIRM_ARM_PROBABILITY}"
        ));
    }
    if assignment.draw.map(SchedulerConfirmArm::of_draw) != Some(arm) {
        return Err("the assignment's draw puts the card in its arm".to_string());
    }
    Ok(())
}

/// An arm as the log names it.
impl From<SchedulerConfirmArm> for EventAssignmentArm {
    fn from(arm: SchedulerConfirmArm) -> EventAssignmentArm {
        match arm {
            SchedulerConfirmArm::Minute1 => EventAssignmentArm::Confirm1m,
            SchedulerConfirmArm::Minutes10 => EventAssignmentArm::Confirm10m,
        }
    }
}

/// The paced scheduler's constants, where given, are in range.
fn scheduler_constants_check(record: &EventSchedulerRecord) -> Result<(), String> {
    duration_check("a lapse return", record.lapse_return_ms)?;
    duration_check("a learning re-show", record.learning_reshow_ms)?;
    duration_check("a learning confirmation", record.learning_confirm_ms)?;
    duration_check("a learning hold", record.learning_hold_ms)?;
    if record.lapse_return_showings == Some(0) {
        return Err("a lapse returns after at least one other showing".to_string());
    }
    if let Some(recall) = record.ahead_recall_max
        && !(recall > 0.0 && recall <= 1.0)
    {
        return Err(format!(
            "an ahead-of-time recall limit of {recall} is not above 0 and at most 1"
        ));
    }
    if let Some(order) = &record.due_order {
        order.known()?;
    }
    if let Some(intake_study) = &record.intake_study {
        intake_study.known()?;
    }
    if let Some(guessable) = &record.guessable {
        guessable.known()?;
    }
    if let Some(cost) = &record.intake_cost {
        scheduler_intake_cost_check(record, cost)?;
    }
    Ok(())
}

event_fields_checked!(EventSchedulerRecord, |record| {
    record.pick.known()?;
    for anomaly in &record.anomalies {
        anomaly.kind.known()?;
    }
    if record.randomised != record.randomisation_probability.is_some() {
        return Err(
            "a randomisation probability is given exactly when the pick was randomised".to_string(),
        );
    }
    scheduler_constants_check(record)?;
    for candidate in &record.candidates {
        let reason = candidate
            .reason
            .as_ref()
            .ok_or_else(|| format!("candidate {} states why it was on offer", candidate.card_id))?;
        reason.known()?;
        // A new card has no history to predict from; every other card on offer has one.
        if (*reason == EventSchedulerReason::New) == candidate.predicted_recall.is_some() {
            return Err(format!(
                "candidate {} has a predicted recall exactly when it is not new",
                candidate.card_id
            ));
        }
        match (reason, candidate.efficiency) {
            (
                EventSchedulerReason::Early | EventSchedulerReason::EarlyGuessable,
                Some(efficiency),
            ) if !efficiency.is_finite() => {
                return Err(format!(
                    "candidate {}'s efficiency of {efficiency} is not a finite number",
                    candidate.card_id
                ));
            }
            (EventSchedulerReason::Early | EventSchedulerReason::EarlyGuessable, _) | (_, None) => {
            }
            (_, Some(_)) => {
                return Err(format!(
                    "candidate {} states an efficiency, which only an early or guessable card has",
                    candidate.card_id
                ));
            }
        }
    }
    if let Some(efficiency) = &record.efficiency {
        scheduler_efficiency_check(record, efficiency)?;
    }
    if let Some(assignment) = &record.assignment {
        assignment_check(assignment)?;
    }
    if let Some(indicator) = &record.indicator {
        scheduler_indicator_check(record, indicator)?;
    }
    let reason = record
        .pick_reason
        .as_ref()
        .ok_or("the pick states its reason")?;
    reason.known()?;
    if record.name == SCHEDULER_PACED_NAME {
        scheduler_paced_check(record)?;
    }
    match reason {
        EventSchedulerReason::New => {
            if record.pick != EventSchedulerPick::New {
                return Err("a pick for a new card is a new-card pick".to_string());
            }
            if record.predicted_recall.is_some()
                || record.rank.is_some()
                || record.new_available.is_none()
                || record.new_next.is_empty()
            {
                return Err(
                    "a new-card pick has no predicted recall or rank, and lists the new cards"
                        .to_string(),
                );
            }
            return Ok(());
        }
        // A user may ask for a new card; every other pick is the scheduler's own, cards not yet due included. Only earlier versions, which offered cards not due on request alone, picked a card ahead of time.
        EventSchedulerReason::Ahead => {
            return Err(
                "a card ahead of time is picked only by earlier versions, which offered cards not due on request"
                    .to_string(),
            );
        }
        EventSchedulerReason::Early if !scheduler_estimated(record) => {
            return Err("an early pick states the efficiency estimate it was made by".to_string());
        }
        _ if record.user_override => {
            return Err(format!(
                "a pick for {:?} is the scheduler's own, not the user's request",
                reason.as_str()
            ));
        }
        _ => {}
    }
    if record.pick != EventSchedulerPick::Review {
        return Err(format!("a pick for {:?} is a review pick", reason.as_str()));
    }
    if record.predicted_recall.is_none() {
        return Err("a review pick has a predicted recall".to_string());
    }
    match (reason, record.rank) {
        (EventSchedulerReason::Due, Some(rank)) => {
            let ranked = usize::try_from(rank)
                .ok()
                .and_then(|rank| record.candidates.get(rank))
                .ok_or_else(|| format!("rank {rank} is not a candidate's place"))?;
            if ranked.reason != Some(EventSchedulerReason::Due) {
                return Err(format!(
                    "a due pick's rank {rank} names a candidate that is not due"
                ));
            }
            Ok(())
        }
        (EventSchedulerReason::Due, None) => {
            Err("a due pick has its rank among the candidates by recall".to_string())
        }
        (_, Some(_)) => Err(format!(
            "a pick for {:?} is not ranked by recall, so it has no rank",
            reason.as_str()
        )),
        (_, None) => Ok(()),
    }
});

/// One review: a card shown, its answer revealed and either graded or, after a stuck press, moved on from. Written when the review ends (the grade, the continue after a stuck press, or abandoning the card after one), so it carries everything that happened while the card was up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventReview {
    pub card_id: String,
    #[serde(with = "event_part")]
    pub content: EventCardContent,
    pub response_mode: EventResponseMode,
    /// When the question frame had finished loading.
    pub shown_ms: i64,
    pub shown_received_ms: i64,
    pub reveal_button: EventRevealButton,
    pub reveal_ms: i64,
    pub reveal_received_ms: i64,
    /// When the answer frame had finished loading. Absent only after a stuck press whose card was abandoned before the front end reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_shown_ms: Option<i64>,
    /// When the grade was given; absent for a stuck press, as is `answered_received_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_received_ms: Option<i64>,
    /// 1 (Again) to 4 (Easy); absent for a stuck press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<u8>,
    /// Whether the user marked the grade as a guess, which the model counts as not recalled whatever was pressed (`history::HistoryInForce::model_grade`). Absent means not marked: from a stuck press, which cannot be a guess, and from reviews written before the mark existed; this version states it on every graded review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guessed: Option<bool>,
    /// After a stuck press: when the user moved on. Absent, with `continued_received_ms`, if the card was abandoned instead, and for a graded review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_received_ms: Option<i64>,
    /// Every focus lapse while the card was up, in the order reported.
    #[serde(with = "event_parts")]
    pub focus_lapses: Vec<EventFocusLapse>,
    #[serde(with = "event_part")]
    pub scheduler: EventSchedulerRecord,
    /// True for a review a script drove (`shuhari-cli review-once`) rather than a person; absent for a person's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripted: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventReview, |review| {
    card_id_anki_parse(&review.card_id)?;
    review.response_mode.known()?;
    review.scheduler.write_check()?;
    scheduler_ranked_check(&review.scheduler, &review.card_id)?;
    let answered = [
        review.answered_ms.is_some(),
        review.answered_received_ms.is_some(),
        review.grade.is_some(),
    ];
    let continued = [
        review.continued_ms.is_some(),
        review.continued_received_ms.is_some(),
    ];
    match &review.reveal_button {
        EventRevealButton::Show => {
            if !answered.iter().all(|&present| present) || review.answer_shown_ms.is_none() {
                return Err(
                    "a shown answer has its display time, its answer times and a grade".to_string(),
                );
            }
            if review.guessed.is_none() {
                return Err("a graded review states whether it was marked a guess".to_string());
            }
            if continued.iter().any(|&present| present) {
                return Err("only a stuck press is continued from".to_string());
            }
            review.grade.map_or(Ok(()), grade_check)
        }
        EventRevealButton::Stuck => {
            if answered.iter().any(|&present| present) {
                return Err("a stuck press has no answer times or grade".to_string());
            }
            if review.guessed.is_some() {
                return Err("a stuck press cannot be a guess, so it has no guess mark".to_string());
            }
            present_together("the continue times", &continued)
        }
        other => other.known(),
    }
});

/// A later change to a review's grade, its guess mark, or both: each field present replaces what was in force, each absent leaves it as it was. For each of the two, the latest correction of a review in the log that carries it wins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventReviewCorrection {
    /// The `review` event corrected.
    pub review_event_id: String,
    /// Present in every correction written before the guess mark existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guessed: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventReviewCorrection, |correction| {
    if correction.grade.is_none() && correction.guessed.is_none() {
        return Err("a correction changes the grade, the guess mark or both".to_string());
    }
    correction.grade.map_or(Ok(()), grade_check)
});

/// A card that was put up and left without an answer. Not a review; a showing, if it was shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventReviewAbandoned {
    pub card_id: String,
    #[serde(with = "event_part")]
    pub content: EventCardContent,
    /// When the question frame had finished loading; absent if it never reported that, as is `shown_received_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_received_ms: Option<i64>,
    /// Whether "Show answer" had been pressed; its times are then present.
    pub answer_shown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal_received_ms: Option<i64>,
    /// When the answer frame had finished loading, if the front end reported it on abandoning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_shown_ms: Option<i64>,
    pub abandoned_received_ms: i64,
    #[serde(with = "event_parts")]
    pub focus_lapses: Vec<EventFocusLapse>,
    #[serde(with = "event_part")]
    pub scheduler: EventSchedulerRecord,
    /// As for `EventReview::scripted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripted: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventReviewAbandoned, |abandoned| {
    card_id_anki_parse(&abandoned.card_id)?;
    abandoned.scheduler.write_check()?;
    scheduler_ranked_check(&abandoned.scheduler, &abandoned.card_id)?;
    present_together(
        "the shown times",
        &[
            abandoned.shown_ms.is_some(),
            abandoned.shown_received_ms.is_some(),
        ],
    )?;
    let revealed = [
        abandoned.reveal_ms.is_some(),
        abandoned.reveal_received_ms.is_some(),
    ];
    if revealed != [abandoned.answer_shown; 2] {
        return Err("the reveal times are present exactly when the answer was shown".to_string());
    }
    if abandoned.answer_shown_ms.is_some() && !abandoned.answer_shown {
        return Err("an answer display time needs a shown answer".to_string());
    }
    if abandoned.answer_shown && abandoned.shown_ms.is_none() {
        return Err("an answer was shown for a question never reported shown".to_string());
    }
    Ok(())
});

/// This store now holds every event the mailbox `mailbox_id` numbered up to `mailbox_through` (`session::Session::events_merge`): written once per merge that brought in any event but such a marker. The events' times cannot tell what a device knew when it decided (a review made offline at 10:00 and merged at 18:00 was unknown to another device's decision at 14:00); with these markers that can be worked out later. Nothing is folded from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSyncMerged {
    pub mailbox_id: String,
    /// The mailbox's number for the last event it gave this store; it numbers events as they reach it, from 1.
    pub mailbox_through: i64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventSyncMerged, |marker| {
    if marker.mailbox_id.is_empty() {
        return Err("a merge marker names its mailbox".to_string());
    }
    if marker.mailbox_through < 1 {
        return Err(format!(
            "a mailbox numbers its events from 1, not {}",
            marker.mailbox_through
        ));
    }
    Ok(())
});

event_payload!(EventImport, "import");
event_payload!(EventDeckHandover, "deck-handover");
event_payload!(EventSettings, "settings");
event_payload!(EventModelFit, "model-fit");
event_payload!(EventModelFitKept, "model-fit-kept");
event_payload!(EventReview, "review");
event_payload!(EventReviewCorrection, "review-correction");
event_payload!(EventReviewAbandoned, "review-abandoned");
event_payload!(EventSyncMerged, "sync-merged");

event_fields_plain!(
    EventImport,
    EventDeckImport,
    EventDeckImportDeck,
    EventModelFitReplaced,
    EventClient,
    EventHandoverCard,
    EventCardContent,
    EventFocusLapse,
    EventSchedulerCandidate,
    EventSchedulerNewCard,
    EventSchedulerExcluded,
    EventSchedulerAnomaly,
    EventSchedulerAssignment,
    EventSchedulerOfferedCounts,
    EventSchedulerIndicator,
    EventSchedulerEfficiency,
    EventSchedulerIntakeCost,
    EventSchedulerIntakeDeck,
);

/// The typed view of an event's kind and payload.
#[derive(Clone, Debug, PartialEq)]
pub enum EventBody {
    Import(EventImport),
    DeckHandover(EventDeckHandover),
    Settings(EventSettings),
    ModelFit(EventModelFit),
    ModelFitKept(EventModelFitKept),
    Review(EventReview),
    ReviewCorrection(EventReviewCorrection),
    ReviewAbandoned(EventReviewAbandoned),
    SyncMerged(EventSyncMerged),
    /// A kind this version does not know, with its payload text exactly as stored.
    Unknown {
        kind: String,
        payload: String,
    },
}

impl EventBody {
    /// Reads a payload; the error says what is wrong with it.
    pub fn parse(kind: &str, payload: &str) -> Result<EventBody, String> {
        Ok(match kind {
            EventImport::KIND => EventBody::Import(event_payload_parse(payload)?),
            EventDeckHandover::KIND => EventBody::DeckHandover(event_payload_parse(payload)?),
            EventSettings::KIND => EventBody::Settings(event_payload_parse(payload)?),
            EventModelFit::KIND => EventBody::ModelFit(event_payload_parse(payload)?),
            EventModelFitKept::KIND => EventBody::ModelFitKept(event_payload_parse(payload)?),
            EventReview::KIND => EventBody::Review(event_payload_parse(payload)?),
            EventReviewCorrection::KIND => {
                EventBody::ReviewCorrection(event_payload_parse(payload)?)
            }
            EventReviewAbandoned::KIND => EventBody::ReviewAbandoned(event_payload_parse(payload)?),
            EventSyncMerged::KIND => EventBody::SyncMerged(event_payload_parse(payload)?),
            _ => EventBody::Unknown {
                kind: kind.to_string(),
                payload: payload.to_string(),
            },
        })
    }
}

/// The top-level fields of an object, in order, each value as its JSON text.
struct PayloadEntries(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for PayloadEntries {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<PayloadEntries, D::Error> {
        struct EntriesVisitor;
        impl<'de> Visitor<'de> for EntriesVisitor {
            type Value = PayloadEntries;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<PayloadEntries, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<String, Box<RawValue>>()? {
                    entries.push(entry);
                }
                Ok(PayloadEntries(entries))
            }
        }
        deserializer.deserialize_map(EntriesVisitor)
    }
}

/// Reads an object, a whole payload or a nested part of one, keeping fields the type does not name in its `extra`, as their exact text. Applies no rules beyond the types (see the module documentation).
pub fn event_payload_parse<P: EventFields>(text: &str) -> Result<P, String> {
    let PayloadEntries(entries) = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut seen = HashSet::new();
    if let Some((duplicate, _)) = entries.iter().find(|(key, _)| !seen.insert(key.as_str())) {
        return Err(format!("field {duplicate:?} appears more than once"));
    }
    let mut payload: P = serde_json::from_str(text).map_err(|error| error.to_string())?;
    // The names the type itself writes are the ones it knows; every other field is extra. Read back from the written text, so nested values kept as raw text (which may hold numbers no `f64` can) are never parsed.
    let written = serde_json::to_string(&payload).map_err(|error| error.to_string())?;
    let PayloadEntries(own) = serde_json::from_str(&written).map_err(|error| {
        format!(
            "the {} type does not serialise to an object: {error}",
            std::any::type_name::<P>()
        )
    })?;
    let known: HashSet<String> = own.into_iter().map(|(key, _)| key).collect();
    payload.extra_mut().entries = entries
        .into_iter()
        .filter(|(key, _)| !known.contains(key))
        .collect();
    Ok(payload)
}

/// Writes an object: the type's own fields, then its `extra` fields with their text unchanged.
pub fn event_payload_write<P: EventFields>(payload: &P) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(payload)?;
    let extra = &payload.extra().entries;
    if extra.is_empty() {
        return Ok(text);
    }
    text.pop();
    for (key, value) in extra {
        if !text.ends_with('{') {
            text.push(',');
        }
        text.push_str(&serde_json::to_string(key)?);
        text.push(':');
        text.push_str(value.get());
    }
    text.push('}');
    Ok(text)
}

/// `#[serde(with = "event_part")]` for a nested object that keeps its unknown fields.
pub mod event_part {
    use serde::de::Error as _;
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::value::RawValue;

    use super::{EventFields, event_payload_parse, event_payload_write};

    pub fn serialize<T: EventFields, S: Serializer>(
        value: &T,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let text = event_payload_write(value).map_err(S::Error::custom)?;
        RawValue::from_string(text)
            .map_err(S::Error::custom)?
            .serialize(serializer)
    }

    pub fn deserialize<'de, T: EventFields, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<T, D::Error> {
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        event_payload_parse(raw.get()).map_err(D::Error::custom)
    }
}

/// `#[serde(default, skip_serializing_if = "Option::is_none", with = "event_part_option")]` for an optional nested object that keeps its unknown fields.
pub mod event_part_option {
    use serde::{Deserialize, Deserializer, Serializer};
    use serde_json::value::RawValue;

    use super::EventFields;

    pub fn serialize<T: EventFields, S: Serializer>(
        value: &Option<T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => super::event_part::serialize(value, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: EventFields, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        use serde::de::Error as _;
        Option::<Box<RawValue>>::deserialize(deserializer)?
            .map(|raw| super::event_payload_parse(raw.get()).map_err(D::Error::custom))
            .transpose()
    }
}

/// `#[serde(with = "event_parts")]` for a list of nested objects that keep their unknown fields.
pub mod event_parts {
    use serde::de::Error as _;
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::value::RawValue;

    use super::{EventFields, event_payload_parse, event_payload_write};

    pub fn serialize<T: EventFields, S: Serializer>(
        values: &[T],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let raws = values
            .iter()
            .map(|value| {
                let text = event_payload_write(value).map_err(S::Error::custom)?;
                RawValue::from_string(text).map_err(S::Error::custom)
            })
            .collect::<Result<Vec<Box<RawValue>>, S::Error>>()?;
        raws.serialize(serializer)
    }

    pub fn deserialize<'de, T: EventFields, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<T>, D::Error> {
        Vec::<Box<RawValue>>::deserialize(deserializer)?
            .iter()
            .map(|raw| event_payload_parse(raw.get()).map_err(D::Error::custom))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import_json() -> serde_json::Value {
        serde_json::json!({
            "source_path": "/a/collection.anki2",
            "source_path_canonical": "/b/collection.anki2",
            "snapshot_sha256": "00",
            "anki_schema_version": 18,
            "rows_revlog": 1, "rows_cards": 2, "rows_notes": 3, "rows_decks": 4, "rows_notetypes": 5, "rows_graves": 6,
            "revlog_new": 7, "revlog_changed": 8, "revlog_vanished": 9, "revlog_reappeared": 10,
        })
    }

    #[test]
    fn event_body_unknown_kind_keeps_payload_text() {
        let payload = "{ \"a\" : 1.0 }";
        assert_eq!(
            EventBody::parse("later-kind", payload).unwrap(),
            EventBody::Unknown {
                kind: "later-kind".to_string(),
                payload: payload.to_string()
            }
        );
    }

    #[test]
    fn event_import_keeps_unknown_fields_as_exact_text() {
        let known = import_json().to_string();
        let text = format!(
            "{},\"later\":[1, \"two\"],\"big\":123456789012345678901234567890,\"float\":0.1000000000000000055511151231257827,\"huge\":1e400}}",
            &known[..known.len() - 1]
        );
        let EventBody::Import(import) = EventBody::parse("import", &text).unwrap() else {
            panic!("expected an import")
        };
        assert_eq!(import.revlog_reappeared, 10);
        assert_eq!(import.extra.len(), 4);
        assert_eq!(import.extra.get("later"), Some("[1, \"two\"]"));
        assert_eq!(
            import.extra.get("big"),
            Some("123456789012345678901234567890")
        );
        assert_eq!(
            import.extra.get("float"),
            Some("0.1000000000000000055511151231257827")
        );
        assert_eq!(import.extra.get("huge"), Some("1e400"));
        let written = event_payload_write(&import).unwrap();
        assert_eq!(
            event_payload_parse::<EventImport>(&written).unwrap(),
            import
        );
        assert!(written.ends_with(",\"later\":[1, \"two\"],\"big\":123456789012345678901234567890,\"float\":0.1000000000000000055511151231257827,\"huge\":1e400}"), "{written}");
    }

    #[test]
    fn event_import_write_without_extra_is_plain_serde() {
        let EventBody::Import(import) =
            EventBody::parse("import", &import_json().to_string()).unwrap()
        else {
            panic!("expected an import")
        };
        assert!(import.extra.is_empty());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&event_payload_write(&import).unwrap())
                .unwrap(),
            import_json()
        );
    }

    #[test]
    fn event_import_missing_field_is_an_error() {
        let mut json = import_json();
        json.as_object_mut().unwrap().remove("revlog_new");
        assert!(EventBody::parse("import", &json.to_string()).is_err());
    }

    #[test]
    fn event_import_duplicate_key_is_an_error() {
        let known = import_json().to_string();
        assert!(
            EventBody::parse(
                "import",
                &format!("{},\"x\":1,\"x\":2}}", &known[..known.len() - 1])
            )
            .is_err()
        );
        assert!(
            EventBody::parse(
                "import",
                &format!("{},\"revlog_new\":1}}", &known[..known.len() - 1])
            )
            .is_err()
        );
    }

    #[test]
    fn event_import_lone_surrogate_kept_in_extra_refused_in_known_field() {
        let known = import_json().to_string();
        let EventBody::Import(import) = EventBody::parse(
            "import",
            &format!("{},\"x\":\"\\ud800\"}}", &known[..known.len() - 1]),
        )
        .unwrap() else {
            panic!("expected an import")
        };
        assert_eq!(import.extra.get("x"), Some("\"\\ud800\""));
        let mut json = import_json();
        json["source_path"] = serde_json::json!("placeholder");
        let text = json.to_string().replace("placeholder", "\\ud800");
        assert!(EventBody::parse("import", &text).is_err());
    }

    #[test]
    fn event_import_non_object_is_an_error() {
        assert!(EventBody::parse("import", "[1]").is_err());
    }
}
