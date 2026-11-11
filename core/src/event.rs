//! The shapes of persisted events. A persisted format: fields are keyed by name, a field added later must be optional (`Option` with `#[serde(default)]`, or `#[serde(default)]`), and fields this version does not know are kept in `extra`, as their exact JSON text, so a typed view drops and alters nothing a newer writer put there. The same holds inside a payload: every nested object (`EventFields`, carried with `#[serde(with = "event_part")]`, `event_part_option` or `event_parts`) keeps its own unknown fields. Closed sets of words (`event_vocabulary!` types) keep a word this version does not know in their `Other` variant.
//!
//! **The reader takes anything of the right types; the rules are the writer's.** A rule across fields (a stuck press has no grade) or a range of values (a grade is 1 to 4, a threshold below 1) is checked by `EventFields::write_check` when an event is appended (`store_event::event_append`), never when one is read: a later version may relax a rule or widen a range, and its events must still load here. Whoever interprets a typed view decides what to do with a payload our writer would not have produced (see `card_history`). The one exception is a duplicate key, refused on read because which value counts would be a guess; our writer cannot produce one, nor a lone UTF-16 surrogate, which a typed `String` field refuses but `extra` keeps as text.
//!
//! **Times.** Every field named `…_ms` is a moment in Unix epoch milliseconds (UTC), except the durations `reshow_gap_ms` and those spelled as such. Which clock made it: a `…_received_ms` field, `decided_ms`, `abandoned_received_ms`, and the event envelope's `time_ms` are the core's injected clock when the step reached it; every other moment in a review event (`shown_ms`, `reveal_ms`, `answer_shown_ms`, `answered_ms`, `continued_ms`, the focus lapses) is the front end's own stamp of when the user saw or did the thing; a revlog-derived or `data_cutoff_ms` time is Anki's (the device that reviewed). Ezber orders its own events by their place in the log (`seq`), never by these times (see `card_history`).
//!
//! The stored payload text is the truth; a typed view is a reading of it. Rows are append-only, so a typed view is never written back over a row; `event_payload_write` exists for new rows and to show that a view reproduces what it read.
//!
//! To add a kind: a payload struct with an `#[serde(skip)] extra: EventExtra` field and an optional `client`, an `EventFields` impl and an `event_payload!` line naming its kind, and a variant in `EventBody` matched in `EventBody::parse`. A nested object type gets the `extra` field and an `EventFields` impl too.

use std::collections::HashSet;
use std::fmt;

use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

use crate::scheduler::SchedulerThreshold;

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
            pub fn as_str(&self) -> &str {
                match self {
                    $($name::$variant => $text,)*
                    $name::Other(text) => text,
                }
            }

            fn known(&self) -> Result<(), String> {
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
    /// The program's crate name, such as `ezber-cli`.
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
            build: option_env!("EZBER_BUILD_ID").map(str::to_string),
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
    /// Cards Ezber cannot render, and so never schedules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_unsupported: Option<u64>,
    /// Anki revlog rows of handed-over cards dated after they came under Ezber, which the history rule uses (graded reviews): kept and reported.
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

/// Ezber takes over the scheduling of one Anki deck's cards, or, for a deck already handed over, refreshes the record of which of its cards Anki has suspended. Per deck id: a parent deck's handover does not cover its children. The deck is Ezber's from its first handover on.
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

/// The scheduler's settings from now on, both stated in full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSettings {
    pub recall_threshold: f32,
    /// A duration in milliseconds.
    pub reshow_gap_ms: i64,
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
    SchedulerThreshold::new(settings.recall_threshold, settings.reshow_gap_ms)
        .map(|_| ())
        .map_err(|error| error.to_string())
});

event_vocabulary!(
    EventModelSource {
        /// Fitted by Ezber to the store's reviews.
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
    if margin_beaten(
        kept.best_loss,
        &kept.best_kind,
        kept.incumbent_loss,
        &kept.incumbent_kind,
        kept.margin_same_kind,
        kept.margin_other_kind,
    ) {
        return Err(
            "a fit better by the margin for its kind replaces the model; it is not kept"
                .to_string(),
        );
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

/// A candidate of a decision.
///
/// Every candidate is recorded, lossless over small: on the owner's collection (324 cards handed over, 31 to 34 candidates) a review event was about 3 KB, a candidate about 60 bytes, so a full collection of 775 cards all overdue would add some 47 KB to one event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerCandidate {
    pub card_id: String,
    pub predicted_recall: f32,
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

/// The new cards a new-card pick chose among: at most this many, first in order, are recorded.
pub const EVENT_NEW_NEXT_MAX: usize = 10;

/// What the scheduler did to put a card in front of the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventSchedulerRecord {
    /// The scheduler's name, such as `threshold`.
    pub name: String,
    /// The settings used for the decision, whether from a settings event or the defaults.
    pub recall_threshold: f32,
    pub reshow_gap_ms: i64,
    /// The `model-fit` event whose parameters predicted recall.
    pub model_fit_event_id: String,
    /// The core clock at the decision.
    pub decided_ms: i64,
    pub pick: EventSchedulerPick,
    /// The picked card's predicted recall; absent for a new card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted_recall: Option<f32>,
    /// The picked card's 0-based place among the candidates; absent for a new card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u64>,
    /// Every candidate, ranked as the scheduler ranked them.
    #[serde(with = "event_parts")]
    pub candidates: Vec<EventSchedulerCandidate>,
    pub randomised: bool,
    /// The probability with which a randomised choice picked this card; absent when nothing was randomised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub randomisation_probability: Option<f64>,
    /// Whether the card came from the user's request for a new card rather than the scheduler's own choice.
    pub user_override: bool,
    /// For a new-card pick: how many new cards could be shown then, and the first of them in order (at most `EVENT_NEW_NEXT_MAX`, the pick first).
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
    #[serde(skip)]
    pub extra: EventExtra,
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
    match (&record.pick, record.predicted_recall, record.rank) {
        (EventSchedulerPick::Review, Some(_), Some(_))
            if record.new_available.is_none() && record.new_next.is_empty() =>
        {
            Ok(())
        }
        (EventSchedulerPick::New, None, None)
            if record.new_available.is_some() && !record.new_next.is_empty() =>
        {
            Ok(())
        }
        (EventSchedulerPick::Review, _, _) => {
            Err("a review pick has a predicted recall and a rank, and no new-card list".to_string())
        }
        _ => Err(
            "a new-card pick has no predicted recall or rank, and lists the new cards".to_string(),
        ),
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
    /// True for a review a script drove (`ezber-cli review-once`) rather than a person; absent for a person's.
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
            if continued.iter().any(|&present| present) {
                return Err("only a stuck press is continued from".to_string());
            }
            review.grade.map_or(Ok(()), grade_check)
        }
        EventRevealButton::Stuck => {
            if answered.iter().any(|&present| present) {
                return Err("a stuck press has no answer times or grade".to_string());
            }
            present_together("the continue times", &continued)
        }
        other => other.known(),
    }
});

/// A later replacement of a review's grade; the latest correction of a review in the log wins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventReviewCorrection {
    /// The `review` event corrected.
    pub review_event_id: String,
    pub grade: u8,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "event_part_option"
    )]
    pub client: Option<EventClient>,
    #[serde(skip)]
    pub extra: EventExtra,
}

event_fields_checked!(EventReviewCorrection, |correction| grade_check(
    correction.grade
));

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

event_payload!(EventImport, "import");
event_payload!(EventDeckHandover, "deck-handover");
event_payload!(EventSettings, "settings");
event_payload!(EventModelFit, "model-fit");
event_payload!(EventModelFitKept, "model-fit-kept");
event_payload!(EventReview, "review");
event_payload!(EventReviewCorrection, "review-correction");
event_payload!(EventReviewAbandoned, "review-abandoned");

event_fields_plain!(
    EventImport,
    EventModelFitReplaced,
    EventClient,
    EventHandoverCard,
    EventCardContent,
    EventFocusLapse,
    EventSchedulerCandidate,
    EventSchedulerNewCard,
    EventSchedulerExcluded,
    EventSchedulerAnomaly,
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
